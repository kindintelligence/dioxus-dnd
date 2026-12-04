//! Collision resolution: zone `priority`, `CollisionDetector::FirstMatch`
//! ordering and recovery, and rejecting zones under the pointer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_dnd::core::{rank_collisions, CollisionRequest, ZoneCandidate};
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

// --- FirstMatch prefers strategy-2 exact hit over strategy-1 recovery ------

#[test]
fn first_match_with_default_recovery_radius_prefers_strategy_two_exact_hit_over_strategy_one_recovery(
) {
    #[derive(Clone, Props)]
    struct SceneProps {
        dnd_slot: Rc<Cell<Option<DndContext<u32>>>>,
        dropped_to: Rc<Cell<Option<ZoneId>>>,
    }
    impl PartialEq for SceneProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
                && Rc::ptr_eq(&self.dropped_to, &other.dropped_to)
        }
    }

    #[component]
    fn CaptureDnd(dnd_slot: Rc<Cell<Option<DndContext<u32>>>>) -> Element {
        dnd_slot.set(Some(use_dnd::<u32>()));
        rsx! {}
    }

    fn app(props: SceneProps) -> Element {
        let drop_a = props.dropped_to.clone();
        let drop_b = props.dropped_to.clone();
        rsx! {
            DndProvider::<u32> {
                release: ReleasePolicy::first_match([
                    CollisionStrategy::PointerWithin,
                    CollisionStrategy::RectIntersection,
                ]),
                DragSimProbe::<u32> {}
                CaptureDnd { dnd_slot: props.dnd_slot }
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    on_drop: move |o: DropOutcome<u32>| drop_a.set(Some(o.to)),
                    "zone-a"
                }
                DropZone::<u32> {
                    id: ZoneId::new(2),
                    on_drop: move |o: DropOutcome<u32>| drop_b.set(Some(o.to)),
                    "zone-b"
                }
            }
        }
    }

    let dnd_slot = Rc::new(Cell::new(None));
    let dropped_to = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        SceneProps {
            dnd_slot: dnd_slot.clone(),
            dropped_to: dropped_to.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    sim.place(
        dom.vdom(),
        ZoneId::new(1),
        Rect::new(0.0, 0.0, 100.0, 100.0),
    );
    sim.place(
        dom.vdom(),
        ZoneId::new(2),
        Rect::new(120.0, 0.0, 100.0, 100.0),
    );

    let mut dnd = dnd_slot.get().expect("dnd captured");
    dom.in_runtime(|| {
        dnd.start_with_id(
            DragId::auto(),
            DragStart::new(1u32, Point::new(0.0, 0.0))
                .with_grab(Point::new(5.0, 20.0))
                .with_source_rect(Some(Rect::new(0.0, 0.0, 40.0, 40.0))),
        );
    });

    // At (108, 50), pointer is 8px from Zone A and 12px from Zone B, while
    // active_rect (103, 30, 40, 40) strictly intersects Zone B (120..143).
    sim.move_to(dom.vdom(), Point::new(108.0, 50.0));
    assert_eq!(
        sim.over(dom.vdom()),
        Some(ZoneId::new(2)),
        "precondition: hover picks exact RectIntersection hit on Zone B"
    );

    let released = sim.release(dom.vdom());
    assert_eq!(
        released,
        Some(ZoneId::new(2)),
        "release must match hover and pick strategy 2 exact hit (Zone B), not strategy 1 recovery (Zone A)"
    );
    assert_eq!(dropped_to.get(), Some(ZoneId::new(2)));
}

// --- FirstMatch([PointerWithin, ClosestCorners]) recovery routing -----------

#[test]
fn first_match_pointer_within_closest_corners_uses_closest_corners_in_recovery() {
    const ZONE_A: ZoneId = ZoneId::new(1);
    const ZONE_B: ZoneId = ZoneId::new(2);
    let rect_a = Rect::new(0.0, 0.0, 200.0, 100.0);
    let rect_b = Rect::new(100.0, 115.0, 10.0, 10.0);
    let near_miss = Point::new(100.0, 105.0);
    let inside_a = Point::new(100.0, 50.0);

    let mut failures = Vec::new();

    let cand_a = ZoneCandidate::new(ZONE_A, rect_a, 0);
    let cand_b = ZoneCandidate::new(ZONE_B, rect_b, 1);
    let ranked = rank_collisions(
        CollisionDetector::FirstMatch(vec![
            CollisionStrategy::PointerWithin,
            CollisionStrategy::ClosestCorners,
        ]),
        CollisionRequest::new(near_miss, 1u32, vec![cand_a, cand_b]).with_max_distance(48.0),
    );
    if ranked.first().map(|c| c.zone) != Some(ZONE_B) {
        failures.push(format!(
            "Part A (rank_collisions): expected Zone B ({ZONE_B}) via ClosestCorners recovery, got {ranked:?}"
        ));
    }

    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                release: ReleasePolicy::first_match(vec![
                    CollisionStrategy::PointerWithin,
                    CollisionStrategy::ClosestCorners,
                ])
                .with_recovery_radius(48.0),
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZONE_A,
                    on_drop: move |_| {},
                    "A"
                }
                DropZone::<u32> {
                    id: ZONE_B,
                    on_drop: move |_| {},
                    "B"
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<u32>();
    sim.place(dom.vdom(), ZONE_A, rect_a);
    sim.place(dom.vdom(), ZONE_B, rect_b);

    sim.pick_up(dom.vdom(), 1u32);
    sim.move_to(dom.vdom(), near_miss);
    let dropped_near = sim.release(dom.vdom());
    if dropped_near != Some(ZONE_B) {
        failures.push(format!(
            "Part B (DndProvider recovery): expected release -> Some({ZONE_B}), got {dropped_near:?}"
        ));
    }

    sim.pick_up(dom.vdom(), 1u32);
    sim.move_to(dom.vdom(), inside_a);
    let dropped_inside = sim.release(dom.vdom());
    if dropped_inside != Some(ZONE_A) {
        failures.push(format!(
            "Part C (exact hit sanity): expected release -> Some({ZONE_A}), got {dropped_inside:?}"
        ));
    }

    assert!(
        failures.is_empty(),
        "FirstMatch([PointerWithin, ClosestCorners]) failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// --- Priority prop on TreeNodeTarget, SortableGroup, SortableCollection -----

#[test]
fn priority_prop_works_on_tree_node_target_sortable_group_and_sortable_collection() {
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
        let mut dom = TestDom::new_with_props(
            tree_app,
            TreePrioProps {
                events: events.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<u64>();
        let overlap = Rect::new(0.0, 0.0, 200.0, 40.0);
        let high_zone = sim.place_by_label(dom.vdom(), "HighTree", overlap);
        let _low_zone = sim.place_by_label(dom.vdom(), "LowTree", overlap);

        sim.pick_up(dom.vdom(), 99u64);
        sim.move_to(dom.vdom(), Point::new(100.0, 20.0));
        assert_eq!(sim.release(dom.vdom()), Some(high_zone));
        flush(&mut dom);

        let recorded = events.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].target, NodeId::new(1));
        assert_eq!(recorded[0].payload, 99u64);
    }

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
        let mut dom = TestDom::new_with_props(
            group_app,
            GroupPrioProps {
                events: events.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        let overlap = Rect::new(0.0, 0.0, 240.0, 200.0);
        let high_zone = sim.place_by_label(dom.vdom(), "HighGroup", overlap);
        let _low_zone = sim.place_by_label(dom.vdom(), "LowGroup", overlap);

        sim.pick_up(dom.vdom(), SortablePayload::new(SRC_GROUP, 7u32, 0));
        sim.move_to(dom.vdom(), Point::new(120.0, 120.0));
        assert_eq!(sim.release(dom.vdom()), Some(high_zone));
        flush(&mut dom);

        let recorded = events.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].to_group, HIGH_GROUP);
        assert_eq!(recorded[0].active, 7u32);
        assert_eq!(recorded[0].target, DropPlacement::Append);
    }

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
        let mut dom = TestDom::new_with_props(
            col_app,
            ColPrioProps {
                events: events.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        let overlap = Rect::new(0.0, 0.0, 240.0, 200.0);
        let high_col_zone = sim.place_by_label(dom.vdom(), "HighCol", overlap);
        let _low_col_zone = sim.place_by_label(dom.vdom(), "LowCol", overlap);

        sim.pick_up(dom.vdom(), SortablePayload::new(SRC_COL, 8u32, 0));
        sim.move_to(dom.vdom(), Point::new(120.0, 160.0));
        assert_eq!(sim.release(dom.vdom()), Some(high_col_zone));
        flush(&mut dom);

        let recorded = events.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].to_group, HIGH_COL);
        assert_eq!(recorded[0].active, 8u32);
        assert_eq!(recorded[0].target, DropPlacement::Append);
    }
}

// --- Collision `priority`, `CollisionDetector::FirstMatch`, `data-rejected` --

#[derive(Debug, Clone, PartialEq)]
struct PriorityPayload(u8);

#[test]
fn collision_priority_beats_mount_order_under_pointer_within_and_rect_intersection() {
    #[derive(Clone, Props)]
    struct PriorityProps {
        strategy: CollisionStrategy,
        drops: Rc<RefCell<Vec<&'static str>>>,
        world_slot: Rc<Cell<Option<DndWorld<PriorityPayload>>>>,
    }
    impl PartialEq for PriorityProps {
        fn eq(&self, other: &Self) -> bool {
            self.strategy == other.strategy
                && Rc::ptr_eq(&self.drops, &other.drops)
                && Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn app(props: PriorityProps) -> Element {
        let world = use_dnd_world::<PriorityPayload>();
        props.world_slot.set(Some(world));
        let drops_header = props.drops.clone();
        let drops_canvas = props.drops.clone();
        rsx! {
            DndProvider::<PriorityPayload> {
                release: ReleasePolicy::strategy(props.strategy).with_recovery_radius(0.0),
                DragSimProbe::<PriorityPayload> {}
                DropZone::<PriorityPayload> {
                    label: "FloatingHeader",
                    priority: 10,
                    on_drop: move |_| drops_header.borrow_mut().push("header"),
                    "Floating Header"
                }
                DropZone::<PriorityPayload> {
                    label: "FullBleedCanvas",
                    priority: 0,
                    on_drop: move |_| drops_canvas.borrow_mut().push("canvas"),
                    "Canvas"
                }
            }
        }
    }

    {
        let drops = Rc::new(RefCell::new(Vec::new()));
        let world_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            PriorityProps {
                strategy: CollisionStrategy::PointerWithin,
                drops: drops.clone(),
                world_slot,
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<PriorityPayload>();
        let header = sim.place_by_label(
            dom.vdom(),
            "FloatingHeader",
            Rect::new(0.0, 0.0, 200.0, 60.0),
        );
        let canvas = sim.place_by_label(
            dom.vdom(),
            "FullBleedCanvas",
            Rect::new(0.0, 0.0, 500.0, 500.0),
        );

        sim.pick_up(dom.vdom(), PriorityPayload(1));
        sim.move_to(dom.vdom(), Point::new(50.0, 30.0));
        assert_eq!(
            sim.over(dom.vdom()),
            Some(header),
            "priority 10 header must win PointerWithin overlap"
        );
        assert_eq!(sim.release(dom.vdom()), Some(header));

        sim.pick_up(dom.vdom(), PriorityPayload(2));
        sim.move_to(dom.vdom(), Point::new(50.0, 200.0));
        assert_eq!(sim.over(dom.vdom()), Some(canvas));
        assert_eq!(sim.release(dom.vdom()), Some(canvas));
        assert_eq!(*drops.borrow(), vec!["header", "canvas"]);
    }

    {
        let drops = Rc::new(RefCell::new(Vec::new()));
        let world_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            PriorityProps {
                strategy: CollisionStrategy::RectIntersection,
                drops: drops.clone(),
                world_slot: world_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let world = world_slot.get().expect("world mounted");
        let mut sim = drag_sim::<PriorityPayload>();
        let header = sim.place_by_label(
            dom.vdom(),
            "FloatingHeader",
            Rect::new(0.0, 0.0, 200.0, 60.0),
        );
        let _canvas = sim.place_by_label(
            dom.vdom(),
            "FullBleedCanvas",
            Rect::new(0.0, 0.0, 500.0, 500.0),
        );

        sim.pick_up(dom.vdom(), PriorityPayload(3));
        dom.in_runtime(|| {
            world
                .context()
                .set_source_rect(Some(Rect::new(0.0, 0.0, 100.0, 100.0)));
        });
        // active_rect (50, 50, 100, 100) overlaps header by 1000 sq px vs canvas by 10000 sq px.
        sim.move_to(dom.vdom(), Point::new(50.0, 50.0));
        assert_eq!(
            sim.over(dom.vdom()),
            Some(header),
            "priority 10 header must win RectIntersection despite smaller overlap area"
        );
        assert_eq!(sim.release(dom.vdom()), Some(header));
        assert_eq!(*drops.borrow(), vec!["header"]);
    }
}

#[derive(Debug, Clone, PartialEq)]
struct FirstMatchPayload(u32);

#[test]
fn first_match_hits_pointer_within_falls_back_to_closest_corners_and_skips_rejecting_zone() {
    #[derive(Clone, Props)]
    struct Props {
        drops: Rc<RefCell<Vec<&'static str>>>,
        world_slot: Rc<Cell<Option<DndWorld<FirstMatchPayload>>>>,
    }
    impl PartialEq for Props {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.drops, &other.drops) && Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn app(props: Props) -> Element {
        let world = use_dnd_world::<FirstMatchPayload>();
        props.world_slot.set(Some(world));
        let drops_r = props.drops.clone();
        let drops_b = props.drops.clone();
        let drops_a = props.drops.clone();
        let policy = ReleasePolicy::first_match([
            CollisionStrategy::PointerWithin,
            CollisionStrategy::ClosestCorners,
        ])
        .with_recovery_radius(0.0);
        assert!(matches!(
            policy.collision,
            CollisionDetector::FirstMatch(ref list)
                if list.as_slice() == [CollisionStrategy::PointerWithin, CollisionStrategy::ClosestCorners]
        ));

        rsx! {
            DndProvider::<FirstMatchPayload> {
                release: policy,
                DragSimProbe::<FirstMatchPayload> {}
                DropZone::<FirstMatchPayload> {
                    label: "RejectZone",
                    id: ZoneId::new(10),
                    class: "zone-reject",
                    accepts: move |q: DropQuery<FirstMatchPayload>| q.payload.0 >= 100,
                    on_drop: move |_| drops_r.borrow_mut().push("reject"),
                    "Reject"
                }
                DropZone::<FirstMatchPayload> {
                    label: "FallbackZone",
                    id: ZoneId::new(20),
                    class: "zone-fallback",
                    on_drop: move |_| drops_b.borrow_mut().push("fallback"),
                    "Fallback"
                }
                DropZone::<FirstMatchPayload> {
                    label: "DirectZone",
                    id: ZoneId::new(30),
                    class: "zone-direct",
                    on_drop: move |_| drops_a.borrow_mut().push("direct"),
                    "Direct"
                }
            }
        }
    }

    let drops = Rc::new(RefCell::new(Vec::new()));
    let world_slot = Rc::new(Cell::new(None));
    let mut dom = TestDom::new_with_props(
        app,
        Props {
            drops: drops.clone(),
            world_slot: world_slot.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let world = world_slot.get().expect("world mounted");
    let mut sim = drag_sim::<FirstMatchPayload>();
    let _reject = sim.place_by_label(dom.vdom(), "RejectZone", Rect::new(0.0, 0.0, 80.0, 80.0));
    let fallback = sim.place_by_label(
        dom.vdom(),
        "FallbackZone",
        Rect::new(100.0, 0.0, 80.0, 80.0),
    );
    let direct = sim.place_by_label(dom.vdom(), "DirectZone", Rect::new(300.0, 0.0, 80.0, 80.0));

    let set_active_shape = || {
        dom.in_runtime(|| {
            world
                .context()
                .set_source_rect(Some(Rect::new(0.0, 0.0, 80.0, 60.0)));
        });
    };

    sim.pick_up(dom.vdom(), FirstMatchPayload(1));
    set_active_shape();
    sim.move_to(dom.vdom(), Point::new(310.0, 20.0));
    assert_eq!(sim.over(dom.vdom()), Some(direct));
    assert_eq!(sim.release(dom.vdom()), Some(direct));

    sim.pick_up(dom.vdom(), FirstMatchPayload(1));
    set_active_shape();
    sim.move_to(dom.vdom(), Point::new(90.0, 20.0));
    assert_eq!(sim.over(dom.vdom()), Some(fallback));
    assert_eq!(sim.release(dom.vdom()), Some(fallback));

    sim.pick_up(dom.vdom(), FirstMatchPayload(1));
    set_active_shape();
    sim.move_to(dom.vdom(), Point::new(60.0, 20.0));
    flush(&mut dom);
    assert_eq!(
        sim.over(dom.vdom()),
        Some(fallback),
        "FirstMatch must skip rejecting PointerWithin zone and fall through to ClosestCorners"
    );
    let html = dioxus_ssr::render(dom.vdom());
    let reject_tag = open_tag_with(&html, "div", r#"class="zone-reject""#);
    let fallback_tag = open_tag_with(&html, "div", r#"class="zone-fallback""#);
    assert!(
        reject_tag.contains(r#"data-rejected="true""#),
        "rejecting zone under pointer must emit data-rejected=\"true\": <div {reject_tag}>"
    );
    assert!(
        fallback_tag.contains(r#"data-over="true""#) && !fallback_tag.contains("data-rejected"),
        "fallback accepting zone must emit data-over=\"true\": <div {fallback_tag}>"
    );
    assert_eq!(sim.release(dom.vdom()), Some(fallback));

    assert_eq!(*drops.borrow(), vec!["direct", "fallback", "fallback"]);
}

#[derive(Debug, Clone, PartialEq)]
struct RejectPayload(u32);

#[test]
fn drop_zone_data_rejected_present_only_while_hovered_by_rejecting_drag() {
    fn app() -> Element {
        rsx! {
            DndProvider::<RejectPayload> {
                DragSimProbe::<RejectPayload> {}
                DropZone::<RejectPayload> {
                    label: "Accepting",
                    class: "zone-accept",
                    accepts: move |q: DropQuery<RejectPayload>| q.payload.0 > 0,
                    on_drop: move |_| {},
                    "Accepting"
                }
                DropZone::<RejectPayload> {
                    label: "Rejecting",
                    class: "zone-reject",
                    accepts: move |q: DropQuery<RejectPayload>| q.payload.0 >= 100,
                    on_drop: move |_| {},
                    "Rejecting"
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<RejectPayload>();
    let _accepting = sim.place_by_label(dom.vdom(), "Accepting", Rect::new(0.0, 0.0, 100.0, 80.0));
    let _rejecting =
        sim.place_by_label(dom.vdom(), "Rejecting", Rect::new(150.0, 0.0, 100.0, 80.0));

    let idle = dioxus_ssr::render(dom.vdom());
    assert!(!idle.contains("data-rejected"), "{idle}");

    sim.pick_up(dom.vdom(), RejectPayload(10));
    sim.move_to(dom.vdom(), Point::new(400.0, 400.0));
    flush(&mut dom);
    let outside = dioxus_ssr::render(dom.vdom());
    assert!(
        !outside.contains("data-rejected"),
        "data-rejected must be absent when pointer is outside rejecting zone: {outside}"
    );
    assert!(
        open_tag_with(&outside, "div", r#"class="zone-accept""#).contains(r#"data-active="true""#)
    );

    sim.move_to(dom.vdom(), Point::new(200.0, 40.0));
    flush(&mut dom);
    let over_reject = dioxus_ssr::render(dom.vdom());
    let rej_tag = open_tag_with(&over_reject, "div", r#"class="zone-reject""#);
    let acc_tag = open_tag_with(&over_reject, "div", r#"class="zone-accept""#);
    assert!(
        rej_tag.contains(r#"data-rejected="true""#)
            && !rej_tag.contains("data-over")
            && !rej_tag.contains("data-active"),
        "rejecting zone must emit data-rejected=\"true\" while hovered: <div {rej_tag}>"
    );
    assert!(
        !acc_tag.contains("data-rejected"),
        "accepting zone must never emit data-rejected: <div {acc_tag}>"
    );

    sim.move_to(dom.vdom(), Point::new(50.0, 40.0));
    flush(&mut dom);
    let over_accept = dioxus_ssr::render(dom.vdom());
    assert!(
        !over_accept.contains("data-rejected"),
        "data-rejected must be omitted after leaving rejecting zone: {over_accept}"
    );
    let acc_over = open_tag_with(&over_accept, "div", r#"class="zone-accept""#);
    assert!(
        acc_over.contains(r#"data-active="true""#) && acc_over.contains(r#"data-over="true""#),
        "<div {acc_over}>"
    );

    sim.cancel(dom.vdom());
    flush(&mut dom);
    let after_cancel = dioxus_ssr::render(dom.vdom());
    assert!(!after_cancel.contains("data-rejected"), "{after_cancel}");
}
