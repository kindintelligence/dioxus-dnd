//! Cross-window drag bridge component, gating predicates, and shared Tao event routing.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_desktop::tao::event::{Event, WindowEvent};
use dioxus_desktop::tao::keyboard::ModifiersState as TaoModifiers;
use dioxus_desktop::use_wry_event_handler;

use crate::core::world::WorldDragToken;
use crate::core::{use_joined_window, DndContext, DndPayload, JoinedWindow, PointerKind};

use super::platform;

/// Touch stays on browser implicit capture (bridging it double-drives via
/// Windows touch-synthesized mouse events); keyboard drags (`None`) never bridge.
fn bridge_needed(
    dragging: bool,
    pointer_kind: Option<PointerKind>,
    bridging_enabled: bool,
) -> bool {
    dragging && bridging_enabled && pointer_kind.is_some_and(|kind| !kind.implicitly_captured())
}

pub(super) fn bridged<T: Clone + 'static>(joined: JoinedWindow<T>, ctx: &DndContext<T>) -> bool {
    bridge_needed(
        ctx.dragging_peek(),
        ctx.pointer_kind_peek(),
        joined.world.bridging_enabled(),
    )
}

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(super) fn bridged_subscribed<T: Clone + 'static>(
    joined: JoinedWindow<T>,
    ctx: &DndContext<T>,
) -> bool {
    bridge_needed(
        ctx.dragging(),
        ctx.pointer_kind(),
        joined.world.bridging_read(),
    )
}

pub(super) fn current_generation<T: Clone + 'static>(
    joined: JoinedWindow<T>,
) -> Option<WorldDragToken> {
    let token = joined.world.drag_generation_peek()?;
    joined.world.is_drag_generation(token).then_some(token)
}

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(super) fn subscribed_generation<T: Clone + 'static>(
    joined: JoinedWindow<T>,
) -> Option<WorldDragToken> {
    let token = joined.world.drag_generation()?;
    joined.world.is_drag_generation(token).then_some(token)
}

pub(super) fn current_bridged_generation<T: Clone + 'static>(
    joined: JoinedWindow<T>,
    ctx: &DndContext<T>,
) -> Option<WorldDragToken> {
    if !bridged(joined, ctx) {
        return None;
    }
    current_generation(joined)
}

fn map_modifiers(native: TaoModifiers) -> Modifiers {
    let mut mapped = Modifiers::empty();
    if native.shift_key() {
        mapped.insert(Modifiers::SHIFT);
    }
    if native.control_key() {
        mapped.insert(Modifiers::CONTROL);
    }
    if native.alt_key() {
        mapped.insert(Modifiers::ALT);
    }
    if native.super_key() {
        mapped.insert(Modifiers::META);
    }
    mapped
}

/// Host-side bridge for cross-window pointer drags.
/// [`super::MultiWindowProvider`] mounts this automatically; when wiring
/// manually, render inside `DndProvider<T>` (no-op if unjoined).
#[component]
pub fn DragBridge<T: DndPayload>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<T>,
) -> Element {
    let _ = phantom;
    let joined = use_joined_window::<T>();
    rsx! {
        if let Some(joined) = joined {
            DragBridgeLegs::<T> { joined }
        }
    }
}

#[component]
fn DragBridgeLegs<T: DndPayload>(joined: JoinedWindow<T>) -> Element {
    let ctx = joined.world.context();
    let capability = platform::use_global_capability();
    use_shared_window_events(joined, ctx);
    platform::use_pointer_legs(joined, ctx, capability);
    rsx! {}
}

fn use_shared_window_events<T: DndPayload>(joined: JoinedWindow<T>, ctx: DndContext<T>) {
    let tripped = use_hook(|| Rc::new(Cell::new(None::<WorldDragToken>)));
    use_wry_event_handler(move |event, _| {
        let Event::WindowEvent { event, .. } = event else {
            return;
        };
        match event {
            // Model tripwire: WebView2's child HWND normally consumes these before
            // tao sees them. If an upstream update changes that, warn once per drag
            // without acting so raw-input keeps sole ownership instead of double-driving.
            WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. }
                if cfg!(target_os = "windows") =>
            {
                let Some(generation) = current_bridged_generation(joined, &ctx) else {
                    return;
                };
                if tripped.get() != Some(generation) {
                    tripped.set(Some(generation));
                    tracing::warn!(
                        ?generation,
                        "WebView2 event routing changed - tao window events arrived during a \
                         raw-input-bridged drag; ignoring them. Cross-window drags may \
                         double-drive on this platform; please report this warning upstream."
                    );
                }
            }
            WindowEvent::ModifiersChanged(modifiers)
                if current_bridged_generation(joined, &ctx).is_some()
                    && joined.world.record(joined.key).is_some() =>
            {
                joined.world.update_modifiers(map_modifiers(*modifiers));
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
                if current_generation(joined).is_some()
                    && joined.world.record(joined.key).is_some() =>
            {
                joined.world.refresh_window_rects(joined.key);
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implicitly_captured_touch_and_keyboard_never_bridge() {
        assert!(bridge_needed(true, Some(PointerKind::Mouse), true));
        assert!(bridge_needed(true, Some(PointerKind::Pen), true));
        assert!(!bridge_needed(true, Some(PointerKind::Touch), true));
        assert!(!bridge_needed(true, None, true));
        assert!(!bridge_needed(false, Some(PointerKind::Mouse), true));
    }

    #[test]
    fn kill_switch_vetoes_every_bridgeable_pointer() {
        assert!(!bridge_needed(true, Some(PointerKind::Mouse), false));
        assert!(!bridge_needed(true, Some(PointerKind::Pen), false));
        assert!(!bridge_needed(true, Some(PointerKind::Touch), false));
        assert!(!bridge_needed(true, None, false));
        assert!(!bridge_needed(false, Some(PointerKind::Mouse), false));
    }

    #[test]
    fn tao_modifiers_map_to_drop_effect_modifiers() {
        let native =
            TaoModifiers::SHIFT | TaoModifiers::CONTROL | TaoModifiers::ALT | TaoModifiers::SUPER;
        let mapped = map_modifiers(native);

        assert!(mapped.contains(Modifiers::SHIFT));
        assert!(mapped.contains(Modifiers::CONTROL));
        assert!(mapped.contains(Modifiers::ALT));
        assert!(mapped.contains(Modifiers::META));
        assert_eq!(map_modifiers(TaoModifiers::empty()), Modifiers::empty());
    }
}
