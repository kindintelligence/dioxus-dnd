//! Live preview state for one sortable group: the projected offsets that
//! slide displaced items, the selected batch, and the slots frozen at pickup
//! (`PreviewTracker`). `use_group_preview` is the one way in; it recomputes
//! on drag, hover and layout changes and is read by the group's items through
//! `GroupContext`. Geometry lives in `slots.rs`, placement in `ops.rs`.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;

use crate::core::access::TryAccess;
use crate::core::types::DragGeneration;
use crate::core::{
    ActivationPolicy, Axis, Direction, DndContext, DropQuery, Easing, JoinedWindow, Point, Rect,
    SettleGeneration, ZoneId, ZoneRegistry,
};
use crate::multiselect::Selection;

use super::ops::project_offsets_fast;
use super::slots::{follow_offset, linear_offsets, slots_bounds, target_slot, SlotLayout};
use super::types::{
    item_drop_placement, DropPlacement, DropTargetRecord, MountedItem, OrderedItem, Placement,
    ReorderEvent, Revision, SortStrategy, SortTargeting, SortableGroupId, SortableKey,
    SortablePayload, SourcePreview,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LivePreviewOffset {
    pub(super) offset: Point,
    pub(super) transition_ms: f64,
}

#[derive(Clone)]
pub(super) struct ProjectedOffsets<K>(pub(super) Rc<HashMap<K, Point>>);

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
pub(super) struct SelectedSet<K>(pub(super) Rc<HashSet<K>>);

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
pub(super) struct SelectedBatch<K>(pub(super) Rc<Vec<K>>);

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
    Slot {
        index: usize,
        placement: Placement,
    },
    Append,
    /// Slot targeting with the pointer back on the dragged item's own slot.
    Origin,
}

/// What a group's preview showed for a drop of its own drag.
pub(super) enum Shown<K> {
    /// The dragged item moved to this placement.
    Move(DropPlacement<K>),
    /// The dragged item back in its own slot.
    Origin,
    /// No placement; the zone that caught the drop decides.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProjectedPlacementKey {
    drag_gen: Option<DragGeneration>,
    mounted_rev: Revision,
    base_rects_rev: Revision,
    placement: CachedPlacement,
}

pub(super) struct LastDropTargetGroup<K: SortableKey> {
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
    pub(super) fn new() -> Self {
        Self {
            slot: CopyValue::new(None),
            marker: std::marker::PhantomData,
        }
    }

    pub(super) fn record(&self, token: Option<SettleGeneration>, group: SortableGroupId) {
        let mut slot = self.slot;
        let _ = slot.try_write().while_alive().map(|mut v| {
            *v = token.map(|generation| DropTargetRecord { generation, group });
        });
    }

    pub(super) fn group_for(&self, token: SettleGeneration) -> Option<SortableGroupId> {
        self.slot
            .try_read()
            .while_alive()
            .and_then(|v| *v)
            .filter(|rec| rec.generation == token)
            .map(|rec| rec.group)
    }

    pub(super) fn clear(&self) {
        if self
            .slot
            .try_read()
            .while_alive()
            .is_some_and(|v| v.is_some())
        {
            let mut slot = self.slot;
            let _ = slot.try_write().while_alive().map(|mut v| *v = None);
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
    /// `base_rects` in `ordered` order: the group's slots for slot targeting.
    slots: Vec<Option<Rect>>,
    last_placement: Option<CachedPlacement>,
    /// Slot the dragged item targets under slot targeting (`None` = its own).
    slot_target: Option<usize>,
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
            slots: Vec::new(),
            last_placement: None,
            slot_target: None,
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
        self.slots.clear();
        self.last_placement = None;
        self.slot_target = None;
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
            self.slot_target = None;
            self.has_missing_base_rects = self.fill_missing_base_rects(delta, registry);
            self.rebuild_slots();
        } else if self.has_missing_base_rects {
            self.has_missing_base_rects = self.fill_missing_base_rects(delta, registry);
            self.rebuild_slots();
        }

        delta
    }

    fn rebuild_slots(&mut self) {
        self.slots.clear();
        self.slots.extend(
            self.ordered
                .iter()
                .map(|item| self.base_rects.get(&item.key).copied()),
        );
    }

    fn index_of(&self, key: &K) -> Option<usize> {
        self.ordered_ids
            .iter()
            .position(|candidate| candidate == key)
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

#[must_use]
fn is_pointer_past_last_item(
    pointer: Point,
    last_rect: Rect,
    strategy: SortStrategy,
    rtl: bool,
) -> bool {
    match strategy {
        SortStrategy::LinearVertical => pointer.y >= last_rect.y + last_rect.height,
        SortStrategy::LinearHorizontal => {
            if rtl {
                pointer.x <= last_rect.x
            } else {
                pointer.x >= last_rect.x + last_rect.width
            }
        }
        SortStrategy::GridInsert | SortStrategy::GridSwap => {
            pointer.y >= last_rect.y + last_rect.height
                || (pointer.y >= last_rect.y
                    && if rtl {
                        pointer.x <= last_rect.x
                    } else {
                        pointer.x >= last_rect.x + last_rect.width
                    })
        }
    }
}

pub(super) struct PreviewInputs<K: SortableKey> {
    pub(super) group_id: SortableGroupId,
    pub(super) zone: ZoneId,
    pub(super) dnd: DndContext<SortablePayload<K>>,
    pub(super) joined: Option<JoinedWindow<SortablePayload<K>>>,
    pub(super) registry: ZoneRegistry<SortablePayload<K>>,
    pub(super) strategy: Signal<SortStrategy>,
    pub(super) targeting: Signal<SortTargeting>,
    pub(super) source_preview: Signal<SourcePreview>,
    pub(super) live_preview: Signal<bool>,
    pub(super) mounted_items: CopyValue<HashMap<K, MountedItem>>,
    pub(super) mounted_rev: CopyValue<Revision>,
}

const fn slot_layout(strategy: SortStrategy) -> SlotLayout {
    match strategy {
        SortStrategy::LinearVertical => SlotLayout::Linear(Axis::Vertical),
        SortStrategy::LinearHorizontal => SlotLayout::Linear(Axis::Horizontal),
        SortStrategy::GridInsert | SortStrategy::GridSwap => SlotLayout::Grid,
    }
}

/// Placement of an item moving from slot `from` to slot `to`.
const fn slot_placement(strategy: SortStrategy, from: usize, to: usize) -> Placement {
    if matches!(strategy, SortStrategy::GridSwap) {
        Placement::On
    } else if to > from {
        Placement::After
    } else {
        Placement::Before
    }
}

/// One group's view of the drag in flight: the item order and slots frozen
/// at pickup, kept in a cache the preview memos and the drop both read.
/// `Copy` handle. [`Self::pick_up`] freezes the cache for each drag that
/// starts in the group and the preview methods re-sync it as the drag runs;
/// [`Self::slot_drop`] and [`Self::holds_slot`] read it as it stands, since
/// by drop time the drag state they would sync against is already gone.
pub(super) struct PreviewTracker<K: SortableKey> {
    cache: CopyValue<LivePreviewCache<K>>,
    zone: ZoneId,
    dnd: DndContext<SortablePayload<K>>,
    registry: ZoneRegistry<SortablePayload<K>>,
    strategy: Signal<SortStrategy>,
    mounted_items: CopyValue<HashMap<K, MountedItem>>,
    mounted_rev: CopyValue<Revision>,
}

impl<K: SortableKey> Copy for PreviewTracker<K> {}
impl<K: SortableKey> Clone for PreviewTracker<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: SortableKey> PreviewTracker<K> {
    /// Sync the cache to the current drag and return how far the group has
    /// moved (scrolled) since pickup.
    fn sync(&self) -> Option<Point> {
        let current_gen = self.dnd.drag_generation_peek();
        let current_group_origin = self.registry.cached_rect(self.zone).map(|r| r.origin());
        let current_mounted_rev = *self.mounted_rev.try_peek().while_alive()?;
        let mut cache = self.cache;
        let mut cache = cache.try_write().while_alive()?;
        Some(cache.sync(
            current_gen,
            current_group_origin,
            current_mounted_rev,
            &self.mounted_items,
            &self.registry,
        ))
    }

    /// How far the group has moved since pickup, without re-syncing.
    fn scroll_since_pickup(&self, cache: &LivePreviewCache<K>) -> Point {
        let now = self.registry.cached_rect(self.zone).map(|r| r.origin());
        match (cache.base_group_origin, now) {
            (Some(then), Some(now)) => now - then,
            _ => Point::default(),
        }
    }

    fn clear_target(&self) {
        let mut cache = self.cache;
        let Some(mut cache) = cache.try_write().while_alive() else {
            return;
        };
        cache.last_placement = None;
        cache.slot_target = None;
    }

    /// Slot targeting for a pointer at `pointer` (client coordinates): the
    /// slot the item dragged out of slot `from` takes, remembered for the
    /// next move.
    fn track_slot(&self, from: usize, pointer: Point) -> Option<Option<usize>> {
        let delta = self.sync()?;
        let layout = slot_layout(*self.strategy.peek());
        let mut cache = self.cache;
        let mut cache = cache.try_write().while_alive()?;
        let target = target_slot(
            &cache.slots,
            from,
            cache.slot_target,
            pointer - delta,
            layout,
        );
        cache.slot_target = target;
        Some(target)
    }

    /// Freeze this group's order and slots for a drag that just picked up
    /// one of its items, so a drop always reads the drag it ends.
    pub(super) fn pick_up(&self) {
        let _ = self.sync();
    }

    /// Where a pointer release at `client` puts `active` under slot
    /// targeting; `None` commits nothing (released on its own slot or
    /// outside the slots).
    ///
    /// Reads the order and target the drag ended with (frozen at
    /// [`Self::pick_up`]): by the time a drop is delivered the drag state is
    /// already taken, so re-syncing would throw away the target the user saw.
    pub(super) fn slot_drop(&self, active: &K, client: Point) -> Option<DropPlacement<K>> {
        let delta = {
            let cache = self.cache.try_read().while_alive()?;
            self.scroll_since_pickup(&cache)
        };
        let strategy = *self.strategy.peek();
        let cache = self.cache.try_read().while_alive()?;
        let at = client - delta;
        if !slots_bounds(&cache.slots)?.contains(at) {
            return None;
        }
        let from = cache.index_of(active)?;
        let to = target_slot(
            &cache.slots,
            from,
            cache.slot_target,
            at,
            slot_layout(strategy),
        )?;
        let target = cache.ordered_ids.get(to)?.clone();
        Some(DropPlacement::from_item(
            target,
            slot_placement(strategy, from, to),
        ))
    }

    /// The placement the preview last showed for this group's own drag.
    pub(super) fn shown_drop(&self) -> Shown<K> {
        let Some(cache) = self.cache.try_read().while_alive() else {
            return Shown::Nothing;
        };
        match cache.last_placement {
            None => Shown::Nothing,
            Some(CachedPlacement::Origin) => Shown::Origin,
            Some(CachedPlacement::Append) => Shown::Move(DropPlacement::Append),
            Some(CachedPlacement::Slot { index, placement }) => cache
                .ordered_ids
                .get(index)
                .map_or(Shown::Nothing, |target| {
                    Shown::Move(DropPlacement::from_item(target.clone(), placement))
                }),
        }
    }

    /// Translation that keeps the dragged `key` under the pointer, within the
    /// group's slots (along the axis for linear strategies).
    pub(super) fn follow(&self, key: &K, pointer: Point, grab: Point) -> Option<Point> {
        let delta = self.sync()?;
        let axis = match *self.strategy.peek() {
            SortStrategy::LinearVertical => Some(Axis::Vertical),
            SortStrategy::LinearHorizontal => Some(Axis::Horizontal),
            SortStrategy::GridInsert | SortStrategy::GridSwap => None,
        };
        let cache = self.cache.try_read().while_alive()?;
        let slot = cache.base_rects.get(key)?.translate(delta);
        let bounds = slots_bounds(&cache.slots)?.translate(delta);
        Some(follow_offset(slot, bounds, pointer, grab, axis))
    }

    /// Whether `key` holds slot `index` in the frozen order.
    pub(super) fn holds_slot(&self, index: usize, key: &K) -> bool {
        self.cache
            .try_read()
            .while_alive()
            .is_some_and(|cache| cache.ordered_ids.get(index) == Some(key))
    }
}

/// Live drag tracking for one group: the frozen-order [`PreviewTracker`],
/// the resolved target, and the projected item offsets.
pub(super) struct GroupPreview<K: SortableKey> {
    pub(super) tracker: PreviewTracker<K>,
    placement: Memo<Option<ProjectedPlacementKey>>,
    pub(super) offsets: Memo<ProjectedOffsets<K>>,
}

impl<K: SortableKey> Copy for GroupPreview<K> {}
impl<K: SortableKey> Clone for GroupPreview<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: SortableKey> GroupPreview<K> {
    /// Subscribing read of the slot the drop would take (slot targeting).
    pub(super) fn target_slot(&self) -> Option<usize> {
        match (*self.placement.read())?.placement {
            CachedPlacement::Slot { index, .. } => Some(index),
            CachedPlacement::Append | CachedPlacement::Origin => None,
        }
    }
}

pub(super) fn use_group_preview<K: SortableKey>(inputs: PreviewInputs<K>) -> GroupPreview<K> {
    let PreviewInputs {
        group_id,
        zone,
        dnd,
        joined,
        registry,
        strategy: strategy_state,
        targeting: targeting_state,
        source_preview: source_preview_state,
        live_preview: live_preview_state,
        mounted_items,
        mounted_rev,
    } = inputs;

    let mut preview_cache = use_hook(|| CopyValue::new(LivePreviewCache::<K>::new()));
    let tracker = PreviewTracker {
        cache: preview_cache,
        zone,
        dnd,
        registry,
        strategy: strategy_state,
        mounted_items,
        mounted_rev,
    };

    // Stage 1: resolve the hovered `CachedPlacement` in `O(1)` with zero clones.
    // Intra-slot pointer moves return the identical `Copy` key so Stage 2 never runs.
    let projected_placement = use_memo(move || -> Option<ProjectedPlacementKey> {
        let targeting = *targeting_state.read();
        let tracks = *live_preview_state.read()
            || targeting == SortTargeting::Slot
            || *source_preview_state.read() == SourcePreview::Follow;
        if !tracks || !dnd.dragging() {
            if let Some(mut cache) = preview_cache.try_write().while_alive() {
                cache.clear();
            }
            return None;
        }
        let active_meta = dnd.with_payload(|p| p.map(|p| (p.group, p.position)));
        let Some((active_group, active_position)) = active_meta else {
            if let Some(mut cache) = preview_cache.try_write().while_alive() {
                cache.clear();
            }
            return None;
        };
        if active_group != group_id {
            tracker.clear_target();
            return None;
        }

        // Snapshot untranslated base rects once per drag generation so mid-drag
        // `RectRefresh` passes measuring CSS-translated items never corrupt offsets.
        let current_gen = dnd.drag_generation_peek();
        let group_delta = tracker.sync()?;

        let strategy = *strategy_state.read();
        let placement = if targeting == SortTargeting::Slot {
            let over = current_over_zone(&dnd, joined);
            let (from, over_index) = {
                let cache = preview_cache.try_read().while_alive()?;
                let from = dnd.with_payload_peek(|p| p.and_then(|p| cache.index_of(&p.item)))?;
                match over {
                    // Another group took the hover: hand the drag off.
                    Some(z) if z != zone && !cache.zone_to_index.contains_key(&z) => {
                        drop(cache);
                        tracker.clear_target();
                        return None;
                    }
                    Some(z) => (from, cache.zone_to_index.get(&z).copied()),
                    None => (from, None),
                }
            };
            let target = if dnd.mode().is_pointer() {
                let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
                tracker.track_slot(from, pointer)?
            } else {
                over_index.filter(|&index| index != from)
            };
            match target {
                Some(index) => CachedPlacement::Slot {
                    index,
                    placement: slot_placement(strategy, from, index),
                },
                None => CachedPlacement::Origin,
            }
        } else {
            let Some(over_zone) = current_over_zone(&dnd, joined) else {
                if let Some(mut cache) = preview_cache.try_write().while_alive() {
                    cache.last_placement = None;
                }
                return None;
            };
            if over_zone == zone {
                let is_empty = preview_cache
                    .try_read()
                    .while_alive()
                    .is_none_or(|cache| cache.ordered.is_empty());
                if is_empty || !dnd.mode().is_pointer() {
                    CachedPlacement::Append
                } else {
                    let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
                    let (last_rect, prev_placement) = {
                        let cache = preview_cache.try_read().while_alive()?;
                        let last = cache
                            .ordered
                            .last()
                            .and_then(|item| cache.base_rects.get(&item.key).copied())
                            .map(|r| r.translate(group_delta));
                        (last, cache.last_placement)
                    };
                    let is_tail = match last_rect {
                        None => true,
                        Some(r) => is_pointer_past_last_item(
                            pointer,
                            r,
                            strategy,
                            registry.direction() == Direction::Rtl,
                        ),
                    };
                    if is_tail {
                        CachedPlacement::Append
                    } else {
                        prev_placement?
                    }
                }
            } else {
                let hit = {
                    let cache = preview_cache.try_read().while_alive()?;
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
                    if let Some(mut cache) = preview_cache.try_write().while_alive() {
                        cache.last_placement = None;
                    }
                    return None;
                };
                if is_dragged_or_selected {
                    if let Some(mut cache) = preview_cache.try_write().while_alive() {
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
            }
        };

        let (resolved_rev, resolved_rects_rev) = {
            let mut cache = preview_cache.try_write().while_alive()?;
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
    let offsets = use_memo(move || -> ProjectedOffsets<K> {
        let Some(key) = *projected_placement.read() else {
            return empty_offsets.clone();
        };
        if !*live_preview_state.read() {
            return empty_offsets.clone();
        }
        let linear_slots = *targeting_state.read() == SortTargeting::Slot;
        let strategy = *strategy_state.read();
        let Some(cache) = preview_cache.try_read().while_alive() else {
            return empty_offsets.clone();
        };
        if cache.drag_gen != key.drag_gen
            || cache.mounted_rev != key.mounted_rev
            || cache.base_rects_rev != key.base_rects_rev
        {
            return empty_offsets.clone();
        }
        let placement = match key.placement {
            CachedPlacement::Origin => return empty_offsets.clone(),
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
            // Slot targeting in a row or column shifts by measured pitch so
            // rows of different sizes keep their spacing.
            if let (true, SlotLayout::Linear(axis), CachedPlacement::Slot { index, .. }) =
                (linear_slots, slot_layout(strategy), key.placement)
            {
                if active.selected.len() <= 1 {
                    if let Some(from) = cache.index_of(&active.item) {
                        return linear_offsets(&cache.slots, from, index, axis)
                            .into_iter()
                            .filter_map(|(slot, offset)| {
                                Some((cache.ordered_ids.get(slot)?.clone(), offset))
                            })
                            .collect();
                    }
                }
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

    GroupPreview {
        tracker,
        placement: projected_placement,
        offsets,
    }
}

fn ordered_items_from<K: SortableKey>(
    mounted_items: &CopyValue<HashMap<K, MountedItem>>,
) -> Vec<OrderedItem<K>> {
    let Some(map) = mounted_items.try_read().while_alive() else {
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

pub(super) fn compute_selected_batch_from_items<K: SortableKey>(
    mounted_items: &CopyValue<HashMap<K, MountedItem>>,
    items: Vec<K>,
) -> Vec<K> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut seen: HashSet<&K> = HashSet::with_capacity(items.len());
    let mut in_group: Vec<(usize, MountedItem)> = Vec::new();
    let mut outside_group: Vec<usize> = Vec::new();
    if let Some(map) = mounted_items.try_read().while_alive() {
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

pub(super) fn pointer_over_selected_peer<K: SortableKey>(
    mounted_items: &CopyValue<HashMap<K, MountedItem>>,
    registry: &ZoneRegistry<SortablePayload<K>>,
    selected: &[K],
    point: Point,
) -> bool {
    if selected.len() <= 1 {
        return false;
    }
    let Some(map) = mounted_items.try_read().while_alive() else {
        return false;
    };
    selected.iter().any(|key| {
        map.get(key)
            .and_then(|item| registry.cached_rect(item.zone))
            .is_some_and(|rect| rect.contains(point))
    })
}

pub(super) struct GroupContext<K: SortableKey> {
    pub(super) id: SortableGroupId,
    pub(super) zone: ZoneId,
    pub(super) strategy: Signal<SortStrategy>,
    pub(super) activation: Signal<Option<ActivationPolicy>>,
    pub(super) accepts: Signal<Option<Callback<DropQuery<SortablePayload<K>>, bool>>>,
    pub(super) priority: Signal<i32>,
    pub(super) on_reorder: Callback<ReorderEvent<K>>,
    pub(super) selection: Signal<Option<Selection<K>>>,
    pub(super) selected_set: Memo<SelectedSet<K>>,
    pub(super) selected_batch: Memo<SelectedBatch<K>>,
    pub(super) live_preview: Signal<bool>,
    pub(super) transition: Signal<Duration>,
    pub(super) easing: Signal<Easing>,
    pub(super) targeting: Signal<SortTargeting>,
    pub(super) source_preview: Signal<SourcePreview>,
    pub(super) preview: GroupPreview<K>,
    pub(super) mounted_items: CopyValue<HashMap<K, MountedItem>>,
    pub(super) mounted_rev: CopyValue<Revision>,
    pub(super) batch_mounted_rev: CopyValue<Revision>,
    pub(super) positions_rev: Signal<Revision>,
}

impl<K: SortableKey> Copy for GroupContext<K> {}
impl<K: SortableKey> Clone for GroupContext<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: SortableKey> GroupContext<K> {
    pub(super) fn ordered_items(&self) -> Vec<OrderedItem<K>> {
        ordered_items_from(&self.mounted_items)
    }

    pub(super) fn ordered_keys(&self) -> Vec<K> {
        self.ordered_items().into_iter().map(|i| i.key).collect()
    }

    pub(super) fn bump_mounted_rev(&mut self) {
        if let Some(mut rev) = self.mounted_rev.try_write().while_alive() {
            rev.bump();
        }
    }

    pub(super) fn bump_positions_rev(&mut self) {
        let next = self.positions_rev.try_peek().while_alive().map(|r| {
            let mut next = *r;
            next.bump();
            next
        });
        if let Some(next) = next {
            if let Some(mut rev) = self.positions_rev.try_write().while_alive() {
                *rev = next;
            }
        }
    }

    pub(super) fn selected_batch_for(&self, id: &K) -> Vec<K> {
        let sel_set = self.selected_set.read();
        if !sel_set.0.contains(id) {
            return Vec::new();
        }
        let mounted_rev = self
            .mounted_rev
            .try_read()
            .while_alive()
            .map(|r| *r)
            .unwrap_or_default();
        let batch_rev = self
            .batch_mounted_rev
            .try_read()
            .while_alive()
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
