//! Sealed per-OS bridge policy and coordinate normalization.
//! Shared Tao legs live in `fallback`; OS modules hold only OS-specific mechanics.

use dioxus::prelude::*;
use dioxus_desktop::DesktopContext;

use crate::core::{DndContext, GlobalPoint, JoinedWindow, Point, ScaleFactor, Size};

// Compiled on all desktop targets so every toolchain type-checks and tests them.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
mod fallback;
mod windows;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod unsupported;

#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
use unsupported as imp;
#[cfg(target_os = "windows")]
use windows as imp;

/// Whether the host exposes global geometry and cursor coordinates.
/// Starts `Unknown` on Linux until Tao's event-loop target identifies X11 vs Wayland.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum GlobalCapability {
    #[default]
    Unknown,
    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos", target_os = "windows")),
        allow(dead_code)
    )]
    Available,
    #[cfg_attr(any(target_os = "windows", target_os = "macos"), allow(dead_code))]
    Unavailable,
}

impl GlobalCapability {
    pub(super) fn available(self) -> bool {
        self == Self::Available
    }
}

/// Unit of global desktop coordinates used by the active platform backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GlobalUnit {
    /// Physical pixels (Windows, X11).
    PhysicalPixels,
    /// AppKit logical points (macOS; 1 pt == 1 CSS px).
    AppKitPoints,
}

impl GlobalUnit {
    pub(super) const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::AppKitPoints
        } else {
            Self::PhysicalPixels
        }
    }
}

pub(super) fn use_global_capability() -> Signal<GlobalCapability> {
    imp::use_global_capability()
}

/// Normalize Tao's `inner_position` / `inner_size` / `scale_factor` into the
/// world's global space. On macOS, Tao scales window bounds by window scale
/// but `cursor_position` by primary-monitor scale; dividing out `window_scale`
/// and publishing `ScaleFactor::ONE` keeps all windows in AppKit logical points
/// (1 pt == 1 CSS px).
pub(super) fn normalize_window_geometry_for_unit(
    unit: GlobalUnit,
    pos: Point,
    size: Size,
    window_scale: ScaleFactor,
) -> (GlobalPoint, Size, ScaleFactor) {
    match unit {
        GlobalUnit::AppKitPoints => {
            let s = window_scale.get();
            (
                GlobalPoint::new(pos.x / s, pos.y / s),
                Size::new(size.width / s, size.height / s),
                ScaleFactor::ONE,
            )
        }
        GlobalUnit::PhysicalPixels => (GlobalPoint::new(pos.x, pos.y), size, window_scale),
    }
}

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(super) fn normalize_cursor_position_for_unit(
    unit: GlobalUnit,
    pos: Point,
    primary_scale: ScaleFactor,
) -> GlobalPoint {
    match unit {
        GlobalUnit::AppKitPoints => {
            let s = primary_scale.get();
            GlobalPoint::new(pos.x / s, pos.y / s)
        }
        GlobalUnit::PhysicalPixels => GlobalPoint::new(pos.x, pos.y),
    }
}

/// Normalize `CursorMoved` (physical window px) to the geometry's global unit
/// (AppKit logical points on macOS, physical px elsewhere).
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(super) fn normalize_window_cursor_for_unit(
    unit: GlobalUnit,
    pos: Point,
    window_scale: ScaleFactor,
) -> Point {
    match unit {
        GlobalUnit::AppKitPoints => {
            let s = window_scale.get();
            Point::new(pos.x / s, pos.y / s)
        }
        GlobalUnit::PhysicalPixels => pos,
    }
}

pub(super) fn normalize_window_geometry(
    pos: Point,
    size: Size,
    window_scale: ScaleFactor,
) -> (GlobalPoint, Size, ScaleFactor) {
    normalize_window_geometry_for_unit(GlobalUnit::current(), pos, size, window_scale)
}

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(super) fn normalize_window_cursor(pos: Point, window_scale: ScaleFactor) -> Point {
    normalize_window_cursor_for_unit(GlobalUnit::current(), pos, window_scale)
}

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(super) fn cursor_position_global(desktop: &DesktopContext) -> Option<GlobalPoint> {
    let pos = desktop.cursor_position().ok()?;
    let raw = Point::new(pos.x, pos.y);
    let unit = GlobalUnit::current();
    let primary_scale = match unit {
        GlobalUnit::AppKitPoints => ScaleFactor::new(
            desktop
                .primary_monitor()
                .or_else(|| desktop.current_monitor())
                .map(|monitor| monitor.scale_factor())
                .unwrap_or_else(|| desktop.scale_factor()),
        ),
        GlobalUnit::PhysicalPixels => ScaleFactor::ONE,
    };
    Some(normalize_cursor_position_for_unit(unit, raw, primary_scale))
}

pub(super) fn reconcile_raw_input_sink<E>(
    target: &dioxus_desktop::tao::event_loop::EventLoopWindowTarget<E>,
) {
    if cfg!(target_os = "windows") {
        windows::reconcile_raw_input_sink(target);
    }
}

pub(super) fn use_pointer_legs<T: Clone + PartialEq + 'static>(
    joined: JoinedWindow<T>,
    ctx: DndContext<T>,
    capability: Signal<GlobalCapability>,
) {
    // Keep Windows raw-input type-checked on non-Windows targets without registering a dead handler.
    #[cfg(not(target_os = "windows"))]
    if cfg!(target_os = "windows") {
        windows::use_pointer_legs(joined, ctx, capability);
    }

    imp::use_pointer_legs(joined, ctx, capability);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_mixed_dpi_normalizes_window_and_cursor_to_appkit_logical_points() {
        // 2x Retina primary: AppKit (100, 50) 800x600 -> Tao reports window-scaled (200, 100) 1600x1200.
        let (origin_a, size_a, scale_a) = normalize_window_geometry_for_unit(
            GlobalUnit::AppKitPoints,
            Point::new(200.0, 100.0),
            Size::new(1600.0, 1200.0),
            ScaleFactor::new(2.0),
        );
        assert_eq!(origin_a, GlobalPoint::new(100.0, 50.0));
        assert_eq!(size_a, Size::new(800.0, 600.0));
        assert_eq!(scale_a, ScaleFactor::ONE);

        // 1x external: AppKit (1500, 50) 800x600.
        let (origin_b, size_b, scale_b) = normalize_window_geometry_for_unit(
            GlobalUnit::AppKitPoints,
            Point::new(1500.0, 50.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(1.0),
        );
        assert_eq!(origin_b, GlobalPoint::new(1500.0, 50.0));
        assert_eq!(size_b, Size::new(800.0, 600.0));
        assert_eq!(scale_b, ScaleFactor::ONE);

        // Cursor at AppKit (1600, 200) inside Window B; Tao scales by primary 2x -> (3200, 400).
        let cursor = normalize_cursor_position_for_unit(
            GlobalUnit::AppKitPoints,
            Point::new(3200.0, 400.0),
            ScaleFactor::new(2.0),
        );
        assert_eq!(cursor, GlobalPoint::new(1600.0, 200.0));

        assert!(cursor.x >= origin_b.x && cursor.x <= origin_b.x + size_b.width);
        assert!(cursor.y >= origin_b.y && cursor.y <= origin_b.y + size_b.height);
        assert!(cursor.x > origin_a.x + size_a.width);

        let local = normalize_window_cursor_for_unit(
            GlobalUnit::AppKitPoints,
            Point::new(200.0, 100.0),
            ScaleFactor::new(2.0),
        );
        assert_eq!(local, Point::new(100.0, 50.0));
    }

    #[test]
    fn non_macos_preserves_physical_coordinates_and_scale() {
        let (origin, size, scale) = normalize_window_geometry_for_unit(
            GlobalUnit::PhysicalPixels,
            Point::new(1000.0, 200.0),
            Size::new(800.0, 600.0),
            ScaleFactor::new(2.0),
        );
        assert_eq!(origin, GlobalPoint::new(1000.0, 200.0));
        assert_eq!(size, Size::new(800.0, 600.0));
        assert_eq!(scale, ScaleFactor::new(2.0));
        assert_eq!(
            normalize_cursor_position_for_unit(
                GlobalUnit::PhysicalPixels,
                Point::new(1200.0, 300.0),
                ScaleFactor::new(2.0),
            ),
            GlobalPoint::new(1200.0, 300.0)
        );
        assert_eq!(
            normalize_window_cursor_for_unit(
                GlobalUnit::PhysicalPixels,
                Point::new(200.0, 100.0),
                ScaleFactor::new(2.0),
            ),
            Point::new(200.0, 100.0)
        );
    }
}
