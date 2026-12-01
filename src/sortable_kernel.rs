//! Stable-ID sortable primitives built on the shared drag-and-drop core.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::components::{
    current_settle_token, duration_ms, merge_style_invariant_last, peek_settle_token,
    protect_attributes, render_element_tag, retarget_settle_node, set_or_push_attr, FlatDropZone,
    DRAGGABLE_INVARIANT_STYLE_PROPS, DRAGGABLE_PROTECTED_ATTRS,
};
use crate::core::types::{define_auto_id, DragGeneration, AUTO_ID_BASE};
use crate::core::{
    use_draggable_attrs, use_drop_zone_attrs, use_joined_window, use_zone_id, use_zone_registry,
    ActivationPolicy, Axis, Direction, DndContext, DndEvent, DndProvider, DragMode, DragModifier,
    DragOverlay, DragSnapshot, DraggableOptions, DropOutcome, DropQuery, DropZoneOptions, Edge,
    EdgeSet, ElementTag, JoinedWindow, ParentZone, Point, Rect, ReleasePolicy, SettleConfig,
    SettleGeneration, TouchSense, ZoneId, ZoneRegistry,
};
use crate::multiselect::Selection;

static NEXT_GROUP: AtomicU64 = AtomicU64::new(AUTO_ID_BASE);

/// Marker trait for stable item identifiers in [`SortableProvider`],
/// [`SortableGroup`], [`SortableCollection`], and [`SortableItem`].
///
/// Blanket-implemented for every `K: Clone + Eq + Hash + 'static`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as a `dioxus-dnd` sortable key",
    label = "sortable keys must implement `Clone + Eq + Hash + 'static`",
    note = "derive `#[derive(Clone, PartialEq, Eq, Hash)]` on `{Self}` (or use an integer / `String` id)"
)]
pub trait SortableKey: Clone + Eq + Hash + 'static {}

impl<K: Clone + Eq + Hash + 'static> SortableKey for K {}

fn checked_render_keys<K, F>(items: &[K], mut render_key: F) -> Vec<String>
where
    K: Clone + Eq + Hash,
    F: FnMut(K) -> String,
{
    let mut ids = HashSet::with_capacity(items.len());
    for item in items {
        assert!(
            ids.insert(item),
            "SortableCollection item ids must be unique"
        );
    }
    let rendered: Vec<String> = items.iter().cloned().map(&mut render_key).collect();
    let mut keys = HashSet::with_capacity(rendered.len());
    for key in &rendered {
        assert!(
            keys.insert(key.as_str()),
            "SortableCollection render keys must be unique"
        );
    }
    rendered
}

define_auto_id! {
    pub struct SortableGroupId {
        counter: NEXT_GROUP,
        label: "sortable group",
    }
}

impl SortableGroupId {
    #[must_use]
    pub const fn get(self) -> u64 {
        self.as_u64()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SortablePayload<K> {
    pub group: SortableGroupId,
    pub item: K,
    /// Item position at pickup time.
    pub position: usize,
    /// Selected item keys dragged together as a batch (empty for single-item drags).
    pub selected: Vec<K>,
}

impl<K> SortablePayload<K> {
    #[must_use]
    pub const fn new(group: SortableGroupId, item: K, position: usize) -> Self {
        Self {
            group,
            item,
            position,
            selected: Vec::new(),
        }
    }

    /// Attach a batch of selected item keys to this drag payload.
    #[must_use]
    pub fn with_selected(mut self, selected: Vec<K>) -> Self {
        self.selected = selected;
        self
    }

    /// Number of items carried by this drag (at least `1`).
    #[must_use]
    pub const fn count(&self) -> usize {
        let len = self.selected.len();
        if len > 1 {
            len
        } else {
            1
        }
    }

    /// Effective items carried by this drag: `selected` when non-empty, otherwise `[item]`.
    #[must_use]
    pub fn dragged_items(&self) -> Vec<K>
    where
        K: Clone,
    {
        if self.selected.is_empty() {
            vec![self.item.clone()]
        } else {
            self.selected.clone()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Placement {
    Before,
    After,
    On,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum SortStrategy {
    #[default]
    LinearVertical,
    LinearHorizontal,
    GridInsert,
    GridSwap,
}

impl SortStrategy {
    #[must_use]
    pub const fn linear(axis: Axis) -> Self {
        match axis {
            Axis::Vertical => Self::LinearVertical,
            Axis::Horizontal => Self::LinearHorizontal,
        }
    }

    #[must_use]
    const fn edges(self) -> Option<EdgeSet> {
        match self {
            Self::LinearVertical => Some(EdgeSet::Vertical),
            Self::LinearHorizontal | Self::GridInsert => Some(EdgeSet::Horizontal),
            Self::GridSwap => None,
        }
    }

    #[must_use]
    const fn placement(self, edge: Option<Edge>) -> Placement {
        if matches!(self, Self::GridSwap) {
            return Placement::On;
        }
        match edge {
            Some(Edge::Top | Edge::Left) => Placement::Before,
            Some(Edge::Bottom | Edge::Right) | None => Placement::After,
        }
    }
}

#[must_use]
fn item_drop_placement(
    strategy: SortStrategy,
    mode: DragMode,
    active_group: SortableGroupId,
    target_group: SortableGroupId,
    active_position: usize,
    target_position: usize,
    edge: Option<Edge>,
) -> Placement {
    if strategy == SortStrategy::GridSwap {
        return Placement::On;
    }
    if mode != DragMode::Keyboard {
        return strategy.placement(edge);
    }
    if active_group != target_group {
        return Placement::Before;
    }
    if active_position > target_position {
        Placement::Before
    } else {
        Placement::After
    }
}

/// Target placement for a stable-ID sortable drop.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DropPlacement<K> {
    /// Insert immediately before `K`.
    Before(K),
    /// Insert immediately after `K`.
    After(K),
    /// Swap with `K`.
    On(K),
    /// Append to the end of the group.
    Append,
}

impl<K> DropPlacement<K> {
    #[must_use]
    pub const fn from_item(item: K, placement: Placement) -> Self {
        match placement {
            Placement::Before => Self::Before(item),
            Placement::After => Self::After(item),
            Placement::On => Self::On(item),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReorderEvent<K> {
    pub active: K,
    pub from_group: SortableGroupId,
    pub to_group: SortableGroupId,
    pub target: DropPlacement<K>,
    /// Selected item keys moved together as a batch (empty for single-item reorders).
    pub selected: Vec<K>,
}

impl<K> ReorderEvent<K> {
    #[must_use]
    pub const fn new(
        active: K,
        from_group: SortableGroupId,
        to_group: SortableGroupId,
        target: DropPlacement<K>,
    ) -> Self {
        Self {
            active,
            from_group,
            to_group,
            target,
            selected: Vec::new(),
        }
    }

    /// Attach a batch of selected item keys to this reorder event.
    #[must_use]
    pub fn with_selected(mut self, selected: Vec<K>) -> Self {
        self.selected = selected;
        self
    }

    /// Effective items moved by this event: `selected` when non-empty, otherwise `[active]`.
    #[must_use]
    pub fn moved_items(&self) -> Vec<K>
    where
        K: Clone,
    {
        if self.selected.is_empty() {
            vec![self.active.clone()]
        } else {
            self.selected.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ItemTransform<K> {
    pub id: K,
    pub offset: Point,
}

impl<K> ItemTransform<K> {
    #[must_use]
    pub const fn new(id: K, offset: Point) -> Self {
        Self { id, offset }
    }
}

/// Outcome of applying a [`ReorderEvent`] to a local collection via [`apply_reorder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReorderOutcome {
    /// The collection was mutated to reflect the reorder.
    Applied,
    /// The item was already at the requested position.
    NoOp,
    /// `from_group` and `to_group` differed; handle cross-group moves at the parent level.
    CrossGroup,
    /// The `active` item id was not present in the collection.
    MissingActive,
    /// The target item id in [`DropPlacement`] was not present in the collection.
    MissingTarget,
}

impl ReorderOutcome {
    #[must_use]
    pub const fn is_applied(self) -> bool {
        matches!(self, Self::Applied)
    }
}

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

fn project_offsets_fast<K, S>(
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

/// Grab the nearest `DndContext<SortablePayload<K>>` provided by an ancestor
/// [`SortableProvider`].
///
/// # Panics
/// Panics if no ancestor [`SortableProvider`] exists for key type `K`.
#[must_use]
pub fn use_sortable_dnd<K: Clone + 'static>() -> DndContext<SortablePayload<K>> {
    use_hook(|| {
        if let Some(ctx) = try_consume_context::<DndContext<SortablePayload<K>>>() {
            return ctx;
        }
        let ty = std::any::type_name::<K>();
        if try_consume_context::<DndContext<K>>().is_some() {
            panic!(
                "use_sortable_dnd::<{ty}>() found no `SortableProvider::<{ty}>`, but a \
                 `DndProvider<{ty}>` IS active in an ancestor component. \
                 Wrap sortable groups in `SortableProvider::<{ty}> {{ ... }}` (or call \
                 `use_dnd::<{ty}>()` for raw `DndProvider<{ty}>` drags)."
            );
        }
        panic!(
            "use_sortable_dnd::<{ty}>() called outside a `SortableProvider::<{ty}>`. \
             Wrap this component in `SortableProvider::<{ty}> {{ ... }}`. \
             Note: hooks run before a component's RSX returns, so `use_sortable_dnd` must be \
             called in a child component of `SortableProvider` — or use \
             `SortableOverlay::<{ty}> {{ render }}` / `SortableProvider::<{ty}> {{ on_event }}`."
        );
    })
}

/// Fallible counterpart to [`use_sortable_dnd`].
#[must_use]
pub fn try_use_sortable_dnd<K: Clone + 'static>() -> Option<DndContext<SortablePayload<K>>> {
    use_hook(try_consume_context)
}

fn current_over_zone<T: Clone + 'static>(
    dnd: &DndContext<T>,
    joined: Option<JoinedWindow<T>>,
) -> Option<ZoneId> {
    match joined {
        Some(j) => j
            .world
            .over_location()
            .filter(|loc| loc.window == j.key)
            .map(|loc| loc.zone),
        None => dnd.over(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Revision(u64);

impl Revision {
    fn bump(&mut self) {
        self.0 = self.0.wrapping_add(1);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MountedItem {
    position: usize,
    zone: ZoneId,
}

#[derive(Debug, Clone)]
struct OrderedItem<K> {
    key: K,
    position: usize,
    zone: ZoneId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ItemSlot<K> {
    key: K,
    position: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DropTargetRecord {
    generation: SettleGeneration,
    group: SortableGroupId,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct LivePreviewOffset {
    offset: Point,
    transition_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ItemSettleState {
    auto_settling: bool,
    primary_settle_token: Option<SettleGeneration>,
}

impl ItemSettleState {
    const IDLE: Self = Self {
        auto_settling: false,
        primary_settle_token: None,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettleVisibility {
    Unchanged,
    Hidden,
    Inherit,
}

impl SettleVisibility {
    const fn css_decl(self) -> Option<&'static str> {
        match self {
            Self::Unchanged => None,
            Self::Hidden => Some(" visibility: hidden;"),
            Self::Inherit => Some(" visibility: inherit;"),
        }
    }

    const fn overrides_visibility(self) -> bool {
        !matches!(self, Self::Unchanged)
    }
}

#[derive(Clone)]
struct ProjectedOffsets<K>(Rc<HashMap<K, Point>>);

impl<K> Default for ProjectedOffsets<K> {
    fn default() -> Self {
        Self(Rc::new(HashMap::new()))
    }
}

impl<K: Eq + Hash> PartialEq for ProjectedOffsets<K> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

#[derive(Clone)]
struct SelectedSet<K>(Rc<HashSet<K>>);

impl<K> Default for SelectedSet<K> {
    fn default() -> Self {
        Self(Rc::new(HashSet::new()))
    }
}

impl<K: Eq + Hash> PartialEq for SelectedSet<K> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

#[derive(Clone)]
struct SelectedBatch<K>(Rc<Vec<K>>);

impl<K> Default for SelectedBatch<K> {
    fn default() -> Self {
        Self(Rc::new(Vec::new()))
    }
}

impl<K: PartialEq> PartialEq for SelectedBatch<K> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CachedPlacement {
    Slot { index: usize, placement: Placement },
    Append,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProjectedPlacementKey {
    drag_gen: Option<DragGeneration>,
    mounted_rev: Revision,
    base_rects_rev: Revision,
    placement: CachedPlacement,
}

fn use_synced_signal<V: PartialEq + 'static>(value: V) -> Signal<V> {
    let mut initial = Some(value);
    let mut sig = use_signal(|| initial.take().expect("initial signal value"));
    if let Some(next) = initial {
        if *sig.peek() != next {
            sig.set(next);
        }
    }
    sig
}

struct LastDropTargetGroup<K: SortableKey> {
    slot: CopyValue<Option<DropTargetRecord>>,
    marker: std::marker::PhantomData<K>,
}

impl<K: SortableKey> Copy for LastDropTargetGroup<K> {}
impl<K: SortableKey> Clone for LastDropTargetGroup<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: SortableKey> LastDropTargetGroup<K> {
    fn new() -> Self {
        Self {
            slot: CopyValue::new(None),
            marker: std::marker::PhantomData,
        }
    }

    fn record(&self, token: Option<SettleGeneration>, group: SortableGroupId) {
        let mut slot = self.slot;
        let _ = slot.try_write().map(|mut v| {
            *v = token.map(|generation| DropTargetRecord { generation, group });
        });
    }

    fn group_for(&self, token: SettleGeneration) -> Option<SortableGroupId> {
        self.slot
            .try_read()
            .ok()
            .and_then(|v| *v)
            .filter(|rec| rec.generation == token)
            .map(|rec| rec.group)
    }

    fn clear(&self) {
        if self.slot.try_read().is_ok_and(|v| v.is_some()) {
            let mut slot = self.slot;
            let _ = slot.try_write().map(|mut v| *v = None);
        }
    }
}

struct LivePreviewCache<K> {
    drag_gen: Option<DragGeneration>,
    synced: bool,
    mounted_rev: Revision,
    base_rects_rev: Revision,
    has_missing_base_rects: bool,
    ordered: Vec<OrderedItem<K>>,
    ordered_ids: Vec<K>,
    zone_to_index: HashMap<ZoneId, usize>,
    base_group_origin: Option<Point>,
    base_rects: HashMap<K, Rect>,
    last_placement: Option<CachedPlacement>,
}

impl<K> LivePreviewCache<K> {
    fn new() -> Self {
        Self {
            drag_gen: None,
            synced: false,
            mounted_rev: Revision::default(),
            base_rects_rev: Revision::default(),
            has_missing_base_rects: false,
            ordered: Vec::new(),
            ordered_ids: Vec::new(),
            zone_to_index: HashMap::new(),
            base_group_origin: None,
            base_rects: HashMap::new(),
            last_placement: None,
        }
    }

    fn clear(&mut self) {
        self.drag_gen = None;
        self.synced = false;
        self.mounted_rev = Revision::default();
        self.base_rects_rev = Revision::default();
        self.has_missing_base_rects = false;
        self.ordered.clear();
        self.ordered_ids.clear();
        self.zone_to_index.clear();
        self.base_group_origin = None;
        self.base_rects.clear();
        self.last_placement = None;
    }
}

impl<K: SortableKey> LivePreviewCache<K> {
    /// Synchronize ordered item index and frozen untranslated base rects for
    /// `current_gen`. Steady-state intra-drag calls are `O(1)` with zero clones.
    fn sync(
        &mut self,
        current_gen: Option<DragGeneration>,
        current_group_origin: Option<Point>,
        current_mounted_rev: Revision,
        mounted_items: &CopyValue<HashMap<K, MountedItem>>,
        registry: &ZoneRegistry<SortablePayload<K>>,
    ) -> Point {
        if self.drag_gen != current_gen {
            self.clear();
            self.drag_gen = current_gen;
            self.base_group_origin = current_group_origin;
        } else if self.base_group_origin.is_none() {
            self.base_group_origin = current_group_origin;
        }

        let delta = match (self.base_group_origin, current_group_origin) {
            (Some(initial), Some(current)) => current - initial,
            _ => Point::default(),
        };

        if !self.synced || self.mounted_rev != current_mounted_rev {
            self.ordered = ordered_items_from(mounted_items);
            self.ordered_ids.clear();
            self.ordered_ids.reserve(self.ordered.len());
            self.zone_to_index.clear();
            self.zone_to_index.reserve(self.ordered.len());
            for (idx, item) in self.ordered.iter().enumerate() {
                self.ordered_ids.push(item.key.clone());
                self.zone_to_index.insert(item.zone, idx);
            }
            self.mounted_rev = current_mounted_rev;
            self.synced = true;
            self.last_placement = None;
            self.has_missing_base_rects = self.fill_missing_base_rects(delta, registry);
        } else if self.has_missing_base_rects {
            self.has_missing_base_rects = self.fill_missing_base_rects(delta, registry);
        }

        delta
    }

    fn fill_missing_base_rects(
        &mut self,
        delta: Point,
        registry: &ZoneRegistry<SortablePayload<K>>,
    ) -> bool {
        let neg_delta = Point::new(-delta.x, -delta.y);
        let mut inserted = false;
        let mut still_missing = false;
        for item in &self.ordered {
            if !self.base_rects.contains_key(&item.key) {
                match registry.cached_rect(item.zone) {
                    Some(rect) if rect.is_finite() => {
                        self.base_rects
                            .insert(item.key.clone(), rect.translate(neg_delta));
                        inserted = true;
                    }
                    _ => {
                        still_missing = true;
                    }
                }
            }
        }
        if inserted {
            self.base_rects_rev.bump();
        }
        still_missing
    }
}

fn ordered_items_from<K: SortableKey>(
    mounted_items: &CopyValue<HashMap<K, MountedItem>>,
) -> Vec<OrderedItem<K>> {
    let Ok(map) = mounted_items.try_read() else {
        return Vec::new();
    };
    let mut entries: Vec<OrderedItem<K>> = map
        .iter()
        .map(|(k, item)| OrderedItem {
            key: k.clone(),
            position: item.position,
            zone: item.zone,
        })
        .collect();
    entries.sort_unstable_by_key(|item| (item.position, item.zone));
    entries
}

fn compute_selected_batch_from_items<K: SortableKey>(
    mounted_items: &CopyValue<HashMap<K, MountedItem>>,
    items: Vec<K>,
) -> Vec<K> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut seen: HashSet<&K> = HashSet::with_capacity(items.len());
    let mut in_group: Vec<(usize, MountedItem)> = Vec::new();
    let mut outside_group: Vec<usize> = Vec::new();
    if let Ok(map) = mounted_items.try_read() {
        for (idx, key) in items.iter().enumerate() {
            if seen.insert(key) {
                if let Some(&item) = map.get(key) {
                    in_group.push((idx, item));
                } else {
                    outside_group.push(idx);
                }
            }
        }
    } else {
        for (idx, key) in items.iter().enumerate() {
            if seen.insert(key) {
                outside_group.push(idx);
            }
        }
    }
    drop(seen);
    in_group.sort_unstable_by_key(|&(_, item)| (item.position, item.zone));
    let mut slots: Vec<Option<K>> = items.into_iter().map(Some).collect();
    let mut batch = Vec::with_capacity(in_group.len() + outside_group.len());
    for (idx, _) in in_group {
        batch.push(slots[idx].take().expect("unique selected index"));
    }
    for idx in outside_group {
        batch.push(slots[idx].take().expect("unique selected index"));
    }
    batch
}

fn pointer_over_selected_peer<K: SortableKey>(
    mounted_items: &CopyValue<HashMap<K, MountedItem>>,
    registry: &ZoneRegistry<SortablePayload<K>>,
    selected: &[K],
    point: Point,
) -> bool {
    if selected.len() <= 1 {
        return false;
    }
    let Ok(map) = mounted_items.try_read() else {
        return false;
    };
    selected.iter().any(|key| {
        map.get(key)
            .and_then(|item| registry.cached_rect(item.zone))
            .is_some_and(|rect| rect.contains(point))
    })
}

struct GroupContext<K: SortableKey> {
    id: SortableGroupId,
    zone: ZoneId,
    strategy: Signal<SortStrategy>,
    activation: Signal<Option<ActivationPolicy>>,
    accepts: Signal<Option<Callback<SortablePayload<K>, bool>>>,
    priority: Signal<i32>,
    on_reorder: Callback<ReorderEvent<K>>,
    selection: Signal<Option<Selection<K>>>,
    selected_set: Memo<SelectedSet<K>>,
    selected_batch: Memo<SelectedBatch<K>>,
    live_preview: Signal<bool>,
    transition: Signal<Duration>,
    projected_offsets: Memo<ProjectedOffsets<K>>,
    mounted_items: CopyValue<HashMap<K, MountedItem>>,
    mounted_rev: CopyValue<Revision>,
    batch_mounted_rev: CopyValue<Revision>,
    positions_rev: Signal<Revision>,
}

impl<K: SortableKey> Copy for GroupContext<K> {}
impl<K: SortableKey> Clone for GroupContext<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: SortableKey> GroupContext<K> {
    fn ordered_items(&self) -> Vec<OrderedItem<K>> {
        ordered_items_from(&self.mounted_items)
    }

    fn ordered_keys(&self) -> Vec<K> {
        self.ordered_items().into_iter().map(|i| i.key).collect()
    }

    fn bump_mounted_rev(&mut self) {
        if let Ok(mut rev) = self.mounted_rev.try_write() {
            rev.bump();
        }
    }

    fn bump_positions_rev(&mut self) {
        let next = self.positions_rev.try_peek().map(|r| {
            let mut next = *r;
            next.bump();
            next
        });
        if let Ok(next) = next {
            if let Ok(mut rev) = self.positions_rev.try_write() {
                *rev = next;
            }
        }
    }

    fn selected_batch_for(&self, id: &K) -> Vec<K> {
        let sel_set = self.selected_set.read();
        if !sel_set.0.contains(id) {
            return Vec::new();
        }
        let mounted_rev = self.mounted_rev.try_read().map(|r| *r).unwrap_or_default();
        let batch_rev = self
            .batch_mounted_rev
            .try_read()
            .map(|r| *r)
            .unwrap_or_default();
        if mounted_rev == batch_rev {
            (*self.selected_batch.read().0).clone()
        } else {
            let Some(sel) = *self.selection.peek() else {
                return Vec::new();
            };
            compute_selected_batch_from_items(&self.mounted_items, sel.items())
        }
    }
}

const SORTABLE_ITEM_EXTRA_PROTECTED_ATTRS: &[&str] = &[
    "data-sortable-item",
    "data-selected",
    "data-settling",
    "data-dnd-motion",
    "data-active",
    "data-over",
    "data-rejected",
    "data-edge",
];

const SORTABLE_ITEM_SETTLE_STYLE_PROPS: &[&str] = &[
    "touch-action",
    "user-select",
    "-webkit-user-select",
    "-webkit-touch-callout",
    "visibility",
];

const SORTABLE_ITEM_MOTION_STYLE_PROPS: &[&str] = &[
    "touch-action",
    "user-select",
    "-webkit-user-select",
    "-webkit-touch-callout",
    "transform",
    "transition",
];

const SORTABLE_ITEM_MOTION_SETTLE_STYLE_PROPS: &[&str] = &[
    "touch-action",
    "user-select",
    "-webkit-user-select",
    "-webkit-touch-callout",
    "visibility",
    "transform",
    "transition",
];

#[component]
fn ProvideParentZone(zone_id: ZoneId, children: Element) -> Element {
    use_context_provider(|| ParentZone(zone_id));
    rsx! { {children} }
}

/// Screen-reader announcement region wired to an enclosing [`SortableProvider`].
#[component]
pub fn SortableLiveRegion<K: SortableKey>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<K>,
) -> Element {
    let _ = phantom;
    rsx! {
        crate::a11y::LiveRegion::<SortablePayload<K>> {}
    }
}

/// Floating drag overlay scoped to an enclosing [`SortableProvider`].
///
/// Thin wrapper over [`crate::core::DragOverlay`] that avoids naming
/// [`SortablePayload`] at call sites.
#[component]
pub fn SortableOverlay<K: SortableKey>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<K>,
    /// Optional drop-settle glide configuration. Disabled (`None`) by default.
    #[props(default, into)]
    settle: Option<SettleConfig>,
    /// Size the ghost to the grabbed element's measured rect. Off by default.
    #[props(default)]
    match_source: bool,
    /// Position modifiers applied in chain order to the overlay's top-left anchor.
    #[props(default)]
    modifiers: Vec<DragModifier>,
    /// Render callback receiving the active (or settling) [`SortablePayload`].
    #[props(default)]
    render: Option<Callback<SortablePayload<K>, Element>>,
    /// Render callback receiving the active drag's [`DragSnapshot`].
    #[props(default)]
    render_snapshot: Option<Callback<DragSnapshot<SortablePayload<K>>, Element>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    #[props(default)] children: Element,
) -> Element {
    let _ = phantom;
    rsx! {
        DragOverlay::<SortablePayload<K>> {
            settle,
            match_source,
            modifiers,
            render,
            render_snapshot,
            attributes,
            {children}
        }
    }
}

/// Shared provider for one or more sortable groups. Place sibling groups
/// under the same provider to enable cross-group moves.
#[component]
pub fn SortableProvider<K: SortableKey>(
    #[props(default)] phantom: std::marker::PhantomData<K>,
    /// Layout direction: `Direction::Rtl` mirrors keyboard navigation and
    /// spatial zone ordering to follow the visual right-to-left flow.
    #[props(default)]
    dir: Direction,
    /// Collision detector, recovery radius, and sticky-hover behavior for
    /// this provider's zones.
    #[props(default)]
    release: ReleasePolicy<SortablePayload<K>>,
    /// Optional drag lifecycle observer forwarded to [`DndProvider`].
    #[props(default)]
    on_event: Option<EventHandler<DndEvent<SortablePayload<K>>>>,
    /// Mount a screen-reader [`SortableLiveRegion`] automatically inside this provider.
    /// Defaults to `false` so existing apps with an explicit live region do not duplicate it.
    #[props(default)]
    live_region: bool,
    children: Element,
) -> Element {
    let _ = phantom;
    use_context_provider(LastDropTargetGroup::<K>::new);
    rsx! {
        DndProvider::<SortablePayload<K>> {
            dir,
            release,
            on_event,
            if live_region {
                crate::a11y::LiveRegion::<SortablePayload<K>> {}
            }
            {children}
        }
    }
}

/// Provide one stable-ID sortable group and a layout boundary for its
/// [`SortableItem`] children.
#[component]
pub fn SortableGroup<K: SortableKey>(
    on_reorder: EventHandler<ReorderEvent<K>>,
    #[props(default)] id: Option<SortableGroupId>,
    #[props(default)] label: Option<String>,
    #[props(default)] strategy: SortStrategy,
    #[props(default)] activation: Option<ActivationPolicy>,
    /// Optional filter gating drops onto this group and all of its [`SortableItem`] children
    /// (for example, WIP limits or category rules).
    #[props(default)]
    accepts: Option<Callback<SortablePayload<K>, bool>>,
    /// Collision priority for overlapping or competing groups (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// Optional multi-select state shared across one or more sortable groups.
    #[props(default)]
    selection: Option<Selection<K>>,
    /// Opt-in live layout preview translating displaced non-dragged items mid-drag.
    #[props(default)]
    live_preview: bool,
    /// Transition duration for `live_preview` item shifts (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
    /// Semantic HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let auto_group_id = use_hook(SortableGroupId::auto);
    let group_id = id.unwrap_or(auto_group_id);
    let mut label = label;
    let mut activation = activation;
    let mut attributes = Some(attributes);
    let mut children = Some(children);
    rsx! {
        for keyed_group_id in [group_id] {
            SortableGroupInstance::<K> {
                key: "{keyed_group_id}",
                group_id: keyed_group_id,
                label: label.take(),
                strategy,
                activation: activation.take(),
                accepts,
                priority,
                selection,
                live_preview,
                transition,
                as_tag,
                on_reorder,
                attributes: attributes.take().unwrap_or_default(),
                {children.take().unwrap_or_else(VNode::empty)}
            }
        }
    }
}

#[component]
fn SortableGroupInstance<K: SortableKey>(
    group_id: SortableGroupId,
    label: Option<String>,
    strategy: SortStrategy,
    activation: Option<ActivationPolicy>,
    accepts: Option<Callback<SortablePayload<K>, bool>>,
    priority: i32,
    selection: Option<Selection<K>>,
    live_preview: bool,
    transition: Duration,
    as_tag: ElementTag,
    on_reorder: EventHandler<ReorderEvent<K>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let dnd = use_sortable_dnd::<K>();
    let joined = use_joined_window::<SortablePayload<K>>();
    let registry = use_zone_registry::<SortablePayload<K>>();
    let last_drop_target = try_use_context::<LastDropTargetGroup<K>>();
    let zone = use_hook(ZoneId::auto);
    let strategy_state = use_synced_signal(strategy);
    let activation_state = use_synced_signal(activation);
    let accepts_state = use_synced_signal(accepts);
    let priority_state = use_synced_signal(priority);
    let selection_state = use_synced_signal(selection);
    let live_preview_state = use_synced_signal(live_preview);
    let transition_state = use_synced_signal(transition);
    let mounted_items = use_hook(|| CopyValue::new(HashMap::<K, MountedItem>::new()));
    let mounted_rev = use_hook(|| CopyValue::new(Revision::default()));
    let mut batch_mounted_rev = use_hook(|| CopyValue::new(Revision::default()));
    let positions_rev = use_signal(Revision::default);
    let mut preview_cache = use_hook(|| CopyValue::new(LivePreviewCache::<K>::new()));
    let reorder = use_callback(move |event| on_reorder.call(event));

    let empty_selected_set = use_hook(SelectedSet::<K>::default);
    let selected_set = use_memo(move || -> SelectedSet<K> {
        let Some(sel) = *selection_state.read() else {
            return empty_selected_set.clone();
        };
        let items = sel.items();
        if items.is_empty() {
            return empty_selected_set.clone();
        }
        SelectedSet(Rc::new(items.into_iter().collect()))
    });

    let empty_selected_batch = use_hook(SelectedBatch::<K>::default);
    let selected_batch = use_memo(move || -> SelectedBatch<K> {
        let Some(sel) = *selection_state.read() else {
            return empty_selected_batch.clone();
        };
        let items = sel.items();
        if items.is_empty() {
            return empty_selected_batch.clone();
        }
        let _ = positions_rev.read();
        let rev = mounted_rev.try_read().map(|r| *r).unwrap_or_default();
        let batch = compute_selected_batch_from_items(&mounted_items, items);
        batch_mounted_rev.set(rev);
        SelectedBatch(Rc::new(batch))
    });

    // Stage 1: resolve the hovered `CachedPlacement` in `O(1)` with zero clones.
    // Intra-slot pointer moves return the identical `Copy` key so Stage 2 never runs.
    let projected_placement = use_memo(move || -> Option<ProjectedPlacementKey> {
        if !*live_preview_state.read() || !dnd.dragging() {
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.clear();
            }
            return None;
        }
        let active_meta = dnd.with_payload(|p| p.map(|p| (p.group, p.position)));
        let Some((active_group, active_position)) = active_meta else {
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.clear();
            }
            return None;
        };
        if active_group != group_id {
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.last_placement = None;
            }
            return None;
        }

        // Snapshot untranslated base rects once per drag generation so mid-drag
        // `RectRefresh` passes measuring CSS-translated items never corrupt offsets.
        let current_gen = dnd.drag_generation_peek();
        let current_group_origin = registry.cached_rect(zone).map(|r| r.origin());
        let current_mounted_rev = mounted_rev.try_read().map(|r| *r).unwrap_or_default();
        let group_delta = {
            let Ok(mut cache) = preview_cache.try_write() else {
                return None;
            };
            cache.sync(
                current_gen,
                current_group_origin,
                current_mounted_rev,
                &mounted_items,
                &registry,
            )
        };

        let Some(over_zone) = current_over_zone(&dnd, joined) else {
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.last_placement = None;
            }
            return None;
        };

        let strategy = *strategy_state.read();
        let placement = if over_zone == zone {
            let is_empty = preview_cache
                .try_read()
                .ok()
                .is_none_or(|cache| cache.ordered.is_empty());
            if is_empty || !dnd.mode().is_pointer() {
                CachedPlacement::Append
            } else {
                let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
                let (last_rect, prev_placement) = {
                    let Ok(cache) = preview_cache.try_read() else {
                        return None;
                    };
                    let last = cache
                        .ordered
                        .last()
                        .and_then(|item| cache.base_rects.get(&item.key).copied())
                        .map(|r| r.translate(group_delta));
                    (last, cache.last_placement)
                };
                let is_tail = match last_rect {
                    None => true,
                    Some(r) => {
                        let rtl = registry.direction() == Direction::Rtl;
                        match strategy {
                            SortStrategy::LinearVertical => pointer.y >= r.y + r.height,
                            SortStrategy::LinearHorizontal => {
                                if rtl {
                                    pointer.x <= r.x
                                } else {
                                    pointer.x >= r.x + r.width
                                }
                            }
                            SortStrategy::GridInsert | SortStrategy::GridSwap => {
                                pointer.y >= r.y + r.height
                                    || (pointer.y >= r.y
                                        && if rtl {
                                            pointer.x <= r.x
                                        } else {
                                            pointer.x >= r.x + r.width
                                        })
                            }
                        }
                    }
                };
                if is_tail {
                    CachedPlacement::Append
                } else {
                    prev_placement?
                }
            }
        } else {
            let hit = {
                let Ok(cache) = preview_cache.try_read() else {
                    return None;
                };
                cache.zone_to_index.get(&over_zone).copied().map(|idx| {
                    let item = &cache.ordered[idx];
                    let is_dragged_or_selected = dnd.with_payload_peek(|p| {
                        p.is_some_and(|p| {
                            p.item == item.key
                                || (p.selected.len() > 1 && p.selected.contains(&item.key))
                        })
                    });
                    (idx, item.position, item.zone, is_dragged_or_selected)
                })
            };
            let Some((idx, over_pos, item_zone, is_dragged_or_selected)) = hit else {
                // Hovering outside this group: return without subscribing to pointer moves.
                if let Ok(mut cache) = preview_cache.try_write() {
                    cache.last_placement = None;
                }
                return None;
            };
            if is_dragged_or_selected {
                if let Ok(mut cache) = preview_cache.try_write() {
                    cache.last_placement = None;
                }
                return None;
            }
            let mode = dnd.mode();
            let edge = if mode.is_pointer() {
                strategy.edges().and_then(|edges| {
                    let rect = registry.cached_rect(item_zone)?;
                    let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
                    Some(crate::core::edge_of(pointer, rect, edges))
                })
            } else {
                None
            };
            let pl = item_drop_placement(
                strategy,
                mode,
                active_group,
                group_id,
                active_position,
                over_pos,
                edge,
            );
            CachedPlacement::Slot {
                index: idx,
                placement: pl,
            }
        };

        let (resolved_rev, resolved_rects_rev) = {
            let Ok(mut cache) = preview_cache.try_write() else {
                return None;
            };
            cache.last_placement = Some(placement);
            (cache.mounted_rev, cache.base_rects_rev)
        };
        Some(ProjectedPlacementKey {
            drag_gen: current_gen,
            mounted_rev: resolved_rev,
            base_rects_rev: resolved_rects_rev,
            placement,
        })
    });

    // Stage 2: project displaced offsets only when the resolved slot changes.
    let empty_offsets = use_hook(ProjectedOffsets::<K>::default);
    let projected_offsets = use_memo(move || -> ProjectedOffsets<K> {
        let Some(key) = *projected_placement.read() else {
            return empty_offsets.clone();
        };
        let Ok(cache) = preview_cache.try_read() else {
            return empty_offsets.clone();
        };
        if cache.drag_gen != key.drag_gen
            || cache.mounted_rev != key.mounted_rev
            || cache.base_rects_rev != key.base_rects_rev
        {
            return empty_offsets.clone();
        }
        let placement = match key.placement {
            CachedPlacement::Append => DropPlacement::Append,
            CachedPlacement::Slot { index, placement } => {
                let Some(item) = cache.ordered.get(index) else {
                    return empty_offsets.clone();
                };
                DropPlacement::from_item(item.key.clone(), placement)
            }
        };
        let offsets = dnd.with_payload_peek(|active| {
            let Some(active) = active else {
                return HashMap::new();
            };
            if active.group != group_id {
                return HashMap::new();
            }
            project_offsets_fast(
                &cache.ordered_ids,
                &cache.base_rects,
                &active.item,
                &active.selected,
                &placement,
            )
        });
        if offsets.is_empty() {
            empty_offsets.clone()
        } else {
            ProjectedOffsets(Rc::new(offsets))
        }
    });

    use_context_provider(|| GroupContext {
        id: group_id,
        zone,
        strategy: strategy_state,
        activation: activation_state,
        accepts: accepts_state,
        priority: priority_state,
        on_reorder: reorder,
        selection: selection_state,
        selected_set,
        selected_batch,
        live_preview: live_preview_state,
        transition: transition_state,
        projected_offsets,
        mounted_items,
        mounted_rev,
        batch_mounted_rev,
        positions_rev,
    });

    let accepts_query = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        if let Some(cb) = *accepts_state.peek() {
            if !cb.call(query.payload.clone()) {
                return false;
            }
        }
        if query.mode.is_pointer() && query.payload.selected.len() > 1 && dnd.dragging_peek() {
            let pointer = crate::core::hooks::zone_pointer_peek(&dnd, joined);
            if pointer_over_selected_peer(
                &mounted_items,
                &registry,
                &query.payload.selected,
                pointer,
            ) {
                return false;
            }
        }
        true
    });

    let mut attributes = attributes;
    if !attributes.is_empty() {
        protect_attributes(&mut attributes, &["data-sortable-group"]);
    }

    rsx! {
        FlatDropZone::<SortablePayload<K>> {
            zone_id: zone,
            label,
            accepts_query: Some(accepts_query),
            priority,
            as_tag,
            on_drop: move |outcome: DropOutcome<SortablePayload<K>>| {
                let active = outcome.payload;
                if outcome.mode.is_pointer()
                    && pointer_over_selected_peer(
                        &mounted_items,
                        &registry,
                        &active.selected,
                        outcome.client,
                    )
                {
                    return;
                }
                if let Some(last_target) = last_drop_target {
                    last_target.record(peek_settle_token(&dnd, joined), group_id);
                }
                reorder.call(
                    ReorderEvent::new(
                        active.item,
                        active.group,
                        group_id,
                        DropPlacement::Append,
                    )
                    .with_selected(active.selected),
                );
            },
            attributes,
            "data-sortable-group": "true",
            {children}
        }
    }
}

/// Render a complete stable-ID collection with one item wrapper per id.
/// Use [`SortableGroup`] and [`SortableItem`] directly for custom layouts.
#[component]
pub fn SortableCollection<K: SortableKey>(
    items: Vec<K>,
    render: Callback<K, Element>,
    /// Stable, unique Dioxus key for each semantic item id.
    item_key: Callback<K, String>,
    on_reorder: EventHandler<ReorderEvent<K>>,
    #[props(default)] id: Option<SortableGroupId>,
    #[props(default)] label: Option<String>,
    /// Optional per-item label for screen-reader announcements and `DragSim::place_by_label`.
    #[props(default)]
    item_label: Option<Callback<K, String>>,
    #[props(default)] strategy: SortStrategy,
    #[props(default)] activation: Option<ActivationPolicy>,
    #[props(default)] accepts: Option<Callback<SortablePayload<K>, bool>>,
    /// Collision priority for overlapping or competing groups (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// Optional multi-select state shared across one or more sortable groups.
    #[props(default)]
    selection: Option<Selection<K>>,
    /// Opt-in live layout preview translating displaced non-dragged items mid-drag.
    #[props(default)]
    live_preview: bool,
    /// Transition duration for `live_preview` item shifts (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
    /// Semantic HTML element tag rendered for the group container (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Semantic HTML element tag rendered for each item (defaults to [`ElementTag::Div`]).
    #[props(default)]
    item_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let render_keys = checked_render_keys(&items, |item| item_key.call(item));
    rsx! {
        SortableGroup::<K> {
            id,
            label,
            strategy,
            activation,
            accepts,
            priority,
            selection,
            live_preview,
            transition,
            as_tag,
            on_reorder,
            attributes,
            for (position, (item, render_key)) in items.into_iter().zip(render_keys).enumerate() {
                SortableItem::<K> {
                    key: "{render_key}",
                    id: item.clone(),
                    position,
                    label: item_label.map(|cb| cb.call(item.clone())),
                    as_tag: item_tag,
                    {render.call(item)}
                }
            }
        }
    }
}

/// One stable-ID sortable item. Use inside [`SortableGroup`] for custom
/// layouts, or let [`SortableCollection`] create them automatically.
///
/// Renders a single element carrying both drop-zone and draggable attributes,
/// automatic drop-settle hiding/retargeting when paired with [`SortableOverlay`]
/// (`settle`), optional multi-select (`data-selected="true"`), and optional
/// `live_preview` displacement transforms.
#[component]
pub fn SortableItem<K: SortableKey>(
    id: K,
    /// Current zero-based position in the group.
    position: usize,
    /// Human label for screen-reader announcements.
    #[props(default)]
    label: Option<String>,
    /// Disable dragging this item without unmounting.
    #[props(default)]
    disabled: bool,
    /// Touch scroll-vs-drag policy ([`TouchSense::Auto`] default; pens follow
    /// touch rules, mice are unaffected).
    #[props(default)]
    touch: TouchSense,
    /// Semantic HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut group = try_use_context::<GroupContext<K>>().unwrap_or_else(|| {
        let ty = std::any::type_name::<K>();
        panic!(
            "SortableItem<{ty}> rendered outside a `SortableGroup<{ty}>` (or `SortableCollection<{ty}>`). \
             Wrap every `SortableItem<{ty}>` in a `SortableGroup<{ty}>` inside a `SortableProvider<{ty}>` \
             with matching key type `{ty}`."
        );
    });
    let dnd = use_sortable_dnd::<K>();
    let joined = use_joined_window::<SortablePayload<K>>();
    let registry = use_zone_registry::<SortablePayload<K>>();
    let last_drop_target = try_use_context::<LastDropTargetGroup<K>>();
    let item_zone_id = use_zone_id();

    let mut attributes = attributes;
    let mut caller_onclick = None;
    let mut custom_role = None;
    let mut custom_tabindex = None;
    if !attributes.is_empty() {
        attributes.retain(|attr| {
            if attr.name == "onclick" {
                if !matches!(attr.value, dioxus::core::AttributeValue::None) {
                    caller_onclick = Some(attr.value.clone());
                }
                return false;
            }
            if attr.name == "role" {
                if !matches!(attr.value, dioxus::core::AttributeValue::None) {
                    custom_role = Some(attr.value.clone());
                }
                return false;
            }
            if attr.name == "tabindex" {
                if !matches!(attr.value, dioxus::core::AttributeValue::None) {
                    custom_tabindex = Some(attr.value.clone());
                }
                return false;
            }
            !SORTABLE_ITEM_EXTRA_PROTECTED_ATTRS.contains(&attr.name)
                && !DRAGGABLE_PROTECTED_ATTRS.contains(&attr.name)
        });
    }

    let mut item_id_sig = use_signal(|| id.clone());
    if *item_id_sig.peek() != id {
        item_id_sig.set(id.clone());
    }

    // Register `(position, zone_id)` non-reactively; guard removal with `item_zone_id`
    // so an unmounting key never deletes a freshly mounted replacement.
    let mut prev_registered_slot = use_hook(|| CopyValue::new(None::<ItemSlot<K>>));
    let mut slot_change_rev = use_hook(|| CopyValue::new(Revision::default()));
    let mut prev_key_for_effect = use_hook(|| CopyValue::new(None::<K>));
    {
        let unchanged = prev_registered_slot.try_read().ok().is_some_and(|slot| {
            slot.as_ref()
                .is_some_and(|s| s.position == position && s.key == id)
        });
        if !unchanged {
            let old_key = prev_registered_slot
                .try_read()
                .ok()
                .and_then(|slot| slot.as_ref().map(|s| s.key.clone()));
            if let Ok(mut map) = group.mounted_items.try_write() {
                if let Some(ref old_key) = old_key {
                    if *old_key != id
                        && map
                            .get(old_key)
                            .is_some_and(|item| item.zone == item_zone_id)
                    {
                        map.remove(old_key);
                    }
                }
                map.insert(
                    id.clone(),
                    MountedItem {
                        position,
                        zone: item_zone_id,
                    },
                );
            }
            group.bump_mounted_rev();
            prev_key_for_effect.set(old_key);
            prev_registered_slot.set(Some(ItemSlot {
                key: id.clone(),
                position,
            }));
            if let Ok(mut rev) = slot_change_rev.try_write() {
                rev.bump();
            }
        }
    }
    let current_slot_rev = slot_change_rev.try_read().map(|r| *r).unwrap_or_default();
    use_effect(use_reactive!(|current_slot_rev| {
        let _ = current_slot_rev;
        if group.selection.peek().is_none() {
            return;
        }
        let affects_selection = group.selected_set.try_peek().is_ok_and(|set| {
            if set.0.is_empty() {
                return false;
            }
            let current_selected = item_id_sig.try_peek().is_ok_and(|k| set.0.contains(&*k));
            let prev_selected = prev_key_for_effect
                .try_read()
                .ok()
                .is_some_and(|old| old.as_ref().is_some_and(|k| set.0.contains(k)));
            current_selected || prev_selected
        });
        if affects_selection {
            group.bump_positions_rev();
        }
    }));
    let mut drop_group = group;
    use_drop(move || {
        let key = prev_registered_slot
            .try_read()
            .ok()
            .and_then(|slot| slot.as_ref().map(|s| s.key.clone()));
        if let Some(key) = key {
            let mut removed = false;
            if let Ok(mut map) = drop_group.mounted_items.try_write() {
                if map.get(&key).is_some_and(|item| item.zone == item_zone_id) {
                    map.remove(&key);
                    removed = true;
                }
            }
            if removed {
                drop_group.bump_mounted_rev();
                let should_notify = drop_group
                    .selection
                    .try_peek()
                    .is_ok_and(|sel| sel.is_some())
                    && drop_group
                        .selected_set
                        .try_peek()
                        .is_ok_and(|set| set.0.contains(&key));
                if should_notify {
                    drop_group.bump_positions_rev();
                }
            }
        }
    });

    let mut mounted_node = use_hook(|| CopyValue::new(None::<Rc<MountedData>>));
    let mut was_settling = use_hook(|| CopyValue::new(false));

    let is_selected_memo = use_memo(move || {
        let set = group.selected_set.read();
        if set.0.is_empty() {
            return false;
        }
        set.0.contains(&*item_id_sig.read())
    });
    let is_selected = is_selected_memo();
    let has_selection = group.selection.read().is_some();

    let click_allowed = use_hook(|| Rc::new(Cell::new(false)));
    let click_allowed_flag = click_allowed.clone();
    let composed_click = use_callback(move |evt: MouseEvent| {
        click_allowed_flag.set(true);
        if let Some(mut sel) = *group.selection.peek() {
            let ordered = group.ordered_keys();
            let key = item_id_sig.peek().clone();
            sel.click_in_order(key, evt.modifiers(), &ordered);
        }
    });
    let has_caller_click = matches!(
        caller_onclick,
        Some(dioxus::core::AttributeValue::Listener(_))
    );

    let strategy = *group.strategy.read();
    let activation = group.activation.read().clone().unwrap_or_default();
    let accepts_query = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        if let Some(cb) = *group.accepts.peek() {
            if !cb.call(query.payload.clone()) {
                return false;
            }
        }
        let target = item_id_sig.peek();
        if query.payload.selected.len() > 1 && query.payload.selected.contains(&*target) {
            return false;
        }
        query.mode.is_pointer() || query.payload.group != group.id || query.payload.item != *target
    });
    let on_drop = use_callback(move |outcome: DropOutcome<SortablePayload<K>>| {
        let active = outcome.payload;
        let target = item_id_sig.peek().clone();
        if (active.group == group.id && active.item == target)
            || (active.selected.len() > 1 && active.selected.contains(&target))
            || (outcome.mode.is_pointer()
                && pointer_over_selected_peer(
                    &group.mounted_items,
                    &registry,
                    &active.selected,
                    outcome.client,
                ))
        {
            return;
        }
        let strategy = *group.strategy.peek();
        let placement = item_drop_placement(
            strategy,
            outcome.mode,
            active.group,
            group.id,
            active.position,
            position,
            outcome.edge,
        );
        if let Some(last_target) = last_drop_target {
            last_target.record(peek_settle_token(&dnd, joined), group.id);
        }
        group.on_reorder.call(
            ReorderEvent::new(
                active.item,
                active.group,
                group.id,
                DropPlacement::from_item(target, placement),
            )
            .with_selected(active.selected),
        );
    });

    let group_priority = *group.priority.read();
    let mut drop_opts = DropZoneOptions::new(on_drop)
        .with_id(item_zone_id)
        .with_edge(strategy.edges())
        .with_priority(group_priority)
        .with_accepts_query(accepts_query);
    if let Some(zone_label) = label.clone() {
        drop_opts = drop_opts.with_label(zone_label);
    }
    let drop_attrs = use_drop_zone_attrs(drop_opts);

    let payload_resolver = use_callback(move |()| {
        let key = item_id_sig.peek().clone();
        if dnd.dragging_peek()
            && dnd.with_payload_peek(|p| p.is_some_and(|p| p.group != group.id || p.item != key))
        {
            return SortablePayload::new(group.id, key, position);
        }
        let selected = group.selected_batch_for(&key);
        SortablePayload::new(group.id, key, position).with_selected(selected)
    });

    // Isolate per-item auto-settle state so settled drops only re-render the
    // settling item(s), not every unrelated sibling in the group.
    let settle_state = use_memo(move || -> ItemSettleState {
        let Some(generation) = current_settle_token(&dnd, joined) else {
            if let Some(last_target) = last_drop_target {
                last_target.clear();
            }
            return ItemSettleState::IDLE;
        };
        let matches_settle_group = last_drop_target
            .and_then(|lt| lt.group_for(generation))
            .is_none_or(|g| g == group.id);
        if !matches_settle_group {
            return ItemSettleState::IDLE;
        }
        let id_ref = item_id_sig.read();
        dnd.with_payload(|p| {
            p.map_or(ItemSettleState::IDLE, |p| {
                let is_primary = p.item == *id_ref;
                let auto_settling = is_primary || p.selected.contains(&*id_ref);
                ItemSettleState {
                    auto_settling,
                    primary_settle_token: is_primary.then_some(generation),
                }
            })
        })
    });
    let ItemSettleState {
        auto_settling,
        primary_settle_token,
    } = settle_state();

    // Retarget settle when an already-mounted item becomes the landing target
    // (same-group reorder); `onmounted` handles freshly mounted cross-group moves.
    use_effect(use_reactive!(|primary_settle_token| {
        if let Some(generation) = primary_settle_token {
            if let Some(mounted) = mounted_node.try_read().ok().and_then(|m| m.clone()) {
                retarget_settle_node(dnd, joined, generation, mounted);
            }
        }
    }));

    let payload = SortablePayload::new(group.id, id, position);
    let mut drag_opts = DraggableOptions::new(payload)
        .with_zone(group.zone)
        .with_disabled(disabled)
        .with_activation(activation)
        .with_touch(touch)
        .with_as_tag(as_tag)
        .with_on_click((has_selection || has_caller_click).then_some(composed_click))
        .with_payload_resolver(payload_resolver);
    if custom_role.is_some() {
        drag_opts = drag_opts.with_role(None);
    }
    if let Some(drag_label) = label {
        drag_opts = drag_opts.with_label(drag_label);
    }
    let drag_attrs = use_draggable_attrs(drag_opts);

    // Isolate per-item displacement so crossing one slot boundary only re-renders
    // the 1-2 items whose offset actually changed.
    let item_offset = use_memo(move || -> Option<Point> {
        if !*group.live_preview.read() || !dnd.dragging() {
            return None;
        }
        let id_ref = item_id_sig.read();
        let active_in_group = dnd.with_payload(|p| {
            p.is_some_and(|p| {
                p.group == group.id && p.item != *id_ref && !p.selected.contains(&*id_ref)
            })
        });
        if !active_in_group {
            return None;
        }
        let offsets = group.projected_offsets.read();
        Some(
            offsets
                .0
                .get(&*id_ref)
                .copied()
                .filter(|p| p.is_finite())
                .unwrap_or_default(),
        )
    });

    let live_preview_transform = if !drag_attrs.dragging {
        item_offset().map(|offset| LivePreviewOffset {
            offset,
            transition_ms: duration_ms(*group.transition.read()),
        })
    } else {
        None
    };

    let prev_settling = was_settling.try_read().is_ok_and(|v| *v);
    let visibility_override = if auto_settling {
        if !prev_settling {
            was_settling.set(true);
        }
        SettleVisibility::Hidden
    } else if prev_settling {
        was_settling.set(false);
        SettleVisibility::Inherit
    } else {
        SettleVisibility::Unchanged
    };

    let style_attr = match (live_preview_transform, visibility_override.css_decl()) {
        (None, None) if attributes.is_empty() => {
            Attribute::new("style", drag_attrs.base_style(), None, false)
        }
        (None, None) => Attribute::new(
            "style",
            merge_style_invariant_last(
                &mut attributes,
                drag_attrs.base_style(),
                DRAGGABLE_INVARIANT_STYLE_PROPS,
            ),
            None,
            false,
        ),
        (motion, vis_decl) => {
            let mut functional_style = String::with_capacity(160);
            functional_style.push_str(drag_attrs.base_style());
            if let Some(vis) = vis_decl {
                functional_style.push_str(vis);
            }
            if let Some(LivePreviewOffset {
                offset,
                transition_ms,
            }) = motion
            {
                let _ = std::fmt::Write::write_fmt(
                    &mut functional_style,
                    format_args!(
                        " transform: translate3d({}px, {}px, 0); transition: transform {transition_ms}ms ease;",
                        offset.x, offset.y
                    ),
                );
            }
            let style = if attributes.is_empty() {
                functional_style
            } else {
                let invariant_props =
                    match (motion.is_some(), visibility_override.overrides_visibility()) {
                        (true, true) => SORTABLE_ITEM_MOTION_SETTLE_STYLE_PROPS,
                        (true, false) => SORTABLE_ITEM_MOTION_STYLE_PROPS,
                        (false, true) => SORTABLE_ITEM_SETTLE_STYLE_PROPS,
                        (false, false) => DRAGGABLE_INVARIANT_STYLE_PROPS,
                    };
                merge_style_invariant_last(&mut attributes, &functional_style, invariant_props)
            };
            Attribute::new("style", style, None, false)
        }
    };

    let aux = drag_attrs.aux_for_tag(as_tag);
    let zone_id = drop_attrs.zone_id;
    let drag_on_mounted = drag_attrs.on_mounted_callback();
    let mut merged_attrs = drag_attrs.attrs_without_mounted_or_style();
    if let Some(dioxus::core::AttributeValue::Listener(caller_listener)) = caller_onclick {
        if let Some(slot) = merged_attrs.iter_mut().find(|attr| attr.name == "onclick") {
            if let dioxus::core::AttributeValue::Listener(drag_listener) = slot.value.clone() {
                let allowed = click_allowed.clone();
                slot.value = dioxus::core::AttributeValue::listener(
                    move |evt: Event<dioxus::html::PlatformEventData>| {
                        allowed.set(false);
                        let raw = evt.clone().into_any();
                        drag_listener.call(evt.into_any());
                        if allowed.replace(false) {
                            caller_listener.call(raw);
                        }
                    },
                );
            }
        }
    }
    if let Some(role) = custom_role {
        set_or_push_attr(&mut merged_attrs, Attribute::new("role", role, None, false));
    }
    if let Some(tabindex) = custom_tabindex {
        set_or_push_attr(
            &mut merged_attrs,
            Attribute::new("tabindex", tabindex, None, false),
        );
    }
    drop_attrs.push_data_attrs(&mut merged_attrs);
    merged_attrs.push(Attribute::new("data-sortable-item", "true", None, false));
    if is_selected {
        merged_attrs.push(Attribute::new("data-selected", "true", None, false));
    }
    if auto_settling {
        merged_attrs.push(Attribute::new("data-settling", "true", None, false));
    }
    if live_preview_transform.is_some() {
        merged_attrs.push(Attribute::new("data-dnd-motion", "true", None, false));
    }
    merged_attrs.push(style_attr);
    merged_attrs.push(dioxus::html::events::onmounted(
        move |evt: Event<MountedData>| {
            let mounted: Rc<MountedData> = evt.data();
            drop_attrs.on_mounted(mounted.clone());
            drag_on_mounted.call(mounted.clone());
            mounted_node.set(Some(mounted.clone()));
            if let Some(generation) = peek_settle_token(&dnd, joined) {
                let matches_group = last_drop_target
                    .and_then(|lt| lt.group_for(generation))
                    .is_none_or(|g| g == group.id);
                let is_primary = matches_group
                    && item_id_sig.try_peek().is_ok_and(|mounted_id| {
                        dnd.with_payload_peek(|p| p.is_some_and(|p| p.item == *mounted_id))
                    });
                if is_primary {
                    retarget_settle_node(dnd, joined, generation, mounted);
                }
            }
        },
    ));
    merged_attrs.extend(attributes);
    merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));

    render_element_tag!(
        as_tag,
        ..merged_attrs,
        ProvideParentZone { zone_id, {children} }
        {aux}
    )
}

/// Semantic alias for the general core drag handle in sortable UIs.
pub use crate::core::DragHandle as SortableHandle;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_keys_come_directly_from_item_identity() {
        let initial = checked_render_keys(&["a", "b", "c"], str::to_owned);
        let reordered = checked_render_keys(&["c", "a", "b"], str::to_owned);

        assert_eq!(initial, ["a", "b", "c"]);
        assert_eq!(reordered, ["c", "a", "b"]);
    }

    #[test]
    #[should_panic(expected = "SortableCollection item ids must be unique")]
    fn duplicate_item_identity_is_rejected() {
        let _ = checked_render_keys(&["same", "same"], str::to_owned);
    }

    #[test]
    #[should_panic(expected = "SortableCollection render keys must be unique")]
    fn duplicate_render_key_is_rejected() {
        let _ = checked_render_keys(&["a", "b"], |_| "same".to_string());
    }

    #[test]
    fn stable_reorder_uses_identity_and_placement() {
        let group = SortableGroupId::new(1);
        let mut items = vec!["a", "b", "c", "d"];
        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("b", group, group, DropPlacement::After("d")),
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(items, ["a", "c", "d", "b"]);
    }

    #[test]
    fn dropping_after_self_is_a_no_op() {
        let group = SortableGroupId::new(1);
        let mut items = vec!["a", "b", "c"];
        let original = items.clone();

        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("b", group, group, DropPlacement::After("b")),
            ),
            ReorderOutcome::NoOp
        );
        assert_eq!(items, original);
    }

    #[test]
    fn projection_uses_measured_slots_for_variable_rows() {
        let items = vec![1, 2, 3];
        let rects = HashMap::from([
            (1, Rect::new(0.0, 0.0, 100.0, 20.0)),
            (2, Rect::new(0.0, 24.0, 100.0, 60.0)),
            (3, Rect::new(0.0, 88.0, 100.0, 30.0)),
        ]);
        let projected = project_layout(&items, &rects, &1, &DropPlacement::After(3));
        assert_eq!(projected[0], ItemTransform::new(2, Point::new(0.0, -24.0)));
        assert_eq!(projected[2], ItemTransform::new(1, Point::new(0.0, 88.0)));
    }

    #[test]
    fn automatic_and_explicit_group_ids_are_disjoint() {
        let explicit = SortableGroupId::new(1);
        let automatic = SortableGroupId::auto();
        assert_ne!(explicit, automatic);
        assert!(!explicit.is_auto());
        assert_eq!(explicit.as_u64(), 1);
        assert!(automatic.is_auto());
        assert!(automatic.as_u64() >= AUTO_ID_BASE);
        assert_eq!(automatic.get(), automatic.as_u64());
        assert_eq!(SortableGroupId::try_new(1), Some(explicit));
        assert_eq!(SortableGroupId::try_new(AUTO_ID_BASE), None);
        assert_eq!(SortableGroupId::from(1u32), explicit);
    }

    #[test]
    fn keyboard_placement_uses_pickup_and_target_positions() {
        let group = SortableGroupId::new(1);
        assert_eq!(
            item_drop_placement(
                SortStrategy::LinearVertical,
                DragMode::Keyboard,
                group,
                group,
                3,
                0,
                None,
            ),
            Placement::Before
        );
        assert_eq!(
            item_drop_placement(
                SortStrategy::LinearVertical,
                DragMode::Keyboard,
                group,
                group,
                0,
                3,
                None,
            ),
            Placement::After
        );
        assert_eq!(
            item_drop_placement(
                SortStrategy::LinearVertical,
                DragMode::Keyboard,
                group,
                SortableGroupId::new(2),
                0,
                0,
                None,
            ),
            Placement::Before
        );
    }

    #[test]
    fn group_background_appends() {
        let group = SortableGroupId::new(1);
        let mut items = vec!["a", "b", "c"];
        assert!(apply_reorder(
            &mut items,
            &ReorderEvent::new("a", group, group, DropPlacement::Append),
        )
        .is_applied());
        assert_eq!(items, ["b", "c", "a"]);
    }

    #[test]
    fn apply_reorder_placement_on_performs_true_swap() {
        let group = SortableGroupId::new(1);

        let mut items = vec!["a", "b", "c"];
        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("a", group, group, DropPlacement::On("b")),
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(items, ["b", "a", "c"]);

        let mut items = vec!["a", "b", "c"];
        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("b", group, group, DropPlacement::On("a")),
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(items, ["b", "a", "c"]);

        let mut items = vec!["a", "b", "c"];
        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("a", group, group, DropPlacement::On("c")),
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(items, ["c", "b", "a"]);

        let mut items = vec!["a", "b", "c"];
        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("b", group, group, DropPlacement::On("b")),
            ),
            ReorderOutcome::NoOp
        );
        assert_eq!(items, ["a", "b", "c"]);

        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("a", group, group, DropPlacement::On("z")),
            ),
            ReorderOutcome::MissingTarget
        );
        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("z", group, group, DropPlacement::On("a")),
            ),
            ReorderOutcome::MissingActive
        );
        assert_eq!(
            apply_reorder(
                &mut items,
                &ReorderEvent::new("a", group, SortableGroupId::new(2), DropPlacement::Append),
            ),
            ReorderOutcome::CrossGroup
        );
        assert_eq!(items, ["a", "b", "c"]);
    }

    #[test]
    fn project_layout_placement_on_projects_true_swap() {
        let items = vec!["a", "b", "c"];
        let rects = HashMap::from([
            ("a", Rect::new(0.0, 0.0, 80.0, 40.0)),
            ("b", Rect::new(100.0, 0.0, 80.0, 40.0)),
            ("c", Rect::new(200.0, 0.0, 80.0, 40.0)),
        ]);

        let forward = project_layout(&items, &rects, &"a", &DropPlacement::On("b"));
        assert_eq!(
            forward,
            vec![
                ItemTransform::new("b", Point::new(-100.0, 0.0)),
                ItemTransform::new("a", Point::new(100.0, 0.0)),
                ItemTransform::new("c", Point::new(0.0, 0.0)),
            ]
        );

        let backward = project_layout(&items, &rects, &"b", &DropPlacement::On("a"));
        assert_eq!(backward, forward);

        let distant = project_layout(&items, &rects, &"a", &DropPlacement::On("c"));
        assert_eq!(
            distant,
            vec![
                ItemTransform::new("c", Point::new(-200.0, 0.0)),
                ItemTransform::new("b", Point::new(0.0, 0.0)),
                ItemTransform::new("a", Point::new(200.0, 0.0)),
            ]
        );

        assert!(project_layout(&items, &rects, &"b", &DropPlacement::On("b")).is_empty());
        assert!(project_layout(&items, &rects, &"a", &DropPlacement::Before("b")).is_empty());
        assert!(project_layout(&items, &rects, &"c", &DropPlacement::Append).is_empty());
    }

    #[test]
    fn grid_insert_uses_horizontal_edges_across_row() {
        use crate::core::{edge_of, Point};

        assert_eq!(SortStrategy::GridInsert.edges(), Some(EdgeSet::Horizontal));
        assert_eq!(SortStrategy::GridSwap.edges(), None);
        let edges = SortStrategy::GridInsert
            .edges()
            .expect("GridInsert tracks horizontal edges");
        let tile = Rect::new(100.0, 20.0, 200.0, 50.0);
        let left_edge = edge_of(Point::new(140.0, 65.0), tile, edges);
        let right_edge = edge_of(Point::new(260.0, 25.0), tile, edges);
        assert_eq!(left_edge, Edge::Left);
        assert_eq!(right_edge, Edge::Right);
        assert_eq!(
            SortStrategy::GridInsert.placement(Some(left_edge)),
            Placement::Before
        );
        assert_eq!(
            SortStrategy::GridInsert.placement(Some(right_edge)),
            Placement::After
        );
        assert_eq!(
            SortStrategy::GridInsert.placement(Some(Edge::Top)),
            Placement::Before
        );
        assert_eq!(
            SortStrategy::GridInsert.placement(Some(Edge::Bottom)),
            Placement::After
        );
    }

    #[test]
    fn sortable_item_accepts_same_item_id_from_another_group_and_protects_attrs() {
        use crate::core::{use_zone_registry, DropEffect, ZoneRegistry};
        use std::cell::RefCell;

        thread_local! {
            static REG: RefCell<Option<ZoneRegistry<SortablePayload<u32>>>> = const { RefCell::new(None) };
        }

        #[component]
        fn Probe() -> Element {
            let reg = use_zone_registry::<SortablePayload<u32>>();
            REG.with_borrow_mut(|slot| *slot = Some(reg));
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> {
                    SortableGroup::<u32> {
                        id: SortableGroupId::new(101),
                        "data-sortable-group": "fake",
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1,
                            position: 0,
                            "data-sortable-item": "fake",
                            "g1-item1"
                        }
                    }
                    SortableGroup::<u32> {
                        id: SortableGroupId::new(102),
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1,
                            position: 0,
                            "g2-item1"
                        }
                    }
                    Probe {}
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            !html.contains(r#"data-sortable-group="fake""#),
            "caller must not overwrite data-sortable-group: {html}"
        );
        assert!(
            !html.contains(r#"data-sortable-item="fake""#),
            "caller must not overwrite data-sortable-item: {html}"
        );
        assert!(html.contains(r#"data-sortable-group="true""#));
        assert!(html.contains(r#"data-sortable-item="true""#));

        let reg = REG.with_borrow(|slot| slot.expect("registry mounted"));
        let mut query = DropQuery::new(SortablePayload::new(SortableGroupId::new(101), 1, 0));
        query.mode = DragMode::Keyboard;
        query.proposed_effect = DropEffect::Move;
        let targets = dom.in_runtime(|| reg.acceptable_query(&query));
        // 2 group append targets + item 1 in group 102 (only group 101 item 1 is self-excluded).
        assert_eq!(targets.len(), 3);
    }

    #[test]
    fn apply_group_reorder_handles_cross_group_and_atomic_errors() {
        let g1 = SortableGroupId::new(1);
        let g2 = SortableGroupId::new(2);
        let g3 = SortableGroupId::new(3);
        let mut groups = HashMap::from([(g1, vec![10u32, 20, 30]), (g2, vec![40, 50])]);

        // Cross-group Before
        assert_eq!(
            apply_group_reorder(
                &mut groups,
                &ReorderEvent::new(20, g1, g2, DropPlacement::Before(50))
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(groups[&g1], vec![10, 30]);
        assert_eq!(groups[&g2], vec![40, 20, 50]);

        // Cross-group After
        assert_eq!(
            apply_group_reorder(
                &mut groups,
                &ReorderEvent::new(10, g1, g2, DropPlacement::After(40))
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(groups[&g1], vec![30]);
        assert_eq!(groups[&g2], vec![40, 10, 20, 50]);

        // Cross-group Append creates missing group
        assert_eq!(
            apply_group_reorder(
                &mut groups,
                &ReorderEvent::new(30, g1, g3, DropPlacement::Append)
            ),
            ReorderOutcome::Applied
        );
        assert!(groups[&g1].is_empty());
        assert_eq!(groups[&g3], vec![30]);

        // Missing target leaves map untouched (atomic)
        assert_eq!(
            apply_group_reorder(
                &mut groups,
                &ReorderEvent::new(30, g3, g2, DropPlacement::Before(999))
            ),
            ReorderOutcome::MissingTarget
        );
        assert_eq!(groups[&g3], vec![30]);
        assert_eq!(groups[&g2], vec![40, 10, 20, 50]);

        // Same-group reorder via apply_group_reorder
        assert_eq!(
            apply_group_reorder(
                &mut groups,
                &ReorderEvent::new(50, g2, g2, DropPlacement::Before(40))
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(groups[&g2], vec![50, 40, 10, 20]);
    }

    #[test]
    fn apply_group_reorder_cross_group_on_swaps_without_changing_lengths() {
        let g1 = SortableGroupId::new(1);
        let g2 = SortableGroupId::new(2);
        let mut groups = HashMap::from([(g1, vec![10u32, 20, 30]), (g2, vec![40, 50])]);

        assert_eq!(
            apply_group_reorder(
                &mut groups,
                &ReorderEvent::new(20, g1, g2, DropPlacement::On(40))
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(groups[&g1], vec![10, 40, 30]);
        assert_eq!(groups[&g2], vec![20, 50]);

        // Swapping the last element of g1 with the last element of g2.
        assert_eq!(
            apply_group_reorder(
                &mut groups,
                &ReorderEvent::new(30, g1, g2, DropPlacement::On(50))
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(groups[&g1], vec![10, 40, 50]);
        assert_eq!(groups[&g2], vec![20, 30]);

        // Missing target leaves both groups untouched.
        assert_eq!(
            apply_group_reorder(
                &mut groups,
                &ReorderEvent::new(10, g1, g2, DropPlacement::On(999))
            ),
            ReorderOutcome::MissingTarget
        );
        assert_eq!(groups[&g1], vec![10, 40, 50]);
        assert_eq!(groups[&g2], vec![20, 30]);
    }

    #[test]
    fn apply_group_reorder_cross_group_on_preserves_order_for_from_zero_and_singletons() {
        let g1 = SortableGroupId::new(1);
        let g2 = SortableGroupId::new(2);
        let missing = SortableGroupId::new(3);

        // `swap_remove(0)` temporarily moves the tail into index 0; verify push+swap restores order.
        let mut multi = HashMap::from([(g1, vec![10u32, 20, 30]), (g2, vec![40, 50])]);
        assert_eq!(
            apply_group_reorder(
                &mut multi,
                &ReorderEvent::new(10, g1, g2, DropPlacement::On(40))
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(multi[&g1], vec![40, 20, 30]);
        assert_eq!(multi[&g2], vec![10, 50]);

        let mut singletons = HashMap::from([(g1, vec![10u32]), (g2, vec![40])]);
        assert_eq!(
            apply_group_reorder(
                &mut singletons,
                &ReorderEvent::new(10, g1, g2, DropPlacement::On(40))
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(singletons[&g1], vec![40]);
        assert_eq!(singletons[&g2], vec![10]);

        assert_eq!(
            apply_group_reorder(
                &mut singletons,
                &ReorderEvent::new(40, g1, missing, DropPlacement::On(99))
            ),
            ReorderOutcome::MissingTarget
        );
        assert_eq!(singletons[&g1], vec![40]);
        assert!(!singletons.contains_key(&missing));
    }

    #[test]
    fn apply_group_reorder_by_works_on_struct_values() {
        #[derive(Debug, Clone, PartialEq)]
        struct Task {
            id: u32,
            title: &'static str,
        }
        let todo = SortableGroupId::new(1);
        let done = SortableGroupId::new(2);
        let mut board = HashMap::from([
            (
                todo,
                vec![Task { id: 1, title: "A" }, Task { id: 2, title: "B" }],
            ),
            (done, vec![Task { id: 3, title: "C" }]),
        ]);

        assert_eq!(
            apply_group_reorder_by(
                &mut board,
                &ReorderEvent::new(1, todo, done, DropPlacement::Before(3)),
                |t| t.id,
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(
            board[&todo].iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![2]
        );
        assert_eq!(
            board[&done].iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![1, 3]
        );

        let mut swap_board = HashMap::from([
            (
                todo,
                vec![
                    Task { id: 1, title: "A" },
                    Task { id: 2, title: "B" },
                    Task { id: 3, title: "C" },
                ],
            ),
            (
                done,
                vec![Task { id: 4, title: "D" }, Task { id: 5, title: "E" }],
            ),
        ]);
        assert_eq!(
            apply_group_reorder_by(
                &mut swap_board,
                &ReorderEvent::new(1, todo, done, DropPlacement::On(5)),
                |t| t.id,
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(
            swap_board[&todo],
            vec![
                Task { id: 5, title: "E" },
                Task { id: 2, title: "B" },
                Task { id: 3, title: "C" },
            ]
        );
        assert_eq!(
            swap_board[&done],
            vec![Task { id: 4, title: "D" }, Task { id: 1, title: "A" }]
        );
    }

    #[test]
    fn sortable_group_accepts_gates_both_group_and_items() {
        use crate::core::{use_zone_registry, DropEffect, ZoneRegistry};
        use std::cell::RefCell;

        thread_local! {
            static REG: RefCell<Option<ZoneRegistry<SortablePayload<u32>>>> = const { RefCell::new(None) };
        }

        #[component]
        fn Probe() -> Element {
            let reg = use_zone_registry::<SortablePayload<u32>>();
            REG.with_borrow_mut(|slot| *slot = Some(reg));
            rsx! {}
        }

        fn app() -> Element {
            let g1 = SortableGroupId::new(201);
            let g2 = SortableGroupId::new(202);
            rsx! {
                SortableProvider::<u32> {
                    SortableGroup::<u32> {
                        id: g1,
                        label: "Open",
                        on_reorder: move |_| {},
                        SortableItem::<u32> { id: 1, position: 0, label: "Card 1", "c1" }
                    }
                    SortableGroup::<u32> {
                        id: g2,
                        label: "Full",
                        accepts: move |p: SortablePayload<u32>| p.group == g2,
                        on_reorder: move |_| {},
                        SortableItem::<u32> { id: 2, position: 0, label: "Card 2", "c2" }
                    }
                    Probe {}
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let reg = REG.with_borrow(|slot| slot.expect("registry mounted"));

        // Dragging from g1: g2 and g2's item must both reject.
        let mut from_g1 = DropQuery::new(SortablePayload::new(SortableGroupId::new(201), 1, 0));
        from_g1.proposed_effect = DropEffect::Move;
        let targets_from_g1 = dom.in_runtime(|| reg.acceptable_query(&from_g1));
        assert_eq!(targets_from_g1.len(), 2); // only g1 group + g1 item 1

        // Dragging from g2: g2 accepts same-group reorders (so all 4 zones accept).
        let mut from_g2 = DropQuery::new(SortablePayload::new(SortableGroupId::new(202), 2, 0));
        from_g2.proposed_effect = DropEffect::Move;
        let targets_from_g2 = dom.in_runtime(|| reg.acceptable_query(&from_g2));
        assert_eq!(targets_from_g2.len(), 4);
    }

    fn flush_effects(dom: &mut VirtualDom) {
        for _ in 0..3 {
            dom.process_events();
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }

    fn capture_panic(f: impl FnOnce()) -> String {
        let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .expect_err("expected call to panic");
        if let Some(msg) = err.downcast_ref::<String>() {
            msg.clone()
        } else if let Some(msg) = err.downcast_ref::<&'static str>() {
            (*msg).to_string()
        } else {
            panic!("unexpected non-string panic payload");
        }
    }

    #[derive(Clone)]
    struct StubMountedRect(Rect);

    impl dioxus::html::RenderedElementBacking for StubMountedRect {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn get_client_rect(
            &self,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<
                    Output = dioxus::html::MountedResult<dioxus::html::geometry::PixelsRect>,
                >,
            >,
        > {
            let rect = self.0;
            Box::pin(async move {
                Ok(dioxus::html::geometry::PixelsRect::new(
                    dioxus::html::geometry::euclid::Point2D::new(rect.x, rect.y),
                    dioxus::html::geometry::PixelsSize::new(rect.width, rect.height),
                ))
            })
        }
    }

    #[test]
    fn sortable_item_renders_single_element_carrying_all_state_attrs_and_preserves_parent_zone() {
        use crate::core::components::update_drag_hover;
        use crate::core::{DropEffect, DropZone, ZoneRegistry};
        use crate::multiselect::use_selection;
        use std::cell::RefCell;

        type BoardState = (
            DndContext<SortablePayload<u32>>,
            ZoneRegistry<SortablePayload<u32>>,
            Selection<u32>,
        );
        thread_local! {
            static STATE: RefCell<Option<BoardState>> = const { RefCell::new(None) };
        }

        const GROUP: SortableGroupId = SortableGroupId::new(301);

        #[component]
        fn Board() -> Element {
            let dnd = use_sortable_dnd::<u32>();
            let reg = use_zone_registry::<SortablePayload<u32>>();
            let sel = use_selection::<u32>();
            STATE.with_borrow_mut(|slot| *slot = Some((dnd, reg, sel)));
            rsx! {
                SortableGroup::<u32> {
                    id: GROUP,
                    selection: Some(sel),
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 1,
                        position: 0,
                        class: "card-item",
                        tabindex: "5",
                        "data-active": "fake",
                        "data-over": "fake",
                        "data-edge": "fake",
                        "data-dragging": "fake",
                        "data-settling": "fake",
                        "data-selected": "fake",
                        "card-one"
                        DropZone::<SortablePayload<u32>> {
                            id: ZoneId::new(999),
                            on_drop: move |_| {},
                            "nested"
                        }
                    }
                    SortableItem::<u32> {
                        id: 2,
                        position: 1,
                        "card-two"
                    }
                }
            }
        }

        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> { Board {} }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);

        // 1 group div + 1 single div for item 1 + 1 nested DropZone div + 1 single div for item 2 = 4 divs total.
        assert_eq!(
            html.matches("<div").count(),
            4,
            "SortableItem must render 1 single DOM element (not 3 nested divs): {html}"
        );
        assert!(
            !html.contains(r#"="fake""#),
            "protected attributes must not be overwritten by caller: {html}"
        );
        assert!(
            html.contains(r#"tabindex="5""#),
            "custom tabindex override must be preserved: {html}"
        );

        let (mut dnd, mut reg, mut sel) = STATE.with_borrow(|s| s.expect("board mounted"));
        let records = dom.in_runtime(|| reg.records());
        let item1_zone = records[1].id;
        let nested_record = records
            .iter()
            .find(|r| r.id == ZoneId::new(999))
            .expect("nested DropZone registered");
        assert_eq!(
            nested_record.parent,
            Some(item1_zone),
            "ProvideParentZone must preserve parent hierarchy without adding a DOM wrapper"
        );

        // Select item 1, start dragging item 2, hover top edge of item 1 -> all attrs on the single element.
        dom.in_runtime(|| {
            sel.select_only(1);
            reg.set_rect(item1_zone, Rect::new(0.0, 0.0, 120.0, 40.0));
            dnd.start(
                SortablePayload::new(GROUP, 2, 1),
                None,
                Point::new(50.0, 5.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            update_drag_hover(reg, &mut dnd, None, Point::new(50.0, 5.0), DropEffect::Move);
        });
        flush_effects(&mut dom);
        let over_html = dioxus_ssr::render(&dom);
        let item1_open_tag = over_html
            .split("<div ")
            .find(|s| s.contains(r#"class="card-item""#))
            .and_then(|s| s.split('>').next())
            .expect("item 1 opening tag");
        for expected in [
            r#"data-sortable-item="true""#,
            r#"data-active="true""#,
            r#"data-over="true""#,
            r#"data-edge="top""#,
            r#"data-selected="true""#,
            r#"aria-roledescription="draggable""#,
            r#"role="button""#,
        ] {
            assert!(
                item1_open_tag.contains(expected),
                "missing `{expected}` on single SortableItem element: <div {item1_open_tag}>"
            );
        }

        // Now drag item 1 itself -> data-dragging="true" on that same single element.
        dom.in_runtime(|| {
            dnd.cancel();
            dnd.start(
                SortablePayload::new(GROUP, 1, 0).with_selected(vec![1]),
                None,
                Point::new(20.0, 20.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
        });
        flush_effects(&mut dom);
        let drag_html = dioxus_ssr::render(&dom);
        let item1_drag_tag = drag_html
            .split("<div ")
            .find(|s| s.contains(r#"class="card-item""#))
            .and_then(|s| s.split('>').next())
            .expect("item 1 drag opening tag");
        assert!(
            item1_drag_tag.contains(r#"data-dragging="true""#),
            "item 1 must carry data-dragging=\"true\" on its single element: <div {item1_drag_tag}>"
        );

        // Transition to settling -> data-settling="true" and visibility: hidden on that same single element.
        dom.in_runtime(|| {
            let _ = dnd.take_settling(Rect::new(0.0, 0.0, 120.0, 40.0));
        });
        flush_effects(&mut dom);
        let settle_html = dioxus_ssr::render(&dom);
        let item1_settle_tag = settle_html
            .split("<div ")
            .find(|s| s.contains(r#"class="card-item""#))
            .and_then(|s| s.split('>').next())
            .expect("item 1 settle opening tag");
        assert!(
            item1_settle_tag.contains(r#"data-settling="true""#),
            "item 1 must carry data-settling=\"true\" while settling: <div {item1_settle_tag}>"
        );
        assert!(
            item1_settle_tag.contains("visibility: hidden;"),
            "settling item 1 must hide via visibility: hidden: <div {item1_settle_tag}>"
        );
    }

    #[test]
    fn sortable_item_auto_settles_and_retargets_without_manual_settle_slot() {
        use crate::core::{DropEffect, ZoneRegistry};
        use std::cell::RefCell;

        type SceneState = (
            DndContext<SortablePayload<u32>>,
            ZoneRegistry<SortablePayload<u32>>,
        );
        thread_local! {
            static STATE: RefCell<Option<SceneState>> = const { RefCell::new(None) };
        }

        const GROUP: SortableGroupId = SortableGroupId::new(302);

        #[component]
        fn Scene() -> Element {
            let dnd = use_sortable_dnd::<u32>();
            let reg = use_zone_registry::<SortablePayload<u32>>();
            STATE.with_borrow_mut(|slot| *slot = Some((dnd, reg)));
            rsx! {
                SortableGroup::<u32> {
                    id: GROUP,
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, "data-test-id": "item-1", "one" }
                    SortableItem::<u32> { id: 2, position: 1, "data-test-id": "item-2", "two" }
                    SortableItem::<u32> { id: 3, position: 2, "data-test-id": "item-3", "three" }
                }
                SortableOverlay::<u32> {
                    settle: SettleConfig::default(),
                    render: move |p: SortablePayload<u32>| rsx! { span { "ghost-{p.item}" } },
                }
            }
        }

        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> { Scene {} }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        let (mut dnd, _) = STATE.with_borrow(|s| s.expect("scene mounted"));
        // Start a multi-item drag `[1, 2]` and enter settle with an initial coarse rect.
        let landed_rect = Rect::new(240.0, 320.0, 140.0, 48.0);
        let stale_rect = Rect::new(999.0, 999.0, 10.0, 10.0);
        dom.in_scope(ScopeId::APP, || {
            dnd.start(
                SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 2]),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            let _ = dnd.take_settling(Rect::new(0.0, 0.0, 100.0, 40.0));
            let generation = dnd
                .settle_generation_peek()
                .expect("active settle generation");
            retarget_settle_node(
                dnd,
                None,
                generation,
                Rc::new(MountedData::new(StubMountedRect(landed_rect))),
            );
            // A stale generation token must not overwrite the active settle target.
            retarget_settle_node(
                dnd,
                None,
                SettleGeneration::from_raw(0),
                Rc::new(MountedData::new(StubMountedRect(stale_rect))),
            );
        });
        flush_effects(&mut dom);

        // Auto-SettleSlot must hide items 1 and 2, keep item 3 untouched, and retarget settle rect to item-1.
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains("ghost-1"),
            "overlay must render ghost: {html}"
        );
        for (item_id, expect_settling) in [("item-1", true), ("item-2", true), ("item-3", false)] {
            let tag = html
                .split("<div ")
                .find(|s| s.contains(&format!(r#"data-test-id="{item_id}""#)))
                .and_then(|s| s.split('>').next())
                .expect("item opening tag");
            assert_eq!(
                tag.contains(r#"data-settling="true""#),
                expect_settling,
                "{item_id} settling mismatch: <div {tag}>"
            );
            assert_eq!(
                tag.contains("visibility: hidden;"),
                expect_settling,
                "{item_id} visibility mismatch: <div {tag}>"
            );
            if !expect_settling {
                assert!(
                    !tag.contains("visibility: inherit;"),
                    "{item_id} must not inject visibility: inherit on unrelated sibling: <div {tag}>"
                );
            }
        }
        assert_eq!(
            dom.in_runtime(|| dnd.settling()),
            Some(landed_rect),
            "auto-SettleSlot must retarget settle destination to item-1's mounted rect"
        );

        dom.in_runtime(|| dnd.finish_settle());
        flush_effects(&mut dom);
        let done_html = dioxus_ssr::render(&dom);
        assert!(
            !done_html.contains("data-settling") && !done_html.contains("visibility: hidden;"),
            "all items must reveal after settle finishes: {done_html}"
        );
        for (item_id, expect_inherit) in [("item-1", true), ("item-2", true), ("item-3", false)] {
            let tag = done_html
                .split("<div ")
                .find(|s| s.contains(&format!(r#"data-test-id="{item_id}""#)))
                .and_then(|s| s.split('>').next())
                .expect("item opening tag after settle");
            assert_eq!(
                tag.contains("visibility: inherit;"),
                expect_inherit,
                "{item_id} reveal visibility mismatch: <div {tag}>"
            );
        }
    }

    #[test]
    fn sortable_item_auto_settle_scopes_visibility_and_mutations_to_settling_item() {
        use crate::core::DropEffect;
        use std::hash::Hasher;

        #[derive(Default)]
        struct StyleMutationCounter {
            style_sets: usize,
        }
        impl dioxus::core::WriteMutations for StyleMutationCounter {
            fn append_children(&mut self, _: dioxus::core::ElementId, _: usize) {}
            fn assign_node_id(&mut self, _: &'static [u8], _: dioxus::core::ElementId) {}
            fn create_placeholder(&mut self, _: dioxus::core::ElementId) {}
            fn create_text_node(&mut self, _: &str, _: dioxus::core::ElementId) {}
            fn load_template(
                &mut self,
                _: dioxus::core::Template,
                _: usize,
                _: dioxus::core::ElementId,
            ) {
            }
            fn replace_node_with(&mut self, _: dioxus::core::ElementId, _: usize) {}
            fn replace_placeholder_with_nodes(&mut self, _: &'static [u8], _: usize) {}
            fn insert_nodes_after(&mut self, _: dioxus::core::ElementId, _: usize) {}
            fn insert_nodes_before(&mut self, _: dioxus::core::ElementId, _: usize) {}
            fn set_attribute(
                &mut self,
                name: &'static str,
                _: Option<&'static str>,
                _: &dioxus::core::AttributeValue,
                _: dioxus::core::ElementId,
            ) {
                if name == "style" {
                    self.style_sets += 1;
                }
            }
            fn set_node_text(&mut self, _: &str, _: dioxus::core::ElementId) {}
            fn create_event_listener(&mut self, _: &'static str, _: dioxus::core::ElementId) {}
            fn remove_event_listener(&mut self, _: &'static str, _: dioxus::core::ElementId) {}
            fn remove_node(&mut self, _: dioxus::core::ElementId) {}
            fn push_root(&mut self, _: dioxus::core::ElementId) {}
        }

        #[derive(Debug)]
        struct TrackedKey {
            id: u32,
            clones: Rc<Cell<usize>>,
        }
        impl Clone for TrackedKey {
            fn clone(&self) -> Self {
                self.clones.set(self.clones.get() + 1);
                Self {
                    id: self.id,
                    clones: self.clones.clone(),
                }
            }
        }
        impl PartialEq for TrackedKey {
            fn eq(&self, other: &Self) -> bool {
                self.id == other.id
            }
        }
        impl Eq for TrackedKey {}
        impl Hash for TrackedKey {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.id.hash(state);
            }
        }

        const GROUP: SortableGroupId = SortableGroupId::new(309);

        #[derive(Clone, Props)]
        struct Props {
            keys: Rc<Vec<TrackedKey>>,
            dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<TrackedKey>>>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.keys, &other.keys) && Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
            }
        }

        #[component]
        fn CaptureDnd(slot: Rc<Cell<Option<DndContext<SortablePayload<TrackedKey>>>>>) -> Element {
            slot.set(Some(use_sortable_dnd::<TrackedKey>()));
            rsx! {}
        }

        fn app(props: Props) -> Element {
            rsx! {
                SortableProvider::<TrackedKey> {
                    CaptureDnd { slot: props.dnd_slot.clone() }
                    SortableGroup::<TrackedKey> {
                        id: GROUP,
                        on_reorder: move |_| {},
                        for (pos, key) in props.keys.iter().enumerate() {
                            SortableItem::<TrackedKey> {
                                key: "{key.id}",
                                id: key.clone(),
                                position: pos,
                                "data-test-id": format!("iso-item-{}", key.id),
                                "item-{key.id}"
                            }
                        }
                    }
                    SortableOverlay::<TrackedKey> {
                        settle: SettleConfig::default(),
                        "ghost"
                    }
                }
            }
        }

        let per_key: Vec<Rc<Cell<usize>>> = (0..16).map(|_| Rc::new(Cell::new(0))).collect();
        let keys = Rc::new(
            (0..16u32)
                .map(|id| TrackedKey {
                    id,
                    clones: per_key[id as usize].clone(),
                })
                .collect::<Vec<_>>(),
        );
        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = VirtualDom::new_with_props(
            app,
            Props {
                keys: keys.clone(),
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        let mut dnd = dnd_slot.get().expect("sortable dnd captured");
        dom.in_runtime(|| {
            dnd.start(
                SortablePayload::new(GROUP, keys[0].clone(), 0),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
        });
        flush_effects(&mut dom);

        // Entering settle must only mutate `style` on item 0 (plus the overlay),
        // never injecting `visibility: inherit;` onto the 15 unrelated siblings.
        let mut settle_start_muts = StyleMutationCounter::default();
        dom.in_runtime(|| {
            assert!(dnd
                .take_settling(Rect::new(0.0, 0.0, 100.0, 40.0))
                .is_some());
        });
        for _ in 0..3 {
            dom.process_events();
            dom.render_immediate(&mut settle_start_muts);
        }
        assert!(
            settle_start_muts.style_sets <= 3,
            "entering settle must only mutate style on the settling item and overlay, got {} style sets",
            settle_start_muts.style_sets
        );
        let settling_html = dioxus_ssr::render(&dom);
        assert!(
            !settling_html.contains("visibility: inherit;"),
            "entering settle must not inject visibility: inherit onto unrelated siblings: {settling_html}"
        );

        // Retargeting settle must not re-render unrelated siblings at all.
        for counter in &per_key[1..] {
            counter.set(0);
        }
        dom.in_runtime(|| {
            dnd.retarget_settle(Rect::new(0.0, 40.0, 100.0, 40.0));
        });
        flush_effects(&mut dom);
        let retarget_clones: usize = per_key[1..].iter().map(|c| c.get()).sum();
        assert_eq!(
            retarget_clones, 0,
            "unrelated sibling SortableItems must not re-render on settle retarget (observed {retarget_clones} clones)"
        );

        // Finishing settle must only emit `visibility: inherit;` (mutating `style`) on item 0.
        let mut settle_end_muts = StyleMutationCounter::default();
        dom.in_runtime(|| dnd.finish_settle());
        for _ in 0..3 {
            dom.process_events();
            dom.render_immediate(&mut settle_end_muts);
        }
        assert_eq!(
            settle_end_muts.style_sets, 1,
            "finishing settle must only update style on the previously hidden landing item, got {} style sets",
            settle_end_muts.style_sets
        );
        let done_html = dioxus_ssr::render(&dom);
        assert_eq!(
            done_html.matches("visibility: inherit;").count(),
            1,
            "only the revealed landing item should emit visibility: inherit on settle end: {done_html}"
        );
    }

    #[test]
    fn sortable_overlay_live_region_provider_props_and_hooks_hide_payload_wrapper() {
        use crate::core::DropEffect;
        use std::cell::RefCell;

        // Outside SortableProvider: try_use_sortable_dnd returns None; use_sortable_dnd panics actionably.
        let outside_res = Rc::new(RefCell::new((None::<bool>, None::<String>)));
        let mut outside_dom = VirtualDom::new_with_props(
            |slot: Rc<RefCell<(Option<bool>, Option<String>)>>| {
                let maybe = try_use_sortable_dnd::<u32>();
                let msg = capture_panic(|| {
                    let _ = use_sortable_dnd::<u32>();
                });
                *slot.borrow_mut() = (Some(maybe.is_none()), Some(msg));
                rsx! {}
            },
            outside_res.clone(),
        );
        outside_dom.rebuild_in_place();
        let (was_none, msg) = outside_res.borrow().clone();
        assert_eq!(was_none, Some(true));
        let msg = msg.expect("panic message captured");
        assert!(
            msg.contains("SortableProvider::<u32>"),
            "expected actionable panic naming SortableProvider::<u32>, got: {msg}"
        );

        // Inside SortableProvider { live_region: true, on_event } + SortableLiveRegion + SortableOverlay.
        thread_local! {
            static EVENTS: RefCell<Vec<DndEvent<SortablePayload<u32>>>> = const { RefCell::new(Vec::new()) };
            static CTX: RefCell<Option<DndContext<SortablePayload<u32>>>> = const { RefCell::new(None) };
        }
        EVENTS.with_borrow_mut(Vec::clear);

        #[component]
        fn HookProbe() -> Element {
            let ctx = use_sortable_dnd::<u32>();
            assert!(try_use_sortable_dnd::<u32>().is_some());
            CTX.with_borrow_mut(|slot| *slot = Some(ctx));
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> {
                    live_region: true,
                    on_event: move |evt| EVENTS.with_borrow_mut(|v| v.push(evt)),
                    HookProbe {}
                    SortableLiveRegion::<u32> {}
                    SortableOverlay::<u32> {
                        settle: SettleConfig::default(),
                        render_snapshot: move |snap: DragSnapshot<SortablePayload<u32>>| {
                            rsx! { span { "snap-item-{snap.payload.item}" } }
                        },
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        let html = dioxus_ssr::render(&dom);
        // Both `live_region: true` and explicit `SortableLiveRegion` mount `role="status"`.
        assert_eq!(
            html.matches(r#"role="status""#).count(),
            2,
            "expected live_region + SortableLiveRegion status regions: {html}"
        );

        let mut dnd = CTX.with_borrow(|c| c.expect("context mounted"));
        dom.in_runtime(|| {
            dnd.announce("Picked up Card 7");
            dnd.start(
                SortablePayload::new(SortableGroupId::new(1), 7, 0),
                None,
                Point::new(20.0, 30.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
        });
        flush_effects(&mut dom);

        let active_html = dioxus_ssr::render(&dom);
        assert!(active_html.contains("Picked up Card 7"), "{active_html}");
        assert!(active_html.contains("snap-item-7"), "{active_html}");
        assert!(
            EVENTS.with_borrow(|ev| ev
                .iter()
                .any(|e| matches!(e, DndEvent::Started(s) if s.payload.item == 7))),
            "SortableProvider on_event must receive Started events"
        );
    }

    #[test]
    fn sortable_item_outside_group_panics_with_actionable_message() {
        use std::cell::RefCell;

        #[derive(Clone, Props)]
        struct CaptureProps {
            slot: Rc<RefCell<Option<String>>>,
        }
        impl PartialEq for CaptureProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.slot, &other.slot)
            }
        }

        #[component]
        fn OrphanItem(props: CaptureProps) -> Element {
            let msg = capture_panic(|| {
                let _ = SortableItem(SortableItemProps {
                    id: 1u32,
                    position: 0,
                    label: None,
                    disabled: false,
                    touch: TouchSense::default(),
                    as_tag: ElementTag::Div,
                    attributes: Vec::new(),
                    children: VNode::empty(),
                });
            });
            *props.slot.borrow_mut() = Some(msg);
            rsx! {}
        }

        let captured = Rc::new(RefCell::new(None::<String>));
        let mut dom = VirtualDom::new_with_props(
            |props: CaptureProps| {
                rsx! {
                    SortableProvider::<u32> {
                        OrphanItem { slot: props.slot }
                    }
                }
            },
            CaptureProps {
                slot: captured.clone(),
            },
        );
        dom.rebuild_in_place();
        let msg = captured.borrow().clone().expect("panic captured");
        assert!(msg.contains("SortableItem<u32>"), "{msg}");
        assert!(msg.contains("SortableGroup<u32>"), "{msg}");
        assert!(msg.contains("SortableCollection<u32>"), "{msg}");
        assert!(msg.contains("SortableProvider<u32>"), "{msg}");
    }

    #[test]
    fn sortable_group_live_preview_translates_displaced_items_and_clears_on_drop() {
        use crate::core::components::update_drag_hover;
        use crate::core::{DropEffect, ZoneRegistry};
        use std::cell::RefCell;

        type SceneState = (
            DndContext<SortablePayload<u32>>,
            ZoneRegistry<SortablePayload<u32>>,
        );
        thread_local! {
            static STATE: RefCell<Option<SceneState>> = const { RefCell::new(None) };
        }

        const G1: SortableGroupId = SortableGroupId::new(401);
        const G2: SortableGroupId = SortableGroupId::new(402);

        #[component]
        fn PreviewBoard() -> Element {
            let dnd = use_sortable_dnd::<u32>();
            let reg = use_zone_registry::<SortablePayload<u32>>();
            STATE.with_borrow_mut(|slot| *slot = Some((dnd, reg)));
            rsx! {
                SortableGroup::<u32> {
                    id: G1,
                    live_preview: true,
                    transition: Duration::from_millis(150),
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, "data-test-id": "p-1", "one" }
                    SortableItem::<u32> { id: 2, position: 1, "data-test-id": "p-2", "two" }
                    SortableItem::<u32> { id: 3, position: 2, "data-test-id": "p-3", "three" }
                }
                SortableGroup::<u32> {
                    id: G2,
                    live_preview: true,
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 4, position: 0, "data-test-id": "p-4", "four" }
                }
            }
        }

        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> { PreviewBoard {} }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        // Idle: no live_preview transforms or data-dnd-motion.
        let idle_html = dioxus_ssr::render(&dom);
        assert!(
            !idle_html.contains("translate3d") && !idle_html.contains(r#"data-dnd-motion="true""#),
            "idle items must not emit live_preview styles: {idle_html}"
        );

        let (mut dnd, mut reg) = STATE.with_borrow(|s| s.expect("board mounted"));
        let records = dom.in_runtime(|| reg.records());
        let g1_zone = records[0].id;
        let i1_zone = records[1].id;
        let i2_zone = records[2].id;
        let i3_zone = records[3].id;

        dom.in_runtime(|| {
            reg.set_rect(g1_zone, Rect::new(0.0, 0.0, 120.0, 200.0));
            reg.set_rect(i1_zone, Rect::new(0.0, 0.0, 120.0, 40.0));
            reg.set_rect(i2_zone, Rect::new(0.0, 44.0, 120.0, 40.0));
            reg.set_rect(i3_zone, Rect::new(0.0, 88.0, 120.0, 40.0));

            dnd.start(
                SortablePayload::new(G1, 1, 0),
                Some(g1_zone),
                Point::new(50.0, 120.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            // Hover bottom half of item 3 -> DropPlacement::After(3) shifts items 2 and 3 up by -44px.
            update_drag_hover(
                reg,
                &mut dnd,
                None,
                Point::new(50.0, 120.0),
                DropEffect::Move,
            );
        });
        flush_effects(&mut dom);

        let html = dioxus_ssr::render(&dom);
        let tag_of = |html: &str, id: &str| -> String {
            html.split("<div ")
                .find(|s| s.contains(&format!(r#"data-test-id="{id}""#)))
                .and_then(|s| s.split('>').next())
                .expect("item opening tag")
                .to_string()
        };

        let tag1 = tag_of(&html, "p-1");
        let tag2 = tag_of(&html, "p-2");
        let tag3 = tag_of(&html, "p-3");
        let tag4 = tag_of(&html, "p-4");

        assert!(
            !tag1.contains("translate3d") && !tag1.contains("data-dnd-motion"),
            "dragged item must not displace itself: <div {tag1}>"
        );
        assert!(
            tag2.contains("translate3d(0px, -44px, 0)")
                && tag2.contains("transition: transform 150ms ease;")
                && tag2.contains(r#"data-dnd-motion="true""#),
            "item 2 must displace up by -44px: <div {tag2}>"
        );
        assert!(
            tag3.contains("translate3d(0px, -44px, 0)")
                && tag3.contains("transition: transform 150ms ease;")
                && tag3.contains(r#"data-dnd-motion="true""#),
            "item 3 must displace up by -44px: <div {tag3}>"
        );
        assert!(
            !tag4.contains("translate3d") && !tag4.contains("data-dnd-motion"),
            "items in other groups must not displace: <div {tag4}>"
        );

        // Hover group background below items -> DropPlacement::Append still shifts items 2 and 3.
        dom.in_runtime(|| {
            let p = Point::new(50.0, 170.0);
            dnd.update_pointer(p);
            update_drag_hover(reg, &mut dnd, None, p, DropEffect::Move);
        });
        flush_effects(&mut dom);
        let append_html = dioxus_ssr::render(&dom);
        assert!(
            tag_of(&append_html, "p-2").contains("translate3d(0px, -44px, 0)"),
            "hovering group background must project Append: {append_html}"
        );

        // Ending drag clears transforms immediately.
        dom.in_runtime(|| dnd.cancel());
        flush_effects(&mut dom);
        let cleared_html = dioxus_ssr::render(&dom);
        assert!(
            !cleared_html.contains("translate3d")
                && !cleared_html.contains(r#"data-dnd-motion="true""#),
            "ending drag must clear live_preview transforms: {cleared_html}"
        );
    }

    #[test]
    fn sortable_group_multi_select_emits_data_selected_batches_drag_rejects_self_and_forwards_events(
    ) {
        use crate::core::components::{deliver_drop, DropCompletion, DropDelivery, SettleRoute};
        use crate::core::{DropEffect, ZoneRegistry};
        use crate::multiselect::use_selection;
        use std::cell::RefCell;

        let p = SortablePayload::new(SortableGroupId::new(1), 10u32, 0);
        assert_eq!(p.count(), 1);
        assert_eq!(p.dragged_items(), vec![10]);
        let batch_p = p.with_selected(vec![10, 20, 30]);
        assert_eq!(batch_p.count(), 3);
        assert_eq!(batch_p.dragged_items(), vec![10, 20, 30]);

        let ev = ReorderEvent::new(
            10u32,
            SortableGroupId::new(1),
            SortableGroupId::new(1),
            DropPlacement::Append,
        );
        assert_eq!(ev.moved_items(), vec![10]);
        assert_eq!(ev.with_selected(vec![10, 20]).moved_items(), vec![10, 20]);

        type MultiBoardState = (
            DndContext<SortablePayload<u32>>,
            ZoneRegistry<SortablePayload<u32>>,
            Selection<u32>,
        );
        thread_local! {
            static STATE: RefCell<Option<MultiBoardState>> = const { RefCell::new(None) };
            static REORDERS: RefCell<Vec<ReorderEvent<u32>>> = const { RefCell::new(Vec::new()) };
        }
        REORDERS.with_borrow_mut(Vec::clear);

        const G1: SortableGroupId = SortableGroupId::new(501);
        const G2: SortableGroupId = SortableGroupId::new(502);

        #[component]
        fn MultiBoard() -> Element {
            let dnd = use_sortable_dnd::<u32>();
            let reg = use_zone_registry::<SortablePayload<u32>>();
            let sel = use_selection::<u32>();
            STATE.with_borrow_mut(|slot| *slot = Some((dnd, reg, sel)));
            rsx! {
                SortableGroup::<u32> {
                    id: G1,
                    selection: Some(sel),
                    on_reorder: move |ev| REORDERS.with_borrow_mut(|v| v.push(ev)),
                    SortableItem::<u32> { id: 1, position: 0, "data-test-id": "m-1", "one" }
                    SortableItem::<u32> { id: 2, position: 1, "data-test-id": "m-2", "two" }
                    SortableItem::<u32> { id: 3, position: 2, "data-test-id": "m-3", "three" }
                    SortableItem::<u32> { id: 4, position: 3, "data-test-id": "m-4", "four" }
                }
                SortableGroup::<u32> {
                    id: G2,
                    selection: Some(sel),
                    on_reorder: move |ev| REORDERS.with_borrow_mut(|v| v.push(ev)),
                    SortableItem::<u32> { id: 5, position: 0, "data-test-id": "m-5", "five" }
                }
            }
        }

        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> { MultiBoard {} }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        let (mut dnd, mut reg, mut sel) = STATE.with_borrow(|s| s.expect("board mounted"));
        // Select in reverse visual order (3 then 1) plus item 5 from G2 -> visual order in G1 is [1, 3], then 5.
        dom.in_runtime(|| {
            sel.select_only(3);
            sel.toggle(1);
            sel.toggle(5);
        });
        flush_effects(&mut dom);
        assert_eq!(dom.in_runtime(|| sel.items()), vec![3, 1, 5]);

        let html = dioxus_ssr::render(&dom);
        for (id_str, selected) in [
            ("m-1", true),
            ("m-2", false),
            ("m-3", true),
            ("m-4", false),
            ("m-5", true),
        ] {
            let tag = html
                .split("<div ")
                .find(|s| s.contains(&format!(r#"data-test-id="{id_str}""#)))
                .and_then(|s| s.split('>').next())
                .expect("item opening tag");
            assert_eq!(
                tag.contains(r#"data-selected="true""#),
                selected,
                "{id_str} data-selected mismatch: <div {tag}>"
            );
        }

        // Verify item 1's Draggable payload carries `[1, 3, 5]` (visual order in G1 + cross-group key 5),
        // while unselected item 2 carries an empty `selected` vec.
        dom.in_runtime(|| {
            dnd.start(
                SortablePayload::new(G1, 1, 0).with_selected(vec![1, 3, 5]),
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
        });
        flush_effects(&mut dom);
        let drag_selected_html = dioxus_ssr::render(&dom);
        let m1_tag = drag_selected_html
            .split("<div ")
            .find(|s| s.contains(r#"data-test-id="m-1""#))
            .and_then(|s| s.split('>').next())
            .expect("m-1 opening tag");
        assert!(
            m1_tag.contains(r#"data-dragging="true""#),
            "selected item 1's payload must match visual-order batch [1, 3, 5]: <div {m1_tag}>"
        );
        dom.in_runtime(|| {
            dnd.cancel();
            dnd.start(
                SortablePayload::new(G1, 2, 1),
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
        });
        flush_effects(&mut dom);
        let drag_unselected_html = dioxus_ssr::render(&dom);
        let m2_tag = drag_unselected_html
            .split("<div ")
            .find(|s| s.contains(r#"data-test-id="m-2""#))
            .and_then(|s| s.split('>').next())
            .expect("m-2 opening tag");
        assert!(
            m2_tag.contains(r#"data-dragging="true""#),
            "unselected item 2 must carry empty selected batch: <div {m2_tag}>"
        );
        dom.in_runtime(|| dnd.cancel());
        flush_effects(&mut dom);

        let records = dom.in_runtime(|| reg.records());
        let i1_zone = records[1].id;
        let i3_zone = records[3].id;
        let i4_zone = records[4].id;
        let g2_zone = records[5].id;

        // Dropping batch [1, 3] onto 1 or 3 must be rejected for both pointer and keyboard queries.
        let batch_payload = SortablePayload::new(G1, 1, 0).with_selected(vec![1, 3]);
        for mode in [DragMode::default(), DragMode::Keyboard] {
            let mut query = DropQuery::new(batch_payload.clone());
            query.mode = mode;
            query.proposed_effect = DropEffect::Move;
            let acceptable: Vec<ZoneId> = dom.in_runtime(|| {
                reg.acceptable_query(&query)
                    .into_iter()
                    .map(|r| r.id)
                    .collect()
            });
            assert!(
                !acceptable.contains(&i1_zone) && !acceptable.contains(&i3_zone),
                "batch drop onto any item in payload.selected must be rejected ({mode:?})"
            );
            assert!(
                acceptable.contains(&i4_zone) && acceptable.contains(&g2_zone),
                "non-selected item and other group must accept batch ({mode:?})"
            );
        }

        // deliver_drop onto item 3 is Rejected; direct on_drop onto item 3 is a no-op.
        dom.in_runtime(|| {
            reg.set_rect(i3_zone, Rect::new(0.0, 80.0, 100.0, 40.0));
            reg.set_rect(i4_zone, Rect::new(0.0, 120.0, 100.0, 40.0));
            reg.set_rect(g2_zone, Rect::new(200.0, 0.0, 100.0, 200.0));
            dnd.start(
                batch_payload.clone(),
                None,
                Point::new(50.0, 90.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            let rejected = deliver_drop(
                reg,
                &mut dnd,
                SettleRoute::Disabled,
                DropCompletion::None,
                i3_zone,
                Point::new(50.0, 90.0),
                DropEffect::Move,
            );
            assert_eq!(rejected, DropDelivery::Rejected);

            // Direct on_drop invocation is also a no-op.
            records[3]
                .on_drop
                .call(DropOutcome::new(batch_payload.clone(), i3_zone));
        });
        assert!(REORDERS.with_borrow(|v| v.is_empty()));

        // Drop batch onto item 4 (bottom edge -> After(4)) forwards `selected: [1, 3]`.
        dom.in_runtime(|| {
            let delivered = deliver_drop(
                reg,
                &mut dnd,
                SettleRoute::Disabled,
                DropCompletion::None,
                i4_zone,
                Point::new(50.0, 155.0),
                DropEffect::Move,
            );
            assert_eq!(delivered, DropDelivery::Delivered);

            // Drop batch onto G2 group background (Append) also forwards `selected: [1, 3]`.
            dnd.start(
                batch_payload.clone(),
                None,
                Point::new(250.0, 50.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            let delivered_group = deliver_drop(
                reg,
                &mut dnd,
                SettleRoute::Disabled,
                DropCompletion::None,
                g2_zone,
                Point::new(250.0, 50.0),
                DropEffect::Move,
            );
            assert_eq!(delivered_group, DropDelivery::Delivered);
        });

        REORDERS.with_borrow(|events| {
            assert_eq!(
                events.as_slice(),
                [
                    ReorderEvent::new(1, G1, G1, DropPlacement::After(4)).with_selected(vec![1, 3]),
                    ReorderEvent::new(1, G1, G2, DropPlacement::Append).with_selected(vec![1, 3]),
                ]
            );
        });
    }

    #[test]
    fn apply_multi_reorder_and_multi_group_reorder_handle_batches_atomically() {
        let g1 = SortableGroupId::new(1);
        let g2 = SortableGroupId::new(2);
        let g3 = SortableGroupId::new(3);

        // Single-item delegation (empty or len 1).
        let mut single = vec![1u32, 2, 3];
        assert_eq!(
            apply_multi_reorder(
                &mut single,
                &ReorderEvent::new(1, g1, g1, DropPlacement::On(3))
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(single, vec![3, 2, 1]);

        // Same-list batch Before, deduplicating batch keys in order.
        let mut list = vec![1u32, 2, 3, 4, 5];
        assert_eq!(
            apply_multi_reorder(
                &mut list,
                &ReorderEvent::new(1, g1, g1, DropPlacement::Before(5))
                    .with_selected(vec![1, 3, 1])
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(list, vec![2, 4, 1, 3, 5]);

        // Same-list batch After.
        assert_eq!(
            apply_multi_reorder(
                &mut list,
                &ReorderEvent::new(1, g1, g1, DropPlacement::After(2)).with_selected(vec![1, 3])
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(list, vec![2, 1, 3, 4, 5]);

        // Same-list batch On inserts contiguously before `over`.
        assert_eq!(
            apply_multi_reorder(
                &mut list,
                &ReorderEvent::new(1, g1, g1, DropPlacement::On(5)).with_selected(vec![1, 3])
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(list, vec![2, 4, 1, 3, 5]);

        // Already-in-place -> NoOp.
        assert_eq!(
            apply_multi_reorder(
                &mut list,
                &ReorderEvent::new(1, g1, g1, DropPlacement::Before(5)).with_selected(vec![1, 3])
            ),
            ReorderOutcome::NoOp
        );

        // Target inside batch -> NoOp untouched.
        let snapshot = list.clone();
        assert_eq!(
            apply_multi_reorder(
                &mut list,
                &ReorderEvent::new(1, g1, g1, DropPlacement::After(3)).with_selected(vec![1, 3])
            ),
            ReorderOutcome::NoOp
        );
        assert_eq!(list, snapshot);

        // Missing target -> MissingTarget untouched.
        assert_eq!(
            apply_multi_reorder(
                &mut list,
                &ReorderEvent::new(1, g1, g1, DropPlacement::Before(99)).with_selected(vec![1, 3])
            ),
            ReorderOutcome::MissingTarget
        );
        assert_eq!(list, snapshot);

        // Cross-group on same-list helper -> CrossGroup untouched.
        assert_eq!(
            apply_multi_reorder(
                &mut list,
                &ReorderEvent::new(1, g1, g2, DropPlacement::Append).with_selected(vec![1, 3])
            ),
            ReorderOutcome::CrossGroup
        );
        assert_eq!(list, snapshot);

        // Non-Clone struct support with apply_multi_reorder_by and apply_multi_group_reorder_by.
        #[derive(Debug, PartialEq, Eq)]
        struct Item(u32);
        let mut owned = vec![Item(1), Item(2), Item(3), Item(4)];
        assert_eq!(
            apply_multi_reorder_by(
                &mut owned,
                &ReorderEvent::new(1, g1, g1, DropPlacement::Append).with_selected(vec![1, 2]),
                |i| i.0,
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(owned, vec![Item(3), Item(4), Item(1), Item(2)]);

        // Multi-group batch moves: same-group, cross-group, mixed-group selection, new group Append, atomic errors.
        let mut groups = HashMap::from([(g1, vec![1u32, 2, 3]), (g2, vec![4, 5])]);
        // Mixed-group selection [1 (from g1), 5 (from g2)] moved After(4) in g2.
        assert_eq!(
            apply_multi_group_reorder(
                &mut groups,
                &ReorderEvent::new(1, g1, g2, DropPlacement::After(4)).with_selected(vec![1, 5])
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(groups[&g1], vec![2, 3]);
        assert_eq!(groups[&g2], vec![4, 1, 5]);

        // Missing target leaves all groups completely untouched (atomic).
        let before_err = groups.clone();
        assert_eq!(
            apply_multi_group_reorder(
                &mut groups,
                &ReorderEvent::new(2, g1, g2, DropPlacement::Before(999)).with_selected(vec![2, 3])
            ),
            ReorderOutcome::MissingTarget
        );
        assert_eq!(groups, before_err);

        // Target inside batch -> NoOp untouched.
        assert_eq!(
            apply_multi_group_reorder(
                &mut groups,
                &ReorderEvent::new(1, g2, g2, DropPlacement::On(5)).with_selected(vec![1, 5])
            ),
            ReorderOutcome::NoOp
        );
        assert_eq!(groups, before_err);

        // Append batch into missing g3 creates g3.
        assert_eq!(
            apply_multi_group_reorder(
                &mut groups,
                &ReorderEvent::new(2, g1, g3, DropPlacement::Append).with_selected(vec![2, 1])
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(groups[&g1], vec![3]);
        assert_eq!(groups[&g2], vec![4, 5]);
        assert_eq!(groups[&g3], vec![2, 1]);

        // Struct variant `apply_multi_group_reorder_by` (non-Clone).
        let mut struct_groups = HashMap::from([
            (g1, vec![Item(10), Item(20), Item(30)]),
            (g2, vec![Item(40), Item(50)]),
        ]);
        assert_eq!(
            apply_multi_group_reorder_by(
                &mut struct_groups,
                &ReorderEvent::new(10, g1, g2, DropPlacement::Before(50))
                    .with_selected(vec![10, 30]),
                |i| i.0,
            ),
            ReorderOutcome::Applied
        );
        assert_eq!(struct_groups[&g1], vec![Item(20)]);
        assert_eq!(
            struct_groups[&g2],
            vec![Item(40), Item(10), Item(30), Item(50)]
        );
    }

    #[test]
    fn sortable_semantic_tags_render_table_tbody_and_tr_without_div_wrappers() {
        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> {
                    table {
                        SortableCollection::<u32> {
                            items: vec![1u32, 2],
                            item_key: move |id: u32| id.to_string(),
                            as_tag: ElementTag::Tbody,
                            item_tag: ElementTag::Tr,
                            on_reorder: move |_| {},
                            render: move |id: u32| rsx! { td { "row-{id}" } },
                        }
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains(r#"<tbody data-sortable-group="true""#),
            "SortableCollection as_tag: Tbody must render <tbody data-sortable-group=\"true\">: {html}"
        );
        assert_eq!(
            html.matches("<tr ").count(),
            2,
            "SortableCollection item_tag: Tr must render one <tr> per item: {html}"
        );
        assert!(
            html.contains(r#"data-sortable-item="true""#),
            "<tr> items must carry data-sortable-item=\"true\": {html}"
        );
        assert!(
            !html.contains("<div"),
            "table SortableCollection must not inject any <div> wrappers: {html}"
        );
    }
}
