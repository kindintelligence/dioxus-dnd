//! macOS/WKWebView pointer, modifier, and release leg.
//!
//! Polls `NSEvent::pressedMouseButtons` (honoring logical primary-button swap
//! even when WKWebView swallows `mouseUp:`) and `NSEvent::modifierFlags_class`.
//! Foreign `CursorEntered` is disabled because Tao's tracking rects fire
//! `mouseEntered:` on sibling windows while the button is still held.

use std::future::ready;

use dioxus::html::input_data::keyboard_types::Modifiers;
use dioxus::prelude::*;
use dioxus_desktop::{window, DesktopContext};
use objc2_app_kit::{NSEvent, NSEventModifierFlags};

use crate::core::{DndContext, JoinedWindow};

use super::fallback::{self, ForeignEnterPolicy, PointerSample, SampleOutcome};
use super::{cursor_position_global, GlobalCapability};

fn primary_button_pressed(pressed_buttons_mask: usize) -> bool {
    (pressed_buttons_mask & 1) != 0
}

fn modifiers_from_ns_flags(flags: NSEventModifierFlags) -> Modifiers {
    let mut mods = Modifiers::empty();
    if flags.contains(NSEventModifierFlags::Shift) {
        mods |= Modifiers::SHIFT;
    }
    if flags.contains(NSEventModifierFlags::Control) {
        mods |= Modifiers::CONTROL;
    }
    if flags.contains(NSEventModifierFlags::Option) {
        mods |= Modifiers::ALT;
    }
    if flags.contains(NSEventModifierFlags::Command) {
        mods |= Modifiers::META;
    }
    mods
}

fn sample_macos_pointer(desktop: &DesktopContext) -> SampleOutcome {
    let Some(global) = cursor_position_global(desktop) else {
        return SampleOutcome::Busy;
    };
    let primary_pressed = primary_button_pressed(NSEvent::pressedMouseButtons());
    // Poll modifiers unconditionally: WKWebView consumes `flagsChanged:` while stationary.
    let modifiers = Some(modifiers_from_ns_flags(NSEvent::modifierFlags_class()));
    SampleOutcome::Sample(PointerSample {
        global,
        primary_pressed,
        modifiers,
    })
}

pub(super) fn use_global_capability() -> Signal<GlobalCapability> {
    use_signal(|| GlobalCapability::Available)
}

pub(super) fn use_pointer_legs<T: Clone + PartialEq + 'static>(
    joined: JoinedWindow<T>,
    ctx: DndContext<T>,
    capability: Signal<GlobalCapability>,
) {
    // `ForeignEnterPolicy::Ignore`: AppKit tracking rects fire `mouseEntered:` mid-drag.
    fallback::use_release_leg(joined, ctx, capability, ForeignEnterPolicy::Ignore);
    fallback::use_polled_pointer_leg(
        joined,
        ctx,
        capability,
        "macos-nsevent",
        window,
        |desktop| ready(sample_macos_pointer(desktop)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_button_mask_checks_bit_zero() {
        assert!(!primary_button_pressed(0));
        assert!(primary_button_pressed(1));
        assert!(!primary_button_pressed(2));
        assert!(primary_button_pressed(3));
    }

    #[test]
    fn ns_modifier_flags_map_to_keyboard_modifiers() {
        assert_eq!(
            modifiers_from_ns_flags(NSEventModifierFlags::empty()),
            Modifiers::empty()
        );
        assert_eq!(
            modifiers_from_ns_flags(
                NSEventModifierFlags::Shift
                    | NSEventModifierFlags::Control
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Command
                    | NSEventModifierFlags::CapsLock
            ),
            Modifiers::SHIFT | Modifiers::CONTROL | Modifiers::ALT | Modifiers::META
        );
    }
}
