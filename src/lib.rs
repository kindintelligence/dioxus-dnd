#![doc = include_str!("../README.md")]

pub mod core;

pub mod a11y;
pub mod animate;
pub mod autoscroll;
pub mod canvas;
pub mod debug;
#[cfg(feature = "desktop")]
pub mod desktop;
pub mod dragout;
pub mod external;
pub mod files;
pub mod grid;
mod indexed;
pub mod multiselect;
pub mod sortable;
mod sortable_kernel;
pub mod test;
pub mod tree;

/// One-stop import: `use dioxus_dnd::prelude::*;`
///
/// Only the names a typical app writes. Lower-level helpers (geometry and
/// viewport maths, the gesture machine, collision internals, multi-window
/// plumbing) stay public at their module paths, such as
/// `dioxus_dnd::core::transition` or `dioxus_dnd::grid::cell_of`.
pub mod prelude {
    pub use crate::a11y::{LiveRegion, ReorderButtons};
    pub use crate::animate::FlipItem;
    pub use crate::autoscroll::{AutoScroll, AutoScrollTrigger, ScrollAxis, ScrollSpeed};
    pub use crate::bridge_drop_zone;
    pub use crate::canvas::{
        canvas_keyboard_pointer, canvas_position, canvas_to_client, canvas_world_position,
        client_to_canvas, Bounds, CanvasDrop, CanvasDropZone, CanvasKeyboardPlacement,
        CanvasPlacement, SnapGrid,
    };
    pub use crate::core::{
        apply_clone_or_move, apply_list_clone_or_move, try_apply_clone_or_move,
        try_apply_list_clone_or_move, try_use_dnd, try_use_rect_refresh, try_use_zone_registry,
        use_bridge_world, use_dnd, use_dnd_model, use_dnd_monitor, use_dnd_provider,
        use_dnd_strings, use_dnd_world, use_draggable_attrs, use_drop_zone_attrs, use_rect_refresh,
        use_zone_id, use_zone_registry, ActivationConstraint, ActivationPolicy, ApplyDropError,
        Axis, BridgeDropZone, BridgeWorld, CancelReason, CanvasViewport, CollisionDetector,
        CollisionStrategy, Direction, DndContext, DndEvent, DndPayload, DndProvider, DndScope,
        DndStrings, DndWorld, DragCompletion, DragHandle, DragId, DragMode, DragModifier,
        DragOverlay, DragSessionId, DragSnapshot, DragStart, DragState, Draggable, DraggableAttrs,
        DraggableOptions, DropEffect, DropEffects, DropOutcome, DropQuery, DropReceipt, DropZone,
        DropZoneAttrs, DropZoneOptions, Easing, Edge, EdgeSet, ElementTag, GlobalDrop,
        HoverRetention, ModifierCtx, NoDrag, ParentZone, Point, PointerKind, Rect, RectRefresh,
        ReleasePolicy, SettleConfig, SettleSlot, Size, TouchSense, WindowKey, ZoneId, ZoneRecord,
        ZoneRegistration, ZoneRegistry,
    };
    pub use crate::debug::DndDebugOverlay;
    #[cfg(feature = "desktop")]
    pub use crate::desktop::MultiWindowProvider;
    #[cfg(feature = "serde")]
    pub use crate::dragout::TypedDragSource;
    pub use crate::dragout::{ExternalDragSource, OutboundContent, OutboundEntry};
    pub use crate::external::{classify, ExternalDrop, ExternalDropZone, ExternalPayload};
    #[cfg(feature = "serde")]
    pub use crate::external::{TypedDrop, TypedDropZone, TypedPayloadError};
    pub use crate::files::{FileDrop, FileDropOrigin, FileDropZone, FileFilter, FileRejection};
    pub use crate::grid::SortableGrid;
    pub use crate::multiselect::{
        use_selection, use_selection_from_signal, KeyboardSelection, RangeMode,
        RangeSelectionOutcome, SelectableDraggable, Selection, SelectionCount, SelectionOrder,
    };
    pub use crate::sortable::{
        apply_group_reorder, apply_group_reorder_by, apply_reorder, apply_reorder_by, apply_sort,
        apply_swap, try_use_sortable_dnd, use_sortable_dnd, DragHandleMode, DropPlacement,
        Placement, ReorderEvent, ReorderMode, ReorderOutcome, SortEvent, SortStrategy,
        SortTargeting, SortableCollection, SortableGroup, SortableGroupId, SortableHandle,
        SortableItem, SortableKey, SortableList, SortableLiveRegion, SortableOverlay,
        SortablePayload, SortableProvider, SourcePreview,
    };
    pub use crate::tree::{
        apply_tree_drop, would_create_cycle, DropIntent, NodeId, TreeDropEvent, TreeDropOutcome,
        TreeNodeTarget,
    };
}
