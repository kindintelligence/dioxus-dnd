//! Multi-window drag worlds: one [`DndWorld`] shared across independent
//! desktop `VirtualDom` windows on the main thread.

use dioxus::prelude::*;

mod drag;
mod geometry;
mod host;
mod joined;
mod settle;
mod shared_model;
mod state;

#[cfg(all(feature = "desktop", test))]
pub(crate) use drag::WorldDragGeneration;
#[cfg(feature = "desktop")]
pub(crate) use drag::WorldDragToken;
pub use geometry::{FocusStamp, WindowGeometry, WindowKey};
pub use host::GlobalDrop;
pub use joined::JoinedWindow;
pub(crate) use joined::{OverlayPhase, OverlayScaling, WorldHit, WorldMembership};
pub use shared_model::use_dnd_world_with;
pub use state::{DndWorld, WindowRecord, ZoneLocation};

/// Create a [`DndWorld<T>`] and provide it in context.
/// Call once in any window and seed siblings with [`DndWorld::vdom`].
///
/// The world lives while the calling component, or any window joined to it or
/// built with [`DndWorld::vdom`], does, so windows may close in any order. For
/// state the windows share, use [`use_dnd_world_with`].
pub fn use_dnd_world<T: Clone + 'static>() -> DndWorld<T> {
    use_hook(|| provide_context(DndWorld::<T>::new()))
}

/// Return the enclosing `DndProvider`'s world membership, if it joined one.
/// Call anywhere below `DndProvider`.
#[must_use]
pub fn use_joined_window<T: Clone + 'static>() -> Option<JoinedWindow<T>> {
    try_use_context::<WorldMembership<T>>().and_then(|m| m.joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::core::components::DndProvider;
    use crate::core::types::GlobalPoint;
    use crate::test::harness::TestDom;
    use dioxus::core::NoOpMutations;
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

        let seen = WorldSlot::default();
        let mut sibling = TestDom::from(world.vdom(seeded_sibling)).with_root_context(seen.clone());
        drop(creator);
        sibling.rebuild_in_place();

        assert!(seen.0.take().is_some_and(|seen| seen == world));
    }

    /// Payload whose `Rc` strong count shows whether the world still holds it.
    #[derive(Clone)]
    struct Parcel(Rc<()>);

    impl PartialEq for Parcel {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    thread_local! {
        static SHOW_OWNER: RefCell<Option<Signal<bool>>> = const { RefCell::new(None) };
        static OWNED_WORLD: RefCell<Option<DndWorld<Parcel>>> = const { RefCell::new(None) };
    }

    fn toggled_owner_parent() -> Element {
        let show = use_signal(|| true);
        SHOW_OWNER.with_borrow_mut(|slot| *slot = Some(show));
        rsx! {
            if show() {
                WorldOwner {}
            }
        }
    }

    #[component]
    fn WorldOwner() -> Element {
        let world = use_dnd_world::<Parcel>();
        OWNED_WORLD.with_borrow_mut(|slot| *slot = Some(world));
        rsx! {
            DndProvider::<Parcel> { div {} }
        }
    }

    fn set_owner_shown(dom: &mut TestDom, shown: bool) {
        let mut show = SHOW_OWNER.with_borrow(|slot| slot.expect("parent mounted"));
        dom.in_runtime(|| show.set(shown));
        dom.render_immediate(&mut NoOpMutations);
    }

    fn owned_world() -> DndWorld<Parcel> {
        OWNED_WORLD
            .with_borrow_mut(Option::take)
            .expect("owner made a world")
    }

    #[test]
    fn world_is_freed_when_its_component_unmounts_and_remounting_starts_fresh() {
        let parcel = Parcel(Rc::new(()));
        let mut dom = TestDom::new(toggled_owner_parent);
        dom.rebuild_in_place();
        let first = owned_world();
        dom.in_runtime(|| {
            assert_eq!(first.windows().len(), 1, "the child provider joined");
            first.context().request_refocus(parcel.clone());
        });
        assert_eq!(Rc::strong_count(&parcel.0), 2, "the world holds the parcel");

        set_owner_shown(&mut dom, false);
        assert_eq!(
            Rc::strong_count(&parcel.0),
            1,
            "unmounting the owner freed the world's state"
        );

        set_owner_shown(&mut dom, true);
        let second = owned_world();
        assert!(second != first, "a remount creates a new world");
        dom.in_runtime(|| {
            assert_eq!(second.windows().len(), 1);
            assert!(
                !second.context().claim_refocus(&parcel),
                "and it starts empty"
            );
        });
    }

    fn sibling_window() -> Element {
        rsx! {}
    }

    fn freed_world() -> (TestDom, DndWorld<Parcel>) {
        let mut creator = TestDom::new(toggled_owner_parent);
        creator.rebuild_in_place();
        let world = owned_world();
        drop(creator);
        (TestDom::new(sibling_window), world)
    }

    #[test]
    fn a_freed_world_answers_like_an_idle_one() {
        use crate::core::state::DragStart;
        use crate::core::types::{DragMode, DropEffect, Point, ZoneId};

        let (mut dom, world) = freed_world();
        dom.rebuild_in_place();
        let key = WindowKey::new(1);
        let global = GlobalPoint::new(10.0, 10.0);
        dom.in_runtime(|| {
            assert!(world.windows().is_empty() && world.record(key).is_none());
            assert!(world.window_under(global).is_none() && world.resolve_global(global).is_none());
            let ctx = world.context();
            assert!(!ctx.dragging() && ctx.settling().is_none());
            assert!(ctx.settle_generation().is_none());
            assert!(ctx.payload().is_none());
            assert!(ctx.over().is_none() && ctx.source().is_none());
            assert_eq!(ctx.pointer(), Point::default());
            assert_eq!(ctx.grab(), Point::default());
            assert!(ctx.source_rect().is_none());
            assert_eq!(ctx.effect(), DropEffect::default());
            assert_eq!(ctx.mode(), DragMode::default());
            assert_eq!(ctx.pointer_kind(), DragMode::default().pointer_kind());
            assert!(ctx.snapshot().is_none());
            assert!(ctx.announcement().is_empty());
            assert!(ctx.drag_id().is_none() && !ctx.has_explicit_drag_id());
            assert!(ctx.drag_session_id().is_none());
            assert!(ctx.rejected_over().is_empty() && !ctx.is_rejected_over(ZoneId::new(1)));
            assert!(world.modifiers().is_empty() && world.over_location().is_none());
            assert!(world.rejected_locations().is_empty() && world.source_location().is_none());
            assert!(world.active_record().is_none() && world.global_pointer().is_none());
            assert!(world.drag_session().is_none() && world.origin_window().is_none());
            assert!(world.settling_in().is_none() && !world.finish_settle_from(key));
            assert_eq!(world.drop_at_global(global), GlobalDrop::Ignored);
            world.start_from(
                key,
                DragStart::new(Parcel(Rc::new(())), Point::new(5.0, 6.0)),
            );
            assert!(!ctx.dragging() && ctx.payload().is_none());
            world.begin_from(key);
            world.claim_settle(key);
            world.track_global(global);
            world.update_modifiers(Modifiers::SHIFT);
            world.set_bridging(true);
            world.refresh_all_rects();
            world.cancel_drag();
        });
    }

    #[test]
    fn a_window_for_a_freed_world_is_an_actionable_error() {
        let (_dom, world) = freed_world();
        let report = crate::test::harness::expect_panic(|| world.vdom(sibling_window));
        assert!(
            report.contains(&format!("`DndWorld::vdom` at {}:", file!()))
                && report.contains("was already freed")
                && report.contains("Fix: "),
            "{report}"
        );
    }

    #[test]
    fn a_window_built_with_vdom_keeps_the_world_until_it_closes() {
        let parcel = Parcel(Rc::new(()));
        let mut creator = TestDom::new(toggled_owner_parent);
        creator.rebuild_in_place();
        let world = owned_world();
        creator.in_runtime(|| world.context().request_refocus(parcel.clone()));
        let mut sibling = TestDom::from(world.vdom(sibling_window));
        sibling.rebuild_in_place();

        drop(creator);
        assert_eq!(
            Rc::strong_count(&parcel.0),
            2,
            "the sibling window still holds the world"
        );
        drop(sibling);
        assert_eq!(Rc::strong_count(&parcel.0), 1, "the last window freed it");
    }
}
