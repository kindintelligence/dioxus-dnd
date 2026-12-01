//! Deterministic hot-path performance and allocation regression tests.
//!
//! Assertions track callback counts, clone/comparison counts, render counts,
//! and structural invariants rather than wall-clock timings so CI stays fast
//! and flake-free.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::core::{ElementId, NoOpMutations};
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, DragSimProbe};

// --- Minimal headless DOM / pointer harness ------------------------------

#[derive(Default)]
struct ElementIdTracker {
    by_id: HashMap<String, ElementId>,
    listeners: Vec<(&'static str, ElementId)>,
}

impl dioxus::core::WriteMutations for ElementIdTracker {
    fn append_children(&mut self, _id: ElementId, _m: usize) {}
    fn assign_node_id(&mut self, _path: &'static [u8], _id: ElementId) {}
    fn create_placeholder(&mut self, _id: ElementId) {}
    fn create_text_node(&mut self, _value: &str, _id: ElementId) {}
    fn load_template(&mut self, _template: dioxus::core::Template, _index: usize, _id: ElementId) {}
    fn replace_node_with(&mut self, _id: ElementId, _m: usize) {}
    fn replace_placeholder_with_nodes(&mut self, _path: &'static [u8], _m: usize) {}
    fn insert_nodes_after(&mut self, _id: ElementId, _m: usize) {}
    fn insert_nodes_before(&mut self, _id: ElementId, _m: usize) {}
    fn set_attribute(
        &mut self,
        name: &'static str,
        _ns: Option<&'static str>,
        value: &dioxus::core::AttributeValue,
        id: ElementId,
    ) {
        if name == "id" {
            if let dioxus::core::AttributeValue::Text(text) = value {
                self.by_id.insert(text.clone(), id);
            }
        }
    }
    fn set_node_text(&mut self, _value: &str, _id: ElementId) {}
    fn create_event_listener(&mut self, name: &'static str, id: ElementId) {
        self.listeners.push((name, id));
    }
    fn remove_event_listener(&mut self, _name: &'static str, _id: ElementId) {}
    fn remove_node(&mut self, _id: ElementId) {}
    fn push_root(&mut self, _id: ElementId) {}
}

#[derive(Clone)]
struct TestMounted {
    rect: Rc<Cell<Rect>>,
    reads: Rc<Cell<usize>>,
}

impl TestMounted {
    fn new(rect: Rect, reads: Rc<Cell<usize>>) -> Self {
        Self {
            rect: Rc::new(Cell::new(rect)),
            reads,
        }
    }
}

impl dioxus::html::RenderedElementBacking for TestMounted {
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
        let rect = self.rect.get();
        self.reads.set(self.reads.get() + 1);
        Box::pin(async move {
            Ok(dioxus::html::geometry::PixelsRect::new(
                dioxus::html::geometry::euclid::Point2D::new(rect.x, rect.y),
                dioxus::html::geometry::PixelsSize::new(rect.width, rect.height),
            ))
        })
    }
}

#[derive(Clone)]
struct TestPointer {
    pointer_id: i32,
    client: Point,
    modifiers: Modifiers,
    held: dioxus::html::input_data::MouseButtonSet,
    trigger: Option<dioxus::html::input_data::MouseButton>,
}

impl dioxus::html::InteractionLocation for TestPointer {
    fn client_coordinates(&self) -> dioxus::html::geometry::ClientPoint {
        dioxus::html::geometry::ClientPoint::new(self.client.x, self.client.y)
    }
    fn screen_coordinates(&self) -> dioxus::html::geometry::ScreenPoint {
        dioxus::html::geometry::ScreenPoint::new(self.client.x, self.client.y)
    }
    fn page_coordinates(&self) -> dioxus::html::geometry::PagePoint {
        dioxus::html::geometry::PagePoint::new(self.client.x, self.client.y)
    }
}

impl dioxus::html::InteractionElementOffset for TestPointer {
    fn element_coordinates(&self) -> dioxus::html::geometry::ElementPoint {
        dioxus::html::geometry::ElementPoint::new(0.0, 0.0)
    }
}

impl dioxus::html::ModifiersInteraction for TestPointer {
    fn modifiers(&self) -> Modifiers {
        self.modifiers
    }
}

impl dioxus::html::PointerInteraction for TestPointer {
    fn held_buttons(&self) -> dioxus::html::input_data::MouseButtonSet {
        self.held
    }
    fn trigger_button(&self) -> Option<dioxus::html::input_data::MouseButton> {
        self.trigger
    }
}

impl dioxus::html::HasPointerData for TestPointer {
    fn pointer_id(&self) -> i32 {
        self.pointer_id
    }
    fn width(&self) -> f64 {
        1.0
    }
    fn height(&self) -> f64 {
        1.0
    }
    fn pressure(&self) -> f32 {
        0.5
    }
    fn tangential_pressure(&self) -> f32 {
        0.0
    }
    fn tilt_x(&self) -> i32 {
        0
    }
    fn tilt_y(&self) -> i32 {
        0
    }
    fn twist(&self) -> i32 {
        0
    }
    fn pointer_type(&self) -> String {
        "mouse".to_string()
    }
    fn is_primary(&self) -> bool {
        true
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct PerfEventConverter;

impl dioxus::html::HtmlEventConverter for PerfEventConverter {
    fn convert_animation_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::AnimationData {
        unimplemented!()
    }
    fn convert_before_input_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::BeforeInputData {
        unimplemented!()
    }
    fn convert_cancel_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::CancelData {
        unimplemented!()
    }
    fn convert_clipboard_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::ClipboardData {
        unimplemented!()
    }
    fn convert_composition_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::CompositionData {
        unimplemented!()
    }
    fn convert_drag_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::DragData {
        unimplemented!()
    }
    fn convert_focus_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::FocusData {
        unimplemented!()
    }
    fn convert_form_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::FormData {
        unimplemented!()
    }
    fn convert_image_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ImageData {
        unimplemented!()
    }
    fn convert_keyboard_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::KeyboardData {
        unimplemented!()
    }
    fn convert_media_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::MediaData {
        unimplemented!()
    }
    fn convert_mounted_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::MountedData {
        let data = event
            .downcast::<TestMounted>()
            .expect("TestMounted payload")
            .clone();
        dioxus::html::MountedData::new(data)
    }
    fn convert_mouse_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::MouseData {
        unimplemented!()
    }
    fn convert_pointer_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::PointerData {
        let data = event
            .downcast::<TestPointer>()
            .expect("TestPointer payload")
            .clone();
        dioxus::html::PointerData::new(data)
    }
    fn convert_resize_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ResizeData {
        unimplemented!()
    }
    fn convert_scroll_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ScrollData {
        unimplemented!()
    }
    fn convert_selection_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::SelectionData {
        unimplemented!()
    }
    fn convert_toggle_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ToggleData {
        unimplemented!()
    }
    fn convert_touch_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::TouchData {
        unimplemented!()
    }
    fn convert_transition_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::TransitionData {
        unimplemented!()
    }
    fn convert_visible_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::VisibleData {
        unimplemented!()
    }
    fn convert_wheel_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::WheelData {
        unimplemented!()
    }
}

fn init_event_converter() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        dioxus::html::set_event_converter(Box::new(PerfEventConverter));
    });
}

fn dispatch_mounted(dom: &mut VirtualDom, target: ElementId, data: TestMounted) {
    init_event_converter();
    let payload: Rc<dyn std::any::Any> =
        Rc::new(dioxus::html::PlatformEventData::new(Box::new(data)));
    let event = Event::new(payload, false);
    dom.runtime().handle_event("mounted", event, target);
    dom.process_events();
}

fn dispatch_pointer(dom: &mut VirtualDom, target: ElementId, name: &str, data: TestPointer) {
    init_event_converter();
    let payload: Rc<dyn std::any::Any> =
        Rc::new(dioxus::html::PlatformEventData::new(Box::new(data)));
    let event = Event::new(payload, true);
    dom.runtime().handle_event(name, event, target);
    dom.process_events();
}

fn flush_dom(dom: &mut VirtualDom, ids: &mut ElementIdTracker) {
    for _ in 0..4 {
        dom.process_events();
        dom.render_immediate(ids);
    }
}

// --- 1. Geometric pre-filtering over 200 zones ---------------------------

#[test]
fn zone_registry_resolve_hover_skips_distant_callbacks_over_200_zones() {
    #[derive(Clone, Props)]
    struct GridProps {
        accepts_calls: Rc<Cell<usize>>,
        query_calls: Rc<Cell<usize>>,
    }
    impl PartialEq for GridProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.accepts_calls, &other.accepts_calls)
                && Rc::ptr_eq(&self.query_calls, &other.query_calls)
        }
    }

    fn app(props: GridProps) -> Element {
        let accepts_calls = props.accepts_calls.clone();
        let query_calls = props.query_calls.clone();
        rsx! {
            DndProvider::<u32> {
                for idx in 0..200u32 {
                    {
                        let accepts_calls = accepts_calls.clone();
                        let query_calls = query_calls.clone();
                        rsx! {
                            DropZone::<u32> {
                                key: "{idx}",
                                id: ZoneId::new(idx + 1),
                                accepts: move |_payload: u32| {
                                    accepts_calls.set(accepts_calls.get() + 1);
                                    true
                                },
                                accepts_query: move |_query: DropQuery<u32>| {
                                    query_calls.set(query_calls.get() + 1);
                                    true
                                },
                                on_drop: move |_| {},
                                "z-{idx}"
                            }
                        }
                    }
                }
                DragSimProbe::<u32> {}
            }
        }
    }

    let accepts_calls = Rc::new(Cell::new(0usize));
    let query_calls = Rc::new(Cell::new(0usize));
    let mut dom = VirtualDom::new_with_props(
        app,
        GridProps {
            accepts_calls: accepts_calls.clone(),
            query_calls: query_calls.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    for row in 0..10usize {
        for col in 0..20usize {
            let id = ZoneId::new((row * 20 + col + 1) as u32);
            sim.place(
                &dom,
                id,
                Rect::new(col as f64 * 50.0, row as f64 * 50.0, 40.0, 40.0),
            );
        }
    }

    sim.pick_up(&dom, 7);
    rerender(&mut dom);
    // Count only resolve_hover invocations during the pointer sweep.
    accepts_calls.set(0);
    query_calls.set(0);

    let mut hits = 0usize;
    let mut misses = 0usize;
    for step in 0..50usize {
        let col = (step * 7) % 20;
        let row = (step * 3) % 10;
        if step % 3 == 0 {
            // 10px gap between columns (x in [col*50 + 40, col*50 + 50)).
            let point = Point::new(col as f64 * 50.0 + 45.0, row as f64 * 50.0 + 20.0);
            sim.move_to(&dom, point);
            assert_eq!(sim.over(&dom), None, "gap at step {step} should miss");
            misses += 1;
        } else {
            let expected = ZoneId::new((row * 20 + col + 1) as u32);
            let point = Point::new(col as f64 * 50.0 + 20.0, row as f64 * 50.0 + 20.0);
            sim.move_to(&dom, point);
            assert_eq!(
                sim.over(&dom),
                Some(expected),
                "step {step} should hit zone {expected}"
            );
            hits += 1;
        }
    }

    let total_calls = accepts_calls.get() + query_calls.get();
    assert_eq!(hits + misses, 50);
    assert_eq!(
        accepts_calls.get(),
        hits,
        "accepts should run once per geometric hit, never on distant zones"
    );
    assert_eq!(
        query_calls.get(),
        hits,
        "accepts_query should run once per geometric hit, never on distant zones"
    );
    assert!(
        total_calls <= 100,
        "expected <= 100 total callbacks across 50 moves over 200 zones, got {total_calls}"
    );
}

// --- 2. Sticky retention skips callbacks beyond recovery_radius ----------

#[test]
fn zone_registry_sticky_retention_skips_callbacks_beyond_recovery_radius() {
    #[derive(Clone, Props)]
    struct StickyProps {
        accepts_calls: Rc<Cell<usize>>,
        query_calls: Rc<Cell<usize>>,
    }
    impl PartialEq for StickyProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.accepts_calls, &other.accepts_calls)
                && Rc::ptr_eq(&self.query_calls, &other.query_calls)
        }
    }

    fn app(props: StickyProps) -> Element {
        let accepts_calls = props.accepts_calls.clone();
        let query_calls = props.query_calls.clone();
        let policy = ReleasePolicy::default()
            .with_retention(HoverRetention::Sticky)
            .with_recovery_radius(48.0);
        rsx! {
            DndProvider::<u32> {
                release: policy,
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    accepts: move |_payload: u32| {
                        accepts_calls.set(accepts_calls.get() + 1);
                        true
                    },
                    accepts_query: move |_query: DropQuery<u32>| {
                        query_calls.set(query_calls.get() + 1);
                        true
                    },
                    on_drop: move |_| {},
                    "sticky"
                }
                DragSimProbe::<u32> {}
            }
        }
    }

    let accepts_calls = Rc::new(Cell::new(0usize));
    let query_calls = Rc::new(Cell::new(0usize));
    let mut dom = VirtualDom::new_with_props(
        app,
        StickyProps {
            accepts_calls: accepts_calls.clone(),
            query_calls: query_calls.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    sim.place(&dom, ZoneId::new(1), Rect::new(0.0, 0.0, 100.0, 100.0));
    sim.pick_up(&dom, 99);

    // Enter zone directly, then drift 20px outside (within 48px recovery_radius).
    sim.move_to(&dom, Point::new(50.0, 50.0));
    assert_eq!(sim.over(&dom), Some(ZoneId::new(1)));
    sim.move_to(&dom, Point::new(120.0, 50.0));
    assert_eq!(
        sim.over(&dom),
        Some(ZoneId::new(1)),
        "sticky retention should hold hover inside recovery_radius"
    );

    // Move 200px beyond the right edge; distance check must short-circuit before callbacks.
    accepts_calls.set(0);
    query_calls.set(0);
    sim.move_to(&dom, Point::new(300.0, 50.0));
    assert_eq!(
        sim.over(&dom),
        None,
        "hover must clear outside recovery_radius"
    );
    assert_eq!(
        accepts_calls.get(),
        0,
        "accepts must not be called on a far miss beyond recovery_radius"
    );
    assert_eq!(
        query_calls.get(),
        0,
        "accepts_query must not be called on a far miss beyond recovery_radius"
    );
}

// --- 3. SelectionOrder O(1) clone and pointer-identity equality ----------

#[test]
fn selection_order_clone_and_equality_do_not_clone_elements_over_10k_items() {
    #[derive(Debug)]
    struct CountingKey {
        id: u32,
        clones: Rc<Cell<usize>>,
        comparisons: Rc<Cell<usize>>,
    }

    impl Clone for CountingKey {
        fn clone(&self) -> Self {
            self.clones.set(self.clones.get() + 1);
            Self {
                id: self.id,
                clones: self.clones.clone(),
                comparisons: self.comparisons.clone(),
            }
        }
    }

    impl PartialEq for CountingKey {
        fn eq(&self, other: &Self) -> bool {
            self.comparisons.set(self.comparisons.get() + 1);
            self.id == other.id
        }
    }

    let clones = Rc::new(Cell::new(0usize));
    let comparisons = Rc::new(Cell::new(0usize));

    let make_items = |count: u32, mutate_last: bool| -> Vec<CountingKey> {
        (0..count)
            .map(|id| CountingKey {
                id: if mutate_last && id + 1 == count {
                    id + 1
                } else {
                    id
                },
                clones: clones.clone(),
                comparisons: comparisons.clone(),
            })
            .collect()
    };

    let order = SelectionOrder::from(make_items(10_000, false));
    clones.set(0);
    comparisons.set(0);

    for _ in 0..1_000 {
        let cloned = order.clone();
        assert!(cloned == order);
    }

    assert_eq!(
        clones.get(),
        0,
        "cloning SelectionOrder must bump Rc count without cloning elements"
    );
    assert_eq!(
        comparisons.get(),
        0,
        "comparing cloned SelectionOrder handles must short-circuit via Rc::ptr_eq"
    );

    let equal_distinct = SelectionOrder::from(make_items(10_000, false));
    assert!(order == equal_distinct);
    assert_eq!(comparisons.get(), 10_000);

    comparisons.set(0);
    let unequal_distinct = SelectionOrder::from(make_items(10_000, true));
    assert!(order != unequal_distinct);
    assert_eq!(comparisons.get(), 10_000);
}

// --- 4. DndMonitor single- and multi-listener FIFO burst -----------------

#[test]
fn dnd_monitor_single_and_multi_listener_burst_preserves_fifo_order() {
    #[derive(Debug, Clone, PartialEq)]
    enum EventTag {
        Started,
        Moved(i32),
        TargetChanged(Option<ZoneId>, Option<ZoneId>),
        Dropped(ZoneId),
        Cancelled,
    }

    fn tag_event(ev: DndEvent<u32>) -> EventTag {
        match ev {
            DndEvent::Started(_) => EventTag::Started,
            DndEvent::Moved(snap) => EventTag::Moved(snap.pointer.x as i32),
            DndEvent::TargetChanged {
                previous, current, ..
            } => EventTag::TargetChanged(previous, current),
            DndEvent::Dropped(receipt) => EventTag::Dropped(receipt.outcome.to),
            DndEvent::Cancelled { .. } => EventTag::Cancelled,
            _ => unreachable!("unexpected DndEvent variant"),
        }
    }

    #[derive(Clone, Props)]
    struct ListenerProps {
        index: usize,
        per_listener: Rc<RefCell<Vec<Vec<EventTag>>>>,
        global_order: Rc<RefCell<Vec<(usize, EventTag)>>>,
    }
    impl PartialEq for ListenerProps {
        fn eq(&self, other: &Self) -> bool {
            self.index == other.index
                && Rc::ptr_eq(&self.per_listener, &other.per_listener)
                && Rc::ptr_eq(&self.global_order, &other.global_order)
        }
    }

    #[component]
    fn MonitorListener(props: ListenerProps) -> Element {
        let index = props.index;
        let per_listener = props.per_listener.clone();
        let global_order = props.global_order.clone();
        use_dnd_monitor::<u32>(move |event| {
            let tag = tag_event(event);
            per_listener.borrow_mut()[index].push(tag.clone());
            global_order.borrow_mut().push((index, tag));
        });
        rsx! {}
    }

    #[derive(Clone, Props)]
    struct BurstProps {
        listener_count: usize,
        per_listener: Rc<RefCell<Vec<Vec<EventTag>>>>,
        global_order: Rc<RefCell<Vec<(usize, EventTag)>>>,
    }
    impl PartialEq for BurstProps {
        fn eq(&self, other: &Self) -> bool {
            self.listener_count == other.listener_count
                && Rc::ptr_eq(&self.per_listener, &other.per_listener)
                && Rc::ptr_eq(&self.global_order, &other.global_order)
        }
    }

    fn burst_app(props: BurstProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    on_drop: move |_| {},
                    "target"
                }
                for index in 0..props.listener_count {
                    MonitorListener {
                        key: "{index}",
                        index,
                        per_listener: props.per_listener.clone(),
                        global_order: props.global_order.clone(),
                    }
                }
                DragSimProbe::<u32> {}
            }
        }
    }

    for listener_count in [1usize, 5usize] {
        let per_listener = Rc::new(RefCell::new(vec![Vec::new(); listener_count]));
        let global_order = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            burst_app,
            BurstProps {
                listener_count,
                per_listener: per_listener.clone(),
                global_order: global_order.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut sim = drag_sim::<u32>();
        sim.place(&dom, ZoneId::new(1), Rect::new(0.0, 0.0, 300.0, 100.0));
        sim.pick_up(&dom, 1);

        for step in 1..=200i32 {
            sim.move_to(&dom, Point::new(f64::from(step), 50.0));
        }
        assert_eq!(sim.release(&dom), Some(ZoneId::new(1)));

        let mut expected = Vec::with_capacity(203);
        expected.push(EventTag::Started);
        expected.push(EventTag::Moved(1));
        expected.push(EventTag::TargetChanged(None, Some(ZoneId::new(1))));
        for step in 2..=200i32 {
            expected.push(EventTag::Moved(step));
        }
        expected.push(EventTag::Dropped(ZoneId::new(1)));

        let logs = per_listener.borrow();
        for (idx, log) in logs.iter().enumerate() {
            assert_eq!(
                log, &expected,
                "listener {idx}/{listener_count} diverged from expected FIFO sequence"
            );
        }

        // Each event must fan out to listeners 0..listener_count in FIFO order.
        let global = global_order.borrow();
        assert_eq!(global.len(), expected.len() * listener_count);
        for (ev_ix, ev_tag) in expected.iter().enumerate() {
            for listener_ix in 0..listener_count {
                assert_eq!(
                    &global[ev_ix * listener_count + listener_ix],
                    &(listener_ix, ev_tag.clone())
                );
            }
        }
    }
}

// --- 5. Proposed effect toggles do not re-render dragging-only readers ---

#[test]
fn proposed_effect_updates_do_not_rerender_dragging_only_subscribers() {
    #[derive(Clone, Props)]
    struct WatcherProps {
        renders: Rc<Cell<usize>>,
    }
    impl PartialEq for WatcherProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.renders, &other.renders)
        }
    }

    #[component]
    fn DraggingWatcher(props: WatcherProps) -> Element {
        let dnd = use_dnd::<u32>();
        let active = dnd.dragging();
        props.renders.set(props.renders.get() + 1);
        rsx! { span { "{active}" } }
    }

    #[derive(Clone, Props)]
    struct EffectAppProps {
        dragging_renders: Rc<Cell<usize>>,
        effect_evals: Rc<Cell<usize>>,
        seen_effects: Rc<RefCell<Vec<DropEffect>>>,
    }
    impl PartialEq for EffectAppProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dragging_renders, &other.dragging_renders)
                && Rc::ptr_eq(&self.effect_evals, &other.effect_evals)
                && Rc::ptr_eq(&self.seen_effects, &other.seen_effects)
        }
    }

    fn app(props: EffectAppProps) -> Element {
        let effect_evals = props.effect_evals.clone();
        let seen_effects = props.seen_effects.clone();
        rsx! {
            DndProvider::<u32> {
                Draggable::<u32> {
                    id: "effect-source",
                    payload: 1u32,
                    effect: DropEffect::Move,
                    "source"
                }
                DraggingWatcher { renders: props.dragging_renders.clone() }
                // Unmeasured/unhovered DropZone subscribes to proposed_effect during
                // render (via data-active evaluation) but not to pointer coordinates.
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    accepts_query: move |query: DropQuery<u32>| {
                        effect_evals.set(effect_evals.get() + 1);
                        seen_effects.borrow_mut().push(query.proposed_effect);
                        query.proposed_effect == DropEffect::Copy
                    },
                    on_drop: move |_| {},
                    "effect-watcher"
                }
            }
        }
    }

    let dragging_renders = Rc::new(Cell::new(0usize));
    let effect_evals = Rc::new(Cell::new(0usize));
    let seen_effects = Rc::new(RefCell::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        app,
        EffectAppProps {
            dragging_renders: dragging_renders.clone(),
            effect_evals: effect_evals.clone(),
            seen_effects: seen_effects.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let source_id = *ids.by_id.get("effect-source").expect("draggable id");
    let primary_held = dioxus::html::input_data::MouseButtonSet::from(
        dioxus::html::input_data::MouseButton::Primary,
    );

    // Begin a real pointer drag past the 8px activation threshold.
    dispatch_pointer(
        &mut dom,
        source_id,
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(0.0, 0.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    dispatch_pointer(
        &mut dom,
        source_id,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(20.0, 0.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: None,
        },
    );
    flush_dom(&mut dom, &mut ids);

    let dragging_baseline = dragging_renders.get();
    assert!(
        dragging_baseline >= 2,
        "DraggingWatcher must have rendered on mount and drag start"
    );
    effect_evals.set(0);
    seen_effects.borrow_mut().clear();

    // Toggle Ctrl (Copy) vs none (Move) 10 times at a stationary pointer so
    // only proposed_effect changes.
    for toggle in 0..10usize {
        let modifiers = if toggle % 2 == 0 {
            Modifiers::CONTROL
        } else {
            Modifiers::empty()
        };
        dispatch_pointer(
            &mut dom,
            source_id,
            "pointermove",
            TestPointer {
                pointer_id: 1,
                client: Point::new(20.0, 0.0),
                modifiers,
                held: primary_held,
                trigger: None,
            },
        );
        dom.render_immediate(&mut NoOpMutations);
    }

    assert_eq!(
        effect_evals.get(),
        10,
        "proposed_effect subscriber must re-render on each of the 10 toggles"
    );
    let expected_effects: Vec<DropEffect> = (0..10)
        .map(|i| {
            if i % 2 == 0 {
                DropEffect::Copy
            } else {
                DropEffect::Move
            }
        })
        .collect();
    assert_eq!(*seen_effects.borrow(), expected_effects);
    assert_eq!(
        dragging_renders.get(),
        dragging_baseline,
        "DraggingWatcher must have 0 extra re-renders when only proposed_effect changes"
    );
}

// --- 6. TreeNodeTarget without accepts registers no accepts_query --------

#[test]
fn tree_node_target_100_nodes_without_accepts_registers_no_accepts_query() {
    #[derive(Clone, Props)]
    struct TreeProps {
        registry: Rc<Cell<Option<ZoneRegistry<u32>>>>,
        drops: Rc<RefCell<Vec<TreeDropEvent<u32>>>>,
    }
    impl PartialEq for TreeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.registry, &other.registry) && Rc::ptr_eq(&self.drops, &other.drops)
        }
    }

    #[component]
    fn RegistryProbe(registry: Rc<Cell<Option<ZoneRegistry<u32>>>>) -> Element {
        let reg = use_zone_registry::<u32>();
        registry.set(Some(reg));
        rsx! {}
    }

    fn app(props: TreeProps) -> Element {
        let drops = props.drops.clone();
        rsx! {
            DndProvider::<u32> {
                for idx in 0..100u64 {
                    {
                        let drops = drops.clone();
                        rsx! {
                            TreeNodeTarget::<u32> {
                                key: "{idx}",
                                node: NodeId(idx + 1),
                                on_drop: move |ev| drops.borrow_mut().push(ev),
                                "node-{idx}"
                            }
                        }
                    }
                }
                RegistryProbe { registry: props.registry.clone() }
                DragSimProbe::<u32> {}
            }
        }
    }

    let registry_slot = Rc::new(Cell::new(None));
    let drops = Rc::new(RefCell::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        app,
        TreeProps {
            registry: registry_slot.clone(),
            drops: drops.clone(),
        },
    );
    dom.rebuild_in_place();

    let registry = registry_slot.get().expect("registry probe mounted");
    let records = dom.in_runtime(|| registry.records());
    assert_eq!(records.len(), 100);
    assert!(
        records.iter().all(|record| record.accepts.is_none()),
        "TreeNodeTarget without accepts must register no accepts callback"
    );

    let mut sim = drag_sim::<u32>();
    for (idx, record) in records.iter().enumerate() {
        sim.place(
            &dom,
            record.id,
            Rect::new(0.0, idx as f64 * 32.0, 240.0, 28.0),
        );
    }

    sim.pick_up(&dom, 42);
    for step in 0..25usize {
        let target_row = step * 4;
        let expected_zone = records[target_row].id;
        sim.move_to(&dom, Point::new(120.0, target_row as f64 * 32.0 + 14.0));
        assert_eq!(
            sim.over(&dom),
            Some(expected_zone),
            "step {step} should hover row {target_row}"
        );
    }

    // Drop on the last visited row (row 96, NodeId(97)) at its vertical center.
    let expected_last_zone = records[96].id;
    assert_eq!(sim.release(&dom), Some(expected_last_zone));
    assert_eq!(
        *drops.borrow(),
        vec![TreeDropEvent::new(42, NodeId(97), DropIntent::Into)]
    );
}

// --- 7. SortableList 64 items: deterministic boundaries & reversal -------

fn active_drop_target_index(html: &str) -> Option<usize> {
    let marker = r#"data-drop-target="true""#;
    let start = html.find(marker)?;
    let rest = &html[start..];
    let item_marker = "item-";
    let item_start = rest.find(item_marker)? + item_marker.len();
    let digits: String = rest[item_start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

#[test]
fn sortable_list_64_items_deterministic_boundaries_and_direction_reversal() {
    const ITEM_COUNT: usize = 64;
    const ROW_HEIGHT: f64 = 40.0;

    #[derive(Clone, Props)]
    struct SortProps {
        sorts: Rc<RefCell<Vec<SortEvent>>>,
    }
    impl PartialEq for SortProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.sorts, &other.sorts)
        }
    }

    fn app(props: SortProps) -> Element {
        let sorts = props.sorts.clone();
        rsx! {
            SortableList {
                id: "perf-sort-list",
                len: ITEM_COUNT,
                render: move |ix| rsx! { span { "item-{ix}" } },
                on_sort: move |ev| sorts.borrow_mut().push(ev),
            }
        }
    }

    let sorts = Rc::new(RefCell::new(Vec::<SortEvent>::new()));
    let mut dom = VirtualDom::new_with_props(
        app,
        SortProps {
            sorts: sorts.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let container_id = *ids.by_id.get("perf-sort-list").expect("container id");
    let row_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, id)| *name == "mounted" && *id != container_id)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(row_ids.len(), ITEM_COUNT);

    let total_reads = Rc::new(Cell::new(0usize));
    dispatch_mounted(
        &mut dom,
        container_id,
        TestMounted::new(
            Rect::new(0.0, 0.0, 200.0, ITEM_COUNT as f64 * ROW_HEIGHT),
            total_reads.clone(),
        ),
    );
    let mut rects_map = HashMap::with_capacity(ITEM_COUNT);
    for (ix, row_id) in row_ids.iter().copied().enumerate() {
        let rect = Rect::new(0.0, ix as f64 * ROW_HEIGHT, 200.0, ROW_HEIGHT);
        rects_map.insert(ix, rect);
        dispatch_mounted(
            &mut dom,
            row_id,
            TestMounted::new(rect, total_reads.clone()),
        );
    }
    flush_dom(&mut dom, &mut ids);

    let primary_held = dioxus::html::input_data::MouseButtonSet::from(
        dioxus::html::input_data::MouseButton::Primary,
    );

    // Press row 0 at its center.
    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 20.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    flush_dom(&mut dom, &mut ids);
    let reads_after_down = total_reads.get();

    // Sweep downward across exact shared boundaries, midpoint hysteresis,
    // bottom edge, and then reverse direction upward.
    let trajectory: &[(f64, Option<usize>, &str)] = &[
        // Exact boundary between row 29 [1160, 1200] and row 30 [1200, 1240] -> lower index 29.
        (1200.0, Some(29), "exact downward boundary 29|30"),
        // Upper half of row 30 (before midpoint 1220) holds at 29.
        (1210.0, Some(29), "downward midpoint hysteresis on row 30"),
        // Lower half of row 30 crosses midpoint -> 30.
        (1230.0, Some(30), "cross row 30 midpoint"),
        // Exact boundary between row 62 [2480, 2520] and row 63 [2520, 2560] -> lower index 62.
        (2520.0, Some(62), "exact downward boundary 62|63"),
        // Lower half of final row 63 -> 63.
        (2545.0, Some(63), "final row 63"),
        // Upward reversal jump: lower half of row 10 [400, 440] settles at adjacent slot 11 until midpoint 420.
        (430.0, Some(11), "upward midpoint hysteresis on row 10"),
        // Upper half of row 10 crosses midpoint -> 10.
        (410.0, Some(10), "upward cross row 10 midpoint"),
        // Exact boundary 9|10 (y=400): row 9 owns boundary with pos=40 (not < 20), holds 10.
        (400.0, Some(10), "exact upward boundary 9|10 holds 10"),
        // Upper half of row 9 -> 9.
        (370.0, Some(9), "upward cross row 9 midpoint"),
    ];

    let mut helper_over: Option<usize> = None;
    for &(y, expected_over, label) in trajectory {
        let point = Point::new(100.0, y);
        helper_over =
            dioxus_dnd::sortable::pointer_target(&rects_map, 0, helper_over, point, Axis::Vertical);
        assert_eq!(
            helper_over, expected_over,
            "pointer_target mismatch at {label} (y={y})"
        );

        dispatch_pointer(
            &mut dom,
            container_id,
            "pointermove",
            TestPointer {
                pointer_id: 1,
                client: point,
                modifiers: Modifiers::empty(),
                held: primary_held,
                trigger: None,
            },
        );
        flush_dom(&mut dom, &mut ids);
        let html = dioxus_ssr::render(&dom);
        assert_eq!(
            active_drop_target_index(&html),
            expected_over,
            "SortableList mismatch at {label} (y={y})"
        );
    }

    assert_eq!(
        total_reads.get(),
        reads_after_down,
        "pointermove sweep across 64 rows must not re-measure DOM rects"
    );

    dispatch_pointer(
        &mut dom,
        container_id,
        "pointerup",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 370.0),
            modifiers: Modifiers::empty(),
            held: dioxus::html::input_data::MouseButtonSet::empty(),
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    flush_dom(&mut dom, &mut ids);

    assert_eq!(*sorts.borrow(), vec![SortEvent::new(0, 9)]);
}
