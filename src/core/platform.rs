//! Renderer shims for `web` and `desktop`: rect reads, pointer capture, viewport size,
//! window listeners and window identity. Without its feature or a live window, a gated
//! shim is a no-op or `None`.

use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use dioxus::core::Task;
use dioxus::html::MountedResult;
use dioxus::prelude::*;
use futures_util::FutureExt;

use super::access::TryAccess;
use super::components::{sleep_or_pending, timers_run};
use super::monitor::CancelReason;
use super::types::{PointerId, Rect, Size};

#[cfg(feature = "web")]
fn element_client_rect(el: &web_sys::Element) -> Rect {
    let r = el.get_bounding_client_rect();
    Rect::new(r.x(), r.y(), r.width(), r.height())
}

#[cfg(feature = "web")]
fn element_flip_rect(el: &web_sys::Element) -> Rect {
    let r = el.get_bounding_client_rect();
    let (x, y) = match el.parent_element() {
        Some(parent) => {
            let p = parent.get_bounding_client_rect();
            (
                r.x() - p.x() + f64::from(parent.scroll_left()),
                r.y() - p.y() + f64::from(parent.scroll_top()),
            )
        }
        None => (r.x(), r.y()),
    };
    Rect::new(x, y, r.width(), r.height())
}

/// Synchronously read `node`'s viewport client rect on web; `None` triggers
/// the async fallback.
pub(crate) fn client_rect(node: &MountedData) -> Option<Rect> {
    #[cfg(feature = "web")]
    if let Some(el) = node.downcast::<web_sys::Element>() {
        return Some(element_client_rect(el));
    }
    #[cfg(not(feature = "web"))]
    let _ = node;
    None
}

/// Synchronously read `node`'s parent-relative, scroll-compensated rect on web
/// so FLIP animations stay invariant to page and container scroll.
pub(crate) fn flip_rect(node: &MountedData) -> Option<Rect> {
    #[cfg(feature = "web")]
    if let Some(el) = node.downcast::<web_sys::Element>() {
        return Some(element_flip_rect(el));
    }
    #[cfg(not(feature = "web"))]
    let _ = node;
    None
}

const LAYOUT_POLL: Duration = Duration::from_millis(4);
/// Two 60Hz frames and a margin: long enough for a requested redraw to lay out.
const NEXT_LAYOUT_POLLS: u32 = 10;
const FIRST_LAYOUT_POLLS: u32 = 40;

/// Measure a node that has just mounted or may have just moved.
///
/// Browsers lay out before answering. dioxus-native answers at once from its
/// last layout (all zeros before the first), so there, poll until the rect
/// changes or the next layout must have run.
pub(crate) async fn laid_out_rect(node: &MountedData) -> MountedResult<Rect> {
    let mut read = pin!(node.get_client_rect());
    let Some(first) = read.as_mut().now_or_never() else {
        return read.await.map(Rect::from);
    };
    let first = Rect::from(first?);
    if cfg!(target_family = "wasm") || !timers_run() {
        return Ok(first);
    }
    let mut rect = first;
    for poll in 0..FIRST_LAYOUT_POLLS {
        let laid_out = rect != Rect::default();
        if laid_out && (rect != first || poll >= NEXT_LAYOUT_POLLS) {
            break;
        }
        sleep_or_pending(LAYOUT_POLL).await;
        rect = Rect::from(node.get_client_rect().await?);
    }
    Ok(rect)
}

/// After a render moved elements: on a renderer that answers rect reads from its
/// last layout (dioxus-native), wait for the next one and return `true`.
pub(crate) async fn next_layout(node: &MountedData) -> bool {
    let answers_at_once = pin!(node.get_client_rect()).now_or_never().is_some();
    if cfg!(target_family = "wasm") || !answers_at_once || !timers_run() {
        return false;
    }
    sleep_or_pending(LAYOUT_POLL * NEXT_LAYOUT_POLLS).await;
    true
}

/// Generation-fenced pointer capture owner shared across a component's gesture
/// handlers. Cancels superseded async capture tasks and rejects stale
/// completions even when browsers reuse `PointerId(1)` across consecutive drags.
#[derive(Clone, Copy)]
pub(crate) struct PointerCapture {
    captured: Signal<bool>,
    in_flight: CopyValue<(u64, Option<Task>)>,
}

/// Allocate a [`PointerCapture`] tied to the current component lifecycle;
/// unmounting automatically cancels any pending async capture task.
pub(crate) fn use_pointer_capture() -> PointerCapture {
    let captured = use_signal(|| false);
    let in_flight = use_hook(|| CopyValue::new((0u64, None::<Task>)));
    let capture = PointerCapture {
        captured,
        in_flight,
    };
    use_drop(move || {
        capture.cancel_pending();
    });
    capture
}

impl PointerCapture {
    /// Reactive read of whether native pointer capture is currently held.
    pub(crate) fn is_captured(&self) -> bool {
        (self.captured)()
    }

    /// Non-reactive peek of whether native pointer capture is currently held.
    pub(crate) fn is_captured_peek(&self) -> bool {
        *self.captured.peek()
    }

    /// Cancel any in-flight async capture task and advance the generation.
    pub(crate) fn cancel_pending(&self) {
        let mut in_flight = self.in_flight;
        let prev = in_flight.try_write().while_alive().and_then(|mut slot| {
            slot.0 = slot.0.wrapping_add(1);
            slot.1.take()
        });
        if let Some(task) = prev {
            task.cancel();
        }
    }

    /// Clear captured state and cancel any in-flight async capture task.
    pub(crate) fn clear(&self) {
        self.cancel_pending();
        let mut captured = self.captured;
        if captured.try_peek().while_alive().is_some_and(|c| *c) {
            if let Some(mut c) = captured.try_write().while_alive() {
                *c = false;
            }
        }
    }

    /// Clear captured state, cancel any pending capture, and release capture on `node`.
    pub(crate) fn release(&self, node: Option<&MountedData>, pointer_id: PointerId) {
        self.clear();
        if let Some(node) = node {
            release_pointer(node, pointer_id);
        }
    }

    /// Capture `pointer_id` on `node` using Dioxus's native
    /// `MountedData::set_pointer_capture`. Pass a stable wrapper element (not a
    /// child that may re-render mid-drag).
    ///
    /// Synchronous renderers (`dioxus-web`) update `captured` immediately on the
    /// first poll. Async renderers (`dioxus-desktop`) keep `captured` false (so
    /// the fallback capture shield stays active) until the IPC call resolves;
    /// stale or superseded completions release immediately without touching state.
    pub(crate) fn acquire(
        &self,
        node: &Rc<MountedData>,
        pointer_id: PointerId,
        is_still_active: impl Fn() -> bool + 'static,
        on_failed: impl FnOnce() + 'static,
    ) {
        let mut in_flight = self.in_flight;
        let (generation, prev) = {
            let mut slot = in_flight.write();
            slot.0 = slot.0.wrapping_add(1);
            (slot.0, slot.1.take())
        };
        if let Some(task) = prev {
            task.cancel();
        }

        let mut captured = self.captured;
        let mut fut = node.set_pointer_capture(pointer_id.as_i32());
        if let Some(res) = (&mut fut).now_or_never() {
            if res.is_ok() {
                captured.set(true);
            } else {
                captured.set(false);
                on_failed();
            }
            return;
        }
        captured.set(false);
        let node = Rc::clone(node);
        let handle = spawn(async move {
            let res = fut.await;
            let still_current = in_flight
                .try_read()
                .while_alive()
                .is_some_and(|slot| slot.0 == generation);
            if still_current {
                if let Some(mut slot) = in_flight.try_write().while_alive() {
                    if slot.0 == generation {
                        slot.1 = None;
                    }
                }
            }
            if res.is_ok() {
                if still_current && is_still_active() {
                    if let Some(mut c) = captured.try_write().while_alive() {
                        *c = true;
                    }
                } else {
                    release_pointer(&node, pointer_id);
                }
            } else if still_current && is_still_active() {
                on_failed();
            }
        });
        in_flight.write().1 = Some(handle);
    }
}

/// Synchronous web FLIP handoff; returns `Some(layout_rect)` on web or `None`
/// to trigger the async fallback. `rest_style` must match the caller's rendered
/// at-rest style so the virtual DOM attribute stays in sync.
pub(crate) fn flip_step(
    node: &MountedData,
    neutral_style: &str,
    rest_style: &str,
    invert_for: impl FnOnce(Rect, Rect) -> Option<String>,
) -> Option<Rect> {
    #[cfg(feature = "web")]
    if let Some(el) = node.downcast::<web_sys::Element>() {
        let visual = element_flip_rect(el);
        let _ = el.set_attribute("style", neutral_style);
        let layout = element_flip_rect(el);
        if let Some(invert_style) = invert_for(visual, layout) {
            let _ = el.set_attribute("style", &invert_style);
            // Force style/layout flush so the transition starts from the inverted frame.
            let _ = el.client_width();
        }
        let _ = el.set_attribute("style", rest_style);
        return Some(layout);
    }
    let _ = (node, neutral_style, rest_style, invert_for);
    None
}

/// Explicitly release pointer capture via `MountedData::release_pointer_capture`
/// (symmetric with [`PointerCapture::acquire`]).
pub(crate) fn release_pointer(node: &MountedData, pointer_id: PointerId) {
    let mut fut = node.release_pointer_capture(pointer_id.as_i32());
    if (&mut fut).now_or_never().is_some() {
        return;
    }
    // Spawn on `ScopeId::ROOT` (`spawn_forever`) so async release completes
    // cleanly even when called during `use_drop` or immediately before a
    // source `Draggable` unmounts on cross-list drop.
    if dioxus::core::Runtime::try_current().is_some() {
        dioxus::core::spawn_forever(async move {
            let _ = fut.await;
        });
    }
}

/// Read the CSS property name from a web `TransitionEvent` directly when `web` is enabled.
pub(crate) fn transition_property_name(evt: &TransitionEvent) -> Option<String> {
    #[cfg(feature = "web")]
    if let Some(native) = evt.data().downcast::<web_sys::TransitionEvent>() {
        return Some(native.property_name());
    }
    #[cfg(not(feature = "web"))]
    let _ = evt;
    None
}

#[cfg(any(
    test,
    all(feature = "desktop", not(all(feature = "web", target_arch = "wasm32")))
))]
fn logical_viewport_size(width: u32, height: u32, scale: f64) -> Option<Size> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let size = Size::new(f64::from(width) / scale, f64::from(height) / scale);
    size.is_positive().then_some(size)
}

/// Read the current viewport size in logical CSS pixels on web+wasm or
/// `dioxus-desktop`; `None` elsewhere (or outside a live window runtime).
pub(crate) fn viewport_size() -> Option<Size> {
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    {
        let window = web_sys::window()?;
        let width = window.inner_width().ok()?.as_f64()?;
        let height = window.inner_height().ok()?.as_f64()?;
        let size = Size::new(width, height);
        size.is_positive().then_some(size)
    }
    #[cfg(all(feature = "desktop", not(all(feature = "web", target_arch = "wasm32"))))]
    {
        let runtime = dioxus::core::Runtime::try_current()?;
        let scope = runtime
            .try_current_scope_id()
            .unwrap_or(dioxus::core::ScopeId::ROOT);
        let window =
            dioxus::core::consume_context_from_scope::<dioxus_desktop::DesktopContext>(scope)?;
        let raw = window.inner_size();
        logical_viewport_size(raw.width, raw.height, window.scale_factor())
    }
    #[cfg(not(any(all(feature = "web", target_arch = "wasm32"), feature = "desktop")))]
    {
        None
    }
}

/// Typed identity of an enclosing host OS window.
///
/// Under `desktop`, wraps `tao::window::WindowId` from `DesktopContext::id()`.
/// Used so a declarative `dioxus::desktop::Window` rendered inside another
/// window's `MultiWindowProvider` / `DndProvider` is recognized as a distinct
/// window rather than a same-window nested provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct HostWindowToken(HostWindowTokenInner);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum HostWindowTokenInner {
    #[cfg(feature = "desktop")]
    Desktop(dioxus_desktop::tao::window::WindowId),
    #[cfg(test)]
    Test(u64),
    #[cfg(not(any(feature = "desktop", test)))]
    _Uninhabited,
}

impl HostWindowToken {
    #[cfg(test)]
    pub(crate) const fn for_test(id: u64) -> Self {
        Self(HostWindowTokenInner::Test(id))
    }
}

/// Identity of the enclosing host OS window, if any.
pub(crate) fn current_host_window_token() -> Option<HostWindowToken> {
    #[cfg(test)]
    if let Some(token) = dioxus::prelude::try_consume_context::<HostWindowToken>() {
        return Some(token);
    }
    #[cfg(feature = "desktop")]
    {
        let desktop = dioxus::prelude::try_consume_context::<dioxus_desktop::DesktopContext>()?;
        Some(HostWindowToken(HostWindowTokenInner::Desktop(desktop.id())))
    }
    #[cfg(not(feature = "desktop"))]
    {
        None
    }
}

/// What the window tells an in-flight pointer drag (wasm `web` only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(all(feature = "web", target_arch = "wasm32")),
    expect(
        dead_code,
        reason = "only the wasm `web` window listeners construct these"
    )
)]
pub(crate) enum WindowSignal {
    /// End the drag: Escape (`User`) or window blur (`PointerCancelled`).
    Cancel(CancelReason),
    /// The page or a scroll container scrolled, so measured zone rects are stale.
    Scrolled,
}

/// Listen on `window` for Escape, blur and any scroll while the returned
/// guard lives. Wasm+`web` only (`web_sys::window` panics off wasm);
/// listeners only send on `signals` because they run outside Dioxus.
pub(crate) fn watch_window(signals: UnboundedSender<WindowSignal>) -> WindowWatch {
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    {
        WindowWatch {
            _listeners: web::Listeners::add(signals),
        }
    }
    #[cfg(not(all(feature = "web", target_arch = "wasm32")))]
    {
        let _ = signals;
        WindowWatch {}
    }
}

/// The window listeners [`watch_window`] added; dropping it removes them.
pub(crate) struct WindowWatch {
    #[cfg(all(feature = "web", target_arch = "wasm32"))]
    _listeners: Option<web::Listeners>,
}

#[cfg(all(feature = "web", target_arch = "wasm32"))]
mod web {
    use dioxus::prelude::UnboundedSender;
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::JsCast;

    use super::WindowSignal;
    use crate::core::monitor::CancelReason;

    pub(super) struct Listeners {
        window: web_sys::Window,
        keydown: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
        blur: Closure<dyn FnMut(web_sys::Event)>,
        scroll: Closure<dyn FnMut(web_sys::Event)>,
    }

    impl Listeners {
        pub(super) fn add(signals: UnboundedSender<WindowSignal>) -> Option<Self> {
            let window = web_sys::window()?;
            let on_key = signals.clone();
            let keydown = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(
                move |event: web_sys::KeyboardEvent| {
                    if event.key() == "Escape" && !event.is_composing() {
                        event.prevent_default();
                        event.stop_propagation();
                        let _ = on_key.unbounded_send(WindowSignal::Cancel(CancelReason::User));
                    }
                },
            );
            let on_blur = signals.clone();
            let blur = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
                let _ =
                    on_blur.unbounded_send(WindowSignal::Cancel(CancelReason::PointerCancelled));
            });
            let scroll = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
                let _ = signals.unbounded_send(WindowSignal::Scrolled);
            });
            // Capture phase so drag Escape runs before enclosing dialogs.
            let _ = window.add_event_listener_with_callback_and_bool(
                "keydown",
                keydown.as_ref().unchecked_ref(),
                true,
            );
            let _ = window.add_event_listener_with_callback("blur", blur.as_ref().unchecked_ref());
            // `scroll` does not bubble; a capture listener on `window` also
            // hears every scroll container, not just the page.
            let _ = window.add_event_listener_with_callback_and_bool(
                "scroll",
                scroll.as_ref().unchecked_ref(),
                true,
            );
            Some(Self {
                window,
                keydown,
                blur,
                scroll,
            })
        }
    }

    impl Drop for Listeners {
        fn drop(&mut self) {
            let _ = self.window.remove_event_listener_with_callback_and_bool(
                "keydown",
                self.keydown.as_ref().unchecked_ref(),
                true,
            );
            let _ = self
                .window
                .remove_event_listener_with_callback("blur", self.blur.as_ref().unchecked_ref());
            let _ = self.window.remove_event_listener_with_callback_and_bool(
                "scroll",
                self.scroll.as_ref().unchecked_ref(),
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::harness::TestDom;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    /// Answers at once from a rect the test moves later, like dioxus-native.
    struct LastLayout(Rc<std::cell::Cell<Rect>>);

    impl dioxus::html::RenderedElementBacking for LastLayout {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn get_client_rect(
            &self,
        ) -> Pin<Box<dyn Future<Output = MountedResult<dioxus::html::geometry::PixelsRect>>>>
        {
            let r = self.0.get();
            Box::pin(async move {
                Ok(dioxus::html::geometry::PixelsRect::new(
                    dioxus::html::geometry::euclid::Point2D::new(r.x, r.y),
                    dioxus::html::geometry::PixelsSize::new(r.width, r.height),
                ))
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn laid_out_rect_waits_for_the_layout_after_a_move() {
        let old = Rect::new(0.0, 10.0, 100.0, 40.0);
        let new = Rect::new(0.0, 90.0, 100.0, 40.0);
        for before in [Rect::default(), old] {
            let rect = Rc::new(std::cell::Cell::new(before));
            let node = MountedData::new(LastLayout(rect.clone()));
            let layout = async {
                tokio::time::sleep(Duration::from_millis(16)).await;
                rect.set(new);
            };
            let (measured, ()) = futures_util::future::join(laid_out_rect(&node), layout).await;
            assert_eq!(measured.unwrap(), new, "from {before:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn laid_out_rect_accepts_a_node_that_did_not_move() {
        let rect = Rect::new(0.0, 10.0, 100.0, 40.0);
        let node = MountedData::new(LastLayout(Rc::new(std::cell::Cell::new(rect))));
        let start = tokio::time::Instant::now();
        assert_eq!(laid_out_rect(&node).await.unwrap(), rect);
        assert_eq!(start.elapsed(), LAYOUT_POLL * NEXT_LAYOUT_POLLS);
    }

    #[test]
    fn logical_viewport_size_scales_and_rejects_invalid_inputs() {
        assert_eq!(
            logical_viewport_size(1600, 1200, 2.0),
            Some(Size::new(800.0, 600.0))
        );
        assert_eq!(
            logical_viewport_size(800, 600, 1.0),
            Some(Size::new(800.0, 600.0))
        );
        assert_eq!(logical_viewport_size(0, 600, 1.0), None);
        assert_eq!(logical_viewport_size(800, 0, 1.0), None);
        assert_eq!(logical_viewport_size(800, 600, 0.0), None);
        assert_eq!(logical_viewport_size(800, 600, -1.0), None);
        assert_eq!(logical_viewport_size(800, 600, f64::NAN), None);
        assert_eq!(logical_viewport_size(800, 600, f64::INFINITY), None);
    }

    #[test]
    fn viewport_size_is_none_and_never_panics_outside_window_runtime() {
        assert_eq!(viewport_size(), None);
        let mut dom = TestDom::new(|| {
            assert_eq!(viewport_size(), None);
            rsx! {}
        });
        dom.rebuild_in_place();
        dom.in_runtime(|| {
            assert_eq!(viewport_size(), None);
        });
    }

    #[test]
    fn pointer_capture_handles_sync_async_aba_err_and_pending_release() {
        use dioxus::html::{MountedError, MountedResult, RenderedElementBacking};
        use std::cell::{Cell, RefCell};

        #[derive(Default)]
        struct DeferredSlot {
            result: Option<MountedResult<()>>,
            waker: Option<Waker>,
        }
        #[derive(Clone)]
        struct DeferredFuture(Rc<RefCell<DeferredSlot>>);
        impl DeferredFuture {
            fn new() -> Self {
                Self(Rc::new(RefCell::new(DeferredSlot::default())))
            }
            fn resolve(&self, res: MountedResult<()>) {
                let waker = {
                    let mut slot = self.0.borrow_mut();
                    slot.result = Some(res);
                    slot.waker.take()
                };
                if let Some(w) = waker {
                    w.wake();
                }
            }
        }
        impl Future for DeferredFuture {
            type Output = MountedResult<()>;
            fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
                let mut slot = self.0.borrow_mut();
                if let Some(res) = slot.result.take() {
                    Poll::Ready(res)
                } else {
                    slot.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }

        struct SyncBacking {
            succeed: bool,
            released: Rc<Cell<u32>>,
        }
        impl RenderedElementBacking for SyncBacking {
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn set_pointer_capture(
                &self,
                _id: i32,
            ) -> Pin<Box<dyn Future<Output = MountedResult<()>>>> {
                let res = if self.succeed {
                    Ok(())
                } else {
                    Err(MountedError::NotSupported)
                };
                Box::pin(async move { res })
            }
            fn release_pointer_capture(
                &self,
                _id: i32,
            ) -> Pin<Box<dyn Future<Output = MountedResult<()>>>> {
                self.released.set(self.released.get() + 1);
                Box::pin(async { Ok(()) })
            }
        }

        struct DeferredBacking {
            next_capture: RefCell<Option<DeferredFuture>>,
            next_release: RefCell<Option<DeferredFuture>>,
            release_completed: Rc<Cell<u32>>,
        }
        impl RenderedElementBacking for DeferredBacking {
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn set_pointer_capture(
                &self,
                _id: i32,
            ) -> Pin<Box<dyn Future<Output = MountedResult<()>>>> {
                let fut = self
                    .next_capture
                    .borrow_mut()
                    .take()
                    .expect("deferred capture future queued");
                Box::pin(fut)
            }
            fn release_pointer_capture(
                &self,
                _id: i32,
            ) -> Pin<Box<dyn Future<Output = MountedResult<()>>>> {
                let done = self.release_completed.clone();
                if let Some(fut) = self.next_release.borrow_mut().take() {
                    Box::pin(async move {
                        let res = fut.await;
                        done.set(done.get() + 1);
                        res
                    })
                } else {
                    done.set(done.get() + 1);
                    Box::pin(async { Ok(()) })
                }
            }
        }

        let capture_slot: Rc<RefCell<Option<PointerCapture>>> = Rc::new(RefCell::new(None));
        let slot_clone = capture_slot.clone();
        fn app(slot: Rc<RefCell<Option<PointerCapture>>>) -> Element {
            let cap = use_pointer_capture();
            *slot.borrow_mut() = Some(cap);
            rsx! {}
        }
        let mut dom = VirtualDom::new_with_props(app, slot_clone);
        dom.rebuild_in_place();
        let cap = capture_slot.borrow().expect("PointerCapture allocated");
        let released = Rc::new(Cell::new(0u32));

        // 1. Sync Ok resolves immediately.
        let sync_ok = Rc::new(MountedData::new(SyncBacking {
            succeed: true,
            released: released.clone(),
        }));
        dom.in_scope(ScopeId::APP, || {
            cap.acquire(&sync_ok, PointerId(1), || true, || panic!("unexpected"));
            assert!(cap.is_captured_peek());
            cap.release(Some(&sync_ok), PointerId(1));
            assert!(!cap.is_captured_peek());
        });
        assert_eq!(released.get(), 1);

        // 2. Sync Err runs on_failed immediately.
        let failed = Rc::new(Cell::new(false));
        let failed_flag = failed.clone();
        let sync_err = Rc::new(MountedData::new(SyncBacking {
            succeed: false,
            released: released.clone(),
        }));
        dom.in_scope(ScopeId::APP, || {
            cap.acquire(
                &sync_err,
                PointerId(1),
                || true,
                move || failed_flag.set(true),
            );
            assert!(!cap.is_captured_peek());
        });
        assert!(failed.get());

        // 3. Deferred async Ok completing AFTER spawn's initial poll flips captured=true.
        let async_release_done = Rc::new(Cell::new(0u32));
        let backing = Rc::new(DeferredBacking {
            next_capture: RefCell::new(None),
            next_release: RefCell::new(None),
            release_completed: async_release_done.clone(),
        });
        struct RcBacking(Rc<DeferredBacking>);
        impl RenderedElementBacking for RcBacking {
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
            fn set_pointer_capture(
                &self,
                id: i32,
            ) -> Pin<Box<dyn Future<Output = MountedResult<()>>>> {
                self.0.set_pointer_capture(id)
            }
            fn release_pointer_capture(
                &self,
                id: i32,
            ) -> Pin<Box<dyn Future<Output = MountedResult<()>>>> {
                self.0.release_pointer_capture(id)
            }
        }
        let async_node = Rc::new(MountedData::new(RcBacking(backing.clone())));

        let cap1 = DeferredFuture::new();
        *backing.next_capture.borrow_mut() = Some(cap1.clone());
        dom.in_scope(ScopeId::APP, || {
            cap.acquire(&async_node, PointerId(1), || true, || panic!("unexpected"));
            assert!(!cap.is_captured_peek(), "pending capture keeps shield up");
        });
        // First poll registers real Dioxus task waker while still pending.
        dom.process_events();
        dom.in_runtime(|| assert!(!cap.is_captured_peek()));
        // Resolve after initial poll: task wakes and sets captured=true.
        cap1.resolve(Ok(()));
        dom.process_events();
        dom.in_runtime(|| assert!(cap.is_captured_peek()));

        // 4. ABA race with reused PointerId(1): Press 1 superseded by Press 2 cancels Press 1.
        let press1_fut = DeferredFuture::new();
        let press2_fut = DeferredFuture::new();
        let press1_failed = Rc::new(Cell::new(false));
        let p1_flag = press1_failed.clone();
        *backing.next_capture.borrow_mut() = Some(press1_fut.clone());
        dom.in_scope(ScopeId::APP, || {
            cap.acquire(
                &async_node,
                PointerId(1),
                || true,
                move || p1_flag.set(true),
            );
        });
        dom.process_events();
        *backing.next_capture.borrow_mut() = Some(press2_fut.clone());
        dom.in_scope(ScopeId::APP, || {
            cap.acquire(
                &async_node,
                PointerId(1),
                || true,
                || panic!("press2 failed"),
            );
        });
        dom.process_events();
        // Press 1's stale future fails -> must NOT fire Press 1's on_failed against Press 2.
        press1_fut.resolve(Err(MountedError::NotSupported));
        dom.process_events();
        assert!(
            !press1_failed.get(),
            "cancelled press 1 must not run on_failed"
        );
        assert!(!dom.in_runtime(|| cap.is_captured_peek()));
        press2_fut.resolve(Ok(()));
        dom.process_events();
        assert!(dom.in_runtime(|| cap.is_captured_peek()));

        // 5. Async Err runs on_failed when active and suppresses it when inactive.
        let active_err = DeferredFuture::new();
        let active_failed = Rc::new(Cell::new(false));
        let af = active_failed.clone();
        *backing.next_capture.borrow_mut() = Some(active_err.clone());
        dom.in_scope(ScopeId::APP, || {
            cap.acquire(&async_node, PointerId(1), || true, move || af.set(true));
        });
        dom.process_events();
        active_err.resolve(Err(MountedError::NotSupported));
        dom.process_events();
        assert!(
            active_failed.get(),
            "active async Err must invoke on_failed"
        );

        let inactive_err = DeferredFuture::new();
        let inactive_failed = Rc::new(Cell::new(false));
        let iaf = inactive_failed.clone();
        *backing.next_capture.borrow_mut() = Some(inactive_err.clone());
        dom.in_scope(ScopeId::APP, || {
            cap.acquire(&async_node, PointerId(1), || false, move || iaf.set(true));
        });
        dom.process_events();
        inactive_err.resolve(Err(MountedError::NotSupported));
        dom.process_events();
        assert!(
            !inactive_failed.get(),
            "inactive async Err must suppress on_failed"
        );

        // 6. Truly-pending async release completes via `spawn_forever`.
        let rel_fut = DeferredFuture::new();
        *backing.next_release.borrow_mut() = Some(rel_fut.clone());
        let before = async_release_done.get();
        dom.in_scope(ScopeId::APP, || {
            cap.release(Some(&async_node), PointerId(1));
        });
        dom.process_events();
        assert_eq!(async_release_done.get(), before, "release still pending");
        rel_fut.resolve(Ok(()));
        dom.process_events();
        assert_eq!(
            async_release_done.get(),
            before + 1,
            "spawn_forever release must complete after wakeup"
        );
    }
}
