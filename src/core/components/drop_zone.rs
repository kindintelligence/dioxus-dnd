use crate::core::access::TryAccess;
use std::fmt;
use std::rc::Rc;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::hooks::{
    is_zone_over, is_zone_rejected, use_bridge_world_with_priority, use_dnd, use_zone_id,
    use_zone_registry, zone_pointer, BridgeGeometry, RegisteredZoneArgs,
};
use crate::core::registry::ZonePolicy;
use crate::core::types::{edge_of, DndPayload, DropOutcome, Edge, EdgeSet, ElementTag, ZoneId};
use crate::core::world::use_joined_window;
use crate::core::{DropEffects, DropQuery};

/// Context marker a `DropZone` provides so zones nested inside it can
/// discover their parent - powering hierarchical keyboard traversal with no
/// configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParentZone(pub ZoneId);

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParentScope {
    Provide,
    Inherit,
}

#[derive(Clone, Copy, PartialEq)]
struct LiveParent {
    /// The `ZoneId` placed in `ParentZone` by the same boundary on mount.
    /// If a nearer ancestor provides `ParentZone` directly without shadowing
    /// `LiveParentZone`, its id differs from `anchor` and takes precedence.
    anchor: ZoneId,
    live: Signal<ZoneId>,
}

#[derive(Clone, Copy, PartialEq)]
struct LiveParentZone(Option<LiveParent>);

/// Read the nearest parent zone, including a bridge whose identity can change.
///
/// Public only for `bridge_drop_zone!` expansions in downstream crates.
#[doc(hidden)]
#[must_use]
pub fn use_parent_zone() -> Option<ZoneId> {
    let live = try_use_context::<LiveParentZone>().and_then(|parent| parent.0);
    let fixed = try_use_context::<ParentZone>().map(|parent| parent.0);
    match (live, fixed) {
        (Some(live), Some(fixed_id)) => {
            if fixed_id != live.anchor {
                Some(fixed_id)
            } else {
                Some(*live.live.read())
            }
        }
        (Some(live), None) => Some(*live.live.read()),
        (None, fixed) => fixed,
    }
}

/// Keyed context boundary used by the exported bridge macro.
///
/// This is public only because macro expansion happens in downstream crates.
#[doc(hidden)]
#[component]
pub fn BridgeParentZoneBoundary(zone_id: ZoneId, children: Element) -> Element {
    let mut live = use_signal(|| zone_id);
    use_effect(use_reactive!(|(zone_id)| {
        if *live.peek() != zone_id {
            live.set(zone_id);
        }
    }));
    use_context_provider(|| {
        LiveParentZone(Some(LiveParent {
            anchor: zone_id,
            live,
        }))
    });
    use_context_provider(|| ParentZone(zone_id));
    rsx! { {children} }
}

#[component]
fn FixedParentZoneBoundary(zone_id: ZoneId, children: Element) -> Element {
    use_context_provider(|| LiveParentZone(None));
    use_context_provider(|| ParentZone(zone_id));
    rsx! { {children} }
}

/// Configuration for [`use_drop_zone_attrs`].
#[non_exhaustive]
pub struct DropZoneOptions<T: DndPayload> {
    /// Stable identity for this zone. Auto-generated if `None`.
    pub id: Option<ZoneId>,
    /// Human label for screen-reader announcements ("Over {label}").
    pub label: Option<String>,
    /// Return `false` to reject a payload (suppresses highlight and drop).
    pub accepts: Option<Callback<T, bool>>,
    /// Rich acceptance predicate with source, effect, input mode, pointer kind,
    /// and drag identity.
    pub accepts_query: Option<Callback<DropQuery<T>, bool>>,
    /// Effects this zone supports. Defaults to `DropEffects::ALL`.
    pub allowed_effects: DropEffects,
    /// Nearest-edge tracking for `data-edge` during pointer hover and
    /// [`DropOutcome::edge`] on drop.
    pub edge: Option<EdgeSet>,
    /// Collision priority for overlapping or competing zones (higher wins; default `0`).
    pub priority: i32,
    /// Fired on a successful drop.
    pub on_drop: EventHandler<DropOutcome<T>>,
}

impl<T: DndPayload> Clone for DropZoneOptions<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            label: self.label.clone(),
            accepts: self.accepts,
            accepts_query: self.accepts_query,
            allowed_effects: self.allowed_effects,
            edge: self.edge,
            priority: self.priority,
            on_drop: self.on_drop,
        }
    }
}

impl<T: DndPayload> PartialEq for DropZoneOptions<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.label == other.label
            && self.accepts == other.accepts
            && self.accepts_query == other.accepts_query
            && self.allowed_effects == other.allowed_effects
            && self.edge == other.edge
            && self.priority == other.priority
            && self.on_drop == other.on_drop
    }
}

impl<T: DndPayload> fmt::Debug for DropZoneOptions<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DropZoneOptions")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("has_accepts", &self.accepts.is_some())
            .field("has_accepts_query", &self.accepts_query.is_some())
            .field("allowed_effects", &self.allowed_effects)
            .field("edge", &self.edge)
            .field("priority", &self.priority)
            .finish_non_exhaustive()
    }
}

impl<T: DndPayload> DropZoneOptions<T> {
    /// Construct drop-zone options with default acceptance, priority `0`, and `on_drop`.
    #[must_use]
    pub fn new(on_drop: EventHandler<DropOutcome<T>>) -> Self {
        Self {
            id: None,
            label: None,
            accepts: None,
            accepts_query: None,
            allowed_effects: DropEffects::default(),
            edge: None,
            priority: 0,
            on_drop,
        }
    }

    #[must_use]
    pub fn with_id(mut self, id: impl Into<Option<ZoneId>>) -> Self {
        self.id = id.into();
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_accepts(mut self, accepts: impl Into<Option<Callback<T, bool>>>) -> Self {
        self.accepts = accepts.into();
        self
    }

    #[must_use]
    pub fn with_accepts_query(
        mut self,
        accepts_query: impl Into<Option<Callback<DropQuery<T>, bool>>>,
    ) -> Self {
        self.accepts_query = accepts_query.into();
        self
    }

    #[must_use]
    pub const fn with_allowed_effects(mut self, allowed_effects: DropEffects) -> Self {
        self.allowed_effects = allowed_effects;
        self
    }

    #[must_use]
    pub fn with_edge(mut self, edge: impl Into<Option<EdgeSet>>) -> Self {
        self.edge = edge.into();
        self
    }

    #[must_use]
    pub const fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }
}

/// Live drop-zone state and attribute bundle returned by [`use_drop_zone_attrs`].
#[derive(Clone, PartialEq)]
pub struct DropZoneAttrs {
    /// Stable identifier registered in [`crate::core::ZoneRegistry`].
    pub zone_id: ZoneId,
    /// Whether an acceptable drag is currently in flight.
    pub active: bool,
    /// Whether an acceptable drag currently hovers this zone.
    pub over: bool,
    /// Whether a rejecting drag currently hovers this zone.
    pub rejected: bool,
    /// Nearest tracked edge during pointer hover, when `edge` is configured.
    pub edge: Option<Edge>,
    on_mounted_cb: Callback<Rc<MountedData>>,
}

impl fmt::Debug for DropZoneAttrs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DropZoneAttrs")
            .field("zone_id", &self.zone_id)
            .field("active", &self.active)
            .field("over", &self.over)
            .field("rejected", &self.rejected)
            .field("edge", &self.edge)
            .finish_non_exhaustive()
    }
}

impl DropZoneAttrs {
    /// Push presence-only `data-*` attributes (`data-active`, `data-edge`,
    /// `data-over`, `data-rejected`) in sorted name order into `attrs`.
    pub(crate) fn push_data_attrs(&self, attrs: &mut Vec<Attribute>) {
        if self.active {
            attrs.push(Attribute::new("data-active", "true", None, false));
        }
        if let Some(edge) = self.edge {
            attrs.push(Attribute::new("data-edge", edge.as_str(), None, false));
        }
        if self.over {
            attrs.push(Attribute::new("data-over", "true", None, false));
        }
        if self.rejected {
            attrs.push(Attribute::new("data-rejected", "true", None, false));
        }
    }

    /// Presence-only `data-*` attributes (`data-active`, `data-edge`,
    /// `data-over`, `data-rejected`) without `onmounted`, in sorted name order.
    #[must_use]
    pub fn data_attrs(&self) -> Vec<Attribute> {
        let cap = usize::from(self.active)
            + usize::from(self.edge.is_some())
            + usize::from(self.over)
            + usize::from(self.rejected);
        if cap == 0 {
            return Vec::new();
        }
        let mut attrs = Vec::with_capacity(cap);
        self.push_data_attrs(&mut attrs);
        attrs
    }

    /// Record the element's mounted handle and measure its client rect.
    /// Call this manually when combining multiple `onmounted` listeners on one element.
    pub fn on_mounted(&self, mounted: Rc<MountedData>) {
        self.on_mounted_cb.call(mounted);
    }

    pub(crate) fn on_mounted_callback(&self) -> Callback<Rc<MountedData>> {
        self.on_mounted_cb
    }

    /// Attributes (`data-active`, `data-edge`, `data-over`, `data-rejected`,
    /// and `onmounted`) ready to spread onto an element via `..zone.attrs()`.
    #[must_use]
    pub fn attrs(&self) -> Vec<Attribute> {
        let cap = 1
            + usize::from(self.active)
            + usize::from(self.edge.is_some())
            + usize::from(self.over)
            + usize::from(self.rejected);
        let mut attrs = Vec::with_capacity(cap);
        self.push_data_attrs(&mut attrs);
        let on_mounted = self.on_mounted_cb;
        attrs.push(super::event_attr(
            "onmounted",
            move |evt: Event<MountedData>| {
                on_mounted.call(evt.data());
            },
        ));
        attrs
    }
}

fn use_drop_zone_attrs_with_parent<T: DndPayload>(
    options: DropZoneOptions<T>,
    parent: Option<ZoneId>,
) -> DropZoneAttrs {
    let dnd = use_dnd::<T>();
    let joined = use_joined_window::<T>();
    let registry = use_zone_registry::<T>();
    let auto_id = use_zone_id();
    let zone_id = options.id.unwrap_or(auto_id);
    let DropZoneOptions {
        id: _,
        label,
        accepts,
        accepts_query,
        allowed_effects,
        edge,
        priority,
        on_drop,
    } = options;

    // Keep predicate identity stable across renders while reading the latest
    // closure synchronously, so inline `accepts` props never trigger registry
    // churn yet `None` remains `None` for zero-clone unconditional zones.
    let mut accepts_slot = use_hook(|| CopyValue::new(accepts));
    accepts_slot.set(accepts);
    let mut accepts_query_slot = use_hook(|| CopyValue::new(accepts_query));
    accepts_query_slot.set(accepts_query);
    let stable_accepts = use_callback(move |payload: T| {
        let cb = accepts_slot.try_read().ok().and_then(|slot| *slot);
        cb.is_none_or(|cb| cb.call(payload))
    });
    let stable_accepts_query = use_callback(move |query: DropQuery<T>| {
        let cb = accepts_query_slot.try_read().ok().and_then(|slot| *slot);
        cb.is_none_or(|cb| cb.call(query))
    });

    let registered_drop = use_callback(move |outcome: DropOutcome<T>| on_drop.call(outcome));
    let registration = crate::core::hooks::use_registered_zone_args(
        registry,
        RegisteredZoneArgs {
            zone_id,
            parent,
            label,
            priority,
            on_drop: registered_drop,
            accepts: accepts.is_some().then_some(stable_accepts),
            policy: ZonePolicy {
                accepts_query: accepts_query.is_some().then_some(stable_accepts_query),
                allowed_effects,
                edge,
            },
        },
    );

    let dragging = dnd.dragging();
    // Evaluate acceptance before hover so rejecting zones never subscribe to `over`,
    // and unconditional zones check payload presence without cloning `T`.
    let is_acceptable = dragging && {
        let proposed = dnd.proposed_effect();
        proposed != crate::core::DropEffect::None
            && allowed_effects.negotiate(proposed).is_some()
            && match (accepts, accepts_query) {
                (None, None) => dnd.has_payload(),
                (Some(cb), None) => dnd.payload().is_some_and(|payload| cb.call(payload)),
                (None, Some(query_cb)) => dnd.payload().is_some_and(|payload| {
                    query_cb.call(super::delivery::drop_query(&dnd, payload, proposed))
                }),
                (Some(cb), Some(query_cb)) => dnd.payload().is_some_and(|payload| {
                    cb.call(payload.clone())
                        && query_cb.call(super::delivery::drop_query(&dnd, payload, proposed))
                }),
            }
    };
    // Memoize hover, rejection, and nearest edge so hovering unrelated zones or
    // moving within the same edge of a hovered zone does not re-render this scope.
    let is_over_memo = use_memo(use_reactive!(|(is_acceptable, zone_id)| {
        is_acceptable && is_zone_over(&dnd, joined, zone_id)
    }));
    let is_over = is_over_memo();
    // Gate rejected check on `!is_acceptable` so acceptable zones never subscribe to `rejected_over`.
    let is_rejected_memo = use_memo(use_reactive!(|(dragging, is_acceptable, zone_id)| {
        dragging && !is_acceptable && is_zone_rejected(&dnd, joined, zone_id)
    }));
    let is_rejected = is_rejected_memo();
    // Read the pointer signal only after hover/mode guards so non-hovered zones
    // never subscribe to per-move re-renders.
    let live_edge_memo = use_memo(use_reactive!(|(edge, zone_id)| {
        let set = edge?;
        if !is_over_memo() || !dnd.mode().is_pointer() {
            return None;
        }
        let pointer = zone_pointer(&dnd, joined);
        let r = registry.cached_rect(zone_id)?;
        Some(edge_of(pointer, r, set))
    }));
    let live_edge = live_edge_memo();
    let on_mounted_cb = use_callback(move |mounted: Rc<MountedData>| {
        if let Some(reg) = registration.try_read().while_alive() {
            crate::core::hooks::mount_and_measure_zone(registry, *reg, mounted);
        }
    });

    DropZoneAttrs {
        zone_id,
        active: is_acceptable,
        over: is_over,
        rejected: is_rejected,
        edge: live_edge,
        on_mounted_cb,
    }
}

/// Headless hook registering a drop target in the enclosing [`crate::core::ZoneRegistry`]
/// without introducing a wrapper element.
///
/// Spread `..zone.attrs()` onto any element you render, or call
/// [`DropZoneAttrs::on_mounted`] manually when merging multiple `onmounted`
/// listeners. Nested zones inherit the nearest ancestor [`ParentZone`] unless
/// you provide one yourself.
#[must_use]
pub fn use_drop_zone_attrs<T: DndPayload>(options: DropZoneOptions<T>) -> DropZoneAttrs {
    let parent = use_parent_zone();
    use_drop_zone_attrs_with_parent(options, parent)
}

/// A drop target registered in the provider's [`crate::core::ZoneRegistry`]
/// for drags carrying `T`.
///
/// Sets `data-active="true"` while an acceptable drag is in flight,
/// `data-over="true"` while hovered by an acceptable drag (pointer, touch, or
/// keyboard), `data-rejected="true"` while hovered by a rejecting drag, and -
/// when `edge` is set - `data-edge="top" | "right" | "bottom" | "left"` during
/// pointer hover (also reported in [`DropOutcome::edge`]). All attributes are
/// omitted when inactive.
///
/// Among overlapping acceptable zones, higher `priority` wins first, breaking
/// ties by later registry order regardless of CSS `z-index`, stacking contexts,
/// or portals; rejecting candidates are skipped at release, and replacing a
/// same-id record retains its slot.
#[component]
pub fn DropZone<T: DndPayload>(
    /// Stable identity for this zone. Auto-generated if omitted.
    #[props(default)]
    id: Option<ZoneId>,
    /// Human label for screen-reader announcements ("Over {label}").
    #[props(default)]
    label: Option<String>,
    /// Return `false` to reject a payload (suppresses highlight and drop).
    /// Keep cheap; registry queries snapshot candidates before calling it.
    #[props(default)]
    accepts: Option<Callback<T, bool>>,
    /// Rich acceptance predicate with source, effect, input mode, pointer
    /// kind, and drag identity.
    #[props(default)]
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
    /// Effects this zone supports. Defaults to all effects for 3.x
    /// compatibility; prefer `DropEffects::STANDARD` for new zones.
    #[props(default)]
    allowed_effects: DropEffects,
    /// Nearest-edge tracking for `data-edge` during pointer hover and
    /// [`DropOutcome::edge`] on drop. Disabled (`None`) by default.
    #[props(default)]
    edge: Option<EdgeSet>,
    /// Collision priority for overlapping or competing zones (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Fired on a successful drop.
    on_drop: EventHandler<DropOutcome<T>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let auto_id = use_zone_id();
    let zone_id = id.unwrap_or(auto_id);
    let parent = use_parent_zone();
    rsx! {
        for (keyed_zone_id, label, attributes, children) in [(zone_id, label, attributes, children)] {
            DropZoneInstance::<T> {
                key: "{keyed_zone_id}",
                zone_id: keyed_zone_id,
                parent,
                parent_scope: ParentScope::Provide,
                label,
                accepts,
                accepts_query,
                allowed_effects,
                edge,
                priority,
                as_tag,
                on_drop,
                attributes,
                {children}
            }
        }
    }
}

#[component]
fn DropZoneInstance<T: DndPayload>(
    zone_id: ZoneId,
    parent: Option<ZoneId>,
    parent_scope: ParentScope,
    label: Option<String>,
    accepts: Option<Callback<T, bool>>,
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
    allowed_effects: DropEffects,
    edge: Option<EdgeSet>,
    priority: i32,
    as_tag: ElementTag,
    on_drop: EventHandler<DropOutcome<T>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let zone = use_drop_zone_attrs_with_parent(
        DropZoneOptions {
            id: Some(zone_id),
            label,
            accepts,
            accepts_query,
            allowed_effects,
            edge,
            priority,
            on_drop,
        },
        parent,
    );
    let mut attributes = attributes;
    super::protect_attributes(
        &mut attributes,
        &[
            "data-active",
            "data-over",
            "data-rejected",
            "data-edge",
            "onmounted",
        ],
    );
    let merged_attrs = if attributes.is_empty() {
        zone.attrs()
    } else {
        let mut merged = Vec::with_capacity(attributes.len() + 5);
        zone.push_data_attrs(&mut merged);
        let on_mounted = zone.on_mounted_cb;
        merged.push(super::event_attr(
            "onmounted",
            move |evt: Event<MountedData>| {
                on_mounted.call(evt.data());
            },
        ));
        merged.extend(attributes);
        merged.sort_by_key(|attr| (attr.name, attr.namespace));
        merged
    };

    let content = match parent_scope {
        ParentScope::Provide => rsx! {
            FixedParentZoneBoundary { zone_id, {children} }
        },
        ParentScope::Inherit => children,
    };

    super::render_element_tag!(as_tag, ..merged_attrs, { content })
}

/// Internal flat target: registered like a `DropZone`, but it deliberately
/// does not become the hierarchical parent of the zones rendered inside it.
#[component]
pub(crate) fn FlatDropZone<T: DndPayload>(
    zone_id: ZoneId,
    #[props(default)] label: Option<String>,
    #[props(default)] accepts_query: Option<Callback<DropQuery<T>, bool>>,
    #[props(default)] edge: Option<EdgeSet>,
    #[props(default)] priority: i32,
    #[props(default)] as_tag: ElementTag,
    on_drop: EventHandler<DropOutcome<T>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let parent = use_parent_zone();
    rsx! {
        for (keyed_zone_id, label, attributes, children) in [(zone_id, label, attributes, children)] {
            DropZoneInstance::<T> {
                key: "{keyed_zone_id}",
                zone_id: keyed_zone_id,
                parent,
                parent_scope: ParentScope::Inherit,
                label,
                accepts: None,
                accepts_query,
                allowed_effects: DropEffects::default(),
                edge,
                priority,
                as_tag,
                on_drop,
                attributes,
                {children}
            }
        }
    }
}

/// A drop target registered in two coexisting payload worlds
/// (`DndProvider<A>` and `DndProvider<B>`) under one shared `ZoneId`.
///
/// Prefer a single [`DropZone`] with an enum payload unless two providers
/// genuinely coexist. For three or more worlds, see
/// [`crate::bridge_drop_zone!`] or [`crate::core::use_bridge_world`].
///
/// Sets `data-active="true"` and `data-over="true"` whenever an acceptable
/// drag from either world qualifies, and `data-rejected="true"` while hovered
/// by a rejecting drag from either world (all omitted when inactive).
#[component]
pub fn BridgeDropZone<A: DndPayload, B: DndPayload>(
    /// Stable identity for this zone, valid in both worlds. Auto-generated
    /// if omitted.
    #[props(default)]
    id: Option<ZoneId>,
    /// Human label for screen-reader announcements, used by both worlds.
    #[props(default)]
    label: Option<String>,
    /// Collision priority for overlapping or competing zones in both worlds
    /// (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Return `false` to reject a payload from the first world.
    #[props(default)]
    accepts_a: Option<Callback<A, bool>>,
    /// Return `false` to reject a payload from the second world.
    #[props(default)]
    accepts_b: Option<Callback<B, bool>>,
    /// Fired when a drag from the first world drops here.
    on_drop_a: EventHandler<DropOutcome<A>>,
    /// Fired when a drag from the second world drops here.
    on_drop_b: EventHandler<DropOutcome<B>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let auto_id = use_zone_id();
    let zone_id = id.unwrap_or(auto_id);
    let parent = use_parent_zone();
    rsx! {
        for (keyed_zone_id, label, attributes, children) in [(zone_id, label, attributes, children)] {
            BridgeDropZoneInstance::<A, B> {
                key: "{keyed_zone_id}",
                zone_id: keyed_zone_id,
                parent,
                label,
                priority,
                as_tag,
                accepts_a,
                accepts_b,
                on_drop_a,
                on_drop_b,
                attributes,
                {children}
            }
        }
    }
}

#[component]
fn BridgeDropZoneInstance<A: DndPayload, B: DndPayload>(
    zone_id: ZoneId,
    parent: Option<ZoneId>,
    label: Option<String>,
    priority: i32,
    as_tag: ElementTag,
    accepts_a: Option<Callback<A, bool>>,
    accepts_b: Option<Callback<B, bool>>,
    on_drop_a: EventHandler<DropOutcome<A>>,
    on_drop_b: EventHandler<DropOutcome<B>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    // Shadow any ancestor bridge's `LiveParentZone` so nested zones attach to this zone.
    use_context_provider(|| LiveParentZone(None));
    use_context_provider(|| ParentZone(zone_id));
    let geometry = use_hook(BridgeGeometry::default);
    let a = use_bridge_world_with_priority::<A>(
        zone_id,
        parent,
        label.clone(),
        accepts_a,
        on_drop_a,
        geometry.clone(),
        priority,
    );
    let b = use_bridge_world_with_priority::<B>(
        zone_id,
        parent,
        label,
        accepts_b,
        on_drop_b,
        geometry.clone(),
        priority,
    );
    let mut attributes = attributes;
    super::protect_attributes(
        &mut attributes,
        &["data-active", "data-over", "data-rejected", "onmounted"],
    );
    let mut merged_attrs = Vec::with_capacity(attributes.len() + 4);
    if a.active || b.active {
        merged_attrs.push(Attribute::new("data-active", "true", None, false));
    }
    if a.over || b.over {
        merged_attrs.push(Attribute::new("data-over", "true", None, false));
    }
    if a.rejected || b.rejected {
        merged_attrs.push(Attribute::new("data-rejected", "true", None, false));
    }
    merged_attrs.push(super::event_attr(
        "onmounted",
        move |evt: Event<MountedData>| {
            geometry.mount_and_measure(evt.data());
        },
    ));
    if !attributes.is_empty() {
        merged_attrs.extend(attributes);
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    }

    super::render_element_tag!(as_tag, { ..merged_attrs, {children} })
}

/// Generates a bridge drop-zone component for N coexisting payload worlds.
///
/// Each `(Type, accepts_prop, on_drop_prop)` entry registers one world with an
/// optional `Callback<Type, bool>` filter and required
/// `EventHandler<DropOutcome<Type>>`. The generated component accepts `id`,
/// `label`, `priority`, `as_tag`, and forwarded `div` attributes, and sets
/// `data-active`, `data-over`, and `data-rejected` whenever any world qualifies.
///
/// Requires `use dioxus::prelude::*;` in scope and an ancestor `DndProvider`
/// for each listed type.
///
/// ```text
/// use dioxus::prelude::*;
/// use dioxus_dnd::prelude::*;
///
/// dioxus_dnd::bridge_drop_zone!(pub StandupZone {
///     (Ticket, accepts_ticket, on_drop_ticket),
///     (Person, accepts_person, on_drop_person),
///     (Alert, accepts_alert, on_drop_alert),
/// });
///
/// rsx! {
///     StandupZone {
///         label: "agenda",
///         accepts_ticket: move |t: Ticket| !t.done,
///         on_drop_ticket: move |o: DropOutcome<Ticket>| { /* … */ },
///         on_drop_person: move |o: DropOutcome<Person>| { /* … */ },
///         on_drop_alert: move |o: DropOutcome<Alert>| { /* … */ },
///         "standup agenda"
///     }
/// }
/// ```
#[macro_export]
macro_rules! bridge_drop_zone {
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident {
            $( ($ty:ty, $accepts:ident, $on_drop:ident) ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[::dioxus::prelude::component]
        #[allow(non_snake_case)]
        $vis fn $name(
            /// Stable identity for this zone, valid in every world.
            /// Auto-generated if omitted.
            #[props(default)]
            id: ::std::option::Option<$crate::core::ZoneId>,
            /// Human label for screen-reader announcements, used by every
            /// world.
            #[props(default)]
            label: ::std::option::Option<::std::string::String>,
            /// Collision priority for overlapping or competing zones in every
            /// world (higher wins; default `0`).
            #[props(default)]
            priority: i32,
            /// HTML element tag to render (defaults to `ElementTag::Div`).
            #[props(default)]
            as_tag: $crate::core::ElementTag,
            $(
                #[props(default)]
                $accepts: ::std::option::Option<::dioxus::prelude::Callback<$ty, bool>>,
                $on_drop: ::dioxus::prelude::EventHandler<$crate::core::DropOutcome<$ty>>,
            )+
            #[props(extends = div, extends = GlobalAttributes)]
            attributes: ::std::vec::Vec<::dioxus::prelude::Attribute>,
            children: ::dioxus::prelude::Element,
        ) -> ::dioxus::prelude::Element {
            use ::dioxus::prelude::*;

            let auto_id = $crate::core::use_zone_id();
            let zone_id = id.unwrap_or(auto_id);
            let parent = $crate::core::use_parent_zone();
            let geometry = use_hook($crate::core::BridgeGeometry::default);
            let mut attributes = attributes;
            attributes.retain(|attribute| {
                !matches!(
                    attribute.name,
                    "data-active" | "data-over" | "data-rejected" | "onmounted"
                )
            });
            let mut active = false;
            let mut over = false;
            let mut rejected = false;
            $(
                let world = $crate::core::hooks::use_bridge_world_with_priority::<$ty>(
                    zone_id,
                    parent,
                    label.clone(),
                    $accepts,
                    $on_drop,
                    geometry.clone(),
                    priority,
                );
                active |= world.active;
                over |= world.over;
                rejected |= world.rejected;
            )+

            let mut merged_attrs = ::std::vec::Vec::with_capacity(attributes.len() + 4);
            if active {
                merged_attrs.push(::dioxus::prelude::Attribute::new(
                    "data-active",
                    "true",
                    None,
                    false,
                ));
            }
            if over {
                merged_attrs.push(::dioxus::prelude::Attribute::new(
                    "data-over",
                    "true",
                    None,
                    false,
                ));
            }
            if rejected {
                merged_attrs.push(::dioxus::prelude::Attribute::new(
                    "data-rejected",
                    "true",
                    None,
                    false,
                ));
            }
            merged_attrs.push(::dioxus::prelude::Attribute::new(
                "onmounted",
                ::dioxus::core::AttributeValue::listener(
                    move |evt: Event<::dioxus::html::PlatformEventData>| {
                        let mounted = evt.map(|data| ::dioxus::html::MountedData::from(data));
                        geometry.mount_and_measure(mounted.data());
                    },
                ),
                None,
                false,
            ));
            if !attributes.is_empty() {
                merged_attrs.extend(attributes);
                merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
            }

            #[allow(unreachable_patterns)]
            let element = match as_tag {
                $crate::core::ElementTag::Div => rsx! { div { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Span => rsx! { span { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Li => rsx! { li { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Ul => rsx! { ul { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Ol => rsx! { ol { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Table => rsx! { table { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Thead => rsx! { thead { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Tbody => rsx! { tbody { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Tfoot => rsx! { tfoot { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Tr => rsx! { tr { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Th => rsx! { th { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Td => rsx! { td { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Section => {
                    rsx! { section { ..merged_attrs, {children} } }
                }
                $crate::core::ElementTag::Article => {
                    rsx! { article { ..merged_attrs, {children} } }
                }
                $crate::core::ElementTag::Aside => rsx! { aside { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Main => rsx! { main { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Nav => rsx! { nav { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Header => rsx! { header { ..merged_attrs, {children} } },
                $crate::core::ElementTag::Footer => rsx! { footer { ..merged_attrs, {children} } },
                _ => rsx! { div { ..merged_attrs, {children} } },
            };

            rsx! {
                $crate::core::BridgeParentZoneBoundary {
                    key: "{zone_id}",
                    zone_id,
                    {element}
                }
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::core::{DndProvider, DropEffect, Point, ZoneRegistry};
    use crate::test::harness::TestDom;

    #[component]
    fn ProposedEffectProbe() -> Element {
        let mut dnd = use_dnd::<u8>();
        use_hook(move || {
            dnd.start(
                7,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                crate::core::DragMode::default(),
            );
            dnd.set_proposed_effect(DropEffect::Copy);
        });
        rsx! {
            DropZone::<u8> {
                allowed_effects: DropEffects::COPY,
                accepts_query: move |query: DropQuery<u8>| {
                    query.proposed_effect == DropEffect::Copy
                },
                on_drop: move |_| {},
                "copy target"
            }
        }
    }

    fn proposed_effect_app() -> Element {
        rsx! {
            DndProvider::<u8> { ProposedEffectProbe {} }
        }
    }

    #[test]
    fn active_state_uses_the_live_proposed_effect() {
        let mut dom = TestDom::new(proposed_effect_app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            html.contains(r#"data-active="true""#),
            "copy target stayed dark: {html}"
        );
    }

    #[derive(Clone, Props)]
    struct DynamicIdProps {
        phase: Rc<Cell<bool>>,
        registry: Rc<Cell<Option<ZoneRegistry<u8>>>>,
    }

    impl PartialEq for DynamicIdProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.phase, &other.phase)
        }
    }

    fn dynamic_id_app(props: DynamicIdProps) -> Element {
        let id = if props.phase.get() {
            ZoneId::new(2)
        } else {
            ZoneId::new(1)
        };
        rsx! {
            DndProvider::<u8> {
                DropZone::<u8> {
                    id,
                    on_drop: move |_| {},
                    DynamicIdProbe { expected: id, registry: props.registry }
                }
            }
        }
    }

    #[component]
    fn DynamicIdProbe(expected: ZoneId, registry: Rc<Cell<Option<ZoneRegistry<u8>>>>) -> Element {
        let live = use_zone_registry::<u8>();
        registry.set(Some(live));
        assert!(
            live.contains(expected),
            "a zone's children render once it is registered"
        );
        rsx! { div {} }
    }

    #[test]
    fn changing_an_explicit_id_replaces_the_registered_instance() {
        let phase = Rc::new(Cell::new(false));
        let registry = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            dynamic_id_app,
            DynamicIdProps {
                phase: phase.clone(),
                registry: registry.clone(),
            },
        );
        dom.rebuild_in_place();
        let registry = registry.get().expect("the probe captured the registry");
        dom.in_runtime(|| {
            assert!(registry.contains(ZoneId::new(1)));
            assert!(!registry.contains(ZoneId::new(2)));
        });

        phase.set(true);
        dom.mark_dirty(ScopeId::APP);
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        // Dioxus 0.8 renders the new keyed instance before it unmounts the
        // old one, so the swap is only complete once the render is.
        dom.in_runtime(|| {
            assert!(
                registry.contains(ZoneId::new(2)),
                "the new id is registered"
            );
            assert!(
                !registry.contains(ZoneId::new(1)),
                "the old id's instance is gone"
            );
        });
    }

    #[component]
    fn CustomParentBoundary(zone_id: ZoneId, children: Element) -> Element {
        provide_context(ParentZone(zone_id));
        rsx! { {children} }
    }

    #[test]
    fn nested_drop_zones_inside_bridge_parent_boundary_shadow_live_parent() {
        type ParentLog = Rc<std::cell::RefCell<Vec<(ZoneId, Option<ZoneId>)>>>;
        let parents: ParentLog = Rc::new(std::cell::RefCell::new(Vec::new()));

        #[derive(Clone, Props)]
        struct NestingProps {
            parents: ParentLog,
        }
        impl PartialEq for NestingProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.parents, &other.parents)
            }
        }

        #[component]
        fn RecordParents(parents: ParentLog) -> Element {
            let registry = use_zone_registry::<u8>();
            let mut out = parents.borrow_mut();
            out.clear();
            for id in [
                ZoneId::new(20),
                ZoneId::new(30),
                ZoneId::new(40),
                ZoneId::new(50),
            ] {
                out.push((id, registry.parent_of(id)));
            }
            rsx! {}
        }

        fn nesting_app(props: NestingProps) -> Element {
            rsx! {
                DndProvider::<u8> {
                    DndProvider::<String> {
                        BridgeParentZoneBoundary { zone_id: ZoneId::new(10),
                            DropZone::<u8> { id: ZoneId::new(20), on_drop: move |_| {},
                                DropZone::<u8> { id: ZoneId::new(30), on_drop: move |_| {}, "leaf" }
                            }
                            BridgeDropZone::<u8, String> {
                                id: ZoneId::new(21),
                                on_drop_a: move |_| {},
                                on_drop_b: move |_| {},
                                DropZone::<u8> { id: ZoneId::new(40), on_drop: move |_| {}, "bridge-leaf" }
                            }
                            CustomParentBoundary { zone_id: ZoneId::new(22),
                                DropZone::<u8> { id: ZoneId::new(50), on_drop: move |_| {}, "custom-leaf" }
                            }
                        }
                        RecordParents { parents: props.parents }
                    }
                }
            }
        }

        let mut dom = TestDom::new_with_props(
            nesting_app,
            NestingProps {
                parents: parents.clone(),
            },
        );
        dom.rebuild_in_place();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);

        assert_eq!(
            parents.borrow().as_slice(),
            &[
                (ZoneId::new(20), Some(ZoneId::new(10))),
                (ZoneId::new(30), Some(ZoneId::new(20))),
                (ZoneId::new(40), Some(ZoneId::new(21))),
                (ZoneId::new(50), Some(ZoneId::new(22))),
            ]
        );
    }

    #[test]
    fn drop_zone_evaluates_accepts_once_per_render_and_syncs_parent_without_remounting() {
        let accepts_calls = Rc::new(Cell::new(0usize));
        let child_mounts = Rc::new(Cell::new(0usize));
        let parent_id = Rc::new(Cell::new(ZoneId::new(100)));
        let registry_slot = Rc::new(Cell::new(None::<crate::core::ZoneRegistry<u8>>));

        #[derive(Clone, Props)]
        struct Props {
            accepts_calls: Rc<Cell<usize>>,
            child_mounts: Rc<Cell<usize>>,
            parent_id: Rc<Cell<ZoneId>>,
            registry_slot: Rc<Cell<Option<crate::core::ZoneRegistry<u8>>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.accepts_calls, &other.accepts_calls)
            }
        }

        #[component]
        fn ChildCounter(mounts: Rc<Cell<usize>>) -> Element {
            use_hook(|| mounts.set(mounts.get() + 1));
            rsx! { "child" }
        }

        #[component]
        fn ActiveDrag(
            zone_parent: ZoneId,
            accepts_calls: Rc<Cell<usize>>,
            child_mounts: Rc<Cell<usize>>,
            registry_slot: Rc<Cell<Option<crate::core::ZoneRegistry<u8>>>>,
        ) -> Element {
            let mut dnd = use_dnd::<u8>();
            let registry = use_zone_registry::<u8>();
            registry_slot.set(Some(registry));
            use_hook(move || {
                dnd.start(
                    1,
                    None,
                    Point::new(10.0, 10.0),
                    Point::default(),
                    crate::core::DropEffect::Move,
                    crate::core::DragMode::default(),
                );
                dnd.enter(ZoneId::new(200));
            });
            rsx! {
                BridgeParentZoneBoundary { zone_id: zone_parent,
                    DropZone::<u8> {
                        id: ZoneId::new(200),
                        edge: EdgeSet::All,
                        accepts: move |_: u8| {
                            accepts_calls.set(accepts_calls.get() + 1);
                            true
                        },
                        on_drop: move |_| {},
                        ChildCounter { mounts: child_mounts }
                    }
                }
            }
        }

        fn app(props: Props) -> Element {
            let zone_parent = props.parent_id.get();
            rsx! {
                DndProvider::<u8> {
                    ActiveDrag {
                        zone_parent,
                        accepts_calls: props.accepts_calls,
                        child_mounts: props.child_mounts,
                        registry_slot: props.registry_slot,
                    }
                }
            }
        }

        let mut dom = TestDom::new_with_props(
            app,
            Props {
                accepts_calls: accepts_calls.clone(),
                child_mounts: child_mounts.clone(),
                parent_id: parent_id.clone(),
                registry_slot: registry_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        let registry = registry_slot.get().expect("registry");
        assert_eq!(
            accepts_calls.get(),
            1,
            "accepts must be called once per render"
        );
        assert_eq!(child_mounts.get(), 1);
        assert_eq!(
            dom.in_runtime(|| registry.parent_of(ZoneId::new(200))),
            Some(ZoneId::new(100))
        );

        parent_id.set(ZoneId::new(101));
        dom.mark_dirty(ScopeId::APP);
        for _ in 0..4 {
            dom.process_events();
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
        assert_eq!(
            child_mounts.get(),
            1,
            "children must not remount on parent change"
        );
        assert_eq!(
            dom.in_runtime(|| registry.parent_of(ZoneId::new(200))),
            Some(ZoneId::new(101))
        );
    }

    #[test]
    fn rejecting_drop_zone_emits_data_rejected_only_when_hovered() {
        use crate::core::Rect;
        use crate::test::{drag_sim, DragSimProbe};

        #[derive(Clone, PartialEq)]
        struct RejectPayload(u8);

        fn app() -> Element {
            rsx! {
                DndProvider::<RejectPayload> {
                    DragSimProbe::<RejectPayload> {}
                    DropZone::<RejectPayload> {
                        id: ZoneId::new(1),
                        accepts: move |p: RejectPayload| p.0 == 1,
                        on_drop: move |_| {},
                        "zone-one"
                    }
                    DropZone::<RejectPayload> {
                        id: ZoneId::new(2),
                        accepts: move |p: RejectPayload| p.0 == 2,
                        on_drop: move |_| {},
                        "zone-two"
                    }
                }
            }
        }

        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let mut sim = drag_sim::<RejectPayload>();
        sim.place(dom.vdom(), ZoneId::new(1), Rect::new(0.0, 0.0, 100.0, 50.0));
        sim.place(
            dom.vdom(),
            ZoneId::new(2),
            Rect::new(200.0, 0.0, 100.0, 50.0),
        );

        assert!(!dioxus_ssr::render(dom.vdom()).contains("data-rejected"));

        sim.pick_up(dom.vdom(), RejectPayload(1));
        dom.rerender();
        assert!(
            !dioxus_ssr::render(dom.vdom()).contains("data-rejected"),
            "not hovered yet -> data-rejected must be absent"
        );

        sim.move_to(dom.vdom(), Point::new(50.0, 25.0));
        dom.rerender();
        let html_accept = dioxus_ssr::render(dom.vdom());
        assert!(html_accept.contains(r#"data-over="true""#), "{html_accept}");
        assert!(
            !html_accept.contains("data-rejected"),
            "accepted hover must not emit data-rejected: {html_accept}"
        );

        sim.move_to(dom.vdom(), Point::new(250.0, 25.0));
        dom.rerender();
        let html_reject = dioxus_ssr::render(dom.vdom());
        assert!(
            html_reject.contains(r#"data-rejected="true""#),
            "rejected hover must emit data-rejected=\"true\": {html_reject}"
        );
        assert!(
            !html_reject.contains("data-over"),
            "rejected hover must not emit data-over: {html_reject}"
        );

        sim.move_to(dom.vdom(), Point::new(500.0, 500.0));
        dom.rerender();
        assert!(
            !dioxus_ssr::render(dom.vdom()).contains("data-rejected"),
            "moving off rejecting zone must clear data-rejected"
        );
    }

    #[test]
    fn drop_zone_as_tag_priority_and_headless_hook_work() {
        use crate::core::Rect;
        use crate::test::{drag_sim, DragSimProbe};

        #[derive(Clone, PartialEq)]
        struct TagPayload(u8);

        #[component]
        fn HeadlessZone(dropped: Rc<Cell<u8>>) -> Element {
            let zone = use_drop_zone_attrs(
                DropZoneOptions::<TagPayload>::new(EventHandler::new(
                    move |o: DropOutcome<TagPayload>| dropped.set(o.payload.0),
                ))
                .with_id(ZoneId::new(3))
                .with_priority(20),
            );
            rsx! {
                section {
                    ..zone.attrs(),
                    "headless"
                }
            }
        }

        #[derive(Clone, Props)]
        struct TagProps {
            dropped: Rc<Cell<u8>>,
        }
        impl PartialEq for TagProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.dropped, &other.dropped)
            }
        }

        fn app(props: TagProps) -> Element {
            rsx! {
                DndProvider::<TagPayload> {
                    DragSimProbe::<TagPayload> {}
                    DropZone::<TagPayload> {
                        id: ZoneId::new(1),
                        as_tag: ElementTag::Li,
                        on_drop: move |_| {},
                        "list-item"
                    }
                    DropZone::<TagPayload> {
                        id: ZoneId::new(2),
                        as_tag: ElementTag::Tr,
                        on_drop: move |_| {},
                        td { "row-cell" }
                    }
                    HeadlessZone { dropped: props.dropped }
                }
            }
        }

        let dropped = Rc::new(Cell::new(0));
        let mut dom = TestDom::new_with_props(
            app,
            TagProps {
                dropped: dropped.clone(),
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(html.contains("<li"), "expected <li> tag: {html}");
        assert!(html.contains("<tr"), "expected <tr> tag: {html}");
        assert!(html.contains("<section"), "expected <section> tag: {html}");

        let mut sim = drag_sim::<TagPayload>();
        let shared = Rect::new(0.0, 0.0, 100.0, 100.0);
        sim.place(dom.vdom(), ZoneId::new(1), shared);
        sim.place(dom.vdom(), ZoneId::new(2), shared);
        sim.place(dom.vdom(), ZoneId::new(3), shared);

        sim.pick_up(dom.vdom(), TagPayload(42));
        sim.move_to(dom.vdom(), Point::new(50.0, 50.0));
        dom.rerender();
        assert_eq!(sim.over(dom.vdom()), Some(ZoneId::new(3)));
        assert_eq!(sim.release(dom.vdom()), Some(ZoneId::new(3)));
        assert_eq!(dropped.get(), 42);
    }

    crate::bridge_drop_zone!(TestMacroBridge {
        (u32, accepts_a, on_drop_a),
        (String, accepts_b, on_drop_b),
    });

    #[test]
    fn bridge_zones_support_priority_as_tag_and_data_rejected() {
        use crate::core::hooks::use_bridge_world;
        use crate::core::Rect;
        use crate::test::{drag_sim, DragSimProbe};

        const BRIDGE: ZoneId = ZoneId::new(501);
        const LOW: ZoneId = ZoneId::new(502);
        const MACRO: ZoneId = ZoneId::new(503);
        const WORLD: ZoneId = ZoneId::new(504);

        #[derive(Clone, Props)]
        struct BridgeTestProps {
            world_rejected: Rc<Cell<bool>>,
            dropped: Rc<Cell<Option<&'static str>>>,
        }
        impl PartialEq for BridgeTestProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.world_rejected, &other.world_rejected)
                    && Rc::ptr_eq(&self.dropped, &other.dropped)
            }
        }

        #[component]
        fn WorldProbe(world_rejected: Rc<Cell<bool>>) -> Element {
            let geometry = use_hook(BridgeGeometry::default);
            let w = use_bridge_world::<u32>(
                WORLD,
                None,
                None,
                Some(Callback::new(|v: u32| v >= 10)),
                EventHandler::new(|_| {}),
                geometry,
            );
            world_rejected.set(w.rejected);
            rsx! { div { "probe" } }
        }

        fn app(props: BridgeTestProps) -> Element {
            let d1 = props.dropped.clone();
            let d2 = props.dropped.clone();
            let d3 = props.dropped.clone();
            rsx! {
                DndProvider::<u32> {
                    DndProvider::<String> {
                        DragSimProbe::<u32> {}
                        BridgeDropZone::<u32, String> {
                            id: BRIDGE,
                            priority: 10,
                            as_tag: ElementTag::Section,
                            class: "b-sec",
                            accepts_a: move |v: u32| v >= 10,
                            on_drop_a: move |_| d1.set(Some("bridge")),
                            on_drop_b: move |_| {},
                            "bridge"
                        }
                        DropZone::<u32> {
                            id: LOW,
                            priority: 0,
                            on_drop: move |_| d2.set(Some("low")),
                            "low"
                        }
                        TestMacroBridge {
                            id: MACRO,
                            priority: 10,
                            as_tag: ElementTag::Article,
                            class: "b-art",
                            accepts_a: move |v: u32| v >= 10,
                            on_drop_a: move |_| d3.set(Some("macro")),
                            on_drop_b: move |_| {},
                            "macro"
                        }
                        WorldProbe { world_rejected: props.world_rejected }
                    }
                }
            }
        }

        let world_rejected = Rc::new(Cell::new(false));
        let dropped = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            BridgeTestProps {
                world_rejected: world_rejected.clone(),
                dropped: dropped.clone(),
            },
        );
        dom.rebuild_in_place();
        let idle = dioxus_ssr::render(dom.vdom());
        assert!(idle.contains(r#"<section class="b-sec""#), "{idle}");
        assert!(idle.contains(r#"<article class="b-art""#), "{idle}");
        assert!(!idle.contains("data-rejected"), "{idle}");

        let mut sim = drag_sim::<u32>();
        sim.place(dom.vdom(), BRIDGE, Rect::new(0.0, 0.0, 100.0, 50.0));
        sim.place(dom.vdom(), LOW, Rect::new(0.0, 0.0, 100.0, 50.0));
        sim.place(dom.vdom(), MACRO, Rect::new(150.0, 0.0, 100.0, 50.0));
        sim.place(dom.vdom(), WORLD, Rect::new(300.0, 0.0, 100.0, 50.0));

        sim.pick_up(dom.vdom(), 20u32);
        sim.move_to(dom.vdom(), Point::new(50.0, 25.0));
        assert_eq!(sim.release(dom.vdom()), Some(BRIDGE));
        assert_eq!(dropped.get(), Some("bridge"));

        sim.pick_up(dom.vdom(), 1u32);
        sim.move_to(dom.vdom(), Point::new(50.0, 25.0));
        dom.rerender();
        let h1 = dioxus_ssr::render(dom.vdom());
        assert!(h1.contains(r#"data-rejected="true""#), "{h1}");

        sim.move_to(dom.vdom(), Point::new(200.0, 25.0));
        dom.rerender();
        let h2 = dioxus_ssr::render(dom.vdom());
        let art = h2
            .split("<article")
            .nth(1)
            .and_then(|s| s.split('>').next())
            .expect("article tag");
        assert!(art.contains(r#"data-rejected="true""#), "{art}");

        sim.move_to(dom.vdom(), Point::new(350.0, 25.0));
        dom.rerender();
        assert!(world_rejected.get());

        sim.move_to(dom.vdom(), Point::new(900.0, 900.0));
        dom.rerender();
        assert!(!world_rejected.get());
        sim.cancel(dom.vdom());
    }
}
