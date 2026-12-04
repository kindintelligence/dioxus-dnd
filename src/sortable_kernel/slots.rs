//! Slot geometry for [`SortTargeting::Slot`](super::SortTargeting::Slot):
//! pure functions over the slots a group measured when the drag picked up.
//!
//! A slot is where an item sat at pickup. The dragged item takes the slot
//! under the pointer ([`target_slot`]), the items in between shift to open
//! it ([`linear_offsets`]), and a following item stays inside the group
//! ([`follow_offset`]). Judging the pointer against pickup slots, not the
//! live (displaced) layout, keeps the target from moving out from under it.

use crate::core::{Axis, Point, Rect};

/// How a group's slots are laid out, which decides how the pointer picks one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlotLayout {
    /// One row or column: the pointer adopts a slot once it crosses the
    /// slot's midpoint in the direction it is travelling.
    Linear(Axis),
    /// Cells: the slot under the pointer.
    Grid,
}

/// The slot the item dragged out of `from` takes with the pointer at `at`,
/// given the slot it targeted before. `None` means it goes back to `from`;
/// a pointer outside every slot keeps `current`. Unmeasured slots (`None`)
/// never match.
#[must_use]
pub(crate) fn target_slot(
    slots: &[Option<Rect>],
    from: usize,
    current: Option<usize>,
    at: Point,
    layout: SlotLayout,
) -> Option<usize> {
    let Some((hit, rect)) = slots
        .iter()
        .enumerate()
        .find_map(|(index, slot)| slot.filter(|rect| rect.contains(at)).map(|r| (index, r)))
    else {
        return current;
    };
    match layout {
        SlotLayout::Grid => (hit != from).then_some(hit),
        SlotLayout::Linear(axis) => linear_target(hit, rect, from, current, at, axis),
    }
}

/// [`target_slot`] for a pointer at `at` inside slot `hit` of a linear
/// group: moving away from the current target, the pointer adopts `hit` past
/// its midpoint and stops one short of it before; returning to `from` clears
/// the target.
#[must_use]
pub(crate) fn linear_target(
    hit: usize,
    rect: Rect,
    from: usize,
    current: Option<usize>,
    at: Point,
    axis: Axis,
) -> Option<usize> {
    if hit == from {
        return None;
    }
    if Some(hit) == current {
        return current;
    }
    let (depth, size) = match axis {
        Axis::Vertical => (at.y - rect.y, rect.height),
        Axis::Horizontal => (at.x - rect.x, rect.width),
    };
    let origin = current.unwrap_or(from);
    let (past_midpoint, short) = if origin < hit {
        (depth > size * 0.5, hit - 1)
    } else {
        (depth < size * 0.5, hit + 1)
    };
    if past_midpoint {
        Some(hit)
    } else {
        (short != from).then_some(short)
    }
}

/// Smallest rect covering every measured slot.
#[must_use]
pub(crate) fn slots_bounds(slots: &[Option<Rect>]) -> Option<Rect> {
    let mut measured = slots.iter().flatten();
    let first = *measured.next()?;
    let (mut left, mut top) = (first.x, first.y);
    let (mut right, mut bottom) = (first.x + first.width, first.y + first.height);
    for rect in measured {
        left = left.min(rect.x);
        top = top.min(rect.y);
        right = right.max(rect.x + rect.width);
        bottom = bottom.max(rect.y + rect.height);
    }
    Some(Rect::new(left, top, right - left, bottom - top))
}

const fn along(axis: Axis, rect: Rect) -> (f64, f64) {
    match axis {
        Axis::Vertical => (rect.y, rect.height),
        Axis::Horizontal => (rect.x, rect.width),
    }
}

const fn on_axis(axis: Axis, distance: f64) -> Point {
    match axis {
        Axis::Vertical => Point::new(0.0, distance),
        Axis::Horizontal => Point::new(distance, 0.0),
    }
}

/// Distance from slot `index` to the next slot along `axis`: its size plus
/// the gap after it (the gap before it for the last slot).
#[must_use]
pub(crate) fn slot_pitch(slots: &[Option<Rect>], index: usize, axis: Axis) -> Option<f64> {
    let at = |i: usize| slots.get(i).copied().flatten();
    let (start, size) = along(axis, at(index)?);
    if let Some(next) = at(index + 1) {
        return Some(along(axis, next).0 - start);
    }
    if let Some(prev) = index.checked_sub(1).and_then(at) {
        let (prev_start, prev_size) = along(axis, prev);
        return Some(size + (start - (prev_start + prev_size)).max(0.0));
    }
    Some(size)
}

/// Offsets, by slot index, that open slot `to` for the item leaving `from`
/// along `axis`. The items in between shift by the leaving item's pitch, so
/// rows of different sizes keep their spacing; the leaving item lines up
/// with the far edge of slot `to` (its near edge when moving back).
#[must_use]
pub(crate) fn linear_offsets(
    slots: &[Option<Rect>],
    from: usize,
    to: usize,
    axis: Axis,
) -> Vec<(usize, Point)> {
    let at = |i: usize| slots.get(i).copied().flatten();
    let (Some(source), Some(target), Some(pitch)) =
        (at(from), at(to), slot_pitch(slots, from, axis))
    else {
        return Vec::new();
    };
    if from == to || !pitch.is_finite() {
        return Vec::new();
    }
    let (source_start, source_size) = along(axis, source);
    let (target_start, target_size) = along(axis, target);
    let (between, shift, landing) = if from < to {
        (
            from + 1..=to,
            -pitch,
            target_start + target_size - source_size,
        )
    } else {
        (to..=from - 1, pitch, target_start)
    };
    let mut offsets: Vec<(usize, Point)> = between
        .filter(|&index| at(index).is_some())
        .map(|index| (index, on_axis(axis, shift)))
        .collect();
    offsets.push((from, on_axis(axis, landing - source_start)));
    offsets
}

/// Translation that puts an item lifted out of `slot` at `pointer - grab`,
/// locked to `axis` when given, without leaving `bounds`.
#[must_use]
pub(crate) fn follow_offset(
    slot: Rect,
    bounds: Rect,
    pointer: Point,
    grab: Point,
    axis: Option<Axis>,
) -> Point {
    let raw = pointer - grab - slot.origin();
    if !raw.is_finite() {
        return Point::default();
    }
    let clamp = |value: f64, low: f64, high: f64| {
        if low.is_finite() && high.is_finite() {
            value.clamp(low.min(high), low.max(high))
        } else {
            value
        }
    };
    let x = clamp(
        raw.x,
        bounds.x - slot.x,
        (bounds.x + bounds.width) - (slot.x + slot.width),
    );
    let y = clamp(
        raw.y,
        bounds.y - slot.y,
        (bounds.y + bounds.height) - (slot.y + slot.height),
    );
    match axis {
        Some(Axis::Vertical) => Point::new(0.0, y),
        Some(Axis::Horizontal) => Point::new(x, 0.0),
        None => Point::new(x, y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three 40px rows stacked from y = 0.
    fn rows() -> Vec<Option<Rect>> {
        (0..3)
            .map(|i| Some(Rect::new(0.0, f64::from(i) * 40.0, 200.0, 40.0)))
            .collect()
    }

    fn vertical(
        slots: &[Option<Rect>],
        from: usize,
        current: Option<usize>,
        y: f64,
    ) -> Option<usize> {
        target_slot(
            slots,
            from,
            current,
            Point::new(50.0, y),
            SlotLayout::Linear(Axis::Vertical),
        )
    }

    #[test]
    fn a_row_is_adopted_only_past_its_midpoint() {
        let slots = rows();
        assert_eq!(vertical(&slots, 0, None, 45.0), None);
        assert_eq!(vertical(&slots, 0, None, 65.0), Some(1));
        assert_eq!(vertical(&slots, 2, None, 75.0), None);
        assert_eq!(vertical(&slots, 2, None, 55.0), Some(1));
    }

    #[test]
    fn turning_back_needs_the_midpoint_crossed_the_other_way() {
        let slots = rows();
        assert_eq!(vertical(&slots, 0, Some(2), 75.0), Some(2));
        assert_eq!(vertical(&slots, 0, Some(2), 55.0), Some(1));
        assert_eq!(vertical(&slots, 2, Some(0), 45.0), Some(0));
        assert_eq!(vertical(&slots, 2, Some(0), 65.0), Some(1));
    }

    #[test]
    fn the_home_slot_clears_the_target_and_outside_keeps_it() {
        let slots = rows();
        assert_eq!(vertical(&slots, 0, Some(2), 10.0), None);
        assert_eq!(
            target_slot(
                &slots,
                0,
                Some(2),
                Point::new(500.0, 500.0),
                SlotLayout::Grid
            ),
            Some(2)
        );
    }

    #[test]
    fn a_grid_takes_the_cell_under_the_pointer_whichever_half() {
        let cells = [0.0, 50.0, 100.0].map(|x| Some(Rect::new(x, 0.0, 50.0, 50.0)));
        let at = |x: f64| target_slot(&cells, 0, None, Point::new(x, 25.0), SlotLayout::Grid);
        assert_eq!(at(105.0), Some(2));
        assert_eq!(at(145.0), Some(2));
        assert_eq!(at(10.0), None, "the home cell clears the target");
    }

    #[test]
    fn unmeasured_slots_are_never_hit() {
        let slots = [Some(Rect::new(0.0, 0.0, 10.0, 10.0)), None];
        assert_eq!(
            target_slot(&slots, 0, Some(1), Point::new(5.0, 20.0), SlotLayout::Grid),
            Some(1)
        );
    }

    #[test]
    fn bounds_cover_every_measured_slot() {
        assert_eq!(
            slots_bounds(&rows()),
            Some(Rect::new(0.0, 0.0, 200.0, 120.0))
        );
        assert_eq!(slots_bounds(&[None]), None);
    }

    #[test]
    fn pitch_includes_the_gap_after_a_slot() {
        let rows: Vec<_> = (0..3)
            .map(|i| Some(Rect::new(0.0, f64::from(i) * 46.0, 200.0, 42.0)))
            .collect();
        assert_eq!(slot_pitch(&rows, 0, Axis::Vertical), Some(46.0));
        assert_eq!(slot_pitch(&rows, 2, Axis::Vertical), Some(46.0));
        let single = [Some(Rect::new(0.0, 0.0, 200.0, 42.0))];
        assert_eq!(slot_pitch(&single, 0, Axis::Vertical), Some(42.0));
        assert_eq!(slot_pitch(&single, 9, Axis::Vertical), None);
    }

    #[test]
    fn neighbours_of_any_width_shift_by_the_leaving_items_pitch() {
        // Tabs 60, 120 and 80 wide with 10px gaps.
        let tabs = [
            Some(Rect::new(0.0, 0.0, 60.0, 40.0)),
            Some(Rect::new(70.0, 0.0, 120.0, 40.0)),
            Some(Rect::new(200.0, 0.0, 80.0, 40.0)),
        ];
        let offsets = linear_offsets(&tabs, 0, 2, Axis::Horizontal);
        // After the move the order is 1, 2, 0: tab 1 starts at 0, tab 2 at
        // 130 and tab 0 ends where tab 2 ended (280).
        assert_eq!(
            offsets,
            vec![
                (1, Point::new(-70.0, 0.0)),
                (2, Point::new(-70.0, 0.0)),
                (0, Point::new(220.0, 0.0)),
            ]
        );
        let back = linear_offsets(&tabs, 2, 0, Axis::Horizontal);
        assert_eq!(
            back,
            vec![
                (0, Point::new(90.0, 0.0)),
                (1, Point::new(90.0, 0.0)),
                (2, Point::new(-200.0, 0.0)),
            ]
        );
        assert!(linear_offsets(&tabs, 1, 1, Axis::Horizontal).is_empty());
    }

    #[test]
    fn a_following_item_tracks_the_pointer_but_stays_in_bounds() {
        let tabs = [
            Rect::new(10.0, 0.0, 80.0, 36.0),
            Rect::new(94.0, 0.0, 120.0, 36.0),
            Rect::new(218.0, 0.0, 60.0, 36.0),
        ];
        let bounds = Rect::new(10.0, 0.0, 268.0, 36.0);
        // Grabbed 46px into tab 1.
        let grab = Point::new(46.0, 18.0);
        let follow = |x: f64| {
            follow_offset(
                tabs[1],
                bounds,
                Point::new(x, 18.0),
                grab,
                Some(Axis::Horizontal),
            )
            .x
        };
        assert_eq!(follow(165.0), 25.0);
        assert_eq!(follow(500.0), 64.0, "right edge: 278 - 214");
        assert_eq!(follow(-50.0), -84.0, "left edge: 10 - 94");
        assert_eq!(follow(f64::NAN), 0.0);
        let free = follow_offset(tabs[1], bounds, Point::new(165.0, 40.0), grab, None);
        assert_eq!(free, Point::new(25.0, 0.0), "y is clamped to the 36px rail");
    }
}
