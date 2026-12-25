use crate::core::access::TryAccess;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::core::monitor::CancelReason;
use crate::core::session::DragCompletion;
use crate::core::state::DragStart;
use crate::core::strings::DndStrings;
use crate::core::types::{Direction, DndPayload, DragMode, DropEffect, Point, Rect, Step};

use super::super::delivery::{drop_query, DropDelivery};
use super::super::handle::PendingActivation;
use super::DraggableRuntime;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum NavKey {
    Next,
    Prev,
    Descend,
    Ascend,
}

/// Mirrors horizontal arrows under RTL per the WAI-ARIA tree convention.
pub(super) fn nav_key(key: &Key, dir: Direction) -> Option<NavKey> {
    Some(match (key, dir) {
        (Key::Named(NamedKey::ArrowDown), _) => NavKey::Next,
        (Key::Named(NamedKey::ArrowUp), _) => NavKey::Prev,
        (Key::Named(NamedKey::ArrowRight), Direction::Ltr)
        | (Key::Named(NamedKey::ArrowLeft), Direction::Rtl) => NavKey::Descend,
        (Key::Named(NamedKey::ArrowLeft), Direction::Ltr)
        | (Key::Named(NamedKey::ArrowRight), Direction::Rtl) => NavKey::Ascend,
        _ => return None,
    })
}

pub(super) fn keyboard_drop_points(rect: Option<Rect>) -> Point {
    rect.map_or_else(Point::default, |r| r.center())
}

pub(super) struct KeyboardHandlers {
    pub(super) on_focus: Callback<FocusEvent>,
    pub(super) on_blur: Callback<FocusEvent>,
    pub(super) on_key_down: Callback<KeyboardEvent>,
    pub(super) on_focus_out: Callback<FocusEvent>,
}

struct KeyboardKeyContext<T: DndPayload> {
    payload: Rc<T>,
    label: Option<String>,
    strings: DndStrings,
    source_completion: Callback<DragCompletion>,
    cancel_keyboard_drag: Callback<CancelReason>,
}

fn handle_cancel_keyboard_drag<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    strings: &DndStrings,
    reason: CancelReason,
) {
    if !rt.dnd.alive()
        || !rt.dnd.dragging_peek()
        || rt.dnd.mode_peek() != DragMode::Keyboard
        || rt.dnd.drag_id_peek() != Some(rt.drag_id)
    {
        return;
    }
    let active_session = rt.session.try_read().while_alive().and_then(|s| *s);
    let completion = DragCompletion::Cancelled(reason);
    match rt.membership {
        Some(joined) => {
            joined.world.finish_active(active_session, completion);
            if active_session.is_none() {
                if let Some(h) = &rt.on_drag_end {
                    h.call(completion);
                }
            }
        }
        None => match active_session {
            Some(id) => {
                let _ = rt.dnd.cancel_session(id, reason);
            }
            None => {
                rt.dnd.cancel_with_reason(reason);
                if let Some(h) = &rt.on_drag_end {
                    h.call(completion);
                }
            }
        },
    }
    rt.dnd.announce((strings.cancelled)());
}

pub(super) fn use_cancel_keyboard_drag<T: DndPayload>(
    rt: DraggableRuntime<T>,
    strings: &DndStrings,
) -> Callback<CancelReason> {
    let strings = strings.clone();
    use_callback(move |reason: CancelReason| {
        handle_cancel_keyboard_drag(rt, &strings, reason);
    })
}

fn keyboard_pick_up<T: DndPayload>(mut rt: DraggableRuntime<T>, ctx: &KeyboardKeyContext<T>) {
    let active_payload = rt
        .payload_resolver
        .map_or_else(|| (*ctx.payload).clone(), |cb| cb.call(()));
    let id = rt.dnd.start_tracked_with_metadata(
        rt.drag_id,
        DragStart::new(active_payload, Point::default())
            .with_source(rt.zone)
            .with_effect(rt.effect)
            .with_mode(DragMode::Keyboard),
        ctx.source_completion,
    );
    if !rt.dnd.is_session(id)
        || !rt.dnd.dragging_peek()
        || rt.dnd.drag_id_peek() != Some(rt.drag_id)
        || rt.dnd.mode_peek() != DragMode::Keyboard
    {
        return;
    }
    rt.session.set(Some(id));
    if let Some(joined) = rt.membership {
        joined.world.begin_from(joined.key);
    }
    // Refresh rects so arrow-key order follows visual layout.
    rt.registry.refresh_rects();
    let name = ctx.label.clone().unwrap_or_else(|| (ctx.strings.item)());
    rt.dnd.announce((ctx.strings.picked_up)(&name));
    if let Some(h) = &rt.on_drag_start {
        h.call(());
    }
}

fn keyboard_navigate<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    nav: NavKey,
    active_effect: DropEffect,
    payload: T,
    strings: &DndStrings,
) {
    let over = rt.dnd.over_peek();
    let query = drop_query(&rt.dnd, payload, active_effect);
    let next = match nav {
        NavKey::Next => rt.registry.step_sibling(over, &query, Step::Next),
        NavKey::Prev => rt.registry.step_sibling(over, &query, Step::Prev),
        NavKey::Descend => over
            .and_then(|z| rt.registry.first_child(z, &query))
            .or_else(|| rt.registry.step_sibling(over, &query, Step::Next)),
        NavKey::Ascend => over
            .and_then(|z| rt.registry.ascend(z))
            .or_else(|| rt.registry.step_sibling(over, &query, Step::Prev)),
    };
    if let Some(next) = next {
        match rt.membership {
            Some(joined) => joined.enter(joined.location(next)),
            None => rt.dnd.enter(next),
        }
        let record = rt.registry.get(next);
        let name = record
            .as_ref()
            .and_then(|z| z.label.clone())
            .unwrap_or_else(|| (strings.zone)(next));
        let inside = record
            .as_ref()
            .and_then(|z| z.parent)
            .and_then(|pid| rt.registry.get(pid))
            .and_then(|pz| pz.label);
        match inside {
            Some(parent) => rt.dnd.announce((strings.over_inside)(&name, &parent)),
            None => rt.dnd.announce((strings.over)(&name)),
        }
    } else {
        rt.dnd.announce((strings.no_targets)());
    }
}

fn keyboard_drop<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    active_effect: DropEffect,
    strings: &DndStrings,
) {
    // Guard against a custom source entering an id outside this registry.
    let target = rt
        .dnd
        .over_peek()
        .filter(|z| rt.registry.contains(*z))
        .or_else(|| {
            rt.dnd.payload_peek().and_then(|payload| {
                let query = drop_query(&rt.dnd, payload, active_effect);
                rt.registry.step_zone(None, &query, Step::Next)
            })
        });
    let Some(target) = target else {
        rt.dnd.announce((strings.no_target_selected)());
        return;
    };
    if let Some(record) = rt.registry.get(target) {
        if let Some(payload) = rt.dnd.payload_peek() {
            let client = keyboard_drop_points(rt.registry.cached_rect(target));
            let active_session = rt.session.try_read().while_alive().and_then(|s| *s);
            let delivery = rt.deliver_to(target, client, active_effect);
            if !delivery.is_delivered() {
                if delivery == DropDelivery::Rejected {
                    rt.dnd.announce((strings.no_target_selected)());
                }
                return;
            }
            // The drop handler may already have named where focus goes.
            if !rt.dnd.dragging_peek() && !rt.dnd.has_refocus_peek() {
                rt.dnd.request_refocus(payload);
            }
            let name = record.label.unwrap_or_else(|| (strings.zone)(target));
            rt.dnd.announce((strings.dropped_in)(&name));
            if active_session.is_none() {
                if let Some(h) = &rt.on_drag_end {
                    h.call(DragCompletion::Dropped);
                }
            }
        }
    }
}

fn handle_key_down<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    evt: KeyboardEvent,
    ctx: &KeyboardKeyContext<T>,
) {
    // Disarm stale pointer click suppression so Enter/Space on inner buttons still clicks.
    if *rt.swallow_click.read() {
        rt.swallow_click.set(false);
    }
    let from_handle = *rt.pending_activation.read() == PendingActivation::Keyboard;
    if from_handle {
        rt.pending_activation.set(PendingActivation::None);
    }
    if rt.disabled || evt.is_composing() || !evt.default_action_enabled() {
        return;
    }
    if rt.is_manual_activation || (rt.uses_handle && !from_handle) {
        return;
    }
    if !from_handle && !*rt.has_focus.read() {
        return;
    }
    let key = evt.key();
    let is_activate = crate::a11y::is_activation_key(&key);
    // Ignore key-repeat so holding Enter/Space cannot pick up and immediately drop.
    if is_activate && evt.is_auto_repeating() {
        evt.prevent_default();
        return;
    }
    let kb_drag = rt.dnd.dragging_peek()
        && rt.dnd.mode_peek() == DragMode::Keyboard
        && rt.dnd.drag_id_peek() == Some(rt.drag_id);

    if !rt.dnd.dragging_peek() && is_activate {
        evt.prevent_default();
        evt.stop_propagation();
        keyboard_pick_up(rt, ctx);
        return;
    }

    if !kb_drag {
        return;
    }

    let active_effect = rt.dnd.effect_peek();

    let nav = nav_key(&key, rt.registry.direction());
    if let (Some(nav), Some(p)) = (nav, rt.dnd.payload_peek()) {
        evt.prevent_default();
        evt.stop_propagation();
        keyboard_navigate(rt, nav, active_effect, p, &ctx.strings);
        return;
    }

    if is_activate {
        evt.prevent_default();
        evt.stop_propagation();
        keyboard_drop(rt, active_effect, &ctx.strings);
        return;
    }

    if matches!(key, Key::Named(NamedKey::Escape)) {
        evt.prevent_default();
        evt.stop_propagation();
        ctx.cancel_keyboard_drag.call(CancelReason::User);
    }
}

pub(super) fn use_keyboard_handlers<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    kb_payload: Rc<T>,
    kb_label: Option<String>,
    strings: DndStrings,
    source_completion: Callback<DragCompletion>,
    cancel_keyboard_drag: Callback<CancelReason>,
) -> KeyboardHandlers {
    let on_focus = use_callback(move |_: FocusEvent| {
        rt.has_focus.set(true);
    });

    let on_blur = use_callback(move |_: FocusEvent| {
        rt.has_focus.set(false);
        cancel_keyboard_drag.call(CancelReason::User);
    });

    let key_ctx = KeyboardKeyContext {
        payload: kb_payload,
        label: kb_label,
        strings,
        source_completion,
        cancel_keyboard_drag,
    };
    let on_key_down = use_callback(move |evt: KeyboardEvent| {
        handle_key_down(rt, evt, &key_ctx);
    });

    let on_focus_out = use_callback(move |_: FocusEvent| {
        rt.has_focus.set(false);
        cancel_keyboard_drag.call(CancelReason::User);
    });

    KeyboardHandlers {
        on_focus,
        on_blur,
        on_key_down,
        on_focus_out,
    }
}
