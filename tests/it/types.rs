//! Value types: `const fn` constructors, standard trait impls, id spaces,
//! settle generations and the `DndPayload` bounds.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::core::{
    rank_collisions, use_bridge_world, BridgeGeometry, CollisionRequest, GlobalDrop, GlobalPoint,
    ScaleFactor, ZoneCandidate, ZoneLocation,
};
use dioxus_dnd::grid::{cell_of, index_of, GridCell};
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

// --- Generic `<T: DndPayload>` bounds across components and hooks -----------

#[derive(Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct MinimalPayload(u32);

#[component]
fn GenericBridgeWorldProbe<T: DndPayload>(
    #[props(default)] phantom: std::marker::PhantomData<T>,
) -> Element {
    let _ = phantom;
    let zone_id = use_zone_id();
    let geometry = use_hook(BridgeGeometry::default);
    let on_drop = EventHandler::new(move |_outcome: DropOutcome<T>| {});
    let _world = use_bridge_world::<T>(zone_id, None, None, None, on_drop, geometry);
    rsx! { span { "bridge-ok" } }
}

#[component]
fn GenericSelectableProbe<T: DndPayload>(item: T) -> Element {
    let selection = use_selection::<T>();
    rsx! {
        SelectableDraggable::<T> {
            item,
            selection,
            "selectable-ok"
        }
        SelectionCount::<T> {}
    }
}

#[cfg(feature = "serde")]
#[component]
fn GenericTypedTransportProbe<T: DndPayload + serde::Serialize + serde::de::DeserializeOwned>(
    payload: T,
) -> Element {
    rsx! {
        TypedDragSource::<T> {
            payload,
            "typed-source-ok"
        }
        TypedDropZone::<T> {
            on_drop: move |_drop: TypedDrop<T>| {},
            "typed-zone-ok"
        }
    }
}

#[cfg(feature = "desktop")]
#[component]
fn GenericDragBridgeProbe<T: DndPayload>(
    #[props(default)] phantom: std::marker::PhantomData<T>,
) -> Element {
    let _ = phantom;
    rsx! {
        dioxus_dnd::desktop::DragBridge::<T> {}
    }
}

#[test]
fn remaining_components_and_hooks_accept_dnd_payload_bounds() {
    fn app() -> Element {
        rsx! {
            DndProvider::<MinimalPayload> {
                GenericBridgeWorldProbe::<MinimalPayload> {}
                {
                    #[cfg(feature = "desktop")]
                    {
                        rsx! { GenericDragBridgeProbe::<MinimalPayload> {} }
                    }
                    #[cfg(not(feature = "desktop"))]
                    {
                        rsx! {}
                    }
                }
            }
            DndProvider::<Vec<MinimalPayload>> {
                GenericSelectableProbe::<MinimalPayload> {
                    item: MinimalPayload(7),
                }
            }
            {
                #[cfg(feature = "serde")]
                {
                    rsx! {
                        GenericTypedTransportProbe::<MinimalPayload> {
                            payload: MinimalPayload(9),
                        }
                    }
                }
                #[cfg(not(feature = "serde"))]
                {
                    rsx! {}
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let html = dioxus_ssr::render(dom.vdom());
    assert!(html.contains("bridge-ok"), "{html}");
    assert!(html.contains("selectable-ok"), "{html}");
    #[cfg(feature = "serde")]
    {
        assert!(html.contains("typed-source-ok"), "{html}");
        assert!(html.contains("typed-zone-ok"), "{html}");
    }
}

// --- ID-space safety (`ZoneId`, `DragId`, `WindowKey`, `NodeId`) -------------

#[test]
fn id_space_safety_boundaries_and_disjoint_auto_ids() {
    const AUTO_BASE: u64 = 1u64 << 32;

    let z_zero = ZoneId::new(0);
    let z_max = ZoneId::new(u32::MAX);
    assert!(!z_zero.is_auto());
    assert!(!z_max.is_auto());
    assert_eq!(z_zero.as_u64(), 0);
    assert_eq!(z_max.as_u64(), u32::MAX as u64);
    assert_eq!(ZoneId::from(42u32), ZoneId::new(42));
    assert_eq!(ZoneId::try_new(0), Some(z_zero));
    assert_eq!(ZoneId::try_new(u32::MAX as u64), Some(z_max));
    assert_eq!(ZoneId::try_new(AUTO_BASE), None);
    assert_eq!(ZoneId::try_new(u64::MAX), None);

    let z_auto_1 = ZoneId::auto();
    let z_auto_2 = ZoneId::auto();
    assert!(z_auto_1.is_auto());
    assert!(z_auto_2.is_auto());
    assert!(z_auto_1.as_u64() >= AUTO_BASE);
    assert!(z_auto_2.as_u64() > z_auto_1.as_u64());
    assert_ne!(z_auto_1, z_max);

    let d_zero = DragId::new(0);
    let d_max = DragId::new(u32::MAX);
    assert!(!d_zero.is_auto());
    assert!(!d_max.is_auto());
    assert_eq!(d_zero.as_u64(), 0);
    assert_eq!(d_max.as_u64(), u32::MAX as u64);
    assert_eq!(DragId::from(99u32), DragId::new(99));
    assert_eq!(DragId::try_new(0), Some(d_zero));
    assert_eq!(DragId::try_new(u32::MAX as u64), Some(d_max));
    assert_eq!(DragId::try_new(AUTO_BASE), None);
    assert_eq!(DragId::try_new(u64::MAX), None);

    let d_auto_1 = DragId::auto();
    let d_auto_2 = DragId::auto();
    assert!(d_auto_1.is_auto());
    assert!(d_auto_2.is_auto());
    assert!(d_auto_1.as_u64() >= AUTO_BASE);
    assert!(d_auto_2.as_u64() > d_auto_1.as_u64());
    assert_ne!(d_auto_1, d_max);

    let w_zero = WindowKey::new(0);
    let w_max = WindowKey::new(u32::MAX);
    assert!(!w_zero.is_auto());
    assert!(!w_max.is_auto());
    assert_eq!(w_zero.as_u64(), 0);
    assert_eq!(w_max.as_u64(), u32::MAX as u64);
    assert_eq!(WindowKey::from(7u32), WindowKey::new(7));
    assert_eq!(WindowKey::try_new(0), Some(w_zero));
    assert_eq!(WindowKey::try_new(u32::MAX as u64), Some(w_max));
    assert_eq!(WindowKey::try_new(AUTO_BASE), None);
    assert_eq!(WindowKey::try_new(u64::MAX), None);

    let w_auto_1 = WindowKey::auto();
    let w_auto_2 = WindowKey::auto();
    assert!(w_auto_1.is_auto());
    assert!(w_auto_2.is_auto());
    assert!(w_auto_1.as_u64() >= AUTO_BASE);
    assert!(w_auto_2.as_u64() > w_auto_1.as_u64());
    assert_ne!(w_auto_1, w_max);

    assert_eq!(
        SortableGroupId::try_new(u32::MAX as u64),
        Some(SortableGroupId::new(u32::MAX))
    );
    assert_eq!(SortableGroupId::try_new(AUTO_BASE), None);
    assert!(SortableGroupId::auto().get() >= AUTO_BASE);

    assert_eq!(NodeId::new(0).as_u64(), 0);
    assert_eq!(NodeId::new(AUTO_BASE).as_u64(), AUTO_BASE);
    assert_eq!(NodeId::new(u64::MAX).as_u64(), u64::MAX);
    assert_eq!(NodeId::from(u64::MAX), NodeId::new(u64::MAX));
}

#[test]
fn const_fn_builders_and_geometry_evaluate_in_const_context() {
    const OUTCOME: DropOutcome<u32> = DropOutcome::new(1, ZoneId::new(2))
        .with_source(Some(ZoneId::new(1)))
        .with_effect(DropEffect::Copy)
        .with_mode(DragMode::Keyboard)
        .with_client(Point::new(1.0, 2.0))
        .with_element(Point::new(3.0, 4.0))
        .with_grab(Point::new(5.0, 6.0))
        .with_edge(Some(Edge::Top));

    const START: DragStart<u32> = DragStart::new(1, Point::new(4.0, 5.0))
        .with_source(Some(ZoneId::new(3)))
        .with_grab(Point::new(1.0, 1.0))
        .with_effect(DropEffect::Move)
        .with_mode(DragMode::Keyboard)
        .with_source_rect(Some(Rect::new(0.0, 0.0, 20.0, 30.0)));
    const START_TOUCH: DragStart<u32> =
        DragStart::new(2, Point::new(1.0, 2.0)).with_pointer_kind(PointerKind::Touch);

    const REQ: CollisionRequest<u32> = CollisionRequest::new(Point::new(5.0, 6.0), 1, Vec::new())
        .with_active_rect(Rect::new(0.0, 0.0, 10.0, 10.0))
        .with_max_distance(24.0);

    const POLICY: ReleasePolicy<u32> = ReleasePolicy::strategy(CollisionStrategy::PointerWithin)
        .with_recovery_radius(24.0)
        .with_retention(HoverRetention::Sticky);

    const SETTLE: SettleConfig =
        SettleConfig::new(Duration::from_millis(200)).with_duration(Duration::from_millis(180));

    const QUERY: DropQuery<u32> = DropQuery::new(7);

    const SORTABLE_PAYLOAD: SortablePayload<u32> =
        SortablePayload::new(SortableGroupId::new(1), 1, 0);
    const fn sortable_payload_count(payload: &SortablePayload<u32>) -> usize {
        payload.count()
    }

    const fn wrap_selection_single(items: Signal<Vec<u32>>) -> Selection<u32> {
        Selection::from_signal(items)
    }
    const fn wrap_selection_pair(
        items: Signal<Vec<u32>>,
        anchor: Signal<Option<u32>>,
    ) -> Selection<u32> {
        Selection::from_signals(items, anchor)
    }

    const CELL: GridCell = cell_of(5, 3);
    const IDX: Option<usize> = index_of(CELL, 3, 9);

    const SIZE_OK: bool = Size::new(10.0, 20.0).is_finite() && Size::new(10.0, 20.0).is_positive();
    const PT_OK: bool = Point::new(1.0, 2.0).is_finite() && GlobalPoint::new(3.0, 4.0).is_finite();
    const SCALE: ScaleFactor = ScaleFactor::new(2.0);
    const SCALE_TRY: Option<ScaleFactor> = ScaleFactor::try_new(1.5);
    const SCALE_RATIO: ScaleFactor = ScaleFactor::new(2.0).ratio(ScaleFactor::new(1.0));
    const RECT: Rect = Rect::new(10.0, 20.0, 100.0, 50.0);
    const RECT_OK: bool = RECT.is_finite() && RECT.contains(Point::new(20.0, 30.0));
    const RECT_CENTER: Point = RECT.center();
    const RECT_SHIFTED: Rect = RECT.translate(Point::new(5.0, -3.0));

    const _: () = assert!(SIZE_OK);
    const _: () = assert!(PT_OK);
    const _: () = assert!(RECT_OK);

    let outcome = OUTCOME;
    assert_eq!(outcome.payload, 1);
    assert_eq!(outcome.source, Some(ZoneId::new(1)));
    assert_eq!(outcome.to, ZoneId::new(2));
    assert_eq!(outcome.effect, DropEffect::Copy);
    assert_eq!(outcome.mode, DragMode::Keyboard);
    assert_eq!(outcome.client, Point::new(1.0, 2.0));
    assert_eq!(outcome.element, Point::new(3.0, 4.0));
    assert_eq!(outcome.grab, Point::new(5.0, 6.0));
    assert_eq!(outcome.edge, Some(Edge::Top));

    let start = START;
    assert_eq!(start.payload, 1);
    assert_eq!(start.source, Some(ZoneId::new(3)));
    assert_eq!(start.pointer, Point::new(4.0, 5.0));
    assert_eq!(start.grab, Point::new(1.0, 1.0));
    assert_eq!(start.effect, DropEffect::Move);
    assert_eq!(start.mode, DragMode::Keyboard);
    assert_eq!(start.source_rect, Some(Rect::new(0.0, 0.0, 20.0, 30.0)));
    assert_eq!(START_TOUCH.mode, DragMode::Pointer(PointerKind::Touch));

    let req = REQ;
    assert_eq!(req.pointer, Point::new(5.0, 6.0));
    assert_eq!(req.payload, 1);
    assert!(req.candidates.is_empty());
    assert_eq!(req.active_rect, Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
    assert_eq!(req.max_distance, 24.0);

    let policy = POLICY;
    assert_eq!(
        policy.collision,
        CollisionDetector::BuiltIn(CollisionStrategy::PointerWithin)
    );
    assert_eq!(policy.recovery_radius, 24.0);
    assert_eq!(policy.retention, HoverRetention::Sticky);

    let settle = SETTLE;
    assert_eq!(settle.duration, Duration::from_millis(180));
    assert_eq!(settle.easing, Easing::Ease);
    assert!(settle.on_settled.is_none());

    let query = QUERY;
    assert_eq!(query.payload, 7);

    let payload = SORTABLE_PAYLOAD;
    assert_eq!(sortable_payload_count(&payload), 1);

    let cell = CELL;
    let idx = IDX;
    assert_eq!(cell, GridCell::new(1, 2));
    assert_eq!(idx, Some(5));

    let scale = SCALE;
    let scale_try = SCALE_TRY;
    let scale_ratio = SCALE_RATIO;
    assert_eq!(scale.get(), 2.0);
    assert_eq!(scale_try, Some(ScaleFactor::new(1.5)));
    assert_eq!(scale_ratio, ScaleFactor::new(2.0));

    let rect_center = RECT_CENTER;
    let rect_shifted = RECT_SHIFTED;
    assert_eq!(rect_center, Point::new(60.0, 45.0));
    assert_eq!(rect_shifted, Rect::new(15.0, 17.0, 100.0, 50.0));

    let mut dom = TestDom::new(|| {
        let items = use_signal(|| vec![1u32]);
        let anchor = use_signal(|| Some(1u32));
        let single = wrap_selection_single(items);
        let paired = wrap_selection_pair(items, anchor);
        assert!(single.is_selected(&1));
        assert!(paired.is_selected(&1));
        rsx! {}
    });
    dom.rebuild_in_place();
}

#[test]
fn standard_trait_impls_and_conversions() {
    let pixels = dioxus::html::geometry::PixelsRect::new(
        dioxus::html::geometry::euclid::Point2D::new(12.0, 34.0),
        dioxus::html::geometry::PixelsSize::new(56.0, 78.0),
    );
    assert_eq!(Rect::from(pixels), Rect::new(12.0, 34.0, 56.0, 78.0));

    assert_eq!(
        Rect::new(10.0, 20.0, 30.0, 40.0).translate(Point::new(-4.0, 6.0)),
        Rect::new(6.0, 26.0, 30.0, 40.0)
    );

    assert_eq!(
        ScaleFactor::new(2.0).ratio(ScaleFactor::new(1.0)),
        ScaleFactor::new(2.0)
    );
    assert_eq!(
        ScaleFactor::new(1.0).ratio(ScaleFactor::new(2.0)),
        ScaleFactor::new(0.5)
    );
    let rendered_scale = format!("{}", ScaleFactor::new(1.5));
    assert!(
        rendered_scale.contains("1.5"),
        "expected Display for ScaleFactor(1.5) to contain \"1.5\", got {rendered_scale:?}"
    );

    let mut dom = TestDom::new(|| {
        let mut registry = use_hook(ZoneRegistry::<u32>::new);
        let on_drop = use_callback(|_: DropOutcome<u32>| {});
        let reg = use_hook(|| registry.register(ZoneRecord::new(ZoneId::new(42), on_drop)));
        let zone_id: ZoneId = reg.zone_id();
        assert_eq!(zone_id, ZoneId::new(42));
        rsx! {}
    });
    dom.rebuild_in_place();

    fn assert_eq_trait<T: Eq>() {}
    assert_eq_trait::<Selection<u32>>();
    assert_eq_trait::<SelectionOrder<u32>>();

    assert!(SelectionOrder::<u32>::default().is_empty());
    let order: SelectionOrder<u32> = [10, 20, 30].into_iter().collect();
    fn as_slice_ref<T: AsRef<[u32]>>(value: &T) -> &[u32] {
        value.as_ref()
    }
    assert_eq!(as_slice_ref(&order), &[10, 20, 30]);
}

#[test]
fn settle_generations_are_globally_unique_across_local_and_world_providers() {
    #[derive(Clone, Default)]
    struct LocalSlot(Rc<Cell<Option<DndContext<u32>>>>);

    #[derive(Clone, Default)]
    struct WorldSlot(Rc<Cell<Option<DndWorld<u32>>>>);

    #[component]
    fn LocalCapture() -> Element {
        use_context::<LocalSlot>().0.set(Some(use_dnd::<u32>()));
        rsx! {}
    }

    fn local_app() -> Element {
        rsx! {
            DndProvider::<u32> {
                LocalCapture {}
                DragOverlay::<u32> { settle: SettleConfig::default(), "local" }
            }
        }
    }

    fn world_app() -> Element {
        let world = use_dnd_world::<u32>();
        use_context::<WorldSlot>().0.set(Some(world));
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    on_drop: move |_: DropOutcome<u32>| {},
                    "world-zone"
                }
                DragOverlay::<u32> { settle: SettleConfig::default(), "world" }
            }
        }
    }

    let local_slot = LocalSlot::default();
    let mut local_dom = TestDom::new(local_app).with_root_context(local_slot.clone());
    local_dom.rebuild_in_place();
    let mut local_ctx = local_slot.0.get().expect("local DndProvider context");

    let world_slot = WorldSlot::default();
    let mut world_dom = TestDom::new(world_app).with_root_context(world_slot.clone());
    world_dom.rebuild_in_place();
    let world = world_slot.0.get().expect("DndWorld");

    let world_rec = world_dom.in_runtime(|| {
        world.set_bridging(true);
        let rec = world.windows()[0];
        rec.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(400.0, 300.0),
            ScaleFactor::ONE,
        );
        let mut reg = rec.registry;
        reg.set_rect(ZoneId::new(1), Rect::new(0.0, 0.0, 100.0, 100.0));
        rec
    });
    let mut world_ctx = world.context();

    let target_rect = Rect::new(0.0, 0.0, 100.0, 100.0);
    let mut seen = HashSet::new();

    for round in 0..4u32 {
        let g_local = local_dom.in_runtime(|| {
            local_ctx.start(
                round,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            assert!(local_ctx.take_settling(target_rect).is_some());
            let g = local_ctx
                .settle_generation()
                .expect("local settle generation");
            local_ctx.finish_settle();
            g
        });
        assert!(
            seen.insert(g_local),
            "duplicate local SettleGeneration {g_local} on round {round}"
        );

        let g_world = world_dom.in_runtime(|| {
            world_ctx.start(
                round,
                None,
                Point::new(20.0, 20.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            world.begin_from(world_rec.key);
            let landed = world.drop_at_global(GlobalPoint::new(20.0, 20.0));
            assert_eq!(
                landed,
                GlobalDrop::Delivered(ZoneLocation {
                    window: world_rec.key,
                    zone: ZoneId::new(1),
                })
            );
            let g = world_ctx
                .settle_generation()
                .expect("world settle generation");
            assert!(world.finish_settle_from(world_rec.key));
            g
        });
        assert_ne!(g_local, g_world);
        assert!(g_world > g_local);
        assert!(
            seen.insert(g_world),
            "duplicate world SettleGeneration {g_world} on round {round}"
        );

        // Standalone `world.claim_settle` must draw from the same global monotonic
        // `SettleGeneration` counter as local `DndContext::take_settling`.
        world_dom.in_runtime(|| world.claim_settle(world_rec.key));
        let g_after_claim = local_dom.in_runtime(|| {
            local_ctx.start(
                round,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            assert!(local_ctx.take_settling(target_rect).is_some());
            let g = local_ctx
                .settle_generation()
                .expect("post-claim local settle generation");
            local_ctx.finish_settle();
            g
        });
        assert!(
            seen.insert(g_after_claim),
            "duplicate post-claim SettleGeneration {g_after_claim} on round {round}"
        );
        assert!(
            g_after_claim.as_u64() >= g_world.as_u64() + 2,
            "world.claim_settle must advance the same global SettleGeneration counter as \
             DndContext::take_settling (round {round}: before_claim={g_world}, \
             after_claim={g_after_claim})"
        );
    }
}

#[test]
fn draggable_options_debug_distinguishes_default_role_from_suppressed_role() {
    let default_opts = DraggableOptions::<u32>::new(1);
    let suppressed_opts = DraggableOptions::<u32>::new(1).with_role(None);
    let custom_opts = DraggableOptions::<u32>::new(1).with_role("option");

    assert_ne!(default_opts, suppressed_opts);

    let default_dbg = format!("{default_opts:?}");
    let suppressed_dbg = format!("{suppressed_opts:?}");
    let custom_dbg = format!("{custom_opts:?}");

    assert_ne!(
        default_dbg, suppressed_dbg,
        "default role and suppressed role(None) must produce distinct Debug output"
    );
    assert_ne!(default_dbg, custom_dbg);
    assert_ne!(suppressed_dbg, custom_dbg);
}

#[test]
fn release_policy_non_finite_recovery_radius_field_is_sanitized_uniformly() {
    fn app() -> Element {
        let mut policy = ReleasePolicy::<u32>::default();
        policy.recovery_radius = f64::INFINITY;
        rsx! {
            DndProvider::<u32> {
                release: policy,
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    on_drop: move |_: DropOutcome<u32>| {},
                    "zone"
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    sim.place(dom.vdom(), ZoneId::new(1), Rect::new(0.0, 0.0, 50.0, 50.0));
    sim.pick_up(dom.vdom(), 1u32);
    sim.move_to(dom.vdom(), Point::new(500.0, 500.0));
    assert_eq!(
        sim.release(dom.vdom()),
        None,
        "non-finite ReleasePolicy.recovery_radius (INFINITY) must be sanitized to 0.0"
    );

    let candidate = ZoneCandidate::new(ZoneId::new(1), Rect::new(0.0, 0.0, 50.0, 50.0), 0);
    let builder_req = CollisionRequest::new(Point::new(500.0, 500.0), 1u32, vec![candidate])
        .with_max_distance(f64::INFINITY);
    assert!(
        rank_collisions(
            CollisionDetector::BuiltIn(CollisionStrategy::PointerWithin),
            builder_req,
        )
        .is_empty(),
        "CollisionRequest::with_max_distance(INFINITY) must not match a distant zone"
    );

    let mut field_req = CollisionRequest::new(Point::new(500.0, 500.0), 1u32, vec![candidate]);
    field_req.max_distance = f64::INFINITY;
    assert!(
        rank_collisions(
            CollisionDetector::BuiltIn(CollisionStrategy::PointerWithin),
            field_req,
        )
        .is_empty(),
        "direct CollisionRequest.max_distance = INFINITY must not match a distant zone"
    );
}
