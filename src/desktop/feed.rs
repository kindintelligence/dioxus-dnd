//! Tao window-geometry feed into [`WindowGeometry`].

use crate::core::access::TryAccess;
use dioxus::prelude::*;
use dioxus_desktop::tao::event::{Event, WindowEvent};
use dioxus_desktop::{use_wry_event_handler, window, DesktopContext};

use crate::core::{Point, ScaleFactor, Size, WindowGeometry};

use super::platform::{self, GlobalCapability};

fn sample_window_geometry(
    capability: Signal<GlobalCapability>,
    desktop: &DesktopContext,
    geometry: WindowGeometry,
) {
    if !capability
        .try_peek()
        .while_alive()
        .is_some_and(|c| c.available())
    {
        geometry.set_eligible(false);
        geometry.clear();
        return;
    }
    let eligible = desktop.is_visible() && !desktop.is_minimized();
    geometry.set_eligible(eligible);
    if !eligible {
        // Keep last placement for restore; ineligibility blocks global hit-testing.
        return;
    }
    let scale = ScaleFactor::new(desktop.scale_factor());
    let raw_size = desktop.inner_size();
    let size = Size::new(raw_size.width as f64, raw_size.height as f64);
    match desktop.inner_position() {
        Ok(pos) => {
            let (origin, size, scale) = platform::normalize_window_geometry(
                Point::new(pos.x as f64, pos.y as f64),
                size,
                scale,
            );
            geometry.set(origin, size, scale);
        }
        Err(_) => {
            // Transient sample miss; does not reclassify the backend.
            geometry.set_eligible(false);
            geometry.clear();
        }
    }
}

/// Provide and maintain a [`WindowGeometry`] from tao window events.
///
/// [`super::MultiWindowProvider`] calls this automatically; when wiring
/// manually, call above `DndProvider`. Leaves geometry cleared on Wayland.
pub fn use_window_geometry_feed() -> WindowGeometry {
    // Start ineligible until Linux confirms X11 vs Wayland from Tao's event loop.
    let geometry = use_context_provider(WindowGeometry::inert);
    let capability = platform::use_global_capability();
    let desktop = window();
    let effect_desktop = desktop.clone();
    use_effect(move || match capability() {
        GlobalCapability::Available => {
            // Only stamp focus if actually focused so a background window cannot beat the foreground on overlap.
            if effect_desktop.is_focused() {
                geometry.mark_focused();
            }
            sample_window_geometry(capability, &effect_desktop, geometry);
        }
        GlobalCapability::Unknown | GlobalCapability::Unavailable => {
            geometry.set_eligible(false);
            geometry.clear();
        }
    });
    // WindowEvents arrive pre-filtered to the registering window.
    use_wry_event_handler(move |event, target| {
        platform::reconcile_raw_input_sink(target);
        if let Event::WindowEvent { event, .. } = event {
            match event {
                WindowEvent::Moved(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::CursorEntered { .. } => {
                    sample_window_geometry(capability, &desktop, geometry);
                }
                WindowEvent::Focused(true) => {
                    if capability
                        .try_peek()
                        .while_alive()
                        .is_some_and(|c| c.available())
                    {
                        geometry.mark_focused();
                    }
                    sample_window_geometry(capability, &desktop, geometry);
                }
                WindowEvent::Focused(false) => {
                    sample_window_geometry(capability, &desktop, geometry);
                }
                WindowEvent::Destroyed => {
                    geometry.set_eligible(false);
                    geometry.clear();
                }
                _ => {}
            }
        }
    });
    geometry
}
