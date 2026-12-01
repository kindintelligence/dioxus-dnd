//! Wave 7 locked red-phase regression tests covering sortable priority
//! inheritance, reentrant hover replacement fencing, `FirstMatch` recovery
//! collision routing, `FlipItem(Td)` / landmark `Draggable` semantics,
//! live-preview late-rect backfill and cross-group selection-order updates,
//! reactivity/performance/modifier edge cases, and documentation/gallery parity.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use dioxus::core::ElementId;
use dioxus::html::input_data::{MouseButton, MouseButtonSet};
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, DragSimProbe};

// --- Minimal headless DOM / event harness -----------------------------------

#[derive(Default)]
struct ElementIdTracker {
    by_id: HashMap<String, ElementId>,
    by_test_id: HashMap<String, ElementId>,
}

impl ElementIdTracker {
    fn id(&self, key: &str) -> ElementId {
        *self
            .by_id
            .get(key)
            .or_else(|| self.by_test_id.get(key))
            .unwrap_or_else(|| panic!("element `{key}` not found in tracked mutations"))
    }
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
        if let dioxus::core::AttributeValue::Text(text) = value {
            match name {
                "id" => {
                    self.by_id.insert(text.clone(), id);
                }
                "data-test-id" => {
                    self.by_test_id.insert(text.clone(), id);
                }
                _ => {}
            }
        }
    }
    fn set_node_text(&mut self, _value: &str, _id: ElementId) {}
    fn create_event_listener(&mut self, _name: &'static str, _id: ElementId) {}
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
    held: MouseButtonSet,
    trigger: Option<MouseButton>,
}

impl TestPointer {
    fn primary_down(pointer_id: i32, client: Point) -> Self {
        Self {
            pointer_id,
            client,
            modifiers: Modifiers::empty(),
            held: MouseButtonSet::from(MouseButton::Primary),
            trigger: Some(MouseButton::Primary),
        }
    }

    fn primary_move(pointer_id: i32, client: Point) -> Self {
        Self {
            pointer_id,
            client,
            modifiers: Modifiers::empty(),
            held: MouseButtonSet::from(MouseButton::Primary),
            trigger: None,
        }
    }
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
    fn held_buttons(&self) -> MouseButtonSet {
        self.held
    }
    fn trigger_button(&self) -> Option<MouseButton> {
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

struct Wave7EventConverter;

impl dioxus::html::HtmlEventConverter for Wave7EventConverter {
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
        dioxus::html::set_event_converter(Box::new(Wave7EventConverter));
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

fn poll_pending_work(dom: &mut VirtualDom) -> bool {
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = std::pin::pin!(dom.wait_for_work());
    Pin::as_mut(&mut fut).poll(&mut cx).is_ready()
}

fn flush(dom: &mut VirtualDom) {
    for _ in 0..8 {
        rerender(dom);
        if !poll_pending_work(dom) {
            break;
        }
    }
    rerender(dom);
}

fn flush_dom(dom: &mut VirtualDom, ids: &mut ElementIdTracker) {
    for _ in 0..8 {
        dom.process_events();
        dom.render_immediate(ids);
        if !poll_pending_work(dom) {
            break;
        }
    }
    dom.process_events();
    dom.render_immediate(ids);
}

fn slice_around(text: &str, pos: usize, before: usize, after: usize) -> &str {
    let mut start = pos.saturating_sub(before);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (pos + after).min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    &text[start..end]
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

#[derive(Debug)]
struct PerfKey {
    id: u32,
    clones: Rc<Cell<usize>>,
}

impl PerfKey {
    fn new(id: u32, clones: Rc<Cell<usize>>) -> Self {
        Self { id, clones }
    }
}

impl Clone for PerfKey {
    fn clone(&self) -> Self {
        self.clones.set(self.clones.get() + 1);
        Self {
            id: self.id,
            clones: self.clones.clone(),
        }
    }
}

impl PartialEq for PerfKey {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for PerfKey {}

impl Hash for PerfKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

// ============================================================================
// 1. SortableGroup and SortableCollection priority inherited by SortableItems
// ============================================================================

#[test]
fn sortable_group_and_collection_priority_inherited_by_items() {
    let mut failures = Vec::new();

    // Part A: SortableGroup with priority: 10 overlapping a priority: 0 background DropZone.
    {
        const BG: ZoneId = ZoneId::new(100);
        const G: SortableGroupId = SortableGroupId::new(1);

        #[derive(Clone, Props)]
        struct GroupProps {
            reorders: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
            bg_drops: Rc<Cell<usize>>,
        }
        impl PartialEq for GroupProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.reorders, &other.reorders)
                    && Rc::ptr_eq(&self.bg_drops, &other.bg_drops)
            }
        }

        fn app(props: GroupProps) -> Element {
            let reorders = props.reorders.clone();
            let bg_drops = props.bg_drops.clone();
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    DropZone::<SortablePayload<u32>> {
                        id: BG,
                        priority: 0,
                        label: "bg",
                        on_drop: move |_| {
                            bg_drops.set(bg_drops.get() + 1);
                        },
                        "bg"
                    }
                    SortableGroup::<u32> {
                        id: G,
                        priority: 10,
                        label: "high-group",
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            reorders.borrow_mut().push(ev);
                        },
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            label: "item-1",
                            class: "item-1",
                            "item-1"
                        }
                        SortableItem::<u32> {
                            id: 2u32,
                            position: 1,
                            label: "item-2",
                            class: "item-2",
                            "item-2"
                        }
                    }
                }
            }
        }

        let reorders = Rc::new(RefCell::new(Vec::new()));
        let bg_drops = Rc::new(Cell::new(0usize));
        let mut dom = VirtualDom::new_with_props(
            app,
            GroupProps {
                reorders: reorders.clone(),
                bg_drops: bg_drops.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.place(&dom, BG, Rect::new(0.0, 0.0, 300.0, 300.0));
        sim.place_by_label(&dom, "high-group", Rect::new(0.0, 0.0, 200.0, 200.0));
        sim.place_by_label(&dom, "item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
        sim.place_by_label(&dom, "item-2", Rect::new(0.0, 40.0, 200.0, 40.0));

        sim.pick_up(&dom, SortablePayload::new(G, 1, 0));
        sim.move_to(&dom, Point::new(100.0, 45.0));
        flush(&mut dom);

        let html = dioxus_ssr::render(&dom);
        let item2_tag = open_tag_with(&html, "div", r#"class="item-2""#);
        if !item2_tag.contains(r#"data-edge="top""#) {
            failures.push(format!(
                "Part A (SortableGroup): expected data-edge=\"top\" on item-2, got <div {item2_tag}>"
            ));
        }

        let _ = sim.release(&dom);
        flush(&mut dom);

        let events = reorders.borrow();
        if events.len() != 1 || events[0].target != DropPlacement::Before(2) {
            failures.push(format!(
                "Part A (SortableGroup): expected single reorder DropPlacement::Before(2), got {events:?}"
            ));
        }
        if bg_drops.get() != 0 {
            failures.push(format!(
                "Part A (SortableGroup): expected 0 BG drops, got {}",
                bg_drops.get()
            ));
        }
    }

    // Part B: SortableCollection with priority: 10 overlapping a priority: 0 background DropZone.
    {
        const BG2: ZoneId = ZoneId::new(101);
        const G2: SortableGroupId = SortableGroupId::new(2);

        #[derive(Clone, Props)]
        struct ColProps {
            reorders: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
            bg_drops: Rc<Cell<usize>>,
        }
        impl PartialEq for ColProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.reorders, &other.reorders)
                    && Rc::ptr_eq(&self.bg_drops, &other.bg_drops)
            }
        }

        fn app(props: ColProps) -> Element {
            let reorders = props.reorders.clone();
            let bg_drops = props.bg_drops.clone();
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    DropZone::<SortablePayload<u32>> {
                        id: BG2,
                        priority: 0,
                        label: "bg-col",
                        on_drop: move |_| {
                            bg_drops.set(bg_drops.get() + 1);
                        },
                        "bg-col"
                    }
                    SortableCollection::<u32> {
                        id: G2,
                        priority: 10,
                        label: "high-col",
                        items: vec![10u32, 20u32],
                        item_key: move |k: u32| k.to_string(),
                        item_label: move |k: u32| format!("col-item-{k}"),
                        render: move |k: u32| rsx! { span { "col-{k}" } },
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            reorders.borrow_mut().push(ev);
                        },
                    }
                }
            }
        }

        let reorders = Rc::new(RefCell::new(Vec::new()));
        let bg_drops = Rc::new(Cell::new(0usize));
        let mut dom = VirtualDom::new_with_props(
            app,
            ColProps {
                reorders: reorders.clone(),
                bg_drops: bg_drops.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.place(&dom, BG2, Rect::new(0.0, 0.0, 300.0, 300.0));
        sim.place_by_label(&dom, "high-col", Rect::new(0.0, 0.0, 200.0, 200.0));
        sim.place_by_label(&dom, "col-item-10", Rect::new(0.0, 0.0, 200.0, 40.0));
        sim.place_by_label(&dom, "col-item-20", Rect::new(0.0, 40.0, 200.0, 40.0));

        sim.pick_up(&dom, SortablePayload::new(G2, 10, 0));
        sim.move_to(&dom, Point::new(100.0, 45.0));
        flush(&mut dom);

        let html = dioxus_ssr::render(&dom);
        if !html.contains(r#"data-edge="top""#) {
            failures.push(format!(
                "Part B (SortableCollection): expected data-edge=\"top\" while hovering top half of col-item-20: {html}"
            ));
        }

        let _ = sim.release(&dom);
        flush(&mut dom);

        let events = reorders.borrow();
        if events.len() != 1 || events[0].target != DropPlacement::Before(20) {
            failures.push(format!(
                "Part B (SortableCollection): expected single reorder DropPlacement::Before(20), got {events:?}"
            ));
        }
        if bg_drops.get() != 0 {
            failures.push(format!(
                "Part B (SortableCollection): expected 0 BG drops, got {}",
                bg_drops.get()
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "sortable priority inheritance failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ============================================================================
// 2. update_drag_hover fences reentrant replacement drag started in `accepts`
// ============================================================================

#[test]
fn update_drag_hover_fences_reentrant_replacement_drag() {
    const ZONE: ZoneId = ZoneId::new(1);

    #[derive(Clone, Props)]
    struct ReentrantProps {
        armed: Rc<Cell<bool>>,
        dnd_handle: Rc<Cell<Option<DndContext<u32>>>>,
    }
    impl PartialEq for ReentrantProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.armed, &other.armed) && Rc::ptr_eq(&self.dnd_handle, &other.dnd_handle)
        }
    }

    #[component]
    fn ReentrantZone(props: ReentrantProps) -> Element {
        let mut dnd = use_dnd::<u32>();
        props.dnd_handle.set(Some(dnd));
        let armed = props.armed.clone();
        rsx! {
            DropZone::<u32> {
                id: ZONE,
                accepts: move |payload: u32| {
                    if payload == 1 {
                        if armed.replace(false) {
                            dnd.start(
                                999u32,
                                None,
                                Point::new(500.0, 500.0),
                                Point::default(),
                                DropEffect::Move,
                                DragMode::Pointer(PointerKind::Mouse),
                            );
                        }
                        true
                    } else if payload == 2 {
                        if armed.replace(false) {
                            dnd.start(
                                998u32,
                                None,
                                Point::new(500.0, 500.0),
                                Point::default(),
                                DropEffect::Move,
                                DragMode::Pointer(PointerKind::Mouse),
                            );
                        }
                        false
                    } else {
                        false
                    }
                },
                on_drop: move |_| {},
                "zone-1"
            }
        }
    }

    fn app(props: ReentrantProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                ReentrantZone {
                    armed: props.armed,
                    dnd_handle: props.dnd_handle,
                }
            }
        }
    }

    let armed = Rc::new(Cell::new(false));
    let dnd_handle = Rc::new(Cell::new(None::<DndContext<u32>>));
    let mut dom = VirtualDom::new_with_props(
        app,
        ReentrantProps {
            armed: armed.clone(),
            dnd_handle: dnd_handle.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let dnd = dnd_handle.get().expect("DndContext captured");
    let mut sim = drag_sim::<u32>();
    sim.place(&dom, ZONE, Rect::new(0.0, 0.0, 100.0, 100.0));

    let mut failures = Vec::new();

    // Case A: accepts(1) synchronously replaces drag 1 with drag 999 at (500, 500) and returns true.
    sim.pick_up(&dom, 1u32);
    armed.set(true);
    sim.move_to(&dom, Point::new(50.0, 50.0));
    if sim.payload(&dom) != Some(999) {
        failures.push(format!(
            "Case A: expected active payload Some(999), got {:?}",
            sim.payload(&dom)
        ));
    }
    if sim.over(&dom).is_some() {
        failures.push(format!(
            "Case A: replacement drag 999 must not inherit Zone 1 hover, got {:?}",
            sim.over(&dom)
        ));
    }
    let rejected_a = dom.in_runtime(|| dnd.rejected_over());
    if !rejected_a.is_empty() {
        failures.push(format!(
            "Case A: replacement drag 999 must have empty rejected_over, got {rejected_a:?}"
        ));
    }
    sim.cancel(&dom);

    // Case B: accepts(2) synchronously replaces drag 2 with drag 998 at (500, 500) and returns false.
    sim.pick_up(&dom, 2u32);
    armed.set(true);
    sim.move_to(&dom, Point::new(50.0, 50.0));
    if sim.payload(&dom) != Some(998) {
        failures.push(format!(
            "Case B: expected active payload Some(998), got {:?}",
            sim.payload(&dom)
        ));
    }
    if sim.over(&dom).is_some() {
        failures.push(format!(
            "Case B: replacement drag 998 must not inherit hover, got {:?}",
            sim.over(&dom)
        ));
    }
    let rejected_b = dom.in_runtime(|| dnd.rejected_over());
    if !rejected_b.is_empty() {
        failures.push(format!(
            "Case B: replacement drag 998 must not inherit rejected_over from replaced drag 2, got {rejected_b:?}"
        ));
    }
    sim.cancel(&dom);

    assert!(
        failures.is_empty(),
        "reentrant update_drag_hover fencing failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ============================================================================
// 3. FirstMatch([PointerWithin, ClosestCorners]) uses ClosestCorners in recovery
// ============================================================================

#[test]
fn first_match_pointer_within_closest_corners_uses_closest_corners_in_recovery() {
    const ZONE_A: ZoneId = ZoneId::new(1);
    const ZONE_B: ZoneId = ZoneId::new(2);
    let rect_a = Rect::new(0.0, 0.0, 200.0, 100.0);
    let rect_b = Rect::new(100.0, 115.0, 10.0, 10.0);
    let near_miss = Point::new(100.0, 105.0);
    let inside_a = Point::new(100.0, 50.0);

    let mut failures = Vec::new();

    // Part A: Pure rank_collisions check.
    let cand_a = ZoneCandidate::new(ZONE_A, rect_a, 0);
    let cand_b = ZoneCandidate::new(ZONE_B, rect_b, 1);
    let ranked = rank_collisions(
        CollisionDetector::FirstMatch(vec![
            CollisionStrategy::PointerWithin,
            CollisionStrategy::ClosestCorners,
        ]),
        CollisionRequest::new(near_miss, 1u32, vec![cand_a, cand_b]).with_max_distance(48.0),
    );
    if ranked.first().map(|c| c.zone) != Some(ZONE_B) {
        failures.push(format!(
            "Part A (rank_collisions): expected Zone B ({ZONE_B}) via ClosestCorners recovery, got {ranked:?}"
        ));
    }

    // Part B & Part C: End-to-end inside DndProvider with ReleasePolicy::first_match.
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                release: ReleasePolicy::first_match(vec![
                    CollisionStrategy::PointerWithin,
                    CollisionStrategy::ClosestCorners,
                ])
                .with_recovery_radius(48.0),
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZONE_A,
                    on_drop: move |_| {},
                    "A"
                }
                DropZone::<u32> {
                    id: ZONE_B,
                    on_drop: move |_| {},
                    "B"
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<u32>();
    sim.place(&dom, ZONE_A, rect_a);
    sim.place(&dom, ZONE_B, rect_b);

    // Part B: near miss at (100, 105) -> ClosestCorners picks B.
    sim.pick_up(&dom, 1u32);
    sim.move_to(&dom, near_miss);
    let dropped_near = sim.release(&dom);
    if dropped_near != Some(ZONE_B) {
        failures.push(format!(
            "Part B (DndProvider recovery): expected release -> Some({ZONE_B}), got {dropped_near:?}"
        ));
    }

    // Part C: exact hit inside A at (100, 50) -> PointerWithin still wins with A.
    sim.pick_up(&dom, 1u32);
    sim.move_to(&dom, inside_a);
    let dropped_inside = sim.release(&dom);
    if dropped_inside != Some(ZONE_A) {
        failures.push(format!(
            "Part C (exact hit sanity): expected release -> Some({ZONE_A}), got {dropped_inside:?}"
        ));
    }

    assert!(
        failures.is_empty(),
        "FirstMatch([PointerWithin, ClosestCorners]) failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ============================================================================
// 4. FlipItem(Td) outside DndProvider and landmark Draggable roles
// ============================================================================

#[test]
fn flip_item_td_outside_provider_and_landmark_draggable_roles() {
    let mut failures = Vec::new();

    // Part A: FlipItem(Td) and FlipItem(Li) without any ancestor DndProvider.
    {
        fn td_app() -> Element {
            rsx! {
                FlipItem {
                    epoch: 0,
                    as_tag: ElementTag::Td,
                    "cell"
                }
            }
        }
        let mut td_dom = VirtualDom::new(td_app);
        td_dom.rebuild_in_place();
        let td_html = dioxus_ssr::render(&td_dom);
        if !td_html.starts_with("<td") || !td_html.contains("<style") || !td_html.ends_with("</td>")
        {
            failures.push(format!(
                "Part A (FlipItem Td): expected HTML starting with `<td` and containing `<style>` inside `<td>...</td>`, got:\n{td_html}"
            ));
        }

        fn li_app() -> Element {
            rsx! {
                FlipItem {
                    epoch: 0,
                    as_tag: ElementTag::Li,
                    "row"
                }
            }
        }
        let mut li_dom = VirtualDom::new(li_app);
        li_dom.rebuild_in_place();
        let li_html = dioxus_ssr::render(&li_dom);
        if !li_html.starts_with("<li") || !li_html.contains("<style") || !li_html.ends_with("</li>")
        {
            failures.push(format!(
                "Part A (FlipItem Li): expected HTML starting with `<li` and containing `<style>` inside `<li>...</li>`, got:\n{li_html}"
            ));
        }
    }

    // Part B: Landmark/sectioning Draggable tags must NOT emit role="button"; Div/Span MUST.
    {
        fn roles_app() -> Element {
            rsx! {
                DndProvider::<u32> {
                    Draggable::<u32> { payload: 1, as_tag: ElementTag::Article, class: "tag-article", "article" }
                    Draggable::<u32> { payload: 2, as_tag: ElementTag::Section, class: "tag-section", "section" }
                    Draggable::<u32> { payload: 3, as_tag: ElementTag::Nav, class: "tag-nav", "nav" }
                    Draggable::<u32> { payload: 4, as_tag: ElementTag::Main, class: "tag-main", "main" }
                    Draggable::<u32> { payload: 5, as_tag: ElementTag::Aside, class: "tag-aside", "aside" }
                    Draggable::<u32> { payload: 6, as_tag: ElementTag::Header, class: "tag-header", "header" }
                    Draggable::<u32> { payload: 7, as_tag: ElementTag::Footer, class: "tag-footer", "footer" }
                    Draggable::<u32> { payload: 8, as_tag: ElementTag::Div, class: "tag-div", "div" }
                    Draggable::<u32> { payload: 9, as_tag: ElementTag::Span, class: "tag-span", "span" }
                }
            }
        }

        let mut dom = VirtualDom::new(roles_app);
        dom.rebuild_in_place();
        flush(&mut dom);
        let html = dioxus_ssr::render(&dom);

        for (tag, marker) in [
            ("article", r#"class="tag-article""#),
            ("section", r#"class="tag-section""#),
            ("nav", r#"class="tag-nav""#),
            ("main", r#"class="tag-main""#),
            ("aside", r#"class="tag-aside""#),
            ("header", r#"class="tag-header""#),
            ("footer", r#"class="tag-footer""#),
        ] {
            let open = open_tag_with(&html, tag, marker);
            if open.contains(r#"role="button""#) || open.contains("role=button") {
                failures.push(format!(
                    "Part B (landmark role): <{tag}> must not emit role=\"button\": <{tag} {open}>"
                ));
            }
        }

        for (tag, marker) in [
            ("div", r#"class="tag-div""#),
            ("span", r#"class="tag-span""#),
        ] {
            let open = open_tag_with(&html, tag, marker);
            if !open.contains(r#"role="button""#) {
                failures.push(format!(
                    "Part B (generic role): <{tag}> must emit role=\"button\": <{tag} {open}>"
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "FlipItem Td / landmark Draggable role failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ============================================================================
// 5. live_preview backfills late-measured rect & selected_batch tracks reorder
// ============================================================================

#[test]
fn live_preview_backfills_late_measured_rect_and_selected_batch_tracks_cross_group_reorder() {
    let mut failures = Vec::new();

    // Part A: late-measured base_rects in SortableGroup live_preview.
    {
        const G: SortableGroupId = SortableGroupId::new(10);

        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableGroup::<u32> {
                        id: G,
                        live_preview: true,
                        label: "g",
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            label: "i1",
                            class: "lp-item-1",
                            "i1"
                        }
                        SortableItem::<u32> {
                            id: 2u32,
                            position: 1,
                            label: "i2",
                            class: "lp-item-2",
                            "i2"
                        }
                        SortableItem::<u32> {
                            id: 3u32,
                            position: 2,
                            label: "i3",
                            class: "lp-item-3",
                            "i3"
                        }
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.place_by_label(&dom, "g", Rect::new(0.0, 0.0, 200.0, 120.0));
        sim.place_by_label(&dom, "i1", Rect::new(0.0, 0.0, 200.0, 40.0));
        // Intentionally leave i2 unmeasured initially!
        sim.place_by_label(&dom, "i3", Rect::new(0.0, 80.0, 200.0, 40.0));

        // Pick up item 1 and hover top half of i3 (Before(3)): displaces i2 up by -40px once measured.
        sim.pick_up(&dom, SortablePayload::new(G, 1, 0));
        sim.move_to(&dom, Point::new(100.0, 90.0));
        flush(&mut dom);

        let before_html = dioxus_ssr::render(&dom);
        let i2_before = open_tag_with(&before_html, "div", r#"class="lp-item-2""#);
        if i2_before.contains("translate3d(0px, -40px, 0") {
            failures.push(format!(
                "Part A (precondition): unmeasured i2 unexpectedly already translated: <div {i2_before}>"
            ));
        }

        // Now measure i2 mid-drag and move 1px INSIDE the same Before(3) slot.
        sim.place_by_label(&dom, "i2", Rect::new(0.0, 40.0, 200.0, 40.0));
        sim.move_to(&dom, Point::new(100.0, 91.0));
        flush(&mut dom);

        let after_html = dioxus_ssr::render(&dom);
        let i2_after = open_tag_with(&after_html, "div", r#"class="lp-item-2""#);
        if !i2_after.contains("translate3d(0px, -40px, 0") {
            failures.push(format!(
                "Part A (late-measured backfill): expected i2 to contain `translate3d(0px, -40px, 0)` after late measurement, got <div {i2_after}>"
            ));
        }
        sim.cancel(&dom);
    }

    // Part B: cross-group Selection reorder with identical HashSet membership
    // (both mutating the same Selection and swapping to a Selection with identical
    // set membership in reversed cross-group order).
    {
        const GA: SortableGroupId = SortableGroupId::new(20);
        const GB: SortableGroupId = SortableGroupId::new(21);

        #[derive(Clone, Props)]
        struct SelProps {
            sel_a_out: Rc<Cell<Option<Signal<Vec<u32>>>>>,
            use_b_out: Rc<Cell<Option<Signal<bool>>>>,
        }
        impl PartialEq for SelProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.sel_a_out, &other.sel_a_out)
                    && Rc::ptr_eq(&self.use_b_out, &other.use_b_out)
            }
        }

        fn app(props: SelProps) -> Element {
            let sel_a_sig = use_signal(|| vec![1u32, 2u32, 10u32]);
            let sel_b_sig = use_signal(|| vec![2u32, 1u32, 10u32]);
            let use_b = use_signal(|| false);
            props.sel_a_out.set(Some(sel_a_sig));
            props.use_b_out.set(Some(use_b));
            let sel_a = use_selection_from_signal(sel_a_sig);
            let sel_b = use_selection_from_signal(sel_b_sig);
            let selection = if use_b() { sel_b } else { sel_a };
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableGroup::<u32> {
                        id: GA,
                        selection,
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 10u32,
                            position: 0,
                            "data-test-id": "item-10",
                            "item-10"
                        }
                    }
                    SortableGroup::<u32> {
                        id: GB,
                        selection,
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            "data-test-id": "item-1",
                            "item-1"
                        }
                        SortableItem::<u32> {
                            id: 2u32,
                            position: 1,
                            "data-test-id": "item-2",
                            "item-2"
                        }
                    }
                }
            }
        }

        let sel_a_out = Rc::new(Cell::new(None::<Signal<Vec<u32>>>));
        let use_b_out = Rc::new(Cell::new(None::<Signal<bool>>));
        let mut dom = VirtualDom::new_with_props(
            app,
            SelProps {
                sel_a_out: sel_a_out.clone(),
                use_b_out: use_b_out.clone(),
            },
        );
        let mut ids = ElementIdTracker::default();
        dom.rebuild(&mut ids);
        flush_dom(&mut dom, &mut ids);

        // Swap to a Selection holding the identical HashSet {1, 2, 10} with
        // reversed cross-group order [2, 1] (selected_set stays equal!).
        let mut use_b = use_b_out.get().expect("use_b signal captured");
        dom.in_runtime(|| use_b.set(true));
        flush_dom(&mut dom, &mut ids);

        let item10_el = ids.id("item-10");
        dispatch_pointer(
            &mut dom,
            item10_el,
            "pointerdown",
            TestPointer::primary_down(1, Point::new(10.0, 10.0)),
        );
        dispatch_pointer(
            &mut dom,
            item10_el,
            "pointermove",
            TestPointer::primary_move(1, Point::new(30.0, 10.0)),
        );
        flush_dom(&mut dom, &mut ids);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        match sim.payload(&dom) {
            Some(p) => {
                if p.selected != vec![10u32, 2u32, 1u32] {
                    failures.push(format!(
                        "Part B (swapped cross-group selection reorder): expected selected == [10, 2, 1], got {:?}",
                        p.selected
                    ));
                }
            }
            None => {
                failures.push(
                    "Part B (swapped cross-group selection reorder): expected active drag after pointermove past 8px, got None".to_string(),
                );
            }
        }
        sim.cancel(&dom);
        flush_dom(&mut dom, &mut ids);

        // Also switch back to sel_a and mutate sel_a in-place to reversed order [2, 1, 10].
        let mut sel_a = sel_a_out.get().expect("sel_a signal captured");
        dom.in_runtime(|| {
            use_b.set(false);
            sel_a.set(vec![2u32, 1u32, 10u32]);
        });
        flush_dom(&mut dom, &mut ids);

        dispatch_pointer(
            &mut dom,
            item10_el,
            "pointerdown",
            TestPointer::primary_down(2, Point::new(10.0, 10.0)),
        );
        dispatch_pointer(
            &mut dom,
            item10_el,
            "pointermove",
            TestPointer::primary_move(2, Point::new(30.0, 10.0)),
        );
        flush_dom(&mut dom, &mut ids);

        match sim.payload(&dom) {
            Some(p) => {
                if p.selected != vec![10u32, 2u32, 1u32] {
                    failures.push(format!(
                        "Part B (in-place cross-group selection reorder): expected selected == [10, 2, 1], got {:?}",
                        p.selected
                    ));
                }
            }
            None => {
                failures.push(
                    "Part B (in-place cross-group selection reorder): expected active drag after pointermove past 8px, got None".to_string(),
                );
            }
        }
        sim.cancel(&dom);
    }

    assert!(
        failures.is_empty(),
        "live_preview backfill / selected_batch cross-group failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ============================================================================
// 6. DropZone stable accepts, SelectableDraggable lazy payload, refocus guard,
//    DragOverlay single snapshot clone, and modifier negative element dimensions
// ============================================================================

#[test]
fn drop_zone_stable_accepts_selectable_lazy_payload_refocus_guard_overlay_clones_and_modifier_neg_size(
) {
    let mut failures = Vec::new();

    // Subtest A: DropZone inline `accepts` stability under parent re-renders.
    {
        #[derive(Clone)]
        struct CounterHandle(Rc<Cell<usize>>);
        impl PartialEq for CounterHandle {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.0, &other.0)
            }
        }

        #[derive(Clone, Props)]
        struct StableProps {
            tick_out: Rc<Cell<Option<Signal<u32>>>>,
            watcher_renders: CounterHandle,
        }
        impl PartialEq for StableProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.tick_out, &other.tick_out)
                    && self.watcher_renders == other.watcher_renders
            }
        }

        #[component]
        fn RecordsWatcher(renders: CounterHandle) -> Element {
            let registry = use_zone_registry::<u32>();
            let count = registry.records().len();
            renders.0.set(renders.0.get() + 1);
            rsx! { span { "{count}" } }
        }

        #[component]
        fn HookDropZone(tick: u32) -> Element {
            let zone = use_drop_zone_attrs(
                DropZoneOptions::new(EventHandler::new(move |_| {}))
                    .with_id(ZoneId::new(2))
                    .with_accepts(Callback::new(move |p: u32| p > 0)),
            );
            rsx! {
                div {
                    ..zone.attrs(),
                    "hook-tick-{tick}"
                }
            }
        }

        fn app(props: StableProps) -> Element {
            let tick = use_signal(|| 0u32);
            props.tick_out.set(Some(tick));
            let current_tick = tick();
            rsx! {
                DndProvider::<u32> {
                    DropZone::<u32> {
                        id: ZoneId::new(1),
                        accepts: move |p: u32| p > 0,
                        on_drop: move |_| {},
                        span { "tick-{current_tick}" }
                    }
                    HookDropZone { tick: current_tick }
                    RecordsWatcher { renders: props.watcher_renders }
                }
            }
        }

        let tick_out = Rc::new(Cell::new(None::<Signal<u32>>));
        let watcher_renders = CounterHandle(Rc::new(Cell::new(0usize)));
        let mut dom = VirtualDom::new_with_props(
            app,
            StableProps {
                tick_out: tick_out.clone(),
                watcher_renders: watcher_renders.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        watcher_renders.0.set(0);
        let mut tick = tick_out.get().expect("tick signal captured");
        for step in 1..=8u32 {
            dom.in_runtime(|| tick.set(step));
            flush(&mut dom);
        }

        if watcher_renders.0.get() != 0 {
            failures.push(format!(
                "Subtest A (DropZone inline accepts stability): expected 0 RecordsWatcher re-renders across 8 parent ticks, got {}",
                watcher_renders.0.get()
            ));
        }
    }

    // Subtest B: SelectableDraggable Select All scaling across 64 items.
    {
        #[derive(Clone, Props)]
        struct SelAllProps {
            clones: Rc<Cell<usize>>,
            sel_out: Rc<Cell<Option<Selection<PerfKey>>>>,
        }
        impl PartialEq for SelAllProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.clones, &other.clones) && Rc::ptr_eq(&self.sel_out, &other.sel_out)
            }
        }

        fn app(props: SelAllProps) -> Element {
            let selection = use_selection::<PerfKey>();
            props.sel_out.set(Some(selection));
            let clones = props.clones.clone();
            let items = use_hook(move || {
                (0..64u32)
                    .map(|id| PerfKey::new(id, clones.clone()))
                    .collect::<Vec<_>>()
            });
            rsx! {
                DndProvider::<Vec<PerfKey>> {
                    for item in items.iter() {
                        SelectableDraggable::<PerfKey> {
                            key: "{item.id}",
                            item: item.clone(),
                            selection,
                            "row-{item.id}"
                        }
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let sel_out = Rc::new(Cell::new(None::<Selection<PerfKey>>));
        let mut dom = VirtualDom::new_with_props(
            app,
            SelAllProps {
                clones: clones.clone(),
                sel_out: sel_out.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let all: Vec<PerfKey> = (0..64u32)
            .map(|id| PerfKey::new(id, clones.clone()))
            .collect();
        let mut sel = sel_out.get().expect("Selection captured");

        clones.set(0);
        dom.in_runtime(|| {
            sel.select_only(all[0].clone());
            let outcome = sel.select_range(&all, &all[63], RangeMode::Replace);
            assert!(outcome.is_updated());
        });
        flush(&mut dom);

        let select_all_clones = clones.get();
        if select_all_clones > 1_500 {
            failures.push(format!(
                "Subtest B (SelectableDraggable Select All): expected <= 1_500 key clones for 64 selected rows, got {select_all_clones}"
            ));
        }
    }

    // Subtest C: on_mounted_cb refocus guard skips payload_resolver when no refocus is pending.
    {
        const G: SortableGroupId = SortableGroupId::new(30);

        #[derive(Clone, Props)]
        struct MountProps {
            clones: Rc<Cell<usize>>,
        }
        impl PartialEq for MountProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.clones, &other.clones)
            }
        }

        fn app(props: MountProps) -> Element {
            let clones_for_items = props.clones.clone();
            let items = use_hook(move || {
                (0..32u32)
                    .map(|id| PerfKey::new(id, clones_for_items.clone()))
                    .collect::<Vec<_>>()
            });
            let clones_for_sel = props.clones.clone();
            let sel_sig = use_signal(move || {
                (0..32u32)
                    .map(|id| PerfKey::new(id, clones_for_sel.clone()))
                    .collect::<Vec<_>>()
            });
            let selection = use_selection_from_signal(sel_sig);
            rsx! {
                SortableProvider::<PerfKey> {
                    SortableGroup::<PerfKey> {
                        id: G,
                        selection,
                        on_reorder: move |_| {},
                        for (pos, item) in items.iter().enumerate() {
                            SortableItem::<PerfKey> {
                                key: "{item.id}",
                                id: item.clone(),
                                position: pos,
                                "data-test-id": "mount-item-{pos}",
                                "item-{pos}"
                            }
                        }
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let mut dom = VirtualDom::new_with_props(
            app,
            MountProps {
                clones: clones.clone(),
            },
        );
        let mut ids = ElementIdTracker::default();
        dom.rebuild(&mut ids);
        flush_dom(&mut dom, &mut ids);

        clones.set(0);
        let reads = Rc::new(Cell::new(0usize));
        for idx in 0..32usize {
            let el = ids.id(&format!("mount-item-{idx}"));
            dispatch_mounted(
                &mut dom,
                el,
                TestMounted::new(
                    Rect::new(0.0, idx as f64 * 32.0, 200.0, 32.0),
                    reads.clone(),
                ),
            );
        }
        flush_dom(&mut dom, &mut ids);

        let mount_clones = clones.get();
        if mount_clones > 64 {
            failures.push(format!(
                "Subtest C (on_mounted_cb refocus guard): expected <= 64 clones when mounting 32 selected items with no pending refocus, got {mount_clones}"
            ));
        }
    }

    // Subtest D: DragOverlay single snapshot clone per pointer move when settle is configured.
    {
        fn app() -> Element {
            rsx! {
                DndProvider::<PerfKey> {
                    DragSimProbe::<PerfKey> {}
                    DragOverlay::<PerfKey> {
                        settle: SettleConfig::default(),
                        render_snapshot: move |snap: DragSnapshot<PerfKey>| rsx! {
                            span { "{snap.payload.id}" }
                        },
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<PerfKey>();
        sim.pick_up(&dom, PerfKey::new(7, clones.clone()));
        flush(&mut dom);

        clones.set(0);
        for step in 1..=20usize {
            sim.move_to(&dom, Point::new(step as f64 * 10.0, 25.0));
            rerender(&mut dom);
        }
        let move_clones = clones.get();
        sim.cancel(&dom);

        if move_clones > 25 {
            failures.push(format!(
                "Subtest D (DragOverlay snapshot clones): expected <= 25 clones across 20 pointer moves, got {move_clones}"
            ));
        }
    }

    // Subtest E: DragModifier::KeepInside and KeepInsideWindow with negative element dimensions.
    {
        let keep_inside_ctx = ModifierCtx::new()
            .with_container(Rect::new(0.0, 0.0, 100.0, 100.0))
            .with_element(Rect::new(0.0, 0.0, -50.0, -50.0));
        let clamped_inside =
            DragModifier::KeepInside.apply(Point::new(120.0, 120.0), &keep_inside_ctx);
        if clamped_inside != Point::new(100.0, 100.0) {
            failures.push(format!(
                "Subtest E (KeepInside negative element dims): expected (100.0, 100.0), got {clamped_inside:?}"
            ));
        }

        let keep_window_ctx = ModifierCtx::new()
            .with_viewport(Size::new(100.0, 100.0))
            .with_element(Rect::new(0.0, 0.0, -50.0, -50.0));
        let clamped_window =
            DragModifier::KeepInsideWindow.apply(Point::new(120.0, 120.0), &keep_window_ctx);
        if clamped_window != Point::new(100.0, 100.0) {
            failures.push(format!(
                "Subtest E (KeepInsideWindow negative element dims): expected (100.0, 100.0), got {clamped_window:?}"
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "Wave 7 reactivity/perf/modifier failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// ============================================================================
// 7. Docs, llms.txt, and mailbox gallery Wave 7 audit
// ============================================================================

#[test]
fn docs_llms_and_mailbox_gallery_wave7_audit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |rel: &str| -> String {
        let path = root.join(rel);
        fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()))
    };

    let llms = read("llms.txt");
    let mailbox = read("examples/gallery/pages/mailbox.rs");
    let concepts_multiselect = read("docs/concepts/multiselect.md");
    let api_multiselect = read("docs/api/multiselect.md");
    let api_dnd = read("docs/api/drag-and-drop.md");
    let api_animation = read("docs/api/animation.md");
    let api_multiwindow = read("docs/api/multi-window.md");
    let api_core = read("docs/api/core.md");
    let api_sortable = read("docs/api/sortable-lists.md");
    let readme = read("README.md");

    let mut failures = Vec::new();

    // llms.txt checks
    if !llms.contains("with_tabindex(i64)") || llms.contains("with_tabindex(i32)") {
        failures.push(
            "llms.txt must document `with_tabindex(i64)` and must not contain `with_tabindex(i32)`"
                .to_string(),
        );
    }
    if !llms.contains("with_role(impl Into<Option<&'static str>>)")
        || llms.contains("with_role(impl Into<String>)")
    {
        failures.push(
            "llms.txt must document `with_role(impl Into<Option<&'static str>>)` and must not contain `with_role(impl Into<String>)`"
                .to_string(),
        );
    }
    if !llms.contains("merge_with_drop_zone") {
        failures.push("llms.txt must mention `merge_with_drop_zone`".to_string());
    }
    if !(llms.contains("ZoneRegistration::zone_id")
        || llms
            .lines()
            .any(|line| line.contains("ZoneRegistration") && line.contains("zone_id")))
    {
        failures
            .push("llms.txt must mention `ZoneRegistration::zone_id` / `zone_id()`".to_string());
    }
    if !(llms.contains("Rect::translate") || llms.contains("translate(")) {
        failures.push("llms.txt must mention `Rect::translate` / `translate(`".to_string());
    }
    if !(llms.contains("ScaleFactor::ratio") || llms.contains("ratio(")) {
        failures.push("llms.txt must mention `ScaleFactor::ratio` / `ratio(`".to_string());
    }
    if !llms.contains("rejected_locations") {
        failures.push("llms.txt must mention `rejected_locations`".to_string());
    }
    let llms_multi_hits: Vec<usize> = llms
        .match_indices("apply_multi_")
        .map(|(pos, _)| pos)
        .collect();
    if llms_multi_hits.is_empty() {
        failures.push("llms.txt must mention `apply_multi_` helpers".to_string());
    } else if !llms_multi_hits
        .iter()
        .any(|&pos| slice_around(&llms, pos, 120, 320).contains("Eq + Hash"))
    {
        failures.push("llms.txt must mention `Eq + Hash` near `apply_multi_`".to_string());
    }

    // examples/gallery/pages/mailbox.rs checks
    if !mailbox.contains("data-dragging:") || mailbox.contains("[&_[data-dragging]]") {
        failures.push(
            "examples/gallery/pages/mailbox.rs must use `data-dragging:` and not `[&_[data-dragging]]`"
                .to_string(),
        );
    }

    // docs/concepts/multiselect.md & docs/api/multiselect.md checks
    if concepts_multiselect.contains("one div deeper") {
        failures.push(
            "docs/concepts/multiselect.md must not claim `data-dragging` is \"one div deeper\""
                .to_string(),
        );
    }
    if api_multiselect.contains("around `Draggable") {
        failures.push(
            "docs/api/multiselect.md must not describe `SelectableDraggable` as wrapping `around `Draggable``"
                .to_string(),
        );
    }

    // docs/api/drag-and-drop.md TableDropBody section checks
    match api_dnd.find("fn TableDropBody") {
        Some(start) => {
            let tail = &api_dnd[start..];
            let end = tail.find("```").unwrap_or(tail.len());
            let section = &tail[..end];
            if !section.contains("with_as_tag(ElementTag::Tr)")
                || !section.contains("merge_with_drop_zone")
            {
                failures.push(format!(
                    "docs/api/drag-and-drop.md `TableDropBody` example must use `with_as_tag(ElementTag::Tr)` and `merge_with_drop_zone`, got:\n{section}"
                ));
            }
        }
        None => failures
            .push("docs/api/drag-and-drop.md must contain the `TableDropBody` example".to_string()),
    }

    // docs/api/animation.md checks
    if !api_animation.contains("as_tag") {
        failures.push("docs/api/animation.md must mention `as_tag`".to_string());
    }

    // docs/api/multi-window.md checks
    if !api_multiwindow.contains("rejected_locations") {
        failures.push("docs/api/multi-window.md must mention `rejected_locations`".to_string());
    }

    // docs/api/core.md checks
    if !(api_core.contains("Rect::translate") || api_core.contains("translate(")) {
        failures.push("docs/api/core.md must mention `translate` on `Rect`".to_string());
    }
    if !api_core.contains("PixelsRect") {
        failures.push("docs/api/core.md must mention `PixelsRect`".to_string());
    }
    if !(api_core.contains("ZoneRegistration::zone_id")
        || api_core
            .lines()
            .any(|line| line.contains("ZoneRegistration") && line.contains("zone_id")))
    {
        failures.push("docs/api/core.md must mention `zone_id` on `ZoneRegistration`".to_string());
    }
    if !(api_core.contains("ScaleFactor::ratio")
        || api_core.contains("ratio(")
        || api_core
            .lines()
            .any(|line| line.contains("| `ScaleFactor` |") && line.contains("`ratio`")))
    {
        failures.push("docs/api/core.md must mention `ratio` on `ScaleFactor`".to_string());
    }

    // docs/api/sortable-lists.md checks
    let sortable_multi_hits: Vec<usize> = api_sortable
        .match_indices("apply_multi_")
        .map(|(pos, _)| pos)
        .collect();
    if sortable_multi_hits.is_empty() {
        failures.push("docs/api/sortable-lists.md must mention `apply_multi_` helpers".to_string());
    } else if !sortable_multi_hits
        .iter()
        .any(|&pos| slice_around(&api_sortable, pos, 120, 400).contains("Eq + Hash"))
    {
        failures.push(
            "docs/api/sortable-lists.md must mention `Eq + Hash` for `apply_multi_`".to_string(),
        );
    }

    // README.md checks
    match readme
        .lines()
        .find(|line| line.contains("`data-rejected`") && line.starts_with('|'))
    {
        Some(line) => {
            if !line.contains("BridgeDropZone") {
                failures.push(format!(
                    "README.md `data-rejected` line must mention `BridgeDropZone`: {line}"
                ));
            }
        }
        None => failures.push("README.md must contain a `data-rejected` table row".to_string()),
    }

    assert!(
        failures.is_empty(),
        "Wave 7 docs/llms/gallery audit failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
