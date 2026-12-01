use std::time::Duration;

use dioxus::prelude::*;

use crate::core::types::{ElementTag, Point, PointerId, PointerKind, TouchSense};

/// Long-press threshold for [`TouchSense::Auto`] (matches mobile/dnd-kit conventions).
pub(crate) const HOLD_DELAY: Duration = Duration::from_millis(250);

/// Disables text selection and the iOS callout even under `Auto` so a
/// long-press hold is not eaten by selection.
pub(crate) fn touch_style(touch: TouchSense) -> &'static str {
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

/// Timer-free long-press clock using a no-op CSS animation; unmounting
/// cancels the pending `animationend` automatically.
#[component]
pub(crate) fn HoldTimer(
    pointer_id: PointerId,
    #[props(default = HOLD_DELAY)] delay: Duration,
    #[props(default)] as_tag: ElementTag,
    on_hold: EventHandler<PointerId>,
) -> Element {
    let delay_ms = delay.as_secs_f64() * 1000.0;
    // Keep `display: none` on `<style>`: dioxus-web renders bare `style {}` text
    // visibly (mirrors `a11y::use_reduced_motion_css`). Adapt the container tag so
    // restricted parents (`<tr>`, `<tbody>`, `<ul>`, `<ol>`) never receive invalid
    // `<div>` or bare `<style>` direct children.
    match as_tag {
        ElementTag::Tr => rsx! {
            td {
                style: "position: absolute; width: 0; height: 0; padding: 0; border: 0; overflow: hidden; \
                        animation: dnd-hold-timer {delay_ms}ms linear forwards;",
                aria_hidden: true,
                onanimationend: move |_| on_hold.call(pointer_id),
                style { style: "display: none;",
                    "@keyframes dnd-hold-timer {{ from {{ opacity: 0.99; }} to {{ opacity: 1; }} }}"
                }
            }
        },
        ElementTag::Tbody => rsx! {
            tr {
                style: "position: absolute; width: 0; height: 0; overflow: hidden;",
                aria_hidden: true,
                td {
                    style: "position: absolute; width: 0; height: 0; padding: 0; border: 0; overflow: hidden; \
                            animation: dnd-hold-timer {delay_ms}ms linear forwards;",
                    aria_hidden: true,
                    onanimationend: move |_| on_hold.call(pointer_id),
                    style { style: "display: none;",
                        "@keyframes dnd-hold-timer {{ from {{ opacity: 0.99; }} to {{ opacity: 1; }} }}"
                    }
                }
            }
        },
        ElementTag::Ul | ElementTag::Ol => rsx! {
            li {
                style: "position: absolute; width: 0; height: 0; list-style: none; overflow: hidden; \
                        animation: dnd-hold-timer {delay_ms}ms linear forwards;",
                aria_hidden: true,
                onanimationend: move |_| on_hold.call(pointer_id),
                style { style: "display: none;",
                    "@keyframes dnd-hold-timer {{ from {{ opacity: 0.99; }} to {{ opacity: 1; }} }}"
                }
            }
        },
        _ => rsx! {
            style { style: "display: none;",
                "@keyframes dnd-hold-timer {{ from {{ opacity: 0.99; }} to {{ opacity: 1; }} }}"
            }
            div {
                style: "position: absolute; width: 0; height: 0; overflow: hidden; \
                        animation: dnd-hold-timer {delay_ms}ms linear forwards;",
                aria_hidden: true,
                onanimationend: move |_| on_hold.call(pointer_id),
            }
        },
    }
}

pub(crate) fn pointer_client(evt: &PointerEvent) -> Point {
    let c = evt.client_coordinates();
    Point::new(c.x, c.y)
}

/// Mice gate on `trigger_button` because WebKit hardcodes `is_primary` true
/// for mice and synthesized streams (e.g. WSLg/RDP) can flake it false;
/// touch/pen gate on `is_primary`.
pub(crate) fn primary_press(evt: &PointerEvent) -> bool {
    if PointerKind::from_pointer_type(&evt.pointer_type()) == PointerKind::Mouse {
        evt.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary)
    } else {
        evt.is_primary()
    }
}
