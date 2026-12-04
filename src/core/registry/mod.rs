//! Mounted drop zone registry for pointer hit-testing against cached rects and
//! spatial keyboard navigation.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
use std::task::{Context, Poll, Waker};

use crate::core::access::{report_conflict, BorrowFailure, TryAccess};
use dioxus::html::geometry::PixelsRect;
use dioxus::html::{MountedData, MountedResult};
use dioxus::prelude::*;

use super::collision::ReleasePolicy;
use super::effects::{DropEffects, DropQuery};
use super::platform;
use super::types::{next_auto_id, Direction, DropEffect, DropOutcome, EdgeSet, Rect, ZoneId};

mod resolve;
mod spatial;
#[cfg(test)]
mod tests;

#[cfg_attr(not(test), allow(unused_imports))]
pub(crate) use spatial::cycle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ZoneGeneration(u64);

impl ZoneGeneration {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(next_auto_id(&NEXT, "zone registration"))
    }

    const fn as_u64(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct MountRevision(u64);

impl MountRevision {
    const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

/// Lifecycle context reported when warning about unmounted/unmeasured zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnmountedWarnContext {
    DragStarted,
    DroppedWithoutTarget,
}

impl UnmountedWarnContext {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::DragStarted => "started",
            Self::DroppedWithoutTarget => "cancelled with NoTarget",
        }
    }
}

/// Resolved drop target hit paired with its negotiated drop effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ZoneHit {
    pub(crate) zone: ZoneId,
    pub(crate) effect: DropEffect,
}

/// Combined result of a single hover hit-test and rejection pass.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct HoverResolution {
    pub(crate) hit: Option<ZoneHit>,
    pub(crate) rejected: Vec<ZoneId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RefreshThunkId(u64);

impl RefreshThunkId {
    pub(crate) fn next() -> Self {
        static NEXT_REFRESH_THUNK: AtomicU64 = AtomicU64::new(1);
        Self(next_auto_id(&NEXT_REFRESH_THUNK, "refresh thunk"))
    }
}

/// Log a registry access that couldn't run: quietly (trace) when the storage
/// was dropped during teardown, loudly when it was already borrowed (a bug).
#[track_caller]
fn trace_registry_failure(
    operation: &'static str,
    storage: &'static str,
    zone: Option<ZoneId>,
    generation: Option<ZoneGeneration>,
    error: &impl BorrowFailure,
) {
    if error.is_conflict() {
        report_conflict(error);
    }
    tracing::trace!(
        target: "dioxus_dnd::registry",
        operation,
        storage,
        zone_id = ?zone,
        registration_generation = ?generation.map(ZoneGeneration::as_u64),
        error = %error,
        "zone registry operation skipped"
    );
}

/// Generation-qualified registration token for a [`ZoneId`]. Prevents stale
/// async measurements or unmounts from affecting a same-id replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ZoneRegistration {
    id: ZoneId,
    generation: ZoneGeneration,
}

impl ZoneRegistration {
    /// The [`ZoneId`] associated with this registration.
    #[must_use]
    pub const fn zone_id(self) -> ZoneId {
        self.id
    }
}

/// One registered drop zone.
#[non_exhaustive]
pub struct ZoneRecord<T: Clone + 'static> {
    pub id: ZoneId,
    /// Enclosing zone when nested inside another `DropZone`.
    pub parent: Option<ZoneId>,
    /// Human label used in screen-reader announcements.
    pub label: Option<String>,
    /// Delivers a completed drop to the zone's owner.
    pub on_drop: Callback<DropOutcome<T>>,
    /// The zone's acceptance filter, if any.
    pub accepts: Option<Callback<T, bool>>,
    /// Collision priority for overlapping or competing zones (higher wins; default `0`).
    pub priority: i32,
    /// Mounted DOM element; updated via [`ZoneRegistry::set_mounted`].
    pub mounted: Option<Rc<MountedData>>,
    /// Cached client rect; updated via [`ZoneRegistry::set_rect_if_present`] or
    /// [`ZoneRegistry::refresh_rects`].
    pub rect: Option<Rect>,
}

impl<T: Clone + 'static> fmt::Debug for ZoneRecord<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ZoneRecord")
            .field("id", &self.id)
            .field("parent", &self.parent)
            .field("label", &self.label)
            .field("has_accepts", &self.accepts.is_some())
            .field("priority", &self.priority)
            .field("mounted", &self.mounted.is_some())
            .field("rect", &self.rect)
            .finish()
    }
}

impl<T: Clone + 'static> Clone for ZoneRecord<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            parent: self.parent,
            label: self.label.clone(),
            on_drop: self.on_drop,
            accepts: self.accepts,
            priority: self.priority,
            mounted: self.mounted.clone(),
            rect: self.rect,
        }
    }
}

impl<T: Clone + 'static> ZoneRecord<T> {
    /// Create a zone record with permissive default acceptance policy.
    #[must_use]
    pub fn new(id: ZoneId, on_drop: Callback<DropOutcome<T>>) -> Self {
        Self {
            id,
            parent: None,
            label: None,
            on_drop,
            accepts: None,
            priority: 0,
            mounted: None,
            rect: None,
        }
    }

    /// Does this zone accept the payload?
    #[must_use]
    pub fn accepts_payload(&self, payload: &T) -> bool {
        match self.accepts {
            Some(cb) => cb.call(payload.clone()),
            None => true,
        }
    }

    /// The cached client rect in this registry snapshot.
    #[must_use]
    pub const fn cached_rect(&self) -> Option<Rect> {
        self.rect
    }

    /// The mounted element in this registry snapshot.
    #[must_use]
    pub fn mounted_handle(&self) -> Option<Rc<MountedData>> {
        self.mounted.clone()
    }
}

/// Private per-registration target policy.
#[derive(Clone)]
pub(crate) struct ZonePolicy<T: Clone + 'static> {
    pub(crate) accepts_query: Option<Callback<DropQuery<T>, bool>>,
    pub(crate) allowed_effects: DropEffects,
    pub(crate) edge: Option<EdgeSet>,
}

impl<T: Clone + 'static> PartialEq for ZonePolicy<T> {
    fn eq(&self, other: &Self) -> bool {
        self.accepts_query == other.accepts_query
            && self.allowed_effects == other.allowed_effects
            && self.edge == other.edge
    }
}

impl<T: Clone + 'static> Default for ZonePolicy<T> {
    fn default() -> Self {
        Self {
            accepts_query: None,
            allowed_effects: DropEffects::default(),
            edge: None,
        }
    }
}

#[derive(Clone)]
struct ZoneEntry<T: Clone + 'static> {
    registration: ZoneRegistration,
    record: ZoneRecord<T>,
    policy: ZonePolicy<T>,
}

impl<T: Clone + 'static> ZoneEntry<T> {
    fn negotiate(&self, query: &DropQuery<T>) -> Option<DropEffect> {
        let effect = self
            .policy
            .allowed_effects
            .negotiate(query.proposed_effect)?;
        accepts_drop_query(self.record.accepts, self.policy.accepts_query, query).then_some(effect)
    }
}

struct ZoneStorage<T: Clone + 'static> {
    entries: Vec<ZoneEntry<T>>,
    index: HashMap<ZoneId, usize>,
}

impl<T: Clone + 'static> Default for ZoneStorage<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            index: HashMap::new(),
        }
    }
}

impl<T: Clone + 'static> ZoneStorage<T> {
    fn len(&self) -> usize {
        self.entries.len()
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn iter(&self) -> std::slice::Iter<'_, ZoneEntry<T>> {
        self.entries.iter()
    }

    fn get(&self, id: ZoneId) -> Option<&ZoneEntry<T>> {
        self.index.get(&id).and_then(|&ix| self.entries.get(ix))
    }

    fn get_mut(&mut self, id: ZoneId) -> Option<&mut ZoneEntry<T>> {
        let ix = *self.index.get(&id)?;
        self.entries.get_mut(ix)
    }

    fn get_registration(&self, registration: ZoneRegistration) -> Option<&ZoneEntry<T>> {
        self.get(registration.id)
            .filter(|entry| entry.registration == registration)
    }

    fn get_registration_mut(
        &mut self,
        registration: ZoneRegistration,
    ) -> Option<&mut ZoneEntry<T>> {
        self.get_mut(registration.id)
            .filter(|entry| entry.registration == registration)
    }

    fn upsert(&mut self, entry: ZoneEntry<T>) {
        let id = entry.record.id;
        if let Some(&ix) = self.index.get(&id) {
            self.entries[ix] = entry;
        } else {
            let ix = self.entries.len();
            self.entries.push(entry);
            self.index.insert(id, ix);
        }
    }

    fn remove_by_id(&mut self, id: ZoneId) -> bool {
        let Some(ix) = self.index.remove(&id) else {
            return false;
        };
        self.entries.remove(ix);
        for (new_ix, entry) in self.entries.iter().enumerate().skip(ix) {
            self.index.insert(entry.record.id, new_ix);
        }
        true
    }

    fn remove_registration(&mut self, registration: ZoneRegistration) -> bool {
        if self.get_registration(registration).is_none() {
            return false;
        }
        self.remove_by_id(registration.id)
    }
}

#[derive(Clone)]
struct BatchBarrier {
    remaining: Rc<Cell<usize>>,
    on_complete: Rc<dyn Fn()>,
}

impl BatchBarrier {
    fn new(total: usize, on_complete: Rc<dyn Fn()>) -> Self {
        Self {
            remaining: Rc::new(Cell::new(total)),
            on_complete,
        }
    }

    fn complete_one(&self) {
        let pending = self.remaining.get();
        debug_assert!(pending > 0, "rect refresh completion counted twice");
        self.remaining.set(pending.saturating_sub(1));
        if pending == 1 {
            (self.on_complete)();
        }
    }
}

#[derive(Clone, Copy)]
struct RefreshEntry {
    id: RefreshThunkId,
    callback: Callback<()>,
}

fn accepts_drop_query<T: Clone + 'static>(
    accepts: Option<Callback<T, bool>>,
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
    query: &DropQuery<T>,
) -> bool {
    if accepts.is_some_and(|callback| !callback.call(query.payload.clone())) {
        return false;
    }
    if accepts_query.is_some_and(|callback| !callback.call(query.clone())) {
        return false;
    }
    true
}

pub(crate) struct NegotiatedZone<T: Clone + 'static> {
    pub(crate) record: ZoneRecord<T>,
    pub(crate) effect: DropEffect,
    pub(crate) edge: Option<EdgeSet>,
}

type RectRead = Pin<Box<dyn Future<Output = MountedResult<PixelsRect>>>>;

/// Zone rect reads still in flight after [`ZoneRegistry::measure_now`].
#[must_use = "await `finish` or the rects stay stale"]
pub(crate) struct PendingRects(Vec<(ZoneRegistration, RectRead)>);

impl PendingRects {
    /// Whether every rect was already stored.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Await the outstanding reads, storing each rect in `registry`.
    pub(crate) async fn finish<T: Clone + 'static>(self, mut registry: ZoneRegistry<T>) {
        for (registration, read) in self.0 {
            if let Ok(rect) = read.await {
                registry.set_rect_if_present(registration, Rect::from(rect));
            }
        }
    }
}

/// Registry of the currently registered drop zones, in registration order.
pub struct ZoneRegistry<T: Clone + 'static> {
    entries: Signal<ZoneStorage<T>>,
    /// Bumped only on register/unregister/mount so subscribers ignore rect writes.
    mount_revision: Signal<MountRevision>,
    /// Layout direction for spatial ordering (keyboard navigation).
    dir: Signal<Direction>,
    release: Signal<ReleasePolicy<T>>,
    /// One-shot diagnostic tripwire for unmounted/unmeasured registries.
    warned_unmounted: CopyValue<bool>,
}

impl<T: Clone + 'static> Copy for ZoneRegistry<T> {}
impl<T: Clone + 'static> Clone for ZoneRegistry<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Clone + 'static> PartialEq for ZoneRegistry<T> {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
            && self.mount_revision == other.mount_revision
            && self.dir == other.dir
            && self.release == other.release
    }
}
impl<T: Clone + 'static> Eq for ZoneRegistry<T> {}
impl<T: Clone + 'static> fmt::Debug for ZoneRegistry<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let len = self
            .entries
            .try_peek()
            .while_alive()
            .map(|e| e.len())
            .unwrap_or(0);
        f.debug_struct("ZoneRegistry")
            .field("zones", &len)
            .field("direction", &self.direction())
            .finish_non_exhaustive()
    }
}

impl<T: Clone + 'static> ZoneRegistry<T> {
    /// Create an empty zone registry backed by signals in the current Dioxus scope.
    /// Prefer [`crate::core::hooks::use_dnd_provider`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Signal::new(ZoneStorage::default()),
            mount_revision: Signal::new(MountRevision::default()),
            dir: Signal::new(Direction::default()),
            release: Signal::new(ReleasePolicy::default()),
            warned_unmounted: CopyValue::new(false),
        }
    }

    /// Current collision and release policy.
    #[must_use]
    pub fn release_policy(&self) -> ReleasePolicy<T> {
        self.release
            .try_peek()
            .while_alive()
            .map(|policy| policy.clone())
            .unwrap_or_default()
    }

    /// Synchronize the provider's collision and release policy.
    pub fn set_release_policy(&mut self, policy: ReleasePolicy<T>) {
        if self
            .release
            .try_peek()
            .while_alive()
            .is_some_and(|current| *current == policy)
        {
            return;
        }
        if let Some(mut current) = self.release.try_write().while_alive() {
            *current = policy;
        }
    }

    /// Layout direction spatial ordering follows.
    #[must_use]
    pub fn direction(&self) -> Direction {
        self.dir
            .try_peek()
            .while_alive()
            .map(|dir| *dir)
            .unwrap_or_default()
    }

    /// Set the layout direction (no-op if unchanged; safe to call every
    /// render). `DndProvider`'s `dir` prop calls this for you.
    pub fn set_direction(&mut self, dir: Direction) {
        let changed = match self.dir.try_peek() {
            Ok(current) => *current != dir,
            Err(error) => {
                trace_registry_failure("set_direction", "dir", None, None, &error);
                return;
            }
        };
        if changed {
            match self.dir.try_write() {
                Ok(mut current) => *current = dir,
                Err(error) => trace_registry_failure("set_direction", "dir", None, None, &error),
            }
        }
    }

    /// Add (or replace, by id) a zone.
    pub fn register(&mut self, record: ZoneRecord<T>) -> ZoneRegistration {
        self.register_with_policy(record, ZonePolicy::default())
    }

    pub(crate) fn register_with_policy(
        &mut self,
        record: ZoneRecord<T>,
        policy: ZonePolicy<T>,
    ) -> ZoneRegistration {
        let registration = ZoneRegistration {
            id: record.id,
            generation: ZoneGeneration::next(),
        };
        let mut storage = match self.entries.try_write() {
            Ok(storage) => storage,
            Err(error) => {
                trace_registry_failure(
                    "register",
                    "entries",
                    Some(registration.id),
                    Some(registration.generation),
                    &error,
                );
                return registration;
            }
        };
        storage.upsert(ZoneEntry {
            registration,
            record,
            policy,
        });
        drop(storage);
        self.bump_mount_revision();
        registration
    }

    /// Update a zone's label in place (no-op if unchanged or unknown).
    pub fn sync_label(&mut self, id: ZoneId, label: Option<String>) {
        let needs = match self.entries.try_peek() {
            Ok(storage) => storage
                .get(id)
                .is_some_and(|entry| entry.record.label != label),
            Err(error) => {
                trace_registry_failure("sync_label", "entries", Some(id), None, &error);
                return;
            }
        };
        if needs {
            match self.entries.try_write() {
                Ok(mut storage) => {
                    if let Some(entry) = storage.get_mut(id) {
                        entry.record.label = label;
                    }
                }
                Err(error) => {
                    trace_registry_failure("sync_label", "entries", Some(id), None, &error)
                }
            }
        }
    }

    /// Update a zone's label, parent, priority, and acceptance policy in one
    /// `O(1)` equality-guarded pass without clearing its cached rect.
    pub(crate) fn sync_registration(
        &mut self,
        reg: ZoneRegistration,
        label: Option<&str>,
        parent: Option<ZoneId>,
        priority: i32,
        accepts: Option<Callback<T, bool>>,
        policy: ZonePolicy<T>,
    ) {
        let needs = match self.entries.try_peek() {
            Ok(storage) => storage.get_registration(reg).is_some_and(|e| {
                e.record.label.as_deref() != label
                    || e.record.parent != parent
                    || e.record.priority != priority
                    || e.record.accepts != accepts
                    || e.policy != policy
            }),
            Err(error) => {
                trace_registry_failure(
                    "sync_registration",
                    "entries",
                    Some(reg.id),
                    Some(reg.generation),
                    &error,
                );
                return;
            }
        };
        if !needs {
            return;
        }
        match self.entries.try_write() {
            Ok(mut storage) => {
                if let Some(entry) = storage.get_registration_mut(reg) {
                    if entry.record.label.as_deref() != label {
                        entry.record.label = label.map(str::to_owned);
                    }
                    entry.record.parent = parent;
                    entry.record.priority = priority;
                    entry.record.accepts = accepts;
                    entry.policy = policy;
                }
            }
            Err(error) => trace_registry_failure(
                "sync_registration",
                "entries",
                Some(reg.id),
                Some(reg.generation),
                &error,
            ),
        }
    }

    /// Warn once when a pointer drag runs against registered drop zones that
    /// have neither mounted handles nor measured rects (for example, when the
    /// `dioxus` `"mounted"` feature is missing).
    pub(crate) fn warn_if_unmounted(&self, context: UnmountedWarnContext) {
        if self
            .warned_unmounted
            .try_read()
            .while_alive()
            .is_some_and(|warned| *warned)
        {
            return;
        }
        let zone_count = {
            let Some(storage) = self.entries.try_peek().while_alive() else {
                return;
            };
            if storage.is_empty()
                || !storage
                    .iter()
                    .all(|e| e.record.mounted.is_none() && e.record.rect.is_none())
            {
                return;
            }
            storage.len()
        };
        let mut warned = self.warned_unmounted;
        if let Some(mut slot) = warned.try_write().while_alive() {
            *slot = true;
        }
        let context_label = context.as_str();
        tracing::warn!(
            target: "dioxus_dnd::registry",
            zone_count,
            context = context_label,
            "pointer drag {} with {} registered drop zone(s), but none have mounted handles \
             or measured rects; ensure `dioxus` has the `\"mounted\"` feature enabled (or call \
             `DragSim::place` / `auto_layout_vertical` in headless tests)",
            context_label,
            zone_count
        );
    }

    /// Remove a zone (call when its component unmounts).
    pub fn unregister(&mut self, id: ZoneId) {
        let mut storage = match self.entries.try_write() {
            Ok(storage) => storage,
            Err(error) => {
                trace_registry_failure("unregister", "entries", Some(id), None, &error);
                return;
            }
        };
        let removed = storage.remove_by_id(id);
        drop(storage);
        if removed {
            self.bump_mount_revision();
        }
    }

    /// Remove this registration only if it is still current, preventing a
    /// stale unmount from deleting a same-id replacement.
    pub fn unregister_registration(&mut self, registration: ZoneRegistration) {
        let mut storage = match self.entries.try_write() {
            Ok(storage) => storage,
            Err(error) => {
                trace_registry_failure(
                    "unregister_registration",
                    "entries",
                    Some(registration.id),
                    Some(registration.generation),
                    &error,
                );
                return;
            }
        };
        let removed = storage.remove_registration(registration);
        drop(storage);
        if removed {
            self.bump_mount_revision();
        }
    }

    /// Attach the mounted element to this exact registration. A stale
    /// registration token is ignored.
    pub fn set_mounted(&mut self, registration: ZoneRegistration, mounted: Rc<MountedData>) {
        let mut changed = false;
        match self.entries.try_write() {
            Ok(mut storage) => {
                if let Some(entry) = storage.get_registration_mut(registration) {
                    entry.record.mounted = Some(mounted);
                    changed = true;
                }
            }
            Err(error) => trace_registry_failure(
                "set_mounted",
                "entries",
                Some(registration.id),
                Some(registration.generation),
                &error,
            ),
        }
        if changed {
            self.bump_mount_revision();
        }
    }

    /// Store a rect only if `registration` is still current; never resurrects
    /// an unmounted zone.
    pub fn set_rect_if_present(&mut self, registration: ZoneRegistration, rect: Rect) {
        let unchanged = self
            .entries
            .try_peek()
            .while_alive()
            .is_some_and(|storage| {
                storage
                    .get_registration(registration)
                    .is_some_and(|e| e.record.rect == Some(rect))
            });
        if unchanged {
            return;
        }
        match self.entries.try_write() {
            Ok(mut storage) => {
                if let Some(entry) = storage.get_registration_mut(registration) {
                    entry.record.rect = Some(rect);
                }
            }
            Err(error) => trace_registry_failure(
                "set_rect_if_present",
                "entries",
                Some(registration.id),
                Some(registration.generation),
                &error,
            ),
        }
    }

    /// Store a rect for the current registration of `id` (synchronous
    /// counterpart to [`Self::set_rect_if_present`]).
    pub fn set_rect(&mut self, id: ZoneId, rect: Rect) {
        if let Some(registration) = self.current_registration(id, "set_rect") {
            self.set_rect_if_present(registration, rect);
        }
    }

    /// Look up a zone by id.
    #[must_use]
    pub fn get(&self, id: ZoneId) -> Option<ZoneRecord<T>> {
        self.entries
            .try_peek()
            .while_alive()?
            .get(id)
            .map(|e| e.record.clone())
    }

    /// The zone's cached client rect, read without subscribing. Returns
    /// `None` when unmeasured, unknown, or the provider is already gone.
    #[must_use]
    pub fn cached_rect(&self, id: ZoneId) -> Option<Rect> {
        self.entries
            .try_peek()
            .while_alive()?
            .get(id)
            .and_then(|e| e.record.cached_rect())
    }

    /// The zone's mounted element, read without subscribing. Returns `None`
    /// before mount, for an unknown zone, or after provider teardown.
    #[must_use]
    pub fn mounted_handle(&self, id: ZoneId) -> Option<Rc<MountedData>> {
        self.entries
            .try_peek()
            .while_alive()?
            .get(id)
            .and_then(|e| e.record.mounted_handle())
    }

    /// Every registered zone in registration order. Subscribes to registry
    /// changes (unlike the peeking id lookups).
    #[must_use]
    pub fn records(&self) -> Vec<ZoneRecord<T>> {
        self.entries
            .try_read()
            .while_alive()
            .map(|storage| storage.iter().map(|e| e.record.clone()).collect())
            .unwrap_or_default()
    }

    /// Clone entries before invoking user callbacks so signal read guards are
    /// not held across reentrant mutations.
    fn snapshot(&self) -> Vec<ZoneEntry<T>> {
        self.entries
            .try_peek()
            .while_alive()
            .map(|storage| storage.entries.clone())
            .unwrap_or_default()
    }

    /// Re-measure every mounted zone's client rect and await completion
    /// (synchronous-await counterpart to [`Self::refresh_rects`]).
    pub async fn measure_all(&self) {
        self.measure_now().finish(*self).await;
    }

    /// Re-measure every mounted zone: store each rect readable now (web's
    /// synchronous read, or a renderer read that is ready on its first poll)
    /// and start the rest, returned to await with [`PendingRects::finish`].
    pub(crate) fn measure_now(&self) -> PendingRects {
        let mut registry = *self;
        let mut pending = Vec::new();
        for (registration, mounted) in self.measurement_targets() {
            if let Some(rect) = platform::client_rect(&mounted) {
                registry.set_rect_if_present(registration, rect);
                continue;
            }
            let mut read: RectRead = Box::pin(async move { mounted.get_client_rect().await });
            match read.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                Poll::Ready(Ok(rect)) => {
                    registry.set_rect_if_present(registration, Rect::from(rect));
                }
                // An element that cannot be read keeps its last rect, as on
                // every other measurement path.
                Poll::Ready(Err(_)) => {}
                // Already started: awaiting it later reuses the in-flight read.
                Poll::Pending => pending.push((registration, read)),
            }
        }
        PendingRects(pending)
    }

    /// Re-measure every mounted zone's client rect: synchronously on web,
    /// otherwise in spawned tasks.
    pub fn refresh_rects(&self) {
        self.spawn_rect_refresh(None);
    }

    /// Re-measure all mounted zones in parallel and invoke `on_complete` once
    /// the batch settles.
    pub(crate) fn refresh_rects_then(&self, on_complete: impl Fn() + 'static) {
        self.spawn_rect_refresh(Some(Rc::new(on_complete)));
    }

    fn spawn_rect_refresh(&self, on_complete: Option<Rc<dyn Fn()>>) {
        let pending = self.measure_synchronously(self.measurement_targets());
        if pending.is_empty() {
            if let Some(on_complete) = on_complete {
                on_complete();
            }
            return;
        }

        let barrier = on_complete.map(|callback| BatchBarrier::new(pending.len(), callback));
        for (registration, mounted) in pending {
            let mut registry = *self;
            let barrier = barrier.clone();
            spawn(async move {
                if let Ok(r) = mounted.get_client_rect().await {
                    registry.set_rect_if_present(registration, Rect::from(r));
                }
                if let Some(barrier) = barrier {
                    barrier.complete_one();
                }
            });
        }
    }

    /// Subscribe an effect to registration/mount changes without also
    /// subscribing it to rect writes in the main registry vector.
    pub(crate) fn track_mounts(&self) {
        let _ = self.mount_revision.try_read().while_alive();
    }

    /// Store every rect the renderer can read synchronously (web) and return
    /// the zones still needing an async measurement. Without this, a drag
    /// that starts after the page scrolled would hit-test, and draw live
    /// previews, against pre-scroll rects until the async reads land.
    fn measure_synchronously(
        &self,
        targets: Vec<(ZoneRegistration, Rc<MountedData>)>,
    ) -> Vec<(ZoneRegistration, Rc<MountedData>)> {
        let mut registry = *self;
        let mut pending = Vec::new();
        for (registration, mounted) in targets {
            match platform::client_rect(&mounted) {
                Some(rect) => registry.set_rect_if_present(registration, rect),
                None => pending.push((registration, mounted)),
            }
        }
        pending
    }

    fn measurement_targets(&self) -> Vec<(ZoneRegistration, Rc<MountedData>)> {
        self.entries
            .try_peek()
            .while_alive()
            .map(|storage| {
                storage
                    .iter()
                    .filter_map(|e| Some((e.registration, e.record.mounted_handle()?)))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn current_registration(
        &self,
        id: ZoneId,
        operation: &'static str,
    ) -> Option<ZoneRegistration> {
        match self.entries.try_peek() {
            Ok(storage) => storage.get(id).map(|e| e.registration),
            Err(error) => {
                trace_registry_failure(operation, "entries", Some(id), None, &error);
                None
            }
        }
    }

    fn bump_mount_revision(&mut self) {
        match self.mount_revision.try_write() {
            Ok(mut revision) => *revision = revision.next(),
            Err(error) => {
                trace_registry_failure("bump_mount_revision", "mount_revision", None, None, &error)
            }
        }
    }
}

impl<T: Clone + 'static> Default for ZoneRegistry<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Payload-type-erased channel for requesting zone rect re-measurement across
/// all providers in a tree (e.g. after scrolling or layout shifts). Idle
/// providers ignore pings, so calling [`Self::refresh_all`] on every scroll
/// event is cheap.
pub struct RectRefresh {
    thunks: CopyValue<Vec<RefreshEntry>>,
}

impl Copy for RectRefresh {}
impl Clone for RectRefresh {
    fn clone(&self) -> Self {
        *self
    }
}
impl PartialEq for RectRefresh {
    fn eq(&self, other: &Self) -> bool {
        self.thunks == other.thunks
    }
}
impl Eq for RectRefresh {}
impl fmt::Debug for RectRefresh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RectRefresh")
            .field("providers", &self.len())
            .finish()
    }
}

impl RectRefresh {
    /// Create a fresh refresh channel in the current Dioxus scope. Prefer
    /// [`crate::core::hooks::use_dnd_provider`], which shares one channel per
    /// provider tree.
    #[must_use]
    pub fn new() -> Self {
        Self {
            thunks: CopyValue::new(Vec::new()),
        }
    }

    /// Request rect re-measurement from every provider in the tree (no-op for
    /// idle providers).
    pub fn refresh_all(&self) {
        let thunks: Vec<RefreshEntry> = self
            .thunks
            .try_read()
            .while_alive()
            .map(|thunks| thunks.to_vec())
            .unwrap_or_default();
        for entry in thunks {
            let still_registered = self
                .thunks
                .try_read()
                .while_alive()
                .is_some_and(|list| list.iter().any(|item| item.id == entry.id));
            if still_registered {
                entry.callback.call(());
            }
        }
    }

    /// Number of registered providers. Diagnostics and tests.
    #[must_use]
    pub fn len(&self) -> usize {
        self.thunks
            .try_read()
            .while_alive()
            .map(|thunks| thunks.len())
            .unwrap_or(0)
    }

    /// Whether no providers are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn register(&mut self, id: RefreshThunkId, callback: Callback<()>) {
        if let Some(mut thunks) = self.thunks.try_write().while_alive() {
            if let Some(existing) = thunks.iter_mut().find(|entry| entry.id == id) {
                existing.callback = callback;
            } else {
                thunks.push(RefreshEntry { id, callback });
            }
        }
    }

    pub(crate) fn unregister(&mut self, id: RefreshThunkId) {
        if let Some(mut thunks) = self.thunks.try_write().while_alive() {
            thunks.retain(|entry| entry.id != id);
        }
    }
}

impl Default for RectRefresh {
    fn default() -> Self {
        Self::new()
    }
}
