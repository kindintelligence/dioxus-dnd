use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;

use super::resolve::AcceptanceCache;
use super::{
    cycle, HoverResolution, MountRevision, RectRefresh, RefreshThunkId, UnmountedWarnContext,
    ZoneHit, ZonePolicy, ZoneRecord, ZoneRegistry, ZoneStorage,
};
use crate::core::collision::{CollisionStrategy, HoverRetention, ReleasePolicy};
use crate::core::effects::{DropEffects, DropQuery};
use crate::core::types::{Direction, DropEffect, Point, Rect, Step, ZoneId};

#[test]
fn cycle_steps_and_wraps() {
    assert_eq!(cycle(0, None, Step::Next), None);
    assert_eq!(cycle(3, None, Step::Next), Some(0));
    assert_eq!(cycle(3, None, Step::Prev), Some(2));
    assert_eq!(cycle(3, Some(2), Step::Next), Some(0));
    assert_eq!(cycle(3, Some(0), Step::Prev), Some(2));
    assert_eq!(cycle(3, Some(1), Step::Next), Some(2));
}

fn equality_probe() -> Element {
    let entries = use_signal(ZoneStorage::<u8>::default);
    let other_entries = use_signal(ZoneStorage::<u8>::default);
    let mount_revision = use_signal(MountRevision::default);
    let other_mount_revision = use_signal(MountRevision::default);
    let dir = use_signal(Direction::default);
    let release = use_signal(ReleasePolicy::default);
    let warned_unmounted = use_hook(|| CopyValue::new(false));
    let registry = ZoneRegistry {
        entries,
        mount_revision,
        dir,
        release,
        warned_unmounted,
    };
    let copy = registry;

    assert!(registry == copy, "a copied handle must compare equal");
    assert!(
        registry
            != ZoneRegistry {
                entries: other_entries,
                ..registry
            },
        "entries identity is part of registry identity"
    );
    assert!(
        registry
            != ZoneRegistry {
                mount_revision: other_mount_revision,
                ..registry
            },
        "mount-revision identity is part of registry identity"
    );
    rsx! {}
}

#[test]
fn equality_covers_every_registry_storage_handle() {
    let mut dom = VirtualDom::new(equality_probe);
    dom.rebuild_in_place();
}

fn single_negotiation_probe() -> Element {
    let calls = Rc::new(Cell::new(0));
    let observed_calls = calls.clone();
    let mut registry = ZoneRegistry::<u8>::new();
    let record = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
    let registration = registry.register_with_policy(
        record,
        ZonePolicy {
            accepts_query: Some(Callback::new(move |_| {
                calls.set(calls.get() + 1);
                true
            })),
            ..ZonePolicy::default()
        },
    );
    registry.set_rect_if_present(registration, Rect::new(0.0, 0.0, 20.0, 20.0));

    assert_eq!(
        registry.resolve(&DropQuery::new(7), Point::new(10.0, 10.0), None, 0.0),
        Some((ZoneId::new(1), crate::core::DropEffect::Move))
    );
    assert_eq!(
        observed_calls.get(),
        1,
        "one hit-test must evaluate target policy once"
    );
    rsx! {}
}

#[test]
fn resolution_negotiates_each_candidate_once() {
    let mut dom = VirtualDom::new(single_negotiation_probe);
    dom.rebuild_in_place();
}

fn reentrant_acceptance_probe() -> Element {
    let mut registry = ZoneRegistry::<u8>::new();
    let mut callback_registry = registry;
    let mut record = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
    record.accepts = Some(Callback::new(move |_| {
        callback_registry.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
        true
    }));
    registry.register(record);

    let acceptable = registry.acceptable_query(&DropQuery::new(7));
    assert_eq!(acceptable.len(), 1);
    assert!(
        registry.contains(ZoneId::new(2)),
        "acceptance callbacks must be able to mutate the registry"
    );
    rsx! {}
}

#[test]
fn acceptance_callbacks_run_without_a_registry_borrow() {
    let mut dom = VirtualDom::new(reentrant_acceptance_probe);
    dom.rebuild_in_place();
}

fn query_policy_pipeline_probe() -> Element {
    let mut registry = ZoneRegistry::<u8>::new();
    let rect = |x: f64| Rect::new(x, 0.0, 20.0, 20.0);
    let open = registry.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
    registry.set_rect_if_present(open, rect(0.0));
    let closed = registry.register_with_policy(
        ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})),
        ZonePolicy {
            allowed_effects: DropEffects::EMPTY,
            ..ZonePolicy::default()
        },
    );
    registry.set_rect_if_present(closed, rect(30.0));
    let picky = registry.register_with_policy(
        ZoneRecord::new(ZoneId::new(3), Callback::new(|_| {})),
        ZonePolicy {
            accepts_query: Some(Callback::new(|query: DropQuery<u8>| query.payload > 5)),
            ..ZonePolicy::default()
        },
    );
    registry.set_rect_if_present(picky, rect(60.0));
    let ids = |zones: Vec<ZoneRecord<u8>>| zones.into_iter().map(|z| z.id).collect::<Vec<_>>();

    assert_eq!(
        ids(registry.acceptable_query(&DropQuery::new(1))),
        [ZoneId::new(1)]
    );
    assert_eq!(
        ids(registry.acceptable_query(&DropQuery::new(9))),
        [ZoneId::new(1), ZoneId::new(3)]
    );
    assert_eq!(
        registry.resolve(&DropQuery::new(9), Point::new(40.0, 10.0), None, 0.0),
        None,
        "a zone allowing no effect is not a target"
    );
    assert_eq!(
        registry.resolve(&DropQuery::new(1), Point::new(70.0, 10.0), None, 0.0),
        None,
        "a query-rejected payload falls through"
    );
    assert_eq!(
        registry.resolve(&DropQuery::new(9), Point::new(70.0, 10.0), None, 0.0),
        Some((ZoneId::new(3), crate::core::DropEffect::Move))
    );
    rsx! {}
}

#[test]
fn query_lookups_share_the_policy_pipeline() {
    let mut dom = VirtualDom::new(query_policy_pipeline_probe);
    dom.rebuild_in_place();
}

fn structural_borrow_probe() -> Element {
    let mut registry = ZoneRegistry::<u8>::new();
    let record = |id: u32| ZoneRecord {
        id: ZoneId::new(id),
        parent: None,
        label: None,
        on_drop: Callback::new(|_| {}),
        accepts: None,
        priority: 0,
        mounted: None,
        rect: Some(Rect::new(0.0, 0.0, 10.0, 10.0)),
    };
    registry.register(record(1));

    {
        let entries = registry.entries;
        let _guard = entries.read();
        registry.register(record(2));
    }
    assert!(registry.get(ZoneId::new(2)).is_none());
    assert!(registry
        .current_registration(ZoneId::new(2), "test")
        .is_none());

    {
        let entries = registry.entries;
        let _guard = entries.read();
        registry.unregister(ZoneId::new(1));
    }
    assert!(registry.get(ZoneId::new(1)).is_some());
    assert!(registry
        .current_registration(ZoneId::new(1), "test")
        .is_some());
    rsx! {}
}

#[test]
fn structural_borrow_failures_cannot_split_registry_state() {
    let mut dom = VirtualDom::new(structural_borrow_probe);
    dom.rebuild_in_place();
}

fn resolve_skips_unmeasured_acceptance_and_nan_probe() -> Element {
    let calls = Rc::new(Cell::new(0usize));
    let observed = calls.clone();
    let mut registry = ZoneRegistry::<u8>::new();
    let mut unmeasured = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
    unmeasured.accepts = Some(Callback::new(move |_| {
        calls.set(calls.get() + 1);
        true
    }));
    registry.register(unmeasured);

    let measured = registry.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
    registry.set_rect_if_present(measured, Rect::new(0.0, 0.0, 50.0, 50.0));

    assert_eq!(
        registry.resolve(&DropQuery::new(1), Point::new(10.0, 10.0), None, 0.0),
        Some((ZoneId::new(2), crate::core::DropEffect::Move))
    );
    assert_eq!(
        observed.get(),
        0,
        "unmeasured zone's accepts callback must not run during resolve"
    );
    assert_eq!(
        registry.resolve(&DropQuery::new(1), Point::new(f64::NAN, 10.0), None, 100.0),
        None
    );
    rsx! {}
}

#[test]
fn resolve_skips_unmeasured_zones_and_rejects_nan() {
    let mut dom = VirtualDom::new(resolve_skips_unmeasured_acceptance_and_nan_probe);
    dom.rebuild_in_place();
}

fn rect_refresh_reentrant_probe() -> Element {
    let mut bus = RectRefresh::new();
    let mut inner_bus = bus;
    let ran_1 = Rc::new(Cell::new(0usize));
    let ran_2 = Rc::new(Cell::new(0usize));
    let ran_1_copy = ran_1.clone();
    let ran_2_copy = ran_2.clone();
    let k1 = RefreshThunkId::next();
    let k2 = RefreshThunkId::next();
    let k3 = RefreshThunkId::next();
    bus.register(
        k1,
        Callback::new(move |()| {
            ran_1_copy.set(ran_1_copy.get() + 1);
            inner_bus.unregister(k1);
            inner_bus.unregister(k2);
            inner_bus.register(k3, Callback::new(|()| {}));
        }),
    );
    bus.register(
        k2,
        Callback::new(move |()| {
            ran_2_copy.set(ran_2_copy.get() + 1);
        }),
    );
    bus.refresh_all();
    assert_eq!(ran_1.get(), 1);
    assert_eq!(
        ran_2.get(),
        0,
        "thunk unregistered synchronously by an earlier thunk must be skipped"
    );
    assert_eq!(bus.len(), 1);
    rsx! {}
}

#[test]
fn rect_refresh_allows_reentrant_register_and_unregister() {
    let mut dom = VirtualDom::new(rect_refresh_reentrant_probe);
    dom.rebuild_in_place();
}

fn builtin_resolve_geometry_and_sticky_filter_probe() -> Element {
    let far_calls = Rc::new(Cell::new(0usize));
    let far_observed = far_calls.clone();
    let sticky_calls = Rc::new(Cell::new(0usize));
    let sticky_observed = sticky_calls.clone();

    let mut registry = ZoneRegistry::<u8>::new();
    registry.set_release_policy(
        ReleasePolicy::default()
            .with_retention(HoverRetention::Sticky)
            .with_recovery_radius(20.0),
    );

    let mut far = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
    far.accepts = Some(Callback::new(move |_| {
        far_calls.set(far_calls.get() + 1);
        true
    }));
    let far_reg = registry.register(far);
    registry.set_rect_if_present(far_reg, Rect::new(500.0, 500.0, 50.0, 50.0));

    let mut base = ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {}));
    base.accepts = Some(Callback::new(move |_| {
        sticky_calls.set(sticky_calls.get() + 1);
        true
    }));
    let base_reg = registry.register(base);
    registry.set_rect_if_present(base_reg, Rect::new(0.0, 0.0, 50.0, 50.0));

    let mut top_reject = ZoneRecord::new(ZoneId::new(3), Callback::new(|_| {}));
    top_reject.accepts = Some(Callback::new(|_| false));
    let top_reg = registry.register(top_reject);
    registry.set_rect_if_present(top_reg, Rect::new(0.0, 0.0, 50.0, 50.0));

    assert_eq!(
        registry.resolve(&DropQuery::new(1), Point::new(25.0, 25.0), None, 0.0),
        Some((ZoneId::new(2), crate::core::DropEffect::Move)),
        "rejecting top-ranked zone must fall through to lower-ranked hit"
    );
    assert_eq!(
        far_observed.get(),
        0,
        "geometrically missed zone's accepts callback must not run"
    );

    sticky_observed.set(0);
    assert_eq!(
        registry.resolve_hover(
            &DropQuery::new(1),
            Point::new(200.0, 200.0),
            None,
            Some(ZoneId::new(2)),
        ),
        None
    );
    assert_eq!(
        sticky_observed.get(),
        0,
        "sticky fallback outside recovery radius must skip accepts callback"
    );
    assert_eq!(
        registry.resolve_hover(
            &DropQuery::new(1),
            Point::new(60.0, 25.0),
            None,
            Some(ZoneId::new(2)),
        ),
        Some((ZoneId::new(2), crate::core::DropEffect::Move))
    );
    assert_eq!(sticky_observed.get(), 1);
    rsx! {}
}

#[test]
fn builtin_resolve_and_sticky_hover_filter_geometry_before_callbacks() {
    let mut dom = VirtualDom::new(builtin_resolve_geometry_and_sticky_filter_probe);
    dom.rebuild_in_place();
}

#[test]
fn priority_and_first_match_fallthrough_and_rejected_under() {
    let mut dom = VirtualDom::new(|| {
        let mut registry = ZoneRegistry::<u8>::new();

        // Priority test: dock (priority 10, earlier) beats canvas (priority 0, later).
        let mut dock = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
        dock.priority = 10;
        let dock_reg = registry.register(dock);
        registry.set_rect_if_present(dock_reg, Rect::new(0.0, 0.0, 100.0, 100.0));

        let canvas = ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {}));
        let canvas_reg = registry.register(canvas);
        registry.set_rect_if_present(canvas_reg, Rect::new(0.0, 0.0, 500.0, 500.0));

        assert_eq!(
            registry.hit_test(Point::new(50.0, 50.0)),
            Some(ZoneId::new(1))
        );
        assert_eq!(
            registry.resolve(&DropQuery::new(1), Point::new(50.0, 50.0), None, 0.0),
            Some((ZoneId::new(1), crate::core::DropEffect::Move))
        );

        // Sync priority lower than canvas -> later canvas now wins.
        registry.sync_registration(dock_reg, None, None, -1, None, ZonePolicy::default());
        assert_eq!(
            registry.hit_test(Point::new(50.0, 50.0)),
            Some(ZoneId::new(2))
        );
        assert_eq!(
            registry.resolve(&DropQuery::new(1), Point::new(50.0, 50.0), None, 0.0),
            Some((ZoneId::new(2), crate::core::DropEffect::Move))
        );

        // FirstMatch fallback when strategy 1 hits a rejecting zone -> falls through to strategy 2!
        let mut fm_registry = ZoneRegistry::<u8>::new();
        fm_registry.set_release_policy(ReleasePolicy::first_match([
            CollisionStrategy::PointerWithin,
            CollisionStrategy::RectIntersection,
        ]));

        let reject_calls = Rc::new(Cell::new(0usize));
        let reject_observed = reject_calls.clone();
        let mut pointer_reject = ZoneRecord::new(ZoneId::new(10), Callback::new(|_| {}));
        pointer_reject.accepts = Some(Callback::new(move |_| {
            reject_calls.set(reject_calls.get() + 1);
            false
        }));
        let r10 = fm_registry.register(pointer_reject);
        fm_registry.set_rect_if_present(r10, Rect::new(0.0, 0.0, 50.0, 50.0));

        let accept_zone = ZoneRecord::new(ZoneId::new(20), Callback::new(|_| {}));
        let r20 = fm_registry.register(accept_zone);
        fm_registry.set_rect_if_present(r20, Rect::new(60.0, 0.0, 50.0, 50.0));

        let far_calls = Rc::new(Cell::new(0usize));
        let far_observed = far_calls.clone();
        let mut far_zone = ZoneRecord::new(ZoneId::new(30), Callback::new(|_| {}));
        far_zone.accepts = Some(Callback::new(move |_| {
            far_calls.set(far_calls.get() + 1);
            false
        }));
        let r30 = fm_registry.register(far_zone);
        fm_registry.set_rect_if_present(r30, Rect::new(400.0, 400.0, 50.0, 50.0));

        // Pointer is inside zone 10 (which rejects), active_rect overlaps zone 20 (which accepts).
        let active_rect = Some(Rect::new(20.0, 10.0, 60.0, 30.0));
        let res = fm_registry.resolve_hover_and_rejected(
            &DropQuery::new(1),
            Point::new(25.0, 25.0),
            active_rect,
            None,
        );
        assert_eq!(
            res,
            HoverResolution {
                hit: Some(ZoneHit {
                    zone: ZoneId::new(20),
                    effect: DropEffect::Move,
                }),
                rejected: vec![ZoneId::new(10)],
            }
        );
        assert_eq!(
            reject_observed.get(),
            1,
            "FirstMatch + rejected_under must evaluate rejecting zone once"
        );
        assert_eq!(
            far_observed.get(),
            0,
            "rejected_under must never invoke callbacks on distant zones"
        );
        assert_eq!(
            fm_registry.rejected_under(&DropQuery::new(1), Point::new(25.0, 25.0)),
            vec![ZoneId::new(10)]
        );
        assert_eq!(far_observed.get(), 0);

        // FirstMatch with recovery_radius > 0: strategy 2 exact hit beats strategy 1 recovery,
        // and rejecting exact hits are cached across exact and recovery passes.
        let mut exact_vs_rec = ZoneRegistry::<u8>::new();
        exact_vs_rec.set_release_policy(ReleasePolicy::first_match([
            CollisionStrategy::PointerWithin,
            CollisionStrategy::RectIntersection,
        ]));
        let r_a = exact_vs_rec.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
        exact_vs_rec.set_rect_if_present(r_a, Rect::new(0.0, 0.0, 100.0, 100.0));
        let r_b = exact_vs_rec.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
        exact_vs_rec.set_rect_if_present(r_b, Rect::new(120.0, 0.0, 100.0, 100.0));
        let active = Some(Rect::new(103.0, 30.0, 40.0, 40.0));
        assert_eq!(
            exact_vs_rec.resolve(&DropQuery::new(1), Point::new(108.0, 50.0), active, 48.0),
            Some((ZoneId::new(2), crate::core::DropEffect::Move)),
            "exact RectIntersection hit must beat PointerWithin recovery"
        );

        // When strategy 2's exact hit rejects, fall back to strategy 1 recovery and evaluate B once.
        let b_calls = Rc::new(Cell::new(0usize));
        let b_observed = b_calls.clone();
        let mut rej_b = ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {}));
        rej_b.accepts = Some(Callback::new(move |_| {
            b_calls.set(b_calls.get() + 1);
            false
        }));
        let r_b2 = exact_vs_rec.register(rej_b);
        exact_vs_rec.set_rect_if_present(r_b2, Rect::new(120.0, 0.0, 100.0, 100.0));
        assert_eq!(
            exact_vs_rec.resolve(&DropQuery::new(1), Point::new(108.0, 50.0), active, 48.0),
            Some((ZoneId::new(1), crate::core::DropEffect::Move)),
            "rejected strategy-2 exact hit must fall back to strategy-1 recovery"
        );
        assert_eq!(
            b_observed.get(),
            1,
            "rejected zone must only be evaluated once across exact and recovery passes"
        );

        // FirstMatch([PointerWithin, ClosestCorners]) uses ClosestCorners during recovery
        // while still preserving PointerWithin for exact hits and caching rejections once.
        let mut prox_reg = ZoneRegistry::<u8>::new();
        prox_reg.set_release_policy(ReleasePolicy::first_match([
            CollisionStrategy::PointerWithin,
            CollisionStrategy::ClosestCorners,
        ]));
        let r_wide = prox_reg.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
        prox_reg.set_rect_if_present(r_wide, Rect::new(0.0, 0.0, 200.0, 100.0));
        let r_small = prox_reg.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
        prox_reg.set_rect_if_present(r_small, Rect::new(100.0, 115.0, 10.0, 10.0));
        assert_eq!(
            prox_reg.resolve(&DropQuery::new(1), Point::new(100.0, 105.0), None, 48.0),
            Some((ZoneId::new(2), crate::core::DropEffect::Move)),
            "ClosestCorners must win Pass 2 recovery over PointerWithin edge fallback"
        );
        assert_eq!(
            prox_reg.resolve(&DropQuery::new(1), Point::new(100.0, 50.0), None, 48.0),
            Some((ZoneId::new(1), crate::core::DropEffect::Move)),
            "PointerWithin must still win Pass 1 exact hits"
        );
        rsx! {}
    });
    dom.rebuild_in_place();
}

#[test]
fn warn_if_unmounted_trips_once_only_when_zones_have_no_handles_or_rects() {
    let mut dom = VirtualDom::new(|| {
        let mut registry = ZoneRegistry::<u8>::new();
        // Empty registry never warns.
        registry.warn_if_unmounted(UnmountedWarnContext::DragStarted);
        assert!(!*registry.warned_unmounted.read());

        // Measured zone never warns.
        let reg1 = registry.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
        registry.set_rect_if_present(reg1, Rect::new(0.0, 0.0, 20.0, 20.0));
        registry.warn_if_unmounted(UnmountedWarnContext::DragStarted);
        assert!(!*registry.warned_unmounted.read());

        // Unmeasured registry with at least one zone warns once and latches.
        let mut unmeasured = ZoneRegistry::<u8>::new();
        unmeasured.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
        unmeasured.warn_if_unmounted(UnmountedWarnContext::DragStarted);
        assert!(*unmeasured.warned_unmounted.read());
        unmeasured.warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
        assert!(*unmeasured.warned_unmounted.read());
        rsx! {}
    });
    dom.rebuild_in_place();
}

#[test]
fn acceptance_cache_spills_cleanly_above_inline_threshold() {
    let mut cache = AcceptanceCache::default();
    for i in 1..=16u32 {
        cache.insert(ZoneId::new(i), i % 2 == 0);
    }
    assert!(matches!(cache, AcceptanceCache::Large(_)));
    for i in 1..=16u32 {
        assert_eq!(cache.get(ZoneId::new(i)), Some(i % 2 == 0));
    }
    assert_eq!(cache.get(ZoneId::new(99)), None);
}

#[test]
fn lazy_hover_skips_query_construction_for_unconditional_zones() {
    let mut dom = VirtualDom::new(|| {
        let mut registry = ZoneRegistry::<u8>::new();
        let r1 = registry.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
        let r2 = registry.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
        registry.set_rect_if_present(r1, Rect::new(0.0, 0.0, 50.0, 50.0));
        registry.set_rect_if_present(r2, Rect::new(60.0, 0.0, 50.0, 50.0));

        let built = Cell::new(0usize);
        let res = registry.resolve_hover_and_rejected_lazy(
            Point::new(25.0, 25.0),
            None,
            None,
            DropEffect::Move,
            || {
                built.set(built.get() + 1);
                Some(DropQuery::new(7))
            },
        );
        assert_eq!(
            res,
            HoverResolution {
                hit: Some(ZoneHit {
                    zone: ZoneId::new(1),
                    effect: DropEffect::Move,
                }),
                rejected: Vec::new(),
            }
        );
        assert_eq!(
            built.get(),
            0,
            "unconditional zones must never materialize DropQuery"
        );

        // Unregistering middle zone preserves O(1) index for remaining entries.
        registry.unregister(ZoneId::new(1));
        assert!(!registry.contains(ZoneId::new(1)));
        assert!(registry.contains(ZoneId::new(2)));
        assert_eq!(
            registry.cached_rect(ZoneId::new(2)),
            Some(Rect::new(60.0, 0.0, 50.0, 50.0))
        );
        rsx! {}
    });
    dom.rebuild_in_place();
}
