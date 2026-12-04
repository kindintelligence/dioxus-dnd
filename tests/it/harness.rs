//! The headless harness every integration test renders through.
//!
//! [`TestDom`] is the one way a test holds a `VirtualDom`. Dioxus catches a
//! panic inside a component's render and parks it in the root error boundary,
//! so an `assert!` in a component body cannot fail a test on its own. Every
//! `TestDom` method that renders asserts afterwards that nothing reached that
//! boundary, and dropping it checks once more, so a test cannot pass while a
//! render it caused failed. The raw dom is reachable only as `&VirtualDom`
//! ([`TestDom::vdom`], which cannot render) and through
//! [`TestDom::with_vdom_mut`], which checks after the closure.
//!
//! Events: [`ElementIdTracker`] records element ids as the dom renders, and
//! the `dispatch_*` functions deliver synthetic events (the `Test*` payloads)
//! through the one process-wide `HarnessEvents` converter.
//!
//! A test that wants a panic catches it with [`expect_panic`], which keeps it
//! out of the output: a `panicked at` line then comes from a failure or a
//! `#[should_panic]` test, never from a panic a test caught on purpose.

use std::any::Any;
use std::cell::Cell;
use std::collections::HashMap;
use std::future::Future;
use std::panic::{catch_unwind, set_hook, take_hook, AssertUnwindSafe};
use std::pin::{pin, Pin};
use std::rc::Rc;
use std::sync::Once;
use std::task::{Context, Waker};

use dioxus::core::{AttributeValue, ComponentFunction, ElementId, Template, WriteMutations};
use dioxus::html::geometry::{
    euclid::Point2D, ClientPoint, ElementPoint, PagePoint, PixelsRect, PixelsSize, PixelsVector2D,
    ScreenPoint,
};
use dioxus::html::input_data::{MouseButton, MouseButtonSet};
use dioxus::html::{MountedError, MountedResult, PlatformEventData, ScrollBehavior};
use dioxus::prelude::*;
use dioxus_dnd::prelude::{Point, Rect};
use dioxus_dnd::test::{assert_rendered_cleanly, rerender};

/// Passes of queued work `flush` runs before it gives up waiting.
const FLUSH_PASSES: usize = 8;

// --- TestDom ------------------------------------------------------------------

/// A `VirtualDom` that fails the test when any render it ran failed.
pub struct TestDom {
    dom: VirtualDom,
}

impl From<VirtualDom> for TestDom {
    /// Take over a dom built elsewhere (`DndWorld::vdom`), not yet rendered.
    fn from(dom: VirtualDom) -> Self {
        dioxus_dnd::test::capture_render_panics();
        Self { dom }
    }
}

impl TestDom {
    pub fn new(app: fn() -> Element) -> Self {
        VirtualDom::new(app).into()
    }

    pub fn new_with_props<P: Clone + 'static, M: 'static>(
        root: impl ComponentFunction<P, M>,
        props: P,
    ) -> Self {
        VirtualDom::new_with_props(root, props).into()
    }

    /// Provide `context` at the root, like `VirtualDom::with_root_context`.
    pub fn with_root_context<C: Clone + 'static>(self, context: C) -> Self {
        self.dom.provide_root_context(context);
        self
    }

    #[track_caller]
    pub fn rebuild_in_place(&mut self) {
        self.dom.rebuild_in_place();
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub fn rebuild(&mut self, to: &mut impl WriteMutations) {
        self.dom.rebuild(to);
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub fn render_immediate(&mut self, to: &mut impl WriteMutations) {
        self.dom.render_immediate(to);
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub fn process_events(&mut self) {
        self.dom.process_events();
        assert_rendered_cleanly(&self.dom);
    }

    /// Run queued work, then render it: `dioxus_dnd::test::rerender`.
    #[track_caller]
    pub fn rerender(&mut self) {
        rerender(&mut self.dom);
    }

    /// Poll the scheduler once, running any task that is ready, and report
    /// whether a scope is now waiting to re-render.
    #[track_caller]
    pub fn has_pending_work(&mut self) -> bool {
        let mut cx = Context::from_waker(Waker::noop());
        let ready = {
            let mut work = pin!(self.dom.wait_for_work());
            Pin::as_mut(&mut work).poll(&mut cx).is_ready()
        };
        assert_rendered_cleanly(&self.dom);
        ready
    }

    pub fn mark_dirty(&mut self, scope: ScopeId) {
        self.dom.mark_dirty(scope);
    }

    /// Dispatch `event` to `target`; an `Err` its handler returns fails here.
    #[track_caller]
    pub fn handle_event(&self, name: &str, event: Event<dyn Any>, target: ElementId) {
        self.dom.runtime().handle_event(name, event, target);
        assert_rendered_cleanly(&self.dom);
    }

    pub async fn wait_for_work(&mut self) {
        self.dom.wait_for_work().await;
    }

    pub fn in_runtime<O>(&self, f: impl FnOnce() -> O) -> O {
        self.dom.in_runtime(f)
    }

    pub fn in_scope<O>(&self, scope: ScopeId, f: impl FnOnce() -> O) -> O {
        self.dom.in_scope(scope, f)
    }

    /// The dom for APIs that read it (`DragSim`, `dioxus_ssr::render`);
    /// a shared borrow cannot render.
    pub fn vdom(&self) -> &VirtualDom {
        &self.dom
    }

    /// Hand the dom to an API that renders it (`simulate_sort`), then check.
    #[track_caller]
    pub fn with_vdom_mut<O>(&mut self, f: impl FnOnce(&mut VirtualDom) -> O) -> O {
        let out = f(&mut self.dom);
        assert_rendered_cleanly(&self.dom);
        out
    }
}

impl Drop for TestDom {
    /// The backstop: a failed render no method caught still fails the test.
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_rendered_cleanly(&self.dom);
        }
    }
}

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

// --- Expected panics ----------------------------------------------------------

/// Whether this thread's panics reach the panic hook's report.
#[derive(Clone, Copy)]
enum PanicReport {
    Print,
    Silence,
}

thread_local! {
    static PANIC_REPORT: Cell<PanicReport> = const { Cell::new(PanicReport::Print) };
}

/// Run `f`, which must panic, and return its message without printing it.
///
/// # Panics
/// Panics when `f` returns, or panics with a payload that is not a string.
#[track_caller]
pub fn expect_panic<R>(f: impl FnOnce() -> R) -> String {
    static QUIET_HOOK: Once = Once::new();
    QUIET_HOOK.call_once(|| {
        let report = take_hook();
        set_hook(Box::new(move |info| match PANIC_REPORT.get() {
            PanicReport::Print => report(info),
            PanicReport::Silence => {}
        }));
    });
    let outer = PANIC_REPORT.replace(PanicReport::Silence);
    let caught = catch_unwind(AssertUnwindSafe(f));
    PANIC_REPORT.set(outer);
    let Err(payload) = caught else {
        panic!("expected a panic, but the call returned");
    };
    match payload.downcast::<String>() {
        Ok(message) => *message,
        Err(payload) => match payload.downcast::<&'static str>() {
            Ok(message) => (*message).to_owned(),
            Err(_) => panic!("expected a panic with a string message"),
        },
    }
}

// --- Element ids --------------------------------------------------------------

/// Records what a render wrote: element ids by `id` / `data-test-id`, event
/// listeners, and every text attribute.
#[derive(Default)]
pub struct ElementIdTracker {
    pub by_id: HashMap<String, ElementId>,
    pub by_test_id: HashMap<String, ElementId>,
    pub listeners: Vec<(&'static str, ElementId)>,
    /// Every text attribute written, in order: `(name, value, element)`.
    pub text_attributes: Vec<(&'static str, String, ElementId)>,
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
}

impl WriteMutations for ElementIdTracker {
    fn append_children(&mut self, _id: ElementId, _m: usize) {}
    fn assign_node_id(&mut self, _path: &'static [u8], _id: ElementId) {}
    fn create_placeholder(&mut self, _id: ElementId) {}
    fn create_text_node(&mut self, _value: &str, _id: ElementId) {}
    fn load_template(&mut self, _template: Template, _index: usize, _id: ElementId) {}
    fn replace_node_with(&mut self, _id: ElementId, _m: usize) {}
    fn replace_placeholder_with_nodes(&mut self, _path: &'static [u8], _m: usize) {}
    fn insert_nodes_after(&mut self, _id: ElementId, _m: usize) {}
    fn insert_nodes_before(&mut self, _id: ElementId, _m: usize) {}
    fn set_attribute(
        &mut self,
        name: &'static str,
        _ns: Option<&'static str>,
        value: &AttributeValue,
        id: ElementId,
    ) {
        if let AttributeValue::Text(text) = value {
            match name {
                "id" => {
                    self.by_id.insert(text.clone(), id);
                }
                "data-test-id" => {
                    self.by_test_id.insert(text.clone(), id);
                }
                _ => {}
            }
            self.text_attributes.push((name, text.clone(), id));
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

// --- Event payloads -----------------------------------------------------------

/// A mounted element whose client rect the test controls.
#[derive(Clone)]
pub struct TestMounted {
    pub rect: Rc<Cell<Rect>>,
    /// Bumped on every `get_client_rect`.
    pub reads: Rc<Cell<usize>>,
    /// Scroll offset; `None` reports scrolling as unsupported.
    pub scroll: Option<Rc<Cell<Point>>>,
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
            on_read: None,
            focused: Rc::default(),
        }
    }

    /// Scrollable, at the offset `scroll` holds.
    pub fn with_scroll(mut self, scroll: Rc<Cell<Point>>) -> Self {
        self.scroll = Some(scroll);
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

    /// The primary mouse button pressing.
    pub fn primary_down(pointer_id: i32, client: Point) -> Self {
        Self::primary(pointer_id, client, "mouse")
    }

    /// A mouse moving with the primary button held (no button changed).
    pub fn primary_move(pointer_id: i32, client: Point) -> Self {
        Self {
            trigger: None,
            ..Self::primary(pointer_id, client, "mouse")
        }
    }

    /// A mouse press; [`Self::moved`] and [`Self::up`] continue it.
    pub fn down(client: Point, pointer_id: i32) -> Self {
        Self::primary(pointer_id, client, "mouse")
    }

    pub fn moved(client: Point, pointer_id: i32) -> Self {
        Self::primary(pointer_id, client, "mouse")
    }

    pub fn up(client: Point, pointer_id: i32) -> Self {
        Self {
            held: MouseButtonSet::empty(),
            ..Self::primary(pointer_id, client, "mouse")
        }
    }

    /// A finger touching down; [`Self::touch_moved`] and
    /// [`Self::touch_up`] continue it.
    pub fn touch_down(client: Point, pointer_id: i32) -> Self {
        Self::primary(pointer_id, client, "touch")
    }

    pub fn touch_moved(client: Point, pointer_id: i32) -> Self {
        Self::primary(pointer_id, client, "touch")
    }

    pub fn touch_up(client: Point, pointer_id: i32) -> Self {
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

#[derive(Clone)]
pub struct TestAnimation {
    pub name: &'static str,
    pub elapsed_time: f32,
}

impl dioxus::html::HasAnimationData for TestAnimation {
    fn animation_name(&self) -> String {
        self.name.to_string()
    }
    fn pseudo_element(&self) -> String {
        String::new()
    }
    fn elapsed_time(&self) -> f32 {
        self.elapsed_time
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
    fn convert_animation_data(&self, event: &PlatformEventData) -> dioxus::html::AnimationData {
        dioxus::html::AnimationData::new(payload::<TestAnimation>(event, "animation"))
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
    fn convert_scroll_data(&self, _: &PlatformEventData) -> dioxus::html::ScrollData {
        unimplemented!("no harness payload for scroll")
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
pub fn dispatch_animationend(dom: &mut TestDom, target: ElementId, elapsed_time: f32) {
    let data = TestAnimation {
        name: "dnd-scroll-clock",
        elapsed_time,
    };
    dispatch(dom, target, "animationend", data, Bubbles::Yes);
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
#[track_caller]
pub fn css_translate3d_y(tag: &str) -> Option<f64> {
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
