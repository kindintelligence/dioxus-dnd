//! Ranked collision detection and release policy.

use std::collections::HashMap;

use dioxus::prelude::Callback;

use super::{Point, Rect, ZoneId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum CollisionStrategy {
    #[default]
    PointerWithin,
    ClosestCenter,
    ClosestCorners,
    RectIntersection,
}

/// Whether hover clears immediately when the pointer leaves all zones or
/// stays locked to the last hovered zone until another zone matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum HoverRetention {
    #[default]
    Exact,
    Sticky,
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ZoneCandidate {
    pub id: ZoneId,
    pub rect: Rect,
    pub order: usize,
}

impl ZoneCandidate {
    #[must_use]
    pub const fn new(id: ZoneId, rect: Rect, order: usize) -> Self {
        Self { id, rect, order }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Collision {
    pub zone: ZoneId,
    /// Lower scores rank first.
    pub score: f64,
}

impl Collision {
    #[must_use]
    pub const fn new(zone: ZoneId, score: f64) -> Self {
        Self { zone, score }
    }
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CollisionRequest<T> {
    pub pointer: Point,
    pub active_rect: Option<Rect>,
    pub payload: T,
    pub candidates: Vec<ZoneCandidate>,
    pub max_distance: f64,
}

impl<T> CollisionRequest<T> {
    #[must_use]
    pub fn new(pointer: Point, payload: T, candidates: Vec<ZoneCandidate>) -> Self {
        Self {
            pointer,
            active_rect: None,
            payload,
            candidates,
            max_distance: 0.0,
        }
    }

    #[must_use]
    pub fn with_active_rect(mut self, rect: Rect) -> Self {
        self.active_rect = Some(rect);
        self
    }

    #[must_use]
    pub fn with_max_distance(mut self, max_distance: f64) -> Self {
        self.max_distance = max_distance;
        self
    }
}

#[non_exhaustive]
pub enum CollisionDetector<T: 'static> {
    BuiltIn(CollisionStrategy),
    /// Pure function detector usable without a Dioxus component runtime.
    Fn(fn(CollisionRequest<T>) -> Vec<Collision>),
    Custom(Callback<CollisionRequest<T>, Vec<Collision>>),
}

impl<T> Copy for CollisionDetector<T> {}
impl<T> Clone for CollisionDetector<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> PartialEq for CollisionDetector<T> {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::BuiltIn(a), Self::BuiltIn(b)) => a == b,
            (Self::Fn(a), Self::Fn(b)) => std::ptr::fn_addr_eq(a, b),
            (Self::Custom(a), Self::Custom(b)) => a == b,
            _ => false,
        }
    }
}

impl<T> std::fmt::Debug for CollisionDetector<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BuiltIn(strategy) => f.debug_tuple("BuiltIn").field(strategy).finish(),
            Self::Fn(_) => f.write_str("Fn(..)"),
            Self::Custom(_) => f.write_str("Custom(..)"),
        }
    }
}

impl<T> Default for CollisionDetector<T> {
    fn default() -> Self {
        Self::BuiltIn(CollisionStrategy::PointerWithin)
    }
}

#[non_exhaustive]
pub struct ReleasePolicy<T: 'static> {
    pub collision: CollisionDetector<T>,
    pub recovery_radius: f64,
    pub retention: HoverRetention,
}

impl<T> std::fmt::Debug for ReleasePolicy<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReleasePolicy")
            .field("collision", &self.collision)
            .field("recovery_radius", &self.recovery_radius)
            .field("retention", &self.retention)
            .finish()
    }
}

impl<T> Copy for ReleasePolicy<T> {}
impl<T> Clone for ReleasePolicy<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> PartialEq for ReleasePolicy<T> {
    fn eq(&self, other: &Self) -> bool {
        self.collision == other.collision
            && self.recovery_radius == other.recovery_radius
            && self.retention == other.retention
    }
}

impl<T> Default for ReleasePolicy<T> {
    fn default() -> Self {
        Self {
            collision: CollisionDetector::default(),
            recovery_radius: 48.0,
            retention: HoverRetention::Exact,
        }
    }
}

impl<T> ReleasePolicy<T> {
    #[must_use]
    pub fn strategy(strategy: CollisionStrategy) -> Self {
        Self {
            collision: CollisionDetector::BuiltIn(strategy),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_recovery_radius(mut self, recovery_radius: f64) -> Self {
        self.recovery_radius = if recovery_radius.is_finite() {
            recovery_radius.max(0.0)
        } else {
            0.0
        };
        self
    }

    #[must_use]
    pub fn with_collision(mut self, collision: CollisionDetector<T>) -> Self {
        self.collision = collision;
        self
    }

    #[must_use]
    pub fn with_retention(mut self, retention: HoverRetention) -> Self {
        self.retention = retention;
        self
    }
}

#[must_use]
pub fn rank_collisions<T: Clone + 'static>(
    detector: CollisionDetector<T>,
    request: CollisionRequest<T>,
) -> Vec<Collision> {
    match detector {
        CollisionDetector::BuiltIn(strategy) => rank_builtin(strategy, &request),
        CollisionDetector::Fn(func) => {
            let candidates = request.candidates.clone();
            sort_custom_collisions(&candidates, func(request))
        }
        CollisionDetector::Custom(callback) => {
            let candidates = request.candidates.clone();
            sort_custom_collisions(&candidates, callback.call(request))
        }
    }
}

fn sort_custom_collisions(
    candidates: &[ZoneCandidate],
    mut ranked: Vec<Collision>,
) -> Vec<Collision> {
    if ranked.len() <= 1 {
        return ranked;
    }
    // Pre-index order so sort tie-breaking stays O(n log n).
    let orders: HashMap<ZoneId, usize> = candidates
        .iter()
        .map(|candidate| (candidate.id, candidate.order))
        .collect();
    let order = |zone: ZoneId| orders.get(&zone).copied().unwrap_or_default();
    ranked.sort_by(|a, b| {
        a.score
            .total_cmp(&b.score)
            .then_with(|| order(b.zone).cmp(&order(a.zone)))
    });
    ranked
}

pub(crate) fn score_builtin_candidate(
    strategy: CollisionStrategy,
    pointer: Point,
    active_rect: Option<Rect>,
    candidate_rect: Rect,
    max_distance: f64,
) -> Option<f64> {
    let edge_distance = point_rect_distance(pointer, candidate_rect);
    let overlap = active_rect
        .map(|active| intersection_area(active, candidate_rect))
        .unwrap_or(0.0);
    let within_distance = edge_distance.is_finite() && edge_distance <= max_distance;
    let eligible = match (strategy, active_rect) {
        (CollisionStrategy::RectIntersection, Some(_)) => {
            overlap > 0.0 || (max_distance > 0.0 && within_distance)
        }
        (CollisionStrategy::ClosestCenter | CollisionStrategy::ClosestCorners, Some(_)) => {
            overlap > 0.0 || within_distance
        }
        _ => within_distance,
    };
    if !eligible {
        return None;
    }
    Some(match strategy {
        CollisionStrategy::PointerWithin => edge_distance,
        CollisionStrategy::ClosestCenter => distance(
            active_rect.map(|rect| rect.center()).unwrap_or(pointer),
            candidate_rect.center(),
        ),
        CollisionStrategy::ClosestCorners => match active_rect {
            Some(active) => closest_corner_distance(active, candidate_rect),
            None => point_corner_distance(pointer, candidate_rect),
        },
        CollisionStrategy::RectIntersection => {
            if overlap > 0.0 {
                -overlap
            } else {
                edge_distance
            }
        }
    })
}

fn rank_builtin<T>(strategy: CollisionStrategy, request: &CollisionRequest<T>) -> Vec<Collision> {
    let mut ranked = Vec::new();
    for candidate in &request.candidates {
        if let Some(score) = score_builtin_candidate(
            strategy,
            request.pointer,
            request.active_rect,
            candidate.rect,
            request.max_distance,
        ) {
            ranked.push((
                Collision {
                    zone: candidate.id,
                    score,
                },
                candidate.order,
            ));
        }
    }
    if ranked.len() > 1 {
        ranked.sort_by(|(a, ao), (b, bo)| {
            a.score
                .total_cmp(&b.score)
                // Later registration wins exact ties.
                .then_with(|| bo.cmp(ao))
        });
    }
    ranked.into_iter().map(|(collision, _)| collision).collect()
}

fn distance(a: Point, b: Point) -> f64 {
    if !a.is_finite() || !b.is_finite() {
        return f64::INFINITY;
    }
    a.distance_to(b)
}

#[must_use]
pub(crate) fn point_rect_distance(point: Point, rect: Rect) -> f64 {
    if !point.is_finite() || !rect.is_finite() {
        return f64::INFINITY;
    }
    let dx = (rect.x - point.x)
        .max(point.x - (rect.x + rect.width))
        .max(0.0);
    let dy = (rect.y - point.y)
        .max(point.y - (rect.y + rect.height))
        .max(0.0);
    dx.hypot(dy)
}

fn corners(rect: Rect) -> [Point; 4] {
    [
        Point::new(rect.x, rect.y),
        Point::new(rect.x + rect.width, rect.y),
        Point::new(rect.x + rect.width, rect.y + rect.height),
        Point::new(rect.x, rect.y + rect.height),
    ]
}

fn point_corner_distance(point: Point, rect: Rect) -> f64 {
    if !point.is_finite() || !rect.is_finite() {
        return f64::INFINITY;
    }
    corners(rect)
        .into_iter()
        .map(|corner| distance(point, corner))
        .min_by(f64::total_cmp)
        .unwrap_or(f64::INFINITY)
}

fn closest_corner_distance(a: Rect, b: Rect) -> f64 {
    if !a.is_finite() || !b.is_finite() {
        return f64::INFINITY;
    }
    corners(a)
        .into_iter()
        .flat_map(|left| {
            corners(b)
                .into_iter()
                .map(move |right| distance(left, right))
        })
        .min_by(f64::total_cmp)
        .unwrap_or(f64::INFINITY)
}

fn intersection_area(a: Rect, b: Rect) -> f64 {
    if !a.is_finite() || !b.is_finite() {
        return 0.0;
    }
    let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    width.max(0.0) * height.max(0.0)
}

#[cfg(test)]
mod tests {
    use dioxus::prelude::*;

    use super::*;

    fn request(point: Point) -> CollisionRequest<()> {
        CollisionRequest {
            pointer: point,
            active_rect: None,
            payload: (),
            candidates: vec![
                ZoneCandidate {
                    id: ZoneId(1),
                    rect: Rect::new(0.0, 0.0, 100.0, 100.0),
                    order: 0,
                },
                ZoneCandidate {
                    id: ZoneId(2),
                    rect: Rect::new(50.0, 0.0, 100.0, 100.0),
                    order: 1,
                },
            ],
            max_distance: 0.0,
        }
    }

    #[test]
    fn pointer_within_preserves_later_overlap_precedence() {
        let ranked = rank_collisions(
            CollisionDetector::BuiltIn(CollisionStrategy::PointerWithin),
            request(Point::new(75.0, 50.0)),
        );
        assert_eq!(ranked[0].zone, ZoneId(2));
    }

    #[test]
    fn recovery_radius_uses_distance_to_rect_edge() {
        let mut request = request(Point::new(160.0, 50.0));
        request.max_distance = 12.0;
        let ranked = rank_collisions(CollisionDetector::default(), request);
        assert_eq!(ranked[0].zone, ZoneId(2));
    }

    #[test]
    fn rect_intersection_does_not_require_pointer_inside_target() {
        let ranked = rank_collisions(
            CollisionDetector::BuiltIn(CollisionStrategy::RectIntersection),
            CollisionRequest {
                pointer: Point::new(25.0, 50.0),
                active_rect: Some(Rect::new(25.0, 25.0, 50.0, 50.0)),
                payload: (),
                candidates: vec![ZoneCandidate {
                    id: ZoneId(1),
                    rect: Rect::new(60.0, 25.0, 50.0, 50.0),
                    order: 0,
                }],
                max_distance: 0.0,
            },
        );
        assert_eq!(ranked[0].zone, ZoneId(1));
    }

    #[test]
    fn rect_intersection_exact_hover_requires_shape_overlap() {
        let ranked = rank_collisions(
            CollisionDetector::BuiltIn(CollisionStrategy::RectIntersection),
            CollisionRequest {
                pointer: Point::new(75.0, 50.0),
                active_rect: Some(Rect::new(0.0, 0.0, 20.0, 20.0)),
                payload: (),
                candidates: vec![ZoneCandidate {
                    id: ZoneId(1),
                    rect: Rect::new(50.0, 0.0, 100.0, 100.0),
                    order: 0,
                }],
                max_distance: 0.0,
            },
        );
        assert!(ranked.is_empty());
    }

    #[test]
    fn closest_center_uses_the_active_shape_and_can_rank_pointer_outside() {
        let ranked = rank_collisions(
            CollisionDetector::BuiltIn(CollisionStrategy::ClosestCenter),
            CollisionRequest {
                pointer: Point::new(10.0, 10.0),
                active_rect: Some(Rect::new(40.0, 0.0, 40.0, 40.0)),
                payload: (),
                candidates: vec![
                    ZoneCandidate {
                        id: ZoneId(1),
                        rect: Rect::new(60.0, 0.0, 40.0, 40.0),
                        order: 0,
                    },
                    ZoneCandidate {
                        id: ZoneId(2),
                        rect: Rect::new(500.0, 0.0, 40.0, 40.0),
                        order: 1,
                    },
                ],
                max_distance: 0.0,
            },
        );
        assert_eq!(ranked[0].zone, ZoneId(1));
    }

    fn custom_ranking_probe() -> Element {
        let ranked = rank_collisions(
            CollisionDetector::Custom(Callback::new(|_| {
                vec![
                    Collision::new(ZoneId(1), 10.0),
                    Collision::new(ZoneId(2), 1.0),
                    Collision::new(ZoneId(3), 1.0),
                ]
            })),
            CollisionRequest {
                pointer: Point::default(),
                active_rect: None,
                payload: (),
                candidates: vec![
                    ZoneCandidate::new(ZoneId(1), Rect::default(), 0),
                    ZoneCandidate::new(ZoneId(2), Rect::default(), 1),
                    ZoneCandidate::new(ZoneId(3), Rect::default(), 2),
                ],
                max_distance: 0.0,
            },
        );
        assert_eq!(
            ranked
                .iter()
                .map(|collision| collision.zone)
                .collect::<Vec<_>>(),
            [ZoneId(3), ZoneId(2), ZoneId(1)]
        );
        rsx! {}
    }

    #[test]
    fn custom_results_are_sorted_by_score_then_registration_order() {
        let mut dom = VirtualDom::new(custom_ranking_probe);
        dom.rebuild_in_place();
    }

    #[test]
    fn non_finite_point_or_rect_never_collides() {
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(
            point_rect_distance(Point::new(f64::NAN, 10.0), rect),
            f64::INFINITY
        );
        assert_eq!(
            point_rect_distance(Point::new(10.0, f64::INFINITY), rect),
            f64::INFINITY
        );
        assert_eq!(
            point_rect_distance(Point::new(10.0, 10.0), Rect::new(f64::NAN, 0.0, 10.0, 10.0)),
            f64::INFINITY
        );
        assert_eq!(
            intersection_area(Rect::new(f64::NAN, 0.0, 10.0, 10.0), rect),
            0.0
        );
        assert_eq!(
            intersection_area(rect, Rect::new(0.0, f64::NAN, 10.0, 10.0)),
            0.0
        );

        let nan_rect = Rect::new(f64::NAN, 0.0, 50.0, 50.0);
        for strategy in [
            CollisionStrategy::PointerWithin,
            CollisionStrategy::RectIntersection,
            CollisionStrategy::ClosestCenter,
            CollisionStrategy::ClosestCorners,
        ] {
            let detector = CollisionDetector::BuiltIn(strategy);
            let ranked_active = rank_collisions(
                detector,
                CollisionRequest {
                    pointer: Point::new(500.0, 500.0),
                    active_rect: Some(nan_rect),
                    payload: (),
                    candidates: vec![ZoneCandidate::new(ZoneId(1), rect, 0)],
                    max_distance: 0.0,
                },
            );
            assert!(
                ranked_active.is_empty(),
                "strategy {strategy:?} matched NaN active_rect: {ranked_active:?}"
            );
            let ranked_candidate = rank_collisions(
                detector,
                CollisionRequest {
                    pointer: Point::new(10.0, 10.0),
                    active_rect: Some(rect),
                    payload: (),
                    candidates: vec![ZoneCandidate::new(ZoneId(2), nan_rect, 0)],
                    max_distance: 100.0,
                },
            );
            assert!(
                ranked_candidate.is_empty(),
                "strategy {strategy:?} matched NaN candidate rect: {ranked_candidate:?}"
            );
        }
        assert_eq!(
            point_rect_distance(Point::new(10.0, 10.0), Rect::new(0.0, 0.0, f64::NAN, 10.0)),
            f64::INFINITY
        );

        let ranked = rank_collisions(
            CollisionDetector::BuiltIn(CollisionStrategy::PointerWithin),
            request(Point::new(f64::NAN, 50.0)),
        );
        assert!(ranked.is_empty());

        let mut inf_req = request(Point::new(f64::NAN, 50.0));
        inf_req.max_distance = f64::INFINITY;
        assert!(rank_collisions(CollisionDetector::default(), inf_req).is_empty());
    }
}
