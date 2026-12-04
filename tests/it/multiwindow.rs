//! Cross-window drag tests: two headless `VirtualDom`s joined
//! to one `DndWorld`, standing in for two desktop windows. Geometry is fed
//! by hand (the headless stand-in for the desktop glue), zone rects are
//! placed per window in that window's client px, and drags run through the
//! world-aware `DragSim` - the same resolution and delivery paths as the
//! live pointer gesture.
//!
//! Layout used throughout (global desktop physical px):
//!   window A: origin (0, 0),    client 800x600, scale 1.0
//!   window B: origin (1000, 0), client 800x600 physical, scale 2.0
//!            (so B's client space is 400x300 CSS px)
//!   zone A1 in A at client (0, 100, 200, 80)
//!   zone B1 in B at client (50, 50, 100, 100)
//!
//! A-client coords double as global coords (origin 0, scale 1), which keeps
//! the arithmetic in tests readable.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::dioxus_core::NoOpMutations;
use dioxus::prelude::*;
use dioxus_dnd::core::{
    use_joined_window, Collision, CollisionRequest, GlobalDrop, GlobalPoint, ScaleFactor,
    WindowGeometry, ZoneLocation,
};
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSim, DragSimProbe};

use super::harness::*;

mod seam;

// --- DndWorld track_global / update_modifiers sync rejected_locations -----

#[test]
fn dnd_world_track_global_and_update_modifiers_sync_rejected_locations_and_clear_on_lifecycle() {
    const COPY_ZONE: ZoneId = ZoneId::new(20);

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
                div { "origin" }
            }
        }
    }

    fn window_b() -> Element {
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> {
                    id: COPY_ZONE,
                    allowed_effects: DropEffects::COPY,
                    accepts: move |q: DropQuery<u32>| q.proposed_effect == DropEffect::Copy,
                    "data-test-id": "copy-zone-b",
                    on_drop: move |_| {},
                    "copy-only"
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

    let (key_a, key_b) = dom_a.in_runtime(|| {
        let windows = world.windows();
        let (rec_a, mut rec_b) = (windows[0], windows[1]);
        rec_a.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(400.0, 400.0),
            ScaleFactor::ONE,
        );
        rec_b.geometry.set(
            GlobalPoint::new(500.0, 0.0),
            Size::new(400.0, 400.0),
            ScaleFactor::ONE,
        );
        rec_b
            .registry
            .set_rect(COPY_ZONE, Rect::new(0.0, 0.0, 200.0, 200.0));
        (rec_a.key, rec_b.key)
    });

    dom_a.in_runtime(|| {
        world.start_from(key_a, DragStart::new(1u32, Point::new(10.0, 10.0)));
        world.track_global(GlobalPoint::new(550.0, 50.0));
    });
    dom_b.rerender();

    let rejected_1 = dom_a.in_runtime(|| world.rejected_locations());
    assert_eq!(
        rejected_1,
        vec![ZoneLocation {
            window: key_b,
            zone: COPY_ZONE,
        }],
        "track_global over copy-only zone during Move drag must populate rejected_locations"
    );
    let html_b = dioxus_ssr::render(dom_b.vdom());
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        tag_b.contains(r#"data-rejected="true""#),
        "copy-only zone must emit data-rejected=\"true\": {tag_b}"
    );
    assert!(!tag_b.contains("data-over"), "{tag_b}");

    dom_a.in_runtime(|| world.update_modifiers(Modifiers::CONTROL));
    dom_b.rerender();
    assert!(
        dom_a.in_runtime(|| world.rejected_locations()).is_empty(),
        "Ctrl modifier must clear rejected_locations on copy-only zone"
    );
    let html_b = dioxus_ssr::render(dom_b.vdom());
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        tag_b.contains(r#"data-over="true""#) && !tag_b.contains("data-rejected"),
        "Ctrl modifier must flip zone to data-over=\"true\": {tag_b}"
    );

    dom_a.in_runtime(|| world.update_modifiers(Modifiers::empty()));
    dom_b.rerender();
    assert_eq!(dom_a.in_runtime(|| world.rejected_locations()).len(), 1);
    let html_b = dioxus_ssr::render(dom_b.vdom());
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        tag_b.contains(r#"data-rejected="true""#) && !tag_b.contains("data-over"),
        "releasing Ctrl must flip zone back to data-rejected=\"true\": {tag_b}"
    );

    dom_a.in_runtime(|| world.track_global(GlobalPoint::new(900.0, 900.0)));
    dom_b.rerender();
    assert!(dom_a.in_runtime(|| world.rejected_locations()).is_empty());
    let html_b = dioxus_ssr::render(dom_b.vdom());
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        !tag_b.contains("data-rejected"),
        "leaving all windows must clear data-rejected: {tag_b}"
    );

    dom_a.in_runtime(|| {
        world.track_global(GlobalPoint::new(550.0, 50.0));
        assert!(!world.rejected_locations().is_empty());
        world.cancel_drag();
        assert!(world.rejected_locations().is_empty());
    });
    dom_b.rerender();

    dom_a.in_runtime(|| {
        world.start_from(key_a, DragStart::new(2u32, Point::new(10.0, 10.0)));
        world.track_global(GlobalPoint::new(550.0, 50.0));
        assert!(!world.rejected_locations().is_empty());

        world.start_from(key_a, DragStart::new(3u32, Point::new(10.0, 10.0)));
    });
    dom_b.rerender();
    assert!(
        dom_a.in_runtime(|| world.rejected_locations()).is_empty(),
        "begin_from must clear prior rejected_locations"
    );
    let html_b = dioxus_ssr::render(dom_b.vdom());
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        !tag_b.contains("data-rejected"),
        "new drag must not show stale data-rejected before moving: {tag_b}"
    );

    dom_a.in_runtime(|| {
        world.track_global(GlobalPoint::new(550.0, 50.0));
        assert!(!world.rejected_locations().is_empty());
        assert_eq!(
            world.drop_at_global(GlobalPoint::new(550.0, 50.0)),
            GlobalDrop::Missed
        );
        assert!(world.rejected_locations().is_empty());
    });
    dom_b.rerender();
    let html_b = dioxus_ssr::render(dom_b.vdom());
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(!tag_b.contains("data-rejected"), "{tag_b}");
}

const ZONE_A1: ZoneId = ZoneId::new(1);
const ZONE_B1: ZoneId = ZoneId::new(2);
const ZONE_B2: ZoneId = ZoneId::new(3);

thread_local! {
    static WORLD: RefCell<Option<DndWorld<String>>> = const { RefCell::new(None) };
    /// (window tag, payload, to, client point) per delivered drop.
    static DROPS: RefCell<Vec<(&'static str, String, ZoneId, Point)>> =
        const { RefCell::new(Vec::new()) };
    static EFFECTS: RefCell<Vec<DropEffect>> = const { RefCell::new(Vec::new()) };
    static TERMINALS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn log_drop(tag: &'static str, o: &DropOutcome<String>) {
    DROPS.with_borrow_mut(|d| d.push((tag, o.payload.clone(), o.to, o.client)));
    EFFECTS.with_borrow_mut(|effects| effects.push(o.effect));
}

fn window_a() -> Element {
    let world = use_dnd_world::<String>();
    WORLD.with_borrow_mut(|w| *w = Some(world));
    rsx! {
        DndProvider::<String> {
            DragSimProbe::<String> {}
            DropZone::<String> {
                id: ZONE_A1,
                label: "shelf-a",
                on_drop: move |o: DropOutcome<String>| log_drop("A", &o),
                "zone-a"
            }
            DragOverlay::<String> { "GHOST" }
        }
    }
}

fn window_a_settling() -> Element {
    let world = use_dnd_world::<String>();
    WORLD.with_borrow_mut(|slot| *slot = Some(world));
    rsx! {
        DndProvider::<String> {
            DragSimProbe::<String> {}
            DropZone::<String> {
                id: ZONE_A1,
                on_drop: move |o: DropOutcome<String>| log_drop("A", &o),
                "zone-a"
            }
            DragOverlay::<String> { settle: SettleConfig::default(), "GHOST" }
        }
    }
}

fn window_a_monitored() -> Element {
    let world = use_dnd_world::<String>();
    WORLD.with_borrow_mut(|slot| *slot = Some(world));
    rsx! {
        DndProvider::<String> {
            WorldMonitorProbe {}
            DragSimProbe::<String> {}
            DropZone::<String> {
                id: ZONE_A1,
                on_drop: move |outcome: DropOutcome<String>| log_drop("A", &outcome),
                "zone-a"
            }
        }
    }
}

#[component]
fn WorldMonitorProbe() -> Element {
    use_dnd_monitor::<String>(|event| {
        let terminal = match event {
            DndEvent::Dropped(_) => Some("dropped"),
            DndEvent::Cancelled { .. } => Some("cancelled"),
            _ => None,
        };
        if let Some(terminal) = terminal {
            TERMINALS.with_borrow_mut(|events| events.push(terminal));
        }
    });
    rsx! {}
}

fn window_b() -> Element {
    rsx! {
        DndProvider::<String> {
            DropZone::<String> {
                id: ZONE_B1,
                label: "shelf-b",
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "zone-b"
            }
            DragOverlay::<String> { "GHOST" }
        }
    }
}

fn window_b_with_query_policy() -> Element {
    rsx! {
        DndProvider::<String> {
            DropZone::<String> {
                id: ZONE_B1,
                allowed_effects: DropEffects::COPY,
                accepts: move |query: DropQuery<String>| {
                    query.source == Some(ZONE_A1)
                        && query.proposed_effect == DropEffect::Copy
                        && query.mode == DragMode::Pointer(PointerKind::Mouse)
                        && query.drag_id.is_some()
                },
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "query-zone-b"
            }
        }
    }
}

fn window_b_without_recovery() -> Element {
    rsx! {
        DndProvider::<String> {
            release: ReleasePolicy::default().with_recovery_radius(0.0),
            DropZone::<String> {
                id: ZONE_B1,
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "exact-zone-b"
            }
        }
    }
}

fn window_b_with_scaled_active_rect_detector() -> Element {
    let detector = Callback::new(|request: CollisionRequest<String>| {
        let correctly_scaled = request.active_rect.is_some_and(|rect| {
            (rect.width - 100.0).abs() < f64::EPSILON && (rect.height - 40.0).abs() < f64::EPSILON
        });
        if !correctly_scaled {
            return Vec::new();
        }
        request
            .candidates
            .first()
            .map(|candidate| vec![Collision::new(candidate.id, 0.0)])
            .unwrap_or_default()
    });
    rsx! {
        DndProvider::<String> {
            release: ReleasePolicy::default()
                .with_collision(CollisionDetector::Custom(detector))
                .with_recovery_radius(0.0),
            DropZone::<String> {
                id: ZONE_B1,
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "shape-zone-b"
            }
        }
    }
}

fn window_b_with_overlapping_rejector() -> Element {
    rsx! {
        DndProvider::<String> {
            DropZone::<String> {
                id: ZONE_B1,
                label: "accepting-b",
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "accepting-zone-b"
            }
            DropZone::<String> {
                id: ZONE_B2,
                label: "rejecting-b",
                accepts: move |_: DropQuery<String>| false,
                on_drop: move |_: DropOutcome<String>| -> () {
                    panic!("rejecting zone received drop");
                },
                "rejecting-zone-b"
            }
        }
    }
}

/// Window B with its own sim probe, for tests that keep driving after
/// window A is gone (mounted second, so `drag_sim` returns ITS handle).
fn window_b_probed() -> Element {
    rsx! {
        DndProvider::<String> {
            DragSimProbe::<String> {}
            DropZone::<String> {
                id: ZONE_B1,
                label: "shelf-b",
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "zone-b"
            }
            DragOverlay::<String> { "GHOST" }
        }
    }
}

/// Window B with a settle-enabled overlay, for the cross-window settle test.
fn window_b_settling() -> Element {
    rsx! {
        DndProvider::<String> {
            DropZone::<String> {
                id: ZONE_B1,
                label: "shelf-b",
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "zone-b"
            }
            DragOverlay::<String> { settle: SettleConfig::default(), "GHOST" }
        }
    }
}

fn window_b_edge() -> Element {
    rsx! {
        DndProvider::<String> {
            DropZone::<String> {
                id: ZONE_B1,
                edge: EdgeSet::Vertical,
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "zone-b"
            }
            DragOverlay::<String> { "GHOST" }
        }
    }
}

fn window_b_tree() -> Element {
    rsx! {
        DndProvider::<String> {
            TreeNodeTarget::<String> {
                node: NodeId(1),
                row_height: 100.0,
                on_drop: move |_: TreeDropEvent<String>| {},
                "tree-b"
            }
            DragOverlay::<String> { "GHOST" }
        }
    }
}

fn window_b_duplicate_id() -> Element {
    rsx! {
        DndProvider::<String> {
            DropZone::<String> {
                id: ZONE_A1,
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "zone-b-duplicate-id"
            }
        }
    }
}

fn window_c_settling() -> Element {
    rsx! {
        DndProvider::<String> {
            DragOverlay::<String> { settle: SettleConfig::default(), "GHOST" }
        }
    }
}

fn window_b_observes_committed_source() -> Element {
    let world = use_context::<DndWorld<String>>();
    rsx! {
        DndProvider::<String> {
            DropZone::<String> {
                id: ZONE_B1,
                on_drop: move |o: DropOutcome<String>| {
                    assert!(world.drag_session().is_some(), "source finalized before receiver");
                    assert!(
                        world.source_location().is_some(),
                        "source window metadata cleared before receiver"
                    );
                    // Simulate source cleanup during receiver user code. A
                    // committed success must remain true, not become a
                    // cancellation.
                    world.cancel_drag();
                    log_drop("B", &o);
                },
                "zone-b"
            }
        }
    }
}

fn window_b_starts_replacement_drag() -> Element {
    rsx! {
        DndProvider::<String> {
            ReplacementDragZone {}
        }
    }
}

#[component]
fn ReplacementDragZone() -> Element {
    let joined = use_joined_window::<String>().expect("joined receiver");
    rsx! {
        DropZone::<String> {
            id: ZONE_B1,
            on_drop: move |_: DropOutcome<String>| {
                joined.world.start_from(joined.key, DragStart::new("replacement".to_string(), Point::new(10.0, 10.0)));
            },
            "zone-b"
        }
    }
}

fn geometry_status() -> Element {
    let geometry = use_context::<WindowGeometry>();
    rsx! { span { if geometry.live() { "live" } else { "inert" } } }
}

struct TwoWindows {
    dom_a: TestDom,
    dom_b: TestDom,
    world: DndWorld<String>,
    sim: DragSim<String>,
    key_a: WindowKey,
    key_b: WindowKey,
}

/// Build both windows, feed the standard geometry, place both zones.
fn two_windows(b_app: fn() -> Element) -> TwoWindows {
    two_windows_from(window_a, b_app)
}

fn two_windows_from(a_app: fn() -> Element, b_app: fn() -> Element) -> TwoWindows {
    DROPS.with_borrow_mut(|d| d.clear());
    EFFECTS.with_borrow_mut(|effects| effects.clear());
    TERMINALS.with_borrow_mut(Vec::clear);
    let mut dom_a = TestDom::new(a_app);
    dom_a.rebuild_in_place();
    let world = WORLD.with_borrow(|w| *w).expect("window A created a world");

    let mut dom_b = TestDom::new(b_app).with_root_context(world);
    dom_b.rebuild_in_place();

    let windows = dom_a.in_runtime(|| world.windows());
    assert_eq!(windows.len(), 2, "both providers joined");
    let (rec_a, rec_b) = (windows[0], windows[1]);
    dom_a.in_runtime(|| {
        rec_a.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(1.0),
        );
    });
    dom_b.in_runtime(|| {
        rec_b.geometry.set(
            GlobalPoint::new(1000.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(2.0),
        );
    });

    let sim = drag_sim::<String>();
    sim.place(dom_a.vdom(), ZONE_A1, Rect::new(0.0, 100.0, 200.0, 80.0));
    sim.place_in(
        dom_a.vdom(),
        rec_b.key,
        ZONE_B1,
        Rect::new(50.0, 50.0, 100.0, 100.0),
    );

    TwoWindows {
        dom_a,
        dom_b,
        world,
        sim,
        key_a: rec_a.key,
        key_b: rec_b.key,
    }
}

fn rerender_both(tw: &mut TwoWindows) {
    tw.dom_a.rerender();
    tw.dom_b.rerender();
}

#[test]
fn a_drag_ended_through_the_context_alone_is_over_for_the_world_too() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;
    sim.pick_up_from(tw.dom_a.vdom(), "card".to_string(), Some(ZONE_A1));
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    let mut ctx = tw.world.context();
    tw.dom_a.in_runtime(|| {
        assert_eq!(tw.world.active_record().map(|r| r.key), Some(tw.key_a));
        assert!(tw.world.source_location().is_some());
        assert!(tw.world.global_pointer().is_some());

        // A context transition with no matching world call.
        ctx.cancel();

        assert_eq!(tw.world.active_record(), None);
        assert_eq!(tw.world.origin_window(), None);
        assert_eq!(tw.world.drag_session(), None);
        assert_eq!(tw.world.source_location(), None);
        assert_eq!(tw.world.global_pointer(), None);
    });
}

// --- One release order on every path ---------------------------------------

/// A zone element at a fixed rect whose reads resolve at once.
#[derive(Clone)]
struct LaidOut(Rect);

impl dioxus::html::RenderedElementBacking for LaidOut {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn get_client_rect(
        &self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                Output = dioxus::html::MountedResult<dioxus::html::geometry::PixelsRect>,
            >,
        >,
    > {
        let rect = self.0;
        Box::pin(async move {
            Ok(dioxus::html::geometry::PixelsRect::new(
                dioxus::html::geometry::euclid::Point2D::new(rect.x, rect.y),
                dioxus::html::geometry::PixelsSize::new(rect.width, rect.height),
            ))
        })
    }
}

/// Window B's real layout (B-local CSS px): B2 on the left, B1 on the right.
const B1_LAID_OUT: Rect = Rect::new(200.0, 50.0, 100.0, 100.0);
const B2_LAID_OUT: Rect = Rect::new(50.0, 50.0, 100.0, 100.0);

#[component]
fn LaidOutZone(id: ZoneId, layout: Rect) -> Element {
    let mut registry = use_zone_registry::<String>();
    let registration = use_hook(|| {
        let mut record = ZoneRecord::new(
            id,
            Callback::new(move |o: DropOutcome<String>| log_drop("B", &o)),
        );
        record.mounted = Some(std::rc::Rc::new(dioxus::html::MountedData::new(LaidOut(
            layout,
        ))));
        registry.register(record)
    });
    use_drop(move || registry.unregister(registration));
    rsx! {}
}

fn window_b_laid_out() -> Element {
    rsx! {
        DndProvider::<String> {
            LaidOutZone { id: ZONE_B1, layout: B1_LAID_OUT }
            LaidOutZone { id: ZONE_B2, layout: B2_LAID_OUT }
        }
    }
}

/// A rect read that stays pending until the test answers it, like a webview's.
#[derive(Clone, Default)]
struct HeldRead(std::rc::Rc<RefCell<HeldReadState>>);

#[derive(Default)]
struct HeldReadState {
    answer: Option<Rect>,
    wakers: Vec<std::task::Waker>,
    reads: usize,
}

impl HeldRead {
    fn answer(&self, rect: Rect) {
        let wakers = {
            let mut state = self.0.borrow_mut();
            state.answer = Some(rect);
            std::mem::take(&mut state.wakers)
        };
        wakers.into_iter().for_each(std::task::Waker::wake);
    }

    fn reads(&self) -> usize {
        self.0.borrow().reads
    }
}

impl dioxus::html::RenderedElementBacking for HeldRead {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn get_client_rect(
        &self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                Output = dioxus::html::MountedResult<dioxus::html::geometry::PixelsRect>,
            >,
        >,
    > {
        self.0.borrow_mut().reads += 1;
        let state = self.0.clone();
        Box::pin(std::future::poll_fn(move |cx| {
            let mut state = state.borrow_mut();
            match state.answer {
                Some(rect) => std::task::Poll::Ready(Ok(dioxus::html::geometry::PixelsRect::new(
                    dioxus::html::geometry::euclid::Point2D::new(rect.x, rect.y),
                    dioxus::html::geometry::PixelsSize::new(rect.width, rect.height),
                ))),
                None => {
                    state.wakers.push(cx.waker().clone());
                    std::task::Poll::Pending
                }
            }
        }))
    }
}

thread_local! {
    /// Window B's held reads for zones B1 and B2.
    static HELD_READS: RefCell<Vec<HeldRead>> = const { RefCell::new(Vec::new()) };
}

#[component]
fn HeldZone(id: ZoneId, read: usize) -> Element {
    let mut registry = use_zone_registry::<String>();
    let registration = use_hook(|| {
        let element = HELD_READS.with_borrow(|reads| reads[read].clone());
        let mut record = ZoneRecord::new(
            id,
            Callback::new(move |o: DropOutcome<String>| log_drop("B", &o)),
        );
        record.mounted = Some(std::rc::Rc::new(dioxus::html::MountedData::new(element)));
        registry.register(record)
    });
    use_drop(move || registry.unregister(registration));
    rsx! {}
}

fn window_b_held() -> Element {
    rsx! {
        DndProvider::<String> {
            HeldZone { id: ZONE_B1, read: 0 }
            HeldZone { id: ZONE_B2, read: 1 }
        }
    }
}

/// Run the woken tasks of `dom`, as its event loop would.
fn run_ready_tasks(dom: &mut TestDom) {
    use std::future::Future;
    for _ in 0..4 {
        {
            let mut work = std::pin::pin!(dom.wait_for_work());
            let _ = work
                .as_mut()
                .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()));
        }
        dom.process_events();
        dom.render_immediate(&mut NoOpMutations);
    }
}

fn answer_held_reads() {
    HELD_READS.with_borrow(|reads| {
        reads[0].answer(B1_LAID_OUT);
        reads[1].answer(B2_LAID_OUT);
    });
}

#[test]
fn a_release_waiting_on_rect_reads_lands_once_and_ignores_echoes() {
    HELD_READS.with_borrow_mut(|reads| *reads = vec![HeldRead::default(), HeldRead::default()]);
    let mut tw = two_windows(window_b_held);
    let mut sim = tw.sim;
    let release_at = Point::new(1200.0, 200.0); // B-local (100, 100): inside B2's real rect.
    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    sim.move_to(tw.dom_a.vdom(), release_at);

    let host = |tw: &TwoWindows| {
        tw.dom_b.in_runtime(|| {
            tw.world
                .drop_at_global(GlobalPoint::new(release_at.x, release_at.y))
        })
    };
    assert_eq!(host(&tw), GlobalDrop::Measuring);
    // Echoes while the reads are out: another host release, a webview
    // pointerup, and host cursor tracking all stand down.
    assert_eq!(host(&tw), GlobalDrop::Measuring);
    assert_eq!(sim.release(tw.dom_a.vdom()), None);
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(5000.0, 5000.0)));
    assert!(
        sim.dragging(tw.dom_a.vdom()),
        "the drag waits for its target"
    );
    HELD_READS.with_borrow(|reads| {
        assert!(reads.iter().all(|read| read.reads() == 1), "measured once");
    });
    DROPS.with_borrow(|drops| assert!(drops.is_empty()));

    answer_held_reads();
    run_ready_tasks(&mut tw.dom_b);
    run_ready_tasks(&mut tw.dom_a);

    DROPS.with_borrow(|drops| {
        let landed: Vec<_> = drops.iter().map(|d| (d.1.as_str(), d.2)).collect();
        assert_eq!(
            landed,
            [("card", ZONE_B2)],
            "one drop, from the fresh rects"
        );
    });
    assert!(!sim.dragging(tw.dom_a.vdom()));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );
}

#[test]
fn a_drag_cancelled_while_its_release_measures_never_lands() {
    HELD_READS.with_borrow_mut(|reads| *reads = vec![HeldRead::default(), HeldRead::default()]);
    let mut tw = two_windows(window_b_held);
    let mut sim = tw.sim;
    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Measuring
    );
    tw.dom_a.in_runtime(|| tw.world.cancel_drag());
    // A new drag is in flight when the old release's reads come back.
    sim.pick_up(tw.dom_a.vdom(), "next".to_string());

    answer_held_reads();
    run_ready_tasks(&mut tw.dom_b);

    DROPS.with_borrow(|drops| assert!(drops.is_empty(), "nothing landed: {drops:?}"));
    assert_eq!(sim.payload(tw.dom_a.vdom()).as_deref(), Some("next"));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Cancelled(CancelReason::User)]
    );
}

#[test]
fn a_release_waiting_on_a_window_that_closes_cancels_instead_of_hanging() {
    HELD_READS.with_borrow_mut(|reads| *reads = vec![HeldRead::default(), HeldRead::default()]);
    let tw = two_windows(window_b_held);
    let mut sim = tw.sim;
    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Measuring
    );

    // Window B closes before its webview answers: those reads never will.
    let mut dom_a = tw.dom_a;
    drop(tw.dom_b);

    assert!(
        !sim.dragging(dom_a.vdom()),
        "the drag must not wait forever on a closed window"
    );
    assert_eq!(
        sim.completions(dom_a.vdom()),
        vec![DragCompletion::Cancelled(CancelReason::NoTarget)]
    );
    // The aborted measurement task finishes without landing anything.
    run_ready_tasks(&mut dom_a);
    DROPS.with_borrow(|drops| assert!(drops.is_empty(), "nothing landed: {drops:?}"));
    // And the next drag releases normally instead of standing down.
    sim.pick_up(dom_a.vdom(), "next".to_string());
    assert!(sim.dragging(dom_a.vdom()));
}

thread_local! {
    static SHOW_HELD: RefCell<Option<Signal<bool>>> = const { RefCell::new(None) };
}

#[component]
fn HeldProvider() -> Element {
    rsx! {
        DndProvider::<String> {
            DragSimProbe::<String> {}
            HeldZone { id: ZONE_B1, read: 0 }
        }
    }
}

fn toggled_held_provider() -> Element {
    let show = use_signal(|| true);
    SHOW_HELD.with_borrow_mut(|slot| *slot = Some(show));
    rsx! {
        if show() {
            HeldProvider {}
        }
    }
}

#[test]
fn a_provider_that_unmounts_while_its_release_measures_drops_the_reads() {
    HELD_READS.with_borrow_mut(|reads| *reads = vec![HeldRead::default()]);
    let held = HELD_READS.with_borrow(|reads| reads[0].clone());
    let mut dom = TestDom::new(toggled_held_provider);
    dom.rebuild_in_place();
    HELD_READS.with_borrow_mut(Vec::clear);
    let mut sim = drag_sim::<String>();
    sim.pick_up(dom.vdom(), "card".to_string());
    assert_eq!(
        sim.release(dom.vdom()),
        None,
        "the release waits on the read"
    );
    assert_eq!(held.reads(), 1);

    let mut show = SHOW_HELD.with_borrow(|slot| slot.expect("app mounted"));
    dom.in_runtime(|| show.set(false));
    run_ready_tasks(&mut dom);

    assert_eq!(Rc::strong_count(&held.0), 1, "no task still holds the read");
}

#[test]
fn cancelling_or_replacing_a_drag_while_its_release_measures_drops_the_reads() {
    HELD_READS.with_borrow_mut(|reads| *reads = vec![HeldRead::default(), HeldRead::default()]);
    let (held_0, held_1) = HELD_READS.with_borrow(|reads| (reads[0].clone(), reads[1].clone()));
    let mut tw = two_windows(window_b_held);
    HELD_READS.with_borrow_mut(Vec::clear);
    let mut sim = tw.sim;
    let release_at = GlobalPoint::new(1200.0, 200.0);

    // Baseline: local handle + mounted HeldZone in window B.
    assert_eq!(Rc::strong_count(&held_0.0), 2);
    assert_eq!(Rc::strong_count(&held_1.0), 2);

    // Cancelling while reads are pending must abort and drop the read futures.
    sim.pick_up(tw.dom_a.vdom(), "first".to_string());
    assert_eq!(
        tw.dom_b.in_runtime(|| tw.world.drop_at_global(release_at)),
        GlobalDrop::Measuring
    );
    assert_eq!(Rc::strong_count(&held_0.0), 3);
    assert_eq!(Rc::strong_count(&held_1.0), 3);

    tw.dom_a.in_runtime(|| tw.world.cancel_drag());
    run_ready_tasks(&mut tw.dom_b);
    assert_eq!(
        Rc::strong_count(&held_0.0),
        2,
        "cancel must drop pending rect read 0"
    );
    assert_eq!(
        Rc::strong_count(&held_1.0),
        2,
        "cancel must drop pending rect read 1"
    );

    // Starting a new drag while reads are pending must abort and drop the old futures.
    sim.pick_up(tw.dom_a.vdom(), "second".to_string());
    assert_eq!(
        tw.dom_b.in_runtime(|| tw.world.drop_at_global(release_at)),
        GlobalDrop::Measuring
    );
    assert_eq!(Rc::strong_count(&held_0.0), 3);
    assert_eq!(Rc::strong_count(&held_1.0), 3);

    sim.pick_up(tw.dom_a.vdom(), "third".to_string());
    run_ready_tasks(&mut tw.dom_b);
    assert_eq!(
        Rc::strong_count(&held_0.0),
        2,
        "replacement drag must drop previous rect read 0"
    );
    assert_eq!(
        Rc::strong_count(&held_1.0),
        2,
        "replacement drag must drop previous rect read 1"
    );
    tw.dom_a.in_runtime(|| tw.world.cancel_drag());
}

thread_local! {
    static CANCEL_REASONS: RefCell<Vec<CancelReason>> = const { RefCell::new(Vec::new()) };
}

fn window_a_held_origin() -> Element {
    let world = use_dnd_world::<String>();
    WORLD.with_borrow_mut(|slot| *slot = Some(world));
    rsx! {
        DndProvider::<String> {
            DragSimProbe::<String> {}
            HeldZone { id: ZONE_A1, read: 0 }
        }
    }
}

fn window_b_cancel_observer() -> Element {
    rsx! {
        DndProvider::<String> {
            on_event: move |ev: DndEvent<String>| {
                if let DndEvent::Cancelled { reason, .. } = ev {
                    CANCEL_REASONS.with_borrow_mut(|reasons| reasons.push(reason));
                }
            },
            DropZone::<String> {
                id: ZONE_B1,
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "zone-b"
            }
        }
    }
}

#[test]
fn closing_origin_window_while_release_measures_into_it_abandons_as_source_unmounted() {
    CANCEL_REASONS.with_borrow_mut(Vec::clear);
    HELD_READS.with_borrow_mut(|reads| *reads = vec![HeldRead::default()]);
    let held = HELD_READS.with_borrow(|reads| reads[0].clone());
    let tw = two_windows_from(window_a_held_origin, window_b_cancel_observer);
    HELD_READS.with_borrow_mut(Vec::clear);
    let mut sim = tw.sim;
    let world = tw.world;
    let mut dom_b = tw.dom_b;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    // Spawn the pending release in surviving window B's runtime, measuring into origin window A.
    assert_eq!(
        dom_b.in_runtime(|| world.drop_at_global(GlobalPoint::new(50.0, 120.0))),
        GlobalDrop::Measuring
    );
    assert_eq!(held.reads(), 1);
    assert_eq!(Rc::strong_count(&held.0), 3);

    // Origin window A closes while measuring into itself.
    drop(tw.dom_a);
    run_ready_tasks(&mut dom_b);

    assert!(!dom_b.in_runtime(|| world.context().dragging()));
    assert_eq!(
        CANCEL_REASONS.with_borrow(|reasons| reasons.clone()),
        vec![CancelReason::SourceUnmounted],
        "closing origin window must take the SourceUnmounted path, not NoTarget"
    );
    assert_eq!(
        Rc::strong_count(&held.0),
        1,
        "aborted read future in surviving window B must be dropped"
    );
}

/// Cache the zones where they were before they swapped: B1 left, B2 right.
fn cache_swapped_rects(tw: &TwoWindows) {
    tw.sim
        .place_in(tw.dom_a.vdom(), tw.key_b, ZONE_B1, B2_LAID_OUT);
    tw.sim
        .place_in(tw.dom_a.vdom(), tw.key_b, ZONE_B2, B1_LAID_OUT);
}

#[test]
fn gesture_and_host_releases_land_in_the_same_zone_from_fresh_rects() {
    let tw = two_windows(window_b_laid_out);
    let mut sim = tw.sim;
    // Global == A-client px; B-local = (global - (1000, 0)) / 2.
    let releases = [
        // B-local (100, 100): inside B2's real rect; the stale cache says B1.
        (
            "inside a zone whose cached rect is stale",
            Point::new(1200.0, 200.0),
        ),
        // B-local (160, 100): 10px right of B2's real rect, within the 48px
        // recovery radius; the stale cache puts B1 10px away instead.
        (
            "just outside a zone, within the radius",
            Point::new(1320.0, 200.0),
        ),
    ];
    for (case, point) in releases {
        cache_swapped_rects(&tw);
        sim.pick_up(tw.dom_a.vdom(), "gesture".to_string());
        sim.move_to(tw.dom_a.vdom(), point);
        assert_eq!(
            sim.release(tw.dom_a.vdom()),
            Some(ZONE_B2),
            "gesture path: {case}"
        );

        cache_swapped_rects(&tw);
        sim.pick_up(tw.dom_a.vdom(), "host".to_string());
        let host = tw
            .dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(point.x, point.y)));
        assert_eq!(
            host,
            GlobalDrop::Delivered(ZoneLocation {
                window: tw.key_b,
                zone: ZONE_B2,
            }),
            "host path: {case}"
        );
    }
    DROPS.with_borrow(|drops| {
        let landed: Vec<_> = drops.iter().map(|d| (d.1.as_str(), d.2)).collect();
        assert_eq!(
            landed,
            [
                ("gesture", ZONE_B2),
                ("host", ZONE_B2),
                ("gesture", ZONE_B2),
                ("host", ZONE_B2),
            ]
        );
    });
}

#[test]
fn drag_crosses_from_a_into_b_and_drops_in_b_local_coords() {
    let mut tw = two_windows(window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    assert_eq!(tw.sim.window_key(), Some(tw.key_a));

    // Over A's own zone first: the classic in-window arc still works.
    sim.move_to(tw.dom_a.vdom(), Point::new(100.0, 140.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_A1));
    rerender_both(&mut tw);
    assert!(dioxus_ssr::render(tw.dom_a.vdom()).contains("data-over"));

    // Global (1200, 200) = B-local (100, 100): inside zone B1. The zone in
    // the OTHER window lights up through the shared context.
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));
    rerender_both(&mut tw);
    assert!(!dioxus_ssr::render(tw.dom_a.vdom()).contains("data-over"));
    assert!(dioxus_ssr::render(tw.dom_b.vdom()).contains("data-over"));

    // Release delivers in B, with client coords in B's OWN space.
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_B1));
    assert!(!sim.dragging(tw.dom_a.vdom()));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );
    DROPS.with_borrow(|d| {
        assert_eq!(d.len(), 1);
        let (tag, payload, to, client) = &d[0];
        assert_eq!(*tag, "B");
        assert_eq!(payload, "card");
        assert_eq!(*to, ZONE_B1);
        assert_eq!(*client, Point::new(100.0, 100.0));
    });
}

#[test]
fn foreign_release_snaps_within_the_target_windows_css_px() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    // Global (1320, 200) = B-local (160, 100): 10 CSS px right of zone B1
    // (which ends at x=150) - inside the 48px snap, in B's OWN css px
    // (that's 20 physical px, so a global-space snap would compute 20).
    sim.move_to(tw.dom_a.vdom(), Point::new(1320.0, 200.0));
    assert_eq!(
        sim.over(tw.dom_a.vdom()),
        None,
        "beside the zone, not over it"
    );
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_B1));
    DROPS.with_borrow(|d| {
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].0, "B");
    });
}

#[test]
fn release_outside_every_window_cancels() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    sim.move_to(tw.dom_a.vdom(), Point::new(5000.0, 5000.0));
    assert_eq!(sim.release(tw.dom_a.vdom()), None);
    assert!(!sim.dragging(tw.dom_a.vdom()));
    DROPS.with_borrow(|d| assert!(d.is_empty()));
}

#[test]
fn zoneless_spot_in_a_foreign_window_clears_the_hover() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));
    // Still inside window B, but outside its only zone.
    sim.move_to(tw.dom_a.vdom(), Point::new(1700.0, 500.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), None);
}

#[test]
fn overlapping_windows_resolve_to_the_most_recently_focused() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;

    // Overlap B onto A: both now contain global (400, 200). A zone in each
    // window sits under that point (B-local (150, 50) with B at scale 2.0
    // moved to (100, 100)... keep it simple: same scale for this test).
    let rec_b = tw.dom_a.in_runtime(|| tw.world.record(tw.key_b)).unwrap();
    tw.dom_b.in_runtime(|| {
        rec_b.geometry.set(
            GlobalPoint::new(100.0, 100.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(1.0),
        );
    });
    // Re-place B's zone so it contains B-local (300, 100) = global (400, 200).
    sim.place_in(
        tw.dom_a.vdom(),
        tw.key_b,
        ZONE_B1,
        Rect::new(250.0, 50.0, 100.0, 100.0),
    );
    // A's zone also contains global/A-local (400, 200)... it doesn't (A1 is
    // at (0,100,200,80)) - re-place it so the point is genuinely contested.
    sim.place(
        tw.dom_a.vdom(),
        ZONE_A1,
        Rect::new(350.0, 150.0, 100.0, 100.0),
    );

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());

    // B focused last: B's zone wins the contested point.
    tw.dom_b.in_runtime(|| rec_b.geometry.mark_focused());
    sim.move_to(tw.dom_a.vdom(), Point::new(400.0, 200.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));

    // A focused last: same point now belongs to A's zone.
    let rec_a = tw.dom_a.in_runtime(|| tw.world.record(tw.key_a)).unwrap();
    tw.dom_a.in_runtime(|| rec_a.geometry.mark_focused());
    sim.move_to(tw.dom_a.vdom(), Point::new(401.0, 200.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_A1));
}

#[test]
fn hovered_window_closing_clears_hover_and_the_drag_survives() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;
    let closed_geometry = tw.world.record(tw.key_b).unwrap().geometry;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));

    // Window B closes mid-drag: dropping its VirtualDom unmounts the
    // provider, which leaves the world.
    drop(tw.dom_b);
    assert_eq!(tw.dom_a.in_runtime(|| tw.world.windows().len()), 1);
    assert_eq!(
        sim.over(tw.dom_a.vdom()),
        None,
        "hover into the dead window cleared"
    );
    assert!(sim.dragging(tw.dom_a.vdom()), "the drag itself survives");
    assert!(!closed_geometry.live(), "dead geometry degrades to inert");
    assert!(
        !closed_geometry.eligible(),
        "dead eligibility degrades to false"
    );
    closed_geometry.set_eligible(false);

    // And the drag can still land at home.
    sim.move_to(tw.dom_a.vdom(), Point::new(100.0, 140.0));
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_A1));
    DROPS.with_borrow(|d| assert_eq!(d[0].0, "A"));
}

#[test]
fn origin_window_closing_aborts_its_drag() {
    let tw = two_windows(window_b);

    // A drag that ORIGINATES in window B, driven through the world's
    // custom-source API (begin_from is what Draggable calls at pickup).
    let world = tw.world;
    let key_b = tw.key_b;
    tw.dom_b.in_runtime(|| {
        world.start_from(
            key_b,
            DragStart::new("card".to_string(), Point::new(10.0, 10.0)),
        );
    });
    assert!(tw.dom_a.in_runtime(|| world.context().dragging()));

    // Its window closes mid-drag: the coordinate anchor is gone, abort.
    drop(tw.dom_b);
    assert!(!tw.dom_a.in_runtime(|| world.context().dragging()));
    assert!(tw.dom_a.in_runtime(|| world.context().payload().is_none()));
}

#[test]
fn exactly_one_window_presents_the_ghost() {
    let mut tw = two_windows(window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());

    // Pointer inside A: A presents, B doesn't.
    sim.move_to(tw.dom_a.vdom(), Point::new(100.0, 140.0));
    rerender_both(&mut tw);
    assert!(dioxus_ssr::render(tw.dom_a.vdom()).contains("GHOST"));
    assert!(!dioxus_ssr::render(tw.dom_b.vdom()).contains("GHOST"));

    // Pointer inside B: the ghost hands off, anchored in B's client px
    // (global (1200, 200) -> B-local (100, 100)).
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    rerender_both(&mut tw);
    let b_html = dioxus_ssr::render(tw.dom_b.vdom());
    assert!(!dioxus_ssr::render(tw.dom_a.vdom()).contains("GHOST"));
    assert!(b_html.contains("GHOST"));
    assert!(
        b_html.contains("left: 100px; top: 100px;"),
        "ghost anchored in B's own client px, got: {b_html}"
    );

    // Pointer outside every window: the origin window keeps the ghost.
    sim.move_to(tw.dom_a.vdom(), Point::new(5000.0, 5000.0));
    rerender_both(&mut tw);
    assert!(dioxus_ssr::render(tw.dom_a.vdom()).contains("GHOST"));
    assert!(!dioxus_ssr::render(tw.dom_b.vdom()).contains("GHOST"));
}

#[test]
fn cross_window_settle_presents_in_the_receiving_window() {
    let mut tw = two_windows(window_b_settling);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_B1));

    // B's overlay is settle-enabled, so the drop entered the settling
    // phase: no longer dragging, payload still readable for the ghost.
    let ctx = tw.world.context();
    assert!(!tw.dom_a.in_runtime(|| ctx.dragging()));
    assert!(tw.dom_a.in_runtime(|| ctx.settling().is_some()));
    assert_eq!(tw.world.settling_in(), Some(tw.key_b));
    assert!(tw.dom_a.in_runtime(|| ctx.payload().is_some()));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );

    // The RECEIVING window presents the glide.
    rerender_both(&mut tw);
    assert!(!dioxus_ssr::render(tw.dom_a.vdom()).contains("GHOST"));
    assert!(dioxus_ssr::render(tw.dom_b.vdom()).contains("GHOST"));

    // The glide completing resets everything (headless stand-in for the
    // overlay's transitionend).
    tw.dom_b.in_runtime(|| {
        assert!(!tw.world.finish_settle_from(tw.key_a));
        assert!(tw.world.finish_settle_from(tw.key_b));
    });
    tw.dom_b.render_immediate(&mut NoOpMutations);
    assert!(tw.dom_a.in_runtime(|| ctx.payload().is_none()));
    assert_eq!(tw.world.settling_in(), None);
}

#[test]
fn cancelling_a_committed_cross_window_settle_only_finishes_its_visual_phase() {
    let tw = two_windows_from(window_a_monitored, window_b_settling);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_B1));
    assert!(tw
        .dom_a
        .in_runtime(|| tw.world.context().settling().is_some()));
    assert_eq!(tw.world.settling_in(), Some(tw.key_b));

    tw.dom_a.in_runtime(|| tw.world.cancel_drag());

    TERMINALS.with_borrow(|events| assert_eq!(events.as_slice(), ["dropped"]));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );
    assert!(tw
        .dom_a
        .in_runtime(|| tw.world.context().payload().is_none()));
    assert!(tw
        .dom_a
        .in_runtime(|| tw.world.context().settling().is_none()));
    assert_eq!(tw.world.settling_in(), None);
    assert_eq!(tw.world.drag_session(), None);
    assert_eq!(tw.world.source_location(), None);
    assert_eq!(tw.world.over_location(), None);
    assert_eq!(tw.world.origin_window(), None);
}

#[test]
fn only_the_elected_window_can_finish_a_world_settle() {
    DROPS.with_borrow_mut(|drops| drops.clear());
    let mut dom_a = TestDom::new(window_a_settling);
    dom_a.rebuild_in_place();
    let world = WORLD.with_borrow(|slot| *slot).unwrap();
    let mut dom_b = TestDom::new(window_b_settling).with_root_context(world);
    dom_b.rebuild_in_place();
    let mut dom_c = TestDom::new(window_c_settling).with_root_context(world);
    dom_c.rebuild_in_place();
    let windows = world.windows();
    assert_eq!(windows.len(), 3);
    let (rec_a, rec_b, rec_c) = (windows[0], windows[1], windows[2]);
    dom_a.in_runtime(|| {
        rec_a.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(1.0),
        )
    });
    dom_b.in_runtime(|| {
        rec_b.geometry.set(
            GlobalPoint::new(1000.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(2.0),
        )
    });
    dom_c.in_runtime(|| {
        rec_c.geometry.set(
            GlobalPoint::new(2000.0, 0.0),
            Size::new(400.0, 400.0),
            ScaleFactor::new(1.0),
        )
    });
    let mut sim = drag_sim::<String>();
    sim.place(dom_a.vdom(), ZONE_A1, Rect::new(0.0, 100.0, 200.0, 80.0));
    sim.place_in(
        dom_a.vdom(),
        rec_b.key,
        ZONE_B1,
        Rect::new(50.0, 50.0, 100.0, 100.0),
    );
    sim.pick_up(dom_a.vdom(), "card".to_string());
    sim.move_to(dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.release(dom_a.vdom()), Some(ZONE_B1));
    assert_eq!(world.settling_in(), Some(rec_b.key));
    assert!(!world.finish_settle_from(rec_a.key));
    assert!(!world.finish_settle_from(rec_c.key));

    // A non-presenter may render and close without resetting B's glide.
    dom_a.rerender();
    dom_c.rerender();
    assert!(world.context().settling().is_some());
    drop(dom_c);
    assert!(world.context().settling().is_some());
    assert_eq!(world.settling_in(), Some(rec_b.key));

    // Closing the elected presenter leaves no transition listener, so its
    // owner cleanup finishes the settle.
    drop(dom_b);
    assert!(world.context().settling().is_none());
    assert!(world.context().payload().is_none());
    assert_eq!(world.settling_in(), None);
}

#[test]
fn receiver_settle_survives_origin_window_closing() {
    let tw = two_windows(window_b_settling);
    let mut sim = tw.sim;
    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_B1));
    assert_eq!(tw.world.settling_in(), Some(tw.key_b));

    drop(tw.dom_a);
    assert!(tw.world.context().settling().is_some());
    let mut dom_b = tw.dom_b;
    dom_b.rerender();
    let html = dioxus_ssr::render(dom_b.vdom());
    assert!(html.contains("GHOST"));
    assert!(
        html.contains("left: 100px; top: 100px"),
        "receiver lost the origin-independent settle anchor: {html}"
    );
    assert!(tw.world.finish_settle_from(tw.key_b));
    assert!(tw.world.context().payload().is_none());
    assert_eq!(tw.world.origin_window(), None);
}

#[test]
fn custom_world_settle_claim_and_finish_keep_metadata_coherent() {
    let tw = two_windows(window_b);
    let mut ctx = tw.world.context();
    tw.dom_a.in_runtime(|| {
        tw.world.start_from(
            tw.key_a,
            DragStart::new("custom".to_string(), Point::new(100.0, 140.0))
                .with_source(Some(ZONE_A1)),
        );
        tw.world.claim_settle(tw.key_b);
        assert!(ctx
            .take_settling(Rect::new(50.0, 50.0, 100.0, 100.0))
            .is_some());
    });
    assert_eq!(tw.world.settling_in(), Some(tw.key_b));
    assert!(!tw.world.finish_settle_from(tw.key_a));
    assert!(tw.world.finish_settle_from(tw.key_b));
    assert_eq!(tw.world.settling_in(), None);
    assert_eq!(tw.world.origin_window(), None);
    assert!(ctx.payload().is_none());
}

#[test]
fn claimless_legacy_settle_cannot_outlive_its_origin_window() {
    let tw = two_windows(window_b);
    let mut ctx = tw.world.context();
    tw.dom_a.in_runtime(|| {
        tw.world.start_from(
            tw.key_a,
            DragStart::new("legacy".to_string(), Point::new(100.0, 140.0))
                .with_source(Some(ZONE_A1)),
        );
        assert!(ctx
            .take_settling(Rect::new(50.0, 50.0, 100.0, 100.0))
            .is_some());
    });
    assert_eq!(tw.world.settling_in(), None, "legacy settle has no claim");

    drop(tw.dom_a);
    assert!(ctx.settling().is_none());
    assert!(ctx.payload().is_none());
    assert_eq!(tw.world.origin_window(), None);
}

#[test]
fn world_creator_closing_first_leaves_survivors_fully_functional() {
    // Bespoke setup: B carries the probe here, so the shared helper (whose
    // sim must belong to A) doesn't fit.
    DROPS.with_borrow_mut(|d| d.clear());
    let mut dom_a = TestDom::new(window_a);
    dom_a.rebuild_in_place();
    let world = WORLD.with_borrow(|w| *w).expect("window A created a world");
    let mut dom_b = TestDom::new(window_b_probed).with_root_context(world);
    dom_b.rebuild_in_place();
    let rec_b = dom_b.in_runtime(|| world.windows())[1];
    dom_b.in_runtime(|| {
        rec_b.geometry.set(
            GlobalPoint::new(1000.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(2.0),
        );
    });
    let sim = drag_sim::<String>(); // B's probe mounted last
    sim.place(dom_b.vdom(), ZONE_B1, Rect::new(50.0, 50.0, 100.0, 100.0));

    // The window that CREATED the world closes first. The world's state is
    // process-lived, so nothing the survivor renders from dies with it.
    drop(dom_a);
    assert_eq!(dom_b.in_runtime(|| world.windows().len()), 1);

    // B still renders, and a full drag arc inside B still works.
    dom_b.rerender();
    let mut sim = sim;
    sim.pick_up(dom_b.vdom(), "card".to_string());
    sim.move_to(dom_b.vdom(), Point::new(100.0, 100.0));
    assert_eq!(sim.over(dom_b.vdom()), Some(ZONE_B1));
    dom_b.rerender();
    let html = dioxus_ssr::render(dom_b.vdom());
    assert!(html.contains("data-over"));
    assert!(html.contains("GHOST"));
    assert_eq!(sim.release(dom_b.vdom()), Some(ZONE_B1));
    DROPS.with_borrow(|d| assert_eq!(d[0].0, "B"));
}

#[test]
fn host_side_tracking_drives_the_drag_where_webviews_are_blind() {
    let mut tw = two_windows(window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());

    // The glue's poller feeds global cursor positions: over window B's
    // zone (global (1200,200) = B-local (100,100)) the shared state
    // updates exactly as webview moves would have.
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));
    rerender_both(&mut tw);
    assert!(dioxus_ssr::render(tw.dom_b.vdom()).contains("data-over"));
    // The pointer is stored in ORIGIN-window client px (the anchor space).
    assert_eq!(
        tw.dom_a.in_runtime(|| tw.world.context().pointer()),
        Point::new(1200.0, 200.0),
    );

    // Over dead space: hover clears, drag continues.
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(5000.0, 5000.0)));
    assert_eq!(sim.over(tw.dom_a.vdom()), None);
    assert!(sim.dragging(tw.dom_a.vdom()));

    // A non-origin window's first event mid-drag means the button is up:
    // the glue completes the drop at that global position.
    let dropped = tw
        .dom_b
        .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(
        dropped,
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    assert!(!sim.dragging(tw.dom_a.vdom()));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );
    DROPS.with_borrow(|d| {
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].0, "B");
        assert_eq!(d[0].3, Point::new(100.0, 100.0), "B-local drop coords");
    });

    // Idempotence in the real ordering: a local webview pointerup arriving
    // after the host already delivered is a harmless no-op.
    assert_eq!(sim.release(tw.dom_a.vdom()), None);
    DROPS.with_borrow(|d| assert_eq!(d.len(), 1));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );

    // A repeated host echo is inert too.
    let host_echo = tw
        .dom_a
        .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(host_echo, GlobalDrop::Ignored);
    DROPS.with_borrow(|d| assert_eq!(d.len(), 1));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );

    // Host completion retired the source generation, so the same source can
    // immediately begin another gesture.
    sim.pick_up(tw.dom_a.vdom(), "card-again".to_string());
    assert!(sim.dragging(tw.dom_a.vdom()));
    tw.dom_a.in_runtime(|| tw.world.cancel_drag());
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![
            DragCompletion::Dropped,
            DragCompletion::Cancelled(CancelReason::User),
        ]
    );
}

#[test]
fn host_drive_uses_the_complete_drop_query_and_effect_policy() {
    let tw = two_windows(window_b_with_query_policy);
    let mut sim = tw.sim;
    sim.pick_up_from(tw.dom_a.vdom(), "card".to_string(), Some(ZONE_A1));
    tw.dom_a
        .in_runtime(|| tw.world.update_modifiers(Modifiers::CONTROL));

    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    EFFECTS.with_borrow(|effects| assert_eq!(effects.as_slice(), &[DropEffect::Copy]));
}

#[test]
fn host_release_honors_the_receiving_providers_recovery_radius() {
    let tw = two_windows(window_b_without_recovery);
    let mut sim = tw.sim;
    sim.pick_up(tw.dom_a.vdom(), "card".to_string());

    // B-local (160, 100), ten CSS px beyond a zone ending at x=150.
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1320.0, 200.0))),
        GlobalDrop::Missed
    );
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Cancelled(CancelReason::NoTarget)]
    );
    DROPS.with_borrow(|drops| assert!(drops.is_empty()));
}

#[test]
fn foreign_collision_receives_the_active_rect_in_destination_css_pixels() {
    let tw = two_windows(window_b_with_scaled_active_rect_detector);
    let mut sim = tw.sim;
    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    tw.dom_a.in_runtime(|| {
        let mut dnd = tw.world.context();
        dnd.set_source_rect(Some(Rect::new(0.0, 0.0, 200.0, 80.0)));
    });

    sim.move_to(tw.dom_a.vdom(), Point::new(1080.0, 200.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_B1));
}

#[test]
fn kill_switch_makes_host_drive_inert_and_reversible() {
    let mut tw = two_windows(window_b);
    let mut sim = tw.sim;

    assert!(
        tw.dom_a.in_runtime(|| tw.world.bridging_enabled()),
        "worlds default to bridging on"
    );
    tw.dom_a.in_runtime(|| tw.world.set_bridging(false));

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());

    // Host drive is inert at the world boundary, not merely unpolled: even
    // a custom host calling `track_global` directly moves nothing.
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(sim.over(tw.dom_a.vdom()), None);
    rerender_both(&mut tw);
    assert!(!dioxus_ssr::render(tw.dom_b.vdom()).contains("data-over"));

    // A host-reported release cannot deliver either; the drag survives for
    // the origin webview's own event paths.
    let dropped = tw
        .dom_b
        .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(dropped, GlobalDrop::Ignored);
    assert!(sim.dragging(tw.dom_a.vdom()));
    DROPS.with_borrow(|d| assert!(d.is_empty()));

    // Per-window drags stay fully alive - the modeled Wayland degradation,
    // not a dead app: the origin's local gesture hovers and drops normally.
    sim.move_to(tw.dom_a.vdom(), Point::new(100.0, 140.0));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_A1));
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_A1));
    DROPS.with_borrow(|d| assert_eq!(d.len(), 1));

    // Re-enabling restores cross-window drive for the next gesture.
    tw.dom_a.in_runtime(|| tw.world.set_bridging(true));
    sim.pick_up(tw.dom_a.vdom(), "card-2".to_string());
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));
    let dropped = tw
        .dom_b
        .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(
        dropped,
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    DROPS.with_borrow(|d| assert_eq!(d.len(), 2));
}

#[test]
fn local_completion_is_idempotent_with_a_late_host_echo() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_B1));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );
    DROPS.with_borrow(|drops| assert_eq!(drops.len(), 1));

    let host_echo = tw
        .dom_a
        .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(host_echo, GlobalDrop::Ignored);
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );
    DROPS.with_borrow(|drops| assert_eq!(drops.len(), 1));
}

#[test]
fn foreign_and_host_releases_fall_through_overlapping_rejector() {
    let tw = two_windows(window_b_with_overlapping_rejector);
    let mut sim = tw.sim;
    // The later registry record occupies the exact same rect but rejects every
    // payload. Hover may name it geometrically; release must select B1.
    sim.place_in(
        tw.dom_a.vdom(),
        tw.key_b,
        ZONE_B2,
        Rect::new(50.0, 50.0, 100.0, 100.0),
    );

    sim.pick_up(tw.dom_a.vdom(), "foreign".to_string());
    sim.move_to(tw.dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.release(tw.dom_a.vdom()), Some(ZONE_B1));

    sim.pick_up(tw.dom_a.vdom(), "host".to_string());
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped, DragCompletion::Dropped]
    );
    DROPS.with_borrow(|drops| {
        assert_eq!(drops.len(), 2);
        assert!(drops.iter().all(|drop| drop.2 == ZONE_B1));
    });
}

#[test]
fn receiver_reads_the_host_pointer_in_its_own_coordinate_space() {
    let mut tw = two_windows(window_b_edge);
    let mut sim = tw.sim;
    sim.pick_up(tw.dom_a.vdom(), "card".to_string());

    // Global (1200, 102) is B-local (100, 51): one pixel below B's top
    // edge. In origin-local coordinates y=102 would choose the bottom edge
    // of B's (50..150) rect, so this distinguishes the coordinate spaces.
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 102.0)));
    let joined_b = tw.world.joined(tw.key_b).expect("window B joined");
    assert_eq!(
        tw.dom_b.in_runtime(|| joined_b.local_pointer()),
        Some(Point::new(100.0, 51.0))
    );
    rerender_both(&mut tw);
    let html = dioxus_ssr::render(tw.dom_b.vdom());
    assert!(
        html.contains("data-edge=\"top\""),
        "receiver edge was wrong: {html}"
    );
}

#[test]
fn receiver_tree_intent_uses_the_receiver_local_pointer() {
    DROPS.with_borrow_mut(|drops| drops.clear());
    let mut dom_a = TestDom::new(window_a);
    dom_a.rebuild_in_place();
    let world = WORLD.with_borrow(|slot| *slot).unwrap();
    let mut dom_b = TestDom::new(window_b_tree).with_root_context(world);
    dom_b.rebuild_in_place();
    let windows = world.windows();
    let (rec_a, rec_b) = (windows[0], windows[1]);
    dom_a.in_runtime(|| {
        rec_a.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(1.0),
        )
    });
    dom_b.in_runtime(|| {
        rec_b.geometry.set(
            GlobalPoint::new(1000.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(2.0),
        )
    });
    let tree_zone = dom_b.in_runtime(|| rec_b.registry.records()[0].id);
    let mut sim = drag_sim::<String>();
    sim.place_in(
        dom_a.vdom(),
        rec_b.key,
        tree_zone,
        Rect::new(50.0, 50.0, 100.0, 100.0),
    );
    sim.pick_up(dom_a.vdom(), "card".to_string());

    // B-local y=51 is in the row's top quarter. The origin-local y=102
    // would resolve to the middle band and incorrectly report `into`.
    dom_a.in_runtime(|| world.track_global(GlobalPoint::new(1200.0, 102.0)));
    dom_b.rerender();
    let html = dioxus_ssr::render(dom_b.vdom());
    assert!(
        html.contains("data-intent=\"before\""),
        "receiver tree intent was wrong: {html}"
    );
}

#[test]
fn host_drop_applies_live_modifiers_and_resets_them_per_drag() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;
    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    tw.dom_a
        .in_runtime(|| tw.world.update_modifiers(Modifiers::CONTROL));
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );

    sim.pick_up(tw.dom_a.vdom(), "card-2".to_string());
    tw.dom_a
        .in_runtime(|| tw.world.update_modifiers(Modifiers::ALT));
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );

    sim.pick_up(tw.dom_a.vdom(), "card-3".to_string());
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    EFFECTS.with_borrow(|effects| {
        assert_eq!(
            effects.as_slice(),
            &[DropEffect::Copy, DropEffect::Link, DropEffect::Move]
        )
    });
}

#[test]
fn host_drive_cannot_hijack_a_keyboard_world_drag() {
    let tw = two_windows(window_b);
    let ctx = tw.world.context();
    tw.dom_a.in_runtime(|| {
        tw.world.start_from(
            tw.key_a,
            DragStart::new("keyboard".to_string(), Point::new(11.0, 12.0))
                .with_source(Some(ZONE_A1))
                .with_mode(DragMode::Keyboard),
        );
        tw.world.track_global(GlobalPoint::new(1200.0, 200.0));
        assert_eq!(
            tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0)),
            GlobalDrop::Ignored
        );
    });
    assert!(ctx.dragging());
    assert_eq!(ctx.pointer(), Point::new(11.0, 12.0));
    assert_eq!(ctx.over(), None);
    assert_eq!(tw.world.origin_window(), Some(tw.key_a));

    drop(tw.dom_a);
    assert!(!ctx.dragging());
    assert!(ctx.payload().is_none());
    assert_eq!(tw.world.origin_window(), None);
}

#[test]
fn source_success_is_committed_before_receiver_user_code() {
    let tw = two_windows(window_b_observes_committed_source);
    let mut sim = tw.sim;
    sim.pick_up_from(tw.dom_a.vdom(), "card".to_string(), Some(ZONE_A1));

    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );
    assert_eq!(tw.world.drag_session(), None);
}

#[test]
fn receiver_started_drag_does_not_inherit_finalized_source_session() {
    let tw = two_windows(window_b_starts_replacement_drag);
    let mut sim = tw.sim;
    sim.pick_up(tw.dom_a.vdom(), "original".to_string());

    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Dropped]
    );
    assert_eq!(tw.world.context().payload().as_deref(), Some("replacement"));
    assert!(tw.world.context().dragging());
    assert_eq!(tw.world.origin_window(), Some(tw.key_b));
    assert_eq!(tw.world.drag_session(), None);
    tw.dom_b.in_runtime(|| tw.world.cancel_drag());
}

#[test]
fn ineligible_window_is_excluded_without_losing_geometry() {
    let tw = two_windows(window_b);
    let rec_a = tw.world.record(tw.key_a).unwrap();
    let rec_b = tw.world.record(tw.key_b).unwrap();
    tw.dom_b.in_runtime(|| {
        rec_b.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(1.0),
        );
        rec_b.geometry.mark_focused();
    });
    let point = GlobalPoint::new(100.0, 100.0);
    assert_eq!(tw.world.window_under(point).map(|r| r.key), Some(tw.key_b));

    tw.dom_b.in_runtime(|| rec_b.geometry.set_eligible(false));
    assert!(!tw.dom_b.in_runtime(|| rec_b.geometry.live()));
    assert_eq!(tw.world.window_under(point).map(|r| r.key), Some(tw.key_a));
    assert_eq!(
        rec_b.geometry.to_client(GlobalPoint::new(100.0, 100.0)),
        Some(Point::new(100.0, 100.0)),
        "ineligibility must retain the last geometry"
    );

    tw.dom_b.in_runtime(|| rec_b.geometry.set_eligible(true));
    assert!(tw.dom_b.in_runtime(|| rec_b.geometry.live()));
    assert_eq!(tw.world.window_under(point).map(|r| r.key), Some(tw.key_b));
    assert!(rec_a.geometry.contains_global(point));
}

#[test]
fn live_geometry_status_reacts_when_capability_is_lost() {
    let tw = two_windows(window_b);
    let geometry = tw.world.record(tw.key_b).unwrap().geometry;
    let mut status = TestDom::new(geometry_status).with_root_context(geometry);
    status.rebuild_in_place();
    assert!(dioxus_ssr::render(status.vdom()).contains("live"));

    tw.dom_b.in_runtime(|| geometry.set_eligible(false));
    status.render_immediate(&mut NoOpMutations);
    assert!(dioxus_ssr::render(status.vdom()).contains("inert"));
}

#[test]
fn duplicate_zone_ids_are_qualified_by_window() {
    DROPS.with_borrow_mut(|drops| drops.clear());
    let mut dom_a = TestDom::new(window_a);
    dom_a.rebuild_in_place();
    let world = WORLD.with_borrow(|slot| *slot).unwrap();
    let mut dom_b = TestDom::new(window_b_duplicate_id).with_root_context(world);
    dom_b.rebuild_in_place();
    let windows = world.windows();
    let (rec_a, rec_b) = (windows[0], windows[1]);
    dom_a.in_runtime(|| {
        rec_a.geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(1.0),
        )
    });
    dom_b.in_runtime(|| {
        rec_b.geometry.set(
            GlobalPoint::new(1000.0, 0.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(2.0),
        )
    });
    let mut sim = drag_sim::<String>();
    sim.place(dom_a.vdom(), ZONE_A1, Rect::new(0.0, 100.0, 200.0, 80.0));
    sim.place_in(
        dom_a.vdom(),
        rec_b.key,
        ZONE_A1,
        Rect::new(50.0, 50.0, 100.0, 100.0),
    );
    sim.pick_up_from(dom_a.vdom(), "card".to_string(), Some(ZONE_A1));
    sim.move_to(dom_a.vdom(), Point::new(100.0, 140.0));
    assert_eq!(
        world.source_location(),
        Some(ZoneLocation {
            window: rec_a.key,
            zone: ZONE_A1,
        })
    );
    assert_eq!(
        world.over_location(),
        Some(ZoneLocation {
            window: rec_a.key,
            zone: ZONE_A1,
        })
    );
    dom_a.rerender();
    assert!(dioxus_ssr::render(dom_a.vdom()).contains("data-over"));

    // Move to the same legacy id in B. `DndContext::over()` stays equal,
    // so only the qualified location can transfer the highlight.
    sim.move_to(dom_a.vdom(), Point::new(1200.0, 200.0));
    assert_eq!(sim.over(dom_a.vdom()), Some(ZONE_A1));
    assert_eq!(
        world.over_location(),
        Some(ZoneLocation {
            window: rec_b.key,
            zone: ZONE_A1,
        })
    );
    dom_a.rerender();
    dom_b.rerender();
    assert!(!dioxus_ssr::render(dom_a.vdom()).contains("data-over"));
    assert!(dioxus_ssr::render(dom_b.vdom()).contains("data-over"));

    assert_eq!(sim.release(dom_a.vdom()), Some(ZONE_A1));
    assert_eq!(sim.completions(dom_a.vdom()), vec![DragCompletion::Dropped]);
    DROPS.with_borrow(|drops| {
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].0, "B", "qualified registry must receive the drop");
    });
}

#[test]
fn host_side_drop_outside_every_window_cancels() {
    let tw = two_windows(window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    assert_eq!(tw.world.origin_window(), tw.sim.window_key());
    let dropped = tw
        .dom_a
        .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(5000.0, 5000.0)));
    assert_eq!(dropped, GlobalDrop::Missed);
    assert!(!sim.dragging(tw.dom_a.vdom()));
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Cancelled(CancelReason::NoTarget)]
    );
    tw.dom_a.in_runtime(|| tw.world.cancel_drag());
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![DragCompletion::Cancelled(CancelReason::NoTarget)]
    );
    DROPS.with_borrow(|d| assert!(d.is_empty()));

    // The cancelled source is immediately reusable, and the replacement
    // owns a fresh completion generation.
    sim.pick_up(tw.dom_a.vdom(), "card-again".to_string());
    assert!(sim.dragging(tw.dom_a.vdom()));
    tw.dom_a.in_runtime(|| tw.world.cancel_drag());
    assert_eq!(
        sim.completions(tw.dom_a.vdom()),
        vec![
            DragCompletion::Cancelled(CancelReason::NoTarget),
            DragCompletion::Cancelled(CancelReason::User),
        ]
    );
}

#[test]
fn without_geometry_the_world_degrades_to_single_window_drags() {
    // Build both windows but never feed geometry: the Wayland story.
    DROPS.with_borrow_mut(|d| d.clear());
    let mut dom_a = TestDom::new(window_a);
    dom_a.rebuild_in_place();
    let world = WORLD.with_borrow(|w| *w).expect("window A created a world");
    let mut dom_b = TestDom::new(window_b).with_root_context(world);
    dom_b.rebuild_in_place();

    let mut sim = drag_sim::<String>();
    sim.place(dom_a.vdom(), ZONE_A1, Rect::new(0.0, 100.0, 200.0, 80.0));

    sim.pick_up(dom_a.vdom(), "card".to_string());
    sim.move_to(dom_a.vdom(), Point::new(100.0, 140.0));
    assert_eq!(
        sim.over(dom_a.vdom()),
        Some(ZONE_A1),
        "local hit-testing intact"
    );
    assert_eq!(sim.release(dom_a.vdom()), Some(ZONE_A1));
    DROPS.with_borrow(|d| assert_eq!(d[0].0, "A"));
    let _ = dom_b;
}

fn window_b_starts_replacement_on_cancel() -> Element {
    rsx! {
        DndProvider::<String> {
            CancelReplacementMonitor {}
            DropZone::<String> {
                id: ZONE_B1,
                on_drop: move |o: DropOutcome<String>| log_drop("B", &o),
                "zone-b"
            }
        }
    }
}

#[component]
fn CancelReplacementMonitor() -> Element {
    let joined = use_joined_window::<String>().expect("joined survivor");
    use_dnd_monitor::<String>(move |event| {
        if let DndEvent::Cancelled { drag, .. } = event {
            if drag.payload == "closing-origin" {
                joined.world.start_from(
                    joined.key,
                    DragStart::new("monitor-replacement".to_string(), Point::new(100.0, 100.0))
                        .with_source(Some(ZONE_B1)),
                );
            }
        }
    });
    rsx! {}
}

#[test]
fn origin_window_closing_preserves_monitor_started_replacement_drag() {
    let tw = two_windows(window_b_starts_replacement_on_cancel);
    let ctx = tw.world.context();
    tw.dom_a.in_runtime(|| {
        tw.world.start_from(
            tw.key_a,
            DragStart::new("closing-origin".to_string(), Point::new(50.0, 50.0))
                .with_source(Some(ZONE_A1)),
        );
    });

    // Closing origin window A cancels its drag; Window B's monitor
    // synchronously starts a replacement drag. `DndWorld::leave` must not
    // wipe the replacement drag's world state.
    drop(tw.dom_a);
    assert!(tw.dom_b.in_runtime(|| ctx.dragging()));
    assert_eq!(
        tw.dom_b.in_runtime(|| ctx.payload()).as_deref(),
        Some("monitor-replacement")
    );
    assert_eq!(tw.world.origin_window(), Some(tw.key_b));
    assert_eq!(
        tw.world.source_location(),
        Some(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    assert!(tw.world.global_pointer().is_some());
    tw.dom_b.in_runtime(|| tw.world.cancel_drag());
}

#[test]
fn origin_window_closing_finishes_settle_claimed_by_unknown_presenter() {
    let tw = two_windows(window_b);
    let mut ctx = tw.world.context();
    let unknown_presenter = WindowKey::auto();
    tw.dom_a.in_runtime(|| {
        tw.world.start_from(
            tw.key_a,
            DragStart::new("card".to_string(), Point::new(100.0, 140.0)).with_source(Some(ZONE_A1)),
        );
        tw.world.claim_settle(unknown_presenter);
        assert!(ctx
            .take_settling(Rect::new(50.0, 50.0, 100.0, 100.0))
            .is_some());
    });
    assert_eq!(tw.world.settling_in(), Some(unknown_presenter));

    // Unknown presenter is not joined; closing the origin must finish the
    // settle instead of stranding it forever.
    drop(tw.dom_a);
    assert!(tw.dom_b.in_runtime(|| ctx.settling().is_none()));
    assert!(tw.dom_b.in_runtime(|| ctx.payload().is_none()));
    assert_eq!(tw.world.settling_in(), None);
}

thread_local! {
    static MONITOR_SEEN_OVER: RefCell<Vec<Option<ZoneLocation>>> = const { RefCell::new(Vec::new()) };
}

fn window_a_reentering_leave_monitor() -> Element {
    let world = use_dnd_world::<String>();
    WORLD.with_borrow_mut(|slot| *slot = Some(world));
    rsx! {
        DndProvider::<String> {
            LeaveOrderProbe {}
            DragSimProbe::<String> {}
            DropZone::<String> {
                id: ZONE_A1,
                on_drop: move |o: DropOutcome<String>| log_drop("A", &o),
                "zone-a"
            }
        }
    }
}

#[component]
fn LeaveOrderProbe() -> Element {
    let joined = use_joined_window::<String>().expect("joined origin");
    use_dnd_monitor::<String>(move |event| {
        if let DndEvent::TargetChanged {
            previous: Some(ZONE_B1),
            current: None,
            ..
        } = event
        {
            MONITOR_SEEN_OVER.with_borrow_mut(|seen| seen.push(joined.world.over_location()));
            // Synchronously re-enter ZONE_A1 from the leave listener. If
            // `over_location` were cleared after `ctx.leave`, this would be
            // wiped back to None.
            joined.enter(joined.location(ZONE_A1));
        }
    });
    rsx! {}
}

#[test]
fn clear_hover_and_leave_clear_over_location_before_monitor_notification() {
    MONITOR_SEEN_OVER.with_borrow_mut(Vec::clear);
    let tw = two_windows_from(window_a_reentering_leave_monitor, window_b);
    let mut sim = tw.sim;

    sim.pick_up(tw.dom_a.vdom(), "card".to_string());
    // 1. Test `clear_hover`: move into B1, then out to dead space.
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(
        tw.world.over_location(),
        Some(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(5000.0, 5000.0)));
    assert_eq!(
        tw.world.over_location(),
        Some(ZoneLocation {
            window: tw.key_a,
            zone: ZONE_A1,
        }),
        "synchronous re-entry during clear_hover must survive"
    );

    // 2. Test `leave`: hover B1 again, then close window B.
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(
        tw.world.over_location(),
        Some(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    drop(tw.dom_b);
    assert_eq!(
        tw.world.over_location(),
        Some(ZoneLocation {
            window: tw.key_a,
            zone: ZONE_A1,
        }),
        "synchronous re-entry during window leave must survive"
    );
    MONITOR_SEEN_OVER.with_borrow(|seen| {
        assert_eq!(
            seen.as_slice(),
            &[None, None],
            "monitor must see over_location already cleared on both clear_hover and leave"
        );
    });
    tw.dom_a.in_runtime(|| tw.world.cancel_drag());
}

#[test]
fn world_metadata_readers_intersect_with_live_drag_state() {
    let tw = two_windows(window_b_settling);
    let mut sim = tw.sim;
    let joined_b = tw.world.joined(tw.key_b).expect("window B joined");

    sim.pick_up_from(tw.dom_a.vdom(), "card".to_string(), Some(ZONE_A1));
    tw.dom_a.in_runtime(|| {
        tw.world.update_modifiers(Modifiers::CONTROL);
        tw.world.track_global(GlobalPoint::new(1200.0, 200.0));
    });
    assert_eq!(tw.world.modifiers(), Modifiers::CONTROL);
    assert_eq!(
        tw.world.source_location(),
        Some(ZoneLocation {
            window: tw.key_a,
            zone: ZONE_A1,
        })
    );
    assert_eq!(
        tw.world.over_location(),
        Some(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    assert!(joined_b.is_over(ZONE_B1));

    // Direct context leave immediately clears world `over_location` and `is_over`.
    tw.dom_a.in_runtime(|| {
        let mut ctx = tw.world.context();
        ctx.leave(ZONE_B1);
    });
    assert_eq!(tw.world.over_location(), None);
    assert!(!joined_b.is_over(ZONE_B1));

    // Re-enter and drop into settling window B: modifiers, source_location, and
    // over_location must all clear when transitioning into settle.
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(
        tw.dom_b
            .in_runtime(|| tw.world.drop_at_global(GlobalPoint::new(1200.0, 200.0))),
        GlobalDrop::Delivered(ZoneLocation {
            window: tw.key_b,
            zone: ZONE_B1,
        })
    );
    assert!(tw
        .dom_a
        .in_runtime(|| tw.world.context().settling().is_some()));
    assert_eq!(tw.world.modifiers(), Modifiers::empty());
    assert_eq!(tw.world.source_location(), None);
    assert_eq!(tw.world.over_location(), None);
    assert!(!joined_b.is_over(ZONE_B1));
    assert!(tw
        .dom_b
        .in_runtime(|| tw.world.finish_settle_from(tw.key_b)));

    // Direct `ctx.cancel()` without calling `world.cancel_drag()` must also
    // make all world metadata readers return empty/None.
    sim.pick_up_from(tw.dom_a.vdom(), "card-2".to_string(), Some(ZONE_A1));
    tw.dom_a.in_runtime(|| {
        tw.world.update_modifiers(Modifiers::ALT);
        tw.world.track_global(GlobalPoint::new(1200.0, 200.0));
        let mut ctx = tw.world.context();
        ctx.cancel();
    });
    assert_eq!(tw.world.modifiers(), Modifiers::empty());
    assert_eq!(tw.world.source_location(), None);
    assert_eq!(tw.world.over_location(), None);
    assert!(!joined_b.is_over(ZONE_B1));
}

#[test]
fn stationary_modifier_change_updates_hover_and_proposed_effect() {
    let tw = two_windows(window_b_with_query_policy);
    let mut sim = tw.sim;
    sim.pick_up_from(tw.dom_a.vdom(), "card".to_string(), Some(ZONE_A1));

    // Hover over Copy-only ZONE_B1 without holding Ctrl: rejected.
    tw.dom_a
        .in_runtime(|| tw.world.track_global(GlobalPoint::new(1200.0, 200.0)));
    assert_eq!(sim.over(tw.dom_a.vdom()), None);

    // Press Ctrl with stationary cursor: hover and proposed effect update
    // immediately without waiting for another pointer move.
    tw.dom_a
        .in_runtime(|| tw.world.update_modifiers(Modifiers::CONTROL));
    assert_eq!(sim.over(tw.dom_a.vdom()), Some(ZONE_B1));

    // Release Ctrl with stationary cursor: hover clears immediately.
    tw.dom_a
        .in_runtime(|| tw.world.update_modifiers(Modifiers::empty()));
    assert_eq!(sim.over(tw.dom_a.vdom()), None);
    tw.dom_a.in_runtime(|| tw.world.cancel_drag());
}
