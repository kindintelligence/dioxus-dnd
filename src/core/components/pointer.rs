//! Pointer-input helpers and zero-DOM async delay timers (`DelayTimer`, `HoldTimer`).

use std::time::Duration;

use dioxus::prelude::*;

use crate::core::types::{Point, PointerId, PointerKind, TouchSense};

/// Long-press threshold for [`TouchSense::Auto`] (matches mobile/dnd-kit conventions).
pub(crate) const HOLD_DELAY: Duration = Duration::from_millis(250);

/// Disables text selection and the iOS callout even under `Auto` so a
/// long-press hold is not eaten by selection.
pub(crate) const fn touch_style(touch: TouchSense) -> &'static str {
    match touch {
        // `pinch-zoom` stays allowed: two fingers were never a drag, and
        // zooming is an accessibility floor.
        TouchSense::Auto => {
            "touch-action: pan-y pinch-zoom; user-select: none; \
             -webkit-user-select: none; -webkit-touch-callout: none;"
        }
        TouchSense::Immediate => {
            "touch-action: none; user-select: none; -webkit-user-select: none; \
             -webkit-touch-callout: none;"
        }
    }
}

/// Whether a timer can fire here: native ones need a Tokio runtime.
pub(crate) fn timers_run() -> bool {
    #[cfg(not(target_family = "wasm"))]
    return tokio::runtime::Handle::try_current().is_ok();
    #[cfg(target_family = "wasm")]
    true
}

/// Sleep via `dioxus-timers`, staying pending when called outside a Tokio
/// runtime on native targets (e.g., synchronous headless `VirtualDom` or SSR tests).
pub(crate) async fn sleep_or_pending(duration: Duration) {
    if !timers_run() {
        tracing::debug!(
            target: "dioxus_dnd::timer",
            ?duration,
            "no Tokio runtime active; delay timer stays pending until cancelled"
        );
        std::future::pending::<()>().await;
    }
    dioxus_timers::sleep(duration).await;
}

/// Calls `on_fire` once `delay` has passed; a new `delay` or `generation`
/// restarts it, and unmounting cancels it. Adds no DOM nodes.
#[component]
pub(crate) fn DelayTimer(
    delay: Duration,
    #[props(default)] generation: u64,
    on_fire: EventHandler<()>,
) -> Element {
    let _timer = use_resource(use_reactive!(|(delay, generation)| async move {
        let _ = generation;
        sleep_or_pending(delay).await;
        on_fire.call(());
    }));
    rsx! {}
}

/// Long-press clock backed by [`DelayTimer`]; unmounting cancels the pending
/// hold automatically.
#[component]
pub(crate) fn HoldTimer(
    pointer_id: PointerId,
    #[props(default = HOLD_DELAY)] delay: Duration,
    on_hold: EventHandler<PointerId>,
) -> Element {
    rsx! {
        DelayTimer {
            delay,
            generation: u64::from(pointer_id.0.cast_unsigned()),
            on_fire: move |()| on_hold.call(pointer_id),
        }
    }
}

pub(crate) fn pointer_client(evt: &PointerEvent) -> Point {
    let c = evt.client_coordinates();
    Point::new(c.x, c.y)
}

/// Mice gate on `trigger_button` because WebKit hardcodes `is_primary` true
/// for mice and synthesized streams (e.g. WSLg/RDP) can flake it false;
/// touch/pen gate on `is_primary`.
pub(crate) fn primary_press_for(kind: PointerKind, evt: &PointerEvent) -> bool {
    if kind == PointerKind::Mouse {
        evt.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary)
    } else {
        evt.is_primary()
    }
}

pub(crate) fn primary_press(evt: &PointerEvent) -> bool {
    primary_press_for(PointerKind::from_pointer_type(&evt.pointer_type()), evt)
}
