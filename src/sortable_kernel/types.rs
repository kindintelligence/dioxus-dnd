//! The sortable vocabulary: the public data types (`SortableKey`,
//! `SortablePayload`, `ReorderEvent`, `DropPlacement`, `SortStrategy`,
//! `SortTargeting`, `SourcePreview`, `ReorderOutcome`) and the small
//! private records the components share. Plain data only: no hooks, no
//! signals, no behaviour beyond constructors and accessors.

use std::hash::Hash;
use std::sync::atomic::AtomicU64;

use crate::core::types::{define_auto_id, AUTO_ID_BASE};
use crate::core::{Axis, DragMode, Edge, EdgeSet, Point, SettleGeneration, ZoneId};

use super::ops::batch;
use super::preview::LivePreviewOffset;

static NEXT_GROUP: AtomicU64 = AtomicU64::new(AUTO_ID_BASE);

/// Marker trait for stable item identifiers in [`SortableProvider`](super::SortableProvider),
/// [`SortableGroup`](super::SortableGroup), [`SortableCollection`](super::SortableCollection),
/// and [`SortableItem`](super::SortableItem).
///
/// Blanket-implemented for every `K: Clone + Eq + Hash + 'static`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as a `dioxus-dnd` sortable key",
    label = "sortable keys must implement `Clone + Eq + Hash + 'static`",
    note = "derive `#[derive(Clone, PartialEq, Eq, Hash)]` on `{Self}` (or use an integer / `String` id)"
)]
pub trait SortableKey: Clone + Eq + Hash + 'static {}

impl<K: Clone + Eq + Hash + 'static> SortableKey for K {}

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

/// Equal when both name the same item in the same group.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SortablePayload<K> {
    pub group: SortableGroupId,
    pub item: K,
    /// Item position at pickup time.
    pub position: usize,
    /// Selected item keys dragged together as a batch (empty for single-item drags).
    pub selected: Vec<K>,
}

impl<K: PartialEq> PartialEq for SortablePayload<K> {
    fn eq(&self, other: &Self) -> bool {
        self.group == other.group && self.item == other.item
    }
}

impl<K: Eq> Eq for SortablePayload<K> {}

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
    pub fn count(&self) -> usize
    where
        K: PartialEq,
    {
        batch(&self.item, &self.selected).len()
    }

    /// Items carried by this drag: the distinct `selected` keys when there
    /// are two or more, otherwise `[item]`.
    #[must_use]
    pub fn dragged_items(&self) -> Vec<K>
    where
        K: Clone + PartialEq,
    {
        batch(&self.item, &self.selected)
            .into_iter()
            .cloned()
            .collect()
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
    pub(super) const fn edges(self) -> Option<EdgeSet> {
        match self {
            Self::LinearVertical => Some(EdgeSet::Vertical),
            Self::LinearHorizontal | Self::GridInsert => Some(EdgeSet::Horizontal),
            Self::GridSwap => None,
        }
    }

    #[must_use]
    pub(super) const fn placement(self, edge: Option<Edge>) -> Placement {
        if matches!(self, Self::GridSwap) {
            return Placement::On;
        }
        match edge {
            Some(Edge::Top | Edge::Left) => Placement::Before,
            Some(Edge::Bottom | Edge::Right) | None => Placement::After,
        }
    }
}

/// How the pointer picks where a drag lands inside a [`SortableGroup`](super::SortableGroup).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum SortTargeting {
    /// Before or after the hovered item, by whichever of its edges is nearer
    /// the pointer.
    #[default]
    Edge,
    /// The dragged item takes the slot under the pointer. Linear strategies
    /// adopt a slot once the pointer crosses its midpoint in the direction it
    /// is travelling; grid strategies take the hovered cell. Slots are the
    /// item positions measured at pickup, so a live preview never moves the
    /// target out from under the pointer. Items under the target carry
    /// `data-drop-target="true"`, a release outside the slots commits
    /// nothing, and keyboard drags step between items only. Applies to drags
    /// within the group; drags from another group use [`Self::Edge`].
    Slot,
}

/// What the dragged item itself shows while a pointer drag is inside its
/// own group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum SourcePreview {
    /// Stays in its slot; style it with `[data-dragging]`.
    #[default]
    Stay,
    /// Turns invisible in its slot (`opacity: 0`) while a
    /// [`SortableOverlay`](super::SortableOverlay) floats at the pointer.
    Hide,
    /// Rides along with the pointer, raised above its siblings and kept
    /// inside the group's slots: along the axis for linear strategies, freely
    /// for grids.
    Follow,
    /// Glides into the slot it would land in, raised above its siblings.
    /// Turns on `live_preview`, which opens that slot.
    Slot,
}

#[must_use]
pub(super) fn item_drop_placement(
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

    /// Items this event moves: the distinct `selected` keys when there are
    /// two or more, otherwise `[active]`.
    #[must_use]
    pub fn moved_items(&self) -> Vec<K>
    where
        K: Clone + PartialEq,
    {
        batch(&self.active, &self.selected)
            .into_iter()
            .cloned()
            .collect()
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

/// Outcome of applying a [`ReorderEvent`] to a local collection via
/// [`apply_reorder`](super::apply_reorder).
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Revision(u64);

impl Revision {
    pub(super) fn bump(&mut self) {
        self.0 = self.0.wrapping_add(1);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MountedItem {
    pub(super) position: usize,
    pub(super) zone: ZoneId,
}

#[derive(Debug, Clone)]
pub(super) struct OrderedItem<K> {
    pub(super) key: K,
    pub(super) position: usize,
    pub(super) zone: ZoneId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ItemSlot<K> {
    pub(super) key: K,
    pub(super) position: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DropTargetRecord {
    pub(super) generation: SettleGeneration,
    pub(super) group: SortableGroupId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ItemSettleState {
    pub(super) auto_settling: bool,
    pub(super) primary_settle_token: Option<SettleGeneration>,
}

impl ItemSettleState {
    pub(super) const IDLE: Self = Self {
        auto_settling: false,
        primary_settle_token: None,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SettleVisibility {
    Unchanged,
    Hidden,
    Inherit,
}

impl SettleVisibility {
    pub(super) const fn css_decl(self) -> Option<&'static str> {
        match self {
            Self::Unchanged => None,
            Self::Hidden => Some(" visibility: hidden;"),
            Self::Inherit => Some(" visibility: inherit;"),
        }
    }

    pub(super) const fn overrides_visibility(self) -> bool {
        !matches!(self, Self::Unchanged)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum LivePreviewStyle {
    Unchanged,
    Active(LivePreviewOffset),
    Reset,
}

impl LivePreviewStyle {
    pub(super) const fn is_active(self) -> bool {
        matches!(self, Self::Active(_))
    }

    pub(super) const fn overrides_motion(self) -> bool {
        !matches!(self, Self::Unchanged)
    }
}
