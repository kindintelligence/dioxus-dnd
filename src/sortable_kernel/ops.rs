use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};

use crate::core::{Point, Rect};

use super::types::{DropPlacement, ItemTransform, ReorderEvent, ReorderOutcome, SortableGroupId};

enum SameGroupPlan {
    Permute(Vec<usize>),
    Swap(usize, usize),
    Early(ReorderOutcome),
}

fn dedup_keys_hashed<K: Eq + Hash>(keys: &[K]) -> (Vec<&K>, HashSet<&K>) {
    let mut seen = HashSet::with_capacity(keys.len());
    let mut unique = Vec::with_capacity(keys.len());
    for key in keys {
        if seen.insert(key) {
            unique.push(key);
        }
    }
    (unique, seen)
}

fn plan_single_move_order(len: usize, from: usize, to: usize) -> Vec<usize> {
    let mut order = Vec::with_capacity(len);
    for idx in 0..len {
        if idx != from {
            order.push(idx);
        }
    }
    order.insert(to, from);
    order
}

/// Where one item moves within its own list: the single-item step of the
/// planner, shared with index-based callers (`SortableList`'s `SortEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SingleMove {
    /// Remove the item at `from` and insert it at `to`.
    Move { from: usize, to: usize },
    /// Exchange the items at `from` and `with` ([`DropPlacement::On`]).
    Swap { from: usize, with: usize },
}

/// Plan moving `active` to `target` within `keys`; the outcome when nothing
/// moves (`NoOp`) or an item is missing.
pub(crate) fn plan_single_move<K: PartialEq>(
    keys: &[K],
    active: &K,
    target: &DropPlacement<K>,
) -> Result<SingleMove, ReorderOutcome> {
    let position = |key: &K| keys.iter().position(|item| item == key);
    let from = position(active).ok_or(ReorderOutcome::MissingActive)?;
    let step = match target {
        DropPlacement::On(over) => {
            let with = position(over).ok_or(ReorderOutcome::MissingTarget)?;
            SingleMove::Swap { from, with }
        }
        DropPlacement::Before(over) | DropPlacement::After(over) if over == active => {
            return Err(ReorderOutcome::NoOp);
        }
        DropPlacement::Before(over) => {
            let over = position(over).ok_or(ReorderOutcome::MissingTarget)?;
            let to = if from < over { over - 1 } else { over };
            SingleMove::Move { from, to }
        }
        DropPlacement::After(over) => {
            let over = position(over).ok_or(ReorderOutcome::MissingTarget)?;
            let to = if from < over { over } else { over + 1 };
            SingleMove::Move { from, to }
        }
        DropPlacement::Append => SingleMove::Move {
            from,
            to: keys.len() - 1,
        },
    };
    match step {
        SingleMove::Move { from, to } | SingleMove::Swap { from, with: to } if from == to => {
            Err(ReorderOutcome::NoOp)
        }
        step => Ok(step),
    }
}

fn plan_single_item_same_group<K: PartialEq>(
    keys: &[K],
    active: &K,
    target: &DropPlacement<K>,
) -> SameGroupPlan {
    let Some(from) = keys.iter().position(|item| item == active) else {
        return SameGroupPlan::Early(ReorderOutcome::MissingActive);
    };
    match target {
        DropPlacement::On(over_item) => {
            let Some(over) = keys.iter().position(|item| item == over_item) else {
                return SameGroupPlan::Early(ReorderOutcome::MissingTarget);
            };
            if from == over {
                return SameGroupPlan::Early(ReorderOutcome::NoOp);
            }
            SameGroupPlan::Swap(from, over)
        }
        DropPlacement::Before(over_item) => {
            if over_item == active {
                return SameGroupPlan::Early(ReorderOutcome::NoOp);
            }
            let Some(over) = keys.iter().position(|item| item == over_item) else {
                return SameGroupPlan::Early(ReorderOutcome::MissingTarget);
            };
            let to = if from < over { over - 1 } else { over };
            if to == from {
                return SameGroupPlan::Early(ReorderOutcome::NoOp);
            }
            SameGroupPlan::Permute(plan_single_move_order(keys.len(), from, to))
        }
        DropPlacement::After(over_item) => {
            if over_item == active {
                return SameGroupPlan::Early(ReorderOutcome::NoOp);
            }
            let Some(over) = keys.iter().position(|item| item == over_item) else {
                return SameGroupPlan::Early(ReorderOutcome::MissingTarget);
            };
            let to = if from < over { over } else { over + 1 };
            if to == from {
                return SameGroupPlan::Early(ReorderOutcome::NoOp);
            }
            SameGroupPlan::Permute(plan_single_move_order(keys.len(), from, to))
        }
        DropPlacement::Append => {
            if from + 1 == keys.len() {
                return SameGroupPlan::Early(ReorderOutcome::NoOp);
            }
            SameGroupPlan::Permute(plan_single_move_order(keys.len(), from, keys.len() - 1))
        }
    }
}

fn plan_multi_batch_same_group<K: Eq + Hash>(
    keys: &[K],
    batch: &[&K],
    batch_set: &HashSet<&K>,
    target: &DropPlacement<K>,
) -> SameGroupPlan {
    let mut first_index: HashMap<&K, usize> = HashMap::with_capacity(keys.len());
    for (idx, k) in keys.iter().enumerate() {
        first_index.entry(k).or_insert(idx);
    }

    let mut is_picked = vec![false; keys.len()];
    let mut picked = Vec::with_capacity(batch.len());
    for &key in batch {
        if let Some(&idx) = first_index.get(key) {
            is_picked[idx] = true;
            picked.push(idx);
        }
    }
    if picked.is_empty() {
        return SameGroupPlan::Early(ReorderOutcome::MissingActive);
    }

    let target_orig_idx = match target {
        DropPlacement::Before(over) | DropPlacement::After(over) | DropPlacement::On(over) => {
            if batch_set.contains(over) {
                return SameGroupPlan::Early(ReorderOutcome::NoOp);
            }
            let Some(&idx) = first_index.get(over) else {
                return SameGroupPlan::Early(ReorderOutcome::MissingTarget);
            };
            Some(idx)
        }
        DropPlacement::Append => None,
    };

    let mut remaining = Vec::with_capacity(keys.len() - picked.len());
    let mut target_rem_pos = None;
    for (idx, &was_picked) in is_picked.iter().enumerate() {
        if !was_picked {
            if Some(idx) == target_orig_idx {
                target_rem_pos = Some(remaining.len());
            }
            remaining.push(idx);
        }
    }

    let insert_at = match target {
        DropPlacement::Append => remaining.len(),
        DropPlacement::Before(_) | DropPlacement::On(_) => {
            let Some(pos) = target_rem_pos else {
                return SameGroupPlan::Early(ReorderOutcome::MissingTarget);
            };
            pos
        }
        DropPlacement::After(_) => {
            let Some(pos) = target_rem_pos else {
                return SameGroupPlan::Early(ReorderOutcome::MissingTarget);
            };
            pos + 1
        }
    };

    let mut new_order = remaining;
    new_order.splice(insert_at..insert_at, picked);
    if new_order.iter().enumerate().all(|(i, &orig)| i == orig) {
        return SameGroupPlan::Early(ReorderOutcome::NoOp);
    }
    SameGroupPlan::Permute(new_order)
}

fn plan_same_group_order<K: Eq + Hash>(
    keys: &[K],
    active: &K,
    selected: &[K],
    target: &DropPlacement<K>,
) -> SameGroupPlan {
    let (batch, batch_set) = dedup_keys_hashed(selected);
    if batch.len() <= 1 {
        plan_single_item_same_group(keys, active, target)
    } else {
        plan_multi_batch_same_group(keys, &batch, &batch_set, target)
    }
}

pub(super) fn project_offsets_fast<K, S>(
    items: &[K],
    rects: &HashMap<K, Rect, S>,
    active: &K,
    selected: &[K],
    target: &DropPlacement<K>,
) -> HashMap<K, Point>
where
    K: Clone + Eq + Hash,
    S: BuildHasher,
{
    let mut offsets = HashMap::new();
    match plan_same_group_order(items, active, selected, target) {
        SameGroupPlan::Early(_) => offsets,
        SameGroupPlan::Swap(a, b) => {
            if let (Some(ra), Some(rb)) = (rects.get(&items[a]), rects.get(&items[b])) {
                let da = Point::new(rb.x - ra.x, rb.y - ra.y);
                if da.is_finite() && (da.x != 0.0 || da.y != 0.0) {
                    offsets.insert(items[a].clone(), da);
                }
                let db = Point::new(ra.x - rb.x, ra.y - rb.y);
                if db.is_finite() && (db.x != 0.0 || db.y != 0.0) {
                    offsets.insert(items[b].clone(), db);
                }
            }
            offsets
        }
        SameGroupPlan::Permute(order) => {
            for (new_index, orig_index) in order.into_iter().enumerate() {
                if new_index == orig_index {
                    continue;
                }
                let item = &items[orig_index];
                if let (Some(old), Some(slot)) = (rects.get(item), rects.get(&items[new_index])) {
                    let delta = Point::new(slot.x - old.x, slot.y - old.y);
                    if delta.is_finite() && (delta.x != 0.0 || delta.y != 0.0) {
                        offsets.insert(item.clone(), delta);
                    }
                }
            }
            offsets
        }
    }
}

/// Project a stable-ID insertion by mapping each item to the measured slot
/// it would occupy after the move. Because slots come from real rects, this
/// does not assume a uniform row pitch.
#[must_use]
pub fn project_layout<K, S>(
    items: &[K],
    rects: &HashMap<K, Rect, S>,
    active: &K,
    target: &DropPlacement<K>,
) -> Vec<ItemTransform<K>>
where
    K: Clone + Eq + Hash,
    S: BuildHasher,
{
    let order = match plan_single_item_same_group(items, active, target) {
        SameGroupPlan::Early(_) => return Vec::new(),
        SameGroupPlan::Swap(a, b) => {
            let mut order: Vec<usize> = (0..items.len()).collect();
            order.swap(a, b);
            order
        }
        SameGroupPlan::Permute(order) => order,
    };

    order
        .into_iter()
        .enumerate()
        .filter_map(|(new_index, orig_index)| {
            let item = &items[orig_index];
            let old = rects.get(item)?;
            let slot_id = items.get(new_index)?;
            let slot = rects.get(slot_id)?;
            Some(ItemTransform::new(
                item.clone(),
                Point::new(slot.x - old.x, slot.y - old.y),
            ))
        })
        .collect()
}

fn apply_reorder_with<T, K>(
    items: &mut Vec<T>,
    event: &ReorderEvent<K>,
    matches: impl Fn(&T, &K) -> bool,
) -> ReorderOutcome
where
    K: PartialEq,
{
    if event.from_group != event.to_group {
        return ReorderOutcome::CrossGroup;
    }
    let Some(from) = items.iter().position(|item| matches(item, &event.active)) else {
        return ReorderOutcome::MissingActive;
    };
    match &event.target {
        DropPlacement::On(over_item) => {
            let Some(over) = items.iter().position(|item| matches(item, over_item)) else {
                return ReorderOutcome::MissingTarget;
            };
            if from == over {
                return ReorderOutcome::NoOp;
            }
            items.swap(from, over);
            ReorderOutcome::Applied
        }
        DropPlacement::Before(over_item) => {
            if over_item == &event.active {
                return ReorderOutcome::NoOp;
            }
            let Some(over) = items.iter().position(|item| matches(item, over_item)) else {
                return ReorderOutcome::MissingTarget;
            };
            let to = if from < over { over - 1 } else { over };
            if to == from {
                return ReorderOutcome::NoOp;
            }
            let item = items.remove(from);
            items.insert(to, item);
            ReorderOutcome::Applied
        }
        DropPlacement::After(over_item) => {
            if over_item == &event.active {
                return ReorderOutcome::NoOp;
            }
            let Some(over) = items.iter().position(|item| matches(item, over_item)) else {
                return ReorderOutcome::MissingTarget;
            };
            let to = if from < over { over } else { over + 1 };
            if to == from {
                return ReorderOutcome::NoOp;
            }
            let item = items.remove(from);
            items.insert(to, item);
            ReorderOutcome::Applied
        }
        DropPlacement::Append => {
            if from + 1 == items.len() {
                return ReorderOutcome::NoOp;
            }
            let item = items.remove(from);
            items.push(item);
            ReorderOutcome::Applied
        }
    }
}

fn apply_group_reorder_with<T, K, S>(
    groups: &mut HashMap<SortableGroupId, Vec<T>, S>,
    event: &ReorderEvent<K>,
    matches: impl Fn(&T, &K) -> bool,
) -> ReorderOutcome
where
    K: PartialEq,
    S: BuildHasher,
{
    if event.from_group == event.to_group {
        let Some(items) = groups.get_mut(&event.to_group) else {
            return ReorderOutcome::MissingActive;
        };
        return apply_reorder_with(items, event, matches);
    }

    let Some(from) = groups
        .get(&event.from_group)
        .and_then(|src| src.iter().position(|item| matches(item, &event.active)))
    else {
        return ReorderOutcome::MissingActive;
    };

    if let DropPlacement::On(over) = &event.target {
        let Some(to_pos) = groups
            .get(&event.to_group)
            .and_then(|dst| dst.iter().position(|item| matches(item, over)))
        else {
            return ReorderOutcome::MissingTarget;
        };
        let from_item = groups
            .get_mut(&event.from_group)
            .expect("verified above")
            .swap_remove(from);
        let to_item = std::mem::replace(
            &mut groups.get_mut(&event.to_group).expect("verified above")[to_pos],
            from_item,
        );
        let src = groups.get_mut(&event.from_group).expect("verified above");
        src.push(to_item);
        let last = src.len() - 1;
        src.swap(from, last);
        return ReorderOutcome::Applied;
    }

    // Resolve target index before mutating `from_group` so missing targets leave `groups` untouched.
    let target_index = match &event.target {
        DropPlacement::Append => groups.get(&event.to_group).map_or(0, Vec::len),
        DropPlacement::Before(over) => {
            let Some(pos) = groups
                .get(&event.to_group)
                .and_then(|dst| dst.iter().position(|item| matches(item, over)))
            else {
                return ReorderOutcome::MissingTarget;
            };
            pos
        }
        DropPlacement::After(over) => {
            let Some(pos) = groups
                .get(&event.to_group)
                .and_then(|dst| dst.iter().position(|item| matches(item, over)))
            else {
                return ReorderOutcome::MissingTarget;
            };
            pos + 1
        }
        DropPlacement::On(_) => unreachable!("handled above"),
    };

    let moved = groups
        .get_mut(&event.from_group)
        .expect("verified above")
        .remove(from);
    let dst = groups.entry(event.to_group).or_default();
    dst.insert(target_index.min(dst.len()), moved);
    ReorderOutcome::Applied
}

/// Apply a same-list stable-ID reorder.
pub fn apply_reorder<K: PartialEq>(items: &mut Vec<K>, event: &ReorderEvent<K>) -> ReorderOutcome {
    apply_reorder_with(items, event, |item, key| item == key)
}

/// Apply a same-list reorder to values `T` identified by `key`.
pub fn apply_reorder_by<T, K>(
    items: &mut Vec<T>,
    event: &ReorderEvent<K>,
    key: impl Fn(&T) -> K,
) -> ReorderOutcome
where
    K: PartialEq,
{
    apply_reorder_with(items, event, |item, target| key(item) == *target)
}

/// Apply a same-group or cross-group reorder to a group map of keys `K`.
///
/// Missing active or target items leave `groups` untouched.
pub fn apply_group_reorder<K, S>(
    groups: &mut HashMap<SortableGroupId, Vec<K>, S>,
    event: &ReorderEvent<K>,
) -> ReorderOutcome
where
    K: PartialEq,
    S: BuildHasher,
{
    apply_group_reorder_with(groups, event, |item, key| item == key)
}

/// Apply a same-group or cross-group reorder to a group map of values `T` identified by `key`.
///
/// Missing active or target items leave `groups` untouched.
pub fn apply_group_reorder_by<T, K, S>(
    groups: &mut HashMap<SortableGroupId, Vec<T>, S>,
    event: &ReorderEvent<K>,
    key: impl Fn(&T) -> K,
) -> ReorderOutcome
where
    K: PartialEq,
    S: BuildHasher,
{
    apply_group_reorder_with(groups, event, |item, target| key(item) == *target)
}

fn apply_permutation<T>(items: &mut Vec<T>, new_order: Vec<usize>) {
    let mut slots: Vec<Option<T>> = items.drain(..).map(Some).collect();
    for orig_idx in new_order {
        items.push(slots[orig_idx].take().expect("valid permutation index"));
    }
}

fn apply_multi_reorder_indexed<T, K: Eq + Hash>(
    items: &mut Vec<T>,
    keys: &[K],
    batch: &[&K],
    batch_set: &HashSet<&K>,
    event: &ReorderEvent<K>,
) -> ReorderOutcome {
    match plan_multi_batch_same_group(keys, batch, batch_set, &event.target) {
        SameGroupPlan::Early(outcome) => outcome,
        SameGroupPlan::Swap(a, b) => {
            items.swap(a, b);
            ReorderOutcome::Applied
        }
        SameGroupPlan::Permute(new_order) => {
            apply_permutation(items, new_order);
            ReorderOutcome::Applied
        }
    }
}

fn group_search_order<T, S: BuildHasher>(
    groups: &HashMap<SortableGroupId, Vec<T>, S>,
    from_group: SortableGroupId,
    to_group: SortableGroupId,
) -> Vec<SortableGroupId> {
    let mut search_order = Vec::with_capacity(groups.len());
    if groups.contains_key(&from_group) {
        search_order.push(from_group);
    }
    if to_group != from_group && groups.contains_key(&to_group) {
        search_order.push(to_group);
    }
    let mut rest: Vec<SortableGroupId> = groups
        .keys()
        .copied()
        .filter(|&gid| gid != from_group && gid != to_group)
        .collect();
    rest.sort_unstable();
    search_order.extend(rest);
    search_order
}

#[derive(Clone, Copy)]
struct GroupItemLoc {
    group: SortableGroupId,
    index: usize,
}

struct MultiGroupPlan {
    located: Vec<GroupItemLoc>,
    insert_at: Option<usize>,
}

fn plan_multi_group_batch<K: Eq + Hash>(
    group_slices: &[(SortableGroupId, &[K])],
    batch: &[&K],
    batch_set: &HashSet<&K>,
    event: &ReorderEvent<K>,
) -> Result<MultiGroupPlan, ReorderOutcome> {
    let total_len: usize = group_slices.iter().map(|&(_, keys)| keys.len()).sum();
    let target_key = match &event.target {
        DropPlacement::Before(over) | DropPlacement::After(over) | DropPlacement::On(over) => {
            Some(over)
        }
        DropPlacement::Append => None,
    };

    let mut first_location: HashMap<&K, GroupItemLoc> = HashMap::with_capacity(total_len);
    let mut target_idx_in_to_group = None;
    let mut to_group_len = 0usize;

    for &(gid, keys) in group_slices {
        if gid == event.to_group {
            to_group_len = keys.len();
        }
        for (idx, k) in keys.iter().enumerate() {
            first_location.entry(k).or_insert(GroupItemLoc {
                group: gid,
                index: idx,
            });
            if gid == event.to_group && target_idx_in_to_group.is_none() {
                if let Some(over) = target_key {
                    if k == over {
                        target_idx_in_to_group = Some(idx);
                    }
                }
            }
        }
    }

    let mut located: Vec<GroupItemLoc> = Vec::with_capacity(batch.len());
    for &key in batch {
        if let Some(&loc) = first_location.get(key) {
            located.push(loc);
        }
    }
    if located.is_empty() {
        return Err(ReorderOutcome::MissingActive);
    }

    let target_orig_idx = match &event.target {
        DropPlacement::Before(over) | DropPlacement::After(over) | DropPlacement::On(over) => {
            if batch_set.contains(over) {
                return Err(ReorderOutcome::NoOp);
            }
            let Some(idx) = target_idx_in_to_group else {
                return Err(ReorderOutcome::MissingTarget);
            };
            Some(idx)
        }
        DropPlacement::Append => None,
    };

    let insert_at = target_orig_idx.map(|orig_idx| {
        let removed_before = located
            .iter()
            .filter(|loc| loc.group == event.to_group && loc.index < orig_idx)
            .count();
        let pos = orig_idx - removed_before;
        match &event.target {
            DropPlacement::After(_) => pos + 1,
            DropPlacement::Before(_) | DropPlacement::On(_) | DropPlacement::Append => pos,
        }
    });

    if located.iter().all(|loc| loc.group == event.to_group) {
        let mut is_picked = vec![false; to_group_len];
        for loc in &located {
            is_picked[loc.index] = true;
        }
        let mut new_order = Vec::with_capacity(to_group_len);
        for (idx, &picked_flag) in is_picked.iter().enumerate() {
            if !picked_flag {
                new_order.push(idx);
            }
        }
        let pos = insert_at.unwrap_or(new_order.len());
        new_order.splice(pos..pos, located.iter().map(|loc| loc.index));
        if new_order.iter().enumerate().all(|(i, &orig)| i == orig) {
            return Err(ReorderOutcome::NoOp);
        }
    }

    Ok(MultiGroupPlan { located, insert_at })
}

fn apply_multi_group_extraction<T, S: BuildHasher>(
    groups: &mut HashMap<SortableGroupId, Vec<T>, S>,
    to_group: SortableGroupId,
    plan: MultiGroupPlan,
) -> ReorderOutcome {
    let mut pools: HashMap<SortableGroupId, Vec<Option<T>>> = HashMap::new();
    for loc in &plan.located {
        pools.entry(loc.group).or_insert_with(|| {
            groups
                .get_mut(&loc.group)
                .expect("located group exists")
                .drain(..)
                .map(Some)
                .collect()
        });
    }
    let mut extracted: Vec<T> = Vec::with_capacity(plan.located.len());
    for loc in &plan.located {
        let pool = pools.get_mut(&loc.group).expect("touched group exists");
        extracted.push(pool[loc.index].take().expect("unique located element"));
    }
    for (gid, pool) in pools {
        let vec = groups.get_mut(&gid).expect("touched group exists");
        vec.extend(pool.into_iter().flatten());
    }

    let dst = groups.entry(to_group).or_default();
    let pos = plan.insert_at.map_or(dst.len(), |p| p.min(dst.len()));
    dst.splice(pos..pos, extracted);
    ReorderOutcome::Applied
}

/// Apply a single-item or multi-select batch [`ReorderEvent`] to a same-list collection of keys `K`.
///
/// Delegates to [`apply_reorder`] when `event.selected.len() <= 1`. For multi-item batches,
/// duplicates are removed while preserving order, targets inside the batch return
/// [`ReorderOutcome::NoOp`], missing targets leave `items` untouched, and
/// [`DropPlacement::On`] inserts the batch contiguously immediately before `over`.
pub fn apply_multi_reorder<K: Eq + Hash>(
    items: &mut Vec<K>,
    event: &ReorderEvent<K>,
) -> ReorderOutcome {
    let (batch, batch_set) = dedup_keys_hashed(&event.selected);
    if batch.len() <= 1 {
        return apply_reorder_with(items, event, |item, key| item == key);
    }
    if event.from_group != event.to_group {
        return ReorderOutcome::CrossGroup;
    }
    let plan = plan_multi_batch_same_group(items, &batch, &batch_set, &event.target);
    match plan {
        SameGroupPlan::Early(outcome) => outcome,
        SameGroupPlan::Swap(a, b) => {
            items.swap(a, b);
            ReorderOutcome::Applied
        }
        SameGroupPlan::Permute(new_order) => {
            apply_permutation(items, new_order);
            ReorderOutcome::Applied
        }
    }
}

/// Apply a single-item or multi-select batch [`ReorderEvent`] to a same-list collection of
/// values `T` identified by `key`.
///
/// Delegates to [`apply_reorder_by`] when `event.selected.len() <= 1`. For multi-item batches,
/// duplicates are removed while preserving order, targets inside the batch return
/// [`ReorderOutcome::NoOp`], missing targets leave `items` untouched, and
/// [`DropPlacement::On`] inserts the batch contiguously immediately before `over`.
pub fn apply_multi_reorder_by<T, K>(
    items: &mut Vec<T>,
    event: &ReorderEvent<K>,
    key: impl Fn(&T) -> K,
) -> ReorderOutcome
where
    K: Eq + Hash,
{
    let (batch, batch_set) = dedup_keys_hashed(&event.selected);
    if batch.len() <= 1 {
        return apply_reorder_with(items, event, |item, target| key(item) == *target);
    }
    if event.from_group != event.to_group {
        return ReorderOutcome::CrossGroup;
    }
    let keys: Vec<K> = items.iter().map(key).collect();
    apply_multi_reorder_indexed(items, &keys, &batch, &batch_set, event)
}

/// Apply a single-item or multi-select batch [`ReorderEvent`] to a group map of keys `K`.
///
/// Delegates to [`apply_group_reorder`] when `event.selected.len() <= 1`. For multi-item
/// batches, elements are extracted across groups in batch order, targets inside the batch return
/// [`ReorderOutcome::NoOp`], missing targets leave `groups` untouched, and
/// [`DropPlacement::On`] inserts the batch contiguously immediately before `over`.
pub fn apply_multi_group_reorder<K, S>(
    groups: &mut HashMap<SortableGroupId, Vec<K>, S>,
    event: &ReorderEvent<K>,
) -> ReorderOutcome
where
    K: Eq + Hash,
    S: BuildHasher,
{
    let (batch, batch_set) = dedup_keys_hashed(&event.selected);
    if batch.len() <= 1 {
        return apply_group_reorder_with(groups, event, |item, key| item == key);
    }
    let search_order = group_search_order(groups, event.from_group, event.to_group);
    let plan = {
        let group_slices: Vec<(SortableGroupId, &[K])> = search_order
            .iter()
            .filter_map(|&gid| groups.get(&gid).map(|items| (gid, items.as_slice())))
            .collect();
        plan_multi_group_batch(&group_slices, &batch, &batch_set, event)
    };
    match plan {
        Ok(plan) => apply_multi_group_extraction(groups, event.to_group, plan),
        Err(outcome) => outcome,
    }
}

/// Apply a single-item or multi-select batch [`ReorderEvent`] to a group map of values `T`
/// identified by `key`.
///
/// Delegates to [`apply_group_reorder_by`] when `event.selected.len() <= 1`. For multi-item
/// batches, elements are extracted across groups in batch order, targets inside the batch return
/// [`ReorderOutcome::NoOp`], missing targets leave `groups` untouched, and
/// [`DropPlacement::On`] inserts the batch contiguously immediately before `over`.
pub fn apply_multi_group_reorder_by<T, K, S>(
    groups: &mut HashMap<SortableGroupId, Vec<T>, S>,
    event: &ReorderEvent<K>,
    key: impl Fn(&T) -> K,
) -> ReorderOutcome
where
    K: Eq + Hash,
    S: BuildHasher,
{
    let (batch, batch_set) = dedup_keys_hashed(&event.selected);
    if batch.len() <= 1 {
        return apply_group_reorder_with(groups, event, |item, target| key(item) == *target);
    }
    let search_order = group_search_order(groups, event.from_group, event.to_group);
    let extracted_keys: Vec<(SortableGroupId, Vec<K>)> = search_order
        .iter()
        .filter_map(|&gid| {
            groups
                .get(&gid)
                .map(|items| (gid, items.iter().map(&key).collect()))
        })
        .collect();
    let plan = {
        let group_slices: Vec<(SortableGroupId, &[K])> = extracted_keys
            .iter()
            .map(|(gid, keys)| (*gid, keys.as_slice()))
            .collect();
        plan_multi_group_batch(&group_slices, &batch, &batch_set, event)
    };
    match plan {
        Ok(plan) => apply_multi_group_extraction(groups, event.to_group, plan),
        Err(outcome) => outcome,
    }
}
