//! Window identity and placement: [`WindowKey`], [`FocusStamp`], the pure
//! client-px <-> global desktop coordinate conversion math, and the host-fed
//! [`WindowGeometry`].

use std::fmt;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;

use crate::core::types::{next_auto_id, GlobalPoint, Point, ScaleFactor, Size, AUTO_ID_BASE};

// Identity/order only (no synchronization); Relaxed suffices and checked_add prevents wrap.
static NEXT_WINDOW_KEY: AtomicU64 = AtomicU64::new(AUTO_ID_BASE);
static NEXT_FOCUS_STAMP: AtomicU64 = AtomicU64::new(1);

/// Identifies one joined window within a [`DndWorld`](super::DndWorld).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowKey(u64);

impl WindowKey {
    /// Construct an explicit window key in the user-owned `u32` range.
    #[must_use]
    pub const fn new(id: u32) -> Self {
        Self(id as u64)
    }

    /// Construct an explicit window key from a `u64` if it lies in the
    /// user-owned range (`< 2^32`).
    #[must_use]
    pub const fn try_new(id: u64) -> Option<Self> {
        if id < AUTO_ID_BASE {
            Some(Self(id))
        } else {
            None
        }
    }

    /// Generate a process-unique window key (`>= 2^32`, disjoint from `u32`-range
    /// explicit keys).
    #[must_use]
    pub fn auto() -> Self {
        Self(next_auto_id(&NEXT_WINDOW_KEY, "window key"))
    }

    /// Raw numeric value for diagnostics.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Whether this window key was minted by [`Self::auto`] (`>= 2^32`).
    #[must_use]
    pub const fn is_auto(self) -> bool {
        self.0 >= AUTO_ID_BASE
    }
}

impl From<u32> for WindowKey {
    fn from(id: u32) -> Self {
        Self::new(id)
    }
}

impl fmt::Display for WindowKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Monotonic focus stamp used to approximate z-order when overlapping windows
/// contain the same global point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FocusStamp(NonZeroU64);

impl FocusStamp {
    fn next() -> Self {
        let raw = NEXT_FOCUS_STAMP.fetch_add(1, Ordering::Relaxed);
        Self(NonZeroU64::new(raw).expect("focus stamp counter overflowed"))
    }

    /// Raw numeric value for diagnostics.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0.get()
    }
}

impl fmt::Display for FocusStamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

// --- pure conversion math (unit-tested; signals stay out of it) --------

/// Client CSS px of a window -> global desktop coordinates (physical px on
/// Windows/X11, AppKit logical points on macOS).
pub(crate) fn client_to_global(
    client: Point,
    origin: GlobalPoint,
    scale: ScaleFactor,
) -> GlobalPoint {
    let s = scale.get();
    GlobalPoint::new(origin.x + client.x * s, origin.y + client.y * s)
}

/// Global desktop coordinates (physical px on Windows/X11, AppKit logical
/// points on macOS) -> client CSS px of a window.
pub(crate) fn global_to_client(
    global: GlobalPoint,
    origin: GlobalPoint,
    scale: ScaleFactor,
) -> Point {
    let s = scale.get();
    Point::new((global.x - origin.x) / s, (global.y - origin.y) / s)
}

/// Edge-inclusive containment in global desktop coordinates, matching
/// [`crate::core::types::Rect`].
pub(crate) fn window_contains(global: GlobalPoint, origin: GlobalPoint, size: Size) -> bool {
    global.x >= origin.x
        && global.x <= origin.x + size.width
        && global.y >= origin.y
        && global.y <= origin.y + size.height
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct WindowPlacement {
    origin: GlobalPoint,
    size: Size,
    scale: ScaleFactor,
}

/// Reactive desktop placement for one window (`Copy`).
/// Missing placement or host ineligibility makes it inert for cross-window hit-testing.
pub struct WindowGeometry {
    /// Client-area origin, size, and scale in global desktop coordinates
    /// (physical px on Windows/X11, AppKit logical points on macOS).
    placement: Signal<Option<WindowPlacement>>,
    /// Monotonic focus stamp; approximates z-order for overlap ties because
    /// desktop toolkits do not expose z-order queries. `None` until focused.
    focused: Signal<Option<FocusStamp>>,
    /// Host hit-test eligibility (e.g. visible and not minimized).
    eligible: Signal<bool>,
}

impl Copy for WindowGeometry {}
impl Clone for WindowGeometry {
    fn clone(&self) -> Self {
        *self
    }
}
impl PartialEq for WindowGeometry {
    fn eq(&self, other: &Self) -> bool {
        self.placement == other.placement
    }
}
impl Eq for WindowGeometry {}
impl fmt::Debug for WindowGeometry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let placement = self.placement.try_peek().ok().and_then(|p| *p);
        let focused = self.focused.try_peek().ok().and_then(|stamp| *stamp);
        let eligible = self.eligible.try_peek().map(|e| *e).unwrap_or(false);
        f.debug_struct("WindowGeometry")
            .field("placement", &placement)
            .field("focused", &focused)
            .field("eligible", &eligible)
            .finish()
    }
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowGeometry {
    /// A fresh geometry owned by the current scope, eligible once placement is set.
    #[must_use]
    pub fn new() -> Self {
        Self {
            placement: Signal::new(None),
            focused: Signal::new(None),
            // Defaults true so hosts that only call `set()` remain eligible.
            eligible: Signal::new(true),
        }
    }

    /// A fresh geometry owned by the current scope, starting ineligible until
    /// the host confirms global coordinate support and calls [`Self::set_eligible`].
    #[must_use]
    pub fn inert() -> Self {
        Self {
            placement: Signal::new(None),
            focused: Signal::new(None),
            eligible: Signal::new(false),
        }
    }

    /// Update client-area `origin`, `size`, and `scale` in global desktop
    /// coordinates (physical px on Windows/X11, AppKit logical points on macOS).
    /// Equality-guarded for high-frequency events; ignores non-finite origins
    /// or non-positive sizes.
    pub fn set(&self, origin: GlobalPoint, size: Size, scale: ScaleFactor) {
        if !origin.is_finite() || !size.is_positive() {
            return;
        }
        let next = Some(WindowPlacement {
            origin,
            size,
            scale,
        });
        // `try_write` throughout: host callbacks can fire once after window teardown.
        let mut placement = self.placement;
        if matches!(placement.try_peek().as_deref(), Ok(v) if *v != next) {
            if let Ok(mut w) = placement.try_write() {
                *w = next;
            }
        }
    }

    /// Clear placement; the window falls back to single-window drags.
    pub fn clear(&self) {
        let mut placement = self.placement;
        if matches!(placement.try_peek().as_deref(), Ok(Some(_))) {
            if let Ok(mut w) = placement.try_write() {
                *w = None;
            }
        }
    }

    /// Include or exclude this window from global hit-testing without
    /// discarding its last known placement.
    pub fn set_eligible(&self, eligible: bool) {
        let mut value = self.eligible;
        if matches!(value.try_peek().as_deref(), Ok(current) if *current != eligible) {
            if let Ok(mut writer) = value.try_write() {
                *writer = eligible;
            }
        }
    }

    /// Whether this window is eligible for global hit-testing (subscribing, dead-safe).
    #[must_use]
    pub fn eligible(&self) -> bool {
        self.eligible
            .try_read()
            .map(|value| *value)
            .unwrap_or(false)
    }

    /// Advance this window's focus stamp so it wins overlap ties.
    pub fn mark_focused(&self) {
        let mut f = self.focused;
        if let Ok(mut w) = f.try_write() {
            *w = Some(FocusStamp::next());
        };
    }

    // Dead-safe reads (`try_read` / `try_peek`): a copy in a WindowRecord or
    // handler can outlive its window's VDOM by one event. On Windows this runs
    // inside a Win32 callback where panicking cannot unwind (0xc000041d, dioxus#4466).

    /// Whether placement is known and eligible (subscribing, dead-safe).
    #[must_use]
    pub fn live(&self) -> bool {
        // Read both unconditionally so an inert geometry subscribes to every input.
        let has_placement = matches!(self.placement.try_read().as_deref(), Ok(Some(_)));
        let eligible = self
            .eligible
            .try_read()
            .map(|value| *value)
            .unwrap_or(false);
        has_placement && eligible
    }

    #[cfg_attr(
        not(all(feature = "desktop", any(target_os = "linux", target_os = "macos"))),
        allow(dead_code)
    )]
    pub(crate) fn live_peek(&self) -> bool {
        let has_placement = matches!(self.placement.try_peek().as_deref(), Ok(Some(_)));
        let eligible = self
            .eligible
            .try_peek()
            .map(|value| *value)
            .unwrap_or(false);
        has_placement && eligible
    }

    fn placement_peek(&self) -> Option<WindowPlacement> {
        self.placement.try_peek().ok().and_then(|p| *p)
    }

    /// This window's client CSS px -> global desktop coordinates (physical px
    /// on Windows/X11, AppKit logical points on macOS). `None` until placement
    /// is known.
    #[must_use]
    pub fn to_global(&self, client: Point) -> Option<GlobalPoint> {
        let placement = self.placement_peek()?;
        Some(client_to_global(client, placement.origin, placement.scale))
    }

    /// Window-local offset in the geometry's global unit (physical px on
    /// X11/Windows, AppKit logical points on macOS) -> global desktop coordinates.
    #[cfg_attr(
        not(all(feature = "desktop", any(target_os = "linux", target_os = "macos"))),
        allow(dead_code)
    )]
    pub(crate) fn physical_to_global(&self, offset: Point) -> Option<GlobalPoint> {
        let origin = self.placement_peek()?.origin;
        Some(GlobalPoint::new(origin.x + offset.x, origin.y + offset.y))
    }

    /// Global desktop coordinates (physical px on Windows/X11, AppKit logical
    /// points on macOS) -> this window's client CSS px. `None` until placement
    /// is known.
    #[must_use]
    pub fn to_client(&self, global: GlobalPoint) -> Option<Point> {
        let placement = self.placement_peek()?;
        Some(global_to_client(global, placement.origin, placement.scale))
    }

    /// Edge-inclusive check whether `global` (global desktop coordinates:
    /// physical px on Windows/X11, AppKit logical points on macOS) lies in this
    /// eligible window's client area (non-subscribing, dead-safe).
    #[must_use]
    pub fn contains_global(&self, global: GlobalPoint) -> bool {
        if !self
            .eligible
            .try_peek()
            .map(|eligible| *eligible)
            .unwrap_or(false)
        {
            return false;
        }
        match self.placement_peek() {
            Some(placement) => window_contains(global, placement.origin, placement.size),
            None => false,
        }
    }

    /// Client-area origin in global desktop coordinates (physical px on
    /// Windows/X11, AppKit logical points on macOS), if known.
    #[must_use]
    pub fn origin(&self) -> Option<GlobalPoint> {
        self.placement_peek().map(|p| p.origin)
    }

    /// Client-area size in global desktop coordinates (physical px on
    /// Windows/X11, AppKit logical points on macOS), if known.
    #[must_use]
    pub fn size(&self) -> Option<Size> {
        self.placement_peek().map(|p| p.size)
    }

    /// The window's scale factor (`ScaleFactor::ONE` when unset).
    #[must_use]
    pub fn scale(&self) -> ScaleFactor {
        self.placement_peek()
            .map(|p| p.scale)
            .unwrap_or(ScaleFactor::ONE)
    }

    /// The current focus stamp, or `None` if this window has never been focused.
    #[must_use]
    pub fn focus_stamp(&self) -> Option<FocusStamp> {
        self.focused.try_peek().ok().and_then(|f| *f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_round_trip_under_mixed_scales() {
        for raw_scale in [1.0, 1.5, 2.0] {
            let scale = ScaleFactor::new(raw_scale);
            let origin = GlobalPoint::new(1200.0, 300.0);
            let client = Point::new(80.0, 40.5);
            let global = client_to_global(client, origin, scale);
            assert_eq!(
                global,
                GlobalPoint::new(1200.0 + 80.0 * raw_scale, 300.0 + 40.5 * raw_scale)
            );
            let back = global_to_client(global, origin, scale);
            assert!((back.x - client.x).abs() < 1e-9);
            assert!((back.y - client.y).abs() < 1e-9);
        }
    }

    #[test]
    fn degenerate_scale_does_not_divide_by_zero() {
        for bad in [0.0, -2.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let scale = ScaleFactor::new(bad);
            assert_eq!(scale, ScaleFactor::ONE);
            let p = global_to_client(
                GlobalPoint::new(10.0, 10.0),
                GlobalPoint::new(0.0, 0.0),
                scale,
            );
            assert_eq!(p, Point::new(10.0, 10.0));
            let g = client_to_global(Point::new(10.0, 10.0), GlobalPoint::new(5.0, 5.0), scale);
            assert_eq!(g, GlobalPoint::new(15.0, 15.0));
        }
    }

    #[test]
    fn geometry_set_rejects_invalid_origin_or_size_and_exposes_accessors() {
        let mut dom = VirtualDom::new(|| {
            let inert = WindowGeometry::inert();
            assert!(!inert.eligible());
            assert!(!inert.live());

            let geom = WindowGeometry::new();
            assert!(geom.eligible());
            assert_eq!(geom.focus_stamp(), None);
            assert_eq!(geom.origin(), None);
            assert_eq!(geom.size(), None);
            assert_eq!(geom.scale(), ScaleFactor::ONE);

            geom.set(
                GlobalPoint::new(100.0, 200.0),
                Size::new(800.0, 600.0),
                ScaleFactor::new(2.0),
            );
            assert!(geom.live());
            assert_eq!(geom.origin(), Some(GlobalPoint::new(100.0, 200.0)));
            assert_eq!(geom.size(), Some(Size::new(800.0, 600.0)));
            assert_eq!(geom.scale(), ScaleFactor::new(2.0));
            assert_eq!(
                geom.physical_to_global(Point::new(50.0, 25.0)),
                Some(GlobalPoint::new(150.0, 225.0))
            );

            geom.set(
                GlobalPoint::new(f64::NAN, 0.0),
                Size::new(800.0, 600.0),
                ScaleFactor::ONE,
            );
            geom.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(-10.0, 600.0),
                ScaleFactor::ONE,
            );
            geom.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(0.0, 600.0),
                ScaleFactor::ONE,
            );
            geom.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(800.0, f64::INFINITY),
                ScaleFactor::ONE,
            );
            assert_eq!(geom.origin(), Some(GlobalPoint::new(100.0, 200.0)));
            assert_eq!(geom.size(), Some(Size::new(800.0, 600.0)));

            geom.mark_focused();
            let first = geom.focus_stamp().expect("focused stamp");
            geom.mark_focused();
            let second = geom.focus_stamp().expect("second focused stamp");
            assert!(second > first);
            assert_eq!(format!("{second}"), second.as_u64().to_string());
            rsx! {}
        });
        dom.rebuild_in_place();
    }

    #[test]
    fn window_containment_is_edge_inclusive() {
        let origin = GlobalPoint::new(100.0, 100.0);
        let size = Size::new(800.0, 600.0);
        assert!(window_contains(
            GlobalPoint::new(100.0, 100.0),
            origin,
            size
        ));
        assert!(window_contains(
            GlobalPoint::new(900.0, 700.0),
            origin,
            size
        ));
        assert!(!window_contains(
            GlobalPoint::new(99.9, 100.0),
            origin,
            size
        ));
        assert!(!window_contains(
            GlobalPoint::new(901.0, 300.0),
            origin,
            size
        ));
    }

    #[test]
    fn window_keys_are_disjoint_between_explicit_and_auto() {
        let explicit = WindowKey::new(42);
        assert_eq!(explicit.as_u64(), 42);
        assert!(!explicit.is_auto());
        assert_eq!(WindowKey::from(42u32), explicit);
        assert_eq!(WindowKey::try_new(42), Some(explicit));
        assert_eq!(
            WindowKey::try_new(u32::MAX as u64),
            Some(WindowKey::new(u32::MAX))
        );
        assert_eq!(WindowKey::try_new(AUTO_ID_BASE), None);
        assert_eq!(format!("{explicit}"), "42");

        let a = WindowKey::auto();
        let b = WindowKey::auto();
        assert_ne!(a, b);
        assert!(a.is_auto());
        assert!(b.is_auto());
        assert!(a.as_u64() >= AUTO_ID_BASE);
        assert!(b.as_u64() > a.as_u64());
    }
}
