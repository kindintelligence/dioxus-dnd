#![doc = include_str!("../docs/api/sortable-lists.md")]

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::a11y::use_reduced_motion_css;
use crate::core::activation::DEFAULT_DRAG_THRESHOLD_PX;
pub(crate) use crate::core::components::RELEASE_RECOVERY_MOVES;
use crate::core::components::{
    duration_ms, overlay_style, pointer_client, primary_press_for, render_element_tag, touch_style,
    HoldTimer, TagContentModel, CAPTURE_SHIELD_Z_INDEX,
};
use crate::core::hooks::use_rect_refresh_thunk;
use crate::core::{
    platform, transition_with, ElementTag, GestureEffect, GestureEvent, GesturePhase, Point,
    PointerId, PointerKind, Promotion, Rect, TouchSense,
};

pub use crate::core::Axis;
pub use crate::sortable_kernel::{
    apply_group_reorder, apply_group_reorder_by, apply_multi_group_reorder,
    apply_multi_group_reorder_by, apply_multi_reorder, apply_multi_reorder_by, apply_reorder,
    apply_reorder_by, project_layout, try_use_sortable_dnd, use_sortable_dnd, DropPlacement,
    ItemTransform, Placement, ReorderEvent, ReorderOutcome, SortStrategy, SortableCollection,
    SortableGroup, SortableGroupId, SortableHandle, SortableItem, SortableKey, SortableLiveRegion,
    SortableOverlay, SortablePayload, SortableProvider,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct RenderKey(String);

impl RenderKey {
    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RenderKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct MeasureGeneration(u64);

impl MeasureGeneration {
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

pub(crate) fn build_render_keys(
    len: usize,
    item_key: Option<Callback<usize, String>>,
) -> Vec<RenderKey> {
    let keys: Vec<_> = (0..len)
        .map(|index| {
            RenderKey(
                item_key
                    .map(|key| key.call(index))
                    .unwrap_or_else(|| index.to_string()),
            )
        })
        .collect();
    if item_key.is_some() {
        let mut unique = HashSet::with_capacity(keys.len());
        for key in &keys {
            assert!(
                unique.insert(key.as_str()),
                "SortableList/Grid item_key returned the duplicate key `{key}`"
            );
        }
    }
    keys
}

pub(crate) fn retain_sortable_keys(
    render_keys: Vec<RenderKey>,
    mut index_keys: Signal<Vec<RenderKey>>,
    mut rects: Signal<HashMap<RenderKey, Rect>>,
    mut mounteds: Signal<HashMap<RenderKey, Rc<MountedData>>>,
    mut generations: Signal<HashMap<RenderKey, MeasureGeneration>>,
) {
    let has_entries =
        !rects.peek().is_empty() || !mounteds.peek().is_empty() || !generations.peek().is_empty();
    if has_entries {
        let active: HashSet<&RenderKey> = render_keys.iter().collect();
        let prune_rects = rects.peek().keys().any(|key| !active.contains(key));
        if prune_rects {
            rects.write().retain(|key, _| active.contains(key));
        }
        let prune_mounteds = mounteds.peek().keys().any(|key| !active.contains(key));
        if prune_mounteds {
            mounteds.write().retain(|key, _| active.contains(key));
        }
        let prune_generations = generations.peek().keys().any(|key| !active.contains(key));
        if prune_generations {
            generations.write().retain(|key, _| active.contains(key));
        }
    }
    let keys_changed = *index_keys.peek() != render_keys;
    if keys_changed {
        index_keys.set(render_keys);
    }
}

static NEXT_SORT_SIM_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SortSimId(u64);

impl SortSimId {
    fn next() -> Self {
        Self(NEXT_SORT_SIM_ID.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SortSimTarget {
    pub(crate) len: usize,
    pub(crate) on_sort: Callback<SortEvent>,
}

#[derive(Clone, Copy)]
pub(crate) struct SortSimEntry {
    pub(crate) id: SortSimId,
    pub(crate) len: CopyValue<usize>,
    pub(crate) on_sort: Callback<SortEvent>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct SortSimRegistry {
    entries: CopyValue<Vec<SortSimEntry>>,
}

impl SortSimRegistry {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            entries: CopyValue::new(Vec::new()),
        }
    }

    pub(crate) fn register(
        &mut self,
        len: CopyValue<usize>,
        on_sort: Callback<SortEvent>,
    ) -> SortSimId {
        let id = SortSimId::next();
        if let Ok(mut entries) = self.entries.try_write() {
            entries.push(SortSimEntry { id, len, on_sort });
        }
        id
    }

    pub(crate) fn unregister(&mut self, id: SortSimId) {
        if let Ok(mut entries) = self.entries.try_write() {
            entries.retain(|entry| entry.id != id);
        }
    }

    #[must_use]
    pub(crate) fn latest_target(&self) -> Option<SortSimTarget> {
        let entries = self.entries.try_read().ok()?;
        entries.iter().rev().find_map(|entry| {
            let len = entry.len.try_read().ok().map(|len| *len)?;
            Some(SortSimTarget {
                len,
                on_sort: entry.on_sort,
            })
        })
    }

    #[must_use]
    pub(crate) fn targets(&self) -> Vec<SortSimTarget> {
        let Ok(entries) = self.entries.try_read() else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|entry| {
                let len = entry.len.try_read().ok().map(|len| *len)?;
                Some(SortSimTarget {
                    len,
                    on_sort: entry.on_sort,
                })
            })
            .collect()
    }
}

/// Register a [`SortableList`] or [`crate::grid::SortableGrid`] with an enclosing
/// [`SortSimRegistry`] when mounted under a headless sort test probe (no-op otherwise).
pub(crate) fn use_sort_sim_registration(len: usize, on_sort: EventHandler<SortEvent>) {
    let sort_cb = use_callback(move |ev: SortEvent| on_sort.call(ev));
    let sort_sim = use_hook(move || {
        try_consume_context::<SortSimRegistry>().map(|mut reg| {
            let len_cell = CopyValue::new(len);
            let id = reg.register(len_cell, sort_cb);
            (reg, id, len_cell)
        })
    });
    if let Some((_, _, mut len_cell)) = sort_sim {
        len_cell.set(len);
    }
    use_drop(move || {
        if let Some((mut reg, id, _)) = sort_sim {
            reg.unregister(id);
        }
    });
}

/// Capture substitute (mirrors Draggable): keeps pointer events flowing without native capture,
/// mounted outside the list/grid container so restricted elements (`<tbody>`, `<ul>`, `<ol>`)
/// never receive invalid `<div>` children.
#[component]
pub(crate) fn CaptureShield(
    on_pointer_move: EventHandler<PointerEvent>,
    on_pointer_up: EventHandler<PointerEvent>,
    on_pointer_cancel: EventHandler<PointerEvent>,
    #[props(default)] on_touch_move: Option<EventHandler<TouchEvent>>,
    on_context_menu: EventHandler<Event<MouseData>>,
) -> Element {
    rsx! {
        div {
            style: format!(
                "position: fixed; inset: 0; z-index: {CAPTURE_SHIELD_Z_INDEX}; touch-action: none;"
            ),
            aria_hidden: true,
            onpointermove: move |evt| on_pointer_move.call(evt),
            onpointerup: move |evt| on_pointer_up.call(evt),
            onpointercancel: move |evt| on_pointer_cancel.call(evt),
            ontouchmove: move |evt| {
                if let Some(handler) = on_touch_move {
                    handler.call(evt);
                }
            },
            oncontextmenu: move |evt| on_context_menu.call(evt),
        }
    }
}

pub(crate) fn release_mounted_pointer(
    from: Option<usize>,
    pid: PointerId,
    index_keys: Signal<Vec<RenderKey>>,
    mounteds: Signal<HashMap<RenderKey, Rc<MountedData>>>,
) {
    if let Some(from) = from {
        if let Some(n) = mounted_at(from, index_keys, mounteds) {
            platform::release_pointer(&n, pid);
        }
    }
}

/// Debounced capture-free release recovery against transient empty button masks.
/// Returns `true` when recovery fired and the caller should finish the drag.
pub(crate) fn check_release_recovery(
    evt: &PointerEvent,
    drag_from: Option<usize>,
    pid: PointerId,
    mut empty_held_moves: Signal<u8>,
    index_keys: Signal<Vec<RenderKey>>,
    mounteds: Signal<HashMap<RenderKey, Rc<MountedData>>>,
) -> bool {
    if drag_from.is_some() {
        if evt.held_buttons().is_empty() {
            let streak = empty_held_moves.peek().saturating_add(1);
            empty_held_moves.set(streak);
            if streak >= RELEASE_RECOVERY_MOVES {
                release_mounted_pointer(drag_from, pid, index_keys, mounteds);
                return true;
            }
        } else if *empty_held_moves.peek() != 0 {
            empty_held_moves.set(0);
        }
    } else if *empty_held_moves.peek() != 0 {
        empty_held_moves.set(0);
    }
    false
}

#[cfg(test)]
pub(crate) fn project_rects(
    keys: &[RenderKey],
    rects: &HashMap<RenderKey, Rect>,
) -> HashMap<usize, Rect> {
    keys.iter()
        .enumerate()
        .filter_map(|(index, key)| rects.get(key).copied().map(|rect| (index, rect)))
        .collect()
}

pub(crate) fn find_containing_rect(
    keys: Signal<Vec<RenderKey>>,
    rects: Signal<HashMap<RenderKey, Rect>>,
    at: Point,
) -> Option<(usize, Rect)> {
    let keys = keys.peek();
    let rects = rects.peek();
    keys.iter().enumerate().find_map(|(ix, key)| {
        let rect = *rects.get(key)?;
        rect.contains(at).then_some((ix, rect))
    })
}

pub(crate) fn rect_at(
    index: usize,
    keys: Signal<Vec<RenderKey>>,
    rects: Signal<HashMap<RenderKey, Rect>>,
) -> Option<Rect> {
    let keys = keys.peek();
    let key = keys.get(index)?;
    rects.peek().get(key).copied()
}

pub(crate) fn has_any_rect(
    keys: Signal<Vec<RenderKey>>,
    rects: Signal<HashMap<RenderKey, Rect>>,
) -> bool {
    let keys = keys.peek();
    let rects = rects.peek();
    keys.iter().any(|key| rects.contains_key(key))
}

#[must_use]
fn union_rects<'a>(mut rects: impl Iterator<Item = &'a Rect>) -> Option<Rect> {
    let first = rects.next()?;
    let (mut min_x, mut min_y) = (first.x, first.y);
    let (mut max_x, mut max_y) = (first.x + first.width, first.y + first.height);
    for r in rects {
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
        max_x = max_x.max(r.x + r.width);
        max_y = max_y.max(r.y + r.height);
    }
    Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

pub(crate) fn list_bounds_from_signals(
    keys: Signal<Vec<RenderKey>>,
    rects: Signal<HashMap<RenderKey, Rect>>,
) -> Option<Rect> {
    let keys = keys.peek();
    let rects = rects.peek();
    union_rects(keys.iter().filter_map(|key| rects.get(key)))
}

pub(crate) fn mounted_at(
    index: usize,
    keys: Signal<Vec<RenderKey>>,
    mounteds: Signal<HashMap<RenderKey, Rc<MountedData>>>,
) -> Option<Rc<MountedData>> {
    let key = keys.peek().get(index)?.clone();
    mounteds.peek().get(&key).cloned()
}

/// Move the item at `from` to index `to`. Construct via [`SortEvent::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SortEvent {
    pub from: usize,
    pub to: usize,
}

impl SortEvent {
    /// "Move the item at `from` so it ends up at index `to`."
    #[must_use]
    pub const fn new(from: usize, to: usize) -> Self {
        Self { from, to }
    }
}

/// What a completed reorder gesture means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReorderMode {
    /// Remove the item and insert it at the target index (list reorder).
    #[default]
    Insert,
    /// Exchange the two items' positions (grid/tile swap).
    Swap,
}

impl ReorderMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Insert => "insert",
            Self::Swap => "swap",
        }
    }
}

impl AsRef<str> for ReorderMode {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for ReorderMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How [`SortableList`] rows initiate pointer drags.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub enum DragHandleMode {
    /// The entire row is draggable under the given [`TouchSense`] policy.
    WholeRow(TouchSense),
    /// Only a dedicated `[data-sort-handle]` grip (`touch-action: none`)
    /// initiates drags, leaving the rest of the row free to scroll.
    Grip(Option<Callback<usize, Element>>),
}

impl Default for DragHandleMode {
    fn default() -> Self {
        Self::WholeRow(TouchSense::default())
    }
}

impl DragHandleMode {
    /// Grip-only mode with the default braille-dots glyph.
    #[must_use]
    pub const fn grip() -> Self {
        Self::Grip(None)
    }

    /// Grip-only mode with custom grip content keyed by row index.
    #[must_use]
    pub const fn grip_with(handle: Callback<usize, Element>) -> Self {
        Self::Grip(Some(handle))
    }

    #[must_use]
    pub const fn is_grip(&self) -> bool {
        matches!(self, Self::Grip(_))
    }
}

/// Apply a [`SortEvent`] as a swap: the two items exchange positions.
pub fn apply_swap<T>(list: &mut [T], ev: SortEvent) {
    if ev.from != ev.to && ev.from < list.len() && ev.to < list.len() {
        list.swap(ev.from, ev.to);
    }
}

/// Live-preview offset (CSS px along the list axis) for row `ix` while row
/// `from` is dragged over `over`.
///
/// Shifts intermediate rows by `step` and translates the source row to the
/// target slot so they do not overlap. Assumes uniform row pitch `step`.
#[must_use]
pub fn displacement(ix: usize, from: usize, over: usize, step: f64) -> f64 {
    if ix == from {
        (over as f64 - from as f64) * step
    } else if from < over && ix > from && ix <= over {
        -step
    } else if over < from && ix >= over && ix < from {
        step
    } else {
        0.0
    }
}

/// Distance between consecutive row origins, including CSS margin/gap.
#[must_use]
fn slot_pitch_with(get: impl Fn(usize) -> Option<Rect>, ix: usize, axis: Axis) -> Option<f64> {
    let pos = |r: &Rect| match axis {
        Axis::Vertical => r.y,
        Axis::Horizontal => r.x,
    };
    let size = |r: &Rect| match axis {
        Axis::Vertical => r.height,
        Axis::Horizontal => r.width,
    };
    let cur = get(ix)?;
    if let Some(next) = get(ix + 1) {
        return Some(pos(&next) - pos(&cur));
    }
    if let Some(prev) = ix.checked_sub(1).and_then(&get) {
        let gap = (pos(&cur) - (pos(&prev) + size(&prev))).max(0.0);
        return Some(size(&cur) + gap);
    }
    Some(size(&cur))
}

#[cfg(test)]
#[must_use]
fn slot_pitch(rects: &HashMap<usize, Rect>, ix: usize, axis: Axis) -> Option<f64> {
    slot_pitch_with(|i| rects.get(&i).copied(), ix, axis)
}

/// Raw axis translation for an in-rail dragged item, clamped so the item stays
/// inside the measured list bounds.
#[must_use]
fn rail_drag_delta_with(
    bounds: Option<Rect>,
    from_rect: Option<Rect>,
    press_at: Point,
    pointer_at: Point,
    axis: Axis,
) -> f64 {
    let raw = match axis {
        Axis::Vertical => pointer_at.y - press_at.y,
        Axis::Horizontal => pointer_at.x - press_at.x,
    };
    if !raw.is_finite() {
        return 0.0;
    }
    let (Some(bounds), Some(from_rect)) = (bounds, from_rect) else {
        return raw;
    };
    let (min, max) = match axis {
        Axis::Vertical => (
            bounds.y - from_rect.y,
            (bounds.y + bounds.height) - (from_rect.y + from_rect.height),
        ),
        Axis::Horizontal => (
            bounds.x - from_rect.x,
            (bounds.x + bounds.width) - (from_rect.x + from_rect.width),
        ),
    };
    if !min.is_finite() || !max.is_finite() {
        return raw;
    }
    raw.clamp(min.min(max), min.max(max))
}

#[cfg(test)]
#[must_use]
fn rail_drag_delta(
    rects: &HashMap<usize, Rect>,
    from: usize,
    press_at: Point,
    pointer_at: Point,
    axis: Axis,
) -> f64 {
    rail_drag_delta_with(
        list_bounds(rects),
        rects.get(&from).copied(),
        press_at,
        pointer_at,
        axis,
    )
}

pub(crate) fn refresh_rects(
    mounteds: Signal<HashMap<RenderKey, Rc<MountedData>>>,
    mut rects: Signal<HashMap<RenderKey, Rect>>,
    mut generations: Signal<HashMap<RenderKey, MeasureGeneration>>,
) {
    let mut sync_updates = Vec::new();
    let mut async_fallbacks = Vec::new();
    {
        let current = mounteds.peek();
        for (key, mounted) in current.iter() {
            if let Some(rect) = platform::client_rect(mounted) {
                sync_updates.push((key.clone(), rect));
            } else {
                async_fallbacks.push((key.clone(), mounted.clone()));
            }
        }
    }
    if !sync_updates.is_empty() {
        let mut current_gens = generations.write();
        let mut current_rects = rects.write();
        for (key, rect) in sync_updates {
            let next = current_gens.get(&key).copied().unwrap_or_default().next();
            current_gens.insert(key.clone(), next);
            current_rects.insert(key, rect);
        }
    }
    for (key, mounted) in async_fallbacks {
        measure_rect(key, mounted, mounteds, rects, generations);
    }
}

pub(crate) fn measure_rect(
    key: RenderKey,
    mounted: Rc<MountedData>,
    mounteds: Signal<HashMap<RenderKey, Rc<MountedData>>>,
    mut rects: Signal<HashMap<RenderKey, Rect>>,
    mut generations: Signal<HashMap<RenderKey, MeasureGeneration>>,
) {
    let generation = {
        let mut current = generations.write();
        let next = current.get(&key).copied().unwrap_or_default().next();
        current.insert(key.clone(), next);
        next
    };
    if let Some(rect) = platform::client_rect(&mounted) {
        rects.write().insert(key, rect);
        return;
    }
    spawn(async move {
        let Ok(measured) = mounted.get_client_rect().await else {
            return;
        };
        let still_current = mounteds
            .try_peek()
            .ok()
            .zip(generations.try_peek().ok())
            .is_some_and(|(m, g)| measurement_is_current(&m, &g, &key, &mounted, generation));
        if still_current {
            if let Ok(mut current_rects) = rects.try_write() {
                current_rects.insert(key, Rect::from(measured));
            }
        }
    });
}

#[must_use]
fn measurement_is_current<K: Eq + std::hash::Hash, T>(
    mounteds: &HashMap<K, Rc<T>>,
    generations: &HashMap<K, MeasureGeneration>,
    key: &K,
    mounted: &Rc<T>,
    generation: MeasureGeneration,
) -> bool {
    mounteds
        .get(key)
        .is_some_and(|current| Rc::ptr_eq(current, mounted))
        && generations.get(key) == Some(&generation)
}

fn shift_rects<K>(rects: &mut HashMap<K, Rect>, delta: Point) {
    for rect in rects.values_mut() {
        *rect = rect.translate(delta);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum ListDragState {
    #[default]
    Idle,
    Pressed {
        from: usize,
        press_at: Point,
    },
    Dragging {
        from: usize,
        over: Option<usize>,
        press_at: Point,
        grab_offset: Option<Point>,
    },
}

impl ListDragState {
    #[must_use]
    const fn drag_from(self) -> Option<usize> {
        match self {
            Self::Dragging { from, .. } => Some(from),
            Self::Idle | Self::Pressed { .. } => None,
        }
    }

    #[must_use]
    const fn pressed_or_dragging_from(self) -> Option<usize> {
        match self {
            Self::Pressed { from, .. } | Self::Dragging { from, .. } => Some(from),
            Self::Idle => None,
        }
    }

    #[must_use]
    const fn over(self) -> Option<usize> {
        match self {
            Self::Dragging { over, .. } => over,
            Self::Idle | Self::Pressed { .. } => None,
        }
    }

    #[must_use]
    const fn press_at(self) -> Option<Point> {
        match self {
            Self::Pressed { press_at, .. } | Self::Dragging { press_at, .. } => Some(press_at),
            Self::Idle => None,
        }
    }

    #[must_use]
    const fn is_dragging(self) -> bool {
        matches!(self, Self::Dragging { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnchorAction {
    /// Record the container origin as the fresh baseline without shifting rects.
    Capture,
    /// Measure container movement since the last anchor and shift cached rects.
    Reanchor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AnchorQueue {
    #[default]
    Idle,
    Running {
        pending: Option<AnchorAction>,
    },
}

#[must_use]
fn coalesce_anchor_action(
    existing: Option<AnchorAction>,
    incoming: AnchorAction,
) -> Option<AnchorAction> {
    match (existing, incoming) {
        (Some(AnchorAction::Capture), _) | (_, AnchorAction::Capture) => {
            Some(AnchorAction::Capture)
        }
        _ => Some(AnchorAction::Reanchor),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AnchorContext {
    pub(crate) container: Signal<Option<Rc<MountedData>>>,
    pub(crate) anchor: Signal<Option<Point>>,
    pub(crate) rects: Signal<HashMap<RenderKey, Rect>>,
    pub(crate) queue: CopyValue<AnchorQueue>,
    pub(crate) is_dragging: Callback<(), bool>,
    pub(crate) on_shift: Callback<Point>,
}

fn apply_anchor_origin(action: AnchorAction, new: Point, ctx: &mut AnchorContext) {
    match action {
        AnchorAction::Capture => {
            if let Ok(mut anchor) = ctx.anchor.try_write() {
                *anchor = Some(new);
            }
        }
        AnchorAction::Reanchor => {
            let capture_pending = ctx.queue.try_read().is_ok_and(|queue| {
                matches!(
                    *queue,
                    AnchorQueue::Running {
                        pending: Some(AnchorAction::Capture)
                    }
                )
            });
            if ctx.is_dragging.call(()) && !capture_pending {
                if let Some(old) = ctx.anchor.try_peek().ok().and_then(|a| *a) {
                    let delta = new - old;
                    if delta.x != 0.0 || delta.y != 0.0 {
                        if let Ok(mut rects) = ctx.rects.try_write() {
                            shift_rects(&mut rects, delta);
                        }
                        ctx.on_shift.call(delta);
                    }
                }
            }
            if let Ok(mut anchor) = ctx.anchor.try_write() {
                *anchor = Some(new);
            }
        }
    }
}

/// Serialize anchor captures and scroll re-anchors so captures never race scroll shifts.
/// Mid-drag rows carry animated transforms and cannot be reliably re-measured, so
/// cached slot rects are shifted by the untransformed container wrapper's delta instead.
fn run_anchor_action(action: AnchorAction, mut ctx: AnchorContext) {
    let Some(mounted) = ctx.container.try_peek().ok().and_then(|c| c.clone()) else {
        return;
    };
    if let Ok(mut queue) = ctx.queue.try_write() {
        if let AnchorQueue::Running { pending } = &mut *queue {
            *pending = coalesce_anchor_action(*pending, action);
            return;
        }
    }
    if let Some(r) = platform::client_rect(&mounted) {
        apply_anchor_origin(action, r.origin(), &mut ctx);
        return;
    }
    if let Ok(mut queue) = ctx.queue.try_write() {
        *queue = AnchorQueue::Running { pending: None };
    }
    spawn(async move {
        let mut current = action;
        loop {
            let Some(m) = ctx.container.try_peek().ok().and_then(|c| c.clone()) else {
                break;
            };
            let origin = if let Some(r) = platform::client_rect(&m) {
                Some(r.origin())
            } else {
                m.get_client_rect()
                    .await
                    .ok()
                    .map(|r| Point::new(r.origin.x, r.origin.y))
            };
            if let Some(new) = origin {
                apply_anchor_origin(current, new, &mut ctx);
            }
            let next = ctx.queue.try_write().ok().and_then(|mut q| match &mut *q {
                AnchorQueue::Running { pending } => pending.take(),
                AnchorQueue::Idle => None,
            });
            match next {
                Some(next) => current = next,
                None => break,
            }
        }
        if let Ok(mut queue) = ctx.queue.try_write() {
            *queue = AnchorQueue::Idle;
        }
    });
}

pub(crate) fn reanchor_rects(ctx: AnchorContext) {
    run_anchor_action(AnchorAction::Reanchor, ctx);
}

pub(crate) fn capture_anchor(ctx: AnchorContext) {
    run_anchor_action(AnchorAction::Capture, ctx);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortSettleStage {
    Armed,
    Playing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
struct SortSettleGeneration(u64);

impl SortSettleGeneration {
    const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

impl fmt::Display for SortSettleGeneration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Active post-drop settle glide for the floating overlay (hides the landing row until finished).
#[derive(Debug, Clone, Copy, PartialEq)]
struct SortSettle {
    index: usize,
    from: Point,
    delta: Point,
    rect: Rect,
    stage: SortSettleStage,
    generation: SortSettleGeneration,
}

#[derive(Clone, Copy, PartialEq)]
struct OverlayGhost {
    cb: Callback<usize, Element>,
    from: usize,
    grab: Point,
    rect: Rect,
}

#[derive(Clone, Copy, PartialEq)]
enum SortOverlayPhase {
    Idle,
    Dragging(OverlayGhost),
    Settling {
        cb: Callback<usize, Element>,
        settle: SortSettle,
    },
}

/// Landing origin after reorder; forward moves (`from < to`) align to the
/// trailing edge of slot `to` so variable-size rows settle flush.
#[must_use]
fn settle_destination(from_rect: Rect, to_rect: Rect, from: usize, to: usize, axis: Axis) -> Point {
    if from < to {
        match axis {
            Axis::Vertical => Point::new(to_rect.x, to_rect.y + to_rect.height - from_rect.height),
            Axis::Horizontal => Point::new(to_rect.x + to_rect.width - from_rect.width, to_rect.y),
        }
    } else {
        to_rect.origin()
    }
}

/// Floating overlay wrapper style; resets box properties so container child
/// selectors (e.g. `[&>*]:px-3`) do not shrink or double-pad the overlay.
#[must_use]
fn sort_overlay_style(pos: Point, rect: Rect) -> String {
    format!(
        "{} width: {}px; height: {}px; padding: 0; margin: 0; border: 0; background: transparent; box-shadow: none; display: block; box-sizing: border-box;",
        overlay_style(pos),
        rect.width,
        rect.height
    )
}

#[must_use]
fn sort_settle_overlay_style(settle: SortSettle, transition: Duration) -> String {
    let ms = duration_ms(transition);
    match settle.stage {
        SortSettleStage::Playing => format!(
            "{} transform: translate({}px, {}px); transition: transform {ms}ms cubic-bezier(0.22, 1, 0.36, 1);",
            sort_overlay_style(settle.from, settle.rect),
            settle.delta.x,
            settle.delta.y,
        ),
        SortSettleStage::Armed => format!(
            "{} transform: translate(0px, 0px); transition: transform {ms}ms cubic-bezier(0.22, 1, 0.36, 1);",
            sort_overlay_style(settle.from, settle.rect),
        ),
    }
}

/// Inline opacity policy for a [`SortableList`] row wrapper.
///
/// With an overlay, write explicit `opacity: 1;` at rest because Dioxus applies
/// inline styles incrementally and omitting it would leave `opacity: 0;` stuck.
/// Without an overlay, omit inline opacity so caller `[data-dragging]` styles apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowOpacity {
    Inherit,
    Visible,
    Hidden,
}

impl RowOpacity {
    const fn css_suffix(self) -> &'static str {
        match self {
            Self::Inherit => "",
            Self::Visible => " opacity: 1;",
            Self::Hidden => " opacity: 0;",
        }
    }
}

/// Row handle/display layout governing touch styles and grip flex containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowHandleLayout {
    WholeRow(TouchSense),
    /// Table rows (`<tr>`) keep native `display: table-row` even in grip mode.
    GripTableRow,
    GripFlex(Axis),
}

impl RowHandleLayout {
    const fn idle_style(self, opacity: RowOpacity) -> &'static str {
        match (self, opacity) {
            (Self::WholeRow(TouchSense::Auto), RowOpacity::Inherit) => {
                "touch-action: pan-y pinch-zoom; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; position: static; z-index: auto; transform: translate(0px, 0px); transition: none;"
            }
            (Self::WholeRow(TouchSense::Auto), RowOpacity::Visible) => {
                "touch-action: pan-y pinch-zoom; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 1;"
            }
            (Self::WholeRow(TouchSense::Auto), RowOpacity::Hidden) => {
                "touch-action: pan-y pinch-zoom; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 0;"
            }
            (Self::WholeRow(TouchSense::Immediate), RowOpacity::Inherit) => {
                "touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; position: static; z-index: auto; transform: translate(0px, 0px); transition: none;"
            }
            (Self::WholeRow(TouchSense::Immediate), RowOpacity::Visible) => {
                "touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 1;"
            }
            (Self::WholeRow(TouchSense::Immediate), RowOpacity::Hidden) => {
                "touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 0;"
            }
            (Self::GripTableRow, RowOpacity::Inherit) => {
                "position: static; z-index: auto; transform: translate(0px, 0px); transition: none;"
            }
            (Self::GripTableRow, RowOpacity::Visible) => {
                "position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 1;"
            }
            (Self::GripTableRow, RowOpacity::Hidden) => {
                "position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 0;"
            }
            (Self::GripFlex(Axis::Vertical), RowOpacity::Inherit) => {
                "display: flex; align-items: stretch; width: 100%; position: static; z-index: auto; transform: translate(0px, 0px); transition: none;"
            }
            (Self::GripFlex(Axis::Vertical), RowOpacity::Visible) => {
                "display: flex; align-items: stretch; width: 100%; position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 1;"
            }
            (Self::GripFlex(Axis::Vertical), RowOpacity::Hidden) => {
                "display: flex; align-items: stretch; width: 100%; position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 0;"
            }
            (Self::GripFlex(Axis::Horizontal), RowOpacity::Inherit) => {
                "display: flex; align-items: stretch; position: static; z-index: auto; transform: translate(0px, 0px); transition: none;"
            }
            (Self::GripFlex(Axis::Horizontal), RowOpacity::Visible) => {
                "display: flex; align-items: stretch; position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 1;"
            }
            (Self::GripFlex(Axis::Horizontal), RowOpacity::Hidden) => {
                "display: flex; align-items: stretch; position: static; z-index: auto; transform: translate(0px, 0px); transition: none; opacity: 0;"
            }
        }
    }

    const fn prefix(self) -> &'static str {
        match self {
            Self::WholeRow(touch) => touch_style(touch),
            Self::GripTableRow => "",
            Self::GripFlex(Axis::Vertical) => "display: flex; align-items: stretch; width: 100%;",
            Self::GripFlex(Axis::Horizontal) => "display: flex; align-items: stretch;",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct RowStyleCtx {
    live_preview: bool,
    drag_from: Option<usize>,
    over: Option<usize>,
    ix: usize,
    step: f64,
    axis: Axis,
    transition: Duration,
    opacity: RowOpacity,
    drag_delta: Option<f64>,
    handle_layout: RowHandleLayout,
}

#[must_use]
fn row_wrapper_style(ctx: RowStyleCtx) -> Cow<'static, str> {
    let (true, Some(from)) = (ctx.live_preview, ctx.drag_from) else {
        return Cow::Borrowed(ctx.handle_layout.idle_style(ctx.opacity));
    };
    let opacity = ctx.opacity.css_suffix();
    let prefix = ctx.handle_layout.prefix();
    let sep = if prefix.is_empty() { "" } else { " " };
    let is_in_rail_dragged = ctx.ix == from && ctx.opacity == RowOpacity::Inherit;
    match (is_in_rail_dragged, ctx.drag_delta) {
        (true, Some(delta)) => {
            let (x, y) = match ctx.axis {
                Axis::Vertical => (0.0, delta),
                Axis::Horizontal => (delta, 0.0),
            };
            Cow::Owned(format!(
                "{prefix}{sep}position: relative; z-index: 10; transform: translate({x}px, {y}px); transition: none;{opacity}"
            ))
        }
        _ => {
            let o = ctx.over.unwrap_or(from);
            let d = displacement(ctx.ix, from, o, ctx.step);
            let (x, y) = match ctx.axis {
                Axis::Vertical => (0.0, d),
                Axis::Horizontal => (d, 0.0),
            };
            let z = if is_in_rail_dragged {
                "position: relative; z-index: 10; "
            } else {
                "position: static; z-index: auto; "
            };
            let ms = duration_ms(ctx.transition);
            Cow::Owned(format!(
                "{prefix}{sep}{z}transform: translate({x}px, {y}px); transition: transform {ms}ms cubic-bezier(0.2, 0, 0, 1);{opacity}"
            ))
        }
    }
}

#[must_use]
pub(crate) fn checked_sort_event(
    from: Option<usize>,
    to: Option<usize>,
    len: usize,
) -> Option<SortEvent> {
    let (Some(from), Some(to)) = (from, to) else {
        return None;
    };
    (from != to && from < len && to < len).then_some(SortEvent::new(from, to))
}

#[must_use]
fn resolve_pointer_target_hit(
    ix: usize,
    rect: Rect,
    from: usize,
    current: Option<usize>,
    at: Point,
    axis: Axis,
) -> Option<usize> {
    if ix == from {
        return None;
    }
    if Some(ix) == current {
        return current;
    }
    let (pos, size) = match axis {
        Axis::Vertical => (at.y - rect.y, rect.height),
        Axis::Horizontal => (at.x - rect.x, rect.width),
    };
    let origin = current.unwrap_or(from);
    if origin < ix {
        if pos > size * 0.5 {
            Some(ix)
        } else if ix - 1 == from {
            None
        } else {
            Some(ix - 1)
        }
    } else if pos < size * 0.5 {
        Some(ix)
    } else if ix + 1 == from {
        None
    } else {
        Some(ix + 1)
    }
}

/// Resolve the drop target row for a pointer at `at` against pre-displacement
/// `rects`. Adopts a row once `at` crosses its midpoint in the travel direction,
/// clears on the source row `from`, and keeps `current` outside all rects.
#[must_use]
pub fn pointer_target(
    rects: &HashMap<usize, Rect>,
    from: usize,
    current: Option<usize>,
    at: Point,
    axis: Axis,
) -> Option<usize> {
    let Some((&ix, &rect)) = rects
        .iter()
        .filter(|(_, r)| r.contains(at))
        .min_by_key(|(&ix, _)| ix)
    else {
        return current;
    };
    resolve_pointer_target_hit(ix, rect, from, current, at, axis)
}

#[must_use]
fn pointer_target_from_signals(
    keys: Signal<Vec<RenderKey>>,
    rects: Signal<HashMap<RenderKey, Rect>>,
    from: usize,
    current: Option<usize>,
    at: Point,
    axis: Axis,
) -> Option<usize> {
    let Some((ix, rect)) = find_containing_rect(keys, rects, at) else {
        return current;
    };
    resolve_pointer_target_hit(ix, rect, from, current, at, axis)
}

/// Union bounding box of all measured rows, or `None` if empty.
#[cfg(test)]
#[must_use]
pub(crate) fn list_bounds(rects: &HashMap<usize, Rect>) -> Option<Rect> {
    union_rects(rects.values())
}

/// Apply a [`SortEvent`] to a slice in place.
pub fn apply_sort<T>(list: &mut [T], ev: SortEvent) {
    if ev.from == ev.to || ev.from >= list.len() || ev.to >= list.len() {
        return;
    }
    if ev.from < ev.to {
        list[ev.from..=ev.to].rotate_left(1);
    } else {
        list[ev.to..=ev.from].rotate_right(1);
    }
}

#[component]
fn SortableListRow(
    item_tag: ElementTag,
    ix: usize,
    render_key: RenderKey,
    drag_from: Option<usize>,
    over: Option<usize>,
    press_at: Option<Point>,
    live_preview: bool,
    row_step: f64,
    axis: Axis,
    transition: Duration,
    has_overlay: bool,
    is_ghost: bool,
    whole_row_touch: Option<TouchSense>,
    is_table_row: bool,
    pointer_at: Signal<Point>,
    index_keys: Signal<Vec<RenderKey>>,
    rects: Signal<HashMap<RenderKey, Rect>>,
    mounteds: Signal<HashMap<RenderKey, Rc<MountedData>>>,
    generations: Signal<HashMap<RenderKey, MeasureGeneration>>,
    on_press: Callback<(usize, PointerEvent, Option<TouchSense>)>,
    children: Element,
) -> Element {
    let is_dragging = drag_from == Some(ix);
    let is_drop_target = over == Some(ix) && !is_dragging;
    // Subscribe to `pointer_at` only on the single in-rail dragged row when no
    // floating overlay is used, so intra-slot moves never re-render sibling rows
    // or the parent `SortableList`.
    let drag_delta = if live_preview && !has_overlay && is_dragging {
        press_at.map(|start| {
            rail_drag_delta_with(
                list_bounds_from_signals(index_keys, rects),
                rect_at(ix, index_keys, rects),
                start,
                pointer_at(),
                axis,
            )
        })
    } else {
        None
    };
    let opacity = if !has_overlay {
        RowOpacity::Inherit
    } else if is_ghost {
        RowOpacity::Hidden
    } else {
        RowOpacity::Visible
    };
    let handle_layout = match whole_row_touch {
        Some(touch) => RowHandleLayout::WholeRow(touch),
        None if is_table_row => RowHandleLayout::GripTableRow,
        None => RowHandleLayout::GripFlex(axis),
    };
    let row_style = row_wrapper_style(RowStyleCtx {
        live_preview,
        drag_from,
        over,
        ix,
        step: row_step,
        axis,
        transition,
        opacity,
        drag_delta,
        handle_layout,
    });
    let on_row_down = move |evt: PointerEvent| {
        if let Some(touch) = whole_row_touch {
            on_press.call((ix, evt, Some(touch)));
        }
    };
    let on_row_mounted = move |evt: Event<MountedData>| {
        let m: Rc<MountedData> = evt.data();
        let mut mounteds = mounteds;
        mounteds.write().insert(render_key.clone(), m.clone());
        measure_rect(render_key.clone(), m, mounteds, rects, generations);
    };
    render_element_tag!(item_tag, {
        "data-dnd-motion": true,
        "data-dragging": if is_dragging { "true" },
        "data-drop-target": if is_drop_target { "true" },
        style: row_style.as_ref(),
        onpointerdown: on_row_down,
        onmounted: on_row_mounted,
        {children}
    })
}

#[component]
fn SortableListOverlay(
    phase: SortOverlayPhase,
    pointer_at: Signal<Point>,
    transition: Duration,
    mut settling: Signal<Option<SortSettle>>,
) -> Element {
    match phase {
        SortOverlayPhase::Idle => rsx! {},
        SortOverlayPhase::Dragging(ghost) => {
            let pos = pointer_at() - ghost.grab;
            rsx! {
                div {
                    "data-sort-overlay": true,
                    style: sort_overlay_style(pos, ghost.rect),
                    {(ghost.cb).call(ghost.from)}
                }
            }
        }
        SortOverlayPhase::Settling { cb, settle } => rsx! {
            for settle_gen in [settle.generation] {
                div {
                    key: "sort-settle-{settle_gen}",
                    "data-sort-overlay": true,
                    "data-dnd-motion": true,
                    style: sort_settle_overlay_style(settle, transition),
                    onmounted: move |evt: Event<MountedData>| {
                        let m = evt.data();
                        spawn(async move {
                            if m.get_client_rect().await.is_err() {
                                if settling
                                    .try_peek()
                                    .is_ok_and(|cur| cur.is_some_and(|c| c.generation == settle_gen))
                                {
                                    let _ = settling.try_write().map(|mut w| *w = None);
                                }
                                return;
                            }
                            if settling
                                .try_peek()
                                .is_ok_and(|cur| cur.is_some_and(|c| c.generation == settle_gen))
                            {
                                if let Ok(mut w) = settling.try_write() {
                                    if let Some(cur) = w.as_mut() {
                                        if cur.generation == settle_gen {
                                            cur.stage = SortSettleStage::Playing;
                                        }
                                    }
                                }
                            }
                        });
                    },
                    ontransitionend: move |evt: TransitionEvent| {
                        if !crate::core::components::is_transform_transition(&evt) {
                            return;
                        }
                        if settling
                            .peek()
                            .is_some_and(|cur| cur.generation == settle.generation)
                        {
                            settling.set(None);
                        }
                    },
                    {cb.call(settle.index)}
                }
            }
        },
    }
}

/// Headless drag-to-reorder list keyed by index, emitting [`SortEvent`] on drop.
///
/// Sets `data-dragging="true"` on the active row and `data-drop-target="true"`
/// on the hovered target (both absent while idle). With `overlay` set, the
/// source row is hidden in place while `overlay(index)` floats at the pointer.
#[component]
pub fn SortableList(
    /// Number of items.
    len: usize,
    /// Renders the item at the given index.
    render: Callback<usize, Element>,
    /// Fired when the user drops an item at a new position.
    on_sort: EventHandler<SortEvent>,
    /// List direction: which axis rows are laid out (and shifted) along.
    #[props(default)]
    axis: Axis,
    /// Open a live gap where the drop would land, by translating the rows
    /// in between. Set `false` for the plain highlight-only behavior.
    #[props(default = true)]
    live_preview: bool,
    /// Duration of the row-slide and settle transitions (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
    /// Floating ghost rendered at the pointer while dragging, hiding the source
    /// row in place. When omitted, the row itself slides.
    #[props(default)]
    overlay: Option<Callback<usize, Element>>,
    /// How rows initiate drags: whole row with a [`TouchSense`] policy
    /// (default), or a dedicated `[data-sort-handle]` grip.
    #[props(default)]
    handle: DragHandleMode,
    /// Stable render identity for each item. Supply this whenever rows own
    /// hook state or focus and the backing collection can reorder.
    #[props(default)]
    item_key: Option<Callback<usize, String>>,
    /// Semantic HTML tag for the list container (defaults to [`ElementTag::Div`],
    /// e.g. [`ElementTag::Ul`], [`ElementTag::Ol`], or [`ElementTag::Tbody`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Semantic HTML tag for each rendered item wrapper (defaults to
    /// [`ElementTag::Div`], e.g. [`ElementTag::Li`] or [`ElementTag::Tr`]).
    #[props(default)]
    item_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let whole_row_touch = match handle {
        DragHandleMode::WholeRow(touch) => Some(touch),
        DragHandleMode::Grip(_) => None,
    };
    let grip_content = match handle {
        DragHandleMode::Grip(cb) => cb,
        DragHandleMode::WholeRow(_) => None,
    };
    let is_grip = handle.is_grip();

    let render_keys = build_render_keys(len, item_key);
    let index_keys = use_signal(|| render_keys.clone());
    use_sort_sim_registration(len, on_sort);
    let mut drag_state = use_signal(ListDragState::default);
    // Isolated from `drag_state` so intra-slot moves only wake `SortableListOverlay`
    // (or the single dragged in-rail row) without re-rendering all rows.
    let mut pointer_at = use_signal(Point::default);
    let mut settling = use_signal(|| None::<SortSettle>);
    let mut settle_gen = use_hook(|| CopyValue::new(SortSettleGeneration::default()));
    let rects = use_signal(HashMap::<RenderKey, Rect>::new);
    let mounteds = use_signal(HashMap::<RenderKey, Rc<MountedData>>::new);
    let generations = use_signal(HashMap::<RenderKey, MeasureGeneration>::new);
    use_effect(use_reactive!(|(render_keys)| {
        let key_len = render_keys.len();
        retain_sortable_keys(render_keys, index_keys, rects, mounteds, generations);
        if settling.peek().is_some_and(|s| s.index >= key_len) {
            settling.set(None);
        }
        if !drag_state.peek().is_dragging() {
            refresh_rects(mounteds, rects, generations);
        }
    }));

    let container = use_signal(|| None::<Rc<MountedData>>);
    let anchor = use_signal(|| None::<Point>);
    let reanchor_queue = use_hook(|| CopyValue::new(AnchorQueue::default()));
    let mut axis_value = use_hook(|| CopyValue::new(axis));
    axis_value.set(axis);
    let is_dragging_cb = use_callback(move |()| drag_state.peek().is_dragging());
    let on_shift_cb = use_callback(move |delta: Point| {
        let current = *drag_state.peek();
        if let ListDragState::Dragging {
            from,
            over,
            press_at,
            grab_offset,
        } = current
        {
            let current_pointer = *pointer_at.peek();
            // Keep press_at aligned with shifted slot rects so in-rail drag delta stays 1:1.
            let next_press_at = press_at + delta;
            // Recompute target so live preview updates as AutoScroll moves rows under a still pointer.
            let next = pointer_target_from_signals(
                index_keys,
                rects,
                from,
                over,
                current_pointer,
                *axis_value.read(),
            );
            drag_state.set(ListDragState::Dragging {
                from,
                over: next,
                press_at: next_press_at,
                grab_offset,
            });
        }
    });
    let anchor_ctx = AnchorContext {
        container,
        anchor,
        rects,
        queue: reanchor_queue,
        is_dragging: is_dragging_cb,
        on_shift: on_shift_cb,
    };
    use_rect_refresh_thunk(move |_| {
        if drag_state.peek().is_dragging() {
            reanchor_rects(anchor_ctx);
        }
    });

    // Resolve `over` synchronously in `feed` (not an effect) so the preview gap never lags.
    let mut gesture = use_signal(|| GesturePhase::Idle);
    // Active pointer_id while whole-row TouchSense::Auto awaits its hold timer.
    let mut hold_pid = use_signal(|| None::<PointerId>);
    // Whether native pointer capture engaged; gates the capture-substitute overlay.
    let captured = platform::use_pointer_capture();
    // Consecutive empty-held moves seen mid-drag (lost-release debounce).
    let mut empty_held_moves = use_signal(|| 0u8);
    let mut step = move |event: GestureEvent| -> GestureEffect {
        let promotion = if hold_pid.peek().is_some() {
            Promotion::HoldOrSideways
        } else {
            Promotion::Distance
        };
        let previous = *gesture.peek();
        let (next, fx) = transition_with(previous, event, DEFAULT_DRAG_THRESHOLD_PX, promotion);
        if next != previous {
            gesture.set(next);
        }
        if hold_pid.peek().is_some() && !matches!(next, GesturePhase::Pressed { .. }) {
            hold_pid.set(None);
        }
        if matches!(next, GesturePhase::Idle) {
            captured.clear();
        }
        fx
    };
    let mut feed = move |event: GestureEvent| match step(event) {
        GestureEffect::Begin { at, .. } => {
            let ListDragState::Pressed { from: ix, press_at } = *drag_state.peek() else {
                return;
            };
            pointer_at.set(at);
            // Snapshot grab offset before AutoScroll shifts rects so the floating ghost stays locked to the pointer.
            let grab_offset = rect_at(ix, index_keys, rects).map(|r| press_at - r.origin());
            let over = pointer_target_from_signals(index_keys, rects, ix, None, at, axis);
            drag_state.set(ListDragState::Dragging {
                from: ix,
                over,
                press_at,
                grab_offset,
            });
            // Only measure if missing; pointerdown already captured the untransformed baseline.
            if !has_any_rect(index_keys, rects) {
                refresh_rects(mounteds, rects, generations);
            }
            if anchor.peek().is_none() {
                capture_anchor(anchor_ctx);
            }
        }
        GestureEffect::Track { at } => {
            let ListDragState::Dragging {
                from,
                over,
                press_at,
                grab_offset,
            } = *drag_state.peek()
            else {
                return;
            };
            if *pointer_at.peek() != at {
                pointer_at.set(at);
            }
            let next = pointer_target_from_signals(index_keys, rects, from, over, at, axis);
            if next != over {
                drag_state.set(ListDragState::Dragging {
                    from,
                    over: next,
                    press_at,
                    grab_offset,
                });
            }
        }
        GestureEffect::Drop { at } => {
            let state = *drag_state.peek();
            let (from_opt, prev_over, prev_press_at, prev_grab) = match state {
                ListDragState::Dragging {
                    from,
                    over,
                    press_at,
                    grab_offset,
                } => (Some(from), over, Some(press_at), grab_offset),
                ListDragState::Idle | ListDragState::Pressed { .. } => (None, None, None, None),
            };
            let to = if list_bounds_from_signals(index_keys, rects)
                .map(|b| b.contains(at))
                .unwrap_or(false)
            {
                from_opt.and_then(|from| {
                    pointer_target_from_signals(index_keys, rects, from, prev_over, at, axis)
                })
            } else {
                None
            };
            let event = checked_sort_event(from_opt, to, len);
            let next_settle = if overlay.is_some() && !transition.is_zero() {
                from_opt.and_then(|from| {
                    let from_rect = rect_at(from, index_keys, rects)?;
                    let grab =
                        prev_grab.or_else(|| prev_press_at.map(|p0| p0 - from_rect.origin()))?;
                    let release_pos = at - grab;
                    let (dest_index, dest) = match event {
                        Some(ev) => {
                            let to_rect = rect_at(ev.to, index_keys, rects)?;
                            (
                                ev.to,
                                settle_destination(from_rect, to_rect, ev.from, ev.to, axis),
                            )
                        }
                        None => (from, from_rect.origin()),
                    };
                    let delta = dest - release_pos;
                    if !delta.is_finite() || (delta.x.abs() < 1.0 && delta.y.abs() < 1.0) {
                        return None;
                    }
                    let generation = settle_gen.read().next();
                    settle_gen.set(generation);
                    Some(SortSettle {
                        index: dest_index,
                        from: release_pos,
                        delta,
                        rect: from_rect,
                        stage: SortSettleStage::Armed,
                        generation,
                    })
                })
            } else {
                None
            };
            // Clear drag state before on_sort so the re-render does not preview already-reordered rows.
            drag_state.set(ListDragState::Idle);
            empty_held_moves.set(0);
            settling.set(next_settle);
            if let Some(event) = event {
                on_sort.call(event);
            }
        }
        GestureEffect::Abort => {
            drag_state.set(ListDragState::Idle);
            empty_held_moves.set(0);
            settling.set(None);
        }
        GestureEffect::Tap => {
            drag_state.set(ListDragState::Idle);
            empty_held_moves.set(0);
        }
        GestureEffect::None => {}
    };

    let reduced_motion_css = use_reduced_motion_css();

    let mut cancel_drag = move || {
        // Leave `settling` intact here (only GestureEffect::Abort clears it) so
        // post-drop `onlostpointercapture` does not cut the settle glide short.
        feed(GestureEvent::Cancel);
        drag_state.set(ListDragState::Idle);
        empty_held_moves.set(0);
    };

    let current_drag = drag_state();
    let active_from = current_drag.drag_from();
    let from_rect = active_from.and_then(|from| rect_at(from, index_keys, rects));
    let row_step = match active_from {
        Some(from) => {
            slot_pitch_with(|i| rect_at(i, index_keys, rects), from, axis).unwrap_or(40.0)
        }
        None => 0.0,
    };
    // Require measured rect before creating ghost so the source row never hides without a replacement.
    let overlay_ghost = overlay.and_then(|cb| {
        let ListDragState::Dragging {
            from,
            press_at,
            grab_offset,
            ..
        } = current_drag
        else {
            return None;
        };
        let rect = from_rect?;
        let grab = grab_offset.unwrap_or_else(|| press_at - rect.origin());
        Some(OverlayGhost {
            cb,
            from,
            grab,
            rect,
        })
    });
    let active_settle = overlay.zip(settling()).filter(|(_, s)| s.index < len);
    let overlay_phase = match (overlay_ghost, active_settle) {
        (Some(ghost), _) => SortOverlayPhase::Dragging(ghost),
        (None, Some((cb, settle))) => SortOverlayPhase::Settling { cb, settle },
        (None, None) => SortOverlayPhase::Idle,
    };
    let ghost_index = match overlay_phase {
        SortOverlayPhase::Dragging(ghost) => Some(ghost.from),
        SortOverlayPhase::Settling { settle, .. } => Some(settle.index),
        SortOverlayPhase::Idle => None,
    };
    let on_press = use_callback(
        move |(ix, evt, touch): (usize, PointerEvent, Option<TouchSense>)| {
            let kind = PointerKind::from_pointer_type(&evt.pointer_type());
            if !primary_press_for(kind, &evt) || !matches!(*gesture.peek(), GesturePhase::Idle) {
                return;
            }
            evt.prevent_default();
            evt.stop_propagation();
            if settling.peek().is_some() {
                settling.set(None);
            }
            empty_held_moves.set(0);
            refresh_rects(mounteds, rects, generations);
            capture_anchor(anchor_ctx);
            let at = pointer_client(&evt);
            let pid = PointerId::new(evt.pointer_id());
            drag_state.set(ListDragState::Pressed {
                from: ix,
                press_at: at,
            });
            feed(GestureEvent::Down {
                at,
                pointer_id: pid,
            });
            // Capture on the row wrapper rather than the grip so capture survives re-renders.
            if let Some(n) = mounted_at(ix, index_keys, mounteds) {
                use crate::core::platform::TryAccess;
                captured.acquire(
                    &n,
                    pid,
                    move || {
                        gesture.try_peek().while_alive().is_some_and(|p| {
                            matches!(
                                *p,
                                GesturePhase::Pressed { pointer_id, .. }
                                    | GesturePhase::Dragging { pointer_id, .. }
                                    if pointer_id == pid
                            )
                        })
                    },
                    || {},
                );
            } else {
                captured.clear();
            }
            if touch == Some(TouchSense::Auto)
                && kind != PointerKind::Mouse
                && matches!(*gesture.peek(), GesturePhase::Pressed { pointer_id, .. } if pointer_id == pid)
            {
                hold_pid.set(Some(pid));
            }
        },
    );
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &[
            "onmounted",
            "onpointermove",
            "onpointerup",
            "onpointercancel",
            "onlostpointercapture",
            "ontouchmove",
            "oncontextmenu",
        ],
    );

    let on_container_mounted = move |evt: Event<MountedData>| {
        let mut container = container;
        container.set(Some(evt.data()));
    };
    let on_pointer_move = move |evt: PointerEvent| {
        if matches!(*gesture.peek(), GesturePhase::Idle) {
            return;
        }
        let at = pointer_client(&evt);
        let pid = PointerId::new(evt.pointer_id());
        if check_release_recovery(
            &evt,
            drag_state.peek().drag_from(),
            pid,
            empty_held_moves,
            index_keys,
            mounteds,
        ) {
            feed(GestureEvent::Up {
                at,
                pointer_id: pid,
            });
            return;
        }
        feed(GestureEvent::Move {
            at,
            pointer_id: pid,
        });
    };
    let on_pointer_up = move |evt: PointerEvent| {
        if matches!(*gesture.peek(), GesturePhase::Idle) {
            return;
        }
        let pid = PointerId::new(evt.pointer_id());
        release_mounted_pointer(
            drag_state.peek().pressed_or_dragging_from(),
            pid,
            index_keys,
            mounteds,
        );
        feed(GestureEvent::Up {
            at: pointer_client(&evt),
            pointer_id: pid,
        });
    };
    let on_pointer_cancel = move |evt: PointerEvent| {
        if matches!(*gesture.peek(), GesturePhase::Idle) {
            return;
        }
        let pid = PointerId::new(evt.pointer_id());
        release_mounted_pointer(
            drag_state.peek().pressed_or_dragging_from(),
            pid,
            index_keys,
            mounteds,
        );
        cancel_drag();
    };
    let on_lost_pointer_capture = move |_| {
        if !matches!(*gesture.peek(), GesturePhase::Idle) {
            cancel_drag();
        }
    };
    // Block mid-drag touch scroll; CSS touch-action is only evaluated at gesture start.
    let on_touch_move = move |evt: TouchEvent| {
        if matches!(*gesture.peek(), GesturePhase::Dragging { .. }) {
            evt.prevent_default();
        }
    };
    // Block long-press context menu mid-gesture (Android); allow when idle.
    let on_context_menu = move |evt: Event<MouseData>| {
        if !matches!(*gesture.peek(), GesturePhase::Idle) {
            evt.prevent_default();
        }
    };

    let is_table_row = item_tag == ElementTag::Tr;
    let has_overlay = overlay.is_some();
    let drag_over = current_drag.over();
    let drag_press_at = current_drag.press_at();
    let rows: Vec<Element> = (0..len)
        .zip(render_keys)
        .map(|(ix, render_key)| {
            let row_content = if is_grip {
                if is_table_row {
                    rsx! {
                        td {
                            "data-sort-handle": true,
                            aria_hidden: true,
                            style: "touch-action: none; user-select: none; -webkit-user-select: none;",
                            onpointerdown: move |evt: PointerEvent| {
                                on_press.call((ix, evt, None));
                            },
                            if let Some(h) = grip_content {
                                {h.call(ix)}
                            } else {
                                "⠿"
                            }
                        }
                        {render.call(ix)}
                    }
                } else {
                    rsx! {
                        span {
                            "data-sort-handle": true,
                            aria_hidden: true,
                            style: "touch-action: none; user-select: none; -webkit-user-select: none; display: grid; place-items: center;",
                            onpointerdown: move |evt: PointerEvent| {
                                on_press.call((ix, evt, None));
                            },
                            if let Some(h) = grip_content {
                                {h.call(ix)}
                            } else {
                                "⠿"
                            }
                        }
                        div {
                            "data-sort-content": true,
                            style: "flex: 1 1 auto; min-width: 0;",
                            {render.call(ix)}
                        }
                    }
                }
            } else {
                render.call(ix)
            };
            let key_str = render_key.as_str();
            rsx! {
                SortableListRow {
                    key: "{key_str}",
                    item_tag,
                    ix,
                    render_key,
                    drag_from: active_from,
                    over: drag_over,
                    press_at: drag_press_at,
                    live_preview,
                    row_step,
                    axis,
                    transition,
                    has_overlay,
                    is_ghost: ghost_index == Some(ix),
                    whole_row_touch,
                    is_table_row,
                    pointer_at,
                    index_keys,
                    rects,
                    mounteds,
                    generations,
                    on_press,
                    {row_content}
                }
            }
        })
        .collect();

    let show_shield = current_drag.is_dragging() && !captured.is_captured();
    let active_hold_pid = hold_pid();
    let drag_aux = rsx! {
        if show_shield {
            CaptureShield {
                on_pointer_move,
                on_pointer_up,
                on_pointer_cancel,
                on_touch_move,
                on_context_menu,
            }
        }
        SortableListOverlay {
            phase: overlay_phase,
            pointer_at,
            transition,
            settling,
        }
    };
    let has_aux = reduced_motion_css.is_some()
        || show_shield
        || !matches!(overlay_phase, SortOverlayPhase::Idle);
    let table_inline_aux = (as_tag == ElementTag::Table && has_aux).then(|| {
        rsx! {
            tfoot {
                aria_hidden: true,
                style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                tr {
                    td {
                        style: "padding: 0; border: 0;",
                        {reduced_motion_css.clone()}
                        {drag_aux.clone()}
                    }
                }
            }
        }
    });
    let container_node = render_element_tag!(as_tag, {
        onmounted: on_container_mounted,
        onpointermove: on_pointer_move,
        onpointerup: on_pointer_up,
        // Deliberately no onpointerleave: without capture, leaving the list edge must not cancel drags.
        onpointercancel: on_pointer_cancel,
        onlostpointercapture: on_lost_pointer_capture,
        ontouchmove: on_touch_move,
        oncontextmenu: on_context_menu,
        ..attributes,
        {rows.into_iter()}
        {table_inline_aux}
    });

    let rendered = match as_tag.content_model() {
        TagContentModel::Table => rsx! { {container_node} },
        TagContentModel::TableRow => rsx! {
            {container_node}
            if has_aux {
                tr {
                    aria_hidden: true,
                    style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                    td {
                        style: "padding: 0; border: 0;",
                        {reduced_motion_css}
                        {drag_aux}
                    }
                }
            }
        },
        TagContentModel::TableBody if as_tag == ElementTag::Tfoot => rsx! {
            {container_node}
            if has_aux {
                tbody {
                    aria_hidden: true,
                    style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                    tr {
                        td {
                            style: "padding: 0; border: 0;",
                            {reduced_motion_css}
                            {drag_aux}
                        }
                    }
                }
            }
        },
        TagContentModel::TableBody => {
            // Inside `<table>`, wrap auxiliary `<style>`/`<div>` elements in a hidden
            // `<tfoot><tr><td>` so neither `<tbody>`/`<thead>` nor `<table>` receives invalid children.
            rsx! {
                {container_node}
                if has_aux {
                    tfoot {
                        aria_hidden: true,
                        style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0;",
                        tr {
                            td {
                                style: "padding: 0; border: 0;",
                                {reduced_motion_css}
                                {drag_aux}
                            }
                        }
                    }
                }
            }
        }
        TagContentModel::Flow | TagContentModel::List => rsx! {
            // Placed outside the list container so <style> does not shift :first-child/:nth-child indices
            // or violate restricted parent content models (<tbody>, <ul>, <ol>).
            {reduced_motion_css}
            {container_node}
            // Keep shield and floating overlay outside the container so <tbody>/<ul>/<ol>
            // contain only semantic item children.
            {drag_aux}
        },
    };
    rsx! {
        {rendered}
        if let Some(pid) = active_hold_pid {
            HoldTimer {
                pointer_id: pid,
                on_hold: move |pid| feed(GestureEvent::Hold { pointer_id: pid }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_moves_forward_and_back() {
        let mut v = vec!["a", "b", "c", "d"];
        apply_sort(&mut v, SortEvent::new(0, 2));
        assert_eq!(v, vec!["b", "c", "a", "d"]);
        apply_sort(&mut v, SortEvent::new(3, 0));
        assert_eq!(v, vec!["d", "b", "c", "a"]);

        let mut arr = [1, 2, 3];
        apply_sort(&mut arr, SortEvent::new(0, 2));
        assert_eq!(arr, [2, 3, 1]);
    }

    #[test]
    fn sort_ignores_out_of_bounds_and_noops() {
        let mut v = vec![1, 2, 3];
        apply_sort(&mut v, SortEvent::new(1, 1));
        apply_sort(&mut v, SortEvent::new(9, 0));
        apply_sort(&mut v, SortEvent::new(0, 9));
        assert_eq!(v, vec![1, 2, 3]);
    }

    #[test]
    fn async_measurements_require_the_current_node_and_generation() {
        let old = Rc::new(());
        let replacement = Rc::new(());
        let g3 = MeasureGeneration(3);
        let g4 = MeasureGeneration(4);
        let g5 = MeasureGeneration(5);
        let mut mounteds = HashMap::from([(2, old.clone())]);
        let mut generations = HashMap::from([(2, g4)]);

        assert!(measurement_is_current(
            &mounteds,
            &generations,
            &2,
            &old,
            g4
        ));
        assert!(!measurement_is_current(
            &mounteds,
            &generations,
            &2,
            &old,
            g3
        ));

        mounteds.insert(2, replacement);
        generations.insert(2, g5);
        assert!(!measurement_is_current(
            &mounteds,
            &generations,
            &2,
            &old,
            g4
        ));

        mounteds.remove(&2);
        generations.remove(&2);
        assert!(!measurement_is_current(
            &mounteds,
            &generations,
            &2,
            &old,
            g4
        ));
    }

    #[test]
    fn stable_keys_project_mounted_geometry_to_current_indices() {
        let a = RenderKey("a".to_string());
        let b = RenderKey("b".to_string());
        let rects = HashMap::from([
            (a.clone(), Rect::new(0.0, 0.0, 100.0, 20.0)),
            (b.clone(), Rect::new(0.0, 20.0, 100.0, 20.0)),
        ]);

        let projected = project_rects(&[b, a], &rects);
        assert_eq!(projected[&0], Rect::new(0.0, 20.0, 100.0, 20.0));
        assert_eq!(projected[&1], Rect::new(0.0, 0.0, 100.0, 20.0));
    }

    #[test]
    fn anchor_action_coalescing_preserves_capture_priority() {
        assert_eq!(
            coalesce_anchor_action(None, AnchorAction::Reanchor),
            Some(AnchorAction::Reanchor)
        );
        assert_eq!(
            coalesce_anchor_action(Some(AnchorAction::Reanchor), AnchorAction::Capture),
            Some(AnchorAction::Capture)
        );
        assert_eq!(
            coalesce_anchor_action(Some(AnchorAction::Capture), AnchorAction::Reanchor),
            Some(AnchorAction::Capture)
        );
    }

    #[test]
    fn checked_sort_event_guards_against_shrunk_list_and_noops() {
        assert_eq!(
            checked_sort_event(Some(0), Some(2), 3),
            Some(SortEvent::new(0, 2))
        );
        assert_eq!(checked_sort_event(Some(1), Some(1), 3), None);
        assert_eq!(checked_sort_event(Some(3), Some(0), 3), None);
        assert_eq!(checked_sort_event(Some(0), Some(3), 3), None);
        assert_eq!(checked_sort_event(None, Some(1), 3), None);
        assert_eq!(checked_sort_event(Some(0), None, 3), None);
    }

    #[test]
    fn row_style_omits_idle_transition_and_horizontal_full_width() {
        let idle_vertical = row_wrapper_style(RowStyleCtx {
            live_preview: true,
            drag_from: None,
            over: None,
            ix: 0,
            step: 40.0,
            axis: Axis::Vertical,
            transition: Duration::from_millis(160),
            opacity: RowOpacity::Inherit,
            drag_delta: None,
            handle_layout: RowHandleLayout::GripFlex(Axis::Vertical),
        });
        assert!(idle_vertical.contains("transition: none;"));
        assert!(!idle_vertical.contains("transition: transform"));
        assert!(idle_vertical.contains("width: 100%;"));
        assert!(!idle_vertical.contains("opacity:"));

        let idle_horizontal = row_wrapper_style(RowStyleCtx {
            live_preview: true,
            drag_from: None,
            over: None,
            ix: 0,
            step: 40.0,
            axis: Axis::Horizontal,
            transition: Duration::from_millis(160),
            opacity: RowOpacity::Inherit,
            drag_delta: None,
            handle_layout: RowHandleLayout::GripFlex(Axis::Horizontal),
        });
        assert!(idle_horizontal.contains("transition: none;"));
        assert!(!idle_horizontal.contains("width: 100%;"));

        let active_vertical = row_wrapper_style(RowStyleCtx {
            live_preview: true,
            drag_from: Some(0),
            over: Some(2),
            ix: 1,
            step: 40.0,
            axis: Axis::Vertical,
            transition: Duration::from_millis(160),
            opacity: RowOpacity::Inherit,
            drag_delta: Some(25.0),
            handle_layout: RowHandleLayout::WholeRow(TouchSense::Auto),
        });
        assert!(active_vertical.contains("translate(0px, -40px)"));
        assert!(active_vertical.contains("transition: transform 160ms cubic-bezier(0.2, 0, 0, 1);"));

        let dragged_tab = row_wrapper_style(RowStyleCtx {
            live_preview: true,
            drag_from: Some(1),
            over: Some(2),
            ix: 1,
            step: 120.0,
            axis: Axis::Horizontal,
            transition: Duration::from_millis(160),
            opacity: RowOpacity::Inherit,
            drag_delta: Some(37.5),
            handle_layout: RowHandleLayout::WholeRow(TouchSense::Auto),
        });
        assert!(dragged_tab.contains("position: relative; z-index: 10;"));
        assert!(dragged_tab.contains("transform: translate(37.5px, 0px); transition: none;"));
        assert!(!dragged_tab.contains("transition: transform"));
        assert!(!active_vertical.contains("z-index: 10;"));

        let ghost_without_preview = row_wrapper_style(RowStyleCtx {
            live_preview: false,
            drag_from: Some(0),
            over: Some(2),
            ix: 0,
            step: 40.0,
            axis: Axis::Vertical,
            transition: Duration::from_millis(160),
            opacity: RowOpacity::Hidden,
            drag_delta: None,
            handle_layout: RowHandleLayout::GripFlex(Axis::Vertical),
        });
        assert!(ghost_without_preview.contains("opacity: 0;"));
        assert!(ghost_without_preview.contains("translate(0px, 0px)"));

        let rest_with_overlay = row_wrapper_style(RowStyleCtx {
            live_preview: false,
            drag_from: None,
            over: None,
            ix: 0,
            step: 40.0,
            axis: Axis::Vertical,
            transition: Duration::from_millis(160),
            opacity: RowOpacity::Visible,
            drag_delta: None,
            handle_layout: RowHandleLayout::GripFlex(Axis::Vertical),
        });
        assert!(rest_with_overlay.contains("opacity: 1;"));

        let table_row_grip = row_wrapper_style(RowStyleCtx {
            live_preview: true,
            drag_from: None,
            over: None,
            ix: 0,
            step: 40.0,
            axis: Axis::Vertical,
            transition: Duration::from_millis(160),
            opacity: RowOpacity::Inherit,
            drag_delta: None,
            handle_layout: RowHandleLayout::GripTableRow,
        });
        assert!(!table_row_grip.contains("display: flex;"));
        assert!(table_row_grip.contains("transition: none;"));

        let overlay = sort_overlay_style(Point::new(12.0, 24.0), Rect::new(0.0, 0.0, 320.0, 48.0));
        assert!(overlay.contains("width: 320px; height: 48px;"));
        assert!(overlay.contains("padding: 0; margin: 0; border: 0;"));
    }

    #[test]
    fn sortable_list_renders_reduced_motion_outside_container_and_idle_transition_none() {
        fn app() -> Element {
            rsx! {
                SortableList {
                    len: 2,
                    axis: Axis::Horizontal,
                    handle: DragHandleMode::grip(),
                    class: "my-list",
                    render: move |ix| rsx! { span { "row-{ix}" } },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        let style_pos = html
            .find("<style")
            .expect("reduced-motion stylesheet rendered");
        let list_pos = html
            .find(r#"class="my-list""#)
            .expect("list container rendered");
        assert!(
            style_pos < list_pos,
            "reduced-motion <style> must render outside the list container: {html}"
        );
        assert!(
            html.contains("transition: none;"),
            "idle rows must use transition: none: {html}"
        );
        assert!(
            !html.contains("width: 100%;"),
            "horizontal grip rows must not emit width: 100%: {html}"
        );
    }

    #[test]
    fn sortable_list_renders_ul_and_li_semantic_tags() {
        fn app() -> Element {
            rsx! {
                SortableList {
                    len: 2,
                    as_tag: ElementTag::Ul,
                    item_tag: ElementTag::Li,
                    class: "semantic-list",
                    render: move |ix| rsx! { "item-{ix}" },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains(r#"<ul class="semantic-list">"#),
            "root container must render <ul> with forwarded attrs: {html}"
        );
        assert_eq!(
            html.matches("<li ").count(),
            2,
            "each item must render <li>: {html}"
        );
        assert!(
            html.contains("item-0</li>") && html.contains("item-1</li>"),
            "items must render inside <li> elements: {html}"
        );
        assert!(html.contains("</ul>"), "closing </ul> tag missing: {html}");
        assert!(
            !html.contains("<div"),
            "no <div> wrapper should render for Ul/Li at rest: {html}"
        );
    }

    #[test]
    fn sortable_list_renders_tbody_and_tr_cleanly_without_inner_divs() {
        fn app() -> Element {
            rsx! {
                table {
                    SortableList {
                        len: 2,
                        as_tag: ElementTag::Tbody,
                        item_tag: ElementTag::Tr,
                        class: "rows",
                        render: move |ix| rsx! {
                            td { "cell-{ix}" }
                        },
                        on_sort: move |_| {},
                    }
                }
            }
        }
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        let style_pos = html.find("<style").expect("<style> rendered");
        let tbody_pos = html
            .find(r#"<tbody class="rows">"#)
            .expect("<tbody> rendered");
        let tbody_end = html.find("</tbody>").expect("</tbody> rendered");
        assert!(
            style_pos > tbody_end
                && html[tbody_end..style_pos].contains("<tfoot")
                && html[tbody_end..style_pos].contains("<td"),
            "<style> must render outside <tbody> inside a hidden <tfoot><tr><td> cell: {html}"
        );
        let inner = &html[tbody_pos..tbody_end];
        assert_eq!(
            inner.matches("<tr ").count(),
            2,
            "<tbody> must contain 2 <tr> items: {inner}"
        );
        assert!(
            !inner.contains("<div") && !inner.contains("<style"),
            "<tbody> must not contain <div> or <style> children: {inner}"
        );
        assert!(
            inner.contains("<td>cell-0</td>") && inner.contains("<td>cell-1</td>"),
            "<tr> must directly wrap <td> cells: {inner}"
        );

        fn grip_table_app() -> Element {
            rsx! {
                table {
                    SortableList {
                        len: 2,
                        as_tag: ElementTag::Tbody,
                        item_tag: ElementTag::Tr,
                        handle: DragHandleMode::grip(),
                        render: move |ix| rsx! {
                            td { "grip-cell-{ix}" }
                        },
                        on_sort: move |_| {},
                    }
                }
            }
        }
        let mut grip_dom = VirtualDom::new(grip_table_app);
        grip_dom.rebuild_in_place();
        let grip_html = dioxus_ssr::render(&grip_dom);
        let grip_tbody_start = grip_html.find("<tbody").expect("<tbody> rendered");
        let grip_tbody_end = grip_html.find("</tbody>").expect("</tbody> rendered");
        let grip_inner = &grip_html[grip_tbody_start..grip_tbody_end];
        assert!(
            !grip_inner.contains("<div") && !grip_inner.contains("<span"),
            "grip-mode <tr> must use <td> handle rather than <div>/<span>: {grip_inner}"
        );
        assert_eq!(
            grip_inner.matches("data-sort-handle=true").count(),
            2,
            "each grip-mode <tr> must render a <td data-sort-handle>: {grip_inner}"
        );
        assert!(
            !grip_inner.contains("display: flex;"),
            "grip-mode <tr> must preserve native table-row display: {grip_inner}"
        );
    }

    #[test]
    fn sortable_list_registers_updates_invokes_and_unregisters_in_sort_sim_registry() {
        use std::cell::{Cell, RefCell};

        #[derive(Clone, Props)]
        struct ProbeProps {
            registry: Rc<Cell<Option<SortSimRegistry>>>,
            mounted: Rc<Cell<bool>>,
            len: Rc<Cell<usize>>,
            events: Rc<RefCell<Vec<SortEvent>>>,
        }
        impl PartialEq for ProbeProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.registry, &other.registry)
            }
        }

        fn app(props: ProbeProps) -> Element {
            let reg = use_context_provider(SortSimRegistry::new);
            props.registry.set(Some(reg));
            let events = props.events.clone();
            rsx! {
                if props.mounted.get() {
                    SortableList {
                        len: props.len.get(),
                        render: move |ix| rsx! { "item-{ix}" },
                        on_sort: move |ev| events.borrow_mut().push(ev),
                    }
                }
            }
        }

        let registry_slot = Rc::new(Cell::new(None));
        let mounted = Rc::new(Cell::new(true));
        let len = Rc::new(Cell::new(3));
        let events = Rc::new(RefCell::new(Vec::new()));

        let mut dom = VirtualDom::new_with_props(
            app,
            ProbeProps {
                registry: registry_slot.clone(),
                mounted: mounted.clone(),
                len: len.clone(),
                events: events.clone(),
            },
        );
        dom.rebuild_in_place();

        let reg = registry_slot.get().expect("SortSimRegistry mounted");
        dom.in_runtime(|| {
            assert_eq!(reg.targets().len(), 1);
            let target = reg.latest_target().expect("SortableList registered");
            assert_eq!(target.len, 3);
            target.on_sort.call(SortEvent::new(0, 2));
        });
        assert_eq!(*events.borrow(), vec![SortEvent::new(0, 2)]);

        // Updating `len` updates the registered CopyValue synchronously on re-render.
        len.set(5);
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        dom.in_runtime(|| {
            let target = reg.latest_target().expect("SortableList still registered");
            assert_eq!(target.len, 5);
            target.on_sort.call(SortEvent::new(4, 1));
        });
        assert_eq!(
            *events.borrow(),
            vec![SortEvent::new(0, 2), SortEvent::new(4, 1)]
        );

        // Unmounting SortableList unregisters it from SortSimRegistry.
        mounted.set(false);
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        dom.in_runtime(|| {
            assert!(reg.latest_target().is_none());
            assert!(reg.targets().is_empty());
        });
    }

    #[test]
    fn sortable_list_semantic_tags_preserve_keyed_item_state_across_reorder() {
        use std::cell::{Cell, RefCell};

        #[derive(Clone, Props)]
        struct KeyedProps {
            order: Rc<RefCell<Vec<&'static str>>>,
            next_token: Rc<Cell<usize>>,
        }
        impl PartialEq for KeyedProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.order, &other.order)
            }
        }

        #[component]
        fn TokenRow(label: &'static str, next_token: Rc<Cell<usize>>) -> Element {
            let token = use_hook(|| {
                let id = next_token.get();
                next_token.set(id + 1);
                id
            });
            rsx! { "{label}:{token}" }
        }

        fn app(props: KeyedProps) -> Element {
            let items = props.order.borrow().clone();
            let key_items = items.clone();
            let next_token = props.next_token.clone();
            rsx! {
                SortableList {
                    len: items.len(),
                    as_tag: ElementTag::Ul,
                    item_tag: ElementTag::Li,
                    item_key: move |ix: usize| key_items[ix].to_string(),
                    render: move |ix| {
                        let label = items[ix];
                        let next_token = next_token.clone();
                        rsx! { TokenRow { label, next_token } }
                    },
                    on_sort: move |_| {},
                }
            }
        }

        let order = Rc::new(RefCell::new(vec!["alpha", "beta"]));
        let next_token = Rc::new(Cell::new(1));
        let mut dom = VirtualDom::new_with_props(
            app,
            KeyedProps {
                order: order.clone(),
                next_token: next_token.clone(),
            },
        );
        dom.rebuild_in_place();
        let initial = dioxus_ssr::render(&dom);
        assert!(initial.contains("alpha:1</li>"), "initial: {initial}");
        assert!(initial.contains("beta:2</li>"), "initial: {initial}");

        *order.borrow_mut() = vec!["beta", "alpha"];
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        let reordered = dioxus_ssr::render(&dom);
        assert!(
            reordered.contains("beta:2</li>") && reordered.contains("alpha:1</li>"),
            "keyed <li> items must preserve hook state across reorder: {reordered}"
        );
        assert!(
            reordered.find("beta:2").unwrap() < reordered.find("alpha:1").unwrap(),
            "reordered order must place beta before alpha: {reordered}"
        );
        assert_eq!(
            next_token.get(),
            3,
            "reordered keyed items must not remount"
        );
    }
}

#[cfg(test)]
mod pointer_target_tests {
    use super::*;

    fn rows() -> HashMap<usize, Rect> {
        (0..3)
            .map(|i| (i, Rect::new(0.0, i as f64 * 40.0, 200.0, 40.0)))
            .collect()
    }

    #[test]
    fn adopts_a_row_only_past_its_midpoint() {
        let r = rows();
        let t = pointer_target(&r, 0, None, Point::new(50.0, 45.0), Axis::Vertical);
        assert_eq!(t, None);
        let t = pointer_target(&r, 0, None, Point::new(50.0, 65.0), Axis::Vertical);
        assert_eq!(t, Some(1));
        let t = pointer_target(&r, 2, None, Point::new(50.0, 75.0), Axis::Vertical);
        assert_eq!(t, None);
        let t = pointer_target(&r, 2, None, Point::new(50.0, 55.0), Axis::Vertical);
        assert_eq!(t, Some(1));
    }

    #[test]
    fn reversal_back_toward_source_requires_crossing_midpoint_in_return_direction() {
        let r = rows();
        // Dragging row 0 downward to row 2, then reversing upward into row 1 (y = 40..80):
        // y = 75 is still below row 1's midpoint (60), so target stays 2 until crossing upward.
        assert_eq!(
            pointer_target(&r, 0, Some(2), Point::new(50.0, 75.0), Axis::Vertical),
            Some(2)
        );
        assert_eq!(
            pointer_target(&r, 0, Some(2), Point::new(50.0, 55.0), Axis::Vertical),
            Some(1)
        );
        // Symmetric reversal: dragging row 2 upward to row 0, then reversing downward into row 1.
        assert_eq!(
            pointer_target(&r, 2, Some(0), Point::new(50.0, 45.0), Axis::Vertical),
            Some(0)
        );
        assert_eq!(
            pointer_target(&r, 2, Some(0), Point::new(50.0, 65.0), Axis::Vertical),
            Some(1)
        );
    }

    #[test]
    fn clears_target_on_source_row_and_keeps_current_outside_all_rects() {
        let r = rows();
        let t = pointer_target(&r, 0, Some(2), Point::new(50.0, 10.0), Axis::Vertical);
        assert_eq!(t, None);
        let t = pointer_target(&r, 0, Some(2), Point::new(500.0, 500.0), Axis::Vertical);
        assert_eq!(t, Some(2));
    }

    #[test]
    fn horizontal_axis_uses_x() {
        let r: HashMap<usize, Rect> = (0..3)
            .map(|i| (i, Rect::new(i as f64 * 60.0, 0.0, 60.0, 40.0)))
            .collect();
        let t = pointer_target(&r, 0, None, Point::new(100.0, 20.0), Axis::Horizontal);
        assert_eq!(t, Some(1));
    }

    #[test]
    fn list_bounds_covers_all_rows_and_excludes_outside() {
        let r = rows();
        let b = list_bounds(&r).unwrap();
        assert_eq!(b, Rect::new(0.0, 0.0, 200.0, 120.0));
        assert!(b.contains(Point::new(50.0, 60.0)));
        assert!(!b.contains(Point::new(500.0, 500.0)));
        assert!(!b.contains(Point::new(50.0, 130.0)));
        assert_eq!(list_bounds(&HashMap::new()), None);
    }
}

#[cfg(test)]
mod swap_tests {
    use super::*;

    #[test]
    fn swap_exchanges_and_guards_bounds() {
        let mut v = vec![1, 2, 3, 4];
        apply_swap(&mut v, SortEvent::new(0, 3));
        assert_eq!(v, vec![4, 2, 3, 1]);
        apply_swap(&mut v, SortEvent::new(9, 0));
        assert_eq!(v, vec![4, 2, 3, 1]);
    }
}

#[cfg(test)]
mod shift_rects_tests {
    use super::*;

    #[test]
    fn shift_moves_all_slots_uniformly() {
        let mut rects: HashMap<usize, Rect> = (0..3)
            .map(|i| (i, Rect::new(10.0, i as f64 * 40.0, 200.0, 40.0)))
            .collect();
        shift_rects(&mut rects, Point::new(0.0, -130.0));
        for i in 0..3 {
            assert_eq!(
                rects[&i],
                Rect::new(10.0, i as f64 * 40.0 - 130.0, 200.0, 40.0)
            );
        }
        assert_eq!(slot_pitch(&rects, 1, Axis::Vertical), Some(40.0));
    }
}

#[cfg(test)]
mod slot_pitch_tests {
    use super::*;

    #[test]
    fn pitch_includes_spacing_between_rows() {
        let rows: HashMap<usize, Rect> = (0..3)
            .map(|i| (i, Rect::new(0.0, i as f64 * 46.0, 200.0, 42.0)))
            .collect();

        assert_eq!(slot_pitch(&rows, 0, Axis::Vertical), Some(46.0));
        assert_eq!(slot_pitch(&rows, 1, Axis::Vertical), Some(46.0));
        assert_eq!(slot_pitch(&rows, 2, Axis::Vertical), Some(46.0));
    }

    #[test]
    fn pitch_falls_back_to_size_for_single_row() {
        let rows: HashMap<usize, Rect> = [(0, Rect::new(0.0, 0.0, 200.0, 42.0))]
            .into_iter()
            .collect();

        assert_eq!(slot_pitch(&rows, 0, Axis::Vertical), Some(42.0));
        assert_eq!(slot_pitch(&rows, 9, Axis::Vertical), None);
    }

    #[test]
    fn variable_width_last_item_uses_own_width_plus_gap() {
        let tabs: HashMap<usize, Rect> = HashMap::from([
            (0, Rect::new(0.0, 0.0, 100.0, 36.0)),
            (1, Rect::new(108.0, 0.0, 60.0, 36.0)),
            (2, Rect::new(176.0, 0.0, 140.0, 36.0)),
        ]);

        assert_eq!(slot_pitch(&tabs, 0, Axis::Horizontal), Some(108.0));
        assert_eq!(slot_pitch(&tabs, 1, Axis::Horizontal), Some(68.0));
        assert_eq!(slot_pitch(&tabs, 2, Axis::Horizontal), Some(148.0));
    }

    #[test]
    fn rail_drag_delta_clamps_to_list_bounds_along_axis() {
        let tabs: HashMap<usize, Rect> = HashMap::from([
            (0, Rect::new(10.0, 0.0, 80.0, 36.0)),
            (1, Rect::new(94.0, 0.0, 120.0, 36.0)),
            (2, Rect::new(218.0, 0.0, 60.0, 36.0)),
        ]);

        // Unclamped middle move for tab 1 (bounds x = 10..278, tab 1 x = 94..214).
        assert_eq!(
            rail_drag_delta(
                &tabs,
                1,
                Point::new(140.0, 18.0),
                Point::new(165.0, 18.0),
                Axis::Horizontal,
            ),
            25.0
        );
        // Clamped past right edge: 278 - 214 = 64.
        assert_eq!(
            rail_drag_delta(
                &tabs,
                1,
                Point::new(140.0, 18.0),
                Point::new(500.0, 18.0),
                Axis::Horizontal,
            ),
            64.0
        );
        // Clamped past left edge: 10 - 94 = -84.
        assert_eq!(
            rail_drag_delta(
                &tabs,
                1,
                Point::new(140.0, 18.0),
                Point::new(-50.0, 18.0),
                Axis::Horizontal,
            ),
            -84.0
        );
        // First tab cannot drag left past rail start.
        assert_eq!(
            rail_drag_delta(
                &tabs,
                0,
                Point::new(40.0, 18.0),
                Point::new(10.0, 18.0),
                Axis::Horizontal,
            ),
            0.0
        );
        // Non-finite coordinates fall back safely to 0.
        assert_eq!(
            rail_drag_delta(
                &tabs,
                1,
                Point::new(140.0, 18.0),
                Point::new(f64::NAN, 18.0),
                Axis::Horizontal,
            ),
            0.0
        );

        let rows: HashMap<usize, Rect> = HashMap::from([
            (0, Rect::new(0.0, 20.0, 200.0, 40.0)),
            (1, Rect::new(0.0, 68.0, 200.0, 50.0)),
            (2, Rect::new(0.0, 126.0, 200.0, 40.0)),
        ]);
        // Vertical bounds y = 20..166, row 1 y = 68..118 -> min = -48, max = 48.
        assert_eq!(
            rail_drag_delta(
                &rows,
                1,
                Point::new(100.0, 90.0),
                Point::new(100.0, 110.0),
                Axis::Vertical,
            ),
            20.0
        );
        assert_eq!(
            rail_drag_delta(
                &rows,
                1,
                Point::new(100.0, 90.0),
                Point::new(100.0, 300.0),
                Axis::Vertical,
            ),
            48.0
        );
        assert_eq!(
            rail_drag_delta(
                &rows,
                1,
                Point::new(100.0, 90.0),
                Point::new(100.0, -50.0),
                Axis::Vertical,
            ),
            -48.0
        );
    }
}

#[cfg(test)]
mod displacement_tests {
    use super::*;

    #[test]
    fn displacement_moves_source_to_target_and_neighbors_aside() {
        let d: Vec<f64> = (0..5).map(|ix| displacement(ix, 1, 3, 40.0)).collect();
        assert_eq!(d, vec![0.0, 80.0, -40.0, -40.0, 0.0]);
        let d: Vec<f64> = (0..5).map(|ix| displacement(ix, 3, 1, 40.0)).collect();
        assert_eq!(d, vec![0.0, 40.0, 40.0, -80.0, 0.0]);
        assert!((0..5).all(|ix| displacement(ix, 2, 2, 40.0) == 0.0));
        let sum: f64 = (0..5).map(|ix| displacement(ix, 1, 3, 40.0)).sum();
        assert_eq!(sum, 0.0);
    }
}

#[cfg(test)]
mod settle_tests {
    use super::*;

    #[test]
    fn settle_destination_aligns_variable_height_rows_flush() {
        let r0 = Rect::new(10.0, 0.0, 200.0, 40.0);
        let r1 = Rect::new(10.0, 48.0, 200.0, 80.0);

        assert_eq!(
            settle_destination(r0, r1, 0, 1, Axis::Vertical),
            Point::new(10.0, 88.0)
        );
        assert_eq!(
            settle_destination(r1, r0, 1, 0, Axis::Vertical),
            Point::new(10.0, 0.0)
        );
    }

    #[test]
    fn settle_overlay_style_transitions_from_zero_to_delta() {
        let mut s = SortSettle {
            index: 2,
            from: Point::new(12.0, 40.0),
            delta: Point::new(-12.0, 64.0),
            rect: Rect::new(0.0, 0.0, 300.0, 44.0),
            stage: SortSettleStage::Armed,
            generation: SortSettleGeneration(1),
        };
        let initial = sort_settle_overlay_style(s, Duration::from_millis(200));
        assert!(initial.contains("transform: translate(0px, 0px);"));
        assert!(initial.contains("transition: transform 200ms cubic-bezier(0.22, 1, 0.36, 1);"));

        s.stage = SortSettleStage::Playing;
        let playing = sort_settle_overlay_style(s, Duration::from_millis(200));
        assert!(playing.contains("transform: translate(-12px, 64px);"));
    }
}
