use std::cell::Cell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use super::components::{checked_render_keys, SortableItemProps};
use super::types::item_drop_placement;
use super::*;
use crate::core::components::retarget_settle_node;
use crate::core::types::AUTO_ID_BASE;
use crate::core::{
    use_zone_registry, DndContext, DndEvent, DragMode, DragSnapshot, DropOutcome, DropQuery, Edge,
    EdgeSet, ElementTag, Point, Rect, SettleConfig, SettleGeneration, TouchSense, ZoneId,
};
use crate::multiselect::Selection;

#[cfg(test)]
mod harness {
    use dioxus::prelude::VirtualDom;

    pub(super) fn flush_effects(dom: &mut VirtualDom) {
        for _ in 0..3 {
            dom.process_events();
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }

    pub(super) fn capture_panic(f: impl FnOnce()) -> String {
        let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .expect_err("expected call to panic");
        if let Some(msg) = err.downcast_ref::<String>() {
            msg.clone()
        } else if let Some(msg) = err.downcast_ref::<&'static str>() {
            (*msg).to_string()
        } else {
            panic!("unexpected non-string panic payload");
        }
    }
}

use harness::{capture_panic, flush_effects};

#[test]
fn render_keys_come_directly_from_item_identity() {
    let initial = checked_render_keys(&["a", "b", "c"], str::to_owned);
    let reordered = checked_render_keys(&["c", "a", "b"], str::to_owned);

    assert_eq!(initial, ["a", "b", "c"]);
    assert_eq!(reordered, ["c", "a", "b"]);
}

#[test]
#[should_panic(expected = "SortableCollection item ids must be unique")]
fn duplicate_item_identity_is_rejected() {
    let _ = checked_render_keys(&["same", "same"], str::to_owned);
}

#[test]
#[should_panic(expected = "SortableCollection render keys must be unique")]
fn duplicate_render_key_is_rejected() {
    let _ = checked_render_keys(&["a", "b"], |_| "same".to_string());
}

#[test]
fn stable_reorder_uses_identity_and_placement() {
    let group = SortableGroupId::new(1);
    let mut items = vec!["a", "b", "c", "d"];
    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("b", group, group, DropPlacement::After("d")),
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(items, ["a", "c", "d", "b"]);
}

#[test]
fn dropping_after_self_is_a_no_op() {
    let group = SortableGroupId::new(1);
    let mut items = vec!["a", "b", "c"];
    let original = items.clone();

    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("b", group, group, DropPlacement::After("b")),
        ),
        ReorderOutcome::NoOp
    );
    assert_eq!(items, original);
}

#[test]
fn projection_uses_measured_slots_for_variable_rows() {
    let items = vec![1, 2, 3];
    let rects = HashMap::from([
        (1, Rect::new(0.0, 0.0, 100.0, 20.0)),
        (2, Rect::new(0.0, 24.0, 100.0, 60.0)),
        (3, Rect::new(0.0, 88.0, 100.0, 30.0)),
    ]);
    let projected = project_layout(&items, &rects, &1, &DropPlacement::After(3));
    assert_eq!(projected[0], ItemTransform::new(2, Point::new(0.0, -24.0)));
    assert_eq!(projected[2], ItemTransform::new(1, Point::new(0.0, 88.0)));
}

#[test]
fn automatic_and_explicit_group_ids_are_disjoint() {
    let explicit = SortableGroupId::new(1);
    let automatic = SortableGroupId::auto();
    assert_ne!(explicit, automatic);
    assert!(!explicit.is_auto());
    assert_eq!(explicit.as_u64(), 1);
    assert!(automatic.is_auto());
    assert!(automatic.as_u64() >= AUTO_ID_BASE);
    assert_eq!(automatic.get(), automatic.as_u64());
    assert_eq!(SortableGroupId::try_new(1), Some(explicit));
    assert_eq!(SortableGroupId::try_new(AUTO_ID_BASE), None);
    assert_eq!(SortableGroupId::from(1u32), explicit);
}

#[test]
fn keyboard_placement_uses_pickup_and_target_positions() {
    let group = SortableGroupId::new(1);
    assert_eq!(
        item_drop_placement(
            SortStrategy::LinearVertical,
            DragMode::Keyboard,
            group,
            group,
            3,
            0,
            None,
        ),
        Placement::Before
    );
    assert_eq!(
        item_drop_placement(
            SortStrategy::LinearVertical,
            DragMode::Keyboard,
            group,
            group,
            0,
            3,
            None,
        ),
        Placement::After
    );
    assert_eq!(
        item_drop_placement(
            SortStrategy::LinearVertical,
            DragMode::Keyboard,
            group,
            SortableGroupId::new(2),
            0,
            0,
            None,
        ),
        Placement::Before
    );
}

#[test]
fn group_background_appends() {
    let group = SortableGroupId::new(1);
    let mut items = vec!["a", "b", "c"];
    assert!(apply_reorder(
        &mut items,
        &ReorderEvent::new("a", group, group, DropPlacement::Append),
    )
    .is_applied());
    assert_eq!(items, ["b", "c", "a"]);
}

#[test]
fn apply_reorder_placement_on_performs_true_swap() {
    let group = SortableGroupId::new(1);

    let mut items = vec!["a", "b", "c"];
    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("a", group, group, DropPlacement::On("b")),
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(items, ["b", "a", "c"]);

    let mut items = vec!["a", "b", "c"];
    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("b", group, group, DropPlacement::On("a")),
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(items, ["b", "a", "c"]);

    let mut items = vec!["a", "b", "c"];
    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("a", group, group, DropPlacement::On("c")),
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(items, ["c", "b", "a"]);

    let mut items = vec!["a", "b", "c"];
    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("b", group, group, DropPlacement::On("b")),
        ),
        ReorderOutcome::NoOp
    );
    assert_eq!(items, ["a", "b", "c"]);

    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("a", group, group, DropPlacement::On("z")),
        ),
        ReorderOutcome::MissingTarget
    );
    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("z", group, group, DropPlacement::On("a")),
        ),
        ReorderOutcome::MissingActive
    );
    assert_eq!(
        apply_reorder(
            &mut items,
            &ReorderEvent::new("a", group, SortableGroupId::new(2), DropPlacement::Append),
        ),
        ReorderOutcome::CrossGroup
    );
    assert_eq!(items, ["a", "b", "c"]);
}

#[test]
fn project_layout_placement_on_projects_true_swap() {
    let items = vec!["a", "b", "c"];
    let rects = HashMap::from([
        ("a", Rect::new(0.0, 0.0, 80.0, 40.0)),
        ("b", Rect::new(100.0, 0.0, 80.0, 40.0)),
        ("c", Rect::new(200.0, 0.0, 80.0, 40.0)),
    ]);

    let forward = project_layout(&items, &rects, &"a", &DropPlacement::On("b"));
    assert_eq!(
        forward,
        vec![
            ItemTransform::new("b", Point::new(-100.0, 0.0)),
            ItemTransform::new("a", Point::new(100.0, 0.0)),
            ItemTransform::new("c", Point::new(0.0, 0.0)),
        ]
    );

    let backward = project_layout(&items, &rects, &"b", &DropPlacement::On("a"));
    assert_eq!(backward, forward);

    let distant = project_layout(&items, &rects, &"a", &DropPlacement::On("c"));
    assert_eq!(
        distant,
        vec![
            ItemTransform::new("c", Point::new(-200.0, 0.0)),
            ItemTransform::new("b", Point::new(0.0, 0.0)),
            ItemTransform::new("a", Point::new(200.0, 0.0)),
        ]
    );

    assert!(project_layout(&items, &rects, &"b", &DropPlacement::On("b")).is_empty());
    assert!(project_layout(&items, &rects, &"a", &DropPlacement::Before("b")).is_empty());
    assert!(project_layout(&items, &rects, &"c", &DropPlacement::Append).is_empty());
}

#[test]
fn grid_insert_uses_horizontal_edges_across_row() {
    use crate::core::{edge_of, Point};

    assert_eq!(SortStrategy::GridInsert.edges(), Some(EdgeSet::Horizontal));
    assert_eq!(SortStrategy::GridSwap.edges(), None);
    let edges = SortStrategy::GridInsert
        .edges()
        .expect("GridInsert tracks horizontal edges");
    let tile = Rect::new(100.0, 20.0, 200.0, 50.0);
    let left_edge = edge_of(Point::new(140.0, 65.0), tile, edges);
    let right_edge = edge_of(Point::new(260.0, 25.0), tile, edges);
    assert_eq!(left_edge, Edge::Left);
    assert_eq!(right_edge, Edge::Right);
    assert_eq!(
        SortStrategy::GridInsert.placement(Some(left_edge)),
        Placement::Before
    );
    assert_eq!(
        SortStrategy::GridInsert.placement(Some(right_edge)),
        Placement::After
    );
    assert_eq!(
        SortStrategy::GridInsert.placement(Some(Edge::Top)),
        Placement::Before
    );
    assert_eq!(
        SortStrategy::GridInsert.placement(Some(Edge::Bottom)),
        Placement::After
    );
}

#[test]
fn sortable_item_accepts_same_item_id_from_another_group_and_protects_attrs() {
    use crate::core::{use_zone_registry, DropEffect, ZoneRegistry};
    use std::cell::RefCell;

    thread_local! {
        static REG: RefCell<Option<ZoneRegistry<SortablePayload<u32>>>> = const { RefCell::new(None) };
    }

    #[component]
    fn Probe() -> Element {
        let reg = use_zone_registry::<SortablePayload<u32>>();
        REG.with_borrow_mut(|slot| *slot = Some(reg));
        rsx! {}
    }

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    id: SortableGroupId::new(101),
                    "data-sortable-group": "fake",
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 1,
                        position: 0,
                        "data-sortable-item": "fake",
                        "g1-item1"
                    }
                }
                SortableGroup::<u32> {
                    id: SortableGroupId::new(102),
                    on_reorder: move |_| {},
                    SortableItem::<u32> {
                        id: 1,
                        position: 0,
                        "g2-item1"
                    }
                }
                Probe {}
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(
        !html.contains(r#"data-sortable-group="fake""#),
        "caller must not overwrite data-sortable-group: {html}"
    );
    assert!(
        !html.contains(r#"data-sortable-item="fake""#),
        "caller must not overwrite data-sortable-item: {html}"
    );
    assert!(html.contains(r#"data-sortable-group="true""#));
    assert!(html.contains(r#"data-sortable-item="true""#));

    let reg = REG.with_borrow(|slot| slot.expect("registry mounted"));
    let mut query = DropQuery::new(SortablePayload::new(SortableGroupId::new(101), 1, 0));
    query.mode = DragMode::Keyboard;
    query.proposed_effect = DropEffect::Move;
    let targets = dom.in_runtime(|| reg.acceptable_query(&query));
    // 2 group append targets + item 1 in group 102 (only group 101 item 1 is self-excluded).
    assert_eq!(targets.len(), 3);
}

#[test]
fn apply_group_reorder_handles_cross_group_and_atomic_errors() {
    let g1 = SortableGroupId::new(1);
    let g2 = SortableGroupId::new(2);
    let g3 = SortableGroupId::new(3);
    let mut groups = HashMap::from([(g1, vec![10u32, 20, 30]), (g2, vec![40, 50])]);

    // Cross-group Before
    assert_eq!(
        apply_group_reorder(
            &mut groups,
            &ReorderEvent::new(20, g1, g2, DropPlacement::Before(50))
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(groups[&g1], vec![10, 30]);
    assert_eq!(groups[&g2], vec![40, 20, 50]);

    // Cross-group After
    assert_eq!(
        apply_group_reorder(
            &mut groups,
            &ReorderEvent::new(10, g1, g2, DropPlacement::After(40))
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(groups[&g1], vec![30]);
    assert_eq!(groups[&g2], vec![40, 10, 20, 50]);

    // Cross-group Append creates missing group
    assert_eq!(
        apply_group_reorder(
            &mut groups,
            &ReorderEvent::new(30, g1, g3, DropPlacement::Append)
        ),
        ReorderOutcome::Applied
    );
    assert!(groups[&g1].is_empty());
    assert_eq!(groups[&g3], vec![30]);

    // Missing target leaves map untouched (atomic)
    assert_eq!(
        apply_group_reorder(
            &mut groups,
            &ReorderEvent::new(30, g3, g2, DropPlacement::Before(999))
        ),
        ReorderOutcome::MissingTarget
    );
    assert_eq!(groups[&g3], vec![30]);
    assert_eq!(groups[&g2], vec![40, 10, 20, 50]);

    // Same-group reorder via apply_group_reorder
    assert_eq!(
        apply_group_reorder(
            &mut groups,
            &ReorderEvent::new(50, g2, g2, DropPlacement::Before(40))
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(groups[&g2], vec![50, 40, 10, 20]);
}

#[test]
fn apply_group_reorder_cross_group_on_swaps_without_changing_lengths() {
    let g1 = SortableGroupId::new(1);
    let g2 = SortableGroupId::new(2);
    let mut groups = HashMap::from([(g1, vec![10u32, 20, 30]), (g2, vec![40, 50])]);

    assert_eq!(
        apply_group_reorder(
            &mut groups,
            &ReorderEvent::new(20, g1, g2, DropPlacement::On(40))
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(groups[&g1], vec![10, 40, 30]);
    assert_eq!(groups[&g2], vec![20, 50]);

    // Swapping the last element of g1 with the last element of g2.
    assert_eq!(
        apply_group_reorder(
            &mut groups,
            &ReorderEvent::new(30, g1, g2, DropPlacement::On(50))
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(groups[&g1], vec![10, 40, 50]);
    assert_eq!(groups[&g2], vec![20, 30]);

    // Missing target leaves both groups untouched.
    assert_eq!(
        apply_group_reorder(
            &mut groups,
            &ReorderEvent::new(10, g1, g2, DropPlacement::On(999))
        ),
        ReorderOutcome::MissingTarget
    );
    assert_eq!(groups[&g1], vec![10, 40, 50]);
    assert_eq!(groups[&g2], vec![20, 30]);
}

#[test]
fn apply_group_reorder_cross_group_on_preserves_order_for_from_zero_and_singletons() {
    let g1 = SortableGroupId::new(1);
    let g2 = SortableGroupId::new(2);
    let missing = SortableGroupId::new(3);

    // `swap_remove(0)` temporarily moves the tail into index 0; verify push+swap restores order.
    let mut multi = HashMap::from([(g1, vec![10u32, 20, 30]), (g2, vec![40, 50])]);
    assert_eq!(
        apply_group_reorder(
            &mut multi,
            &ReorderEvent::new(10, g1, g2, DropPlacement::On(40))
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(multi[&g1], vec![40, 20, 30]);
    assert_eq!(multi[&g2], vec![10, 50]);

    let mut singletons = HashMap::from([(g1, vec![10u32]), (g2, vec![40])]);
    assert_eq!(
        apply_group_reorder(
            &mut singletons,
            &ReorderEvent::new(10, g1, g2, DropPlacement::On(40))
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(singletons[&g1], vec![40]);
    assert_eq!(singletons[&g2], vec![10]);

    assert_eq!(
        apply_group_reorder(
            &mut singletons,
            &ReorderEvent::new(40, g1, missing, DropPlacement::On(99))
        ),
        ReorderOutcome::MissingTarget
    );
    assert_eq!(singletons[&g1], vec![40]);
    assert!(!singletons.contains_key(&missing));
}

#[test]
fn apply_group_reorder_by_works_on_struct_values() {
    #[derive(Debug, Clone, PartialEq)]
    struct Task {
        id: u32,
        title: &'static str,
    }
    let todo = SortableGroupId::new(1);
    let done = SortableGroupId::new(2);
    let mut board = HashMap::from([
        (
            todo,
            vec![Task { id: 1, title: "A" }, Task { id: 2, title: "B" }],
        ),
        (done, vec![Task { id: 3, title: "C" }]),
    ]);

    assert_eq!(
        apply_group_reorder_by(
            &mut board,
            &ReorderEvent::new(1, todo, done, DropPlacement::Before(3)),
            |t| t.id,
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(
        board[&todo].iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![2]
    );
    assert_eq!(
        board[&done].iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![1, 3]
    );

    let mut swap_board = HashMap::from([
        (
            todo,
            vec![
                Task { id: 1, title: "A" },
                Task { id: 2, title: "B" },
                Task { id: 3, title: "C" },
            ],
        ),
        (
            done,
            vec![Task { id: 4, title: "D" }, Task { id: 5, title: "E" }],
        ),
    ]);
    assert_eq!(
        apply_group_reorder_by(
            &mut swap_board,
            &ReorderEvent::new(1, todo, done, DropPlacement::On(5)),
            |t| t.id,
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(
        swap_board[&todo],
        vec![
            Task { id: 5, title: "E" },
            Task { id: 2, title: "B" },
            Task { id: 3, title: "C" },
        ]
    );
    assert_eq!(
        swap_board[&done],
        vec![Task { id: 4, title: "D" }, Task { id: 1, title: "A" }]
    );
}

#[test]
fn sortable_group_accepts_gates_both_group_and_items() {
    use crate::core::{use_zone_registry, DropEffect, ZoneRegistry};
    use std::cell::RefCell;

    thread_local! {
        static REG: RefCell<Option<ZoneRegistry<SortablePayload<u32>>>> = const { RefCell::new(None) };
    }

    #[component]
    fn Probe() -> Element {
        let reg = use_zone_registry::<SortablePayload<u32>>();
        REG.with_borrow_mut(|slot| *slot = Some(reg));
        rsx! {}
    }

    fn app() -> Element {
        let g1 = SortableGroupId::new(201);
        let g2 = SortableGroupId::new(202);
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    id: g1,
                    label: "Open",
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 1, position: 0, label: "Card 1", "c1" }
                }
                SortableGroup::<u32> {
                    id: g2,
                    label: "Full",
                    accepts: move |p: SortablePayload<u32>| p.group == g2,
                    on_reorder: move |_| {},
                    SortableItem::<u32> { id: 2, position: 0, label: "Card 2", "c2" }
                }
                Probe {}
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let reg = REG.with_borrow(|slot| slot.expect("registry mounted"));

    // Dragging from g1: g2 and g2's item must both reject.
    let mut from_g1 = DropQuery::new(SortablePayload::new(SortableGroupId::new(201), 1, 0));
    from_g1.proposed_effect = DropEffect::Move;
    let targets_from_g1 = dom.in_runtime(|| reg.acceptable_query(&from_g1));
    assert_eq!(targets_from_g1.len(), 2); // only g1 group + g1 item 1

    // Dragging from g2: g2 accepts same-group reorders (so all 4 zones accept).
    let mut from_g2 = DropQuery::new(SortablePayload::new(SortableGroupId::new(202), 2, 0));
    from_g2.proposed_effect = DropEffect::Move;
    let targets_from_g2 = dom.in_runtime(|| reg.acceptable_query(&from_g2));
    assert_eq!(targets_from_g2.len(), 4);
}

#[derive(Clone)]
struct StubMountedRect(Rect);

impl dioxus::html::RenderedElementBacking for StubMountedRect {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn get_client_rect(
        &self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                Output = dioxus::html::MountedResult<dioxus::html::geometry::PixelsRect>,
            >,
        >,
    > {
        let rect = self.0;
        Box::pin(async move {
            Ok(dioxus::html::geometry::PixelsRect::new(
                dioxus::html::geometry::euclid::Point2D::new(rect.x, rect.y),
                dioxus::html::geometry::PixelsSize::new(rect.width, rect.height),
            ))
        })
    }
}

#[test]
fn sortable_item_renders_single_element_carrying_all_state_attrs_and_preserves_parent_zone() {
    use crate::core::components::update_drag_hover;
    use crate::core::{DropEffect, DropZone, ZoneRegistry};
    use crate::multiselect::use_selection;
    use std::cell::RefCell;

    type BoardState = (
        DndContext<SortablePayload<u32>>,
        ZoneRegistry<SortablePayload<u32>>,
        Selection<u32>,
    );
    thread_local! {
        static STATE: RefCell<Option<BoardState>> = const { RefCell::new(None) };
    }

    const GROUP: SortableGroupId = SortableGroupId::new(301);

    #[component]
    fn Board() -> Element {
        let dnd = use_sortable_dnd::<u32>();
        let reg = use_zone_registry::<SortablePayload<u32>>();
        let sel = use_selection::<u32>();
        STATE.with_borrow_mut(|slot| *slot = Some((dnd, reg, sel)));
        rsx! {
            SortableGroup::<u32> {
                id: GROUP,
                selection: Some(sel),
                on_reorder: move |_| {},
                SortableItem::<u32> {
                    id: 1,
                    position: 0,
                    class: "card-item",
                    tabindex: "5",
                    "data-active": "fake",
                    "data-over": "fake",
                    "data-edge": "fake",
                    "data-dragging": "fake",
                    "data-settling": "fake",
                    "data-selected": "fake",
                    "card-one"
                    DropZone::<SortablePayload<u32>> {
                        id: ZoneId::new(999),
                        on_drop: move |_| {},
                        "nested"
                    }
                }
                SortableItem::<u32> {
                    id: 2,
                    position: 1,
                    "card-two"
                }
            }
        }
    }

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> { Board {} }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    // 1 group div + 1 single div for item 1 + 1 nested DropZone div + 1 single div for item 2 = 4 divs total.
    assert_eq!(
        html.matches("<div").count(),
        4,
        "SortableItem must render 1 single DOM element (not 3 nested divs): {html}"
    );
    assert!(
        !html.contains(r#"="fake""#),
        "protected attributes must not be overwritten by caller: {html}"
    );
    assert!(
        html.contains(r#"tabindex="5""#),
        "custom tabindex override must be preserved: {html}"
    );

    let (mut dnd, mut reg, mut sel) = STATE.with_borrow(|s| s.expect("board mounted"));
    let records = dom.in_runtime(|| reg.records());
    let item1_zone = records[1].id;
    let nested_record = records
        .iter()
        .find(|r| r.id == ZoneId::new(999))
        .expect("nested DropZone registered");
    assert_eq!(
        nested_record.parent,
        Some(item1_zone),
        "ProvideParentZone must preserve parent hierarchy without adding a DOM wrapper"
    );

    // Select item 1, start dragging item 2, hover top edge of item 1 -> all attrs on the single element.
    dom.in_runtime(|| {
        sel.select_only(1);
        reg.set_rect(item1_zone, Rect::new(0.0, 0.0, 120.0, 40.0));
        dnd.start(
            SortablePayload::new(GROUP, 2, 1),
            None,
            Point::new(50.0, 5.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
        update_drag_hover(reg, &mut dnd, None, Point::new(50.0, 5.0), DropEffect::Move);
    });
    flush_effects(&mut dom);
    let over_html = dioxus_ssr::render(&dom);
    let item1_open_tag = over_html
        .split("<div ")
        .find(|s| s.contains(r#"class="card-item""#))
        .and_then(|s| s.split('>').next())
        .expect("item 1 opening tag");
    for expected in [
        r#"data-sortable-item="true""#,
        r#"data-active="true""#,
        r#"data-over="true""#,
        r#"data-edge="top""#,
        r#"data-selected="true""#,
        r#"aria-roledescription="draggable""#,
        r#"role="button""#,
    ] {
        assert!(
            item1_open_tag.contains(expected),
            "missing `{expected}` on single SortableItem element: <div {item1_open_tag}>"
        );
    }

    // Now drag item 1 itself -> data-dragging="true" on that same single element.
    dom.in_runtime(|| {
        dnd.cancel();
        dnd.start(
            SortablePayload::new(GROUP, 1, 0).with_selected(vec![1]),
            None,
            Point::new(20.0, 20.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
    });
    flush_effects(&mut dom);
    let drag_html = dioxus_ssr::render(&dom);
    let item1_drag_tag = drag_html
        .split("<div ")
        .find(|s| s.contains(r#"class="card-item""#))
        .and_then(|s| s.split('>').next())
        .expect("item 1 drag opening tag");
    assert!(
        item1_drag_tag.contains(r#"data-dragging="true""#),
        "item 1 must carry data-dragging=\"true\" on its single element: <div {item1_drag_tag}>"
    );

    // Transition to settling -> data-settling="true" and visibility: hidden on that same single element.
    dom.in_runtime(|| {
        let _ = dnd.take_settling(Rect::new(0.0, 0.0, 120.0, 40.0));
    });
    flush_effects(&mut dom);
    let settle_html = dioxus_ssr::render(&dom);
    let item1_settle_tag = settle_html
        .split("<div ")
        .find(|s| s.contains(r#"class="card-item""#))
        .and_then(|s| s.split('>').next())
        .expect("item 1 settle opening tag");
    assert!(
        item1_settle_tag.contains(r#"data-settling="true""#),
        "item 1 must carry data-settling=\"true\" while settling: <div {item1_settle_tag}>"
    );
    assert!(
        item1_settle_tag.contains("visibility: hidden;"),
        "settling item 1 must hide via visibility: hidden: <div {item1_settle_tag}>"
    );
}

#[test]
fn sortable_item_auto_settles_and_retargets_without_manual_settle_slot() {
    use crate::core::{DropEffect, ZoneRegistry};
    use std::cell::RefCell;

    type SceneState = (
        DndContext<SortablePayload<u32>>,
        ZoneRegistry<SortablePayload<u32>>,
    );
    thread_local! {
        static STATE: RefCell<Option<SceneState>> = const { RefCell::new(None) };
    }

    const GROUP: SortableGroupId = SortableGroupId::new(302);

    #[component]
    fn Scene() -> Element {
        let dnd = use_sortable_dnd::<u32>();
        let reg = use_zone_registry::<SortablePayload<u32>>();
        STATE.with_borrow_mut(|slot| *slot = Some((dnd, reg)));
        rsx! {
            SortableGroup::<u32> {
                id: GROUP,
                on_reorder: move |_| {},
                SortableItem::<u32> { id: 1, position: 0, "data-test-id": "item-1", "one" }
                SortableItem::<u32> { id: 2, position: 1, "data-test-id": "item-2", "two" }
                SortableItem::<u32> { id: 3, position: 2, "data-test-id": "item-3", "three" }
            }
            SortableOverlay::<u32> {
                settle: SettleConfig::default(),
                render: move |p: SortablePayload<u32>| rsx! { span { "ghost-{p.item}" } },
            }
        }
    }

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> { Scene {} }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush_effects(&mut dom);

    let (mut dnd, _) = STATE.with_borrow(|s| s.expect("scene mounted"));
    // Start a multi-item drag `[1, 2]` and enter settle with an initial coarse rect.
    let landed_rect = Rect::new(240.0, 320.0, 140.0, 48.0);
    let stale_rect = Rect::new(999.0, 999.0, 10.0, 10.0);
    dom.in_scope(ScopeId::APP, || {
        dnd.start(
            SortablePayload::new(GROUP, 1, 0).with_selected(vec![1, 2]),
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
        let _ = dnd.take_settling(Rect::new(0.0, 0.0, 100.0, 40.0));
        let generation = dnd
            .settle_generation_peek()
            .expect("active settle generation");
        retarget_settle_node(
            dnd,
            None,
            generation,
            Rc::new(MountedData::new(StubMountedRect(landed_rect))),
        );
        // A stale generation token must not overwrite the active settle target.
        retarget_settle_node(
            dnd,
            None,
            SettleGeneration::from_raw(0),
            Rc::new(MountedData::new(StubMountedRect(stale_rect))),
        );
    });
    flush_effects(&mut dom);

    // Auto-SettleSlot must hide items 1 and 2, keep item 3 untouched, and retarget settle rect to item-1.
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("ghost-1"),
        "overlay must render ghost: {html}"
    );
    for (item_id, expect_settling) in [("item-1", true), ("item-2", true), ("item-3", false)] {
        let tag = html
            .split("<div ")
            .find(|s| s.contains(&format!(r#"data-test-id="{item_id}""#)))
            .and_then(|s| s.split('>').next())
            .expect("item opening tag");
        assert_eq!(
            tag.contains(r#"data-settling="true""#),
            expect_settling,
            "{item_id} settling mismatch: <div {tag}>"
        );
        assert_eq!(
            tag.contains("visibility: hidden;"),
            expect_settling,
            "{item_id} visibility mismatch: <div {tag}>"
        );
        if !expect_settling {
            assert!(
                !tag.contains("visibility: inherit;"),
                "{item_id} must not inject visibility: inherit on unrelated sibling: <div {tag}>"
            );
        }
    }
    assert_eq!(
        dom.in_runtime(|| dnd.settling()),
        Some(landed_rect),
        "auto-SettleSlot must retarget settle destination to item-1's mounted rect"
    );

    dom.in_runtime(|| dnd.finish_settle());
    flush_effects(&mut dom);
    let done_html = dioxus_ssr::render(&dom);
    assert!(
        !done_html.contains("data-settling") && !done_html.contains("visibility: hidden;"),
        "all items must reveal after settle finishes: {done_html}"
    );
    for (item_id, expect_inherit) in [("item-1", true), ("item-2", true), ("item-3", false)] {
        let tag = done_html
            .split("<div ")
            .find(|s| s.contains(&format!(r#"data-test-id="{item_id}""#)))
            .and_then(|s| s.split('>').next())
            .expect("item opening tag after settle");
        assert_eq!(
            tag.contains("visibility: inherit;"),
            expect_inherit,
            "{item_id} reveal visibility mismatch: <div {tag}>"
        );
    }
}

#[test]
fn sortable_item_auto_settle_scopes_visibility_and_mutations_to_settling_item() {
    use crate::core::DropEffect;
    use std::hash::Hasher;

    #[derive(Default)]
    struct StyleMutationCounter {
        style_sets: usize,
    }
    impl dioxus::core::WriteMutations for StyleMutationCounter {
        fn append_children(&mut self, _: dioxus::core::ElementId, _: usize) {}
        fn assign_node_id(&mut self, _: &'static [u8], _: dioxus::core::ElementId) {}
        fn create_placeholder(&mut self, _: dioxus::core::ElementId) {}
        fn create_text_node(&mut self, _: &str, _: dioxus::core::ElementId) {}
        fn load_template(
            &mut self,
            _: dioxus::core::Template,
            _: usize,
            _: dioxus::core::ElementId,
        ) {
        }
        fn replace_node_with(&mut self, _: dioxus::core::ElementId, _: usize) {}
        fn replace_placeholder_with_nodes(&mut self, _: &'static [u8], _: usize) {}
        fn insert_nodes_after(&mut self, _: dioxus::core::ElementId, _: usize) {}
        fn insert_nodes_before(&mut self, _: dioxus::core::ElementId, _: usize) {}
        fn set_attribute(
            &mut self,
            name: &'static str,
            _: Option<&'static str>,
            _: &dioxus::core::AttributeValue,
            _: dioxus::core::ElementId,
        ) {
            if name == "style" {
                self.style_sets += 1;
            }
        }
        fn set_node_text(&mut self, _: &str, _: dioxus::core::ElementId) {}
        fn create_event_listener(&mut self, _: &'static str, _: dioxus::core::ElementId) {}
        fn remove_event_listener(&mut self, _: &'static str, _: dioxus::core::ElementId) {}
        fn remove_node(&mut self, _: dioxus::core::ElementId) {}
        fn push_root(&mut self, _: dioxus::core::ElementId) {}
    }

    #[derive(Debug)]
    struct TrackedKey {
        id: u32,
        clones: Rc<Cell<usize>>,
    }
    impl Clone for TrackedKey {
        fn clone(&self) -> Self {
            self.clones.set(self.clones.get() + 1);
            Self {
                id: self.id,
                clones: self.clones.clone(),
            }
        }
    }
    impl PartialEq for TrackedKey {
        fn eq(&self, other: &Self) -> bool {
            self.id == other.id
        }
    }
    impl Eq for TrackedKey {}
    impl Hash for TrackedKey {
        fn hash<H: Hasher>(&self, state: &mut H) {
            self.id.hash(state);
        }
    }

    const GROUP: SortableGroupId = SortableGroupId::new(309);

    #[derive(Clone, Props)]
    struct Props {
        keys: Rc<Vec<TrackedKey>>,
        dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<TrackedKey>>>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.keys, &other.keys) && Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureDnd(slot: Rc<Cell<Option<DndContext<SortablePayload<TrackedKey>>>>>) -> Element {
        slot.set(Some(use_sortable_dnd::<TrackedKey>()));
        rsx! {}
    }

    fn app(props: Props) -> Element {
        rsx! {
            SortableProvider::<TrackedKey> {
                CaptureDnd { slot: props.dnd_slot.clone() }
                SortableGroup::<TrackedKey> {
                    id: GROUP,
                    on_reorder: move |_| {},
                    for (pos, key) in props.keys.iter().enumerate() {
                        SortableItem::<TrackedKey> {
                            key: "{key.id}",
                            id: key.clone(),
                            position: pos,
                            "data-test-id": format!("iso-item-{}", key.id),
                            "item-{key.id}"
                        }
                    }
                }
                SortableOverlay::<TrackedKey> {
                    settle: SettleConfig::default(),
                    "ghost"
                }
            }
        }
    }

    let per_key: Vec<Rc<Cell<usize>>> = (0..16).map(|_| Rc::new(Cell::new(0))).collect();
    let keys = Rc::new(
        (0..16u32)
            .map(|id| TrackedKey {
                id,
                clones: per_key[id as usize].clone(),
            })
            .collect::<Vec<_>>(),
    );
    let dnd_slot = Rc::new(Cell::new(None));
    let mut dom = VirtualDom::new_with_props(
        app,
        Props {
            keys: keys.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush_effects(&mut dom);

    let mut dnd = dnd_slot.get().expect("sortable dnd captured");
    dom.in_runtime(|| {
        dnd.start(
            SortablePayload::new(GROUP, keys[0].clone(), 0),
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
    });
    flush_effects(&mut dom);

    // Entering settle must only mutate `style` on item 0 (plus the overlay),
    // never injecting `visibility: inherit;` onto the 15 unrelated siblings.
    let mut settle_start_muts = StyleMutationCounter::default();
    dom.in_runtime(|| {
        assert!(dnd
            .take_settling(Rect::new(0.0, 0.0, 100.0, 40.0))
            .is_some());
    });
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut settle_start_muts);
    }
    assert!(
        settle_start_muts.style_sets <= 3,
        "entering settle must only mutate style on the settling item and overlay, got {} style sets",
        settle_start_muts.style_sets
    );
    let settling_html = dioxus_ssr::render(&dom);
    assert!(
        !settling_html.contains("visibility: inherit;"),
        "entering settle must not inject visibility: inherit onto unrelated siblings: {settling_html}"
    );

    // Retargeting settle must not re-render unrelated siblings at all.
    for counter in &per_key[1..] {
        counter.set(0);
    }
    dom.in_runtime(|| {
        dnd.retarget_settle(Rect::new(0.0, 40.0, 100.0, 40.0));
    });
    flush_effects(&mut dom);
    let retarget_clones: usize = per_key[1..].iter().map(|c| c.get()).sum();
    assert_eq!(
        retarget_clones, 0,
        "unrelated sibling SortableItems must not re-render on settle retarget (observed {retarget_clones} clones)"
    );

    // Finishing settle must only emit `visibility: inherit;` (mutating `style`) on item 0.
    let mut settle_end_muts = StyleMutationCounter::default();
    dom.in_runtime(|| dnd.finish_settle());
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut settle_end_muts);
    }
    assert_eq!(
        settle_end_muts.style_sets, 1,
        "finishing settle must only update style on the previously hidden landing item, got {} style sets",
        settle_end_muts.style_sets
    );
    let done_html = dioxus_ssr::render(&dom);
    assert_eq!(
        done_html.matches("visibility: inherit;").count(),
        1,
        "only the revealed landing item should emit visibility: inherit on settle end: {done_html}"
    );
}

#[test]
fn sortable_overlay_live_region_provider_props_and_hooks_hide_payload_wrapper() {
    use crate::core::DropEffect;
    use std::cell::RefCell;

    // Outside SortableProvider: try_use_sortable_dnd returns None; use_sortable_dnd panics actionably.
    let outside_res = Rc::new(RefCell::new((None::<bool>, None::<String>)));
    let mut outside_dom = VirtualDom::new_with_props(
        |slot: Rc<RefCell<(Option<bool>, Option<String>)>>| {
            let maybe = try_use_sortable_dnd::<u32>();
            let msg = capture_panic(|| {
                let _ = use_sortable_dnd::<u32>();
            });
            *slot.borrow_mut() = (Some(maybe.is_none()), Some(msg));
            rsx! {}
        },
        outside_res.clone(),
    );
    outside_dom.rebuild_in_place();
    let (was_none, msg) = outside_res.borrow().clone();
    assert_eq!(was_none, Some(true));
    let msg = msg.expect("panic message captured");
    assert!(
        msg.contains("SortableProvider::<u32>"),
        "expected actionable panic naming SortableProvider::<u32>, got: {msg}"
    );

    // Inside SortableProvider { live_region: true, on_event } + SortableLiveRegion + SortableOverlay.
    thread_local! {
        static EVENTS: RefCell<Vec<DndEvent<SortablePayload<u32>>>> = const { RefCell::new(Vec::new()) };
        static CTX: RefCell<Option<DndContext<SortablePayload<u32>>>> = const { RefCell::new(None) };
    }
    EVENTS.with_borrow_mut(Vec::clear);

    #[component]
    fn HookProbe() -> Element {
        let ctx = use_sortable_dnd::<u32>();
        assert!(try_use_sortable_dnd::<u32>().is_some());
        CTX.with_borrow_mut(|slot| *slot = Some(ctx));
        rsx! {}
    }

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                live_region: true,
                on_event: move |evt| EVENTS.with_borrow_mut(|v| v.push(evt)),
                HookProbe {}
                SortableLiveRegion::<u32> {}
                SortableOverlay::<u32> {
                    settle: SettleConfig::default(),
                    render_snapshot: move |snap: DragSnapshot<SortablePayload<u32>>| {
                        rsx! { span { "snap-item-{snap.payload.item}" } }
                    },
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush_effects(&mut dom);

    let html = dioxus_ssr::render(&dom);
    // Both `live_region: true` and explicit `SortableLiveRegion` mount `role="status"`.
    assert_eq!(
        html.matches(r#"role="status""#).count(),
        2,
        "expected live_region + SortableLiveRegion status regions: {html}"
    );

    let mut dnd = CTX.with_borrow(|c| c.expect("context mounted"));
    dom.in_runtime(|| {
        dnd.announce("Picked up Card 7");
        dnd.start(
            SortablePayload::new(SortableGroupId::new(1), 7, 0),
            None,
            Point::new(20.0, 30.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
    });
    flush_effects(&mut dom);

    let active_html = dioxus_ssr::render(&dom);
    assert!(active_html.contains("Picked up Card 7"), "{active_html}");
    assert!(active_html.contains("snap-item-7"), "{active_html}");
    assert!(
        EVENTS.with_borrow(|ev| ev
            .iter()
            .any(|e| matches!(e, DndEvent::Started(s) if s.payload.item == 7))),
        "SortableProvider on_event must receive Started events"
    );
}

#[test]
fn sortable_item_outside_group_panics_with_actionable_message() {
    use std::cell::RefCell;

    #[derive(Clone, Props)]
    struct CaptureProps {
        slot: Rc<RefCell<Option<String>>>,
    }
    impl PartialEq for CaptureProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.slot, &other.slot)
        }
    }

    #[component]
    fn OrphanItem(props: CaptureProps) -> Element {
        let msg = capture_panic(|| {
            let _ = SortableItem(SortableItemProps {
                id: 1u32,
                position: 0,
                label: None,
                disabled: false,
                touch: TouchSense::default(),
                as_tag: ElementTag::Div,
                attributes: Vec::new(),
                children: VNode::empty(),
            });
        });
        *props.slot.borrow_mut() = Some(msg);
        rsx! {}
    }

    let captured = Rc::new(RefCell::new(None::<String>));
    let mut dom = VirtualDom::new_with_props(
        |props: CaptureProps| {
            rsx! {
                SortableProvider::<u32> {
                    OrphanItem { slot: props.slot }
                }
            }
        },
        CaptureProps {
            slot: captured.clone(),
        },
    );
    dom.rebuild_in_place();
    let msg = captured.borrow().clone().expect("panic captured");
    assert!(msg.contains("SortableItem<u32>"), "{msg}");
    assert!(msg.contains("SortableGroup<u32>"), "{msg}");
    assert!(msg.contains("SortableCollection<u32>"), "{msg}");
    assert!(msg.contains("SortableProvider<u32>"), "{msg}");
}

#[test]
fn sortable_group_live_preview_translates_displaced_items_and_clears_on_drop() {
    use crate::core::components::update_drag_hover;
    use crate::core::{DropEffect, ZoneRegistry};
    use std::cell::RefCell;

    type SceneState = (
        DndContext<SortablePayload<u32>>,
        ZoneRegistry<SortablePayload<u32>>,
    );
    thread_local! {
        static STATE: RefCell<Option<SceneState>> = const { RefCell::new(None) };
    }

    const G1: SortableGroupId = SortableGroupId::new(401);
    const G2: SortableGroupId = SortableGroupId::new(402);

    #[component]
    fn PreviewBoard() -> Element {
        let dnd = use_sortable_dnd::<u32>();
        let reg = use_zone_registry::<SortablePayload<u32>>();
        STATE.with_borrow_mut(|slot| *slot = Some((dnd, reg)));
        rsx! {
            SortableGroup::<u32> {
                id: G1,
                live_preview: true,
                transition: Duration::from_millis(150),
                on_reorder: move |_| {},
                SortableItem::<u32> { id: 1, position: 0, "data-test-id": "p-1", "one" }
                SortableItem::<u32> { id: 2, position: 1, "data-test-id": "p-2", "two" }
                SortableItem::<u32> { id: 3, position: 2, "data-test-id": "p-3", "three" }
            }
            SortableGroup::<u32> {
                id: G2,
                live_preview: true,
                on_reorder: move |_| {},
                SortableItem::<u32> { id: 4, position: 0, "data-test-id": "p-4", "four" }
            }
        }
    }

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> { PreviewBoard {} }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush_effects(&mut dom);

    // Idle: no live_preview transforms or data-dnd-motion.
    let idle_html = dioxus_ssr::render(&dom);
    assert!(
        !idle_html.contains("translate3d") && !idle_html.contains(r#"data-dnd-motion="true""#),
        "idle items must not emit live_preview styles: {idle_html}"
    );

    let (mut dnd, mut reg) = STATE.with_borrow(|s| s.expect("board mounted"));
    let records = dom.in_runtime(|| reg.records());
    let g1_zone = records[0].id;
    let i1_zone = records[1].id;
    let i2_zone = records[2].id;
    let i3_zone = records[3].id;

    dom.in_runtime(|| {
        reg.set_rect(g1_zone, Rect::new(0.0, 0.0, 120.0, 200.0));
        reg.set_rect(i1_zone, Rect::new(0.0, 0.0, 120.0, 40.0));
        reg.set_rect(i2_zone, Rect::new(0.0, 44.0, 120.0, 40.0));
        reg.set_rect(i3_zone, Rect::new(0.0, 88.0, 120.0, 40.0));

        dnd.start(
            SortablePayload::new(G1, 1, 0),
            Some(g1_zone),
            Point::new(50.0, 120.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
        // Hover bottom half of item 3 -> DropPlacement::After(3) shifts items 2 and 3 up by -44px.
        update_drag_hover(
            reg,
            &mut dnd,
            None,
            Point::new(50.0, 120.0),
            DropEffect::Move,
        );
    });
    flush_effects(&mut dom);

    let html = dioxus_ssr::render(&dom);
    let tag_of = |html: &str, id: &str| -> String {
        html.split("<div ")
            .find(|s| s.contains(&format!(r#"data-test-id="{id}""#)))
            .and_then(|s| s.split('>').next())
            .expect("item opening tag")
            .to_string()
    };

    let tag1 = tag_of(&html, "p-1");
    let tag2 = tag_of(&html, "p-2");
    let tag3 = tag_of(&html, "p-3");
    let tag4 = tag_of(&html, "p-4");

    assert!(
        !tag1.contains("translate3d") && !tag1.contains("data-dnd-motion"),
        "dragged item must not displace itself: <div {tag1}>"
    );
    assert!(
        tag2.contains("translate3d(0px, -44px, 0)")
            && tag2.contains("transition: transform 150ms ease;")
            && tag2.contains(r#"data-dnd-motion="true""#),
        "item 2 must displace up by -44px: <div {tag2}>"
    );
    assert!(
        tag3.contains("translate3d(0px, -44px, 0)")
            && tag3.contains("transition: transform 150ms ease;")
            && tag3.contains(r#"data-dnd-motion="true""#),
        "item 3 must displace up by -44px: <div {tag3}>"
    );
    assert!(
        !tag4.contains("translate3d") && !tag4.contains("data-dnd-motion"),
        "items in other groups must not displace: <div {tag4}>"
    );

    // Hover group background below items -> DropPlacement::Append still shifts items 2 and 3.
    dom.in_runtime(|| {
        let p = Point::new(50.0, 170.0);
        dnd.update_pointer(p);
        update_drag_hover(reg, &mut dnd, None, p, DropEffect::Move);
    });
    flush_effects(&mut dom);
    let append_html = dioxus_ssr::render(&dom);
    assert!(
        tag_of(&append_html, "p-2").contains("translate3d(0px, -44px, 0)"),
        "hovering group background must project Append: {append_html}"
    );

    // Ending drag clears transforms immediately.
    dom.in_runtime(|| dnd.cancel());
    flush_effects(&mut dom);
    let cleared_html = dioxus_ssr::render(&dom);
    assert!(
        !cleared_html.contains("translate3d")
            && !cleared_html.contains(r#"data-dnd-motion="true""#),
        "ending drag must clear live_preview transforms: {cleared_html}"
    );
}

#[test]
fn sortable_group_multi_select_emits_data_selected_batches_drag_rejects_self_and_forwards_events() {
    use crate::core::components::{deliver_drop, DropCompletion, DropDelivery, SettleRoute};
    use crate::core::{DropEffect, ZoneRegistry};
    use crate::multiselect::use_selection;
    use std::cell::RefCell;

    let p = SortablePayload::new(SortableGroupId::new(1), 10u32, 0);
    assert_eq!(p.count(), 1);
    assert_eq!(p.dragged_items(), vec![10]);
    let batch_p = p.with_selected(vec![10, 20, 30]);
    assert_eq!(batch_p.count(), 3);
    assert_eq!(batch_p.dragged_items(), vec![10, 20, 30]);

    let ev = ReorderEvent::new(
        10u32,
        SortableGroupId::new(1),
        SortableGroupId::new(1),
        DropPlacement::Append,
    );
    assert_eq!(ev.moved_items(), vec![10]);
    assert_eq!(ev.with_selected(vec![10, 20]).moved_items(), vec![10, 20]);

    type MultiBoardState = (
        DndContext<SortablePayload<u32>>,
        ZoneRegistry<SortablePayload<u32>>,
        Selection<u32>,
    );
    thread_local! {
        static STATE: RefCell<Option<MultiBoardState>> = const { RefCell::new(None) };
        static REORDERS: RefCell<Vec<ReorderEvent<u32>>> = const { RefCell::new(Vec::new()) };
    }
    REORDERS.with_borrow_mut(Vec::clear);

    const G1: SortableGroupId = SortableGroupId::new(501);
    const G2: SortableGroupId = SortableGroupId::new(502);

    #[component]
    fn MultiBoard() -> Element {
        let dnd = use_sortable_dnd::<u32>();
        let reg = use_zone_registry::<SortablePayload<u32>>();
        let sel = use_selection::<u32>();
        STATE.with_borrow_mut(|slot| *slot = Some((dnd, reg, sel)));
        rsx! {
            SortableGroup::<u32> {
                id: G1,
                selection: Some(sel),
                on_reorder: move |ev| REORDERS.with_borrow_mut(|v| v.push(ev)),
                SortableItem::<u32> { id: 1, position: 0, "data-test-id": "m-1", "one" }
                SortableItem::<u32> { id: 2, position: 1, "data-test-id": "m-2", "two" }
                SortableItem::<u32> { id: 3, position: 2, "data-test-id": "m-3", "three" }
                SortableItem::<u32> { id: 4, position: 3, "data-test-id": "m-4", "four" }
            }
            SortableGroup::<u32> {
                id: G2,
                selection: Some(sel),
                on_reorder: move |ev| REORDERS.with_borrow_mut(|v| v.push(ev)),
                SortableItem::<u32> { id: 5, position: 0, "data-test-id": "m-5", "five" }
            }
        }
    }

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> { MultiBoard {} }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    flush_effects(&mut dom);

    let (mut dnd, mut reg, mut sel) = STATE.with_borrow(|s| s.expect("board mounted"));
    // Select in reverse visual order (3 then 1) plus item 5 from G2 -> visual order in G1 is [1, 3], then 5.
    dom.in_runtime(|| {
        sel.select_only(3);
        sel.toggle(1);
        sel.toggle(5);
    });
    flush_effects(&mut dom);
    assert_eq!(dom.in_runtime(|| sel.items()), vec![3, 1, 5]);

    let html = dioxus_ssr::render(&dom);
    for (id_str, selected) in [
        ("m-1", true),
        ("m-2", false),
        ("m-3", true),
        ("m-4", false),
        ("m-5", true),
    ] {
        let tag = html
            .split("<div ")
            .find(|s| s.contains(&format!(r#"data-test-id="{id_str}""#)))
            .and_then(|s| s.split('>').next())
            .expect("item opening tag");
        assert_eq!(
            tag.contains(r#"data-selected="true""#),
            selected,
            "{id_str} data-selected mismatch: <div {tag}>"
        );
    }

    // Verify item 1's Draggable payload carries `[1, 3, 5]` (visual order in G1 + cross-group key 5),
    // while unselected item 2 carries an empty `selected` vec.
    dom.in_runtime(|| {
        dnd.start(
            SortablePayload::new(G1, 1, 0).with_selected(vec![1, 3, 5]),
            None,
            Point::default(),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
    });
    flush_effects(&mut dom);
    let drag_selected_html = dioxus_ssr::render(&dom);
    let m1_tag = drag_selected_html
        .split("<div ")
        .find(|s| s.contains(r#"data-test-id="m-1""#))
        .and_then(|s| s.split('>').next())
        .expect("m-1 opening tag");
    assert!(
        m1_tag.contains(r#"data-dragging="true""#),
        "selected item 1's payload must match visual-order batch [1, 3, 5]: <div {m1_tag}>"
    );
    dom.in_runtime(|| {
        dnd.cancel();
        dnd.start(
            SortablePayload::new(G1, 2, 1),
            None,
            Point::default(),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
    });
    flush_effects(&mut dom);
    let drag_unselected_html = dioxus_ssr::render(&dom);
    let m2_tag = drag_unselected_html
        .split("<div ")
        .find(|s| s.contains(r#"data-test-id="m-2""#))
        .and_then(|s| s.split('>').next())
        .expect("m-2 opening tag");
    assert!(
        m2_tag.contains(r#"data-dragging="true""#),
        "unselected item 2 must carry empty selected batch: <div {m2_tag}>"
    );
    dom.in_runtime(|| dnd.cancel());
    flush_effects(&mut dom);

    let records = dom.in_runtime(|| reg.records());
    let i1_zone = records[1].id;
    let i3_zone = records[3].id;
    let i4_zone = records[4].id;
    let g2_zone = records[5].id;

    // Dropping batch [1, 3] onto 1 or 3 must be rejected for both pointer and keyboard queries.
    let batch_payload = SortablePayload::new(G1, 1, 0).with_selected(vec![1, 3]);
    for mode in [DragMode::default(), DragMode::Keyboard] {
        let mut query = DropQuery::new(batch_payload.clone());
        query.mode = mode;
        query.proposed_effect = DropEffect::Move;
        let acceptable: Vec<ZoneId> = dom.in_runtime(|| {
            reg.acceptable_query(&query)
                .into_iter()
                .map(|r| r.id)
                .collect()
        });
        assert!(
            !acceptable.contains(&i1_zone) && !acceptable.contains(&i3_zone),
            "batch drop onto any item in payload.selected must be rejected ({mode:?})"
        );
        assert!(
            acceptable.contains(&i4_zone) && acceptable.contains(&g2_zone),
            "non-selected item and other group must accept batch ({mode:?})"
        );
    }

    // deliver_drop onto item 3 is Rejected; direct on_drop onto item 3 is a no-op.
    dom.in_runtime(|| {
        reg.set_rect(i3_zone, Rect::new(0.0, 80.0, 100.0, 40.0));
        reg.set_rect(i4_zone, Rect::new(0.0, 120.0, 100.0, 40.0));
        reg.set_rect(g2_zone, Rect::new(200.0, 0.0, 100.0, 200.0));
        dnd.start(
            batch_payload.clone(),
            None,
            Point::new(50.0, 90.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
        let rejected = deliver_drop(
            reg,
            &mut dnd,
            SettleRoute::Disabled,
            DropCompletion::None,
            i3_zone,
            Point::new(50.0, 90.0),
            DropEffect::Move,
        );
        assert_eq!(rejected, DropDelivery::Rejected);

        // Direct on_drop invocation is also a no-op.
        records[3]
            .on_drop
            .call(DropOutcome::new(batch_payload.clone(), i3_zone));
    });
    assert!(REORDERS.with_borrow(|v| v.is_empty()));

    // Drop batch onto item 4 (bottom edge -> After(4)) forwards `selected: [1, 3]`.
    dom.in_runtime(|| {
        let delivered = deliver_drop(
            reg,
            &mut dnd,
            SettleRoute::Disabled,
            DropCompletion::None,
            i4_zone,
            Point::new(50.0, 155.0),
            DropEffect::Move,
        );
        assert_eq!(delivered, DropDelivery::Delivered);

        // Drop batch onto G2 group background (Append) also forwards `selected: [1, 3]`.
        dnd.start(
            batch_payload.clone(),
            None,
            Point::new(250.0, 50.0),
            Point::default(),
            DropEffect::Move,
            DragMode::default(),
        );
        let delivered_group = deliver_drop(
            reg,
            &mut dnd,
            SettleRoute::Disabled,
            DropCompletion::None,
            g2_zone,
            Point::new(250.0, 50.0),
            DropEffect::Move,
        );
        assert_eq!(delivered_group, DropDelivery::Delivered);
    });

    REORDERS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            [
                ReorderEvent::new(1, G1, G1, DropPlacement::After(4)).with_selected(vec![1, 3]),
                ReorderEvent::new(1, G1, G2, DropPlacement::Append).with_selected(vec![1, 3]),
            ]
        );
    });
}

#[test]
fn apply_multi_reorder_and_multi_group_reorder_handle_batches_atomically() {
    let g1 = SortableGroupId::new(1);
    let g2 = SortableGroupId::new(2);
    let g3 = SortableGroupId::new(3);

    // Single-item delegation (empty or len 1).
    let mut single = vec![1u32, 2, 3];
    assert_eq!(
        apply_multi_reorder(
            &mut single,
            &ReorderEvent::new(1, g1, g1, DropPlacement::On(3))
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(single, vec![3, 2, 1]);

    // Same-list batch Before, deduplicating batch keys in order.
    let mut list = vec![1u32, 2, 3, 4, 5];
    assert_eq!(
        apply_multi_reorder(
            &mut list,
            &ReorderEvent::new(1, g1, g1, DropPlacement::Before(5)).with_selected(vec![1, 3, 1])
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(list, vec![2, 4, 1, 3, 5]);

    // Same-list batch After.
    assert_eq!(
        apply_multi_reorder(
            &mut list,
            &ReorderEvent::new(1, g1, g1, DropPlacement::After(2)).with_selected(vec![1, 3])
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(list, vec![2, 1, 3, 4, 5]);

    // Same-list batch On inserts contiguously before `over`.
    assert_eq!(
        apply_multi_reorder(
            &mut list,
            &ReorderEvent::new(1, g1, g1, DropPlacement::On(5)).with_selected(vec![1, 3])
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(list, vec![2, 4, 1, 3, 5]);

    // Already-in-place -> NoOp.
    assert_eq!(
        apply_multi_reorder(
            &mut list,
            &ReorderEvent::new(1, g1, g1, DropPlacement::Before(5)).with_selected(vec![1, 3])
        ),
        ReorderOutcome::NoOp
    );

    // Target inside batch -> NoOp untouched.
    let snapshot = list.clone();
    assert_eq!(
        apply_multi_reorder(
            &mut list,
            &ReorderEvent::new(1, g1, g1, DropPlacement::After(3)).with_selected(vec![1, 3])
        ),
        ReorderOutcome::NoOp
    );
    assert_eq!(list, snapshot);

    // Missing target -> MissingTarget untouched.
    assert_eq!(
        apply_multi_reorder(
            &mut list,
            &ReorderEvent::new(1, g1, g1, DropPlacement::Before(99)).with_selected(vec![1, 3])
        ),
        ReorderOutcome::MissingTarget
    );
    assert_eq!(list, snapshot);

    // Cross-group on same-list helper -> CrossGroup untouched.
    assert_eq!(
        apply_multi_reorder(
            &mut list,
            &ReorderEvent::new(1, g1, g2, DropPlacement::Append).with_selected(vec![1, 3])
        ),
        ReorderOutcome::CrossGroup
    );
    assert_eq!(list, snapshot);

    // Non-Clone struct support with apply_multi_reorder_by and apply_multi_group_reorder_by.
    #[derive(Debug, PartialEq, Eq)]
    struct Item(u32);
    let mut owned = vec![Item(1), Item(2), Item(3), Item(4)];
    assert_eq!(
        apply_multi_reorder_by(
            &mut owned,
            &ReorderEvent::new(1, g1, g1, DropPlacement::Append).with_selected(vec![1, 2]),
            |i| i.0,
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(owned, vec![Item(3), Item(4), Item(1), Item(2)]);

    // Multi-group batch moves: same-group, cross-group, mixed-group selection, new group Append, atomic errors.
    let mut groups = HashMap::from([(g1, vec![1u32, 2, 3]), (g2, vec![4, 5])]);
    // Mixed-group selection [1 (from g1), 5 (from g2)] moved After(4) in g2.
    assert_eq!(
        apply_multi_group_reorder(
            &mut groups,
            &ReorderEvent::new(1, g1, g2, DropPlacement::After(4)).with_selected(vec![1, 5])
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(groups[&g1], vec![2, 3]);
    assert_eq!(groups[&g2], vec![4, 1, 5]);

    // Missing target leaves all groups completely untouched (atomic).
    let before_err = groups.clone();
    assert_eq!(
        apply_multi_group_reorder(
            &mut groups,
            &ReorderEvent::new(2, g1, g2, DropPlacement::Before(999)).with_selected(vec![2, 3])
        ),
        ReorderOutcome::MissingTarget
    );
    assert_eq!(groups, before_err);

    // Target inside batch -> NoOp untouched.
    assert_eq!(
        apply_multi_group_reorder(
            &mut groups,
            &ReorderEvent::new(1, g2, g2, DropPlacement::On(5)).with_selected(vec![1, 5])
        ),
        ReorderOutcome::NoOp
    );
    assert_eq!(groups, before_err);

    // Append batch into missing g3 creates g3.
    assert_eq!(
        apply_multi_group_reorder(
            &mut groups,
            &ReorderEvent::new(2, g1, g3, DropPlacement::Append).with_selected(vec![2, 1])
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(groups[&g1], vec![3]);
    assert_eq!(groups[&g2], vec![4, 5]);
    assert_eq!(groups[&g3], vec![2, 1]);

    // Struct variant `apply_multi_group_reorder_by` (non-Clone).
    let mut struct_groups = HashMap::from([
        (g1, vec![Item(10), Item(20), Item(30)]),
        (g2, vec![Item(40), Item(50)]),
    ]);
    assert_eq!(
        apply_multi_group_reorder_by(
            &mut struct_groups,
            &ReorderEvent::new(10, g1, g2, DropPlacement::Before(50)).with_selected(vec![10, 30]),
            |i| i.0,
        ),
        ReorderOutcome::Applied
    );
    assert_eq!(struct_groups[&g1], vec![Item(20)]);
    assert_eq!(
        struct_groups[&g2],
        vec![Item(40), Item(10), Item(30), Item(50)]
    );
}

#[test]
fn sortable_semantic_tags_render_table_tbody_and_tr_without_div_wrappers() {
    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                table {
                    SortableCollection::<u32> {
                        items: vec![1u32, 2],
                        item_key: move |id: u32| id.to_string(),
                        as_tag: ElementTag::Tbody,
                        item_tag: ElementTag::Tr,
                        on_reorder: move |_| {},
                        render: move |id: u32| rsx! { td { "row-{id}" } },
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains(r#"<tbody data-sortable-group="true""#),
        "SortableCollection as_tag: Tbody must render <tbody data-sortable-group=\"true\">: {html}"
    );
    assert_eq!(
        html.matches("<tr ").count(),
        2,
        "SortableCollection item_tag: Tr must render one <tr> per item: {html}"
    );
    assert!(
        html.contains(r#"data-sortable-item="true""#),
        "<tr> items must carry data-sortable-item=\"true\": {html}"
    );
    assert!(
        !html.contains("<div"),
        "table SortableCollection must not inject any <div> wrappers: {html}"
    );
}
