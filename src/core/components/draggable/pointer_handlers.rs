use crate::core::access::TryAccess;
use std::rc::Rc;

use dioxus::html::MountedData;
use dioxus::prelude::*;
use futures_util::StreamExt;

use crate::core::activation::{ActivationConstraint, DelayTolerance};
use crate::core::monitor::CancelReason;
use crate::core::platform::WindowSignal;
use crate::core::registry::UnmountedWarnContext;
use crate::core::session::DragCompletion;
use crate::core::state::{DndContext, DragStart};
use crate::core::types::{
    effective_effect, DndPayload, DragSessionId, DropEffect, Point, PointerId, PointerKind, Rect,
    TouchSense,
};
use crate::core::world::{JoinedWindow, WindowRecord};
use crate::core::{
    platform, transition_with, GestureEffect, GestureEvent, GesturePhase, Promotion,
};

use super::super::delivery::{
    deliver_drop, drop_query, resolve_drag_target, update_drag_hover, DropCompletion, DropDelivery,
    SettleRoute, RELEASE_RECOVERY_MOVES,
};
use super::super::handle::PendingActivation;
use super::super::pointer::{pointer_client, primary_press_for};
use super::options::{HoldTrigger, MeasureGeneration};
use super::DraggableRuntime;

pub(super) fn grab_offset_from_rect(client: Point, rect: Rect, fallback: Point) -> Point {
    if rect.is_finite() && (rect.width > 0.0 || rect.height > 0.0) {
        client - rect.origin()
    } else {
        fallback
    }
}

pub(super) fn active_pointer_id(phase: GesturePhase) -> Option<PointerId> {
    match phase {
        GesturePhase::Pressed { pointer_id, .. } | GesturePhase::Dragging { pointer_id, .. } => {
            Some(pointer_id)
        }
        GesturePhase::Idle => None,
    }
}

pub(super) fn finish_pointer_source<T: Clone + 'static>(
    membership: Option<JoinedWindow<T>>,
    dnd: &mut DndContext<T>,
    session: DragSessionId,
    completion: DragCompletion,
) {
    match (membership, completion) {
        (Some(joined), completion) => joined.world.finish_active(Some(session), completion),
        (None, DragCompletion::Dropped) => {
            let _ = dnd.finish_source(session, DragCompletion::Dropped);
        }
        (None, DragCompletion::Cancelled(reason)) => {
            let _ = dnd.cancel_session(session, reason);
        }
    }
}

pub(super) struct PointerLifecycle {
    pub(super) source_completion: Callback<DragCompletion>,
    pub(super) abort_pointer: Callback<CancelReason>,
    pub(super) window_signals: Coroutine<WindowSignal>,
}

pub(super) struct PointerHandlers {
    pub(super) on_pointer_down: Callback<PointerEvent>,
    pub(super) on_pointer_move: Callback<PointerEvent>,
    pub(super) on_pointer_up: Callback<PointerEvent>,
    pub(super) on_pointer_cancel: Callback<PointerEvent>,
    pub(super) on_lost_pointer_capture: Callback<PointerEvent>,
    pub(super) on_pointer_leave: Callback<PointerEvent>,
    pub(super) on_click: Callback<MouseEvent>,
    pub(super) on_touch_move: Callback<TouchEvent>,
    pub(super) on_context_menu: Callback<MouseEvent>,
    pub(super) on_legacy_hold: Callback<PointerId>,
    pub(super) on_constraint_hold: Callback<HoldTrigger>,
}

fn step_gesture<T: DndPayload>(rt: &mut DraggableRuntime<T>, event: GestureEvent) -> GestureEffect {
    let promotion = if rt.touch == TouchSense::Auto && rt.press.read().kind != PointerKind::Mouse {
        Promotion::HoldOrSideways
    } else {
        Promotion::Distance
    };
    let previous = *rt.phase.peek();
    let (next, fx) = transition_with(previous, event, rt.activation_threshold, promotion);
    // Skip no-op writes so unchanged `pointermove` steps do not re-render.
    if next != previous {
        rt.phase.set(next);
    }
    if rt.hold_pid.peek().is_some() && !matches!(next, GesturePhase::Pressed { .. }) {
        rt.hold_pid.set(None);
    }
    // `phase` is already `Idle`, so a synchronous `lostpointercapture` from release is a no-op.
    if matches!(next, GesturePhase::Idle) {
        if let Some(pointer_id) = active_pointer_id(previous) {
            let mounted = rt.node.read().clone();
            if let Some(n) = mounted {
                platform::release_pointer_capture(&n, pointer_id);
            }
            if *rt.captured.peek() {
                rt.captured.set(false);
            }
        }
    }
    fx
}

fn handle_source_completion<T: DndPayload>(mut rt: DraggableRuntime<T>, result: DragCompletion) {
    let current_phase = rt.phase.try_peek().while_alive().map(|p| *p);
    let pointer_id = current_phase.and_then(|p| match p {
        GesturePhase::Dragging { pointer_id, .. } => Some(pointer_id),
        _ => None,
    });
    if current_phase.is_some_and(|p| p != GesturePhase::Idle) {
        if let Some(mut p) = rt.phase.try_write().while_alive() {
            *p = GesturePhase::Idle;
        }
    }
    if let Some(mut s) = rt.session.try_write().while_alive() {
        *s = None;
    }
    if let Some(pointer_id) = pointer_id {
        let mounted = rt.node.try_read().while_alive().and_then(|n| n.clone());
        if let Some(n) = mounted {
            platform::release_pointer_capture(&n, pointer_id);
        }
    }
    if rt.captured.try_peek().while_alive().is_some_and(|c| *c) {
        if let Some(mut c) = rt.captured.try_write().while_alive() {
            *c = false;
        }
    }
    if let Some(mut w) = rt.window_watch.try_write().while_alive() {
        *w = None;
    }
    if rt
        .hold_pid
        .try_peek()
        .while_alive()
        .is_some_and(|h| h.is_some())
    {
        if let Some(mut h) = rt.hold_pid.try_write().while_alive() {
            *h = None;
        }
    }
    if let Some(mut p) = rt.press.try_write().while_alive() {
        p.reset_preserving_generation();
    }
    if let Some(h) = &rt.on_drag_end {
        h.call(result);
    }
}

fn handle_abort_pointer<T: DndPayload>(mut rt: DraggableRuntime<T>, reason: CancelReason) {
    let Some(pointer_id) = active_pointer_id(*rt.phase.peek()) else {
        return;
    };
    let mounted = rt.node.read().clone();
    if let Some(n) = mounted {
        platform::release_pointer_capture(&n, pointer_id);
    }
    if step_gesture(&mut rt, GestureEvent::Cancel) == GestureEffect::Abort {
        // Snapshot before finishing so the read guard drops before `source_completion` writes `session`.
        let cancelled = *rt.session.read();
        if let Some(id) = cancelled {
            finish_pointer_source(
                rt.membership,
                &mut rt.dnd,
                id,
                DragCompletion::Cancelled(reason),
            );
        }
    }
}

pub(super) fn use_pointer_lifecycle<T: DndPayload>(rt: DraggableRuntime<T>) -> PointerLifecycle {
    let source_completion =
        use_callback(move |result: DragCompletion| handle_source_completion(rt, result));
    let abort_pointer = use_callback(move |reason: CancelReason| handle_abort_pointer(rt, reason));
    let window_scrolled = use_callback(move |()| handle_window_scroll(rt));
    // Window listeners run outside the Dioxus runtime and forward signals here.
    let window_signals = use_coroutine(
        move |mut signals: UnboundedReceiver<WindowSignal>| async move {
            while let Some(signal) = signals.next().await {
                match signal {
                    WindowSignal::Cancel(reason) => abort_pointer.call(reason),
                    WindowSignal::Scrolled => window_scrolled.call(()),
                }
            }
        },
    );
    PointerLifecycle {
        source_completion,
        abort_pointer,
        window_signals,
    }
}

fn handle_begin_drag<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    at: Point,
    pointer_payload: &Rc<T>,
    source_completion: Callback<DragCompletion>,
    window_signals: Coroutine<WindowSignal>,
) {
    let press_snapshot = *rt.press.read();
    let active_payload = rt
        .payload_resolver
        .map_or_else(|| (**pointer_payload).clone(), |cb| cb.call(()));
    let id = rt.dnd.start_tracked_with_metadata(
        rt.drag_id,
        DragStart::new(active_payload, at)
            .with_source(rt.zone)
            .with_grab(press_snapshot.offset)
            .with_effect(rt.effect)
            .with_pointer_kind(press_snapshot.kind)
            .with_source_rect(press_snapshot.rect),
        source_completion,
    );
    if !rt.dnd.is_session(id) {
        return;
    }
    rt.dnd
        .set_proposed_effect(effective_effect(rt.effect, press_snapshot.mods));
    rt.session.set(Some(id));
    // Mouse/pen drags fire a trailing `click` on release; touch does not.
    if press_snapshot.kind != PointerKind::Touch {
        rt.swallow_click.set(true);
    }
    // Capture mouse only on promotion so plain child clicks/double-clicks are not redirected.
    let current_phase = *rt.phase.peek();
    let mounted = rt.node.read().clone();
    let already_captured = *rt.captured.peek();
    if let (GesturePhase::Dragging { pointer_id, .. }, Some(n), false) =
        (current_phase, mounted, already_captured)
    {
        rt.captured.set(platform::capture_pointer(&n, pointer_id));
    }
    rt.window_watch
        .set(Some(platform::watch_window(window_signals.tx())));
    if press_snapshot.rect.is_none() {
        let mounted = rt.node.read().clone();
        if let Some(m) = mounted {
            let mut dnd = rt.dnd;
            spawn(async move {
                if let Ok(r) = m.get_client_rect().await {
                    if dnd.is_session(id) {
                        dnd.set_source_rect(Some(Rect::from(r)));
                    }
                }
            });
        }
    }
    rt.registry
        .warn_if_unmounted(UnmountedWarnContext::DragStarted);
    match rt.membership {
        Some(j) => {
            j.world.begin_from(j.key);
            j.world.update_modifiers(press_snapshot.mods);
            j.world.refresh_all_rects();
        }
        None => rt.registry.refresh_rects(),
    }
    if let Some(h) = &rt.on_drag_start {
        h.call(());
    }
}

fn finish_foreign_window_drop<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    joined: JoinedWindow<T>,
    rec: WindowRecord<T>,
    local: Point,
    id: DragSessionId,
    effect: DropEffect,
) {
    spawn(async move {
        if !rt.dnd.is_session(id) || !joined.world.is_drag_session(id) {
            return;
        }
        let query = rt
            .dnd
            .payload_peek()
            .map(|payload| drop_query(&rt.dnd, payload, effect));
        let mut target = query.as_ref().and_then(|query| {
            rec.registry
                .resolve(query, local, joined.world.active_rect_in(rec, local), 0.0)
                .map(|(zone, _)| zone)
        });
        if target.is_none() {
            rec.registry.measure_all().await;
            if !rt.dnd.is_session(id) || !joined.world.is_drag_session(id) {
                return;
            }
            let query = rt
                .dnd
                .payload_peek()
                .map(|payload| drop_query(&rt.dnd, payload, effect));
            target = query.as_ref().and_then(|query| {
                rec.registry
                    .resolve(
                        query,
                        local,
                        joined.world.active_rect_in(rec, local),
                        rec.registry.release_policy().recovery_radius,
                    )
                    .map(|(zone, _)| zone)
            });
        }
        if !rt.dnd.is_session(id) || !joined.world.is_drag_session(id) {
            return;
        }
        let delivery = target
            .map(|t| {
                deliver_drop(
                    rec.registry,
                    &mut rt.dnd,
                    SettleRoute::world(Some(rec.settle), &joined.world, rec.key),
                    DropCompletion::World {
                        world: &joined.world,
                        session: Some(id),
                    },
                    t,
                    local,
                    effect,
                )
            })
            .unwrap_or(DropDelivery::Rejected);
        if delivery == DropDelivery::Rejected {
            rec.registry
                .warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
            finish_pointer_source(
                Some(joined),
                &mut rt.dnd,
                id,
                DragCompletion::Cancelled(CancelReason::NoTarget),
            );
        }
    });
}

fn finish_drop<T: DndPayload>(mut rt: DraggableRuntime<T>, point: Point) {
    let Some(id) = *rt.session.read() else {
        return;
    };
    rt.dnd.update_pointer(point);
    if !rt.dnd.is_session(id) {
        return;
    }
    let current_mods = rt.press.read().mods;
    if let Some(joined) = rt.membership {
        joined.sync_global_pointer(point);
        joined.world.update_modifiers(current_mods);
        if !rt.dnd.is_session(id) {
            return;
        }
    }
    let effect = effective_effect(rt.effect, current_mods);
    rt.dnd.set_proposed_effect(effect);
    if let Some(joined) = rt.membership {
        if let Some((rec, local)) = joined.foreign_window_under(point) {
            finish_foreign_window_drop(rt, joined, rec, local, id, effect);
            return;
        }
    }
    let cached_target = resolve_drag_target(rt.registry, &rt.dnd, point, effect, 0.0);
    if let Some(target) = cached_target {
        if rt.deliver_to(target, point, effect) != DropDelivery::Rejected {
            return;
        }
    }
    spawn(async move {
        rt.registry.measure_all().await;
        if !rt.dnd.is_session(id)
            || rt
                .membership
                .is_some_and(|joined| !joined.world.is_drag_session(id))
        {
            return;
        }
        let target = resolve_drag_target(
            rt.registry,
            &rt.dnd,
            point,
            effect,
            rt.registry.release_policy().recovery_radius,
        );
        let delivery = match target {
            Some(t) => rt.deliver_to(t, point, effect),
            None => DropDelivery::Rejected,
        };
        if delivery == DropDelivery::Rejected {
            rt.registry
                .warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
            finish_pointer_source(
                rt.membership,
                &mut rt.dnd,
                id,
                DragCompletion::Cancelled(CancelReason::NoTarget),
            );
        }
    });
}

fn start_source_measurement<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    mounted: Option<Rc<MountedData>>,
    client_at: Point,
    fallback_offset: Point,
    measurement_generation: MeasureGeneration,
) {
    if let Some(m) = mounted {
        if let Some(rect) = platform::client_rect(&m) {
            let mut p = rt.press.write();
            p.rect = Some(rect);
            p.offset = grab_offset_from_rect(client_at, rect, fallback_offset);
        } else {
            {
                let mut p = rt.press.write();
                p.rect = None;
                p.offset = fallback_offset;
            }
            spawn(async move {
                if let Ok(r) = m.get_client_rect().await {
                    if !rt
                        .press
                        .try_read()
                        .while_alive()
                        .is_some_and(|p| p.measure_generation == measurement_generation)
                    {
                        return;
                    }
                    let rect = Rect::from(r);
                    let grab = grab_offset_from_rect(client_at, rect, fallback_offset);
                    {
                        let Some(mut p) = rt.press.try_write().while_alive() else {
                            return;
                        };
                        p.rect = Some(rect);
                        p.offset = grab;
                    }
                    let active_id = rt.session.try_read().while_alive().and_then(|s| *s);
                    if let Some(active_id) = active_id {
                        if rt.dnd.alive() && rt.dnd.is_session(active_id) {
                            rt.dnd.set_source_rect(Some(rect));
                            rt.dnd.set_grab(grab);
                        }
                    }
                }
            });
        }
    } else {
        let mut p = rt.press.write();
        p.rect = None;
        p.offset = fallback_offset;
    }
}

fn handle_pointer_down<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    evt: PointerEvent,
    abort_pointer: Callback<CancelReason>,
) {
    let pid = PointerId(evt.pointer_id());
    let handle_match = *rt.pending_activation.read() == PendingActivation::Pointer(pid);
    // Always consume the handle token before early returns so a rejected
    // press cannot authorize a later mouse press reusing the same pointer id.
    if *rt.pending_activation.read() != PendingActivation::None {
        rt.pending_activation.set(PendingActivation::None);
    }
    let kind = PointerKind::from_pointer_type(&evt.pointer_type());
    if !primary_press_for(kind, &evt) {
        // Second touch finger during a touch gesture is a pinch; cancel and yield to page.
        let gesture = *rt.phase.peek();
        if gesture != GesturePhase::Idle
            && active_pointer_id(gesture) != Some(pid)
            && rt.press.read().kind == PointerKind::Touch
            && kind == PointerKind::Touch
        {
            abort_pointer.call(CancelReason::PointerCancelled);
        }
        return;
    }
    rt.swallow_click.set(false);
    if rt.disabled || rt.is_manual_activation || (rt.uses_handle && !handle_match) {
        return;
    }
    // Recover from a stale `Dragging` phase (e.g. untracked end); `(Dragging, Down)` is inert.
    if !rt.dnd.dragging_peek() && matches!(*rt.phase.peek(), GesturePhase::Dragging { .. }) {
        let _ = step_gesture(&mut rt, GestureEvent::Cancel);
    }
    // Retire any prior session still awaiting async release measurement,
    // without letting a second primary device steal a live `Dragging` session.
    if !matches!(*rt.phase.peek(), GesturePhase::Dragging { .. }) {
        // Bind outside `if let` (edition 2021 keeps scrutinee temporaries alive);
        // `finish_pointer_source` synchronously runs `source_completion` -> `session.set(None)` (AlreadyBorrowed).
        let stale = *rt.session.read();
        if let Some(id) = stale {
            finish_pointer_source(
                rt.membership,
                &mut rt.dnd,
                id,
                DragCompletion::Cancelled(CancelReason::Replaced),
            );
        }
    }
    // Ignore concurrent pointers before mutating press state or pointer capture.
    if !matches!(*rt.phase.peek(), GesturePhase::Idle) {
        return;
    }
    // Prevent `tabindex=0` from taking mouse focus (which lingers on reused
    // nodes after drop); Tab focus and inner `click` events still fire.
    evt.prevent_default();
    evt.stop_propagation();
    // Defer mouse capture until drag promotion/leave so child clicks work;
    // capture touch/pen immediately while implicit capture is pending.
    let mounted = rt.node.read().clone();
    rt.captured.set(match (kind, mounted.as_ref()) {
        (PointerKind::Mouse, _) | (_, None) => false,
        (_, Some(n)) => platform::capture_pointer(n, pid),
    });
    let client_at = pointer_client(&evt);
    let fallback_offset = {
        let o = evt.element_coordinates();
        Point::new(o.x, o.y)
    };
    // Measure the wrapper so `press.offset` is relative to this `Draggable`,
    // not whichever nested child (`event.target`) received `pointerdown`.
    let measurement_generation = {
        let mut p = rt.press.write();
        p.measure_generation = p.measure_generation.next();
        p.kind = kind;
        p.max_travel = 0.0;
        p.empty_held_moves = 0;
        p.mods = evt.modifiers();
        p.measure_generation
    };
    start_source_measurement(
        rt,
        mounted,
        client_at,
        fallback_offset,
        measurement_generation,
    );
    let _ = step_gesture(
        &mut rt,
        GestureEvent::Down {
            at: client_at,
            pointer_id: pid,
        },
    );
    let legacy_touch_hold =
        !rt.has_activation_delay && rt.touch == TouchSense::Auto && kind != PointerKind::Mouse;
    if (rt.has_activation_delay || legacy_touch_hold)
        && matches!(*rt.phase.peek(), GesturePhase::Pressed { pointer_id, .. } if pointer_id == pid)
    {
        rt.hold_pid.set(Some(pid));
    }
}

fn track_pointer_move<T: DndPayload>(
    rt: &mut DraggableRuntime<T>,
    at: Point,
    current_mods: Modifiers,
) {
    let Some(id) = *rt.session.read() else {
        return;
    };
    rt.dnd.update_pointer(at);
    if !rt.dnd.is_session(id) {
        return;
    }
    let proposed = effective_effect(rt.effect, current_mods);
    let mut hover_refreshed = false;
    if let Some(joined) = rt.membership {
        if joined.world.modifiers() != current_mods {
            // Sync global pointer first so `update_modifiers_refreshed` refreshes
            // hover at the new position instead of running hover resolution twice.
            joined.sync_global_pointer(at);
            let refreshed = joined.world.update_modifiers_refreshed(current_mods);
            if !rt.dnd.is_session(id) {
                return;
            }
            hover_refreshed = refreshed;
        }
    }
    if !hover_refreshed {
        rt.dnd.set_proposed_effect(proposed);
        update_drag_hover(rt.registry, &mut rt.dnd, rt.membership, at, proposed);
    }
}

/// The page or a scroll container moved under a still pointer, carrying the
/// zones with it: re-measure them, then re-run the move at the same client
/// point so hover, the drop target and views drawn from `pointer()` and cached
/// zone rects all follow, as if the pointer had moved over the new content.
fn handle_window_scroll<T: DndPayload>(mut rt: DraggableRuntime<T>) {
    if !matches!(*rt.phase.peek(), GesturePhase::Dragging { .. }) {
        return;
    }
    let Some(id) = *rt.session.read() else {
        return;
    };
    if !rt.dnd.is_session(id) {
        return;
    }
    match rt.membership {
        Some(joined) => joined.world.refresh_all_rects(),
        None => rt.registry.refresh_rects(),
    }
    let at = rt.dnd.pointer_peek();
    let current_mods = rt.press.read().mods;
    rt.dnd.renotify_pointer();
    track_pointer_move(&mut rt, at, current_mods);
}

fn handle_pointer_move<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    evt: PointerEvent,
    activation_constraint: Option<&ActivationConstraint>,
    begin_drag: Callback<Point>,
) {
    let current_phase = *rt.phase.peek();
    let Some(owner_pid) = active_pointer_id(current_phase) else {
        return;
    };
    let pid = PointerId(evt.pointer_id());
    if pid != owner_pid {
        return;
    }
    let at = pointer_client(&evt);
    if let GesturePhase::Pressed { origin, .. } = current_phase {
        let travel = origin.distance_to(at);
        let max_travel = {
            let current_max = rt.press.read().max_travel;
            if travel > current_max {
                rt.press.write().max_travel = travel;
                travel
            } else {
                current_max
            }
        };
        if let Some(constraint) = activation_constraint {
            if constraint.delay_tolerance_status(max_travel) == DelayTolerance::Exceeded {
                rt.hold_pid.set(None);
                if constraint.distance().is_none() {
                    let _ = step_gesture(&mut rt, GestureEvent::Cancel);
                    return;
                }
            }
        }
    }
    let current_mods = evt.modifiers();
    if rt.press.read().mods != current_mods {
        rt.press.write().mods = current_mods;
    }
    let released = if matches!(*rt.phase.peek(), GesturePhase::Dragging { .. })
        && evt.held_buttons().is_empty()
    {
        let streak = rt.press.read().empty_held_moves.saturating_add(1);
        rt.press.write().empty_held_moves = streak;
        streak >= RELEASE_RECOVERY_MOVES
    } else {
        if rt.press.read().empty_held_moves != 0 {
            rt.press.write().empty_held_moves = 0;
        }
        false
    };
    let event = if released {
        GestureEvent::Up {
            at,
            pointer_id: pid,
        }
    } else {
        GestureEvent::Move {
            at,
            pointer_id: pid,
        }
    };
    match step_gesture(&mut rt, event) {
        GestureEffect::Begin { at, .. } => begin_drag.call(at),
        GestureEffect::Track { at } => track_pointer_move(&mut rt, at, current_mods),
        GestureEffect::Drop { at: point } => finish_drop(rt, point),
        _ => {}
    }
}

fn handle_pointer_up<T: DndPayload>(mut rt: DraggableRuntime<T>, evt: PointerEvent) {
    let Some(owner_pid) = active_pointer_id(*rt.phase.peek()) else {
        return;
    };
    let pid = PointerId(evt.pointer_id());
    if pid != owner_pid {
        return;
    }
    let current_mods = evt.modifiers();
    if rt.press.read().mods != current_mods {
        rt.press.write().mods = current_mods;
    }
    let GestureEffect::Drop { at: point } = step_gesture(
        &mut rt,
        GestureEvent::Up {
            at: pointer_client(&evt),
            pointer_id: pid,
        },
    ) else {
        return;
    };
    finish_drop(rt, point);
}

fn handle_pointer_leave<T: DndPayload>(mut rt: DraggableRuntime<T>, evt: PointerEvent) {
    let current_phase = *rt.phase.peek();
    if let GesturePhase::Pressed { pointer_id, .. } = current_phase {
        if pointer_id == PointerId(evt.pointer_id()) && !*rt.captured.peek() {
            let mounted = rt.node.read().clone();
            let held = mounted.is_some_and(|n| platform::capture_pointer(&n, pointer_id));
            if held {
                rt.captured.set(true);
            } else {
                let _ = step_gesture(&mut rt, GestureEvent::Cancel);
            }
        }
    }
}

fn handle_touch_move<T: DndPayload>(
    rt: DraggableRuntime<T>,
    evt: TouchEvent,
    abort_pointer: Callback<CancelReason>,
) {
    if evt.touches().len() > 1 {
        if *rt.phase.peek() != GesturePhase::Idle && rt.press.read().kind == PointerKind::Touch {
            abort_pointer.call(CancelReason::PointerCancelled);
        }
        return;
    }
    if matches!(*rt.phase.peek(), GesturePhase::Dragging { .. }) {
        evt.prevent_default();
    }
}

pub(super) fn use_pointer_handlers<T: DndPayload>(
    mut rt: DraggableRuntime<T>,
    lifecycle: PointerLifecycle,
    pointer_payload: Rc<T>,
    activation_constraint: Option<ActivationConstraint>,
    on_click_cb: Option<Callback<MouseEvent>>,
) -> PointerHandlers {
    let PointerLifecycle {
        source_completion,
        abort_pointer,
        window_signals,
    } = lifecycle;

    let begin_drag = use_callback(move |at: Point| {
        handle_begin_drag(rt, at, &pointer_payload, source_completion, window_signals);
    });

    let on_pointer_down = use_callback(move |evt: PointerEvent| {
        handle_pointer_down(rt, evt, abort_pointer);
    });

    let on_pointer_move = use_callback(move |evt: PointerEvent| {
        handle_pointer_move(rt, evt, activation_constraint.as_ref(), begin_drag);
    });

    let on_pointer_up = use_callback(move |evt: PointerEvent| {
        handle_pointer_up(rt, evt);
    });

    let on_pointer_cancel = use_callback(move |evt: PointerEvent| {
        if active_pointer_id(*rt.phase.peek()) == Some(PointerId(evt.pointer_id())) {
            abort_pointer.call(CancelReason::PointerCancelled);
        }
    });

    let on_lost_pointer_capture = use_callback(move |evt: PointerEvent| {
        if active_pointer_id(*rt.phase.peek()) == Some(PointerId(evt.pointer_id())) {
            abort_pointer.call(CancelReason::PointerCancelled);
        }
    });

    // Capture on early leave so moves/release still arrive; if capture fails,
    // cancel so a later hover cannot start a drag with no button held.
    let on_pointer_leave = use_callback(move |evt: PointerEvent| {
        handle_pointer_leave(rt, evt);
    });

    let on_click = use_callback(move |evt: MouseEvent| {
        if *rt.swallow_click.read() {
            rt.swallow_click.set(false);
            evt.prevent_default();
            evt.stop_propagation();
            return;
        }
        if let Some(cb) = &on_click_cb {
            cb.call(evt);
        }
    });

    // `touch-action` is only checked at gesture start; `prevent_default()` on
    // non-passive `touchmove` keeps the browser from starting a pan mid-drag.
    let on_touch_move = use_callback(move |evt: TouchEvent| {
        handle_touch_move(rt, evt, abort_pointer);
    });

    // Suppress Android's long-press context menu during an active gesture.
    let on_context_menu = use_callback(move |evt: MouseEvent| {
        if !matches!(*rt.phase.peek(), GesturePhase::Idle) {
            evt.prevent_default();
        }
    });

    let on_legacy_hold = use_callback(move |pid: PointerId| {
        if let GestureEffect::Begin { at, .. } =
            step_gesture(&mut rt, GestureEvent::Hold { pointer_id: pid })
        {
            begin_drag.call(at);
        }
    });

    let on_constraint_hold = use_callback(move |trigger: HoldTrigger| {
        if rt.press.read().max_travel <= trigger.tolerance {
            if let GestureEffect::Begin { at, .. } = step_gesture(
                &mut rt,
                GestureEvent::Hold {
                    pointer_id: trigger.pointer_id,
                },
            ) {
                begin_drag.call(at);
            }
        }
    });

    PointerHandlers {
        on_pointer_down,
        on_pointer_move,
        on_pointer_up,
        on_pointer_cancel,
        on_lost_pointer_capture,
        on_pointer_leave,
        on_click,
        on_touch_move,
        on_context_menu,
        on_legacy_hold,
        on_constraint_hold,
    }
}
