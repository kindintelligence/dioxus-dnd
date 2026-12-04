//! Multi-select: `SelectionCount`, batch drags in sortable groups and the
//! batch order they deliver.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

// --- SortableGroup live_preview multi-select batch displacement -----------

#[test]
fn sortable_group_live_preview_multi_select_projects_full_batch_displacement() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    fn app() -> Element {
        let mut sel = use_selection::<u32>();
        use_hook(move || {
            sel.toggle(1);
            sel.toggle(2);
        });
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "ms-lp-group",
                    selection: Some(sel),
                    live_preview: true,
                    on_reorder: move |_| {},
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("ms-lp-{id}"),
                            "data-test-id": format!("ms-lp-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(dom.vdom(), "ms-lp-group", Rect::new(0.0, 0.0, 200.0, 150.0));
    sim.place_by_label(dom.vdom(), "ms-lp-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "ms-lp-2", Rect::new(0.0, 50.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "ms-lp-3", Rect::new(0.0, 100.0, 200.0, 40.0));

    sim.pick_up(
        dom.vdom(),
        SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 2]),
    );
    sim.move_to(dom.vdom(), Point::new(100.0, 135.0));
    dom.rerender();

    let html = dioxus_ssr::render(dom.vdom());
    let item3 = opening_tag_for(&html, r#"data-test-id="ms-lp-3""#);
    assert_eq!(
        translate_y(item3),
        Some(-100.0),
        "multi-select batch [1, 2] After(3) must shift item 3 up by 2 slots (-100px), not 1 slot (-50px): {item3}"
    );
}

// --- Multi-select pointer drop on selected peer does not Append -----------

#[test]
fn multi_select_sortable_pointer_drop_on_selected_peer_does_not_fall_through_to_append() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    #[derive(Clone, Props)]
    struct SceneProps {
        reorders: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        items_out: Rc<RefCell<Vec<u32>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.reorders, &other.reorders)
                && Rc::ptr_eq(&self.items_out, &other.items_out)
        }
    }

    fn app(props: SceneProps) -> Element {
        let mut items = use_signal(|| vec![1u32, 2, 3, 4]);
        let mut sel = use_selection::<u32>();
        use_hook(move || {
            sel.toggle(1);
            sel.toggle(3);
        });
        let reorders = props.reorders.clone();
        let items_out = props.items_out.clone();
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "peer-group",
                    selection: Some(sel),
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        reorders.borrow_mut().push(ev.clone());
                        apply_reorder(&mut items.write(), &ev);
                        *items_out.borrow_mut() = items.read().clone();
                    },
                    for (pos, id) in items.read().clone().into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("peer-item-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let reorders = Rc::new(RefCell::new(Vec::new()));
    let items_out = Rc::new(RefCell::new(vec![1u32, 2, 3, 4]));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            reorders: reorders.clone(),
            items_out: items_out.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(dom.vdom(), "peer-group", Rect::new(0.0, 0.0, 200.0, 200.0));
    sim.place_by_label(dom.vdom(), "peer-item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "peer-item-2", Rect::new(0.0, 50.0, 200.0, 40.0));
    sim.place_by_label(
        dom.vdom(),
        "peer-item-3",
        Rect::new(0.0, 100.0, 200.0, 40.0),
    );
    sim.place_by_label(
        dom.vdom(),
        "peer-item-4",
        Rect::new(0.0, 150.0, 200.0, 40.0),
    );

    sim.pick_up(
        dom.vdom(),
        SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 3]),
    );
    sim.move_to(dom.vdom(), Point::new(100.0, 120.0));
    let _ = sim.release(dom.vdom());
    dom.rerender();

    let fired = reorders.borrow();
    assert!(
        !fired.iter().any(|ev| ev.target == DropPlacement::Append),
        "dropping onto selected peer 3 must not fall through to group DropPlacement::Append: {fired:?}"
    );
    assert_eq!(
        *items_out.borrow(),
        vec![1, 2, 3, 4],
        "items must remain unchanged after dropping on a selected peer"
    );
}

// --- Multi-select refreshes batch order after unmoved item's siblings -----

#[test]
fn multi_select_sortable_refreshes_batch_order_when_siblings_reorder_after_unmoved_item() {
    #[derive(Clone, Props)]
    struct SceneProps {
        items_sig: Rc<Cell<Option<Signal<Vec<u32>>>>>,
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.items_sig, &other.items_sig)
                && Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureSortableDnd(slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>) -> Element {
        slot.set(Some(use_sortable_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        let items = use_signal(|| vec![1u32, 2, 3, 4]);
        props.items_sig.set(Some(items));
        let mut sel = use_selection::<u32>();
        use_hook(move || {
            sel.toggle(1);
            sel.toggle(2);
            sel.toggle(4);
        });
        rsx! {
            SortableProvider::<u32> {
                CaptureSortableDnd { slot: props.dnd_slot }
                SortableGroup::<u32> {
                    selection: Some(sel),
                    on_reorder: move |_| {},
                    for (pos, id) in items.read().clone().into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            "data-test-id": format!("batch-item-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let items_sig = Rc::new(Cell::new(None));
    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            items_sig: items_sig.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_dom(&mut dom, &mut ids);

    let mut items = items_sig.get().expect("items signal captured");
    dom.in_runtime(|| items.set(vec![1, 4, 2, 3]));
    flush_dom(&mut dom, &mut ids);

    let item1 = ids.id("batch-item-1");
    dispatch_pointer(
        &mut dom,
        item1,
        "pointerdown",
        TestPointer::primary_down(1, Point::new(10.0, 10.0)),
    );
    dispatch_pointer(
        &mut dom,
        item1,
        "pointermove",
        TestPointer::primary_move(1, Point::new(10.0, 30.0)),
    );
    flush_dom(&mut dom, &mut ids);

    let dnd = dnd_slot.get().expect("sortable dnd captured");
    let payload = dom
        .in_runtime(|| dnd.payload())
        .expect("drag must have started on item 1");
    assert_eq!(
        payload.selected,
        vec![1, 4, 2],
        "batch order must reflect updated visual order [1, 4, 2], not stale [1, 2, 4]"
    );
}

// --- SelectionCount inside SortableProvider and SortableOverlay -------------

#[test]
fn selection_count_works_inside_sortable_provider_and_sortable_overlay() {
    const SEL_GROUP: SortableGroupId = SortableGroupId::new(401);
    let expected_three = (DndStrings::default().selection_count)(3);
    let expected_two = (DndStrings::default().selection_count)(2);

    {
        fn sortable_app() -> Element {
            let sel = use_selection::<u32>();
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableGroup::<u32> {
                        id: SEL_GROUP,
                        selection: Some(sel),
                        on_reorder: move |_: ReorderEvent<u32>| {},
                        SortableItem::<u32> { id: 1u32, position: 0, "One" }
                        SortableItem::<u32> { id: 2u32, position: 1, "Two" }
                        SortableItem::<u32> { id: 3u32, position: 2, "Three" }
                    }
                    SortableOverlay::<u32> {
                        SelectionCount::<u32> {}
                    }
                }
            }
        }

        let mut dom = TestDom::new(sortable_app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.pick_up(
            dom.vdom(),
            SortablePayload::new(SEL_GROUP, 1, 0).with_selected(vec![1, 2, 3]),
        );
        flush(&mut dom);

        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            html.contains(&expected_three),
            "SelectionCount inside SortableOverlay must render {expected_three:?}: {html}"
        );
        sim.cancel(dom.vdom());
    }

    {
        fn vec_app() -> Element {
            rsx! {
                DndProvider::<Vec<u32>> {
                    DragSimProbe::<Vec<u32>> {}
                    DragOverlay::<Vec<u32>> {
                        SelectionCount::<u32> {}
                    }
                }
            }
        }

        let mut dom = TestDom::new(vec_app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<Vec<u32>>();
        sim.pick_up(dom.vdom(), vec![10u32, 20u32]);
        flush(&mut dom);

        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            html.contains(&expected_two),
            "SelectionCount inside DndProvider<Vec<u32>> must render {expected_two:?}: {html}"
        );
        sim.cancel(dom.vdom());
    }
}

#[test]
fn slot_targeting_ignores_selected_peers_and_commits_nothing() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    #[derive(Clone, Props)]
    struct SceneProps {
        reorders: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        items: Rc<RefCell<Vec<u32>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.reorders, &other.reorders) && Rc::ptr_eq(&self.items, &other.items)
        }
    }

    fn app(props: SceneProps) -> Element {
        let mut sel = use_selection::<u32>();
        use_hook(move || {
            sel.toggle(1);
            sel.toggle(2);
        });
        let reorders = props.reorders.clone();
        let items = props.items.clone();
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "slot-ms-group",
                    targeting: SortTargeting::Slot,
                    live_preview: true,
                    selection: Some(sel),
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        reorders.borrow_mut().push(ev.clone());
                        apply_reorder(&mut items.borrow_mut(), &ev);
                    },
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("slot-ms-{id}"),
                            "data-test-id": format!("slot-ms-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let reorders = Rc::new(RefCell::new(Vec::new()));
    let items = Rc::new(RefCell::new(vec![1u32, 2, 3]));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            reorders: reorders.clone(),
            items: items.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(
        dom.vdom(),
        "slot-ms-group",
        Rect::new(0.0, 0.0, 200.0, 150.0),
    );
    sim.place_by_label(dom.vdom(), "slot-ms-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "slot-ms-2", Rect::new(0.0, 50.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "slot-ms-3", Rect::new(0.0, 100.0, 200.0, 40.0));

    // Dragging 1 past selected peer 2's midpoint must neither mark 2 nor emit a reorder.
    sim.pick_up(
        dom.vdom(),
        SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 2]),
    );
    sim.move_to(dom.vdom(), Point::new(100.0, 80.0));
    dom.rerender();
    let html = dioxus_ssr::render(dom.vdom());
    assert!(
        !opening_tag_for(&html, r#"data-test-id="slot-ms-2""#).contains("data-drop-target"),
        "selected peer 2 must not carry data-drop-target: {html}"
    );
    // Entering 3 before its midpoint must not fall back to selected peer 2 either.
    sim.move_to(dom.vdom(), Point::new(100.0, 110.0));
    dom.rerender();
    let html = dioxus_ssr::render(dom.vdom());
    assert!(
        !opening_tag_for(&html, r#"data-test-id="slot-ms-2""#).contains("data-drop-target"),
        "pre-midpoint hover on 3 must not mark selected peer 2: {html}"
    );
    sim.move_to(dom.vdom(), Point::new(100.0, 80.0));
    sim.release(dom.vdom());
    assert!(
        reorders.borrow().is_empty(),
        "releasing on selected peer 2 must commit nothing: {:?}",
        reorders.borrow()
    );
    assert_eq!(*items.borrow(), vec![1, 2, 3]);

    // Dragging past unselected 3's midpoint marks 3 and moves the whole [1, 2] batch after it.
    sim.pick_up(
        dom.vdom(),
        SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 2]),
    );
    sim.move_to(dom.vdom(), Point::new(100.0, 130.0));
    dom.rerender();
    let html = dioxus_ssr::render(dom.vdom());
    assert!(
        opening_tag_for(&html, r#"data-test-id="slot-ms-3""#)
            .contains(r#"data-drop-target="true""#),
        "unselected item 3 must carry data-drop-target: {html}"
    );
    sim.release(dom.vdom());
    assert_eq!(*items.borrow(), vec![3, 1, 2]);
}
