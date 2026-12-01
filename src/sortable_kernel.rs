//! Stable-ID sortable primitives built on the shared drag-and-drop core.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::{BuildHasher, Hash};
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;

use crate::core::components::FlatDropZone;
use crate::core::{
    ActivationPolicy, Axis, Direction, DndProvider, DragMode, Draggable, DropOutcome, DropQuery,
    DropZone, Edge, EdgeSet, Point, Rect, ReleasePolicy, TouchSense, ZoneId,
};

const AUTO_GROUP_BASE: u64 = 1 << 32;
static NEXT_GROUP: AtomicU64 = AtomicU64::new(AUTO_GROUP_BASE);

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
        if value < AUTO_GROUP_BASE {
            Some(Self(value))
        } else {
            None
        }
    }

    #[must_use]
    pub fn auto() -> Self {
        let mut current = NEXT_GROUP.load(Ordering::Relaxed);
        loop {
            let next = current
                .checked_add(1)
                .expect("automatic sortable group id space exhausted");
            match NEXT_GROUP.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(value) => return Self(value),
                Err(value) => current = value,
            }
        }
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
}

impl<K> SortablePayload<K> {
    #[must_use]
    pub const fn new(group: SortableGroupId, item: K, position: usize) -> Self {
        Self {
            group,
            item,
            position,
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
    let mut projected = items.to_vec();
    if !apply_reorder_with(&mut projected, &event, |item, key| item == key).is_applied() {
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

#[derive(Clone)]
struct GroupContext<K: 'static> {
    id: SortableGroupId,
    zone: ZoneId,
    strategy: Memo<SortStrategy>,
    activation: Memo<Option<ActivationPolicy>>,
    accepts: Callback<SortablePayload<K>, bool>,
    on_reorder: Callback<ReorderEvent<K>>,
}

/// Shared provider for one or more sortable groups. Place sibling groups
/// under the same provider to enable cross-group moves.
#[component]
pub fn SortableProvider<K: Clone + PartialEq + 'static>(
    #[props(default)] phantom: std::marker::PhantomData<K>,
    /// Layout direction: `Direction::Rtl` mirrors keyboard navigation and
    /// spatial zone ordering to follow the visual right-to-left flow.
    #[props(default)]
    dir: Direction,
    /// Collision detector, recovery radius, and sticky-hover behavior for
    /// this provider's zones.
    #[props(default)]
    release: ReleasePolicy<SortablePayload<K>>,
    children: Element,
) -> Element {
    let _ = phantom;
    rsx! {
        DndProvider::<SortablePayload<K>> { dir, release, {children} }
    }
}

/// Provide one stable-ID sortable group and a layout boundary for its
/// [`SortableItem`] children.
#[component]
pub fn SortableGroup<K: Clone + PartialEq + 'static>(
    on_reorder: EventHandler<ReorderEvent<K>>,
    #[props(default)] id: Option<SortableGroupId>,
    #[props(default)] label: Option<String>,
    #[props(default)] strategy: SortStrategy,
    #[props(default)] activation: Option<ActivationPolicy>,
    /// Optional filter gating drops onto this group and all of its [`SortableItem`] children
    /// (for example, WIP limits or category rules).
    #[props(default)]
    accepts: Option<Callback<SortablePayload<K>, bool>>,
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
                on_reorder,
                attributes: attributes.clone(),
                {children.clone()}
            }
        }
    }
}

#[component]
fn SortableGroupInstance<K: Clone + PartialEq + 'static>(
    group_id: SortableGroupId,
    label: Option<String>,
    strategy: SortStrategy,
    activation: Option<ActivationPolicy>,
    accepts: Option<Callback<SortablePayload<K>, bool>>,
    on_reorder: EventHandler<ReorderEvent<K>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let zone = use_hook(ZoneId::auto);
    let strategy_state = use_memo(use_reactive!(|strategy| strategy));
    let activation_state = use_memo(use_reactive!(|activation| activation));
    let accepts_state = use_memo(use_reactive!(|accepts| accepts));
    let group_accepts = use_callback(move |payload: SortablePayload<K>| {
        let cb = *accepts_state.read();
        cb.is_none_or(|cb| cb.call(payload))
    });
    let reorder = use_callback(move |event| on_reorder.call(event));
    use_context_provider(|| GroupContext {
        id: group_id,
        zone,
        strategy: strategy_state,
        activation: activation_state,
        accepts: group_accepts,
        on_reorder: reorder,
    });

    let accepts_query =
        use_callback(move |query: DropQuery<SortablePayload<K>>| group_accepts.call(query.payload));

    let mut attributes = attributes;
    crate::core::components::protect_attributes(&mut attributes, &["data-sortable-group"]);

    rsx! {
        FlatDropZone::<SortablePayload<K>> {
            zone_id: zone,
            label,
            accepts_query: Some(accepts_query),
            on_drop: move |outcome: DropOutcome<SortablePayload<K>>| {
                let active = outcome.payload;
                reorder.call(ReorderEvent::new(
                    active.item,
                    active.group,
                    group_id,
                    DropPlacement::Append,
                ));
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
pub fn SortableCollection<K: Clone + Eq + Hash + 'static>(
    items: Vec<K>,
    render: Callback<K, Element>,
    /// Stable, unique Dioxus key for each semantic item id.
    item_key: Callback<K, String>,
    on_reorder: EventHandler<ReorderEvent<K>>,
    #[props(default)] id: Option<SortableGroupId>,
    #[props(default)] label: Option<String>,
    #[props(default)] strategy: SortStrategy,
    #[props(default)] activation: Option<ActivationPolicy>,
    #[props(default)] accepts: Option<Callback<SortablePayload<K>, bool>>,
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
            on_reorder,
            attributes,
            for (position, (item, render_key)) in items.into_iter().zip(render_keys).enumerate() {
                SortableItem::<K> {
                    key: "{render_key}",
                    id: item.clone(),
                    position,
                    {render.call(item)}
                }
            }
        }
    }
}

/// One stable-ID sortable item. Use inside [`SortableGroup`] for custom
/// layouts, or let [`SortableCollection`] create them automatically.
#[component]
pub fn SortableItem<K: Clone + PartialEq + 'static>(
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
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let group = use_context::<GroupContext<K>>();
    let payload = SortablePayload::new(group.id, id.clone(), position);
    let target = id.clone();
    let accepts_target = id.clone();
    let strategy = *group.strategy.read();
    let activation = group.activation.read().clone().unwrap_or_default();
    let accepts_query = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        if !group.accepts.call(query.payload.clone()) {
            return false;
        }
        query.mode.is_pointer()
            || query.payload.group != group.id
            || query.payload.item != accepts_target
    });

    let mut attributes = attributes;
    crate::core::components::protect_attributes(&mut attributes, &["data-sortable-item"]);

    rsx! {
        div {
            "data-sortable-item": "true",
            ..attributes,
            DropZone::<SortablePayload<K>> {
                label: label.clone(),
                edge: strategy.edges(),
                accepts_query: Some(accepts_query),
                on_drop: move |outcome: DropOutcome<SortablePayload<K>>| {
                    let active = outcome.payload;
                    if active.group == group.id && active.item == target {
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
                    group.on_reorder.call(ReorderEvent::new(
                        active.item,
                        active.group,
                        group.id,
                        DropPlacement::from_item(target.clone(), placement),
                    ));
                },
                Draggable::<SortablePayload<K>> {
                    payload,
                    zone: group.zone,
                    disabled,
                    label,
                    activation,
                    touch,
                    {children}
                }
            }
        }
    }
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
        assert!(automatic.get() >= AUTO_GROUP_BASE);
        assert_eq!(SortableGroupId::try_new(1), Some(explicit));
        assert_eq!(SortableGroupId::try_new(AUTO_GROUP_BASE), None);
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
}
