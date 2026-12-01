//! Mounted drop zone registry for pointer hit-testing against cached rects and
//! spatial keyboard navigation.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::html::MountedData;
use dioxus::prelude::*;

use super::collision::{
    point_rect_distance, rank_collisions, score_builtin_candidate, BuiltInRankKey,
    CollisionDetector, CollisionRequest, CollisionStrategy, HoverRetention, ReleasePolicy,
    ZoneCandidate,
};
use super::effects::{DropEffects, DropQuery};
use super::types::{Direction, DropEffect, DropOutcome, EdgeSet, Point, Rect, Step, ZoneId};

// Monotonic identity only; Relaxed suffices and u64 must not be narrowed (assumes no wrap).
static NEXT_ZONE_REGISTRATION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct RefreshThunkId(u64);

impl RefreshThunkId {
    pub(crate) fn next() -> Self {
        static NEXT_REFRESH_THUNK: AtomicU64 = AtomicU64::new(1);
        Self(NEXT_REFRESH_THUNK.fetch_add(1, Ordering::Relaxed))
    }
}

fn trace_registry_failure(
    operation: &'static str,
    storage: &'static str,
    zone: Option<ZoneId>,
    generation: Option<u64>,
    error: &impl fmt::Display,
) {
    tracing::trace!(
        target: "dioxus_dnd::registry",
        operation,
        storage,
        zone_id = ?zone,
        registration_generation = ?generation,
        error = %error,
        "zone registry operation skipped"
    );
}

/// Generation-qualified registration token for a [`ZoneId`]. Prevents stale
/// async measurements or unmounts from affecting a same-id replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ZoneRegistration {
    id: ZoneId,
    generation: u64,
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
        if query.proposed_effect == DropEffect::None || !self.record.accepts_payload(&query.payload)
        {
            return None;
        }
        if self
            .policy
            .accepts_query
            .is_some_and(|callback| !callback.call(query.clone()))
        {
            return None;
        }
        self.policy.allowed_effects.negotiate(query.proposed_effect)
    }
}

struct BuiltInCandidate<T: Clone + 'static> {
    id: ZoneId,
    rank: BuiltInRankKey,
    effect: DropEffect,
    accepts: Option<Callback<T, bool>>,
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
}

impl<T: Clone + 'static> Copy for BuiltInCandidate<T> {}
impl<T: Clone + 'static> Clone for BuiltInCandidate<T> {
    fn clone(&self) -> Self {
        *self
    }
}

struct RejectCheckCandidate<T: Clone + 'static> {
    id: ZoneId,
    allowed_effects: DropEffects,
    accepts: Option<Callback<T, bool>>,
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
}

impl<T: Clone + 'static> Copy for RejectCheckCandidate<T> {}
impl<T: Clone + 'static> Clone for RejectCheckCandidate<T> {
    fn clone(&self) -> Self {
        *self
    }
}

struct CustomCandidate<T: Clone + 'static> {
    zone: ZoneCandidate,
    effect: DropEffect,
    accepts: Option<Callback<T, bool>>,
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
}

impl<T: Clone + 'static> Copy for CustomCandidate<T> {}
impl<T: Clone + 'static> Clone for CustomCandidate<T> {
    fn clone(&self) -> Self {
        *self
    }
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

/// Registry of the currently registered drop zones, in registration order.
pub struct ZoneRegistry<T: Clone + 'static> {
    entries: Signal<Vec<ZoneEntry<T>>>,
    /// Bumped only on register/unregister/mount so subscribers ignore rect writes.
    mount_revision: Signal<u64>,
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
        let len = self.entries.try_peek().map(|e| e.len()).unwrap_or(0);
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
            entries: Signal::new(Vec::new()),
            mount_revision: Signal::new(0),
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
            .map(|policy| policy.clone())
            .unwrap_or_default()
    }

    /// Synchronize the provider's collision and release policy.
    pub fn set_release_policy(&mut self, policy: ReleasePolicy<T>) {
        if self
            .release
            .try_peek()
            .is_ok_and(|current| *current == policy)
        {
            return;
        }
        if let Ok(mut current) = self.release.try_write() {
            *current = policy;
        }
    }

    /// Layout direction spatial ordering follows.
    #[must_use]
    pub fn direction(&self) -> Direction {
        self.dir.try_peek().map(|dir| *dir).unwrap_or_default()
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
            generation: NEXT_ZONE_REGISTRATION.fetch_add(1, Ordering::Relaxed),
        };
        let mut entries = match self.entries.try_write() {
            Ok(entries) => entries,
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
        let entry = ZoneEntry {
            registration,
            record,
            policy,
        };
        if let Some(existing) = entries.iter_mut().find(|e| e.record.id == entry.record.id) {
            *existing = entry;
        } else {
            entries.push(entry);
        }
        drop(entries);
        self.bump_mount_revision();
        registration
    }

    /// Update a zone's label in place (no-op if unchanged or unknown).
    pub fn sync_label(&mut self, id: ZoneId, label: Option<String>) {
        let needs = match self.entries.try_peek() {
            Ok(entries) => entries
                .iter()
                .any(|e| e.record.id == id && e.record.label != label),
            Err(error) => {
                trace_registry_failure("sync_label", "entries", Some(id), None, &error);
                return;
            }
        };
        if needs {
            match self.entries.try_write() {
                Ok(mut entries) => {
                    if let Some(entry) = entries.iter_mut().find(|e| e.record.id == id) {
                        entry.record.label = label;
                    }
                }
                Err(error) => {
                    trace_registry_failure("sync_label", "entries", Some(id), None, &error)
                }
            }
        }
    }

    pub(crate) fn sync_label_registration(
        &self,
        registration: ZoneRegistration,
        label: Option<String>,
    ) {
        let needs = match self.entries.try_peek() {
            Ok(entries) => entries
                .iter()
                .any(|e| e.registration == registration && e.record.label != label),
            Err(error) => {
                trace_registry_failure(
                    "sync_label_registration",
                    "entries",
                    Some(registration.id),
                    Some(registration.generation),
                    &error,
                );
                return;
            }
        };
        if !needs {
            return;
        }
        let mut entries = self.entries;
        match entries.try_write() {
            Ok(mut entries) => {
                if let Some(entry) = entries.iter_mut().find(|e| e.registration == registration) {
                    entry.record.label = label;
                }
            }
            Err(error) => trace_registry_failure(
                "sync_label_registration",
                "entries",
                Some(registration.id),
                Some(registration.generation),
                &error,
            ),
        };
    }

    pub(crate) fn sync_parent(&mut self, registration: ZoneRegistration, parent: Option<ZoneId>) {
        let needs = self.entries.try_peek().is_ok_and(|entries| {
            entries
                .iter()
                .any(|e| e.registration == registration && e.record.parent != parent)
        });
        if !needs {
            return;
        }
        match self.entries.try_write() {
            Ok(mut entries) => {
                if let Some(entry) = entries.iter_mut().find(|e| e.registration == registration) {
                    entry.record.parent = parent;
                }
            }
            Err(error) => trace_registry_failure(
                "sync_parent",
                "entries",
                Some(registration.id),
                Some(registration.generation),
                &error,
            ),
        }
    }

    pub(crate) fn sync_priority(&mut self, registration: ZoneRegistration, priority: i32) {
        let needs = self.entries.try_peek().is_ok_and(|entries| {
            entries
                .iter()
                .any(|e| e.registration == registration && e.record.priority != priority)
        });
        if !needs {
            return;
        }
        match self.entries.try_write() {
            Ok(mut entries) => {
                if let Some(entry) = entries.iter_mut().find(|e| e.registration == registration) {
                    entry.record.priority = priority;
                }
            }
            Err(error) => trace_registry_failure(
                "sync_priority",
                "entries",
                Some(registration.id),
                Some(registration.generation),
                &error,
            ),
        }
    }

    /// Warn once when a pointer drag runs against registered drop zones that
    /// have neither mounted handles nor measured rects (for example, when the
    /// `dioxus` `"mounted"` feature is missing).
    pub(crate) fn warn_if_unmounted(&self, context: &'static str) {
        if self.warned_unmounted.try_read().is_ok_and(|warned| *warned) {
            return;
        }
        let zone_count = {
            let Ok(entries) = self.entries.try_peek() else {
                return;
            };
            if entries.is_empty()
                || !entries
                    .iter()
                    .all(|e| e.record.mounted.is_none() && e.record.rect.is_none())
            {
                return;
            }
            entries.len()
        };
        let mut warned = self.warned_unmounted;
        if let Ok(mut slot) = warned.try_write() {
            *slot = true;
        }
        tracing::warn!(
            target: "dioxus_dnd::registry",
            zone_count,
            context,
            "pointer drag {} with {} registered drop zone(s), but none have mounted handles \
             or measured rects; ensure `dioxus` has the `\"mounted\"` feature enabled (or call \
             `DragSim::place` / `auto_layout_vertical` in headless tests)",
            context,
            zone_count
        );
    }

    /// Updates policy in place without replacing the zone or clearing its cached rect.
    pub(crate) fn sync_policy(
        &mut self,
        registration: ZoneRegistration,
        accepts: Option<Callback<T, bool>>,
        policy: ZonePolicy<T>,
    ) {
        let needs = self.entries.try_peek().is_ok_and(|entries| {
            entries.iter().any(|e| {
                e.registration == registration
                    && (e.record.accepts != accepts || e.policy != policy)
            })
        });
        if !needs {
            return;
        }
        match self.entries.try_write() {
            Ok(mut entries) => {
                if let Some(entry) = entries.iter_mut().find(|e| e.registration == registration) {
                    entry.record.accepts = accepts;
                    entry.policy = policy;
                }
            }
            Err(error) => trace_registry_failure(
                "sync_policy",
                "entries",
                Some(registration.id),
                Some(registration.generation),
                &error,
            ),
        }
    }

    /// Remove a zone (call when its component unmounts).
    pub fn unregister(&mut self, id: ZoneId) {
        let mut entries = match self.entries.try_write() {
            Ok(entries) => entries,
            Err(error) => {
                trace_registry_failure("unregister", "entries", Some(id), None, &error);
                return;
            }
        };
        let old_len = entries.len();
        entries.retain(|e| e.record.id != id);
        let removed = entries.len() != old_len;
        drop(entries);
        if removed {
            self.bump_mount_revision();
        }
    }

    /// Remove this registration only if it is still current, preventing a
    /// stale unmount from deleting a same-id replacement.
    pub fn unregister_registration(&mut self, registration: ZoneRegistration) {
        let mut entries = match self.entries.try_write() {
            Ok(entries) => entries,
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
        let old_len = entries.len();
        entries.retain(|e| e.registration != registration);
        let removed = entries.len() != old_len;
        drop(entries);
        if removed {
            self.bump_mount_revision();
        }
    }

    /// Attach the mounted element to this exact registration. A stale
    /// registration token is ignored.
    pub fn set_mounted(&mut self, registration: ZoneRegistration, mounted: Rc<MountedData>) {
        let mut changed = false;
        match self.entries.try_write() {
            Ok(mut entries) => {
                if let Some(entry) = entries.iter_mut().find(|e| e.registration == registration) {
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
        let unchanged = self.entries.try_peek().is_ok_and(|entries| {
            entries
                .iter()
                .any(|e| e.registration == registration && e.record.rect == Some(rect))
        });
        if unchanged {
            return;
        }
        match self.entries.try_write() {
            Ok(mut entries) => {
                if let Some(entry) = entries.iter_mut().find(|e| e.registration == registration) {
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
            .ok()?
            .iter()
            .find(|e| e.record.id == id)
            .map(|e| e.record.clone())
    }

    /// The zone's cached client rect, read without subscribing. Returns
    /// `None` when unmeasured, unknown, or the provider is already gone.
    #[must_use]
    pub fn cached_rect(&self, id: ZoneId) -> Option<Rect> {
        self.entries
            .try_peek()
            .ok()?
            .iter()
            .find(|e| e.record.id == id)
            .and_then(|e| e.record.cached_rect())
    }

    /// The zone's mounted element, read without subscribing. Returns `None`
    /// before mount, for an unknown zone, or after provider teardown.
    #[must_use]
    pub fn mounted_handle(&self, id: ZoneId) -> Option<Rc<MountedData>> {
        self.entries
            .try_peek()
            .ok()?
            .iter()
            .find(|e| e.record.id == id)
            .and_then(|e| e.record.mounted_handle())
    }

    /// Every registered zone in registration order. Subscribes to registry
    /// changes (unlike the peeking id lookups).
    #[must_use]
    pub fn records(&self) -> Vec<ZoneRecord<T>> {
        self.entries
            .try_read()
            .map(|entries| entries.iter().map(|e| e.record.clone()).collect())
            .unwrap_or_default()
    }

    /// Clone entries before invoking user callbacks so signal read guards are
    /// not held across reentrant mutations.
    fn snapshot(&self) -> Vec<ZoneEntry<T>> {
        self.entries
            .try_peek()
            .map(|entries| entries.to_vec())
            .unwrap_or_default()
    }

    /// Whether `id` is registered in this registry (needed before following a
    /// `parent` id, which can belong to another payload type's registry).
    #[must_use]
    pub fn contains(&self, id: ZoneId) -> bool {
        self.entries
            .try_peek()
            .is_ok_and(|entries| entries.iter().any(|e| e.record.id == id))
    }

    /// Parent of `current` if it is registered in this registry (ignoring
    /// parents from another payload type's registry).
    #[must_use]
    pub fn ascend(&self, current: ZoneId) -> Option<ZoneId> {
        self.parent_of(current).filter(|pid| self.contains(*pid))
    }

    /// All zones accepting a complete drop query.
    #[must_use]
    pub fn acceptable_query(&self, query: &DropQuery<T>) -> Vec<ZoneRecord<T>> {
        self.snapshot()
            .into_iter()
            .filter(|zone| zone.negotiate(query).is_some())
            .map(|zone| zone.record)
            .collect()
    }

    pub(crate) fn negotiate_zone(
        &self,
        id: ZoneId,
        query: &DropQuery<T>,
    ) -> Option<NegotiatedZone<T>> {
        let entry = self
            .entries
            .try_peek()
            .ok()?
            .iter()
            .find(|e| e.record.id == id)
            .cloned()?;
        let effect = entry.negotiate(query)?;
        Some(NegotiatedZone {
            record: entry.record,
            effect,
            edge: entry.policy.edge,
        })
    }

    /// Next/previous zone (cyclic) accepting `query`, in spatial order (1 px
    /// row bands then reading order; unmeasured zones last in registration
    /// order). Call [`Self::refresh_rects`] first for fresh geometry.
    #[must_use]
    pub fn step_zone_query(
        &self,
        current: Option<ZoneId>,
        query: &DropQuery<T>,
        step: Step,
    ) -> Option<ZoneId> {
        let mut zones = self.acceptable_query(query);
        spatial_sort(&mut zones, self.direction());
        let current_ix = current.and_then(|candidate| zones.iter().position(|z| z.id == candidate));
        cycle(zones.len(), current_ix, step).map(|index| zones[index].id)
    }

    /// The parent of a zone, if it's nested.
    #[must_use]
    pub fn parent_of(&self, id: ZoneId) -> Option<ZoneId> {
        self.entries
            .try_peek()
            .ok()?
            .iter()
            .find(|e| e.record.id == id)?
            .record
            .parent
    }

    /// Zones directly inside `parent` (`None` = root level) accepting `query`,
    /// in spatial order (1 px row bands then reading order; unmeasured last).
    #[must_use]
    pub fn children_of_query(
        &self,
        parent: Option<ZoneId>,
        query: &DropQuery<T>,
    ) -> Vec<ZoneRecord<T>> {
        let mut zones: Vec<_> = self
            .snapshot()
            .into_iter()
            .filter(|zone| zone.record.parent == parent && zone.negotiate(query).is_some())
            .map(|zone| zone.record)
            .collect();
        spatial_sort(&mut zones, self.direction());
        zones
    }

    /// Next/previous zone (cyclic) among siblings of `current` (or root zones
    /// when `current` is `None`) accepting `query`.
    #[must_use]
    pub fn step_sibling_query(
        &self,
        current: Option<ZoneId>,
        query: &DropQuery<T>,
        step: Step,
    ) -> Option<ZoneId> {
        let parent = current.and_then(|candidate| self.parent_of(candidate));
        let siblings = self.children_of_query(parent, query);
        let current_ix =
            current.and_then(|candidate| siblings.iter().position(|zone| zone.id == candidate));
        cycle(siblings.len(), current_ix, step).map(|index| siblings[index].id)
    }

    /// First (spatially) accepting zone nested directly inside `id`.
    #[must_use]
    pub fn first_child_query(&self, id: ZoneId, query: &DropQuery<T>) -> Option<ZoneId> {
        self.children_of_query(Some(id), query)
            .first()
            .map(|zone| zone.id)
    }

    /// Highest-priority record containing `point` (client coordinates), breaking
    /// ties by later registration order, using cached rects - call
    /// [`Self::refresh_rects`] when a drag starts. Replacing a same-id record
    /// retains its existing slot.
    #[must_use]
    pub fn hit_test(&self, point: Point) -> Option<ZoneId> {
        if !point.is_finite() {
            return None;
        }
        self.entries
            .try_peek()
            .ok()?
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.record
                    .cached_rect()
                    .is_some_and(|r| r.is_finite() && r.contains(point))
            })
            .max_by_key(|(order, e)| (e.record.priority, *order))
            .map(|(_, e)| e.record.id)
    }

    fn resolve_builtin_strategy(
        &self,
        strategy: CollisionStrategy,
        query: &DropQuery<T>,
        point: Point,
        active_rect: Option<Rect>,
        max_distance: f64,
        mut evaluated: Option<&mut Vec<(ZoneId, bool)>>,
    ) -> Option<(ZoneId, DropEffect)> {
        // Drop peek guard before user callbacks so reentrant registry mutations cannot panic.
        let mut candidates: Vec<BuiltInCandidate<T>> = {
            let Ok(entries) = self.entries.try_peek() else {
                return None;
            };
            entries
                .iter()
                .enumerate()
                .filter_map(|(order, zone)| {
                    let rect = zone.record.cached_rect()?;
                    let effect = zone
                        .policy
                        .allowed_effects
                        .negotiate(query.proposed_effect)?;
                    let hit =
                        score_builtin_candidate(strategy, point, active_rect, rect, max_distance)?;
                    Some(BuiltInCandidate {
                        id: zone.record.id,
                        rank: BuiltInRankKey {
                            exact: hit.exact,
                            priority: zone.record.priority,
                            score: hit.score,
                            order,
                        },
                        effect,
                        accepts: zone.record.accepts,
                        accepts_query: zone.policy.accepts_query,
                    })
                })
                .collect()
        };
        if candidates.len() > 1 {
            candidates.sort_by(|a, b| a.rank.cmp_rank(b.rank));
        }
        for candidate in candidates {
            if let Some(seen) = evaluated
                .as_deref()
                .and_then(|list| list.iter().find(|(id, _)| *id == candidate.id))
            {
                if seen.1 {
                    return Some((candidate.id, candidate.effect));
                }
                continue;
            }
            let accepted = accepts_drop_query(candidate.accepts, candidate.accepts_query, query);
            if let Some(list) = evaluated.as_deref_mut() {
                list.push((candidate.id, accepted));
            }
            if accepted {
                return Some((candidate.id, candidate.effect));
            }
        }
        None
    }

    fn resolve_with_trace(
        &self,
        query: &DropQuery<T>,
        point: Point,
        active_rect: Option<Rect>,
        max_distance: f64,
        mut evaluated: Option<&mut Vec<(ZoneId, bool)>>,
    ) -> Option<(ZoneId, DropEffect)> {
        if query.proposed_effect == DropEffect::None {
            return None;
        }
        let policy = self.release_policy();
        let max_distance = if max_distance.is_nan() {
            0.0
        } else {
            max_distance.max(0.0)
        };
        match policy.collision {
            CollisionDetector::BuiltIn(strategy) => self.resolve_builtin_strategy(
                strategy,
                query,
                point,
                active_rect,
                max_distance,
                evaluated,
            ),
            CollisionDetector::FirstMatch(strategies) => {
                let mut local_cache = Vec::new();
                let cache = match evaluated.as_deref_mut() {
                    Some(list) => list,
                    None => &mut local_cache,
                };
                if max_distance > 0.0 {
                    for &strategy in &strategies {
                        if let Some(hit) = self.resolve_builtin_strategy(
                            strategy,
                            query,
                            point,
                            active_rect,
                            0.0,
                            Some(cache),
                        ) {
                            return Some(hit);
                        }
                    }
                }
                for strategy in strategies {
                    if let Some(hit) = self.resolve_builtin_strategy(
                        strategy,
                        query,
                        point,
                        active_rect,
                        max_distance,
                        Some(cache),
                    ) {
                        return Some(hit);
                    }
                }
                None
            }
            detector @ (CollisionDetector::Fn(_) | CollisionDetector::Custom(_)) => {
                let raw: Vec<CustomCandidate<T>> = {
                    let Ok(entries) = self.entries.try_peek() else {
                        return None;
                    };
                    entries
                        .iter()
                        .enumerate()
                        .filter_map(|(order, zone)| {
                            let rect = zone.record.cached_rect()?;
                            let effect = zone
                                .policy
                                .allowed_effects
                                .negotiate(query.proposed_effect)?;
                            Some(CustomCandidate {
                                zone: ZoneCandidate::new(zone.record.id, rect, order)
                                    .with_priority(zone.record.priority),
                                effect,
                                accepts: zone.record.accepts,
                                accepts_query: zone.policy.accepts_query,
                            })
                        })
                        .collect()
                };
                let mut accepted = Vec::with_capacity(raw.len());
                let mut candidates = Vec::with_capacity(raw.len());
                for candidate in raw {
                    let ok = accepts_drop_query(candidate.accepts, candidate.accepts_query, query);
                    if let Some(list) = evaluated.as_deref_mut() {
                        list.push((candidate.zone.id, ok));
                    }
                    if ok {
                        accepted.push((candidate.zone, candidate.effect));
                        candidates.push(candidate.zone);
                    }
                }
                let ranked = rank_collisions(
                    detector,
                    CollisionRequest {
                        pointer: point,
                        active_rect,
                        payload: query.payload.clone(),
                        candidates,
                        max_distance,
                    },
                );
                for collision in ranked {
                    if let Some((candidate, effect)) = accepted
                        .iter()
                        .find(|(candidate, _)| candidate.id == collision.zone)
                    {
                        return Some((candidate.id, *effect));
                    }
                }
                None
            }
        }
    }

    /// Resolve the highest-ranked accepting zone and its negotiated effect
    /// under this registry's collision policy.
    #[must_use]
    pub fn resolve(
        &self,
        query: &DropQuery<T>,
        point: Point,
        active_rect: Option<Rect>,
        max_distance: f64,
    ) -> Option<(ZoneId, DropEffect)> {
        self.resolve_with_trace(query, point, active_rect, max_distance, None)
    }

    /// Zones whose cached rect contains `point` that reject `query` (by
    /// `accepts`, `accepts_query`, `allowed_effects`, or `DropEffect::None`).
    /// Never invokes callbacks on zones whose cached rect does not contain `point`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn rejected_under(&self, query: &DropQuery<T>, point: Point) -> Vec<ZoneId> {
        self.rejected_under_with_cache(query, point, &[])
    }

    fn rejected_under_with_cache(
        &self,
        query: &DropQuery<T>,
        point: Point,
        evaluated: &[(ZoneId, bool)],
    ) -> Vec<ZoneId> {
        if !point.is_finite() {
            return Vec::new();
        }
        // Snapshot only zones containing `point` and drop peek guard before callbacks.
        let containing: Vec<RejectCheckCandidate<T>> = {
            let Ok(entries) = self.entries.try_peek() else {
                return Vec::new();
            };
            entries
                .iter()
                .filter_map(|zone| {
                    let rect = zone.record.cached_rect()?;
                    if !rect.is_finite() || !rect.contains(point) {
                        return None;
                    }
                    Some(RejectCheckCandidate {
                        id: zone.record.id,
                        allowed_effects: zone.policy.allowed_effects,
                        accepts: zone.record.accepts,
                        accepts_query: zone.policy.accepts_query,
                    })
                })
                .collect()
        };
        let mut rejected = Vec::new();
        for candidate in containing {
            if let Some((_, accepted)) = evaluated.iter().find(|(id, _)| *id == candidate.id) {
                if !accepted {
                    rejected.push(candidate.id);
                }
                continue;
            }
            if query.proposed_effect == DropEffect::None
                || candidate
                    .allowed_effects
                    .negotiate(query.proposed_effect)
                    .is_none()
            {
                rejected.push(candidate.id);
                continue;
            }
            if !accepts_drop_query(candidate.accepts, candidate.accepts_query, query) {
                rejected.push(candidate.id);
            }
        }
        rejected
    }

    /// Resolve live hover and rejecting zones under `point` in one pass, reusing
    /// acceptance decisions so each containing zone's callbacks run at most once.
    pub(crate) fn resolve_hover_and_rejected(
        &self,
        query: &DropQuery<T>,
        point: Point,
        active_rect: Option<Rect>,
        current: Option<ZoneId>,
    ) -> (Option<(ZoneId, DropEffect)>, Vec<ZoneId>) {
        if query.proposed_effect == DropEffect::None {
            return (None, self.rejected_under_with_cache(query, point, &[]));
        }
        let mut evaluated = Vec::new();
        if let Some(hit) =
            self.resolve_with_trace(query, point, active_rect, 0.0, Some(&mut evaluated))
        {
            let rejected = self.rejected_under_with_cache(query, point, &evaluated);
            return (Some(hit), rejected);
        }
        let sticky_hit = self.resolve_sticky_hover(query, point, current, &mut evaluated);
        let rejected = self.rejected_under_with_cache(query, point, &evaluated);
        (sticky_hit, rejected)
    }

    fn resolve_sticky_hover(
        &self,
        query: &DropQuery<T>,
        point: Point,
        current: Option<ZoneId>,
        evaluated: &mut Vec<(ZoneId, bool)>,
    ) -> Option<(ZoneId, DropEffect)> {
        let policy = self.release_policy();
        if policy.retention != HoverRetention::Sticky {
            return None;
        }
        let current = current?;
        let (effect, accepts, accepts_q) = {
            let entries = self.entries.try_peek().ok()?;
            let entry = entries.iter().find(|e| e.record.id == current)?;
            let rect = entry.record.cached_rect()?;
            let distance = point_rect_distance(point, rect);
            if !distance.is_finite() || distance > policy.recovery_radius {
                return None;
            }
            let effect = entry
                .policy
                .allowed_effects
                .negotiate(query.proposed_effect)?;
            (effect, entry.record.accepts, entry.policy.accepts_query)
        };
        if let Some((_, accepted)) = evaluated.iter().find(|(id, _)| *id == current) {
            return accepted.then_some((current, effect));
        }
        let accepted = accepts_drop_query(accepts, accepts_q, query);
        evaluated.push((current, accepted));
        accepted.then_some((current, effect))
    }

    /// Resolve live hover with optional sticky retention. Exact collisions
    /// always win. On an exact miss, a sticky policy may retain only the
    /// current acceptable target while the pointer remains inside its
    /// recovery radius.
    #[must_use]
    pub fn resolve_hover(
        &self,
        query: &DropQuery<T>,
        point: Point,
        active_rect: Option<Rect>,
        current: Option<ZoneId>,
    ) -> Option<(ZoneId, DropEffect)> {
        if query.proposed_effect == DropEffect::None {
            return None;
        }
        let mut evaluated = Vec::new();
        if let Some(hit) =
            self.resolve_with_trace(query, point, active_rect, 0.0, Some(&mut evaluated))
        {
            return Some(hit);
        }
        self.resolve_sticky_hover(query, point, current, &mut evaluated)
    }

    /// Re-measure every mounted zone's client rect and await completion
    /// (synchronous-await counterpart to [`Self::refresh_rects`]).
    pub async fn measure_all(&self) {
        let zones = self.measurement_targets();
        for (registration, mounted) in zones {
            if let Ok(r) = mounted.get_client_rect().await {
                let mut registry = *self;
                registry.set_rect_if_present(
                    registration,
                    Rect::new(r.origin.x, r.origin.y, r.size.width, r.size.height),
                );
            }
        }
    }

    /// Re-measure every mounted zone's client rect (async, spawned).
    pub fn refresh_rects(&self) {
        self.spawn_rect_refresh(None);
    }

    /// Re-measure all mounted zones in parallel and invoke `on_complete` once
    /// the batch settles.
    pub(crate) fn refresh_rects_then(&self, on_complete: impl Fn() + 'static) {
        self.spawn_rect_refresh(Some(Rc::new(on_complete)));
    }

    fn spawn_rect_refresh(&self, on_complete: Option<Rc<dyn Fn()>>) {
        let targets = self.measurement_targets();
        if targets.is_empty() {
            if let Some(on_complete) = on_complete {
                on_complete();
            }
            return;
        }

        let remaining = on_complete.map(|callback| (Rc::new(Cell::new(targets.len())), callback));
        for (registration, mounted) in targets {
            let mut registry = *self;
            let remaining = remaining.clone();
            spawn(async move {
                if let Ok(r) = mounted.get_client_rect().await {
                    registry.set_rect_if_present(
                        registration,
                        Rect::new(r.origin.x, r.origin.y, r.size.width, r.size.height),
                    );
                }
                if let Some((remaining, on_complete)) = remaining {
                    let pending = remaining.get();
                    debug_assert!(pending > 0, "rect refresh completion counted twice");
                    remaining.set(pending.saturating_sub(1));
                    if pending == 1 {
                        on_complete();
                    }
                }
            });
        }
    }

    /// Subscribe an effect to registration/mount changes without also
    /// subscribing it to rect writes in the main registry vector.
    pub(crate) fn track_mounts(&self) {
        let _ = self.mount_revision.try_read();
    }

    fn measurement_targets(&self) -> Vec<(ZoneRegistration, Rc<MountedData>)> {
        self.entries
            .try_peek()
            .map(|entries| {
                entries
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
            Ok(entries) => entries
                .iter()
                .find(|e| e.record.id == id)
                .map(|e| e.registration),
            Err(error) => {
                trace_registry_failure(operation, "entries", Some(id), None, &error);
                None
            }
        }
    }

    fn bump_mount_revision(&mut self) {
        match self.mount_revision.try_write() {
            Ok(mut revision) => *revision = revision.wrapping_add(1),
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
    thunks: CopyValue<Vec<(RefreshThunkId, Callback<()>)>>,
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
        let thunks: Vec<(RefreshThunkId, Callback<()>)> = self
            .thunks
            .try_read()
            .map(|thunks| thunks.to_vec())
            .unwrap_or_default();
        for (key, thunk) in thunks {
            let still_registered = self
                .thunks
                .try_read()
                .is_ok_and(|list| list.iter().any(|(k, _)| *k == key));
            if still_registered {
                thunk.call(());
            }
        }
    }

    /// Number of registered providers. Diagnostics and tests.
    #[must_use]
    pub fn len(&self) -> usize {
        self.thunks
            .try_read()
            .map(|thunks| thunks.len())
            .unwrap_or(0)
    }

    /// Whether no providers are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn register(&mut self, key: RefreshThunkId, thunk: Callback<()>) {
        if let Ok(mut thunks) = self.thunks.try_write() {
            if let Some(existing) = thunks.iter_mut().find(|(k, _)| *k == key) {
                existing.1 = thunk;
            } else {
                thunks.push((key, thunk));
            }
        }
    }

    pub(crate) fn unregister(&mut self, key: RefreshThunkId) {
        if let Ok(mut thunks) = self.thunks.try_write() {
            thunks.retain(|(k, _)| *k != key);
        }
    }
}

impl Default for RectRefresh {
    fn default() -> Self {
        Self::new()
    }
}

/// Sort measured zones by 1 px row bands then reading order (LTR/RTL);
/// unmeasured zones remain last in registration order.
fn spatial_sort<T: Clone + 'static>(zones: &mut Vec<ZoneRecord<T>>, dir: Direction) {
    const ROW_TOP_SLOP: f64 = 1.0;

    let mut measured: Vec<(ZoneRecord<T>, Rect)> = Vec::with_capacity(zones.len());
    let mut unmeasured: Vec<ZoneRecord<T>> = Vec::new();
    for zone in zones.drain(..) {
        match zone.cached_rect() {
            Some(rect) => measured.push((zone, rect)),
            None => unmeasured.push(zone),
        }
    }

    // Sort by exact y first; row tolerance is non-transitive and cannot live in sort_by.
    measured.sort_by(|(_, ra), (_, rb)| ra.y.total_cmp(&rb.y));

    let mut row_start = 0;
    while row_start < measured.len() {
        let row_y = measured[row_start].1.y;
        let mut row_end = row_start + 1;
        while row_end < measured.len() {
            let y = measured[row_end].1.y;
            if !row_y.is_finite() || !y.is_finite() || (y - row_y).abs() > ROW_TOP_SLOP {
                break;
            }
            row_end += 1;
        }
        measured[row_start..row_end].sort_by(|(_, ra), (_, rb)| match dir {
            Direction::Ltr => ra.x.total_cmp(&rb.x),
            Direction::Rtl => rb.x.total_cmp(&ra.x),
        });
        row_start = row_end;
    }

    zones.extend(measured.into_iter().map(|(zone, _)| zone));
    zones.extend(unmeasured);
}

/// Cyclic index stepping; `None` starts at `0` (`Next`) or `len - 1` (`Prev`).
pub(crate) fn cycle(len: usize, current: Option<usize>, step: Step) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (current, step) {
        (None, Step::Next) => 0,
        (None, Step::Prev) => len - 1,
        (Some(ix), Step::Next) => (ix + 1) % len,
        (Some(ix), Step::Prev) => ix.checked_sub(1).unwrap_or(len - 1),
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use dioxus::prelude::*;

    use super::{
        cycle, Direction, DropEffects, DropQuery, Point, Rect, RefreshThunkId, ReleasePolicy, Step,
        ZoneEntry, ZoneId, ZonePolicy, ZoneRecord, ZoneRegistry,
    };

    #[test]
    fn cycle_steps_and_wraps() {
        assert_eq!(cycle(0, None, Step::Next), None);
        assert_eq!(cycle(3, None, Step::Next), Some(0));
        assert_eq!(cycle(3, None, Step::Prev), Some(2));
        assert_eq!(cycle(3, Some(2), Step::Next), Some(0));
        assert_eq!(cycle(3, Some(0), Step::Prev), Some(2));
        assert_eq!(cycle(3, Some(1), Step::Next), Some(2));
    }

    fn equality_probe() -> Element {
        let entries = use_signal(Vec::<ZoneEntry<u8>>::new);
        let other_entries = use_signal(Vec::<ZoneEntry<u8>>::new);
        let mount_revision = use_signal(|| 0u64);
        let other_mount_revision = use_signal(|| 0u64);
        let dir = use_signal(Direction::default);
        let release = use_signal(ReleasePolicy::default);
        let warned_unmounted = use_hook(|| CopyValue::new(false));
        let registry = ZoneRegistry {
            entries,
            mount_revision,
            dir,
            release,
            warned_unmounted,
        };
        let copy = registry;

        assert!(registry == copy, "a copied handle must compare equal");
        assert!(
            registry
                != ZoneRegistry {
                    entries: other_entries,
                    ..registry
                },
            "entries identity is part of registry identity"
        );
        assert!(
            registry
                != ZoneRegistry {
                    mount_revision: other_mount_revision,
                    ..registry
                },
            "mount-revision identity is part of registry identity"
        );
        rsx! {}
    }

    #[test]
    fn equality_covers_every_registry_storage_handle() {
        let mut dom = VirtualDom::new(equality_probe);
        dom.rebuild_in_place();
    }

    fn single_negotiation_probe() -> Element {
        let calls = Rc::new(Cell::new(0));
        let observed_calls = calls.clone();
        let mut registry = ZoneRegistry::<u8>::new();
        let record = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
        let registration = registry.register_with_policy(
            record,
            ZonePolicy {
                accepts_query: Some(Callback::new(move |_| {
                    calls.set(calls.get() + 1);
                    true
                })),
                ..ZonePolicy::default()
            },
        );
        registry.set_rect_if_present(registration, Rect::new(0.0, 0.0, 20.0, 20.0));

        assert_eq!(
            registry.resolve(&DropQuery::new(7), Point::new(10.0, 10.0), None, 0.0),
            Some((ZoneId::new(1), crate::core::DropEffect::Move))
        );
        assert_eq!(
            observed_calls.get(),
            1,
            "one hit-test must evaluate target policy once"
        );
        rsx! {}
    }

    #[test]
    fn resolution_negotiates_each_candidate_once() {
        let mut dom = VirtualDom::new(single_negotiation_probe);
        dom.rebuild_in_place();
    }

    fn reentrant_acceptance_probe() -> Element {
        let mut registry = ZoneRegistry::<u8>::new();
        let mut callback_registry = registry;
        let mut record = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
        record.accepts = Some(Callback::new(move |_| {
            callback_registry.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
            true
        }));
        registry.register(record);

        let acceptable = registry.acceptable_query(&DropQuery::new(7));
        assert_eq!(acceptable.len(), 1);
        assert!(
            registry.contains(ZoneId::new(2)),
            "acceptance callbacks must be able to mutate the registry"
        );
        rsx! {}
    }

    #[test]
    fn acceptance_callbacks_run_without_a_registry_borrow() {
        let mut dom = VirtualDom::new(reentrant_acceptance_probe);
        dom.rebuild_in_place();
    }

    fn query_policy_pipeline_probe() -> Element {
        let mut registry = ZoneRegistry::<u8>::new();
        let rect = |x: f64| Rect::new(x, 0.0, 20.0, 20.0);
        let open = registry.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
        registry.set_rect_if_present(open, rect(0.0));
        let closed = registry.register_with_policy(
            ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})),
            ZonePolicy {
                allowed_effects: DropEffects::EMPTY,
                ..ZonePolicy::default()
            },
        );
        registry.set_rect_if_present(closed, rect(30.0));
        let picky = registry.register_with_policy(
            ZoneRecord::new(ZoneId::new(3), Callback::new(|_| {})),
            ZonePolicy {
                accepts_query: Some(Callback::new(|query: DropQuery<u8>| query.payload > 5)),
                ..ZonePolicy::default()
            },
        );
        registry.set_rect_if_present(picky, rect(60.0));
        let ids = |zones: Vec<ZoneRecord<u8>>| zones.into_iter().map(|z| z.id).collect::<Vec<_>>();

        assert_eq!(
            ids(registry.acceptable_query(&DropQuery::new(1))),
            [ZoneId::new(1)]
        );
        assert_eq!(
            ids(registry.acceptable_query(&DropQuery::new(9))),
            [ZoneId::new(1), ZoneId::new(3)]
        );
        assert_eq!(
            registry.resolve(&DropQuery::new(9), Point::new(40.0, 10.0), None, 0.0),
            None,
            "a zone allowing no effect is not a target"
        );
        assert_eq!(
            registry.resolve(&DropQuery::new(1), Point::new(70.0, 10.0), None, 0.0),
            None,
            "a query-rejected payload falls through"
        );
        assert_eq!(
            registry.resolve(&DropQuery::new(9), Point::new(70.0, 10.0), None, 0.0),
            Some((ZoneId::new(3), crate::core::DropEffect::Move))
        );
        rsx! {}
    }

    #[test]
    fn query_lookups_share_the_policy_pipeline() {
        let mut dom = VirtualDom::new(query_policy_pipeline_probe);
        dom.rebuild_in_place();
    }

    fn structural_borrow_probe() -> Element {
        let mut registry = ZoneRegistry::<u8>::new();
        let record = |id: u32| ZoneRecord {
            id: ZoneId::new(id),
            parent: None,
            label: None,
            on_drop: Callback::new(|_| {}),
            accepts: None,
            priority: 0,
            mounted: None,
            rect: Some(Rect::new(0.0, 0.0, 10.0, 10.0)),
        };
        registry.register(record(1));

        {
            let entries = registry.entries;
            let _guard = entries.read();
            registry.register(record(2));
        }
        assert!(registry.get(ZoneId::new(2)).is_none());
        assert!(registry
            .current_registration(ZoneId::new(2), "test")
            .is_none());

        {
            let entries = registry.entries;
            let _guard = entries.read();
            registry.unregister(ZoneId::new(1));
        }
        assert!(registry.get(ZoneId::new(1)).is_some());
        assert!(registry
            .current_registration(ZoneId::new(1), "test")
            .is_some());
        rsx! {}
    }

    #[test]
    fn structural_borrow_failures_cannot_split_registry_state() {
        let mut dom = VirtualDom::new(structural_borrow_probe);
        dom.rebuild_in_place();
    }

    fn resolve_skips_unmeasured_acceptance_and_nan_probe() -> Element {
        let calls = Rc::new(Cell::new(0usize));
        let observed = calls.clone();
        let mut registry = ZoneRegistry::<u8>::new();
        let mut unmeasured = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
        unmeasured.accepts = Some(Callback::new(move |_| {
            calls.set(calls.get() + 1);
            true
        }));
        registry.register(unmeasured);

        let measured = registry.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
        registry.set_rect_if_present(measured, Rect::new(0.0, 0.0, 50.0, 50.0));

        assert_eq!(
            registry.resolve(&DropQuery::new(1), Point::new(10.0, 10.0), None, 0.0),
            Some((ZoneId::new(2), crate::core::DropEffect::Move))
        );
        assert_eq!(
            observed.get(),
            0,
            "unmeasured zone's accepts callback must not run during resolve"
        );
        assert_eq!(
            registry.resolve(&DropQuery::new(1), Point::new(f64::NAN, 10.0), None, 100.0),
            None
        );
        rsx! {}
    }

    #[test]
    fn resolve_skips_unmeasured_zones_and_rejects_nan() {
        let mut dom = VirtualDom::new(resolve_skips_unmeasured_acceptance_and_nan_probe);
        dom.rebuild_in_place();
    }

    fn rect_refresh_reentrant_probe() -> Element {
        let mut bus = super::RectRefresh::new();
        let mut inner_bus = bus;
        let ran_1 = Rc::new(Cell::new(0usize));
        let ran_2 = Rc::new(Cell::new(0usize));
        let ran_1_copy = ran_1.clone();
        let ran_2_copy = ran_2.clone();
        let k1 = RefreshThunkId::next();
        let k2 = RefreshThunkId::next();
        let k3 = RefreshThunkId::next();
        bus.register(
            k1,
            Callback::new(move |()| {
                ran_1_copy.set(ran_1_copy.get() + 1);
                inner_bus.unregister(k1);
                inner_bus.unregister(k2);
                inner_bus.register(k3, Callback::new(|()| {}));
            }),
        );
        bus.register(
            k2,
            Callback::new(move |()| {
                ran_2_copy.set(ran_2_copy.get() + 1);
            }),
        );
        bus.refresh_all();
        assert_eq!(ran_1.get(), 1);
        assert_eq!(
            ran_2.get(),
            0,
            "thunk unregistered synchronously by an earlier thunk must be skipped"
        );
        assert_eq!(bus.len(), 1);
        rsx! {}
    }

    #[test]
    fn rect_refresh_allows_reentrant_register_and_unregister() {
        let mut dom = VirtualDom::new(rect_refresh_reentrant_probe);
        dom.rebuild_in_place();
    }

    fn builtin_resolve_geometry_and_sticky_filter_probe() -> Element {
        let far_calls = Rc::new(Cell::new(0usize));
        let far_observed = far_calls.clone();
        let sticky_calls = Rc::new(Cell::new(0usize));
        let sticky_observed = sticky_calls.clone();

        let mut registry = ZoneRegistry::<u8>::new();
        registry.set_release_policy(
            ReleasePolicy::default()
                .with_retention(super::HoverRetention::Sticky)
                .with_recovery_radius(20.0),
        );

        let mut far = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
        far.accepts = Some(Callback::new(move |_| {
            far_calls.set(far_calls.get() + 1);
            true
        }));
        let far_reg = registry.register(far);
        registry.set_rect_if_present(far_reg, Rect::new(500.0, 500.0, 50.0, 50.0));

        let mut base = ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {}));
        base.accepts = Some(Callback::new(move |_| {
            sticky_calls.set(sticky_calls.get() + 1);
            true
        }));
        let base_reg = registry.register(base);
        registry.set_rect_if_present(base_reg, Rect::new(0.0, 0.0, 50.0, 50.0));

        let mut top_reject = ZoneRecord::new(ZoneId::new(3), Callback::new(|_| {}));
        top_reject.accepts = Some(Callback::new(|_| false));
        let top_reg = registry.register(top_reject);
        registry.set_rect_if_present(top_reg, Rect::new(0.0, 0.0, 50.0, 50.0));

        assert_eq!(
            registry.resolve(&DropQuery::new(1), Point::new(25.0, 25.0), None, 0.0),
            Some((ZoneId::new(2), crate::core::DropEffect::Move)),
            "rejecting top-ranked zone must fall through to lower-ranked hit"
        );
        assert_eq!(
            far_observed.get(),
            0,
            "geometrically missed zone's accepts callback must not run"
        );

        sticky_observed.set(0);
        assert_eq!(
            registry.resolve_hover(
                &DropQuery::new(1),
                Point::new(200.0, 200.0),
                None,
                Some(ZoneId::new(2)),
            ),
            None
        );
        assert_eq!(
            sticky_observed.get(),
            0,
            "sticky fallback outside recovery radius must skip accepts callback"
        );
        assert_eq!(
            registry.resolve_hover(
                &DropQuery::new(1),
                Point::new(60.0, 25.0),
                None,
                Some(ZoneId::new(2)),
            ),
            Some((ZoneId::new(2), crate::core::DropEffect::Move))
        );
        assert_eq!(sticky_observed.get(), 1);
        rsx! {}
    }

    #[test]
    fn builtin_resolve_and_sticky_hover_filter_geometry_before_callbacks() {
        let mut dom = VirtualDom::new(builtin_resolve_geometry_and_sticky_filter_probe);
        dom.rebuild_in_place();
    }

    #[test]
    fn priority_and_first_match_fallthrough_and_rejected_under() {
        let mut dom = VirtualDom::new(|| {
            let mut registry = ZoneRegistry::<u8>::new();

            // Priority test: dock (priority 10, earlier) beats canvas (priority 0, later).
            let mut dock = ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {}));
            dock.priority = 10;
            let dock_reg = registry.register(dock);
            registry.set_rect_if_present(dock_reg, Rect::new(0.0, 0.0, 100.0, 100.0));

            let canvas = ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {}));
            let canvas_reg = registry.register(canvas);
            registry.set_rect_if_present(canvas_reg, Rect::new(0.0, 0.0, 500.0, 500.0));

            assert_eq!(
                registry.hit_test(Point::new(50.0, 50.0)),
                Some(ZoneId::new(1))
            );
            assert_eq!(
                registry.resolve(&DropQuery::new(1), Point::new(50.0, 50.0), None, 0.0),
                Some((ZoneId::new(1), crate::core::DropEffect::Move))
            );

            // Sync priority lower than canvas -> later canvas now wins.
            registry.sync_priority(dock_reg, -1);
            assert_eq!(
                registry.hit_test(Point::new(50.0, 50.0)),
                Some(ZoneId::new(2))
            );
            assert_eq!(
                registry.resolve(&DropQuery::new(1), Point::new(50.0, 50.0), None, 0.0),
                Some((ZoneId::new(2), crate::core::DropEffect::Move))
            );

            // FirstMatch fallback when strategy 1 hits a rejecting zone -> falls through to strategy 2!
            let mut fm_registry = ZoneRegistry::<u8>::new();
            fm_registry.set_release_policy(ReleasePolicy::first_match([
                super::CollisionStrategy::PointerWithin,
                super::CollisionStrategy::RectIntersection,
            ]));

            let reject_calls = Rc::new(Cell::new(0usize));
            let reject_observed = reject_calls.clone();
            let mut pointer_reject = ZoneRecord::new(ZoneId::new(10), Callback::new(|_| {}));
            pointer_reject.accepts = Some(Callback::new(move |_| {
                reject_calls.set(reject_calls.get() + 1);
                false
            }));
            let r10 = fm_registry.register(pointer_reject);
            fm_registry.set_rect_if_present(r10, Rect::new(0.0, 0.0, 50.0, 50.0));

            let accept_zone = ZoneRecord::new(ZoneId::new(20), Callback::new(|_| {}));
            let r20 = fm_registry.register(accept_zone);
            fm_registry.set_rect_if_present(r20, Rect::new(60.0, 0.0, 50.0, 50.0));

            let far_calls = Rc::new(Cell::new(0usize));
            let far_observed = far_calls.clone();
            let mut far_zone = ZoneRecord::new(ZoneId::new(30), Callback::new(|_| {}));
            far_zone.accepts = Some(Callback::new(move |_| {
                far_calls.set(far_calls.get() + 1);
                false
            }));
            let r30 = fm_registry.register(far_zone);
            fm_registry.set_rect_if_present(r30, Rect::new(400.0, 400.0, 50.0, 50.0));

            // Pointer is inside zone 10 (which rejects), active_rect overlaps zone 20 (which accepts).
            let active_rect = Some(Rect::new(20.0, 10.0, 60.0, 30.0));
            let (hit, rejected) = fm_registry.resolve_hover_and_rejected(
                &DropQuery::new(1),
                Point::new(25.0, 25.0),
                active_rect,
                None,
            );
            assert_eq!(hit, Some((ZoneId::new(20), crate::core::DropEffect::Move)));
            assert_eq!(rejected, vec![ZoneId::new(10)]);
            assert_eq!(
                reject_observed.get(),
                1,
                "FirstMatch + rejected_under must evaluate rejecting zone once"
            );
            assert_eq!(
                far_observed.get(),
                0,
                "rejected_under must never invoke callbacks on distant zones"
            );
            assert_eq!(
                fm_registry.rejected_under(&DropQuery::new(1), Point::new(25.0, 25.0)),
                vec![ZoneId::new(10)]
            );
            assert_eq!(far_observed.get(), 0);

            // FirstMatch with recovery_radius > 0: strategy 2 exact hit beats strategy 1 recovery,
            // and rejecting exact hits are cached across exact and recovery passes.
            let mut exact_vs_rec = ZoneRegistry::<u8>::new();
            exact_vs_rec.set_release_policy(ReleasePolicy::first_match([
                super::CollisionStrategy::PointerWithin,
                super::CollisionStrategy::RectIntersection,
            ]));
            let r_a = exact_vs_rec.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
            exact_vs_rec.set_rect_if_present(r_a, Rect::new(0.0, 0.0, 100.0, 100.0));
            let r_b = exact_vs_rec.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
            exact_vs_rec.set_rect_if_present(r_b, Rect::new(120.0, 0.0, 100.0, 100.0));
            let active = Some(Rect::new(103.0, 30.0, 40.0, 40.0));
            assert_eq!(
                exact_vs_rec.resolve(&DropQuery::new(1), Point::new(108.0, 50.0), active, 48.0),
                Some((ZoneId::new(2), crate::core::DropEffect::Move)),
                "exact RectIntersection hit must beat PointerWithin recovery"
            );

            // When strategy 2's exact hit rejects, fall back to strategy 1 recovery and evaluate B once.
            let b_calls = Rc::new(Cell::new(0usize));
            let b_observed = b_calls.clone();
            let mut rej_b = ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {}));
            rej_b.accepts = Some(Callback::new(move |_| {
                b_calls.set(b_calls.get() + 1);
                false
            }));
            let r_b2 = exact_vs_rec.register(rej_b);
            exact_vs_rec.set_rect_if_present(r_b2, Rect::new(120.0, 0.0, 100.0, 100.0));
            assert_eq!(
                exact_vs_rec.resolve(&DropQuery::new(1), Point::new(108.0, 50.0), active, 48.0),
                Some((ZoneId::new(1), crate::core::DropEffect::Move)),
                "rejected strategy-2 exact hit must fall back to strategy-1 recovery"
            );
            assert_eq!(
                b_observed.get(),
                1,
                "rejected zone must only be evaluated once across exact and recovery passes"
            );
            rsx! {}
        });
        dom.rebuild_in_place();
    }

    #[test]
    fn warn_if_unmounted_trips_once_only_when_zones_have_no_handles_or_rects() {
        let mut dom = VirtualDom::new(|| {
            let mut registry = ZoneRegistry::<u8>::new();
            // Empty registry never warns.
            registry.warn_if_unmounted("started");
            assert!(!*registry.warned_unmounted.read());

            // Measured zone never warns.
            let reg1 = registry.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
            registry.set_rect_if_present(reg1, Rect::new(0.0, 0.0, 20.0, 20.0));
            registry.warn_if_unmounted("started");
            assert!(!*registry.warned_unmounted.read());

            // Unmeasured registry with at least one zone warns once and latches.
            let mut unmeasured = ZoneRegistry::<u8>::new();
            unmeasured.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
            unmeasured.warn_if_unmounted("started");
            assert!(*unmeasured.warned_unmounted.read());
            unmeasured.warn_if_unmounted("cancelled with NoTarget");
            assert!(*unmeasured.warned_unmounted.read());
            rsx! {}
        });
        dom.rebuild_in_place();
    }
}
