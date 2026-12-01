use dioxus::core::AttributeValue;
use dioxus::html::MountedData;
use dioxus::prelude::*;
use futures_util::StreamExt;

use std::rc::Rc;

use crate::core::hooks::{use_dnd, use_zone_registry, SettleFlag};
use crate::core::monitor::CancelReason;
use crate::core::session::DragCompletion;
use crate::core::state::DragStart;
use crate::core::strings::use_dnd_strings;
use crate::core::types::{
    effective_effect, Direction, DragId, DragMode, DragSessionId, DropEffect, Point, PointerId,
    PointerKind, Rect, Step, TouchSense, ZoneId,
};
use crate::core::world::use_joined_window;
use crate::core::{
    platform, transition_with, ActivationPolicy, GestureEffect, GestureEvent, GesturePhase,
    Promotion,
};

use super::delivery::{
    deliver_drop, drop_query, resolve_drag_target, update_drag_hover, DropCompletion, DropDelivery,
    SettleRoute, RELEASE_RECOVERY_MOVES,
};
use super::handle::{HandleMount, PendingActivation};
use super::pointer::{pointer_client, primary_press, touch_style, HoldTimer, HOLD_DELAY};
use super::{merge_style_invariant_last, take_attribute, ActivatorContext, CAPTURE_SHIELD_Z_INDEX};

#[derive(Debug, Clone, Copy, PartialEq)]
enum NavKey {
    Next,
    Prev,
    Descend,
    Ascend,
}

/// Mirrors horizontal arrows under RTL per the WAI-ARIA tree convention.
fn nav_key(key: &Key, dir: Direction) -> Option<NavKey> {
    Some(match (key, dir) {
        (Key::ArrowDown, _) => NavKey::Next,
        (Key::ArrowUp, _) => NavKey::Prev,
        (Key::ArrowRight, Direction::Ltr) | (Key::ArrowLeft, Direction::Rtl) => NavKey::Descend,
        (Key::ArrowLeft, Direction::Ltr) | (Key::ArrowRight, Direction::Rtl) => NavKey::Ascend,
        _ => return None,
    })
}

fn keyboard_drop_points(rect: Option<Rect>) -> Point {
    rect.map_or_else(Point::default, |r| r.center())
}

fn grab_offset_from_rect(client: Point, rect: Rect, fallback: Point) -> Point {
    if rect.is_finite() && (rect.width > 0.0 || rect.height > 0.0) {
        client - rect.origin()
    } else {
        fallback
    }
}

fn active_pointer_id(phase: GesturePhase) -> Option<PointerId> {
    match phase {
        GesturePhase::Pressed { pointer_id, .. } | GesturePhase::Dragging { pointer_id, .. } => {
            Some(pointer_id)
        }
        GesturePhase::Idle => None,
    }
}

fn finish_pointer_source<T: Clone + 'static>(
    membership: Option<crate::core::world::JoinedWindow<T>>,
    dnd: &mut crate::core::state::DndContext<T>,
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

/// Non-render gesture tracking fields bundled into one copy value to reset atomically.
#[derive(Clone, Copy)]
struct PressState {
    kind: PointerKind,
    offset: Point,
    /// Measured at press time so `match_source` overlays avoid a multi-frame pop-in at pickup.
    rect: Option<Rect>,
    /// High-water travel distance so moving out and back in cannot revalidate a delay tolerance.
    max_travel: f64,
    measure_generation: u64,
    empty_held_moves: u8,
    mods: Modifiers,
}

impl Default for PressState {
    fn default() -> Self {
        Self {
            kind: PointerKind::default(),
            offset: Point::default(),
            rect: None,
            max_travel: 0.0,
            measure_generation: 0,
            empty_held_moves: 0,
            mods: Modifiers::empty(),
        }
    }
}

impl PressState {
    fn reset_preserving_generation(&mut self) {
        let next_gen = self.measure_generation.wrapping_add(1);
        *self = Self {
            measure_generation: next_gen,
            ..Self::default()
        };
    }
}

/// Wraps its children in a focusable pointer/keyboard drag source and pushes
/// `payload` into the shared context on drag start.
///
/// Forwarded attributes apply to the wrapper div. Sets `data-dragging="true"`
/// while this source's drag is in flight and `data-disabled="true"` when
/// `disabled`; both attributes are omitted otherwise.
#[component]
pub fn Draggable<T: Clone + PartialEq + 'static>(
    /// The value delivered to whichever `DropZone` receives this drag.
    payload: T,
    /// Stable source identity. Auto-generated once per mounted draggable.
    #[props(default)]
    drag_id: Option<DragId>,
    /// The zone this item currently lives in (reported in `DropOutcome::from`).
    #[props(default)]
    zone: Option<ZoneId>,
    /// Drop effect. Defaults to `Move`.
    #[props(default)]
    effect: DropEffect,
    /// Disable dragging without unmounting.
    #[props(default)]
    disabled: bool,
    /// Composable activation policy (defaults to 8 px surface distance).
    #[props(default)]
    activation: ActivationPolicy,
    /// Touch scroll-vs-drag policy ([`TouchSense::Auto`] default; pens follow
    /// touch rules, mice are unaffected).
    #[props(default)]
    touch: TouchSense,
    /// Human label used in screen-reader announcements ("Picked up {label}").
    #[props(default)]
    label: Option<String>,
    /// Fired when a drag begins.
    #[props(default)]
    on_drag_start: Option<EventHandler<()>>,
    /// Fired when the drag ends with a [`DragCompletion`] (`Dropped` or
    /// `Cancelled(CancelReason)`).
    #[props(default)]
    on_drag_end: Option<EventHandler<DragCompletion>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let auto_drag_id = use_hook(DragId::auto);
    let drag_id = drag_id.unwrap_or(auto_drag_id);
    rsx! {
        for keyed_drag_id in [drag_id] {
            DraggableInstance::<T> {
                key: "{keyed_drag_id.0}",
                payload: payload.clone(),
                drag_id: keyed_drag_id,
                zone,
                effect,
                disabled,
                activation: activation.clone(),
                touch,
                label: label.clone(),
                on_drag_start,
                on_drag_end,
                attributes: attributes.clone(),
                {children.clone()}
            }
        }
    }
}

#[component]
fn DraggableInstance<T: Clone + PartialEq + 'static>(
    payload: T,
    drag_id: DragId,
    zone: Option<ZoneId>,
    effect: DropEffect,
    disabled: bool,
    activation: ActivationPolicy,
    touch: TouchSense,
    label: Option<String>,
    on_drag_start: Option<EventHandler<()>>,
    on_drag_end: Option<EventHandler<DragCompletion>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut dnd = use_dnd::<T>();
    let registry = use_zone_registry::<T>();
    let settle_flag = try_use_context::<SettleFlag<T>>();
    let membership = use_joined_window::<T>();
    let strings = use_dnd_strings();

    let is_manual_activation = activation.is_manual();
    let uses_handle = activation.uses_handle();
    let surface = matches!(activation, ActivationPolicy::Surface(_));
    let activation_constraint = activation.constraint().cloned();
    let activation_threshold = activation_constraint
        .as_ref()
        .and_then(|c| c.distance())
        .unwrap_or(f64::INFINITY);
    let activation_delays = activation_constraint
        .as_ref()
        .map(|c| c.delays())
        .unwrap_or_default();
    let has_activation_delay = !activation_delays.is_empty();

    let mut pending_activation = use_hook(|| CopyValue::new(PendingActivation::default()));
    let handle_mount = use_hook(|| CopyValue::new(HandleMount::default()));
    let kb_payload = payload.clone();
    let pointer_payload = payload.clone();
    let attr_payload = payload.clone();
    let kb_label = label.clone();
    let mount_payload = payload.clone();
    let mut phase = use_signal(|| GesturePhase::Idle);
    // Local copy of the owned drag session; guards async measurements and teardown.
    let mut session = use_hook(|| CopyValue::new(None::<DragSessionId>));
    let mut captured = use_signal(|| false);
    let mut hold_pid = use_signal(|| None::<PointerId>);
    let mut press = use_hook(|| CopyValue::new(PressState::default()));
    let mut node = use_hook(|| CopyValue::new(None::<Rc<MountedData>>));
    let mut step = move |event: GestureEvent, threshold: f64| -> GestureEffect {
        let promotion = if touch == TouchSense::Auto && press.read().kind != PointerKind::Mouse {
            Promotion::HoldOrSideways
        } else {
            Promotion::Distance
        };
        let previous = *phase.peek();
        let (next, fx) = transition_with(previous, event, threshold, promotion);
        // Skip no-op writes so unchanged `pointermove` steps do not re-render.
        if next != previous {
            phase.set(next);
        }
        if hold_pid.peek().is_some() && !matches!(next, GesturePhase::Pressed { .. }) {
            hold_pid.set(None);
        }
        // `phase` is already `Idle`, so a synchronous `lostpointercapture` from release is a no-op.
        if matches!(next, GesturePhase::Idle) {
            if let Some(pointer_id) = active_pointer_id(previous) {
                let mounted = node.read().clone();
                if let Some(n) = mounted {
                    platform::release_pointer(&n, pointer_id);
                }
                if *captured.peek() {
                    captured.set(false);
                }
            }
        }
        fx
    };
    let mut swallow_click = use_hook(|| CopyValue::new(false));
    // Tracks focus on this element itself (not nested inputs), since `focus` does not bubble.
    let mut has_focus = use_hook(|| CopyValue::new(false));
    let mut cancel_watch = use_hook(|| CopyValue::new(None::<platform::CancelWatch>));
    let mut attributes = attributes;
    let tabindex = take_attribute(&mut attributes, "tabindex").unwrap_or(AttributeValue::Int(
        if disabled || !surface { -1 } else { 0 },
    ));
    super::protect_attributes(
        &mut attributes,
        &[
            "data-dragging",
            "data-disabled",
            "onmounted",
            "onpointerdown",
            "onpointermove",
            "onpointerup",
            "onpointercancel",
            "onlostpointercapture",
            "onpointerleave",
            "onclick",
            "onfocus",
            "onblur",
            "ontouchmove",
            "oncontextmenu",
            "role",
            "aria-roledescription",
            "onkeydown",
            "onfocusout",
        ],
    );
    let style = merge_style_invariant_last(
        &mut attributes,
        touch_style(touch),
        &[
            "touch-action",
            "user-select",
            "-webkit-user-select",
            "-webkit-touch-callout",
        ],
    );

    let source_completion = use_callback(move |result: DragCompletion| {
        let pointer_id = phase.try_peek().ok().and_then(|p| match *p {
            GesturePhase::Dragging { pointer_id, .. } => Some(pointer_id),
            _ => None,
        });
        if let Ok(mut p) = phase.try_write() {
            *p = GesturePhase::Idle;
        }
        if let Ok(mut s) = session.try_write() {
            *s = None;
        }
        if let Some(pointer_id) = pointer_id {
            let mounted = node.try_read().ok().and_then(|n| n.clone());
            if let Some(n) = mounted {
                platform::release_pointer(&n, pointer_id);
            }
        }
        if let Ok(mut c) = captured.try_write() {
            *c = false;
        }
        if let Ok(mut w) = cancel_watch.try_write() {
            *w = None;
        }
        if let Ok(mut h) = hold_pid.try_write() {
            *h = None;
        }
        if let Ok(mut p) = press.try_write() {
            p.reset_preserving_generation();
        }
        if let Some(h) = &on_drag_end {
            h.call(result);
        }
    });
    let abort_pointer = use_callback(move |reason: CancelReason| {
        let Some(pointer_id) = active_pointer_id(*phase.peek()) else {
            return;
        };
        let mounted = node.read().clone();
        if let Some(n) = mounted {
            platform::release_pointer(&n, pointer_id);
        }
        if step(GestureEvent::Cancel, activation_threshold) == GestureEffect::Abort {
            // Snapshot before finishing so the read guard drops before `source_completion` writes `session`.
            let cancelled = *session.read();
            if let Some(id) = cancelled {
                finish_pointer_source(membership, &mut dnd, id, DragCompletion::Cancelled(reason));
            }
        }
    });
    // Window listeners run outside the Dioxus runtime and forward reasons here.
    let cancels = use_coroutine(
        move |mut reasons: UnboundedReceiver<CancelReason>| async move {
            while let Some(reason) = reasons.next().await {
                abort_pointer.call(reason);
            }
        },
    );
    let cancel_keyboard_drag = use_callback({
        let strings = strings.clone();
        move |reason: CancelReason| {
            if !dnd.alive()
                || !dnd.dragging_peek()
                || dnd.mode_peek() != DragMode::Keyboard
                || dnd.drag_id_peek() != Some(drag_id)
            {
                return;
            }
            let active_session = session.try_read().ok().and_then(|s| *s);
            let completion = DragCompletion::Cancelled(reason);
            match membership {
                Some(joined) => {
                    joined.world.finish_active(active_session, completion);
                    if active_session.is_none() {
                        if let Some(h) = &on_drag_end {
                            h.call(completion);
                        }
                    }
                }
                None => match active_session {
                    Some(id) => {
                        let _ = dnd.cancel_session(id, reason);
                    }
                    None => {
                        dnd.cancel_with_reason(reason);
                        if let Some(h) = &on_drag_end {
                            h.call(completion);
                        }
                    }
                },
            }
            dnd.announce((strings.cancelled)());
        }
    });
    let mut activator_ctx = use_context_provider(|| ActivatorContext {
        pending: pending_activation,
        mount: handle_mount,
        cancel: cancel_keyboard_drag,
    });
    use_drop(move || {
        if !dnd.alive() {
            return;
        }
        cancel_keyboard_drag.call(CancelReason::SourceUnmounted);
        let Some(id) = session.try_read().ok().and_then(|s| *s) else {
            return;
        };
        finish_pointer_source(
            membership,
            &mut dnd,
            id,
            DragCompletion::Cancelled(CancelReason::SourceUnmounted),
        );
    });
    use_effect(use_reactive!(|disabled| {
        if disabled {
            if *pending_activation.read() == PendingActivation::Keyboard {
                pending_activation.set(PendingActivation::None);
            }
            let active_session = session.try_read().ok().and_then(|s| *s);
            if let Some(id) = active_session {
                if dnd.alive() && dnd.is_session(id) && dnd.mode_peek() == DragMode::Keyboard {
                    finish_pointer_source(
                        membership,
                        &mut dnd,
                        id,
                        DragCompletion::Cancelled(CancelReason::User),
                    );
                }
            }
        }
    }));

    let begin_drag = use_callback(move |at: Point| {
        let press_snapshot = *press.read();
        let id = dnd.start_tracked_with_metadata(
            drag_id,
            DragStart::new(pointer_payload.clone(), at)
                .with_source(zone)
                .with_grab(press_snapshot.offset)
                .with_effect(effect)
                .with_pointer_kind(press_snapshot.kind)
                .with_source_rect(press_snapshot.rect),
            source_completion,
        );
        if !dnd.is_session(id) {
            return;
        }
        dnd.set_proposed_effect(effective_effect(effect, press_snapshot.mods));
        session.set(Some(id));
        // Mouse/pen drags fire a trailing `click` on release; touch does not.
        if press_snapshot.kind != PointerKind::Touch {
            swallow_click.set(true);
        }
        // Capture mouse only on promotion so plain child clicks/double-clicks are not redirected.
        let mounted = node.read().clone();
        let already_captured = *captured.peek();
        if let (GesturePhase::Dragging { pointer_id, .. }, Some(n), false) =
            (*phase.peek(), mounted, already_captured)
        {
            captured.set(platform::capture_pointer(&n, pointer_id));
        }
        cancel_watch.set(Some(platform::watch_for_cancel(cancels.tx())));
        if press_snapshot.rect.is_none() {
            let mounted = node.read().clone();
            if let Some(m) = mounted {
                let mut dnd = dnd;
                spawn(async move {
                    if let Ok(r) = m.get_client_rect().await {
                        if dnd.is_session(id) {
                            dnd.set_source_rect(Some(Rect::new(
                                r.origin.x,
                                r.origin.y,
                                r.size.width,
                                r.size.height,
                            )));
                        }
                    }
                });
            }
        }
        match membership {
            Some(j) => {
                j.world.begin_from(j.key);
                j.world.update_modifiers(press_snapshot.mods);
                j.world.refresh_all_rects();
            }
            None => registry.refresh_rects(),
        }
        if let Some(h) = &on_drag_start {
            h.call(());
        }
    });

    let mut deliver_to = move |target: ZoneId, point: Point, effect: DropEffect| -> DropDelivery {
        // Snapshot before `deliver_drop`, which may synchronously run `source_completion` and write `session`.
        let active_session = *session.read();
        match membership {
            Some(joined) => deliver_drop(
                registry,
                &mut dnd,
                SettleRoute::world(settle_flag, &joined.world, joined.key),
                DropCompletion::World {
                    world: &joined.world,
                    session: active_session,
                },
                target,
                point,
                effect,
            ),
            None => deliver_drop(
                registry,
                &mut dnd,
                SettleRoute::local(settle_flag),
                match active_session {
                    Some(session) => DropCompletion::Local(session),
                    None => DropCompletion::None,
                },
                target,
                point,
                effect,
            ),
        }
    };

    let mut finish_drop = move |point: Point| {
        let Some(id) = *session.read() else {
            return;
        };
        dnd.update_pointer(point);
        if !dnd.is_session(id) {
            return;
        }
        let current_mods = press.read().mods;
        if let Some(joined) = membership {
            joined.sync_global_pointer(point);
            joined.world.update_modifiers(current_mods);
        }
        let effect = effective_effect(effect, current_mods);
        dnd.set_proposed_effect(effect);
        if let Some(j) = membership {
            if let Some((rec, local)) = j.foreign_window_under(point) {
                let mut dnd = dnd;
                spawn(async move {
                    if !dnd.is_session(id) || !j.world.is_drag_session(id) {
                        return;
                    }
                    let query = dnd
                        .payload_peek()
                        .map(|payload| drop_query(&dnd, payload, effect));
                    let mut target = query.as_ref().and_then(|query| {
                        rec.registry
                            .resolve(query, local, j.world.active_rect_in(rec, local), 0.0)
                            .map(|(zone, _)| zone)
                    });
                    if target.is_none() {
                        rec.registry.measure_all().await;
                        if !dnd.is_session(id) || !j.world.is_drag_session(id) {
                            return;
                        }
                        let query = dnd
                            .payload_peek()
                            .map(|payload| drop_query(&dnd, payload, effect));
                        target = query.as_ref().and_then(|query| {
                            rec.registry
                                .resolve(
                                    query,
                                    local,
                                    j.world.active_rect_in(rec, local),
                                    rec.registry.release_policy().recovery_radius,
                                )
                                .map(|(zone, _)| zone)
                        });
                    }
                    if !dnd.is_session(id) || !j.world.is_drag_session(id) {
                        return;
                    }
                    let delivery = target
                        .map(|t| {
                            deliver_drop(
                                rec.registry,
                                &mut dnd,
                                SettleRoute::world(Some(rec.settle), &j.world, rec.key),
                                DropCompletion::World {
                                    world: &j.world,
                                    session: Some(id),
                                },
                                t,
                                local,
                                effect,
                            )
                        })
                        .unwrap_or(DropDelivery::Rejected);
                    if delivery == DropDelivery::Rejected {
                        finish_pointer_source(
                            Some(j),
                            &mut dnd,
                            id,
                            DragCompletion::Cancelled(CancelReason::NoTarget),
                        );
                    }
                });
                return;
            }
        }
        let cached_target = resolve_drag_target(registry, &dnd, point, effect, 0.0);
        if let Some(target) = cached_target {
            if deliver_to(target, point, effect) != DropDelivery::Rejected {
                return;
            }
        }
        spawn(async move {
            registry.measure_all().await;
            if !dnd.is_session(id)
                || membership.is_some_and(|joined| !joined.world.is_drag_session(id))
            {
                return;
            }
            let target = resolve_drag_target(
                registry,
                &dnd,
                point,
                effect,
                registry.release_policy().recovery_radius,
            );
            let delivery = match target {
                Some(t) => deliver_to(t, point, effect),
                None => DropDelivery::Rejected,
            };
            if delivery == DropDelivery::Rejected {
                finish_pointer_source(
                    membership,
                    &mut dnd,
                    id,
                    DragCompletion::Cancelled(CancelReason::NoTarget),
                );
            }
        });
    };

    rsx! {
        div {
            style: style,
            "data-dragging": if dnd.dragging()
                && (dnd.drag_id() == Some(drag_id)
                    || (!dnd.has_explicit_drag_id()
                        && dnd.payload().as_ref() == Some(&attr_payload)))
            { "true" },
            "data-disabled": if disabled { "true" },
            onmounted: move |evt: Event<MountedData>| {
                let m: Rc<MountedData> = evt.data();
                node.set(Some(m.clone()));
                if !disabled && dnd.claim_refocus(&mount_payload) {
                    if uses_handle {
                        activator_ctx.focus_or_defer();
                    } else {
                        spawn(async move {
                            let _ = m.set_focus(true).await;
                        });
                    }
                }
            },
            onpointerdown: move |evt: PointerEvent| {
                let pid = PointerId(evt.pointer_id());
                let handle_match = *pending_activation.read() == PendingActivation::Pointer(pid);
                // Always consume the handle token before early returns so a rejected
                // press cannot authorize a later mouse press reusing the same pointer id.
                if *pending_activation.read() != PendingActivation::None {
                    pending_activation.set(PendingActivation::None);
                }
                let kind = PointerKind::from_pointer_type(&evt.pointer_type());
                if !primary_press(&evt) {
                    // Second touch finger during a touch gesture is a pinch; cancel and yield to page.
                    let gesture = *phase.peek();
                    if gesture != GesturePhase::Idle
                        && active_pointer_id(gesture) != Some(pid)
                        && press.read().kind == PointerKind::Touch
                        && kind == PointerKind::Touch
                    {
                        abort_pointer.call(CancelReason::PointerCancelled);
                    }
                    return;
                }
                swallow_click.set(false);
                if disabled || is_manual_activation || (uses_handle && !handle_match) {
                    return;
                }
                // Recover from a stale `Dragging` phase (e.g. untracked end); `(Dragging, Down)` is inert.
                if !dnd.dragging_peek() && matches!(*phase.peek(), GesturePhase::Dragging { .. }) {
                    let _ = step(GestureEvent::Cancel, activation_threshold);
                }
                // Retire any prior session still awaiting async release measurement,
                // without letting a second primary device steal a live `Dragging` session.
                if !matches!(*phase.peek(), GesturePhase::Dragging { .. }) {
                    // Bind outside `if let` (edition 2021 keeps scrutinee temporaries alive);
                    // `finish_pointer_source` synchronously runs `source_completion` -> `session.set(None)` (AlreadyBorrowed).
                    let stale = *session.read();
                    if let Some(id) = stale {
                        finish_pointer_source(
                            membership,
                            &mut dnd,
                            id,
                            DragCompletion::Cancelled(CancelReason::Replaced),
                        );
                    }
                }
                // Ignore concurrent pointers before mutating press state or pointer capture.
                if !matches!(*phase.peek(), GesturePhase::Idle) {
                    return;
                }
                // Prevent `tabindex=0` from taking mouse focus (which lingers on reused
                // nodes after drop); Tab focus and inner `click` events still fire.
                evt.prevent_default();
                evt.stop_propagation();
                // Defer mouse capture until drag promotion/leave so child clicks work;
                // capture touch/pen immediately while implicit capture is pending.
                let mounted = node.read().clone();
                captured.set(match (kind, mounted.as_ref()) {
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
                    let mut p = press.write();
                    p.measure_generation = p.measure_generation.wrapping_add(1);
                    p.kind = kind;
                    p.max_travel = 0.0;
                    p.empty_held_moves = 0;
                    p.mods = evt.modifiers();
                    p.measure_generation
                };
                if let Some(m) = mounted {
                    if let Some(rect) = platform::client_rect(&m) {
                        let mut p = press.write();
                        p.rect = Some(rect);
                        p.offset = grab_offset_from_rect(client_at, rect, fallback_offset);
                    } else {
                        {
                            let mut p = press.write();
                            p.rect = None;
                            p.offset = fallback_offset;
                        }
                        let mut dnd = dnd;
                        spawn(async move {
                            if let Ok(r) = m.get_client_rect().await {
                                if !press
                                    .try_read()
                                    .is_ok_and(|p| p.measure_generation == measurement_generation)
                                {
                                    return;
                                }
                                let rect = Rect::new(
                                    r.origin.x,
                                    r.origin.y,
                                    r.size.width,
                                    r.size.height,
                                );
                                let grab = grab_offset_from_rect(client_at, rect, fallback_offset);
                                {
                                    let Ok(mut p) = press.try_write() else {
                                        return;
                                    };
                                    p.rect = Some(rect);
                                    p.offset = grab;
                                }
                                let active_id = session.try_read().ok().and_then(|s| *s);
                                if let Some(active_id) = active_id {
                                    if dnd.alive() && dnd.is_session(active_id) {
                                        dnd.set_source_rect(Some(rect));
                                        dnd.set_grab(grab);
                                    }
                                }
                            }
                        });
                    }
                } else {
                    let mut p = press.write();
                    p.rect = None;
                    p.offset = fallback_offset;
                }
                let _ = step(
                    GestureEvent::Down { at: client_at, pointer_id: pid },
                    activation_threshold,
                );
                let legacy_touch_hold = !has_activation_delay
                    && touch == TouchSense::Auto
                    && kind != PointerKind::Mouse;
                if (has_activation_delay || legacy_touch_hold)
                    && matches!(*phase.peek(), GesturePhase::Pressed { pointer_id, .. } if pointer_id == pid)
                {
                    hold_pid.set(Some(pid));
                }
            },
            onpointermove: move |evt: PointerEvent| {
                let current_phase = *phase.peek();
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
                        let current_max = press.read().max_travel;
                        if travel > current_max {
                            press.write().max_travel = travel;
                            travel
                        } else {
                            current_max
                        }
                    };
                    if let Some(constraint) = &activation_constraint {
                        if constraint.exceeded_delay_tolerance(max_travel, 0.0) {
                            hold_pid.set(None);
                            if constraint.distance().is_none() {
                                let _ = step(GestureEvent::Cancel, activation_threshold);
                                return;
                            }
                        }
                    }
                }
                let current_mods = evt.modifiers();
                if press.read().mods != current_mods {
                    press.write().mods = current_mods;
                }
                if let Some(joined) = membership {
                    joined.world.update_modifiers(current_mods);
                }
                let released = if matches!(*phase.peek(), GesturePhase::Dragging { .. })
                    && evt.held_buttons().is_empty()
                {
                    let streak = press.read().empty_held_moves.saturating_add(1);
                    press.write().empty_held_moves = streak;
                    streak >= RELEASE_RECOVERY_MOVES
                } else {
                    if press.read().empty_held_moves != 0 {
                        press.write().empty_held_moves = 0;
                    }
                    false
                };
                let event = if released {
                    GestureEvent::Up { at, pointer_id: pid }
                } else {
                    GestureEvent::Move { at, pointer_id: pid }
                };
                match step(event, activation_threshold) {
                    GestureEffect::Begin { at, .. } => begin_drag.call(at),
                    GestureEffect::Track { at } => {
                        let Some(id) = *session.read() else {
                            return;
                        };
                        dnd.update_pointer(at);
                        if !dnd.is_session(id) {
                            return;
                        }
                        let proposed = effective_effect(effect, current_mods);
                        dnd.set_proposed_effect(proposed);
                        update_drag_hover(registry, &mut dnd, membership, at, proposed);
                    }
                    GestureEffect::Drop { at: point } => finish_drop(point),
                    _ => {}
                }
            },
            onpointerup: move |evt: PointerEvent| {
                let Some(owner_pid) = active_pointer_id(*phase.peek()) else {
                    return;
                };
                let pid = PointerId(evt.pointer_id());
                if pid != owner_pid {
                    return;
                }
                let current_mods = evt.modifiers();
                if press.read().mods != current_mods {
                    press.write().mods = current_mods;
                }
                if let Some(joined) = membership {
                    joined.world.update_modifiers(current_mods);
                }
                let GestureEffect::Drop { at: point } = step(
                    GestureEvent::Up { at: pointer_client(&evt), pointer_id: pid },
                    activation_threshold,
                ) else {
                    return;
                };
                finish_drop(point);
            },
            onpointercancel: move |evt: PointerEvent| {
                if active_pointer_id(*phase.peek()) == Some(PointerId(evt.pointer_id())) {
                    abort_pointer.call(CancelReason::PointerCancelled);
                }
            },
            onlostpointercapture: move |evt: PointerEvent| {
                if active_pointer_id(*phase.peek()) == Some(PointerId(evt.pointer_id())) {
                    abort_pointer.call(CancelReason::PointerCancelled);
                }
            },
            // Capture on early leave so moves/release still arrive; if capture fails,
            // cancel so a later hover cannot start a drag with no button held.
            onpointerleave: move |evt: PointerEvent| {
                if let GesturePhase::Pressed { pointer_id, .. } = *phase.peek() {
                    if pointer_id == PointerId(evt.pointer_id()) && !*captured.peek() {
                        let mounted = node.read().clone();
                        let held =
                            mounted.is_some_and(|n| platform::capture_pointer(&n, pointer_id));
                        if held {
                            captured.set(true);
                        } else {
                            let _ = step(GestureEvent::Cancel, activation_threshold);
                        }
                    }
                }
            },
            onclick: move |evt: MouseEvent| {
                if *swallow_click.read() {
                    swallow_click.set(false);
                    evt.prevent_default();
                    evt.stop_propagation();
                }
            },
            onfocus: move |_| has_focus.set(true),
            onblur: move |_| {
                has_focus.set(false);
                cancel_keyboard_drag.call(CancelReason::User);
            },
            // `touch-action` is only checked at gesture start; `prevent_default()` on
            // non-passive `touchmove` keeps the browser from starting a pan mid-drag.
            ontouchmove: move |evt: TouchEvent| {
                if evt.touches().len() > 1 {
                    if *phase.peek() != GesturePhase::Idle
                        && press.read().kind == PointerKind::Touch
                    {
                        abort_pointer.call(CancelReason::PointerCancelled);
                    }
                    return;
                }
                if matches!(*phase.peek(), GesturePhase::Dragging { .. }) {
                    evt.prevent_default();
                }
            },
            // Suppress Android's long-press context menu during an active gesture.
            oncontextmenu: move |evt: Event<MouseData>| {
                if !matches!(*phase.peek(), GesturePhase::Idle) {
                    evt.prevent_default();
                }
            },
            // --- keyboard interaction ---------------------------------
            tabindex,
            role: if surface { Some("button") } else { None },
            aria_roledescription: if surface { Some("draggable") } else { None },
            onkeydown: move |evt: KeyboardEvent| {
                // Disarm stale pointer click suppression so Enter/Space on inner buttons still clicks.
                if *swallow_click.read() {
                    swallow_click.set(false);
                }
                let from_handle = *pending_activation.read() == PendingActivation::Keyboard;
                if from_handle {
                    pending_activation.set(PendingActivation::None);
                }
                if disabled || evt.is_composing() || !evt.default_action_enabled() {
                    return;
                }
                if is_manual_activation || (uses_handle && !from_handle) {
                    return;
                }
                if !from_handle && !*has_focus.read() {
                    return;
                }
                let registry = registry;
                let key = evt.key();
                let is_activate = crate::a11y::is_activation_key(&key);
                // Ignore key-repeat so holding Enter/Space cannot pick up and immediately drop.
                if is_activate && evt.is_auto_repeating() {
                    evt.prevent_default();
                    return;
                }
                let kb_drag = dnd.dragging_peek()
                    && dnd.mode_peek() == DragMode::Keyboard
                    && dnd.drag_id_peek() == Some(drag_id);

                if !dnd.dragging_peek() && is_activate {
                    evt.prevent_default();
                    evt.stop_propagation();
                    let id = dnd.start_tracked_with_metadata(
                        drag_id,
                        DragStart::new(kb_payload.clone(), Point::default())
                            .with_source(zone)
                            .with_effect(effect)
                            .with_mode(DragMode::Keyboard),
                        source_completion,
                    );
                    if !dnd.is_session(id)
                        || !dnd.dragging_peek()
                        || dnd.drag_id_peek() != Some(drag_id)
                        || dnd.mode_peek() != DragMode::Keyboard
                    {
                        return;
                    }
                    session.set(Some(id));
                    if let Some(joined) = membership {
                        joined.world.begin_from(joined.key);
                    }
                    // Refresh rects so arrow-key order follows visual layout.
                    registry.refresh_rects();
                    let name = kb_label.clone().unwrap_or_else(|| (strings.item)());
                    dnd.announce((strings.picked_up)(&name));
                    if let Some(h) = &on_drag_start {
                        h.call(());
                    }
                    return;
                }

                if !kb_drag {
                    return;
                }

                let active_effect = dnd.effect_peek();

                let nav = nav_key(&key, registry.direction());
                if let (Some(nav), Some(p)) = (nav, dnd.payload_peek()) {
                    evt.prevent_default();
                    evt.stop_propagation();
                    let over = dnd.over_peek();
                    let query = drop_query(&dnd, p, active_effect);
                    let next = match nav {
                        NavKey::Next => registry.step_sibling_query(over, &query, Step::Next),
                        NavKey::Prev => registry.step_sibling_query(over, &query, Step::Prev),
                        NavKey::Descend => over
                            .and_then(|z| registry.first_child_query(z, &query))
                            .or_else(|| registry.step_sibling_query(over, &query, Step::Next)),
                        NavKey::Ascend => over
                            .and_then(|z| registry.ascend(z))
                            .or_else(|| registry.step_sibling_query(over, &query, Step::Prev)),
                    };
                    if let Some(next) = next {
                        match membership {
                            Some(joined) => joined.enter(joined.location(next)),
                            None => dnd.enter(next),
                        }
                        let record = registry.get(next);
                        let name = record
                            .as_ref()
                            .and_then(|z| z.label.clone())
                            .unwrap_or_else(|| (strings.zone)(next));
                        let inside = record
                            .as_ref()
                            .and_then(|z| z.parent)
                            .and_then(|pid| registry.get(pid))
                            .and_then(|pz| pz.label);
                        match inside {
                            Some(parent) => dnd.announce((strings.over_inside)(&name, &parent)),
                            None => dnd.announce((strings.over)(&name)),
                        }
                    } else {
                        dnd.announce((strings.no_targets)());
                    }
                    return;
                }

                if is_activate {
                    evt.prevent_default();
                    evt.stop_propagation();
                    // Guard against a custom source entering an id outside this registry.
                    let target = dnd.over_peek().filter(|z| registry.contains(*z)).or_else(|| {
                        dnd.payload_peek().and_then(|payload| {
                            let query = drop_query(&dnd, payload, active_effect);
                            registry.step_zone_query(None, &query, Step::Next)
                        })
                    });
                    let Some(target) = target else {
                        dnd.announce((strings.no_target_selected)());
                        return;
                    };
                    if let Some(record) = registry.get(target) {
                        if let Some(payload) = dnd.payload_peek() {
                            let client = keyboard_drop_points(registry.cached_rect(target));
                            let active_session = session.try_read().ok().and_then(|s| *s);
                            let delivery = deliver_to(target, client, active_effect);
                            if !delivery.is_delivered() {
                                if delivery == DropDelivery::Rejected {
                                    dnd.announce((strings.no_target_selected)());
                                }
                                return;
                            }
                            if !dnd.dragging_peek() {
                                dnd.request_refocus(payload);
                            }
                            let name = record
                                .label
                                .unwrap_or_else(|| (strings.zone)(target));
                            dnd.announce((strings.dropped_in)(&name));
                            if active_session.is_none() {
                                if let Some(h) = &on_drag_end {
                                    h.call(DragCompletion::Dropped);
                                }
                            }
                        }
                    }
                    return;
                }

                if matches!(key, Key::Escape) {
                    evt.prevent_default();
                    evt.stop_propagation();
                    cancel_keyboard_drag.call(CancelReason::User);
                }
            },
            onfocusout: move |_| {
                has_focus.set(false);
                cancel_keyboard_drag.call(CancelReason::User);
            },
            ..attributes,
            // Pointer-capture substitute: bubbles off-element pointer events to the
            // handlers above when native capture is unavailable; gated on
            // `dnd.dragging()` so external completion never strands an input shield.
            if matches!(phase(), GesturePhase::Dragging { .. }) && dnd.dragging() && !captured() {
                div {
                    style: "position: fixed; inset: 0; z-index: {CAPTURE_SHIELD_Z_INDEX}; touch-action: none;",
                    aria_hidden: true,
                }
            }
            if let Some(pid) = hold_pid() {
                if activation_delays.is_empty() {
                    HoldTimer {
                        pointer_id: pid,
                        delay: HOLD_DELAY,
                        on_hold: move |pid| {
                            if let GestureEffect::Begin { at, .. } =
                                step(GestureEvent::Hold { pointer_id: pid }, activation_threshold)
                            {
                                begin_drag.call(at);
                            }
                        },
                    }
                } else {
                    for (timer_index, (duration, tolerance)) in
                        activation_delays.iter().copied().enumerate()
                    {
                        HoldTimer {
                            key: "{timer_index}-{duration.as_millis()}",
                            pointer_id: pid,
                            delay: duration,
                            on_hold: move |pid| {
                                if press.read().max_travel <= tolerance {
                                    if let GestureEffect::Begin { at, .. } = step(
                                        GestureEvent::Hold { pointer_id: pid },
                                        activation_threshold,
                                    ) {
                                        begin_drag.call(at);
                                    }
                                }
                            },
                        }
                    }
                }
            }
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_keys_mirror_under_rtl() {
        for dir in [Direction::Ltr, Direction::Rtl] {
            assert_eq!(nav_key(&Key::ArrowDown, dir), Some(NavKey::Next));
            assert_eq!(nav_key(&Key::ArrowUp, dir), Some(NavKey::Prev));
            assert_eq!(nav_key(&Key::Enter, dir), None);
        }
        assert_eq!(
            nav_key(&Key::ArrowRight, Direction::Ltr),
            Some(NavKey::Descend)
        );
        assert_eq!(
            nav_key(&Key::ArrowLeft, Direction::Ltr),
            Some(NavKey::Ascend)
        );
        assert_eq!(
            nav_key(&Key::ArrowRight, Direction::Rtl),
            Some(NavKey::Ascend)
        );
        assert_eq!(
            nav_key(&Key::ArrowLeft, Direction::Rtl),
            Some(NavKey::Descend)
        );
    }

    #[test]
    fn keyboard_drop_points_use_zone_center() {
        let rect = Rect::new(40.0, 80.0, 200.0, 100.0);
        assert_eq!(keyboard_drop_points(Some(rect)), Point::new(140.0, 130.0));
    }

    #[test]
    fn keyboard_drop_points_fall_back_to_origin_without_rect() {
        assert_eq!(keyboard_drop_points(None), Point::default());
    }

    #[test]
    fn grab_offset_from_rect_uses_wrapper_origin_and_falls_back_on_degenerate_rects() {
        let wrapper = Rect::new(468.0, 375.5, 144.0, 64.0);
        let client = Point::new(500.0, 410.0);
        let child_relative_fallback = Point::new(20.0, 14.0);
        assert_eq!(
            grab_offset_from_rect(client, wrapper, child_relative_fallback),
            Point::new(32.0, 34.5)
        );

        assert_eq!(
            grab_offset_from_rect(
                client,
                Rect::new(0.0, 0.0, 0.0, 0.0),
                child_relative_fallback
            ),
            child_relative_fallback
        );
        assert_eq!(
            grab_offset_from_rect(
                client,
                Rect::new(f64::NAN, 0.0, 144.0, 64.0),
                child_relative_fallback
            ),
            child_relative_fallback
        );
    }
}
