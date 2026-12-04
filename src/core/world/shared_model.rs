//! The app model several windows share: state allocated in a world's storage,
//! so it lives exactly as long as the world rather than any one window.
//!
//! The one way in is [`use_dnd_model`], which takes the world it lives in.
//! Taking it as an argument is what keeps the order right: the model cannot
//! be made before its world exists. State for one component belongs in
//! Dioxus's `use_context_provider` instead, and state that comes and goes
//! while the world lives (a tray per window) in a [`DndScope`] you drop
//! yourself.
//!
//! [`DndScope`]: crate::core::DndScope

use dioxus::prelude::*;

use super::DndWorld;

/// Create a model in `world`'s storage once, provide it in context, and
/// return it.
///
/// A model shared by several windows needs a lifetime no single window has,
/// so this one lives exactly as long as `world`: while the component that
/// called [`use_dnd_world`](super::use_dnd_world) is mounted, or while any
/// window joined to the world, or built with [`DndWorld::vdom`], is open.
/// Seed those windows with `world.vdom(root).with_root_context(model.clone())`;
/// they keep using it whichever window closes first, and it is freed with the
/// world. Signals copied out of the model share that lifetime.
///
/// Call it once, in the component that called `use_dnd_world`. A model made
/// here by a component that remounts is kept until the world is freed, one
/// per mount: give state that comes and goes its own
/// [`DndScope`](crate::core::DndScope) instead.
///
/// Signals and stores must be allocated synchronously inside `init`: wrapping
/// a pre-existing handle does not reparent it.
///
/// # Allocation boundary
///
/// The following compiles, but `cards` is **not** owned by the world: it was
/// already owned by the component before `use_dnd_model` ran, so it still
/// dies with that component.
///
/// ```no_run
/// use dioxus::prelude::*;
/// use dioxus_dnd::prelude::*;
///
/// #[derive(Clone, PartialEq)]
/// struct Card;
///
/// #[derive(Clone, Copy)]
/// struct Model {
///     cards: Signal<Vec<String>>,
/// }
///
/// fn app() -> Element {
///     let world = use_dnd_world::<Card>();
///     let cards = use_signal(Vec::<String>::new);
///     let _model = use_dnd_model(world, || Model { cards }); // not reparented
///     rsx! {}
/// }
/// ```
///
/// Allocate the signal inside the initializer instead:
///
/// ```
/// use dioxus::prelude::*;
/// use dioxus_dnd::prelude::*;
///
/// #[derive(Clone, PartialEq)]
/// struct Card;
///
/// #[derive(Clone, Copy)]
/// struct Model {
///     cards: Signal<Vec<String>>,
/// }
///
/// fn app() -> Element {
///     let world = use_dnd_world::<Card>();
///     let model = use_dnd_model(world, || Model {
///         cards: Signal::new(Vec::new()),
///     });
///     rsx! { "{model.cards.read().len()} cards" }
/// }
/// ```
///
/// # Panics
/// When `world` was already freed (its creator unmounted and no window still
/// holds it). The message names this call's location and the fix.
#[track_caller]
pub fn use_dnd_model<T: Clone + 'static, M: Clone + 'static>(
    world: DndWorld<T>,
    init: impl FnOnce() -> M,
) -> M {
    let called_at = std::panic::Location::caller();
    use_hook(move || {
        let Some(storage) = world.storage().and_then(|storage| storage.upgrade()) else {
            let ty = std::any::type_name::<T>();
            panic!(
                "dioxus-dnd: `use_dnd_model` at {called_at} was given a `DndWorld<{ty}>` that \
                 was already freed: the component that called `use_dnd_world` has unmounted and \
                 no window still holds the world. Fix: call `use_dnd_model` in the component \
                 that called `use_dnd_world`, and open windows with `world.vdom(..)` so each \
                 keeps the world alive."
            );
        };
        provide_context(storage.with(init))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::use_dnd_world;
    use crate::test::harness::{expect_panic, silenced, TestDom};
    use dioxus::core::NoOpMutations;
    use dioxus::signals::SyncSignal;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Clone, Copy, PartialEq)]
    struct SignalModel {
        value: Signal<i32>,
    }

    #[derive(Store, Clone, PartialEq)]
    struct StoreState {
        value: i32,
    }

    #[derive(Clone, Copy, PartialEq)]
    struct StoreModel {
        state: Store<StoreState>,
    }

    #[derive(Clone, Copy, PartialEq)]
    struct SyncModel {
        value: SyncSignal<i32>,
    }

    /// The model a creator window made, and the world it made it in.
    type ModelSlot<M> = Rc<RefCell<Option<(M, DndWorld<u8>)>>>;

    #[derive(Default)]
    struct SurvivorProbe {
        renders: Cell<usize>,
        value: Cell<i32>,
    }

    impl SurvivorProbe {
        fn saw(&self, value: i32) {
            self.value.set(value);
            self.renders.set(self.renders.get() + 1);
        }
    }

    fn signal_model_creator() -> Element {
        let slot = use_context::<ModelSlot<SignalModel>>();
        let world = use_dnd_world::<u8>();
        let model = use_dnd_model(world, || SignalModel {
            value: Signal::new(0),
        });
        *slot.borrow_mut() = Some((model, world));
        rsx! {}
    }

    fn signal_model_survivor() -> Element {
        let model = use_context::<SignalModel>();
        let value = *model.value.read();
        use_context::<Rc<SurvivorProbe>>().saw(value);
        rsx! { "{value}" }
    }

    fn store_model_creator() -> Element {
        let slot = use_context::<ModelSlot<StoreModel>>();
        let world = use_dnd_world::<u8>();
        let model = use_dnd_model(world, || StoreModel {
            state: Store::new(StoreState { value: 0 }),
        });
        *slot.borrow_mut() = Some((model, world));
        rsx! {}
    }

    fn store_model_survivor() -> Element {
        let model = use_context::<StoreModel>();
        let value = *model.state.value().read();
        use_context::<Rc<SurvivorProbe>>().saw(value);
        rsx! { "{value}" }
    }

    fn sync_model_creator() -> Element {
        let slot = use_context::<ModelSlot<SyncModel>>();
        let world = use_dnd_world::<u8>();
        let model = use_dnd_model(world, || SyncModel {
            value: SyncSignal::new_maybe_sync(21),
        });
        *slot.borrow_mut() = Some((model, world));
        rsx! {}
    }

    fn bare_window() -> Element {
        rsx! {}
    }

    /// Render `creator` once and take the model and world it published.
    fn created<M: 'static>(creator: fn() -> Element) -> (TestDom, M, DndWorld<u8>) {
        let slot = ModelSlot::<M>::default();
        let mut dom = TestDom::new(creator).with_root_context(slot.clone());
        dom.rebuild_in_place();
        let (model, world) = slot
            .borrow_mut()
            .take()
            .expect("creator provided its model");
        (dom, model, world)
    }

    #[test]
    fn model_survives_its_creator_window() {
        let (creator, model, world) = created::<SignalModel>(signal_model_creator);
        let probe = Rc::new(SurvivorProbe::default());
        let mut survivor = TestDom::from(world.vdom(signal_model_survivor))
            .with_root_context(model)
            .with_root_context(probe.clone());
        survivor.rebuild_in_place();
        let renders_before_close = probe.renders.get();

        drop(creator);
        let mut value = model.value;
        survivor.in_runtime(|| value.set(7));
        survivor.render_immediate(&mut NoOpMutations);

        assert_eq!(probe.value.get(), 7);
        assert!(probe.renders.get() > renders_before_close);

        drop(survivor);
        assert!(value.try_peek().is_err(), "the last window freed the model");
    }

    #[test]
    fn model_sync_storage_lives_while_its_world_does() {
        let (creator, model, world) = created::<SyncModel>(sync_model_creator);
        let mut sibling = TestDom::from(world.vdom(bare_window)).with_root_context(model);
        sibling.rebuild_in_place();

        drop(creator);
        assert_eq!(*model.value.peek(), 21);
        let mut value = model.value;
        value.set(22);
        assert_eq!(*model.value.peek(), 22);

        drop(sibling);
        assert!(value.try_peek().is_err(), "the last window freed the model");
    }

    #[test]
    fn store_model_keeps_its_sync_subscription_storage_after_creator_close() {
        let (creator, model, world) = created::<StoreModel>(store_model_creator);
        let probe = Rc::new(SurvivorProbe::default());
        let mut survivor = TestDom::from(world.vdom(store_model_survivor))
            .with_root_context(model)
            .with_root_context(probe.clone());
        survivor.rebuild_in_place();
        let renders_before_close = probe.renders.get();

        drop(creator);
        survivor.in_runtime(|| model.state.value().set(11));
        survivor.render_immediate(&mut NoOpMutations);

        assert_eq!(probe.value.get(), 11);
        assert!(probe.renders.get() > renders_before_close);
    }

    fn model_in_a_seeded_world() -> Element {
        let world = use_context::<DndWorld<u8>>();
        let _model = use_dnd_model(world, || Signal::new(0u8));
        rsx! {}
    }

    #[test]
    fn a_model_for_a_world_that_was_already_freed_is_an_actionable_error() {
        let (creator, _model, world) = created::<SignalModel>(signal_model_creator);
        drop(creator); // the world's last holder: no window was built from it

        crate::test::capture_render_panics();
        // A bare dom, not `world.vdom`: it holds the freed world's handle only.
        let mut stale = VirtualDom::new(model_in_a_seeded_world).with_root_context(world);
        silenced(|| stale.rebuild_in_place());
        let report = expect_panic(|| crate::test::assert_rendered_cleanly(&stale));
        // The test failure quotes the panic: where, what went wrong, and the fix.
        assert!(
            report.contains(&format!("`use_dnd_model` at {}:", file!()))
                && report.contains("was given a `DndWorld<u8>` that was already freed")
                && report.contains("Fix: call `use_dnd_model` in the component"),
            "{report}"
        );
    }
}
