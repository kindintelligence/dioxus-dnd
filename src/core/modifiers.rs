//! Composable `Point -> Point` drag position modifiers, applied in chain order.
//!
//! ```rust
//! use dioxus_dnd::core::{apply_modifiers, Axis, DragModifier, ModifierCtx, Point, Rect};
//!
//! let ctx = ModifierCtx::new()
//!     .with_container(Rect::new(0.0, 0.0, 400.0, 300.0))
//!     .with_element(Rect::new(0.0, 0.0, 40.0, 40.0));
//! let chain = [
//!     DragModifier::RestrictToAxis(Axis::Vertical),
//!     DragModifier::Snap { x: 8.0, y: 8.0 },
//!     DragModifier::KeepInside,
//! ];
//! let p = apply_modifiers(&chain, Point::new(123.0, 999.0), &ctx);
//! assert_eq!((p.x, p.y), (0.0, 260.0));
//! ```

use super::types::{clamp_axis, Axis, Point, Rect};

/// Geometry a modifier may need. Fields it doesn't need can stay `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct ModifierCtx {
    /// The container the element should stay inside (for [`DragModifier::KeepInside`]).
    pub container: Option<Rect>,
    /// The dragged element's size, positioned at the proposed point.
    pub element: Option<Rect>,
}

impl ModifierCtx {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            container: None,
            element: None,
        }
    }

    #[must_use]
    pub const fn with_container(mut self, container: Rect) -> Self {
        self.container = Some(container);
        self
    }

    #[must_use]
    pub const fn with_element(mut self, element: Rect) -> Self {
        self.element = Some(element);
        self
    }
}

/// A single constraint on a proposed drag position.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum DragModifier {
    /// Allow movement only along the given axis, zeroing the orthogonal coordinate.
    RestrictToAxis(Axis),
    /// Snap each axis to a grid step; a step `<= 0` leaves that axis alone.
    Snap { x: f64, y: f64 },
    /// Clamp element inside `container` (no-op if either rect is `None`;
    /// oversized elements pin to the container's origin on that axis).
    KeepInside,
}

impl DragModifier {
    /// Apply this modifier to a proposed top-left position.
    #[must_use]
    pub fn apply(self, p: Point, ctx: &ModifierCtx) -> Point {
        match self {
            DragModifier::RestrictToAxis(Axis::Horizontal) => Point::new(p.x, 0.0),
            DragModifier::RestrictToAxis(Axis::Vertical) => Point::new(0.0, p.y),
            DragModifier::Snap { x, y } => Point::new(snap(p.x, x), snap(p.y, y)),
            DragModifier::KeepInside => {
                let (Some(c), Some(e)) = (ctx.container, ctx.element) else {
                    return p;
                };
                Point::new(
                    clamp_axis(p.x, c.x, c.x + c.width - e.width),
                    clamp_axis(p.y, c.y, c.y + c.height - e.height),
                )
            }
        }
    }
}

/// Run a chain of modifiers in order over a proposed position.
#[must_use]
pub fn apply_modifiers(chain: &[DragModifier], mut p: Point, ctx: &ModifierCtx) -> Point {
    for m in chain {
        p = m.apply(p, ctx);
    }
    p
}

fn snap(v: f64, step: f64) -> f64 {
    if v.is_finite() && step.is_finite() && step > 0.0 {
        (v / step).round() * step
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_compose_in_order() {
        let ctx = ModifierCtx::new()
            .with_container(Rect::new(0.0, 0.0, 100.0, 100.0))
            .with_element(Rect::new(0.0, 0.0, 30.0, 30.0));
        let chain = [
            DragModifier::RestrictToAxis(Axis::Vertical),
            DragModifier::Snap { x: 0.0, y: 20.0 },
            DragModifier::KeepInside,
        ];
        let p = apply_modifiers(&chain, Point::new(55.0, 91.0), &ctx);
        assert_eq!((p.x, p.y), (0.0, 70.0));
    }

    #[test]
    fn keep_inside_pins_oversized_elements() {
        let ctx = ModifierCtx::new()
            .with_container(Rect::new(10.0, 10.0, 50.0, 50.0))
            .with_element(Rect::new(0.0, 0.0, 200.0, 20.0));
        let p = DragModifier::KeepInside.apply(Point::new(-40.0, 100.0), &ctx);
        assert_eq!((p.x, p.y), (10.0, 40.0));
    }

    #[test]
    fn keep_inside_without_rects_is_noop() {
        let p = DragModifier::KeepInside.apply(Point::new(7.0, 8.0), &ModifierCtx::default());
        assert_eq!((p.x, p.y), (7.0, 8.0));
    }

    #[test]
    fn non_finite_values_do_not_panic_or_produce_nan() {
        let nan_ctx = ModifierCtx::new()
            .with_container(Rect::new(f64::NAN, 0.0, 100.0, f64::INFINITY))
            .with_element(Rect::new(0.0, 0.0, 20.0, f64::INFINITY));
        let p = DragModifier::KeepInside.apply(Point::new(15.0, 25.0), &nan_ctx);
        assert_eq!(p, Point::new(15.0, 25.0));

        let snapped = DragModifier::Snap {
            x: f64::INFINITY,
            y: f64::NAN,
        }
        .apply(Point::new(15.0, 25.0), &ModifierCtx::default());
        assert_eq!(snapped, Point::new(15.0, 25.0));
    }
}
