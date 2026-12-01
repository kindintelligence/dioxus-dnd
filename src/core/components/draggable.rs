use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;

use dioxus::core::AttributeValue;
use dioxus::html::MountedData;
use dioxus::prelude::*;
use futures_util::StreamExt;

use crate::core::activation::{DelaySpec, DelayTolerance};
use crate::core::hooks::{use_dnd, use_zone_registry, SettleFlag};
use crate::core::monitor::CancelReason;
use crate::core::registry::UnmountedWarnContext;
use crate::core::session::DragCompletion;
use crate::core::state::DragStart;
use crate::core::strings::use_dnd_strings;
use crate::core::types::{
    effective_effect, Direction, DndPayload, DragId, DragMode, DragSessionId, DropEffect,
    ElementTag, Point, PointerId, PointerKind, Rect, Step, TouchSense, ZoneId,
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
use super::pointer::{pointer_client, primary_press_for, touch_style, HoldTimer, HOLD_DELAY};
use super::{
    merge_style_invariant_last, take_attribute, ActivatorContext, DropZoneAttrs, TagContentModel,
    CAPTURE_SHIELD_Z_INDEX, DRAGGABLE_INVARIANT_STYLE_PROPS, DRAGGABLE_PROTECTED_ATTRS,
};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct MeasureGeneration(u64);

impl MeasureGeneration {
    const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct HoldTrigger {
    pointer_id: PointerId,
    tolerance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DefaultRole {
    Inherit,
    Suppress,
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
    measure_generation: MeasureGeneration,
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
            measure_generation: MeasureGeneration::default(),
            empty_held_moves: 0,
            mods: Modifiers::empty(),
        }
    }
}

impl PressState {
    fn reset_preserving_generation(&mut self) {
        let next_gen = self.measure_generation.next();
        *self = Self {
            measure_generation: next_gen,
            ..Self::default()
        };
    }
}

/// Non-generic HTML elements (table, list, and sectioning/landmark tags) carry
/// implicit ARIA roles that a default `role="button"` would overwrite.
const fn suppresses_button_role(tag: ElementTag) -> bool {
    !matches!(tag, ElementTag::Div | ElementTag::Span)
}

/// Configuration for [`use_draggable_attrs`].
#[non_exhaustive]
pub struct DraggableOptions<T: DndPayload> {
    /// The value delivered to whichever drop zone receives this drag.
    pub payload: T,
    /// Stable source identity. Auto-generated once per mounted draggable if `None`.
    pub drag_id: Option<DragId>,
    /// The zone this item currently lives in (reported in `DropOutcome::from`).
    pub zone: Option<ZoneId>,
    /// Drop effect. Defaults to [`DropEffect::Move`].
    pub effect: DropEffect,
    /// Disable dragging without unmounting.
    pub disabled: bool,
    /// Composable activation policy (defaults to 8 px surface distance).
    pub activation: ActivationPolicy,
    /// Touch scroll-vs-drag policy ([`TouchSense::Auto`] default; pens follow
    /// touch rules, mice are unaffected).
    pub touch: TouchSense,
    /// Human label used in screen-reader announcements ("Picked up {label}").
    pub label: Option<String>,
    /// Semantic HTML element tag rendered by the host element (defaults to
    /// [`ElementTag::Div`]). Governs default ARIA role preservation and
    /// [`DraggableAttrs::aux`] tag selection.
    pub as_tag: ElementTag,
    /// Explicit `tabindex` override (`None` uses `0` for enabled surface
    /// draggables and `-1` otherwise).
    pub tabindex: Option<i64>,
    /// Explicit ARIA `role` override. When unset, enabled surface draggables
    /// default to `Some("button")` on generic elements (`div`/`span`) and
    /// omit `role` on semantic table, list, and landmark elements so native
    /// ARIA roles are preserved.
    pub role: Option<&'static str>,
    default_role: DefaultRole,
    payload_resolver: Option<Callback<(), T>>,
    /// Fired when a drag begins.
    pub on_drag_start: Option<EventHandler<()>>,
    /// Fired when the drag ends with a [`DragCompletion`] (`Dropped` or
    /// `Cancelled(CancelReason)`).
    pub on_drag_end: Option<EventHandler<DragCompletion>>,
    /// Click listener invoked only when a click is not suppressed as a trailing
    /// post-drag click.
    pub on_click: Option<Callback<MouseEvent>>,
}

impl<T: DndPayload> Clone for DraggableOptions<T> {
    fn clone(&self) -> Self {
        Self {
            payload: self.payload.clone(),
            drag_id: self.drag_id,
            zone: self.zone,
            effect: self.effect,
            disabled: self.disabled,
            activation: self.activation.clone(),
            touch: self.touch,
            label: self.label.clone(),
            as_tag: self.as_tag,
            tabindex: self.tabindex,
            role: self.role,
            default_role: self.default_role,
            payload_resolver: self.payload_resolver,
            on_drag_start: self.on_drag_start,
            on_drag_end: self.on_drag_end,
            on_click: self.on_click,
        }
    }
}

impl<T: DndPayload> PartialEq for DraggableOptions<T> {
    fn eq(&self, other: &Self) -> bool {
        self.payload == other.payload
            && self.drag_id == other.drag_id
            && self.zone == other.zone
            && self.effect == other.effect
            && self.disabled == other.disabled
            && self.activation == other.activation
            && self.touch == other.touch
            && self.label == other.label
            && self.as_tag == other.as_tag
            && self.tabindex == other.tabindex
            && self.role == other.role
            && self.default_role == other.default_role
            && self.payload_resolver == other.payload_resolver
            && self.on_drag_start == other.on_drag_start
            && self.on_drag_end == other.on_drag_end
            && self.on_click == other.on_click
    }
}

impl<T: DndPayload> fmt::Debug for DraggableOptions<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DraggableOptions")
            .field("drag_id", &self.drag_id)
            .field("zone", &self.zone)
            .field("effect", &self.effect)
            .field("disabled", &self.disabled)
            .field("activation", &self.activation)
            .field("touch", &self.touch)
            .field("label", &self.label)
            .field("as_tag", &self.as_tag)
            .field("tabindex", &self.tabindex)
            .field("role", &self.role)
            .field("default_role", &self.default_role)
            .field("has_on_drag_start", &self.on_drag_start.is_some())
            .field("has_on_drag_end", &self.on_drag_end.is_some())
            .field("has_on_click", &self.on_click.is_some())
            .finish_non_exhaustive()
    }
}

impl<T: DndPayload> DraggableOptions<T> {
    /// Construct draggable options carrying `payload` with default activation,
    /// move effect, and `TouchSense::Auto`.
    #[must_use]
    pub fn new(payload: T) -> Self {
        Self {
            payload,
            drag_id: None,
            zone: None,
            effect: DropEffect::default(),
            disabled: false,
            activation: ActivationPolicy::default(),
            touch: TouchSense::default(),
            label: None,
            as_tag: ElementTag::Div,
            tabindex: None,
            role: None,
            default_role: DefaultRole::Inherit,
            payload_resolver: None,
            on_drag_start: None,
            on_drag_end: None,
            on_click: None,
        }
    }

    #[must_use]
    pub fn with_drag_id(mut self, drag_id: impl Into<Option<DragId>>) -> Self {
        self.drag_id = drag_id.into();
        self
    }

    #[must_use]
    pub fn with_zone(mut self, zone: impl Into<Option<ZoneId>>) -> Self {
        self.zone = zone.into();
        self
    }

    #[must_use]
    pub const fn with_effect(mut self, effect: DropEffect) -> Self {
        self.effect = effect;
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn with_activation(mut self, activation: ActivationPolicy) -> Self {
        self.activation = activation;
        self
    }

    #[must_use]
    pub const fn with_touch(mut self, touch: TouchSense) -> Self {
        self.touch = touch;
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Set the semantic host element tag (affects default `role` and [`DraggableAttrs::aux`]).
    #[must_use]
    pub const fn with_as_tag(mut self, as_tag: ElementTag) -> Self {
        self.as_tag = as_tag;
        self
    }

    /// Override the emitted `tabindex` attribute explicitly.
    #[must_use]
    pub const fn with_tabindex(mut self, tabindex: i64) -> Self {
        self.tabindex = Some(tabindex);
        self
    }

    /// Override the emitted ARIA `role` attribute (`Some("option")` sets
    /// `role="option"`; `None` suppresses the default `role="button"`).
    #[must_use]
    pub fn with_role(mut self, role: impl Into<Option<&'static str>>) -> Self {
        self.role = role.into();
        self.default_role = DefaultRole::Suppress;
        self
    }

    /// Lazily materialize the drag payload only when a drag actually starts
    /// (avoids cloning multi-select batches on idle renders).
    #[must_use]
    pub(crate) fn with_payload_resolver(mut self, resolver: Callback<(), T>) -> Self {
        self.payload_resolver = Some(resolver);
        self
    }

    #[must_use]
    pub fn with_on_drag_start(mut self, on_drag_start: EventHandler<()>) -> Self {
        self.on_drag_start = Some(on_drag_start);
        self
    }

    #[must_use]
    pub fn with_on_drag_end(mut self, on_drag_end: EventHandler<DragCompletion>) -> Self {
        self.on_drag_end = Some(on_drag_end);
        self
    }

    /// Attach a click listener that runs only when not suppressed as a trailing
    /// post-drag click.
    #[must_use]
    pub fn with_on_click(mut self, on_click: impl Into<Option<Callback<MouseEvent>>>) -> Self {
        self.on_click = on_click.into();
        self
    }
}

/// Live draggable state, attributes, and auxiliary elements returned by
/// [`use_draggable_attrs`].
#[derive(Clone, PartialEq)]
pub struct DraggableAttrs {
    /// Stable source identity used for this draggable.
    pub drag_id: DragId,
    /// Whether this source's drag is currently in flight.
    pub dragging: bool,
    /// Whether dragging is currently disabled.
    pub disabled: bool,
    surface: bool,
    as_tag: ElementTag,
    role: Option<&'static str>,
    tabindex: i64,
    base_style: &'static str,
    show_shield: bool,
    hold_pid: Option<PointerId>,
    activation_delays: Vec<DelaySpec>,
    on_legacy_hold: Callback<PointerId>,
    on_constraint_hold: Callback<HoldTrigger>,
    on_mounted_cb: Callback<Rc<MountedData>>,
    on_pointer_down: Callback<PointerEvent>,
    on_pointer_move: Callback<PointerEvent>,
    on_pointer_up: Callback<PointerEvent>,
    on_pointer_cancel: Callback<PointerEvent>,
    on_lost_pointer_capture: Callback<PointerEvent>,
    on_pointer_leave: Callback<PointerEvent>,
    on_click: Callback<MouseEvent>,
    on_focus: Callback<FocusEvent>,
    on_blur: Callback<FocusEvent>,
    on_touch_move: Callback<TouchEvent>,
    on_context_menu: Callback<MouseEvent>,
    on_key_down: Callback<KeyboardEvent>,
    on_focus_out: Callback<FocusEvent>,
}

impl fmt::Debug for DraggableAttrs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DraggableAttrs")
            .field("drag_id", &self.drag_id)
            .field("dragging", &self.dragging)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl DraggableAttrs {
    /// Record the element's mounted handle for pointer capture and keyboard
    /// focus restoration. Call manually when combining multiple `onmounted`
    /// listeners on one element.
    pub fn on_mounted(&self, mounted: Rc<MountedData>) {
        self.on_mounted_cb.call(mounted);
    }

    pub(crate) fn on_mounted_callback(&self) -> Callback<Rc<MountedData>> {
        self.on_mounted_cb
    }

    /// Required invariant CSS declarations (`touch-action`, `user-select`, etc.).
    #[must_use]
    pub const fn base_style(&self) -> &'static str {
        self.base_style
    }

    fn push_ordered_attrs(
        &self,
        attrs: &mut Vec<Attribute>,
        include_mounted: bool,
        style: Option<Cow<'static, str>>,
        custom_role: Option<AttributeValue>,
        custom_tabindex: Option<AttributeValue>,
    ) {
        let on_pointer_down = self.on_pointer_down;
        let on_pointer_move = self.on_pointer_move;
        let on_pointer_up = self.on_pointer_up;
        let on_pointer_cancel = self.on_pointer_cancel;
        let on_lost_pointer_capture = self.on_lost_pointer_capture;
        let on_pointer_leave = self.on_pointer_leave;
        let on_click = self.on_click;
        let on_focus = self.on_focus;
        let on_blur = self.on_blur;
        let on_touch_move = self.on_touch_move;
        let on_context_menu = self.on_context_menu;
        let on_key_down = self.on_key_down;
        let on_focus_out = self.on_focus_out;

        // Pushed in exact `(name, namespace)` lexicographic order so callers
        // without extra forwarded attributes skip `sort_by_key`.
        if self.surface {
            attrs.push(Attribute::new(
                "aria-roledescription",
                "draggable",
                None,
                false,
            ));
        }
        if self.disabled {
            attrs.push(Attribute::new("data-disabled", "true", None, false));
        }
        if self.dragging {
            attrs.push(Attribute::new("data-dragging", "true", None, false));
        }
        attrs.push(dioxus::html::events::onblur(move |evt| on_blur.call(evt)));
        attrs.push(dioxus::html::events::onclick(move |evt| on_click.call(evt)));
        attrs.push(dioxus::html::events::oncontextmenu(move |evt| {
            on_context_menu.call(evt)
        }));
        attrs.push(dioxus::html::events::onfocus(move |evt| on_focus.call(evt)));
        attrs.push(dioxus::html::events::onfocusout(move |evt| {
            on_focus_out.call(evt)
        }));
        attrs.push(dioxus::html::events::onkeydown(move |evt| {
            on_key_down.call(evt)
        }));
        attrs.push(dioxus::html::events::onlostpointercapture(move |evt| {
            on_lost_pointer_capture.call(evt)
        }));
        if include_mounted {
            let on_mounted = self.on_mounted_cb;
            attrs.push(dioxus::html::events::onmounted(
                move |evt: Event<MountedData>| {
                    on_mounted.call(evt.data());
                },
            ));
        }
        attrs.push(dioxus::html::events::onpointercancel(move |evt| {
            on_pointer_cancel.call(evt)
        }));
        attrs.push(dioxus::html::events::onpointerdown(move |evt| {
            on_pointer_down.call(evt)
        }));
        attrs.push(dioxus::html::events::onpointerleave(move |evt| {
            on_pointer_leave.call(evt)
        }));
        attrs.push(dioxus::html::events::onpointermove(move |evt| {
            on_pointer_move.call(evt)
        }));
        attrs.push(dioxus::html::events::onpointerup(move |evt| {
            on_pointer_up.call(evt)
        }));
        attrs.push(dioxus::html::events::ontouchmove(move |evt| {
            on_touch_move.call(evt)
        }));
        if let Some(role) = custom_role {
            attrs.push(Attribute::new("role", role, None, false));
        } else if let Some(role) = self.role {
            attrs.push(Attribute::new("role", role, None, false));
        }
        if let Some(style) = style {
            match style {
                Cow::Borrowed(s) => attrs.push(Attribute::new("style", s, None, false)),
                Cow::Owned(s) => attrs.push(Attribute::new("style", s, None, false)),
            }
        }
        attrs.push(Attribute::new(
            "tabindex",
            custom_tabindex.unwrap_or(AttributeValue::Int(self.tabindex)),
            None,
            false,
        ));
        debug_assert!(attrs.is_sorted_by_key(|attr| (attr.name, attr.namespace)));
    }

    /// Draggable attributes and listeners omitting `onmounted` and `style`,
    /// sorted by attribute name for composite wrappers.
    #[must_use]
    pub fn attrs_without_mounted_or_style(&self) -> Vec<Attribute> {
        let mut attrs = Vec::with_capacity(18);
        self.push_ordered_attrs(&mut attrs, false, None, None, None);
        attrs
    }

    /// All draggable attributes (`data-dragging`, `data-disabled`, `style`,
    /// `tabindex`, `role`, `aria-roledescription`, and pointer/keyboard/focus/
    /// touch/click/contextmenu/mounted listeners), ready to spread via
    /// `..drag.attrs()`.
    #[must_use]
    pub fn attrs(&self) -> Vec<Attribute> {
        let mut attrs = Vec::with_capacity(20);
        self.push_ordered_attrs(
            &mut attrs,
            true,
            Some(Cow::Borrowed(self.base_style)),
            None,
            None,
        );
        attrs
    }

    /// Compose all draggable attributes and listeners with `drop`'s live state
    /// attributes (`data-active`, `data-over`, `data-rejected`, `data-edge`)
    /// and a chained `onmounted` handler invoking both `drop.on_mounted` and
    /// `self.on_mounted`, returned sorted by `(name, namespace)` for spreading
    /// onto a single host element (such as `<tr>`).
    #[must_use]
    pub fn merge_with_drop_zone(&self, drop: &DropZoneAttrs) -> Vec<Attribute> {
        let mut attrs = Vec::with_capacity(24);
        self.push_ordered_attrs(
            &mut attrs,
            false,
            Some(Cow::Borrowed(self.base_style)),
            None,
            None,
        );
        drop.push_data_attrs(&mut attrs);
        let drop_mounted = drop.on_mounted_callback();
        let drag_mounted = self.on_mounted_callback();
        attrs.push(dioxus::html::events::onmounted(
            move |evt: Event<MountedData>| {
                let mounted = evt.data();
                drop_mounted.call(mounted.clone());
                drag_mounted.call(mounted);
            },
        ));
        attrs.sort_by_key(|attr| (attr.name, attr.namespace));
        debug_assert!(attrs.is_sorted_by_key(|attr| (attr.name, attr.namespace)));
        attrs
    }

    /// Auxiliary capture shield and hold-timer elements rendered as children
    /// of the draggable element when active, adapting tags for table and list
    /// containers (`<tr>`, `<tbody>`, `<ul>`, `<ol>`).
    #[must_use = "include these auxiliary elements inside the draggable host"]
    pub fn aux_for_tag(&self, as_tag: ElementTag) -> Element {
        let show_shield = self.show_shield;
        let active_hold_pid = self.hold_pid;
        let activation_delays = &self.activation_delays;
        let on_legacy_hold = self.on_legacy_hold;
        let on_constraint_hold = self.on_constraint_hold;
        rsx! {
            // Pointer-capture substitute: bubbles off-element pointer events to the
            // handlers above when native capture is unavailable; gated on
            // `dnd.dragging()` so external completion never strands an input shield.
            if show_shield {
                match as_tag.content_model() {
                    TagContentModel::TableRow => rsx! {
                        td {
                            style: "position: fixed; inset: 0; z-index: {CAPTURE_SHIELD_Z_INDEX}; touch-action: none;",
                            aria_hidden: true,
                        }
                    },
                    TagContentModel::TableBody => rsx! {
                        tr {
                            style: "position: absolute; width: 0; height: 0; overflow: hidden;",
                            aria_hidden: true,
                            td {
                                style: "position: fixed; inset: 0; z-index: {CAPTURE_SHIELD_Z_INDEX}; touch-action: none;",
                                aria_hidden: true,
                            }
                        }
                    },
                    TagContentModel::List => rsx! {
                        li {
                            style: "position: fixed; inset: 0; z-index: {CAPTURE_SHIELD_Z_INDEX}; list-style: none; touch-action: none;",
                            aria_hidden: true,
                        }
                    },
                    TagContentModel::Flow => rsx! {
                        div {
                            style: "position: fixed; inset: 0; z-index: {CAPTURE_SHIELD_Z_INDEX}; touch-action: none;",
                            aria_hidden: true,
                        }
                    },
                }
            }
            if let Some(pid) = active_hold_pid {
                if activation_delays.is_empty() {
                    HoldTimer {
                        pointer_id: pid,
                        delay: HOLD_DELAY,
                        as_tag,
                        on_hold: move |pid| on_legacy_hold.call(pid),
                    }
                } else {
                    for (timer_index, spec) in activation_delays.iter().copied().enumerate() {
                        HoldTimer {
                            key: "{timer_index}-{spec.duration.as_millis()}",
                            pointer_id: pid,
                            delay: spec.duration,
                            as_tag,
                            on_hold: move |pid| {
                                on_constraint_hold.call(HoldTrigger {
                                    pointer_id: pid,
                                    tolerance: spec.tolerance,
                                });
                            },
                        }
                    }
                }
            }
        }
    }

    /// Auxiliary capture shield and hold-timer elements to include inside the
    /// element receiving `..drag.attrs()` (empty when idle), adapted for the
    /// configured [`DraggableOptions::as_tag`].
    #[must_use = "include these auxiliary elements inside the draggable host"]
    pub fn aux(&self) -> Element {
        self.aux_for_tag(self.as_tag)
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
        .and_then(|c| c.distance())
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

    let source_completion = use_callback(move |result: DragCompletion| {
        let current_phase = phase.try_peek().ok().map(|p| *p);
        let pointer_id = current_phase.and_then(|p| match p {
            GesturePhase::Dragging { pointer_id, .. } => Some(pointer_id),
            _ => None,
        });
        if current_phase.is_some_and(|p| p != GesturePhase::Idle) {
            if let Ok(mut p) = phase.try_write() {
                *p = GesturePhase::Idle;
            }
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
        if captured.try_peek().is_ok_and(|c| *c) {
            if let Ok(mut c) = captured.try_write() {
                *c = false;
            }
        }
        if let Ok(mut w) = cancel_watch.try_write() {
            *w = None;
        }
        if hold_pid.try_peek().is_ok_and(|h| h.is_some()) {
            if let Ok(mut h) = hold_pid.try_write() {
                *h = None;
            }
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
        let active_payload =
            payload_resolver.map_or_else(|| (*pointer_payload).clone(), |cb| cb.call(()));
        let id = dnd.start_tracked_with_metadata(
            drag_id,
            DragStart::new(active_payload, at)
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
                            dnd.set_source_rect(Some(Rect::from(r)));
                        }
                    }
                });
            }
        }
        registry.warn_if_unmounted(UnmountedWarnContext::DragStarted);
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
            if !dnd.is_session(id) {
                return;
            }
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
                        rec.registry
                            .warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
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
                registry.warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
                finish_pointer_source(
                    membership,
                    &mut dnd,
                    id,
                    DragCompletion::Cancelled(CancelReason::NoTarget),
                );
            }
        });
    };

    let on_mounted_cb = use_callback(move |m: Rc<MountedData>| {
        node.set(Some(m.clone()));
        if !disabled && dnd.has_refocus_peek() {
            let claimed = match payload_resolver {
                Some(resolver) => {
                    let resolved = resolver.call(());
                    dnd.claim_refocus(&resolved)
                }
                None => dnd.claim_refocus(&mount_payload),
            };
            if claimed {
                if uses_handle {
                    activator_ctx.focus_or_defer();
                } else {
                    spawn(async move {
                        let _ = m.set_focus(true).await;
                    });
                }
            }
        }
    });

    let on_pointer_down = use_callback(move |evt: PointerEvent| {
        let pid = PointerId(evt.pointer_id());
        let handle_match = *pending_activation.read() == PendingActivation::Pointer(pid);
        // Always consume the handle token before early returns so a rejected
        // press cannot authorize a later mouse press reusing the same pointer id.
        if *pending_activation.read() != PendingActivation::None {
            pending_activation.set(PendingActivation::None);
        }
        let kind = PointerKind::from_pointer_type(&evt.pointer_type());
        if !primary_press_for(kind, &evt) {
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
            p.measure_generation = p.measure_generation.next();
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
                        let rect = Rect::from(r);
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
            GestureEvent::Down {
                at: client_at,
                pointer_id: pid,
            },
            activation_threshold,
        );
        let legacy_touch_hold =
            !has_activation_delay && touch == TouchSense::Auto && kind != PointerKind::Mouse;
        if (has_activation_delay || legacy_touch_hold)
            && matches!(*phase.peek(), GesturePhase::Pressed { pointer_id, .. } if pointer_id == pid)
        {
            hold_pid.set(Some(pid));
        }
    });

    let on_pointer_move = use_callback(move |evt: PointerEvent| {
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
                if constraint.delay_tolerance_status(max_travel) == DelayTolerance::Exceeded {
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
                let mut hover_refreshed = false;
                if let Some(joined) = membership {
                    if joined.world.modifiers() != current_mods {
                        // Sync global pointer first so `update_modifiers_refreshed` refreshes
                        // hover at the new position instead of running hover resolution twice.
                        joined.sync_global_pointer(at);
                        let refreshed = joined.world.update_modifiers_refreshed(current_mods);
                        if !dnd.is_session(id) {
                            return;
                        }
                        hover_refreshed = refreshed;
                    }
                }
                if !hover_refreshed {
                    dnd.set_proposed_effect(proposed);
                    update_drag_hover(registry, &mut dnd, membership, at, proposed);
                }
            }
            GestureEffect::Drop { at: point } => finish_drop(point),
            _ => {}
        }
    });

    let on_pointer_up = use_callback(move |evt: PointerEvent| {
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
        let GestureEffect::Drop { at: point } = step(
            GestureEvent::Up {
                at: pointer_client(&evt),
                pointer_id: pid,
            },
            activation_threshold,
        ) else {
            return;
        };
        finish_drop(point);
    });

    let on_pointer_cancel = use_callback(move |evt: PointerEvent| {
        if active_pointer_id(*phase.peek()) == Some(PointerId(evt.pointer_id())) {
            abort_pointer.call(CancelReason::PointerCancelled);
        }
    });

    let on_lost_pointer_capture = use_callback(move |evt: PointerEvent| {
        if active_pointer_id(*phase.peek()) == Some(PointerId(evt.pointer_id())) {
            abort_pointer.call(CancelReason::PointerCancelled);
        }
    });

    // Capture on early leave so moves/release still arrive; if capture fails,
    // cancel so a later hover cannot start a drag with no button held.
    let on_pointer_leave = use_callback(move |evt: PointerEvent| {
        if let GesturePhase::Pressed { pointer_id, .. } = *phase.peek() {
            if pointer_id == PointerId(evt.pointer_id()) && !*captured.peek() {
                let mounted = node.read().clone();
                let held = mounted.is_some_and(|n| platform::capture_pointer(&n, pointer_id));
                if held {
                    captured.set(true);
                } else {
                    let _ = step(GestureEvent::Cancel, activation_threshold);
                }
            }
        }
    });

    let on_click = use_callback(move |evt: MouseEvent| {
        if *swallow_click.read() {
            swallow_click.set(false);
            evt.prevent_default();
            evt.stop_propagation();
            return;
        }
        if let Some(cb) = &on_click_cb {
            cb.call(evt);
        }
    });

    let on_focus = use_callback(move |_: FocusEvent| {
        has_focus.set(true);
    });

    let on_blur = use_callback(move |_: FocusEvent| {
        has_focus.set(false);
        cancel_keyboard_drag.call(CancelReason::User);
    });

    // `touch-action` is only checked at gesture start; `prevent_default()` on
    // non-passive `touchmove` keeps the browser from starting a pan mid-drag.
    let on_touch_move = use_callback(move |evt: TouchEvent| {
        if evt.touches().len() > 1 {
            if *phase.peek() != GesturePhase::Idle && press.read().kind == PointerKind::Touch {
                abort_pointer.call(CancelReason::PointerCancelled);
            }
            return;
        }
        if matches!(*phase.peek(), GesturePhase::Dragging { .. }) {
            evt.prevent_default();
        }
    });

    // Suppress Android's long-press context menu during an active gesture.
    let on_context_menu = use_callback(move |evt: MouseEvent| {
        if !matches!(*phase.peek(), GesturePhase::Idle) {
            evt.prevent_default();
        }
    });

    let on_key_down = use_callback(move |evt: KeyboardEvent| {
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
            let active_payload =
                payload_resolver.map_or_else(|| (*kb_payload).clone(), |cb| cb.call(()));
            let id = dnd.start_tracked_with_metadata(
                drag_id,
                DragStart::new(active_payload, Point::default())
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
            let target = dnd
                .over_peek()
                .filter(|z| registry.contains(*z))
                .or_else(|| {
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
                    let name = record.label.unwrap_or_else(|| (strings.zone)(target));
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
    });

    let on_focus_out = use_callback(move |_: FocusEvent| {
        has_focus.set(false);
        cancel_keyboard_drag.call(CancelReason::User);
    });

    let on_legacy_hold = use_callback(move |pid: PointerId| {
        if let GestureEffect::Begin { at, .. } =
            step(GestureEvent::Hold { pointer_id: pid }, activation_threshold)
        {
            begin_drag.call(at);
        }
    });

    let on_constraint_hold = use_callback(move |trigger: HoldTrigger| {
        if press.read().max_travel <= trigger.tolerance {
            if let GestureEffect::Begin { at, .. } = step(
                GestureEvent::Hold {
                    pointer_id: trigger.pointer_id,
                },
                activation_threshold,
            ) {
                begin_drag.call(at);
            }
        }
    });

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
    let show_shield =
        matches!(phase(), GesturePhase::Dragging { .. }) && dnd.dragging() && !captured();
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
        on_legacy_hold,
        on_constraint_hold,
        on_mounted_cb,
        on_pointer_down,
        on_pointer_move,
        on_pointer_up,
        on_pointer_cancel,
        on_lost_pointer_capture,
        on_pointer_leave,
        on_click,
        on_focus,
        on_blur,
        on_touch_move,
        on_context_menu,
        on_key_down,
        on_focus_out,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct TestSimPointer {
        client: Point,
        held: dioxus::html::input_data::MouseButtonSet,
        trigger: Option<dioxus::html::input_data::MouseButton>,
    }
    impl dioxus::html::InteractionLocation for TestSimPointer {
        fn client_coordinates(&self) -> dioxus::html::geometry::ClientPoint {
            dioxus::html::geometry::ClientPoint::new(self.client.x, self.client.y)
        }
        fn screen_coordinates(&self) -> dioxus::html::geometry::ScreenPoint {
            dioxus::html::geometry::ScreenPoint::new(self.client.x, self.client.y)
        }
        fn page_coordinates(&self) -> dioxus::html::geometry::PagePoint {
            dioxus::html::geometry::PagePoint::new(self.client.x, self.client.y)
        }
    }
    impl dioxus::html::InteractionElementOffset for TestSimPointer {
        fn element_coordinates(&self) -> dioxus::html::geometry::ElementPoint {
            dioxus::html::geometry::ElementPoint::new(0.0, 0.0)
        }
    }
    impl dioxus::html::ModifiersInteraction for TestSimPointer {
        fn modifiers(&self) -> Modifiers {
            Modifiers::empty()
        }
    }
    impl dioxus::html::PointerInteraction for TestSimPointer {
        fn held_buttons(&self) -> dioxus::html::input_data::MouseButtonSet {
            self.held
        }
        fn trigger_button(&self) -> Option<dioxus::html::input_data::MouseButton> {
            self.trigger
        }
    }
    impl dioxus::html::HasPointerData for TestSimPointer {
        fn pointer_id(&self) -> i32 {
            1
        }
        fn width(&self) -> f64 {
            1.0
        }
        fn height(&self) -> f64 {
            1.0
        }
        fn pressure(&self) -> f32 {
            0.5
        }
        fn tangential_pressure(&self) -> f32 {
            0.0
        }
        fn tilt_x(&self) -> i32 {
            0
        }
        fn tilt_y(&self) -> i32 {
            0
        }
        fn twist(&self) -> i32 {
            0
        }
        fn pointer_type(&self) -> String {
            "mouse".to_string()
        }
        fn is_primary(&self) -> bool {
            true
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    #[derive(Clone)]
    struct TestStubMounted(Rect);
    impl dioxus::html::RenderedElementBacking for TestStubMounted {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn get_client_rect(
            &self,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                    Output = dioxus::html::MountedResult<dioxus::html::geometry::PixelsRect>,
                >,
            >,
        > {
            let rect = self.0;
            Box::pin(async move {
                Ok(dioxus::html::geometry::PixelsRect::new(
                    dioxus::html::geometry::euclid::Point2D::new(rect.x, rect.y),
                    dioxus::html::geometry::PixelsSize::new(rect.width, rect.height),
                ))
            })
        }
    }

    struct DraggableTestEventConverter;
    impl dioxus::html::HtmlEventConverter for DraggableTestEventConverter {
        fn convert_animation_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::AnimationData {
            unimplemented!()
        }
        fn convert_before_input_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::BeforeInputData {
            unimplemented!()
        }
        fn convert_cancel_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::CancelData {
            unimplemented!()
        }
        fn convert_clipboard_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::ClipboardData {
            unimplemented!()
        }
        fn convert_composition_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::CompositionData {
            unimplemented!()
        }
        fn convert_drag_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::DragData {
            unimplemented!()
        }
        fn convert_focus_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::FocusData {
            unimplemented!()
        }
        fn convert_form_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::FormData {
            unimplemented!()
        }
        fn convert_image_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::ImageData {
            unimplemented!()
        }
        fn convert_keyboard_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::KeyboardData {
            unimplemented!()
        }
        fn convert_media_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::MediaData {
            unimplemented!()
        }
        fn convert_mounted_data(&self, event: &dioxus::html::PlatformEventData) -> MountedData {
            let data = event
                .downcast::<TestStubMounted>()
                .expect("TestStubMounted payload")
                .clone();
            MountedData::new(data)
        }
        fn convert_mouse_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::MouseData {
            unimplemented!()
        }
        fn convert_pointer_data(
            &self,
            event: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::PointerData {
            let data = event
                .downcast::<TestSimPointer>()
                .expect("TestSimPointer payload")
                .clone();
            dioxus::html::PointerData::new(data)
        }
        fn convert_resize_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::ResizeData {
            unimplemented!()
        }
        fn convert_scroll_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::ScrollData {
            unimplemented!()
        }
        fn convert_selection_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::SelectionData {
            unimplemented!()
        }
        fn convert_toggle_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::ToggleData {
            unimplemented!()
        }
        fn convert_touch_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::TouchData {
            unimplemented!()
        }
        fn convert_transition_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::TransitionData {
            unimplemented!()
        }
        fn convert_visible_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::VisibleData {
            unimplemented!()
        }
        fn convert_wheel_data(
            &self,
            _: &dioxus::html::PlatformEventData,
        ) -> dioxus::html::WheelData {
            unimplemented!()
        }
    }

    fn init_draggable_test_converter() {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(|| {
            dioxus::html::set_event_converter(Box::new(DraggableTestEventConverter));
        });
    }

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

    #[test]
    fn draggable_as_tag_and_headless_hook_render_semantic_elements() {
        use crate::core::DndProvider;

        #[component]
        fn HeadlessCard() -> Element {
            let drag = use_draggable_attrs(
                DraggableOptions::new(9u8)
                    .with_drag_id(DragId::new(77))
                    .with_label("card"),
            );
            assert_eq!(drag.drag_id, DragId::new(77));
            assert!(!drag.dragging);
            assert!(!drag.disabled);
            rsx! {
                article {
                    ..drag.attrs(),
                    {drag.aux()}
                    "headless-card"
                }
            }
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<u8> {
                    table {
                        tbody {
                            Draggable::<u8> {
                                payload: 1u8,
                                as_tag: ElementTag::Tr,
                                td { "table-row" }
                            }
                        }
                    }
                    ul {
                        Draggable::<u8> {
                            payload: 2u8,
                            as_tag: ElementTag::Li,
                            "list-row"
                        }
                    }
                    HeadlessCard {}
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("<tr"), "expected <tr> tag: {html}");
        assert!(html.contains("<li"), "expected <li> tag: {html}");
        assert!(html.contains("<article"), "expected <article> tag: {html}");
        assert!(
            html.contains(r#"aria-roledescription="draggable""#),
            "headless draggable must emit accessibility attributes: {html}"
        );
    }

    #[test]
    fn tr_draggable_uses_td_capture_shield_and_headless_pointer_drag_delivers_drop() {
        use std::cell::Cell;
        use std::collections::HashMap;

        use dioxus::core::{ElementId, Event as CoreEvent, WriteMutations};
        use dioxus::html::input_data::{MouseButton, MouseButtonSet};
        use dioxus::html::PlatformEventData;

        use crate::core::components::{use_drop_zone_attrs, DropZoneOptions};
        use crate::core::{DndProvider, DropOutcome, ZoneRegistry};

        #[derive(Default)]
        struct IdTracker {
            by_id: HashMap<String, ElementId>,
        }
        impl WriteMutations for IdTracker {
            fn append_children(&mut self, _: ElementId, _: usize) {}
            fn assign_node_id(&mut self, _: &'static [u8], _: ElementId) {}
            fn create_placeholder(&mut self, _: ElementId) {}
            fn create_text_node(&mut self, _: &str, _: ElementId) {}
            fn load_template(&mut self, _: dioxus::core::Template, _: usize, _: ElementId) {}
            fn replace_node_with(&mut self, _: ElementId, _: usize) {}
            fn replace_placeholder_with_nodes(&mut self, _: &'static [u8], _: usize) {}
            fn insert_nodes_after(&mut self, _: ElementId, _: usize) {}
            fn insert_nodes_before(&mut self, _: ElementId, _: usize) {}
            fn set_attribute(
                &mut self,
                name: &'static str,
                _: Option<&'static str>,
                value: &AttributeValue,
                id: ElementId,
            ) {
                if name == "id" {
                    if let AttributeValue::Text(text) = value {
                        self.by_id.insert(text.clone(), id);
                    }
                }
            }
            fn set_node_text(&mut self, _: &str, _: ElementId) {}
            fn create_event_listener(&mut self, _: &'static str, _: ElementId) {}
            fn remove_event_listener(&mut self, _: &'static str, _: ElementId) {}
            fn remove_node(&mut self, _: ElementId) {}
            fn push_root(&mut self, _: ElementId) {}
        }

        fn fire_pointer(
            dom: &mut VirtualDom,
            id: ElementId,
            name: &'static str,
            data: TestSimPointer,
        ) {
            init_draggable_test_converter();
            let evt = CoreEvent::new(
                Rc::new(PlatformEventData::new(Box::new(data))) as Rc<dyn std::any::Any>,
                true,
            );
            dom.runtime().handle_event(name, evt, id);
            dom.process_events();
        }

        #[derive(Clone, Props)]
        struct SceneProps {
            dropped: Rc<Cell<u8>>,
            registry: Rc<Cell<Option<ZoneRegistry<u8>>>>,
        }
        impl PartialEq for SceneProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.dropped, &other.dropped)
                    && Rc::ptr_eq(&self.registry, &other.registry)
            }
        }

        #[component]
        fn HeadlessScene(props: SceneProps) -> Element {
            let reg = use_zone_registry::<u8>();
            props.registry.set(Some(reg));
            let dropped = props.dropped.clone();
            let zone = use_drop_zone_attrs(
                DropZoneOptions::<u8>::new(EventHandler::new(move |o: DropOutcome<u8>| {
                    dropped.set(o.payload);
                }))
                .with_id(ZoneId::new(90)),
            );
            let drag = use_draggable_attrs(DraggableOptions::new(55u8));
            let headless_drag_id = "headless-drag";
            let headless_zone_id = "headless-zone";
            rsx! {
                table {
                    tbody {
                        Draggable::<u8> {
                            id: "tr-drag",
                            payload: 11u8,
                            as_tag: ElementTag::Tr,
                            td { "row-cell" }
                        }
                    }
                }
                article {
                    id: "{headless_drag_id}",
                    ..drag.attrs(),
                    {drag.aux()}
                    "drag-me"
                }
                section {
                    id: "{headless_zone_id}",
                    ..zone.attrs(),
                    "drop-here"
                }
            }
        }

        fn app(props: SceneProps) -> Element {
            rsx! {
                DndProvider::<u8> {
                    HeadlessScene {
                        dropped: props.dropped,
                        registry: props.registry,
                    }
                }
            }
        }

        let dropped = Rc::new(Cell::new(0));
        let registry_slot = Rc::new(Cell::new(None));
        let mut dom = VirtualDom::new_with_props(
            app,
            SceneProps {
                dropped: dropped.clone(),
                registry: registry_slot.clone(),
            },
        );
        let mut ids = IdTracker::default();
        dom.rebuild(&mut ids);
        let mut reg = registry_slot.get().expect("registry mounted");
        dom.in_runtime(|| reg.set_rect(ZoneId::new(90), Rect::new(200.0, 0.0, 100.0, 100.0)));

        let primary_held = MouseButtonSet::from(MouseButton::Primary);
        let tr_id = *ids.by_id.get("tr-drag").expect("tr draggable id");
        fire_pointer(
            &mut dom,
            tr_id,
            "pointerdown",
            TestSimPointer {
                client: Point::new(0.0, 0.0),
                held: primary_held,
                trigger: Some(MouseButton::Primary),
            },
        );
        fire_pointer(
            &mut dom,
            tr_id,
            "pointermove",
            TestSimPointer {
                client: Point::new(20.0, 0.0),
                held: primary_held,
                trigger: None,
            },
        );
        dom.render_immediate(&mut ids);
        let html_tr_dragging = dioxus_ssr::render(&dom);
        assert!(
            html_tr_dragging.contains(r#"data-dragging="true""#),
            "{html_tr_dragging}"
        );
        assert!(
            html_tr_dragging.contains("<td") && html_tr_dragging.contains("z-index: 9998"),
            "tr draggable must render td capture shield: {html_tr_dragging}"
        );
        // Cancel the tr drag by releasing outside.
        fire_pointer(
            &mut dom,
            tr_id,
            "pointerup",
            TestSimPointer {
                client: Point::new(500.0, 500.0),
                held: MouseButtonSet::empty(),
                trigger: Some(MouseButton::Primary),
            },
        );
        dom.render_immediate(&mut ids);

        // Now run a full headless pointer drag from `use_draggable_attrs` into `use_drop_zone_attrs`.
        let headless_id = *ids.by_id.get("headless-drag").expect("headless drag id");
        fire_pointer(
            &mut dom,
            headless_id,
            "pointerdown",
            TestSimPointer {
                client: Point::new(0.0, 0.0),
                held: primary_held,
                trigger: Some(MouseButton::Primary),
            },
        );
        fire_pointer(
            &mut dom,
            headless_id,
            "pointermove",
            TestSimPointer {
                client: Point::new(25.0, 0.0),
                held: primary_held,
                trigger: None,
            },
        );
        fire_pointer(
            &mut dom,
            headless_id,
            "pointermove",
            TestSimPointer {
                client: Point::new(250.0, 50.0),
                held: primary_held,
                trigger: None,
            },
        );
        dom.render_immediate(&mut ids);
        let html_over = dioxus_ssr::render(&dom);
        assert!(
            html_over.contains(r#"data-over="true""#),
            "headless zone must highlight on hover: {html_over}"
        );
        fire_pointer(
            &mut dom,
            headless_id,
            "pointerup",
            TestSimPointer {
                client: Point::new(250.0, 50.0),
                held: MouseButtonSet::empty(),
                trigger: Some(MouseButton::Primary),
            },
        );
        dom.render_immediate(&mut ids);
        assert_eq!(dropped.get(), 55);
    }

    #[test]
    fn draggable_options_role_tabindex_as_tag_and_children_before_aux() {
        use crate::core::DndProvider;

        #[component]
        fn HeadlessOverrides() -> Element {
            let tr_drag = use_draggable_attrs(
                DraggableOptions::new(1u8)
                    .with_as_tag(ElementTag::Tr)
                    .with_tabindex(-1),
            );
            let opt_drag = use_draggable_attrs(DraggableOptions::new(2u8).with_role("option"));
            let no_role_drag = use_draggable_attrs(DraggableOptions::new(3u8).with_role(None));
            rsx! {
                table {
                    tbody {
                        tr {
                            class: "headless-tr",
                            ..tr_drag.attrs(),
                            td { "cell" }
                            {tr_drag.aux()}
                        }
                    }
                }
                div {
                    class: "headless-opt",
                    ..opt_drag.attrs(),
                    "opt"
                    {opt_drag.aux()}
                }
                div {
                    class: "headless-norole",
                    ..no_role_drag.attrs(),
                    "norole"
                    {no_role_drag.aux()}
                }
            }
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<u8> {
                    HeadlessOverrides {}
                    Draggable::<u8> {
                        payload: 4u8,
                        class: "comp-opt",
                        role: "option",
                        "comp-opt"
                    }
                    ul {
                        Draggable::<u8> {
                            payload: 5u8,
                            as_tag: ElementTag::Li,
                            class: "comp-li",
                            "comp-li"
                        }
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);

        let tr_tag = html
            .split("<tr")
            .nth(1)
            .and_then(|s| s.split('>').next())
            .expect("tr tag");
        assert!(tr_tag.contains("tabindex=-1"), "{tr_tag}");
        assert!(!tr_tag.contains("role="), "{tr_tag}");

        let opt_tag = html
            .split("<div")
            .find(|s| s.contains(r#"class="headless-opt""#))
            .and_then(|s| s.split('>').next())
            .expect("opt div");
        assert!(opt_tag.contains(r#"role="option""#), "{opt_tag}");

        let norole_tag = html
            .split("<div")
            .find(|s| s.contains(r#"class="headless-norole""#))
            .and_then(|s| s.split('>').next())
            .expect("norole div");
        assert!(!norole_tag.contains("role="), "{norole_tag}");

        let comp_opt = html
            .split("<div")
            .find(|s| s.contains(r#"class="comp-opt""#))
            .and_then(|s| s.split('>').next())
            .expect("comp-opt div");
        assert!(
            comp_opt.contains(r#"role="option""#) && !comp_opt.contains(r#"role="button""#),
            "{comp_opt}"
        );

        let comp_li = html
            .split("<li")
            .nth(1)
            .and_then(|s| s.split('>').next())
            .expect("comp-li");
        assert!(!comp_li.contains(r#"role="button""#), "{comp_li}");
    }

    #[test]
    fn merge_with_drop_zone_chains_onmounted_and_composes_sorted_tr_attrs() {
        use std::cell::{Cell, RefCell};
        use std::collections::HashMap;
        use std::future::Future;
        use std::pin::Pin;
        use std::task::{Context, Waker};

        use dioxus::core::{ElementId, Event as CoreEvent, WriteMutations};
        use dioxus::html::PlatformEventData;

        use crate::core::components::{use_drop_zone_attrs, DropZoneOptions};
        use crate::core::{DndContext, DndProvider, DropOutcome, ZoneRegistry};
        use crate::test::{drag_sim, DragSimProbe};

        const TR_ZONE: ZoneId = ZoneId::new(142);

        #[derive(Default)]
        struct IdTracker {
            by_id: HashMap<String, ElementId>,
        }
        impl WriteMutations for IdTracker {
            fn append_children(&mut self, _: ElementId, _: usize) {}
            fn assign_node_id(&mut self, _: &'static [u8], _: ElementId) {}
            fn create_placeholder(&mut self, _: ElementId) {}
            fn create_text_node(&mut self, _: &str, _: ElementId) {}
            fn load_template(&mut self, _: dioxus::core::Template, _: usize, _: ElementId) {}
            fn replace_node_with(&mut self, _: ElementId, _: usize) {}
            fn replace_placeholder_with_nodes(&mut self, _: &'static [u8], _: usize) {}
            fn insert_nodes_after(&mut self, _: ElementId, _: usize) {}
            fn insert_nodes_before(&mut self, _: ElementId, _: usize) {}
            fn set_attribute(
                &mut self,
                name: &'static str,
                _: Option<&'static str>,
                value: &AttributeValue,
                id: ElementId,
            ) {
                if name == "id" {
                    if let AttributeValue::Text(text) = value {
                        self.by_id.insert(text.clone(), id);
                    }
                }
            }
            fn set_node_text(&mut self, _: &str, _: ElementId) {}
            fn create_event_listener(&mut self, _: &'static str, _: ElementId) {}
            fn remove_event_listener(&mut self, _: &'static str, _: ElementId) {}
            fn remove_node(&mut self, _: ElementId) {}
            fn push_root(&mut self, _: ElementId) {}
        }

        #[derive(Clone, Props)]
        struct Props {
            delivered: Rc<RefCell<Vec<DropOutcome<u32>>>>,
            dnd_out: Rc<Cell<Option<DndContext<u32>>>>,
            reg_out: Rc<Cell<Option<ZoneRegistry<u32>>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.delivered, &other.delivered)
                    && Rc::ptr_eq(&self.dnd_out, &other.dnd_out)
                    && Rc::ptr_eq(&self.reg_out, &other.reg_out)
            }
        }

        #[component]
        fn MergedRow(props: Props) -> Element {
            let dnd = use_dnd::<u32>();
            let reg = use_zone_registry::<u32>();
            props.dnd_out.set(Some(dnd));
            props.reg_out.set(Some(reg));
            let delivered = props.delivered.clone();
            let drop = use_drop_zone_attrs(
                DropZoneOptions::new(EventHandler::new(move |o| {
                    delivered.borrow_mut().push(o);
                }))
                .with_id(TR_ZONE),
            );
            let drag = use_draggable_attrs(DraggableOptions::new(1u32).with_as_tag(ElementTag::Tr));
            let merged = drag.merge_with_drop_zone(&drop);
            assert!(merged.is_sorted_by_key(|a| (a.name, a.namespace)));
            let row_id = "merged-tr-unit";
            rsx! {
                tr {
                    id: "{row_id}",
                    class: "merged-tr",
                    ..merged,
                    td { "Cell" }
                    {drag.aux()}
                }
            }
        }

        fn app(props: Props) -> Element {
            rsx! {
                DndProvider::<u32> {
                    DragSimProbe::<u32> {}
                    table {
                        tbody {
                            MergedRow {
                                delivered: props.delivered,
                                dnd_out: props.dnd_out,
                                reg_out: props.reg_out,
                            }
                        }
                    }
                }
            }
        }

        let delivered = Rc::new(RefCell::new(Vec::new()));
        let dnd_out = Rc::new(Cell::new(None));
        let reg_out = Rc::new(Cell::new(None));
        let mut dom = VirtualDom::new_with_props(
            app,
            Props {
                delivered: delivered.clone(),
                dnd_out: dnd_out.clone(),
                reg_out: reg_out.clone(),
            },
        );
        let mut ids = IdTracker::default();
        dom.rebuild(&mut ids);

        let mut dnd = dnd_out.get().expect("dnd");
        let reg = reg_out.get().expect("reg");
        let mut sim = drag_sim::<u32>();

        let expected_rect = Rect::new(10.0, 20.0, 200.0, 40.0);
        dom.in_runtime(|| dnd.request_refocus(1u32));
        init_draggable_test_converter();
        let el = *ids.by_id.get("merged-tr-unit").expect("tr id");
        let evt = CoreEvent::new(
            Rc::new(PlatformEventData::new(Box::new(TestStubMounted(
                expected_rect,
            )))) as Rc<dyn std::any::Any>,
            false,
        );
        dom.runtime().handle_event("mounted", evt, el);
        for _ in 0..4 {
            dom.process_events();
            dom.render_immediate(&mut ids);
            let mut cx = Context::from_waker(Waker::noop());
            let mut fut = std::pin::pin!(dom.wait_for_work());
            if Pin::as_mut(&mut fut).poll(&mut cx).is_pending() {
                break;
            }
        }

        assert!(dom.in_runtime(|| reg.mounted_handle(TR_ZONE).is_some()));
        assert_eq!(
            dom.in_runtime(|| reg.cached_rect(TR_ZONE)),
            Some(expected_rect)
        );
        assert!(!sim.claim_refocus(&dom, &1u32));

        sim.pick_up(&dom, 1u32);
        sim.move_to(&dom, Point::new(100.0, 35.0));
        dom.render_immediate(&mut ids);
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains(r#"data-active="true""#), "{html}");
        assert!(html.contains(r#"data-dragging="true""#), "{html}");
        assert!(html.contains(r#"data-over="true""#), "{html}");
        assert!(html.contains("touch-action"), "{html}");
        assert!(!html.contains(r#"role="button""#), "{html}");

        assert_eq!(sim.release(&dom), Some(TR_ZONE));
        assert_eq!(delivered.borrow().len(), 1);
    }
}
