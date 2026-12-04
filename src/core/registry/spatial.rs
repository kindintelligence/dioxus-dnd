use crate::core::access::TryAccess;
use dioxus::prelude::*;

use super::{ZoneRecord, ZoneRegistry};
use crate::core::effects::DropQuery;
use crate::core::types::{Direction, Point, Rect, Step, ZoneId};

impl<T: Clone + 'static> ZoneRegistry<T> {
    /// Whether `id` is registered in this registry (needed before following a
    /// `parent` id, which can belong to another payload type's registry).
    #[must_use]
    pub fn contains(&self, id: ZoneId) -> bool {
        self.entries
            .try_peek()
            .while_alive()
            .is_some_and(|storage| storage.get(id).is_some())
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
            .while_alive()?
            .get(id)?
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
            .while_alive()?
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

    pub(super) fn all_containing(&self, point: Point) -> Vec<ZoneId> {
        if !point.is_finite() {
            return Vec::new();
        }
        self.entries
            .try_peek()
            .while_alive()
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
