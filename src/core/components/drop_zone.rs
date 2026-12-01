use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::hooks::{
    is_zone_over, use_bridge_world, use_dnd, use_zone_id, use_zone_registry, zone_pointer,
    BridgeGeometry,
};
use crate::core::registry::ZonePolicy;
use crate::core::types::{edge_of, DropOutcome, EdgeSet, ZoneId};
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

/// A drop target registered in the provider's [`crate::core::ZoneRegistry`]
/// for drags carrying `T`.
///
/// Sets `data-active="true"` while an acceptable drag is in flight,
/// `data-over="true"` while hovered (pointer, touch, or keyboard), and - when
/// `edge` is set - `data-edge="top" | "right" | "bottom" | "left"` during
/// pointer hover (also reported in [`DropOutcome::edge`]). All attributes are
/// omitted when inactive.
///
/// Among overlapping acceptable zones, the later registry record wins
/// regardless of CSS `z-index`, stacking contexts, or portals; rejecting
/// later records are skipped at release, and replacing a same-id record
/// retains its slot.
#[component]
pub fn DropZone<T: Clone + PartialEq + 'static>(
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
    /// Fired on a successful drop.
    on_drop: EventHandler<DropOutcome<T>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let auto_id = use_zone_id();
    let zone_id = id.unwrap_or(auto_id);
    let parent = use_parent_zone();
    rsx! {
        for keyed_zone_id in [zone_id] {
            DropZoneInstance::<T> {
                key: "{keyed_zone_id.0}",
                zone_id: keyed_zone_id,
                parent,
                parent_scope: ParentScope::Provide,
                label: label.clone(),
                accepts,
                accepts_query,
                allowed_effects,
                edge,
                on_drop,
                attributes: attributes.clone(),
                {children.clone()}
            }
        }
    }
}

#[component]
fn DropZoneInstance<T: Clone + PartialEq + 'static>(
    zone_id: ZoneId,
    parent: Option<ZoneId>,
    parent_scope: ParentScope,
    label: Option<String>,
    accepts: Option<Callback<T, bool>>,
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
    allowed_effects: DropEffects,
    edge: Option<EdgeSet>,
    on_drop: EventHandler<DropOutcome<T>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let dnd = use_dnd::<T>();
    let joined = use_joined_window::<T>();
    let registry = use_zone_registry::<T>();
    let registered_drop = use_callback(move |outcome: DropOutcome<T>| on_drop.call(outcome));
    let registration = crate::core::hooks::use_registered_zone(
        registry,
        zone_id,
        parent,
        label,
        registered_drop,
        accepts,
        ZonePolicy {
            accepts_query,
            allowed_effects,
            edge,
        },
    );

    let dragging = dnd.dragging();
    let is_over = dragging && is_zone_over(&dnd, joined, zone_id);
    let is_acceptable = dragging && {
        let proposed = dnd.proposed_effect();
        proposed != crate::core::DropEffect::None
            && allowed_effects.negotiate(proposed).is_some()
            && match dnd.payload() {
                Some(payload) => match (accepts, accepts_query) {
                    (Some(cb), Some(query_cb)) => {
                        cb.call(payload.clone())
                            && query_cb.call(super::delivery::drop_query(&dnd, payload, proposed))
                    }
                    (Some(cb), None) => cb.call(payload),
                    (None, Some(query_cb)) => {
                        query_cb.call(super::delivery::drop_query(&dnd, payload, proposed))
                    }
                    (None, None) => true,
                },
                None => false,
            }
    };
    // Read the pointer signal only after the hover/mode guards so non-hovered
    // zones do not subscribe to per-move re-renders.
    let live_edge: Option<&'static str> = edge.and_then(|set| {
        if !is_over || !is_acceptable || !dnd.mode().is_pointer() {
            return None;
        }
        let r = registry.cached_rect(zone_id)?;
        let pointer = zone_pointer(&dnd, joined);
        Some(edge_of(pointer, r, set).as_str())
    });
    let mut attributes = attributes;
    super::protect_attributes(
        &mut attributes,
        &["data-active", "data-over", "data-edge", "onmounted"],
    );

    let content = match parent_scope {
        ParentScope::Provide => rsx! {
            FixedParentZoneBoundary { zone_id, {children} }
        },
        ParentScope::Inherit => children,
    };

    rsx! {
        div {
            "data-active": if is_acceptable { "true" },
            "data-over": if is_over && is_acceptable { "true" },
            "data-edge": live_edge,
            onmounted: move |evt: Event<MountedData>| {
                crate::core::hooks::mount_and_measure_zone(registry, registration, evt.data());
            },
            ..attributes,
            {content}
        }
    }
}

/// Internal flat target: registered like a `DropZone`, but it deliberately
/// does not become the hierarchical parent of the zones rendered inside it.
#[component]
pub(crate) fn FlatDropZone<T: Clone + PartialEq + 'static>(
    zone_id: ZoneId,
    #[props(default)] label: Option<String>,
    #[props(default)] accepts_query: Option<Callback<DropQuery<T>, bool>>,
    #[props(default)] edge: Option<EdgeSet>,
    on_drop: EventHandler<DropOutcome<T>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let parent = use_parent_zone();
    rsx! {
        for keyed_zone_id in [zone_id] {
            DropZoneInstance::<T> {
                key: "{keyed_zone_id.0}",
                zone_id: keyed_zone_id,
                parent,
                parent_scope: ParentScope::Inherit,
                label: label.clone(),
                accepts: None,
                accepts_query,
                allowed_effects: DropEffects::default(),
                edge,
                on_drop,
                attributes: attributes.clone(),
                {children.clone()}
            }
        }
    }
}

/// A drop target registered in two coexisting payload worlds
/// (`DndProvider<A>` and `DndProvider<B>`) under one shared `ZoneId`.
///
/// Prefer a single [`DropZone`] with an enum payload unless two providers
/// genuinely coexist. For three or more worlds, see
/// [`crate::bridge_drop_zone!`] or [`use_bridge_world`].
///
/// Sets `data-active="true"` and `data-over="true"` whenever an acceptable
/// drag from either world qualifies.
#[component]
pub fn BridgeDropZone<A: Clone + PartialEq + 'static, B: Clone + PartialEq + 'static>(
    /// Stable identity for this zone, valid in both worlds. Auto-generated
    /// if omitted.
    #[props(default)]
    id: Option<ZoneId>,
    /// Human label for screen-reader announcements, used by both worlds.
    #[props(default)]
    label: Option<String>,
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
        for keyed_zone_id in [zone_id] {
            BridgeDropZoneInstance::<A, B> {
                key: "{keyed_zone_id.0}",
                zone_id: keyed_zone_id,
                parent,
                label: label.clone(),
                accepts_a,
                accepts_b,
                on_drop_a,
                on_drop_b,
                attributes: attributes.clone(),
                {children.clone()}
            }
        }
    }
}

#[component]
fn BridgeDropZoneInstance<A: Clone + PartialEq + 'static, B: Clone + PartialEq + 'static>(
    zone_id: ZoneId,
    parent: Option<ZoneId>,
    label: Option<String>,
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
    let a = use_bridge_world::<A>(
        zone_id,
        parent,
        label.clone(),
        accepts_a,
        on_drop_a,
        geometry.clone(),
    );
    let b = use_bridge_world::<B>(
        zone_id,
        parent,
        label,
        accepts_b,
        on_drop_b,
        geometry.clone(),
    );
    let mut attributes = attributes;
    super::protect_attributes(&mut attributes, &["data-active", "data-over", "onmounted"]);

    rsx! {
        div {
            "data-active": if a.active || b.active { "true" },
            "data-over": if a.over || b.over { "true" },
            onmounted: move |evt: Event<MountedData>| {
                geometry.mount_and_measure(evt.data());
            },
            ..attributes,
            {children}
        }
    }
}

/// Generates a bridge drop-zone component for N coexisting payload worlds.
///
/// Each `(Type, accepts_prop, on_drop_prop)` entry registers one world with an
/// optional `Callback<Type, bool>` filter and required
/// `EventHandler<DropOutcome<Type>>`. The generated component accepts `id`,
/// `label`, and forwarded `div` attributes, and sets `data-active`/`data-over`
/// whenever any world qualifies.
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
                !matches!(attribute.name, "data-active" | "data-over" | "onmounted")
            });
            let mut active = false;
            let mut over = false;
            $(
                let world = $crate::core::use_bridge_world::<$ty>(
                    zone_id,
                    parent,
                    label.clone(),
                    $accepts,
                    $on_drop,
                    geometry.clone(),
                );
                active |= world.active;
                over |= world.over;
            )+

            rsx! {
                $crate::core::BridgeParentZoneBoundary {
                    key: "{zone_id.0}",
                    zone_id,
                    div {
                        "data-active": if active { "true" },
                        "data-over": if over { "true" },
                        onmounted: move |evt: Event<::dioxus::html::MountedData>| {
                            geometry.mount_and_measure(evt.data());
                        },
                        ..attributes,
                        {children}
                    }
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
    use crate::core::{DndProvider, DropEffect, Point};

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
        let mut dom = VirtualDom::new(proposed_effect_app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains(r#"data-active="true""#),
            "copy target stayed dark: {html}"
        );
    }

    #[derive(Clone, Props)]
    struct DynamicIdProps {
        phase: Rc<Cell<bool>>,
    }

    impl PartialEq for DynamicIdProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.phase, &other.phase)
        }
    }

    fn dynamic_id_app(props: DynamicIdProps) -> Element {
        let id = if props.phase.get() {
            ZoneId(2)
        } else {
            ZoneId(1)
        };
        rsx! {
            DndProvider::<u8> {
                DropZone::<u8> {
                    id,
                    on_drop: move |_| {},
                    DynamicIdProbe { expected: id }
                }
            }
        }
    }

    #[component]
    fn DynamicIdProbe(expected: ZoneId) -> Element {
        let registry = use_zone_registry::<u8>();
        let stale = if expected == ZoneId(1) {
            ZoneId(2)
        } else {
            ZoneId(1)
        };
        assert!(registry.contains(expected));
        assert!(!registry.contains(stale));
        rsx! { div {} }
    }

    #[test]
    fn changing_an_explicit_id_replaces_the_registered_instance() {
        let phase = Rc::new(Cell::new(false));
        let mut dom = VirtualDom::new_with_props(
            dynamic_id_app,
            DynamicIdProps {
                phase: phase.clone(),
            },
        );
        dom.rebuild_in_place();

        phase.set(true);
        dom.mark_dirty(ScopeId::APP);
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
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
            for id in [ZoneId(20), ZoneId(30), ZoneId(40), ZoneId(50)] {
                out.push((id, registry.parent_of(id)));
            }
            rsx! {}
        }

        fn nesting_app(props: NestingProps) -> Element {
            rsx! {
                DndProvider::<u8> {
                    DndProvider::<String> {
                        BridgeParentZoneBoundary { zone_id: ZoneId(10),
                            DropZone::<u8> { id: ZoneId(20), on_drop: move |_| {},
                                DropZone::<u8> { id: ZoneId(30), on_drop: move |_| {}, "leaf" }
                            }
                            BridgeDropZone::<u8, String> {
                                id: ZoneId(21),
                                on_drop_a: move |_| {},
                                on_drop_b: move |_| {},
                                DropZone::<u8> { id: ZoneId(40), on_drop: move |_| {}, "bridge-leaf" }
                            }
                            CustomParentBoundary { zone_id: ZoneId(22),
                                DropZone::<u8> { id: ZoneId(50), on_drop: move |_| {}, "custom-leaf" }
                            }
                        }
                        RecordParents { parents: props.parents }
                    }
                }
            }
        }

        let mut dom = VirtualDom::new_with_props(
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
                (ZoneId(20), Some(ZoneId(10))),
                (ZoneId(30), Some(ZoneId(20))),
                (ZoneId(40), Some(ZoneId(21))),
                (ZoneId(50), Some(ZoneId(22))),
            ]
        );
    }

    #[test]
    fn drop_zone_evaluates_accepts_once_per_render_and_syncs_parent_without_remounting() {
        let accepts_calls = Rc::new(Cell::new(0usize));
        let child_mounts = Rc::new(Cell::new(0usize));
        let parent_id = Rc::new(Cell::new(ZoneId(100)));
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
                dnd.enter(ZoneId(200));
            });
            rsx! {
                BridgeParentZoneBoundary { zone_id: zone_parent,
                    DropZone::<u8> {
                        id: ZoneId(200),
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

        let mut dom = VirtualDom::new_with_props(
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
            dom.in_runtime(|| registry.parent_of(ZoneId(200))),
            Some(ZoneId(100))
        );

        parent_id.set(ZoneId(101));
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
            dom.in_runtime(|| registry.parent_of(ZoneId(200))),
            Some(ZoneId(101))
        );
    }
}
