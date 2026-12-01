//! Pure state machine for pointer-driven drag gestures (press, threshold
//! promotion, tracking, release, and abort).
//!
//! ```rust
//! use dioxus_dnd::core::{
//!     transition, GestureEffect, GestureEvent, GesturePhase, Point, PointerId,
//! };
//!
//! let mut phase = GesturePhase::Idle;
//! let (next, fx) = transition(
//!     phase,
//!     GestureEvent::Down { at: Point::new(10.0, 10.0), pointer_id: PointerId(1) },
//!     8.0,
//! );
//! phase = next;
//! assert_eq!(fx, GestureEffect::None);
//!
//! let (next, fx) = transition(
//!     phase,
//!     GestureEvent::Move { at: Point::new(30.0, 10.0), pointer_id: PointerId(1) },
//!     8.0,
//! );
//! assert!(matches!(fx, GestureEffect::Begin { .. }));
//! # let _ = next;
//! ```

use super::types::{Point, PointerId};

/// Where a pointer gesture currently stands.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum GesturePhase {
    /// No interaction in progress.
    #[default]
    Idle,
    /// Pointer is down on a draggable but hasn't traveled past the
    /// threshold - could still resolve as a tap.
    Pressed {
        /// Where the press started (client coordinates).
        origin: Point,
        /// The pointer that owns this gesture.
        pointer_id: PointerId,
    },
    /// An active drag.
    Dragging {
        /// Where the press started.
        origin: Point,
        /// The pointer that owns this gesture.
        pointer_id: PointerId,
    },
}

/// Input event for [`transition`] and [`transition_with`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum GestureEvent {
    /// Pointer pressed.
    Down { at: Point, pointer_id: PointerId },
    /// Pointer moved.
    Move { at: Point, pointer_id: PointerId },
    /// Pointer released.
    Up { at: Point, pointer_id: PointerId },
    /// Hold timer elapsed: promotes a matching [`GesturePhase::Pressed`] to a
    /// drag; inert in all other phases.
    Hold { pointer_id: PointerId },
    /// The platform cancelled the gesture (`pointercancel`).
    Cancel,
}

/// How a [`GesturePhase::Pressed`] gesture promotes to a drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Promotion {
    /// Any travel past the threshold promotes (mouse, pen, `touch-action: none`).
    #[default]
    Distance,
    /// Promotes on [`GestureEvent::Hold`] or sideways travel (`|dx| > |dy|`);
    /// vertical or diagonal travel returns to `Idle` for native scroll.
    HoldOrSideways,
}

/// What the caller should do after a transition.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum GestureEffect {
    /// Nothing - including events from foreign pointer ids, which the
    /// machine deliberately ignores.
    #[default]
    None,
    /// The threshold was crossed: begin the drag. `origin` is where the
    /// press started (use it for the grab offset), `at` is the current
    /// pointer position.
    Begin { origin: Point, at: Point },
    /// An active drag moved: track the pointer and update hover.
    Track { at: Point },
    /// An active drag released: attempt the drop at `at`.
    Drop { at: Point },
    /// The press resolved as a tap (released before the threshold).
    Tap,
    /// An active drag was aborted: clean up drag state.
    Abort,
}

/// Pure transition under [`Promotion::Distance`]; `threshold` is travel
/// distance in CSS px (shorter releases yield [`GestureEffect::Tap`]).
#[must_use]
pub fn transition(
    phase: GesturePhase,
    event: GestureEvent,
    threshold: f64,
) -> (GesturePhase, GestureEffect) {
    transition_with(phase, event, threshold, Promotion::Distance)
}

/// Pure transition under an explicit [`Promotion`] policy (applies only
/// while [`GesturePhase::Pressed`]).
#[must_use]
pub fn transition_with(
    phase: GesturePhase,
    event: GestureEvent,
    threshold: f64,
    promotion: Promotion,
) -> (GesturePhase, GestureEffect) {
    use GestureEffect as Fx;
    use GesturePhase as P;

    match (phase, event) {
        // --- starting -----------------------------------------------------
        (P::Idle, GestureEvent::Down { at, pointer_id }) => (
            P::Pressed {
                origin: at,
                pointer_id,
            },
            Fx::None,
        ),
        // A second pointer pressing mid-gesture doesn't steal it.
        (p @ (P::Pressed { .. } | P::Dragging { .. }), GestureEvent::Down { .. }) => (p, Fx::None),

        // --- pressed: promote, tap, or wait --------------------------------
        (
            P::Pressed { origin, pointer_id },
            GestureEvent::Move {
                at,
                pointer_id: pid,
            },
        ) if pid == pointer_id => {
            let d = at - origin;
            let dist = origin.distance_to(at);
            if dist >= threshold {
                match promotion {
                    Promotion::Distance => {
                        (P::Dragging { origin, pointer_id }, Fx::Begin { origin, at })
                    }
                    Promotion::HoldOrSideways if dist == 0.0 => {
                        (P::Pressed { origin, pointer_id }, Fx::None)
                    }
                    Promotion::HoldOrSideways if d.x.abs() > d.y.abs() => {
                        (P::Dragging { origin, pointer_id }, Fx::Begin { origin, at })
                    }
                    // Vertical/diagonal travel yields to native scroll (later pointercancel hits Idle).
                    Promotion::HoldOrSideways => (P::Idle, Fx::None),
                }
            } else {
                (P::Pressed { origin, pointer_id }, Fx::None)
            }
        }
        // Hold promotes regardless of policy; drag starts at press origin.
        (P::Pressed { origin, pointer_id }, GestureEvent::Hold { pointer_id: pid })
            if pid == pointer_id =>
        {
            (
                P::Dragging { origin, pointer_id },
                Fx::Begin { origin, at: origin },
            )
        }
        (
            P::Pressed { pointer_id, .. },
            GestureEvent::Up {
                pointer_id: pid, ..
            },
        ) if pid == pointer_id => (P::Idle, Fx::Tap),

        // --- dragging: track, drop ----------------------------------------
        (
            P::Dragging { origin, pointer_id },
            GestureEvent::Move {
                at,
                pointer_id: pid,
            },
        ) if pid == pointer_id => (P::Dragging { origin, pointer_id }, Fx::Track { at }),
        (
            P::Dragging { pointer_id, .. },
            GestureEvent::Up {
                at,
                pointer_id: pid,
            },
        ) if pid == pointer_id => (P::Idle, Fx::Drop { at }),

        // --- cancellation ---------------------------------------------------
        (P::Dragging { .. }, GestureEvent::Cancel) => (P::Idle, Fx::Abort),
        (P::Pressed { .. }, GestureEvent::Cancel) => (P::Idle, Fx::None),
        (P::Idle, GestureEvent::Cancel) => (P::Idle, Fx::None),

        // --- everything else is deliberately inert -------------------------
        (p, _) => (p, Fx::None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: f64 = 8.0;

    fn down(x: f64, y: f64, pid: i32) -> GestureEvent {
        GestureEvent::Down {
            at: Point::new(x, y),
            pointer_id: PointerId(pid),
        }
    }
    fn mv(x: f64, y: f64, pid: i32) -> GestureEvent {
        GestureEvent::Move {
            at: Point::new(x, y),
            pointer_id: PointerId(pid),
        }
    }
    fn up(x: f64, y: f64, pid: i32) -> GestureEvent {
        GestureEvent::Up {
            at: Point::new(x, y),
            pointer_id: PointerId(pid),
        }
    }

    #[test]
    fn full_drag_lifecycle() {
        let (p, fx) = transition(GesturePhase::Idle, down(0.0, 0.0, 1), T);
        assert_eq!(fx, GestureEffect::None);

        let (p, fx) = transition(p, mv(3.0, 3.0, 1), T);
        assert!(matches!(p, GesturePhase::Pressed { .. }));
        assert_eq!(fx, GestureEffect::None);

        let (p, fx) = transition(p, mv(10.0, 0.0, 1), T);
        assert_eq!(
            fx,
            GestureEffect::Begin {
                origin: Point::new(0.0, 0.0),
                at: Point::new(10.0, 0.0)
            }
        );

        let (p, fx) = transition(p, mv(20.0, 5.0, 1), T);
        assert_eq!(
            fx,
            GestureEffect::Track {
                at: Point::new(20.0, 5.0)
            }
        );

        let (p, fx) = transition(p, up(20.0, 5.0, 1), T);
        assert_eq!(p, GesturePhase::Idle);
        assert_eq!(
            fx,
            GestureEffect::Drop {
                at: Point::new(20.0, 5.0)
            }
        );
    }

    #[test]
    fn release_before_threshold_is_a_tap() {
        let (p, _) = transition(GesturePhase::Idle, down(0.0, 0.0, 1), T);
        let (p, fx) = transition(p, up(2.0, 2.0, 1), T);
        assert_eq!(p, GesturePhase::Idle);
        assert_eq!(fx, GestureEffect::Tap);
    }

    #[test]
    fn foreign_pointer_ids_are_ignored() {
        let (p, _) = transition(GesturePhase::Idle, down(0.0, 0.0, 1), T);
        let (p, fx) = transition(p, mv(100.0, 100.0, 2), T);
        assert!(matches!(p, GesturePhase::Pressed { .. }));
        assert_eq!(fx, GestureEffect::None);
        let (p, fx) = transition(p, up(100.0, 100.0, 2), T);
        assert!(matches!(p, GesturePhase::Pressed { .. }));
        assert_eq!(fx, GestureEffect::None);
        let (p, fx) = transition(p, down(50.0, 50.0, 2), T);
        assert!(matches!(
            p,
            GesturePhase::Pressed {
                pointer_id: PointerId(1),
                ..
            }
        ));
        assert_eq!(fx, GestureEffect::None);
    }

    #[test]
    fn cancel_paths() {
        let (p, _) = transition(GesturePhase::Idle, down(0.0, 0.0, 1), T);
        let (p, _) = transition(p, mv(20.0, 0.0, 1), T);
        let (p, fx) = transition(p, GestureEvent::Cancel, T);
        assert_eq!((p, fx), (GesturePhase::Idle, GestureEffect::Abort));
        let (p, _) = transition(GesturePhase::Idle, down(0.0, 0.0, 1), T);
        let (p, fx) = transition(p, GestureEvent::Cancel, T);
        assert_eq!((p, fx), (GesturePhase::Idle, GestureEffect::None));
    }

    #[test]
    fn stray_events_while_idle_are_inert() {
        for ev in [mv(9.0, 9.0, 1), up(9.0, 9.0, 1)] {
            let (p, fx) = transition(GesturePhase::Idle, ev, T);
            assert_eq!((p, fx), (GesturePhase::Idle, GestureEffect::None));
        }
    }

    #[test]
    fn exact_threshold_promotes() {
        let (p, _) = transition(GesturePhase::Idle, down(0.0, 0.0, 1), T);
        let (_, fx) = transition(p, mv(8.0, 0.0, 1), T);
        assert!(matches!(fx, GestureEffect::Begin { .. }));
    }

    fn hold(pid: i32) -> GestureEvent {
        GestureEvent::Hold {
            pointer_id: PointerId(pid),
        }
    }

    fn step_auto(p: GesturePhase, ev: GestureEvent) -> (GesturePhase, GestureEffect) {
        transition_with(p, ev, T, Promotion::HoldOrSideways)
    }

    #[test]
    fn hold_promotes_at_the_press_origin() {
        let (p, _) = step_auto(GesturePhase::Idle, down(5.0, 5.0, 1));
        let (p, fx) = step_auto(p, hold(1));
        assert!(matches!(p, GesturePhase::Dragging { .. }));
        assert_eq!(
            fx,
            GestureEffect::Begin {
                origin: Point::new(5.0, 5.0),
                at: Point::new(5.0, 5.0)
            }
        );
        let (_, fx) = step_auto(p, mv(5.0, 40.0, 1));
        assert_eq!(
            fx,
            GestureEffect::Track {
                at: Point::new(5.0, 40.0)
            }
        );
    }

    #[test]
    fn stale_or_foreign_hold_is_inert() {
        let (p, _) = step_auto(GesturePhase::Idle, down(0.0, 0.0, 1));
        let (p2, fx) = step_auto(p, hold(2));
        assert_eq!((p2, fx), (p, GestureEffect::None));
        let (p, fx) = step_auto(GesturePhase::Idle, hold(1));
        assert_eq!((p, fx), (GesturePhase::Idle, GestureEffect::None));
        let (p, _) = step_auto(GesturePhase::Idle, down(0.0, 0.0, 1));
        let (p, _) = step_auto(p, hold(1));
        let (p2, fx) = step_auto(p, hold(1));
        assert_eq!((p2, fx), (p, GestureEffect::None));
        let (p, _) = transition(GesturePhase::Idle, down(0.0, 0.0, 1), T);
        let (_, fx) = transition(p, hold(1), T);
        assert!(matches!(fx, GestureEffect::Begin { .. }));
    }

    #[test]
    fn sideways_pull_promotes_under_auto() {
        let (p, _) = step_auto(GesturePhase::Idle, down(0.0, 0.0, 1));
        let (_, fx) = step_auto(p, mv(9.0, 4.0, 1));
        assert_eq!(
            fx,
            GestureEffect::Begin {
                origin: Point::new(0.0, 0.0),
                at: Point::new(9.0, 4.0)
            }
        );
    }

    #[test]
    fn vertical_pull_yields_to_scroll_under_auto() {
        let (p, _) = step_auto(GesturePhase::Idle, down(0.0, 0.0, 1));
        let (p, fx) = step_auto(p, mv(1.0, 5.0, 1));
        assert!(matches!(p, GesturePhase::Pressed { .. }));
        assert_eq!(fx, GestureEffect::None);
        let (p, fx) = step_auto(p, mv(2.0, 12.0, 1));
        assert_eq!((p, fx), (GesturePhase::Idle, GestureEffect::None));
        let (p, _) = step_auto(GesturePhase::Idle, down(0.0, 0.0, 1));
        let (p, fx) = step_auto(p, mv(10.0, 10.0, 1));
        assert_eq!((p, fx), (GesturePhase::Idle, GestureEffect::None));
    }

    #[test]
    fn distance_policy_promotes_vertical_pulls_unchanged() {
        let (p, _) = transition(GesturePhase::Idle, down(0.0, 0.0, 1), T);
        let (_, fx) = transition(p, mv(0.0, 12.0, 1), T);
        assert!(matches!(fx, GestureEffect::Begin { .. }));
    }

    #[test]
    fn hold_or_sideways_ignores_zero_distance_move_when_threshold_is_zero() {
        let (p, _) = transition_with(
            GesturePhase::Idle,
            down(10.0, 10.0, 1),
            0.0,
            Promotion::HoldOrSideways,
        );
        let (p, fx) = transition_with(p, mv(10.0, 10.0, 1), 0.0, Promotion::HoldOrSideways);
        assert!(matches!(
            p,
            GesturePhase::Pressed {
                pointer_id: PointerId(1),
                ..
            }
        ));
        assert_eq!(fx, GestureEffect::None);
    }
}
