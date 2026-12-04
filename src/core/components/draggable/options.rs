use std::borrow::Cow;
use std::fmt;
use std::rc::Rc;

use dioxus::core::AttributeValue;
use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::activation::DelaySpec;
use crate::core::session::DragCompletion;
use crate::core::types::{
    DndPayload, DragId, DropEffect, ElementTag, Point, PointerId, PointerKind, Rect, TouchSense,
    ZoneId,
};
use crate::core::ActivationPolicy;

use super::super::pointer::{HoldTimer, HOLD_DELAY};
use super::super::{DropZoneAttrs, TagContentModel, CAPTURE_SHIELD_Z_INDEX};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct MeasureGeneration(u64);

impl MeasureGeneration {
    pub(super) const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HoldTrigger {
    pub(super) pointer_id: PointerId,
    pub(super) tolerance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DefaultRole {
    Inherit,
    Suppress,
}

/// Non-render gesture tracking fields bundled into one copy value to reset atomically.
#[derive(Clone, Copy)]
pub(super) struct PressState {
    pub(super) kind: PointerKind,
    pub(super) offset: Point,
    /// Measured at press time so `match_source` overlays avoid a multi-frame pop-in at pickup.
    pub(super) rect: Option<Rect>,
    /// High-water travel distance so moving out and back in cannot revalidate a delay tolerance.
    pub(super) max_travel: f64,
    pub(super) measure_generation: MeasureGeneration,
    pub(super) empty_held_moves: u8,
    pub(super) mods: Modifiers,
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
    pub(super) fn reset_preserving_generation(&mut self) {
        let next_gen = self.measure_generation.next();
        *self = Self {
            measure_generation: next_gen,
            ..Self::default()
        };
    }
}

/// Non-generic HTML elements (table, list, and sectioning/landmark tags) carry
/// implicit ARIA roles that a default `role="button"` would overwrite.
pub(super) const fn suppresses_button_role(tag: ElementTag) -> bool {
    !matches!(tag, ElementTag::Div | ElementTag::Span)
}

/// Configuration for [`use_draggable_attrs`](super::use_draggable_attrs).
#[non_exhaustive]
pub struct DraggableOptions<T: DndPayload> {
    /// The value delivered to whichever drop zone receives this drag.
    pub payload: T,
    /// Stable source identity. Auto-generated once per mounted draggable if `None`.
    pub drag_id: Option<DragId>,
    /// The zone this item currently lives in (reported in `DropOutcome::source`).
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
    pub(super) default_role: DefaultRole,
    pub(super) payload_resolver: Option<Callback<(), T>>,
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
/// [`use_draggable_attrs`](super::use_draggable_attrs).
#[derive(Clone, PartialEq)]
pub struct DraggableAttrs {
    /// Stable source identity used for this draggable.
    pub drag_id: DragId,
    /// Whether this source's drag is currently in flight.
    pub dragging: bool,
    /// Whether dragging is currently disabled.
    pub disabled: bool,
    pub(super) surface: bool,
    pub(super) as_tag: ElementTag,
    pub(super) role: Option<&'static str>,
    pub(super) tabindex: i64,
    pub(super) base_style: &'static str,
    pub(super) show_shield: bool,
    pub(super) hold_pid: Option<PointerId>,
    pub(super) activation_delays: Vec<DelaySpec>,
    pub(super) on_legacy_hold: Callback<PointerId>,
    pub(super) on_constraint_hold: Callback<HoldTrigger>,
    pub(super) on_mounted_cb: Callback<Rc<MountedData>>,
    pub(super) on_pointer_down: Callback<PointerEvent>,
    pub(super) on_pointer_move: Callback<PointerEvent>,
    pub(super) on_pointer_up: Callback<PointerEvent>,
    pub(super) on_pointer_cancel: Callback<PointerEvent>,
    pub(super) on_lost_pointer_capture: Callback<PointerEvent>,
    pub(super) on_pointer_leave: Callback<PointerEvent>,
    pub(super) on_click: Callback<MouseEvent>,
    pub(super) on_focus: Callback<FocusEvent>,
    pub(super) on_blur: Callback<FocusEvent>,
    pub(super) on_touch_move: Callback<TouchEvent>,
    pub(super) on_context_menu: Callback<MouseEvent>,
    pub(super) on_key_down: Callback<KeyboardEvent>,
    pub(super) on_focus_out: Callback<FocusEvent>,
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

    pub(super) fn push_ordered_attrs(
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
        attrs.push(crate::core::components::event_attr(
            "onblur",
            move |evt: FocusEvent| on_blur.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onclick",
            move |evt: MouseEvent| on_click.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "oncontextmenu",
            move |evt: MouseEvent| on_context_menu.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onfocus",
            move |evt: FocusEvent| on_focus.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onfocusout",
            move |evt: FocusEvent| on_focus_out.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onkeydown",
            move |evt: KeyboardEvent| on_key_down.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onlostpointercapture",
            move |evt: PointerEvent| on_lost_pointer_capture.call(evt),
        ));
        if include_mounted {
            let on_mounted = self.on_mounted_cb;
            attrs.push(crate::core::components::event_attr(
                "onmounted",
                move |evt: Event<MountedData>| {
                    on_mounted.call(evt.data());
                },
            ));
        }
        attrs.push(crate::core::components::event_attr(
            "onpointercancel",
            move |evt: PointerEvent| on_pointer_cancel.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onpointerdown",
            move |evt: PointerEvent| on_pointer_down.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onpointerleave",
            move |evt: PointerEvent| on_pointer_leave.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onpointermove",
            move |evt: PointerEvent| on_pointer_move.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "onpointerup",
            move |evt: PointerEvent| on_pointer_up.call(evt),
        ));
        attrs.push(crate::core::components::event_attr(
            "ontouchmove",
            move |evt: TouchEvent| on_touch_move.call(evt),
        ));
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
        attrs.push(crate::core::components::event_attr(
            "onmounted",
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
                    TagContentModel::Table => rsx! {
                        tfoot {
                            style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                            aria_hidden: true,
                            tr {
                                td {
                                    style: "position: fixed; inset: 0; z-index: {CAPTURE_SHIELD_Z_INDEX}; touch-action: none;",
                                    aria_hidden: true,
                                }
                            }
                        }
                    },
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
