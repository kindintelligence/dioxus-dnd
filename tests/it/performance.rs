//! Work stays bounded: geometric pre-filtering, subscription isolation,
//! clone counts and re-render counts at scale.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use dioxus::core::{ElementId, NoOpMutations};
use dioxus::prelude::*;
use dioxus_dnd::core::{GlobalPoint, ScaleFactor};
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

// --- 1. Geometric pre-filtering over 200 zones ---------------------------

#[test]
fn zone_registry_resolve_hover_skips_distant_callbacks_over_200_zones() {
    #[derive(Clone, Props)]
    struct GridProps {
        accepts_calls: Rc<Cell<usize>>,
    }
    impl PartialEq for GridProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.accepts_calls, &other.accepts_calls)
        }
    }

    fn app(props: GridProps) -> Element {
        let accepts_calls = props.accepts_calls.clone();
        rsx! {
            DndProvider::<u32> {
                for idx in 0..200u32 {
                    {
                        let accepts_calls = accepts_calls.clone();
                        rsx! {
                            DropZone::<u32> {
                                key: "{idx}",
                                id: ZoneId::new(idx + 1),
                                accepts: move |_query: DropQuery<u32>| {
                                    accepts_calls.set(accepts_calls.get() + 1);
                                    true
                                },
                                on_drop: move |_| {},
                                "z-{idx}"
                            }
                        }
                    }
                }
                DragSimProbe::<u32> {}
            }
        }
    }

    let accepts_calls = Rc::new(Cell::new(0usize));
    let mut dom = TestDom::new_with_props(
        app,
        GridProps {
            accepts_calls: accepts_calls.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    for row in 0..10usize {
        for col in 0..20usize {
            let id = ZoneId::new((row * 20 + col + 1) as u32);
            sim.place(
                dom.vdom(),
                id,
                Rect::new(col as f64 * 50.0, row as f64 * 50.0, 40.0, 40.0),
            );
        }
    }

    sim.pick_up(dom.vdom(), 7);
    dom.rerender();
    // Count only resolve_hover invocations during the pointer sweep.
    accepts_calls.set(0);

    let mut hits = 0usize;
    let mut misses = 0usize;
    for step in 0..50usize {
        let col = (step * 7) % 20;
        let row = (step * 3) % 10;
        if step % 3 == 0 {
            // 10px gap between columns (x in [col*50 + 40, col*50 + 50)).
            let point = Point::new(col as f64 * 50.0 + 45.0, row as f64 * 50.0 + 20.0);
            sim.move_to(dom.vdom(), point);
            assert_eq!(sim.over(dom.vdom()), None, "gap at step {step} should miss");
            misses += 1;
        } else {
            let expected = ZoneId::new((row * 20 + col + 1) as u32);
            let point = Point::new(col as f64 * 50.0 + 20.0, row as f64 * 50.0 + 20.0);
            sim.move_to(dom.vdom(), point);
            assert_eq!(
                sim.over(dom.vdom()),
                Some(expected),
                "step {step} should hit zone {expected}"
            );
            hits += 1;
        }
    }

    let total_calls = accepts_calls.get();
    assert_eq!(hits + misses, 50);
    assert_eq!(
        total_calls, hits,
        "accepts should run once per geometric hit, never on distant zones"
    );
    assert!(
        total_calls <= 50,
        "expected <= 50 total callbacks across 50 moves over 200 zones, got {total_calls}"
    );
}

// --- 2. Sticky retention skips callbacks beyond recovery_radius ----------

#[test]
fn zone_registry_sticky_retention_skips_callbacks_beyond_recovery_radius() {
    #[derive(Clone, Props)]
    struct StickyProps {
        accepts_calls: Rc<Cell<usize>>,
    }
    impl PartialEq for StickyProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.accepts_calls, &other.accepts_calls)
        }
    }

    fn app(props: StickyProps) -> Element {
        let accepts_calls = props.accepts_calls.clone();
        let policy = ReleasePolicy::default()
            .with_retention(HoverRetention::Sticky)
            .with_recovery_radius(48.0);
        rsx! {
            DndProvider::<u32> {
                release: policy,
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    accepts: move |_query: DropQuery<u32>| {
                        accepts_calls.set(accepts_calls.get() + 1);
                        true
                    },
                    on_drop: move |_| {},
                    "sticky"
                }
                DragSimProbe::<u32> {}
            }
        }
    }

    let accepts_calls = Rc::new(Cell::new(0usize));
    let mut dom = TestDom::new_with_props(
        app,
        StickyProps {
            accepts_calls: accepts_calls.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    sim.place(
        dom.vdom(),
        ZoneId::new(1),
        Rect::new(0.0, 0.0, 100.0, 100.0),
    );
    sim.pick_up(dom.vdom(), 99);

    // Enter zone directly, then drift 20px outside (within 48px recovery_radius).
    sim.move_to(dom.vdom(), Point::new(50.0, 50.0));
    assert_eq!(sim.over(dom.vdom()), Some(ZoneId::new(1)));
    sim.move_to(dom.vdom(), Point::new(120.0, 50.0));
    assert_eq!(
        sim.over(dom.vdom()),
        Some(ZoneId::new(1)),
        "sticky retention should hold hover inside recovery_radius"
    );

    // Move 200px beyond the right edge; distance check must short-circuit before callbacks.
    accepts_calls.set(0);
    sim.move_to(dom.vdom(), Point::new(300.0, 50.0));
    assert_eq!(
        sim.over(dom.vdom()),
        None,
        "hover must clear outside recovery_radius"
    );
    assert_eq!(
        accepts_calls.get(),
        0,
        "accepts must not be called on a far miss beyond recovery_radius"
    );
}

// --- 3. SelectionOrder O(1) clone and pointer-identity equality ----------

#[test]
fn selection_order_clone_and_equality_do_not_clone_elements_over_10k_items() {
    #[derive(Debug)]
    struct CountingKey {
        id: u32,
        clones: Rc<Cell<usize>>,
        comparisons: Rc<Cell<usize>>,
    }

    impl Clone for CountingKey {
        fn clone(&self) -> Self {
            self.clones.set(self.clones.get() + 1);
            Self {
                id: self.id,
                clones: self.clones.clone(),
                comparisons: self.comparisons.clone(),
            }
        }
    }

    impl PartialEq for CountingKey {
        fn eq(&self, other: &Self) -> bool {
            self.comparisons.set(self.comparisons.get() + 1);
            self.id == other.id
        }
    }

    let clones = Rc::new(Cell::new(0usize));
    let comparisons = Rc::new(Cell::new(0usize));

    let make_items = |count: u32, mutate_last: bool| -> Vec<CountingKey> {
        (0..count)
            .map(|id| CountingKey {
                id: if mutate_last && id + 1 == count {
                    id + 1
                } else {
                    id
                },
                clones: clones.clone(),
                comparisons: comparisons.clone(),
            })
            .collect()
    };

    let order = SelectionOrder::from(make_items(10_000, false));
    clones.set(0);
    comparisons.set(0);

    for _ in 0..1_000 {
        let cloned = order.clone();
        assert!(cloned == order);
    }

    assert_eq!(
        clones.get(),
        0,
        "cloning SelectionOrder must bump Rc count without cloning elements"
    );
    assert_eq!(
        comparisons.get(),
        0,
        "comparing cloned SelectionOrder handles must short-circuit via Rc::ptr_eq"
    );

    let equal_distinct = SelectionOrder::from(make_items(10_000, false));
    assert!(order == equal_distinct);
    assert_eq!(comparisons.get(), 10_000);

    comparisons.set(0);
    let unequal_distinct = SelectionOrder::from(make_items(10_000, true));
    assert!(order != unequal_distinct);
    assert_eq!(comparisons.get(), 10_000);
}

// --- 4. DndMonitor single- and multi-listener FIFO burst -----------------

#[test]
fn dnd_monitor_single_and_multi_listener_burst_preserves_fifo_order() {
    #[derive(Debug, Clone, PartialEq)]
    enum EventTag {
        Started,
        Moved(i32),
        TargetChanged(Option<ZoneId>, Option<ZoneId>),
        Dropped(ZoneId),
        Cancelled,
    }

    fn tag_event(ev: DndEvent<u32>) -> EventTag {
        match ev {
            DndEvent::Started(_) => EventTag::Started,
            DndEvent::Moved(snap) => EventTag::Moved(snap.pointer.x as i32),
            DndEvent::TargetChanged {
                previous, current, ..
            } => EventTag::TargetChanged(previous, current),
            DndEvent::Dropped(receipt) => EventTag::Dropped(receipt.outcome.to),
            DndEvent::Cancelled { .. } => EventTag::Cancelled,
            _ => unreachable!("unexpected DndEvent variant"),
        }
    }

    #[derive(Clone, Props)]
    struct ListenerProps {
        index: usize,
        per_listener: Rc<RefCell<Vec<Vec<EventTag>>>>,
        global_order: Rc<RefCell<Vec<(usize, EventTag)>>>,
    }
    impl PartialEq for ListenerProps {
        fn eq(&self, other: &Self) -> bool {
            self.index == other.index
                && Rc::ptr_eq(&self.per_listener, &other.per_listener)
                && Rc::ptr_eq(&self.global_order, &other.global_order)
        }
    }

    #[component]
    fn MonitorListener(props: ListenerProps) -> Element {
        let index = props.index;
        let per_listener = props.per_listener.clone();
        let global_order = props.global_order.clone();
        use_dnd_monitor::<u32>(move |event| {
            let tag = tag_event(event);
            per_listener.borrow_mut()[index].push(tag.clone());
            global_order.borrow_mut().push((index, tag));
        });
        rsx! {}
    }

    #[derive(Clone, Props)]
    struct BurstProps {
        listener_count: usize,
        per_listener: Rc<RefCell<Vec<Vec<EventTag>>>>,
        global_order: Rc<RefCell<Vec<(usize, EventTag)>>>,
    }
    impl PartialEq for BurstProps {
        fn eq(&self, other: &Self) -> bool {
            self.listener_count == other.listener_count
                && Rc::ptr_eq(&self.per_listener, &other.per_listener)
                && Rc::ptr_eq(&self.global_order, &other.global_order)
        }
    }

    fn burst_app(props: BurstProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    on_drop: move |_| {},
                    "target"
                }
                for index in 0..props.listener_count {
                    MonitorListener {
                        key: "{index}",
                        index,
                        per_listener: props.per_listener.clone(),
                        global_order: props.global_order.clone(),
                    }
                }
                DragSimProbe::<u32> {}
            }
        }
    }

    for listener_count in [1usize, 5usize] {
        let per_listener = Rc::new(RefCell::new(vec![Vec::new(); listener_count]));
        let global_order = Rc::new(RefCell::new(Vec::new()));
        let mut dom = TestDom::new_with_props(
            burst_app,
            BurstProps {
                listener_count,
                per_listener: per_listener.clone(),
                global_order: global_order.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut sim = drag_sim::<u32>();
        sim.place(
            dom.vdom(),
            ZoneId::new(1),
            Rect::new(0.0, 0.0, 300.0, 100.0),
        );
        sim.pick_up(dom.vdom(), 1);

        for step in 1..=200i32 {
            sim.move_to(dom.vdom(), Point::new(f64::from(step), 50.0));
        }
        assert_eq!(sim.release(dom.vdom()), Some(ZoneId::new(1)));

        let mut expected = Vec::with_capacity(203);
        expected.push(EventTag::Started);
        expected.push(EventTag::Moved(1));
        expected.push(EventTag::TargetChanged(None, Some(ZoneId::new(1))));
        for step in 2..=200i32 {
            expected.push(EventTag::Moved(step));
        }
        expected.push(EventTag::Dropped(ZoneId::new(1)));

        let logs = per_listener.borrow();
        for (idx, log) in logs.iter().enumerate() {
            assert_eq!(
                log, &expected,
                "listener {idx}/{listener_count} diverged from expected FIFO sequence"
            );
        }

        // Each event must fan out to listeners 0..listener_count in FIFO order.
        let global = global_order.borrow();
        assert_eq!(global.len(), expected.len() * listener_count);
        for (ev_ix, ev_tag) in expected.iter().enumerate() {
            for listener_ix in 0..listener_count {
                assert_eq!(
                    &global[ev_ix * listener_count + listener_ix],
                    &(listener_ix, ev_tag.clone())
                );
            }
        }
    }
}

// --- 5. Proposed effect toggles do not re-render dragging-only readers ---

#[test]
fn proposed_effect_updates_do_not_rerender_dragging_only_subscribers() {
    #[derive(Clone, Props)]
    struct WatcherProps {
        renders: Rc<Cell<usize>>,
    }
    impl PartialEq for WatcherProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.renders, &other.renders)
        }
    }

    #[component]
    fn DraggingWatcher(props: WatcherProps) -> Element {
        let dnd = use_dnd::<u32>();
        let active = dnd.dragging();
        props.renders.set(props.renders.get() + 1);
        rsx! { span { "{active}" } }
    }

    #[derive(Clone, Props)]
    struct EffectAppProps {
        dragging_renders: Rc<Cell<usize>>,
        effect_evals: Rc<Cell<usize>>,
        seen_effects: Rc<RefCell<Vec<DropEffect>>>,
    }
    impl PartialEq for EffectAppProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dragging_renders, &other.dragging_renders)
                && Rc::ptr_eq(&self.effect_evals, &other.effect_evals)
                && Rc::ptr_eq(&self.seen_effects, &other.seen_effects)
        }
    }

    fn app(props: EffectAppProps) -> Element {
        let effect_evals = props.effect_evals.clone();
        let seen_effects = props.seen_effects.clone();
        rsx! {
            DndProvider::<u32> {
                Draggable::<u32> {
                    id: "effect-source",
                    payload: 1u32,
                    effect: DropEffect::Move,
                    "source"
                }
                DraggingWatcher { renders: props.dragging_renders.clone() }
                // Unmeasured/unhovered DropZone subscribes to proposed_effect during
                // render (via data-active evaluation) but not to pointer coordinates.
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    accepts: move |query: DropQuery<u32>| {
                        effect_evals.set(effect_evals.get() + 1);
                        seen_effects.borrow_mut().push(query.proposed_effect);
                        query.proposed_effect == DropEffect::Copy
                    },
                    on_drop: move |_| {},
                    "effect-watcher"
                }
            }
        }
    }

    let dragging_renders = Rc::new(Cell::new(0usize));
    let effect_evals = Rc::new(Cell::new(0usize));
    let seen_effects = Rc::new(RefCell::new(Vec::new()));
    let mut dom = TestDom::new_with_props(
        app,
        EffectAppProps {
            dragging_renders: dragging_renders.clone(),
            effect_evals: effect_evals.clone(),
            seen_effects: seen_effects.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let source_id = *ids.by_id.get("effect-source").expect("draggable id");
    let primary_held = dioxus::html::input_data::MouseButtonSet::from(
        dioxus::html::input_data::MouseButton::Primary,
    );

    // Begin a real pointer drag past the 8px activation threshold.
    dispatch_pointer(
        &mut dom,
        source_id,
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(0.0, 0.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
            pointer_type: "mouse",
            is_primary: true,
        },
    );
    dispatch_pointer(
        &mut dom,
        source_id,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(20.0, 0.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: None,
            pointer_type: "mouse",
            is_primary: true,
        },
    );
    flush_dom(&mut dom, &mut ids);

    let dragging_baseline = dragging_renders.get();
    assert!(
        dragging_baseline >= 2,
        "DraggingWatcher must have rendered on mount and drag start"
    );
    effect_evals.set(0);
    seen_effects.borrow_mut().clear();

    // Toggle Ctrl (Copy) vs none (Move) 10 times at a stationary pointer so
    // only proposed_effect changes.
    for toggle in 0..10usize {
        let modifiers = if toggle % 2 == 0 {
            Modifiers::CONTROL
        } else {
            Modifiers::empty()
        };
        dispatch_pointer(
            &mut dom,
            source_id,
            "pointermove",
            TestPointer {
                pointer_id: 1,
                client: Point::new(20.0, 0.0),
                modifiers,
                held: primary_held,
                trigger: None,
                pointer_type: "mouse",
                is_primary: true,
            },
        );
        dom.render_immediate(&mut NoOpMutations);
    }

    assert_eq!(
        effect_evals.get(),
        10,
        "proposed_effect subscriber must re-render on each of the 10 toggles"
    );
    let expected_effects: Vec<DropEffect> = (0..10)
        .map(|i| {
            if i % 2 == 0 {
                DropEffect::Copy
            } else {
                DropEffect::Move
            }
        })
        .collect();
    assert_eq!(*seen_effects.borrow(), expected_effects);
    assert_eq!(
        dragging_renders.get(),
        dragging_baseline,
        "DraggingWatcher must have 0 extra re-renders when only proposed_effect changes"
    );
}

// --- 6. TreeNodeTarget without accepts registers no filter ---------------

#[test]
fn tree_node_target_100_nodes_without_accepts_registers_no_filter() {
    #[derive(Clone, Props)]
    struct TreeProps {
        registry: Rc<Cell<Option<ZoneRegistry<u32>>>>,
        drops: Rc<RefCell<Vec<TreeDropEvent<u32>>>>,
    }
    impl PartialEq for TreeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.registry, &other.registry) && Rc::ptr_eq(&self.drops, &other.drops)
        }
    }

    #[component]
    fn RegistryProbe(registry: Rc<Cell<Option<ZoneRegistry<u32>>>>) -> Element {
        let reg = use_zone_registry::<u32>();
        registry.set(Some(reg));
        rsx! {}
    }

    fn app(props: TreeProps) -> Element {
        let drops = props.drops.clone();
        rsx! {
            DndProvider::<u32> {
                for idx in 0..100u64 {
                    {
                        let drops = drops.clone();
                        rsx! {
                            TreeNodeTarget::<u32> {
                                key: "{idx}",
                                node: NodeId(idx + 1),
                                on_drop: move |ev| drops.borrow_mut().push(ev),
                                "node-{idx}"
                            }
                        }
                    }
                }
                RegistryProbe { registry: props.registry.clone() }
                DragSimProbe::<u32> {}
            }
        }
    }

    let registry_slot = Rc::new(Cell::new(None));
    let drops = Rc::new(RefCell::new(Vec::new()));
    let mut dom = TestDom::new_with_props(
        app,
        TreeProps {
            registry: registry_slot.clone(),
            drops: drops.clone(),
        },
    );
    dom.rebuild_in_place();

    let registry = registry_slot.get().expect("registry probe mounted");
    let records = dom.in_runtime(|| registry.records());
    assert_eq!(records.len(), 100);
    assert!(
        records.iter().all(|record| record.accepts.is_none()),
        "TreeNodeTarget without accepts must register no accepts callback"
    );

    let mut sim = drag_sim::<u32>();
    for (idx, record) in records.iter().enumerate() {
        sim.place(
            dom.vdom(),
            record.id,
            Rect::new(0.0, idx as f64 * 32.0, 240.0, 28.0),
        );
    }

    sim.pick_up(dom.vdom(), 42);
    for step in 0..25usize {
        let target_row = step * 4;
        let expected_zone = records[target_row].id;
        sim.move_to(
            dom.vdom(),
            Point::new(120.0, target_row as f64 * 32.0 + 14.0),
        );
        assert_eq!(
            sim.over(dom.vdom()),
            Some(expected_zone),
            "step {step} should hover row {target_row}"
        );
    }

    // Drop on the last visited row (row 96, NodeId(97)) at its vertical center.
    let expected_last_zone = records[96].id;
    assert_eq!(sim.release(dom.vdom()), Some(expected_last_zone));
    assert_eq!(
        *drops.borrow(),
        vec![TreeDropEvent::new(42, NodeId(97), DropIntent::Into)]
    );
}

// --- 7. SortableList 64 items: deterministic boundaries & reversal -------

fn active_drop_target_index(html: &str) -> Option<usize> {
    let marker = r#"data-drop-target="true""#;
    let start = html.find(marker)?;
    let rest = &html[start..];
    let item_marker = "item-";
    let item_start = rest.find(item_marker)? + item_marker.len();
    let digits: String = rest[item_start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

#[test]
fn sortable_list_64_items_deterministic_boundaries_and_direction_reversal() {
    const ITEM_COUNT: usize = 64;
    const ROW_HEIGHT: f64 = 40.0;

    #[derive(Clone, Props)]
    struct SortProps {
        sorts: Rc<RefCell<Vec<SortEvent>>>,
    }
    impl PartialEq for SortProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.sorts, &other.sorts)
        }
    }

    fn app(props: SortProps) -> Element {
        let sorts = props.sorts.clone();
        rsx! {
            SortableList {
                id: "perf-sort-list",
                len: ITEM_COUNT,
                render: move |ix: usize| rsx! { span { "item-{ix}" } },
                on_sort: move |ev| sorts.borrow_mut().push(ev),
            }
        }
    }

    let sorts = Rc::new(RefCell::new(Vec::<SortEvent>::new()));
    let mut dom = TestDom::new_with_props(
        app,
        SortProps {
            sorts: sorts.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let container_id = *ids.by_id.get("perf-sort-list").expect("container id");
    let row_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, id)| *name == "mounted" && *id != container_id)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(row_ids.len(), ITEM_COUNT);

    let total_reads = Rc::new(Cell::new(0usize));
    dispatch_mounted(
        &mut dom,
        container_id,
        TestMounted::new(
            Rect::new(0.0, 0.0, 200.0, ITEM_COUNT as f64 * ROW_HEIGHT),
            total_reads.clone(),
        ),
    );
    let mut rects_map = HashMap::with_capacity(ITEM_COUNT);
    for (ix, row_id) in row_ids.iter().copied().enumerate() {
        let rect = Rect::new(0.0, ix as f64 * ROW_HEIGHT, 200.0, ROW_HEIGHT);
        rects_map.insert(ix, rect);
        dispatch_mounted(
            &mut dom,
            row_id,
            TestMounted::new(rect, total_reads.clone()),
        );
    }
    flush_dom(&mut dom, &mut ids);

    let primary_held = dioxus::html::input_data::MouseButtonSet::from(
        dioxus::html::input_data::MouseButton::Primary,
    );

    // Press row 0 at its center.
    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 20.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
            pointer_type: "mouse",
            is_primary: true,
        },
    );
    flush_dom(&mut dom, &mut ids);
    // Cross the drag threshold inside row 0: the drag picks up and measures
    // every row once, before anything moves.
    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 30.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: None,
            pointer_type: "mouse",
            is_primary: true,
        },
    );
    flush_dom(&mut dom, &mut ids);
    let reads_after_pickup = total_reads.get();

    // Sweep downward across exact shared boundaries, midpoint hysteresis,
    // bottom edge, and then reverse direction upward.
    let trajectory: &[(f64, Option<usize>, &str)] = &[
        // Exact boundary between row 29 [1160, 1200] and row 30 [1200, 1240] -> lower index 29.
        (1200.0, Some(29), "exact downward boundary 29|30"),
        // Upper half of row 30 (before midpoint 1220) holds at 29.
        (1210.0, Some(29), "downward midpoint hysteresis on row 30"),
        // Lower half of row 30 crosses midpoint -> 30.
        (1230.0, Some(30), "cross row 30 midpoint"),
        // Exact boundary between row 62 [2480, 2520] and row 63 [2520, 2560] -> lower index 62.
        (2520.0, Some(62), "exact downward boundary 62|63"),
        // Lower half of final row 63 -> 63.
        (2545.0, Some(63), "final row 63"),
        // Upward reversal jump: lower half of row 10 [400, 440] settles at adjacent slot 11 until midpoint 420.
        (430.0, Some(11), "upward midpoint hysteresis on row 10"),
        // Upper half of row 10 crosses midpoint -> 10.
        (410.0, Some(10), "upward cross row 10 midpoint"),
        // Exact boundary 9|10 (y=400): row 9 owns boundary with pos=40 (not < 20), holds 10.
        (400.0, Some(10), "exact upward boundary 9|10 holds 10"),
        // Upper half of row 9 -> 9.
        (370.0, Some(9), "upward cross row 9 midpoint"),
    ];

    let mut helper_over: Option<usize> = None;
    for &(y, expected_over, label) in trajectory {
        let point = Point::new(100.0, y);
        helper_over =
            dioxus_dnd::sortable::pointer_target(&rects_map, 0, helper_over, point, Axis::Vertical);
        assert_eq!(
            helper_over, expected_over,
            "pointer_target mismatch at {label} (y={y})"
        );

        // Pointer capture routes the drag's moves to the pressed row.
        dispatch_pointer(
            &mut dom,
            row_ids[0],
            "pointermove",
            TestPointer {
                pointer_id: 1,
                client: point,
                modifiers: Modifiers::empty(),
                held: primary_held,
                trigger: None,
                pointer_type: "mouse",
                is_primary: true,
            },
        );
        flush_dom(&mut dom, &mut ids);
        let html = dioxus_ssr::render(dom.vdom());
        assert_eq!(
            active_drop_target_index(&html),
            expected_over,
            "SortableList mismatch at {label} (y={y})"
        );
    }

    assert_eq!(
        total_reads.get(),
        reads_after_pickup,
        "pointermove sweep across 64 rows must not re-measure DOM rects"
    );

    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointerup",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 370.0),
            modifiers: Modifiers::empty(),
            held: dioxus::html::input_data::MouseButtonSet::empty(),
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
            pointer_type: "mouse",
            is_primary: true,
        },
    );
    flush_dom(&mut dom, &mut ids);

    assert_eq!(*sorts.borrow(), vec![SortEvent::new(0, 9)]);
}

fn flush_until_settled(dom: &mut TestDom, max_passes: usize) -> usize {
    let mut passes = 0;
    while passes < max_passes && dom.has_pending_work() {
        dom.rerender();
        passes += 1;
    }
    passes
}

#[derive(Debug)]
struct PerfKey {
    id: u32,
    clones: Rc<Cell<usize>>,
    per_key_clones: Option<Rc<Cell<usize>>>,
    comparisons: Rc<Cell<usize>>,
}

impl PerfKey {
    fn new(id: u32, clones: Rc<Cell<usize>>, comparisons: Rc<Cell<usize>>) -> Self {
        Self {
            id,
            clones,
            per_key_clones: None,
            comparisons,
        }
    }

    fn with_per_key(
        id: u32,
        clones: Rc<Cell<usize>>,
        per_key_clones: Rc<Cell<usize>>,
        comparisons: Rc<Cell<usize>>,
    ) -> Self {
        Self {
            id,
            clones,
            per_key_clones: Some(per_key_clones),
            comparisons,
        }
    }
}

impl Clone for PerfKey {
    fn clone(&self) -> Self {
        self.clones.set(self.clones.get() + 1);
        if let Some(per_key) = &self.per_key_clones {
            per_key.set(per_key.get() + 1);
        }
        Self {
            id: self.id,
            clones: self.clones.clone(),
            per_key_clones: self.per_key_clones.clone(),
            comparisons: self.comparisons.clone(),
        }
    }
}

impl PartialEq for PerfKey {
    fn eq(&self, other: &Self) -> bool {
        self.comparisons.set(self.comparisons.get() + 1);
        self.id == other.id
    }
}

impl Eq for PerfKey {}

impl std::hash::Hash for PerfKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

#[derive(Default)]
struct CountingMutations {
    style_sets: usize,
    total_set_attributes: usize,
}

impl dioxus::core::WriteMutations for CountingMutations {
    fn append_children(&mut self, _id: ElementId, _m: usize) {}
    fn assign_node_id(&mut self, _path: &'static [u8], _id: ElementId) {}
    fn create_placeholder(&mut self, _id: ElementId) {}
    fn create_text_node(&mut self, _value: &str, _id: ElementId) {}
    fn load_template(&mut self, _template: dioxus::core::Template, _index: usize, _id: ElementId) {}
    fn replace_node_with(&mut self, _id: ElementId, _m: usize) {}
    fn replace_placeholder_with_nodes(&mut self, _path: &'static [u8], _m: usize) {}
    fn insert_nodes_after(&mut self, _id: ElementId, _m: usize) {}
    fn insert_nodes_before(&mut self, _id: ElementId, _m: usize) {}
    fn set_attribute(
        &mut self,
        name: &'static str,
        _ns: Option<&'static str>,
        _value: &dioxus::core::AttributeValue,
        _id: ElementId,
    ) {
        self.total_set_attributes += 1;
        if name == "style" {
            self.style_sets += 1;
        }
    }
    fn set_node_text(&mut self, _value: &str, _id: ElementId) {}
    fn create_event_listener(&mut self, _name: &'static str, _id: ElementId) {}
    fn remove_event_listener(&mut self, _name: &'static str, _id: ElementId) {}
    fn remove_node(&mut self, _id: ElementId) {}
    fn push_root(&mut self, _id: ElementId) {}
}

// --- 8. Multi-window DragOverlay skips non-presenting windows ------------

#[test]
fn drag_overlay_non_presenting_world_windows_do_not_rerender_on_pointer_moves() {
    #[derive(Clone)]
    struct RenderCounter(Rc<Cell<usize>>);

    #[derive(Clone, Props)]
    struct OriginWinProps {
        world_slot: Rc<Cell<Option<DndWorld<u32>>>>,
        renders: Rc<Cell<usize>>,
    }
    impl PartialEq for OriginWinProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.world_slot, &other.world_slot)
                && Rc::ptr_eq(&self.renders, &other.renders)
        }
    }

    fn origin_window(props: OriginWinProps) -> Element {
        let world = use_dnd_world::<u32>();
        props.world_slot.set(Some(world));
        let renders = props.renders.clone();
        rsx! {
            DndProvider::<u32> {
                DragOverlay::<u32> {
                    match_source: true,
                    render: move |payload: u32| {
                        renders.set(renders.get() + 1);
                        rsx! { span { "ghost-a-{payload}" } }
                    },
                }
            }
        }
    }

    fn sibling_window() -> Element {
        let counter = use_context::<RenderCounter>();
        let renders = counter.0.clone();
        rsx! {
            DndProvider::<u32> {
                DragOverlay::<u32> {
                    match_source: true,
                    render: move |payload: u32| {
                        renders.set(renders.get() + 1);
                        rsx! { span { "ghost-sib-{payload}" } }
                    },
                }
            }
        }
    }

    let world_slot = Rc::new(Cell::new(None));
    let render_a = Rc::new(Cell::new(0usize));
    let render_b = Rc::new(Cell::new(0usize));
    let render_c = Rc::new(Cell::new(0usize));

    let mut dom_a = TestDom::new_with_props(
        origin_window,
        OriginWinProps {
            world_slot: world_slot.clone(),
            renders: render_a.clone(),
        },
    );
    dom_a.rebuild_in_place();
    let world = world_slot.get().expect("origin window published world");

    let mut dom_b = TestDom::from(world.vdom(sibling_window))
        .with_root_context(RenderCounter(render_b.clone()));
    dom_b.rebuild_in_place();

    let mut dom_c = TestDom::from(world.vdom(sibling_window))
        .with_root_context(RenderCounter(render_c.clone()));
    dom_c.rebuild_in_place();

    let key_a = dom_a.in_runtime(|| {
        let windows = world.windows();
        assert_eq!(windows.len(), 3);
        windows[0].geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(400.0, 400.0),
            ScaleFactor::ONE,
        );
        windows[1].geometry.set(
            GlobalPoint::new(500.0, 0.0),
            Size::new(400.0, 400.0),
            ScaleFactor::ONE,
        );
        windows[2].geometry.set(
            GlobalPoint::new(1000.0, 0.0),
            Size::new(400.0, 400.0),
            ScaleFactor::ONE,
        );
        windows[0].key
    });

    dom_a.in_runtime(|| {
        let mut ctx = world.context();
        ctx.start(
            7u32,
            None,
            Point::new(50.0, 50.0),
            Point::new(10.0, 10.0),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        ctx.set_source_rect(Some(Rect::new(40.0, 40.0, 80.0, 32.0)));
        world.begin_from(key_a);
        world.track_global(GlobalPoint::new(50.0, 50.0));
    });

    flush_until_settled(&mut dom_a, 6);
    flush_until_settled(&mut dom_b, 6);
    flush_until_settled(&mut dom_c, 6);
    assert!(
        render_a.get() >= 1,
        "Window A must present the overlay after drag start"
    );
    assert_eq!(render_b.get(), 0);
    assert_eq!(render_c.get(), 0);

    render_a.set(0);
    render_b.set(0);
    render_c.set(0);

    for x in 51..=80 {
        dom_a.in_runtime(|| {
            world.track_global(GlobalPoint::new(f64::from(x), 50.0));
        });
        assert!(
            !dom_b.has_pending_work(),
            "non-presenting Window B woke on Window A move x={x}"
        );
        assert!(
            !dom_c.has_pending_work(),
            "non-presenting Window C woke on Window A move x={x}"
        );
        dom_a.rerender();
    }
    assert_eq!(render_a.get(), 30);
    assert_eq!(render_b.get(), 0);
    assert_eq!(render_c.get(), 0);

    dom_a.in_runtime(|| {
        world.track_global(GlobalPoint::new(550.0, 50.0));
    });
    flush_until_settled(&mut dom_a, 6);
    flush_until_settled(&mut dom_b, 6);
    flush_until_settled(&mut dom_c, 6);
    assert!(
        render_b.get() >= 1,
        "Window B must present the overlay after crossing into its bounds"
    );
    assert_eq!(render_c.get(), 0);

    render_a.set(0);
    render_b.set(0);
    render_c.set(0);

    for x in 551..=560 {
        dom_a.in_runtime(|| {
            world.track_global(GlobalPoint::new(f64::from(x), 50.0));
        });
        assert!(
            !dom_a.has_pending_work(),
            "non-presenting Window A woke on Window B move x={x}"
        );
        assert!(
            !dom_c.has_pending_work(),
            "non-presenting Window C woke on Window B move x={x}"
        );
        dom_b.rerender();
    }
    assert_eq!(render_b.get(), 10);
    assert_eq!(render_a.get(), 0);
    assert_eq!(render_c.get(), 0);

    dom_a.in_runtime(|| world.cancel_drag());
}

// --- 9. SortableGroup live_preview intra-slot & slot-crossing work -------

#[test]
fn sortable_group_live_preview_intra_slot_and_slot_crossing_minimize_work() {
    const GROUP: SortableGroupId = SortableGroupId::new(10);
    const ITEM_COUNT: usize = 48;
    const ROW_H: f64 = 40.0;

    #[derive(Clone, Props)]
    struct LivePreviewProps {
        keys: Rc<Vec<PerfKey>>,
    }
    impl PartialEq for LivePreviewProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.keys, &other.keys)
        }
    }

    fn app(props: LivePreviewProps) -> Element {
        rsx! {
            SortableProvider::<PerfKey> {
                SortableGroup::<PerfKey> {
                    id: GROUP,
                    label: "live-group".to_string(),
                    live_preview: true,
                    on_reorder: move |_| {},
                    for (ix, key) in props.keys.iter().enumerate() {
                        SortableItem::<PerfKey> {
                            key: "{key.id}",
                            id: key.clone(),
                            position: ix,
                            label: format!("item-{ix}"),
                            div { "row-{ix}" }
                        }
                    }
                }
                DragSimProbe::<SortablePayload<PerfKey>> {}
            }
        }
    }

    let key_clones = Rc::new(Cell::new(0usize));
    let comparisons = Rc::new(Cell::new(0usize));
    let keys = Rc::new(
        (0..ITEM_COUNT as u32)
            .map(|id| PerfKey::new(id, key_clones.clone(), comparisons.clone()))
            .collect::<Vec<_>>(),
    );

    let mut dom = TestDom::new_with_props(app, LivePreviewProps { keys: keys.clone() });
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<PerfKey>>();
    sim.place_by_label(
        dom.vdom(),
        "live-group",
        Rect::new(0.0, 0.0, 200.0, ITEM_COUNT as f64 * ROW_H),
    );
    let mut item_zones = Vec::with_capacity(ITEM_COUNT);
    for ix in 0..ITEM_COUNT {
        let zid = sim.place_by_label(
            dom.vdom(),
            &format!("item-{ix}"),
            Rect::new(0.0, ix as f64 * ROW_H, 200.0, ROW_H),
        );
        item_zones.push(zid);
    }

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, keys[0].clone(), 0));
    dom.rerender();
    sim.move_to(dom.vdom(), Point::new(100.0, 20.0 * ROW_H + 5.0));
    flush_until_settled(&mut dom, 6);
    assert_eq!(sim.over(dom.vdom()), Some(item_zones[20]));
    assert!(!dom.has_pending_work());

    key_clones.set(0);
    let mut intra_muts = CountingMutations::default();
    let intra_ys: Vec<f64> = (806..=815)
        .chain((805..=814).rev())
        .map(f64::from)
        .collect();
    assert_eq!(intra_ys.len(), 20);
    for y in intra_ys {
        sim.move_to(dom.vdom(), Point::new(100.0, y));
        dom.process_events();
        dom.render_immediate(&mut intra_muts);
    }
    assert_eq!(
        intra_muts.style_sets, 0,
        "intra-slot live_preview moves must not rewrite style attributes"
    );
    assert_eq!(
        intra_muts.total_set_attributes, 0,
        "intra-slot live_preview moves must not emit attribute mutations"
    );
    assert!(
        key_clones.get() <= 60,
        "20 intra-slot live_preview moves cloned keys {} times (expected <= 60)",
        key_clones.get()
    );

    let mut cross_muts = CountingMutations::default();
    sim.move_to(dom.vdom(), Point::new(100.0, 20.0 * ROW_H + 35.0));
    dom.process_events();
    dom.render_immediate(&mut cross_muts);
    assert!(
        cross_muts.style_sets <= 2,
        "single slot crossing Before(20) -> After(20) must only update item 20's style, got {} style sets",
        cross_muts.style_sets
    );

    sim.cancel(dom.vdom());
}

// --- 10. SortableItem GridSwap skips pointer subscription & data-edge ----

#[test]
fn sortable_item_grid_swap_does_not_subscribe_to_pointer_moves_or_emit_data_edge() {
    const GROUP: SortableGroupId = SortableGroupId::new(20);
    const TILE_COUNT: u32 = 16;

    fn app() -> Element {
        rsx! {
            SortableProvider::<u32> {
                SortableGroup::<u32> {
                    id: GROUP,
                    label: "grid-group".to_string(),
                    strategy: SortStrategy::GridSwap,
                    on_reorder: move |_| {},
                    for i in 0..TILE_COUNT {
                        SortableItem::<u32> {
                            key: "{i}",
                            id: i,
                            position: i as usize,
                            label: format!("tile-{i}"),
                            "data-tile": "{i}",
                            "tile {i}"
                        }
                    }
                }
                DragSimProbe::<SortablePayload<u32>> {}
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place_by_label(dom.vdom(), "grid-group", Rect::new(0.0, 0.0, 320.0, 320.0));
    let mut tile_zones = Vec::with_capacity(TILE_COUNT as usize);
    for i in 0..TILE_COUNT as usize {
        let col = i % 4;
        let row = i / 4;
        let zid = sim.place_by_label(
            dom.vdom(),
            &format!("tile-{i}"),
            Rect::new(col as f64 * 80.0, row as f64 * 80.0, 80.0, 80.0),
        );
        tile_zones.push(zid);
    }

    sim.pick_up(dom.vdom(), SortablePayload::new(GROUP, 0u32, 0));
    dom.rerender();
    sim.move_to(dom.vdom(), Point::new(120.0, 120.0));
    flush_until_settled(&mut dom, 6);
    assert_eq!(sim.over(dom.vdom()), Some(tile_zones[5]));
    assert!(!dom.has_pending_work());

    let html = dioxus_ssr::render(dom.vdom());
    let tile_marker = r#"data-tile="5""#;
    let marker_pos = html
        .find(tile_marker)
        .expect("rendered HTML must include tile 5");
    let tag_start = html[..marker_pos].rfind('<').expect("opening tag start");
    let tag_end = marker_pos + html[marker_pos..].find('>').expect("opening tag end");
    let tile_5_tag = &html[tag_start..=tag_end];
    assert!(
        tile_5_tag.contains(r#"data-over="true""#),
        "tile 5 must emit data-over=\"true\": {tile_5_tag}"
    );
    assert!(
        !tile_5_tag.contains("data-edge="),
        "GridSwap tile 5 must NOT emit data-edge: {tile_5_tag}"
    );

    for dx in 1..=20 {
        sim.move_to(dom.vdom(), Point::new(110.0 + f64::from(dx), 120.0));
        assert!(
            !dom.has_pending_work(),
            "GridSwap tile 5 must not subscribe to pointer moves (woke on step {dx})"
        );
    }

    sim.cancel(dom.vdom());
}

// --- 11. Sortable multi-select avoids cubic batch recomputation ----------

#[test]
fn sortable_select_all_and_unselected_sibling_mutation_avoid_cubic_batch_recomputation() {
    const GROUP_A: SortableGroupId = SortableGroupId::new(30);
    const GROUP_B: SortableGroupId = SortableGroupId::new(31);

    {
        const N: usize = 64;

        #[derive(Clone, Props)]
        struct SelectAllProps {
            keys: Rc<Vec<PerfKey>>,
            sel_slot: Rc<Cell<Option<Selection<PerfKey>>>>,
        }
        impl PartialEq for SelectAllProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.keys, &other.keys) && Rc::ptr_eq(&self.sel_slot, &other.sel_slot)
            }
        }

        fn app(props: SelectAllProps) -> Element {
            let sel = use_selection::<PerfKey>();
            props.sel_slot.set(Some(sel));
            rsx! {
                SortableProvider::<PerfKey> {
                    SortableGroup::<PerfKey> {
                        id: GROUP_A,
                        selection: Some(sel),
                        on_reorder: move |_| {},
                        for (ix, key) in props.keys.iter().enumerate() {
                            SortableItem::<PerfKey> {
                                key: "{key.id}",
                                id: key.clone(),
                                position: ix,
                                "item-{ix}"
                            }
                        }
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let comparisons = Rc::new(Cell::new(0usize));
        let keys = Rc::new(
            (0..N as u32)
                .map(|id| PerfKey::new(id, clones.clone(), comparisons.clone()))
                .collect::<Vec<_>>(),
        );
        let sel_slot = Rc::new(Cell::new(None));

        let mut dom = TestDom::new_with_props(
            app,
            SelectAllProps {
                keys: keys.clone(),
                sel_slot: sel_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_until_settled(&mut dom, 6);
        let mut sel = sel_slot.get().expect("selection captured");

        comparisons.set(0);
        clones.set(0);
        dom.in_runtime(|| {
            sel.select_only(keys[0].clone());
            assert!(sel
                .select_range(&keys, &keys[N - 1], RangeMode::Replace)
                .is_updated());
        });
        flush_until_settled(&mut dom, 6);
        assert_eq!(dom.in_runtime(|| sel.len()), N);

        assert!(
            comparisons.get() <= 8_000,
            "Select All over {N} SortableItems performed {} key comparisons (expected <= 8_000)",
            comparisons.get()
        );
        assert!(
            clones.get() <= 1_500,
            "Select All over {N} SortableItems cloned keys {} times (expected <= 1_500)",
            clones.get()
        );
    }

    {
        const BASE: usize = 32;

        #[derive(Clone, Props)]
        struct TailToggleProps {
            show: Signal<bool>,
            item: PerfKey,
        }
        impl PartialEq for TailToggleProps {
            fn eq(&self, other: &Self) -> bool {
                self.show == other.show && self.item.id == other.item.id
            }
        }

        #[component]
        fn TailToggle(props: TailToggleProps) -> Element {
            if (props.show)() {
                rsx! {
                    SortableItem::<PerfKey> {
                        key: "{props.item.id}",
                        id: props.item.clone(),
                        position: BASE,
                        "tail"
                    }
                }
            } else {
                rsx! {}
            }
        }

        #[derive(Clone, Props)]
        struct SiblingProps {
            keys: Rc<Vec<PerfKey>>,
            extra: PerfKey,
            sel_slot: Rc<Cell<Option<Selection<PerfKey>>>>,
            show_slot: Rc<Cell<Option<Signal<bool>>>>,
        }
        impl PartialEq for SiblingProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.keys, &other.keys)
                    && self.extra.id == other.extra.id
                    && Rc::ptr_eq(&self.sel_slot, &other.sel_slot)
                    && Rc::ptr_eq(&self.show_slot, &other.show_slot)
            }
        }

        fn app(props: SiblingProps) -> Element {
            let sel = use_selection::<PerfKey>();
            let show = use_signal(|| false);
            props.sel_slot.set(Some(sel));
            props.show_slot.set(Some(show));
            rsx! {
                SortableProvider::<PerfKey> {
                    SortableGroup::<PerfKey> {
                        id: GROUP_B,
                        selection: Some(sel),
                        on_reorder: move |_| {},
                        for (ix, key) in props.keys.iter().enumerate() {
                            SortableItem::<PerfKey> {
                                key: "{key.id}",
                                id: key.clone(),
                                position: ix,
                                "item-{ix}"
                            }
                        }
                        TailToggle { show, item: props.extra.clone() }
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let comparisons = Rc::new(Cell::new(0usize));
        let per_key: Vec<Rc<Cell<usize>>> = (0..BASE).map(|_| Rc::new(Cell::new(0usize))).collect();
        let keys = Rc::new(
            (0..BASE as u32)
                .map(|id| {
                    PerfKey::with_per_key(
                        id,
                        clones.clone(),
                        per_key[id as usize].clone(),
                        comparisons.clone(),
                    )
                })
                .collect::<Vec<_>>(),
        );
        let extra = PerfKey::new(BASE as u32, clones.clone(), comparisons.clone());
        let sel_slot = Rc::new(Cell::new(None));
        let show_slot = Rc::new(Cell::new(None));

        let mut dom = TestDom::new_with_props(
            app,
            SiblingProps {
                keys: keys.clone(),
                extra,
                sel_slot: sel_slot.clone(),
                show_slot: show_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_until_settled(&mut dom, 6);

        let mut sel = sel_slot.get().expect("selection captured");
        let mut show = show_slot.get().expect("show signal captured");
        dom.in_runtime(|| {
            sel.toggle(keys[1].clone());
            sel.toggle(keys[2].clone());
        });
        flush_until_settled(&mut dom, 6);
        assert!(!dom.has_pending_work());

        per_key[1].set(0);
        per_key[2].set(0);
        dom.in_runtime(|| show.set(true));
        flush_until_settled(&mut dom, 6);
        assert_eq!(
            per_key[1].get(),
            0,
            "selected item 1 must not re-render when unselected sibling mounts"
        );
        assert_eq!(
            per_key[2].get(),
            0,
            "selected item 2 must not re-render when unselected sibling mounts"
        );

        per_key[1].set(0);
        per_key[2].set(0);
        dom.in_runtime(|| show.set(false));
        flush_until_settled(&mut dom, 6);
        assert_eq!(
            per_key[1].get(),
            0,
            "selected item 1 must not re-render when unselected sibling unmounts"
        );
        assert_eq!(
            per_key[2].get(),
            0,
            "selected item 2 must not re-render when unselected sibling unmounts"
        );
    }
}

// --- 12. apply_tree_drop scales linearly over 1000-node deep tree --------

#[test]
fn apply_tree_drop_scales_linearly_over_1000_node_deep_tree() {
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Node {
        id: NodeId,
        parent: Option<NodeId>,
    }

    fn append_branch(
        nodes: &mut Vec<Node>,
        next_id: &mut u64,
        parent: NodeId,
        size: usize,
    ) -> Vec<NodeId> {
        let root_id = NodeId(*next_id);
        *next_id += 1;
        nodes.push(Node {
            id: root_id,
            parent: Some(parent),
        });
        let mut ids = Vec::with_capacity(size);
        ids.push(root_id);
        for _ in 1..size {
            let child_id = NodeId(*next_id);
            *next_id += 1;
            nodes.push(Node {
                id: child_id,
                parent: Some(root_id),
            });
            ids.push(child_id);
        }
        ids
    }

    // Build a 1,000-node forest in DFS pre-order:
    // - Depth-200 chain: NodeId(1)..=NodeId(200) (NodeId(1) is depth 0, NodeId(200) is depth 199)
    // - 300 branching descendants attached at depths 20, 50, and 200
    // - 500-node second root subtree rooted at NodeId(501) containing 10-node branches to move
    let mut nodes: Vec<Node> = Vec::with_capacity(1_000);
    let mut next_branch_id = 201u64;
    for id in 1..=200u64 {
        nodes.push(Node {
            id: NodeId(id),
            parent: (id > 1).then_some(NodeId(id - 1)),
        });
        if matches!(id, 20 | 50 | 200) {
            for _ in 0..10 {
                let _ = append_branch(&mut nodes, &mut next_branch_id, NodeId(id), 10);
            }
        }
    }
    let second_root = NodeId(next_branch_id);
    next_branch_id += 1;
    nodes.push(Node {
        id: second_root,
        parent: None,
    });
    let mut movable_branches: Vec<Vec<NodeId>> = Vec::new();
    for _ in 0..49 {
        movable_branches.push(append_branch(
            &mut nodes,
            &mut next_branch_id,
            second_root,
            10,
        ));
    }
    let _ = append_branch(&mut nodes, &mut next_branch_id, second_root, 9);
    assert_eq!(nodes.len(), 1_000);

    let id_of_calls = Rc::new(Cell::new(0usize));
    let parent_of_calls = Rc::new(Cell::new(0usize));

    let assert_contiguous_subtree =
        |nodes: &[Node], expected_ids: &[NodeId], expected_parent: Option<NodeId>| {
            let root_pos = nodes
                .iter()
                .position(|n| n.id == expected_ids[0])
                .expect("moved subtree root present");
            assert_eq!(nodes[root_pos].parent, expected_parent);
            let slice_ids: Vec<NodeId> = nodes[root_pos..root_pos + expected_ids.len()]
                .iter()
                .map(|n| n.id)
                .collect();
            assert_eq!(
                slice_ids, expected_ids,
                "moved subtree must remain contiguous in DFS pre-order"
            );
        };

    let branch_1 = &movable_branches[0];
    let ev_into = TreeDropEvent::new(branch_1[0], NodeId(180), DropIntent::Into);
    let out_into = apply_tree_drop(
        &mut nodes,
        &ev_into,
        |&id| id,
        |n| {
            id_of_calls.set(id_of_calls.get() + 1);
            n.id
        },
        |n| {
            parent_of_calls.set(parent_of_calls.get() + 1);
            n.parent
        },
        |n, p| n.parent = p,
    );
    assert_eq!(out_into, TreeDropOutcome::Applied);
    assert_contiguous_subtree(&nodes, branch_1, Some(NodeId(180)));
    let pos_180 = nodes.iter().position(|n| n.id == NodeId(180)).unwrap();
    let pos_b1 = nodes.iter().position(|n| n.id == branch_1[0]).unwrap();
    let pos_second_root = nodes.iter().position(|n| n.id == second_root).unwrap();
    assert!(pos_180 < pos_b1 && pos_b1 < pos_second_root);

    let branch_2 = &movable_branches[1];
    let ev_after = TreeDropEvent::new(branch_2[0], NodeId(195), DropIntent::After);
    let out_after = apply_tree_drop(
        &mut nodes,
        &ev_after,
        |&id| id,
        |n| {
            id_of_calls.set(id_of_calls.get() + 1);
            n.id
        },
        |n| {
            parent_of_calls.set(parent_of_calls.get() + 1);
            n.parent
        },
        |n, p| n.parent = p,
    );
    assert_eq!(out_after, TreeDropOutcome::Applied);
    assert_contiguous_subtree(&nodes, branch_2, Some(NodeId(194)));
    let pos_200 = nodes.iter().position(|n| n.id == NodeId(200)).unwrap();
    let pos_b2 = nodes.iter().position(|n| n.id == branch_2[0]).unwrap();
    assert!(
        pos_200 < pos_b2,
        "After 195 must land after 195's deep subtree"
    );

    // Ancestor of 200 at depth 2 is NodeId(3) under parent NodeId(2).
    let branch_3 = &movable_branches[2];
    let ev_outdent =
        TreeDropEvent::new(branch_3[0], NodeId(200), DropIntent::After).with_target_depth(Some(2));
    let out_outdent = apply_tree_drop(
        &mut nodes,
        &ev_outdent,
        |&id| id,
        |n| {
            id_of_calls.set(id_of_calls.get() + 1);
            n.id
        },
        |n| {
            parent_of_calls.set(parent_of_calls.get() + 1);
            n.parent
        },
        |n, p| n.parent = p,
    );
    assert_eq!(out_outdent, TreeDropOutcome::Applied);
    assert_contiguous_subtree(&nodes, branch_3, Some(NodeId(2)));
    assert_eq!(nodes.len(), 1_000);

    assert!(
        id_of_calls.get() <= 15_000,
        "3 apply_tree_drop calls over 1,000 deep nodes invoked id_of {} times (expected <= 15_000)",
        id_of_calls.get()
    );
    assert!(
        parent_of_calls.get() <= 10_000,
        "3 apply_tree_drop calls over 1,000 deep nodes invoked parent_of {} times (expected <= 10_000)",
        parent_of_calls.get()
    );
}

// --- 13. apply_reorder & apply_group_reorder_by scaling ------

#[test]
fn batch_apply_reorder_and_group_reorder_scale_without_cubic_scans() {
    {
        const GROUP: SortableGroupId = SortableGroupId::new(40);
        const N: u32 = 1_000;
        const S_START: usize = 749;
        const S_END: usize = 999; // 250 selected keys near the tail
        const TARGET_IX: usize = 10;

        let clones = Rc::new(Cell::new(0usize));
        let comparisons = Rc::new(Cell::new(0usize));
        let mut items: Vec<PerfKey> = (0..N)
            .map(|id| PerfKey::new(id, clones.clone(), comparisons.clone()))
            .collect();
        let selected: Vec<PerfKey> = items[S_START..S_END].to_vec();
        let event = ReorderEvent::new(
            selected[0].clone(),
            GROUP,
            GROUP,
            DropPlacement::Before(items[TARGET_IX].clone()),
        )
        .with_selected(selected);

        comparisons.set(0);
        let outcome = apply_reorder(&mut items, &event);
        assert_eq!(outcome, ReorderOutcome::Applied);

        let actual: Vec<u32> = items.iter().map(|k| k.id).collect();
        let mut expected: Vec<u32> = (0..TARGET_IX as u32).collect();
        expected.extend(S_START as u32..S_END as u32);
        expected.extend(TARGET_IX as u32..S_START as u32);
        expected.push(N - 1);
        assert_eq!(actual, expected);

        assert!(
            comparisons.get() <= 25_000,
            "apply_reorder(N={N}, S={}) performed {} key comparisons (expected <= 25_000)",
            S_END - S_START,
            comparisons.get()
        );
    }

    {
        struct Record {
            key: PerfKey,
        }

        const GROUP_IDS: [SortableGroupId; 4] = [
            SortableGroupId::new(41),
            SortableGroupId::new(42),
            SortableGroupId::new(43),
            SortableGroupId::new(44),
        ];
        const PER_GROUP: u32 = 250;

        let clones = Rc::new(Cell::new(0usize));
        let comparisons = Rc::new(Cell::new(0usize));
        let mut groups: HashMap<SortableGroupId, Vec<Record>> = HashMap::new();
        let mut selected: Vec<PerfKey> = Vec::with_capacity(200);
        let mut target_key: Option<PerfKey> = None;

        for (g_ix, &gid) in GROUP_IDS.iter().enumerate() {
            let base = g_ix as u32 * PER_GROUP;
            let mut records = Vec::with_capacity(PER_GROUP as usize);
            for offset in 0..PER_GROUP {
                let key = PerfKey::new(base + offset, clones.clone(), comparisons.clone());
                if g_ix == 1 && offset == 5 {
                    target_key = Some(key.clone());
                }
                if (190..240).contains(&offset) {
                    selected.push(key.clone());
                }
                records.push(Record { key });
            }
            groups.insert(gid, records);
        }
        assert_eq!(selected.len(), 200);
        let target_key = target_key.expect("target key built");

        let event = ReorderEvent::new(
            selected[0].clone(),
            GROUP_IDS[0],
            GROUP_IDS[1],
            DropPlacement::Before(target_key),
        )
        .with_selected(selected.clone());

        let key_calls = Rc::new(Cell::new(0usize));
        comparisons.set(0);
        let outcome = apply_group_reorder_by(&mut groups, &event, |r| {
            key_calls.set(key_calls.get() + 1);
            r.key.clone()
        });
        assert_eq!(outcome, ReorderOutcome::Applied);

        for (g_ix, &gid) in GROUP_IDS.iter().enumerate() {
            let base = g_ix as u32 * PER_GROUP;
            let actual: Vec<u32> = groups[&gid].iter().map(|r| r.key.id).collect();
            let mut expected: Vec<u32> = (0..PER_GROUP)
                .filter(|offset| !(190..240).contains(offset))
                .map(|offset| base + offset)
                .collect();
            if g_ix == 1 {
                let batch_ids: Vec<u32> = selected.iter().map(|k| k.id).collect();
                expected.splice(5..5, batch_ids);
            }
            assert_eq!(actual, expected, "group {g_ix} diverged after batch move");
        }

        assert!(
            key_calls.get() <= 2_500,
            "apply_group_reorder_by invoked key() {} times across 1,000 records (expected <= 2_500)",
            key_calls.get()
        );
        assert!(
            comparisons.get() <= 25_000,
            "apply_group_reorder_by performed {} key comparisons (expected <= 25_000)",
            comparisons.get()
        );
    }
}

// --- 14. DropZone, BridgeDropZone & TreeNodeTarget subscription isolation -

#[test]
fn rejecting_and_accepting_zones_isolate_over_and_rejected_over_subscriptions() {
    {
        #[derive(Clone, Props)]
        struct ZoneIsoProps {
            accepts_ok: Rc<Cell<usize>>,
            accepts_rej: Rc<Cell<usize>>,
            bridge_ok: Rc<Cell<usize>>,
        }
        impl PartialEq for ZoneIsoProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.accepts_ok, &other.accepts_ok)
                    && Rc::ptr_eq(&self.accepts_rej, &other.accepts_rej)
                    && Rc::ptr_eq(&self.bridge_ok, &other.bridge_ok)
            }
        }

        fn app(props: ZoneIsoProps) -> Element {
            let accepts_ok = props.accepts_ok.clone();
            let accepts_rej = props.accepts_rej.clone();
            let bridge_ok = props.bridge_ok.clone();
            rsx! {
                DndProvider::<u32> {
                    DndProvider::<String> {
                        for idx in 0..20u32 {
                            {
                                let accepts_ok = accepts_ok.clone();
                                rsx! {
                                    DropZone::<u32> {
                                        key: "ok-{idx}",
                                        id: ZoneId::new(idx + 1),
                                        accepts: move |_q: DropQuery<u32>| {
                                            accepts_ok.set(accepts_ok.get() + 1);
                                            true
                                        },
                                        on_drop: move |_| {},
                                        "ok-{idx}"
                                    }
                                }
                            }
                        }
                        for idx in 0..20u32 {
                            {
                                let accepts_rej = accepts_rej.clone();
                                rsx! {
                                    DropZone::<u32> {
                                        key: "rej-{idx}",
                                        id: ZoneId::new(100 + idx + 1),
                                        accepts: move |_q: DropQuery<u32>| {
                                            accepts_rej.set(accepts_rej.get() + 1);
                                            false
                                        },
                                        on_drop: move |_| {},
                                        "rej-{idx}"
                                    }
                                }
                            }
                        }
                        for idx in 0..10u32 {
                            {
                                let bridge_ok = bridge_ok.clone();
                                rsx! {
                                    BridgeDropZone::<u32, String> {
                                        key: "br-{idx}",
                                        id: ZoneId::new(200 + idx + 1),
                                        accepts_a: move |_q: DropQuery<u32>| {
                                            bridge_ok.set(bridge_ok.get() + 1);
                                            true
                                        },
                                        on_drop_a: move |_| {},
                                        on_drop_b: move |_| {},
                                        "br-{idx}"
                                    }
                                }
                            }
                        }
                        DragSimProbe::<u32> {}
                    }
                }
            }
        }

        let accepts_ok = Rc::new(Cell::new(0usize));
        let accepts_rej = Rc::new(Cell::new(0usize));
        let bridge_ok = Rc::new(Cell::new(0usize));
        let mut dom = TestDom::new_with_props(
            app,
            ZoneIsoProps {
                accepts_ok: accepts_ok.clone(),
                accepts_rej: accepts_rej.clone(),
                bridge_ok: bridge_ok.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut sim = drag_sim::<u32>();
        for idx in 0..20u32 {
            sim.place(
                dom.vdom(),
                ZoneId::new(idx + 1),
                Rect::new(f64::from(idx) * 50.0, 0.0, 40.0, 40.0),
            );
            sim.place(
                dom.vdom(),
                ZoneId::new(100 + idx + 1),
                Rect::new(f64::from(idx) * 50.0, 100.0, 40.0, 40.0),
            );
        }
        for idx in 0..10u32 {
            sim.place(
                dom.vdom(),
                ZoneId::new(200 + idx + 1),
                Rect::new(f64::from(idx) * 50.0, 200.0, 40.0, 40.0),
            );
        }

        sim.pick_up(dom.vdom(), 1u32);
        flush_until_settled(&mut dom, 6);
        accepts_ok.set(0);
        accepts_rej.set(0);
        bridge_ok.set(0);

        for idx in 0..10u32 {
            sim.move_to(dom.vdom(), Point::new(f64::from(idx) * 50.0 + 20.0, 120.0));
            dom.rerender();
        }
        assert_eq!(
            accepts_ok.get(),
            0,
            "accepting DropZones must never wake on rejected_over changes"
        );
        assert_eq!(
            bridge_ok.get(),
            0,
            "accepting BridgeDropZones must never wake on rejected_over changes"
        );

        sim.move_to(dom.vdom(), Point::new(5000.0, 5000.0));
        dom.rerender();
        accepts_ok.set(0);
        accepts_rej.set(0);
        bridge_ok.set(0);

        for idx in 0..10u32 {
            sim.move_to(dom.vdom(), Point::new(f64::from(idx) * 50.0 + 20.0, 20.0));
            dom.rerender();
        }
        assert_eq!(
            accepts_rej.get(),
            0,
            "rejecting DropZones must never subscribe to `over` (got {} accepts calls)",
            accepts_rej.get()
        );
        sim.cancel(dom.vdom());
    }

    {
        const NODES: usize = 40;
        const ROW_H: f64 = 40.0;

        #[derive(Clone, Props)]
        struct TreeIsoProps {
            counts: Rc<Vec<Rc<Cell<usize>>>>,
        }
        impl PartialEq for TreeIsoProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.counts, &other.counts)
            }
        }

        fn app(props: TreeIsoProps) -> Element {
            rsx! {
                DndProvider::<u32> {
                    for idx in 1..=NODES {
                        {
                            let count = props.counts[idx - 1].clone();
                            let node_id = idx as u32;
                            rsx! {
                                TreeNodeTarget::<u32> {
                                    key: "{idx}",
                                    node: NodeId(idx as u64),
                                    row_height: ROW_H,
                                    label: format!("node-{idx}"),
                                    accepts: move |(query, _intent): (DropQuery<u32>, DropIntent)| {
                                        count.set(count.get() + 1);
                                        query.payload != node_id
                                    },
                                    on_drop: move |_| {},
                                    "node-{idx}"
                                }
                            }
                        }
                    }
                    DragSimProbe::<u32> {}
                }
            }
        }

        let counts = Rc::new(
            (0..NODES)
                .map(|_| Rc::new(Cell::new(0usize)))
                .collect::<Vec<_>>(),
        );
        let mut dom = TestDom::new_with_props(
            app,
            TreeIsoProps {
                counts: counts.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut sim = drag_sim::<u32>();
        let mut zones = Vec::with_capacity(NODES);
        for idx in 1..=NODES {
            let zid = sim.place_by_label(
                dom.vdom(),
                &format!("node-{idx}"),
                Rect::new(0.0, (idx - 1) as f64 * ROW_H, 200.0, ROW_H),
            );
            zones.push(zid);
        }

        sim.pick_up(dom.vdom(), 1u32);
        flush_until_settled(&mut dom, 6);
        for c in counts.iter() {
            c.set(0);
        }

        sim.move_to(dom.vdom(), Point::new(100.0, 20.0));
        dom.rerender();
        sim.move_to(dom.vdom(), Point::new(5000.0, 5000.0));
        dom.rerender();

        let non_hovered_calls: usize = counts[1..].iter().map(|c| c.get()).sum();
        assert_eq!(
            non_hovered_calls, 0,
            "accepting TreeNodeTarget nodes 2..=40 must not run accepts when node 1 toggles rejected_over"
        );

        sim.move_to(dom.vdom(), Point::new(50.0, 9.0 * ROW_H + 20.0));
        flush_until_settled(&mut dom, 6);
        assert_eq!(sim.over(dom.vdom()), Some(zones[9]));
        assert!(!dom.has_pending_work());

        for dx in 1..=15 {
            sim.move_to(
                dom.vdom(),
                Point::new(50.0 + f64::from(dx), 9.0 * ROW_H + 20.0),
            );
            assert!(
                !dom.has_pending_work(),
                "TreeNodeTarget without indent_width must not wake on horizontal intra-band move dx={dx}"
            );
        }
        sim.cancel(dom.vdom());
    }

    {
        #[derive(Clone, Props)]
        struct WorldSlotProps {
            slot: Rc<Cell<Option<DndWorld<u32>>>>,
        }
        impl PartialEq for WorldSlotProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.slot, &other.slot)
            }
        }

        fn win_a(props: WorldSlotProps) -> Element {
            let world = use_dnd_world::<u32>();
            props.slot.set(Some(world));
            rsx! {
                DndProvider::<u32> {
                    TreeNodeTarget::<u32> {
                        node: NodeId(1),
                        row_height: 40.0,
                        label: "rej-node".to_string(),
                        accepts: move |(query, _intent): (DropQuery<u32>, DropIntent)| query.payload != 1,
                        on_drop: move |_| {},
                        "rej-node"
                    }
                }
            }
        }

        fn win_b() -> Element {
            rsx! {
                DndProvider::<u32> {
                    for idx in 2..=12u64 {
                        TreeNodeTarget::<u32> {
                            key: "{idx}",
                            node: NodeId(idx),
                            row_height: 40.0,
                            accepts: move |(query, _intent): (DropQuery<u32>, DropIntent)| query.payload != idx as u32,
                            on_drop: move |_| {},
                            "acc-{idx}"
                        }
                    }
                }
            }
        }

        let slot = Rc::new(Cell::new(None));
        let mut dom_a = TestDom::new_with_props(win_a, WorldSlotProps { slot: slot.clone() });
        dom_a.rebuild_in_place();
        let world = slot.get().expect("world published");
        let mut dom_b = TestDom::from(world.vdom(win_b));
        dom_b.rebuild_in_place();

        let key_a = dom_a.in_runtime(|| {
            let windows = world.windows();
            windows[0].geometry.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(300.0, 300.0),
                ScaleFactor::ONE,
            );
            windows[1].geometry.set(
                GlobalPoint::new(400.0, 0.0),
                Size::new(300.0, 300.0),
                ScaleFactor::ONE,
            );
            let mut reg_a = windows[0].registry;
            let rej_zone = reg_a.records()[0].id;
            reg_a.set_rect(rej_zone, Rect::new(0.0, 0.0, 200.0, 40.0));
            windows[0].key
        });

        dom_a.in_runtime(|| {
            let mut ctx = world.context();
            ctx.start(
                1u32,
                None,
                Point::new(250.0, 250.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            world.begin_from(key_a);
            world.track_global(GlobalPoint::new(250.0, 250.0));
        });
        flush_until_settled(&mut dom_a, 6);
        flush_until_settled(&mut dom_b, 6);
        assert!(!dom_b.has_pending_work());

        dom_a.in_runtime(|| {
            world.track_global(GlobalPoint::new(100.0, 20.0));
        });
        assert!(
            !dom_b.has_pending_work(),
            "accepting TreeNodeTargets in sibling window must not subscribe to rejected_over"
        );
        dom_a.in_runtime(|| world.cancel_drag());
    }
}

// --- 15. TreeNodeTarget spring expand avoids double re-render ------------

#[test]
fn tree_node_target_spring_expand_does_not_double_rerender_expanding_node() {
    use std::time::Duration;

    const NODES: usize = 20;
    const ROW_H: f64 = 40.0;

    #[derive(Clone, Props)]
    struct ExpandProps {
        counts: Rc<Vec<Rc<Cell<usize>>>>,
        expanded: Rc<RefCell<Vec<NodeId>>>,
    }
    impl PartialEq for ExpandProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.counts, &other.counts) && Rc::ptr_eq(&self.expanded, &other.expanded)
        }
    }

    fn app(props: ExpandProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                for idx in 0..NODES {
                    {
                        let count = props.counts[idx].clone();
                        let expanded = props.expanded.clone();
                        let is_expanding_node = idx == 5;
                        let expand_after = is_expanding_node.then_some(Duration::ZERO);
                        let on_expand = is_expanding_node.then(|| {
                            EventHandler::new(move |nid: NodeId| {
                                expanded.borrow_mut().push(nid);
                            })
                        });
                        rsx! {
                            TreeNodeTarget::<u32> {
                                key: "{idx}",
                                node: NodeId(idx as u64),
                                row_height: ROW_H,
                                label: format!("row-{idx}"),
                                expand_after,
                                on_expand,
                                accepts: move |(_query, _intent): (DropQuery<u32>, DropIntent)| {
                                    count.set(count.get() + 1);
                                    true
                                },
                                on_drop: move |_| {},
                                "row-{idx}"
                            }
                        }
                    }
                }
                DragSimProbe::<u32> {}
            }
        }
    }

    let counts = Rc::new(
        (0..NODES)
            .map(|_| Rc::new(Cell::new(0usize)))
            .collect::<Vec<_>>(),
    );
    let expanded = Rc::new(RefCell::new(Vec::<NodeId>::new()));
    let mut dom = TestDom::new_with_props(
        app,
        ExpandProps {
            counts: counts.clone(),
            expanded: expanded.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    for idx in 0..NODES {
        sim.place_by_label(
            dom.vdom(),
            &format!("row-{idx}"),
            Rect::new(0.0, idx as f64 * ROW_H, 200.0, ROW_H),
        );
    }

    sim.pick_up(dom.vdom(), 99u32);
    flush_until_settled(&mut dom, 6);

    for c in counts.iter() {
        c.set(0);
    }
    sim.move_to(dom.vdom(), Point::new(100.0, 10.0 * ROW_H + 20.0));
    flush_until_settled(&mut dom, 10);
    let control_calls = counts[10].get();

    sim.move_to(dom.vdom(), Point::new(5000.0, 5000.0));
    flush_until_settled(&mut dom, 6);
    for c in counts.iter() {
        c.set(0);
    }
    expanded.borrow_mut().clear();

    sim.move_to(dom.vdom(), Point::new(100.0, 5.0 * ROW_H + 20.0));
    dom.render_immediate(&mut NoOpMutations);
    dom.process_events();
    assert_eq!(
        *expanded.borrow(),
        vec![NodeId(5)],
        "on_expand must fire once when hovering node 5's Into band"
    );

    let calls_at_expand = counts[5].get();
    let extra_passes = flush_until_settled(&mut dom, 10);
    let extra_calls_after_expand = counts[5].get() - calls_at_expand;
    assert_eq!(
        *expanded.borrow(),
        vec![NodeId(5)],
        "on_expand must only fire once"
    );

    let sibling_calls: usize = counts
        .iter()
        .enumerate()
        .filter(|&(idx, _)| idx != 5)
        .map(|(_, c)| c.get())
        .sum();
    assert_eq!(
        sibling_calls, 0,
        "non-hovered siblings must have 0 extra evaluations during spring expand"
    );

    // At most 1 extra hit-test callback from `RectRefresh::refresh_all()` is allowed.
    assert!(
        extra_calls_after_expand <= 1,
        "expanding node 5 suffered extra re-renders after on_expand: \
         extra_calls_after_expand={extra_calls_after_expand}, extra_passes={extra_passes}, \
         total_node5={} vs control_node10={control_calls}",
        counts[5].get()
    );
    assert!(
        counts[5].get() <= control_calls + 1,
        "expanding node 5 called accepts {} times vs control node 10 ({control_calls}); \
         expected <= {} (no +2 render overhead from pending_refresh)",
        counts[5].get(),
        control_calls + 1
    );

    sim.cancel(dom.vdom());
}

// --- 16. SelectableDraggable & SelectionCount isolation / zero-clone -----

#[test]
fn selectable_draggable_and_selection_count_avoid_broadcast_rerenders_and_clones() {
    {
        const COUNT: usize = 40;

        #[derive(Clone, Props)]
        struct SelAppProps {
            keys: Rc<Vec<PerfKey>>,
            sel_slot: Rc<Cell<Option<Selection<PerfKey>>>>,
        }
        impl PartialEq for SelAppProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.keys, &other.keys) && Rc::ptr_eq(&self.sel_slot, &other.sel_slot)
            }
        }

        fn app(props: SelAppProps) -> Element {
            let selection = use_selection::<PerfKey>();
            props.sel_slot.set(Some(selection));
            rsx! {
                DndProvider::<Vec<PerfKey>> {
                    for key in props.keys.iter() {
                        SelectableDraggable::<PerfKey> {
                            key: "{key.id}",
                            item: key.clone(),
                            selection,
                            "item-{key.id}"
                        }
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let comparisons = Rc::new(Cell::new(0usize));
        let per_key: Vec<Rc<Cell<usize>>> =
            (0..COUNT).map(|_| Rc::new(Cell::new(0usize))).collect();
        let keys = Rc::new(
            (0..COUNT as u32)
                .map(|id| {
                    PerfKey::with_per_key(
                        id,
                        clones.clone(),
                        per_key[id as usize].clone(),
                        comparisons.clone(),
                    )
                })
                .collect::<Vec<_>>(),
        );
        let sel_slot = Rc::new(Cell::new(None));

        let mut dom = TestDom::new_with_props(
            app,
            SelAppProps {
                keys: keys.clone(),
                sel_slot: sel_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_until_settled(&mut dom, 6);

        let mut sel = sel_slot.get().expect("selection captured");
        dom.in_runtime(|| sel.select_only(keys[0].clone()));
        flush_until_settled(&mut dom, 6);
        assert!(!dom.has_pending_work());

        dom.in_runtime(|| sel.select_only(keys[0].clone()));
        assert!(
            !dom.has_pending_work(),
            "no-op select_only(k0) must not dirty any SelectableDraggable scopes"
        );
        flush_until_settled(&mut dom, 6);

        for counter in &per_key {
            counter.set(0);
        }
        dom.in_runtime(|| sel.toggle(keys[1].clone()));
        flush_until_settled(&mut dom, 6);
        assert!(dom.in_runtime(|| sel.is_selected(&keys[1])));

        let unaffected_clones: usize = per_key[2..].iter().map(|c| c.get()).sum();
        assert_eq!(
            unaffected_clones, 0,
            "toggling item 1 must not re-render unaffected SelectableDraggables 2..40 \
             (observed {unaffected_clones} key clones)"
        );
    }

    {
        #[derive(Clone, Props)]
        struct CountProps {
            dnd_slot: Rc<Cell<Option<DndContext<Vec<PerfKey>>>>>,
            show_slot: Rc<Cell<Option<Signal<bool>>>>,
        }
        impl PartialEq for CountProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
                    && Rc::ptr_eq(&self.show_slot, &other.show_slot)
            }
        }

        #[component]
        fn Probe(
            dnd_slot: Rc<Cell<Option<DndContext<Vec<PerfKey>>>>>,
            show: Signal<bool>,
        ) -> Element {
            dnd_slot.set(Some(use_dnd::<Vec<PerfKey>>()));
            if show() {
                rsx! { SelectionCount::<PerfKey> {} }
            } else {
                rsx! {}
            }
        }

        fn app(props: CountProps) -> Element {
            let show = use_signal(|| false);
            props.show_slot.set(Some(show));
            rsx! {
                DndProvider::<Vec<PerfKey>> {
                    Probe { dnd_slot: props.dnd_slot.clone(), show }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let comparisons = Rc::new(Cell::new(0usize));
        let dnd_slot = Rc::new(Cell::new(None));
        let show_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            CountProps {
                dnd_slot: dnd_slot.clone(),
                show_slot: show_slot.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut dnd = dnd_slot.get().expect("dnd captured");
        let mut show = show_slot.get().expect("show signal captured");
        let batch: Vec<PerfKey> = (0..200u32)
            .map(|id| PerfKey::new(id, clones.clone(), comparisons.clone()))
            .collect();
        dom.in_runtime(|| {
            dnd.start(
                batch,
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
        });
        flush_until_settled(&mut dom, 6);

        clones.set(0);
        dom.in_runtime(|| show.set(true));
        flush_until_settled(&mut dom, 6);

        let html = dioxus_ssr::render(dom.vdom());
        let expected_text = (DndStrings::default().selection_count)(200);
        assert!(
            html.contains(&expected_text),
            "SelectionCount must render {expected_text:?}, got: {html}"
        );
        assert_eq!(
            clones.get(),
            0,
            "SelectionCount must read payload length without cloning the 200-item Vec (cloned {} keys)",
            clones.get()
        );
        dom.in_runtime(|| dnd.cancel());
    }
}

// --- 17. Multi-window settle retarget skips sibling SortableItems --------

#[test]
fn multiwindow_settle_retarget_does_not_rerender_sibling_sortable_items() {
    const GROUP: SortableGroupId = SortableGroupId::new(50);
    const ITEM_COUNT: usize = 24;

    #[derive(Clone, Props)]
    struct WinAProps {
        keys: Rc<Vec<PerfKey>>,
        world_slot: Rc<Cell<Option<DndWorld<SortablePayload<PerfKey>>>>>,
    }
    impl PartialEq for WinAProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.keys, &other.keys) && Rc::ptr_eq(&self.world_slot, &other.world_slot)
        }
    }

    fn win_a(props: WinAProps) -> Element {
        let world = use_dnd_world::<SortablePayload<PerfKey>>();
        props.world_slot.set(Some(world));
        rsx! {
            SortableProvider::<PerfKey> {
                SortableGroup::<PerfKey> {
                    id: GROUP,
                    on_reorder: move |_| {},
                    for (ix, key) in props.keys.iter().enumerate() {
                        SortableItem::<PerfKey> {
                            key: "{key.id}",
                            id: key.clone(),
                            position: ix,
                            "item-{ix}"
                        }
                    }
                }
                SortableOverlay::<PerfKey> {
                    settle: SettleConfig::default(),
                    "ghost-a"
                }
            }
        }
    }

    fn win_b() -> Element {
        rsx! {
            SortableProvider::<PerfKey> {
                SortableOverlay::<PerfKey> {
                    settle: SettleConfig::default(),
                    "ghost-b"
                }
            }
        }
    }

    let clones = Rc::new(Cell::new(0usize));
    let comparisons = Rc::new(Cell::new(0usize));
    let per_key: Vec<Rc<Cell<usize>>> = (0..ITEM_COUNT)
        .map(|_| Rc::new(Cell::new(0usize)))
        .collect();
    let keys = Rc::new(
        (0..ITEM_COUNT as u32)
            .map(|id| {
                PerfKey::with_per_key(
                    id,
                    clones.clone(),
                    per_key[id as usize].clone(),
                    comparisons.clone(),
                )
            })
            .collect::<Vec<_>>(),
    );
    let world_slot = Rc::new(Cell::new(None));

    let mut dom_a = TestDom::new_with_props(
        win_a,
        WinAProps {
            keys: keys.clone(),
            world_slot: world_slot.clone(),
        },
    );
    dom_a.rebuild_in_place();
    let world = world_slot.get().expect("world published");

    let mut dom_b = TestDom::from(world.vdom(win_b));
    dom_b.rebuild_in_place();

    let key_a = dom_a.in_runtime(|| {
        let windows = world.windows();
        assert_eq!(windows.len(), 2);
        windows[0].geometry.set(
            GlobalPoint::new(0.0, 0.0),
            Size::new(400.0, 600.0),
            ScaleFactor::ONE,
        );
        windows[1].geometry.set(
            GlobalPoint::new(500.0, 0.0),
            Size::new(400.0, 600.0),
            ScaleFactor::ONE,
        );
        windows[0].key
    });

    dom_a.in_runtime(|| {
        let mut ctx = world.context();
        ctx.start(
            SortablePayload::new(GROUP, keys[0].clone(), 0),
            None,
            Point::new(50.0, 20.0),
            Point::new(10.0, 10.0),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        world.begin_from(key_a);
        world.claim_settle(key_a);
        assert!(ctx
            .take_settling(Rect::new(10.0, 20.0, 100.0, 40.0))
            .is_some());
    });

    flush_until_settled(&mut dom_a, 8);
    flush_until_settled(&mut dom_b, 8);
    assert_eq!(dom_a.in_runtime(|| world.settling_in()), Some(key_a));
    assert!(!dom_b.has_pending_work());

    for counter in &per_key[1..] {
        counter.set(0);
    }

    for step in 1..=5usize {
        dom_a.in_runtime(|| {
            let mut ctx = world.context();
            ctx.retarget_settle(Rect::new(10.0, 20.0 + step as f64, 100.0, 40.0));
        });
        assert!(
            !dom_b.has_pending_work(),
            "non-presenting Window B overlay woke on settle retarget step {step}"
        );
        flush_until_settled(&mut dom_a, 6);
    }

    let sibling_clones: usize = per_key[1..].iter().map(|c| c.get()).sum();
    assert_eq!(
        sibling_clones, 0,
        "sibling SortableItems 1..{ITEM_COUNT} must not re-render on settle retargets \
         (observed {sibling_clones} key clones)"
    );

    assert!(dom_a.in_runtime(|| world.finish_settle_from(key_a)));
}

// --- 18. FirstMatch collision dedup, SortableProvider monitor, 0-clone ---

#[test]
fn first_match_collision_dedups_rejects_and_skips_distant_callbacks_over_200_zones() {
    {
        #[derive(Clone, Props)]
        struct GridProps {
            accepts_calls: Rc<Cell<usize>>,
            dnd_slot: Rc<Cell<Option<DndContext<u32>>>>,
        }
        impl PartialEq for GridProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.accepts_calls, &other.accepts_calls)
                    && Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
            }
        }

        #[component]
        fn DndCapture(slot: Rc<Cell<Option<DndContext<u32>>>>) -> Element {
            slot.set(Some(use_dnd::<u32>()));
            rsx! {}
        }

        fn app(props: GridProps) -> Element {
            let policy = ReleasePolicy::<u32>::first_match(vec![
                CollisionStrategy::PointerWithin,
                CollisionStrategy::RectIntersection,
                CollisionStrategy::ClosestCenter,
            ])
            .with_recovery_radius(20.0);
            rsx! {
                DndProvider::<u32> {
                    release: policy,
                    for idx in 0..200u32 {
                        {
                            let accepts_calls = props.accepts_calls.clone();
                            let accept = idx % 2 == 0;
                            rsx! {
                                DropZone::<u32> {
                                    key: "{idx}",
                                    id: ZoneId::new(idx + 1),
                                    accepts: move |_q: DropQuery<u32>| {
                                        accepts_calls.set(accepts_calls.get() + 1);
                                        accept
                                    },
                                    on_drop: move |_| {},
                                    "z-{idx}"
                                }
                            }
                        }
                    }
                    DndCapture { slot: props.dnd_slot.clone() }
                    DragSimProbe::<u32> {}
                }
            }
        }

        let accepts_calls = Rc::new(Cell::new(0usize));
        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            GridProps {
                accepts_calls: accepts_calls.clone(),
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut sim = drag_sim::<u32>();
        for row in 0..10usize {
            for col in 0..20usize {
                let id = ZoneId::new((row * 20 + col + 1) as u32);
                sim.place(
                    dom.vdom(),
                    id,
                    Rect::new(col as f64 * 50.0, row as f64 * 50.0, 40.0, 40.0),
                );
            }
        }

        // 10x10 source rect with grab (0, 0) extends active_rect +10px right and down.
        let mut dnd = dnd_slot.get().expect("dnd captured");
        sim.pick_up(dom.vdom(), 7u32);
        dom.in_runtime(|| {
            dnd.set_source_rect(Some(Rect::new(0.0, 0.0, 10.0, 10.0)));
        });
        dom.rerender();

        accepts_calls.set(0);
        sim.move_to(dom.vdom(), Point::new(20.0, 20.0));
        assert_eq!(sim.over(dom.vdom()), Some(ZoneId::new(1)));
        assert_eq!(accepts_calls.get(), 1);

        // Gap at x=97 misses PointerWithin; active_rect [97..107, 20..30] overlaps zone 3 [100..140].
        accepts_calls.set(0);
        sim.move_to(dom.vdom(), Point::new(97.0, 20.0));
        assert_eq!(sim.over(dom.vdom()), Some(ZoneId::new(3)));
        assert_eq!(accepts_calls.get(), 1);

        accepts_calls.set(0);
        sim.move_to(dom.vdom(), Point::new(70.0, 20.0));
        assert_eq!(sim.over(dom.vdom()), None);
        assert_eq!(
            accepts_calls.get(),
            1,
            "rejecting zone must be evaluated at most once across FirstMatch strategies & rejected_under"
        );
        sim.cancel(dom.vdom());
    }

    {
        const GROUP: SortableGroupId = SortableGroupId::new(60);

        #[derive(Clone, Props)]
        struct MonitorZeroProps {
            dnd_slot: Rc<Cell<Option<DndContext<SortablePayload<PerfKey>>>>>,
        }
        impl PartialEq for MonitorZeroProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
            }
        }

        #[component]
        fn SortableDndCapture(
            slot: Rc<Cell<Option<DndContext<SortablePayload<PerfKey>>>>>,
        ) -> Element {
            slot.set(Some(use_sortable_dnd::<PerfKey>()));
            rsx! {}
        }

        fn app(props: MonitorZeroProps) -> Element {
            rsx! {
                SortableProvider::<PerfKey> {
                    on_event: None,
                    SortableDndCapture { slot: props.dnd_slot.clone() }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let comparisons = Rc::new(Cell::new(0usize));
        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            MonitorZeroProps {
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_until_settled(&mut dom, 4);

        let mut dnd = dnd_slot.get().expect("sortable dnd captured");
        let payload = SortablePayload::new(
            GROUP,
            PerfKey::new(1, clones.clone(), comparisons.clone()),
            0,
        );
        dom.in_runtime(|| {
            dnd.start(
                payload,
                None,
                Point::new(0.0, 0.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
        });
        clones.set(0);
        dom.in_runtime(|| {
            for step in 1..=20 {
                dnd.update_pointer(Point::new(f64::from(step), 0.0));
            }
            dnd.cancel();
        });
        assert_eq!(
            clones.get(),
            0,
            "SortableProvider {{ on_event: None }} must have no monitor listeners (cloned payload {} times)",
            clones.get()
        );
    }

    {
        fn app() -> Element {
            rsx! {
                DndProvider::<PerfKey> {
                    for idx in 0..200u32 {
                        DropZone::<PerfKey> {
                            key: "{idx}",
                            id: ZoneId::new(idx + 1),
                            on_drop: move |_| {},
                            "z-{idx}"
                        }
                    }
                    DragSimProbe::<PerfKey> {}
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let comparisons = Rc::new(Cell::new(0usize));
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();

        let mut sim = drag_sim::<PerfKey>();
        for row in 0..10usize {
            for col in 0..20usize {
                let id = ZoneId::new((row * 20 + col + 1) as u32);
                sim.place(
                    dom.vdom(),
                    id,
                    Rect::new(col as f64 * 50.0, row as f64 * 50.0, 40.0, 40.0),
                );
            }
        }

        sim.pick_up(dom.vdom(), PerfKey::new(42, clones.clone(), comparisons));
        flush_until_settled(&mut dom, 6);
        clones.set(0);

        for step in 0..30usize {
            let col = (step * 5) % 20;
            let row = (step * 3) % 10;
            let expected = ZoneId::new((row * 20 + col + 1) as u32);
            sim.move_to(
                dom.vdom(),
                Point::new(col as f64 * 50.0 + 20.0, row as f64 * 50.0 + 20.0),
            );
            assert_eq!(sim.over(dom.vdom()), Some(expected));
            dom.rerender();
        }

        assert_eq!(
            clones.get(),
            0,
            "30 pointer sweeps over 200 unconditional DropZones cloned payload {} times (expected 0)",
            clones.get()
        );
        sim.cancel(dom.vdom());
    }
}

// --- 19. SortableList intra-slot moves do not re-render all rows ---------

#[test]
fn sortable_list_intra_slot_pointer_moves_do_not_rerender_all_rows() {
    const ITEM_COUNT: usize = 32;
    const ROW_HEIGHT: f64 = 40.0;

    #[derive(Clone, Props)]
    struct ListProps {
        render_calls: Rc<Cell<usize>>,
    }
    impl PartialEq for ListProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.render_calls, &other.render_calls)
        }
    }

    fn app(props: ListProps) -> Element {
        let render_calls = props.render_calls.clone();
        rsx! {
            SortableList {
                id: "perf-intra-slot-list",
                len: ITEM_COUNT,
                live_preview: true,
                overlay: move |ix: usize| rsx! { div { "ghost-{ix}" } },
                render: move |ix: usize| {
                    render_calls.set(render_calls.get() + 1);
                    rsx! { div { id: "row-{ix}", "row {ix}" } }
                },
                on_sort: move |_| {},
            }
        }
    }

    let render_calls = Rc::new(Cell::new(0usize));
    let mut dom = TestDom::new_with_props(
        app,
        ListProps {
            render_calls: render_calls.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let container_id = *ids.by_id.get("perf-intra-slot-list").expect("container id");
    let row_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, id)| *name == "mounted" && *id != container_id)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(row_ids.len(), ITEM_COUNT);

    let reads = Rc::new(Cell::new(0usize));
    dispatch_mounted(
        &mut dom,
        container_id,
        TestMounted::new(
            Rect::new(0.0, 0.0, 200.0, ITEM_COUNT as f64 * ROW_HEIGHT),
            reads.clone(),
        ),
    );
    for (ix, row_id) in row_ids.iter().copied().enumerate() {
        dispatch_mounted(
            &mut dom,
            row_id,
            TestMounted::new(
                Rect::new(0.0, ix as f64 * ROW_HEIGHT, 200.0, ROW_HEIGHT),
                reads.clone(),
            ),
        );
    }
    flush_dom(&mut dom, &mut ids);

    let primary_held = dioxus::html::input_data::MouseButtonSet::from(
        dioxus::html::input_data::MouseButton::Primary,
    );

    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 20.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
            pointer_type: "mouse",
            is_primary: true,
        },
    );
    dispatch_pointer(
        &mut dom,
        row_ids[0],
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 225.0),
            modifiers: Modifiers::empty(),
            held: primary_held,
            trigger: None,
            pointer_type: "mouse",
            is_primary: true,
        },
    );
    flush_dom(&mut dom, &mut ids);
    let html = dioxus_ssr::render(dom.vdom());
    assert!(
        html.contains("ghost-0"),
        "overlay ghost must be active: {html}"
    );
    let target_marker = r#"data-drop-target="true""#;
    let target_pos = html
        .find(target_marker)
        .expect("drag must mark a drop target row before intra-slot sweep");
    let tag_end = target_pos
        + html[target_pos..]
            .find('>')
            .expect("drop target opening tag end");
    let child_preview = &html[tag_end + 1..html.len().min(tag_end + 48)];
    assert!(
        child_preview.starts_with(r#"<div id="row-5">"#),
        "drag must hover row 5 before intra-slot sweep, got child: {child_preview}"
    );

    render_calls.set(0);
    let ys: Vec<f64> = (226..=235)
        .chain((225..=234).rev())
        .map(f64::from)
        .collect();
    assert_eq!(ys.len(), 20);
    for y in ys {
        dispatch_pointer(
            &mut dom,
            row_ids[0],
            "pointermove",
            TestPointer {
                pointer_id: 1,
                client: Point::new(100.0, y),
                modifiers: Modifiers::empty(),
                held: primary_held,
                trigger: None,
                pointer_type: "mouse",
                is_primary: true,
            },
        );
        dom.render_immediate(&mut NoOpMutations);
    }

    assert_eq!(
        render_calls.get(),
        0,
        "20 intra-slot pointermove events in SortableList must not re-render rows (got {} row renders)",
        render_calls.get()
    );
}

/// A key that counts its clones (and nothing else).
struct CloneCountedKey {
    id: u32,
    clones: Rc<Cell<usize>>,
}

impl CloneCountedKey {
    fn new(id: u32, clones: Rc<Cell<usize>>) -> Self {
        Self { id, clones }
    }
}

impl Clone for CloneCountedKey {
    fn clone(&self) -> Self {
        self.clones.set(self.clones.get() + 1);
        Self {
            id: self.id,
            clones: self.clones.clone(),
        }
    }
}

impl PartialEq for CloneCountedKey {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for CloneCountedKey {}

impl Hash for CloneCountedKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

// --- Reactivity, clone scaling, refocus guard, and modifier edge cases ------

#[test]
fn drop_zone_stable_accepts_selectable_lazy_payload_refocus_guard_overlay_clones_and_modifier_neg_size(
) {
    let mut failures = Vec::new();

    {
        #[derive(Clone)]
        struct CounterHandle(Rc<Cell<usize>>);
        impl PartialEq for CounterHandle {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.0, &other.0)
            }
        }

        #[derive(Clone, Props)]
        struct StableProps {
            tick_out: Rc<Cell<Option<Signal<u32>>>>,
            watcher_renders: CounterHandle,
        }
        impl PartialEq for StableProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.tick_out, &other.tick_out)
                    && self.watcher_renders == other.watcher_renders
            }
        }

        #[component]
        fn RecordsWatcher(renders: CounterHandle) -> Element {
            let registry = use_zone_registry::<u32>();
            let count = registry.records().len();
            renders.0.set(renders.0.get() + 1);
            rsx! { span { "{count}" } }
        }

        #[component]
        fn HookDropZone(tick: u32) -> Element {
            let zone = use_drop_zone_attrs(
                DropZoneOptions::new(EventHandler::new(move |_| {}))
                    .with_id(ZoneId::new(2))
                    .with_accepts(Callback::new(move |q: DropQuery<u32>| q.payload > 0)),
            );
            rsx! {
                div {
                    ..zone.attrs(),
                    "hook-tick-{tick}"
                }
            }
        }

        fn app(props: StableProps) -> Element {
            let tick = use_signal(|| 0u32);
            props.tick_out.set(Some(tick));
            let current_tick = tick();
            rsx! {
                DndProvider::<u32> {
                    DropZone::<u32> {
                        id: ZoneId::new(1),
                        accepts: move |q: DropQuery<u32>| q.payload > 0,
                        on_drop: move |_| {},
                        span { "tick-{current_tick}" }
                    }
                    HookDropZone { tick: current_tick }
                    RecordsWatcher { renders: props.watcher_renders }
                }
            }
        }

        let tick_out = Rc::new(Cell::new(None::<Signal<u32>>));
        let watcher_renders = CounterHandle(Rc::new(Cell::new(0usize)));
        let mut dom = TestDom::new_with_props(
            app,
            StableProps {
                tick_out: tick_out.clone(),
                watcher_renders: watcher_renders.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        watcher_renders.0.set(0);
        let mut tick = tick_out.get().expect("tick signal captured");
        for step in 1..=8u32 {
            dom.in_runtime(|| tick.set(step));
            flush(&mut dom);
        }

        if watcher_renders.0.get() != 0 {
            failures.push(format!(
                "Subtest A (DropZone inline accepts stability): expected 0 RecordsWatcher re-renders across 8 parent ticks, got {}",
                watcher_renders.0.get()
            ));
        }
    }

    {
        #[derive(Clone, Props)]
        struct SelAllProps {
            clones: Rc<Cell<usize>>,
            sel_out: Rc<Cell<Option<Selection<CloneCountedKey>>>>,
        }
        impl PartialEq for SelAllProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.clones, &other.clones) && Rc::ptr_eq(&self.sel_out, &other.sel_out)
            }
        }

        fn app(props: SelAllProps) -> Element {
            let selection = use_selection::<CloneCountedKey>();
            props.sel_out.set(Some(selection));
            let clones = props.clones.clone();
            let items = use_hook(move || {
                (0..64u32)
                    .map(|id| CloneCountedKey::new(id, clones.clone()))
                    .collect::<Vec<_>>()
            });
            rsx! {
                DndProvider::<Vec<CloneCountedKey>> {
                    for item in items.iter() {
                        SelectableDraggable::<CloneCountedKey> {
                            key: "{item.id}",
                            item: item.clone(),
                            selection,
                            "row-{item.id}"
                        }
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let sel_out = Rc::new(Cell::new(None::<Selection<CloneCountedKey>>));
        let mut dom = TestDom::new_with_props(
            app,
            SelAllProps {
                clones: clones.clone(),
                sel_out: sel_out.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let all: Vec<CloneCountedKey> = (0..64u32)
            .map(|id| CloneCountedKey::new(id, clones.clone()))
            .collect();
        let mut sel = sel_out.get().expect("Selection captured");

        clones.set(0);
        dom.in_runtime(|| {
            sel.select_only(all[0].clone());
            let outcome = sel.select_range(&all, &all[63], RangeMode::Replace);
            assert!(outcome.is_updated());
        });
        flush(&mut dom);

        let select_all_clones = clones.get();
        if select_all_clones > 1_500 {
            failures.push(format!(
                "Subtest B (SelectableDraggable Select All): expected <= 1_500 key clones for 64 selected rows, got {select_all_clones}"
            ));
        }
    }

    {
        const G: SortableGroupId = SortableGroupId::new(30);

        #[derive(Clone, Props)]
        struct MountProps {
            clones: Rc<Cell<usize>>,
        }
        impl PartialEq for MountProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.clones, &other.clones)
            }
        }

        fn app(props: MountProps) -> Element {
            let clones_for_items = props.clones.clone();
            let items = use_hook(move || {
                (0..32u32)
                    .map(|id| CloneCountedKey::new(id, clones_for_items.clone()))
                    .collect::<Vec<_>>()
            });
            let clones_for_sel = props.clones.clone();
            let sel_sig = use_signal(move || {
                (0..32u32)
                    .map(|id| CloneCountedKey::new(id, clones_for_sel.clone()))
                    .collect::<Vec<_>>()
            });
            let selection = use_selection_from_signal(sel_sig);
            rsx! {
                SortableProvider::<CloneCountedKey> {
                    SortableGroup::<CloneCountedKey> {
                        id: G,
                        selection,
                        on_reorder: move |_| {},
                        for (pos, item) in items.iter().enumerate() {
                            SortableItem::<CloneCountedKey> {
                                key: "{item.id}",
                                id: item.clone(),
                                position: pos,
                                "data-test-id": "mount-item-{pos}",
                                "item-{pos}"
                            }
                        }
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let mut dom = TestDom::new_with_props(
            app,
            MountProps {
                clones: clones.clone(),
            },
        );
        let mut ids = ElementIdTracker::default();
        dom.rebuild(&mut ids);
        flush_dom(&mut dom, &mut ids);

        clones.set(0);
        let reads = Rc::new(Cell::new(0usize));
        for idx in 0..32usize {
            let el = ids.id(&format!("mount-item-{idx}"));
            dispatch_mounted(
                &mut dom,
                el,
                TestMounted::new(
                    Rect::new(0.0, idx as f64 * 32.0, 200.0, 32.0),
                    reads.clone(),
                ),
            );
        }
        flush_dom(&mut dom, &mut ids);

        let mount_clones = clones.get();
        if mount_clones > 64 {
            failures.push(format!(
                "Subtest C (on_mounted_cb refocus guard): expected <= 64 clones when mounting 32 selected items with no pending refocus, got {mount_clones}"
            ));
        }
    }

    {
        fn app() -> Element {
            rsx! {
                DndProvider::<CloneCountedKey> {
                    DragSimProbe::<CloneCountedKey> {}
                    DragOverlay::<CloneCountedKey> {
                        settle: SettleConfig::default(),
                        render_snapshot: move |snap: DragSnapshot<CloneCountedKey>| rsx! {
                            span { "{snap.payload.id}" }
                        },
                    }
                }
            }
        }

        let clones = Rc::new(Cell::new(0usize));
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<CloneCountedKey>();
        sim.pick_up(dom.vdom(), CloneCountedKey::new(7, clones.clone()));
        flush(&mut dom);

        clones.set(0);
        for step in 1..=20usize {
            sim.move_to(dom.vdom(), Point::new(step as f64 * 10.0, 25.0));
            dom.rerender();
        }
        let move_clones = clones.get();
        sim.cancel(dom.vdom());

        if move_clones > 25 {
            failures.push(format!(
                "Subtest D (DragOverlay snapshot clones): expected <= 25 clones across 20 pointer moves, got {move_clones}"
            ));
        }
    }

    {
        let keep_inside_ctx = ModifierCtx::new()
            .with_container(Rect::new(0.0, 0.0, 100.0, 100.0))
            .with_element(Rect::new(0.0, 0.0, -50.0, -50.0));
        let clamped_inside =
            DragModifier::KeepInside.apply(Point::new(120.0, 120.0), &keep_inside_ctx);
        if clamped_inside != Point::new(100.0, 100.0) {
            failures.push(format!(
                "Subtest E (KeepInside negative element dims): expected (100.0, 100.0), got {clamped_inside:?}"
            ));
        }

        let keep_window_ctx = ModifierCtx::new()
            .with_viewport(Size::new(100.0, 100.0))
            .with_element(Rect::new(0.0, 0.0, -50.0, -50.0));
        let clamped_window =
            DragModifier::KeepInsideWindow.apply(Point::new(120.0, 120.0), &keep_window_ctx);
        if clamped_window != Point::new(100.0, 100.0) {
            failures.push(format!(
                "Subtest E (KeepInsideWindow negative element dims): expected (100.0, 100.0), got {clamped_window:?}"
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "Wave 7 reactivity/perf/modifier failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
