//! End-to-end headless integration tests covering ergonomic APIs, collision
//! rules, sortable unification, tree primitives, semantic HTML, headless hooks,
//! actionable context panics, and `DragSim` / `SortSim` workflows.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, simulate_sort, DragSimProbe, SortSimProbe};

fn flush(dom: &mut VirtualDom) {
    for _ in 0..3 {
        rerender(dom);
    }
}

fn open_tag_with<'a>(html: &'a str, tag: &str, marker: &str) -> &'a str {
    let prefix = format!("<{tag}");
    html.split(&prefix)
        .skip(1)
        .filter(|segment| segment.starts_with(' ') || segment.starts_with('>'))
        .filter_map(|segment| segment.split('>').next())
        .find(|attrs| attrs.contains(marker))
        .unwrap_or_else(|| panic!("missing <{tag} ...> containing {marker:?} in:\n{html}"))
}

// ============================================================================
// 1. ID-space safety (`ZoneId`, `DragId`, `WindowKey`, `NodeId`)
// ============================================================================

#[test]
fn id_space_safety_boundaries_and_disjoint_auto_ids() {
    const AUTO_BASE: u64 = 1u64 << 32;

    // ZoneId boundaries and auto space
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

    // DragId boundaries and auto space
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

    // WindowKey boundaries and auto space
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

    // SortableGroupId shares the same explicit u32 / auto >= 2^32 partition
    assert_eq!(
        SortableGroupId::try_new(u32::MAX as u64),
        Some(SortableGroupId::new(u32::MAX))
    );
    assert_eq!(SortableGroupId::try_new(AUTO_BASE), None);
    assert!(SortableGroupId::auto().get() >= AUTO_BASE);

    // NodeId preserves the full u64 range
    assert_eq!(NodeId::new(0).as_u64(), 0);
    assert_eq!(NodeId::new(AUTO_BASE).as_u64(), AUTO_BASE);
    assert_eq!(NodeId::new(u64::MAX).as_u64(), u64::MAX);
    assert_eq!(NodeId::from(u64::MAX), NodeId::new(u64::MAX));
}

// ============================================================================
// 2. `DragOverlay` `render` / `render_snapshot` / `data-settling` / `modifiers`
//    + `DndProvider { on_event }`
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
struct OverlayCard(u32);

#[test]
fn provider_on_event_and_overlay_render_modifiers_settle_without_child_components() {
    #[derive(Clone, Props)]
    struct AppProps {
        events: Rc<RefCell<Vec<DndEvent<OverlayCard>>>>,
        dropped: Rc<RefCell<Vec<DropOutcome<OverlayCard>>>>,
        world_slot: Rc<Cell<Option<DndWorld<OverlayCard>>>>,
    }
    impl PartialEq for AppProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.events, &other.events)
                && Rc::ptr_eq(&self.dropped, &other.dropped)
                && Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn app(props: AppProps) -> Element {
        // Provide a world and window geometry at the root so `KeepInsideWindow`
        // has a deterministic viewport and the test can seed `source_rect`
        // without mounting any extra child component for the ghost or monitor.
        let world = use_dnd_world::<OverlayCard>();
        let _geom = use_context_provider(|| {
            let geom = WindowGeometry::new();
            geom.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(400.0, 300.0),
                ScaleFactor::ONE,
            );
            geom
        });
        props.world_slot.set(Some(world));
        let events = props.events.clone();
        let dropped = props.dropped.clone();

        rsx! {
            DndProvider::<OverlayCard> {
                on_event: move |evt: DndEvent<OverlayCard>| {
                    events.borrow_mut().push(evt);
                },
                DragSimProbe::<OverlayCard> {}
                DropZone::<OverlayCard> {
                    label: "Target",
                    on_drop: move |outcome: DropOutcome<OverlayCard>| {
                        dropped.borrow_mut().push(outcome);
                    },
                    "Target"
                }
                DragOverlay::<OverlayCard> {
                    settle: SettleConfig::default(),
                    modifiers: vec![
                        DragModifier::RestrictToAxis(Axis::Horizontal),
                        DragModifier::KeepInsideWindow,
                    ],
                    class: "drag-ghost",
                    render: move |payload: OverlayCard| {
                        rsx! { span { "rendered-card-{payload.0}" } }
                    },
                }
            }
        }
    }

    let events = Rc::new(RefCell::new(Vec::new()));
    let dropped = Rc::new(RefCell::new(Vec::new()));
    let world_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        AppProps {
            events: events.clone(),
            dropped: dropped.clone(),
            world_slot: world_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    // Idle: no overlay and no data-settling attribute.
    let idle_html = dioxus_ssr::render(&dom);
    assert!(!idle_html.contains("rendered-card-"), "{idle_html}");
    assert!(!idle_html.contains("data-settling"), "{idle_html}");

    let world = world_slot.get().expect("world mounted");
    let mut sim = drag_sim::<OverlayCard>();
    let target = sim.place_by_label(&dom, "Target", Rect::new(50.0, 80.0, 200.0, 100.0));

    sim.pick_up_from(&dom, OverlayCard(42), Some(ZoneId::new(1)));
    dom.in_runtime(|| {
        world
            .context()
            .set_source_rect(Some(Rect::new(20.0, 125.0, 80.0, 32.0)));
    });
    flush(&mut dom);

    // Move beyond the right viewport edge and far below origin Y:
    // RestrictToAxis(Horizontal) locks Y to source_rect.origin().y (125),
    // KeepInsideWindow clamps X to 400 - 80 = 320.
    sim.move_to(&dom, Point::new(450.0, 260.0));
    flush(&mut dom);
    let clamped_html = dioxus_ssr::render(&dom);
    assert!(
        clamped_html.contains("rendered-card-42"),
        "overlay render callback must render payload: {clamped_html}"
    );
    let ghost_tag = open_tag_with(&clamped_html, "div", r#"class="drag-ghost""#);
    assert!(
        ghost_tag.contains("left: 320px; top: 125px;"),
        "modifiers must clamp X inside window (320) and lock Y to source_rect.origin().y (125): <div {ghost_tag}>"
    );
    assert!(
        !ghost_tag.contains("data-settling"),
        "data-settling must be absent while dragging: <div {ghost_tag}>"
    );

    // Move into target zone; Y stays locked to 125px, X tracks pointer at 150px.
    sim.move_to(&dom, Point::new(150.0, 130.0));
    flush(&mut dom);
    let over_html = dioxus_ssr::render(&dom);
    let over_ghost_tag = open_tag_with(&over_html, "div", r#"class="drag-ghost""#);
    assert!(
        over_ghost_tag.contains("left: 150px; top: 125px;"),
        "overlay must track X along horizontal axis while locking Y to 125: <div {over_ghost_tag}>"
    );
    assert!(
        !over_ghost_tag.contains("data-settling"),
        "{over_ghost_tag}"
    );

    // Release on target: enters settle phase, fires on_event lifecycle, emits data-settling="true".
    assert_eq!(sim.release(&dom), Some(target));
    flush(&mut dom);

    let settling_html = dioxus_ssr::render(&dom);
    assert!(
        settling_html.contains("rendered-card-42"),
        "overlay render callback must stay rendered while settling: {settling_html}"
    );
    let settle_ghost_tag = open_tag_with(&settling_html, "div", r#"class="drag-ghost""#);
    assert!(
        settle_ghost_tag.contains(r#"data-settling="true""#),
        "overlay must emit data-settling=\"true\" during settle: <div {settle_ghost_tag}>"
    );

    let recorded_events = events.borrow();
    assert!(
        recorded_events
            .iter()
            .any(|e| matches!(e, DndEvent::Started(s) if s.payload == OverlayCard(42))),
        "on_event must observe Started: {recorded_events:?}"
    );
    assert!(
        recorded_events
            .iter()
            .any(|e| matches!(e, DndEvent::Moved(s) if s.pointer == Point::new(150.0, 130.0))),
        "on_event must observe Moved: {recorded_events:?}"
    );
    assert!(
        recorded_events.iter().any(|e| matches!(
            e,
            DndEvent::TargetChanged {
                previous: None,
                current: Some(z),
                ..
            } if *z == target
        )),
        "on_event must observe TargetChanged: {recorded_events:?}"
    );
    assert!(
        recorded_events.iter().any(|e| matches!(
            e,
            DndEvent::Dropped(r) if r.outcome.payload == OverlayCard(42) && r.outcome.to == target
        )),
        "on_event must observe Dropped: {recorded_events:?}"
    );
    drop(recorded_events);

    assert_eq!(dropped.borrow().len(), 1);
    assert_eq!(dropped.borrow()[0].payload, OverlayCard(42));
    assert_eq!(dropped.borrow()[0].to, target);
    assert_eq!(sim.completions(&dom), vec![DragCompletion::Dropped]);

    // Finish settle and confirm overlay unmounts cleanly.
    let key = sim.window_key().expect("joined window key");
    assert!(dom.in_runtime(|| world.finish_settle_from(key)));
    flush(&mut dom);
    let done_html = dioxus_ssr::render(&dom);
    assert!(!done_html.contains("rendered-card-42"), "{done_html}");
    assert!(!done_html.contains("data-settling"), "{done_html}");
}

#[derive(Debug, Clone, PartialEq)]
struct SnapshotCard(u32);

#[test]
fn overlay_render_snapshot_stays_populated_while_settling() {
    fn app() -> Element {
        rsx! {
            DndProvider::<SnapshotCard> {
                DragSimProbe::<SnapshotCard> {}
                DropZone::<SnapshotCard> {
                    label: "Landing",
                    on_drop: move |_| {},
                    "Landing"
                }
                DragOverlay::<SnapshotCard> {
                    settle: SettleConfig::default(),
                    class: "snapshot-ghost",
                    render_snapshot: move |snap: DragSnapshot<SnapshotCard>| {
                        let source = snap.source.map_or(0, ZoneId::as_u64);
                        rsx! { span { "snap-{snap.payload.0}-src-{source}" } }
                    },
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<SnapshotCard>();
    let landing = sim.place_by_label(&dom, "Landing", Rect::new(0.0, 0.0, 120.0, 60.0));

    sim.pick_up_from(&dom, SnapshotCard(77), Some(ZoneId::new(9)));
    sim.move_to(&dom, Point::new(60.0, 30.0));
    flush(&mut dom);

    let drag_html = dioxus_ssr::render(&dom);
    assert!(drag_html.contains("snap-77-src-9"), "{drag_html}");
    let drag_tag = open_tag_with(&drag_html, "div", r#"class="snapshot-ghost""#);
    assert!(!drag_tag.contains("data-settling"), "{drag_tag}");

    assert_eq!(sim.release(&dom), Some(landing));
    flush(&mut dom);

    let settle_html = dioxus_ssr::render(&dom);
    assert!(
        settle_html.contains("snap-77-src-9"),
        "render_snapshot must stay populated while settling: {settle_html}"
    );
    let settle_tag = open_tag_with(&settle_html, "div", r#"class="snapshot-ghost""#);
    assert!(
        settle_tag.contains(r#"data-settling="true""#),
        "render_snapshot overlay must emit data-settling=\"true\" during settle: <div {settle_tag}>"
    );
}

// ============================================================================
// 3. Collision `priority`, `CollisionDetector::FirstMatch`, and `data-rejected`
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
struct PriorityPayload(u8);

#[test]
fn collision_priority_beats_mount_order_under_pointer_within_and_rect_intersection() {
    #[derive(Clone, Props)]
    struct PriorityProps {
        strategy: CollisionStrategy,
        drops: Rc<RefCell<Vec<&'static str>>>,
        world_slot: Rc<Cell<Option<DndWorld<PriorityPayload>>>>,
    }
    impl PartialEq for PriorityProps {
        fn eq(&self, other: &Self) -> bool {
            self.strategy == other.strategy
                && Rc::ptr_eq(&self.drops, &other.drops)
                && Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn app(props: PriorityProps) -> Element {
        let world = use_dnd_world::<PriorityPayload>();
        props.world_slot.set(Some(world));
        let drops_header = props.drops.clone();
        let drops_canvas = props.drops.clone();
        rsx! {
            DndProvider::<PriorityPayload> {
                release: ReleasePolicy::strategy(props.strategy).with_recovery_radius(0.0),
                DragSimProbe::<PriorityPayload> {}
                // Mounted EARLIER, smaller area, higher priority (10).
                DropZone::<PriorityPayload> {
                    label: "FloatingHeader",
                    priority: 10,
                    on_drop: move |_| drops_header.borrow_mut().push("header"),
                    "Floating Header"
                }
                // Mounted LATER, full-bleed canvas, default priority (0).
                DropZone::<PriorityPayload> {
                    label: "FullBleedCanvas",
                    priority: 0,
                    on_drop: move |_| drops_canvas.borrow_mut().push("canvas"),
                    "Canvas"
                }
            }
        }
    }

    // 1. PointerWithin: higher-priority earlier-mounted header beats later-mounted canvas.
    {
        let drops = Rc::new(RefCell::new(Vec::new()));
        let world_slot = Rc::new(Cell::new(None));
        let mut dom = VirtualDom::new_with_props(
            app,
            PriorityProps {
                strategy: CollisionStrategy::PointerWithin,
                drops: drops.clone(),
                world_slot,
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<PriorityPayload>();
        let header = sim.place_by_label(&dom, "FloatingHeader", Rect::new(0.0, 0.0, 200.0, 60.0));
        let canvas = sim.place_by_label(&dom, "FullBleedCanvas", Rect::new(0.0, 0.0, 500.0, 500.0));

        sim.pick_up(&dom, PriorityPayload(1));
        sim.move_to(&dom, Point::new(50.0, 30.0));
        assert_eq!(
            sim.over(&dom),
            Some(header),
            "priority 10 header must win PointerWithin overlap"
        );
        assert_eq!(sim.release(&dom), Some(header));

        // Outside the header, canvas still wins normally.
        sim.pick_up(&dom, PriorityPayload(2));
        sim.move_to(&dom, Point::new(50.0, 200.0));
        assert_eq!(sim.over(&dom), Some(canvas));
        assert_eq!(sim.release(&dom), Some(canvas));
        assert_eq!(*drops.borrow(), vec!["header", "canvas"]);
    }

    // 2. RectIntersection: higher-priority header beats later-mounted canvas even when
    //    canvas has 10x greater intersection area with `active_rect`.
    {
        let drops = Rc::new(RefCell::new(Vec::new()));
        let world_slot = Rc::new(Cell::new(None));
        let mut dom = VirtualDom::new_with_props(
            app,
            PriorityProps {
                strategy: CollisionStrategy::RectIntersection,
                drops: drops.clone(),
                world_slot: world_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let world = world_slot.get().expect("world mounted");
        let mut sim = drag_sim::<PriorityPayload>();
        let header = sim.place_by_label(&dom, "FloatingHeader", Rect::new(0.0, 0.0, 200.0, 60.0));
        let _canvas =
            sim.place_by_label(&dom, "FullBleedCanvas", Rect::new(0.0, 0.0, 500.0, 500.0));

        sim.pick_up(&dom, PriorityPayload(3));
        dom.in_runtime(|| {
            world
                .context()
                .set_source_rect(Some(Rect::new(0.0, 0.0, 100.0, 100.0)));
        });
        // active_rect = (50, 50, 100, 100): overlaps header by 100x10=1000 sq px
        // and canvas by 100x100=10000 sq px; priority 10 header must still win.
        sim.move_to(&dom, Point::new(50.0, 50.0));
        assert_eq!(
            sim.over(&dom),
            Some(header),
            "priority 10 header must win RectIntersection despite smaller overlap area"
        );
        assert_eq!(sim.release(&dom), Some(header));
        assert_eq!(*drops.borrow(), vec!["header"]);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct FirstMatchPayload(u32);

#[test]
fn first_match_hits_pointer_within_falls_back_to_closest_corners_and_skips_rejecting_zone() {
    #[derive(Clone, Props)]
    struct Props {
        drops: Rc<RefCell<Vec<&'static str>>>,
        world_slot: Rc<Cell<Option<DndWorld<FirstMatchPayload>>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.drops, &other.drops) && Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn app(props: Props) -> Element {
        let world = use_dnd_world::<FirstMatchPayload>();
        props.world_slot.set(Some(world));
        let drops_r = props.drops.clone();
        let drops_b = props.drops.clone();
        let drops_a = props.drops.clone();
        let policy = ReleasePolicy::first_match([
            CollisionStrategy::PointerWithin,
            CollisionStrategy::ClosestCorners,
        ])
        .with_recovery_radius(0.0);
        assert!(matches!(
            policy.collision,
            CollisionDetector::FirstMatch(ref list)
                if list.as_slice() == [CollisionStrategy::PointerWithin, CollisionStrategy::ClosestCorners]
        ));

        rsx! {
            DndProvider::<FirstMatchPayload> {
                release: policy,
                DragSimProbe::<FirstMatchPayload> {}
                DropZone::<FirstMatchPayload> {
                    label: "RejectZone",
                    id: ZoneId::new(10),
                    class: "zone-reject",
                    accepts: move |p: FirstMatchPayload| p.0 >= 100,
                    on_drop: move |_| drops_r.borrow_mut().push("reject"),
                    "Reject"
                }
                DropZone::<FirstMatchPayload> {
                    label: "FallbackZone",
                    id: ZoneId::new(20),
                    class: "zone-fallback",
                    on_drop: move |_| drops_b.borrow_mut().push("fallback"),
                    "Fallback"
                }
                DropZone::<FirstMatchPayload> {
                    label: "DirectZone",
                    id: ZoneId::new(30),
                    class: "zone-direct",
                    on_drop: move |_| drops_a.borrow_mut().push("direct"),
                    "Direct"
                }
            }
        }
    }

    let drops = Rc::new(RefCell::new(Vec::new()));
    let world_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        Props {
            drops: drops.clone(),
            world_slot: world_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let world = world_slot.get().expect("world mounted");
    let mut sim = drag_sim::<FirstMatchPayload>();
    let _reject = sim.place_by_label(&dom, "RejectZone", Rect::new(0.0, 0.0, 80.0, 80.0));
    let fallback = sim.place_by_label(&dom, "FallbackZone", Rect::new(100.0, 0.0, 80.0, 80.0));
    let direct = sim.place_by_label(&dom, "DirectZone", Rect::new(300.0, 0.0, 80.0, 80.0));

    let set_active_shape = || {
        dom.in_runtime(|| {
            world
                .context()
                .set_source_rect(Some(Rect::new(0.0, 0.0, 80.0, 60.0)));
        });
    };

    // Case 1: Pointer inside DirectZone -> PointerWithin hits immediately.
    sim.pick_up(&dom, FirstMatchPayload(1));
    set_active_shape();
    sim.move_to(&dom, Point::new(310.0, 20.0));
    assert_eq!(sim.over(&dom), Some(direct));
    assert_eq!(sim.release(&dom), Some(direct));

    // Case 2: Pointer outside all zones at (90, 20), active_rect (90..170, 20..80)
    // overlaps FallbackZone -> PointerWithin misses and ClosestCorners catches FallbackZone.
    sim.pick_up(&dom, FirstMatchPayload(1));
    set_active_shape();
    sim.move_to(&dom, Point::new(90.0, 20.0));
    assert_eq!(sim.over(&dom), Some(fallback));
    assert_eq!(sim.release(&dom), Some(fallback));

    // Case 3: Pointer INSIDE RejectZone at (60, 20) while active_rect (60..140, 20..80)
    // overlaps FallbackZone -> PointerWithin skips rejecting RejectZone and falls through
    // to accepting FallbackZone via ClosestCorners!
    sim.pick_up(&dom, FirstMatchPayload(1));
    set_active_shape();
    sim.move_to(&dom, Point::new(60.0, 20.0));
    flush(&mut dom);
    assert_eq!(
        sim.over(&dom),
        Some(fallback),
        "FirstMatch must skip rejecting PointerWithin zone and fall through to ClosestCorners"
    );
    let html = dioxus_ssr::render(&dom);
    let reject_tag = open_tag_with(&html, "div", r#"class="zone-reject""#);
    let fallback_tag = open_tag_with(&html, "div", r#"class="zone-fallback""#);
    assert!(
        reject_tag.contains(r#"data-rejected="true""#),
        "rejecting zone under pointer must emit data-rejected=\"true\": <div {reject_tag}>"
    );
    assert!(
        fallback_tag.contains(r#"data-over="true""#) && !fallback_tag.contains("data-rejected"),
        "fallback accepting zone must emit data-over=\"true\": <div {fallback_tag}>"
    );
    assert_eq!(sim.release(&dom), Some(fallback));

    assert_eq!(*drops.borrow(), vec!["direct", "fallback", "fallback"]);
}

#[derive(Debug, Clone, PartialEq)]
struct RejectPayload(u32);

#[test]
fn drop_zone_data_rejected_present_only_while_hovered_by_rejecting_drag() {
    fn app() -> Element {
        rsx! {
            DndProvider::<RejectPayload> {
                DragSimProbe::<RejectPayload> {}
                DropZone::<RejectPayload> {
                    label: "Accepting",
                    class: "zone-accept",
                    accepts: move |p: RejectPayload| p.0 > 0,
                    on_drop: move |_| {},
                    "Accepting"
                }
                DropZone::<RejectPayload> {
                    label: "Rejecting",
                    class: "zone-reject",
                    accepts: move |p: RejectPayload| p.0 >= 100,
                    on_drop: move |_| {},
                    "Rejecting"
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<RejectPayload>();
    let _accepting = sim.place_by_label(&dom, "Accepting", Rect::new(0.0, 0.0, 100.0, 80.0));
    let _rejecting = sim.place_by_label(&dom, "Rejecting", Rect::new(150.0, 0.0, 100.0, 80.0));

    // Idle: absent on both zones.
    let idle = dioxus_ssr::render(&dom);
    assert!(!idle.contains("data-rejected"), "{idle}");

    // Dragging over empty space: still absent on both zones; accepting is active.
    sim.pick_up(&dom, RejectPayload(10));
    sim.move_to(&dom, Point::new(400.0, 400.0));
    flush(&mut dom);
    let outside = dioxus_ssr::render(&dom);
    assert!(
        !outside.contains("data-rejected"),
        "data-rejected must be absent when pointer is outside rejecting zone: {outside}"
    );
    assert!(
        open_tag_with(&outside, "div", r#"class="zone-accept""#).contains(r#"data-active="true""#)
    );

    // Move over rejecting zone: emits data-rejected="true" ONLY on rejecting zone.
    sim.move_to(&dom, Point::new(200.0, 40.0));
    flush(&mut dom);
    let over_reject = dioxus_ssr::render(&dom);
    let rej_tag = open_tag_with(&over_reject, "div", r#"class="zone-reject""#);
    let acc_tag = open_tag_with(&over_reject, "div", r#"class="zone-accept""#);
    assert!(
        rej_tag.contains(r#"data-rejected="true""#)
            && !rej_tag.contains("data-over")
            && !rej_tag.contains("data-active"),
        "rejecting zone must emit data-rejected=\"true\" while hovered: <div {rej_tag}>"
    );
    assert!(
        !acc_tag.contains("data-rejected"),
        "accepting zone must never emit data-rejected: <div {acc_tag}>"
    );

    // Leave rejecting zone onto accepting zone: data-rejected disappears completely (never ="false").
    sim.move_to(&dom, Point::new(50.0, 40.0));
    flush(&mut dom);
    let over_accept = dioxus_ssr::render(&dom);
    assert!(
        !over_accept.contains("data-rejected"),
        "data-rejected must be omitted after leaving rejecting zone: {over_accept}"
    );
    let acc_over = open_tag_with(&over_accept, "div", r#"class="zone-accept""#);
    assert!(
        acc_over.contains(r#"data-active="true""#) && acc_over.contains(r#"data-over="true""#),
        "<div {acc_over}>"
    );

    sim.cancel(&dom);
    flush(&mut dom);
    let after_cancel = dioxus_ssr::render(&dom);
    assert!(!after_cancel.contains("data-rejected"), "{after_cancel}");
}

// ============================================================================
// 4. Sortable Unification
// ============================================================================

#[test]
fn sortable_item_single_dom_element_state_attrs_and_wip_cap_rejection() {
    const OPEN: SortableGroupId = SortableGroupId::new(1);
    const CAPPED: SortableGroupId = SortableGroupId::new(2);

    #[derive(Clone, Props)]
    struct Props {
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureDnd(dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>) -> Element {
        dnd_slot.set(Some(use_sortable_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: Props) -> Element {
        rsx! {
            SortableProvider::<u32> {
                CaptureDnd { dnd_slot: props.dnd_slot }
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: OPEN,
                    label: "Open",
                    class: "group-open",
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, label: "Item 1", class: "item-1", span { "One" } }
                    SortableItem::<u32> { id: 2, position: 1, label: "Item 2", class: "item-2", span { "Two" } }
                    SortableItem::<u32> { id: 3, position: 2, label: "Item 3", class: "item-3", span { "Three" } }
                }
                SortableGroup::<u32> {
                    id: CAPPED,
                    label: "Capped",
                    class: "group-capped",
                    // WIP-capped: rejects incoming items from other groups.
                    accepts: move |p: SortablePayload<u32>| p.group == CAPPED,
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 4, position: 0, label: "Item 4", class: "item-4", span { "Four" } }
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        Props {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    // Assert SortableItem renders 1 single DOM element (not 3 nested wrapper divs):
    // 2 groups + 4 items = 6 total <div>s; inside `group-open` there are exactly 3 <div>s.
    let idle_html = dioxus_ssr::render(&dom);
    assert_eq!(
        idle_html.matches("<div").count(),
        6,
        "2 SortableGroups + 4 SortableItems must render exactly 6 <div>s: {idle_html}"
    );
    let open_start = idle_html
        .find(r#"class="group-open""#)
        .expect("open group rendered");
    let open_inner = idle_html[open_start..]
        .split("</div></div>")
        .next()
        .expect("open group closing boundary");
    assert_eq!(
        open_inner.matches("<div").count(),
        3,
        "3 SortableItems inside SortableGroup must render exactly 3 <div>s: {open_inner}"
    );

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let open_zone = sim.place_by_label(&dom, "Open", Rect::new(0.0, 0.0, 160.0, 200.0));
    let _item1 = sim.place_by_label(&dom, "Item 1", Rect::new(10.0, 10.0, 140.0, 40.0));
    let _item2 = sim.place_by_label(&dom, "Item 2", Rect::new(10.0, 60.0, 140.0, 40.0));
    let _item3 = sim.place_by_label(&dom, "Item 3", Rect::new(10.0, 110.0, 140.0, 40.0));
    let _capped = sim.place_by_label(&dom, "Capped", Rect::new(200.0, 0.0, 160.0, 200.0));
    let _item4 = sim.place_by_label(&dom, "Item 4", Rect::new(210.0, 10.0, 140.0, 40.0));

    // Verify `data-dragging="true"` renders on Item 1's single element when Item 1 is dragged.
    let mut dnd = dnd_slot.get().expect("sortable dnd mounted");
    dom.in_runtime(|| {
        dnd.start(
            SortablePayload::new(OPEN, 1, 0),
            Some(open_zone),
            Point::new(80.0, 25.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
    });
    flush(&mut dom);
    let dragging_html = dioxus_ssr::render(&dom);
    let item1_tag = open_tag_with(&dragging_html, "div", r#"class="item-1""#);
    assert!(
        item1_tag.contains(r#"data-sortable-item="true""#)
            && item1_tag.contains(r#"data-dragging="true""#),
        "dragged SortableItem must carry data-sortable-item and data-dragging on its single element: <div {item1_tag}>"
    );
    dom.in_runtime(|| dnd.cancel());
    flush(&mut dom);

    // Drag Item 1 over top edge of Item 2 -> verify active/over/edge attrs on Item 2's single element.
    sim.pick_up_from(&dom, SortablePayload::new(OPEN, 1, 0), Some(open_zone));
    sim.move_to(&dom, Point::new(80.0, 65.0));
    flush(&mut dom);

    let hover_open_html = dioxus_ssr::render(&dom);
    let item2_tag = open_tag_with(&hover_open_html, "div", r#"class="item-2""#);
    for expected in [
        r#"data-sortable-item="true""#,
        r#"data-active="true""#,
        r#"data-over="true""#,
        r#"data-edge="top""#,
    ] {
        assert!(
            item2_tag.contains(expected),
            "hovered SortableItem missing `{expected}`: <div {item2_tag}>"
        );
    }

    // Hover over Item 4 inside WIP-capped group -> BOTH Capped group AND Item 4 emit data-rejected="true"!
    sim.move_to(&dom, Point::new(280.0, 25.0));
    flush(&mut dom);

    let hover_capped_html = dioxus_ssr::render(&dom);
    let capped_group_tag = open_tag_with(&hover_capped_html, "div", r#"class="group-capped""#);
    let item4_tag = open_tag_with(&hover_capped_html, "div", r#"class="item-4""#);
    assert!(
        capped_group_tag.contains(r#"data-rejected="true""#)
            && !capped_group_tag.contains("data-over"),
        "WIP-capped SortableGroup must emit data-rejected=\"true\": <div {capped_group_tag}>"
    );
    assert!(
        item4_tag.contains(r#"data-sortable-item="true""#)
            && item4_tag.contains(r#"data-rejected="true""#)
            && !item4_tag.contains("data-over"),
        "SortableItem inside WIP-capped group must emit data-rejected=\"true\": <div {item4_tag}>"
    );

    // Move away -> data-rejected clears from both group and item.
    sim.move_to(&dom, Point::new(500.0, 500.0));
    flush(&mut dom);
    let cleared = dioxus_ssr::render(&dom);
    assert!(!cleared.contains("data-rejected"), "{cleared}");
    sim.cancel(&dom);
}

#[test]
fn sortable_item_auto_settle_slot_hides_landing_item_without_manual_wrapper() {
    const GROUP: SortableGroupId = SortableGroupId::new(10);

    #[derive(Clone, Props)]
    struct Props {
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureSortableDnd(dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>) -> Element {
        dnd_slot.set(Some(use_sortable_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: Props) -> Element {
        let mut items = use_signal(|| vec![1u32, 2, 3]);
        rsx! {
            SortableProvider::<u32> {
                CaptureSortableDnd { dnd_slot: props.dnd_slot }
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "Tasks",
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        apply_reorder(&mut items.write(), &ev);
                    },
                    for (pos, id) in items.read().iter().copied().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("Task {id}"),
                            class: "task-{id}",
                            span { "Task {id}" }
                        }
                    }
                }
                SortableOverlay::<u32> {
                    settle: SettleConfig::default(),
                    class: "sortable-ghost",
                    render: move |p: SortablePayload<u32>| rsx! { span { "ghost-task-{p.item}" } },
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        Props {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let _group = sim.place_by_label(&dom, "Tasks", Rect::new(0.0, 0.0, 200.0, 180.0));
    let _t1 = sim.place_by_label(&dom, "Task 1", Rect::new(0.0, 0.0, 200.0, 40.0));
    let _t2 = sim.place_by_label(&dom, "Task 2", Rect::new(0.0, 48.0, 200.0, 40.0));
    let t3 = sim.place_by_label(&dom, "Task 3", Rect::new(0.0, 96.0, 200.0, 40.0));

    // Drag Task 1 onto lower half of Task 3 and release -> enters settle phase automatically.
    sim.pick_up(&dom, SortablePayload::new(GROUP, 1, 0));
    sim.move_to(&dom, Point::new(100.0, 130.0));
    assert_eq!(sim.release(&dom), Some(t3));
    flush(&mut dom);

    // Auto-SettleSlot must hide landing Task 1 with data-settling="true" and visibility: hidden,
    // without any manual SettleSlot wrapper, while keeping siblings visible.
    let settling_html = dioxus_ssr::render(&dom);
    assert!(
        settling_html.contains("ghost-task-1"),
        "SortableOverlay must stay mounted while settling: {settling_html}"
    );
    let task1_tag = open_tag_with(&settling_html, "div", r#"class="task-1""#);
    assert!(
        task1_tag.contains(r#"data-settling="true""#) && task1_tag.contains("visibility: hidden;"),
        "landing SortableItem must hide via auto-SettleSlot during settle: <div {task1_tag}>"
    );
    for sibling in [r#"class="task-2""#, r#"class="task-3""#] {
        let sib_tag = open_tag_with(&settling_html, "div", sibling);
        assert!(
            !sib_tag.contains("data-settling") && !sib_tag.contains("visibility: hidden"),
            "non-landing sibling {sibling} must stay visible without style churn: <div {sib_tag}>"
        );
    }

    // Order in DOM already reflects `[2, 3, 1]`.
    let pos2 = settling_html.find("Task 2").expect("Task 2 rendered");
    let pos3 = settling_html.find("Task 3").expect("Task 3 rendered");
    let pos1 = settling_html.find("Task 1").expect("Task 1 rendered");
    assert!(pos2 < pos3 && pos3 < pos1, "{settling_html}");

    // Finishing settle reveals Task 1 and unmounts the ghost.
    let mut dnd = dnd_slot.get().expect("sortable dnd context");
    dom.in_runtime(|| dnd.finish_settle());
    flush(&mut dom);

    let done_html = dioxus_ssr::render(&dom);
    assert!(!done_html.contains("data-settling"), "{done_html}");
    assert!(!done_html.contains("visibility: hidden;"), "{done_html}");
    assert!(!done_html.contains("ghost-task-1"), "{done_html}");
}

#[test]
fn sortable_overlay_provider_live_region_on_event_and_use_sortable_dnd_end_to_end() {
    const GROUP: SortableGroupId = SortableGroupId::new(20);

    #[derive(Clone, Props)]
    struct Props {
        events: Rc<RefCell<Vec<&'static str>>>,
        observed_active_item: Rc<Cell<Option<u32>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.events, &other.events)
                && Rc::ptr_eq(&self.observed_active_item, &other.observed_active_item)
        }
    }

    #[component]
    fn SortableStateProbe(observed_active_item: Rc<Cell<Option<u32>>>) -> Element {
        // Notice: `use_sortable_dnd::<u32>()` without naming `SortablePayload`.
        let dnd = use_sortable_dnd::<u32>();
        observed_active_item.set(dnd.payload().map(|p| p.item));
        rsx! {}
    }

    fn app(props: Props) -> Element {
        let events = props.events.clone();
        rsx! {
            SortableProvider::<u32> {
                live_region: true,
                on_event: move |evt| {
                    let kind = match evt {
                        DndEvent::Started(_) => "started",
                        DndEvent::Moved(_) => "moved",
                        DndEvent::TargetChanged { .. } => "target_changed",
                        DndEvent::Dropped(_) => "dropped",
                        DndEvent::Cancelled { .. } => "cancelled",
                        _ => "other",
                    };
                    events.borrow_mut().push(kind);
                },
                SortableStateProbe { observed_active_item: props.observed_active_item }
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "Queue",
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 10, position: 0, label: "First", span { "First" } }
                    SortableItem::<u32> { id: 20, position: 1, label: "Second", span { "Second" } }
                }
                // `SortableOverlay::<u32>` avoids `DragOverlay::<SortablePayload<u32>>`.
                SortableOverlay::<u32> {
                    render: move |p: SortablePayload<u32>| rsx! { span { "ov-card-{p.item}" } },
                }
            }
        }
    }

    let events = Rc::new(RefCell::new(Vec::new()));
    let observed_active_item = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        Props {
            events: events.clone(),
            observed_active_item: observed_active_item.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    // `live_region: true` automatically mounts one `role="status"` live region.
    let idle_html = dioxus_ssr::render(&dom);
    assert_eq!(
        idle_html.matches(r#"role="status""#).count(),
        1,
        "SortableProvider {{ live_region: true }} must mount one live region: {idle_html}"
    );
    assert_eq!(observed_active_item.get(), None);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let _layout = sim.auto_layout_vertical(&dom, Size::new(180.0, 40.0), 8.0);
    let second_zone = sim.zone_by_label(&dom, "Second").expect("Second zone");

    // Pointer drag: SortableOverlay renders ghost, use_sortable_dnd observes item, on_event observes lifecycle.
    sim.pick_up(&dom, SortablePayload::new(GROUP, 10, 0));
    // Item zones are laid out at y = 0 (group), 48 (First), 96 (Second).
    sim.move_to(&dom, Point::new(90.0, 116.0));
    flush(&mut dom);

    assert_eq!(observed_active_item.get(), Some(10));
    let dragging_html = dioxus_ssr::render(&dom);
    assert!(
        dragging_html.contains("ov-card-10"),
        "SortableOverlay render must show active item: {dragging_html}"
    );
    assert_eq!(sim.release(&dom), Some(second_zone));
    flush(&mut dom);

    assert_eq!(observed_active_item.get(), None);
    let recorded = events.borrow();
    assert!(recorded.contains(&"started"), "{recorded:?}");
    assert!(recorded.contains(&"moved"), "{recorded:?}");
    assert!(recorded.contains(&"target_changed"), "{recorded:?}");
    assert!(recorded.contains(&"dropped"), "{recorded:?}");
    drop(recorded);

    // Keyboard drag announcement flows into the auto-mounted live region.
    sim.pick_up_keyboard_labeled(
        &dom,
        SortablePayload::new(GROUP, 10, 0),
        None,
        Some("First"),
    );
    flush(&mut dom);
    let announced_html = dioxus_ssr::render(&dom);
    assert!(
        announced_html.contains("Picked up First."),
        "live_region must render keyboard announcements: {announced_html}"
    );
    sim.cancel_keyboard(&dom);

    // Also verify standalone `SortableLiveRegion::<u32>` (without naming `SortablePayload`)
    // when `live_region` is left at its default (`false`).
    fn explicit_live_region_app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                SortableLiveRegion::<u32> {}
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "Solo",
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, label: "Card", "Card" }
                }
            }
        }
    }

    let mut lr_dom = VirtualDom::new(explicit_live_region_app);
    lr_dom.rebuild_in_place();
    flush(&mut lr_dom);
    let mut lr_sim = drag_sim::<SortablePayload<u32>>();
    lr_sim.pick_up_keyboard_labeled(
        &lr_dom,
        SortablePayload::new(GROUP, 1, 0),
        None,
        Some("Card"),
    );
    flush(&mut lr_dom);
    let lr_html = dioxus_ssr::render(&lr_dom);
    assert_eq!(lr_html.matches(r#"role="status""#).count(), 1, "{lr_html}");
    assert!(lr_html.contains("Picked up Card."), "{lr_html}");
    lr_sim.cancel_keyboard(&lr_dom);
}

#[test]
fn sortable_group_live_preview_translates_displaced_siblings() {
    const GROUP: SortableGroupId = SortableGroupId::new(30);

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "PreviewList",
                    live_preview: true,
                    transition: Duration::from_millis(180),
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, label: "Row 1", class: "pv-1", span { "1" } }
                    SortableItem::<u32> { id: 2, position: 1, label: "Row 2", class: "pv-2", span { "2" } }
                    SortableItem::<u32> { id: 3, position: 2, label: "Row 3", class: "pv-3", span { "3" } }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let idle_html = dioxus_ssr::render(&dom);
    assert!(
        !idle_html.contains("translate3d") && !idle_html.contains(r#"data-dnd-motion="true""#),
        "idle items must not emit live_preview styles: {idle_html}"
    );

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let group_zone = sim.place_by_label(&dom, "PreviewList", Rect::new(0.0, 0.0, 200.0, 180.0));
    let _r1 = sim.place_by_label(&dom, "Row 1", Rect::new(0.0, 0.0, 200.0, 40.0));
    let _r2 = sim.place_by_label(&dom, "Row 2", Rect::new(0.0, 44.0, 200.0, 40.0));
    let _r3 = sim.place_by_label(&dom, "Row 3", Rect::new(0.0, 88.0, 200.0, 40.0));

    // Drag Row 1 over bottom half of Row 3 -> Row 2 and Row 3 shift up by -44px.
    sim.pick_up_from(&dom, SortablePayload::new(GROUP, 1, 0), Some(group_zone));
    sim.move_to(&dom, Point::new(100.0, 120.0));
    flush(&mut dom);

    let active_html = dioxus_ssr::render(&dom);
    let tag1 = open_tag_with(&active_html, "div", r#"class="pv-1""#);
    let tag2 = open_tag_with(&active_html, "div", r#"class="pv-2""#);
    let tag3 = open_tag_with(&active_html, "div", r#"class="pv-3""#);
    assert!(
        !tag1.contains("translate3d") && !tag1.contains("data-dnd-motion"),
        "dragged item must not displace itself: <div {tag1}>"
    );
    for (name, tag) in [("Row 2", tag2), ("Row 3", tag3)] {
        assert!(
            tag.contains("transform: translate3d(0px, -44px, 0);")
                && tag.contains("transition: transform 180ms ease;")
                && tag.contains(r#"data-dnd-motion="true""#),
            "{name} must translate up by -44px with data-dnd-motion=\"true\": <div {tag}>"
        );
    }

    sim.cancel(&dom);
    flush(&mut dom);
    let cleared = dioxus_ssr::render(&dom);
    assert!(
        !cleared.contains("translate3d") && !cleared.contains(r#"data-dnd-motion="true""#),
        "ending drag must clear live_preview transforms: {cleared}"
    );
}

#[test]
fn sortable_group_multi_select_and_apply_multi_group_reorder_by_moves_batch_across_kanban_columns()
{
    const TODO: SortableGroupId = SortableGroupId::new(100);
    const DOING: SortableGroupId = SortableGroupId::new(200);

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct KanbanCard {
        id: u32,
        title: &'static str,
    }

    #[derive(Clone, Props)]
    struct BoardProps {
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>,
        sel_slot: Rc<Cell<Option<Selection<u32>>>>,
        board_snapshot: Rc<RefCell<HashMap<SortableGroupId, Vec<u32>>>>,
    }
    impl PartialEq for BoardProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
                && Rc::ptr_eq(&self.sel_slot, &other.sel_slot)
                && Rc::ptr_eq(&self.board_snapshot, &other.board_snapshot)
        }
    }

    #[component]
    fn KanbanBoard(props: BoardProps) -> Element {
        let mut board = use_signal(|| {
            HashMap::from([
                (
                    TODO,
                    vec![
                        KanbanCard {
                            id: 1,
                            title: "Alpha",
                        },
                        KanbanCard {
                            id: 2,
                            title: "Beta",
                        },
                        KanbanCard {
                            id: 3,
                            title: "Gamma",
                        },
                        KanbanCard {
                            id: 4,
                            title: "Delta",
                        },
                    ],
                ),
                (
                    DOING,
                    vec![KanbanCard {
                        id: 5,
                        title: "Epsilon",
                    }],
                ),
            ])
        });
        props.dnd_slot.set(Some(use_sortable_dnd::<u32>()));
        let sel = use_selection::<u32>();
        props.sel_slot.set(Some(sel));
        let snapshot = props.board_snapshot.clone();
        let on_reorder = use_callback(move |ev: ReorderEvent<u32>| {
            let outcome = apply_multi_group_reorder_by(&mut board.write(), &ev, |c| c.id);
            assert_eq!(outcome, ReorderOutcome::Applied);
            let next: HashMap<SortableGroupId, Vec<u32>> = board
                .peek()
                .iter()
                .map(|(&gid, cards)| (gid, cards.iter().map(|c| c.id).collect()))
                .collect();
            *snapshot.borrow_mut() = next;
        });

        let todo_cards = board.read()[&TODO].clone();
        let doing_cards = board.read()[&DOING].clone();
        rsx! {
            SortableGroup::<u32> {
                id: TODO,
                label: "Todo",
                selection: Some(sel),
                on_reorder,
                for (pos, card) in todo_cards.into_iter().enumerate() {
                    SortableItem::<u32> {
                        key: "{card.id}",
                        id: card.id,
                        position: pos,
                        label: card.title,
                        class: "card-{card.id}",
                        span { "{card.title}" }
                    }
                }
            }
            SortableGroup::<u32> {
                id: DOING,
                label: "Doing",
                selection: Some(sel),
                on_reorder,
                for (pos, card) in doing_cards.into_iter().enumerate() {
                    SortableItem::<u32> {
                        key: "{card.id}",
                        id: card.id,
                        position: pos,
                        label: card.title,
                        class: "card-{card.id}",
                        span { "{card.title}" }
                    }
                }
            }
        }
    }

    fn app(props: BoardProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                KanbanBoard {
                    dnd_slot: props.dnd_slot,
                    sel_slot: props.sel_slot,
                    board_snapshot: props.board_snapshot,
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let sel_slot = Rc::new(Cell::new(None));
    let board_snapshot = Rc::new(RefCell::new(HashMap::new()));
    let mut dom = VirtualDom::new_with_props(
        app,
        BoardProps {
            dnd_slot: dnd_slot.clone(),
            sel_slot: sel_slot.clone(),
            board_snapshot: board_snapshot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    // Select 3 cards in non-visual order (4, 1, 3) -> SortableItem computes visual batch [1, 3, 4].
    let mut dnd = dnd_slot.get().expect("sortable dnd mounted");
    let mut sel = sel_slot.get().expect("selection mounted");
    dom.in_runtime(|| {
        sel.select_only(4);
        sel.toggle(1);
        sel.toggle(3);
    });
    flush(&mut dom);

    let selected_html = dioxus_ssr::render(&dom);
    for (cls, expect_selected) in [
        (r#"class="card-1""#, true),
        (r#"class="card-2""#, false),
        (r#"class="card-3""#, true),
        (r#"class="card-4""#, true),
        (r#"class="card-5""#, false),
    ] {
        let tag = open_tag_with(&selected_html, "div", cls);
        assert_eq!(
            tag.contains(r#"data-selected="true""#),
            expect_selected,
            "{cls} data-selected mismatch: <div {tag}>"
        );
    }

    // Confirm card 1's Draggable payload matches the visual-order batch [1, 3, 4].
    let batch_payload = SortablePayload::new(TODO, 1, 0).with_selected(vec![1, 3, 4]);
    dom.in_runtime(|| {
        dnd.start(
            batch_payload.clone(),
            None,
            Point::default(),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
    });
    flush(&mut dom);
    let batch_drag_html = dioxus_ssr::render(&dom);
    let card1_tag = open_tag_with(&batch_drag_html, "div", r#"class="card-1""#);
    assert!(
        card1_tag.contains(r#"data-dragging="true""#),
        "card 1 must match visual-order batch [1, 3, 4] and emit data-dragging=\"true\": <div {card1_tag}>"
    );
    dom.in_runtime(|| dnd.cancel());
    flush(&mut dom);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let todo_zone = sim.place_by_label(&dom, "Todo", Rect::new(0.0, 0.0, 180.0, 220.0));
    let _c1 = sim.place_by_label(&dom, "Alpha", Rect::new(10.0, 10.0, 160.0, 40.0));
    let _c2 = sim.place_by_label(&dom, "Beta", Rect::new(10.0, 56.0, 160.0, 40.0));
    let _c3 = sim.place_by_label(&dom, "Gamma", Rect::new(10.0, 102.0, 160.0, 40.0));
    let _c4 = sim.place_by_label(&dom, "Delta", Rect::new(10.0, 148.0, 160.0, 40.0));
    let _doing_zone = sim.place_by_label(&dom, "Doing", Rect::new(220.0, 0.0, 180.0, 220.0));
    let c5 = sim.place_by_label(&dom, "Epsilon", Rect::new(230.0, 10.0, 160.0, 40.0));

    sim.pick_up_from(&dom, batch_payload, Some(todo_zone));
    // Hover selected peer card 3: must reject dropping a batch onto one of its own members.
    sim.move_to(&dom, Point::new(80.0, 120.0));
    flush(&mut dom);

    let mid_html = dioxus_ssr::render(&dom);
    let card3_tag = open_tag_with(&mid_html, "div", r#"class="card-3""#);
    assert!(
        card3_tag.contains(r#"data-rejected="true""#),
        "selected member card 3 must reject self-batch drop: <div {card3_tag}>"
    );

    // Move to lower half of Epsilon (card 5 in Doing) -> DropPlacement::After(5) and release.
    sim.move_to(&dom, Point::new(300.0, 42.0));
    assert_eq!(sim.release(&dom), Some(c5));
    flush(&mut dom);

    let final_board = board_snapshot.borrow();
    assert_eq!(final_board[&TODO], vec![2]);
    assert_eq!(final_board[&DOING], vec![5, 1, 3, 4]);
}

// ============================================================================
// 5. Tree Primitives (`TreeNodeTarget`, spring-loaded expand, X-offset outdent,
//    `apply_tree_drop`, `data-rejected`)
// ============================================================================

#[test]
fn tree_node_target_cycle_rejection_spring_expand_x_offset_outdent_and_apply_tree_drop() {
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TreeRow {
        id: NodeId,
        parent: Option<NodeId>,
        label: &'static str,
        depth: usize,
    }

    type ParentSnapshot = Vec<(NodeId, Option<NodeId>)>;

    #[derive(Clone, Props)]
    struct TreeProps {
        expanded: Rc<RefCell<Vec<NodeId>>>,
        events: Rc<RefCell<Vec<TreeDropEvent<NodeId>>>>,
        outcomes: Rc<RefCell<Vec<TreeDropOutcome>>>,
        nodes_mirror: Rc<RefCell<ParentSnapshot>>,
    }
    impl PartialEq for TreeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.expanded, &other.expanded)
                && Rc::ptr_eq(&self.events, &other.events)
                && Rc::ptr_eq(&self.outcomes, &other.outcomes)
                && Rc::ptr_eq(&self.nodes_mirror, &other.nodes_mirror)
        }
    }

    fn app(props: TreeProps) -> Element {
        let mut nodes = use_signal(|| {
            vec![
                TreeRow {
                    id: NodeId::new(1),
                    parent: None,
                    label: "RootFolder",
                    depth: 0,
                },
                TreeRow {
                    id: NodeId::new(2),
                    parent: Some(NodeId::new(1)),
                    label: "SubFolder",
                    depth: 1,
                },
                TreeRow {
                    id: NodeId::new(3),
                    parent: Some(NodeId::new(2)),
                    label: "DeepLeaf",
                    depth: 2,
                },
                TreeRow {
                    id: NodeId::new(4),
                    parent: Some(NodeId::new(2)),
                    label: "SiblingFile",
                    depth: 2,
                },
                TreeRow {
                    id: NodeId::new(5),
                    parent: None,
                    label: "ClosedFolder",
                    depth: 0,
                },
            ]
        });

        let snapshot = nodes.read().clone();
        rsx! {
            DndProvider::<NodeId> {
                DragSimProbe::<NodeId> {}
                for row in snapshot {
                    {
                        let row_id = row.id;
                        let expanded = props.expanded.clone();
                        let events = props.events.clone();
                        let outcomes = props.outcomes.clone();
                        let nodes_mirror = props.nodes_mirror.clone();
                        let expand_after = (row_id == NodeId::new(5)).then_some(Duration::ZERO);
                        rsx! {
                            TreeNodeTarget::<NodeId> {
                                key: "{row_id}",
                                node: row_id,
                                label: row.label,
                                class: "node-{row_id}",
                                row_height: 32.0,
                                depth: Some(row.depth),
                                indent_width: Some(16.0),
                                expand_after,
                                on_expand: move |id: NodeId| {
                                    expanded.borrow_mut().push(id);
                                },
                                accepts: move |(dragged, _intent): (NodeId, DropIntent)| {
                                    let current = nodes.peek();
                                    let parent_of = |n: NodeId| {
                                        current.iter().find(|r| r.id == n).and_then(|r| r.parent)
                                    };
                                    !would_create_cycle(parent_of, dragged, row_id)
                                },
                                on_drop: move |ev: TreeDropEvent<NodeId>| {
                                    events.borrow_mut().push(ev.clone());
                                    let outcome = apply_tree_drop(
                                        &mut nodes.write(),
                                        &ev,
                                        |&id| id,
                                        |r| r.id,
                                        |r| r.parent,
                                        |r, p| r.parent = p,
                                    );
                                    outcomes.borrow_mut().push(outcome);
                                    *nodes_mirror.borrow_mut() = nodes
                                        .peek()
                                        .iter()
                                        .map(|r| (r.id, r.parent))
                                        .collect();
                                },
                                "{row.label}"
                            }
                        }
                    }
                }
            }
        }
    }

    let expanded = Rc::new(RefCell::new(Vec::new()));
    let events = Rc::new(RefCell::new(Vec::new()));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let nodes_mirror = Rc::new(RefCell::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        app,
        TreeProps {
            expanded: expanded.clone(),
            events: events.clone(),
            outcomes: outcomes.clone(),
            nodes_mirror: nodes_mirror.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<NodeId>();
    let _root = sim.place_by_label(&dom, "RootFolder", Rect::new(0.0, 0.0, 240.0, 32.0));
    let _sub = sim.place_by_label(&dom, "SubFolder", Rect::new(0.0, 32.0, 240.0, 32.0));
    let deep_leaf = sim.place_by_label(&dom, "DeepLeaf", Rect::new(0.0, 64.0, 240.0, 32.0));
    let _sibling = sim.place_by_label(&dom, "SiblingFile", Rect::new(0.0, 96.0, 240.0, 32.0));
    // Placed beyond the default 48px recovery_radius from DeepLeaf so releasing over a cycle
    // rejects cleanly without snapping to ClosedFolder.
    let _closed = sim.place_by_label(&dom, "ClosedFolder", Rect::new(0.0, 200.0, 240.0, 32.0));

    // 1. Cycle rejection: dragging RootFolder (1) onto descendant DeepLeaf (3) sets data-rejected="true".
    sim.pick_up(&dom, NodeId::new(1));
    sim.move_to(&dom, Point::new(40.0, 80.0));
    flush(&mut dom);

    let cycle_html = dioxus_ssr::render(&dom);
    let deep_tag = open_tag_with(&cycle_html, "div", r#"class="node-3""#);
    assert!(
        deep_tag.contains(r#"data-rejected="true""#) && !deep_tag.contains("data-intent"),
        "cycle descendant must emit data-rejected=\"true\" without data-intent: <div {deep_tag}>"
    );
    assert_eq!(sim.release(&dom), None);
    assert!(events.borrow().is_empty());

    // 2. Spring-loaded expansion: hovering ClosedFolder's Before band does NOT fire on_expand;
    //    moving into its Into band fires on_expand exactly once.
    sim.pick_up(&dom, NodeId::new(4));
    sim.move_to(&dom, Point::new(40.0, 204.0)); // y = 4 / 32 -> Before
    flush(&mut dom);
    assert!(
        expanded.borrow().is_empty(),
        "Before band must not fire spring-loaded expand"
    );

    sim.move_to(&dom, Point::new(40.0, 216.0)); // y = 16 / 32 -> Into
    flush(&mut dom);
    assert_eq!(*expanded.borrow(), vec![NodeId::new(5)]);

    // Continued movement inside Into band does not re-fire on_expand.
    sim.move_to(&dom, Point::new(60.0, 220.0));
    flush(&mut dom);
    assert_eq!(*expanded.borrow(), vec![NodeId::new(5)]);
    sim.cancel(&dom);

    // 3. X-offset outdent: hover After band of DeepLeaf (depth=2, indent_width=16) at x=8.0
    //    -> data-target-depth="0", TreeDropEvent::target_depth == Some(0),
    //    and apply_tree_drop outdents SiblingFile (4) to root (parent == None)!
    sim.pick_up(&dom, NodeId::new(4));
    sim.move_to(&dom, Point::new(8.0, 92.0)); // y = 28 / 32 -> After, x = 8 -> floor(8/16) = 0
    flush(&mut dom);

    let outdent_html = dioxus_ssr::render(&dom);
    let outdent_tag = open_tag_with(&outdent_html, "div", r#"class="node-3""#);
    assert!(
        outdent_tag.contains(r#"data-intent="after""#)
            && outdent_tag.contains(r#"data-target-depth="0""#),
        "After hover at x=8 on depth-2 row must emit data-intent=\"after\" and data-target-depth=\"0\": <div {outdent_tag}>"
    );

    assert_eq!(sim.release(&dom), Some(deep_leaf));
    flush(&mut dom);

    let recorded_events = events.borrow();
    assert_eq!(recorded_events.len(), 1);
    assert_eq!(recorded_events[0].payload, NodeId::new(4));
    assert_eq!(recorded_events[0].target, NodeId::new(3));
    assert_eq!(recorded_events[0].intent, DropIntent::After);
    assert_eq!(recorded_events[0].target_depth, Some(0));

    assert_eq!(*outcomes.borrow(), vec![TreeDropOutcome::Applied]);
    let sibling_parent = nodes_mirror
        .borrow()
        .iter()
        .find(|&&(id, _)| id == NodeId::new(4))
        .map(|&(_, parent)| parent)
        .expect("SiblingFile still present");
    assert_eq!(
        sibling_parent, None,
        "apply_tree_drop must outdent SiblingFile to root (parent == None)"
    );
}

// ============================================================================
// 6. Semantic HTML (`ElementTag`) & Headless Attribute Hooks
// ============================================================================

#[test]
fn semantic_table_sortable_group_tbody_and_item_tr_have_zero_div_wrappers() {
    const TABLE_GROUP: SortableGroupId = SortableGroupId::new(60);

    fn app() -> Element {
        let mut rows = use_signal(|| vec![1u32, 2, 3]);
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                table {
                    thead {
                        tr { th { "Row" } }
                    }
                    SortableGroup::<u32> {
                        id: TABLE_GROUP,
                        label: "TableBody",
                        as_tag: ElementTag::Tbody,
                        class: "task-tbody",
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            apply_reorder(&mut rows.write(), &ev);
                        },
                        for (pos, row_id) in rows.read().iter().copied().enumerate() {
                            SortableItem::<u32> {
                                key: "{row_id}",
                                id: row_id,
                                position: pos,
                                label: format!("Row {row_id}"),
                                as_tag: ElementTag::Tr,
                                class: "row-{row_id}",
                                td { "Cell-{row_id}" }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let html = dioxus_ssr::render(&dom);
    let tbody_start = html.find("<tbody").expect("<tbody> rendered");
    let tbody_end = html.find("</tbody>").expect("</tbody> rendered");
    let tbody_inner = &html[tbody_start..tbody_end];
    assert!(
        tbody_inner.contains(r#"class="task-tbody""#)
            && tbody_inner.contains(r#"data-sortable-group="true""#),
        "tbody missing attributes: {tbody_inner}"
    );
    assert_eq!(
        tbody_inner.matches("<tr ").count(),
        3,
        "expected 3 <tr> rows inside <tbody>: {tbody_inner}"
    );
    assert!(
        !tbody_inner.contains("<div"),
        "<tbody> must contain zero nested <div> wrappers: {tbody_inner}"
    );
    assert!(
        tbody_inner.contains("<td>Cell-1</td>")
            && tbody_inner.contains("<td>Cell-2</td>")
            && tbody_inner.contains("<td>Cell-3</td>"),
        "{tbody_inner}"
    );

    // Reorder Row 1 after Row 3 via DragSim and confirm valid table markup persists.
    let mut sim = drag_sim::<SortablePayload<u32>>();
    let _body = sim.place_by_label(&dom, "TableBody", Rect::new(0.0, 0.0, 300.0, 150.0));
    let _r1 = sim.place_by_label(&dom, "Row 1", Rect::new(0.0, 0.0, 300.0, 40.0));
    let _r2 = sim.place_by_label(&dom, "Row 2", Rect::new(0.0, 40.0, 300.0, 40.0));
    let r3 = sim.place_by_label(&dom, "Row 3", Rect::new(0.0, 80.0, 300.0, 40.0));

    sim.pick_up(&dom, SortablePayload::new(TABLE_GROUP, 1, 0));
    sim.move_to(&dom, Point::new(150.0, 115.0));
    assert_eq!(sim.release(&dom), Some(r3));
    flush(&mut dom);

    let reordered = dioxus_ssr::render(&dom);
    let c2 = reordered.find("Cell-2").expect("Cell-2");
    let c3 = reordered.find("Cell-3").expect("Cell-3");
    let c1 = reordered.find("Cell-1").expect("Cell-1");
    assert!(c2 < c3 && c3 < c1, "unexpected table order: {reordered}");
    let reordered_tbody =
        &reordered[reordered.find("<tbody").unwrap()..reordered.find("</tbody>").unwrap()];
    assert!(!reordered_tbody.contains("<div"), "{reordered_tbody}");
}

#[test]
fn semantic_ul_li_sortable_list_driven_by_sort_sim_probe() {
    fn app() -> Element {
        let mut items = use_signal(|| vec!["Alpha", "Beta", "Gamma"]);
        rsx! {
            SortSimProbe {
                SortableList {
                    len: items.read().len(),
                    as_tag: ElementTag::Ul,
                    item_tag: ElementTag::Li,
                    class: "semantic-ul",
                    render: move |ix| rsx! { "{items.read()[ix]}" },
                    on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let initial = dioxus_ssr::render(&dom);
    assert!(initial.contains(r#"<ul class="semantic-ul">"#), "{initial}");
    assert_eq!(initial.matches("<li ").count(), 3, "{initial}");
    assert!(!initial.contains("<div"), "{initial}");

    assert!(simulate_sort(&mut dom, 0, 2));
    let reordered = dioxus_ssr::render(&dom);
    let beta = reordered.find("Beta</li>").expect("Beta");
    let gamma = reordered.find("Gamma</li>").expect("Gamma");
    let alpha = reordered.find("Alpha</li>").expect("Alpha");
    assert!(
        beta < gamma && gamma < alpha,
        "unexpected order: {reordered}"
    );
    assert!(!reordered.contains("<div"), "{reordered}");
}

#[derive(Debug, Clone, PartialEq)]
struct HeadlessPayload(u32);

#[test]
fn headless_use_draggable_attrs_and_use_drop_zone_attrs_on_article_and_section() {
    #[derive(Clone, Props)]
    struct HeadlessProps {
        delivered: Rc<RefCell<Vec<DropOutcome<HeadlessPayload>>>>,
        world_slot: Rc<Cell<Option<DndWorld<HeadlessPayload>>>>,
    }
    impl PartialEq for HeadlessProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.delivered, &other.delivered)
                && Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    #[component]
    fn ArticleCard(payload: HeadlessPayload) -> Element {
        let drag = use_draggable_attrs(
            DraggableOptions::new(payload.clone())
                .with_drag_id(DragId::new(42))
                .with_label("Card"),
        );
        rsx! {
            article {
                class: "custom-article",
                ..drag.attrs(),
                {drag.aux()}
                "Card {payload.0}"
            }
        }
    }

    #[component]
    fn SectionBin(
        label: &'static str,
        class_name: &'static str,
        min_value: u32,
        delivered: Rc<RefCell<Vec<DropOutcome<HeadlessPayload>>>>,
    ) -> Element {
        let on_drop = EventHandler::new(move |outcome: DropOutcome<HeadlessPayload>| {
            delivered.borrow_mut().push(outcome);
        });
        let accepts = Callback::new(move |p: HeadlessPayload| p.0 >= min_value);
        let zone = use_drop_zone_attrs(
            DropZoneOptions::new(on_drop)
                .with_label(label)
                .with_accepts(accepts),
        );
        rsx! {
            section {
                class: class_name,
                ..zone.attrs(),
                "{label}"
            }
        }
    }

    fn app(props: HeadlessProps) -> Element {
        let world = use_dnd_world::<HeadlessPayload>();
        props.world_slot.set(Some(world));
        rsx! {
            DndProvider::<HeadlessPayload> {
                DragSimProbe::<HeadlessPayload> {}
                ArticleCard { payload: HeadlessPayload(42) }
                SectionBin {
                    label: "AcceptSection",
                    class_name: "sec-accept",
                    min_value: 10,
                    delivered: props.delivered.clone(),
                }
                SectionBin {
                    label: "RejectSection",
                    class_name: "sec-reject",
                    min_value: 100,
                    delivered: props.delivered,
                }
            }
        }
    }

    let delivered = Rc::new(RefCell::new(Vec::new()));
    let world_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        HeadlessProps {
            delivered: delivered.clone(),
            world_slot: world_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    // Zero wrapper <div> elements: purely semantic <article> and <section> elements.
    let idle = dioxus_ssr::render(&dom);
    assert!(
        !idle.contains("<div"),
        "headless hooks must not emit <div> wrappers: {idle}"
    );
    assert!(
        idle.contains("<article ") && idle.contains("<section "),
        "{idle}"
    );
    assert!(
        !idle.contains("data-active")
            && !idle.contains("data-over")
            && !idle.contains("data-rejected")
            && !idle.contains("data-dragging"),
        "{idle}"
    );

    // Verify `use_draggable_attrs` emits `data-dragging="true"` on the <article> for its drag_id.
    let world = world_slot.get().expect("world mounted");
    dom.in_runtime(|| {
        world.context().start_with_id(
            DragId::new(42),
            DragStart::new(HeadlessPayload(42), Point::new(10.0, 10.0)),
        );
    });
    flush(&mut dom);
    let dragging_html = dioxus_ssr::render(&dom);
    let article_tag = open_tag_with(&dragging_html, "article", r#"class="custom-article""#);
    assert!(
        article_tag.contains(r#"data-dragging="true""#),
        "<article {article_tag}>"
    );
    dom.in_runtime(|| world.context().cancel());
    flush(&mut dom);

    let mut sim = drag_sim::<HeadlessPayload>();
    let accept_zone = sim.place_by_label(&dom, "AcceptSection", Rect::new(0.0, 0.0, 120.0, 80.0));
    let _reject_zone =
        sim.place_by_label(&dom, "RejectSection", Rect::new(160.0, 0.0, 120.0, 80.0));

    // Pick up payload 42 and hover RejectSection.
    sim.pick_up(&dom, HeadlessPayload(42));
    sim.move_to(&dom, Point::new(200.0, 40.0));
    flush(&mut dom);

    let rej_html = dioxus_ssr::render(&dom);
    let accept_tag = open_tag_with(&rej_html, "section", r#"class="sec-accept""#);
    let reject_tag = open_tag_with(&rej_html, "section", r#"class="sec-reject""#);
    assert!(
        accept_tag.contains(r#"data-active="true""#)
            && !accept_tag.contains("data-over")
            && !accept_tag.contains("data-rejected"),
        "<section {accept_tag}>"
    );
    assert!(
        reject_tag.contains(r#"data-rejected="true""#)
            && !reject_tag.contains("data-active")
            && !reject_tag.contains("data-over"),
        "<section {reject_tag}>"
    );

    // Move onto AcceptSection and drop.
    sim.move_to(&dom, Point::new(60.0, 40.0));
    flush(&mut dom);

    let acc_html = dioxus_ssr::render(&dom);
    let accept_over = open_tag_with(&acc_html, "section", r#"class="sec-accept""#);
    let reject_after = open_tag_with(&acc_html, "section", r#"class="sec-reject""#);
    assert!(
        accept_over.contains(r#"data-active="true""#)
            && accept_over.contains(r#"data-over="true""#)
            && !accept_over.contains("data-rejected"),
        "<section {accept_over}>"
    );
    assert!(
        !reject_after.contains("data-rejected"),
        "<section {reject_after}>"
    );

    assert_eq!(sim.release(&dom), Some(accept_zone));
    flush(&mut dom);

    let outcomes = delivered.borrow();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].payload, HeadlessPayload(42));
    assert_eq!(outcomes[0].to, accept_zone);
}

// ============================================================================
// 7. Actionable Context Panics (`#[should_panic(expected = ...)]`)
// ============================================================================

#[test]
#[should_panic(
    expected = "a `SortableProvider<u32>` IS active in an ancestor component (its payload type is `SortablePayload<u32>`). Use `use_sortable_dnd::<u32>()`"
)]
fn use_dnd_inside_sortable_provider_panics_with_sortable_hint() {
    #[derive(Clone, Props)]
    struct ScopeProps {
        scope_slot: Rc<Cell<Option<ScopeId>>>,
    }
    impl PartialEq for ScopeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.scope_slot, &other.scope_slot)
        }
    }

    #[component]
    fn ChildScopeProbe(props: ScopeProps) -> Element {
        props.scope_slot.set(Some(dioxus::core::current_scope_id()));
        rsx! {}
    }

    fn app(props: ScopeProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                ChildScopeProbe { scope_slot: props.scope_slot }
            }
        }
    }

    let scope_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        ScopeProps {
            scope_slot: scope_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    let child_scope = scope_slot.get().expect("child scope mounted");
    dom.in_scope(child_scope, || {
        let _ = use_dnd::<u32>();
    });
}

#[test]
#[should_panic(expected = "called in a child component of `DndProvider`")]
fn use_dnd_outside_any_provider_panics_mentioning_dnd_provider_and_child_component() {
    let mut dom = VirtualDom::new(|| rsx! {});
    dom.rebuild_in_place();
    dom.in_scope(ScopeId::APP, || {
        let _ = use_dnd::<u32>();
    });
}

#[test]
#[should_panic(expected = "outside a `SortableGroup<u32>`")]
fn sortable_item_outside_sortable_group_panics_mentioning_sortable_group() {
    #[derive(Clone, Props)]
    struct ScopeProps {
        scope_slot: Rc<Cell<Option<ScopeId>>>,
    }
    impl PartialEq for ScopeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.scope_slot, &other.scope_slot)
        }
    }

    #[component]
    fn ChildScopeProbe(props: ScopeProps) -> Element {
        props.scope_slot.set(Some(dioxus::core::current_scope_id()));
        rsx! {}
    }

    fn app(props: ScopeProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                ChildScopeProbe { scope_slot: props.scope_slot }
            }
        }
    }

    let scope_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        ScopeProps {
            scope_slot: scope_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    let child_scope = scope_slot.get().expect("child scope mounted");
    dom.in_scope(child_scope, || {
        let props = dioxus::core::fc_to_builder(SortableItem::<u32>)
            .id(1u32)
            .position(0)
            .children(rsx! { "orphan" })
            .build();
        let _ = SortableItem(props);
    });
}

// ============================================================================
// 8. `DragSim` label/auto-layout + keyboard traversal
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
struct KbTask(u32);

#[test]
fn drag_sim_auto_layout_vertical_and_keyboard_traversal_over_nested_zones() {
    #[derive(Clone, Props)]
    struct KbProps {
        outcomes: Rc<RefCell<Vec<DropOutcome<KbTask>>>>,
    }
    impl PartialEq for KbProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.outcomes, &other.outcomes)
        }
    }

    fn app(props: KbProps) -> Element {
        use_context_provider(|| DndStrings {
            picked_up: Rc::new(|name| format!("Picked:{name}")),
            over: Rc::new(|name| format!("Over:{name}")),
            over_inside: Rc::new(|name, parent| format!("Over:{name}@{parent}")),
            dropped_in: Rc::new(|name| format!("Dropped:{name}")),
            item: Rc::new(|| "task".to_string()),
            ..DndStrings::default()
        });
        let out_backlog = props.outcomes.clone();
        let out_sprint = props.outcomes.clone();
        let out_in_progress = props.outcomes.clone();
        let out_review = props.outcomes.clone();

        rsx! {
            DndProvider::<KbTask> {
                LiveRegion::<KbTask> {}
                DragSimProbe::<KbTask> {}
                DropZone::<KbTask> {
                    label: "Backlog",
                    on_drop: move |o: DropOutcome<KbTask>| out_backlog.borrow_mut().push(o),
                    "Backlog"
                }
                DropZone::<KbTask> {
                    label: "Sprint",
                    on_drop: move |o: DropOutcome<KbTask>| out_sprint.borrow_mut().push(o),
                    DropZone::<KbTask> {
                        label: "In Progress",
                        on_drop: move |o: DropOutcome<KbTask>| out_in_progress.borrow_mut().push(o),
                        "In Progress"
                    }
                    DropZone::<KbTask> {
                        label: "Review",
                        on_drop: move |o: DropOutcome<KbTask>| out_review.borrow_mut().push(o),
                        "Review"
                    }
                }
            }
        }
    }

    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        app,
        KbProps {
            outcomes: outcomes.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<KbTask>();
    let layout = sim.auto_layout_vertical(&dom, Size::new(220.0, 44.0), 8.0);
    assert_eq!(layout.len(), 4);
    assert!(layout.iter().all(|(id, _)| id.is_auto()));
    assert_eq!(layout[0].1, Rect::new(0.0, 0.0, 220.0, 44.0));
    assert_eq!(layout[1].1, Rect::new(0.0, 52.0, 220.0, 44.0));
    assert_eq!(layout[2].1, Rect::new(0.0, 104.0, 220.0, 44.0));
    assert_eq!(layout[3].1, Rect::new(0.0, 156.0, 220.0, 44.0));

    let backlog = sim.zone_by_label(&dom, "Backlog").expect("Backlog zone");
    let sprint = sim.zone_by_label(&dom, "Sprint").expect("Sprint zone");
    let in_progress = sim
        .zone_by_label(&dom, "In Progress")
        .expect("In Progress zone");
    let review = sim.zone_by_label(&dom, "Review").expect("Review zone");

    sim.pick_up_keyboard(&dom, KbTask(99), Some(backlog));
    assert!(sim.dragging(&dom));
    assert_eq!(sim.announcement(&dom), "Picked:task");

    assert_eq!(sim.key_next(&dom), Some(backlog));
    assert_eq!(sim.announcement(&dom), "Over:Backlog");

    assert_eq!(sim.key_next(&dom), Some(sprint));
    assert_eq!(sim.announcement(&dom), "Over:Sprint");

    assert_eq!(sim.key_descend(&dom), Some(in_progress));
    assert_eq!(sim.announcement(&dom), "Over:In Progress@Sprint");

    assert_eq!(sim.key_next(&dom), Some(review));
    assert_eq!(sim.announcement(&dom), "Over:Review@Sprint");

    assert_eq!(sim.key_ascend(&dom), Some(sprint));
    assert_eq!(sim.announcement(&dom), "Over:Sprint");

    // Re-descend and land on Review.
    assert_eq!(sim.key_descend(&dom), Some(in_progress));
    assert_eq!(sim.key_next(&dom), Some(review));
    assert_eq!(sim.drop_keyboard(&dom), Some(review));
    flush(&mut dom);

    assert!(!sim.dragging(&dom));
    assert_eq!(sim.announcement(&dom), "Dropped:Review");
    assert_eq!(sim.completions(&dom), vec![DragCompletion::Dropped]);

    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("Dropped:Review"),
        "LiveRegion must reflect DndStrings drop announcement: {html}"
    );

    let recorded = outcomes.borrow();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].payload, KbTask(99));
    assert_eq!(recorded[0].from, Some(backlog));
    assert_eq!(recorded[0].to, review);
    assert_eq!(recorded[0].mode, DragMode::Keyboard);
}
