#![doc = include_str!("../../docs/api/core.md")]

pub(crate) mod access;
pub mod activation;
pub mod collision;
pub mod components;
pub mod effects;
pub mod hooks;
pub mod machine;
pub mod model;
pub mod modifiers;
pub mod monitor;
pub(crate) mod platform;
pub mod registry;
mod session;
pub mod state;
pub mod strings;
pub mod types;
pub mod viewport;
pub mod world;

pub use activation::{ActivationConstraint, ActivationPolicy};
pub use collision::{
    rank_collisions, Collision, CollisionDetector, CollisionRequest, CollisionStrategy,
    HoverRetention, ReleasePolicy, ZoneCandidate,
};
pub use components::{
    use_draggable_attrs, use_drop_zone_attrs, use_parent_zone, BridgeDropZone,
    BridgeParentZoneBoundary, DndProvider, DragHandle, DragOverlay, Draggable, DraggableAttrs,
    DraggableOptions, DropZone, DropZoneAttrs, DropZoneOptions, NoDrag, ParentZone, SettleConfig,
    SettleSlot,
};
pub use effects::{DropEffects, DropQuery};
pub use hooks::{
    client_point, element_point, try_use_dnd, try_use_rect_refresh, try_use_zone_registry,
    use_bridge_world, use_dnd, use_dnd_provider, use_rect_refresh, use_zone_id, use_zone_registry,
    BridgeGeometry, BridgeWorld,
};
pub use machine::{
    transition, transition_with, GestureEffect, GestureEvent, GesturePhase, Promotion,
};
pub use model::{
    apply_clone_or_move, apply_list_clone_or_move, try_apply_clone_or_move,
    try_apply_list_clone_or_move, ApplyDropError, DndScope,
};
pub use modifiers::{apply_modifiers, DragModifier, ModifierCtx};
pub use monitor::{use_dnd_monitor, CancelReason, DndEvent, DragSnapshot, DropReceipt};
pub use registry::{RectRefresh, ZoneRecord, ZoneRegistration, ZoneRegistry};
pub use session::DragCompletion;
pub use state::{DndContext, DragStart, DragState};
pub use strings::{use_dnd_strings, DndStrings};
pub use types::{
    edge_of, effective_effect, Axis, Direction, DndPayload, DragId, DragMode, DragSessionId,
    DropEffect, DropOutcome, Easing, Edge, EdgeSet, ElementTag, GlobalPoint, Point, PointerId,
    PointerKind, Rect, ScaleFactor, SettleGeneration, Size, Step, TouchSense, ZoneId,
};
pub use viewport::{
    screen_delta_to_world, screen_to_world, world_delta_to_screen, world_to_screen, CanvasViewport,
};
pub use world::{
    use_dnd_model, use_dnd_world, use_joined_window, DndWorld, FocusStamp, GlobalDrop,
    JoinedWindow, WindowGeometry, WindowKey, WindowRecord, ZoneLocation,
};
