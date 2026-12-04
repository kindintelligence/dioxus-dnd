//! Stable-ID sortable primitives built on the shared drag-and-drop core.

mod components;
pub(crate) mod keys;
mod ops;
pub(crate) use ops::{plan_single_move, SingleMove};
mod preview;
pub(crate) mod slots;
mod types;

#[cfg(test)]
mod tests;

/// Semantic alias for the general core drag handle in sortable UIs.
pub use crate::core::DragHandle as SortableHandle;
pub use components::{
    try_use_sortable_dnd, use_sortable_dnd, SortableCollection, SortableGroup, SortableItem,
    SortableLiveRegion, SortableOverlay, SortableProvider,
};
pub use ops::{
    apply_group_reorder, apply_group_reorder_by, apply_multi_group_reorder,
    apply_multi_group_reorder_by, apply_multi_reorder, apply_multi_reorder_by, apply_reorder,
    apply_reorder_by, project_layout,
};
pub use types::{
    DropPlacement, ItemTransform, Placement, ReorderEvent, ReorderOutcome, SortStrategy,
    SortTargeting, SortableGroupId, SortableKey, SortablePayload, SourcePreview,
};
