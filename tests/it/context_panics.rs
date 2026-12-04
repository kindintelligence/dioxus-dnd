//! Hooks and components used outside their provider panic with a message
//! that names the provider to add.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use super::harness::*;

// --- use_sortable_dnd reverse probe panic inside DndProvider ----------------

#[test]
fn use_sortable_dnd_reverse_probe_panics_mentioning_dnd_provider() {
    #[derive(Clone, Props)]
    struct ScopeProps {
        scope_slot: Rc<Cell<Option<ScopeId>>>,
    }
    impl PartialEq for ScopeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.scope_slot, &other.scope_slot)
        }
    }

    #[component]
    fn ChildScopeProbe(props: ScopeProps) -> Element {
        props.scope_slot.set(Some(dioxus::core::current_scope_id()));
        rsx! {}
    }

    fn app(props: ScopeProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                ChildScopeProbe { scope_slot: props.scope_slot }
            }
        }
    }

    let scope_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        ScopeProps {
            scope_slot: scope_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    let child_scope = scope_slot.get().expect("child scope mounted");

    let msg = expect_panic(|| {
        dom.in_scope(child_scope, || {
            let _ = use_sortable_dnd::<u32>();
        });
    });
    for detail in ["SortableProvider", "u32", "DndProvider"] {
        assert!(
            msg.contains(detail),
            "panic message missing `{detail}`: {msg}"
        );
    }
}

// --- Actionable Context Panics (`#[should_panic(expected = ...)]`) ----------

#[test]
#[should_panic(
    expected = "a `SortableProvider<u32>` IS active in an ancestor component (its payload type is `SortablePayload<u32>`). Use `use_sortable_dnd::<u32>()`"
)]
fn use_dnd_inside_sortable_provider_panics_with_sortable_hint() {
    #[derive(Clone, Props)]
    struct ScopeProps {
        scope_slot: Rc<Cell<Option<ScopeId>>>,
    }
    impl PartialEq for ScopeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.scope_slot, &other.scope_slot)
        }
    }

    #[component]
    fn ChildScopeProbe(props: ScopeProps) -> Element {
        props.scope_slot.set(Some(dioxus::core::current_scope_id()));
        rsx! {}
    }

    fn app(props: ScopeProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                ChildScopeProbe { scope_slot: props.scope_slot }
            }
        }
    }

    let scope_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        ScopeProps {
            scope_slot: scope_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    let child_scope = scope_slot.get().expect("child scope mounted");
    dom.in_scope(child_scope, || {
        let _ = use_dnd::<u32>();
    });
}

#[test]
#[should_panic(expected = "called in a child component of `DndProvider`")]
fn use_dnd_outside_any_provider_panics_mentioning_dnd_provider_and_child_component() {
    let mut dom = TestDom::new(|| rsx! {});
    dom.rebuild_in_place();
    dom.in_scope(ScopeId::APP, || {
        let _ = use_dnd::<u32>();
    });
}

#[test]
#[should_panic(expected = "outside a `SortableGroup<u32>`")]
fn sortable_item_outside_sortable_group_panics_mentioning_sortable_group() {
    #[derive(Clone, Props)]
    struct ScopeProps {
        scope_slot: Rc<Cell<Option<ScopeId>>>,
    }
    impl PartialEq for ScopeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.scope_slot, &other.scope_slot)
        }
    }

    #[component]
    fn ChildScopeProbe(props: ScopeProps) -> Element {
        props.scope_slot.set(Some(dioxus::core::current_scope_id()));
        rsx! {}
    }

    fn app(props: ScopeProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                ChildScopeProbe { scope_slot: props.scope_slot }
            }
        }
    }

    let scope_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        ScopeProps {
            scope_slot: scope_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    let child_scope = scope_slot.get().expect("child scope mounted");
    dom.in_scope(child_scope, || {
        let props = dioxus::core::fc_to_builder(SortableItem::<u32>)
            .id(1u32)
            .position(0)
            .children(rsx! { "orphan" })
            .build();
        let _ = SortableItem(props);
    });
}
