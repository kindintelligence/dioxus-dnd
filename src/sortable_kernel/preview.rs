//! Live preview state for one sortable group: the offsets that slide displaced
//! items, the selected batch, and the slots frozen at pickup.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;

use crate::core::access::TryAccess;
use crate::core::types::DragGeneration;
use crate::core::{
    ActivationPolicy, Axis, Direction, DndContext, DragMode, DropQuery, Easing, JoinedWindow,
    Point, Rect, SettleGeneration, ZoneId, ZoneRegistry,
};
use crate::multiselect::Selection;

use super::ops::{batch, project_offsets_fast};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum RemeasureState {
    #[default]
    Idle,
    /// Clearing displaced preview offsets before measuring the new layout.
    Resetting,
    /// Waiting for `registry.refresh_rects_then` to finish.
    Measuring,
}

struct LivePreviewCache<K> {
    drag_gen: Option<DragGeneration>,
    synced: bool,
    remeasure: RemeasureState,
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
            remeasure: RemeasureState::Idle,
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
        self.remeasure = RemeasureState::Idle;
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
        applied_offsets: &CopyValue<HashMap<K, Point>>,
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
            self.rebaseline(
                delta,
                current_mounted_rev,
                mounted_items,
                applied_offsets,
                registry,
            );
        } else if self.has_missing_base_rects {
            self.has_missing_base_rects =
                self.fill_missing_base_rects(delta, applied_offsets, registry);
            self.rebuild_slots();
        }

        delta
    }

    /// Rebuild `ordered` and re-baseline at-rest rects for all mounted rows,
    /// dropping removed keys and stripping any preview offset each row carries.
    fn rebaseline(
        &mut self,
        delta: Point,
        current_mounted_rev: Revision,
        mounted_items: &CopyValue<HashMap<K, MountedItem>>,
        applied_offsets: &CopyValue<HashMap<K, Point>>,
        registry: &ZoneRegistry<SortablePayload<K>>,
    ) {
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

        let offsets = applied_offsets.try_read().while_alive();
        let mut next_rects = HashMap::with_capacity(self.ordered.len());
        let mut still_missing = false;
        for item in &self.ordered {
            match registry.cached_rect(item.zone) {
                Some(rect) if rect.is_finite() => {
                    let applied = offsets
                        .as_deref()
                        .and_then(|map| map.get(&item.key).copied())
                        .filter(|p| p.is_finite())
                        .unwrap_or_default();
                    let shift = Point::new(-(delta.x + applied.x), -(delta.y + applied.y));
                    next_rects.insert(item.key.clone(), rect.translate(shift));
                }
                _ => {
                    still_missing = true;
                }
            }
        }
        self.base_rects = next_rects;
        self.base_rects_rev.bump();
        self.has_missing_base_rects = still_missing;
        self.rebuild_slots();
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
        applied_offsets: &CopyValue<HashMap<K, Point>>,
        registry: &ZoneRegistry<SortablePayload<K>>,
    ) -> bool {
        let offsets = applied_offsets.try_read().while_alive();
        let mut inserted = false;
        let mut still_missing = false;
        for item in &self.ordered {
            if !self.base_rects.contains_key(&item.key) {
                match registry.cached_rect(item.zone) {
                    Some(rect) if rect.is_finite() => {
                        let applied = offsets
                            .as_deref()
                            .and_then(|map| map.get(&item.key).copied())
                            .filter(|p| p.is_finite())
                            .unwrap_or_default();
                        let shift = Point::new(-(delta.x + applied.x), -(delta.y + applied.y));
                        self.base_rects
                            .insert(item.key.clone(), rect.translate(shift));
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
    dir: Direction,
) -> bool {
    match strategy {
        SortStrategy::LinearVertical => pointer.y >= last_rect.y + last_rect.height,
        SortStrategy::LinearHorizontal => match dir {
            Direction::Rtl => pointer.x <= last_rect.x,
            Direction::Ltr => pointer.x >= last_rect.x + last_rect.width,
        },
        SortStrategy::GridInsert | SortStrategy::GridSwap => {
            pointer.y >= last_rect.y + last_rect.height
                || (pointer.y >= last_rect.y
                    && match dir {
                        Direction::Rtl => pointer.x <= last_rect.x,
                        Direction::Ltr => pointer.x >= last_rect.x + last_rect.width,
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
    pub(super) applied_offsets: CopyValue<HashMap<K, Point>>,
    pub(super) rebaseline_rev: Signal<Revision>,
}

const fn slot_layout(strategy: SortStrategy, dir: Direction) -> SlotLayout {
    match strategy {
        SortStrategy::LinearVertical => SlotLayout::Linear(Axis::Vertical, dir),
        SortStrategy::LinearHorizontal => SlotLayout::Linear(Axis::Horizontal, dir),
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
/// at pickup, read by both the preview memos and the drop. `Copy` handle.
pub(super) struct PreviewTracker<K: SortableKey> {
    cache: CopyValue<LivePreviewCache<K>>,
    group_id: SortableGroupId,
    zone: ZoneId,
    dnd: DndContext<SortablePayload<K>>,
    registry: ZoneRegistry<SortablePayload<K>>,
    strategy: Signal<SortStrategy>,
    mounted_items: CopyValue<HashMap<K, MountedItem>>,
    mounted_rev: CopyValue<Revision>,
    applied_offsets: CopyValue<HashMap<K, Point>>,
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
            &self.applied_offsets,
            &self.registry,
        ))
    }

    /// Pause preview offsets so displaced rows return to rest before re-measuring.
    pub(super) fn begin_remeasure(&self) {
        let mut cache = self.cache;
        let Some(mut cache) = cache.try_write().while_alive() else {
            return;
        };
        if !cache.synced {
            return;
        }
        cache.remeasure = RemeasureState::Resetting;
        cache.last_placement = None;
        cache.slot_target = None;
    }

    /// Advance from `Resetting` to `Measuring` once the reset render has committed.
    pub(super) fn start_measuring(&self) -> bool {
        let mut cache = self.cache;
        let Some(mut cache) = cache.try_write().while_alive() else {
            return false;
        };
        if cache.remeasure == RemeasureState::Resetting {
            cache.remeasure = RemeasureState::Measuring;
            true
        } else {
            false
        }
    }

    /// Re-baseline frozen slots from fresh measurements when rows change mid-drag.
    pub(super) fn finish_remeasure(&self) {
        let current_gen = self.dnd.drag_generation_peek();
        let Some(current_mounted_rev) = self.mounted_rev.try_peek().while_alive().map(|r| *r)
        else {
            return;
        };
        let mut cache = self.cache;
        let Some(mut cache) = cache.try_write().while_alive() else {
            return;
        };
        if !cache.synced || cache.drag_gen != current_gen {
            return;
        }
        cache.remeasure = RemeasureState::Idle;
        let delta = self.scroll_since_pickup(&cache);
        cache.rebaseline(
            delta,
            current_mounted_rev,
            &self.mounted_items,
            &self.applied_offsets,
            &self.registry,
        );
    }

    /// Re-baseline `cache` at drop time only when rows changed after its last sync.
    fn sync_mounted_for_drop(&self, cache: &mut LivePreviewCache<K>) {
        if !cache.synced {
            return;
        }
        let Some(current_mounted_rev) = self.mounted_rev.try_peek().while_alive().map(|r| *r)
        else {
            return;
        };
        if cache.remeasure != RemeasureState::Idle || cache.mounted_rev != current_mounted_rev {
            cache.remeasure = RemeasureState::Idle;
            let delta = self.scroll_since_pickup(cache);
            cache.rebaseline(
                delta,
                current_mounted_rev,
                &self.mounted_items,
                &self.applied_offsets,
                &self.registry,
            );
        }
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

    /// The slot the item dragged out of `from` takes for a pointer at
    /// `pointer` (client coordinates), remembered for the next move.
    fn track_slot(
        &self,
        from: usize,
        payload: &SortablePayload<K>,
        pointer: Point,
    ) -> Option<Option<usize>> {
        let delta = self.sync()?;
        let layout = slot_layout(*self.strategy.peek(), self.registry.direction());
        let mut cache = self.cache;
        let mut cache = cache.try_write().while_alive()?;
        let target = target_slot(
            &cache.slots,
            from,
            cache.slot_target,
            pointer - delta,
            layout,
            |index| {
                index == from
                    || cache
                        .ordered_ids
                        .get(index)
                        .is_some_and(|key| payload.carries(key))
            },
        );
        cache.slot_target = target;
        Some(target)
    }

    /// Freeze this group's order and slots for a drag that just picked up
    /// one of its items, so a drop always reads the drag it ends.
    pub(super) fn pick_up(&self) {
        let _ = self.sync();
    }

    /// Where a pointer release at `client` puts `payload` under slot
    /// targeting; `None` commits nothing (released on its own/selected slot
    /// or outside the slots). Never re-syncs drag generation: the drag state
    /// is gone by drop time, so that would lose the target the user saw.
    pub(super) fn slot_drop(
        &self,
        payload: &SortablePayload<K>,
        client: Point,
    ) -> Option<DropPlacement<K>> {
        let strategy = *self.strategy.peek();
        let mut cache_handle = self.cache;
        let mut cache = cache_handle.try_write().while_alive()?;
        self.sync_mounted_for_drop(&mut cache);
        let delta = self.scroll_since_pickup(&cache);
        let at = client - delta;
        if !slots_bounds(&cache.slots)?.contains(at) {
            return None;
        }
        let from = cache.index_of(&payload.item)?;
        let to = target_slot(
            &cache.slots,
            from,
            cache.slot_target,
            at,
            slot_layout(strategy, self.registry.direction()),
            |index| {
                index == from
                    || cache
                        .ordered_ids
                        .get(index)
                        .is_some_and(|key| payload.carries(key))
            },
        )?;
        let target = cache.ordered_ids.get(to)?.clone();
        Some(DropPlacement::from_item(
            target,
            slot_placement(strategy, from, to),
        ))
    }

    /// Where a pointer release at `client` puts `payload` under edge targeting,
    /// judged against the group's frozen at-rest rects.
    pub(super) fn edge_drop(
        &self,
        payload: &SortablePayload<K>,
        client: Point,
        mode: DragMode,
    ) -> Shown<K> {
        let mut cache_handle = self.cache;
        let Some(mut cache) = cache_handle.try_write().while_alive() else {
            return Shown::Nothing;
        };
        if !cache.synced {
            return Shown::Nothing;
        }
        self.sync_mounted_for_drop(&mut cache);
        if cache.ordered.is_empty() {
            return Shown::Nothing;
        }
        let delta = self.scroll_since_pickup(&cache);
        let at = client - delta;
        let strategy = *self.strategy.peek();
        if let Some((item, rect)) = cache.ordered.iter().find_map(|item| {
            let rect = cache.base_rects.get(&item.key).copied()?;
            rect.contains(at).then_some((item, rect))
        }) {
            if item.key == payload.item || payload.carries(&item.key) {
                return Shown::Origin;
            }
            let edge = strategy
                .edges()
                .map(|edges| crate::core::edge_of(at, rect, edges));
            let placement = item_drop_placement(
                strategy,
                mode,
                payload.group,
                self.group_id,
                payload.position,
                item.position,
                edge,
            );
            return Shown::Move(DropPlacement::from_item(item.key.clone(), placement));
        }
        if let Some(last_rect) = cache
            .ordered
            .last()
            .and_then(|item| cache.base_rects.get(&item.key).copied())
        {
            if is_pointer_past_last_item(at, last_rect, strategy, self.registry.direction()) {
                return Shown::Move(DropPlacement::Append);
            }
        }
        Shown::Nothing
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
        applied_offsets,
        rebaseline_rev,
    } = inputs;

    let mut preview_cache = use_hook(|| CopyValue::new(LivePreviewCache::<K>::new()));
    let tracker = PreviewTracker {
        cache: preview_cache,
        group_id,
        zone,
        dnd,
        registry,
        strategy: strategy_state,
        mounted_items,
        mounted_rev,
        applied_offsets,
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
        let _ = rebaseline_rev.read();
        let remeasuring = preview_cache
            .try_read()
            .while_alive()
            .is_some_and(|cache| cache.remeasure != RemeasureState::Idle);
        if remeasuring {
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
                dnd.with_payload_peek(|p| p.and_then(|p| tracker.track_slot(from, p, pointer)))?
            } else {
                over_index.filter(|&index| {
                    index != from
                        && preview_cache.try_read().while_alive().is_some_and(|cache| {
                            cache.ordered_ids.get(index).is_some_and(|key| {
                                dnd.with_payload_peek(|p| p.is_none_or(|p| !p.carries(key)))
                            })
                        })
                })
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
                        Some(r) => {
                            is_pointer_past_last_item(pointer, r, strategy, registry.direction())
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
                    let cache = preview_cache.try_read().while_alive()?;
                    cache.zone_to_index.get(&over_zone).copied().map(|idx| {
                        let item = &cache.ordered[idx];
                        let is_dragged_or_selected = dnd.with_payload_peek(|p| {
                            p.is_some_and(|p| p.item == item.key || p.carries(&item.key))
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
            // Linear slot targeting shifts by measured pitch, not a uniform step.
            if let (true, SlotLayout::Linear(axis, dir), CachedPlacement::Slot { index, .. }) = (
                linear_slots,
                slot_layout(strategy, registry.direction()),
                key.placement,
            ) {
                if !active.is_batch() {
                    if let Some(from) = cache.index_of(&active.item) {
                        return linear_offsets(&cache.slots, from, index, axis, dir)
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
    payload: &SortablePayload<K>,
    point: Point,
) -> bool {
    let carried = batch(&payload.item, &payload.selected);
    if carried.len() <= 1 {
        return false;
    }
    let Some(map) = mounted_items.try_read().while_alive() else {
        return false;
    };
    carried.iter().any(|key| {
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
    pub(super) applied_offsets: CopyValue<HashMap<K, Point>>,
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
