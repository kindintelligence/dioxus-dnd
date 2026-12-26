//! The headless harness: [`TestDom`] fails the test when a render panics
//! (catch an expected one with [`expect_panic`]); `dispatch_*` delivers events.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Once;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use dioxus::core::{BorrowedAttributeValue, ElementId, WriteMutations};
use dioxus::html::geometry::{
    euclid::Point2D, ClientPoint, ElementPoint, PagePoint, PixelsRect, PixelsSize, PixelsVector2D,
    ScreenPoint,
};
use dioxus::html::input_data::{MouseButton, MouseButtonSet};
use dioxus::html::{MountedError, MountedResult, PlatformEventData, ScrollBehavior};
use dioxus::prelude::*;
use dioxus_dnd::prelude::{Point, Rect};

/// Passes of queued work `flush` runs before it gives up waiting.
const FLUSH_PASSES: usize = 8;

pub use dioxus_dnd::test::{expect_panic, TestDom};

/// Rerender `dom` until no work is pending, then once more.
#[track_caller]
pub fn flush(dom: &mut TestDom) {
    for _ in 0..FLUSH_PASSES {
        dom.rerender();
        if !dom.has_pending_work() {
            break;
        }
    }
    dom.rerender();
}

/// [`flush`], recording element ids and listeners into `ids`.
#[track_caller]
pub fn flush_dom(dom: &mut TestDom, ids: &mut ElementIdTracker) {
    for _ in 0..FLUSH_PASSES {
        dom.process_events();
        dom.render_immediate(ids);
        if !dom.has_pending_work() {
            break;
        }
    }
    dom.process_events();
    dom.render_immediate(ids);
}

/// Let `duration` pass on the paused test clock, then [`flush_dom`]. Needs
/// `#[tokio::test(start_paused = true)]`.
pub async fn advance(dom: &mut TestDom, ids: &mut ElementIdTracker, duration: Duration) {
    tokio::time::advance(duration).await;
    tokio::task::yield_now().await;
    flush_dom(dom, ids);
}

/// Let the wait for the next layout pass: test elements answer rect reads at
/// once, like dioxus-native, so dioxus-dnd polls them for a moved rect.
pub async fn next_layout(dom: &mut TestDom, ids: &mut ElementIdTracker) {
    for _ in 0..11 {
        advance(dom, ids, Duration::from_millis(4)).await;
    }
}

// --- Element ids --------------------------------------------------------------

/// Records what a render wrote: element ids by `id` / `data-test-id`, event
/// listeners, and every text attribute.
#[derive(Default)]
pub struct ElementIdTracker {
    pub by_id: HashMap<String, ElementId>,
    pub by_test_id: HashMap<String, ElementId>,
    pub listeners: Vec<(String, ElementId)>,
    /// Every text attribute written, in order: `(name, value, element)`.
    pub text_attributes: Vec<(String, String, ElementId)>,
    nodes: Vec<TrackedNode>,
    /// Indices into `nodes`, the renderer's cursor.
    stack: Vec<usize>,
    by_element_id: HashMap<ElementId, usize>,
}

/// A node the renderer built. Dioxus writes attributes and listeners before it
/// names the node (`set_id`), so they wait here until then.
#[derive(Default)]
struct TrackedNode {
    element: Option<ElementId>,
    attributes: Vec<(String, String)>,
    listeners: Vec<String>,
    children: Vec<usize>,
}

impl ElementIdTracker {
    /// The element rendered with `id` (or else `data-test-id`) `key`.
    ///
    /// # Panics
    /// Panics when no element carries `key`.
    #[track_caller]
    pub fn id(&self, key: &str) -> ElementId {
        *self
            .by_id
            .get(key)
            .or_else(|| self.by_test_id.get(key))
            .unwrap_or_else(|| panic!("element `{key}` not found in tracked mutations"))
    }

    fn push_new(&mut self, node: TrackedNode) {
        self.stack.push(self.nodes.len());
        self.nodes.push(node);
    }

    fn top(&self) -> usize {
        *self.stack.last().expect("a node on the mutation stack")
    }

    fn pop_many(&mut self, count: usize) -> Vec<usize> {
        self.stack.split_off(self.stack.len() - count)
    }

    fn record_attribute(&mut self, name: String, value: String, id: ElementId) {
        match name.as_str() {
            "id" => {
                self.by_id.insert(value.clone(), id);
            }
            "data-test-id" => {
                self.by_test_id.insert(value.clone(), id);
            }
            _ => {}
        }
        self.text_attributes.push((name, value, id));
    }
}

impl WriteMutations for ElementIdTracker {
    fn can_cache_template_roots(&mut self) -> bool {
        false
    }
    fn push_id(&mut self, id: ElementId) {
        if let Some(&node) = self.by_element_id.get(&id) {
            self.stack.push(node);
            return;
        }
        // The root, or an element an untracked render created.
        self.by_element_id.insert(id, self.nodes.len());
        self.push_new(TrackedNode {
            element: Some(id),
            ..TrackedNode::default()
        });
    }
    fn child(&mut self, index: usize) {
        let parent = self.stack.pop().expect("a node on the mutation stack");
        self.stack.push(self.nodes[parent].children[index]);
    }
    fn pop(&mut self) {
        self.stack.pop();
    }
    fn create_element(&mut self, _tag: &str, _ns: Option<&str>) {
        self.push_new(TrackedNode::default());
    }
    fn create_text(&mut self, _value: &str) {
        self.push_new(TrackedNode::default());
    }
    fn clone(&mut self) {
        unreachable!("the tracker caches no template roots");
    }
    fn append_children(&mut self, count: usize) {
        let children = self.pop_many(count);
        let parent = self.top();
        self.nodes[parent].children.extend(children);
    }
    fn replace_with(&mut self, count: usize) {
        self.pop_many(count);
        self.stack.pop();
    }
    fn insert_after(&mut self, count: usize) {
        self.pop_many(count);
    }
    fn insert_before(&mut self, count: usize) {
        self.pop_many(count);
    }
    fn set_attribute(&mut self, name: &str, _ns: Option<&str>, value: BorrowedAttributeValue<'_>) {
        if let BorrowedAttributeValue::Text(text) = value {
            let node = self.top();
            let (name, value) = (name.to_string(), text.to_string());
            match self.nodes[node].element {
                Some(id) => self.record_attribute(name, value, id),
                None => self.nodes[node].attributes.push((name, value)),
            }
        }
    }
    fn set_text(&mut self, _value: &str) {}
    fn add_event_listener(&mut self, name: &str) {
        let node = self.top();
        match self.nodes[node].element {
            Some(id) => self.listeners.push((name.to_string(), id)),
            None => self.nodes[node].listeners.push(name.to_string()),
        }
    }
    fn remove_event_listener(&mut self, _name: &str) {}
    fn remove(&mut self) {
        self.stack.pop();
    }
    fn set_id(&mut self, id: ElementId) {
        let node = self.top();
        self.by_element_id.insert(id, node);
        self.nodes[node].element = Some(id);
        for (name, value) in std::mem::take(&mut self.nodes[node].attributes) {
            self.record_attribute(name, value, id);
        }
        for name in std::mem::take(&mut self.nodes[node].listeners) {
            self.listeners.push((name, id));
        }
    }
}

// --- Event payloads -----------------------------------------------------------

/// A scroll-offset read that stays pending until the test resolves it.
#[derive(Clone, Default)]
pub struct DeferredScrollRead(Rc<RefCell<DeferredScroll>>);

#[derive(Default)]
struct DeferredScroll {
    offset: Option<Point>,
    waker: Option<Waker>,
}

impl DeferredScrollRead {
    pub fn resolve(&self, offset: Point) {
        let waker = {
            let mut read = self.0.borrow_mut();
            read.offset = Some(offset);
            read.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl Future for DeferredScrollRead {
    type Output = MountedResult<PixelsVector2D>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut read = self.0.borrow_mut();
        match read.offset.take() {
            Some(offset) => Poll::Ready(Ok(PixelsVector2D::new(offset.x, offset.y))),
            None => {
                read.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// A mounted element whose client rect the test controls.
#[derive(Clone)]
pub struct TestMounted {
    pub rect: Rc<Cell<Rect>>,
    /// Bumped on every `get_client_rect`.
    pub reads: Rc<Cell<usize>>,
    /// Scroll offset; `None` reports scrolling as unsupported.
    pub scroll: Option<Rc<Cell<Point>>>,
    /// Answers the first scroll-offset read instead of `scroll`.
    pub first_scroll_read: Rc<RefCell<Option<DeferredScrollRead>>>,
    /// Called with the read count on every `get_client_rect`.
    pub on_read: Option<Rc<dyn Fn(usize)>>,
    /// Set by `set_focus(true)`.
    pub focused: Rc<Cell<bool>>,
}

impl TestMounted {
    /// An element fixed at `rect`, counting reads into `reads`.
    pub fn new(rect: Rect, reads: Rc<Cell<usize>>) -> Self {
        Self::tracking(Rc::new(Cell::new(rect)), reads)
    }

    /// An element at whatever `rect` holds when measured.
    pub fn tracking(rect: Rc<Cell<Rect>>, reads: Rc<Cell<usize>>) -> Self {
        Self {
            rect,
            reads,
            scroll: None,
            first_scroll_read: Rc::default(),
            on_read: None,
            focused: Rc::default(),
        }
    }

    /// Scrollable, at the offset `scroll` holds.
    pub fn with_scroll(mut self, scroll: Rc<Cell<Point>>) -> Self {
        self.scroll = Some(scroll);
        self
    }

    /// Leave the first scroll-offset read pending until `read` is resolved.
    pub fn with_deferred_first_scroll_read(self, read: DeferredScrollRead) -> Self {
        *self.first_scroll_read.borrow_mut() = Some(read);
        self
    }

    pub fn with_on_read(mut self, on_read: impl Fn(usize) + 'static) -> Self {
        self.on_read = Some(Rc::new(on_read));
        self
    }
}

impl dioxus::html::RenderedElementBacking for TestMounted {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn get_client_rect(&self) -> Pin<Box<dyn Future<Output = MountedResult<PixelsRect>>>> {
        let rect = self.rect.get();
        let reads = self.reads.get() + 1;
        self.reads.set(reads);
        if let Some(on_read) = &self.on_read {
            on_read(reads);
        }
        Box::pin(async move {
            Ok(PixelsRect::new(
                Point2D::new(rect.x, rect.y),
                PixelsSize::new(rect.width, rect.height),
            ))
        })
    }

    fn set_focus(&self, focus: bool) -> Pin<Box<dyn Future<Output = MountedResult<()>>>> {
        self.focused.set(focus);
        Box::pin(async { Ok(()) })
    }

    fn get_scroll_offset(&self) -> Pin<Box<dyn Future<Output = MountedResult<PixelsVector2D>>>> {
        if let Some(read) = self.first_scroll_read.borrow_mut().take() {
            return Box::pin(read);
        }
        let scroll = self.scroll.clone();
        Box::pin(async move {
            let Some(scroll) = scroll else {
                return Err(MountedError::NotSupported);
            };
            let pos = scroll.get();
            Ok(PixelsVector2D::new(pos.x, pos.y))
        })
    }

    fn scroll(
        &self,
        coordinates: PixelsVector2D,
        _behavior: ScrollBehavior,
    ) -> Pin<Box<dyn Future<Output = MountedResult<()>>>> {
        let scroll = self.scroll.clone();
        Box::pin(async move {
            let Some(scroll) = scroll else {
                return Err(MountedError::NotSupported);
            };
            scroll.set(Point::new(coordinates.x.max(0.0), coordinates.y.max(0.0)));
            Ok(())
        })
    }
}

/// A pointer event: mouse, touch or pen, pressing, moving or releasing.
#[derive(Clone)]
pub struct TestPointer {
    pub pointer_id: i32,
    pub client: Point,
    pub pointer_type: &'static str,
    pub is_primary: bool,
    pub modifiers: Modifiers,
    pub held: MouseButtonSet,
    pub trigger: Option<MouseButton>,
}

impl TestPointer {
    fn primary(pointer_id: i32, client: Point, pointer_type: &'static str) -> Self {
        Self {
            pointer_id,
            client,
            pointer_type,
            is_primary: true,
            modifiers: Modifiers::empty(),
            held: MouseButtonSet::from(MouseButton::Primary),
            trigger: Some(MouseButton::Primary),
        }
    }

    /// A primary mouse press; [`Self::moved`] and [`Self::up`] continue it.
    pub fn down(pointer_id: i32, client: Point) -> Self {
        Self::primary(pointer_id, client, "mouse")
    }

    /// A mouse move with the primary button held (no button changed).
    pub fn moved(pointer_id: i32, client: Point) -> Self {
        Self {
            trigger: None,
            ..Self::primary(pointer_id, client, "mouse")
        }
    }

    /// A primary mouse release.
    pub fn up(pointer_id: i32, client: Point) -> Self {
        Self {
            held: MouseButtonSet::empty(),
            ..Self::primary(pointer_id, client, "mouse")
        }
    }

    /// A finger touching down; [`Self::touch_moved`] and
    /// [`Self::touch_up`] continue it.
    pub fn touch_down(pointer_id: i32, client: Point) -> Self {
        Self::primary(pointer_id, client, "touch")
    }

    /// A finger moving while touching (no button changed).
    pub fn touch_moved(pointer_id: i32, client: Point) -> Self {
        Self {
            trigger: None,
            ..Self::primary(pointer_id, client, "touch")
        }
    }

    /// A finger lifting.
    pub fn touch_up(pointer_id: i32, client: Point) -> Self {
        Self {
            held: MouseButtonSet::empty(),
            ..Self::primary(pointer_id, client, "touch")
        }
    }
}

impl dioxus::html::InteractionLocation for TestPointer {
    fn client_coordinates(&self) -> ClientPoint {
        ClientPoint::new(self.client.x, self.client.y)
    }
    fn screen_coordinates(&self) -> ScreenPoint {
        ScreenPoint::new(self.client.x, self.client.y)
    }
    fn page_coordinates(&self) -> PagePoint {
        PagePoint::new(self.client.x, self.client.y)
    }
}

impl dioxus::html::InteractionElementOffset for TestPointer {
    fn element_coordinates(&self) -> ElementPoint {
        ElementPoint::new(0.0, 0.0)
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

impl dioxus::html::HasMouseData for TestPointer {
    fn as_any(&self) -> &dyn Any {
        self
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
        self.pointer_type.to_string()
    }
    fn is_primary(&self) -> bool {
        self.is_primary
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A click at the origin with `modifiers` held.
#[derive(Clone, Default)]
pub struct TestMouse {
    pub modifiers: Modifiers,
}

impl dioxus::html::InteractionLocation for TestMouse {
    fn client_coordinates(&self) -> ClientPoint {
        ClientPoint::new(0.0, 0.0)
    }
    fn screen_coordinates(&self) -> ScreenPoint {
        ScreenPoint::new(0.0, 0.0)
    }
    fn page_coordinates(&self) -> PagePoint {
        PagePoint::new(0.0, 0.0)
    }
}

impl dioxus::html::InteractionElementOffset for TestMouse {
    fn element_coordinates(&self) -> ElementPoint {
        ElementPoint::new(0.0, 0.0)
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
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Clone)]
pub struct TestKeyboard(pub Key);

impl dioxus::html::ModifiersInteraction for TestKeyboard {
    fn modifiers(&self) -> Modifiers {
        Modifiers::empty()
    }
}

impl dioxus::html::HasKeyboardData for TestKeyboard {
    fn key(&self) -> Key {
        self.0.clone()
    }
    fn code(&self) -> Code {
        Code::Unidentified
    }
    fn location(&self) -> Location {
        Location::Standard
    }
    fn is_auto_repeating(&self) -> bool {
        false
    }
    fn is_composing(&self) -> bool {
        false
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Clone)]
pub struct TestFocus;

impl dioxus::html::HasFocusData for TestFocus {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A 500x1000 scroll container showing 200x200 of itself.
#[derive(Clone, Copy)]
pub struct TestScroll {
    pub offset: Point,
}

impl dioxus::html::HasScrollData for TestScroll {
    fn scroll_top(&self) -> f64 {
        self.offset.y
    }
    fn scroll_left(&self) -> f64 {
        self.offset.x
    }
    fn scroll_width(&self) -> i32 {
        500
    }
    fn scroll_height(&self) -> i32 {
        1000
    }
    fn client_width(&self) -> i32 {
        200
    }
    fn client_height(&self) -> i32 {
        200
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Clone)]
pub struct TestTransition {
    pub property_name: &'static str,
}

impl dioxus::html::HasTransitionData for TestTransition {
    fn property_name(&self) -> String {
        self.property_name.to_string()
    }
    fn pseudo_element(&self) -> String {
        String::new()
    }
    fn elapsed_time(&self) -> f32 {
        0.2
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

// --- Event converter and dispatch ---------------------------------------------

/// Turns the `Test*` payloads into Dioxus event data. Dioxus keeps one
/// converter per process, so every module of this binary shares this one.
struct HarnessEvents;

#[track_caller]
fn payload<T: Clone + 'static>(event: &PlatformEventData, kind: &str) -> T {
    event
        .downcast::<T>()
        .unwrap_or_else(|| panic!("no harness payload for a {kind} event"))
        .clone()
}

impl dioxus::html::HtmlEventConverter for HarnessEvents {
    fn convert_animation_data(&self, _: &PlatformEventData) -> dioxus::html::AnimationData {
        unimplemented!("no harness payload for animation")
    }
    fn convert_before_input_data(&self, _: &PlatformEventData) -> dioxus::html::BeforeInputData {
        unimplemented!("no harness payload for beforeinput")
    }
    fn convert_cancel_data(&self, _: &PlatformEventData) -> dioxus::html::CancelData {
        unimplemented!("no harness payload for cancel")
    }
    fn convert_clipboard_data(&self, _: &PlatformEventData) -> dioxus::html::ClipboardData {
        unimplemented!("no harness payload for clipboard")
    }
    fn convert_composition_data(&self, _: &PlatformEventData) -> dioxus::html::CompositionData {
        unimplemented!("no harness payload for composition")
    }
    fn convert_drag_data(&self, _: &PlatformEventData) -> dioxus::html::DragData {
        unimplemented!("no harness payload for drag")
    }
    fn convert_focus_data(&self, event: &PlatformEventData) -> dioxus::html::FocusData {
        dioxus::html::FocusData::new(payload::<TestFocus>(event, "focus"))
    }
    fn convert_form_data(&self, _: &PlatformEventData) -> dioxus::html::FormData {
        unimplemented!("no harness payload for form")
    }
    fn convert_image_data(&self, _: &PlatformEventData) -> dioxus::html::ImageData {
        unimplemented!("no harness payload for image")
    }
    fn convert_keyboard_data(&self, event: &PlatformEventData) -> dioxus::html::KeyboardData {
        dioxus::html::KeyboardData::new(payload::<TestKeyboard>(event, "keyboard"))
    }
    fn convert_media_data(&self, _: &PlatformEventData) -> dioxus::html::MediaData {
        unimplemented!("no harness payload for media")
    }
    fn convert_mounted_data(&self, event: &PlatformEventData) -> dioxus::html::MountedData {
        dioxus::html::MountedData::new(payload::<TestMounted>(event, "mounted"))
    }
    fn convert_mouse_data(&self, event: &PlatformEventData) -> dioxus::html::MouseData {
        match event.downcast::<TestMouse>() {
            Some(mouse) => dioxus::html::MouseData::new(mouse.clone()),
            None => dioxus::html::MouseData::new(payload::<TestPointer>(event, "mouse")),
        }
    }
    fn convert_pointer_data(&self, event: &PlatformEventData) -> dioxus::html::PointerData {
        dioxus::html::PointerData::new(payload::<TestPointer>(event, "pointer"))
    }
    fn convert_resize_data(&self, _: &PlatformEventData) -> dioxus::html::ResizeData {
        unimplemented!("no harness payload for resize")
    }
    fn convert_scroll_data(&self, event: &PlatformEventData) -> dioxus::html::ScrollData {
        dioxus::html::ScrollData::new(payload::<TestScroll>(event, "scroll"))
    }
    fn convert_selection_data(&self, _: &PlatformEventData) -> dioxus::html::SelectionData {
        unimplemented!("no harness payload for selection")
    }
    fn convert_toggle_data(&self, _: &PlatformEventData) -> dioxus::html::ToggleData {
        unimplemented!("no harness payload for toggle")
    }
    fn convert_touch_data(&self, _: &PlatformEventData) -> dioxus::html::TouchData {
        unimplemented!("no harness payload for touch")
    }
    fn convert_transition_data(&self, event: &PlatformEventData) -> dioxus::html::TransitionData {
        dioxus::html::TransitionData::new(payload::<TestTransition>(event, "transition"))
    }
    fn convert_visible_data(&self, _: &PlatformEventData) -> dioxus::html::VisibleData {
        unimplemented!("no harness payload for visible")
    }
    fn convert_wheel_data(&self, _: &PlatformEventData) -> dioxus::html::WheelData {
        unimplemented!("no harness payload for wheel")
    }
}

/// Install `HarnessEvents` (once per process).
pub fn init_test_event_converter() {
    static INIT: Once = Once::new();
    INIT.call_once(|| dioxus::html::set_event_converter(Box::new(HarnessEvents)));
}

/// Whether a dispatched event bubbles to its ancestors' listeners.
#[derive(Clone, Copy)]
pub enum Bubbles {
    Yes,
    No,
}

/// Deliver `data` as a `name` event to `target` without running queued work.
#[track_caller]
pub fn send_event(dom: &TestDom, target: ElementId, name: &str, data: impl Any, bubbles: Bubbles) {
    init_test_event_converter();
    let data: Rc<dyn Any> = Rc::new(PlatformEventData::new(Box::new(data)));
    let bubbles = match bubbles {
        Bubbles::Yes => true,
        Bubbles::No => false,
    };
    dom.handle_event(name, Event::new(data, bubbles), target);
}

/// Deliver `data` as a `name` event to `target`, then run queued work.
#[track_caller]
pub fn dispatch(
    dom: &mut TestDom,
    target: ElementId,
    name: &str,
    data: impl Any,
    bubbles: Bubbles,
) {
    send_event(dom, target, name, data, bubbles);
    dom.process_events();
}

#[track_caller]
pub fn dispatch_key(dom: &mut TestDom, target: ElementId, key: Key) {
    dispatch(dom, target, "keydown", TestKeyboard(key), Bubbles::Yes);
}

#[track_caller]
pub fn dispatch_pointer(dom: &mut TestDom, target: ElementId, name: &str, data: TestPointer) {
    dispatch(dom, target, name, data, Bubbles::Yes);
}

#[track_caller]
pub fn dispatch_focus(dom: &mut TestDom, target: ElementId) {
    dispatch(dom, target, "focus", TestFocus, Bubbles::No);
}

#[track_caller]
pub fn dispatch_focusout(dom: &mut TestDom, target: ElementId) {
    dispatch(dom, target, "focusout", TestFocus, Bubbles::Yes);
}

#[track_caller]
pub fn dispatch_mounted(dom: &mut TestDom, target: ElementId, data: TestMounted) {
    dispatch(dom, target, "mounted", data, Bubbles::No);
}

#[track_caller]
pub fn dispatch_click(dom: &mut TestDom, target: ElementId, modifiers: Modifiers) {
    dispatch(dom, target, "click", TestMouse { modifiers }, Bubbles::Yes);
}

#[track_caller]
pub fn dispatch_scroll(dom: &mut TestDom, target: ElementId, offset: Point) {
    dispatch(dom, target, "scroll", TestScroll { offset }, Bubbles::No);
}

// --- Markup -------------------------------------------------------------------

/// The attributes of the first `<tag ...>` whose attributes contain `marker`.
///
/// # Panics
/// Panics when no such tag is in `html`.
#[track_caller]
pub fn open_tag_with<'a>(html: &'a str, tag: &str, marker: &str) -> &'a str {
    let prefix = format!("<{tag}");
    html.split(&prefix)
        .skip(1)
        .filter(|segment| segment.starts_with(' ') || segment.starts_with('>'))
        .filter_map(|segment| segment.split('>').next())
        .find(|attrs| attrs.contains(marker))
        .unwrap_or_else(|| panic!("missing <{tag} ...> containing {marker:?} in:\n{html}"))
}

/// Return the opening HTML tag `<...>` containing `marker`.
#[track_caller]
pub fn opening_tag_for<'a>(html: &'a str, marker: &str) -> &'a str {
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
#[track_caller]
pub fn css_px(tag: &str, prop: &str) -> f64 {
    let raw = style_value(tag, prop)
        .unwrap_or_else(|| panic!("CSS property `{prop}` not found on tag: {tag}"));
    let num = raw
        .strip_suffix("px")
        .unwrap_or_else(|| panic!("expected px value for `{prop}`, got `{raw}` in {tag}"));
    num.trim()
        .parse::<f64>()
        .unwrap_or_else(|e| panic!("invalid number `{num}` for `{prop}`: {e}"))
}

/// The vertical part of [`inline_translation`].
#[track_caller]
pub fn translate_y(tag: &str) -> Option<f64> {
    inline_translation(tag).map(|at| at.y)
}

/// An inline style property's value in an opening tag.
pub fn style_value<'a>(tag: &'a str, property: &str) -> Option<&'a str> {
    let style_start = tag.find(r#"style=""#)? + r#"style=""#.len();
    let style = &tag[style_start..style_start + tag[style_start..].find('"')?];
    style.split(';').find_map(|declaration| {
        let (name, value) = declaration.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case(property)
            .then(|| value.trim())
    })
}

/// The translation an inline `transform` applies; `None` with no transform,
/// `none`, or a zero translation.
///
/// # Panics
/// On a transform it cannot read, so a changed style format fails the test.
#[track_caller]
pub fn inline_translation(tag: &str) -> Option<Point> {
    let transform = style_value(tag, "transform")?;
    if transform == "none" {
        return None;
    }
    let inner = transform
        .strip_prefix("translate3d(")
        .or_else(|| transform.strip_prefix("translate("))
        .unwrap_or_else(|| panic!("unreadable transform `{transform}` in {tag}"));
    let mut parts = inner.split(',').map(|part| {
        let number = part.trim().trim_end_matches(')').trim_end_matches("px");
        number
            .parse::<f64>()
            .unwrap_or_else(|_| panic!("unreadable transform `{transform}` in {tag}"))
    });
    let (Some(x), Some(y)) = (parts.next(), parts.next()) else {
        panic!("unreadable transform `{transform}` in {tag}");
    };
    (x != 0.0 || y != 0.0).then(|| Point::new(x, y))
}

/// Extract the full `<tag ...>...</tag>` element containing `marker`.
#[track_caller]
pub fn element_slice_for<'a>(html: &'a str, tag_name: &str, marker: &str) -> &'a str {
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
#[track_caller]
pub fn assert_no_direct_div_or_style_outside_cells(fragment: &str, label: &str) {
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
