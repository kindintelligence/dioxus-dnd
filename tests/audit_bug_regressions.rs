//! Regression tests covering overlay modifiers, multi-window DPI and rejection
//! tracking, collision recovery, semantic table/list roles, sortable live
//! preview and multi-select batching, tree outdent/expand invariants, and
//! documentation parity.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dioxus::core::ElementId;
use dioxus::html::input_data::{MouseButton, MouseButtonSet};
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, DragSimProbe};

// --- Minimal headless DOM event harness -----------------------------------

type TrackedNode = (
    Option<ElementId>,
    Option<String>,
    Option<String>,
    Vec<usize>,
);

#[derive(Default)]
struct ElementIdTracker {
    by_id: HashMap<String, ElementId>,
    by_test_id: HashMap<String, ElementId>,
    nodes: Vec<TrackedNode>,
    stack: Vec<usize>,
    by_element_id: HashMap<ElementId, usize>,
}

impl ElementIdTracker {
    fn ensure_root(&mut self) {
        if self.nodes.is_empty() {
            self.nodes
                .push((Some(ElementId::ROOT), None, None, Vec::new()));
            self.by_element_id.insert(ElementId::ROOT, 0);
        }
    }

    fn id(&self, key: &str) -> ElementId {
        *self
            .by_id
            .get(key)
            .or_else(|| self.by_test_id.get(key))
            .unwrap_or_else(|| panic!("element `{key}` not found in tracked mutations"))
    }
}

impl dioxus::core::WriteMutations for ElementIdTracker {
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
        let c = self.nodes[top].3[index];
        self.stack.push(c);
    }
    fn pop(&mut self) {
        self.stack.pop();
    }
    fn create_element(&mut self, _tag: &str, _ns: Option<&str>) {
        self.ensure_root();
        let k = self.nodes.len();
        self.nodes.push((None, None, None, Vec::new()));
        self.stack.push(k);
    }
    fn create_text(&mut self, _value: &str) {
        self.ensure_root();
        let k = self.nodes.len();
        self.nodes.push((None, None, None, Vec::new()));
        self.stack.push(k);
    }
    fn clone(&mut self) {
        let top = *self.stack.last().unwrap();
        let id_attr = self.nodes[top].1.clone();
        let test_id_attr = self.nodes[top].2.clone();
        let k = self.nodes.len();
        self.nodes.push((None, id_attr, test_id_attr, Vec::new()));
        *self.stack.last_mut().unwrap() = k;
    }
    fn append_children(&mut self, m: usize) {
        let split = self.stack.len() - m;
        let children = self.stack.split_off(split);
        let parent = *self.stack.last().unwrap();
        self.nodes[parent].3.extend(children);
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
        _ns: Option<&str>,
        value: dioxus::core::BorrowedAttributeValue<'_>,
    ) {
        if let dioxus::core::BorrowedAttributeValue::Text(text) = value {
            let top = *self.stack.last().unwrap();
            match name {
                "id" => {
                    self.nodes[top].1 = Some(text.to_string());
                    if let Some(id) = self.nodes[top].0 {
                        self.by_id.insert(text.to_string(), id);
                    }
                }
                "data-test-id" => {
                    self.nodes[top].2 = Some(text.to_string());
                    if let Some(id) = self.nodes[top].0 {
                        self.by_test_id.insert(text.to_string(), id);
                    }
                }
                _ => {}
            }
        }
    }
    fn set_text(&mut self, _value: &str) {}
    fn add_event_listener(&mut self, _name: &str) {}
    fn remove_event_listener(&mut self, _name: &str) {}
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
        if let Some(ref text) = self.nodes[top].2 {
            self.by_test_id.insert(text.clone(), id);
        }
    }
}

#[derive(Clone)]
struct TestMounted {
    rect: Rc<Cell<Rect>>,
    reads: Rc<Cell<usize>>,
    on_read: Option<Rc<dyn Fn(usize)>>,
}

impl TestMounted {
    fn new(rect: Rect) -> Self {
        Self {
            rect: Rc::new(Cell::new(rect)),
            reads: Rc::new(Cell::new(0)),
            on_read: None,
        }
    }

    fn with_on_read(mut self, on_read: impl Fn(usize) + 'static) -> Self {
        self.on_read = Some(Rc::new(on_read));
        self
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
        let next = self.reads.get() + 1;
        self.reads.set(next);
        if let Some(cb) = &self.on_read {
            cb(next);
        }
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

#[derive(Clone, Default)]
struct TestMouse {
    modifiers: Modifiers,
}

impl dioxus::html::InteractionLocation for TestMouse {
    fn client_coordinates(&self) -> dioxus::html::geometry::ClientPoint {
        dioxus::html::geometry::ClientPoint::new(0.0, 0.0)
    }
    fn screen_coordinates(&self) -> dioxus::html::geometry::ScreenPoint {
        dioxus::html::geometry::ScreenPoint::new(0.0, 0.0)
    }
    fn page_coordinates(&self) -> dioxus::html::geometry::PagePoint {
        dioxus::html::geometry::PagePoint::new(0.0, 0.0)
    }
}

impl dioxus::html::InteractionElementOffset for TestMouse {
    fn element_coordinates(&self) -> dioxus::html::geometry::ElementPoint {
        dioxus::html::geometry::ElementPoint::new(0.0, 0.0)
    }
}

impl dioxus::html::ModifiersInteraction for TestMouse {
    fn modifiers(&self) -> Modifiers {
        self.modifiers
    }
}

impl dioxus::html::PointerInteraction for TestMouse {
    fn held_buttons(&self) -> MouseButtonSet {
        MouseButtonSet::empty()
    }
    fn trigger_button(&self) -> Option<MouseButton> {
        Some(MouseButton::Primary)
    }
}

impl dioxus::html::HasMouseData for TestMouse {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct AuditEventConverter;

impl dioxus::html::HtmlEventConverter for AuditEventConverter {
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
    fn convert_mouse_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::MouseData {
        let data = event
            .downcast::<TestMouse>()
            .expect("TestMouse payload")
            .clone();
        dioxus::html::MouseData::new(data)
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
        dioxus::html::set_event_converter(Box::new(AuditEventConverter));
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

fn dispatch_click(dom: &mut VirtualDom, target: ElementId, data: TestMouse) {
    init_event_converter();
    let payload: Rc<dyn std::any::Any> =
        Rc::new(dioxus::html::PlatformEventData::new(Box::new(data)));
    let event = Event::new(payload, true);
    dom.runtime().handle_event("click", event, target);
    dom.process_events();
}

fn flush_tracked(dom: &mut VirtualDom, ids: &mut ElementIdTracker) {
    for _ in 0..4 {
        dom.render_immediate(ids);
        dom.process_events();
    }
    dom.render_immediate(ids);
}

// --- HTML parsing helpers -------------------------------------------------

/// Return the opening HTML tag `<...>` containing `marker`.
fn opening_tag_for<'a>(html: &'a str, marker: &str) -> &'a str {
    let pos = html
        .find(marker)
        .unwrap_or_else(|| panic!("marker `{marker}` not found in HTML: {html}"));
    let start = html[..pos]
        .rfind('<')
        .unwrap_or_else(|| panic!("opening `<` before `{marker}` not found in HTML: {html}"));
    let end = html[pos..]
        .find('>')
        .map(|offset| pos + offset + 1)
        .unwrap_or_else(|| panic!("closing `>` after `{marker}` not found in HTML: {html}"));
    &html[start..end]
}

/// Extract a numeric CSS pixel property (e.g. `left: 700px;`) from an opening tag.
fn css_px(tag: &str, prop: &str) -> f64 {
    let style_marker = r#"style=""#;
    let style_start = tag
        .find(style_marker)
        .map(|i| i + style_marker.len())
        .unwrap_or_else(|| panic!("no `style` attribute on tag: {tag}"));
    let style_end = tag[style_start..]
        .find('"')
        .map(|i| style_start + i)
        .unwrap_or_else(|| panic!("unterminated `style` attribute on tag: {tag}"));
    let style = &tag[style_start..style_end];
    for decl in style.split(';') {
        let Some((name, raw_val)) = decl.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case(prop) {
            let trimmed = raw_val.trim();
            let num = trimmed
                .strip_suffix("px")
                .unwrap_or_else(|| panic!("expected px value for `{prop}` in `{style}`"));
            return num
                .trim()
                .parse::<f64>()
                .unwrap_or_else(|e| panic!("invalid number `{num}` for `{prop}`: {e}"));
        }
    }
    panic!("CSS property `{prop}` not found in style `{style}`");
}

/// Parse `translate3d(Xpx, Ypx, 0)` from an opening tag's `style` attribute.
fn css_translate3d_y(tag: &str) -> Option<f64> {
    let marker = "translate3d(";
    let start = tag.find(marker)? + marker.len();
    let end = tag[start..].find(')')? + start;
    let parts: Vec<&str> = tag[start..end].split(',').collect();
    if parts.len() < 2 {
        return None;
    }
    let y_str = parts[1].trim().strip_suffix("px")?;
    y_str.trim().parse::<f64>().ok()
}

/// Extract the full `<tag ...>...</tag>` element containing `marker`.
fn element_slice_for<'a>(html: &'a str, tag_name: &str, marker: &str) -> &'a str {
    let marker_pos = html
        .find(marker)
        .unwrap_or_else(|| panic!("marker `{marker}` not found in HTML: {html}"));
    let open_prefix = format!("<{tag_name}");
    let start = html[..marker_pos]
        .rfind(&open_prefix)
        .unwrap_or_else(|| panic!("opening `{open_prefix}` before `{marker}` not found: {html}"));
    let close_tag = format!("</{tag_name}>");
    let end = html[marker_pos..]
        .find(&close_tag)
        .map(|offset| marker_pos + offset + close_tag.len())
        .unwrap_or_else(|| panic!("closing `{close_tag}` after `{marker}` not found: {html}"));
    &html[start..end]
}

/// Assert no `<div` or `<style` appears outside `<td>`/`<th>` cells inside a
/// `<tr>...</tr>` or `<table>...</table>` fragment.
fn assert_no_direct_div_or_style_outside_cells(fragment: &str, label: &str) {
    let mut cell_depth: usize = 0;
    let mut rest = fragment;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        let Some(gt) = rest.find('>') else {
            break;
        };
        let raw_tag = rest[..gt].trim();
        rest = &rest[gt + 1..];

        let closing = raw_tag.starts_with('/');
        let name = raw_tag
            .trim_start_matches('/')
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        if closing {
            if name == "td" || name == "th" {
                cell_depth = cell_depth.saturating_sub(1);
            }
            continue;
        }
        if name == "td" || name == "th" {
            cell_depth += 1;
            continue;
        }
        if cell_depth == 0 && (name == "div" || name == "style") {
            panic!(
                "{label}: invalid `<{name}>` emitted outside table cell in HTML fragment: {fragment}"
            );
        }
    }
}

// --- Overlay modifiers: HiDPI viewport clamps in CSS px -------------------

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
    let mut dom = VirtualDom::new_with_props(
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
        ctx.start_with_id(
            DragId::auto(),
            DragStart::new(1u32, Point::new(0.0, 0.0))
                .with_source_rect(Some(Rect::new(0.0, 0.0, 100.0, 50.0))),
        );
        world.begin_from(rec.key);
        ctx.update_pointer(Point::new(950.0, 700.0));
    });
    rerender(&mut dom);

    let html = dioxus_ssr::render(&dom);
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

// --- Overlay modifiers: cross-DPI element uses scaled dimensions ----------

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
    let mut dom_a = VirtualDom::new_with_props(
        window_a,
        WindowAProps {
            world_slot: world_slot.clone(),
        },
    );
    dom_a.rebuild_in_place();
    let world = world_slot.get().expect("world created");

    let mut dom_b = world.vdom(window_b);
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

        let mut ctx = world.context();
        ctx.start_with_id(
            DragId::auto(),
            DragStart::new(1u32, Point::new(0.0, 0.0))
                .with_source_rect(Some(Rect::new(0.0, 0.0, 100.0, 50.0))),
        );
        world.begin_from(rec_a.key);
        // Move to Window B client (350, 350) -> global (1350, 350).
        world.track_global(GlobalPoint::new(1350.0, 350.0));
    });
    rerender(&mut dom_a);
    rerender(&mut dom_b);

    let html_b = dioxus_ssr::render(&dom_b);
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

// --- Overlay modifiers: foreign window does not bleed origin/container -----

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
    let mut dom_a = VirtualDom::new_with_props(
        window_a,
        WindowAProps {
            world_slot: world_slot.clone(),
        },
    );
    dom_a.rebuild_in_place();
    let world = world_slot.get().expect("world created");

    let mut dom_b = world.vdom(window_b);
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

        let mut ctx = world.context();
        ctx.start_with_id(
            DragId::auto(),
            DragStart::new(1u32, Point::new(20.0, 40.0))
                .with_source(Some(SHARED_ZONE))
                .with_source_rect(Some(Rect::new(20.0, 40.0, 50.0, 50.0))),
        );
        world.begin_from(rec_a.key);
        // Move into Window B at client (250, 250) -> global (750, 350).
        world.track_global(GlobalPoint::new(750.0, 350.0));
    });
    rerender(&mut dom_a);
    rerender(&mut dom_b);

    let html_b = dioxus_ssr::render(&dom_b);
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

// --- Overlay modifiers: KeepInside does not jump on settle unmount --------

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
    let mut dom = VirtualDom::new_with_props(
        app,
        SceneProps {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    sim.place(&dom, ZoneId::new(1), Rect::new(0.0, 0.0, 200.0, 200.0));
    sim.place(&dom, ZoneId::new(2), Rect::new(220.0, 0.0, 200.0, 200.0));

    let mut dnd = dnd_slot.get().expect("dnd captured");
    dom.in_runtime(|| {
        dnd.start_with_id(
            DragId::auto(),
            DragStart::new(1u32, Point::new(10.0, 10.0))
                .with_source(Some(ZoneId::new(1)))
                .with_source_rect(Some(Rect::new(10.0, 10.0, 50.0, 50.0))),
        );
    });
    sim.move_to(&dom, Point::new(260.0, 50.0));
    rerender(&mut dom);

    // During drag, KeepInside clamps left to 200 - 50 = 150px.
    let drag_html = dioxus_ssr::render(&dom);
    let drag_tag = opening_tag_for(&drag_html, r#"data-test-overlay="settle-keep-inside""#);
    assert!(
        (css_px(drag_tag, "left") - 150.0).abs() < 1e-6,
        "precondition: expected clamped left: 150px during drag, got: {drag_tag}"
    );

    assert_eq!(sim.release(&dom), Some(ZoneId::new(2)));
    rerender(&mut dom);

    let settle_html = dioxus_ssr::render(&dom);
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

// --- Overlay modifiers: single-window desktop uses WindowGeometry ---------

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
    let mut dom = VirtualDom::new_with_props(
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
    rerender(&mut dom);

    let html = dioxus_ssr::render(&dom);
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

// --- RestrictToAxis ignores non-finite origin -----------------------------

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

// --- Overlay render_snapshot handles same-tick & replacement settle -------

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
    let mut dom = VirtualDom::new_with_props(
        app,
        SceneProps {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    let mut dnd = dnd_slot.get().expect("dnd captured");

    dom.in_runtime(|| {
        dnd.start(
            10u32,
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        let taken = dnd.take_settling(Rect::new(100.0, 100.0, 40.0, 40.0));
        assert!(taken.is_some());
    });
    rerender(&mut dom);

    let html_a = dioxus_ssr::render(&dom);
    assert!(
        html_a.contains("snap-10"),
        "Part A: same-tick start + take_settling must render `snap-10`, got: {html_a}"
    );

    dom.in_runtime(|| dnd.finish_settle());
    rerender(&mut dom);

    dom.in_runtime(|| {
        dnd.start(
            10u32,
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
    });
    rerender(&mut dom);
    assert!(dioxus_ssr::render(&dom).contains("snap-10"));

    dom.in_runtime(|| {
        dnd.start(
            20u32,
            None,
            Point::new(20.0, 20.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        let taken = dnd.take_settling(Rect::new(120.0, 120.0, 40.0, 40.0));
        assert!(taken.is_some());
    });
    rerender(&mut dom);

    let html_b = dioxus_ssr::render(&dom);
    assert!(
        html_b.contains("snap-20"),
        "Part B: replacement same-tick settle must render `snap-20`, got: {html_b}"
    );
    assert!(
        !html_b.contains("snap-10"),
        "Part B: stale `snap-10` must not render during drag 2's settle: {html_b}"
    );
}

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
                    accepts_query: move |q: DropQuery<u32>| q.proposed_effect == DropEffect::Copy,
                    "data-test-id": "copy-zone-b",
                    on_drop: move |_| {},
                    "copy-only"
                }
            }
        }
    }

    let world_slot = Rc::new(Cell::new(None));
    let mut dom_a = VirtualDom::new_with_props(
        window_a,
        WindowAProps {
            world_slot: world_slot.clone(),
        },
    );
    dom_a.rebuild_in_place();
    let world = world_slot.get().expect("world created");

    let mut dom_b = world.vdom(window_b);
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
        let mut ctx = world.context();
        ctx.start(
            1u32,
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        world.begin_from(key_a);
        world.track_global(GlobalPoint::new(550.0, 50.0));
    });
    rerender(&mut dom_b);

    let rejected_1 = dom_a.in_runtime(|| world.rejected_locations());
    assert_eq!(
        rejected_1,
        vec![ZoneLocation {
            window: key_b,
            zone: COPY_ZONE,
        }],
        "track_global over copy-only zone during Move drag must populate rejected_locations"
    );
    let html_b = dioxus_ssr::render(&dom_b);
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        tag_b.contains(r#"data-rejected="true""#),
        "copy-only zone must emit data-rejected=\"true\": {tag_b}"
    );
    assert!(!tag_b.contains("data-over"), "{tag_b}");

    dom_a.in_runtime(|| world.update_modifiers(Modifiers::CONTROL));
    rerender(&mut dom_b);
    assert!(
        dom_a.in_runtime(|| world.rejected_locations()).is_empty(),
        "Ctrl modifier must clear rejected_locations on copy-only zone"
    );
    let html_b = dioxus_ssr::render(&dom_b);
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        tag_b.contains(r#"data-over="true""#) && !tag_b.contains("data-rejected"),
        "Ctrl modifier must flip zone to data-over=\"true\": {tag_b}"
    );

    dom_a.in_runtime(|| world.update_modifiers(Modifiers::empty()));
    rerender(&mut dom_b);
    assert_eq!(dom_a.in_runtime(|| world.rejected_locations()).len(), 1);
    let html_b = dioxus_ssr::render(&dom_b);
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        tag_b.contains(r#"data-rejected="true""#) && !tag_b.contains("data-over"),
        "releasing Ctrl must flip zone back to data-rejected=\"true\": {tag_b}"
    );

    dom_a.in_runtime(|| world.track_global(GlobalPoint::new(900.0, 900.0)));
    rerender(&mut dom_b);
    assert!(dom_a.in_runtime(|| world.rejected_locations()).is_empty());
    let html_b = dioxus_ssr::render(&dom_b);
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
    rerender(&mut dom_b);

    dom_a.in_runtime(|| {
        let mut ctx = world.context();
        ctx.start(
            2u32,
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        world.begin_from(key_a);
        world.track_global(GlobalPoint::new(550.0, 50.0));
        assert!(!world.rejected_locations().is_empty());

        ctx.start(
            3u32,
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        world.begin_from(key_a);
    });
    rerender(&mut dom_b);
    assert!(
        dom_a.in_runtime(|| world.rejected_locations()).is_empty(),
        "begin_from must clear prior rejected_locations"
    );
    let html_b = dioxus_ssr::render(&dom_b);
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(
        !tag_b.contains("data-rejected"),
        "new drag must not show stale data-rejected before moving: {tag_b}"
    );

    dom_a.in_runtime(|| {
        world.track_global(GlobalPoint::new(550.0, 50.0));
        assert!(!world.rejected_locations().is_empty());
        assert_eq!(world.drop_at_global(GlobalPoint::new(550.0, 50.0)), None);
        assert!(world.rejected_locations().is_empty());
    });
    rerender(&mut dom_b);
    let html_b = dioxus_ssr::render(&dom_b);
    let tag_b = opening_tag_for(&html_b, r#"data-test-id="copy-zone-b""#);
    assert!(!tag_b.contains("data-rejected"), "{tag_b}");
}

// --- FirstMatch prefers strategy-2 exact hit over strategy-1 recovery ------

#[test]
fn first_match_with_default_recovery_radius_prefers_strategy_two_exact_hit_over_strategy_one_recovery(
) {
    #[derive(Clone, Props)]
    struct SceneProps {
        dnd_slot: Rc<Cell<Option<DndContext<u32>>>>,
        dropped_to: Rc<Cell<Option<ZoneId>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
                && Rc::ptr_eq(&self.dropped_to, &other.dropped_to)
        }
    }

    #[component]
    fn CaptureDnd(dnd_slot: Rc<Cell<Option<DndContext<u32>>>>) -> Element {
        dnd_slot.set(Some(use_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        let drop_a = props.dropped_to.clone();
        let drop_b = props.dropped_to.clone();
        rsx! {
            DndProvider::<u32> {
                release: ReleasePolicy::first_match([
                    CollisionStrategy::PointerWithin,
                    CollisionStrategy::RectIntersection,
                ]),
                DragSimProbe::<u32> {}
                CaptureDnd { dnd_slot: props.dnd_slot }
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    on_drop: move |o: DropOutcome<u32>| drop_a.set(Some(o.to)),
                    "zone-a"
                }
                DropZone::<u32> {
                    id: ZoneId::new(2),
                    on_drop: move |o: DropOutcome<u32>| drop_b.set(Some(o.to)),
                    "zone-b"
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let dropped_to = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        SceneProps {
            dnd_slot: dnd_slot.clone(),
            dropped_to: dropped_to.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    sim.place(&dom, ZoneId::new(1), Rect::new(0.0, 0.0, 100.0, 100.0));
    sim.place(&dom, ZoneId::new(2), Rect::new(120.0, 0.0, 100.0, 100.0));

    let mut dnd = dnd_slot.get().expect("dnd captured");
    dom.in_runtime(|| {
        dnd.start_with_id(
            DragId::auto(),
            DragStart::new(1u32, Point::new(0.0, 0.0))
                .with_grab(Point::new(5.0, 20.0))
                .with_source_rect(Some(Rect::new(0.0, 0.0, 40.0, 40.0))),
        );
    });

    // At (108, 50), pointer is 8px from Zone A and 12px from Zone B, while
    // active_rect (103, 30, 40, 40) strictly intersects Zone B (120..143).
    sim.move_to(&dom, Point::new(108.0, 50.0));
    assert_eq!(
        sim.over(&dom),
        Some(ZoneId::new(2)),
        "precondition: hover picks exact RectIntersection hit on Zone B"
    );

    let released = sim.release(&dom);
    assert_eq!(
        released,
        Some(ZoneId::new(2)),
        "release must match hover and pick strategy 2 exact hit (Zone B), not strategy 1 recovery (Zone A)"
    );
    assert_eq!(dropped_to.get(), Some(ZoneId::new(2)));
}

// --- HoldTimer inside <tr Draggable / SortableItem> emits valid HTML ------

#[tokio::test(start_paused = true)]
async fn hold_timer_inside_tr_draggable_and_sortable_item_emits_no_div_or_bare_style() {
    fn draggable_table_app() -> Element {
        rsx! {
            DndProvider::<u32> {
                table {
                    tbody {
                        Draggable::<u32> {
                            payload: 1u32,
                            as_tag: ElementTag::Tr,
                            activation: ActivationPolicy::delay(Duration::from_millis(200), 8.0),
                            "data-test-id": "drag-tr",
                            td { "drag-row-cell" }
                        }
                    }
                }
            }
        }
    }

    let mut drag_dom = VirtualDom::new(draggable_table_app);
    let mut drag_ids = ElementIdTracker::default();
    drag_dom.rebuild(&mut drag_ids);
    flush_tracked(&mut drag_dom, &mut drag_ids);

    dispatch_pointer(
        &mut drag_dom,
        drag_ids.id("drag-tr"),
        "pointerdown",
        TestPointer::primary_down(1, Point::new(10.0, 10.0)),
    );
    flush_tracked(&mut drag_dom, &mut drag_ids);

    let drag_html = dioxus_ssr::render(&drag_dom);
    let drag_tr = element_slice_for(&drag_html, "tr", r#"data-test-id="drag-tr""#);
    assert!(
        !drag_tr.contains("<div") && !drag_tr.contains("<style"),
        "HoldTimer backed by dioxus-timers must emit zero sentinel DOM nodes inside <tr>: {drag_tr}"
    );
    assert_no_direct_div_or_style_outside_cells(drag_tr, "Draggable(Tr) HoldTimer");
    assert!(
        !drag_tr.contains(r#"data-dragging="true""#),
        "delay activation must not start before 200ms elapses: {drag_tr}"
    );

    tokio::time::advance(Duration::from_millis(200)).await;
    tokio::task::yield_now().await;
    flush_tracked(&mut drag_dom, &mut drag_ids);
    let active_drag_html = dioxus_ssr::render(&drag_dom);
    let active_drag_tr = element_slice_for(&active_drag_html, "tr", r#"data-test-id="drag-tr""#);
    assert!(
        active_drag_tr.contains(r#"data-dragging="true""#),
        "HoldTimer must activate Draggable(Tr) drag after 200ms: {active_drag_tr}"
    );
    assert_no_direct_div_or_style_outside_cells(active_drag_tr, "Draggable(Tr) active drag");

    fn sortable_table_app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                table {
                    SortableGroup::<u32> {
                        as_tag: ElementTag::Tbody,
                        activation: Some(ActivationPolicy::delay(Duration::from_millis(200), 8.0)),
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            as_tag: ElementTag::Tr,
                            "data-test-id": "sort-tr",
                            td { "sort-row-cell" }
                        }
                    }
                }
            }
        }
    }

    let mut sort_dom = VirtualDom::new(sortable_table_app);
    let mut sort_ids = ElementIdTracker::default();
    sort_dom.rebuild(&mut sort_ids);
    flush_tracked(&mut sort_dom, &mut sort_ids);

    dispatch_pointer(
        &mut sort_dom,
        sort_ids.id("sort-tr"),
        "pointerdown",
        TestPointer::primary_down(2, Point::new(10.0, 10.0)),
    );
    flush_tracked(&mut sort_dom, &mut sort_ids);

    let sort_html = dioxus_ssr::render(&sort_dom);
    let sort_tr = element_slice_for(&sort_html, "tr", r#"data-test-id="sort-tr""#);
    assert!(
        !sort_tr.contains("<div") && !sort_tr.contains("<style"),
        "HoldTimer backed by dioxus-timers must emit zero sentinel DOM nodes inside SortableItem(Tr): {sort_tr}"
    );
    assert_no_direct_div_or_style_outside_cells(sort_tr, "SortableItem(Tr) HoldTimer");

    tokio::time::advance(Duration::from_millis(200)).await;
    tokio::task::yield_now().await;
    flush_tracked(&mut sort_dom, &mut sort_ids);
    let active_sort_html = dioxus_ssr::render(&sort_dom);
    let active_sort_tr = element_slice_for(&active_sort_html, "tr", r#"data-test-id="sort-tr""#);
    assert!(
        active_sort_tr.contains(r#"data-dragging="true""#),
        "HoldTimer must activate SortableItem(Tr) drag after 200ms: {active_sort_tr}"
    );
    assert_no_direct_div_or_style_outside_cells(active_sort_tr, "SortableItem(Tr) active drag");
}

// --- SortableList/Grid(Tbody) inside <table> emits no bare div/style ------

#[test]
fn sortable_list_and_grid_tbody_inside_table_emit_no_div_or_style_direct_children_of_table() {
    fn list_table_app() -> Element {
        rsx! {
            table {
                "data-test-table": "list",
                SortableList {
                    len: 2,
                    as_tag: ElementTag::Tbody,
                    item_tag: ElementTag::Tr,
                    render: move |ix| rsx! { td { "list-row-{ix}" } },
                    on_sort: move |_| {},
                }
            }
        }
    }

    let mut list_dom = VirtualDom::new(list_table_app);
    list_dom.rebuild_in_place();
    let list_html = dioxus_ssr::render(&list_dom);
    let list_table = element_slice_for(&list_html, "table", r#"data-test-table="list""#);
    assert_no_direct_div_or_style_outside_cells(list_table, "SortableList(Tbody) inside <table>");

    fn grid_table_app() -> Element {
        rsx! {
            table {
                "data-test-table": "grid",
                SortableGrid {
                    len: 2,
                    cols: 2,
                    as_tag: ElementTag::Tbody,
                    item_tag: ElementTag::Tr,
                    render: move |ix| rsx! { td { "grid-row-{ix}" } },
                    on_sort: move |_| {},
                }
            }
        }
    }

    let mut grid_dom = VirtualDom::new(grid_table_app);
    grid_dom.rebuild_in_place();
    let grid_html = dioxus_ssr::render(&grid_dom);
    let grid_table = element_slice_for(&grid_html, "table", r#"data-test-table="grid""#);
    assert_no_direct_div_or_style_outside_cells(grid_table, "SortableGrid(Tbody) inside <table>");
}

// --- Draggable & SortableItem on Tr/Li do not clobber native role ---------

#[test]
fn draggable_and_sortable_item_on_tr_and_li_do_not_clobber_native_role_with_button() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                table {
                    tbody {
                        Draggable::<u32> {
                            payload: 1u32,
                            as_tag: ElementTag::Tr,
                            "data-test-id": "drag-tr",
                            td { "row" }
                        }
                    }
                }
                ul {
                    Draggable::<u32> {
                        payload: 2u32,
                        as_tag: ElementTag::Li,
                        "data-test-id": "drag-li",
                        "item"
                    }
                }
                Draggable::<u32> {
                    payload: 3u32,
                    role: "option",
                    "data-test-id": "drag-option",
                    "option"
                }
            }
            SortableProvider::<u32> {
                table {
                    SortableGroup::<u32> {
                        as_tag: ElementTag::Tbody,
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            as_tag: ElementTag::Tr,
                            "data-test-id": "sort-tr",
                            td { "sort-row" }
                        }
                    }
                }
                SortableGroup::<u32> {
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 2u32,
                        position: 0,
                        role: "option",
                        "data-test-id": "sort-option",
                        "sort-option"
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let drag_tr = opening_tag_for(&html, r#"data-test-id="drag-tr""#);
    assert!(
        !drag_tr.contains(r#"role="button""#),
        "Draggable(Tr) must not overwrite native row semantics with role=\"button\": {drag_tr}"
    );

    let drag_li = opening_tag_for(&html, r#"data-test-id="drag-li""#);
    assert!(
        !drag_li.contains(r#"role="button""#),
        "Draggable(Li) must not overwrite native listitem semantics with role=\"button\": {drag_li}"
    );

    let sort_tr = opening_tag_for(&html, r#"data-test-id="sort-tr""#);
    assert!(
        !sort_tr.contains(r#"role="button""#),
        "SortableItem(Tr) must not overwrite native row semantics with role=\"button\": {sort_tr}"
    );

    let drag_opt = opening_tag_for(&html, r#"data-test-id="drag-option""#);
    assert!(
        drag_opt.contains(r#"role="option""#) && !drag_opt.contains(r#"role="button""#),
        "caller-supplied role=\"option\" on Draggable must be preserved: {drag_opt}"
    );

    let sort_opt = opening_tag_for(&html, r#"data-test-id="sort-option""#);
    assert!(
        sort_opt.contains(r#"role="option""#) && !sort_opt.contains(r#"role="button""#),
        "caller-supplied role=\"option\" on SortableItem must be preserved: {sort_opt}"
    );
}

// --- SortableItem preserves caller onclick handler ------------------------

#[test]
fn sortable_item_preserves_caller_onclick_handler() {
    #[derive(Clone, Props)]
    struct SceneProps {
        clicked: Rc<Cell<bool>>,
        clicked_with_sel: Rc<Cell<bool>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.clicked, &other.clicked)
                && Rc::ptr_eq(&self.clicked_with_sel, &other.clicked_with_sel)
        }
    }

    fn app(props: SceneProps) -> Element {
        let clicked = props.clicked.clone();
        let clicked_with_sel = props.clicked_with_sel.clone();
        let sel = use_selection::<u32>();
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 1u32,
                        position: 0,
                        attributes: vec![
                            Attribute::new("data-test-id", "clickable-card", None, false),
                            Attribute::new(
                                "onclick",
                                dioxus::core::AttributeValue::listener(
                                    move |_: Event<dioxus::html::PlatformEventData>| {
                                        clicked.set(true);
                                    },
                                ),
                                None,
                                false,
                            ),
                        ],
                        "card"
                    }
                }
                SortableGroup::<u32> {
                    selection: Some(sel),
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 2u32,
                        position: 0,
                        attributes: vec![
                            Attribute::new(
                                "data-test-id",
                                "clickable-selectable-card",
                                None,
                                false,
                            ),
                            Attribute::new(
                                "onclick",
                                dioxus::core::AttributeValue::listener(
                                    move |_: Event<dioxus::html::PlatformEventData>| {
                                        clicked_with_sel.set(true);
                                    },
                                ),
                                None,
                                false,
                            ),
                        ],
                        "selectable-card"
                    }
                }
            }
        }
    }

    let clicked = Rc::new(Cell::new(false));
    let clicked_with_sel = Rc::new(Cell::new(false));
    let mut dom = VirtualDom::new_with_props(
        app,
        SceneProps {
            clicked: clicked.clone(),
            clicked_with_sel: clicked_with_sel.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_tracked(&mut dom, &mut ids);

    dispatch_click(&mut dom, ids.id("clickable-card"), TestMouse::default());
    assert!(
        clicked.get(),
        "caller onclick on SortableItem must fire on normal click"
    );

    dispatch_click(
        &mut dom,
        ids.id("clickable-selectable-card"),
        TestMouse::default(),
    );
    assert!(
        clicked_with_sel.get(),
        "caller onclick on SortableItem with selection must also fire"
    );
}

// --- SortableItem does not inject visibility: inherit when idle -----------

#[test]
fn sortable_item_does_not_inject_visibility_inherit_or_strip_caller_visibility_when_not_settling() {
    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 1u32,
                        position: 0,
                        "data-test-id": "vis-plain",
                        "plain"
                    }
                    SortableItem::<u32> {
                        id: 2u32,
                        position: 1,
                        "data-test-id": "vis-hidden",
                        style: "visibility: hidden;",
                        "hidden"
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let plain_tag = opening_tag_for(&html, r#"data-test-id="vis-plain""#);
    assert!(
        !plain_tag.contains("visibility: inherit"),
        "idle SortableItem must not inject `visibility: inherit`: {plain_tag}"
    );

    let hidden_tag = opening_tag_for(&html, r#"data-test-id="vis-hidden""#);
    assert!(
        hidden_tag.contains("visibility: hidden"),
        "idle SortableItem must preserve caller `visibility: hidden`: {hidden_tag}"
    );
}

// --- SortableItem auto-settle with duplicate key across groups ------------

#[test]
fn sortable_item_auto_settle_with_duplicate_key_across_groups_only_hides_target_group() {
    const G1: SortableGroupId = SortableGroupId::new(1);
    const G2: SortableGroupId = SortableGroupId::new(2);

    fn app() -> Element {
        let mut g2_items = use_signal(|| vec![10u32]);
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: G1,
                    label: "group-1",
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 42u32,
                        position: 0,
                        label: "g1-42",
                        "data-test-id": "g1-42",
                        "source-42"
                    }
                }
                SortableGroup::<u32> {
                    id: G2,
                    label: "group-2",
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        if !g2_items.read().contains(&ev.active) {
                            g2_items.write().push(ev.active);
                        }
                    },
                    for (pos, id) in g2_items.read().clone().into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("g2-{id}"),
                            "data-test-id": format!("g2-{id}"),
                            "target-{id}"
                        }
                    }
                }
                SortableOverlay::<u32> {
                    settle: SettleConfig::default(),
                    render: move |p: SortablePayload<u32>| rsx! { span { "ghost-{p.item}" } },
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(&dom, "group-1", Rect::new(0.0, 0.0, 120.0, 120.0));
    sim.place_by_label(&dom, "g1-42", Rect::new(0.0, 0.0, 120.0, 40.0));
    sim.place_by_label(&dom, "group-2", Rect::new(200.0, 0.0, 120.0, 120.0));
    sim.place_by_label(&dom, "g2-10", Rect::new(200.0, 0.0, 120.0, 40.0));

    // Copy/mirror scenario: G1 retains item 42 while G2 also mounts item 42.
    sim.pick_up(&dom, SortablePayload::new(G1, 42, 0));
    sim.move_to(&dom, Point::new(260.0, 35.0));
    assert!(sim.release(&dom).is_some(), "drop into G2 must succeed");
    rerender(&mut dom);

    let html = dioxus_ssr::render(&dom);
    let g2_42 = opening_tag_for(&html, r#"data-test-id="g2-42""#);
    assert!(
        g2_42.contains(r#"data-settling="true""#) && g2_42.contains("visibility: hidden"),
        "receiving group G2's item 42 must hide and emit data-settling=\"true\": {g2_42}"
    );

    let g1_42 = opening_tag_for(&html, r#"data-test-id="g1-42""#);
    assert!(
        !g1_42.contains("data-settling") && !g1_42.contains("visibility: hidden"),
        "non-target group G1's copy of item 42 must not be marked settling or hidden: {g1_42}"
    );
}

// --- SortableGroup live_preview gap hover does not flash Append -----------

#[test]
fn sortable_group_live_preview_gap_hover_does_not_flash_append() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "gap-group",
                    live_preview: true,
                    on_reorder: move |_| {},
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("gap-item-{id}"),
                            "data-test-id": format!("gap-item-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    // Group background (0, 0, 200, 140) with 3 items (40px tall) and 8px gaps.
    sim.place_by_label(&dom, "gap-group", Rect::new(0.0, 0.0, 200.0, 140.0));
    sim.place_by_label(&dom, "gap-item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(&dom, "gap-item-2", Rect::new(0.0, 48.0, 200.0, 40.0));
    sim.place_by_label(&dom, "gap-item-3", Rect::new(0.0, 96.0, 200.0, 40.0));

    sim.pick_up(&dom, SortablePayload::new(GROUP, 1, 0));

    sim.move_to(&dom, Point::new(100.0, 80.0));
    rerender(&mut dom);
    let html_over_2 = dioxus_ssr::render(&dom);
    let item2_over_2 = opening_tag_for(&html_over_2, r#"data-test-id="gap-item-2""#);
    let item3_over_2 = opening_tag_for(&html_over_2, r#"data-test-id="gap-item-3""#);
    assert_eq!(css_translate3d_y(item2_over_2), Some(-48.0));
    assert_eq!(css_translate3d_y(item3_over_2).unwrap_or(0.0), 0.0);

    // 8px gap between item 2 (y=48..88) and item 3 (y=96..136).
    sim.move_to(&dom, Point::new(100.0, 92.0));
    rerender(&mut dom);
    let html_gap = dioxus_ssr::render(&dom);
    let item3_gap = opening_tag_for(&html_gap, r#"data-test-id="gap-item-3""#);
    assert!(
        css_translate3d_y(item3_gap).unwrap_or(0.0).abs() < 1e-6,
        "hovering inter-item gap must not flash DropPlacement::Append on item 3: {item3_gap}"
    );

    sim.move_to(&dom, Point::new(100.0, 138.0));
    rerender(&mut dom);
    let html_tail = dioxus_ssr::render(&dom);
    let item3_tail = opening_tag_for(&html_tail, r#"data-test-id="gap-item-3""#);
    assert_eq!(
        css_translate3d_y(item3_tail),
        Some(-48.0),
        "hovering empty tail space below last item must project Append on item 3: {item3_tail}"
    );
}

// --- SortableGroup live_preview multi-select batch displacement -----------

#[test]
fn sortable_group_live_preview_multi_select_projects_full_batch_displacement() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    fn app() -> Element {
        let mut sel = use_selection::<u32>();
        use_hook(move || {
            sel.toggle(1);
            sel.toggle(2);
        });
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "ms-lp-group",
                    selection: Some(sel),
                    live_preview: true,
                    on_reorder: move |_| {},
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("ms-lp-{id}"),
                            "data-test-id": format!("ms-lp-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(&dom, "ms-lp-group", Rect::new(0.0, 0.0, 200.0, 150.0));
    sim.place_by_label(&dom, "ms-lp-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(&dom, "ms-lp-2", Rect::new(0.0, 50.0, 200.0, 40.0));
    sim.place_by_label(&dom, "ms-lp-3", Rect::new(0.0, 100.0, 200.0, 40.0));

    sim.pick_up(
        &dom,
        SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 2]),
    );
    sim.move_to(&dom, Point::new(100.0, 135.0));
    rerender(&mut dom);

    let html = dioxus_ssr::render(&dom);
    let item3 = opening_tag_for(&html, r#"data-test-id="ms-lp-3""#);
    assert_eq!(
        css_translate3d_y(item3),
        Some(-100.0),
        "multi-select batch [1, 2] After(3) must shift item 3 up by 2 slots (-100px), not 1 slot (-50px): {item3}"
    );
}

// --- SortableGroup live_preview survives mid-drag RectRefresh -------------

#[test]
fn sortable_group_live_preview_survives_mid_drag_rect_refresh_without_corrupting_offsets() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    #[derive(Clone, Props)]
    struct SceneProps {
        refresh_slot: Rc<Cell<Option<RectRefresh>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.refresh_slot, &other.refresh_slot)
        }
    }

    #[component]
    fn CaptureRefresh(refresh_slot: Rc<Cell<Option<RectRefresh>>>) -> Element {
        refresh_slot.set(Some(use_rect_refresh()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                CaptureRefresh { refresh_slot: props.refresh_slot }
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "rr-group",
                    live_preview: true,
                    "data-test-id": "rr-group",
                    on_reorder: move |_| {},
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("rr-item-{id}"),
                            "data-test-id": format!("rr-item-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let refresh_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        SceneProps {
            refresh_slot: refresh_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_tracked(&mut dom, &mut ids);

    let m_group = TestMounted::new(Rect::new(0.0, 0.0, 200.0, 150.0));
    let m_1 = TestMounted::new(Rect::new(0.0, 0.0, 200.0, 40.0));
    let m_2 = TestMounted::new(Rect::new(0.0, 50.0, 200.0, 40.0));
    let m_3 = TestMounted::new(Rect::new(0.0, 100.0, 200.0, 40.0));

    dispatch_mounted(&mut dom, ids.id("rr-group"), m_group);
    dispatch_mounted(&mut dom, ids.id("rr-item-1"), m_1);
    dispatch_mounted(&mut dom, ids.id("rr-item-2"), m_2.clone());
    dispatch_mounted(&mut dom, ids.id("rr-item-3"), m_3.clone());
    flush_tracked(&mut dom, &mut ids);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.pick_up(&dom, SortablePayload::new(GROUP, 1, 0));
    sim.move_to(&dom, Point::new(100.0, 135.0));
    flush_tracked(&mut dom, &mut ids);

    let before_html = dioxus_ssr::render(&dom);
    assert_eq!(
        css_translate3d_y(opening_tag_for(&before_html, r#"data-test-id="rr-item-2""#)),
        Some(-50.0),
        "precondition: item 2 must project -50px before RectRefresh"
    );
    assert_eq!(
        css_translate3d_y(opening_tag_for(&before_html, r#"data-test-id="rr-item-3""#)),
        Some(-50.0),
        "precondition: item 3 must project -50px before RectRefresh"
    );

    // Simulate getBoundingClientRect() reporting the CSS-translated DOM rects
    // during a mid-drag RectRefresh (e.g. AutoScroll ping).
    m_2.rect.set(Rect::new(0.0, 0.0, 200.0, 40.0));
    m_3.rect.set(Rect::new(0.0, 50.0, 200.0, 40.0));
    let refresh = refresh_slot.get().expect("RectRefresh captured");
    dom.in_runtime(|| refresh.refresh_all());
    flush_tracked(&mut dom, &mut ids);

    sim.move_to(&dom, Point::new(100.0, 136.0));
    flush_tracked(&mut dom, &mut ids);

    let after_html = dioxus_ssr::render(&dom);
    let item2_after = opening_tag_for(&after_html, r#"data-test-id="rr-item-2""#);
    let item3_after = opening_tag_for(&after_html, r#"data-test-id="rr-item-3""#);
    assert_eq!(
        css_translate3d_y(item2_after),
        Some(-50.0),
        "mid-drag RectRefresh must not corrupt item 2's live_preview offset: {item2_after}"
    );
    assert_eq!(
        css_translate3d_y(item3_after),
        Some(-50.0),
        "mid-drag RectRefresh must not corrupt item 3's live_preview offset: {item3_after}"
    );
}

// --- Multi-select pointer drop on selected peer does not Append -----------

#[test]
fn multi_select_sortable_pointer_drop_on_selected_peer_does_not_fall_through_to_append() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    #[derive(Clone, Props)]
    struct SceneProps {
        reorders: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        items_out: Rc<RefCell<Vec<u32>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.reorders, &other.reorders)
                && Rc::ptr_eq(&self.items_out, &other.items_out)
        }
    }

    fn app(props: SceneProps) -> Element {
        let mut items = use_signal(|| vec![1u32, 2, 3, 4]);
        let mut sel = use_selection::<u32>();
        use_hook(move || {
            sel.toggle(1);
            sel.toggle(3);
        });
        let reorders = props.reorders.clone();
        let items_out = props.items_out.clone();
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "peer-group",
                    selection: Some(sel),
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        reorders.borrow_mut().push(ev.clone());
                        apply_multi_reorder(&mut items.write(), &ev);
                        *items_out.borrow_mut() = items.read().clone();
                    },
                    for (pos, id) in items.read().clone().into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("peer-item-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let reorders = Rc::new(RefCell::new(Vec::new()));
    let items_out = Rc::new(RefCell::new(vec![1u32, 2, 3, 4]));
    let mut dom = VirtualDom::new_with_props(
        app,
        SceneProps {
            reorders: reorders.clone(),
            items_out: items_out.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(&dom, "peer-group", Rect::new(0.0, 0.0, 200.0, 200.0));
    sim.place_by_label(&dom, "peer-item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(&dom, "peer-item-2", Rect::new(0.0, 50.0, 200.0, 40.0));
    sim.place_by_label(&dom, "peer-item-3", Rect::new(0.0, 100.0, 200.0, 40.0));
    sim.place_by_label(&dom, "peer-item-4", Rect::new(0.0, 150.0, 200.0, 40.0));

    sim.pick_up(
        &dom,
        SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 3]),
    );
    sim.move_to(&dom, Point::new(100.0, 120.0));
    let _ = sim.release(&dom);
    rerender(&mut dom);

    let fired = reorders.borrow();
    assert!(
        !fired.iter().any(|ev| ev.target == DropPlacement::Append),
        "dropping onto selected peer 3 must not fall through to group DropPlacement::Append: {fired:?}"
    );
    assert_eq!(
        *items_out.borrow(),
        vec![1, 2, 3, 4],
        "items must remain unchanged after dropping on a selected peer"
    );
}

// --- Multi-select refreshes batch order after unmoved item's siblings -----

#[test]
fn multi_select_sortable_refreshes_batch_order_when_siblings_reorder_after_unmoved_item() {
    #[derive(Clone, Props)]
    struct SceneProps {
        items_sig: Rc<Cell<Option<Signal<Vec<u32>>>>>,
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.items_sig, &other.items_sig)
                && Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureSortableDnd(slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>) -> Element {
        slot.set(Some(use_sortable_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        let items = use_signal(|| vec![1u32, 2, 3, 4]);
        props.items_sig.set(Some(items));
        let mut sel = use_selection::<u32>();
        use_hook(move || {
            sel.toggle(1);
            sel.toggle(2);
            sel.toggle(4);
        });
        rsx! {
            SortableProvider::<u32> {
                CaptureSortableDnd { slot: props.dnd_slot }
                SortableGroup::<u32> {
                    selection: Some(sel),
                    on_reorder: move |_| {},
                    for (pos, id) in items.read().clone().into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            "data-test-id": format!("batch-item-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let items_sig = Rc::new(Cell::new(None));
    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        SceneProps {
            items_sig: items_sig.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_tracked(&mut dom, &mut ids);

    let mut items = items_sig.get().expect("items signal captured");
    dom.in_runtime(|| items.set(vec![1, 4, 2, 3]));
    flush_tracked(&mut dom, &mut ids);

    let item1 = ids.id("batch-item-1");
    dispatch_pointer(
        &mut dom,
        item1,
        "pointerdown",
        TestPointer::primary_down(1, Point::new(10.0, 10.0)),
    );
    dispatch_pointer(
        &mut dom,
        item1,
        "pointermove",
        TestPointer::primary_move(1, Point::new(10.0, 30.0)),
    );
    flush_tracked(&mut dom, &mut ids);

    let dnd = dnd_slot.get().expect("sortable dnd captured");
    let payload = dom
        .in_runtime(|| dnd.payload())
        .expect("drag must have started on item 1");
    assert_eq!(
        payload.selected,
        vec![1, 4, 2],
        "batch order must reflect updated visual order [1, 4, 2], not stale [1, 2, 4]"
    );
}

// --- apply_multi_reorder dedups singleton & checks MissingActive first ----

#[test]
fn apply_multi_reorder_dedups_before_singleton_delegation_and_checks_missing_active_first() {
    let g = SortableGroupId::new(1);

    let mut items_a = vec![1u32, 2, 3];
    let ev_a = ReorderEvent::new(1, g, g, DropPlacement::On(3)).with_selected(vec![1, 1]);
    assert_eq!(
        apply_multi_reorder(&mut items_a, &ev_a),
        ReorderOutcome::Applied
    );
    assert_eq!(
        items_a,
        vec![3, 2, 1],
        "deduped singleton batch [1, 1] with On(3) must swap 1 and 3"
    );

    let mut items_b = vec![1u32, 2];
    let ev_b = ReorderEvent::new(99, g, g, DropPlacement::Before(88)).with_selected(vec![99, 100]);
    assert_eq!(
        apply_multi_reorder(&mut items_b, &ev_b),
        ReorderOutcome::MissingActive
    );
    assert_eq!(items_b, vec![1, 2]);
}

// --- apply_tree_drop preserves DFS pre-order subtrees & sibling no-ops ----

#[test]
fn apply_tree_drop_preserves_dfs_preorder_subtrees_and_detects_sibling_noops() {
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Row {
        id: NodeId,
        parent: Option<NodeId>,
    }

    fn base_tree() -> Vec<Row> {
        vec![
            Row {
                id: NodeId(1),
                parent: None,
            },
            Row {
                id: NodeId(2),
                parent: Some(NodeId(1)),
            },
            Row {
                id: NodeId(3),
                parent: Some(NodeId(2)),
            },
            Row {
                id: NodeId(4),
                parent: Some(NodeId(2)),
            },
            Row {
                id: NodeId(5),
                parent: Some(NodeId(1)),
            },
            Row {
                id: NodeId(6),
                parent: None,
            },
        ]
    }

    fn run_drop(nodes: &mut Vec<Row>, ev: &TreeDropEvent<NodeId>) -> TreeDropOutcome {
        apply_tree_drop(
            nodes,
            ev,
            |&id| id,
            |n| n.id,
            |n| n.parent,
            |n, p| n.parent = p,
        )
    }

    let mut nodes = base_tree();
    let expected = nodes.clone();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(5), NodeId(2), DropIntent::After)
        ),
        TreeDropOutcome::NoOp,
        "5 After(2) must be a NoOp"
    );
    assert_eq!(nodes, expected);

    let mut nodes = base_tree();
    let expected = nodes.clone();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(2), NodeId(5), DropIntent::Before)
        ),
        TreeDropOutcome::NoOp,
        "2 Before(5) must be a NoOp"
    );
    assert_eq!(nodes, expected);

    let mut nodes = base_tree();
    let expected = nodes.clone();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(5), NodeId(1), DropIntent::Into)
        ),
        TreeDropOutcome::NoOp,
        "5 Into(1) must be a NoOp"
    );
    assert_eq!(nodes, expected);

    let mut nodes = base_tree();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(2), NodeId(5), DropIntent::After)
        ),
        TreeDropOutcome::Applied
    );
    let ids: Vec<u64> = nodes.iter().map(|n| n.id.as_u64()).collect();
    assert_eq!(
        ids,
        vec![1, 5, 2, 3, 4, 6],
        "2 After(5) must move entire subtree [2, 3, 4] intact after 5"
    );
    assert_eq!(nodes[2].parent, Some(NodeId(1)));
    assert_eq!(nodes[3].parent, Some(NodeId(2)));
    assert_eq!(nodes[4].parent, Some(NodeId(2)));

    // Depth-1 ancestor of 4 is 2 (parent 1), placing 3 after 2's remaining subtree [2, 4].
    let mut nodes = base_tree();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(3), NodeId(4), DropIntent::After).with_target_depth(Some(1)),
        ),
        TreeDropOutcome::Applied
    );
    let ids: Vec<u64> = nodes.iter().map(|n| n.id.as_u64()).collect();
    assert_eq!(
        ids,
        vec![1, 2, 4, 3, 5, 6],
        "outdenting 3 After(4) to depth 1 must place 3 after 2's subtree [2, 4]"
    );
    assert_eq!(nodes[3].id, NodeId(3));
    assert_eq!(nodes[3].parent, Some(NodeId(1)));
}

// --- TreeNodeTarget RTL X-offset, ExpandTimer order, post-render refresh --

#[test]
fn tree_node_target_rtl_x_offset_and_expand_timer_ordering_and_post_render_refresh() {
    let dropped_depth = Rc::new(Cell::new(None::<Option<usize>>));
    #[derive(Clone, Props)]
    struct RtlProps {
        dropped_depth: Rc<Cell<Option<Option<usize>>>>,
    }
    impl PartialEq for RtlProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dropped_depth, &other.dropped_depth)
        }
    }
    fn rtl_app(props: RtlProps) -> Element {
        let dropped_depth = props.dropped_depth.clone();
        rsx! {
            DndProvider::<u64> {
                dir: Direction::Rtl,
                DragSimProbe::<u64> {}
                TreeNodeTarget::<u64> {
                    node: NodeId::new(10),
                    depth: Some(2),
                    indent_width: Some(16.0),
                    label: "rtl-row",
                    "data-test-id": "rtl-row",
                    on_drop: move |ev: TreeDropEvent<u64>| dropped_depth.set(Some(ev.target_depth)),
                    "rtl-label"
                }
            }
        }
    }

    let mut rtl_dom = VirtualDom::new_with_props(
        rtl_app,
        RtlProps {
            dropped_depth: dropped_depth.clone(),
        },
    );
    rtl_dom.rebuild_in_place();
    let mut rtl_sim = drag_sim::<u64>();
    rtl_sim.place_by_label(&rtl_dom, "rtl-row", Rect::new(0.0, 0.0, 200.0, 40.0));

    rtl_sim.pick_up(&rtl_dom, 1u64);
    // Right edge (x=192) in RTL -> x_from_start = 200 - 192 = 8px -> depth 0.
    rtl_sim.move_to(&rtl_dom, Point::new(192.0, 35.0));
    rerender(&mut rtl_dom);
    let html_right = dioxus_ssr::render(&rtl_dom);
    let tag_right = opening_tag_for(&html_right, r#"data-test-id="rtl-row""#);
    assert!(
        tag_right.contains(r#"data-target-depth="0""#),
        "RTL hover near right edge (x=192 of 200) must project depth 0: {tag_right}"
    );

    // Left edge (x=8) in RTL -> x_from_start = 200 - 8 = 192px -> depth 2.
    rtl_sim.move_to(&rtl_dom, Point::new(8.0, 35.0));
    rerender(&mut rtl_dom);
    let html_left = dioxus_ssr::render(&rtl_dom);
    let tag_left = opening_tag_for(&html_left, r#"data-test-id="rtl-row""#);
    assert!(
        tag_left.contains(r#"data-target-depth="2""#),
        "RTL hover near left edge (x=8 of 200) must project depth 2: {tag_left}"
    );

    rtl_sim.move_to(&rtl_dom, Point::new(192.0, 35.0));
    assert!(rtl_sim.release(&rtl_dom).is_some());
    assert_eq!(
        dropped_depth.get(),
        Some(Some(0)),
        "RTL drop near right edge must emit target_depth Some(0)"
    );

    fn timer_order_app() -> Element {
        rsx! {
            DndProvider::<u64> {
                DragSimProbe::<u64> {}
                TreeNodeTarget::<u64> {
                    node: NodeId::new(20),
                    label: "folder-row",
                    expand_after: Some(Duration::from_millis(500)),
                    on_expand: move |_| {},
                    on_drop: move |_| {},
                    span { "folder-label" }
                }
            }
        }
    }

    let mut order_dom = VirtualDom::new(timer_order_app);
    order_dom.rebuild_in_place();
    let mut order_sim = drag_sim::<u64>();
    order_sim.place_by_label(&order_dom, "folder-row", Rect::new(0.0, 0.0, 200.0, 40.0));
    order_sim.pick_up(&order_dom, 1u64);
    order_sim.move_to(&order_dom, Point::new(100.0, 20.0));
    rerender(&mut order_dom);

    let order_html = dioxus_ssr::render(&order_dom);
    assert!(
        order_html.contains(r#"<div data-intent="into"><span>folder-label</span></div>"#)
            && !order_html.contains("dnd-tree-expand"),
        "ExpandTimer backed by dioxus-timers must emit zero DOM nodes around children: {order_html}"
    );

    #[derive(Clone, Props)]
    struct RefreshOrderProps {
        events: Rc<RefCell<Vec<&'static str>>>,
    }
    impl PartialEq for RefreshOrderProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.events, &other.events)
        }
    }

    #[component]
    fn ExpandedChild(events: Rc<RefCell<Vec<&'static str>>>) -> Element {
        use_hook(move || events.borrow_mut().push("child_rendered"));
        rsx! { div { "expanded-child" } }
    }

    fn refresh_order_app(props: RefreshOrderProps) -> Element {
        let mut expanded = use_signal(|| false);
        let expand_events = props.events.clone();
        let child_events = props.events.clone();
        rsx! {
            DndProvider::<u64> {
                DragSimProbe::<u64> {}
                TreeNodeTarget::<u64> {
                    node: NodeId::new(30),
                    label: "zero-expand-row",
                    expand_after: Some(Duration::ZERO),
                    on_expand: move |_| {
                        expand_events.borrow_mut().push("on_expand");
                        expanded.set(true);
                    },
                    on_drop: move |_| {},
                    "parent-folder"
                }
                if expanded() {
                    ExpandedChild { events: child_events }
                }
                DropZone::<u64> {
                    id: ZoneId::new(99),
                    "data-test-id": "observer-zone",
                    on_drop: move |_| {},
                    "observer"
                }
            }
        }
    }

    let events = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let mut ref_dom = VirtualDom::new_with_props(
        refresh_order_app,
        RefreshOrderProps {
            events: events.clone(),
        },
    );
    let mut ref_ids = ElementIdTracker::default();
    ref_dom.rebuild(&mut ref_ids);
    flush_tracked(&mut ref_dom, &mut ref_ids);

    let refresh_events = events.clone();
    let observer_mounted =
        TestMounted::new(Rect::new(0.0, 100.0, 200.0, 40.0)).with_on_read(move |read_count| {
            // Skip initial onmounted read (#1); log subsequent RectRefresh reads.
            if read_count > 1 {
                refresh_events.borrow_mut().push("refresh_measured");
            }
        });
    dispatch_mounted(&mut ref_dom, ref_ids.id("observer-zone"), observer_mounted);
    flush_tracked(&mut ref_dom, &mut ref_ids);

    let mut ref_sim = drag_sim::<u64>();
    ref_sim.place_by_label(
        &ref_dom,
        "zero-expand-row",
        Rect::new(0.0, 0.0, 200.0, 40.0),
    );
    ref_sim.pick_up(&ref_dom, 1u64);
    ref_sim.move_to(&ref_dom, Point::new(100.0, 20.0));
    flush_tracked(&mut ref_dom, &mut ref_ids);

    let log = events.borrow();
    let expand_ix = log
        .iter()
        .position(|&e| e == "on_expand")
        .unwrap_or_else(|| panic!("on_expand must fire: {log:?}"));
    let child_ix = log
        .iter()
        .position(|&e| e == "child_rendered")
        .unwrap_or_else(|| panic!("expanded child must render: {log:?}"));
    let refresh_ix = log
        .iter()
        .position(|&e| e == "refresh_measured")
        .unwrap_or_else(|| panic!("RectRefresh must run after expand: {log:?}"));
    assert!(
        expand_ix < child_ix && child_ix < refresh_ix,
        "RectRefresh must run AFTER expanded child mounts, got sequence: {log:?}"
    );
}

// --- DragSim lights up data-dragging on mounted sources -------------------

#[test]
fn drag_sim_lights_up_data_dragging_on_mounted_sources() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                Draggable::<u32> {
                    payload: 7u32,
                    "data-test-id": "source-7",
                    "item-7"
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<u32>();

    sim.pick_up(&dom, 7u32);
    rerender(&mut dom);
    let html_ptr = dioxus_ssr::render(&dom);
    let tag_ptr = opening_tag_for(&html_ptr, r#"data-test-id="source-7""#);
    assert!(
        tag_ptr.contains(r#"data-dragging="true""#),
        "DragSim::pick_up must light up data-dragging=\"true\" on matching mounted source: {tag_ptr}"
    );

    sim.cancel(&dom);
    rerender(&mut dom);

    sim.pick_up_keyboard(&dom, 7u32, None);
    rerender(&mut dom);
    let html_kb = dioxus_ssr::render(&dom);
    let tag_kb = opening_tag_for(&html_kb, r#"data-test-id="source-7""#);
    assert!(
        tag_kb.contains(r#"data-dragging="true""#),
        "DragSim::pick_up_keyboard must light up data-dragging=\"true\" on matching mounted source: {tag_kb}"
    );
}

// --- warn_if_unmounted fires in DragSim and DndWorld::drop_at_global ------

struct RegistryWarnCounter {
    count: Arc<AtomicUsize>,
}

impl tracing::Subscriber for RegistryWarnCounter {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::WARN
    }

    fn max_level_hint(&self) -> Option<tracing::metadata::LevelFilter> {
        Some(tracing::metadata::LevelFilter::WARN)
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let meta = event.metadata();
        if *meta.level() == tracing::Level::WARN && meta.target() == "dioxus_dnd::registry" {
            self.count.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

#[test]
fn warn_if_unmounted_fires_in_drag_sim_and_world_drop_at_global() {
    let sim_warns = Arc::new(AtomicUsize::new(0));
    let subscriber_a = RegistryWarnCounter {
        count: sim_warns.clone(),
    };
    tracing::subscriber::with_default(subscriber_a, || {
        fn unplaced_app() -> Element {
            rsx! {
                DndProvider::<u32> {
                    DragSimProbe::<u32> {}
                    DropZone::<u32> {
                        id: ZoneId::new(1),
                        on_drop: move |_| {},
                        "unplaced"
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(unplaced_app);
        dom.rebuild_in_place();
        let mut sim = drag_sim::<u32>();

        sim.pick_up(&dom, 1u32);
        assert_eq!(sim.release(&dom), None);
        assert_eq!(
            sim_warns.load(Ordering::Relaxed),
            1,
            "DragSim release against unmounted/unplaced DropZone must warn once"
        );

        sim.pick_up(&dom, 2u32);
        assert_eq!(sim.release(&dom), None);
        assert_eq!(
            sim_warns.load(Ordering::Relaxed),
            1,
            "warn_if_unmounted must stay one-shot across subsequent releases"
        );
    });

    let world_warns = Arc::new(AtomicUsize::new(0));
    let subscriber_b = RegistryWarnCounter {
        count: world_warns.clone(),
    };
    tracing::subscriber::with_default(subscriber_b, || {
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
                        id: ZoneId::new(2),
                        on_drop: move |_| {},
                        "unplaced-foreign"
                    }
                }
            }
        }

        let world_slot = Rc::new(Cell::new(None));
        let mut dom_a = VirtualDom::new_with_props(
            window_a,
            WindowAProps {
                world_slot: world_slot.clone(),
            },
        );
        dom_a.rebuild_in_place();
        let world = world_slot.get().expect("world created");

        let mut dom_b = world.vdom(window_b);
        dom_b.rebuild_in_place();

        dom_a.in_runtime(|| {
            let windows = world.windows();
            let (rec_a, rec_b) = (windows[0], windows[1]);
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

            let mut ctx = world.context();
            ctx.start(
                1u32,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            world.begin_from(rec_a.key);
            assert_eq!(world.drop_at_global(GlobalPoint::new(550.0, 50.0)), None);
        });
        assert_eq!(
            world_warns.load(Ordering::Relaxed),
            1,
            "DndWorld::drop_at_global over unmounted/unplaced foreign DropZone must warn once"
        );
    });
}

// --- Docs, styling, testing, pages.yml, and llms.txt parity ---------------

fn strip_rust_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    let mut block_depth = 0usize;
    while i < bytes.len() {
        if block_depth > 0 {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth += 1;
                i += 2;
            } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_depth -= 1;
                i += 2;
            } else {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_depth = 1;
            i += 2;
        } else {
            let ch = source[i..].chars().next().expect("valid utf-8 boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn slice_before_cfg_test_mod(source: &str) -> &str {
    let mut offset = 0usize;
    while let Some(pos) = source[offset..].find("#[cfg(test)]") {
        let abs = offset + pos;
        let after = source[abs + "#[cfg(test)]".len()..].trim_start();
        if after.starts_with("mod ") {
            return &source[..abs];
        }
        offset = abs + "#[cfg(test)]".len();
    }
    source
}

fn collect_src_data_attributes(dir: &Path, out: &mut BTreeSet<String>) {
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("failed to read `{}`: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_src_data_attributes(&path, out);
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        if path.file_name().and_then(|name| name.to_str()) == Some("debug.rs") {
            continue;
        }
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read `{}`: {e}", path.display()));
        let stripped = strip_rust_comments(&raw);
        let non_test = slice_before_cfg_test_mod(&stripped);
        let bytes = non_test.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'"' {
                let start = i + 1;
                i = start;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        let lit = &non_test[start..i];
                        if let Some(rest) = lit.strip_prefix("data-") {
                            if !rest.is_empty()
                                && rest.bytes().all(|b| {
                                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
                                })
                            {
                                out.insert(lit.to_string());
                            }
                        }
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            } else {
                i += 1;
            }
        }
    }
}

fn extract_prelude_block(source: &str) -> &str {
    let marker = "pub mod prelude";
    let start = source
        .find(marker)
        .expect("src/lib.rs must define `pub mod prelude`");
    let open = source[start..]
        .find('{')
        .map(|offset| start + offset)
        .expect("`pub mod prelude` must have an opening brace");
    let mut depth = 0usize;
    for (offset, ch) in source[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[open + 1..open + offset];
                }
            }
            _ => {}
        }
    }
    panic!("unclosed `pub mod prelude` block in src/lib.rs");
}

fn split_top_level_commas(input: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in input.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let slice = input[start..idx].trim();
                if !slice.is_empty() {
                    items.push(slice);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = input[start..].trim();
    if !tail.is_empty() {
        items.push(tail);
    }
    items
}

fn collect_use_tree_exports(tree: &str, parent_segment: Option<&str>, out: &mut BTreeSet<String>) {
    for item in split_top_level_commas(tree) {
        if let Some(open) = item.find('{') {
            let close = item
                .rfind('}')
                .expect("brace group in `pub use` must be closed");
            let prefix = item[..open].trim().trim_end_matches("::").trim();
            let next_parent = prefix
                .rsplit("::")
                .next()
                .map(str::trim)
                .filter(|seg| !seg.is_empty())
                .or(parent_segment);
            collect_use_tree_exports(&item[open + 1..close], next_parent, out);
            continue;
        }
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let path = parts.next().expect("non-empty use item");
        if parts.next() == Some("as") {
            let alias = parts.next().expect("`as` must be followed by an alias");
            if alias != "_" {
                out.insert(alias.to_string());
            }
            continue;
        }
        let last = path.rsplit("::").next().unwrap_or(path).trim();
        if last == "self" {
            if let Some(parent) = parent_segment {
                out.insert(parent.to_string());
            }
        } else if !last.is_empty() && last != "*" {
            out.insert(last.to_string());
        }
    }
}

fn parse_prelude_exports(lib_rs: &str) -> BTreeSet<String> {
    let stripped = strip_rust_comments(lib_rs);
    let prelude_body = extract_prelude_block(&stripped);
    let mut exports = BTreeSet::new();
    let mut rest = prelude_body;
    while let Some(pos) = rest.find("pub use") {
        let after_kw = &rest[pos + "pub use".len()..];
        let is_word_boundary = after_kw.chars().next().is_some_and(char::is_whitespace);
        if !is_word_boundary {
            rest = after_kw;
            continue;
        }
        let end = after_kw
            .find(';')
            .expect("every `pub use` inside `prelude` must end with `;`");
        collect_use_tree_exports(after_kw[..end].trim(), None, &mut exports);
        rest = &after_kw[end + 1..];
    }
    exports
}

fn identifier_tokens(doc: &str) -> HashSet<&str> {
    let mut tokens = HashSet::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in doc.char_indices() {
        let is_ident = ch.is_ascii_alphanumeric() || ch == '_';
        match (start, is_ident) {
            (None, true) => start = Some(idx),
            (Some(s), false) => {
                tokens.insert(&doc[s..idx]);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        tokens.insert(&doc[s..]);
    }
    tokens
}

#[test]
fn docs_styling_testing_pages_and_llms_strict_audit() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut emitted_attrs = BTreeSet::new();
    collect_src_data_attributes(&src_dir, &mut emitted_attrs);
    assert!(
        emitted_attrs.len() >= 15,
        "expected >= 15 emitted data-* attributes in src/, got {:?}",
        emitted_attrs
    );
    assert!(emitted_attrs.contains("data-sort-content"));
    assert!(emitted_attrs.contains("data-sort-overlay"));

    let styling_md = include_str!("../docs/concepts/styling.md");
    let undocumented_attrs: Vec<&str> = emitted_attrs
        .iter()
        .map(String::as_str)
        .filter(|attr| !styling_md.contains(attr))
        .collect();
    assert!(
        undocumented_attrs.is_empty(),
        "docs/concepts/styling.md is missing emitted data-* attribute(s): {undocumented_attrs:?}"
    );

    let concepts_testing = include_str!("../docs/concepts/testing.md");
    for helper in ["place_by_label", "pick_up_keyboard", "simulate_sort"] {
        assert!(
            concepts_testing.contains(helper),
            "docs/concepts/testing.md must document `{helper}`"
        );
    }

    let api_testing = include_str!("../docs/api/testing.md");
    assert!(
        !api_testing.contains("else snaps to the nearest within 48px")
            && !api_testing.contains("else snaps to closest acceptable zone within 48px")
            && (api_testing.contains("ReleasePolicy") || api_testing.contains("recovery_radius")),
        "docs/api/testing.md must document ReleasePolicy / recovery_radius rather than stale hardcoded 48px prose"
    );

    let api_multiselect = include_str!("../docs/api/multiselect.md");
    assert!(
        api_multiselect.contains("apply_multi_group_reorder_by"),
        "docs/api/multiselect.md must mention `apply_multi_group_reorder_by`"
    );

    let concepts_boards = include_str!("../docs/concepts/boards.md");
    assert!(
        !concepts_boards.contains('—'),
        "docs/concepts/boards.md must not contain an em dash (`—`)"
    );

    let pages_yml = include_str!("../.github/workflows/pages.yml");
    assert!(
        pages_yml.contains("[ -d") || pages_yml.contains("[[ -d") || pages_yml.contains("test -d"),
        ".github/workflows/pages.yml must guard missing directories before running `find`"
    );

    let lib_rs = include_str!("../src/lib.rs");
    let llms_txt = include_str!("../llms.txt");
    let ref_start = llms_txt
        .find("## Module & Type Reference")
        .expect("llms.txt must have `## Module & Type Reference`");
    let ref_end = llms_txt[ref_start..]
        .find("## Canonical RSX Recipes")
        .map(|offset| ref_start + offset)
        .expect("llms.txt must have `## Canonical RSX Recipes`");
    let reference_section = &llms_txt[ref_start..ref_end];

    let exports = parse_prelude_exports(lib_rs);
    assert!(
        exports.len() >= 200,
        "expected >= 200 prelude exports in src/lib.rs, found {}",
        exports.len()
    );
    let ref_tokens = identifier_tokens(reference_section);
    let missing_ref: Vec<&str> = exports
        .iter()
        .map(String::as_str)
        .filter(|ident| !ref_tokens.contains(ident))
        .collect();
    assert!(
        missing_ref.is_empty(),
        "llms.txt `## Module & Type Reference` is missing {} prelude export(s): {missing_ref:?}",
        missing_ref.len()
    );
}
