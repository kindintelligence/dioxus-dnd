//! Mounted drop zone registry for pointer hit-testing against cached rects and
//! spatial keyboard navigation.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::html::MountedData;
use dioxus::prelude::*;

use super::collision::{
    point_rect_distance, rank_collisions, score_builtin_candidate, CollisionDetector,
    CollisionRequest, HoverRetention, ReleasePolicy, ZoneCandidate,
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
    order: usize,
    score: f64,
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
        }
    }

    /// Current collision and release policy.
    #[must_use]
    pub fn release_policy(&self) -> ReleasePolicy<T> {
        self.release
            .try_peek()
            .map(|policy| *policy)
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

    /// Last record in registry order containing `point` (client coordinates),
    /// using cached rects - call [`Self::refresh_rects`] when a drag starts.
    /// This only approximates DOM paint order; CSS stacking and portals are
    /// not inspected. Replacing a same-id record retains its existing slot.
    #[must_use]
    pub fn hit_test(&self, point: Point) -> Option<ZoneId> {
        self.entries
            .try_peek()
            .ok()?
            .iter()
            .rev()
            .find(|e| e.record.cached_rect().is_some_and(|r| r.contains(point)))
            .map(|e| e.record.id)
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
            CollisionDetector::BuiltIn(strategy) => {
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
                            let score = score_builtin_candidate(
                                strategy,
                                point,
                                active_rect,
                                rect,
                                max_distance,
                            )?;
                            Some(BuiltInCandidate {
                                id: zone.record.id,
                                order,
                                score,
                                effect,
                                accepts: zone.record.accepts,
                                accepts_query: zone.policy.accepts_query,
                            })
                        })
                        .collect()
                };
                if candidates.len() > 1 {
                    candidates.sort_by(|a, b| {
                        a.score
                            .total_cmp(&b.score)
                            // Later registration wins exact ties.
                            .then_with(|| b.order.cmp(&a.order))
                    });
                }
                for candidate in candidates {
                    if accepts_drop_query(candidate.accepts, candidate.accepts_query, query) {
                        return Some((candidate.id, candidate.effect));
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
                                zone: ZoneCandidate::new(zone.record.id, rect, order),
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
                    if accepts_drop_query(candidate.accepts, candidate.accepts_query, query) {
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
        if let Some(hit) = self.resolve(query, point, active_rect, 0.0) {
            return Some(hit);
        }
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
        accepts_drop_query(accepts, accepts_q, query).then_some((current, effect))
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
        let registry = ZoneRegistry {
            entries,
            mount_revision,
            dir,
            release,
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
        let record = ZoneRecord::new(ZoneId(1), Callback::new(|_| {}));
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
            Some((ZoneId(1), crate::core::DropEffect::Move))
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
        let mut record = ZoneRecord::new(ZoneId(1), Callback::new(|_| {}));
        record.accepts = Some(Callback::new(move |_| {
            callback_registry.register(ZoneRecord::new(ZoneId(2), Callback::new(|_| {})));
            true
        }));
        registry.register(record);

        let acceptable = registry.acceptable_query(&DropQuery::new(7));
        assert_eq!(acceptable.len(), 1);
        assert!(
            registry.contains(ZoneId(2)),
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
        let open = registry.register(ZoneRecord::new(ZoneId(1), Callback::new(|_| {})));
        registry.set_rect_if_present(open, rect(0.0));
        let closed = registry.register_with_policy(
            ZoneRecord::new(ZoneId(2), Callback::new(|_| {})),
            ZonePolicy {
                allowed_effects: DropEffects::EMPTY,
                ..ZonePolicy::default()
            },
        );
        registry.set_rect_if_present(closed, rect(30.0));
        let picky = registry.register_with_policy(
            ZoneRecord::new(ZoneId(3), Callback::new(|_| {})),
            ZonePolicy {
                accepts_query: Some(Callback::new(|query: DropQuery<u8>| query.payload > 5)),
                ..ZonePolicy::default()
            },
        );
        registry.set_rect_if_present(picky, rect(60.0));
        let ids = |zones: Vec<ZoneRecord<u8>>| zones.into_iter().map(|z| z.id).collect::<Vec<_>>();

        assert_eq!(
            ids(registry.acceptable_query(&DropQuery::new(1))),
            [ZoneId(1)]
        );
        assert_eq!(
            ids(registry.acceptable_query(&DropQuery::new(9))),
            [ZoneId(1), ZoneId(3)]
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
            Some((ZoneId(3), crate::core::DropEffect::Move))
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
        let record = |id: u64| ZoneRecord {
            id: ZoneId(id),
            parent: None,
            label: None,
            on_drop: Callback::new(|_| {}),
            accepts: None,
            mounted: None,
            rect: Some(Rect::new(0.0, 0.0, 10.0, 10.0)),
        };
        registry.register(record(1));

        {
            let entries = registry.entries;
            let _guard = entries.read();
            registry.register(record(2));
        }
        assert!(registry.get(ZoneId(2)).is_none());
        assert!(registry.current_registration(ZoneId(2), "test").is_none());

        {
            let entries = registry.entries;
            let _guard = entries.read();
            registry.unregister(ZoneId(1));
        }
        assert!(registry.get(ZoneId(1)).is_some());
        assert!(registry.current_registration(ZoneId(1), "test").is_some());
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
        let mut unmeasured = ZoneRecord::new(ZoneId(1), Callback::new(|_| {}));
        unmeasured.accepts = Some(Callback::new(move |_| {
            calls.set(calls.get() + 1);
            true
        }));
        registry.register(unmeasured);

        let measured = registry.register(ZoneRecord::new(ZoneId(2), Callback::new(|_| {})));
        registry.set_rect_if_present(measured, Rect::new(0.0, 0.0, 50.0, 50.0));

        assert_eq!(
            registry.resolve(&DropQuery::new(1), Point::new(10.0, 10.0), None, 0.0),
            Some((ZoneId(2), crate::core::DropEffect::Move))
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

        let mut far = ZoneRecord::new(ZoneId(1), Callback::new(|_| {}));
        far.accepts = Some(Callback::new(move |_| {
            far_calls.set(far_calls.get() + 1);
            true
        }));
        let far_reg = registry.register(far);
        registry.set_rect_if_present(far_reg, Rect::new(500.0, 500.0, 50.0, 50.0));

        let mut base = ZoneRecord::new(ZoneId(2), Callback::new(|_| {}));
        base.accepts = Some(Callback::new(move |_| {
            sticky_calls.set(sticky_calls.get() + 1);
            true
        }));
        let base_reg = registry.register(base);
        registry.set_rect_if_present(base_reg, Rect::new(0.0, 0.0, 50.0, 50.0));

        let mut top_reject = ZoneRecord::new(ZoneId(3), Callback::new(|_| {}));
        top_reject.accepts = Some(Callback::new(|_| false));
        let top_reg = registry.register(top_reject);
        registry.set_rect_if_present(top_reg, Rect::new(0.0, 0.0, 50.0, 50.0));

        assert_eq!(
            registry.resolve(&DropQuery::new(1), Point::new(25.0, 25.0), None, 0.0),
            Some((ZoneId(2), crate::core::DropEffect::Move)),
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
                Some(ZoneId(2)),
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
                Some(ZoneId(2)),
            ),
            Some((ZoneId(2), crate::core::DropEffect::Move))
        );
        assert_eq!(sticky_observed.get(), 1);
        rsx! {}
    }

    #[test]
    fn builtin_resolve_and_sticky_hover_filter_geometry_before_callbacks() {
        let mut dom = VirtualDom::new(builtin_resolve_geometry_and_sticky_filter_probe);
        dom.rebuild_in_place();
    }
}
