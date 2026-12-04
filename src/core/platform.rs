//! Platform shims (`web` and `desktop` features): synchronous web rect/FLIP
//! reads, pointer capture (not exposed by Dioxus 0.8), viewport size lookup,
//! and window Escape/blur cancel hooks. All functions are no-ops or return
//! `None` when their renderer feature is disabled or outside a live window.

use dioxus::prelude::*;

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

/// Capture `pointer_id` on `node` on web; returns whether capture succeeded.
/// Pass a stable wrapper element (not a child that may re-render mid-drag).
pub(crate) fn capture_pointer(node: &MountedData, pointer_id: PointerId) -> bool {
    #[cfg(feature = "web")]
    if let Some(el) = node.downcast::<web_sys::Element>() {
        // Fails only for an already-released/invalid pointer id - harmless.
        return el.set_pointer_capture(pointer_id.as_i32()).is_ok();
    }
    #[cfg(not(feature = "web"))]
    {
        let _ = (node, pointer_id);
    }
    false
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

/// Explicitly release pointer capture on web (symmetric with [`capture_pointer`]).
pub(crate) fn release_pointer_capture(node: &MountedData, pointer_id: PointerId) {
    #[cfg(feature = "web")]
    if let Some(el) = node.downcast::<web_sys::Element>() {
        // Fails if capture is already gone or this element never had it.
        let _ = el.release_pointer_capture(pointer_id.as_i32());
    }
    #[cfg(not(feature = "web"))]
    {
        let _ = (node, pointer_id);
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

/// What the window tells an in-flight pointer drag. Only the wasm `web`
/// listeners send these, so other builds never construct a variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(all(feature = "web", target_arch = "wasm32")),
    expect(
        dead_code,
        reason = "only the wasm `web` window listeners construct these"
    )
)]
pub(crate) enum WindowSignal {
    /// End the drag: Escape (`User`) or the window losing focus
    /// (`PointerCancelled`).
    Cancel(CancelReason),
    /// The page or a scroll container moved under the pointer, so zone rects
    /// measured before it are stale.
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
            // Capture phase so drag Escape runs before enclosing dialogs.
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
}
