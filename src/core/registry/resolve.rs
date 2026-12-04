use crate::core::access::TryAccess;
use std::collections::HashMap;

use dioxus::prelude::*;

use super::{accepts_drop_query, HoverResolution, NegotiatedZone, ZoneHit, ZoneRegistry};
use crate::core::collision::{
    point_rect_distance_within, rank_collisions, sanitize_non_negative,
    score_builtin_candidate_prepared, ActiveRectState, BuiltInRankKey, Collision,
    CollisionDetector, CollisionRequest, CollisionStrategy, HoverRetention, ReleasePolicy,
    ZoneCandidate,
};
use crate::core::effects::{DropEffects, DropQuery};
use crate::core::types::{DropEffect, Point, Rect, ZoneId};

/// Memoizes acceptance callback outcomes within a single hit-test so a zone is
/// evaluated at most once across strategies, sticky retention, and rejection passes.
pub(super) enum AcceptanceCache {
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

    pub(super) fn get(&self, zone: ZoneId) -> Option<bool> {
        match self {
            Self::Small(list) => list.iter().find_map(|&(id, ok)| (id == zone).then_some(ok)),
            Self::Large(map) => map.get(&zone).copied(),
        }
    }

    pub(super) fn insert(&mut self, zone: ZoneId, accepted: bool) {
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

impl<T: Clone + 'static> ZoneRegistry<T> {
    fn peek_policy(&self) -> PolicySnapshot<T> {
        self.release
            .try_peek()
            .while_alive()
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

    pub(crate) fn negotiate_zone(
        &self,
        id: ZoneId,
        query: &DropQuery<T>,
    ) -> Option<NegotiatedZone<T>> {
        let entry = self.entries.try_peek().while_alive()?.get(id).cloned()?;
        let effect = entry.negotiate(query)?;
        Some(NegotiatedZone {
            record: entry.record,
            effect,
            edge: entry.policy.edge,
        })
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
            let storage = self.entries.try_peek().while_alive()?;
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
            let storage = self.entries.try_peek().while_alive()?;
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

    /// Where a release at `point` lands, in the one order every release path
    /// uses: an exact hit on the current rects, else the best acceptable zone
    /// within the release policy's recovery radius. Each zone's acceptance
    /// callbacks run at most once. Re-measure the rects first (see
    /// [`ZoneRegistry::measure_now`]).
    pub(crate) fn release_target(
        &self,
        query: &DropQuery<T>,
        point: Point,
        active_rect: Option<Rect>,
    ) -> Option<(ZoneId, DropEffect)> {
        let mut source = QuerySource::<T, fn() -> Option<DropQuery<T>>>::Borrowed(query);
        let mut evaluated = AcceptanceCache::default();
        let exact = self.resolve_with_policy(
            self.peek_policy().detector,
            &mut source,
            point,
            active_rect,
            0.0,
            Some(&mut evaluated),
        );
        let hit = exact.or_else(|| {
            let policy = self.peek_policy();
            (policy.recovery_radius > 0.0)
                .then(|| {
                    self.resolve_with_policy(
                        policy.detector,
                        &mut source,
                        point,
                        active_rect,
                        policy.recovery_radius,
                        Some(&mut evaluated),
                    )
                })
                .flatten()
        });
        hit.map(|hit| (hit.zone, hit.effect))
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
            let Some(storage) = self.entries.try_peek().while_alive() else {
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
            let Some(storage) = self.entries.try_peek().while_alive() else {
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
}
