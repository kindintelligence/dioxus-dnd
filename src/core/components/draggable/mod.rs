//! Headless draggable hook ([`use_draggable_attrs`]) and [`Draggable`] wrapper component.

use crate::core::access::TryAccess;
use std::borrow::Cow;
use std::rc::Rc;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::hooks::{use_dnd, use_zone_registry, SettleFlag};
use crate::core::monitor::CancelReason;
use crate::core::registry::ZoneRegistry;
use crate::core::session::DragCompletion;
use crate::core::state::DndContext;
use crate::core::strings::use_dnd_strings;
use crate::core::types::{
    DndPayload, DragId, DragMode, DragSessionId, DropEffect, ElementTag, Point, PointerId,
    TouchSense, ZoneId,
};
use crate::core::world::{use_joined_window, JoinedWindow};
use crate::core::{platform, ActivationPolicy, GesturePhase};

use super::delivery::{deliver_drop, DropCompletion, DropDelivery, SettleRoute};
use super::handle::{HandleMount, PendingActivation};
use super::pointer::touch_style;
use super::{
    merge_style_invariant_last, take_attribute, ActivatorContext, DRAGGABLE_INVARIANT_STYLE_PROPS,
    DRAGGABLE_PROTECTED_ATTRS,
};

mod keyboard;
mod options;
mod pointer_handlers;
#[cfg(test)]
mod tests;

pub use options::{DraggableAttrs, DraggableOptions};

use keyboard::{use_cancel_keyboard_drag, use_keyboard_handlers};
use options::{suppresses_button_role, DefaultRole, PressState};
use pointer_handlers::{finish_pointer_source, use_pointer_handlers, use_pointer_lifecycle};

/// Shared `Copy` handles and configuration passed across draggable pointer,
/// keyboard, and lifecycle helpers without cloning `T`.
struct DraggableRuntime<T: DndPayload> {
    drag_id: DragId,
    zone: Option<ZoneId>,
    effect: DropEffect,
    disabled: bool,
    is_manual_activation: bool,
    uses_handle: bool,
    touch: TouchSense,
    activation_threshold: f64,
    has_activation_delay: bool,
    dnd: DndContext<T>,
    registry: ZoneRegistry<T>,
    settle_flag: Option<SettleFlag<T>>,
    membership: Option<JoinedWindow<T>>,
    pending_activation: CopyValue<PendingActivation>,
    phase: Signal<GesturePhase>,
    session: CopyValue<Option<DragSessionId>>,
    captured: platform::PointerCapture,
    hold_pid: Signal<Option<PointerId>>,
    press: CopyValue<PressState>,
    node: CopyValue<Option<Rc<MountedData>>>,
    swallow_click: CopyValue<bool>,
    has_focus: CopyValue<bool>,
    window_watch: CopyValue<Option<platform::WindowWatch>>,
    payload_resolver: Option<Callback<(), T>>,
    on_drag_start: Option<EventHandler<()>>,
    on_drag_end: Option<EventHandler<DragCompletion>>,
}

impl<T: DndPayload> Clone for DraggableRuntime<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: DndPayload> Copy for DraggableRuntime<T> {}

impl<T: DndPayload> DraggableRuntime<T> {
    fn deliver_to(&mut self, target: ZoneId, point: Point, effect: DropEffect) -> DropDelivery {
        // Snapshot before `deliver_drop`, which may synchronously run `source_completion` and write `session`.
        let active_session = *self.session.read();
        match self.membership {
            Some(joined) => deliver_drop(
                self.registry,
                &mut self.dnd,
                SettleRoute::world(self.settle_flag, &joined.world, joined.key),
                DropCompletion::World {
                    world: &joined.world,
                    session: active_session,
                },
                target,
                point,
                effect,
            ),
            None => deliver_drop(
                self.registry,
                &mut self.dnd,
                SettleRoute::local(self.settle_flag),
                match active_session {
                    Some(session) => DropCompletion::Local(session),
                    None => DropCompletion::None,
                },
                target,
                point,
                effect,
            ),
        }
    }
}

/// Headless hook wiring pointer, touch, handle, and keyboard drag activation
/// without introducing a wrapper element.
///
/// Spread `..drag.attrs()` onto the element you render and include
/// `{drag.aux()}` inside its children for capture fallback and touch/delay hold
/// timers. Provides drag-handle activation context automatically so nested
/// [`crate::core::DragHandle`] components bind to this source.
#[must_use]
pub fn use_draggable_attrs<T: DndPayload>(options: DraggableOptions<T>) -> DraggableAttrs {
    let DraggableOptions {
        payload,
        drag_id,
        zone,
        effect,
        disabled,
        activation,
        touch,
        label,
        as_tag,
        tabindex,
        role,
        default_role,
        payload_resolver,
        on_drag_start,
        on_drag_end,
        on_click: on_click_cb,
    } = options;

    let auto_drag_id = use_hook(DragId::auto);
    let drag_id = drag_id.unwrap_or(auto_drag_id);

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
        .and_then(crate::core::ActivationConstraint::min_distance)
        .unwrap_or(f64::INFINITY);
    let activation_delays = activation_constraint
        .as_ref()
        .map(|c| c.delay_specs())
        .unwrap_or_default();
    let has_activation_delay = !activation_delays.is_empty();

    let mut pending_activation = use_hook(|| CopyValue::new(PendingActivation::default()));
    let handle_mount = use_hook(|| CopyValue::new(HandleMount::default()));
    // Share one `Rc<T>` across internal closures instead of deep-cloning `T` per render.
    let payload = Rc::new(payload);
    let kb_payload = Rc::clone(&payload);
    let pointer_payload = Rc::clone(&payload);
    let attr_payload = Rc::clone(&payload);
    let mount_payload = payload;
    let kb_label = label;
    let phase = use_signal(|| GesturePhase::Idle);
    // Local copy of the owned drag session; guards async measurements and teardown.
    let session = use_hook(|| CopyValue::new(None::<DragSessionId>));
    let captured = platform::use_pointer_capture();
    let hold_pid = use_signal(|| None::<PointerId>);
    let press = use_hook(|| CopyValue::new(PressState::default()));
    let mut node = use_hook(|| CopyValue::new(None::<Rc<MountedData>>));
    let swallow_click = use_hook(|| CopyValue::new(false));
    // Tracks focus on this element itself (not nested inputs), since `focus` does not bubble.
    let has_focus = use_hook(|| CopyValue::new(false));
    let window_watch = use_hook(|| CopyValue::new(None::<platform::WindowWatch>));

    let rt = DraggableRuntime {
        drag_id,
        zone,
        effect,
        disabled,
        is_manual_activation,
        uses_handle,
        touch,
        activation_threshold,
        has_activation_delay,
        dnd,
        registry,
        settle_flag,
        membership,
        pending_activation,
        phase,
        session,
        captured,
        hold_pid,
        press,
        node,
        swallow_click,
        has_focus,
        window_watch,
        payload_resolver,
        on_drag_start,
        on_drag_end,
    };

    let lifecycle = use_pointer_lifecycle(rt);
    let source_completion = lifecycle.source_completion;
    let cancel_keyboard_drag = use_cancel_keyboard_drag(rt, &strings);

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
        let Some(id) = session.try_read().while_alive().and_then(|s| *s) else {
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
            let active_session = session.try_read().while_alive().and_then(|s| *s);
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

    // A moved row is not remounted, so a keyboard drop's refocus is also claimed reactively.
    let claim_refocus = use_callback(move |()| {
        if disabled || !dnd.has_refocus_peek() {
            return;
        }
        let Some(mounted) = node.peek().clone() else {
            return;
        };
        let claimed = match payload_resolver {
            Some(resolver) => dnd.claim_refocus(&resolver.call(())),
            None => dnd.claim_refocus(&mount_payload),
        };
        if !claimed {
            return;
        }
        if uses_handle {
            activator_ctx.focus_or_defer();
        } else {
            spawn(async move {
                let _ = mounted.set_focus(true).await;
            });
        }
    });
    use_effect(move || {
        if dnd.has_refocus() {
            claim_refocus.call(());
        }
    });
    let on_mounted_cb = use_callback(move |m: Rc<MountedData>| {
        node.set(Some(m));
        claim_refocus.call(());
    });

    let pointer = use_pointer_handlers(
        rt,
        lifecycle,
        pointer_payload,
        activation_constraint,
        on_click_cb,
    );
    let kb = use_keyboard_handlers(
        rt,
        kb_payload,
        kb_label,
        strings,
        source_completion,
        cancel_keyboard_drag,
    );

    // Memoize per-source dragging state so starting/ending a drag only re-renders
    // the active source and compares payloads by reference without cloning `T`.
    let is_dragging_memo = use_memo(use_reactive!(|(
        drag_id,
        attr_payload,
        payload_resolver,
    )| {
        if !dnd.dragging() {
            return false;
        }
        if dnd.drag_id() == Some(drag_id) {
            return true;
        }
        if dnd.has_explicit_drag_id() {
            return false;
        }
        match payload_resolver {
            Some(resolver) => {
                // Evaluate resolver before acquiring `dnd`'s payload read guard.
                let expected = resolver.call(());
                dnd.with_payload(|active| active == Some(&expected))
            }
            None => dnd.with_payload(|active| active == Some(attr_payload.as_ref())),
        }
    }));
    let is_dragging = is_dragging_memo();
    // Check local `phase()` first so idle draggables never subscribe to `dnd.dragging()` here.
    let show_shield = matches!(phase(), GesturePhase::Dragging { .. })
        && dnd.dragging()
        && !captured.is_captured();
    let active_hold_pid = hold_pid();

    let resolved_role = match (role, default_role) {
        (Some(explicit), _) => Some(explicit),
        (None, DefaultRole::Suppress) => None,
        (None, DefaultRole::Inherit) if surface && !suppresses_button_role(as_tag) => {
            Some("button")
        }
        (None, DefaultRole::Inherit) => None,
    };
    let resolved_tabindex = tabindex.unwrap_or(if disabled || !surface { -1 } else { 0 });

    DraggableAttrs {
        drag_id,
        dragging: is_dragging,
        disabled,
        surface,
        as_tag,
        role: resolved_role,
        tabindex: resolved_tabindex,
        base_style: touch_style(touch),
        show_shield,
        hold_pid: active_hold_pid,
        activation_delays,
        on_legacy_hold: pointer.on_legacy_hold,
        on_constraint_hold: pointer.on_constraint_hold,
        on_mounted_cb,
        on_pointer_down: pointer.on_pointer_down,
        on_pointer_move: pointer.on_pointer_move,
        on_pointer_up: pointer.on_pointer_up,
        on_pointer_cancel: pointer.on_pointer_cancel,
        on_lost_pointer_capture: pointer.on_lost_pointer_capture,
        on_pointer_leave: pointer.on_pointer_leave,
        on_click: pointer.on_click,
        on_focus: kb.on_focus,
        on_blur: kb.on_blur,
        on_touch_move: pointer.on_touch_move,
        on_context_menu: pointer.on_context_menu,
        on_key_down: kb.on_key_down,
        on_focus_out: kb.on_focus_out,
    }
}

/// Wraps its children in a focusable pointer/keyboard drag source and pushes
/// `payload` into the shared context on drag start.
///
/// Forwarded attributes apply to the wrapper element (defaults to `div`; set
/// `as_tag` for semantic elements such as `li` or `tr`). Sets
/// `data-dragging="true"` while this source's drag is in flight and
/// `data-disabled="true"` when `disabled`; both attributes are omitted
/// otherwise.
#[component]
pub fn Draggable<T: DndPayload>(
    /// The value delivered to whichever `DropZone` receives this drag.
    payload: T,
    /// Stable source identity. Auto-generated once per mounted draggable.
    #[props(default)]
    drag_id: Option<DragId>,
    /// The zone this item currently lives in (reported in `DropOutcome::source`).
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
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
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
        for (keyed_drag_id, payload, activation, label, attributes, children) in
            [(drag_id, payload, activation, label, attributes, children)]
        {
            DraggableInstance::<T> {
                key: "{keyed_drag_id}",
                payload,
                drag_id: keyed_drag_id,
                zone,
                effect,
                disabled,
                activation,
                touch,
                label,
                as_tag,
                on_drag_start,
                on_drag_end,
                attributes,
                {children}
            }
        }
    }
}

#[component]
fn DraggableInstance<T: DndPayload>(
    payload: T,
    drag_id: DragId,
    zone: Option<ZoneId>,
    effect: DropEffect,
    disabled: bool,
    activation: ActivationPolicy,
    touch: TouchSense,
    label: Option<String>,
    as_tag: ElementTag,
    on_drag_start: Option<EventHandler<()>>,
    on_drag_end: Option<EventHandler<DragCompletion>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let drag = use_draggable_attrs(DraggableOptions {
        payload,
        drag_id: Some(drag_id),
        zone,
        effect,
        disabled,
        activation,
        touch,
        label,
        as_tag,
        tabindex: None,
        role: None,
        default_role: DefaultRole::Inherit,
        payload_resolver: None,
        on_drag_start,
        on_drag_end,
        on_click: None,
    });
    let mut attributes = attributes;
    let custom_tabindex = take_attribute(&mut attributes, "tabindex");
    let custom_role = take_attribute(&mut attributes, "role");
    super::protect_attributes(&mut attributes, DRAGGABLE_PROTECTED_ATTRS);
    let style = merge_style_invariant_last(
        &mut attributes,
        drag.base_style(),
        DRAGGABLE_INVARIANT_STYLE_PROPS,
    );
    let mut merged_attrs = Vec::with_capacity(20 + attributes.len());
    drag.push_ordered_attrs(
        &mut merged_attrs,
        true,
        Some(Cow::Owned(style)),
        custom_role,
        custom_tabindex,
    );
    if !attributes.is_empty() {
        merged_attrs.extend(attributes);
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    }
    let aux = drag.aux();

    super::render_element_tag!(
        as_tag,
        ..merged_attrs,
        {children}
        {aux}
    )
}
