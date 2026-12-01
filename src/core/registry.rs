//! Mounted drop zone registry for pointer hit-testing against cached rects and
//! spatial keyboard navigation.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::AtomicU64;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use super::collision::{
    point_rect_distance_within, rank_collisions, sanitize_non_negative,
    score_builtin_candidate_prepared, ActiveRectState, BuiltInRankKey, Collision,
    CollisionDetector, CollisionRequest, CollisionStrategy, HoverRetention, ReleasePolicy,
    ZoneCandidate,
};
use super::effects::{DropEffects, DropQuery};
use super::types::{
    next_auto_id, Direction, DropEffect, DropOutcome, EdgeSet, Point, Rect, Step, ZoneId,
};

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

fn trace_registry_failure(
    operation: &'static str,
    storage: &'static str,
    zone: Option<ZoneId>,
    generation: Option<ZoneGeneration>,
    error: &impl fmt::Display,
) {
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

/// Memoizes acceptance callback outcomes within a single hit-test so a zone is
/// evaluated at most once across strategies, sticky retention, and rejection passes.
enum AcceptanceCache {
    Small(Vec<(ZoneId, bool)>),
    Large(HashMap<ZoneId, bool>),
}

impl Default for AcceptanceCache {
    fn default() -> Self {
        Self::Small(Vec::new())
    }
}

impl AcceptanceCache {
    const SPILL_THRESHOLD: usize = 8;

    fn get(&self, zone: ZoneId) -> Option<bool> {
        match self {
            Self::Small(list) => list.iter().find_map(|&(id, ok)| (id == zone).then_some(ok)),
            Self::Large(map) => map.get(&zone).copied(),
        }
    }

    fn insert(&mut self, zone: ZoneId, accepted: bool) {
        match self {
            Self::Small(list) => {
                if let Some(entry) = list.iter_mut().find(|(id, _)| *id == zone) {
                    entry.1 = accepted;
                    return;
                }
                if list.len() >= Self::SPILL_THRESHOLD {
                    let mut map = HashMap::with_capacity(list.len() + 1);
                    for &(id, ok) in list.iter() {
                        map.insert(id, ok);
                    }
                    map.insert(zone, accepted);
                    *self = Self::Large(map);
                } else {
                    list.push((zone, accepted));
                }
            }
            Self::Large(map) => {
                map.insert(zone, accepted);
            }
        }
    }
}

enum QuerySource<'a, T, F> {
    Borrowed(&'a DropQuery<T>),
    Lazy {
        proposed: DropEffect,
        make_query: F,
        cached: Option<Option<DropQuery<T>>>,
    },
}

impl<T: Clone + 'static, F: FnMut() -> Option<DropQuery<T>>> QuerySource<'_, T, F> {
    fn proposed(&self) -> DropEffect {
        match self {
            Self::Borrowed(query) => query.proposed_effect,
            Self::Lazy { proposed, .. } => *proposed,
        }
    }

    fn get(&mut self) -> Option<&DropQuery<T>> {
        match self {
            Self::Borrowed(query) => Some(*query),
            Self::Lazy {
                make_query, cached, ..
            } => {
                if cached.is_none() {
                    *cached = Some((make_query)());
                }
                cached.as_ref().and_then(Option::as_ref)
            }
        }
    }

    fn accepts(
        &mut self,
        accepts: Option<Callback<T, bool>>,
        accepts_query: Option<Callback<DropQuery<T>, bool>>,
    ) -> bool {
        if accepts.is_none() && accepts_query.is_none() {
            return true;
        }
        let Some(query) = self.get() else {
            return false;
        };
        accepts_drop_query(accepts, accepts_query, query)
    }
}

enum SmallStrategies {
    Inline {
        buf: [CollisionStrategy; 4],
        len: usize,
    },
    Heap(Vec<CollisionStrategy>),
}

impl SmallStrategies {
    fn from_slice(src: &[CollisionStrategy]) -> Self {
        if src.len() <= 4 {
            let mut buf = [CollisionStrategy::PointerWithin; 4];
            buf[..src.len()].copy_from_slice(src);
            Self::Inline {
                buf,
                len: src.len(),
            }
        } else {
            Self::Heap(src.to_vec())
        }
    }

    fn as_slice(&self) -> &[CollisionStrategy] {
        match self {
            Self::Inline { buf, len } => &buf[..*len],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

enum DetectorSnapshot<T: 'static> {
    BuiltIn(CollisionStrategy),
    FirstMatch(SmallStrategies),
    Fn(fn(CollisionRequest<T>) -> Vec<Collision>),
    Custom(Callback<CollisionRequest<T>, Vec<Collision>>),
}

struct PolicySnapshot<T: 'static> {
    detector: DetectorSnapshot<T>,
    recovery_radius: f64,
    retention: HoverRetention,
}

enum ContainingZone<T: Clone + 'static> {
    EffectRejected(ZoneId),
    Conditional {
        id: ZoneId,
        priority: i32,
        order: usize,
        effect: DropEffect,
        accepts: Option<Callback<T, bool>>,
        accepts_query: Option<Callback<DropQuery<T>, bool>>,
    },
}

impl<T: Clone + 'static> Copy for ContainingZone<T> {}
impl<T: Clone + 'static> Clone for ContainingZone<T> {
    fn clone(&self) -> Self {
        *self
    }
}

struct SmallContaining<T: Clone + 'static> {
    inline: [Option<ContainingZone<T>>; 4],
    inline_len: usize,
    overflow: Vec<ContainingZone<T>>,
}

impl<T: Clone + 'static> SmallContaining<T> {
    const fn new() -> Self {
        Self {
            inline: [None; 4],
            inline_len: 0,
            overflow: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.inline_len == 0
    }

    fn push(&mut self, item: ContainingZone<T>) {
        if self.inline_len < self.inline.len() {
            self.inline[self.inline_len] = Some(item);
            self.inline_len += 1;
        } else {
            self.overflow.push(item);
        }
    }

    fn for_each(self, mut f: impl FnMut(ContainingZone<T>)) {
        for item in self.inline[..self.inline_len].iter().copied().flatten() {
            f(item);
        }
        for item in self.overflow {
            f(item);
        }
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
            entries: Signal::new(ZoneStorage::default()),
            mount_revision: Signal::new(MountRevision::default()),
            dir: Signal::new(Direction::default()),
            release: Signal::new(ReleasePolicy::default()),
            warned_unmounted: CopyValue::new(false),
        }
    }

    fn peek_policy(&self) -> PolicySnapshot<T> {
        self.release
            .try_peek()
            .map(|policy| PolicySnapshot {
                detector: match &policy.collision {
                    CollisionDetector::BuiltIn(strategy) => DetectorSnapshot::BuiltIn(*strategy),
                    CollisionDetector::FirstMatch(strategies) => {
                        DetectorSnapshot::FirstMatch(SmallStrategies::from_slice(strategies))
                    }
                    CollisionDetector::Fn(func) => DetectorSnapshot::Fn(*func),
                    CollisionDetector::Custom(callback) => DetectorSnapshot::Custom(*callback),
                },
                recovery_radius: sanitize_non_negative(policy.recovery_radius),
                retention: policy.retention,
            })
            .unwrap_or(PolicySnapshot {
                detector: DetectorSnapshot::BuiltIn(CollisionStrategy::PointerWithin),
                recovery_radius: sanitize_non_negative(
                    ReleasePolicy::<T>::default().recovery_radius,
                ),
                retention: HoverRetention::Exact,
            })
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
        if self.warned_unmounted.try_read().is_ok_and(|warned| *warned) {
            return;
        }
        let zone_count = {
            let Ok(storage) = self.entries.try_peek() else {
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
        if let Ok(mut slot) = warned.try_write() {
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
        let unchanged = self.entries.try_peek().is_ok_and(|storage| {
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
            .ok()?
            .get(id)
            .map(|e| e.record.clone())
    }

    /// The zone's cached client rect, read without subscribing. Returns
    /// `None` when unmeasured, unknown, or the provider is already gone.
    #[must_use]
    pub fn cached_rect(&self, id: ZoneId) -> Option<Rect> {
        self.entries
            .try_peek()
            .ok()?
            .get(id)
            .and_then(|e| e.record.cached_rect())
    }

    /// The zone's mounted element, read without subscribing. Returns `None`
    /// before mount, for an unknown zone, or after provider teardown.
    #[must_use]
    pub fn mounted_handle(&self, id: ZoneId) -> Option<Rc<MountedData>> {
        self.entries
            .try_peek()
            .ok()?
            .get(id)
            .and_then(|e| e.record.mounted_handle())
    }

    /// Every registered zone in registration order. Subscribes to registry
    /// changes (unlike the peeking id lookups).
    #[must_use]
    pub fn records(&self) -> Vec<ZoneRecord<T>> {
        self.entries
            .try_read()
            .map(|storage| storage.iter().map(|e| e.record.clone()).collect())
            .unwrap_or_default()
    }

    /// Clone entries before invoking user callbacks so signal read guards are
    /// not held across reentrant mutations.
    fn snapshot(&self) -> Vec<ZoneEntry<T>> {
        self.entries
            .try_peek()
            .map(|storage| storage.entries.clone())
            .unwrap_or_default()
    }

    /// Whether `id` is registered in this registry (needed before following a
    /// `parent` id, which can belong to another payload type's registry).
    #[must_use]
    pub fn contains(&self, id: ZoneId) -> bool {
        self.entries
            .try_peek()
            .is_ok_and(|storage| storage.get(id).is_some())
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
        let entry = self.entries.try_peek().ok()?.get(id).cloned()?;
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
        self.entries.try_peek().ok()?.get(id)?.record.parent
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

    fn resolve_builtin_strategy<F: FnMut() -> Option<DropQuery<T>>>(
        &self,
        strategy: CollisionStrategy,
        query: &mut QuerySource<'_, T, F>,
        point: Point,
        active_rect: Option<Rect>,
        max_distance: f64,
        mut evaluated: Option<&mut AcceptanceCache>,
    ) -> Option<ZoneHit> {
        let proposed = query.proposed();
        let pointer_finite = point.is_finite();
        let active_state = ActiveRectState::from_option(active_rect);
        if !pointer_finite
            && (strategy == CollisionStrategy::PointerWithin
                || !matches!(active_state, ActiveRectState::Finite(_)))
        {
            return None;
        }
        // Drop peek guard before user callbacks so reentrant registry mutations cannot panic.
        let (mut candidates, best_unconditional) = {
            let Ok(storage) = self.entries.try_peek() else {
                return None;
            };
            let mut candidates: Vec<BuiltInCandidate<T>> = Vec::new();
            let mut best_unconditional: Option<BuiltInCandidate<T>> = None;
            for (order, zone) in storage.iter().enumerate() {
                let Some(rect) = zone.record.cached_rect() else {
                    continue;
                };
                let Some(effect) = zone.policy.allowed_effects.negotiate(proposed) else {
                    continue;
                };
                let Some(hit) = score_builtin_candidate_prepared(
                    strategy,
                    point,
                    pointer_finite,
                    active_state,
                    rect,
                    max_distance,
                ) else {
                    continue;
                };
                let rank = BuiltInRankKey {
                    precision: hit.precision,
                    priority: zone.record.priority,
                    score: hit.score,
                    order,
                };
                if best_unconditional.is_some_and(|best| rank.cmp_rank(best.rank).is_gt()) {
                    continue;
                }
                let candidate = BuiltInCandidate {
                    id: zone.record.id,
                    rank,
                    effect,
                    accepts: zone.record.accepts,
                    accepts_query: zone.policy.accepts_query,
                };
                if candidate.accepts.is_none() && candidate.accepts_query.is_none() {
                    best_unconditional = Some(candidate);
                } else {
                    candidates.push(candidate);
                }
            }
            (candidates, best_unconditional)
        };
        if let Some(best) = best_unconditional {
            candidates.retain(|c| c.rank.cmp_rank(best.rank).is_lt());
            if candidates.is_empty() {
                return Some(ZoneHit {
                    zone: best.id,
                    effect: best.effect,
                });
            }
            candidates.push(best);
        }
        if candidates.len() > 1 {
            candidates.sort_by(|a, b| a.rank.cmp_rank(b.rank));
        }
        for candidate in candidates {
            if candidate.accepts.is_none() && candidate.accepts_query.is_none() {
                return Some(ZoneHit {
                    zone: candidate.id,
                    effect: candidate.effect,
                });
            }
            if let Some(seen) = evaluated
                .as_deref()
                .and_then(|cache| cache.get(candidate.id))
            {
                if seen {
                    return Some(ZoneHit {
                        zone: candidate.id,
                        effect: candidate.effect,
                    });
                }
                continue;
            }
            let accepted = query.accepts(candidate.accepts, candidate.accepts_query);
            if let Some(cache) = evaluated.as_deref_mut() {
                cache.insert(candidate.id, accepted);
            }
            if accepted {
                return Some(ZoneHit {
                    zone: candidate.id,
                    effect: candidate.effect,
                });
            }
        }
        None
    }

    fn resolve_with_policy<F: FnMut() -> Option<DropQuery<T>>>(
        &self,
        detector: DetectorSnapshot<T>,
        query: &mut QuerySource<'_, T, F>,
        point: Point,
        active_rect: Option<Rect>,
        max_distance: f64,
        mut evaluated: Option<&mut AcceptanceCache>,
    ) -> Option<ZoneHit> {
        let proposed = query.proposed();
        if proposed == DropEffect::None {
            return None;
        }
        let max_distance = sanitize_non_negative(max_distance);
        match detector {
            DetectorSnapshot::BuiltIn(strategy) => self.resolve_builtin_strategy(
                strategy,
                query,
                point,
                active_rect,
                max_distance,
                evaluated,
            ),
            DetectorSnapshot::FirstMatch(strategies) => {
                let mut local_cache = AcceptanceCache::default();
                let cache = match evaluated.as_deref_mut() {
                    Some(cache) => cache,
                    None => &mut local_cache,
                };
                // Pass 1: exact hits in declared order so an exact later strategy beats recovery.
                for &strategy in strategies.as_slice() {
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
                if max_distance == 0.0 {
                    return None;
                }
                // Pass 2 (recovery): try proximity strategies in declared order before
                // containment fallbacks so `FirstMatch([PointerWithin, ClosestCorners])`
                // honors its proximity strategy during near-miss recovery.
                for &strategy in strategies.as_slice().iter().filter(|s| s.is_proximity()) {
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
                for &strategy in strategies.as_slice().iter().filter(|s| !s.is_proximity()) {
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
            DetectorSnapshot::Fn(func) => self.resolve_custom_detector(
                CollisionDetector::Fn(func),
                query,
                point,
                active_rect,
                max_distance,
                evaluated,
            ),
            DetectorSnapshot::Custom(callback) => self.resolve_custom_detector(
                CollisionDetector::Custom(callback),
                query,
                point,
                active_rect,
                max_distance,
                evaluated,
            ),
        }
    }

    fn resolve_custom_detector<F: FnMut() -> Option<DropQuery<T>>>(
        &self,
        detector: CollisionDetector<T>,
        query: &mut QuerySource<'_, T, F>,
        point: Point,
        active_rect: Option<Rect>,
        max_distance: f64,
        mut evaluated: Option<&mut AcceptanceCache>,
    ) -> Option<ZoneHit> {
        let proposed = query.proposed();
        let raw: Vec<CustomCandidate<T>> = {
            let Ok(storage) = self.entries.try_peek() else {
                return None;
            };
            storage
                .iter()
                .enumerate()
                .filter_map(|(order, zone)| {
                    let rect = zone.record.cached_rect()?;
                    let effect = zone.policy.allowed_effects.negotiate(proposed)?;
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
            let ok = query.accepts(candidate.accepts, candidate.accepts_query);
            if let Some(cache) = evaluated.as_deref_mut() {
                cache.insert(candidate.zone.id, ok);
            }
            if ok {
                accepted.push((candidate.zone, candidate.effect));
                candidates.push(candidate.zone);
            }
        }
        let payload = query.get()?.payload.clone();
        let ranked = rank_collisions(
            detector,
            CollisionRequest {
                pointer: point,
                active_rect,
                payload,
                candidates,
                max_distance,
            },
        );
        for collision in ranked {
            if let Some((candidate, effect)) = accepted
                .iter()
                .find(|(candidate, _)| candidate.id == collision.zone)
            {
                return Some(ZoneHit {
                    zone: candidate.id,
                    effect: *effect,
                });
            }
        }
        None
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
        let policy = self.peek_policy();
        let mut source = QuerySource::<T, fn() -> Option<DropQuery<T>>>::Borrowed(query);
        self.resolve_with_policy(
            policy.detector,
            &mut source,
            point,
            active_rect,
            max_distance,
            None,
        )
        .map(|hit| (hit.zone, hit.effect))
    }

    /// Zones whose cached rect contains `point` that reject `query` (by
    /// `accepts`, `accepts_query`, `allowed_effects`, or `DropEffect::None`).
    /// Never invokes callbacks on zones whose cached rect does not contain `point`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn rejected_under(&self, query: &DropQuery<T>, point: Point) -> Vec<ZoneId> {
        let mut source = QuerySource::<T, fn() -> Option<DropQuery<T>>>::Borrowed(query);
        let cache = AcceptanceCache::default();
        self.rejected_under_with_cache(&mut source, point, &cache)
    }

    fn all_containing(&self, point: Point) -> Vec<ZoneId> {
        if !point.is_finite() {
            return Vec::new();
        }
        self.entries
            .try_peek()
            .map(|storage| {
                storage
                    .iter()
                    .filter_map(|zone| {
                        let rect = zone.record.cached_rect()?;
                        (rect.is_finite() && rect.contains(point)).then_some(zone.record.id)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn rejected_under_with_cache<F: FnMut() -> Option<DropQuery<T>>>(
        &self,
        query: &mut QuerySource<'_, T, F>,
        point: Point,
        evaluated: &AcceptanceCache,
    ) -> Vec<ZoneId> {
        if !point.is_finite() {
            return Vec::new();
        }
        let proposed = query.proposed();
        // Snapshot only zones containing `point` and drop peek guard before callbacks.
        let containing: Vec<RejectCheckCandidate<T>> = {
            let Ok(storage) = self.entries.try_peek() else {
                return Vec::new();
            };
            storage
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
            if let Some(accepted) = evaluated.get(candidate.id) {
                if !accepted {
                    rejected.push(candidate.id);
                }
                continue;
            }
            if proposed == DropEffect::None
                || candidate.allowed_effects.negotiate(proposed).is_none()
            {
                rejected.push(candidate.id);
                continue;
            }
            if !query.accepts(candidate.accepts, candidate.accepts_query) {
                rejected.push(candidate.id);
            }
        }
        rejected
    }

    /// Fused single-pass hot path for `BuiltIn(PointerWithin)` live hover
    /// (`max_distance == 0.0`): avoids scanning the registry twice, keeps up to
    /// 4 overlapping conditional zones on the stack, and never invokes
    /// `make_query` when all containing zones are unconditional.
    fn resolve_pointer_within_hover_and_rejected<F: FnMut() -> Option<DropQuery<T>>>(
        &self,
        query: &mut QuerySource<'_, T, F>,
        point: Point,
        current: Option<ZoneId>,
        retention: HoverRetention,
        recovery_radius: f64,
    ) -> HoverResolution {
        if !point.is_finite() {
            return HoverResolution::default();
        }
        let proposed = query.proposed();
        let mut best_unconditional: Option<(ZoneId, DropEffect, (i32, usize))> = None;
        let mut containing = SmallContaining::<T>::new();
        {
            let Ok(storage) = self.entries.try_peek() else {
                return HoverResolution::default();
            };
            for (order, zone) in storage.iter().enumerate() {
                let Some(rect) = zone.record.cached_rect() else {
                    continue;
                };
                if !rect.is_finite() || !rect.contains(point) {
                    continue;
                }
                match zone.policy.allowed_effects.negotiate(proposed) {
                    None => containing.push(ContainingZone::EffectRejected(zone.record.id)),
                    Some(effect)
                        if zone.record.accepts.is_none() && zone.policy.accepts_query.is_none() =>
                    {
                        let rank = (zone.record.priority, order);
                        if best_unconditional.is_none_or(|(_, _, best_rank)| rank > best_rank) {
                            best_unconditional = Some((zone.record.id, effect, rank));
                        }
                    }
                    Some(effect) => containing.push(ContainingZone::Conditional {
                        id: zone.record.id,
                        priority: zone.record.priority,
                        order,
                        effect,
                        accepts: zone.record.accepts,
                        accepts_query: zone.policy.accepts_query,
                    }),
                }
            }
        }

        if containing.is_empty() {
            if let Some((zone, effect, _)) = best_unconditional {
                return HoverResolution {
                    hit: Some(ZoneHit { zone, effect }),
                    rejected: Vec::new(),
                };
            }
            let hit = if retention == HoverRetention::Sticky {
                self.resolve_sticky_hover_with(query, point, current, recovery_radius, None)
            } else {
                None
            };
            return HoverResolution {
                hit,
                rejected: Vec::new(),
            };
        }

        let mut best_hit = best_unconditional;
        let mut rejected = Vec::new();
        let mut current_rejected = false;
        containing.for_each(|item| match item {
            ContainingZone::EffectRejected(id) => {
                rejected.push(id);
                if current == Some(id) {
                    current_rejected = true;
                }
            }
            ContainingZone::Conditional {
                id,
                priority,
                order,
                effect,
                accepts,
                accepts_query,
            } => {
                if query.accepts(accepts, accepts_query) {
                    let rank = (priority, order);
                    if best_hit.is_none_or(|(_, _, best_rank)| rank > best_rank) {
                        best_hit = Some((id, effect, rank));
                    }
                } else {
                    rejected.push(id);
                    if current == Some(id) {
                        current_rejected = true;
                    }
                }
            }
        });

        let hit = match best_hit {
            Some((zone, effect, _)) => Some(ZoneHit { zone, effect }),
            None if retention == HoverRetention::Sticky && !current_rejected => {
                self.resolve_sticky_hover_with(query, point, current, recovery_radius, None)
            }
            None => None,
        };
        HoverResolution { hit, rejected }
    }

    fn resolve_hover_and_rejected_core<F: FnMut() -> Option<DropQuery<T>>>(
        &self,
        query: &mut QuerySource<'_, T, F>,
        point: Point,
        active_rect: Option<Rect>,
        current: Option<ZoneId>,
    ) -> HoverResolution {
        if query.proposed() == DropEffect::None {
            return HoverResolution {
                hit: None,
                rejected: self.all_containing(point),
            };
        }
        let policy = self.peek_policy();
        if matches!(
            policy.detector,
            DetectorSnapshot::BuiltIn(CollisionStrategy::PointerWithin)
        ) {
            return self.resolve_pointer_within_hover_and_rejected(
                query,
                point,
                current,
                policy.retention,
                policy.recovery_radius,
            );
        }
        let mut evaluated = AcceptanceCache::default();
        let hit = self
            .resolve_with_policy(
                policy.detector,
                query,
                point,
                active_rect,
                0.0,
                Some(&mut evaluated),
            )
            .or_else(|| {
                (policy.retention == HoverRetention::Sticky).then(|| {
                    self.resolve_sticky_hover_with(
                        query,
                        point,
                        current,
                        policy.recovery_radius,
                        Some(&mut evaluated),
                    )
                })?
            });
        let rejected = self.rejected_under_with_cache(query, point, &evaluated);
        HoverResolution { hit, rejected }
    }

    /// Resolve live hover and rejecting zones under `point` in one pass with
    /// lazy `DropQuery` materialization so unconditional zones never clone `T`.
    pub(crate) fn resolve_hover_and_rejected_lazy(
        &self,
        point: Point,
        active_rect: Option<Rect>,
        current: Option<ZoneId>,
        proposed: DropEffect,
        make_query: impl FnMut() -> Option<DropQuery<T>>,
    ) -> HoverResolution {
        let mut source = QuerySource::Lazy {
            proposed,
            make_query,
            cached: None,
        };
        self.resolve_hover_and_rejected_core(&mut source, point, active_rect, current)
    }

    /// Resolve live hover and rejecting zones under `point` in one pass, reusing
    /// acceptance decisions so each containing zone's callbacks run at most once.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn resolve_hover_and_rejected(
        &self,
        query: &DropQuery<T>,
        point: Point,
        active_rect: Option<Rect>,
        current: Option<ZoneId>,
    ) -> HoverResolution {
        let mut source = QuerySource::<T, fn() -> Option<DropQuery<T>>>::Borrowed(query);
        self.resolve_hover_and_rejected_core(&mut source, point, active_rect, current)
    }

    fn resolve_sticky_hover_with<F: FnMut() -> Option<DropQuery<T>>>(
        &self,
        query: &mut QuerySource<'_, T, F>,
        point: Point,
        current: Option<ZoneId>,
        recovery_radius: f64,
        evaluated: Option<&mut AcceptanceCache>,
    ) -> Option<ZoneHit> {
        let current = current?;
        let proposed = query.proposed();
        let (effect, accepts, accepts_q) = {
            let storage = self.entries.try_peek().ok()?;
            let entry = storage.get(current)?;
            let rect = entry.record.cached_rect()?;
            point_rect_distance_within(point, rect, recovery_radius)?;
            let effect = entry.policy.allowed_effects.negotiate(proposed)?;
            (effect, entry.record.accepts, entry.policy.accepts_query)
        };
        if accepts.is_none() && accepts_q.is_none() {
            return Some(ZoneHit {
                zone: current,
                effect,
            });
        }
        if let Some(accepted) = evaluated.as_deref().and_then(|cache| cache.get(current)) {
            return accepted.then_some(ZoneHit {
                zone: current,
                effect,
            });
        }
        let accepted = query.accepts(accepts, accepts_q);
        if let Some(cache) = evaluated {
            cache.insert(current, accepted);
        }
        accepted.then_some(ZoneHit {
            zone: current,
            effect,
        })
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
        let policy = self.peek_policy();
        let mut source = QuerySource::<T, fn() -> Option<DropQuery<T>>>::Borrowed(query);
        let mut evaluated = AcceptanceCache::default();
        if let Some(hit) = self.resolve_with_policy(
            policy.detector,
            &mut source,
            point,
            active_rect,
            0.0,
            Some(&mut evaluated),
        ) {
            return Some((hit.zone, hit.effect));
        }
        if policy.retention != HoverRetention::Sticky {
            return None;
        }
        self.resolve_sticky_hover_with(
            &mut source,
            point,
            current,
            policy.recovery_radius,
            Some(&mut evaluated),
        )
        .map(|hit| (hit.zone, hit.effect))
    }

    /// Re-measure every mounted zone's client rect and await completion
    /// (synchronous-await counterpart to [`Self::refresh_rects`]).
    pub async fn measure_all(&self) {
        let zones = self.measurement_targets();
        for (registration, mounted) in zones {
            if let Ok(r) = mounted.get_client_rect().await {
                let mut registry = *self;
                registry.set_rect_if_present(registration, Rect::from(r));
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

        let barrier = on_complete.map(|callback| BatchBarrier::new(targets.len(), callback));
        for (registration, mounted) in targets {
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
        let _ = self.mount_revision.try_read();
    }

    fn measurement_targets(&self) -> Vec<(ZoneRegistration, Rc<MountedData>)> {
        self.entries
            .try_peek()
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
            .map(|thunks| thunks.to_vec())
            .unwrap_or_default();
        for entry in thunks {
            let still_registered = self
                .thunks
                .try_read()
                .is_ok_and(|list| list.iter().any(|item| item.id == entry.id));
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
            .map(|thunks| thunks.len())
            .unwrap_or(0)
    }

    /// Whether no providers are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn register(&mut self, id: RefreshThunkId, callback: Callback<()>) {
        if let Ok(mut thunks) = self.thunks.try_write() {
            if let Some(existing) = thunks.iter_mut().find(|entry| entry.id == id) {
                existing.callback = callback;
            } else {
                thunks.push(RefreshEntry { id, callback });
            }
        }
    }

    pub(crate) fn unregister(&mut self, id: RefreshThunkId) {
        if let Ok(mut thunks) = self.thunks.try_write() {
            thunks.retain(|entry| entry.id != id);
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
        cycle, AcceptanceCache, Direction, DropEffect, DropEffects, DropQuery, HoverResolution,
        MountRevision, Point, Rect, RefreshThunkId, ReleasePolicy, Step, UnmountedWarnContext,
        ZoneHit, ZoneId, ZonePolicy, ZoneRecord, ZoneRegistry, ZoneStorage,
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
        let entries = use_signal(ZoneStorage::<u8>::default);
        let other_entries = use_signal(ZoneStorage::<u8>::default);
        let mount_revision = use_signal(MountRevision::default);
        let other_mount_revision = use_signal(MountRevision::default);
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
            registry.sync_registration(dock_reg, None, None, -1, None, ZonePolicy::default());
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
            let res = fm_registry.resolve_hover_and_rejected(
                &DropQuery::new(1),
                Point::new(25.0, 25.0),
                active_rect,
                None,
            );
            assert_eq!(
                res,
                HoverResolution {
                    hit: Some(ZoneHit {
                        zone: ZoneId::new(20),
                        effect: DropEffect::Move,
                    }),
                    rejected: vec![ZoneId::new(10)],
                }
            );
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

            // FirstMatch([PointerWithin, ClosestCorners]) uses ClosestCorners during recovery
            // while still preserving PointerWithin for exact hits and caching rejections once.
            let mut prox_reg = ZoneRegistry::<u8>::new();
            prox_reg.set_release_policy(ReleasePolicy::first_match([
                super::CollisionStrategy::PointerWithin,
                super::CollisionStrategy::ClosestCorners,
            ]));
            let r_wide = prox_reg.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
            prox_reg.set_rect_if_present(r_wide, Rect::new(0.0, 0.0, 200.0, 100.0));
            let r_small = prox_reg.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
            prox_reg.set_rect_if_present(r_small, Rect::new(100.0, 115.0, 10.0, 10.0));
            assert_eq!(
                prox_reg.resolve(&DropQuery::new(1), Point::new(100.0, 105.0), None, 48.0),
                Some((ZoneId::new(2), crate::core::DropEffect::Move)),
                "ClosestCorners must win Pass 2 recovery over PointerWithin edge fallback"
            );
            assert_eq!(
                prox_reg.resolve(&DropQuery::new(1), Point::new(100.0, 50.0), None, 48.0),
                Some((ZoneId::new(1), crate::core::DropEffect::Move)),
                "PointerWithin must still win Pass 1 exact hits"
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
            registry.warn_if_unmounted(UnmountedWarnContext::DragStarted);
            assert!(!*registry.warned_unmounted.read());

            // Measured zone never warns.
            let reg1 = registry.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
            registry.set_rect_if_present(reg1, Rect::new(0.0, 0.0, 20.0, 20.0));
            registry.warn_if_unmounted(UnmountedWarnContext::DragStarted);
            assert!(!*registry.warned_unmounted.read());

            // Unmeasured registry with at least one zone warns once and latches.
            let mut unmeasured = ZoneRegistry::<u8>::new();
            unmeasured.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
            unmeasured.warn_if_unmounted(UnmountedWarnContext::DragStarted);
            assert!(*unmeasured.warned_unmounted.read());
            unmeasured.warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
            assert!(*unmeasured.warned_unmounted.read());
            rsx! {}
        });
        dom.rebuild_in_place();
    }

    #[test]
    fn acceptance_cache_spills_cleanly_above_inline_threshold() {
        let mut cache = AcceptanceCache::default();
        for i in 1..=16u32 {
            cache.insert(ZoneId::new(i), i % 2 == 0);
        }
        assert!(matches!(cache, AcceptanceCache::Large(_)));
        for i in 1..=16u32 {
            assert_eq!(cache.get(ZoneId::new(i)), Some(i % 2 == 0));
        }
        assert_eq!(cache.get(ZoneId::new(99)), None);
    }

    #[test]
    fn lazy_hover_skips_query_construction_for_unconditional_zones() {
        let mut dom = VirtualDom::new(|| {
            let mut registry = ZoneRegistry::<u8>::new();
            let r1 = registry.register(ZoneRecord::new(ZoneId::new(1), Callback::new(|_| {})));
            let r2 = registry.register(ZoneRecord::new(ZoneId::new(2), Callback::new(|_| {})));
            registry.set_rect_if_present(r1, Rect::new(0.0, 0.0, 50.0, 50.0));
            registry.set_rect_if_present(r2, Rect::new(60.0, 0.0, 50.0, 50.0));

            let built = Cell::new(0usize);
            let res = registry.resolve_hover_and_rejected_lazy(
                Point::new(25.0, 25.0),
                None,
                None,
                DropEffect::Move,
                || {
                    built.set(built.get() + 1);
                    Some(DropQuery::new(7))
                },
            );
            assert_eq!(
                res,
                HoverResolution {
                    hit: Some(ZoneHit {
                        zone: ZoneId::new(1),
                        effect: DropEffect::Move,
                    }),
                    rejected: Vec::new(),
                }
            );
            assert_eq!(
                built.get(),
                0,
                "unconditional zones must never materialize DropQuery"
            );

            // Unregistering middle zone preserves O(1) index for remaining entries.
            registry.unregister(ZoneId::new(1));
            assert!(!registry.contains(ZoneId::new(1)));
            assert!(registry.contains(ZoneId::new(2)));
            assert_eq!(
                registry.cached_rect(ZoneId::new(2)),
                Some(Rect::new(60.0, 0.0, 50.0, 50.0))
            );
            rsx! {}
        });
        dom.rebuild_in_place();
    }
}
