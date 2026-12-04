//! Multi-window drag worlds: one process-lived [`DndWorld`] shared across
//! independent desktop `VirtualDom` windows on the main thread.

use dioxus::prelude::*;

mod drag;
mod geometry;
mod host;
mod joined;
mod settle;
mod state;

#[cfg(all(feature = "desktop", test))]
pub(crate) use drag::WorldDragGeneration;
#[cfg(feature = "desktop")]
pub(crate) use drag::WorldDragToken;
pub use geometry::{FocusStamp, WindowGeometry, WindowKey};
pub use host::GlobalDrop;
pub use joined::JoinedWindow;
pub(crate) use joined::{OverlayPhase, OverlayScaling, WorldHit, WorldMembership};
pub use state::{DndWorld, WindowRecord, ZoneLocation};

/// Create a process-lived [`DndWorld<T>`] and provide it in context.
/// Call once in any window and seed siblings with [`DndWorld::vdom`].
pub fn use_dnd_world<T: Clone + 'static>() -> DndWorld<T> {
    use_hook(|| provide_context(DndWorld::<T>::new()))
}

/// Return the enclosing `DndProvider`'s world membership, if it joined one.
/// Call anywhere below `DndProvider`.
#[must_use]
pub fn use_joined_window<T: Clone + 'static>() -> Option<JoinedWindow<T>> {
    try_use_context::<WorldMembership<T>>().and_then(|m| m.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::harness::TestDom;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Clone, Default)]
    struct WorldSlot(Rc<RefCell<Option<DndWorld<String>>>>);

    fn world_creator() -> Element {
        let slot = use_context::<WorldSlot>();
        slot.0.replace(Some(use_dnd_world::<String>()));
        rsx! {}
    }

    fn seeded_sibling() -> Element {
        let slot = use_context::<WorldSlot>();
        slot.0.replace(Some(use_context::<DndWorld<String>>()));
        rsx! {}
    }

    #[test]
    fn vdom_seeds_the_world_root_context() {
        let created = WorldSlot::default();
        let mut creator = TestDom::new(world_creator).with_root_context(created.clone());
        creator.rebuild_in_place();
        let world = created.0.take().expect("creator published its world");

        drop(creator);
        let seen = WorldSlot::default();
        let mut sibling = TestDom::from(world.vdom(seeded_sibling)).with_root_context(seen.clone());
        sibling.rebuild_in_place();

        assert!(seen.0.take().is_some_and(|seen| seen == world));
    }
}
