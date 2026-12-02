use std::time::Duration;

use dioxus::prelude::*;

use crate::core::types::{ElementTag, Point, PointerId, PointerKind, TouchSense};

use super::{duration_ms, TagContentModel};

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

/// Renderer-neutral CSS animation delay timer using a zero-size sentinel
/// element; unmounting cancels any pending `animationend` automatically.
#[component]
pub(crate) fn CssAnimationTimer(
    key_name: &'static str,
    delay: Duration,
    #[props(default)] as_tag: ElementTag,
    on_fire: EventHandler<()>,
) -> Element {
    let delay_ms = duration_ms(delay);
    let keyframes =
        format!("@keyframes {key_name} {{ from {{ opacity: 0.99; }} to {{ opacity: 1; }} }}");
    // Keep `display: none` on `<style>`: dioxus-web renders bare `style {}` text
    // visibly (mirrors `a11y::use_reduced_motion_css`). Adapt the container tag so
    // restricted parents (`<tr>`, `<tbody>`, `<ul>`, `<ol>`) never receive invalid
    // `<span>`/`<div>` or bare `<style>` direct children.
    match as_tag.content_model() {
        TagContentModel::Table => rsx! {
            tfoot {
                style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                aria_hidden: true,
                tr {
                    td {
                        style: "position: absolute; width: 0; height: 0; padding: 0; border: 0; overflow: hidden; \
                                animation: {key_name} {delay_ms}ms linear forwards;",
                        aria_hidden: true,
                        onanimationend: move |_| on_fire.call(()),
                        style { style: "display: none;", "{keyframes}" }
                    }
                }
            }
        },
        TagContentModel::TableRow => rsx! {
            td {
                style: "position: absolute; width: 0; height: 0; padding: 0; border: 0; overflow: hidden; \
                        animation: {key_name} {delay_ms}ms linear forwards;",
                aria_hidden: true,
                onanimationend: move |_| on_fire.call(()),
                style { style: "display: none;", "{keyframes}" }
            }
        },
        TagContentModel::TableBody => rsx! {
            tr {
                style: "position: absolute; width: 0; height: 0; overflow: hidden;",
                aria_hidden: true,
                td {
                    style: "position: absolute; width: 0; height: 0; padding: 0; border: 0; overflow: hidden; \
                            animation: {key_name} {delay_ms}ms linear forwards;",
                    aria_hidden: true,
                    onanimationend: move |_| on_fire.call(()),
                    style { style: "display: none;", "{keyframes}" }
                }
            }
        },
        TagContentModel::List => rsx! {
            li {
                style: "position: absolute; width: 0; height: 0; padding: 0; border: 0; list-style: none; \
                        overflow: hidden; animation: {key_name} {delay_ms}ms linear forwards;",
                aria_hidden: true,
                onanimationend: move |_| on_fire.call(()),
                style { style: "display: none;", "{keyframes}" }
            }
        },
        TagContentModel::Flow => rsx! {
            style { style: "display: none;", "{keyframes}" }
            span {
                style: "position: absolute; width: 0; height: 0; overflow: hidden; \
                        animation: {key_name} {delay_ms}ms linear forwards;",
                aria_hidden: true,
                onanimationend: move |_| on_fire.call(()),
            }
        },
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
    rsx! {
        CssAnimationTimer {
            key_name: "dnd-hold-timer",
            delay,
            as_tag,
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
