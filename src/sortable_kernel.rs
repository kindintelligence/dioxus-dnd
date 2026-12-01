//! Stable-ID sortable primitives built on the shared drag-and-drop core.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{BuildHasher, Hash};
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::components::{
    merge_style_invariant_last, protect_attributes, render_element_tag, take_attribute,
    FlatDropZone,
};
use crate::core::types::{next_auto_id, AUTO_ID_BASE};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SortableGroupId(u64);

impl SortableGroupId {
    /// Construct an explicit group id in the user-owned `u32` range.
    #[must_use]
    pub const fn new(value: u32) -> Self {
        Self(value as u64)
    }

    /// Construct an explicit group id from a `u64` if it lies in the user-owned range (`< 2^32`).
    #[must_use]
    pub const fn try_new(value: u64) -> Option<Self> {
        if value < AUTO_ID_BASE {
            Some(Self(value))
        } else {
            None
        }
    }

    #[must_use]
    pub fn auto() -> Self {
        Self(next_auto_id(&NEXT_GROUP, "sortable group"))
    }

    /// Raw numeric value of this group id.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Whether this id was minted by [`Self::auto`] (`>= 2^32`).
    #[must_use]
    pub const fn is_auto(self) -> bool {
        self.0 >= AUTO_ID_BASE
    }

    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u32> for SortableGroupId {
    fn from(value: u32) -> Self {
        Self::new(value)
    }
}

impl fmt::Display for SortableGroupId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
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
    pub fn count(&self) -> usize {
        self.selected.len().max(1)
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
    const fn edges(self) -> EdgeSet {
        match self {
            Self::LinearVertical => EdgeSet::Vertical,
            Self::LinearHorizontal | Self::GridInsert => EdgeSet::Horizontal,
            Self::GridSwap => EdgeSet::All,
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

fn project_layout_for_event<K, S>(
    items: &[K],
    rects: &HashMap<K, Rect, S>,
    event: &ReorderEvent<K>,
) -> Vec<ItemTransform<K>>
where
    K: Clone + Eq + Hash,
    S: BuildHasher,
{
    let mut projected = items.to_vec();
    if !apply_multi_reorder_with(&mut projected, event, |item, key| item == key).is_applied() {
        return Vec::new();
    }

    projected
        .iter()
        .enumerate()
        .filter_map(|(new_index, item)| {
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
    let group = SortableGroupId::new(0);
    let event = ReorderEvent::new(active.clone(), group, group, target.clone());
    project_layout_for_event(items, rects, &event)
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

fn dedup_keys<K: PartialEq>(keys: &[K]) -> Vec<&K> {
    let mut unique = Vec::with_capacity(keys.len());
    for key in keys {
        if !unique.contains(&key) {
            unique.push(key);
        }
    }
    unique
}

fn apply_multi_reorder_with<T, K>(
    items: &mut Vec<T>,
    event: &ReorderEvent<K>,
    matches: impl Fn(&T, &K) -> bool,
) -> ReorderOutcome
where
    K: PartialEq,
{
    let batch = dedup_keys(&event.selected);
    if batch.len() <= 1 {
        return apply_reorder_with(items, event, matches);
    }
    if event.from_group != event.to_group {
        return ReorderOutcome::CrossGroup;
    }

    let mut picked: Vec<usize> = Vec::with_capacity(batch.len());
    for key in &batch {
        if let Some(idx) = items
            .iter()
            .enumerate()
            .position(|(idx, item)| matches(item, key) && !picked.contains(&idx))
        {
            picked.push(idx);
        }
    }
    if picked.is_empty() {
        return ReorderOutcome::MissingActive;
    }

    match &event.target {
        DropPlacement::Before(over) | DropPlacement::After(over) | DropPlacement::On(over) => {
            if batch.contains(&over) {
                return ReorderOutcome::NoOp;
            }
            if !items.iter().any(|item| matches(item, over)) {
                return ReorderOutcome::MissingTarget;
            }
        }
        DropPlacement::Append => {}
    }

    let remaining: Vec<usize> = (0..items.len())
        .filter(|idx| !picked.contains(idx))
        .collect();
    let insert_at = match &event.target {
        DropPlacement::Append => remaining.len(),
        DropPlacement::Before(over) | DropPlacement::On(over) => {
            let Some(pos) = remaining.iter().position(|&idx| matches(&items[idx], over)) else {
                return ReorderOutcome::MissingTarget;
            };
            pos
        }
        DropPlacement::After(over) => {
            let Some(pos) = remaining.iter().position(|&idx| matches(&items[idx], over)) else {
                return ReorderOutcome::MissingTarget;
            };
            pos + 1
        }
    };

    let mut new_order = remaining;
    new_order.splice(insert_at..insert_at, picked);
    if new_order.iter().enumerate().all(|(i, &orig)| i == orig) {
        return ReorderOutcome::NoOp;
    }

    let mut slots: Vec<Option<T>> = items.drain(..).map(Some).collect();
    for orig_idx in new_order {
        items.push(slots[orig_idx].take().expect("valid permutation index"));
    }
    ReorderOutcome::Applied
}

fn apply_multi_group_reorder_with<T, K, S>(
    groups: &mut HashMap<SortableGroupId, Vec<T>, S>,
    event: &ReorderEvent<K>,
    matches: impl Fn(&T, &K) -> bool,
) -> ReorderOutcome
where
    K: PartialEq,
    S: BuildHasher,
{
    let batch = dedup_keys(&event.selected);
    if batch.len() <= 1 {
        return apply_group_reorder_with(groups, event, matches);
    }

    let mut search_order: Vec<SortableGroupId> = Vec::with_capacity(groups.len());
    if groups.contains_key(&event.from_group) {
        search_order.push(event.from_group);
    }
    if event.to_group != event.from_group && groups.contains_key(&event.to_group) {
        search_order.push(event.to_group);
    }
    let mut rest: Vec<SortableGroupId> = groups
        .keys()
        .copied()
        .filter(|&gid| gid != event.from_group && gid != event.to_group)
        .collect();
    rest.sort_unstable();
    search_order.extend(rest);

    let mut located: Vec<(SortableGroupId, usize)> = Vec::with_capacity(batch.len());
    for key in &batch {
        'search: for &gid in &search_order {
            if let Some(items) = groups.get(&gid) {
                for (idx, item) in items.iter().enumerate() {
                    if matches(item, key) && !located.contains(&(gid, idx)) {
                        located.push((gid, idx));
                        break 'search;
                    }
                }
            }
        }
    }
    if located.is_empty() {
        return ReorderOutcome::MissingActive;
    }

    match &event.target {
        DropPlacement::Before(over) | DropPlacement::After(over) | DropPlacement::On(over) => {
            if batch.contains(&over) {
                return ReorderOutcome::NoOp;
            }
            if !groups
                .get(&event.to_group)
                .is_some_and(|dst| dst.iter().any(|item| matches(item, over)))
            {
                return ReorderOutcome::MissingTarget;
            }
        }
        DropPlacement::Append => {}
    }

    if located.iter().all(|&(gid, _)| gid == event.to_group) {
        if let Some(dst) = groups.get(&event.to_group) {
            let picked: Vec<usize> = located.iter().map(|&(_, idx)| idx).collect();
            let remaining: Vec<usize> =
                (0..dst.len()).filter(|idx| !picked.contains(idx)).collect();
            let insert_at = match &event.target {
                DropPlacement::Append => remaining.len(),
                DropPlacement::Before(over) | DropPlacement::On(over) => {
                    let Some(pos) = remaining.iter().position(|&idx| matches(&dst[idx], over))
                    else {
                        return ReorderOutcome::MissingTarget;
                    };
                    pos
                }
                DropPlacement::After(over) => {
                    let Some(pos) = remaining.iter().position(|&idx| matches(&dst[idx], over))
                    else {
                        return ReorderOutcome::MissingTarget;
                    };
                    pos + 1
                }
            };
            let mut new_order = remaining;
            new_order.splice(insert_at..insert_at, picked);
            if new_order.iter().enumerate().all(|(i, &orig)| i == orig) {
                return ReorderOutcome::NoOp;
            }
        }
    }

    let mut touched_groups: Vec<SortableGroupId> = Vec::new();
    for &(gid, _) in &located {
        if !touched_groups.contains(&gid) {
            touched_groups.push(gid);
        }
    }
    let mut pools: Vec<(SortableGroupId, Vec<Option<T>>)> = touched_groups
        .into_iter()
        .map(|gid| {
            let pool = groups
                .get_mut(&gid)
                .expect("located group exists")
                .drain(..)
                .map(Some)
                .collect();
            (gid, pool)
        })
        .collect();
    let mut extracted: Vec<T> = Vec::with_capacity(located.len());
    for &(gid, idx) in &located {
        let (_, pool) = pools
            .iter_mut()
            .find(|(id, _)| *id == gid)
            .expect("touched group exists");
        extracted.push(pool[idx].take().expect("unique located element"));
    }
    for (gid, pool) in pools {
        let vec = groups.get_mut(&gid).expect("touched group exists");
        vec.extend(pool.into_iter().flatten());
    }

    let dst = groups.entry(event.to_group).or_default();
    let insert_at = match &event.target {
        DropPlacement::Append => dst.len(),
        DropPlacement::Before(over) | DropPlacement::On(over) => dst
            .iter()
            .position(|item| matches(item, over))
            .unwrap_or(dst.len()),
        DropPlacement::After(over) => dst
            .iter()
            .position(|item| matches(item, over))
            .map_or(dst.len(), |pos| pos + 1),
    };
    dst.splice(insert_at..insert_at, extracted);
    ReorderOutcome::Applied
}

/// Apply a single-item or multi-select batch [`ReorderEvent`] to a same-list collection of keys `K`.
///
/// Delegates to [`apply_reorder`] when `event.selected.len() <= 1`. For multi-item batches,
/// duplicates are removed while preserving order, targets inside the batch return
/// [`ReorderOutcome::NoOp`], missing targets leave `items` untouched, and
/// [`DropPlacement::On`] inserts the batch contiguously immediately before `over`.
pub fn apply_multi_reorder<K: PartialEq>(
    items: &mut Vec<K>,
    event: &ReorderEvent<K>,
) -> ReorderOutcome {
    apply_multi_reorder_with(items, event, |item, key| item == key)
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
    K: PartialEq,
{
    apply_multi_reorder_with(items, event, |item, target| key(item) == *target)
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
    K: PartialEq,
    S: BuildHasher,
{
    apply_multi_group_reorder_with(groups, event, |item, key| item == key)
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
    K: PartialEq,
    S: BuildHasher,
{
    apply_multi_group_reorder_with(groups, event, |item, target| key(item) == *target)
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

fn current_settle_token<T: Clone + 'static>(
    dnd: &DndContext<T>,
    membership: Option<JoinedWindow<T>>,
) -> Option<SettleGeneration> {
    match membership {
        Some(joined) => joined.world.settle_token(joined.key),
        None => dnd.settle_generation(),
    }
}

fn peek_settle_token<T: Clone + 'static>(
    dnd: &DndContext<T>,
    membership: Option<JoinedWindow<T>>,
) -> Option<SettleGeneration> {
    match membership {
        Some(joined) => joined.world.peek_settle_token(joined.key),
        None => dnd.settle_generation_peek(),
    }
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

fn retarget_settle_node<K: Clone + 'static>(
    mut dnd: DndContext<SortablePayload<K>>,
    joined: Option<JoinedWindow<SortablePayload<K>>>,
    mounted: Rc<MountedData>,
    generation: SettleGeneration,
) {
    // Sync path on web avoids a frame-0 glide toward zone center before retargeting.
    if let Some(rect) = crate::core::platform::client_rect(&mounted) {
        if peek_settle_token(&dnd, joined) == Some(generation) {
            dnd.retarget_settle(rect);
        }
        return;
    }
    spawn(async move {
        if let Ok(r) = mounted.get_client_rect().await {
            if peek_settle_token(&dnd, joined) == Some(generation) {
                dnd.retarget_settle(Rect::new(
                    r.origin.x,
                    r.origin.y,
                    r.size.width,
                    r.size.height,
                ));
            }
        }
    });
}

struct LastDropTargetGroup<K: SortableKey> {
    slot: CopyValue<Option<(SettleGeneration, SortableGroupId)>>,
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
            *v = token.map(|gen| (gen, group));
        });
    }

    fn group_for(&self, token: SettleGeneration) -> Option<SortableGroupId> {
        self.slot
            .try_read()
            .ok()
            .and_then(|v| *v)
            .filter(|&(gen, _)| gen == token)
            .map(|(_, group)| group)
    }

    fn clear(&self) {
        if self.slot.try_read().is_ok_and(|v| v.is_some()) {
            let mut slot = self.slot;
            let _ = slot.try_write().map(|mut v| *v = None);
        }
    }
}

struct LivePreviewCache<K> {
    drag_gen: Option<u64>,
    base_group_origin: Option<Point>,
    base_rects: HashMap<K, Rect>,
    last_placement: Option<DropPlacement<K>>,
}

impl<K> LivePreviewCache<K> {
    fn new() -> Self {
        Self {
            drag_gen: None,
            base_group_origin: None,
            base_rects: HashMap::new(),
            last_placement: None,
        }
    }

    fn clear(&mut self) {
        self.drag_gen = None;
        self.base_group_origin = None;
        self.base_rects.clear();
        self.last_placement = None;
    }
}

fn pointer_over_selected_peer<K: SortableKey>(
    mounted_items: &CopyValue<HashMap<K, (usize, ZoneId)>>,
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
            .and_then(|&(_, item_zone)| registry.cached_rect(item_zone))
            .is_some_and(|rect| rect.contains(point))
    })
}

struct GroupContext<K: SortableKey> {
    id: SortableGroupId,
    zone: ZoneId,
    strategy: Memo<SortStrategy>,
    activation: Memo<Option<ActivationPolicy>>,
    accepts: Callback<SortablePayload<K>, bool>,
    on_reorder: Callback<ReorderEvent<K>>,
    selection: Memo<Option<Selection<K>>>,
    live_preview: Memo<bool>,
    transition: Memo<Duration>,
    projected_offsets: Memo<HashMap<K, Point>>,
    mounted_items: CopyValue<HashMap<K, (usize, ZoneId)>>,
    positions_rev: Signal<u64>,
}

impl<K: SortableKey> Copy for GroupContext<K> {}
impl<K: SortableKey> Clone for GroupContext<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: SortableKey> GroupContext<K> {
    fn ordered_keys(&self) -> Vec<K> {
        let Ok(map) = self.mounted_items.try_read() else {
            return Vec::new();
        };
        let mut entries: Vec<(K, usize, ZoneId)> = map
            .iter()
            .map(|(k, &(pos, zid))| (k.clone(), pos, zid))
            .collect();
        entries.sort_by_key(|&(_, pos, zid)| (pos, zid));
        entries.into_iter().map(|(k, _, _)| k).collect()
    }
}

fn compute_selected_batch<K: SortableKey>(
    group: &GroupContext<K>,
    selection: Option<Selection<K>>,
    id: &K,
) -> Vec<K> {
    let Some(sel) = selection else {
        return Vec::new();
    };
    if !sel.is_selected(id) {
        return Vec::new();
    }
    let selected_items = sel.items();
    let ordered_in_group = group.ordered_keys();
    let mut batch = Vec::with_capacity(selected_items.len());
    for key in ordered_in_group {
        if selected_items.contains(&key) && !batch.contains(&key) {
            batch.push(key);
        }
    }
    for key in selected_items {
        if !batch.contains(&key) {
            batch.push(key);
        }
    }
    batch
}

const SORTABLE_ITEM_BASE_STYLE_PROPS: &[&str] = &[
    "touch-action",
    "user-select",
    "-webkit-user-select",
    "-webkit-touch-callout",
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
    rsx! {
        for keyed_group_id in [group_id] {
            SortableGroupInstance::<K> {
                key: "{keyed_group_id}",
                group_id: keyed_group_id,
                label: label.clone(),
                strategy,
                activation: activation.clone(),
                accepts,
                priority,
                selection,
                live_preview,
                transition,
                as_tag,
                on_reorder,
                attributes: attributes.clone(),
                {children.clone()}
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
    let strategy_state = use_memo(use_reactive!(|strategy| strategy));
    let activation_state = use_memo(use_reactive!(|activation| activation));
    let accepts_state = use_memo(use_reactive!(|accepts| accepts));
    let selection_state = use_memo(use_reactive!(|selection| selection));
    let live_preview_state = use_memo(use_reactive!(|live_preview| live_preview));
    let transition_state = use_memo(use_reactive!(|transition| transition));
    let mounted_items = use_hook(|| CopyValue::new(HashMap::<K, (usize, ZoneId)>::new()));
    let positions_rev = use_signal(|| 0u64);
    let mut preview_cache = use_hook(|| CopyValue::new(LivePreviewCache::<K>::new()));
    let group_accepts = use_callback(move |payload: SortablePayload<K>| {
        let cb = *accepts_state.read();
        cb.is_none_or(|cb| cb.call(payload))
    });
    let reorder = use_callback(move |event| on_reorder.call(event));

    let projected_offsets = use_memo(move || -> HashMap<K, Point> {
        if !*live_preview_state.read() || !dnd.dragging() {
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.clear();
            }
            return HashMap::new();
        }
        let Some(active) = dnd.payload() else {
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.clear();
            }
            return HashMap::new();
        };
        if active.group != group_id {
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.last_placement = None;
            }
            return HashMap::new();
        }
        let ordered = {
            let Ok(map) = mounted_items.try_read() else {
                return HashMap::new();
            };
            let mut entries: Vec<(K, usize, ZoneId)> = map
                .iter()
                .map(|(k, &(pos, zid))| (k.clone(), pos, zid))
                .collect();
            entries.sort_by_key(|&(_, pos, zid)| (pos, zid));
            entries
        };

        // Snapshot untranslated base rects once per drag generation so mid-drag
        // `RectRefresh` passes measuring CSS-translated items never corrupt offsets.
        let current_gen = dnd.drag_generation_peek();
        let current_group_origin = registry.cached_rect(zone).map(|r| r.origin());
        let (base_rects, group_delta, prev_placement) = {
            let Ok(mut cache) = preview_cache.try_write() else {
                return HashMap::new();
            };
            if cache.drag_gen != current_gen {
                cache.clear();
                cache.drag_gen = current_gen;
                cache.base_group_origin = current_group_origin;
            } else if cache.base_group_origin.is_none() {
                cache.base_group_origin = current_group_origin;
            }
            let delta = match (cache.base_group_origin, current_group_origin) {
                (Some(initial), Some(current)) => current - initial,
                _ => Point::default(),
            };
            for (k, _, zid) in &ordered {
                if !cache.base_rects.contains_key(k) {
                    if let Some(rect) = registry.cached_rect(*zid) {
                        cache.base_rects.insert(
                            k.clone(),
                            Rect::new(rect.x - delta.x, rect.y - delta.y, rect.width, rect.height),
                        );
                    }
                }
            }
            (
                cache.base_rects.clone(),
                delta,
                cache.last_placement.clone(),
            )
        };

        let Some(over_zone) = current_over_zone(&dnd, joined) else {
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.last_placement = None;
            }
            return HashMap::new();
        };
        let strategy = *strategy_state.read();
        let placement = if over_zone == zone {
            if ordered.is_empty() || !dnd.mode().is_pointer() {
                DropPlacement::Append
            } else {
                let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
                let last_rect = ordered
                    .last()
                    .and_then(|(k, _, _)| base_rects.get(k).copied())
                    .map(|r| {
                        Rect::new(r.x + group_delta.x, r.y + group_delta.y, r.width, r.height)
                    });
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
                    DropPlacement::Append
                } else if let Some(prev) = prev_placement {
                    prev
                } else {
                    return HashMap::new();
                }
            }
        } else if let Some((over_id, over_pos, item_zone)) =
            ordered.iter().find(|&&(_, _, zid)| zid == over_zone)
        {
            if *over_id == active.item
                || (active.selected.len() > 1 && active.selected.contains(over_id))
            {
                if let Ok(mut cache) = preview_cache.try_write() {
                    cache.last_placement = None;
                }
                return HashMap::new();
            }
            let mode = dnd.mode();
            let edge = if mode.is_pointer() && strategy != SortStrategy::GridSwap {
                let r = registry.cached_rect(*item_zone);
                let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
                r.map(|rect| crate::core::edge_of(pointer, rect, strategy.edges()))
            } else {
                None
            };
            let pl = item_drop_placement(
                strategy,
                mode,
                active.group,
                group_id,
                active.position,
                *over_pos,
                edge,
            );
            DropPlacement::from_item(over_id.clone(), pl)
        } else {
            // Hovering outside this group: return without subscribing to pointer moves.
            if let Ok(mut cache) = preview_cache.try_write() {
                cache.last_placement = None;
            }
            return HashMap::new();
        };

        if let Ok(mut cache) = preview_cache.try_write() {
            cache.last_placement = Some(placement.clone());
        }

        let ordered_ids: Vec<K> = ordered.iter().map(|(k, _, _)| k.clone()).collect();
        let event = ReorderEvent::new(active.item, group_id, group_id, placement)
            .with_selected(active.selected);
        project_layout_for_event(&ordered_ids, &base_rects, &event)
            .into_iter()
            .map(|t| (t.id, t.offset))
            .collect()
    });

    use_context_provider(|| GroupContext {
        id: group_id,
        zone,
        strategy: strategy_state,
        activation: activation_state,
        accepts: group_accepts,
        on_reorder: reorder,
        selection: selection_state,
        live_preview: live_preview_state,
        transition: transition_state,
        projected_offsets,
        mounted_items,
        positions_rev,
    });

    let accepts_query = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        if !group_accepts.call(query.payload.clone()) {
            return false;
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
    protect_attributes(&mut attributes, &["data-sortable-group"]);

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
    let caller_onclick = take_attribute(&mut attributes, "onclick");
    let custom_role = take_attribute(&mut attributes, "role");
    let custom_tabindex = take_attribute(&mut attributes, "tabindex");

    // Register `(position, zone_id)` non-reactively; guard removal with `item_zone_id`
    // so an unmounting key never deletes a freshly mounted replacement.
    let mut prev_registered_key = use_hook(|| CopyValue::new(None::<K>));
    {
        let prev = prev_registered_key.try_read().ok().and_then(|k| k.clone());
        if let Ok(mut map) = group.mounted_items.try_write() {
            if let Some(old_key) = prev {
                if old_key != id && map.get(&old_key).is_some_and(|&(_, z)| z == item_zone_id) {
                    map.remove(&old_key);
                }
            }
            map.insert(id.clone(), (position, item_zone_id));
        }
        prev_registered_key.set(Some(id.clone()));
    }
    let mut notified_slot = use_hook(|| CopyValue::new(None::<(K, usize)>));
    let slot_id = id.clone();
    use_effect(use_reactive!(|(slot_id, position)| {
        let current = (slot_id, position);
        let changed = notified_slot
            .try_read()
            .ok()
            .is_none_or(|prev| prev.as_ref() != Some(&current));
        if changed {
            notified_slot.set(Some(current));
            let next = group.positions_rev.peek().wrapping_add(1);
            group.positions_rev.set(next);
        }
    }));
    let mut drop_items = group.mounted_items;
    let mut drop_positions_rev = group.positions_rev;
    use_drop(move || {
        let key = prev_registered_key.try_read().ok().and_then(|k| k.clone());
        if let Some(key) = key {
            let mut removed = false;
            if let Ok(mut map) = drop_items.try_write() {
                if map.get(&key).is_some_and(|&(_, z)| z == item_zone_id) {
                    map.remove(&key);
                    removed = true;
                }
            }
            if removed {
                if let Ok(next) = drop_positions_rev.try_peek().map(|v| v.wrapping_add(1)) {
                    if let Ok(mut rev) = drop_positions_rev.try_write() {
                        *rev = next;
                    }
                }
            }
        }
    });

    let mut mounted_node = use_hook(|| CopyValue::new(None::<Rc<MountedData>>));
    let mut was_settling = use_hook(|| CopyValue::new(false));
    let mut batch_rev = use_signal(|| 0u64);
    let _ = batch_rev();

    let selection = *group.selection.read();
    let is_selected = selection.is_some_and(|sel| sel.is_selected(&id));
    let positions_rev = if is_selected {
        *group.positions_rev.read()
    } else {
        0
    };
    let selected_batch = compute_selected_batch(&group, selection, &id);
    let payload =
        SortablePayload::new(group.id, id.clone(), position).with_selected(selected_batch.clone());

    let click_allowed = use_hook(|| Rc::new(Cell::new(false)));
    let click_id = id.clone();
    let click_allowed_flag = click_allowed.clone();
    let composed_click = use_callback(move |evt: MouseEvent| {
        click_allowed_flag.set(true);
        if let Some(mut sel) = *group.selection.peek() {
            let ordered = group.ordered_keys();
            sel.click_in_order(click_id.clone(), evt.modifiers(), &ordered);
        }
    });
    let has_caller_click = matches!(
        caller_onclick,
        Some(dioxus::core::AttributeValue::Listener(_))
    );

    let target = id.clone();
    let accepts_target = id.clone();
    let strategy = *group.strategy.read();
    let activation = group.activation.read().clone().unwrap_or_default();
    let accepts_query = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        if !group.accepts.call(query.payload.clone()) {
            return false;
        }
        if query.payload.selected.len() > 1 && query.payload.selected.contains(&accepts_target) {
            return false;
        }
        query.mode.is_pointer()
            || query.payload.group != group.id
            || query.payload.item != accepts_target
    });
    let on_drop = use_callback(move |outcome: DropOutcome<SortablePayload<K>>| {
        let active = outcome.payload;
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
                DropPlacement::from_item(target.clone(), placement),
            )
            .with_selected(active.selected),
        );
    });

    let mut drop_opts = DropZoneOptions::new(on_drop)
        .with_id(item_zone_id)
        .with_edge(strategy.edges())
        .with_accepts_query(accepts_query);
    if let Some(zone_label) = label.clone() {
        drop_opts = drop_opts.with_label(zone_label);
    }
    let drop_attrs = use_drop_zone_attrs(drop_opts);

    let mut drag_opts = DraggableOptions::new(payload)
        .with_zone(group.zone)
        .with_disabled(disabled)
        .with_activation(activation)
        .with_touch(touch)
        .with_as_tag(as_tag)
        .with_on_click((selection.is_some() || has_caller_click).then_some(composed_click));
    if custom_role.is_some() {
        drag_opts = drag_opts.with_role(None);
    }
    if let Some(drag_label) = label {
        drag_opts = drag_opts.with_label(drag_label);
    }
    let drag_attrs = use_draggable_attrs(drag_opts);

    // Refresh visual batch order once if siblings finished updating positions later in the render pass.
    let sync_id = id.clone();
    let rendered_batch = selected_batch;
    use_effect(use_reactive!(|(
        is_selected,
        position,
        positions_rev,
        rendered_batch,
    )| {
        let _ = (position, positions_rev);
        if !is_selected {
            return;
        }
        let latest = compute_selected_batch(&group, *group.selection.peek(), &sync_id);
        if latest != rendered_batch {
            let next = batch_rev.peek().wrapping_add(1);
            batch_rev.set(next);
        }
    }));

    let settle_token = current_settle_token(&dnd, joined);
    if settle_token.is_none() {
        if let Some(last_target) = last_drop_target {
            last_target.clear();
        }
    }
    let settle_target_group =
        settle_token.and_then(|gen| last_drop_target.and_then(|lt| lt.group_for(gen)));
    let matches_settle_group = settle_target_group.is_none_or(|g| g == group.id);
    let settle_payload = settle_token
        .filter(|_| matches_settle_group)
        .and_then(|_| dnd.payload());
    let auto_settling = settle_payload
        .as_ref()
        .is_some_and(|p| p.item == id || p.selected.contains(&id));
    let is_primary_settle_target = settle_payload.as_ref().is_some_and(|p| p.item == id);

    // Retarget settle when an already-mounted item becomes the landing target
    // (same-group reorder); `onmounted` handles freshly mounted cross-group moves.
    use_effect(use_reactive!(|(is_primary_settle_target, settle_token)| {
        if is_primary_settle_target {
            if let (Some(mounted), Some(generation)) = (
                mounted_node.try_read().ok().and_then(|m| m.clone()),
                settle_token,
            ) {
                retarget_settle_node(dnd, joined, mounted, generation);
            }
        }
    }));

    let live_preview_transform = if *group.live_preview.read() && !drag_attrs.dragging {
        if dnd.dragging() {
            let active_in_group = dnd
                .payload()
                .is_some_and(|p| p.group == group.id && p.item != id && !p.selected.contains(&id));
            if active_in_group {
                let offset = group
                    .projected_offsets
                    .read()
                    .get(&id)
                    .copied()
                    .filter(|p| p.is_finite())
                    .unwrap_or_default();
                let transition_ms = group.transition.read().as_secs_f64() * 1000.0;
                Some((offset, transition_ms))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    protect_attributes(
        &mut attributes,
        &[
            "data-sortable-item",
            "data-selected",
            "data-settling",
            "data-dnd-motion",
            "data-active",
            "data-over",
            "data-rejected",
            "data-edge",
            "data-dragging",
            "data-disabled",
            "onmounted",
            "onpointerdown",
            "onpointermove",
            "onpointerup",
            "onpointercancel",
            "onlostpointercapture",
            "onpointerleave",
            "onfocus",
            "onblur",
            "ontouchmove",
            "oncontextmenu",
            "aria-roledescription",
            "onkeydown",
            "onfocusout",
        ],
    );

    let prev_settling = was_settling.try_read().is_ok_and(|v| *v);
    let visibility_override = if auto_settling {
        was_settling.set(true);
        Some(" visibility: hidden;")
    } else if prev_settling {
        was_settling.set(false);
        Some(" visibility: inherit;")
    } else if settle_token.is_some() && matches_settle_group {
        Some(" visibility: inherit;")
    } else {
        None
    };

    let mut functional_style = String::with_capacity(160);
    functional_style.push_str(drag_attrs.base_style());
    if let Some(vis) = visibility_override {
        functional_style.push_str(vis);
    }
    if let Some((offset, transition_ms)) = live_preview_transform {
        let _ = std::fmt::Write::write_fmt(
            &mut functional_style,
            format_args!(
                " transform: translate3d({}px, {}px, 0); transition: transform {transition_ms}ms ease;",
                offset.x, offset.y
            ),
        );
    }
    let invariant_props = match (
        live_preview_transform.is_some(),
        visibility_override.is_some(),
    ) {
        (true, true) => SORTABLE_ITEM_MOTION_SETTLE_STYLE_PROPS,
        (true, false) => SORTABLE_ITEM_MOTION_STYLE_PROPS,
        (false, true) => SORTABLE_ITEM_SETTLE_STYLE_PROPS,
        (false, false) => SORTABLE_ITEM_BASE_STYLE_PROPS,
    };
    let style = merge_style_invariant_last(&mut attributes, &functional_style, invariant_props);

    let aux = drag_attrs.aux_for_tag(as_tag);
    let zone_id = drop_attrs.zone_id;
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
        if let Some(slot) = merged_attrs.iter_mut().find(|attr| attr.name == "role") {
            slot.value = role;
        } else {
            merged_attrs.push(Attribute::new("role", role, None, false));
        }
    }
    if let Some(tabindex) = custom_tabindex {
        if let Some(slot) = merged_attrs.iter_mut().find(|attr| attr.name == "tabindex") {
            slot.value = tabindex;
        } else {
            merged_attrs.push(Attribute::new("tabindex", tabindex, None, false));
        }
    }
    merged_attrs.extend(drop_attrs.data_attrs());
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
    merged_attrs.push(Attribute::new("style", style, None, false));
    let mounted_id = id;
    merged_attrs.push(dioxus::html::events::onmounted(
        move |evt: Event<MountedData>| {
            let mounted: Rc<MountedData> = evt.data();
            drop_attrs.on_mounted(mounted.clone());
            drag_attrs.on_mounted(mounted.clone());
            mounted_node.set(Some(mounted.clone()));
            if let Some(generation) = peek_settle_token(&dnd, joined) {
                let matches_group = last_drop_target
                    .and_then(|lt| lt.group_for(generation))
                    .is_none_or(|g| g == group.id);
                if matches_group && dnd.payload_peek().is_some_and(|p| p.item == mounted_id) {
                    retarget_settle_node(dnd, joined, mounted, generation);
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

        assert_eq!(SortStrategy::GridInsert.edges(), EdgeSet::Horizontal);
        let tile = Rect::new(100.0, 20.0, 200.0, 50.0);
        let left_edge = edge_of(
            Point::new(140.0, 65.0),
            tile,
            SortStrategy::GridInsert.edges(),
        );
        let right_edge = edge_of(
            Point::new(260.0, 25.0),
            tile,
            SortStrategy::GridInsert.edges(),
        );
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
            let gen = dnd
                .settle_generation_peek()
                .expect("active settle generation");
            retarget_settle_node(
                dnd,
                None,
                Rc::new(MountedData::new(StubMountedRect(landed_rect))),
                gen,
            );
            // A stale generation token must not overwrite the active settle target.
            retarget_settle_node(
                dnd,
                None,
                Rc::new(MountedData::new(StubMountedRect(stale_rect))),
                SettleGeneration::from_raw(0),
            );
        });
        flush_effects(&mut dom);

        // Auto-SettleSlot must hide items 1 and 2, keep item 3 visible, and retarget settle rect to item-1.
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
                    tag.contains("visibility: inherit;"),
                    "{item_id} must stay visible: <div {tag}>"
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
