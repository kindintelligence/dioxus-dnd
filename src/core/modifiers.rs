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

use std::fmt;

use super::types::{clamp_axis, Axis, Point, Rect, Size};

/// Geometry a modifier may need. Fields it doesn't need can stay `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct ModifierCtx {
    /// The container the element should stay inside (for [`DragModifier::KeepInside`]).
    pub container: Option<Rect>,
    /// The dragged element's size, positioned at the proposed point.
    pub element: Option<Rect>,
    /// Pickup top-left origin so [`DragModifier::RestrictToAxis`] locks the
    /// orthogonal coordinate to the drag origin instead of `0.0`.
    pub origin: Option<Point>,
    /// Viewport dimensions for [`DragModifier::KeepInsideWindow`].
    pub viewport: Option<Size>,
}

impl ModifierCtx {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            container: None,
            element: None,
            origin: None,
            viewport: None,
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

    #[must_use]
    pub const fn with_origin(mut self, origin: Point) -> Self {
        self.origin = Some(origin);
        self
    }

    #[must_use]
    pub const fn with_viewport(mut self, viewport: Size) -> Self {
        self.viewport = Some(viewport);
        self
    }
}

/// A single constraint on a proposed drag position.
#[non_exhaustive]
pub enum DragModifier {
    /// Allow movement only along the given axis, locking the orthogonal
    /// coordinate to [`ModifierCtx::origin`] (or `0.0` when `origin` is `None`).
    RestrictToAxis(Axis),
    /// Snap each axis to a grid step; a step `<= 0` leaves that axis alone.
    Snap { x: f64, y: f64 },
    /// Clamp element inside `container` (no-op if either rect is `None`;
    /// oversized elements pin to the container's origin on that axis).
    KeepInside,
    /// Clamp element inside `Rect::new(0.0, 0.0, viewport.width, viewport.height)`
    /// using [`ModifierCtx::viewport`] and optional [`ModifierCtx::element`]
    /// (no-op if `viewport` is `None`; oversized elements pin to `0.0` on that axis).
    KeepInsideWindow,
    /// Pure custom constraint function.
    Custom(fn(Point, &ModifierCtx) -> Point),
}

impl Copy for DragModifier {}
impl Clone for DragModifier {
    fn clone(&self) -> Self {
        *self
    }
}
impl PartialEq for DragModifier {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::RestrictToAxis(a), Self::RestrictToAxis(b)) => a == b,
            (Self::Snap { x: ax, y: ay }, Self::Snap { x: bx, y: by }) => ax == bx && ay == by,
            (Self::KeepInside, Self::KeepInside)
            | (Self::KeepInsideWindow, Self::KeepInsideWindow) => true,
            (Self::Custom(a), Self::Custom(b)) => std::ptr::fn_addr_eq(a, b),
            _ => false,
        }
    }
}
impl fmt::Debug for DragModifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RestrictToAxis(axis) => f.debug_tuple("RestrictToAxis").field(axis).finish(),
            Self::Snap { x, y } => f.debug_struct("Snap").field("x", x).field("y", y).finish(),
            Self::KeepInside => f.write_str("KeepInside"),
            Self::KeepInsideWindow => f.write_str("KeepInsideWindow"),
            Self::Custom(_) => f.write_str("Custom(..)"),
        }
    }
}

impl DragModifier {
    /// Apply this modifier to a proposed top-left position.
    #[must_use]
    pub fn apply(self, p: Point, ctx: &ModifierCtx) -> Point {
        match self {
            DragModifier::RestrictToAxis(Axis::Horizontal) => Point::new(
                p.x,
                ctx.origin
                    .map(|o| o.y)
                    .filter(|y| y.is_finite())
                    .unwrap_or(0.0),
            ),
            DragModifier::RestrictToAxis(Axis::Vertical) => Point::new(
                ctx.origin
                    .map(|o| o.x)
                    .filter(|x| x.is_finite())
                    .unwrap_or(0.0),
                p.y,
            ),
            DragModifier::Snap { x, y } => Point::new(snap(p.x, x), snap(p.y, y)),
            DragModifier::KeepInside => {
                let (Some(c), Some(e)) = (ctx.container, ctx.element) else {
                    return p;
                };
                let elem_w = e.width.max(0.0);
                let elem_h = e.height.max(0.0);
                Point::new(
                    clamp_axis(p.x, c.x, c.x + c.width - elem_w),
                    clamp_axis(p.y, c.y, c.y + c.height - elem_h),
                )
            }
            DragModifier::KeepInsideWindow => {
                let Some(vp) = ctx.viewport else {
                    return p;
                };
                let (elem_w, elem_h) = ctx
                    .element
                    .map_or((0.0, 0.0), |e| (e.width.max(0.0), e.height.max(0.0)));
                Point::new(
                    clamp_axis(p.x, 0.0, vp.width - elem_w),
                    clamp_axis(p.y, 0.0, vp.height - elem_h),
                )
            }
            DragModifier::Custom(f) => f(p, ctx),
        }
    }
}

/// Run a chain of modifiers in order over a proposed position.
#[must_use]
pub fn apply_modifiers(chain: &[DragModifier], p: Point, ctx: &ModifierCtx) -> Point {
    chain.iter().fold(p, |acc, m| m.apply(acc, ctx))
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

    #[test]
    fn restrict_to_axis_uses_origin_when_present_and_zero_when_absent() {
        let proposed = Point::new(120.0, 240.0);

        assert_eq!(
            DragModifier::RestrictToAxis(Axis::Horizontal).apply(proposed, &ModifierCtx::new()),
            Point::new(120.0, 0.0)
        );
        assert_eq!(
            DragModifier::RestrictToAxis(Axis::Vertical).apply(proposed, &ModifierCtx::new()),
            Point::new(0.0, 240.0)
        );

        let ctx = ModifierCtx::new().with_origin(Point::new(45.0, 80.0));
        assert_eq!(
            DragModifier::RestrictToAxis(Axis::Horizontal).apply(proposed, &ctx),
            Point::new(120.0, 80.0)
        );
        assert_eq!(
            DragModifier::RestrictToAxis(Axis::Vertical).apply(proposed, &ctx),
            Point::new(45.0, 240.0)
        );

        let non_finite = ModifierCtx::new().with_origin(Point::new(f64::NAN, f64::INFINITY));
        assert_eq!(
            DragModifier::RestrictToAxis(Axis::Horizontal).apply(proposed, &non_finite),
            Point::new(120.0, 0.0)
        );
        assert_eq!(
            DragModifier::RestrictToAxis(Axis::Vertical).apply(proposed, &non_finite),
            Point::new(0.0, 240.0)
        );
        let neg_inf = ModifierCtx::new().with_origin(Point::new(f64::NEG_INFINITY, 30.0));
        assert_eq!(
            DragModifier::RestrictToAxis(Axis::Horizontal).apply(proposed, &neg_inf),
            Point::new(120.0, 30.0)
        );
        assert_eq!(
            DragModifier::RestrictToAxis(Axis::Vertical).apply(proposed, &neg_inf),
            Point::new(0.0, 240.0)
        );
    }

    #[test]
    fn keep_inside_window_clamps_with_and_without_element_and_handles_edge_cases() {
        let proposed = Point::new(-25.0, 900.0);

        // Missing viewport is a no-op.
        assert_eq!(
            DragModifier::KeepInsideWindow.apply(proposed, &ModifierCtx::new()),
            proposed
        );

        // Viewport without element clamps to [0, width] x [0, height].
        let vp_only = ModifierCtx::new().with_viewport(Size::new(800.0, 600.0));
        assert_eq!(
            DragModifier::KeepInsideWindow.apply(proposed, &vp_only),
            Point::new(0.0, 600.0)
        );
        assert_eq!(
            DragModifier::KeepInsideWindow.apply(Point::new(850.0, -10.0), &vp_only),
            Point::new(800.0, 0.0)
        );

        // Viewport with element subtracts element size.
        let with_el = vp_only.with_element(Rect::new(10.0, 20.0, 120.0, 60.0));
        assert_eq!(
            DragModifier::KeepInsideWindow.apply(Point::new(750.0, 580.0), &with_el),
            Point::new(680.0, 540.0)
        );
        assert_eq!(
            DragModifier::KeepInsideWindow.apply(Point::new(200.0, 300.0), &with_el),
            Point::new(200.0, 300.0)
        );

        // Oversized element pins to 0.0 on the oversized axis.
        let oversized = ModifierCtx::new()
            .with_viewport(Size::new(100.0, 100.0))
            .with_element(Rect::new(0.0, 0.0, 250.0, 40.0));
        assert_eq!(
            DragModifier::KeepInsideWindow.apply(Point::new(50.0, 90.0), &oversized),
            Point::new(0.0, 60.0)
        );

        // Non-finite viewport/element never panics or emits NaN.
        let non_finite = ModifierCtx::new()
            .with_viewport(Size::new(f64::NAN, f64::INFINITY))
            .with_element(Rect::new(0.0, 0.0, 20.0, f64::INFINITY));
        let clamped = DragModifier::KeepInsideWindow.apply(Point::new(15.0, 25.0), &non_finite);
        assert_eq!(clamped, Point::new(15.0, 25.0));
    }

    #[test]
    fn keep_inside_and_window_clamp_negative_element_dimensions_to_zero() {
        let inside_ctx = ModifierCtx::new()
            .with_container(Rect::new(10.0, 20.0, 100.0, 80.0))
            .with_element(Rect::new(0.0, 0.0, -50.0, -40.0));
        assert_eq!(
            DragModifier::KeepInside.apply(Point::new(150.0, 140.0), &inside_ctx),
            Point::new(110.0, 100.0)
        );
        assert_eq!(
            DragModifier::KeepInside.apply(Point::new(-5.0, 5.0), &inside_ctx),
            Point::new(10.0, 20.0)
        );

        let window_ctx = ModifierCtx::new()
            .with_viewport(Size::new(100.0, 80.0))
            .with_element(Rect::new(0.0, 0.0, -50.0, -40.0));
        assert_eq!(
            DragModifier::KeepInsideWindow.apply(Point::new(150.0, 140.0), &window_ctx),
            Point::new(100.0, 80.0)
        );
        assert_eq!(
            DragModifier::KeepInsideWindow.apply(Point::new(-5.0, -10.0), &window_ctx),
            Point::new(0.0, 0.0)
        );
    }

    #[test]
    fn custom_modifier_runs_function_and_supports_eq_and_debug() {
        fn shift_by_origin(p: Point, ctx: &ModifierCtx) -> Point {
            match ctx.origin {
                Some(origin) => Point::new(p.x.max(origin.x), p.y.max(origin.y)),
                None => p,
            }
        }
        fn identity(p: Point, _ctx: &ModifierCtx) -> Point {
            p
        }

        let ctx = ModifierCtx::new().with_origin(Point::new(50.0, 60.0));
        let custom = DragModifier::Custom(shift_by_origin);
        assert_eq!(
            custom.apply(Point::new(10.0, 90.0), &ctx),
            Point::new(50.0, 90.0)
        );

        assert_eq!(custom, DragModifier::Custom(shift_by_origin));
        assert_ne!(custom, DragModifier::Custom(identity));
        assert_ne!(custom, DragModifier::KeepInsideWindow);
        assert_eq!(
            DragModifier::KeepInsideWindow,
            DragModifier::KeepInsideWindow
        );
        assert_eq!(format!("{custom:?}"), "Custom(..)");
        assert_eq!(
            format!("{:?}", DragModifier::KeepInsideWindow),
            "KeepInsideWindow"
        );
    }
}
