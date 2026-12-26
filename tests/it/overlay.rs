//! `DragOverlay`: `render` / `render_snapshot`, settle, and modifiers in
//! CSS px across DPI scales and windows.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::core::{GlobalPoint, ScaleFactor, WindowGeometry};
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

#[test]
fn overlay_modifiers_hidpi_viewport_clamps_in_css_px() {
    #[derive(Clone, Props)]
    struct SceneProps {
        world_slot: Rc<Cell<Option<DndWorld<u32>>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn app(props: SceneProps) -> Element {
        let world = use_dnd_world::<u32>();
        props.world_slot.set(Some(world));
        rsx! {
            DndProvider::<u32> {
                DragOverlay::<u32> {
                    "data-test-overlay": "hidpi",
                    match_source: true,
                    modifiers: vec![DragModifier::KeepInsideWindow],
                    render: move |payload: u32| rsx! { span { "card-{payload}" } },
                }
            }
        }
    }

    let world_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            world_slot: world_slot.clone(),
        },
    );
    dom.rebuild_in_place();

    let world = world_slot.get().expect("world created");
    dom.in_runtime(|| {
        let rec = world.windows()[0];
        // Physical 1600x1200 at 2x scale = 800x600 CSS px viewport.
        rec.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(1600.0, 1200.0),
            ScaleFactor::new(2.0),
        );
        let mut ctx = world.context();
        world.start_from(
            rec.key,
            DragStart::new(1u32, Point::new(0.0, 0.0))
                .with_source_rect(Some(Rect::new(0.0, 0.0, 100.0, 50.0))),
        );
        ctx.update_pointer(Point::new(950.0, 700.0));
    });
    dom.rerender();

    let html = dioxus_ssr::render(dom.vdom());
    let tag = opening_tag_for(&html, r#"data-test-overlay="hidpi""#);
    assert!(
        (css_px(tag, "left") - 700.0).abs() < 1e-6,
        "expected left: 700px (800 - 100 CSS px), got tag: {tag}"
    );
    assert!(
        (css_px(tag, "top") - 550.0).abs() < 1e-6,
        "expected top: 550px (600 - 50 CSS px), got tag: {tag}"
    );
}

#[test]
fn overlay_modifiers_cross_dpi_element_uses_scaled_dimensions() {
    #[derive(Clone, Props)]
    struct WindowAProps {
        world_slot: Rc<Cell<Option<DndWorld<u32>>>>,
    }
    impl PartialEq for WindowAProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn window_a(props: WindowAProps) -> Element {
        let world = use_dnd_world::<u32>();
        props.world_slot.set(Some(world));
        rsx! {
            DndProvider::<u32> {
                DragOverlay::<u32> {
                    "data-test-overlay": "win-a",
                    match_source: true,
                    render: move |payload: u32| rsx! { span { "card-{payload}" } },
                }
            }
        }
    }

    fn window_b() -> Element {
        rsx! {
            DndProvider::<u32> {
                DragOverlay::<u32> {
                    "data-test-overlay": "win-b",
                    match_source: true,
                    modifiers: vec![DragModifier::KeepInsideWindow],
                    render: move |payload: u32| rsx! { span { "card-{payload}" } },
                }
            }
        }
    }

    let world_slot = Rc::new(Cell::new(None));
    let mut dom_a = TestDom::new_with_props(
        window_a,
        WindowAProps {
            world_slot: world_slot.clone(),
        },
    );
    dom_a.rebuild_in_place();
    let world = world_slot.get().expect("world created");

    let mut dom_b = TestDom::from(world.vdom(window_b));
    dom_b.rebuild_in_place();

    dom_a.in_runtime(|| {
        let windows = world.windows();
        assert_eq!(windows.len(), 2);
        let (rec_a, rec_b) = (windows[0], windows[1]);
        // Window A: 2x scale, 800x800 physical = 400x400 CSS.
        rec_a.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(800.0, 800.0),
            ScaleFactor::new(2.0),
        );
        // Window B: 1x scale, 400x400 physical = 400x400 CSS -> scale_ratio = 2.0.
        rec_b.geometry.set(
            GlobalPoint::new(1000.0, 0.0),
            Size::new(400.0, 400.0),
            ScaleFactor::new(1.0),
        );

        world.start_from(
            rec_a.key,
            DragStart::new(1u32, Point::new(0.0, 0.0))
                .with_source_rect(Some(Rect::new(0.0, 0.0, 100.0, 50.0))),
        );
        // Move to Window B client (350, 350) -> global (1350, 350).
        world.track_global(GlobalPoint::new(1350.0, 350.0));
    });
    dom_a.rerender();
    dom_b.rerender();

    let html_b = dioxus_ssr::render(dom_b.vdom());
    let tag_b = opening_tag_for(&html_b, r#"data-test-overlay="win-b""#);
    // Scaled ghost is 200x100 CSS in B, so KeepInsideWindow clamps (350, 350)
    // to (400 - 200, 400 - 100) = (200, 300), not (300, 350).
    assert!(
        (css_px(tag_b, "left") - 200.0).abs() < 1e-6,
        "expected left: 200px (400 - 200 scaled width), got tag: {tag_b}"
    );
    assert!(
        (css_px(tag_b, "top") - 300.0).abs() < 1e-6,
        "expected top: 300px (400 - 100 scaled height), got tag: {tag_b}"
    );
}

#[test]
fn overlay_modifiers_foreign_window_does_not_bleed_origin_or_same_zone_id_container() {
    thread_local! {
        static OBSERVED_FOREIGN_ORIGIN: Cell<Option<Point>> = const { Cell::new(None) };
    }
    fn record_origin(p: Point, ctx: &ModifierCtx) -> Point {
        OBSERVED_FOREIGN_ORIGIN.with(|slot| slot.set(ctx.origin));
        p
    }
    OBSERVED_FOREIGN_ORIGIN.with(|slot| slot.set(None));

    const SHARED_ZONE: ZoneId = ZoneId::new(1);

    #[derive(Clone, Props)]
    struct WindowAProps {
        world_slot: Rc<Cell<Option<DndWorld<u32>>>>,
    }
    impl PartialEq for WindowAProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn window_a(props: WindowAProps) -> Element {
        let world = use_dnd_world::<u32>();
        props.world_slot.set(Some(world));
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> { id: SHARED_ZONE, on_drop: move |_| {}, "zone-a" }
                DragOverlay::<u32> {
                    "data-test-overlay": "foreign-a",
                    render: move |payload: u32| rsx! { span { "card-{payload}" } },
                }
            }
        }
    }

    fn window_b() -> Element {
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> { id: SHARED_ZONE, on_drop: move |_| {}, "zone-b" }
                DragOverlay::<u32> {
                    "data-test-overlay": "foreign-b",
                    modifiers: vec![DragModifier::Custom(record_origin), DragModifier::KeepInside],
                    render: move |payload: u32| rsx! { span { "card-{payload}" } },
                }
            }
        }
    }

    let world_slot = Rc::new(Cell::new(None));
    let mut dom_a = TestDom::new_with_props(
        window_a,
        WindowAProps {
            world_slot: world_slot.clone(),
        },
    );
    dom_a.rebuild_in_place();
    let world = world_slot.get().expect("world created");

    let mut dom_b = TestDom::from(world.vdom(window_b));
    dom_b.rebuild_in_place();

    dom_a.in_runtime(|| {
        let windows = world.windows();
        let (mut rec_a, mut rec_b) = (windows[0], windows[1]);
        rec_a.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(400.0, 400.0),
            ScaleFactor::ONE,
        );
        rec_b.geometry.set(
            GlobalPoint::new(500.0, 100.0),
            Size::new(400.0, 400.0),
            ScaleFactor::ONE,
        );
        rec_a
            .registry
            .set_rect(SHARED_ZONE, Rect::new(0.0, 0.0, 200.0, 200.0));
        rec_b
            .registry
            .set_rect(SHARED_ZONE, Rect::new(0.0, 0.0, 120.0, 120.0));

        world.start_from(
            rec_a.key,
            DragStart::new(1u32, Point::new(20.0, 40.0))
                .with_source(Some(SHARED_ZONE))
                .with_source_rect(Some(Rect::new(20.0, 40.0, 50.0, 50.0))),
        );
        // Move into Window B at client (250, 250) -> global (750, 350).
        world.track_global(GlobalPoint::new(750.0, 350.0));
    });
    dom_a.rerender();
    dom_b.rerender();

    let html_b = dioxus_ssr::render(dom_b.vdom());
    let tag_b = opening_tag_for(&html_b, r#"data-test-overlay="foreign-b""#);
    assert!(
        (css_px(tag_b, "left") - 250.0).abs() < 1e-6,
        "foreign window must not clamp to its unrelated ZoneId(1); expected left: 250px, got tag: {tag_b}"
    );
    assert!(
        (css_px(tag_b, "top") - 250.0).abs() < 1e-6,
        "foreign window must not clamp to its unrelated ZoneId(1); expected top: 250px, got tag: {tag_b}"
    );
    let observed_origin = OBSERVED_FOREIGN_ORIGIN.with(Cell::get);
    assert_ne!(
        observed_origin,
        Some(Point::new(20.0, 40.0)),
        "origin window's client coordinates must not bleed raw into foreign window's ModifierCtx"
    );
}

#[test]
fn overlay_modifiers_keep_inside_does_not_jump_on_settle_when_source_zone_unmounts() {
    #[derive(Clone, Props)]
    struct SceneProps {
        dnd_slot: Rc<Cell<Option<DndContext<u32>>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureDnd(dnd_slot: Rc<Cell<Option<DndContext<u32>>>>) -> Element {
        dnd_slot.set(Some(use_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        let mut show_source = use_signal(|| true);
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                CaptureDnd { dnd_slot: props.dnd_slot }
                if show_source() {
                    DropZone::<u32> {
                        id: ZoneId::new(1),
                        on_drop: move |_| {},
                        "source-zone"
                    }
                }
                DropZone::<u32> {
                    id: ZoneId::new(2),
                    on_drop: move |_| {
                        show_source.set(false);
                    },
                    "target-zone"
                }
                DragOverlay::<u32> {
                    "data-test-overlay": "settle-keep-inside",
                    settle: SettleConfig::default(),
                    modifiers: vec![DragModifier::KeepInside],
                    render: move |payload: u32| rsx! { span { "card-{payload}" } },
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    sim.place(
        dom.vdom(),
        ZoneId::new(1),
        Rect::new(0.0, 0.0, 200.0, 200.0),
    );
    sim.place(
        dom.vdom(),
        ZoneId::new(2),
        Rect::new(220.0, 0.0, 200.0, 200.0),
    );

    let mut dnd = dnd_slot.get().expect("dnd captured");
    dom.in_runtime(|| {
        dnd.start_with_id(
            DragId::auto(),
            DragStart::new(1u32, Point::new(10.0, 10.0))
                .with_source(Some(ZoneId::new(1)))
                .with_source_rect(Some(Rect::new(10.0, 10.0, 50.0, 50.0))),
        );
    });
    sim.move_to(dom.vdom(), Point::new(260.0, 50.0));
    dom.rerender();

    // During drag, KeepInside clamps left to 200 - 50 = 150px.
    let drag_html = dioxus_ssr::render(dom.vdom());
    let drag_tag = opening_tag_for(&drag_html, r#"data-test-overlay="settle-keep-inside""#);
    assert!(
        (css_px(drag_tag, "left") - 150.0).abs() < 1e-6,
        "precondition: expected clamped left: 150px during drag, got: {drag_tag}"
    );

    assert_eq!(sim.release(dom.vdom()), Some(ZoneId::new(2)));
    dom.rerender();

    let settle_html = dioxus_ssr::render(dom.vdom());
    let settle_tag = opening_tag_for(&settle_html, r#"data-test-overlay="settle-keep-inside""#);
    assert!(
        settle_tag.contains(r#"data-settling="true""#),
        "expected overlay to be settling: {settle_tag}"
    );
    assert!(
        (css_px(settle_tag, "left") - 150.0).abs() < 1e-6,
        "settling overlay must stay frozen at 150px after source zone unmounts, not jump to 260px: {settle_tag}"
    );
}

#[test]
fn overlay_modifiers_single_window_desktop_uses_window_geometry_context() {
    #[derive(Clone, Props)]
    struct SceneProps {
        dnd_slot: Rc<Cell<Option<DndContext<u32>>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureDnd(dnd_slot: Rc<Cell<Option<DndContext<u32>>>>) -> Element {
        dnd_slot.set(Some(use_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        let geom = use_context_provider(WindowGeometry::new);
        use_hook(move || {
            geom.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(600.0, 400.0),
                ScaleFactor::ONE,
            );
        });
        rsx! {
            DndProvider::<u32> {
                CaptureDnd { dnd_slot: props.dnd_slot }
                DragOverlay::<u32> {
                    "data-test-overlay": "single-win-geom",
                    modifiers: vec![DragModifier::KeepInsideWindow],
                    render: move |payload: u32| rsx! { span { "card-{payload}" } },
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut dnd = dnd_slot.get().expect("dnd captured");
    dom.in_runtime(|| {
        dnd.start_with_id(
            DragId::auto(),
            DragStart::new(1u32, Point::new(580.0, 390.0))
                .with_source_rect(Some(Rect::new(0.0, 0.0, 100.0, 50.0))),
        );
    });
    dom.rerender();

    let html = dioxus_ssr::render(dom.vdom());
    let tag = opening_tag_for(&html, r#"data-test-overlay="single-win-geom""#);
    assert!(
        (css_px(tag, "left") - 500.0).abs() < 1e-6,
        "expected left: 500px (600 - 100), got tag: {tag}"
    );
    assert!(
        (css_px(tag, "top") - 350.0).abs() < 1e-6,
        "expected top: 350px (400 - 50), got tag: {tag}"
    );
}

#[test]
fn restrict_to_axis_ignores_non_finite_origin() {
    let ctx = ModifierCtx::new().with_origin(Point::new(f64::NAN, f64::INFINITY));
    let proposed = Point::new(50.0, 25.0);

    let horiz = DragModifier::RestrictToAxis(Axis::Horizontal).apply(proposed, &ctx);
    assert!(
        horiz.is_finite(),
        "Horizontal RestrictToAxis must ignore non-finite origin.y, got {horiz:?}"
    );
    assert_eq!(horiz, Point::new(50.0, 0.0));

    let vert = DragModifier::RestrictToAxis(Axis::Vertical).apply(proposed, &ctx);
    assert!(
        vert.is_finite(),
        "Vertical RestrictToAxis must ignore non-finite origin.x, got {vert:?}"
    );
    assert_eq!(vert, Point::new(0.0, 25.0));
}

#[test]
fn overlay_render_snapshot_handles_same_tick_settle_and_replacement_settle() {
    #[derive(Clone, Props)]
    struct SceneProps {
        dnd_slot: Rc<Cell<Option<DndContext<u32>>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureDnd(dnd_slot: Rc<Cell<Option<DndContext<u32>>>>) -> Element {
        dnd_slot.set(Some(use_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                CaptureDnd { dnd_slot: props.dnd_slot }
                DragOverlay::<u32> {
                    "data-test-overlay": "snap-settle",
                    settle: SettleConfig::default(),
                    render_snapshot: move |snap: DragSnapshot<u32>| {
                        rsx! { span { "snap-{snap.payload}" } }
                    },
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    let mut dnd = dnd_slot.get().expect("dnd captured");

    dom.in_runtime(|| {
        dnd.start(DragStart::new(10u32, Point::new(10.0, 10.0)));
        let taken = dnd.take_settling(Rect::new(100.0, 100.0, 40.0, 40.0));
        assert!(taken.is_some());
    });
    dom.rerender();

    let html_a = dioxus_ssr::render(dom.vdom());
    assert!(
        html_a.contains("snap-10"),
        "Part A: same-tick start + take_settling must render `snap-10`, got: {html_a}"
    );

    dom.in_runtime(|| dnd.finish_settle());
    dom.rerender();

    dom.in_runtime(|| {
        dnd.start(DragStart::new(10u32, Point::new(10.0, 10.0)));
    });
    dom.rerender();
    assert!(dioxus_ssr::render(dom.vdom()).contains("snap-10"));

    dom.in_runtime(|| {
        dnd.start(DragStart::new(20u32, Point::new(20.0, 20.0)));
        let taken = dnd.take_settling(Rect::new(120.0, 120.0, 40.0, 40.0));
        assert!(taken.is_some());
    });
    dom.rerender();

    let html_b = dioxus_ssr::render(dom.vdom());
    assert!(
        html_b.contains("snap-20"),
        "Part B: replacement same-tick settle must render `snap-20`, got: {html_b}"
    );
    assert!(
        !html_b.contains("snap-10"),
        "Part B: stale `snap-10` must not render during drag 2's settle: {html_b}"
    );
}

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
        // Seed WindowGeometry at the root so KeepInsideWindow has a deterministic viewport.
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
    let mut dom = TestDom::new_with_props(
        app,
        AppProps {
            events: events.clone(),
            dropped: dropped.clone(),
            world_slot: world_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let idle_html = dioxus_ssr::render(dom.vdom());
    assert!(!idle_html.contains("rendered-card-"), "{idle_html}");
    assert!(!idle_html.contains("data-settling"), "{idle_html}");

    let world = world_slot.get().expect("world mounted");
    let mut sim = drag_sim::<OverlayCard>();
    let target = sim.place_by_label(dom.vdom(), "Target", Rect::new(50.0, 80.0, 200.0, 100.0));

    sim.pick_up_from(dom.vdom(), OverlayCard(42), Some(ZoneId::new(1)));
    dom.in_runtime(|| {
        world
            .context()
            .set_source_rect(Some(Rect::new(20.0, 125.0, 80.0, 32.0)));
    });
    flush(&mut dom);

    // RestrictToAxis(Horizontal) locks Y to 125; KeepInsideWindow clamps X to 400 - 80 = 320.
    sim.move_to(dom.vdom(), Point::new(450.0, 260.0));
    flush(&mut dom);
    let clamped_html = dioxus_ssr::render(dom.vdom());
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

    sim.move_to(dom.vdom(), Point::new(150.0, 130.0));
    flush(&mut dom);
    let over_html = dioxus_ssr::render(dom.vdom());
    let over_ghost_tag = open_tag_with(&over_html, "div", r#"class="drag-ghost""#);
    assert!(
        over_ghost_tag.contains("left: 150px; top: 125px;"),
        "overlay must track X along horizontal axis while locking Y to 125: <div {over_ghost_tag}>"
    );
    assert!(
        !over_ghost_tag.contains("data-settling"),
        "{over_ghost_tag}"
    );

    assert_eq!(sim.release(dom.vdom()), Some(target));
    flush(&mut dom);

    let settling_html = dioxus_ssr::render(dom.vdom());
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
    assert_eq!(sim.completions(dom.vdom()), vec![DragCompletion::Dropped]);

    let key = sim.window_key().expect("joined window key");
    assert!(dom.in_runtime(|| world.finish_settle_from(key)));
    flush(&mut dom);
    let done_html = dioxus_ssr::render(dom.vdom());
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

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<SnapshotCard>();
    let landing = sim.place_by_label(dom.vdom(), "Landing", Rect::new(0.0, 0.0, 120.0, 60.0));

    sim.pick_up_from(dom.vdom(), SnapshotCard(77), Some(ZoneId::new(9)));
    sim.move_to(dom.vdom(), Point::new(60.0, 30.0));
    flush(&mut dom);

    let drag_html = dioxus_ssr::render(dom.vdom());
    assert!(drag_html.contains("snap-77-src-9"), "{drag_html}");
    let drag_tag = open_tag_with(&drag_html, "div", r#"class="snapshot-ghost""#);
    assert!(!drag_tag.contains("data-settling"), "{drag_tag}");

    assert_eq!(sim.release(dom.vdom()), Some(landing));
    flush(&mut dom);

    let settle_html = dioxus_ssr::render(dom.vdom());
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

#[derive(Clone, Default)]
struct SettleProbe {
    dnd: Rc<Cell<Option<DndContext<u32>>>>,
    settled: Rc<Cell<usize>>,
}

/// An overlay settling to `(300, 0)` whose ghost has not mounted yet.
fn settling_overlay(probe: &SettleProbe) -> (TestDom, ElementIdTracker) {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> { Scene {} }
        }
    }

    #[component]
    fn Scene() -> Element {
        let probe = use_context::<SettleProbe>();
        probe.dnd.set(Some(use_dnd::<u32>()));
        let settled = probe.settled;
        rsx! {
            DragOverlay::<u32> {
                settle: SettleConfig::default()
                    .with_on_settled(EventHandler::new(move |()| settled.set(settled.get() + 1))),
                id: "ghost",
                "ghost"
            }
        }
    }

    let mut dom = TestDom::new(app).with_root_context(probe.clone());
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_dom(&mut dom, &mut ids);
    let mut dnd = probe.dnd.get().expect("context captured");
    dom.in_runtime(|| {
        dnd.start(DragStart::new(1, Point::new(20.0, 20.0)));
        let _ = dnd.take_settling(Rect::new(300.0, 0.0, 40.0, 40.0));
    });
    flush_dom(&mut dom, &mut ids);
    (dom, ids)
}

/// A default 200ms glide from `(0, 0)` to `(300, 0)`, measured and playing.
/// Nothing dispatches `transitionend`, as under dioxus-native.
async fn mount_gliding_overlay(probe: &SettleProbe) -> (TestDom, ElementIdTracker) {
    let (mut dom, mut ids) = settling_overlay(probe);
    let at_rest = TestMounted::new(Rect::new(0.0, 0.0, 40.0, 40.0), Rc::default());
    dispatch_mounted(&mut dom, ids.id("ghost"), at_rest);
    next_layout(&mut dom, &mut ids).await;
    assert!(
        dioxus_ssr::render(dom.vdom()).contains("translate(300px, 0px)"),
        "precondition: the glide is playing"
    );
    (dom, ids)
}

#[tokio::test(start_paused = true)]
async fn a_glide_that_never_hears_transitionend_still_settles_once() {
    let probe = SettleProbe::default();
    let (mut dom, mut ids) = mount_gliding_overlay(&probe).await;

    advance(&mut dom, &mut ids, Duration::from_millis(200)).await;
    assert_eq!(
        probe.settled.get(),
        0,
        "`transitionend` gets a grace period"
    );

    advance(&mut dom, &mut ids, Duration::from_millis(100)).await;
    assert_eq!(probe.settled.get(), 1);
    assert!(!dioxus_ssr::render(dom.vdom()).contains("ghost"));

    advance(&mut dom, &mut ids, Duration::from_secs(1)).await;
    assert_eq!(probe.settled.get(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_overdue_glide_does_not_end_the_next_one() {
    let probe = SettleProbe::default();
    let (mut dom, mut ids) = mount_gliding_overlay(&probe).await;
    advance(&mut dom, &mut ids, Duration::from_millis(250)).await;

    let mut dnd = probe.dnd.get().expect("context captured");
    dom.in_runtime(|| {
        dnd.start(DragStart::new(2, Point::new(20.0, 20.0)));
        let _ = dnd.take_settling(Rect::new(0.0, 300.0, 40.0, 40.0));
    });
    flush_dom(&mut dom, &mut ids);

    advance(&mut dom, &mut ids, Duration::from_millis(100)).await;
    assert_eq!(probe.settled.get(), 0);
    assert!(dom.in_runtime(|| dnd.settling().is_some()));
}

#[tokio::test(start_paused = true)]
async fn retargeting_a_glide_restarts_its_deadline() {
    let probe = SettleProbe::default();
    let (mut dom, mut ids) = mount_gliding_overlay(&probe).await;
    advance(&mut dom, &mut ids, Duration::from_millis(250)).await;

    let mut dnd = probe.dnd.get().expect("context captured");
    dom.in_runtime(|| dnd.retarget_settle(Rect::new(400.0, 0.0, 40.0, 40.0)));
    flush_dom(&mut dom, &mut ids);
    advance(&mut dom, &mut ids, Duration::from_millis(250)).await;
    assert_eq!(probe.settled.get(), 0);

    advance(&mut dom, &mut ids, Duration::from_millis(50)).await;
    assert_eq!(probe.settled.get(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_ghost_mounted_before_its_first_layout_glides_from_where_it_lands() {
    let probe = SettleProbe::default();
    let (mut dom, mut ids) = settling_overlay(&probe);
    // dioxus-native fires `onmounted` before layout, so the first read is all zeros.
    let rect = Rc::new(Cell::new(Rect::default()));
    let ghost = TestMounted::tracking(rect.clone(), Rc::default());
    dispatch_mounted(&mut dom, ids.id("ghost"), ghost);
    flush_dom(&mut dom, &mut ids);

    rect.set(Rect::new(100.0, 0.0, 40.0, 40.0));
    advance(&mut dom, &mut ids, Duration::from_millis(16)).await;
    let html = dioxus_ssr::render(dom.vdom());
    assert!(html.contains("translate(200px, 0px)"), "{html}");
}
