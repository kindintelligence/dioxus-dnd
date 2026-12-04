//! World construction and the joined-window table: shared world storage,
//! join/leave lifecycle, and window lookup.
//!
//! Ownership: a world's signals live in one [`DndScope`]. Every holder keeps a
//! [`WorldShare`] (an `Rc` share of that scope): the owner that was current at
//! [`DndWorld::new`] (normally the component calling `use_dnd_world`), each
//! joined provider until it leaves, and each `VirtualDom` built by
//! [`DndWorld::vdom`]. The last share to drop frees the world, so any window
//! close order is safe and nothing outlives its last user.

use std::fmt;
use std::marker::PhantomData;

use dioxus::prelude::*;

use crate::core::access::TryAccess;
use crate::core::hooks::SettleFlag;
use crate::core::model::{DndScope, WeakDndScope};
use crate::core::monitor::CancelReason;
use crate::core::registry::ZoneRegistry;
use crate::core::session::DragCompletion;
use crate::core::state::{DndContext, DragState};
use crate::core::types::{GlobalPoint, Point, ZoneId};

use super::drag::{WorldAnchor, WorldPhase};
use super::geometry::{WindowGeometry, WindowKey};
use super::joined::JoinedWindow;
use super::settle::SettleClaim;

/// One holder's share of a world's storage; the world is freed when the last
/// share drops.
pub(crate) struct WorldShare<T> {
    _storage: DndScope,
    _payload: PhantomData<fn() -> T>,
}

impl<T> Clone for WorldShare<T> {
    fn clone(&self) -> Self {
        Self {
            _storage: self._storage.clone(),
            _payload: PhantomData,
        }
    }
}

fn default_bridging(no_bridge: Option<&str>) -> bool {
    match no_bridge {
        None | Some("") | Some("0") => true,
        Some(_) => false,
    }
}

pub(super) fn try_peek_copy<V: Copy + 'static>(signal: Signal<V>) -> Option<V> {
    signal.try_peek().while_alive().map(|v| *v)
}

pub(super) fn set_if_changed<V: PartialEq + 'static>(mut signal: Signal<V>, value: V) {
    if signal
        .try_peek()
        .while_alive()
        .is_some_and(|current| *current != value)
    {
        let _ = signal.try_write().while_alive().map(|mut w| *w = value);
    }
}

pub(super) fn clear_if_some<V: 'static>(mut signal: Signal<Option<V>>) {
    if signal
        .try_peek()
        .while_alive()
        .is_some_and(|current| current.is_some())
    {
        let _ = signal.try_write().while_alive().map(|mut w| *w = None);
    }
}

/// A drop-zone identity qualified by its owning window, allowing separate
/// windows to reuse the same explicit [`ZoneId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ZoneLocation {
    pub window: WindowKey,
    pub zone: ZoneId,
}

impl fmt::Display for ZoneLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "window:{}/zone:{}", self.window, self.zone)
    }
}

/// A window joined to a [`DndWorld`], carrying its geometry, registry, and delivery handles.
pub struct WindowRecord<T: Clone + 'static> {
    pub key: WindowKey,
    pub geometry: WindowGeometry,
    pub registry: ZoneRegistry<T>,
    /// The window's own settle flag: a drop landing here settles iff *this*
    /// window has a settle-enabled overlay mounted.
    pub(crate) settle: SettleFlag<T>,
    /// Re-measures this window's zones; created inside its provider so
    /// `Callback::call` re-enters that window's runtime.
    pub(crate) refresh: Callback<()>,
}

impl<T: Clone + 'static> Copy for WindowRecord<T> {}
impl<T: Clone + 'static> Clone for WindowRecord<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Clone + 'static> PartialEq for WindowRecord<T> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.geometry == other.geometry
            && self.registry == other.registry
            && self.refresh == other.refresh
    }
}
impl<T: Clone + 'static> Eq for WindowRecord<T> {}
impl<T: Clone + 'static> fmt::Debug for WindowRecord<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowRecord")
            .field("key", &self.key)
            .field("geometry", &self.geometry)
            .field("registry", &self.registry)
            .finish_non_exhaustive()
    }
}

/// Shared drag state across joined windows (`Copy`). Seed sibling windows
/// with [`Self::vdom`].
pub struct DndWorld<T: Clone + 'static> {
    pub(super) ctx: DndContext<T>,
    windows: Signal<Vec<WindowRecord<T>>>,
    /// Where the world's drag was picked up; `ctx.pointer()` is always in
    /// that origin window's client CSS px. Its phase is derived from `ctx`.
    pub(super) active: Signal<Option<WorldAnchor>>,
    /// Active drag modifiers; kept separate from `active` so modifier changes
    /// do not invalidate drag-generation subscribers such as desktop pollers.
    pub(super) modifiers: Signal<Modifiers>,
    /// Pointer in global desktop coordinates (physical px on Windows/X11,
    /// AppKit logical points on macOS); kept separate from `active` so pointer
    /// ticks do not invalidate session-metadata subscribers.
    pub(super) global_pointer: Signal<Option<GlobalPoint>>,
    /// Coarse window currently presenting the floating drag overlay during
    /// `WorldPhase::Dragging`; equality-guarded so intra-window pointer moves
    /// never wake non-presenting sibling windows.
    pub(super) presenting_window: Signal<Option<WindowKey>>,
    /// Window-qualified hover; `DragState` keeps the unqualified id for single-window callers.
    pub(super) over_location: Signal<Option<ZoneLocation>>,
    /// Window-qualified zones under the pointer rejecting the active drag.
    pub(super) rejected_locations: Signal<Vec<ZoneLocation>>,
    /// Paired presenter and generation so owner and freshness never disagree.
    pub(super) settle_claim: Signal<Option<SettleClaim>>,
    /// World-owned kill switch so custom hosts also respect `set_bridging(false)`.
    bridging: Signal<bool>,
    /// Points back at the scope owning all of the above, without keeping it alive.
    storage: CopyValue<WeakDndScope>,
}

impl<T: Clone + 'static> Copy for DndWorld<T> {}
impl<T: Clone + 'static> Clone for DndWorld<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Clone + 'static> PartialEq for DndWorld<T> {
    fn eq(&self, other: &Self) -> bool {
        self.windows == other.windows
    }
}
impl<T: Clone + 'static> Eq for DndWorld<T> {}
impl<T: Clone + 'static> fmt::Debug for DndWorld<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let window_count = self
            .windows
            .try_peek()
            .while_alive()
            .map(|w| w.len())
            .unwrap_or(0);
        f.debug_struct("DndWorld")
            .field("windows", &window_count)
            .field("bridging", &self.bridging_enabled())
            .field("active", &self.active_phase())
            .finish_non_exhaustive()
    }
}

impl<T: Clone + 'static> DndWorld<T> {
    /// Create a world. Must run inside a Dioxus app; prefer
    /// [`use_dnd_world`](super::use_dnd_world).
    ///
    /// The world lives while the owner current at this call (normally the
    /// calling component) is alive, or while any window is joined to it or
    /// was built with [`Self::vdom`], whichever is longer. Windows may close
    /// in any order.
    #[must_use]
    pub fn new() -> Self {
        let storage = DndScope::new();
        let world = storage.with(|| Self {
            ctx: DndContext::from_parts(
                Store::new(DragState::default()),
                Signal::new(String::new()),
            ),
            windows: Signal::new(Vec::new()),
            active: Signal::new(None),
            modifiers: Signal::new(Modifiers::empty()),
            global_pointer: Signal::new(None),
            presenting_window: Signal::new(None),
            over_location: Signal::new(None),
            rejected_locations: Signal::new(Vec::new()),
            settle_claim: Signal::new(None),
            bridging: Signal::new(default_bridging(
                std::env::var("DIOXUS_DND_NO_BRIDGE").ok().as_deref(),
            )),
            storage: CopyValue::new(storage.downgrade()),
        });
        // The creator's share lives in the current owner and drops with it.
        let _creator_share = CopyValue::new(WorldShare::<T> {
            _storage: storage,
            _payload: PhantomData,
        });
        world
    }

    /// The scope owning this world's state, without keeping it alive.
    pub(crate) fn storage(&self) -> Option<WeakDndScope> {
        self.storage
            .try_peek()
            .while_alive()
            .map(|storage| storage.clone())
    }

    /// A new share of this world's storage, or `None` once it was freed.
    pub(crate) fn share(&self) -> Option<WorldShare<T>> {
        let storage = self.storage()?.upgrade()?;
        Some(WorldShare {
            _storage: storage,
            _payload: PhantomData,
        })
    }

    /// Create a sibling window's [`VirtualDom`] with this world already in
    /// its root context. The window keeps the world alive until it is dropped.
    ///
    /// Chain `with_root_context` for the app model and any per-window data:
    ///
    /// ```no_run
    /// # use dioxus::prelude::*;
    /// # use dioxus_dnd::prelude::*;
    /// # #[derive(Clone, PartialEq)] struct Card;
    /// # #[derive(Clone)] struct Model;
    /// # #[derive(Clone)] struct Tray;
    /// # fn tray_window() -> Element { rsx! {} }
    /// # fn open(world: DndWorld<Card>, model: Model, tray: Tray) -> VirtualDom {
    /// let dom = world
    ///     .vdom(tray_window)
    ///     .with_root_context(model)
    ///     .with_root_context(tray);
    /// # dom
    /// # }
    /// ```
    ///
    /// # Panics
    /// When the world was already freed.
    #[must_use]
    #[track_caller]
    pub fn vdom(self, root: fn() -> Element) -> VirtualDom {
        let Some(share) = self.share() else {
            let ty = std::any::type_name::<T>();
            panic!(
                "dioxus-dnd: `DndWorld::vdom` at {} was called on a `DndWorld<{ty}>` that was \
                 already freed: the component that called `use_dnd_world` has unmounted and no \
                 window still holds the world. Fix: open each window with `world.vdom(..)` \
                 while the creator or another window of the world is still open.",
                std::panic::Location::caller()
            );
        };
        VirtualDom::new(root)
            .with_root_context(self)
            .with_root_context(share)
    }

    /// The shared drag context every joined provider re-provides.
    #[must_use]
    pub fn context(&self) -> DndContext<T> {
        self.ctx
    }

    /// Enable or disable host-side bridging at runtime.
    ///
    /// When disabled, [`Self::track_global`], [`Self::drop_at_global`], and
    /// desktop bridge legs become no-ops and drags stay per-window;
    /// [`Self::cancel_drag`] and local drags remain active. Initialized once
    /// from `DIOXUS_DND_NO_BRIDGE` (any non-empty value other than `"0"` disables).
    pub fn set_bridging(&self, enabled: bool) {
        set_if_changed(self.bridging, enabled);
    }

    /// Is host-side bridging currently enabled? (See [`Self::set_bridging`].)
    #[must_use]
    pub fn bridging_enabled(&self) -> bool {
        // Non-panicking read for destructors and foreign runtimes.
        try_peek_copy(self.bridging).unwrap_or(true)
    }

    #[cfg_attr(
        not(all(feature = "desktop", any(target_os = "linux", target_os = "macos"))),
        allow(dead_code)
    )]
    pub(crate) fn bridging_read(&self) -> bool {
        self.bridging
            .try_read()
            .while_alive()
            .map(|b| *b)
            .unwrap_or(true)
    }

    /// Join a window, returning its key and the share of the world it must
    /// hold until it [leaves](Self::leave). `None` once the world was freed.
    pub(crate) fn join(
        &self,
        geometry: WindowGeometry,
        registry: ZoneRegistry<T>,
        settle: SettleFlag<T>,
        refresh: Callback<()>,
    ) -> Option<(WindowKey, WorldShare<T>)> {
        let share = self.share()?;
        let key = WindowKey::auto();
        let mut windows = self.windows;
        windows.try_write().while_alive()?.push(WindowRecord {
            key,
            geometry,
            registry,
            settle,
            refresh,
        });
        Some((key, share))
    }

    /// Window-qualified drop zones under the pointer that rejected the active drag.
    #[must_use]
    pub fn rejected_locations(&self) -> Vec<ZoneLocation> {
        if !self.ctx.dragging() {
            return Vec::new();
        }
        let ctx_rejected = self.ctx.rejected_over();
        if ctx_rejected.is_empty() {
            return Vec::new();
        }
        self.rejected_locations
            .try_read()
            .while_alive()
            .map(|locs| {
                locs.iter()
                    .copied()
                    .filter(|loc| ctx_rejected.contains(&loc.zone))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn clear_rejected_locations(&self) {
        if self
            .rejected_locations
            .try_peek()
            .while_alive()
            .is_some_and(|current| !current.is_empty())
        {
            let mut sig = self.rejected_locations;
            let _ = sig.try_write().while_alive().map(|mut w| w.clear());
        }
    }

    /// Unregister a closing window, aborting any drag that originated there.
    pub(crate) fn leave(&self, key: WindowKey) {
        // Runs in a destructor: while unwinding (where any panic aborts) the
        // app is going down, so skip; degrade to a no-op if signals are gone.
        if std::thread::panicking()
            || self.windows.try_peek().while_alive().is_none()
            || !self.ctx.alive()
        {
            return;
        }
        let mut windows = self.windows;
        if let Some(mut list) = windows.try_write().while_alive() {
            list.retain(|w| w.key != key);
        }
        self.forget_window_targets(key);
        let mut ctx = self.ctx;
        if let Some(abandoned) = ctx.abandon_release_into(key) {
            self.finish_active(
                abandoned.session,
                DragCompletion::Cancelled(CancelReason::NoTarget),
            );
        }
        match self.active_phase() {
            Some(WorldPhase::Dragging(anchor)) if anchor.origin == key => {
                self.abort_drag_from_closed_origin(anchor);
            }
            // A surviving presenter keeps gliding from the snapshotted global
            // pointer and origin scale; with none left, nothing can finish it.
            Some(WorldPhase::Settling(anchor))
                if anchor.origin == key && !self.settle_presenter_survives(key) =>
            {
                let mut ctx = self.ctx;
                ctx.finish_settle();
                self.clear_world_state();
            }
            Some(WorldPhase::Dragging(_)) => {
                self.sync_presenting_window(try_peek_copy(self.global_pointer).flatten());
            }
            None if self
                .anchor_peek()
                .is_some_and(|anchor| anchor.origin == key) =>
            {
                self.clear_world_state();
            }
            _ => {}
        }
        if self.settle_presenter_is(key) {
            // Elected overlay is unmounting, so no transition listener remains to finish the glide.
            let _ = self.finish_settle_from(key);
        }
    }

    /// Drop the closing window's zones from world hover and rejection state.
    fn forget_window_targets(&self, key: WindowKey) {
        let remaining_rejected = self
            .rejected_locations
            .try_peek()
            .while_alive()
            .filter(|locs| locs.iter().any(|loc| loc.window == key))
            .map(|locs| {
                locs.iter()
                    .copied()
                    .filter(|loc| loc.window != key)
                    .collect()
            });
        if let Some(remaining) = remaining_rejected {
            self.set_rejected_locations(remaining);
        }
        match try_peek_copy(self.over_location).flatten() {
            Some(over) if over.window == key => self.clear_hover(),
            Some(_) => {}
            // Keyboard/custom paths set unqualified hover: clear it once no
            // remaining window holds that zone (child zones unregister first).
            None => {
                let mut ctx = self.ctx;
                if let Some(over) = ctx.over_peek() {
                    let reachable = self
                        .windows
                        .try_peek()
                        .while_alive()
                        .is_some_and(|ws| ws.iter().any(|w| w.registry.contains(over)));
                    if !reachable {
                        ctx.leave(over);
                    }
                }
            }
        }
    }

    /// The drag's origin window closed: abort without calling source cleanup
    /// that already tore down with the window.
    fn abort_drag_from_closed_origin(&self, anchor: WorldAnchor) {
        let mut ctx = self.ctx;
        match anchor.session.filter(|session| ctx.is_session(*session)) {
            Some(session) => {
                ctx.abandon_session(session, CancelReason::SourceUnmounted);
            }
            // Untracked replacement: cancel without consuming an unrelated committed session.
            None => ctx.cancel_with_reason(CancelReason::SourceUnmounted),
        }
        // A cancel monitor may have synchronously started a replacement drag.
        if !ctx.dragging_peek() && self.anchor_peek() == Some(anchor) {
            self.clear_world_state();
        }
    }

    /// Whether a still-joined window other than `leaving` presents the settle.
    fn settle_presenter_survives(&self, leaving: WindowKey) -> bool {
        self.settle_presenter()
            .is_some_and(|presenter| presenter != leaving && self.record(presenter).is_some())
    }

    /// Look up a joined window. `None` for unknown keys.
    #[must_use]
    pub fn record(&self, key: WindowKey) -> Option<WindowRecord<T>> {
        self.windows
            .try_peek()
            .while_alive()?
            .iter()
            .find(|w| w.key == key)
            .copied()
    }

    /// The membership of window `key`, if it joined this world.
    #[must_use]
    pub fn joined(&self, key: WindowKey) -> Option<JoinedWindow<T>> {
        let record = self.record(key)?;
        Some(JoinedWindow {
            world: *self,
            key,
            geometry: record.geometry,
        })
    }

    /// Every joined window in join order (subscribing read).
    #[must_use]
    pub fn windows(&self) -> Vec<WindowRecord<T>> {
        self.windows
            .try_read()
            .while_alive()
            .map(|w| w.to_vec())
            .unwrap_or_default()
    }

    /// Eligible window containing `global` (global desktop coordinates: physical
    /// px on Windows/X11, AppKit logical points on macOS), breaking overlaps by
    /// most recent focus.
    #[must_use]
    pub fn window_under(&self, global: GlobalPoint) -> Option<WindowRecord<T>> {
        self.windows
            .try_peek()
            .while_alive()?
            .iter()
            .filter(|w| w.geometry.contains_global(global))
            .max_by_key(|w| w.geometry.focus_stamp())
            .copied()
    }

    /// Resolve a global desktop coordinate (physical px on Windows/X11, AppKit
    /// logical points on macOS) to `(window, client-local CSS px)`. `None` when
    /// no live window contains it.
    #[must_use]
    pub fn resolve_global(&self, global: GlobalPoint) -> Option<(WindowRecord<T>, Point)> {
        let rec = self.window_under(global)?;
        let local = rec.geometry.to_client(global)?;
        Some((rec, local))
    }

    /// Re-measure zones in every joined window within its own runtime.
    pub fn refresh_all_rects(&self) {
        let Some(windows) = self
            .windows
            .try_peek()
            .while_alive()
            .map(|windows| windows.iter().copied().collect::<Vec<WindowRecord<T>>>())
        else {
            return;
        };
        for rec in windows {
            // Re-check membership before invoking in case an earlier refresh
            // callback unmounted a sibling window.
            if self.record(rec.key).is_some() {
                rec.refresh.call(());
            }
        }
    }

    #[cfg_attr(not(feature = "desktop"), allow(dead_code))]
    pub(crate) fn refresh_window_rects(&self, key: WindowKey) {
        if let Some(rec) = self.record(key) {
            rec.refresh.call(());
        }
    }
}

impl<T: Clone + 'static> Default for DndWorld<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::core::hooks::{use_dnd_provider, SettleFlag};
    use crate::core::registry::ZoneRegistry;
    use crate::test::harness::TestDom;

    #[test]
    fn bridging_defaults_on_unless_no_bridge_is_meaningfully_set() {
        assert!(default_bridging(None));
        assert!(default_bridging(Some("")));
        assert!(default_bridging(Some("0")));
        assert!(!default_bridging(Some("1")));
        assert!(!default_bridging(Some("true")));
    }

    #[test]
    fn zone_location_display_formats_window_and_zone() {
        let loc = ZoneLocation {
            window: WindowKey::new(3),
            zone: ZoneId::new(9),
        };
        assert_eq!(format!("{loc}"), "window:3/zone:9");
    }

    #[test]
    fn refresh_all_rects_allows_reentrant_window_mutation_and_skips_removed_windows() {
        let called = std::rc::Rc::new(RefCell::new(Vec::<&'static str>::new()));
        let called_app = called.clone();
        let mut dom = TestDom::new_with_props(
            |called: std::rc::Rc<RefCell<Vec<&'static str>>>| {
                let world = use_hook(DndWorld::<String>::new);
                // Seed a SettleFlag in this test runtime via a throwaway provider.
                use_dnd_provider::<String>();
                let settle = use_context::<SettleFlag<String>>();
                let key_b_slot = use_hook(|| std::rc::Rc::new(RefCell::new(None::<WindowKey>)));
                let called_a = called.clone();
                let key_b_for_a = key_b_slot.clone();
                let refresh_a = use_callback(move |_: ()| {
                    called_a.borrow_mut().push("A");
                    if let Some(key_b) = *key_b_for_a.borrow() {
                        world.leave(key_b);
                    }
                });
                let called_b = called.clone();
                let refresh_b = use_callback(move |_: ()| {
                    called_b.borrow_mut().push("B");
                });
                let geom_a = use_hook(WindowGeometry::new);
                let geom_b = use_hook(WindowGeometry::new);
                let reg_a = use_hook(ZoneRegistry::<String>::new);
                let reg_b = use_hook(ZoneRegistry::<String>::new);
                let key_a = use_hook(|| world.join(geom_a, reg_a, settle, refresh_a).unwrap().0);
                let key_b = use_hook(|| {
                    let k = world.join(geom_b, reg_b, settle, refresh_b).unwrap().0;
                    *key_b_slot.borrow_mut() = Some(k);
                    k
                });

                world.refresh_window_rects(key_b);
                world.refresh_all_rects();
                assert!(world.record(key_a).is_some());
                assert!(world.record(key_b).is_none());
                rsx! {}
            },
            called_app,
        );
        dom.rebuild_in_place();
        assert_eq!(*called.borrow(), vec!["B", "A"]);
    }

    #[test]
    fn bridging_read_subscribes_reactively_to_set_bridging() {
        use dioxus::dioxus_core::NoOpMutations;

        let world_slot = std::rc::Rc::new(RefCell::new(None::<DndWorld<String>>));
        let slot_for_app = world_slot.clone();
        let mut dom = TestDom::new_with_props(
            |slot: std::rc::Rc<RefCell<Option<DndWorld<String>>>>| {
                let world = use_hook(DndWorld::<String>::new);
                *slot.borrow_mut() = Some(world);
                let enabled = world.bridging_read();
                rsx! { span { if enabled { "bridging-on" } else { "bridging-off" } } }
            },
            slot_for_app,
        );
        dom.rebuild_in_place();
        let world = world_slot.borrow().expect("world created");
        assert!(dioxus_ssr::render(dom.vdom()).contains("bridging-on"));

        dom.in_runtime(|| world.set_bridging(false));
        dom.render_immediate(&mut NoOpMutations);
        assert!(dioxus_ssr::render(dom.vdom()).contains("bridging-off"));

        dom.in_runtime(|| world.set_bridging(true));
        dom.render_immediate(&mut NoOpMutations);
        assert!(dioxus_ssr::render(dom.vdom()).contains("bridging-on"));
    }
}
