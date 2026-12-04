//! Portable Tao release and polled pointer legs shared by explicit platform
//! policies (Wayland never enters these legs).

use crate::core::access::TryAccess;
use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_desktop::tao::event::{ElementState, Event, MouseButton, WindowEvent};
use dioxus_desktop::{use_wry_event_handler, window};

use crate::core::world::WorldDragToken;
use crate::core::{DndContext, GlobalPoint, JoinedWindow, Point, ScaleFactor};

use super::super::bridge::{
    bridged, bridged_subscribed, current_bridged_generation, current_generation,
    subscribed_generation,
};
use super::{cursor_position_global, normalize_window_cursor, GlobalCapability};

/// Gate inputs deciding whether an async polling run still owns the active drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PollerGate {
    pub(super) expected: WorldDragToken,
    pub(super) current: Option<WorldDragToken>,
    pub(super) bridge_active: bool,
    pub(super) owns_origin: bool,
    pub(super) capability_available: bool,
    pub(super) geometry_live: bool,
}

impl PollerGate {
    pub(super) fn is_current(self) -> bool {
        self.current == Some(self.expected)
            && self.bridge_active
            && self.owns_origin
            && self.capability_available
            && self.geometry_live
    }
}

/// Whether foreign `CursorEntered` proves the mouse button has been released.
/// Safe on X11; unsafe on macOS where AppKit tracking rects fire mid-drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ForeignEnterPolicy {
    Deliver,
    Ignore,
}

/// Which windows may complete a release event for the active drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReleaseScope {
    AnyWindow,
    ForeignOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReleaseWindow {
    OriginInsideViewport,
    OriginOutsideViewport,
    Foreign,
}

fn mouse_release_should_deliver(owns_generation: bool, location: ReleaseWindow) -> bool {
    owns_generation && location != ReleaseWindow::OriginInsideViewport
}

fn foreign_enter_should_deliver(owns_generation: bool, policy: ForeignEnterPolicy) -> bool {
    owns_generation && policy == ForeignEnterPolicy::Deliver
}

/// One sample returned by a platform pointer sampler (macOS `NSEvent` or X11 `query_pointer`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PointerSample {
    pub(super) global: GlobalPoint,
    pub(super) primary_pressed: bool,
    pub(super) modifiers: Option<Modifiers>,
}

/// Outcome of polling a platform pointer sampler.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum SampleOutcome {
    Sample(PointerSample),
    /// Transient miss or congested worker; retry on the next tick.
    Busy,
    /// Sampler backend is permanently gone; stop polling.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Disconnected,
}

/// Decision for one polled pointer tick given prior button-press proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PolledReleaseAction {
    Wait,
    ObservePressed,
    Release,
    IgnoreInOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OriginBounds {
    Inside,
    Outside,
}

fn polled_release_action(
    pressed_generation: Option<WorldDragToken>,
    current_generation: WorldDragToken,
    primary_pressed: bool,
    bounds: OriginBounds,
) -> PolledReleaseAction {
    if primary_pressed {
        PolledReleaseAction::ObservePressed
    } else if pressed_generation == Some(current_generation) {
        match bounds {
            OriginBounds::Outside => PolledReleaseAction::Release,
            OriginBounds::Inside => PolledReleaseAction::IgnoreInOrigin,
        }
    } else {
        PolledReleaseAction::Wait
    }
}

pub(super) fn poller_owns_generation<T: Clone + 'static>(
    joined: JoinedWindow<T>,
    ctx: &DndContext<T>,
    capability: Signal<GlobalCapability>,
    expected: WorldDragToken,
) -> bool {
    PollerGate {
        expected,
        current: current_generation(joined),
        bridge_active: bridged(joined, ctx),
        owns_origin: joined.world.origin_window_peek() == Some(joined.key),
        capability_available: capability
            .try_peek()
            .while_alive()
            .is_some_and(|c| c.available()),
        geometry_live: joined.geometry.live_peek(),
    }
    .is_current()
        && joined.world.is_drag_generation(expected)
}

/// Shared origin-side polled pointer leg used by macOS (`NSEvent`) and X11
/// (`x11rb`). Re-validates the captured generation after every await and keeps
/// press proof in an `Rc<Cell<_>>` so reactive restarts preserve it for the
/// same generation without triggering extra renders.
pub(super) fn use_polled_pointer_leg<T, S, MakeSampler, Fut>(
    joined: JoinedWindow<T>,
    ctx: DndContext<T>,
    capability: Signal<GlobalCapability>,
    leg_name: &'static str,
    mut make_sampler: MakeSampler,
    mut sample: impl FnMut(&S) -> Fut + Copy + 'static,
) where
    T: Clone + PartialEq + 'static,
    S: 'static,
    MakeSampler: FnMut() -> S + 'static,
    Fut: Future<Output = SampleOutcome> + 'static,
{
    let pressed_generation = use_hook(|| Rc::new(Cell::new(None::<WorldDragToken>)));

    let _observer = use_resource(move || {
        let capability_available = capability().available();
        let bridge_active = bridged_subscribed(joined, &ctx);
        let owns_origin = joined.world.origin_window() == Some(joined.key);
        let geometry_live = joined.geometry.live();
        let generation = subscribed_generation(joined);
        let should_watch = generation.is_some_and(|expected| {
            PollerGate {
                expected,
                current: current_generation(joined),
                bridge_active,
                owns_origin,
                capability_available,
                geometry_live,
            }
            .is_current()
                && joined.world.is_drag_generation(expected)
        });
        let active = generation
            .filter(|_| should_watch)
            .map(|generation| (make_sampler(), generation));
        let pressed_generation = Rc::clone(&pressed_generation);
        async move {
            let Some((sampler, generation)) = active else {
                return;
            };
            let mut first_sample = true;
            let mut last_tracked: Option<GlobalPoint> = None;
            loop {
                if !poller_owns_generation(joined, &ctx, capability, generation) {
                    break;
                }
                if first_sample {
                    first_sample = false;
                } else {
                    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                }
                if !poller_owns_generation(joined, &ctx, capability, generation) {
                    break;
                }
                let sample = match sample(&sampler).await {
                    SampleOutcome::Sample(sample) => sample,
                    SampleOutcome::Busy => continue,
                    SampleOutcome::Disconnected => break,
                };
                if !poller_owns_generation(joined, &ctx, capability, generation) {
                    break;
                }
                if let Some(mods) = sample.modifiers {
                    joined.world.update_modifiers(mods);
                }
                let pressed_now = pressed_generation.get();
                let outside_origin = !joined.geometry.contains_global(sample.global);
                if !outside_origin {
                    last_tracked = None;
                }
                let bounds = if outside_origin {
                    OriginBounds::Outside
                } else {
                    OriginBounds::Inside
                };
                match polled_release_action(pressed_now, generation, sample.primary_pressed, bounds)
                {
                    PolledReleaseAction::Wait => {
                        if outside_origin
                            && last_tracked != Some(sample.global)
                            && poller_owns_generation(joined, &ctx, capability, generation)
                        {
                            last_tracked = Some(sample.global);
                            joined.world.track_global(sample.global);
                        }
                    }
                    PolledReleaseAction::ObservePressed => {
                        if pressed_now != Some(generation) {
                            // Stored outside the task so reactive restarts keep press proof for this generation only.
                            pressed_generation.set(Some(generation));
                            tracing::debug!(
                                leg = leg_name,
                                event = "press-observed",
                                ?generation,
                                "bridge leg engaged"
                            );
                        }
                        if outside_origin
                            && last_tracked != Some(sample.global)
                            && poller_owns_generation(joined, &ctx, capability, generation)
                        {
                            last_tracked = Some(sample.global);
                            joined.world.track_global(sample.global);
                        }
                    }
                    PolledReleaseAction::IgnoreInOrigin => {
                        // In-viewport release: let DOM `onpointerup` own delivery.
                        pressed_generation.set(None);
                        break;
                    }
                    PolledReleaseAction::Release => {
                        tracing::debug!(
                            leg = leg_name,
                            event = "release",
                            ?generation,
                            "bridge leg engaged"
                        );
                        // Clear before drop delivery so a synchronous replacement drag's proof is not erased.
                        pressed_generation.set(None);
                        if !joined.geometry.contains_global(sample.global)
                            && poller_owns_generation(joined, &ctx, capability, generation)
                        {
                            let _ = joined.world.drop_at_global(sample.global);
                        }
                        break;
                    }
                }
            }
        }
    });
}

fn release_owns_generation<T: Clone + 'static>(
    joined: JoinedWindow<T>,
    ctx: &DndContext<T>,
    capability: Signal<GlobalCapability>,
    expected: WorldDragToken,
    scope: ReleaseScope,
) -> bool {
    let origin = joined.world.origin_window_peek();
    let scope_ok = match scope {
        ReleaseScope::AnyWindow => origin.is_some(),
        ReleaseScope::ForeignOnly => origin.is_some_and(|origin| origin != joined.key),
    };
    current_bridged_generation(joined, ctx) == Some(expected)
        && capability
            .try_peek()
            .while_alive()
            .is_some_and(|c| c.available())
        && joined.geometry.live_peek()
        && joined.world.record(joined.key).is_some()
        && scope_ok
}

/// Tao release leg: handles out-of-viewport origin releases (e.g. X11
/// implicit grab) and foreign-window cursor activity proving the button is up.
pub(super) fn use_release_leg<T: Clone + PartialEq + 'static>(
    joined: JoinedWindow<T>,
    ctx: DndContext<T>,
    capability: Signal<GlobalCapability>,
    foreign_enter: ForeignEnterPolicy,
) {
    let desktop = window();
    use_wry_event_handler(move |event, _| {
        let Some(generation) = current_bridged_generation(joined, &ctx) else {
            return;
        };
        if !capability
            .try_peek()
            .while_alive()
            .is_some_and(|c| c.available())
            || !joined.geometry.live_peek()
        {
            return;
        }
        let Event::WindowEvent { event, .. } = event else {
            return;
        };
        match event {
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                let Some(global) = cursor_position_global(&desktop) else {
                    return;
                };
                // Yield in-viewport origin releases to DOM `onpointerup`.
                let owns = release_owns_generation(
                    joined,
                    &ctx,
                    capability,
                    generation,
                    ReleaseScope::AnyWindow,
                );
                let location = if joined.world.origin_window_peek() != Some(joined.key) {
                    ReleaseWindow::Foreign
                } else if joined.geometry.contains_global(global) {
                    ReleaseWindow::OriginInsideViewport
                } else {
                    ReleaseWindow::OriginOutsideViewport
                };
                if mouse_release_should_deliver(owns, location) {
                    tracing::debug!(
                        leg = "release",
                        event = "mouse-up",
                        ?generation,
                        "bridge leg engaged"
                    );
                    let _ = joined.world.drop_at_global(global);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if !release_owns_generation(
                    joined,
                    &ctx,
                    capability,
                    generation,
                    ReleaseScope::ForeignOnly,
                ) {
                    return;
                }
                let local = normalize_window_cursor(
                    Point::new(position.x, position.y),
                    ScaleFactor::new(desktop.scale_factor()),
                );
                if let Some(global) = joined.geometry.physical_to_global(local) {
                    if release_owns_generation(
                        joined,
                        &ctx,
                        capability,
                        generation,
                        ReleaseScope::ForeignOnly,
                    ) {
                        tracing::debug!(
                            leg = "release",
                            event = "foreign-move",
                            ?generation,
                            "bridge leg engaged"
                        );
                        let _ = joined.world.drop_at_global(global);
                    }
                }
            }
            WindowEvent::CursorEntered { .. } => {
                if foreign_enter == ForeignEnterPolicy::Ignore {
                    return;
                }
                let Some(global) = cursor_position_global(&desktop) else {
                    return;
                };
                let owns = release_owns_generation(
                    joined,
                    &ctx,
                    capability,
                    generation,
                    ReleaseScope::ForeignOnly,
                );
                if foreign_enter_should_deliver(owns, foreign_enter) {
                    tracing::debug!(
                        leg = "release",
                        event = "foreign-enter",
                        ?generation,
                        "bridge leg engaged"
                    );
                    let _ = joined.world.drop_at_global(global);
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::world::WorldDragGeneration;
    use crate::core::DragSessionId;

    fn gate(expected: WorldDragToken, current: Option<WorldDragToken>) -> PollerGate {
        PollerGate {
            expected,
            current,
            bridge_active: true,
            owns_origin: true,
            capability_available: true,
            geometry_live: true,
        }
    }

    #[test]
    fn poller_run_is_bound_to_its_captured_generation() {
        let drag_n = WorldDragToken {
            world: WorldDragGeneration::from_raw(41),
            session: Some(DragSessionId::auto()),
        };
        let drag_n_plus_one = WorldDragToken {
            world: WorldDragGeneration::from_raw(42),
            session: Some(DragSessionId::auto()),
        };

        assert!(gate(drag_n, Some(drag_n)).is_current());
        assert!(!gate(drag_n, Some(drag_n_plus_one)).is_current());
        assert!(!gate(drag_n, None).is_current());

        let untracked_n = WorldDragToken {
            world: WorldDragGeneration::from_raw(50),
            session: None,
        };
        let untracked_n_plus_one = WorldDragToken {
            world: WorldDragGeneration::from_raw(51),
            session: None,
        };
        assert!(gate(untracked_n, Some(untracked_n)).is_current());
        assert!(!gate(untracked_n, Some(untracked_n_plus_one)).is_current());
    }

    #[test]
    fn poller_requires_every_ownership_gate() {
        let drag = WorldDragToken {
            world: WorldDragGeneration::from_raw(7),
            session: None,
        };
        for (bridge_active, owns_origin, capability_available, geometry_live) in [
            (false, true, true, true),
            (true, false, true, true),
            (true, true, false, true),
            (true, true, true, false),
        ] {
            let candidate = PollerGate {
                expected: drag,
                current: Some(drag),
                bridge_active,
                owns_origin,
                capability_available,
                geometry_live,
            };
            assert!(!candidate.is_current());
        }
    }

    #[test]
    fn polled_release_requires_same_generation_press_and_outside_origin() {
        let drag_n = WorldDragToken {
            world: WorldDragGeneration::from_raw(1),
            session: None,
        };
        let drag_n_plus_one = WorldDragToken {
            world: WorldDragGeneration::from_raw(2),
            session: None,
        };

        assert_eq!(
            polled_release_action(None, drag_n, false, OriginBounds::Outside),
            PolledReleaseAction::Wait
        );
        assert_eq!(
            polled_release_action(None, drag_n, true, OriginBounds::Inside),
            PolledReleaseAction::ObservePressed
        );
        assert_eq!(
            polled_release_action(Some(drag_n), drag_n, true, OriginBounds::Outside),
            PolledReleaseAction::ObservePressed
        );
        assert_eq!(
            polled_release_action(Some(drag_n), drag_n, false, OriginBounds::Outside),
            PolledReleaseAction::Release
        );
        assert_eq!(
            polled_release_action(Some(drag_n), drag_n, false, OriginBounds::Inside),
            PolledReleaseAction::IgnoreInOrigin
        );
        assert_eq!(
            polled_release_action(Some(drag_n), drag_n_plus_one, false, OriginBounds::Outside),
            PolledReleaseAction::Wait
        );
    }

    #[test]
    fn origin_mouse_release_skips_in_viewport_so_dom_owns_delivery() {
        // Inside the origin viewport, DOM `onpointerup` owns release delivery.
        assert!(!mouse_release_should_deliver(
            true,
            ReleaseWindow::OriginInsideViewport
        ));
        // Outside the origin viewport (e.g., X11 implicit grab), host delivers.
        assert!(mouse_release_should_deliver(
            true,
            ReleaseWindow::OriginOutsideViewport
        ));
        // Foreign window release delivers regardless of viewport containment.
        assert!(mouse_release_should_deliver(true, ReleaseWindow::Foreign));
        // Unowned generation never delivers.
        assert!(!mouse_release_should_deliver(
            false,
            ReleaseWindow::OriginOutsideViewport
        ));
        assert!(!mouse_release_should_deliver(false, ReleaseWindow::Foreign));
    }

    #[test]
    fn foreign_enter_policy_gates_cursor_entered_delivery() {
        assert!(foreign_enter_should_deliver(
            true,
            ForeignEnterPolicy::Deliver
        ));
        assert!(!foreign_enter_should_deliver(
            true,
            ForeignEnterPolicy::Ignore
        ));
        assert!(!foreign_enter_should_deliver(
            false,
            ForeignEnterPolicy::Deliver
        ));
    }
}
