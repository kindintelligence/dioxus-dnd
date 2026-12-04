//! The app model several windows share, made with its world so it lives
//! exactly as long as the world.

use dioxus::prelude::*;

use super::DndWorld;

/// Create a [`DndWorld<T>`] and a model in its storage, provide both in
/// context, and return them.
///
/// The model lives exactly as long as the world, whichever window closes
/// first; seed other windows with `world.vdom(root).with_root_context(model)`.
/// Signals and stores must be allocated inside `init`: a handle made before
/// it is not reparented.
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
///     let (_world, model) = use_dnd_world_with::<Card, _>(|| Model {
///         cards: Signal::new(Vec::new()),
///     });
///     rsx! { "{model.cards.read().len()} cards" }
/// }
/// ```
pub fn use_dnd_world_with<T: Clone + 'static, M: Clone + 'static>(
    init: impl FnOnce() -> M,
) -> (DndWorld<T>, M) {
    use_hook(|| {
        let world = provide_context(DndWorld::<T>::new());
        let storage = world
            .storage()
            .and_then(|storage| storage.upgrade())
            .expect("a world just created holds its storage");
        (world, provide_context(storage.with(init)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::harness::TestDom;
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

    fn creator<M: Clone + 'static>(init: fn() -> M) {
        let slot = use_context::<ModelSlot<M>>();
        let (world, model) = use_dnd_world_with::<u8, _>(init);
        *slot.borrow_mut() = Some((model, world));
    }

    fn signal_model_creator() -> Element {
        creator(|| SignalModel {
            value: Signal::new(0),
        });
        rsx! {}
    }

    fn signal_model_survivor() -> Element {
        let model = use_context::<SignalModel>();
        let value = *model.value.read();
        use_context::<Rc<SurvivorProbe>>().saw(value);
        rsx! { "{value}" }
    }

    fn store_model_creator() -> Element {
        creator(|| StoreModel {
            state: Store::new(StoreState { value: 0 }),
        });
        rsx! {}
    }

    fn store_model_survivor() -> Element {
        let model = use_context::<StoreModel>();
        let value = *model.state.value().read();
        use_context::<Rc<SurvivorProbe>>().saw(value);
        rsx! { "{value}" }
    }

    fn sync_model_creator() -> Element {
        creator(|| SyncModel {
            value: SyncSignal::new_maybe_sync(21),
        });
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
}
