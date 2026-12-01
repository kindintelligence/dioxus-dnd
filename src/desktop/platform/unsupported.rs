//! Fallback policy for desktop targets without a host bridge; stays per-window.

use dioxus::prelude::*;

use crate::core::{DndContext, JoinedWindow};

use super::GlobalCapability;

pub(super) fn use_global_capability() -> Signal<GlobalCapability> {
    use_signal(|| GlobalCapability::Unavailable)
}

pub(super) fn use_pointer_legs<T: Clone + PartialEq + 'static>(
    _joined: JoinedWindow<T>,
    _ctx: DndContext<T>,
    _capability: Signal<GlobalCapability>,
) {
}
