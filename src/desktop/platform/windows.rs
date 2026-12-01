//! Windows/WebView2 raw-input leg (`WM_INPUT` via `Event::DeviceEvent`).
//!
//! WebView2's child HWND consumes mouse and keyboard messages before tao sees
//! them, so portable `WindowEvent` legs never fire. `DeviceEventFilter::Never`
//! is set process-globally on first use because the default `Unfocused` filter
//! omits `RIDEV_INPUTSINK` while WebView2's process holds foreground focus.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use dioxus::prelude::*;
use dioxus_desktop::tao::event::{DeviceEvent, ElementState, Event, WindowEvent};
use dioxus_desktop::tao::event_loop::DeviceEventFilter;
use dioxus_desktop::tao::keyboard::KeyCode;
use dioxus_desktop::{use_wry_event_handler, window};

use crate::core::world::WorldDragToken;
use crate::core::{DndContext, GlobalPoint, JoinedWindow};

use super::super::bridge::{bridged, current_bridged_generation, current_generation};
use super::GlobalCapability;

static DEVICE_FILTER_CLAIMED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilterSetupAction {
    Skip,
    Install,
    AlreadyInstalled,
}

fn filter_setup_action(was_claimed: bool, bridging_enabled: bool) -> FilterSetupAction {
    if !bridging_enabled {
        FilterSetupAction::Skip
    } else if was_claimed {
        FilterSetupAction::AlreadyInstalled
    } else {
        FilterSetupAction::Install
    }
}

fn claim_device_filter(bridging_enabled: bool) -> FilterSetupAction {
    if !bridging_enabled {
        return FilterSetupAction::Skip;
    }
    if DEVICE_FILTER_CLAIMED.load(Ordering::Acquire) {
        return FilterSetupAction::AlreadyInstalled;
    }
    filter_setup_action(DEVICE_FILTER_CLAIMED.swap(true, Ordering::AcqRel), true)
}

// `WM_INPUT` reports physical buttons before `SM_SWAPBUTTON` swapping (1 = left,
// 3 = right). Latch whichever candidate was held before drag start to the active
// generation so swapped left-handed mice release on button 3.
const PHYSICAL_LEFT_BUTTON: u32 = 1;
const PHYSICAL_RIGHT_BUTTON: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PhysicalButton {
    Left,
    Right,
}

impl PhysicalButton {
    const fn from_raw(button: u32) -> Option<Self> {
        match button {
            PHYSICAL_LEFT_BUTTON => Some(Self::Left),
            PHYSICAL_RIGHT_BUTTON => Some(Self::Right),
            _ => None,
        }
    }

    const fn bit(self) -> u8 {
        match self {
            Self::Left => 0b01,
            Self::Right => 0b10,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ButtonRelease {
    Primary,
    Ignored,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RawPrimaryButton {
    held_mask: u8,
    last_pressed: Option<PhysicalButton>,
    latched: Option<(WorldDragToken, PhysicalButton)>,
}

impl RawPrimaryButton {
    fn is_held(&self, button: PhysicalButton) -> bool {
        self.held_mask & button.bit() != 0
    }

    fn ensure_latched(&mut self, generation: WorldDragToken) -> PhysicalButton {
        if let Some((latched_gen, button)) = self.latched {
            if latched_gen == generation {
                return button;
            }
        }
        let chosen = match self.last_pressed {
            Some(button) if self.is_held(button) => button,
            _ if self.held_mask == PhysicalButton::Left.bit() => PhysicalButton::Left,
            _ if self.held_mask == PhysicalButton::Right.bit() => PhysicalButton::Right,
            _ => self.last_pressed.unwrap_or(PhysicalButton::Left),
        };
        self.latched = Some((generation, chosen));
        chosen
    }

    fn on_press(&mut self, button: PhysicalButton, active_generation: Option<WorldDragToken>) {
        if let Some(generation) = active_generation {
            // Latch the already-held button first so pressing the other button
            // mid-drag cannot steal release ownership.
            if self.latched.is_none_or(|(g, _)| g != generation) {
                if self.held_mask != 0 {
                    self.ensure_latched(generation);
                } else {
                    self.latched = Some((generation, button));
                }
            }
            self.held_mask |= button.bit();
        } else {
            self.held_mask |= button.bit();
            self.last_pressed = Some(button);
        }
    }

    fn on_release(
        &mut self,
        button: PhysicalButton,
        active_generation: Option<WorldDragToken>,
    ) -> ButtonRelease {
        let release = match active_generation {
            Some(generation) => {
                let expected = self.ensure_latched(generation);
                if button == expected {
                    self.latched = None;
                    ButtonRelease::Primary
                } else {
                    ButtonRelease::Ignored
                }
            }
            None => {
                self.latched = None;
                ButtonRelease::Ignored
            }
        };
        self.held_mask &= !button.bit();
        if self.last_pressed == Some(button) {
            self.last_pressed = if self.held_mask == PhysicalButton::Left.bit() {
                Some(PhysicalButton::Left)
            } else if self.held_mask == PhysicalButton::Right.bit() {
                Some(PhysicalButton::Right)
            } else {
                None
            };
        }
        release
    }

    fn reset_idle(&mut self) {
        self.held_mask = 0;
        self.last_pressed = None;
        self.latched = None;
    }
}

// Track left/right physical modifier sides separately so releasing one
// key while its twin is still held does not clear the modifier.
const CONTROL_SIDES: u8 = 0b0000_0011;
const ALT_SIDES: u8 = 0b0000_1100;
const SHIFT_SIDES: u8 = 0b0011_0000;
const SUPER_SIDES: u8 = 0b1100_0000;

fn raw_modifier_bit(key: KeyCode) -> Option<u8> {
    Some(match key {
        KeyCode::ControlLeft => 1 << 0,
        KeyCode::ControlRight => 1 << 1,
        KeyCode::AltLeft => 1 << 2,
        KeyCode::AltRight => 1 << 3,
        KeyCode::ShiftLeft => 1 << 4,
        KeyCode::ShiftRight => 1 << 5,
        KeyCode::SuperLeft => 1 << 6,
        KeyCode::SuperRight => 1 << 7,
        _ => return None,
    })
}

fn apply_raw_key(mask: u8, key: KeyCode, state: ElementState) -> u8 {
    let Some(bit) = raw_modifier_bit(key) else {
        return mask;
    };
    match state {
        ElementState::Pressed => mask | bit,
        ElementState::Released => mask & !bit,
        _ => mask,
    }
}

fn mask_modifiers(mask: u8) -> Modifiers {
    let mut mods = Modifiers::empty();
    if mask & CONTROL_SIDES != 0 {
        mods.insert(Modifiers::CONTROL);
    }
    if mask & ALT_SIDES != 0 {
        mods.insert(Modifiers::ALT);
    }
    if mask & SHIFT_SIDES != 0 {
        mods.insert(Modifiers::SHIFT);
    }
    if mask & SUPER_SIDES != 0 {
        mods.insert(Modifiers::META);
    }
    mods
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawInputKind {
    Motion,
    PrimaryRelease,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawInputAction {
    Track,
    Drop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawInputGate {
    captured: WorldDragToken,
    live: Option<WorldDragToken>,
    needs_bridge: bool,
    owns_origin: bool,
    geometry_live: bool,
    outside_origin: bool,
}

fn should_reset_idle_on_focus(focused: bool, has_active_drag: bool) -> bool {
    !focused && !has_active_drag
}

fn raw_input_action(kind: RawInputKind, gate: RawInputGate) -> Option<RawInputAction> {
    if gate.live != Some(gate.captured)
        || !gate.needs_bridge
        || !gate.owns_origin
        || !gate.geometry_live
        || !gate.outside_origin
    {
        return None;
    }
    match kind {
        RawInputKind::Motion => Some(RawInputAction::Track),
        RawInputKind::PrimaryRelease => Some(RawInputAction::Drop),
        RawInputKind::Other => None,
    }
}

#[cfg(target_os = "windows")]
pub(super) fn use_global_capability() -> Signal<GlobalCapability> {
    use_signal(|| GlobalCapability::Available)
}

pub(super) fn use_pointer_legs<T: Clone + PartialEq + 'static>(
    joined: JoinedWindow<T>,
    ctx: DndContext<T>,
    _capability: Signal<GlobalCapability>,
) {
    use_raw_input_leg(joined, ctx);
}

/// Raw-input tracking, release, and modifier leg. `DeviceEvent` broadcasts
/// to every window's handler, so the origin gate ensures only one acts.
fn use_raw_input_leg<T: Clone + PartialEq + 'static>(joined: JoinedWindow<T>, ctx: DndContext<T>) {
    let desktop = window();
    let key_mask = use_hook(|| Rc::new(Cell::new(0u8)));
    let primary_button = use_hook(|| Rc::new(Cell::new(RawPrimaryButton::default())));
    let engaged = use_hook(|| Rc::new(Cell::new(None::<WorldDragToken>)));
    let last_tracked = use_hook(|| Rc::new(Cell::new(None::<GlobalPoint>)));
    use_wry_event_handler(move |event, target| {
        if !cfg!(target_os = "windows") {
            return;
        }
        // Check bridging before filter installation so `set_bridging(false)` leaves raw-input untouched.
        match claim_device_filter(joined.world.bridging_enabled()) {
            FilterSetupAction::Skip => return,
            FilterSetupAction::Install => {
                target.set_device_event_filter(DeviceEventFilter::Never);
            }
            FilterSetupAction::AlreadyInstalled => {}
        }
        if let Event::WindowEvent {
            event: WindowEvent::Focused(focused),
            ..
        } = event
        {
            // Idle focus loss (e.g. UAC/UIPI, Win+L) can drop raw up events. Do not
            // clear on focus gain or mid-drag: clicking an unfocused window delivers
            // raw press events before `Focused(true)` and before drag activation.
            if should_reset_idle_on_focus(
                *focused,
                current_bridged_generation(joined, &ctx).is_some(),
            ) {
                key_mask.set(0);
                let mut buttons = primary_button.get();
                buttons.reset_idle();
                primary_button.set(buttons);
                last_tracked.set(None);
            }
            return;
        }
        if let Event::DeviceEvent {
            event: DeviceEvent::Key(key),
            ..
        } = event
        {
            // Skip repeat key-downs with unchanged mask, but always forward key-ups
            // so `world.modifiers()` reconciles if `key_mask` started out of sync.
            if raw_modifier_bit(key.physical_key).is_none() {
                return;
            }
            let prev = key_mask.get();
            let mask = apply_raw_key(prev, key.physical_key, key.state);
            if key.state == ElementState::Pressed && mask == prev {
                return;
            }
            key_mask.set(mask);
            if joined.world.origin_window_peek() == Some(joined.key)
                && current_bridged_generation(joined, &ctx).is_some()
            {
                joined.world.update_modifiers(mask_modifiers(mask));
            }
            return;
        }
        let Event::DeviceEvent { event, .. } = event else {
            return;
        };
        let active_generation = (joined.world.origin_window_peek() == Some(joined.key))
            .then(|| current_bridged_generation(joined, &ctx))
            .flatten();
        let kind = match event {
            DeviceEvent::Button {
                button,
                state: ElementState::Pressed,
                ..
            } => {
                if let Some(button) = PhysicalButton::from_raw(*button) {
                    // Track while idle so the held button is known when drag activation fires.
                    let mut buttons = primary_button.get();
                    buttons.on_press(button, active_generation);
                    primary_button.set(buttons);
                }
                RawInputKind::Other
            }
            DeviceEvent::Button {
                button,
                state: ElementState::Released,
                ..
            } => match PhysicalButton::from_raw(*button) {
                Some(button) => {
                    let mut buttons = primary_button.get();
                    let release = buttons.on_release(button, active_generation);
                    primary_button.set(buttons);
                    match release {
                        ButtonRelease::Primary => RawInputKind::PrimaryRelease,
                        ButtonRelease::Ignored => RawInputKind::Other,
                    }
                }
                None => RawInputKind::Other,
            },
            DeviceEvent::MouseMotion { .. } => {
                if let Some(generation) = active_generation {
                    let mut buttons = primary_button.get();
                    buttons.ensure_latched(generation);
                    primary_button.set(buttons);
                    RawInputKind::Motion
                } else {
                    RawInputKind::Other
                }
            }
            _ => RawInputKind::Other,
        };
        if kind == RawInputKind::Other {
            return;
        }
        let Some(generation) = active_generation else {
            return;
        };
        let Ok(pos) = desktop.cursor_position() else {
            return;
        };
        let global = GlobalPoint::new(pos.x, pos.y);
        // Yield inside the origin viewport so DOM pointer events own local drags.
        let needs_bridge = bridged(joined, &ctx);
        let gate = RawInputGate {
            captured: generation,
            live: needs_bridge.then(|| current_generation(joined)).flatten(),
            needs_bridge,
            owns_origin: joined.world.origin_window_peek() == Some(joined.key),
            geometry_live: joined.geometry.live_peek(),
            outside_origin: !joined.geometry.contains_global(global),
        };
        let action = raw_input_action(kind, gate);
        if action.is_some() && engaged.get() != Some(generation) {
            engaged.set(Some(generation));
            last_tracked.set(None);
            tracing::debug!(leg = "raw-input", ?generation, "bridge leg engaged");
        }
        match action {
            Some(RawInputAction::Drop) => {
                last_tracked.set(None);
                let _ = joined.world.drop_at_global(global);
            }
            Some(RawInputAction::Track) => {
                if last_tracked.get() != Some(global) {
                    last_tracked.set(Some(global));
                    joined.world.track_global(global);
                }
            }
            None => {
                last_tracked.set(None);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::world::WorldDragGeneration;
    use crate::core::DragSessionId;

    fn gate(captured: WorldDragToken, live: Option<WorldDragToken>) -> RawInputGate {
        RawInputGate {
            captured,
            live,
            needs_bridge: true,
            owns_origin: true,
            geometry_live: true,
            outside_origin: true,
        }
    }

    #[test]
    fn device_filter_setup_is_process_once_and_respects_bridging() {
        assert_eq!(filter_setup_action(false, false), FilterSetupAction::Skip);
        assert_eq!(filter_setup_action(true, false), FilterSetupAction::Skip);

        let first = filter_setup_action(false, true);
        let claimed = first == FilterSetupAction::Install;

        assert_eq!(first, FilterSetupAction::Install);
        assert_eq!(
            filter_setup_action(claimed, true),
            FilterSetupAction::AlreadyInstalled
        );
    }

    #[test]
    fn physical_button_parses_left_and_right_only() {
        assert_eq!(
            PhysicalButton::from_raw(PHYSICAL_LEFT_BUTTON),
            Some(PhysicalButton::Left)
        );
        assert_eq!(
            PhysicalButton::from_raw(PHYSICAL_RIGHT_BUTTON),
            Some(PhysicalButton::Right)
        );
        assert_eq!(PhysicalButton::from_raw(2), None);
        assert_eq!(PhysicalButton::from_raw(4), None);
    }

    #[test]
    fn raw_primary_button_supports_swapped_left_handed_mouse() {
        let drag = WorldDragToken {
            world: WorldDragGeneration::from_raw(1),
            session: None,
        };
        let mut tracker = RawPrimaryButton::default();

        tracker.on_press(PhysicalButton::Right, None);
        assert_eq!(tracker.ensure_latched(drag), PhysicalButton::Right);

        tracker.on_press(PhysicalButton::Left, Some(drag));
        assert_eq!(
            tracker.on_release(PhysicalButton::Left, Some(drag)),
            ButtonRelease::Ignored
        );

        assert_eq!(
            tracker.on_release(PhysicalButton::Right, Some(drag)),
            ButtonRelease::Primary
        );
    }

    #[test]
    fn raw_primary_button_supports_normal_mouse_and_ignores_secondary_button() {
        let drag = WorldDragToken {
            world: WorldDragGeneration::from_raw(2),
            session: None,
        };
        let mut tracker = RawPrimaryButton::default();

        tracker.on_press(PhysicalButton::Left, None);
        // Pressing physical right mid-drag before motion latches left.
        tracker.on_press(PhysicalButton::Right, Some(drag));
        assert_eq!(
            tracker.on_release(PhysicalButton::Right, Some(drag)),
            ButtonRelease::Ignored
        );
        assert_eq!(
            tracker.on_release(PhysicalButton::Left, Some(drag)),
            ButtonRelease::Primary
        );
    }

    #[test]
    fn raw_primary_button_defaults_to_physical_left_without_prior_press() {
        let drag = WorldDragToken {
            world: WorldDragGeneration::from_raw(3),
            session: None,
        };
        let mut tracker = RawPrimaryButton::default();

        assert_eq!(
            tracker.on_release(PhysicalButton::Right, Some(drag)),
            ButtonRelease::Ignored
        );
        assert_eq!(
            tracker.on_release(PhysicalButton::Left, Some(drag)),
            ButtonRelease::Primary
        );
    }

    #[test]
    fn raw_primary_button_resets_idle_state_cleanly() {
        let mut tracker = RawPrimaryButton::default();
        tracker.on_press(PhysicalButton::Right, None);
        tracker.reset_idle();
        assert_eq!(tracker, RawPrimaryButton::default());
    }

    #[test]
    fn raw_primary_button_survives_focus_gain_before_drag_promotion() {
        assert!(should_reset_idle_on_focus(false, false));
        assert!(!should_reset_idle_on_focus(false, true));
        assert!(!should_reset_idle_on_focus(true, false));
        assert!(!should_reset_idle_on_focus(true, true));

        let drag = WorldDragToken {
            world: WorldDragGeneration::from_raw(4),
            session: None,
        };
        let mut tracker = RawPrimaryButton::default();
        tracker.on_press(PhysicalButton::Right, None);
        if should_reset_idle_on_focus(true, false) {
            tracker.reset_idle();
        }
        assert_eq!(
            tracker.on_release(PhysicalButton::Left, Some(drag)),
            ButtonRelease::Ignored
        );
        assert_eq!(
            tracker.on_release(PhysicalButton::Right, Some(drag)),
            ButtonRelease::Primary
        );
    }

    #[test]
    fn raw_key_mask_tracks_paired_modifier_sides() {
        let mut mask = 0;
        mask = apply_raw_key(mask, KeyCode::ControlLeft, ElementState::Pressed);
        assert_eq!(mask_modifiers(mask), Modifiers::CONTROL);
        mask = apply_raw_key(mask, KeyCode::ControlRight, ElementState::Pressed);
        mask = apply_raw_key(mask, KeyCode::ControlLeft, ElementState::Released);
        assert_eq!(mask_modifiers(mask), Modifiers::CONTROL);
        mask = apply_raw_key(mask, KeyCode::ControlRight, ElementState::Released);
        assert_eq!(mask_modifiers(mask), Modifiers::empty());
    }

    #[test]
    fn raw_key_mask_maps_each_modifier_and_ignores_other_keys() {
        assert_eq!(
            mask_modifiers(apply_raw_key(0, KeyCode::AltRight, ElementState::Pressed)),
            Modifiers::ALT
        );
        assert_eq!(
            mask_modifiers(apply_raw_key(0, KeyCode::ShiftLeft, ElementState::Pressed)),
            Modifiers::SHIFT
        );
        assert_eq!(
            mask_modifiers(apply_raw_key(0, KeyCode::SuperLeft, ElementState::Pressed)),
            Modifiers::META
        );
        assert_eq!(apply_raw_key(0, KeyCode::KeyA, ElementState::Pressed), 0);
        assert_eq!(
            apply_raw_key(0, KeyCode::ControlLeft, ElementState::Released),
            0
        );
    }

    #[test]
    fn raw_input_action_requires_the_captured_live_generation() {
        let drag_n = WorldDragToken {
            world: WorldDragGeneration::from_raw(10),
            session: Some(DragSessionId::auto()),
        };
        let drag_n_plus_one = WorldDragToken {
            world: WorldDragGeneration::from_raw(11),
            session: Some(DragSessionId::auto()),
        };

        assert_eq!(
            raw_input_action(RawInputKind::Motion, gate(drag_n, Some(drag_n))),
            Some(RawInputAction::Track)
        );
        assert_eq!(
            raw_input_action(RawInputKind::PrimaryRelease, gate(drag_n, Some(drag_n))),
            Some(RawInputAction::Drop)
        );
        assert_eq!(
            raw_input_action(
                RawInputKind::PrimaryRelease,
                gate(drag_n, Some(drag_n_plus_one))
            ),
            None
        );

        let untracked_n = WorldDragToken {
            world: WorldDragGeneration::from_raw(30),
            session: None,
        };
        let untracked_n_plus_one = WorldDragToken {
            world: WorldDragGeneration::from_raw(31),
            session: None,
        };
        assert_eq!(
            raw_input_action(RawInputKind::Motion, gate(untracked_n, Some(untracked_n))),
            Some(RawInputAction::Track)
        );
        assert_eq!(
            raw_input_action(
                RawInputKind::Motion,
                gate(untracked_n, Some(untracked_n_plus_one))
            ),
            None
        );
        assert_eq!(
            raw_input_action(RawInputKind::PrimaryRelease, gate(drag_n, None)),
            None
        );
    }

    #[test]
    fn raw_input_action_requires_every_ownership_gate() {
        let drag = WorldDragToken {
            world: WorldDragGeneration::from_raw(5),
            session: None,
        };
        for (kind, needs_bridge, owns_origin, geometry_live, outside_origin) in [
            (RawInputKind::PrimaryRelease, false, true, true, true),
            (RawInputKind::PrimaryRelease, true, false, true, true),
            (RawInputKind::PrimaryRelease, true, true, false, true),
            (RawInputKind::PrimaryRelease, true, true, true, false),
            (RawInputKind::Other, true, true, true, true),
        ] {
            let candidate = RawInputGate {
                captured: drag,
                live: Some(drag),
                needs_bridge,
                owns_origin,
                geometry_live,
                outside_origin,
            };
            assert_eq!(raw_input_action(kind, candidate), None);
        }
    }
}
