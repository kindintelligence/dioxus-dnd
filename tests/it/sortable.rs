//! The sortable kernel: `SortableItem` attributes and handlers, auto-settle,
//! live preview, priority inheritance and `apply_reorder`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

// --- SortableItem preserves caller onclick handler ------------------------

#[test]
fn sortable_item_preserves_caller_onclick_handler() {
    #[derive(Clone, Props)]
    struct SceneProps {
        clicked: Rc<Cell<bool>>,
        clicked_with_sel: Rc<Cell<bool>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.clicked, &other.clicked)
                && Rc::ptr_eq(&self.clicked_with_sel, &other.clicked_with_sel)
        }
    }

    fn app(props: SceneProps) -> Element {
        let clicked = props.clicked.clone();
        let clicked_with_sel = props.clicked_with_sel.clone();
        let sel = use_selection::<u32>();
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 1u32,
                        position: 0,
                        attributes: vec![
                            Attribute::new("data-test-id", "clickable-card", None, false),
                            dioxus::html::events::onclick(move |_| clicked.set(true)),
                        ],
                        "card"
                    }
                }
                SortableGroup::<u32> {
                    selection: Some(sel),
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 2u32,
                        position: 0,
                        attributes: vec![
                            Attribute::new(
                                "data-test-id",
                                "clickable-selectable-card",
                                None,
                                false,
                            ),
                            dioxus::html::events::onclick(move |_| clicked_with_sel.set(true)),
                        ],
                        "selectable-card"
                    }
                }
            }
        }
    }

    let clicked = Rc::new(Cell::new(false));
    let clicked_with_sel = Rc::new(Cell::new(false));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            clicked: clicked.clone(),
            clicked_with_sel: clicked_with_sel.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_dom(&mut dom, &mut ids);

    dispatch_click(&mut dom, ids.id("clickable-card"), Modifiers::empty());
    assert!(
        clicked.get(),
        "caller onclick on SortableItem must fire on normal click"
    );

    dispatch_click(
        &mut dom,
        ids.id("clickable-selectable-card"),
        Modifiers::empty(),
    );
    assert!(
        clicked_with_sel.get(),
        "caller onclick on SortableItem with selection must also fire"
    );
}

// --- SortableItem does not inject visibility: inherit when idle -----------

#[test]
fn sortable_item_does_not_inject_visibility_inherit_or_strip_caller_visibility_when_not_settling() {
    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 1u32,
                        position: 0,
                        "data-test-id": "vis-plain",
                        "plain"
                    }
                    SortableItem::<u32> {
                        id: 2u32,
                        position: 1,
                        "data-test-id": "vis-hidden",
                        style: "visibility: hidden;",
                        "hidden"
                    }
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(dom.vdom());

    let plain_tag = opening_tag_for(&html, r#"data-test-id="vis-plain""#);
    assert!(
        !plain_tag.contains("visibility: inherit"),
        "idle SortableItem must not inject `visibility: inherit`: {plain_tag}"
    );

    let hidden_tag = opening_tag_for(&html, r#"data-test-id="vis-hidden""#);
    assert!(
        hidden_tag.contains("visibility: hidden"),
        "idle SortableItem must preserve caller `visibility: hidden`: {hidden_tag}"
    );
}

// --- SortableItem auto-settle with duplicate key across groups ------------

#[test]
fn sortable_item_auto_settle_with_duplicate_key_across_groups_only_hides_target_group() {
    const G1: SortableGroupId = SortableGroupId::new(1);
    const G2: SortableGroupId = SortableGroupId::new(2);

    fn app() -> Element {
        let mut g2_items = use_signal(|| vec![10u32]);
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: G1,
                    label: "group-1",
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 42u32,
                        position: 0,
                        label: "g1-42",
                        "data-test-id": "g1-42",
                        "source-42"
                    }
                }
                SortableGroup::<u32> {
                    id: G2,
                    label: "group-2",
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        if !g2_items.read().contains(&ev.active) {
                            g2_items.write().push(ev.active);
                        }
                    },
                    for (pos, id) in g2_items.read().clone().into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("g2-{id}"),
                            "data-test-id": format!("g2-{id}"),
                            "target-{id}"
                        }
                    }
                }
                SortableOverlay::<u32> {
                    settle: SettleConfig::default(),
                    render: move |p: SortablePayload<u32>| rsx! { span { "ghost-{p.item}" } },
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(dom.vdom(), "group-1", Rect::new(0.0, 0.0, 120.0, 120.0));
    sim.place_by_label(dom.vdom(), "g1-42", Rect::new(0.0, 0.0, 120.0, 40.0));
    sim.place_by_label(dom.vdom(), "group-2", Rect::new(200.0, 0.0, 120.0, 120.0));
    sim.place_by_label(dom.vdom(), "g2-10", Rect::new(200.0, 0.0, 120.0, 40.0));

    // Copy/mirror scenario: G1 retains item 42 while G2 also mounts item 42.
    sim.pick_up(dom.vdom(), SortablePayload::new(G1, 42, 0));
    sim.move_to(dom.vdom(), Point::new(260.0, 35.0));
    assert!(
        sim.release(dom.vdom()).is_some(),
        "drop into G2 must succeed"
    );
    dom.rerender();

    let html = dioxus_ssr::render(dom.vdom());
    let g2_42 = opening_tag_for(&html, r#"data-test-id="g2-42""#);
    assert!(
        g2_42.contains(r#"data-settling="true""#) && g2_42.contains("visibility: hidden"),
        "receiving group G2's item 42 must hide and emit data-settling=\"true\": {g2_42}"
    );

    let g1_42 = opening_tag_for(&html, r#"data-test-id="g1-42""#);
    assert!(
        !g1_42.contains("data-settling") && !g1_42.contains("visibility: hidden"),
        "non-target group G1's copy of item 42 must not be marked settling or hidden: {g1_42}"
    );
}

// --- SortableGroup live_preview gap hover does not flash Append -----------

#[test]
fn sortable_group_live_preview_gap_hover_does_not_flash_append() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "gap-group",
                    live_preview: true,
                    on_reorder: move |_| {},
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("gap-item-{id}"),
                            "data-test-id": format!("gap-item-{id}"),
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
    // Group background (0, 0, 200, 140) with 3 items (40px tall) and 8px gaps.
    sim.place_by_label(dom.vdom(), "gap-group", Rect::new(0.0, 0.0, 200.0, 140.0));
    sim.place_by_label(dom.vdom(), "gap-item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "gap-item-2", Rect::new(0.0, 48.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "gap-item-3", Rect::new(0.0, 96.0, 200.0, 40.0));

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));

    sim.move_to(dom.vdom(), Point::new(100.0, 80.0));
    dom.rerender();
    let html_over_2 = dioxus_ssr::render(dom.vdom());
    let item2_over_2 = opening_tag_for(&html_over_2, r#"data-test-id="gap-item-2""#);
    let item3_over_2 = opening_tag_for(&html_over_2, r#"data-test-id="gap-item-3""#);
    assert_eq!(translate_y(item2_over_2), Some(-48.0));
    assert_eq!(translate_y(item3_over_2).unwrap_or(0.0), 0.0);

    // 8px gap between item 2 (y=48..88) and item 3 (y=96..136).
    sim.move_to(dom.vdom(), Point::new(100.0, 92.0));
    dom.rerender();
    let html_gap = dioxus_ssr::render(dom.vdom());
    let item3_gap = opening_tag_for(&html_gap, r#"data-test-id="gap-item-3""#);
    assert!(
        translate_y(item3_gap).unwrap_or(0.0).abs() < 1e-6,
        "hovering inter-item gap must not flash DropPlacement::Append on item 3: {item3_gap}"
    );

    sim.move_to(dom.vdom(), Point::new(100.0, 138.0));
    dom.rerender();
    let html_tail = dioxus_ssr::render(dom.vdom());
    let item3_tail = opening_tag_for(&html_tail, r#"data-test-id="gap-item-3""#);
    assert_eq!(
        translate_y(item3_tail),
        Some(-48.0),
        "hovering empty tail space below last item must project Append on item 3: {item3_tail}"
    );
}

#[test]
fn a_live_preview_drop_commits_the_order_the_preview_showed() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);
    thread_local! {
        static ORDER: RefCell<Vec<u32>> = RefCell::new(vec![1, 2, 3]);
    }

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "shown-group",
                    live_preview: true,
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        ORDER.with_borrow_mut(|order| apply_reorder(order, &ev));
                    },
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("shown-item-{id}"),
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
    sim.place_by_label(dom.vdom(), "shown-group", Rect::new(0.0, 0.0, 200.0, 140.0));
    sim.place_by_label(dom.vdom(), "shown-item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    let item_2 = sim.place_by_label(
        dom.vdom(),
        "shown-item-2",
        Rect::new(0.0, 48.0, 200.0, 40.0),
    );
    sim.place_by_label(
        dom.vdom(),
        "shown-item-3",
        Rect::new(0.0, 96.0, 200.0, 40.0),
    );

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(100.0, 80.0));
    dom.rerender();
    // The preview slid item 2 up into slot 0; a release re-measures it there.
    sim.place(dom.vdom(), item_2, Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.release(dom.vdom());

    assert_eq!(ORDER.with_borrow(Clone::clone), [2, 1, 3]);
}

#[test]
fn a_slot_source_preview_opens_its_slot_without_live_preview() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "slot-group",
                    source_preview: SourcePreview::Slot,
                    on_reorder: move |_| {},
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("slot-item-{id}"),
                            "data-test-id": format!("slot-item-{id}"),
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
    sim.place_by_label(dom.vdom(), "slot-group", Rect::new(0.0, 0.0, 200.0, 140.0));
    sim.place_by_label(dom.vdom(), "slot-item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "slot-item-2", Rect::new(0.0, 48.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "slot-item-3", Rect::new(0.0, 96.0, 200.0, 40.0));

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(100.0, 80.0));
    dom.rerender();
    let html = dioxus_ssr::render(dom.vdom());
    let source = opening_tag_for(&html, r#"data-test-id="slot-item-1""#);
    let neighbour = opening_tag_for(&html, r#"data-test-id="slot-item-2""#);
    assert_eq!(translate_y(source), Some(48.0), "{source}");
    assert_eq!(translate_y(neighbour), Some(-48.0), "{neighbour}");
}

// --- SortableGroup live_preview survives mid-drag RectRefresh -------------

#[test]
fn sortable_group_live_preview_survives_mid_drag_rect_refresh_without_corrupting_offsets() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    #[derive(Clone, Props)]
    struct SceneProps {
        refresh_slot: Rc<Cell<Option<RectRefresh>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.refresh_slot, &other.refresh_slot)
        }
    }

    #[component]
    fn CaptureRefresh(refresh_slot: Rc<Cell<Option<RectRefresh>>>) -> Element {
        refresh_slot.set(Some(use_rect_refresh()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                CaptureRefresh { refresh_slot: props.refresh_slot }
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "rr-group",
                    live_preview: true,
                    "data-test-id": "rr-group",
                    on_reorder: move |_| {},
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("rr-item-{id}"),
                            "data-test-id": format!("rr-item-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let refresh_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            refresh_slot: refresh_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_dom(&mut dom, &mut ids);

    let m_group = TestMounted::new(Rect::new(0.0, 0.0, 200.0, 150.0), Rc::default());
    let m_1 = TestMounted::new(Rect::new(0.0, 0.0, 200.0, 40.0), Rc::default());
    let m_2 = TestMounted::new(Rect::new(0.0, 50.0, 200.0, 40.0), Rc::default());
    let m_3 = TestMounted::new(Rect::new(0.0, 100.0, 200.0, 40.0), Rc::default());

    dispatch_mounted(&mut dom, ids.id("rr-group"), m_group);
    dispatch_mounted(&mut dom, ids.id("rr-item-1"), m_1);
    dispatch_mounted(&mut dom, ids.id("rr-item-2"), m_2.clone());
    dispatch_mounted(&mut dom, ids.id("rr-item-3"), m_3.clone());
    flush_dom(&mut dom, &mut ids);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(100.0, 135.0));
    flush_dom(&mut dom, &mut ids);

    let before_html = dioxus_ssr::render(dom.vdom());
    assert_eq!(
        translate_y(opening_tag_for(&before_html, r#"data-test-id="rr-item-2""#)),
        Some(-50.0),
        "precondition: item 2 must project -50px before RectRefresh"
    );
    assert_eq!(
        translate_y(opening_tag_for(&before_html, r#"data-test-id="rr-item-3""#)),
        Some(-50.0),
        "precondition: item 3 must project -50px before RectRefresh"
    );

    // Simulate getBoundingClientRect() reporting the CSS-translated DOM rects
    // during a mid-drag RectRefresh (e.g. AutoScroll ping).
    m_2.rect.set(Rect::new(0.0, 0.0, 200.0, 40.0));
    m_3.rect.set(Rect::new(0.0, 50.0, 200.0, 40.0));
    let refresh = refresh_slot.get().expect("RectRefresh captured");
    dom.in_runtime(|| refresh.refresh_all());
    flush_dom(&mut dom, &mut ids);

    sim.move_to(dom.vdom(), Point::new(100.0, 136.0));
    flush_dom(&mut dom, &mut ids);

    let after_html = dioxus_ssr::render(dom.vdom());
    let item2_after = opening_tag_for(&after_html, r#"data-test-id="rr-item-2""#);
    let item3_after = opening_tag_for(&after_html, r#"data-test-id="rr-item-3""#);
    assert_eq!(
        translate_y(item2_after),
        Some(-50.0),
        "mid-drag RectRefresh must not corrupt item 2's live_preview offset: {item2_after}"
    );
    assert_eq!(
        translate_y(item3_after),
        Some(-50.0),
        "mid-drag RectRefresh must not corrupt item 3's live_preview offset: {item3_after}"
    );
}

// --- apply_reorder dedups singleton & checks MissingActive first ----

#[test]
fn apply_reorder_dedups_a_batch_before_falling_back_to_one_item_and_checks_missing_active_first() {
    let g = SortableGroupId::new(1);

    let mut items_a = vec![1u32, 2, 3];
    let ev_a = ReorderEvent::new(1, g, g, DropPlacement::On(3)).with_selected(vec![1, 1]);
    assert_eq!(apply_reorder(&mut items_a, &ev_a), ReorderOutcome::Applied);
    assert_eq!(
        items_a,
        vec![3, 2, 1],
        "deduped singleton batch [1, 1] with On(3) must swap 1 and 3"
    );

    let mut items_b = vec![1u32, 2];
    let ev_b = ReorderEvent::new(99, g, g, DropPlacement::Before(88)).with_selected(vec![99, 100]);
    assert_eq!(
        apply_reorder(&mut items_b, &ev_b),
        ReorderOutcome::MissingActive
    );
    assert_eq!(items_b, vec![1, 2]);
}

// --- SortableGroup and SortableCollection priority inheritance ---------------

#[test]
fn sortable_group_and_collection_priority_inherited_by_items() {
    let mut failures = Vec::new();

    {
        const BG: ZoneId = ZoneId::new(100);
        const G: SortableGroupId = SortableGroupId::new(1);

        #[derive(Clone, Props)]
        struct GroupProps {
            reorders: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
            bg_drops: Rc<Cell<usize>>,
        }
        impl PartialEq for GroupProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.reorders, &other.reorders)
                    && Rc::ptr_eq(&self.bg_drops, &other.bg_drops)
            }
        }

        fn app(props: GroupProps) -> Element {
            let reorders = props.reorders.clone();
            let bg_drops = props.bg_drops.clone();
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    DropZone::<SortablePayload<u32>> {
                        id: BG,
                        priority: 0,
                        label: "bg",
                        on_drop: move |_| {
                            bg_drops.set(bg_drops.get() + 1);
                        },
                        "bg"
                    }
                    SortableGroup::<u32> {
                        id: G,
                        priority: 10,
                        label: "high-group",
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            reorders.borrow_mut().push(ev);
                        },
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            label: "item-1",
                            class: "item-1",
                            "item-1"
                        }
                        SortableItem::<u32> {
                            id: 2u32,
                            position: 1,
                            label: "item-2",
                            class: "item-2",
                            "item-2"
                        }
                    }
                }
            }
        }

        let reorders = Rc::new(RefCell::new(Vec::new()));
        let bg_drops = Rc::new(Cell::new(0usize));
        let mut dom = TestDom::new_with_props(
            app,
            GroupProps {
                reorders: reorders.clone(),
                bg_drops: bg_drops.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.place(dom.vdom(), BG, Rect::new(0.0, 0.0, 300.0, 300.0));
        sim.place_by_label(dom.vdom(), "high-group", Rect::new(0.0, 0.0, 200.0, 200.0));
        sim.place_by_label(dom.vdom(), "item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
        sim.place_by_label(dom.vdom(), "item-2", Rect::new(0.0, 40.0, 200.0, 40.0));

        sim.pick_up(dom.vdom(), SortablePayload::new(G, 1, 0));
        sim.move_to(dom.vdom(), Point::new(100.0, 45.0));
        flush(&mut dom);

        let html = dioxus_ssr::render(dom.vdom());
        let item2_tag = open_tag_with(&html, "div", r#"class="item-2""#);
        if !item2_tag.contains(r#"data-edge="top""#) {
            failures.push(format!(
                "Part A (SortableGroup): expected data-edge=\"top\" on item-2, got <div {item2_tag}>"
            ));
        }

        let _ = sim.release(dom.vdom());
        flush(&mut dom);

        let events = reorders.borrow();
        if events.len() != 1 || events[0].target != DropPlacement::Before(2) {
            failures.push(format!(
                "Part A (SortableGroup): expected single reorder DropPlacement::Before(2), got {events:?}"
            ));
        }
        if bg_drops.get() != 0 {
            failures.push(format!(
                "Part A (SortableGroup): expected 0 BG drops, got {}",
                bg_drops.get()
            ));
        }
    }

    {
        const BG2: ZoneId = ZoneId::new(101);
        const G2: SortableGroupId = SortableGroupId::new(2);

        #[derive(Clone, Props)]
        struct ColProps {
            reorders: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
            bg_drops: Rc<Cell<usize>>,
        }
        impl PartialEq for ColProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.reorders, &other.reorders)
                    && Rc::ptr_eq(&self.bg_drops, &other.bg_drops)
            }
        }

        fn app(props: ColProps) -> Element {
            let reorders = props.reorders.clone();
            let bg_drops = props.bg_drops.clone();
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    DropZone::<SortablePayload<u32>> {
                        id: BG2,
                        priority: 0,
                        label: "bg-col",
                        on_drop: move |_| {
                            bg_drops.set(bg_drops.get() + 1);
                        },
                        "bg-col"
                    }
                    SortableCollection::<u32> {
                        id: G2,
                        priority: 10,
                        label: "high-col",
                        items: vec![10u32, 20u32],
                        item_key: move |k: u32| k.to_string(),
                        item_label: move |k: u32| format!("col-item-{k}"),
                        render: move |k: u32| rsx! { span { "col-{k}" } },
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            reorders.borrow_mut().push(ev);
                        },
                    }
                }
            }
        }

        let reorders = Rc::new(RefCell::new(Vec::new()));
        let bg_drops = Rc::new(Cell::new(0usize));
        let mut dom = TestDom::new_with_props(
            app,
            ColProps {
                reorders: reorders.clone(),
                bg_drops: bg_drops.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.place(dom.vdom(), BG2, Rect::new(0.0, 0.0, 300.0, 300.0));
        sim.place_by_label(dom.vdom(), "high-col", Rect::new(0.0, 0.0, 200.0, 200.0));
        sim.place_by_label(dom.vdom(), "col-item-10", Rect::new(0.0, 0.0, 200.0, 40.0));
        sim.place_by_label(dom.vdom(), "col-item-20", Rect::new(0.0, 40.0, 200.0, 40.0));

        sim.pick_up(dom.vdom(), SortablePayload::new(G2, 10, 0));
        sim.move_to(dom.vdom(), Point::new(100.0, 45.0));
        flush(&mut dom);

        let html = dioxus_ssr::render(dom.vdom());
        if !html.contains(r#"data-edge="top""#) {
            failures.push(format!(
                "Part B (SortableCollection): expected data-edge=\"top\" while hovering top half of col-item-20: {html}"
            ));
        }

        let _ = sim.release(dom.vdom());
        flush(&mut dom);

        let events = reorders.borrow();
        if events.len() != 1 || events[0].target != DropPlacement::Before(20) {
            failures.push(format!(
                "Part B (SortableCollection): expected single reorder DropPlacement::Before(20), got {events:?}"
            ));
        }
        if bg_drops.get() != 0 {
            failures.push(format!(
                "Part B (SortableCollection): expected 0 BG drops, got {}",
                bg_drops.get()
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "sortable priority inheritance failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// --- live_preview late-measured rect backfill & cross-group selection -------

#[test]
fn live_preview_backfills_late_measured_rect_and_selected_batch_tracks_cross_group_reorder() {
    let mut failures = Vec::new();

    {
        const G: SortableGroupId = SortableGroupId::new(10);

        fn app() -> Element {
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableGroup::<u32> {
                        id: G,
                        live_preview: true,
                        label: "g",
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            label: "i1",
                            class: "lp-item-1",
                            "i1"
                        }
                        SortableItem::<u32> {
                            id: 2u32,
                            position: 1,
                            label: "i2",
                            class: "lp-item-2",
                            "i2"
                        }
                        SortableItem::<u32> {
                            id: 3u32,
                            position: 2,
                            label: "i3",
                            class: "lp-item-3",
                            "i3"
                        }
                    }
                }
            }
        }

        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.place_by_label(dom.vdom(), "g", Rect::new(0.0, 0.0, 200.0, 120.0));
        sim.place_by_label(dom.vdom(), "i1", Rect::new(0.0, 0.0, 200.0, 40.0));
        // Leave i2 unmeasured initially to verify mid-drag backfill.
        sim.place_by_label(dom.vdom(), "i3", Rect::new(0.0, 80.0, 200.0, 40.0));

        sim.pick_up(dom.vdom(), SortablePayload::new(G, 1, 0));
        sim.move_to(dom.vdom(), Point::new(100.0, 90.0));
        flush(&mut dom);

        let before_html = dioxus_ssr::render(dom.vdom());
        let i2_before = open_tag_with(&before_html, "div", r#"class="lp-item-2""#);
        if i2_before.contains("translate3d(0px, -40px, 0") {
            failures.push(format!(
                "Part A (precondition): unmeasured i2 unexpectedly already translated: <div {i2_before}>"
            ));
        }

        sim.place_by_label(dom.vdom(), "i2", Rect::new(0.0, 40.0, 200.0, 40.0));
        sim.move_to(dom.vdom(), Point::new(100.0, 91.0));
        flush(&mut dom);

        let after_html = dioxus_ssr::render(dom.vdom());
        let i2_after = open_tag_with(&after_html, "div", r#"class="lp-item-2""#);
        if !i2_after.contains("translate3d(0px, -40px, 0") {
            failures.push(format!(
                "Part A (late-measured backfill): expected i2 to contain `translate3d(0px, -40px, 0)` after late measurement, got <div {i2_after}>"
            ));
        }
        sim.cancel(dom.vdom());
    }

    {
        const GA: SortableGroupId = SortableGroupId::new(20);
        const GB: SortableGroupId = SortableGroupId::new(21);

        #[derive(Clone, Props)]
        struct SelProps {
            sel_a_out: Rc<Cell<Option<Signal<Vec<u32>>>>>,
            use_b_out: Rc<Cell<Option<Signal<bool>>>>,
        }
        impl PartialEq for SelProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.sel_a_out, &other.sel_a_out)
                    && Rc::ptr_eq(&self.use_b_out, &other.use_b_out)
            }
        }

        fn app(props: SelProps) -> Element {
            let sel_a_sig = use_signal(|| vec![1u32, 2u32, 10u32]);
            let sel_b_sig = use_signal(|| vec![2u32, 1u32, 10u32]);
            let use_b = use_signal(|| false);
            props.sel_a_out.set(Some(sel_a_sig));
            props.use_b_out.set(Some(use_b));
            let sel_a = use_selection_from_signal(sel_a_sig);
            let sel_b = use_selection_from_signal(sel_b_sig);
            let selection = if use_b() { sel_b } else { sel_a };
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableGroup::<u32> {
                        id: GA,
                        selection,
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 10u32,
                            position: 0,
                            "data-test-id": "item-10",
                            "item-10"
                        }
                    }
                    SortableGroup::<u32> {
                        id: GB,
                        selection,
                        on_reorder: move |_| {},
                        SortableItem::<u32> {
                            id: 1u32,
                            position: 0,
                            "data-test-id": "item-1",
                            "item-1"
                        }
                        SortableItem::<u32> {
                            id: 2u32,
                            position: 1,
                            "data-test-id": "item-2",
                            "item-2"
                        }
                    }
                }
            }
        }

        let sel_a_out = Rc::new(Cell::new(None::<Signal<Vec<u32>>>));
        let use_b_out = Rc::new(Cell::new(None::<Signal<bool>>));
        let mut dom = TestDom::new_with_props(
            app,
            SelProps {
                sel_a_out: sel_a_out.clone(),
                use_b_out: use_b_out.clone(),
            },
        );
        let mut ids = ElementIdTracker::default();
        dom.rebuild(&mut ids);
        flush_dom(&mut dom, &mut ids);

        // Swap to a Selection with identical HashSet {1, 2, 10} in reversed order [2, 1].
        let mut use_b = use_b_out.get().expect("use_b signal captured");
        dom.in_runtime(|| use_b.set(true));
        flush_dom(&mut dom, &mut ids);

        let item10_el = ids.id("item-10");
        dispatch_pointer(
            &mut dom,
            item10_el,
            "pointerdown",
            TestPointer::down(1, Point::new(10.0, 10.0)),
        );
        dispatch_pointer(
            &mut dom,
            item10_el,
            "pointermove",
            TestPointer::moved(1, Point::new(30.0, 10.0)),
        );
        flush_dom(&mut dom, &mut ids);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        match sim.payload(dom.vdom()) {
            Some(p) => {
                if p.selected != vec![10u32, 2u32, 1u32] {
                    failures.push(format!(
                        "Part B (swapped cross-group selection reorder): expected selected == [10, 2, 1], got {:?}",
                        p.selected
                    ));
                }
            }
            None => {
                failures.push(
                    "Part B (swapped cross-group selection reorder): expected active drag after pointermove past 8px, got None".to_string(),
                );
            }
        }
        sim.cancel(dom.vdom());
        flush_dom(&mut dom, &mut ids);

        let mut sel_a = sel_a_out.get().expect("sel_a signal captured");
        dom.in_runtime(|| {
            use_b.set(false);
            sel_a.set(vec![2u32, 1u32, 10u32]);
        });
        flush_dom(&mut dom, &mut ids);

        dispatch_pointer(
            &mut dom,
            item10_el,
            "pointerdown",
            TestPointer::down(2, Point::new(10.0, 10.0)),
        );
        dispatch_pointer(
            &mut dom,
            item10_el,
            "pointermove",
            TestPointer::moved(2, Point::new(30.0, 10.0)),
        );
        flush_dom(&mut dom, &mut ids);

        match sim.payload(dom.vdom()) {
            Some(p) => {
                if p.selected != vec![10u32, 2u32, 1u32] {
                    failures.push(format!(
                        "Part B (in-place cross-group selection reorder): expected selected == [10, 2, 1], got {:?}",
                        p.selected
                    ));
                }
            }
            None => {
                failures.push(
                    "Part B (in-place cross-group selection reorder): expected active drag after pointermove past 8px, got None".to_string(),
                );
            }
        }
        sim.cancel(dom.vdom());
    }

    assert!(
        failures.is_empty(),
        "live_preview backfill / selected_batch cross-group failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// --- SortableGroupId::as_u64 and is_auto ------------------------------------

#[test]
fn sortable_group_id_exposes_as_u64_and_is_auto() {
    let explicit = SortableGroupId::new(42);
    assert_eq!(explicit.as_u64(), 42);
    assert!(!explicit.is_auto());
    assert_eq!(explicit.as_u64(), 42);

    let auto = SortableGroupId::auto();
    assert!(auto.is_auto());
    assert!(auto.as_u64() >= (1u64 << 32));
}

// --- Sortable Unification ---------------------------------------------------

#[test]
fn sortable_item_single_dom_element_state_attrs_and_wip_cap_rejection() {
    const OPEN: SortableGroupId = SortableGroupId::new(1);
    const CAPPED: SortableGroupId = SortableGroupId::new(2);

    #[derive(Clone, Props)]
    struct Props {
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureDnd(dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>) -> Element {
        dnd_slot.set(Some(use_sortable_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: Props) -> Element {
        rsx! {
            SortableProvider::<u32> {
                CaptureDnd { dnd_slot: props.dnd_slot }
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: OPEN,
                    label: "Open",
                    class: "group-open",
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, label: "Item 1", class: "item-1", span { "One" } }
                    SortableItem::<u32> { id: 2, position: 1, label: "Item 2", class: "item-2", span { "Two" } }
                    SortableItem::<u32> { id: 3, position: 2, label: "Item 3", class: "item-3", span { "Three" } }
                }
                SortableGroup::<u32> {
                    id: CAPPED,
                    label: "Capped",
                    class: "group-capped",
                    accepts: move |q: DropQuery<SortablePayload<u32>>| q.payload.group == CAPPED,
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 4, position: 0, label: "Item 4", class: "item-4", span { "Four" } }
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        Props {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    // 2 groups + 4 single-element items = 6 total <div>s.
    let idle_html = dioxus_ssr::render(dom.vdom());
    assert_eq!(
        idle_html.matches("<div").count(),
        6,
        "2 SortableGroups + 4 SortableItems must render exactly 6 <div>s: {idle_html}"
    );
    let open_start = idle_html
        .find(r#"class="group-open""#)
        .expect("open group rendered");
    let open_inner = idle_html[open_start..]
        .split("</div></div>")
        .next()
        .expect("open group closing boundary");
    assert_eq!(
        open_inner.matches("<div").count(),
        3,
        "3 SortableItems inside SortableGroup must render exactly 3 <div>s: {open_inner}"
    );

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let open_zone = sim.place_by_label(dom.vdom(), "Open", Rect::new(0.0, 0.0, 160.0, 200.0));
    let _item1 = sim.place_by_label(dom.vdom(), "Item 1", Rect::new(10.0, 10.0, 140.0, 40.0));
    let _item2 = sim.place_by_label(dom.vdom(), "Item 2", Rect::new(10.0, 60.0, 140.0, 40.0));
    let _item3 = sim.place_by_label(dom.vdom(), "Item 3", Rect::new(10.0, 110.0, 140.0, 40.0));
    let _capped = sim.place_by_label(dom.vdom(), "Capped", Rect::new(200.0, 0.0, 160.0, 200.0));
    let _item4 = sim.place_by_label(dom.vdom(), "Item 4", Rect::new(210.0, 10.0, 140.0, 40.0));

    let mut dnd = dnd_slot.get().expect("sortable dnd mounted");
    dom.in_runtime(|| {
        dnd.start(
            DragStart::new(SortablePayload::new(OPEN, 1, 0), Point::new(80.0, 25.0))
                .with_source(Some(open_zone))
                .with_mode(DragMode::default()),
        );
    });
    flush(&mut dom);
    let dragging_html = dioxus_ssr::render(dom.vdom());
    let item1_tag = open_tag_with(&dragging_html, "div", r#"class="item-1""#);
    assert!(
        item1_tag.contains(r#"data-sortable-item="true""#)
            && item1_tag.contains(r#"data-dragging="true""#),
        "dragged SortableItem must carry data-sortable-item and data-dragging on its single element: <div {item1_tag}>"
    );
    dom.in_runtime(|| dnd.cancel());
    flush(&mut dom);

    sim.pick_up_from(
        dom.vdom(),
        SortablePayload::new(OPEN, 1, 0),
        Some(open_zone),
    );
    sim.move_to(dom.vdom(), Point::new(80.0, 65.0));
    flush(&mut dom);

    let hover_open_html = dioxus_ssr::render(dom.vdom());
    let item2_tag = open_tag_with(&hover_open_html, "div", r#"class="item-2""#);
    for expected in [
        r#"data-sortable-item="true""#,
        r#"data-active="true""#,
        r#"data-over="true""#,
        r#"data-edge="top""#,
    ] {
        assert!(
            item2_tag.contains(expected),
            "hovered SortableItem missing `{expected}`: <div {item2_tag}>"
        );
    }

    sim.move_to(dom.vdom(), Point::new(280.0, 25.0));
    flush(&mut dom);

    let hover_capped_html = dioxus_ssr::render(dom.vdom());
    let capped_group_tag = open_tag_with(&hover_capped_html, "div", r#"class="group-capped""#);
    let item4_tag = open_tag_with(&hover_capped_html, "div", r#"class="item-4""#);
    assert!(
        capped_group_tag.contains(r#"data-rejected="true""#)
            && !capped_group_tag.contains("data-over"),
        "WIP-capped SortableGroup must emit data-rejected=\"true\": <div {capped_group_tag}>"
    );
    assert!(
        item4_tag.contains(r#"data-sortable-item="true""#)
            && item4_tag.contains(r#"data-rejected="true""#)
            && !item4_tag.contains("data-over"),
        "SortableItem inside WIP-capped group must emit data-rejected=\"true\": <div {item4_tag}>"
    );

    sim.move_to(dom.vdom(), Point::new(500.0, 500.0));
    flush(&mut dom);
    let cleared = dioxus_ssr::render(dom.vdom());
    assert!(!cleared.contains("data-rejected"), "{cleared}");
    sim.cancel(dom.vdom());
}

#[test]
fn sortable_item_auto_settle_slot_hides_landing_item_without_manual_wrapper() {
    const GROUP: SortableGroupId = SortableGroupId::new(10);

    #[derive(Clone, Props)]
    struct Props {
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureSortableDnd(dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>) -> Element {
        dnd_slot.set(Some(use_sortable_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: Props) -> Element {
        let mut items = use_signal(|| vec![1u32, 2, 3]);
        rsx! {
            SortableProvider::<u32> {
                CaptureSortableDnd { dnd_slot: props.dnd_slot }
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "Tasks",
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        apply_reorder(&mut items.write(), &ev);
                    },
                    for (pos, id) in items.read().iter().copied().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("Task {id}"),
                            class: "task-{id}",
                            span { "Task {id}" }
                        }
                    }
                }
                SortableOverlay::<u32> {
                    settle: SettleConfig::default(),
                    class: "sortable-ghost",
                    render: move |p: SortablePayload<u32>| rsx! { span { "ghost-task-{p.item}" } },
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        Props {
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let _group = sim.place_by_label(dom.vdom(), "Tasks", Rect::new(0.0, 0.0, 200.0, 180.0));
    let _t1 = sim.place_by_label(dom.vdom(), "Task 1", Rect::new(0.0, 0.0, 200.0, 40.0));
    let _t2 = sim.place_by_label(dom.vdom(), "Task 2", Rect::new(0.0, 48.0, 200.0, 40.0));
    let t3 = sim.place_by_label(dom.vdom(), "Task 3", Rect::new(0.0, 96.0, 200.0, 40.0));

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(100.0, 130.0));
    assert_eq!(sim.release(dom.vdom()), Some(t3));
    flush(&mut dom);

    let settling_html = dioxus_ssr::render(dom.vdom());
    assert!(
        settling_html.contains("ghost-task-1"),
        "SortableOverlay must stay mounted while settling: {settling_html}"
    );
    let task1_tag = open_tag_with(&settling_html, "div", r#"class="task-1""#);
    assert!(
        task1_tag.contains(r#"data-settling="true""#) && task1_tag.contains("visibility: hidden;"),
        "landing SortableItem must hide via auto-SettleSlot during settle: <div {task1_tag}>"
    );
    for sibling in [r#"class="task-2""#, r#"class="task-3""#] {
        let sib_tag = open_tag_with(&settling_html, "div", sibling);
        assert!(
            !sib_tag.contains("data-settling") && !sib_tag.contains("visibility: hidden"),
            "non-landing sibling {sibling} must stay visible without style churn: <div {sib_tag}>"
        );
    }

    let pos2 = settling_html.find("Task 2").expect("Task 2 rendered");
    let pos3 = settling_html.find("Task 3").expect("Task 3 rendered");
    let pos1 = settling_html.find("Task 1").expect("Task 1 rendered");
    assert!(pos2 < pos3 && pos3 < pos1, "{settling_html}");

    let mut dnd = dnd_slot.get().expect("sortable dnd context");
    dom.in_runtime(|| dnd.finish_settle());
    flush(&mut dom);

    let done_html = dioxus_ssr::render(dom.vdom());
    assert!(!done_html.contains("data-settling"), "{done_html}");
    assert!(!done_html.contains("visibility: hidden;"), "{done_html}");
    assert!(!done_html.contains("ghost-task-1"), "{done_html}");
}

#[test]
fn sortable_overlay_provider_live_region_on_event_and_use_sortable_dnd_end_to_end() {
    const GROUP: SortableGroupId = SortableGroupId::new(20);

    #[derive(Clone, Props)]
    struct Props {
        events: Rc<RefCell<Vec<&'static str>>>,
        observed_active_item: Rc<Cell<Option<u32>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.events, &other.events)
                && Rc::ptr_eq(&self.observed_active_item, &other.observed_active_item)
        }
    }

    #[component]
    fn SortableStateProbe(observed_active_item: Rc<Cell<Option<u32>>>) -> Element {
        let dnd = use_sortable_dnd::<u32>();
        observed_active_item.set(dnd.payload().map(|p| p.item));
        rsx! {}
    }

    fn app(props: Props) -> Element {
        let events = props.events.clone();
        rsx! {
            SortableProvider::<u32> {
                live_region: true,
                on_event: move |evt| {
                    let kind = match evt {
                        DndEvent::Started(_) => "started",
                        DndEvent::Moved(_) => "moved",
                        DndEvent::TargetChanged { .. } => "target_changed",
                        DndEvent::Dropped(_) => "dropped",
                        DndEvent::Cancelled { .. } => "cancelled",
                        _ => "other",
                    };
                    events.borrow_mut().push(kind);
                },
                SortableStateProbe { observed_active_item: props.observed_active_item }
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "Queue",
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 10, position: 0, label: "First", span { "First" } }
                    SortableItem::<u32> { id: 20, position: 1, label: "Second", span { "Second" } }
                }
                SortableOverlay::<u32> {
                    render: move |p: SortablePayload<u32>| rsx! { span { "ov-card-{p.item}" } },
                }
            }
        }
    }

    let events = Rc::new(RefCell::new(Vec::new()));
    let observed_active_item = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        Props {
            events: events.clone(),
            observed_active_item: observed_active_item.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let idle_html = dioxus_ssr::render(dom.vdom());
    assert_eq!(
        idle_html.matches(r#"role="status""#).count(),
        1,
        "SortableProvider {{ live_region: true }} must mount one live region: {idle_html}"
    );
    assert_eq!(observed_active_item.get(), None);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let _layout = sim.auto_layout_vertical(dom.vdom(), Size::new(180.0, 40.0), 8.0);
    let second_zone = sim
        .zone_by_label(dom.vdom(), "Second")
        .expect("Second zone");

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 10, 0));
    // Auto-layout places zones at y = 0 (group), 48 (First), 96 (Second).
    sim.move_to(dom.vdom(), Point::new(90.0, 116.0));
    flush(&mut dom);

    assert_eq!(observed_active_item.get(), Some(10));
    let dragging_html = dioxus_ssr::render(dom.vdom());
    assert!(
        dragging_html.contains("ov-card-10"),
        "SortableOverlay render must show active item: {dragging_html}"
    );
    assert_eq!(sim.release(dom.vdom()), Some(second_zone));
    flush(&mut dom);

    assert_eq!(observed_active_item.get(), None);
    let recorded = events.borrow();
    assert!(recorded.contains(&"started"), "{recorded:?}");
    assert!(recorded.contains(&"moved"), "{recorded:?}");
    assert!(recorded.contains(&"target_changed"), "{recorded:?}");
    assert!(recorded.contains(&"dropped"), "{recorded:?}");
    drop(recorded);

    sim.pick_up_keyboard_labeled(
        dom.vdom(),
        SortablePayload::new(GROUP, 10, 0),
        None,
        Some("First"),
    );
    flush(&mut dom);
    let announced_html = dioxus_ssr::render(dom.vdom());
    assert!(
        announced_html.contains("Picked up First."),
        "live_region must render keyboard announcements: {announced_html}"
    );
    sim.cancel_keyboard(dom.vdom());

    fn explicit_live_region_app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                SortableLiveRegion::<u32> {}
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "Solo",
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, label: "Card", "Card" }
                }
            }
        }
    }

    let mut lr_dom = TestDom::new(explicit_live_region_app);
    lr_dom.rebuild_in_place();
    flush(&mut lr_dom);
    let mut lr_sim = drag_sim::<SortablePayload<u32>>();
    lr_sim.pick_up_keyboard_labeled(
        lr_dom.vdom(),
        SortablePayload::new(GROUP, 1, 0),
        None,
        Some("Card"),
    );
    flush(&mut lr_dom);
    let lr_html = dioxus_ssr::render(lr_dom.vdom());
    assert_eq!(lr_html.matches(r#"role="status""#).count(), 1, "{lr_html}");
    assert!(lr_html.contains("Picked up Card."), "{lr_html}");
    lr_sim.cancel_keyboard(lr_dom.vdom());
}

#[test]
fn sortable_group_live_preview_translates_displaced_siblings() {
    const GROUP: SortableGroupId = SortableGroupId::new(30);

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "PreviewList",
                    live_preview: true,
                    transition: Duration::from_millis(180),
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, label: "Row 1", class: "pv-1", span { "1" } }
                    SortableItem::<u32> { id: 2, position: 1, label: "Row 2", class: "pv-2", span { "2" } }
                    SortableItem::<u32> { id: 3, position: 2, label: "Row 3", class: "pv-3", span { "3" } }
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let idle_html = dioxus_ssr::render(dom.vdom());
    assert!(
        !idle_html.contains("translate3d") && !idle_html.contains(r#"data-dnd-motion="true""#),
        "idle items must not emit live_preview styles: {idle_html}"
    );

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let group_zone =
        sim.place_by_label(dom.vdom(), "PreviewList", Rect::new(0.0, 0.0, 200.0, 180.0));
    let _r1 = sim.place_by_label(dom.vdom(), "Row 1", Rect::new(0.0, 0.0, 200.0, 40.0));
    let _r2 = sim.place_by_label(dom.vdom(), "Row 2", Rect::new(0.0, 44.0, 200.0, 40.0));
    let _r3 = sim.place_by_label(dom.vdom(), "Row 3", Rect::new(0.0, 88.0, 200.0, 40.0));

    sim.pick_up_from(
        dom.vdom(),
        SortablePayload::new(GROUP, 1, 0),
        Some(group_zone),
    );
    sim.move_to(dom.vdom(), Point::new(100.0, 120.0));
    flush(&mut dom);

    let active_html = dioxus_ssr::render(dom.vdom());
    let tag1 = open_tag_with(&active_html, "div", r#"class="pv-1""#);
    let tag2 = open_tag_with(&active_html, "div", r#"class="pv-2""#);
    let tag3 = open_tag_with(&active_html, "div", r#"class="pv-3""#);
    assert!(
        !tag1.contains("translate3d") && !tag1.contains("data-dnd-motion"),
        "dragged item must not displace itself: <div {tag1}>"
    );
    for (name, tag) in [("Row 2", tag2), ("Row 3", tag3)] {
        assert!(
            tag.contains("transform: translate3d(0px, -44px, 0);")
                && tag.contains("transition: transform 180ms ease;")
                && tag.contains(r#"data-dnd-motion="true""#),
            "{name} must translate up by -44px with data-dnd-motion=\"true\": <div {tag}>"
        );
    }

    sim.cancel(dom.vdom());
    flush(&mut dom);
    let cleared = dioxus_ssr::render(dom.vdom());
    assert!(
        !cleared.contains("translate3d") && !cleared.contains(r#"data-dnd-motion="true""#),
        "ending drag must clear live_preview transforms: {cleared}"
    );
}

#[test]
fn sortable_group_multi_select_and_apply_group_reorder_by_moves_batch_across_kanban_columns() {
    const TODO: SortableGroupId = SortableGroupId::new(100);
    const DOING: SortableGroupId = SortableGroupId::new(200);

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct KanbanCard {
        id: u32,
        title: &'static str,
    }

    #[derive(Clone, Props)]
    struct BoardProps {
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<u32>>>>>,
        sel_slot: Rc<Cell<Option<Selection<u32>>>>,
        board_snapshot: Rc<RefCell<HashMap<SortableGroupId, Vec<u32>>>>,
    }
    impl PartialEq for BoardProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
                && Rc::ptr_eq(&self.sel_slot, &other.sel_slot)
                && Rc::ptr_eq(&self.board_snapshot, &other.board_snapshot)
        }
    }

    #[component]
    fn KanbanBoard(props: BoardProps) -> Element {
        let mut board = use_signal(|| {
            HashMap::from([
                (
                    TODO,
                    vec![
                        KanbanCard {
                            id: 1,
                            title: "Alpha",
                        },
                        KanbanCard {
                            id: 2,
                            title: "Beta",
                        },
                        KanbanCard {
                            id: 3,
                            title: "Gamma",
                        },
                        KanbanCard {
                            id: 4,
                            title: "Delta",
                        },
                    ],
                ),
                (
                    DOING,
                    vec![KanbanCard {
                        id: 5,
                        title: "Epsilon",
                    }],
                ),
            ])
        });
        props.dnd_slot.set(Some(use_sortable_dnd::<u32>()));
        let sel = use_selection::<u32>();
        props.sel_slot.set(Some(sel));
        let snapshot = props.board_snapshot.clone();
        let on_reorder = use_callback(move |ev: ReorderEvent<u32>| {
            let outcome = apply_group_reorder_by(&mut board.write(), &ev, |c| c.id);
            assert_eq!(outcome, ReorderOutcome::Applied);
            let next: HashMap<SortableGroupId, Vec<u32>> = board
                .peek()
                .iter()
                .map(|(&gid, cards)| (gid, cards.iter().map(|c| c.id).collect()))
                .collect();
            *snapshot.borrow_mut() = next;
        });

        let todo_cards = board.read()[&TODO].clone();
        let doing_cards = board.read()[&DOING].clone();
        rsx! {
            SortableGroup::<u32> {
                id: TODO,
                label: "Todo",
                selection: Some(sel),
                on_reorder,
                for (pos, card) in todo_cards.into_iter().enumerate() {
                    SortableItem::<u32> {
                        key: "{card.id}",
                        id: card.id,
                        position: pos,
                        label: card.title,
                        class: "card-{card.id}",
                        span { "{card.title}" }
                    }
                }
            }
            SortableGroup::<u32> {
                id: DOING,
                label: "Doing",
                selection: Some(sel),
                on_reorder,
                for (pos, card) in doing_cards.into_iter().enumerate() {
                    SortableItem::<u32> {
                        key: "{card.id}",
                        id: card.id,
                        position: pos,
                        label: card.title,
                        class: "card-{card.id}",
                        span { "{card.title}" }
                    }
                }
            }
        }
    }

    fn app(props: BoardProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                KanbanBoard {
                    dnd_slot: props.dnd_slot,
                    sel_slot: props.sel_slot,
                    board_snapshot: props.board_snapshot,
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let sel_slot = Rc::new(Cell::new(None));
    let board_snapshot = Rc::new(RefCell::new(HashMap::new()));
    let mut dom = TestDom::new_with_props(
        app,
        BoardProps {
            dnd_slot: dnd_slot.clone(),
            sel_slot: sel_slot.clone(),
            board_snapshot: board_snapshot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    // Non-visual selection order (4, 1, 3) normalizes to visual batch [1, 3, 4].
    let mut dnd = dnd_slot.get().expect("sortable dnd mounted");
    let mut sel = sel_slot.get().expect("selection mounted");
    dom.in_runtime(|| {
        sel.select_only(4);
        sel.toggle(1);
        sel.toggle(3);
    });
    flush(&mut dom);

    let selected_html = dioxus_ssr::render(dom.vdom());
    for (cls, expect_selected) in [
        (r#"class="card-1""#, true),
        (r#"class="card-2""#, false),
        (r#"class="card-3""#, true),
        (r#"class="card-4""#, true),
        (r#"class="card-5""#, false),
    ] {
        let tag = open_tag_with(&selected_html, "div", cls);
        assert_eq!(
            tag.contains(r#"data-selected="true""#),
            expect_selected,
            "{cls} data-selected mismatch: <div {tag}>"
        );
    }

    let batch_payload = SortablePayload::new(TODO, 1, 0).with_selected(vec![1, 3, 4]);
    dom.in_runtime(|| {
        dnd.start(
            DragStart::new(batch_payload.clone(), Point::default()).with_mode(DragMode::default()),
        );
    });
    flush(&mut dom);
    let batch_drag_html = dioxus_ssr::render(dom.vdom());
    let card1_tag = open_tag_with(&batch_drag_html, "div", r#"class="card-1""#);
    assert!(
        card1_tag.contains(r#"data-dragging="true""#),
        "card 1 must match visual-order batch [1, 3, 4] and emit data-dragging=\"true\": <div {card1_tag}>"
    );
    dom.in_runtime(|| dnd.cancel());
    flush(&mut dom);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let todo_zone = sim.place_by_label(dom.vdom(), "Todo", Rect::new(0.0, 0.0, 180.0, 220.0));
    let _c1 = sim.place_by_label(dom.vdom(), "Alpha", Rect::new(10.0, 10.0, 160.0, 40.0));
    let _c2 = sim.place_by_label(dom.vdom(), "Beta", Rect::new(10.0, 56.0, 160.0, 40.0));
    let _c3 = sim.place_by_label(dom.vdom(), "Gamma", Rect::new(10.0, 102.0, 160.0, 40.0));
    let _c4 = sim.place_by_label(dom.vdom(), "Delta", Rect::new(10.0, 148.0, 160.0, 40.0));
    let _doing_zone = sim.place_by_label(dom.vdom(), "Doing", Rect::new(220.0, 0.0, 180.0, 220.0));
    let c5 = sim.place_by_label(dom.vdom(), "Epsilon", Rect::new(230.0, 10.0, 160.0, 40.0));

    sim.pick_up_from(dom.vdom(), batch_payload, Some(todo_zone));
    sim.move_to(dom.vdom(), Point::new(80.0, 120.0));
    flush(&mut dom);

    let mid_html = dioxus_ssr::render(dom.vdom());
    let card3_tag = open_tag_with(&mid_html, "div", r#"class="card-3""#);
    assert!(
        card3_tag.contains(r#"data-rejected="true""#),
        "selected member card 3 must reject self-batch drop: <div {card3_tag}>"
    );

    sim.move_to(dom.vdom(), Point::new(300.0, 42.0));
    assert_eq!(sim.release(dom.vdom()), Some(c5));
    flush(&mut dom);

    let final_board = board_snapshot.borrow();
    assert_eq!(final_board[&TODO], vec![2]);
    assert_eq!(final_board[&DOING], vec![5, 1, 3, 4]);
}

#[test]
fn a_live_preview_edge_drop_commits_where_released_without_a_render_between() {
    const GROUP: SortableGroupId = SortableGroupId::new(1);

    #[derive(Clone, Props)]
    struct SceneProps {
        order: Rc<RefCell<Vec<u32>>>,
        reorders: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.order, &other.order) && Rc::ptr_eq(&self.reorders, &other.reorders)
        }
    }

    fn app(props: SceneProps) -> Element {
        let mut sel = use_selection::<u32>();
        use_hook(move || {
            sel.toggle(1);
            sel.toggle(2);
        });
        let order = props.order.clone();
        let reorders = props.reorders.clone();
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "edge-group",
                    live_preview: true,
                    selection: Some(sel),
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        reorders.borrow_mut().push(ev.clone());
                        apply_reorder(&mut order.borrow_mut(), &ev);
                    },
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("edge-item-{id}"),
                            "item-{id}"
                        }
                    }
                }
            }
        }
    }

    let order = Rc::new(RefCell::new(vec![1u32, 2, 3]));
    let reorders = Rc::new(RefCell::new(Vec::new()));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            order: order.clone(),
            reorders: reorders.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(dom.vdom(), "edge-group", Rect::new(0.0, 0.0, 200.0, 150.0));
    sim.place_by_label(dom.vdom(), "edge-item-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "edge-item-2", Rect::new(0.0, 48.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "edge-item-3", Rect::new(0.0, 96.0, 200.0, 40.0));

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(100.0, 80.0));
    dom.rerender();
    sim.move_to(dom.vdom(), Point::new(100.0, 130.0));
    sim.release(dom.vdom());
    assert_eq!(
        *order.borrow(),
        vec![2, 3, 1],
        "release must commit After(3), not stale After(2)"
    );

    *order.borrow_mut() = vec![1, 2, 3];
    reorders.borrow_mut().clear();
    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(100.0, 80.0));
    dom.rerender();
    sim.move_to(dom.vdom(), Point::new(100.0, 20.0));
    sim.release(dom.vdom());
    assert!(
        reorders.borrow().is_empty(),
        "dropping back on the dragged item with no render between must commit nothing: {:?}",
        reorders.borrow()
    );

    sim.pick_up(
        dom.vdom(),
        SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 2]),
    );
    sim.move_to(dom.vdom(), Point::new(100.0, 130.0));
    dom.rerender();
    sim.move_to(dom.vdom(), Point::new(100.0, 68.0));
    sim.release(dom.vdom());
    assert!(
        reorders.borrow().is_empty(),
        "dropping on a selected peer with no render between must commit nothing: {:?}",
        reorders.borrow()
    );
}

#[test]
fn slot_targeting_horizontal_follows_provider_direction_ltr_and_rtl() {
    const GROUP: SortableGroupId = SortableGroupId::new(2);

    #[derive(Clone, Props)]
    struct DirProps {
        dir: Direction,
        order: Rc<RefCell<Vec<u32>>>,
    }
    impl PartialEq for DirProps {
        fn eq(&self, other: &Self) -> bool {
            self.dir == other.dir && Rc::ptr_eq(&self.order, &other.order)
        }
    }

    fn app(props: DirProps) -> Element {
        let order = props.order.clone();
        rsx! {
            SortableProvider::<u32> {
                dir: props.dir,
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "rail",
                    strategy: SortStrategy::LinearHorizontal,
                    targeting: SortTargeting::Slot,
                    live_preview: true,
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        apply_reorder(&mut order.borrow_mut(), &ev);
                    },
                    for (pos, id) in [1u32, 2, 3].into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("tab-{id}"),
                            "data-test-id": format!("tab-{id}"),
                            "tab-{id}"
                        }
                    }
                }
            }
        }
    }

    // Tabs 60, 120, 80 wide with 10px gaps.
    let cases = [
        (
            Direction::Ltr,
            [
                Rect::new(0.0, 0.0, 60.0, 40.0),
                Rect::new(70.0, 0.0, 120.0, 40.0),
                Rect::new(200.0, 0.0, 80.0, 40.0),
            ],
            // before mid(130), past mid, into tab 3, turning back before mid, turning back past mid
            (90.0, 150.0, 250.0, 170.0, 110.0),
            -70.0,
        ),
        (
            Direction::Rtl,
            [
                Rect::new(220.0, 0.0, 60.0, 40.0),
                Rect::new(90.0, 0.0, 120.0, 40.0),
                Rect::new(0.0, 0.0, 80.0, 40.0),
            ],
            // before mid(150), past mid, into tab 3, turning back before mid, turning back past mid
            (190.0, 140.0, 20.0, 110.0, 160.0),
            70.0,
        ),
    ];

    for (dir, rects, (before_mid, past_mid, in_third, back_before, back_past), shift_x) in cases {
        let order = Rc::new(RefCell::new(vec![1u32, 2, 3]));
        let mut dom = TestDom::new_with_props(
            app,
            DirProps {
                dir,
                order: order.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.place_by_label(dom.vdom(), "rail", Rect::new(0.0, 0.0, 280.0, 40.0));
        for (ix, rect) in rects.into_iter().enumerate() {
            sim.place_by_label(dom.vdom(), &format!("tab-{}", ix + 1), rect);
        }

        sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));

        sim.move_to(dom.vdom(), Point::new(before_mid, 20.0));
        dom.rerender();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            !opening_tag_for(&html, r#"data-test-id="tab-2""#).contains("data-drop-target"),
            "{dir:?}: tab 2 must not adopt before midpoint: {html}"
        );

        sim.move_to(dom.vdom(), Point::new(past_mid, 20.0));
        dom.rerender();
        let html = dioxus_ssr::render(dom.vdom());
        let tab2 = opening_tag_for(&html, r#"data-test-id="tab-2""#);
        assert!(
            tab2.contains(r#"data-drop-target="true""#),
            "{dir:?}: {tab2}"
        );
        assert_eq!(
            inline_translation(tab2),
            Some(Point::new(shift_x, 0.0)),
            "{dir:?}: tab 2 must shift by {shift_x}: {tab2}"
        );

        sim.move_to(dom.vdom(), Point::new(in_third, 20.0));
        dom.rerender();
        sim.move_to(dom.vdom(), Point::new(back_before, 20.0));
        dom.rerender();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            opening_tag_for(&html, r#"data-test-id="tab-3""#)
                .contains(r#"data-drop-target="true""#),
            "{dir:?}: turning back before midpoint must keep tab 3: {html}"
        );

        sim.move_to(dom.vdom(), Point::new(back_past, 20.0));
        dom.rerender();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            opening_tag_for(&html, r#"data-test-id="tab-2""#)
                .contains(r#"data-drop-target="true""#),
            "{dir:?}: crossing midpoint on return must adopt tab 2: {html}"
        );

        sim.release(dom.vdom());
        assert_eq!(*order.borrow(), vec![2, 1, 3], "{dir:?}");
    }
}

#[test]
fn cross_group_keyboard_drop_focuses_the_moved_card() {
    const TODO: SortableGroupId = SortableGroupId::new(10);
    const DONE: SortableGroupId = SortableGroupId::new(20);

    #[derive(Clone, Props)]
    struct BoardProps {
        snapshot: Rc<RefCell<HashMap<SortableGroupId, Vec<u32>>>>,
    }
    impl PartialEq for BoardProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.snapshot, &other.snapshot)
        }
    }

    fn app(props: BoardProps) -> Element {
        let mut board = use_signal(|| HashMap::from([(TODO, vec![1u32]), (DONE, vec![2u32])]));
        let snapshot = props.snapshot.clone();
        let on_reorder = use_callback(move |ev: ReorderEvent<u32>| {
            apply_group_reorder(&mut board.write(), &ev);
            *snapshot.borrow_mut() = board.peek().clone();
        });
        let todo_cards = board.read()[&TODO].clone();
        let done_cards = board.read()[&DONE].clone();
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    id: TODO,
                    label: "Todo",
                    "data-test-id": "todo-group",
                    on_reorder,
                    for (pos, id) in todo_cards.into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("Card {id}"),
                            "data-test-id": format!("todo-card-{id}"),
                            "Card {id}"
                        }
                    }
                }
                SortableGroup::<u32> {
                    id: DONE,
                    label: "Done",
                    "data-test-id": "done-group",
                    on_reorder,
                    for (pos, id) in done_cards.into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("Card {id}"),
                            "data-test-id": format!("done-card-{id}"),
                            "Card {id}"
                        }
                    }
                }
            }
        }
    }

    let snapshot = Rc::new(RefCell::new(HashMap::new()));
    let mut dom = TestDom::new_with_props(
        app,
        BoardProps {
            snapshot: snapshot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let mount_rect = |dom: &mut TestDom, id: dioxus::core::ElementId, rect: Rect| {
        let mounted = TestMounted::tracking(Rc::new(Cell::new(rect)), Rc::default());
        let focused = mounted.focused.clone();
        dispatch_mounted(dom, id, mounted);
        focused
    };
    let todo_card = ids.id("todo-card-1");
    mount_rect(
        &mut dom,
        ids.id("todo-group"),
        Rect::new(0.0, 0.0, 120.0, 120.0),
    );
    mount_rect(&mut dom, todo_card, Rect::new(0.0, 0.0, 120.0, 40.0));
    mount_rect(
        &mut dom,
        ids.id("done-group"),
        Rect::new(200.0, 0.0, 120.0, 120.0),
    );
    mount_rect(
        &mut dom,
        ids.id("done-card-2"),
        Rect::new(200.0, 0.0, 120.0, 40.0),
    );
    flush_dom(&mut dom, &mut ids);

    dispatch_focus(&mut dom, todo_card);
    dispatch_key(&mut dom, todo_card, Key::Character(" ".into()));
    flush_dom(&mut dom, &mut ids);
    dispatch_key(&mut dom, todo_card, Key::ArrowDown);
    flush_dom(&mut dom, &mut ids);
    dispatch_key(&mut dom, todo_card, Key::ArrowDown);
    flush_dom(&mut dom, &mut ids);
    dispatch_key(&mut dom, todo_card, Key::Character(" ".into()));
    flush_dom(&mut dom, &mut ids);

    assert!(snapshot.borrow()[&TODO].is_empty(), "Todo must be empty");
    assert!(
        snapshot.borrow()[&DONE].contains(&1),
        "Card 1 must move into Done: {:?}",
        snapshot.borrow()
    );

    let moved_card = ids.id("done-card-1");
    let moved_focus = mount_rect(&mut dom, moved_card, Rect::new(200.0, 40.0, 120.0, 40.0));
    flush_dom(&mut dom, &mut ids);

    assert!(
        moved_focus.get(),
        "cross-group keyboard drop must restore focus to the moved card in Done"
    );
}

#[test]
fn a_cross_group_keyboard_drop_with_an_async_on_reorder_focuses_the_moved_card() {
    const TODO: SortableGroupId = SortableGroupId::new(10);
    const DONE: SortableGroupId = SortableGroupId::new(20);
    type Board = Signal<HashMap<SortableGroupId, Vec<u32>>>;
    thread_local! {
        static PENDING: RefCell<Option<ReorderEvent<u32>>> = const { RefCell::new(None) };
        static BOARD: RefCell<Option<Board>> = const { RefCell::new(None) };
    }

    fn app() -> Element {
        let board = use_signal(|| HashMap::from([(TODO, vec![1u32]), (DONE, vec![2u32])]));
        BOARD.with_borrow_mut(|slot| *slot = Some(board));
        // The app applies the move later, as after a server round trip.
        let on_reorder = move |ev: ReorderEvent<u32>| {
            PENDING.with_borrow_mut(|pending| *pending = Some(ev));
        };
        let todo_cards = board.read()[&TODO].clone();
        let done_cards = board.read()[&DONE].clone();
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    id: TODO,
                    label: "Todo",
                    "data-test-id": "todo-group",
                    on_reorder,
                    for (pos, id) in todo_cards.into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("Card {id}"),
                            "data-test-id": format!("todo-card-{id}"),
                            "Card {id}"
                        }
                    }
                }
                SortableGroup::<u32> {
                    id: DONE,
                    label: "Done",
                    "data-test-id": "done-group",
                    on_reorder,
                    for (pos, id) in done_cards.into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("Card {id}"),
                            "data-test-id": format!("done-card-{id}"),
                            "Card {id}"
                        }
                    }
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let mount_rect = |dom: &mut TestDom, id: dioxus::core::ElementId, rect: Rect| {
        let mounted = TestMounted::tracking(Rc::new(Cell::new(rect)), Rc::default());
        let focused = mounted.focused.clone();
        dispatch_mounted(dom, id, mounted);
        focused
    };
    let todo_card = ids.id("todo-card-1");
    mount_rect(
        &mut dom,
        ids.id("todo-group"),
        Rect::new(0.0, 0.0, 120.0, 120.0),
    );
    let old_focus = mount_rect(&mut dom, todo_card, Rect::new(0.0, 0.0, 120.0, 40.0));
    mount_rect(
        &mut dom,
        ids.id("done-group"),
        Rect::new(200.0, 0.0, 120.0, 120.0),
    );
    mount_rect(
        &mut dom,
        ids.id("done-card-2"),
        Rect::new(200.0, 0.0, 120.0, 40.0),
    );
    flush_dom(&mut dom, &mut ids);

    dispatch_focus(&mut dom, todo_card);
    for key in [
        Key::Character(" ".into()),
        Key::ArrowDown,
        Key::ArrowDown,
        Key::Character(" ".into()),
    ] {
        dispatch_key(&mut dom, todo_card, key);
        flush_dom(&mut dom, &mut ids);
    }
    let event = PENDING
        .with_borrow_mut(Option::take)
        .expect("the drop reported a move");
    assert!(!old_focus.get(), "the card left behind must not take focus");

    let mut board = BOARD.with_borrow(|slot| slot.expect("app mounted"));
    dom.in_runtime(|| apply_group_reorder(&mut board.write(), &event));
    flush_dom(&mut dom, &mut ids);
    let moved_focus = mount_rect(
        &mut dom,
        ids.id("done-card-1"),
        Rect::new(200.0, 40.0, 120.0, 40.0),
    );
    flush_dom(&mut dom, &mut ids);

    assert!(
        moved_focus.get(),
        "the moved card takes focus when it mounts"
    );
}

#[test]
fn sortable_live_region_forwards_as_tag() {
    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                SortableLiveRegion::<u32> { as_tag: ElementTag::Span }
            }
        }
    }
    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(dom.vdom());
    assert!(
        html.contains("<span") && html.contains(r#"role="status""#) && !html.contains("<div"),
        "SortableLiveRegion must forward as_tag: {html}"
    );
}

#[test]
fn slot_targeting_falls_back_to_edge_for_cross_group_drag() {
    const SRC: SortableGroupId = SortableGroupId::new(1);
    const DST: SortableGroupId = SortableGroupId::new(2);

    #[derive(Clone, Props)]
    struct BoardProps {
        board: Rc<RefCell<HashMap<SortableGroupId, Vec<u32>>>>,
    }
    impl PartialEq for BoardProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.board, &other.board)
        }
    }

    fn app(props: BoardProps) -> Element {
        let board = props.board.clone();
        let src = board.borrow()[&SRC].clone();
        let dst = board.borrow()[&DST].clone();
        let on_reorder = use_callback(move |ev: ReorderEvent<u32>| {
            apply_group_reorder(&mut board.borrow_mut(), &ev);
        });
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableGroup::<u32> {
                    id: SRC,
                    label: "src",
                    on_reorder,
                    for (pos, id) in src.into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("src-{id}"),
                            "src-{id}"
                        }
                    }
                }
                SortableGroup::<u32> {
                    id: DST,
                    label: "dst",
                    targeting: SortTargeting::Slot,
                    on_reorder,
                    for (pos, id) in dst.into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{id}",
                            id,
                            position: pos,
                            label: format!("dst-{id}"),
                            "data-test-id": format!("dst-{id}"),
                            "dst-{id}"
                        }
                    }
                }
            }
        }
    }

    let board = Rc::new(RefCell::new(HashMap::from([
        (SRC, vec![10u32, 11]),
        (DST, vec![1u32, 2]),
    ])));
    let mut dom = TestDom::new_with_props(
        app,
        BoardProps {
            board: board.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(dom.vdom(), "src", Rect::new(0.0, 0.0, 120.0, 120.0));
    sim.place_by_label(dom.vdom(), "src-10", Rect::new(0.0, 0.0, 120.0, 40.0));
    sim.place_by_label(dom.vdom(), "src-11", Rect::new(0.0, 40.0, 120.0, 40.0));
    sim.place_by_label(dom.vdom(), "dst", Rect::new(200.0, 0.0, 120.0, 120.0));
    sim.place_by_label(dom.vdom(), "dst-1", Rect::new(200.0, 0.0, 120.0, 40.0));
    sim.place_by_label(dom.vdom(), "dst-2", Rect::new(200.0, 40.0, 120.0, 40.0));

    sim.pick_up(dom.vdom(), SortablePayload::new(SRC, 10, 0));
    sim.move_to(dom.vdom(), Point::new(260.0, 48.0));
    dom.rerender();
    let html = dioxus_ssr::render(dom.vdom());
    let dst2 = opening_tag_for(&html, r#"data-test-id="dst-2""#);
    assert!(dst2.contains(r#"data-edge="top""#), "{dst2}");
    assert!(!dst2.contains("data-drop-target"), "{dst2}");
    sim.release(dom.vdom());
    assert_eq!(board.borrow()[&DST], vec![1, 10, 2]);

    sim.pick_up(dom.vdom(), SortablePayload::new(SRC, 11, 0));
    sim.move_to(dom.vdom(), Point::new(260.0, 75.0));
    dom.rerender();
    let html = dioxus_ssr::render(dom.vdom());
    let dst2 = opening_tag_for(&html, r#"data-test-id="dst-2""#);
    assert!(dst2.contains(r#"data-edge="bottom""#), "{dst2}");
    sim.release(dom.vdom());
    assert_eq!(board.borrow()[&DST], vec![1, 10, 2, 11]);
}

#[test]
fn sortable_item_handle_mode_omits_surface_touch_styles_and_drags_on_touch() {
    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    activation: Some(ActivationPolicy::handle(ActivationConstraint::default())),
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 1u32,
                        position: 0,
                        touch: TouchSense::Auto,
                        "data-test-id": "handle-item",
                        SortableHandle { "data-test-id": "item-handle", "grip" }
                        span { "body" }
                    }
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_dom(&mut dom, &mut ids);

    let html = dioxus_ssr::render(dom.vdom());
    let item_tag = opening_tag_for(&html, r#"data-test-id="handle-item""#);
    assert!(
        !item_tag.contains("touch-action") && !item_tag.contains("user-select"),
        "handle-mode item surface must not emit touch-action or user-select: {item_tag}"
    );

    let handle_id = ids.id("item-handle");
    let item_id = ids.id("handle-item");
    dispatch_pointer(
        &mut dom,
        handle_id,
        "pointerdown",
        TestPointer::touch_down(7, Point::new(10.0, 20.0)),
    );
    flush_dom(&mut dom, &mut ids);
    dispatch_pointer(
        &mut dom,
        item_id,
        "pointermove",
        TestPointer::touch_moved(7, Point::new(10.0, 36.0)),
    );
    flush_dom(&mut dom, &mut ids);

    let active_html = dioxus_ssr::render(dom.vdom());
    let active_tag = opening_tag_for(&active_html, r#"data-test-id="handle-item""#);
    assert!(
        active_tag.contains(r#"data-dragging="true""#),
        "touch on handle must start dragging immediately: {active_tag}"
    );
}

#[test]
fn sortable_collection_forwards_non_default_easing_to_item_transition() {
    const GROUP: SortableGroupId = SortableGroupId::new(40);

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableCollection::<u32> {
                    id: GROUP,
                    label: "col",
                    items: vec![1u32, 2, 3],
                    item_key: move |id: u32| id.to_string(),
                    item_label: move |id: u32| format!("col-{id}"),
                    live_preview: true,
                    transition: Duration::from_millis(150),
                    easing: Easing::CubicBezier(0.2, 0.0, 0.0, 1.0),
                    render: move |id: u32| rsx! { span { "item-{id}" } },
                    on_reorder: move |_| {},
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(dom.vdom(), "col", Rect::new(0.0, 0.0, 200.0, 140.0));
    sim.place_by_label(dom.vdom(), "col-1", Rect::new(0.0, 0.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "col-2", Rect::new(0.0, 44.0, 200.0, 40.0));
    sim.place_by_label(dom.vdom(), "col-3", Rect::new(0.0, 88.0, 200.0, 40.0));

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(100.0, 76.0));
    dom.rerender();

    let html = dioxus_ssr::render(dom.vdom());
    assert!(
        html.contains("transition: transform 150ms cubic-bezier(0.2, 0, 0, 1);"),
        "SortableCollection must forward non-default easing to item transitions: {html}"
    );
}
