use crate::core::types::{Direction, Rect};

use super::keyboard::{keyboard_drop_points, nav_key, NavKey};
use super::pointer_handlers::grab_offset_from_rect;
use super::*;

#[derive(Clone)]
struct TestSimPointer {
    client: Point,
    held: dioxus::html::input_data::MouseButtonSet,
    trigger: Option<dioxus::html::input_data::MouseButton>,
}
impl dioxus::html::InteractionLocation for TestSimPointer {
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
impl dioxus::html::InteractionElementOffset for TestSimPointer {
    fn element_coordinates(&self) -> dioxus::html::geometry::ElementPoint {
        dioxus::html::geometry::ElementPoint::new(0.0, 0.0)
    }
}
impl dioxus::html::ModifiersInteraction for TestSimPointer {
    fn modifiers(&self) -> Modifiers {
        Modifiers::empty()
    }
}
impl dioxus::html::PointerInteraction for TestSimPointer {
    fn held_buttons(&self) -> dioxus::html::input_data::MouseButtonSet {
        self.held
    }
    fn trigger_button(&self) -> Option<dioxus::html::input_data::MouseButton> {
        self.trigger
    }
}
impl dioxus::html::HasPointerData for TestSimPointer {
    fn pointer_id(&self) -> i32 {
        1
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

#[derive(Clone)]
struct TestStubMounted(Rect);
impl dioxus::html::RenderedElementBacking for TestStubMounted {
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

struct DraggableTestEventConverter;
impl dioxus::html::HtmlEventConverter for DraggableTestEventConverter {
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
    fn convert_mounted_data(&self, event: &dioxus::html::PlatformEventData) -> MountedData {
        let data = event
            .downcast::<TestStubMounted>()
            .expect("TestStubMounted payload")
            .clone();
        MountedData::new(data)
    }
    fn convert_mouse_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::MouseData {
        unimplemented!()
    }
    fn convert_pointer_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::PointerData {
        let data = event
            .downcast::<TestSimPointer>()
            .expect("TestSimPointer payload")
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

fn init_draggable_test_converter() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        dioxus::html::set_event_converter(Box::new(DraggableTestEventConverter));
    });
}

#[test]
fn nav_keys_mirror_under_rtl() {
    for dir in [Direction::Ltr, Direction::Rtl] {
        assert_eq!(
            nav_key(&Key::Named(NamedKey::ArrowDown), dir),
            Some(NavKey::Next)
        );
        assert_eq!(
            nav_key(&Key::Named(NamedKey::ArrowUp), dir),
            Some(NavKey::Prev)
        );
        assert_eq!(nav_key(&Key::Named(NamedKey::Enter), dir), None);
    }
    assert_eq!(
        nav_key(&Key::Named(NamedKey::ArrowRight), Direction::Ltr),
        Some(NavKey::Descend)
    );
    assert_eq!(
        nav_key(&Key::Named(NamedKey::ArrowLeft), Direction::Ltr),
        Some(NavKey::Ascend)
    );
    assert_eq!(
        nav_key(&Key::Named(NamedKey::ArrowRight), Direction::Rtl),
        Some(NavKey::Ascend)
    );
    assert_eq!(
        nav_key(&Key::Named(NamedKey::ArrowLeft), Direction::Rtl),
        Some(NavKey::Descend)
    );
}

#[test]
fn keyboard_drop_points_use_zone_center() {
    let rect = Rect::new(40.0, 80.0, 200.0, 100.0);
    assert_eq!(keyboard_drop_points(Some(rect)), Point::new(140.0, 130.0));
}

#[test]
fn keyboard_drop_points_fall_back_to_origin_without_rect() {
    assert_eq!(keyboard_drop_points(None), Point::default());
}

#[test]
fn grab_offset_from_rect_uses_wrapper_origin_and_falls_back_on_degenerate_rects() {
    let wrapper = Rect::new(468.0, 375.5, 144.0, 64.0);
    let client = Point::new(500.0, 410.0);
    let child_relative_fallback = Point::new(20.0, 14.0);
    assert_eq!(
        grab_offset_from_rect(client, wrapper, child_relative_fallback),
        Point::new(32.0, 34.5)
    );

    assert_eq!(
        grab_offset_from_rect(
            client,
            Rect::new(0.0, 0.0, 0.0, 0.0),
            child_relative_fallback
        ),
        child_relative_fallback
    );
    assert_eq!(
        grab_offset_from_rect(
            client,
            Rect::new(f64::NAN, 0.0, 144.0, 64.0),
            child_relative_fallback
        ),
        child_relative_fallback
    );
}

#[test]
fn draggable_as_tag_and_headless_hook_render_semantic_elements() {
    use crate::core::DndProvider;

    #[component]
    fn HeadlessCard() -> Element {
        let drag = use_draggable_attrs(
            DraggableOptions::new(9u8)
                .with_drag_id(DragId::new(77))
                .with_label("card"),
        );
        assert_eq!(drag.drag_id, DragId::new(77));
        assert!(!drag.dragging);
        assert!(!drag.disabled);
        rsx! {
            article {
                ..drag.attrs(),
                {drag.aux()}
                "headless-card"
            }
        }
    }

    fn app() -> Element {
        rsx! {
            DndProvider::<u8> {
                table {
                    tbody {
                        Draggable::<u8> {
                            payload: 1u8,
                            as_tag: ElementTag::Tr,
                            td { "table-row" }
                        }
                    }
                }
                ul {
                    Draggable::<u8> {
                        payload: 2u8,
                        as_tag: ElementTag::Li,
                        "list-row"
                    }
                }
                HeadlessCard {}
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("<tr"), "expected <tr> tag: {html}");
    assert!(html.contains("<li"), "expected <li> tag: {html}");
    assert!(html.contains("<article"), "expected <article> tag: {html}");
    assert!(
        html.contains(r#"aria-roledescription="draggable""#),
        "headless draggable must emit accessibility attributes: {html}"
    );
}

#[test]
fn tr_draggable_uses_td_capture_shield_and_headless_pointer_drag_delivers_drop() {
    use std::cell::Cell;
    use std::collections::HashMap;

    use dioxus::core::{BorrowedAttributeValue, ElementId, Event as CoreEvent, WriteMutations};
    use dioxus::html::input_data::{MouseButton, MouseButtonSet};
    use dioxus::html::PlatformEventData;

    use crate::core::components::{use_drop_zone_attrs, DropZoneOptions};
    use crate::core::{DndProvider, DropOutcome, ZoneRegistry};

    #[derive(Default)]
    struct IdTracker {
        by_id: HashMap<String, ElementId>,
        nodes: Vec<(Option<ElementId>, Option<String>, Vec<usize>)>,
        stack: Vec<usize>,
        by_element_id: HashMap<ElementId, usize>,
    }
    impl IdTracker {
        fn ensure_root(&mut self) {
            if self.nodes.is_empty() {
                self.nodes.push((Some(ElementId::ROOT), None, Vec::new()));
                self.by_element_id.insert(ElementId::ROOT, 0);
            }
        }
    }
    impl WriteMutations for IdTracker {
        fn can_cache_template_roots(&mut self) -> bool {
            false
        }
        fn push_id(&mut self, id: ElementId) {
            self.ensure_root();
            let k = self.by_element_id[&id];
            self.stack.push(k);
        }
        fn child(&mut self, index: usize) {
            let top = self.stack.pop().unwrap();
            let c = self.nodes[top].2[index];
            self.stack.push(c);
        }
        fn pop(&mut self) {
            self.stack.pop();
        }
        fn create_element(&mut self, _: &str, _: Option<&str>) {
            self.ensure_root();
            let k = self.nodes.len();
            self.nodes.push((None, None, Vec::new()));
            self.stack.push(k);
        }
        fn create_text(&mut self, _: &str) {
            self.ensure_root();
            let k = self.nodes.len();
            self.nodes.push((None, None, Vec::new()));
            self.stack.push(k);
        }
        fn clone(&mut self) {
            let top = *self.stack.last().unwrap();
            let id_attr = self.nodes[top].1.clone();
            let k = self.nodes.len();
            self.nodes.push((None, id_attr, Vec::new()));
            *self.stack.last_mut().unwrap() = k;
        }
        fn append_children(&mut self, m: usize) {
            let split = self.stack.len() - m;
            let children = self.stack.split_off(split);
            let parent = *self.stack.last().unwrap();
            self.nodes[parent].2.extend(children);
        }
        fn replace_with(&mut self, m: usize) {
            let split = self.stack.len() - m;
            self.stack.truncate(split);
            self.stack.pop();
        }
        fn insert_after(&mut self, m: usize) {
            let split = self.stack.len() - m;
            self.stack.truncate(split);
        }
        fn insert_before(&mut self, m: usize) {
            let split = self.stack.len() - m;
            self.stack.truncate(split);
        }
        fn set_attribute(
            &mut self,
            name: &str,
            _: Option<&str>,
            value: BorrowedAttributeValue<'_>,
        ) {
            if name == "id" {
                if let BorrowedAttributeValue::Text(text) = value {
                    let top = *self.stack.last().unwrap();
                    self.nodes[top].1 = Some(text.to_string());
                    if let Some(id) = self.nodes[top].0 {
                        self.by_id.insert(text.to_string(), id);
                    }
                }
            }
        }
        fn set_text(&mut self, _: &str) {}
        fn add_event_listener(&mut self, _: &str) {}
        fn remove_event_listener(&mut self, _: &str) {}
        fn remove(&mut self) {
            self.stack.pop();
        }
        fn set_id(&mut self, id: ElementId) {
            let top = *self.stack.last().unwrap();
            self.nodes[top].0 = Some(id);
            self.by_element_id.insert(id, top);
            if let Some(ref text) = self.nodes[top].1 {
                self.by_id.insert(text.clone(), id);
            }
        }
    }

    fn fire_pointer(dom: &mut VirtualDom, id: ElementId, name: &'static str, data: TestSimPointer) {
        init_draggable_test_converter();
        let evt = CoreEvent::new(
            Rc::new(PlatformEventData::new(Box::new(data))) as Rc<dyn std::any::Any>,
            true,
        );
        dom.runtime().handle_event(name, evt, id);
        dom.process_events();
    }

    #[derive(Clone, Props)]
    struct SceneProps {
        dropped: Rc<Cell<u8>>,
        registry: Rc<Cell<Option<ZoneRegistry<u8>>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dropped, &other.dropped) && Rc::ptr_eq(&self.registry, &other.registry)
        }
    }

    #[component]
    fn HeadlessScene(props: SceneProps) -> Element {
        let reg = use_zone_registry::<u8>();
        props.registry.set(Some(reg));
        let dropped = props.dropped.clone();
        let zone = use_drop_zone_attrs(
            DropZoneOptions::<u8>::new(EventHandler::new(move |o: DropOutcome<u8>| {
                dropped.set(o.payload);
            }))
            .with_id(ZoneId::new(90)),
        );
        let drag = use_draggable_attrs(DraggableOptions::new(55u8));
        let headless_drag_id = "headless-drag";
        let headless_zone_id = "headless-zone";
        rsx! {
            table {
                tbody {
                    Draggable::<u8> {
                        id: "tr-drag",
                        payload: 11u8,
                        as_tag: ElementTag::Tr,
                        td { "row-cell" }
                    }
                }
            }
            article {
                id: "{headless_drag_id}",
                ..drag.attrs(),
                {drag.aux()}
                "drag-me"
            }
            section {
                id: "{headless_zone_id}",
                ..zone.attrs(),
                "drop-here"
            }
        }
    }

    fn app(props: SceneProps) -> Element {
        rsx! {
            DndProvider::<u8> {
                HeadlessScene {
                    dropped: props.dropped,
                    registry: props.registry,
                }
            }
        }
    }

    let dropped = Rc::new(Cell::new(0));
    let registry_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        SceneProps {
            dropped: dropped.clone(),
            registry: registry_slot.clone(),
        },
    );
    let mut ids = IdTracker::default();
    dom.rebuild(&mut ids);
    let mut reg = registry_slot.get().expect("registry mounted");
    dom.in_runtime(|| reg.set_rect(ZoneId::new(90), Rect::new(200.0, 0.0, 100.0, 100.0)));

    let primary_held = MouseButtonSet::from(MouseButton::Primary);
    let tr_id = *ids.by_id.get("tr-drag").expect("tr draggable id");
    fire_pointer(
        &mut dom,
        tr_id,
        "pointerdown",
        TestSimPointer {
            client: Point::new(0.0, 0.0),
            held: primary_held,
            trigger: Some(MouseButton::Primary),
        },
    );
    fire_pointer(
        &mut dom,
        tr_id,
        "pointermove",
        TestSimPointer {
            client: Point::new(20.0, 0.0),
            held: primary_held,
            trigger: None,
        },
    );
    dom.render_immediate(&mut ids);
    let html_tr_dragging = dioxus_ssr::render(&dom);
    assert!(
        html_tr_dragging.contains(r#"data-dragging="true""#),
        "{html_tr_dragging}"
    );
    assert!(
        html_tr_dragging.contains("<td") && html_tr_dragging.contains("z-index: 9998"),
        "tr draggable must render td capture shield: {html_tr_dragging}"
    );
    // Cancel the tr drag by releasing outside.
    fire_pointer(
        &mut dom,
        tr_id,
        "pointerup",
        TestSimPointer {
            client: Point::new(500.0, 500.0),
            held: MouseButtonSet::empty(),
            trigger: Some(MouseButton::Primary),
        },
    );
    dom.render_immediate(&mut ids);

    // Now run a full headless pointer drag from `use_draggable_attrs` into `use_drop_zone_attrs`.
    let headless_id = *ids.by_id.get("headless-drag").expect("headless drag id");
    fire_pointer(
        &mut dom,
        headless_id,
        "pointerdown",
        TestSimPointer {
            client: Point::new(0.0, 0.0),
            held: primary_held,
            trigger: Some(MouseButton::Primary),
        },
    );
    fire_pointer(
        &mut dom,
        headless_id,
        "pointermove",
        TestSimPointer {
            client: Point::new(25.0, 0.0),
            held: primary_held,
            trigger: None,
        },
    );
    fire_pointer(
        &mut dom,
        headless_id,
        "pointermove",
        TestSimPointer {
            client: Point::new(250.0, 50.0),
            held: primary_held,
            trigger: None,
        },
    );
    dom.render_immediate(&mut ids);
    let html_over = dioxus_ssr::render(&dom);
    assert!(
        html_over.contains(r#"data-over="true""#),
        "headless zone must highlight on hover: {html_over}"
    );
    fire_pointer(
        &mut dom,
        headless_id,
        "pointerup",
        TestSimPointer {
            client: Point::new(250.0, 50.0),
            held: MouseButtonSet::empty(),
            trigger: Some(MouseButton::Primary),
        },
    );
    dom.render_immediate(&mut ids);
    assert_eq!(dropped.get(), 55);
}

#[test]
fn draggable_options_role_tabindex_as_tag_and_children_before_aux() {
    use crate::core::DndProvider;

    #[component]
    fn HeadlessOverrides() -> Element {
        let tr_drag = use_draggable_attrs(
            DraggableOptions::new(1u8)
                .with_as_tag(ElementTag::Tr)
                .with_tabindex(-1),
        );
        let opt_drag = use_draggable_attrs(DraggableOptions::new(2u8).with_role("option"));
        let no_role_drag = use_draggable_attrs(DraggableOptions::new(3u8).with_role(None));
        rsx! {
            table {
                tbody {
                    tr {
                        class: "headless-tr",
                        ..tr_drag.attrs(),
                        td { "cell" }
                        {tr_drag.aux()}
                    }
                }
            }
            div {
                class: "headless-opt",
                ..opt_drag.attrs(),
                "opt"
                {opt_drag.aux()}
            }
            div {
                class: "headless-norole",
                ..no_role_drag.attrs(),
                "norole"
                {no_role_drag.aux()}
            }
        }
    }

    fn app() -> Element {
        rsx! {
            DndProvider::<u8> {
                HeadlessOverrides {}
                Draggable::<u8> {
                    payload: 4u8,
                    class: "comp-opt",
                    role: "option",
                    "comp-opt"
                }
                ul {
                    Draggable::<u8> {
                        payload: 5u8,
                        as_tag: ElementTag::Li,
                        class: "comp-li",
                        "comp-li"
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let tr_tag = html
        .split("<tr")
        .nth(1)
        .and_then(|s| s.split('>').next())
        .expect("tr tag");
    assert!(tr_tag.contains("tabindex=-1"), "{tr_tag}");
    assert!(!tr_tag.contains("role="), "{tr_tag}");

    let opt_tag = html
        .split("<div")
        .find(|s| s.contains(r#"class="headless-opt""#))
        .and_then(|s| s.split('>').next())
        .expect("opt div");
    assert!(opt_tag.contains(r#"role="option""#), "{opt_tag}");

    let norole_tag = html
        .split("<div")
        .find(|s| s.contains(r#"class="headless-norole""#))
        .and_then(|s| s.split('>').next())
        .expect("norole div");
    assert!(!norole_tag.contains("role="), "{norole_tag}");

    let comp_opt = html
        .split("<div")
        .find(|s| s.contains(r#"class="comp-opt""#))
        .and_then(|s| s.split('>').next())
        .expect("comp-opt div");
    assert!(
        comp_opt.contains(r#"role="option""#) && !comp_opt.contains(r#"role="button""#),
        "{comp_opt}"
    );

    let comp_li = html
        .split("<li")
        .nth(1)
        .and_then(|s| s.split('>').next())
        .expect("comp-li");
    assert!(!comp_li.contains(r#"role="button""#), "{comp_li}");
}

#[test]
fn merge_with_drop_zone_chains_onmounted_and_composes_sorted_tr_attrs() {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Waker};

    use dioxus::core::{BorrowedAttributeValue, ElementId, Event as CoreEvent, WriteMutations};
    use dioxus::html::PlatformEventData;

    use crate::core::components::{use_drop_zone_attrs, DropZoneOptions};
    use crate::core::{DndContext, DndProvider, DropOutcome, ZoneRegistry};
    use crate::test::{drag_sim, DragSimProbe};

    const TR_ZONE: ZoneId = ZoneId::new(142);

    #[derive(Default)]
    struct IdTracker {
        by_id: HashMap<String, ElementId>,
        nodes: Vec<(Option<ElementId>, Option<String>, Vec<usize>)>,
        stack: Vec<usize>,
        by_element_id: HashMap<ElementId, usize>,
    }
    impl IdTracker {
        fn ensure_root(&mut self) {
            if self.nodes.is_empty() {
                self.nodes.push((Some(ElementId::ROOT), None, Vec::new()));
                self.by_element_id.insert(ElementId::ROOT, 0);
            }
        }
    }
    impl WriteMutations for IdTracker {
        fn can_cache_template_roots(&mut self) -> bool {
            false
        }
        fn push_id(&mut self, id: ElementId) {
            self.ensure_root();
            let k = self.by_element_id[&id];
            self.stack.push(k);
        }
        fn child(&mut self, index: usize) {
            let top = self.stack.pop().unwrap();
            let c = self.nodes[top].2[index];
            self.stack.push(c);
        }
        fn pop(&mut self) {
            self.stack.pop();
        }
        fn create_element(&mut self, _: &str, _: Option<&str>) {
            self.ensure_root();
            let k = self.nodes.len();
            self.nodes.push((None, None, Vec::new()));
            self.stack.push(k);
        }
        fn create_text(&mut self, _: &str) {
            self.ensure_root();
            let k = self.nodes.len();
            self.nodes.push((None, None, Vec::new()));
            self.stack.push(k);
        }
        fn clone(&mut self) {
            let top = *self.stack.last().unwrap();
            let id_attr = self.nodes[top].1.clone();
            let k = self.nodes.len();
            self.nodes.push((None, id_attr, Vec::new()));
            *self.stack.last_mut().unwrap() = k;
        }
        fn append_children(&mut self, m: usize) {
            let split = self.stack.len() - m;
            let children = self.stack.split_off(split);
            let parent = *self.stack.last().unwrap();
            self.nodes[parent].2.extend(children);
        }
        fn replace_with(&mut self, m: usize) {
            let split = self.stack.len() - m;
            self.stack.truncate(split);
            self.stack.pop();
        }
        fn insert_after(&mut self, m: usize) {
            let split = self.stack.len() - m;
            self.stack.truncate(split);
        }
        fn insert_before(&mut self, m: usize) {
            let split = self.stack.len() - m;
            self.stack.truncate(split);
        }
        fn set_attribute(
            &mut self,
            name: &str,
            _: Option<&str>,
            value: BorrowedAttributeValue<'_>,
        ) {
            if name == "id" {
                if let BorrowedAttributeValue::Text(text) = value {
                    let top = *self.stack.last().unwrap();
                    self.nodes[top].1 = Some(text.to_string());
                    if let Some(id) = self.nodes[top].0 {
                        self.by_id.insert(text.to_string(), id);
                    }
                }
            }
        }
        fn set_text(&mut self, _: &str) {}
        fn add_event_listener(&mut self, _: &str) {}
        fn remove_event_listener(&mut self, _: &str) {}
        fn remove(&mut self) {
            self.stack.pop();
        }
        fn set_id(&mut self, id: ElementId) {
            let top = *self.stack.last().unwrap();
            self.nodes[top].0 = Some(id);
            self.by_element_id.insert(id, top);
            if let Some(ref text) = self.nodes[top].1 {
                self.by_id.insert(text.clone(), id);
            }
        }
    }

    #[derive(Clone, Props)]
    struct Props {
        delivered: Rc<RefCell<Vec<DropOutcome<u32>>>>,
        dnd_out: Rc<Cell<Option<DndContext<u32>>>>,
        reg_out: Rc<Cell<Option<ZoneRegistry<u32>>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.delivered, &other.delivered)
                && Rc::ptr_eq(&self.dnd_out, &other.dnd_out)
                && Rc::ptr_eq(&self.reg_out, &other.reg_out)
        }
    }

    #[component]
    fn MergedRow(props: Props) -> Element {
        let dnd = use_dnd::<u32>();
        let reg = use_zone_registry::<u32>();
        props.dnd_out.set(Some(dnd));
        props.reg_out.set(Some(reg));
        let delivered = props.delivered.clone();
        let drop = use_drop_zone_attrs(
            DropZoneOptions::new(EventHandler::new(move |o| {
                delivered.borrow_mut().push(o);
            }))
            .with_id(TR_ZONE),
        );
        let drag = use_draggable_attrs(DraggableOptions::new(1u32).with_as_tag(ElementTag::Tr));
        let merged = drag.merge_with_drop_zone(&drop);
        assert!(merged.is_sorted_by_key(|a| (a.name, a.namespace)));
        let row_id = "merged-tr-unit";
        rsx! {
            tr {
                id: "{row_id}",
                class: "merged-tr",
                ..merged,
                td { "Cell" }
                {drag.aux()}
            }
        }
    }

    fn app(props: Props) -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                table {
                    tbody {
                        MergedRow {
                            delivered: props.delivered,
                            dnd_out: props.dnd_out,
                            reg_out: props.reg_out,
                        }
                    }
                }
            }
        }
    }

    let delivered = Rc::new(RefCell::new(Vec::new()));
    let dnd_out = Rc::new(Cell::new(None));
    let reg_out = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        Props {
            delivered: delivered.clone(),
            dnd_out: dnd_out.clone(),
            reg_out: reg_out.clone(),
        },
    );
    let mut ids = IdTracker::default();
    dom.rebuild(&mut ids);

    let mut dnd = dnd_out.get().expect("dnd");
    let reg = reg_out.get().expect("reg");
    let mut sim = drag_sim::<u32>();

    let expected_rect = Rect::new(10.0, 20.0, 200.0, 40.0);
    dom.in_runtime(|| dnd.request_refocus(1u32));
    init_draggable_test_converter();
    let el = *ids.by_id.get("merged-tr-unit").expect("tr id");
    let evt = CoreEvent::new(
        Rc::new(PlatformEventData::new(Box::new(TestStubMounted(
            expected_rect,
        )))) as Rc<dyn std::any::Any>,
        false,
    );
    dom.runtime().handle_event("mounted", evt, el);
    for _ in 0..4 {
        dom.process_events();
        dom.render_immediate(&mut ids);
        let mut cx = Context::from_waker(Waker::noop());
        let mut fut = std::pin::pin!(dom.wait_for_work());
        if Pin::as_mut(&mut fut).poll(&mut cx).is_pending() {
            break;
        }
    }

    assert!(dom.in_runtime(|| reg.mounted_handle(TR_ZONE).is_some()));
    assert_eq!(
        dom.in_runtime(|| reg.cached_rect(TR_ZONE)),
        Some(expected_rect)
    );
    assert!(!sim.claim_refocus(&dom, &1u32));

    sim.pick_up(&dom, 1u32);
    sim.move_to(&dom, Point::new(100.0, 35.0));
    dom.render_immediate(&mut ids);
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains(r#"data-active="true""#), "{html}");
    assert!(html.contains(r#"data-dragging="true""#), "{html}");
    assert!(html.contains(r#"data-over="true""#), "{html}");
    assert!(html.contains("touch-action"), "{html}");
    assert!(!html.contains(r#"role="button""#), "{html}");

    assert_eq!(sim.release(&dom), Some(TR_ZONE));
    assert_eq!(delivered.borrow().len(), 1);
}

#[test]
fn semantic_table_and_th_tags_preserve_roles_and_valid_table_nesting() {
    use crate::prelude::{DndProvider, DropZone};

    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> {
                    as_tag: ElementTag::Table,
                    on_drop: move |_| {},
                    DropZone::<u32> {
                        as_tag: ElementTag::Thead,
                        on_drop: move |_| {},
                        tr {
                            Draggable::<u32> {
                                payload: 10u32,
                                as_tag: ElementTag::Th,
                                label: "Name",
                                "Name"
                            }
                            Draggable::<u32> {
                                payload: 11u32,
                                as_tag: ElementTag::Th,
                                label: "Status",
                                "Status"
                            }
                        }
                    }
                    tbody {
                        tr {
                            td { "Alpha" }
                            td { "Active" }
                        }
                    }
                    DropZone::<u32> {
                        as_tag: ElementTag::Tfoot,
                        on_drop: move |_| {},
                        tr {
                            td { colspan: "2", "Footer" }
                        }
                    }
                }
                crate::sortable::SortableList {
                    len: 2,
                    axis: crate::core::Axis::Horizontal,
                    as_tag: ElementTag::Tr,
                    item_tag: ElementTag::Th,
                    render: move |ix| rsx! { "Col {ix}" },
                    on_sort: move |_| {},
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("<table"), "{html}");
    assert!(html.contains("<thead"), "{html}");
    assert!(html.contains("<tfoot"), "{html}");
    assert!(html.contains("<th"), "{html}");
    assert!(!html.contains(r#"role="button""#), "{html}");
}
