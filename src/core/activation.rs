//! Reusable activation policy for pointer and keyboard drag sources.

use std::time::Duration;

/// Default pointer travel threshold in CSS pixels before a press becomes a drag.
pub(crate) const DEFAULT_DRAG_THRESHOLD_PX: f64 = 8.0;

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

fn sanitize_tolerance(tolerance: f64) -> f64 {
    if tolerance.is_nan() {
        0.0
    } else {
        tolerance.max(0.0)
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

    fn collect_delays(&self, delays: &mut Vec<(Duration, f64)>) {
        match self {
            Self::Delay {
                duration,
                tolerance,
            } => delays.push((*duration, sanitize_tolerance(*tolerance))),
            Self::Either(items) => {
                for item in items {
                    item.collect_delays(delays);
                }
            }
            Self::Distance(_) => {}
        }
    }

    pub(crate) fn delays(&self) -> Vec<(Duration, f64)> {
        let mut delays = Vec::new();
        self.collect_delays(&mut delays);
        delays
    }

    /// Smallest configured distance threshold, when one exists.
    #[must_use]
    pub fn distance(&self) -> Option<f64> {
        match self {
            Self::Distance(distance) => distance.is_finite().then(|| distance.max(0.0)),
            Self::Either(items) => items
                .iter()
                .filter_map(Self::distance)
                .min_by(f64::total_cmp),
            Self::Delay { .. } => None,
        }
    }

    /// Shortest configured delay and its movement tolerance.
    #[must_use]
    pub fn delay(&self) -> Option<(Duration, f64)> {
        match self {
            Self::Delay {
                duration,
                tolerance,
            } => Some((*duration, sanitize_tolerance(*tolerance))),
            Self::Either(items) => items
                .iter()
                .filter_map(Self::delay)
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

    fn delay_tolerance_status(&self, distance: f64) -> (bool, bool) {
        match self {
            Self::Delay { tolerance, .. } => {
                let tolerance = sanitize_tolerance(*tolerance);
                (true, !distance.is_finite() || distance > tolerance)
            }
            Self::Either(items) => {
                let mut has_delay = false;
                let mut all_exceeded = true;
                for item in items {
                    let (item_has_delay, item_exceeded) = item.delay_tolerance_status(distance);
                    if item_has_delay {
                        has_delay = true;
                        all_exceeded &= item_exceeded;
                        if !all_exceeded {
                            return (true, false);
                        }
                    }
                }
                (has_delay, has_delay && all_exceeded)
            }
            Self::Distance(_) => (false, false),
        }
    }

    /// Whether a movement delta exceeded a delay constraint's tolerance.
    #[must_use]
    pub fn exceeded_delay_tolerance(&self, dx: f64, dy: f64) -> bool {
        let distance = dx.hypot(dy);
        let (has_delay, all_exceeded) = self.delay_tolerance_status(distance);
        has_delay && all_exceeded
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

        assert_eq!(policy.distance(), Some(7.0));
        assert_eq!(policy.delay(), Some((Duration::from_millis(180), 3.0)));
        assert!(!policy.exceeded_delay_tolerance(4.0, 0.0));
        assert!(policy.exceeded_delay_tolerance(6.0, 0.0));
        assert_eq!(
            policy.delays(),
            vec![
                (Duration::from_millis(300), 5.0),
                (Duration::from_millis(180), 3.0),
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
        assert_eq!(ActivationConstraint::Distance(f64::NAN).distance(), None);
        assert_eq!(
            ActivationConstraint::Distance(f64::INFINITY).distance(),
            None
        );
        let delay = ActivationConstraint::Delay {
            duration: Duration::from_millis(200),
            tolerance: f64::NAN,
        };
        assert_eq!(delay.delay(), Some((Duration::from_millis(200), 0.0)));
        assert!(!delay.exceeded_delay_tolerance(0.0, 0.0));
        assert!(delay.exceeded_delay_tolerance(0.5, 0.0));
        assert!(delay.exceeded_delay_tolerance(f64::NAN, 0.0));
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
