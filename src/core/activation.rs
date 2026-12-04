//! Reusable activation policy for pointer and keyboard drag sources.

use std::time::Duration;

use super::collision::sanitize_non_negative;

/// Default pointer travel threshold in CSS pixels before a press becomes a drag.
pub(crate) const DEFAULT_DRAG_THRESHOLD_PX: f64 = 8.0;

/// Status of pointer travel relative to any configured delay constraints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DelayTolerance {
    NoDelay,
    WithinTolerance,
    Exceeded,
}

/// Sanitized delay timer and movement tolerance for one delay alternative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DelaySpec {
    pub(crate) duration: Duration,
    pub(crate) tolerance: f64,
}

/// A condition that promotes a pointer press into a drag.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ActivationConstraint {
    /// Promote after travelling this many CSS pixels.
    Distance(f64),
    /// Promote after a delay, provided movement stays inside `tolerance` CSS pixels.
    Delay { duration: Duration, tolerance: f64 },
    /// Promote when any contained constraint succeeds.
    Either(Vec<ActivationConstraint>),
}

impl Default for ActivationConstraint {
    fn default() -> Self {
        Self::Distance(DEFAULT_DRAG_THRESHOLD_PX)
    }
}

impl ActivationConstraint {
    #[must_use]
    pub const fn distance_px(distance: f64) -> Self {
        Self::Distance(distance)
    }

    #[must_use]
    pub const fn delay_for(duration: Duration, tolerance: f64) -> Self {
        Self::Delay {
            duration,
            tolerance,
        }
    }

    fn collect_delay_specs(&self, delays: &mut Vec<DelaySpec>) {
        match self {
            Self::Delay {
                duration,
                tolerance,
            } => delays.push(DelaySpec {
                duration: *duration,
                tolerance: sanitize_non_negative(*tolerance),
            }),
            Self::Either(items) => {
                for item in items {
                    item.collect_delay_specs(delays);
                }
            }
            Self::Distance(_) => {}
        }
    }

    pub(crate) fn delay_specs(&self) -> Vec<DelaySpec> {
        let mut delays = Vec::new();
        self.collect_delay_specs(&mut delays);
        delays
    }

    /// Smallest configured distance threshold, when one exists.
    #[must_use]
    pub fn min_distance(&self) -> Option<f64> {
        match self {
            Self::Distance(distance) => distance
                .is_finite()
                .then(|| sanitize_non_negative(*distance)),
            Self::Either(items) => items
                .iter()
                .filter_map(Self::min_distance)
                .min_by(f64::total_cmp),
            Self::Delay { .. } => None,
        }
    }

    /// Shortest configured delay and its movement tolerance.
    #[must_use]
    pub fn min_delay(&self) -> Option<(Duration, f64)> {
        match self {
            Self::Delay {
                duration,
                tolerance,
            } => Some((*duration, sanitize_non_negative(*tolerance))),
            Self::Either(items) => items
                .iter()
                .filter_map(Self::min_delay)
                .min_by_key(|(duration, _)| *duration),
            Self::Distance(_) => None,
        }
    }

    /// Whether no built-in event can promote this constraint (e.g. an empty `Either` or non-finite distance).
    #[must_use]
    pub fn is_unpromotable(&self) -> bool {
        match self {
            Self::Either(items) => items.iter().all(Self::is_unpromotable),
            Self::Distance(d) => !d.is_finite(),
            Self::Delay { .. } => false,
        }
    }

    pub(crate) fn delay_tolerance_status(&self, distance: f64) -> DelayTolerance {
        match self {
            Self::Delay { tolerance, .. } => {
                let tolerance = sanitize_non_negative(*tolerance);
                if !distance.is_finite() || distance > tolerance {
                    DelayTolerance::Exceeded
                } else {
                    DelayTolerance::WithinTolerance
                }
            }
            Self::Either(items) => {
                let mut has_delay = false;
                for item in items {
                    match item.delay_tolerance_status(distance) {
                        DelayTolerance::NoDelay => {}
                        DelayTolerance::WithinTolerance => {
                            return DelayTolerance::WithinTolerance;
                        }
                        DelayTolerance::Exceeded => has_delay = true,
                    }
                }
                if has_delay {
                    DelayTolerance::Exceeded
                } else {
                    DelayTolerance::NoDelay
                }
            }
            Self::Distance(_) => DelayTolerance::NoDelay,
        }
    }

    /// Whether a movement delta exceeded a delay constraint's tolerance.
    #[must_use]
    pub fn exceeded_delay_tolerance(&self, dx: f64, dy: f64) -> bool {
        self.delay_tolerance_status(dx.hypot(dy)) == DelayTolerance::Exceeded
    }
}

/// Complete activation policy for a draggable source.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ActivationPolicy {
    /// The whole draggable surface activates the drag under `constraint`.
    Surface(ActivationConstraint),
    /// Only a nested [`crate::core::DragHandle`] activates the drag under `constraint`.
    Handle(ActivationConstraint),
    /// No built-in pointer or keyboard input activates the drag; custom code
    /// starts drags through [`crate::core::DndContext`].
    Manual,
}

impl Default for ActivationPolicy {
    fn default() -> Self {
        Self::Surface(ActivationConstraint::default())
    }
}

impl ActivationPolicy {
    #[must_use]
    pub fn surface(constraint: ActivationConstraint) -> Self {
        Self::Surface(constraint)
    }

    #[must_use]
    pub fn handle(constraint: ActivationConstraint) -> Self {
        Self::Handle(constraint)
    }

    #[must_use]
    pub const fn manual() -> Self {
        Self::Manual
    }

    /// Surface activation after travelling `distance` CSS pixels.
    #[must_use]
    pub const fn distance(distance: f64) -> Self {
        Self::Surface(ActivationConstraint::Distance(distance))
    }

    /// Surface activation after holding for `duration` within `tolerance` CSS pixels.
    #[must_use]
    pub const fn delay(duration: Duration, tolerance: f64) -> Self {
        Self::Surface(ActivationConstraint::Delay {
            duration,
            tolerance,
        })
    }

    #[must_use]
    pub fn constraint(&self) -> Option<&ActivationConstraint> {
        match self {
            Self::Surface(c) | Self::Handle(c) => Some(c),
            Self::Manual => None,
        }
    }

    #[must_use]
    pub fn is_manual(&self) -> bool {
        match self {
            Self::Manual => true,
            Self::Surface(c) | Self::Handle(c) => c.is_unpromotable(),
        }
    }

    #[must_use]
    pub const fn uses_handle(&self) -> bool {
        matches!(self, Self::Handle(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn either_exposes_earliest_distance_and_delay() {
        let policy = ActivationConstraint::Either(vec![
            ActivationConstraint::Distance(12.0),
            ActivationConstraint::Delay {
                duration: Duration::from_millis(300),
                tolerance: 5.0,
            },
            ActivationConstraint::Distance(7.0),
            ActivationConstraint::Delay {
                duration: Duration::from_millis(180),
                tolerance: 3.0,
            },
        ]);

        assert_eq!(policy.min_distance(), Some(7.0));
        assert_eq!(policy.min_delay(), Some((Duration::from_millis(180), 3.0)));
        assert!(!policy.exceeded_delay_tolerance(4.0, 0.0));
        assert!(policy.exceeded_delay_tolerance(6.0, 0.0));
        assert_eq!(
            policy.delay_specs(),
            vec![
                DelaySpec {
                    duration: Duration::from_millis(300),
                    tolerance: 5.0,
                },
                DelaySpec {
                    duration: Duration::from_millis(180),
                    tolerance: 3.0,
                },
            ],
            "nested delay alternatives retain their independent clocks and tolerances"
        );
    }

    #[test]
    fn empty_disjunctions_are_unpromotable() {
        assert!(ActivationConstraint::Either(Vec::new()).is_unpromotable());
        assert!(ActivationPolicy::surface(ActivationConstraint::Either(Vec::new())).is_manual());
        assert!(ActivationPolicy::manual().is_manual());
    }

    #[test]
    fn nan_distance_and_tolerance_are_sanitized() {
        assert_eq!(
            ActivationConstraint::Distance(f64::NAN).min_distance(),
            None
        );
        assert_eq!(
            ActivationConstraint::Distance(f64::INFINITY).min_distance(),
            None
        );
        for bad_tolerance in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -4.0] {
            let delay = ActivationConstraint::Delay {
                duration: Duration::from_millis(200),
                tolerance: bad_tolerance,
            };
            assert_eq!(delay.min_delay(), Some((Duration::from_millis(200), 0.0)));
            assert_eq!(
                delay.delay_tolerance_status(0.0),
                DelayTolerance::WithinTolerance
            );
            assert_eq!(delay.delay_tolerance_status(0.5), DelayTolerance::Exceeded);
            assert!(!delay.exceeded_delay_tolerance(0.0, 0.0));
            assert!(delay.exceeded_delay_tolerance(0.5, 0.0));
            assert!(delay.exceeded_delay_tolerance(f64::NAN, 0.0));
        }
        assert_eq!(
            ActivationConstraint::Distance(8.0).delay_tolerance_status(100.0),
            DelayTolerance::NoDelay
        );
    }

    #[test]
    fn non_finite_distances_are_unpromotable() {
        assert!(ActivationConstraint::Distance(f64::NAN).is_unpromotable());
        assert!(ActivationConstraint::Distance(f64::INFINITY).is_unpromotable());
        assert!(ActivationConstraint::Distance(f64::NEG_INFINITY).is_unpromotable());
        assert!(ActivationPolicy::distance(f64::NAN).is_manual());
        assert!(ActivationPolicy::distance(f64::INFINITY).is_manual());
        assert!(ActivationConstraint::Either(vec![
            ActivationConstraint::Distance(f64::NAN),
            ActivationConstraint::Distance(f64::INFINITY),
        ])
        .is_unpromotable());
        assert!(!ActivationConstraint::Distance(0.0).is_unpromotable());
        assert!(!ActivationConstraint::Distance(8.0).is_unpromotable());
    }
}
