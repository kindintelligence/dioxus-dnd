//! `TreeNodeTarget` and `apply_tree_drop`: cycle rejection, spring expand,
//! X-offset outdent (RTL too) and subtree moves.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

#[test]
fn apply_tree_drop_preserves_dfs_preorder_subtrees_and_detects_sibling_noops() {
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Row {
        id: NodeId,
        parent: Option<NodeId>,
    }

    fn base_tree() -> Vec<Row> {
        vec![
            Row {
                id: NodeId(1),
                parent: None,
            },
            Row {
                id: NodeId(2),
                parent: Some(NodeId(1)),
            },
            Row {
                id: NodeId(3),
                parent: Some(NodeId(2)),
            },
            Row {
                id: NodeId(4),
                parent: Some(NodeId(2)),
            },
            Row {
                id: NodeId(5),
                parent: Some(NodeId(1)),
            },
            Row {
                id: NodeId(6),
                parent: None,
            },
        ]
    }

    fn run_drop(nodes: &mut Vec<Row>, ev: &TreeDropEvent<NodeId>) -> TreeDropOutcome {
        apply_tree_drop(
            nodes,
            ev,
            |&id| id,
            |n| n.id,
            |n| n.parent,
            |n, p| n.parent = p,
        )
    }

    let mut nodes = base_tree();
    let expected = nodes.clone();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(5), NodeId(2), DropIntent::After)
        ),
        TreeDropOutcome::NoOp,
        "5 After(2) must be a NoOp"
    );
    assert_eq!(nodes, expected);

    let mut nodes = base_tree();
    let expected = nodes.clone();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(2), NodeId(5), DropIntent::Before)
        ),
        TreeDropOutcome::NoOp,
        "2 Before(5) must be a NoOp"
    );
    assert_eq!(nodes, expected);

    let mut nodes = base_tree();
    let expected = nodes.clone();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(5), NodeId(1), DropIntent::Into)
        ),
        TreeDropOutcome::NoOp,
        "5 Into(1) must be a NoOp"
    );
    assert_eq!(nodes, expected);

    let mut nodes = base_tree();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(2), NodeId(5), DropIntent::After)
        ),
        TreeDropOutcome::Applied
    );
    let ids: Vec<u64> = nodes.iter().map(|n| n.id.as_u64()).collect();
    assert_eq!(
        ids,
        vec![1, 5, 2, 3, 4, 6],
        "2 After(5) must move entire subtree [2, 3, 4] intact after 5"
    );
    assert_eq!(nodes[2].parent, Some(NodeId(1)));
    assert_eq!(nodes[3].parent, Some(NodeId(2)));
    assert_eq!(nodes[4].parent, Some(NodeId(2)));

    // 4's depth-1 ancestor is 2.
    let mut nodes = base_tree();
    assert_eq!(
        run_drop(
            &mut nodes,
            &TreeDropEvent::new(NodeId(3), NodeId(4), DropIntent::After).with_target_depth(Some(1)),
        ),
        TreeDropOutcome::Applied
    );
    let ids: Vec<u64> = nodes.iter().map(|n| n.id.as_u64()).collect();
    assert_eq!(
        ids,
        vec![1, 2, 4, 3, 5, 6],
        "outdenting 3 After(4) to depth 1 must place 3 after 2's subtree [2, 4]"
    );
    assert_eq!(nodes[3].id, NodeId(3));
    assert_eq!(nodes[3].parent, Some(NodeId(1)));
}

#[test]
fn tree_node_target_rtl_x_offset_and_expand_timer_ordering_and_post_render_refresh() {
    let dropped_depth = Rc::new(Cell::new(None::<Option<usize>>));
    #[derive(Clone, Props)]
    struct RtlProps {
        dropped_depth: Rc<Cell<Option<Option<usize>>>>,
    }
    impl PartialEq for RtlProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dropped_depth, &other.dropped_depth)
        }
    }
    fn rtl_app(props: RtlProps) -> Element {
        let dropped_depth = props.dropped_depth.clone();
        rsx! {
            DndProvider::<u64> {
                dir: Direction::Rtl,
                DragSimProbe::<u64> {}
                TreeNodeTarget::<u64> {
                    node: NodeId::new(10),
                    depth: Some(2),
                    indent_width: Some(16.0),
                    label: "rtl-row",
                    "data-test-id": "rtl-row",
                    on_drop: move |ev: TreeDropEvent<u64>| dropped_depth.set(Some(ev.target_depth)),
                    "rtl-label"
                }
            }
        }
    }

    let mut rtl_dom = TestDom::new_with_props(
        rtl_app,
        RtlProps {
            dropped_depth: dropped_depth.clone(),
        },
    );
    rtl_dom.rebuild_in_place();
    let mut rtl_sim = drag_sim::<u64>();
    rtl_sim.place_by_label(rtl_dom.vdom(), "rtl-row", Rect::new(0.0, 0.0, 200.0, 40.0));

    rtl_sim.pick_up(rtl_dom.vdom(), 1u64);
    // Right edge (x=192) in RTL -> x_from_start = 200 - 192 = 8px -> depth 0.
    rtl_sim.move_to(rtl_dom.vdom(), Point::new(192.0, 35.0));
    rtl_dom.rerender();
    let html_right = dioxus_ssr::render(rtl_dom.vdom());
    let tag_right = opening_tag_for(&html_right, r#"data-test-id="rtl-row""#);
    assert!(
        tag_right.contains(r#"data-target-depth="0""#),
        "RTL hover near right edge (x=192 of 200) must project depth 0: {tag_right}"
    );

    // Left edge (x=8) in RTL -> x_from_start = 200 - 8 = 192px -> depth 2.
    rtl_sim.move_to(rtl_dom.vdom(), Point::new(8.0, 35.0));
    rtl_dom.rerender();
    let html_left = dioxus_ssr::render(rtl_dom.vdom());
    let tag_left = opening_tag_for(&html_left, r#"data-test-id="rtl-row""#);
    assert!(
        tag_left.contains(r#"data-target-depth="2""#),
        "RTL hover near left edge (x=8 of 200) must project depth 2: {tag_left}"
    );

    rtl_sim.move_to(rtl_dom.vdom(), Point::new(192.0, 35.0));
    assert!(rtl_sim.release(rtl_dom.vdom()).is_some());
    assert_eq!(
        dropped_depth.get(),
        Some(Some(0)),
        "RTL drop near right edge must emit target_depth Some(0)"
    );

    fn timer_order_app() -> Element {
        rsx! {
            DndProvider::<u64> {
                DragSimProbe::<u64> {}
                TreeNodeTarget::<u64> {
                    node: NodeId::new(20),
                    label: "folder-row",
                    expand_after: Some(Duration::from_millis(500)),
                    on_expand: move |_| {},
                    on_drop: move |_| {},
                    span { "folder-label" }
                }
            }
        }
    }

    let mut order_dom = TestDom::new(timer_order_app);
    order_dom.rebuild_in_place();
    let mut order_sim = drag_sim::<u64>();
    order_sim.place_by_label(
        order_dom.vdom(),
        "folder-row",
        Rect::new(0.0, 0.0, 200.0, 40.0),
    );
    order_sim.pick_up(order_dom.vdom(), 1u64);
    order_sim.move_to(order_dom.vdom(), Point::new(100.0, 20.0));
    order_dom.rerender();

    let order_html = dioxus_ssr::render(order_dom.vdom());
    assert!(
        order_html.contains(r#"<div data-intent="into"><span>folder-label</span></div>"#),
        "the armed expand timer must add no DOM around the children: {order_html}"
    );

    #[derive(Clone, Props)]
    struct RefreshOrderProps {
        events: Rc<RefCell<Vec<&'static str>>>,
    }
    impl PartialEq for RefreshOrderProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.events, &other.events)
        }
    }

    #[component]
    fn ExpandedChild(events: Rc<RefCell<Vec<&'static str>>>) -> Element {
        use_hook(move || events.borrow_mut().push("child_rendered"));
        rsx! { div { "expanded-child" } }
    }

    fn refresh_order_app(props: RefreshOrderProps) -> Element {
        let mut expanded = use_signal(|| false);
        let expand_events = props.events.clone();
        let child_events = props.events.clone();
        rsx! {
            DndProvider::<u64> {
                DragSimProbe::<u64> {}
                TreeNodeTarget::<u64> {
                    node: NodeId::new(30),
                    label: "zero-expand-row",
                    expand_after: Some(Duration::ZERO),
                    on_expand: move |_| {
                        expand_events.borrow_mut().push("on_expand");
                        expanded.set(true);
                    },
                    on_drop: move |_| {},
                    "parent-folder"
                }
                if expanded() {
                    ExpandedChild { events: child_events }
                }
                DropZone::<u64> {
                    id: ZoneId::new(99),
                    "data-test-id": "observer-zone",
                    on_drop: move |_| {},
                    "observer"
                }
            }
        }
    }

    let events = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let mut ref_dom = TestDom::new_with_props(
        refresh_order_app,
        RefreshOrderProps {
            events: events.clone(),
        },
    );
    let mut ref_ids = ElementIdTracker::default();
    ref_dom.rebuild(&mut ref_ids);
    flush_dom(&mut ref_dom, &mut ref_ids);

    let refresh_events = events.clone();
    let observer_mounted = TestMounted::new(Rect::new(0.0, 100.0, 200.0, 40.0), Rc::default())
        .with_on_read(move |read_count| {
            // Skip initial onmounted read (#1); log subsequent RectRefresh reads.
            if read_count > 1 {
                refresh_events.borrow_mut().push("refresh_measured");
            }
        });
    dispatch_mounted(&mut ref_dom, ref_ids.id("observer-zone"), observer_mounted);
    flush_dom(&mut ref_dom, &mut ref_ids);

    let mut ref_sim = drag_sim::<u64>();
    ref_sim.place_by_label(
        ref_dom.vdom(),
        "zero-expand-row",
        Rect::new(0.0, 0.0, 200.0, 40.0),
    );
    ref_sim.pick_up(ref_dom.vdom(), 1u64);
    ref_sim.move_to(ref_dom.vdom(), Point::new(100.0, 20.0));
    flush_dom(&mut ref_dom, &mut ref_ids);

    let log = events.borrow();
    let expand_ix = log
        .iter()
        .position(|&e| e == "on_expand")
        .unwrap_or_else(|| panic!("on_expand must fire: {log:?}"));
    let child_ix = log
        .iter()
        .position(|&e| e == "child_rendered")
        .unwrap_or_else(|| panic!("expanded child must render: {log:?}"));
    let refresh_ix = log
        .iter()
        .position(|&e| e == "refresh_measured")
        .unwrap_or_else(|| panic!("RectRefresh must run after expand: {log:?}"));
    assert!(
        expand_ix < child_ix && child_ix < refresh_ix,
        "RectRefresh must run AFTER expanded child mounts, got sequence: {log:?}"
    );
}

#[test]
fn tree_node_target_cycle_rejection_spring_expand_x_offset_outdent_and_apply_tree_drop() {
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct TreeRow {
        id: NodeId,
        parent: Option<NodeId>,
        label: &'static str,
        depth: usize,
    }

    type ParentSnapshot = Vec<(NodeId, Option<NodeId>)>;

    #[derive(Clone, Props)]
    struct TreeProps {
        expanded: Rc<RefCell<Vec<NodeId>>>,
        events: Rc<RefCell<Vec<TreeDropEvent<NodeId>>>>,
        outcomes: Rc<RefCell<Vec<TreeDropOutcome>>>,
        nodes_mirror: Rc<RefCell<ParentSnapshot>>,
    }
    impl PartialEq for TreeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.expanded, &other.expanded)
                && Rc::ptr_eq(&self.events, &other.events)
                && Rc::ptr_eq(&self.outcomes, &other.outcomes)
                && Rc::ptr_eq(&self.nodes_mirror, &other.nodes_mirror)
        }
    }

    fn app(props: TreeProps) -> Element {
        let mut nodes = use_signal(|| {
            vec![
                TreeRow {
                    id: NodeId::new(1),
                    parent: None,
                    label: "RootFolder",
                    depth: 0,
                },
                TreeRow {
                    id: NodeId::new(2),
                    parent: Some(NodeId::new(1)),
                    label: "SubFolder",
                    depth: 1,
                },
                TreeRow {
                    id: NodeId::new(3),
                    parent: Some(NodeId::new(2)),
                    label: "DeepLeaf",
                    depth: 2,
                },
                TreeRow {
                    id: NodeId::new(4),
                    parent: Some(NodeId::new(2)),
                    label: "SiblingFile",
                    depth: 2,
                },
                TreeRow {
                    id: NodeId::new(5),
                    parent: None,
                    label: "ClosedFolder",
                    depth: 0,
                },
            ]
        });

        let snapshot = nodes.read().clone();
        rsx! {
            DndProvider::<NodeId> {
                DragSimProbe::<NodeId> {}
                for row in snapshot {
                    {
                        let row_id = row.id;
                        let expanded = props.expanded.clone();
                        let events = props.events.clone();
                        let outcomes = props.outcomes.clone();
                        let nodes_mirror = props.nodes_mirror.clone();
                        let expand_after = (row_id == NodeId::new(5)).then_some(Duration::ZERO);
                        rsx! {
                            TreeNodeTarget::<NodeId> {
                                key: "{row_id}",
                                node: row_id,
                                label: row.label,
                                class: "node-{row_id}",
                                row_height: 32.0,
                                depth: Some(row.depth),
                                indent_width: Some(16.0),
                                expand_after,
                                on_expand: move |id: NodeId| {
                                    expanded.borrow_mut().push(id);
                                },
                                accepts: move |(query, _intent): (DropQuery<NodeId>, DropIntent)| {
                                    let current = nodes.peek();
                                    let parent_of = |n: NodeId| {
                                        current.iter().find(|r| r.id == n).and_then(|r| r.parent)
                                    };
                                    !would_create_cycle(parent_of, query.payload, row_id)
                                },
                                on_drop: move |ev: TreeDropEvent<NodeId>| {
                                    events.borrow_mut().push(ev.clone());
                                    let outcome = apply_tree_drop(
                                        &mut nodes.write(),
                                        &ev,
                                        |&id| id,
                                        |r| r.id,
                                        |r| r.parent,
                                        |r, p| r.parent = p,
                                    );
                                    outcomes.borrow_mut().push(outcome);
                                    *nodes_mirror.borrow_mut() = nodes
                                        .peek()
                                        .iter()
                                        .map(|r| (r.id, r.parent))
                                        .collect();
                                },
                                "{row.label}"
                            }
                        }
                    }
                }
            }
        }
    }

    let expanded = Rc::new(RefCell::new(Vec::new()));
    let events = Rc::new(RefCell::new(Vec::new()));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let nodes_mirror = Rc::new(RefCell::new(Vec::new()));
    let mut dom = TestDom::new_with_props(
        app,
        TreeProps {
            expanded: expanded.clone(),
            events: events.clone(),
            outcomes: outcomes.clone(),
            nodes_mirror: nodes_mirror.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<NodeId>();
    let _root = sim.place_by_label(dom.vdom(), "RootFolder", Rect::new(0.0, 0.0, 240.0, 32.0));
    let _sub = sim.place_by_label(dom.vdom(), "SubFolder", Rect::new(0.0, 32.0, 240.0, 32.0));
    let deep_leaf = sim.place_by_label(dom.vdom(), "DeepLeaf", Rect::new(0.0, 64.0, 240.0, 32.0));
    let _sibling = sim.place_by_label(dom.vdom(), "SiblingFile", Rect::new(0.0, 96.0, 240.0, 32.0));
    // Placed beyond the default 48px recovery_radius from DeepLeaf so releasing over a cycle
    // rejects cleanly without snapping to ClosedFolder.
    let _closed = sim.place_by_label(
        dom.vdom(),
        "ClosedFolder",
        Rect::new(0.0, 200.0, 240.0, 32.0),
    );

    sim.pick_up(dom.vdom(), NodeId::new(1));
    sim.move_to(dom.vdom(), Point::new(40.0, 80.0));
    flush(&mut dom);

    let cycle_html = dioxus_ssr::render(dom.vdom());
    let deep_tag = open_tag_with(&cycle_html, "div", r#"class="node-3""#);
    assert!(
        deep_tag.contains(r#"data-rejected="true""#) && !deep_tag.contains("data-intent"),
        "cycle descendant must emit data-rejected=\"true\" without data-intent: <div {deep_tag}>"
    );
    assert_eq!(sim.release(dom.vdom()), None);
    assert!(events.borrow().is_empty());

    sim.pick_up(dom.vdom(), NodeId::new(4));
    sim.move_to(dom.vdom(), Point::new(40.0, 204.0)); // y = 4 / 32 -> Before
    flush(&mut dom);
    assert!(
        expanded.borrow().is_empty(),
        "Before band must not fire spring-loaded expand"
    );

    sim.move_to(dom.vdom(), Point::new(40.0, 216.0)); // y = 16 / 32 -> Into
    flush(&mut dom);
    assert_eq!(*expanded.borrow(), vec![NodeId::new(5)]);

    sim.move_to(dom.vdom(), Point::new(60.0, 220.0));
    flush(&mut dom);
    assert_eq!(*expanded.borrow(), vec![NodeId::new(5)]);
    sim.cancel(dom.vdom());

    sim.pick_up(dom.vdom(), NodeId::new(4));
    sim.move_to(dom.vdom(), Point::new(8.0, 92.0)); // y = 28 / 32 -> After, x = 8 -> floor(8/16) = 0
    flush(&mut dom);

    let outdent_html = dioxus_ssr::render(dom.vdom());
    let outdent_tag = open_tag_with(&outdent_html, "div", r#"class="node-3""#);
    assert!(
        outdent_tag.contains(r#"data-intent="after""#)
            && outdent_tag.contains(r#"data-target-depth="0""#),
        "After hover at x=8 on depth-2 row must emit data-intent=\"after\" and data-target-depth=\"0\": <div {outdent_tag}>"
    );

    assert_eq!(sim.release(dom.vdom()), Some(deep_leaf));
    flush(&mut dom);

    let recorded_events = events.borrow();
    assert_eq!(recorded_events.len(), 1);
    assert_eq!(recorded_events[0].payload, NodeId::new(4));
    assert_eq!(recorded_events[0].target, NodeId::new(3));
    assert_eq!(recorded_events[0].intent, DropIntent::After);
    assert_eq!(recorded_events[0].target_depth, Some(0));

    assert_eq!(*outcomes.borrow(), vec![TreeDropOutcome::Applied]);
    let sibling_parent = nodes_mirror
        .borrow()
        .iter()
        .find(|&&(id, _)| id == NodeId::new(4))
        .map(|&(_, parent)| parent)
        .expect("SiblingFile still present");
    assert_eq!(
        sibling_parent, None,
        "apply_tree_drop must outdent SiblingFile to root (parent == None)"
    );
}

#[tokio::test(start_paused = true)]
async fn rows_shifted_by_a_spring_opened_folder_are_measured_after_the_next_layout() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u64> {
                DragSimProbe::<u64> {}
                TreeNodeTarget::<u64> {
                    node: NodeId::new(1),
                    expand_after: Duration::ZERO,
                    on_expand: move |_| {},
                    on_drop: move |_| {},
                    "data-test-id": "folder",
                    "folder"
                }
                TreeNodeTarget::<u64> {
                    node: NodeId::new(2),
                    on_drop: move |_| {},
                    "data-test-id": "below",
                    "below"
                }
            }
        }
    }
    let mut dom = TestDom::new(app);
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let below = Rc::new(Cell::new(Rect::new(0.0, 40.0, 200.0, 40.0)));
    let folder = TestMounted::new(Rect::new(0.0, 0.0, 200.0, 40.0), Rc::default());
    dispatch_mounted(&mut dom, ids.id("folder"), folder);
    let below_row = TestMounted::tracking(below.clone(), Rc::default());
    dispatch_mounted(&mut dom, ids.id("below"), below_row);
    next_layout(&mut dom, &mut ids).await;

    let mut sim = drag_sim::<u64>();
    sim.pick_up(dom.vdom(), 9);
    sim.move_to(dom.vdom(), Point::new(50.0, 20.0));
    flush_dom(&mut dom, &mut ids);
    // The folder opened; the layout that pushes "below" down comes later.
    below.set(Rect::new(0.0, 140.0, 200.0, 40.0));
    advance(&mut dom, &mut ids, Duration::from_millis(40)).await;

    sim.move_to(dom.vdom(), Point::new(50.0, 160.0));
    flush_dom(&mut dom, &mut ids);
    let html = dioxus_ssr::render(dom.vdom());
    let row = open_tag_with(&html, "div", r#"data-test-id="below""#);
    assert!(row.contains(r#"data-intent="into""#), "{html}");
}
