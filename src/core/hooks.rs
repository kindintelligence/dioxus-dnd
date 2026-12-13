//! Hooks for providing and consuming the drag context.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::html::MountedData;
use dioxus::prelude::*;

use super::components::update_drag_hover;
use super::registry::{
    RectRefresh, RefreshThunkId, ZonePolicy, ZoneRecord, ZoneRegistration, ZoneRegistry,
};
use super::state::{DndContext, DragState};
use super::types::{DndPayload, DropEffect, DropOutcome, Point, Rect, ZoneId};
use super::world::{use_joined_window, DndWorld, JoinedWindow, WindowGeometry, WorldMembership};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SettleCapability(u64);

impl SettleCapability {
    pub(crate) fn next() -> Self {
        static NEXT_CAPABILITY: AtomicU64 = AtomicU64::new(1);
        Self(NEXT_CAPABILITY.fetch_add(1, Ordering::Relaxed))
    }
}

/// Capability flag indicating a settle-enabled `DragOverlay<T>` is mounted
/// in this provider's subtree (typed by `T` to isolate nested providers).
pub(crate) struct SettleFlag<T> {
    armed: CopyValue<Option<SettleCapability>>,
    marker: std::marker::PhantomData<T>,
}

impl<T> Copy for SettleFlag<T> {}
impl<T> Clone for SettleFlag<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> SettleFlag<T> {
    pub(crate) fn arm(self, capability: SettleCapability) {
        let mut armed = self.armed;
        if let Ok(mut value) = armed.try_write() {
            if *value != Some(capability) {
                *value = Some(capability);
            }
        };
    }

    pub(crate) fn is_armed(self) -> bool {
        matches!(self.armed.try_read().as_deref(), Ok(Some(_)))
    }

    /// Releases `capability` if still active; returns whether it owned the slot.
    pub(crate) fn release(self, capability: SettleCapability) -> bool {
        let mut armed = self.armed;
        let Ok(mut value) = armed.try_write() else {
            return false;
        };
        if *value != Some(capability) {
            return false;
        }
        *value = None;
        true
    }
}

/// Provide a [`DndContext<T>`] and [`ZoneRegistry<T>`] to this subtree.
///
/// If a [`DndWorld<T>`] is in context and this is the outermost provider for
/// `T` in the window, joins the world instead of creating isolated state.
pub fn use_dnd_provider<T: Clone + 'static>() -> DndContext<T> {
    // Unconditional hooks for stable hook order; unused when joining a world.
    let state = use_store(DragState::<T>::default);
    let announcement = use_signal(String::new);
    let registry = use_context_provider(ZoneRegistry::<T>::new);
    let settle_flag = use_context_provider(|| SettleFlag::<T> {
        armed: CopyValue::new(None),
        marker: std::marker::PhantomData,
    });
    // Publish `None` too so nested providers shadow ancestor membership like contexts.
    // A distinct `dioxus-desktop` `DesktopContext` (from a declarative `Window`
    // rendered inside another window's provider) is treated as a fresh window.
    let membership = use_hook(move || {
        let host_window = super::platform::current_host_window_token();
        let ancestor = try_consume_context::<WorldMembership<T>>();
        let has_same_window_ancestor =
            ancestor.is_some_and(|a| a.is_same_window(host_window));
        let ancestor_geometry = ancestor
            .filter(|a| !a.is_same_window(host_window))
            .and_then(|a| a.joined)
            .map(|j| j.geometry);
        let joined = try_consume_context::<DndWorld<T>>()
            .filter(|_| !has_same_window_ancestor)
            .map(|world| {
                // Across a declarative `Window` portal, ignore an inherited outer
                // `WindowGeometry` if the child window did not install its own feed.
                let geometry = try_consume_context::<WindowGeometry>()
                    .filter(|g| Some(*g) != ancestor_geometry)
                    .unwrap_or_default();
                let key = world.join(
                    geometry,
                    registry,
                    settle_flag,
                    Callback::new(move |_| registry.refresh_rects()),
                );
                JoinedWindow {
                    world,
                    key,
                    geometry,
                }
            });
        provide_context(WorldMembership::<T> {
            joined,
            host_window,
        });
        joined
    });
    use_drop(move || {
        if let Some(j) = membership {
            j.world.leave(j.key);
        }
    });
    let ctx = use_context_provider(move || match membership {
        Some(j) => j.world.context(),
        None => DndContext::managed(state, announcement),
    });

    use_rect_refresh_provider();
    use_rect_refresh_thunk(move |_| {
        let Some(expected_token) = ctx.active_drag_token_peek() else {
            return;
        };
        registry.refresh_rects_then(move || {
            // Guard against a drag finishing or being replaced while measurements were in flight.
            if !ctx.alive() || ctx.active_drag_token_peek() != Some(expected_token) {
                return;
            }
            // Keyboard drags manage hover via key navigation; do not overwrite with pointer hit-test.
            if !ctx.mode_peek().is_pointer() {
                return;
            }

            let proposed = ctx.proposed_effect_peek();
            let point = match membership {
                Some(joined) => match joined.local_pointer_peek() {
                    Some(point) => point,
                    // Raw context pointer is valid only without an origin window; non-origin
                    // windows lacking geometry must not hit-test another window's coordinates.
                    None if joined.world.origin_window_peek().is_none() => ctx.pointer_peek(),
                    None => return,
                },
                None => ctx.pointer_peek(),
            };
            let mut ctx = ctx;
            update_drag_hover(registry, &mut ctx, membership, point, proposed);
        });
    });

    ctx
}

/// Inherit or create the tree's shared [`RectRefresh`] channel and re-provide
/// it to descendants.
pub(crate) fn use_rect_refresh_provider() -> RectRefresh {
    let bus = use_hook(|| {
        // Plain context lookup (not the memoizing hook - we're inside one).
        try_consume_context::<RectRefresh>().unwrap_or_default()
    });
    use_context_provider(|| bus);
    bus
}

/// Subscribe a re-measure thunk to the ancestor [`RectRefresh`] channel until
/// unmount (no-op if none exists; thunk must gate on active drag state).
pub(crate) fn use_rect_refresh_thunk(thunk: impl FnMut(()) + 'static) {
    let joined = use_hook(move || {
        try_consume_context::<RectRefresh>().map(|mut bus| {
            let key = RefreshThunkId::next();
            bus.register(key, Callback::new(thunk));
            (bus, key)
        })
    });
    use_drop(move || {
        if let Some((mut bus, key)) = joined {
            bus.unregister(key);
        }
    });
}

/// Grab the tree's [`RectRefresh`] channel to notify active drags after
/// manual layout shifts (`AutoScroll` pings it automatically).
///
/// # Panics
/// Panics if no ancestor provided a drag context.
#[must_use]
pub fn use_rect_refresh() -> RectRefresh {
    use_hook(|| {
        try_consume_context::<RectRefresh>().unwrap_or_else(|| {
            panic!(
                "use_rect_refresh() called outside a `DndProvider` (or `use_dnd_provider`). \
                 Mount a `DndProvider` in an ancestor component — hooks run before a component's \
                 RSX returns, so call `use_rect_refresh()` in a child component of `DndProvider`."
            )
        })
    })
}

/// Fallible counterpart to [`use_rect_refresh`].
#[must_use]
pub fn try_use_rect_refresh() -> Option<RectRefresh> {
    try_use_context()
}

/// Grab the nearest `DndContext<T>` from context.
///
/// # Panics
/// Panics if no ancestor provided a context for this payload type.
#[must_use]
pub fn use_dnd<T: Clone + 'static>() -> DndContext<T> {
    use_hook(|| {
        if let Some(ctx) = try_consume_context::<DndContext<T>>() {
            return ctx;
        }
        let ty = std::any::type_name::<T>();
        if try_consume_context::<DndContext<crate::sortable_kernel::SortablePayload<T>>>().is_some()
        {
            panic!(
                "use_dnd::<{ty}>() found no `DndProvider<{ty}>`, but a `SortableProvider<{ty}>` \
                 IS active in an ancestor component (its payload type is `SortablePayload<{ty}>`). \
                 Use `use_sortable_dnd::<{ty}>()`, `use_dnd::<SortablePayload<{ty}>>()`, or \
                 `SortableOverlay::<{ty}>` instead."
            );
        }
        panic!(
            "use_dnd::<{ty}>() called outside a `DndProvider<{ty}>`. \
             Wrap this component in `DndProvider::<{ty}> {{ ... }}` (or call `use_dnd_provider::<{ty}>()`). \
             Note: hooks run before a component's RSX returns, so `use_dnd` must be called in a \
             child component of `DndProvider` — or use `DragOverlay {{ render }}` / `DndProvider {{ on_event }}`."
        );
    })
}

/// Fallible counterpart to [`use_dnd`].
#[must_use]
pub fn try_use_dnd<T: Clone + 'static>() -> Option<DndContext<T>> {
    try_use_context()
}

/// Grab the zone registry (mounted drop zones, in order). Provided alongside
/// the context by [`use_dnd_provider`].
///
/// # Panics
/// Panics if no ancestor provided a context for this payload type.
#[must_use]
pub fn use_zone_registry<T: Clone + 'static>() -> ZoneRegistry<T> {
    use_hook(|| {
        if let Some(registry) = try_consume_context::<ZoneRegistry<T>>() {
            return registry;
        }
        let ty = std::any::type_name::<T>();
        if try_consume_context::<ZoneRegistry<crate::sortable_kernel::SortablePayload<T>>>()
            .is_some()
        {
            panic!(
                "use_zone_registry::<{ty}>() found no `DndProvider<{ty}>`, but a \
                 `SortableProvider<{ty}>` IS active in an ancestor component (its payload type is \
                 `SortablePayload<{ty}>`). Use `use_zone_registry::<SortablePayload<{ty}>>()` instead."
            );
        }
        panic!(
            "use_zone_registry::<{ty}>() called outside a `DndProvider<{ty}>`. \
             Wrap this component in `DndProvider::<{ty}> {{ ... }}` (or call `use_dnd_provider::<{ty}>()`). \
             Note: hooks run before a component's RSX returns, so `use_zone_registry` must be called \
             in a child component of `DndProvider`."
        );
    })
}

/// Fallible counterpart to [`use_zone_registry`].
#[must_use]
pub fn try_use_zone_registry<T: Clone + 'static>() -> Option<ZoneRegistry<T>> {
    try_use_context()
}

/// A stable, auto-generated [`ZoneId`] for this component instance.
#[must_use]
pub fn use_zone_id() -> ZoneId {
    use_hook(ZoneId::auto)
}

/// Shared hover check across single-window and joined multi-window contexts.
pub(crate) fn is_zone_over<T: Clone + 'static>(
    dnd: &DndContext<T>,
    joined: Option<JoinedWindow<T>>,
    zone_id: ZoneId,
) -> bool {
    match joined {
        Some(joined) => joined.is_over(zone_id),
        None => dnd.over() == Some(zone_id),
    }
}

/// Shared rejected-hover check across single-window and joined multi-window contexts.
pub(crate) fn is_zone_rejected<T: Clone + 'static>(
    dnd: &DndContext<T>,
    joined: Option<JoinedWindow<T>>,
    zone_id: ZoneId,
) -> bool {
    match joined {
        Some(joined) => joined.is_rejected(zone_id),
        None => dnd.is_rejected_over(zone_id),
    }
}

/// Active pointer in this window's client coordinates (subscribing read).
pub(crate) fn zone_pointer<T: Clone + 'static>(
    dnd: &DndContext<T>,
    joined: Option<JoinedWindow<T>>,
) -> Point {
    joined
        .and_then(|joined| joined.local_pointer())
        .unwrap_or_else(|| dnd.pointer())
}

/// Active pointer in this window's client coordinates (non-subscribing peek).
pub(crate) fn zone_pointer_peek<T: Clone + 'static>(
    dnd: &DndContext<T>,
    joined: Option<JoinedWindow<T>>,
) -> Point {
    joined
        .and_then(|joined| joined.local_pointer_peek())
        .unwrap_or_else(|| dnd.pointer_peek())
}

pub(crate) struct RegisteredZoneArgs<T: Clone + 'static> {
    pub(crate) zone_id: ZoneId,
    pub(crate) parent: Option<ZoneId>,
    pub(crate) label: Option<String>,
    pub(crate) priority: i32,
    pub(crate) on_drop: Callback<DropOutcome<T>>,
    pub(crate) accepts: Option<Callback<T, bool>>,
    pub(crate) policy: ZonePolicy<T>,
}

/// Register a zone in `registry`, unregister on unmount, and keep `zone_id`,
/// `label`, `parent`, `priority`, `accepts`, and `policy` synchronized across renders.
pub(crate) fn use_registered_zone_args<T: Clone + PartialEq + 'static>(
    mut registry: ZoneRegistry<T>,
    args: RegisteredZoneArgs<T>,
) -> CopyValue<ZoneRegistration> {
    let RegisteredZoneArgs {
        zone_id,
        parent,
        label,
        priority,
        on_drop,
        accepts,
        policy,
    } = args;
    let mut current_reg = use_hook(|| {
        let mut record = ZoneRecord::new(zone_id, on_drop);
        record.parent = parent;
        record.label = label.clone();
        record.accepts = accepts;
        record.priority = priority;
        CopyValue::new(registry.register_with_policy(record, policy.clone()))
    });
    use_drop(move || {
        if let Ok(reg) = current_reg.try_read() {
            registry.unregister_registration(*reg);
        }
    });
    use_effect(use_reactive!(|(
        zone_id,
        label,
        parent,
        priority,
        accepts,
        policy,
    )| {
        let registration = *current_reg.read();
        let tracked_id = registration.zone_id();
        if tracked_id != zone_id {
            let previous = registry.get(tracked_id);
            registry.unregister_registration(registration);
            let mut record = ZoneRecord::new(zone_id, on_drop);
            record.parent = parent;
            record.label = label;
            record.accepts = accepts;
            record.priority = priority;
            if let Some(prev) = previous {
                record.mounted = prev.mounted;
                record.rect = prev.rect;
            }
            let next_registration = registry.register_with_policy(record, policy);
            current_reg.set(next_registration);
            return;
        }
        registry.sync_registration(
            registration,
            label.as_deref(),
            parent,
            priority,
            accepts,
            policy,
        );
    }));
    current_reg
}

/// Record a zone's mounted element and trigger an initial client-rect measurement
/// so mid-drag mounts are hit-testable immediately.
pub(crate) fn mount_and_measure_zone<T: Clone + 'static>(
    mut registry: ZoneRegistry<T>,
    registration: ZoneRegistration,
    mounted: Rc<MountedData>,
) {
    registry.set_mounted(registration, mounted.clone());
    spawn(async move {
        if let Ok(r) = mounted.get_client_rect().await {
            registry.set_rect_if_present(registration, Rect::from(r));
        }
    });
}

trait GeometrySink {
    fn set_mounted(&self, mounted: Rc<MountedData>);
    fn set_rect_if_present(&self, rect: Rect);
}

struct RegistryGeometrySink<T: Clone + 'static> {
    registry: ZoneRegistry<T>,
    registration: ZoneRegistration,
}

impl<T: Clone + 'static> GeometrySink for RegistryGeometrySink<T> {
    fn set_mounted(&self, mounted: Rc<MountedData>) {
        let mut registry = self.registry;
        registry.set_mounted(self.registration, mounted);
    }

    fn set_rect_if_present(&self, rect: Rect) {
        let mut registry = self.registry;
        registry.set_rect_if_present(self.registration, rect);
    }
}

/// Fans out one bridge element's mounted handle and measured rect across
/// every [`use_bridge_world`] registry without allocating child-scope signals.
#[derive(Clone, Default)]
pub struct BridgeGeometry {
    state: Rc<RefCell<BridgeGeometryState>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
struct WriterId(u64);

impl WriterId {
    const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

#[derive(Default)]
struct BridgeGeometryState {
    next_writer: WriterId,
    writers: Vec<BridgeGeometryWriter>,
    mounted: Option<Rc<MountedData>>,
    rect: Option<Rect>,
}

#[derive(Clone)]
struct BridgeGeometryWriter {
    id: WriterId,
    sink: Rc<dyn GeometrySink>,
}

struct BridgeGeometryRegistration {
    state: Rc<RefCell<BridgeGeometryState>>,
    id: WriterId,
}

impl Drop for BridgeGeometryRegistration {
    fn drop(&mut self) {
        self.state
            .borrow_mut()
            .writers
            .retain(|writer| writer.id != self.id);
    }
}

impl std::fmt::Debug for BridgeGeometry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgeGeometry")
            .field("worlds", &self.state.borrow().writers.len())
            .finish()
    }
}

impl PartialEq for BridgeGeometry {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.state, &other.state)
    }
}
impl Eq for BridgeGeometry {}

impl BridgeGeometry {
    /// Copy the bridge element's mounted handle into every joined registry.
    pub fn set_mounted(&self, mounted: &Rc<MountedData>) {
        let writers = {
            let mut state = self.state.borrow_mut();
            state.mounted = Some(mounted.clone());
            state.writers.clone()
        };
        for writer in writers {
            writer.sink.set_mounted(mounted.clone());
        }
    }

    /// Copy a completed bridge measurement into every registration that is
    /// still current.
    pub fn set_rect_if_present(&self, rect: Rect) {
        let writers = {
            let mut state = self.state.borrow_mut();
            state.rect = Some(rect);
            state.writers.clone()
        };
        for writer in writers {
            writer.sink.set_rect_if_present(rect);
        }
    }

    /// Record the bridge element's mounted handle across every joined registry
    /// and trigger an initial client-rect measurement so mid-drag mounts are
    /// hit-testable immediately.
    pub fn mount_and_measure(&self, mounted: Rc<MountedData>) {
        self.set_mounted(&mounted);
        let geometry = self.clone();
        spawn(async move {
            if let Ok(r) = mounted.get_client_rect().await {
                geometry.set_rect_if_present(Rect::from(r));
            }
        });
    }

    fn register<T: Clone + 'static>(
        &self,
        registry: ZoneRegistry<T>,
        registration: ZoneRegistration,
    ) -> BridgeGeometryRegistration {
        let mut state = self.state.borrow_mut();
        let id = state.next_writer;
        state.next_writer = id.next();
        let sink: Rc<dyn GeometrySink> = Rc::new(RegistryGeometrySink {
            registry,
            registration,
        });
        let writer = BridgeGeometryWriter { id, sink };
        let mounted = state.mounted.clone();
        let rect = state.rect;
        state.writers.push(writer.clone());
        drop(state);
        if let Some(mounted) = mounted {
            writer.sink.set_mounted(mounted);
        }
        if let Some(rect) = rect {
            writer.sink.set_rect_if_present(rect);
        }
        BridgeGeometryRegistration {
            state: self.state.clone(),
            id,
        }
    }
}

/// Live, type-erased state of one payload world at a bridge zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BridgeWorld {
    /// An acceptable drag of this world's payload is in flight.
    pub active: bool,
    /// That drag currently hovers this zone.
    pub over: bool,
    /// A rejecting drag of this world's payload currently hovers this zone.
    pub rejected: bool,
}

struct BridgeWorldRegistration {
    zone_id: ZoneId,
    geometry: BridgeGeometry,
    registration: ZoneRegistration,
    writer: BridgeGeometryRegistration,
}

/// Register `zone_id` in `T`'s payload world with collision `priority` and
/// return its live state.
///
/// Public only for `bridge_drop_zone!` expansions in downstream crates.
#[doc(hidden)]
#[must_use]
pub fn use_bridge_world_with_priority<T: DndPayload>(
    zone_id: ZoneId,
    parent: Option<ZoneId>,
    label: Option<String>,
    accepts: Option<Callback<T, bool>>,
    on_drop: EventHandler<DropOutcome<T>>,
    geometry: BridgeGeometry,
    priority: i32,
) -> BridgeWorld {
    let dnd = use_dnd::<T>();
    let joined = use_joined_window::<T>();
    let mut reg = use_zone_registry::<T>();
    let on_drop = use_callback(move |outcome| on_drop.call(outcome));
    // Stable callback slot refreshed each render so delivery and styling see the
    // current `accepts` without a post-render registry sync pass.
    let registered_accepts = use_callback(move |payload| {
        accepts
            .map(|callback| callback.call(payload))
            .unwrap_or(true)
    });
    let has_accepts = accepts.is_some();
    let registrations = use_hook(|| {
        let mut record = ZoneRecord::new(zone_id, on_drop);
        record.parent = parent;
        record.label = label.clone();
        record.priority = priority;
        record.accepts = has_accepts.then_some(registered_accepts);
        let registration = reg.register(record);
        let writer = geometry.register(reg, registration);
        Rc::new(RefCell::new(Some(BridgeWorldRegistration {
            zone_id,
            geometry: geometry.clone(),
            registration,
            writer,
        })))
    });
    let effect_registrations = registrations.clone();
    use_effect(use_reactive!(|(
        zone_id,
        parent,
        label,
        priority,
        has_accepts,
        geometry,
    )| {
        let existing = effect_registrations
            .borrow()
            .as_ref()
            .map(|entry| (entry.zone_id, entry.geometry.clone(), entry.registration));
        if let Some((current_id, current_geometry, registration)) = existing {
            if current_id == zone_id {
                reg.sync_registration(
                    registration,
                    label.as_deref(),
                    parent,
                    priority,
                    has_accepts.then_some(registered_accepts),
                    ZonePolicy::default(),
                );
                if current_geometry != geometry {
                    let new_writer = geometry.register(reg, registration);
                    let old_writer = effect_registrations.borrow_mut().as_mut().map(|entry| {
                        entry.geometry = geometry;
                        std::mem::replace(&mut entry.writer, new_writer)
                    });
                    drop(old_writer);
                }
                return;
            }
        }

        if let Some(old) = effect_registrations.borrow_mut().take() {
            reg.unregister_registration(old.registration);
            drop(old.writer);
        }
        let mut record = ZoneRecord::new(zone_id, on_drop);
        record.parent = parent;
        record.label = label;
        record.priority = priority;
        record.accepts = has_accepts.then_some(registered_accepts);
        let registration = reg.register(record);
        let writer = geometry.register(reg, registration);
        *effect_registrations.borrow_mut() = Some(BridgeWorldRegistration {
            zone_id,
            geometry,
            registration,
            writer,
        });
    }));
    use_drop(move || {
        if let Some(old) = registrations.borrow_mut().take() {
            reg.unregister_registration(old.registration);
            drop(old.writer);
        }
    });

    let dragging = dnd.dragging();
    let acceptable = dragging
        && dnd.proposed_effect() != DropEffect::None
        && match accepts {
            Some(cb) => dnd.payload().is_some_and(|p| cb.call(p)),
            None => dnd.has_payload(),
        };
    // Memoize hover and rejection so hovering unrelated zones does not re-render this bridge.
    let is_over_memo = use_memo(use_reactive!(|(acceptable, zone_id)| {
        acceptable && is_zone_over(&dnd, joined, zone_id)
    }));
    // Gate rejected check on `!acceptable` so idle/accepting bridge zones never subscribe to `rejected_over`.
    let is_rejected_memo = use_memo(use_reactive!(|(dragging, acceptable, zone_id)| {
        dragging && !acceptable && is_zone_rejected(&dnd, joined, zone_id)
    }));
    BridgeWorld {
        active: acceptable,
        over: is_over_memo(),
        rejected: is_rejected_memo(),
    }
}

/// Register `zone_id` in `T`'s payload world and return its live state.
/// Call once per coexisting payload type with the same id and [`BridgeGeometry`].
///
/// # Panics
/// Panics if no ancestor provided a `DndProvider<T>`.
#[must_use]
pub fn use_bridge_world<T: DndPayload>(
    zone_id: ZoneId,
    parent: Option<ZoneId>,
    label: Option<String>,
    accepts: Option<Callback<T, bool>>,
    on_drop: EventHandler<DropOutcome<T>>,
    geometry: BridgeGeometry,
) -> BridgeWorld {
    use_bridge_world_with_priority(zone_id, parent, label, accepts, on_drop, geometry, 0)
}

/// Client (viewport) coordinates of a native `DragEvent` (used by OS-boundary
/// modules like [`crate::files`] and [`crate::external`]).
#[must_use]
pub fn client_point(evt: &DragEvent) -> Point {
    let c = evt.client_coordinates();
    Point::new(c.x, c.y)
}

/// Element-relative coordinates of a native `DragEvent`.
#[must_use]
pub fn element_point(evt: &DragEvent) -> Point {
    let c = evt.element_coordinates();
    Point::new(c.x, c.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sortable::SortableProvider;

    fn capture_panic<R>(f: impl FnOnce() -> R) -> String {
        let Err(err) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) else {
            panic!("expected hook call to panic");
        };
        if let Some(msg) = err.downcast_ref::<String>() {
            msg.clone()
        } else if let Some(msg) = err.downcast_ref::<&'static str>() {
            (*msg).to_string()
        } else {
            panic!("unexpected non-string panic payload");
        }
    }

    #[test]
    fn use_dnd_outside_provider_panics_with_actionable_message() {
        let seen = Rc::new(RefCell::new(None::<String>));
        let seen_app = seen.clone();
        fn app(slot: Rc<RefCell<Option<String>>>) -> Element {
            *slot.borrow_mut() = Some(capture_panic(use_dnd::<u32>));
            rsx! {}
        }
        let mut dom = VirtualDom::new_with_props(app, seen_app);
        dom.rebuild_in_place();
        let msg = seen.borrow().clone().expect("panic captured");
        assert!(msg.contains("DndProvider<u32>"), "{msg}");
        assert!(msg.contains("child component"), "{msg}");
        assert!(msg.contains("DragOverlay"), "{msg}");
    }

    #[test]
    fn use_dnd_inside_sortable_provider_suggests_sortable_hooks() {
        #[derive(Clone, Props)]
        struct SlotProps {
            slot: Rc<RefCell<Option<String>>>,
        }
        impl PartialEq for SlotProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.slot, &other.slot)
            }
        }

        #[component]
        fn Child(props: SlotProps) -> Element {
            *props.slot.borrow_mut() = Some(capture_panic(use_dnd::<u32>));
            rsx! {}
        }

        let seen = Rc::new(RefCell::new(None::<String>));
        let mut dom = VirtualDom::new_with_props(
            |props: SlotProps| {
                rsx! {
                    SortableProvider::<u32> {
                        Child { slot: props.slot }
                    }
                }
            },
            SlotProps { slot: seen.clone() },
        );
        dom.rebuild_in_place();
        let msg = seen.borrow().clone().expect("panic captured");
        assert!(msg.contains("SortableProvider<u32>"), "{msg}");
        assert!(msg.contains("SortablePayload<u32>"), "{msg}");
        assert!(msg.contains("use_sortable_dnd::<u32>()"), "{msg}");
        assert!(msg.contains("SortableOverlay::<u32>"), "{msg}");
    }

    #[test]
    fn use_zone_registry_outside_provider_panics_with_actionable_message() {
        let seen = Rc::new(RefCell::new(None::<String>));
        let seen_app = seen.clone();
        fn app(slot: Rc<RefCell<Option<String>>>) -> Element {
            *slot.borrow_mut() = Some(capture_panic(use_zone_registry::<u32>));
            rsx! {}
        }
        let mut dom = VirtualDom::new_with_props(app, seen_app);
        dom.rebuild_in_place();
        let msg = seen.borrow().clone().expect("panic captured");
        assert!(msg.contains("DndProvider<u32>"), "{msg}");
        assert!(msg.contains("child component"), "{msg}");
    }

    #[test]
    fn use_zone_registry_inside_sortable_provider_suggests_sortable_payload() {
        #[derive(Clone, Props)]
        struct SlotProps {
            slot: Rc<RefCell<Option<String>>>,
        }
        impl PartialEq for SlotProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.slot, &other.slot)
            }
        }

        #[component]
        fn Child(props: SlotProps) -> Element {
            *props.slot.borrow_mut() = Some(capture_panic(use_zone_registry::<u32>));
            rsx! {}
        }

        let seen = Rc::new(RefCell::new(None::<String>));
        let mut dom = VirtualDom::new_with_props(
            |props: SlotProps| {
                rsx! {
                    SortableProvider::<u32> {
                        Child { slot: props.slot }
                    }
                }
            },
            SlotProps { slot: seen.clone() },
        );
        dom.rebuild_in_place();
        let msg = seen.borrow().clone().expect("panic captured");
        assert!(msg.contains("SortableProvider<u32>"), "{msg}");
        assert!(
            msg.contains("use_zone_registry::<SortablePayload<u32>>()"),
            "{msg}"
        );
    }

    #[test]
    fn use_rect_refresh_outside_provider_panics_with_actionable_message() {
        let seen = Rc::new(RefCell::new(None::<String>));
        let seen_app = seen.clone();
        fn app(slot: Rc<RefCell<Option<String>>>) -> Element {
            *slot.borrow_mut() = Some(capture_panic(use_rect_refresh));
            rsx! {}
        }
        let mut dom = VirtualDom::new_with_props(app, seen_app);
        dom.rebuild_in_place();
        let msg = seen.borrow().clone().expect("panic captured");
        assert!(msg.contains("DndProvider"), "{msg}");
        assert!(msg.contains("use_dnd_provider"), "{msg}");
    }
}
