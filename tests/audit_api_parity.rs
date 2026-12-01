//! Wave 5 TDD red-phase API parity contract tests covering additive P1/P2
//! improvements across headless hook composition, bridge zones, zone priority,
//! semantic `as_tag` wrappers, `SelectionCount` inside `SortableProvider`,
//! `SortableGroupId` helpers, `DragSim` keyboard/refocus/RTL/world/sortable
//! coverage, actionable `use_sortable_dnd` diagnostics, and `DndPayload`
//! trait-bound uniformity.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::html::MountedData;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, DragSimProbe};

fn flush(dom: &mut VirtualDom) {
    for _ in 0..3 {
        rerender(dom);
    }
}

fn open_tag_with<'a>(html: &'a str, tag: &str, marker: &str) -> &'a str {
    let prefix = format!("<{tag}");
    html.split(&prefix)
        .skip(1)
        .filter(|segment| segment.starts_with(' ') || segment.starts_with('>'))
        .filter_map(|segment| segment.split('>').next())
        .find(|attrs| attrs.contains(marker))
        .unwrap_or_else(|| panic!("missing <{tag} ...> containing {marker:?} in:\n{html}"))
}

// ============================================================================
// 1. Headless hook public composition helpers (Item 3.6.2)
// ============================================================================

#[test]
fn headless_hooks_public_composition_helpers_merge_style_tabindex_onmounted_and_tr_aux() {
    #[derive(Clone, Props)]
    struct TableProps {
        delivered: Rc<RefCell<Vec<DropOutcome<u32>>>>,
    }
    impl PartialEq for TableProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.delivered, &other.delivered)
        }
    }

    #[component]
    fn ComposedTableRow(delivered: Rc<RefCell<Vec<DropOutcome<u32>>>>) -> Element {
        let on_drop = EventHandler::new(move |outcome: DropOutcome<u32>| {
            delivered.borrow_mut().push(outcome);
        });
        let on_click = Callback::new(move |_evt: MouseEvent| {});

        let zone = use_drop_zone_attrs(DropZoneOptions::new(on_drop).with_label("CustomTr"));
        let drag = use_draggable_attrs(
            DraggableOptions::new(10u32)
                .with_as_tag(ElementTag::Tr)
                .with_tabindex(-1)
                .with_on_click(on_click),
        );

        let base_style: &'static str = drag.base_style();
        let combined_style = format!("background: red; {base_style}");
        let mut merged_attrs: Vec<Attribute> = drag.attrs_without_mounted_or_style();
        merged_attrs.extend(zone.data_attrs());
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
        let aux = drag.aux_for_tag(ElementTag::Tr);

        rsx! {
            tr {
                class: "custom-tr",
                style: "{combined_style}",
                onmounted: move |evt: Event<MountedData>| {
                    let mounted = evt.data();
                    zone.on_mounted(mounted.clone());
                    drag.on_mounted(mounted);
                },
                ..merged_attrs,
                {aux}
                td { "Custom Row" }
            }
        }
    }

    #[component]
    fn RoleOverrideItem() -> Element {
        let drag = use_draggable_attrs(DraggableOptions::new(20u32).with_role("option"));
        rsx! {
            div {
                class: "role-override",
                ..drag.attrs(),
                {drag.aux()}
                "Option Item"
            }
        }
    }

    fn app(props: TableProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                table {
                    tbody {
                        ComposedTableRow { delivered: props.delivered }
                    }
                }
                RoleOverrideItem {}
            }
        }
    }

    let delivered = Rc::new(RefCell::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        app,
        TableProps {
            delivered: delivered.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let idle_html = dioxus_ssr::render(&dom);
    let tr_tag = open_tag_with(&idle_html, "tr", r#"class="custom-tr""#);
    assert!(
        tr_tag.contains("background: red;") && tr_tag.contains("touch-action"),
        "merged style must preserve caller background alongside touch-action: <tr {tr_tag}>"
    );
    assert!(
        tr_tag.contains("tabindex=-1") || tr_tag.contains(r#"tabindex="-1""#),
        "explicit tabindex=-1 must be preserved: <tr {tr_tag}>"
    );
    assert!(
        !tr_tag.contains("tabindex=0") && !tr_tag.contains(r#"tabindex="0""#),
        "tabindex=-1 must not be clobbered to 0: <tr {tr_tag}>"
    );
    assert!(
        !tr_tag.contains(r#"role="button""#) && !tr_tag.contains("role=button"),
        "role=\"button\" must not be emitted on <tr>: <tr {tr_tag}>"
    );
    assert!(
        !tr_tag.contains("data-active") && !tr_tag.contains("data-over"),
        "idle <tr> must omit active/over attributes: <tr {tr_tag}>"
    );

    let tbody_slice =
        &idle_html[idle_html.find("<tbody>").unwrap()..idle_html.find("</tbody>").unwrap()];
    assert!(
        !tbody_slice.contains("<div"),
        "composed <tr> inside <tbody> must not emit <div> wrappers: {tbody_slice}"
    );

    let role_tag = open_tag_with(&idle_html, "div", r#"class="role-override""#);
    assert!(
        role_tag.contains(r#"role="option""#),
        "with_role(\"option\") must emit role=\"option\": <div {role_tag}>"
    );

    let mut sim = drag_sim::<u32>();
    let tr_zone = sim.place_by_label(&dom, "CustomTr", Rect::new(0.0, 0.0, 240.0, 40.0));

    sim.pick_up(&dom, 99u32);
    flush(&mut dom);
    let active_html = dioxus_ssr::render(&dom);
    let active_tr = open_tag_with(&active_html, "tr", r#"class="custom-tr""#);
    assert!(
        active_tr.contains(r#"data-active="true""#) && !active_tr.contains("data-over"),
        "dragging must emit data-active=\"true\" without data-over before hover: <tr {active_tr}>"
    );

    sim.move_to(&dom, Point::new(120.0, 20.0));
    flush(&mut dom);
    let over_html = dioxus_ssr::render(&dom);
    let over_tr = open_tag_with(&over_html, "tr", r#"class="custom-tr""#);
    assert!(
        over_tr.contains(r#"data-active="true""#) && over_tr.contains(r#"data-over="true""#),
        "hovering custom <tr> must emit data-active and data-over: <tr {over_tr}>"
    );

    assert_eq!(sim.release(&dom), Some(tr_zone));
    flush(&mut dom);

    let outcomes = delivered.borrow();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].payload, 99u32);
    assert_eq!(outcomes[0].to, tr_zone);
}

// ============================================================================
// 2. BridgeDropZone, bridge_drop_zone!, and BridgeWorld (Items 3.4.1, 3.4.2, 3.6.1)
// ============================================================================

dioxus_dnd::bridge_drop_zone!(pub ParityBridge {
    (u32, accepts_a, on_drop_a),
    (String, accepts_b, on_drop_b),
});

#[test]
fn bridge_drop_zone_macro_and_world_support_data_rejected_priority_and_as_tag() {
    const BRIDGE_ID: ZoneId = ZoneId::new(101);
    const LOW_OVERLAP_BRIDGE_ID: ZoneId = ZoneId::new(102);
    const MACRO_ID: ZoneId = ZoneId::new(103);
    const LOW_OVERLAP_MACRO_ID: ZoneId = ZoneId::new(104);
    const WORLD_PROBE_ID: ZoneId = ZoneId::new(105);

    #[derive(Clone, Props)]
    struct BridgeProps {
        drops: Rc<RefCell<Vec<(&'static str, u32)>>>,
        world_state: Rc<Cell<BridgeWorld>>,
    }
    impl PartialEq for BridgeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.drops, &other.drops)
                && Rc::ptr_eq(&self.world_state, &other.world_state)
        }
    }

    #[component]
    fn WorldRejectProbe(
        drops: Rc<RefCell<Vec<(&'static str, u32)>>>,
        world_state: Rc<Cell<BridgeWorld>>,
    ) -> Element {
        let geometry = use_hook(BridgeGeometry::default);
        let accepts = Callback::new(|value: u32| value >= 10);
        let on_drop = EventHandler::new(move |outcome: DropOutcome<u32>| {
            drops.borrow_mut().push(("world_probe", outcome.payload));
        });
        let world = use_bridge_world::<u32>(
            WORLD_PROBE_ID,
            None,
            Some("WorldProbe".to_string()),
            Some(accepts),
            on_drop,
            geometry,
        );
        world_state.set(world);
        rsx! {
            div {
                class: "world-probe",
                "data-rejected": if world.rejected { "true" },
                "world probe"
            }
        }
    }

    fn app(props: BridgeProps) -> Element {
        let d_bridge = props.drops.clone();
        let d_low_a = props.drops.clone();
        let d_macro = props.drops.clone();
        let d_low_b = props.drops.clone();
        let d_world = props.drops.clone();
        rsx! {
            DndProvider::<u32> {
                DndProvider::<String> {
                    DragSimProbe::<u32> {}
                    BridgeDropZone::<u32, String> {
                        id: BRIDGE_ID,
                        priority: 10,
                        as_tag: ElementTag::Section,
                        class: "bridge-sec",
                        accepts_a: move |v: u32| v >= 10,
                        on_drop_a: move |o: DropOutcome<u32>| {
                            d_bridge.borrow_mut().push(("bridge", o.payload));
                        },
                        on_drop_b: move |_: DropOutcome<String>| {},
                        "bridge section"
                    }
                    DropZone::<u32> {
                        id: LOW_OVERLAP_BRIDGE_ID,
                        priority: 0,
                        class: "low-overlap-bridge",
                        on_drop: move |o: DropOutcome<u32>| {
                            d_low_a.borrow_mut().push(("low_bridge", o.payload));
                        },
                        "low overlap bridge"
                    }
                    ParityBridge {
                        id: MACRO_ID,
                        priority: 10,
                        as_tag: ElementTag::Article,
                        class: "bridge-art",
                        accepts_a: move |v: u32| v >= 10,
                        on_drop_a: move |o: DropOutcome<u32>| {
                            d_macro.borrow_mut().push(("macro", o.payload));
                        },
                        on_drop_b: move |_: DropOutcome<String>| {},
                        "macro article"
                    }
                    DropZone::<u32> {
                        id: LOW_OVERLAP_MACRO_ID,
                        priority: 0,
                        class: "low-overlap-macro",
                        on_drop: move |o: DropOutcome<u32>| {
                            d_low_b.borrow_mut().push(("low_macro", o.payload));
                        },
                        "low overlap macro"
                    }
                    WorldRejectProbe {
                        drops: d_world,
                        world_state: props.world_state,
                    }
                }
            }
        }
    }

    let drops = Rc::new(RefCell::new(Vec::new()));
    let world_state = Rc::new(Cell::new(BridgeWorld::default()));
    let mut dom = VirtualDom::new_with_props(
        app,
        BridgeProps {
            drops: drops.clone(),
            world_state: world_state.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    // 1. Semantic tags: BridgeDropZone renders <section>, ParityBridge renders <article>.
    let idle_html = dioxus_ssr::render(&dom);
    let sec_idle = open_tag_with(&idle_html, "section", r#"class="bridge-sec""#);
    let art_idle = open_tag_with(&idle_html, "article", r#"class="bridge-art""#);
    assert!(
        !sec_idle.contains("data-rejected") && !art_idle.contains("data-rejected"),
        "idle bridge zones must omit data-rejected: {idle_html}"
    );
    assert!(!world_state.get().rejected);

    let mut sim = drag_sim::<u32>();
    let bridge_rect = Rect::new(0.0, 0.0, 120.0, 80.0);
    let macro_rect = Rect::new(200.0, 0.0, 120.0, 80.0);
    let world_rect = Rect::new(400.0, 0.0, 120.0, 80.0);
    sim.place(&dom, BRIDGE_ID, bridge_rect);
    sim.place(&dom, LOW_OVERLAP_BRIDGE_ID, bridge_rect);
    sim.place(&dom, MACRO_ID, macro_rect);
    sim.place(&dom, LOW_OVERLAP_MACRO_ID, macro_rect);
    sim.place(&dom, WORLD_PROBE_ID, world_rect);

    // 2. Priority: higher-priority BridgeDropZone (10) beats later-mounted DropZone (0).
    sim.pick_up(&dom, 42u32);
    sim.move_to(&dom, Point::new(60.0, 40.0));
    flush(&mut dom);
    let accepted_sec_html = dioxus_ssr::render(&dom);
    let accepted_sec = open_tag_with(&accepted_sec_html, "section", r#"class="bridge-sec""#);
    assert!(
        accepted_sec.contains(r#"data-over="true""#)
            && accepted_sec.contains(r#"data-active="true""#)
            && !accepted_sec.contains("data-rejected"),
        "accepted hover on BridgeDropZone must omit data-rejected: <section {accepted_sec}>"
    );
    assert_eq!(sim.release(&dom), Some(BRIDGE_ID));
    flush(&mut dom);

    // Priority on macro-generated ParityBridge (10) also beats later-mounted DropZone (0).
    sim.pick_up(&dom, 43u32);
    sim.move_to(&dom, Point::new(260.0, 40.0));
    flush(&mut dom);
    let accepted_art_html = dioxus_ssr::render(&dom);
    let accepted_art = open_tag_with(&accepted_art_html, "article", r#"class="bridge-art""#);
    assert!(
        accepted_art.contains(r#"data-over="true""#)
            && accepted_art.contains(r#"data-active="true""#)
            && !accepted_art.contains("data-rejected"),
        "accepted hover on ParityBridge must omit data-rejected: <article {accepted_art}>"
    );
    assert_eq!(sim.release(&dom), Some(MACRO_ID));
    flush(&mut dom);

    assert_eq!(*drops.borrow(), vec![("bridge", 42), ("macro", 43)]);

    // 3. Rejection: payload 1 fails `accepts_a` (v >= 10) -> data-rejected="true" + world.rejected.
    sim.pick_up(&dom, 1u32);

    // Hover BridgeDropZone -> data-rejected="true".
    sim.move_to(&dom, Point::new(60.0, 40.0));
    flush(&mut dom);
    let rej_sec_html = dioxus_ssr::render(&dom);
    let rej_sec = open_tag_with(&rej_sec_html, "section", r#"class="bridge-sec""#);
    assert!(
        rej_sec.contains(r#"data-rejected="true""#)
            && !rej_sec.contains("data-over")
            && !rej_sec.contains("data-active"),
        "rejected hover on BridgeDropZone must emit data-rejected=\"true\": <section {rej_sec}>"
    );

    // Move to ParityBridge -> BridgeDropZone clears data-rejected, ParityBridge sets it.
    sim.move_to(&dom, Point::new(260.0, 40.0));
    flush(&mut dom);
    let rej_art_html = dioxus_ssr::render(&dom);
    let left_sec = open_tag_with(&rej_art_html, "section", r#"class="bridge-sec""#);
    let rej_art = open_tag_with(&rej_art_html, "article", r#"class="bridge-art""#);
    assert!(
        !left_sec.contains("data-rejected"),
        "leaving BridgeDropZone must clear data-rejected: <section {left_sec}>"
    );
    assert!(
        rej_art.contains(r#"data-rejected="true""#)
            && !rej_art.contains("data-over")
            && !rej_art.contains("data-active"),
        "rejected hover on ParityBridge must emit data-rejected=\"true\": <article {rej_art}>"
    );

    // Move to use_bridge_world probe -> world.rejected == true, ParityBridge clears data-rejected.
    sim.move_to(&dom, Point::new(460.0, 40.0));
    flush(&mut dom);
    let rej_world_html = dioxus_ssr::render(&dom);
    let left_art = open_tag_with(&rej_world_html, "article", r#"class="bridge-art""#);
    assert!(
        !left_art.contains("data-rejected"),
        "leaving ParityBridge must clear data-rejected: <article {left_art}>"
    );
    assert!(
        world_state.get().rejected,
        "use_bridge_world must report world.rejected == true while hovered by rejected payload"
    );
    assert!(!world_state.get().over && !world_state.get().active);

    // Leave all zones -> world.rejected clears to false.
    sim.move_to(&dom, Point::new(900.0, 900.0));
    flush(&mut dom);
    assert!(
        !world_state.get().rejected,
        "use_bridge_world must clear world.rejected after pointer leaves"
    );
    sim.cancel(&dom);

    // Accepted hover on use_bridge_world -> active & over true, rejected false.
    sim.pick_up(&dom, 42u32);
    sim.move_to(&dom, Point::new(460.0, 40.0));
    flush(&mut dom);
    let accepted_world = world_state.get();
    assert!(
        accepted_world.active && accepted_world.over && !accepted_world.rejected,
        "accepted hover on use_bridge_world must set active/over without rejected: {accepted_world:?}"
    );
    sim.cancel(&dom);
}

// ============================================================================
// 3. Priority prop on TreeNodeTarget, SortableGroup, SortableCollection (Item 3.4.2)
// ============================================================================

#[test]
fn priority_prop_works_on_tree_node_target_sortable_group_and_sortable_collection() {
    // Part A: overlapping TreeNodeTarget<u64> rows.
    {
        #[derive(Clone, Props)]
        struct TreePrioProps {
            events: Rc<RefCell<Vec<TreeDropEvent<u64>>>>,
        }
        impl PartialEq for TreePrioProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.events, &other.events)
            }
        }

        fn tree_app(props: TreePrioProps) -> Element {
            let ev_high = props.events.clone();
            let ev_low = props.events.clone();
            rsx! {
                DndProvider::<u64> {
                    DragSimProbe::<u64> {}
                    TreeNodeTarget::<u64> {
                        node: NodeId::new(1),
                        label: "HighTree",
                        priority: 10,
                        on_drop: move |ev: TreeDropEvent<u64>| ev_high.borrow_mut().push(ev),
                        "High"
                    }
                    TreeNodeTarget::<u64> {
                        node: NodeId::new(2),
                        label: "LowTree",
                        priority: 0,
                        on_drop: move |ev: TreeDropEvent<u64>| ev_low.borrow_mut().push(ev),
                        "Low"
                    }
                }
            }
        }

        let events = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            tree_app,
            TreePrioProps {
                events: events.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<u64>();
        let overlap = Rect::new(0.0, 0.0, 200.0, 40.0);
        let high_zone = sim.place_by_label(&dom, "HighTree", overlap);
        let _low_zone = sim.place_by_label(&dom, "LowTree", overlap);

        sim.pick_up(&dom, 99u64);
        sim.move_to(&dom, Point::new(100.0, 20.0));
        assert_eq!(sim.release(&dom), Some(high_zone));
        flush(&mut dom);

        let recorded = events.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].target, NodeId::new(1));
        assert_eq!(recorded[0].payload, 99u64);
    }

    // Part B1: overlapping SortableGroup<u32> containers.
    {
        const HIGH_GROUP: SortableGroupId = SortableGroupId::new(201);
        const LOW_GROUP: SortableGroupId = SortableGroupId::new(202);
        const SRC_GROUP: SortableGroupId = SortableGroupId::new(299);

        #[derive(Clone, Props)]
        struct GroupPrioProps {
            events: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        }
        impl PartialEq for GroupPrioProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.events, &other.events)
            }
        }

        fn group_app(props: GroupPrioProps) -> Element {
            let ev_high = props.events.clone();
            let ev_low = props.events.clone();
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableGroup::<u32> {
                        id: HIGH_GROUP,
                        label: "HighGroup",
                        priority: 10,
                        on_reorder: move |ev: ReorderEvent<u32>| ev_high.borrow_mut().push(ev),
                        "High Group"
                    }
                    SortableGroup::<u32> {
                        id: LOW_GROUP,
                        label: "LowGroup",
                        priority: 0,
                        on_reorder: move |ev: ReorderEvent<u32>| ev_low.borrow_mut().push(ev),
                        "Low Group"
                    }
                }
            }
        }

        let events = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            group_app,
            GroupPrioProps {
                events: events.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        let overlap = Rect::new(0.0, 0.0, 240.0, 200.0);
        let high_zone = sim.place_by_label(&dom, "HighGroup", overlap);
        let _low_zone = sim.place_by_label(&dom, "LowGroup", overlap);

        sim.pick_up(&dom, SortablePayload::new(SRC_GROUP, 7u32, 0));
        sim.move_to(&dom, Point::new(120.0, 120.0));
        assert_eq!(sim.release(&dom), Some(high_zone));
        flush(&mut dom);

        let recorded = events.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].to_group, HIGH_GROUP);
        assert_eq!(recorded[0].active, 7u32);
        assert_eq!(recorded[0].target, DropPlacement::Append);
    }

    // Part B2: overlapping SortableCollection<u32> containers.
    {
        const HIGH_COL: SortableGroupId = SortableGroupId::new(211);
        const LOW_COL: SortableGroupId = SortableGroupId::new(212);
        const SRC_COL: SortableGroupId = SortableGroupId::new(298);

        #[derive(Clone, Props)]
        struct ColPrioProps {
            events: Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        }
        impl PartialEq for ColPrioProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.events, &other.events)
            }
        }

        fn col_app(props: ColPrioProps) -> Element {
            let ev_high = props.events.clone();
            let ev_low = props.events.clone();
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableCollection::<u32> {
                        id: HIGH_COL,
                        label: "HighCol",
                        priority: 10,
                        items: vec![1u32],
                        render: move |id: u32| rsx! { "High-{id}" },
                        item_key: move |id: u32| format!("high-{id}"),
                        on_reorder: move |ev: ReorderEvent<u32>| ev_high.borrow_mut().push(ev),
                    }
                    SortableCollection::<u32> {
                        id: LOW_COL,
                        label: "LowCol",
                        priority: 0,
                        items: vec![2u32],
                        render: move |id: u32| rsx! { "Low-{id}" },
                        item_key: move |id: u32| format!("low-{id}"),
                        on_reorder: move |ev: ReorderEvent<u32>| ev_low.borrow_mut().push(ev),
                    }
                }
            }
        }

        let events = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            col_app,
            ColPrioProps {
                events: events.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        let overlap = Rect::new(0.0, 0.0, 240.0, 200.0);
        let high_col_zone = sim.place_by_label(&dom, "HighCol", overlap);
        let _low_col_zone = sim.place_by_label(&dom, "LowCol", overlap);

        sim.pick_up(&dom, SortablePayload::new(SRC_COL, 8u32, 0));
        sim.move_to(&dom, Point::new(120.0, 160.0));
        assert_eq!(sim.release(&dom), Some(high_col_zone));
        flush(&mut dom);

        let recorded = events.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].to_group, HIGH_COL);
        assert_eq!(recorded[0].active, 8u32);
        assert_eq!(recorded[0].target, DropPlacement::Append);
    }
}

// ============================================================================
// 4. SortableCollection `item_label` prop (Item 4.4.1)
// ============================================================================

#[test]
fn sortable_collection_item_label_enables_drag_sim_place_by_label() {
    const BOARD_GROUP: SortableGroupId = SortableGroupId::new(301);

    fn app() -> Element {
        let mut items = use_signal(|| vec![1u32, 2]);
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SortableCollection::<u32> {
                    id: BOARD_GROUP,
                    label: "Board",
                    items: items.read().clone(),
                    render: move |id: u32| rsx! { "Item-{id}" },
                    item_key: move |id: u32| id.to_string(),
                    item_label: move |id: u32| format!("Card {id}"),
                    on_reorder: move |ev: ReorderEvent<u32>| {
                        apply_reorder(&mut items.write(), &ev);
                    },
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let _card1 = sim.place_by_label(&dom, "Card 1", Rect::new(0.0, 0.0, 200.0, 40.0));
    let card2 = sim.place_by_label(&dom, "Card 2", Rect::new(0.0, 40.0, 200.0, 40.0));

    sim.pick_up(&dom, SortablePayload::new(BOARD_GROUP, 1, 0));
    sim.move_to(&dom, Point::new(100.0, 75.0));
    assert_eq!(sim.release(&dom), Some(card2));
    flush(&mut dom);

    let html = dioxus_ssr::render(&dom);
    let pos2 = html.find("Item-2").expect("Item-2 rendered");
    let pos1 = html.find("Item-1").expect("Item-1 rendered");
    assert!(pos2 < pos1, "expected [2, 1] after reorder: {html}");
}

// ============================================================================
// 5. FlipItem and SelectableDraggable `as_tag` (Item 3.6.1)
// ============================================================================

#[test]
fn flip_item_and_selectable_draggable_support_as_tag() {
    fn app() -> Element {
        let selection = use_selection::<u32>();
        rsx! {
            DndProvider::<Vec<u32>> {
                ul {
                    class: "flip-list",
                    FlipItem {
                        epoch: 0,
                        as_tag: ElementTag::Li,
                        class: "flip-li",
                        "row"
                    }
                }
                ul {
                    class: "sel-list",
                    SelectableDraggable::<u32> {
                        item: 1,
                        selection,
                        as_tag: ElementTag::Li,
                        class: "sel-li",
                        "sel"
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let html = dioxus_ssr::render(&dom);
    let flip_tag = open_tag_with(&html, "li", r#"class="flip-li""#);
    assert!(
        flip_tag.contains("data-dnd-motion"),
        "FlipItem <li> must preserve data-dnd-motion: <li {flip_tag}>"
    );
    let sel_tag = open_tag_with(&html, "li", r#"class="sel-li""#);
    assert!(
        !sel_tag.contains("data-selected"),
        "unselected SelectableDraggable <li> must omit data-selected: <li {sel_tag}>"
    );
    assert!(
        html.contains(r#"<ul class="flip-list"><li "#) && html.contains(">row</li></ul>"),
        "FlipItem must render directly as <li> inside <ul>: {html}"
    );
    assert!(
        html.contains(r#"<ul class="sel-list"><li "#) && html.contains("sel"),
        "SelectableDraggable must render directly as <li> inside <ul>: {html}"
    );
}

// ============================================================================
// 6. SelectionCount inside SortableProvider + SortableOverlay (Item 3.3.1 / 3.5b)
// ============================================================================

#[test]
fn selection_count_works_inside_sortable_provider_and_sortable_overlay() {
    const SEL_GROUP: SortableGroupId = SortableGroupId::new(401);
    let expected_three = (DndStrings::default().selection_count)(3);
    let expected_two = (DndStrings::default().selection_count)(2);

    // Part A: SortableProvider::<u32> + SortableGroup { selection } + SortableOverlay { SelectionCount }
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

        let mut dom = VirtualDom::new(sortable_app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.pick_up(
            &dom,
            SortablePayload::new(SEL_GROUP, 1, 0).with_selected(vec![1, 2, 3]),
        );
        flush(&mut dom);

        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains(&expected_three),
            "SelectionCount inside SortableOverlay must render {expected_three:?}: {html}"
        );
        sim.cancel(&dom);
    }

    // Part B: backwards compatibility inside DndProvider::<Vec<u32>> + DragOverlay::<Vec<u32>>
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

        let mut dom = VirtualDom::new(vec_app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<Vec<u32>>();
        sim.pick_up(&dom, vec![10u32, 20u32]);
        flush(&mut dom);

        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains(&expected_two),
            "SelectionCount inside DndProvider<Vec<u32>> must render {expected_two:?}: {html}"
        );
        sim.cancel(&dom);
    }
}

// ============================================================================
// 7. SortableGroupId::as_u64 and is_auto (Item 4.5)
// ============================================================================

#[test]
fn sortable_group_id_exposes_as_u64_and_is_auto() {
    let explicit = SortableGroupId::new(42);
    assert_eq!(explicit.as_u64(), 42);
    assert!(!explicit.is_auto());
    assert_eq!(explicit.get(), 42);

    let auto = SortableGroupId::auto();
    assert!(auto.is_auto());
    assert!(auto.as_u64() >= (1u64 << 32));
    assert_eq!(auto.as_u64(), auto.get());
}

// ============================================================================
// 8. DragSim keyboard effect, refocus, RTL, DndWorld, SortableGroup (Item 4.4.2)
// ============================================================================

#[test]
fn drag_sim_keyboard_effect_refocus_rtl_world_and_sortable_group() {
    // Part A: pick_up_keyboard_as + claim_refocus on copy-only DropZone.
    {
        #[derive(Clone, Props)]
        struct CopyProps {
            outcomes: Rc<RefCell<Vec<DropOutcome<u32>>>>,
        }
        impl PartialEq for CopyProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.outcomes, &other.outcomes)
            }
        }

        fn copy_app(props: CopyProps) -> Element {
            let outcomes = props.outcomes.clone();
            rsx! {
                DndProvider::<u32> {
                    DragSimProbe::<u32> {}
                    DropZone::<u32> {
                        label: "CopyBin",
                        allowed_effects: DropEffects::COPY,
                        on_drop: move |o: DropOutcome<u32>| outcomes.borrow_mut().push(o),
                        "CopyBin"
                    }
                }
            }
        }

        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            copy_app,
            CopyProps {
                outcomes: outcomes.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<u32>();
        let copy_zone = sim.place_by_label(&dom, "CopyBin", Rect::new(0.0, 0.0, 160.0, 40.0));

        sim.pick_up_keyboard_as(&dom, 77, None, DropEffect::Copy, Some("Doc"));
        assert!(sim.announcement(&dom).contains("Doc"));
        assert_eq!(sim.key_next(&dom), Some(copy_zone));
        assert_eq!(sim.drop_keyboard(&dom), Some(copy_zone));
        flush(&mut dom);

        let recorded = outcomes.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].payload, 77);
        assert_eq!(recorded[0].effect, DropEffect::Copy);
        assert_eq!(recorded[0].mode, DragMode::Keyboard);

        assert!(
            sim.claim_refocus(&dom, &77),
            "first claim_refocus after keyboard drop must return true"
        );
        assert!(
            !sim.claim_refocus(&dom, &77),
            "second claim_refocus must return false once consumed"
        );
    }

    // Part B: Direction::Rtl visits right zone before left zone on the same row.
    {
        fn rtl_app() -> Element {
            rsx! {
                DndProvider::<u32> {
                    dir: Direction::Rtl,
                    DragSimProbe::<u32> {}
                    DropZone::<u32> {
                        label: "Left",
                        on_drop: move |_| {},
                        "Left"
                    }
                    DropZone::<u32> {
                        label: "Right",
                        on_drop: move |_| {},
                        "Right"
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(rtl_app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<u32>();
        let left = sim.place_by_label(&dom, "Left", Rect::new(0.0, 0.0, 120.0, 40.0));
        let right = sim.place_by_label(&dom, "Right", Rect::new(200.0, 0.0, 120.0, 40.0));

        sim.pick_up_keyboard(&dom, 1, None);
        assert_eq!(sim.key_next(&dom), Some(right));
        assert_eq!(sim.key_next(&dom), Some(left));
        sim.cancel_keyboard(&dom);
    }

    // Part C: DndWorld<u32> keyboard drop succeeds and records DragCompletion::Dropped.
    {
        #[derive(Clone, Props)]
        struct WorldKbProps {
            outcomes: Rc<RefCell<Vec<DropOutcome<u32>>>>,
        }
        impl PartialEq for WorldKbProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.outcomes, &other.outcomes)
            }
        }

        fn world_app(props: WorldKbProps) -> Element {
            let _world = use_dnd_world::<u32>();
            let outcomes = props.outcomes.clone();
            rsx! {
                DndProvider::<u32> {
                    DragSimProbe::<u32> {}
                    DropZone::<u32> {
                        label: "WorldTarget",
                        on_drop: move |o: DropOutcome<u32>| outcomes.borrow_mut().push(o),
                        "WorldTarget"
                    }
                }
            }
        }

        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            world_app,
            WorldKbProps {
                outcomes: outcomes.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<u32>();
        let target = sim.place_by_label(&dom, "WorldTarget", Rect::new(0.0, 0.0, 160.0, 40.0));

        sim.pick_up_keyboard(&dom, 55, None);
        assert_eq!(sim.key_next(&dom), Some(target));
        assert_eq!(sim.drop_keyboard(&dom), Some(target));
        flush(&mut dom);

        assert_eq!(sim.completions(&dom), vec![DragCompletion::Dropped]);
        let recorded = outcomes.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].payload, 55);
        assert_eq!(recorded[0].to, target);
    }

    // Part D: SortableGroup keyboard reorder of [1, 2, 3].
    {
        const KB_GROUP: SortableGroupId = SortableGroupId::new(501);

        #[derive(Clone, Props)]
        struct SortKbProps {
            order_mirror: Rc<RefCell<Vec<u32>>>,
        }
        impl PartialEq for SortKbProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.order_mirror, &other.order_mirror)
            }
        }

        fn sortable_kb_app(props: SortKbProps) -> Element {
            let mut items = use_signal(|| vec![1u32, 2, 3]);
            let mirror = props.order_mirror.clone();
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableGroup::<u32> {
                        id: KB_GROUP,
                        label: "KbGroup",
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            apply_reorder(&mut items.write(), &ev);
                            *mirror.borrow_mut() = items.peek().clone();
                        },
                        for (pos, id) in items.read().iter().copied().enumerate() {
                            SortableItem::<u32> {
                                key: "{id}",
                                id,
                                position: pos,
                                label: format!("Row {id}"),
                                "Row-{id}"
                            }
                        }
                    }
                }
            }
        }

        let order_mirror = Rc::new(RefCell::new(vec![1u32, 2, 3]));
        let mut dom = VirtualDom::new_with_props(
            sortable_kb_app,
            SortKbProps {
                order_mirror: order_mirror.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        let group_zone = sim.place_by_label(&dom, "KbGroup", Rect::new(0.0, 0.0, 200.0, 120.0));
        let _row1 = sim.place_by_label(&dom, "Row 1", Rect::new(0.0, 0.0, 200.0, 40.0));
        let row2 = sim.place_by_label(&dom, "Row 2", Rect::new(0.0, 40.0, 200.0, 40.0));
        let _row3 = sim.place_by_label(&dom, "Row 3", Rect::new(0.0, 80.0, 200.0, 40.0));

        sim.pick_up_keyboard(&dom, SortablePayload::new(KB_GROUP, 1, 0), Some(group_zone));
        assert_eq!(sim.key_next(&dom), Some(group_zone));
        assert_eq!(sim.key_next(&dom), Some(row2));
        assert_eq!(sim.drop_keyboard(&dom), Some(row2));
        flush(&mut dom);

        assert_eq!(*order_mirror.borrow(), vec![2, 1, 3]);
        assert_eq!(sim.completions(&dom), vec![DragCompletion::Dropped]);
    }
}

// ============================================================================
// 9. use_sortable_dnd reverse probe panic inside DndProvider (Item 4.1)
// ============================================================================

#[test]
#[should_panic(expected = "DndProvider")]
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
    let mut dom = VirtualDom::new_with_props(
        app,
        ScopeProps {
            scope_slot: scope_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    let child_scope = scope_slot.get().expect("child scope mounted");

    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dom.in_scope(child_scope, || {
            let _ = use_sortable_dnd::<u32>();
        });
    }))
    .expect_err("use_sortable_dnd::<u32>() inside DndProvider::<u32> must panic");
    let msg = err
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| err.downcast_ref::<&'static str>().copied())
        .unwrap_or("");
    if !msg.contains("SortableProvider") || !msg.contains("u32") {
        panic!("panic message missing expected context details: {msg}");
    }
    std::panic::resume_unwind(err);
}

// ============================================================================
// 10. Remaining components and hooks accept `<T: DndPayload>` bounds (Item 4.2)
// ============================================================================

#[derive(Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
struct MinimalPayload(u32);

#[component]
fn GenericBridgeWorldProbe<T: DndPayload>(
    #[props(default)] phantom: std::marker::PhantomData<T>,
) -> Element {
    let _ = phantom;
    let zone_id = use_zone_id();
    let geometry = use_hook(BridgeGeometry::default);
    let on_drop = EventHandler::new(move |_outcome: DropOutcome<T>| {});
    let _world = use_bridge_world::<T>(zone_id, None, None, None, on_drop, geometry);
    rsx! { span { "bridge-ok" } }
}

#[component]
fn GenericSelectableProbe<T: DndPayload>(item: T) -> Element {
    let selection = use_selection::<T>();
    rsx! {
        SelectableDraggable::<T> {
            item,
            selection,
            "selectable-ok"
        }
        SelectionCount::<T> {}
    }
}

#[cfg(feature = "serde")]
#[component]
fn GenericTypedTransportProbe<T: DndPayload + serde::Serialize + serde::de::DeserializeOwned>(
    payload: T,
) -> Element {
    rsx! {
        TypedDragSource::<T> {
            payload,
            "typed-source-ok"
        }
        TypedDropZone::<T> {
            on_drop: move |_drop: TypedDrop<T>| {},
            "typed-zone-ok"
        }
    }
}

#[cfg(feature = "desktop")]
#[component]
fn GenericDragBridgeProbe<T: DndPayload>(
    #[props(default)] phantom: std::marker::PhantomData<T>,
) -> Element {
    let _ = phantom;
    rsx! {
        dioxus_dnd::desktop::DragBridge::<T> {}
    }
}

#[test]
fn remaining_components_and_hooks_accept_dnd_payload_bounds() {
    fn app() -> Element {
        rsx! {
            DndProvider::<MinimalPayload> {
                GenericBridgeWorldProbe::<MinimalPayload> {}
                {
                    #[cfg(feature = "desktop")]
                    {
                        rsx! { GenericDragBridgeProbe::<MinimalPayload> {} }
                    }
                    #[cfg(not(feature = "desktop"))]
                    {
                        rsx! {}
                    }
                }
            }
            DndProvider::<Vec<MinimalPayload>> {
                GenericSelectableProbe::<MinimalPayload> {
                    item: MinimalPayload(7),
                }
            }
            {
                #[cfg(feature = "serde")]
                {
                    rsx! {
                        GenericTypedTransportProbe::<MinimalPayload> {
                            payload: MinimalPayload(9),
                        }
                    }
                }
                #[cfg(not(feature = "serde"))]
                {
                    rsx! {}
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("bridge-ok"), "{html}");
    assert!(html.contains("selectable-ok"), "{html}");
    #[cfg(feature = "serde")]
    {
        assert!(html.contains("typed-source-ok"), "{html}");
        assert!(html.contains("typed-zone-ok"), "{html}");
    }
}
