//! The `dioxus_dnd::test` drivers: `DragSim` labels, auto-layout, keyboard
//! traversal and world drags, and unmounted-zone warnings.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use dioxus::prelude::*;
use dioxus_dnd::core::{GlobalDrop, GlobalPoint, ScaleFactor};
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

// --- DragSim lights up data-dragging on mounted sources -------------------

#[test]
fn drag_sim_lights_up_data_dragging_on_mounted_sources() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                Draggable::<u32> {
                    payload: 7u32,
                    "data-test-id": "source-7",
                    "item-7"
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<u32>();

    sim.pick_up(dom.vdom(), 7u32);
    dom.rerender();
    let html_ptr = dioxus_ssr::render(dom.vdom());
    let tag_ptr = opening_tag_for(&html_ptr, r#"data-test-id="source-7""#);
    assert!(
        tag_ptr.contains(r#"data-dragging="true""#),
        "DragSim::pick_up must light up data-dragging=\"true\" on matching mounted source: {tag_ptr}"
    );

    sim.cancel(dom.vdom());
    dom.rerender();

    sim.pick_up_keyboard(dom.vdom(), 7u32, None);
    dom.rerender();
    let html_kb = dioxus_ssr::render(dom.vdom());
    let tag_kb = opening_tag_for(&html_kb, r#"data-test-id="source-7""#);
    assert!(
        tag_kb.contains(r#"data-dragging="true""#),
        "DragSim::pick_up_keyboard must light up data-dragging=\"true\" on matching mounted source: {tag_kb}"
    );
}

// --- warn_if_unmounted fires in DragSim and DndWorld::drop_at_global ------

struct RegistryWarnCounter {
    count: Arc<AtomicUsize>,
}

impl tracing::Subscriber for RegistryWarnCounter {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::WARN
    }

    fn max_level_hint(&self) -> Option<tracing::metadata::LevelFilter> {
        Some(tracing::metadata::LevelFilter::WARN)
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let meta = event.metadata();
        if *meta.level() == tracing::Level::WARN && meta.target() == "dioxus_dnd::registry" {
            self.count.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

#[test]
fn warn_if_unmounted_fires_in_drag_sim_and_world_drop_at_global() {
    let sim_warns = Arc::new(AtomicUsize::new(0));
    let subscriber_a = RegistryWarnCounter {
        count: sim_warns.clone(),
    };
    tracing::subscriber::with_default(subscriber_a, || {
        fn unplaced_app() -> Element {
            rsx! {
                DndProvider::<u32> {
                    DragSimProbe::<u32> {}
                    DropZone::<u32> {
                        id: ZoneId::new(1),
                        on_drop: move |_| {},
                        "unplaced"
                    }
                }
            }
        }

        let mut dom = TestDom::new(unplaced_app);
        dom.rebuild_in_place();
        let mut sim = drag_sim::<u32>();

        sim.pick_up(dom.vdom(), 1u32);
        assert_eq!(sim.release(dom.vdom()), None);
        assert_eq!(
            sim_warns.load(Ordering::Relaxed),
            1,
            "DragSim release against unmounted/unplaced DropZone must warn once"
        );

        sim.pick_up(dom.vdom(), 2u32);
        assert_eq!(sim.release(dom.vdom()), None);
        assert_eq!(
            sim_warns.load(Ordering::Relaxed),
            1,
            "warn_if_unmounted must stay one-shot across subsequent releases"
        );
    });

    let world_warns = Arc::new(AtomicUsize::new(0));
    let subscriber_b = RegistryWarnCounter {
        count: world_warns.clone(),
    };
    tracing::subscriber::with_default(subscriber_b, || {
        #[derive(Clone, Props)]
        struct WindowAProps {
            world_slot: Rc<Cell<Option<DndWorld<u32>>>>,
        }
        impl PartialEq for WindowAProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.world_slot, &other.world_slot)
            }
        }

        fn window_a(props: WindowAProps) -> Element {
            let world = use_dnd_world::<u32>();
            props.world_slot.set(Some(world));
            rsx! {
                DndProvider::<u32> {
                    div { "origin" }
                }
            }
        }

        fn window_b() -> Element {
            rsx! {
                DndProvider::<u32> {
                    DropZone::<u32> {
                        id: ZoneId::new(2),
                        on_drop: move |_| {},
                        "unplaced-foreign"
                    }
                }
            }
        }

        let world_slot = Rc::new(Cell::new(None));
        let mut dom_a = TestDom::new_with_props(
            window_a,
            WindowAProps {
                world_slot: world_slot.clone(),
            },
        );
        dom_a.rebuild_in_place();
        let world = world_slot.get().expect("world created");

        let mut dom_b = TestDom::from(world.vdom(window_b));
        dom_b.rebuild_in_place();

        dom_a.in_runtime(|| {
            let windows = world.windows();
            let (rec_a, rec_b) = (windows[0], windows[1]);
            rec_a.geometry.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(400.0, 400.0),
                ScaleFactor::ONE,
            );
            rec_b.geometry.set(
                GlobalPoint::new(500.0, 0.0),
                Size::new(400.0, 400.0),
                ScaleFactor::ONE,
            );

            world.start_from(rec_a.key, DragStart::new(1u32, Point::new(10.0, 10.0)));
            assert_eq!(
                world.drop_at_global(GlobalPoint::new(550.0, 50.0)),
                GlobalDrop::Missed
            );
        });
        assert_eq!(
            world_warns.load(Ordering::Relaxed),
            1,
            "DndWorld::drop_at_global over unmounted/unplaced foreign DropZone must warn once"
        );
    });
}

// --- SortableCollection `item_label` prop -----------------------------------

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

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let _card1 = sim.place_by_label(dom.vdom(), "Card 1", Rect::new(0.0, 0.0, 200.0, 40.0));
    let card2 = sim.place_by_label(dom.vdom(), "Card 2", Rect::new(0.0, 40.0, 200.0, 40.0));

    sim.pick_up(dom.vdom(), SortablePayload::new(BOARD_GROUP, 1, 0));
    sim.move_to(dom.vdom(), Point::new(100.0, 75.0));
    assert_eq!(sim.release(dom.vdom()), Some(card2));
    flush(&mut dom);

    let html = dioxus_ssr::render(dom.vdom());
    let pos2 = html.find("Item-2").expect("Item-2 rendered");
    let pos1 = html.find("Item-1").expect("Item-1 rendered");
    assert!(pos2 < pos1, "expected [2, 1] after reorder: {html}");
}

// --- DragSim keyboard effect, refocus, RTL, DndWorld, SortableGroup ---------

#[test]
fn drag_sim_keyboard_effect_refocus_rtl_world_and_sortable_group() {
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
        let mut dom = TestDom::new_with_props(
            copy_app,
            CopyProps {
                outcomes: outcomes.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<u32>();
        let copy_zone = sim.place_by_label(dom.vdom(), "CopyBin", Rect::new(0.0, 0.0, 160.0, 40.0));

        sim.pick_up_keyboard_as(dom.vdom(), 77, None, DropEffect::Copy, Some("Doc"));
        assert!(sim.announcement(dom.vdom()).contains("Doc"));
        assert_eq!(sim.key_next(dom.vdom()), Some(copy_zone));
        assert_eq!(sim.drop_keyboard(dom.vdom()), Some(copy_zone));
        flush(&mut dom);

        let recorded = outcomes.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].payload, 77);
        assert_eq!(recorded[0].effect, DropEffect::Copy);
        assert_eq!(recorded[0].mode, DragMode::Keyboard);

        assert!(
            sim.claim_refocus(dom.vdom(), &77),
            "first claim_refocus after keyboard drop must return true"
        );
        assert!(
            !sim.claim_refocus(dom.vdom(), &77),
            "second claim_refocus must return false once consumed"
        );
    }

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

        let mut dom = TestDom::new(rtl_app);
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<u32>();
        let left = sim.place_by_label(dom.vdom(), "Left", Rect::new(0.0, 0.0, 120.0, 40.0));
        let right = sim.place_by_label(dom.vdom(), "Right", Rect::new(200.0, 0.0, 120.0, 40.0));

        sim.pick_up_keyboard(dom.vdom(), 1, None);
        assert_eq!(sim.key_next(dom.vdom()), Some(right));
        assert_eq!(sim.key_next(dom.vdom()), Some(left));
        sim.cancel_keyboard(dom.vdom());
    }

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
        let mut dom = TestDom::new_with_props(
            world_app,
            WorldKbProps {
                outcomes: outcomes.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<u32>();
        let target =
            sim.place_by_label(dom.vdom(), "WorldTarget", Rect::new(0.0, 0.0, 160.0, 40.0));

        sim.pick_up_keyboard(dom.vdom(), 55, None);
        assert_eq!(sim.key_next(dom.vdom()), Some(target));
        assert_eq!(sim.drop_keyboard(dom.vdom()), Some(target));
        flush(&mut dom);

        assert_eq!(sim.completions(dom.vdom()), vec![DragCompletion::Dropped]);
        let recorded = outcomes.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].payload, 55);
        assert_eq!(recorded[0].to, target);
    }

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
        let mut dom = TestDom::new_with_props(
            sortable_kb_app,
            SortKbProps {
                order_mirror: order_mirror.clone(),
            },
        );
        dom.rebuild_in_place();
        flush(&mut dom);

        let mut sim = drag_sim::<SortablePayload<u32>>();
        let group_zone =
            sim.place_by_label(dom.vdom(), "KbGroup", Rect::new(0.0, 0.0, 200.0, 120.0));
        let _row1 = sim.place_by_label(dom.vdom(), "Row 1", Rect::new(0.0, 0.0, 200.0, 40.0));
        let row2 = sim.place_by_label(dom.vdom(), "Row 2", Rect::new(0.0, 40.0, 200.0, 40.0));
        let _row3 = sim.place_by_label(dom.vdom(), "Row 3", Rect::new(0.0, 80.0, 200.0, 40.0));

        sim.pick_up_keyboard(
            dom.vdom(),
            SortablePayload::new(KB_GROUP, 1, 0),
            Some(group_zone),
        );
        assert_eq!(sim.key_next(dom.vdom()), Some(group_zone));
        assert_eq!(sim.key_next(dom.vdom()), Some(row2));
        assert_eq!(sim.drop_keyboard(dom.vdom()), Some(row2));
        flush(&mut dom);

        assert_eq!(*order_mirror.borrow(), vec![2, 1, 3]);
        assert_eq!(sim.completions(dom.vdom()), vec![DragCompletion::Dropped]);
    }
}

// --- `DragSim` label/auto-layout + keyboard traversal -----------------------

#[derive(Debug, Clone, PartialEq)]
struct KbTask(u32);

#[test]
fn drag_sim_auto_layout_vertical_and_keyboard_traversal_over_nested_zones() {
    #[derive(Clone, Props)]
    struct KbProps {
        outcomes: Rc<RefCell<Vec<DropOutcome<KbTask>>>>,
    }
    impl PartialEq for KbProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.outcomes, &other.outcomes)
        }
    }

    fn app(props: KbProps) -> Element {
        use_context_provider(|| DndStrings {
            picked_up: Rc::new(|name| format!("Picked:{name}")),
            over: Rc::new(|name| format!("Over:{name}")),
            over_inside: Rc::new(|name, parent| format!("Over:{name}@{parent}")),
            dropped_in: Rc::new(|name| format!("Dropped:{name}")),
            item: Rc::new(|| "task".to_string()),
            ..DndStrings::default()
        });
        let out_backlog = props.outcomes.clone();
        let out_sprint = props.outcomes.clone();
        let out_in_progress = props.outcomes.clone();
        let out_review = props.outcomes.clone();

        rsx! {
            DndProvider::<KbTask> {
                LiveRegion::<KbTask> {}
                DragSimProbe::<KbTask> {}
                DropZone::<KbTask> {
                    label: "Backlog",
                    on_drop: move |o: DropOutcome<KbTask>| out_backlog.borrow_mut().push(o),
                    "Backlog"
                }
                DropZone::<KbTask> {
                    label: "Sprint",
                    on_drop: move |o: DropOutcome<KbTask>| out_sprint.borrow_mut().push(o),
                    DropZone::<KbTask> {
                        label: "In Progress",
                        on_drop: move |o: DropOutcome<KbTask>| out_in_progress.borrow_mut().push(o),
                        "In Progress"
                    }
                    DropZone::<KbTask> {
                        label: "Review",
                        on_drop: move |o: DropOutcome<KbTask>| out_review.borrow_mut().push(o),
                        "Review"
                    }
                }
            }
        }
    }

    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let mut dom = TestDom::new_with_props(
        app,
        KbProps {
            outcomes: outcomes.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let mut sim = drag_sim::<KbTask>();
    let layout = sim.auto_layout_vertical(dom.vdom(), Size::new(220.0, 44.0), 8.0);
    assert_eq!(layout.len(), 4);
    assert!(layout.iter().all(|(id, _)| id.is_auto()));
    assert_eq!(layout[0].1, Rect::new(0.0, 0.0, 220.0, 44.0));
    assert_eq!(layout[1].1, Rect::new(0.0, 52.0, 220.0, 44.0));
    assert_eq!(layout[2].1, Rect::new(0.0, 104.0, 220.0, 44.0));
    assert_eq!(layout[3].1, Rect::new(0.0, 156.0, 220.0, 44.0));

    let backlog = sim
        .zone_by_label(dom.vdom(), "Backlog")
        .expect("Backlog zone");
    let sprint = sim
        .zone_by_label(dom.vdom(), "Sprint")
        .expect("Sprint zone");
    let in_progress = sim
        .zone_by_label(dom.vdom(), "In Progress")
        .expect("In Progress zone");
    let review = sim
        .zone_by_label(dom.vdom(), "Review")
        .expect("Review zone");

    sim.pick_up_keyboard(dom.vdom(), KbTask(99), Some(backlog));
    assert!(sim.dragging(dom.vdom()));
    assert_eq!(sim.announcement(dom.vdom()), "Picked:task");

    assert_eq!(sim.key_next(dom.vdom()), Some(backlog));
    assert_eq!(sim.announcement(dom.vdom()), "Over:Backlog");

    assert_eq!(sim.key_next(dom.vdom()), Some(sprint));
    assert_eq!(sim.announcement(dom.vdom()), "Over:Sprint");

    assert_eq!(sim.key_descend(dom.vdom()), Some(in_progress));
    assert_eq!(sim.announcement(dom.vdom()), "Over:In Progress@Sprint");

    assert_eq!(sim.key_next(dom.vdom()), Some(review));
    assert_eq!(sim.announcement(dom.vdom()), "Over:Review@Sprint");

    assert_eq!(sim.key_ascend(dom.vdom()), Some(sprint));
    assert_eq!(sim.announcement(dom.vdom()), "Over:Sprint");

    assert_eq!(sim.key_descend(dom.vdom()), Some(in_progress));
    assert_eq!(sim.key_next(dom.vdom()), Some(review));
    assert_eq!(sim.drop_keyboard(dom.vdom()), Some(review));
    flush(&mut dom);

    assert!(!sim.dragging(dom.vdom()));
    assert_eq!(sim.announcement(dom.vdom()), "Dropped:Review");
    assert_eq!(sim.completions(dom.vdom()), vec![DragCompletion::Dropped]);

    let html = dioxus_ssr::render(dom.vdom());
    assert!(
        html.contains("Dropped:Review"),
        "LiveRegion must reflect DndStrings drop announcement: {html}"
    );

    let recorded = outcomes.borrow();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].payload, KbTask(99));
    assert_eq!(recorded[0].source, Some(backlog));
    assert_eq!(recorded[0].to, review);
    assert_eq!(recorded[0].mode, DragMode::Keyboard);
}

#[test]
fn a_drop_carries_the_drag_id_its_accepts_filter_saw() {
    thread_local! {
        static SEEN: RefCell<Vec<Option<DragId>>> = const { RefCell::new(Vec::new()) };
    }

    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZoneId::new(1),
                    accepts: move |q: DropQuery<u32>| {
                        SEEN.with_borrow_mut(|seen| seen.push(q.drag_id));
                        true
                    },
                    on_drop: move |o: DropOutcome<u32>| SEEN.with_borrow_mut(|seen| seen.push(o.drag_id)),
                    "zone"
                }
            }
        }
    }

    let mut dom = TestDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<u32>();
    sim.place(
        dom.vdom(),
        ZoneId::new(1),
        Rect::new(0.0, 0.0, 100.0, 100.0),
    );
    sim.pick_up(dom.vdom(), 7);
    sim.move_to(dom.vdom(), Point::new(50.0, 50.0));
    assert_eq!(sim.release(dom.vdom()), Some(ZoneId::new(1)));

    let seen = SEEN.with_borrow(Clone::clone);
    let dropped = seen.last().copied().flatten();
    assert!(dropped.is_some(), "the drop carries an id: {seen:?}");
    assert!(seen.iter().all(|id| *id == dropped), "{seen:?}");
}
