//! Runtime tests: exercise the store/signal-backed state machines inside a
//! headless `VirtualDom`, and assert rendered accessibility attributes via
//! SSR. Assertions live inside test components - panics propagate through
//! `rebuild_in_place`, failing the test.

use dioxus::core::ElementId;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, simulate_drag, DragSimProbe};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};

type Shared<T> = Arc<Mutex<T>>;

/// Build a one-shot headless app and return its SSR output.
fn run(app: fn() -> Element) -> String {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

// --- DndContext state machine ------------------------------------------

thread_local! {
    static FROM_PARTS_STATE: RefCell<Option<Store<DragState<u8>>>> = const { RefCell::new(None) };
    static FROM_PARTS_CONTEXTS: RefCell<Option<(DndContext<u8>, DndContext<u8>)>> =
        const { RefCell::new(None) };
}

fn from_parts_app() -> Element {
    let state = use_store(DragState::<u8>::default);
    let announcement = use_signal(String::new);
    let first = use_hook(|| DndContext::from_parts(state, announcement));
    let second = use_hook(|| DndContext::from_parts(state, announcement));
    use_hook(move || {
        FROM_PARTS_STATE.with_borrow_mut(|slot| *slot = Some(state));
        FROM_PARTS_CONTEXTS.with_borrow_mut(|slot| *slot = Some((first, second)));
    });
    rsx! {}
}

#[test]
fn from_parts_preserves_shared_store_behavior() {
    let mut dom = VirtualDom::new(from_parts_app);
    dom.rebuild_in_place();

    dom.in_runtime(|| {
        let mut state = FROM_PARTS_STATE.with_borrow(|slot| slot.expect("state mounted"));
        let (mut first, mut second) =
            FROM_PARTS_CONTEXTS.with_borrow(|slot| slot.expect("contexts mounted"));

        assert!(first == second, "legacy wrappers share handle identity");
        let mut next = DragState::default();
        next.payload = Some(7);
        next.effect = DropEffect::Copy;
        state.set(next);
        assert!(first.dragging());
        assert!(second.dragging());
        assert_eq!(first.payload(), Some(7));

        second.cancel();
        assert!(!first.dragging());
        assert_eq!(state.read().payload, None);

        first.start(
            9,
            Some(ZoneId::new(4)),
            Point::new(2.0, 3.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        assert!(second.dragging(), "the sibling wrapper observes the start");
        second.cancel();
        assert!(
            !first.dragging(),
            "the sibling wrapper can cancel shared state"
        );

        let destination = Rect::new(10.0, 20.0, 30.0, 40.0);
        let mut settling = DragState::default();
        settling.payload = Some(11);
        settling.settle = Some(destination);
        state.set(settling);
        assert!(!first.dragging());
        assert_eq!(second.settling(), Some(destination));
        first.finish_settle();
        assert_eq!(state.read().payload, None);
    });
}

#[test]
fn dnd_context_lifecycle() {
    fn app() -> Element {
        let mut dnd = use_dnd_provider::<String>();
        assert!(!dnd.dragging());

        dnd.start(
            "cargo".to_string(),
            Some(ZoneId::new(7)),
            Point::new(3.0, 4.0),
            Point::new(1.0, 1.0),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        assert!(dnd.dragging());
        assert_eq!(dnd.payload().as_deref(), Some("cargo"));
        assert_eq!(dnd.source(), Some(ZoneId::new(7)));
        assert_eq!(dnd.pointer(), Point::new(3.0, 4.0));
        assert_eq!(dnd.grab(), Point::new(1.0, 1.0));
        assert_eq!(dnd.mode(), DragMode::Pointer(PointerKind::Mouse));

        // An exact (0,0) is accepted when it continues the previous sample:
        // a real approach to the viewport corner tracks exactly...
        dnd.update_pointer(Point::new(0.0, 0.0));
        assert_eq!(dnd.pointer(), Point::new(0.0, 0.0));
        // ...while the same value arriving as a jump from across the
        // viewport is the synthetic-event artifact some webviews emit, and
        // is dropped so the overlay never flashes to the corner.
        dnd.update_pointer(Point::new(400.0, 300.0));
        dnd.update_pointer(Point::new(0.0, 0.0));
        assert_eq!(dnd.pointer(), Point::new(400.0, 300.0));
        dnd.update_pointer(Point::new(9.0, 9.0));
        assert_eq!(dnd.pointer(), Point::new(9.0, 9.0));

        // leave() only clears the hover if that zone is still hovered.
        dnd.enter(ZoneId::new(1));
        dnd.enter(ZoneId::new(2)); // moved to an adjacent zone…
        dnd.leave(ZoneId::new(1)); // …then the stale leave for zone 1 arrives
        assert_eq!(dnd.over(), Some(ZoneId::new(2)));
        dnd.leave(ZoneId::new(2));
        assert_eq!(dnd.over(), None);

        // take() hands back payload+source and resets everything.
        dnd.enter(ZoneId::new(2));
        let (payload, source) = dnd.take().expect("payload present");
        assert_eq!(payload, "cargo");
        assert_eq!(source, Some(ZoneId::new(7)));
        assert!(!dnd.dragging());
        assert_eq!(dnd.over(), None);
        assert!(dnd.take().is_none(), "second take yields nothing");

        // cancel() from mid-drag also resets.
        dnd.start(
            "x".into(),
            None,
            Point::default(),
            Point::default(),
            DropEffect::Copy,
            DragMode::Keyboard,
        );
        dnd.cancel();
        assert!(!dnd.dragging());

        // announcements flow through their own channel
        dnd.announce("hello");
        assert_eq!(dnd.announcement(), "hello");

        rsx! { div {} }
    }
    run(app);
}

// --- ZoneRegistry --------------------------------------------------------

#[test]
fn registry_register_replace_unregister_and_labels() {
    fn app() -> Element {
        use_dnd_provider::<u32>();
        let mut reg = use_zone_registry::<u32>();

        let record = |id: u32, label: &str| {
            let mut record = ZoneRecord::<u32>::new(ZoneId::new(id), Callback::new(|_| {}));
            record.label = Some(label.to_string());
            record
        };

        let first_registration = reg.register(record(1, "one"));
        reg.register(record(2, "two"));
        assert_eq!(
            reg.get(ZoneId::new(1)).unwrap().label.as_deref(),
            Some("one")
        );

        reg.set_rect_if_present(first_registration, Rect::new(0.0, 0.0, 100.0, 40.0));
        assert_eq!(
            reg.cached_rect(ZoneId::new(1)),
            Some(Rect::new(0.0, 0.0, 100.0, 40.0))
        );

        // re-registering the same id replaces, not duplicates
        let replacement = reg.register(record(1, "uno"));
        assert_eq!(
            reg.acceptable_query(&DropQuery::new(0))
                .iter()
                .map(|zone| zone.id)
                .collect::<Vec<_>>(),
            vec![ZoneId::new(1), ZoneId::new(2)],
            "same-id replacement retains its registry slot"
        );
        assert_eq!(
            reg.get(ZoneId::new(1)).unwrap().label.as_deref(),
            Some("uno")
        );

        // A measurement captured by the first registration cannot land in
        // its same-id replacement. The current generation still can.
        reg.set_rect_if_present(first_registration, Rect::new(0.0, 0.0, 999.0, 999.0));
        assert_eq!(reg.cached_rect(ZoneId::new(1)), None);
        reg.set_rect_if_present(replacement, Rect::new(5.0, 6.0, 70.0, 30.0));
        assert_eq!(
            reg.cached_rect(ZoneId::new(1)),
            Some(Rect::new(5.0, 6.0, 70.0, 30.0))
        );

        // sync_label updates in place, and is a no-op for unknown ids
        reg.sync_label(ZoneId::new(2), Some("zwei".into()));
        assert_eq!(
            reg.get(ZoneId::new(2)).unwrap().label.as_deref(),
            Some("zwei")
        );
        reg.sync_label(ZoneId::new(99), Some("ghost".into()));
        assert!(reg.get(ZoneId::new(99)).is_none());

        reg.unregister(ZoneId::new(1));
        assert!(reg.get(ZoneId::new(1)).is_none());
        assert_eq!(reg.acceptable_query(&DropQuery::new(0)).len(), 1);
        reg.set_rect_if_present(replacement, Rect::new(1.0, 2.0, 3.0, 4.0));
        assert!(
            reg.get(ZoneId::new(1)).is_none(),
            "a stale write must not resurrect"
        );

        rsx! { div {} }
    }
    run(app);
}

#[test]
fn registry_spatial_step_accepts_and_hit_test() {
    fn app() -> Element {
        use_dnd_provider::<u32>();
        let mut reg = use_zone_registry::<u32>();

        let record = |id: u32, rect: Option<Rect>, accepts: Option<Callback<u32, bool>>| {
            let mut record = ZoneRecord::<u32>::new(ZoneId::new(id), Callback::new(|_| {}));
            record.accepts = accepts;
            record.rect = rect;
            record
        };

        // Registered in one order, laid out in another:
        //   A(id 1) at y=100        (visually last)
        //   B(id 2) at y=0, x=50    (visually second)
        //   C(id 3) at y=0, x=0     (visually first)
        reg.register(record(1, Some(Rect::new(0.0, 100.0, 40.0, 40.0)), None));
        reg.register(record(2, Some(Rect::new(50.0, 0.0, 40.0, 40.0)), None));
        reg.register(record(3, Some(Rect::new(0.0, 0.0, 40.0, 40.0)), None));

        // step_zone follows visual order: C → B → A → wraps to C
        assert_eq!(
            reg.step_zone_query(None, &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(3))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(3)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(2))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(2)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(1))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(1)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(3))
        );
        // and backwards
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(3)), &DropQuery::new(0), Step::Prev),
            Some(ZoneId::new(1))
        );

        // acceptance filtering removes zones from the cycle
        reg.register(record(4, None, Some(Callback::new(|v: u32| v >= 10))));
        assert_eq!(
            reg.acceptable_query(&DropQuery::new(5)).len(),
            3,
            "zone 4 rejects small payloads"
        );
        assert_eq!(reg.acceptable_query(&DropQuery::new(10)).len(), 4);

        // hit_test: point inside C only
        assert_eq!(reg.hit_test(Point::new(10.0, 10.0)), Some(ZoneId::new(3)));
        // overlapping zones: the later registry record wins
        reg.register(record(5, Some(Rect::new(0.0, 0.0, 40.0, 40.0)), None));
        assert_eq!(reg.hit_test(Point::new(10.0, 10.0)), Some(ZoneId::new(5)));
        // outside everything
        assert_eq!(reg.hit_test(Point::new(500.0, 500.0)), None);

        // hit_test_closest is acceptance-aware: a rejecting zone (id 6) on top
        // of the point is skipped in favor of the accepting zone under it.
        reg.register(record(
            6,
            Some(Rect::new(0.0, 0.0, 40.0, 40.0)),
            Some(Callback::new(|v: u32| v >= 10)),
        ));
        // Topmost by geometry is the rejecting zone 6...
        assert_eq!(reg.hit_test(Point::new(10.0, 10.0)), Some(ZoneId::new(6)));
        // ...but a small payload falls through to accepting zone 5 beneath it.
        assert_eq!(
            reg.resolve(&DropQuery::new(5), Point::new(10.0, 10.0), None, 48.0)
                .map(|(zone, _)| zone),
            Some(ZoneId::new(5))
        );
        // A large payload is accepted by zone 6 directly.
        assert_eq!(
            reg.resolve(&DropQuery::new(10), Point::new(10.0, 10.0), None, 48.0)
                .map(|(zone, _)| zone),
            Some(ZoneId::new(6))
        );
        // Gutter drop just above zone 1 (outside every rect): the nearest
        // acceptable zone within max_distance wins.
        assert_eq!(
            reg.resolve(&DropQuery::new(5), Point::new(20.0, 95.0), None, 48.0)
                .map(|(zone, _)| zone),
            Some(ZoneId::new(1))
        );
        // The snap measures to the rect, not its center: a large zone whose
        // center sits 500px away still catches a release 10px from its edge.
        reg.register(record(
            7,
            Some(Rect::new(200.0, 200.0, 1000.0, 600.0)),
            None,
        ));
        assert_eq!(
            reg.resolve(&DropQuery::new(5), Point::new(190.0, 500.0), None, 48.0)
                .map(|(zone, _)| zone),
            Some(ZoneId::new(7))
        );

        rsx! { div {} }
    }
    run(app);
}

/// A near-miss evaluates each acceptance predicate once and gives
/// equal-distance ties to the later record in registry order (matching the
/// overlap contract).
#[test]
fn registry_resolve_miss_evaluates_once_and_breaks_ties_to_later_record() {
    fn app() -> Element {
        use std::cell::Cell;
        use std::rc::Rc;

        use_dnd_provider::<u32>();
        let mut reg = use_zone_registry::<u32>();
        let calls = Rc::new(Cell::new(0));
        let record = |id: u32, x: f64, calls: Rc<Cell<usize>>| {
            let mut record = ZoneRecord::<u32>::new(ZoneId::new(id), Callback::new(|_| {}));
            record.label = Some(format!("zone-{id}"));
            record.accepts = Some(Callback::new(move |_: u32| {
                calls.set(calls.get() + 1);
                true
            }));
            record.rect = Some(Rect::new(x, 0.0, 40.0, 40.0));
            record
        };
        reg.register(record(81, 0.0, calls.clone()));
        reg.register(record(82, 60.0, calls.clone()));

        // Ten pixels from both rect edges: equal-distance ties go to the later record.
        assert_eq!(
            reg.resolve(&DropQuery::new(7), Point::new(50.0, 20.0), None, 20.0)
                .map(|(zone, _)| zone),
            Some(ZoneId::new(82))
        );
        assert_eq!(calls.get(), 2, "each accepts callback runs exactly once");

        rsx! { div {} }
    }
    run(app);
}

/// Fractional layout tops within one CSS pixel are one visual row, so their
/// x positions decide reading order instead of sub-pixel y jitter.
#[test]
fn registry_spatial_rows_tolerate_subpixel_jitter() {
    fn app() -> Element {
        use_dnd_provider::<u32>();
        let mut reg = use_zone_registry::<u32>();
        let record = |id: u32, x: f64, y: f64| {
            let mut record = ZoneRecord::<u32>::new(ZoneId::new(id), Callback::new(|_| {}));
            record.rect = Some(Rect::new(x, y, 40.0, 40.0));
            record
        };

        // Raw (y, x) sorting would visit 2 before 1 and 3 before 4.
        reg.register(record(1, 0.0, 0.3));
        reg.register(record(2, 50.0, 0.0));
        reg.register(record(3, 50.0, 50.0));
        reg.register(record(4, 0.0, 50.3));

        assert_eq!(
            reg.step_zone_query(None, &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(1))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(1)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(2))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(2)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(4))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(4)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(3))
        );

        reg.set_direction(Direction::Rtl);
        assert_eq!(
            reg.step_zone_query(None, &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(2))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(2)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(1))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(1)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(3))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(3)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(4))
        );

        rsx! { div {} }
    }
    run(app);
}

// --- Selection (multiselect) ---------------------------------------------

thread_local! {
    static EXTERNAL_SELECTION: RefCell<Option<Selection<u32>>> = const { RefCell::new(None) };
}

#[test]
fn selection_click_semantics() {
    fn app() -> Element {
        let mut sel = use_selection::<u32>();
        assert!(sel.is_empty());

        // plain click: exclusive select
        sel.click(1, Modifiers::empty());
        sel.click(2, Modifiers::empty());
        assert_eq!(sel.items(), vec![2]);

        // ctrl/cmd click: toggle in and out
        sel.click(3, Modifiers::CONTROL);
        assert_eq!(sel.items(), vec![2, 3]);
        sel.click(2, Modifiers::META);
        assert_eq!(sel.items(), vec![3]);

        assert!(sel.is_selected(&3));
        assert_eq!(sel.len(), 1);
        sel.clear();
        assert!(sel.is_empty());

        let ordered = [1, 2, 3, 4, 5];
        sel.select_only(2);
        sel.click_in_order(5, Modifiers::SHIFT, &ordered);
        assert_eq!(sel.items(), vec![2, 3, 4, 5]);
        assert_eq!(
            sel.keyboard_range(&ordered, 4, -2, KeyboardSelection::Extend),
            Some(2)
        );
        assert_eq!(sel.items(), vec![2, 3]);

        sel.clear();
        assert_eq!(
            sel.keyboard_range(&ordered, 1, 2, KeyboardSelection::Extend),
            Some(3)
        );
        assert_eq!(sel.items(), vec![2, 3, 4]);

        assert_eq!(
            sel.keyboard_range(&ordered, 1, isize::MAX, KeyboardSelection::Move),
            Some(4)
        );
        assert_eq!(
            sel.keyboard_range(&ordered, 3, isize::MIN, KeyboardSelection::Move),
            Some(0)
        );

        rsx! { div {} }
    }
    run(app);
}

#[test]
fn selection_hook_from_signal_retains_its_range_anchor_across_renders() {
    fn app() -> Element {
        let items = use_signal(Vec::<u32>::new);
        let selection = use_selection_from_signal(items);
        EXTERNAL_SELECTION.with_borrow_mut(|slot| *slot = Some(selection));
        let count = selection.len();
        rsx! { span { "{count}" } }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dom.in_runtime(|| {
        let mut selection = EXTERNAL_SELECTION.with_borrow(|slot| slot.unwrap());
        selection.select_only(2);
        selection.toggle(2);
        assert!(selection.is_empty());
    });
    rerender(&mut dom);

    dom.in_runtime(|| {
        let mut selection = EXTERNAL_SELECTION.with_borrow(|slot| slot.unwrap());
        selection.click_in_order(5, Modifiers::SHIFT, &[1, 2, 3, 4, 5]);
        assert_eq!(selection.items(), vec![2, 3, 4, 5]);
    });
}

// --- Rendered accessibility attributes -----------------------------------

#[test]
fn draggable_renders_a11y_attributes() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u8> {
                LiveRegion::<u8> {}
                Draggable::<u8> { payload: 1, label: "thing", "grab me" }
                DropZone::<u8> { label: "bin", on_drop: move |_| {}, "drop here" }
            }
        }
    }
    let html = run(app);
    assert!(html.contains("tabindex=0"), "not focusable: {html}");
    assert!(html.contains(r#"role="button""#), "role missing: {html}");
    assert!(
        !html.contains("draggable=true"),
        "in-app drags should not opt into native HTML drag: {html}"
    );
    assert!(
        html.contains("touch-action: pan-y"),
        "pointer drag style missing (Auto default is pan-y): {html}"
    );
    assert!(
        html.contains("aria-roledescription"),
        "roledescription missing: {html}"
    );
    assert!(
        html.contains(r#"aria-live="polite""#),
        "live region missing: {html}"
    );
}

#[test]
fn disabled_draggable_leaves_tab_order() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u8> {
                Draggable::<u8> { payload: 1, disabled: true, "frozen" }
            }
        }
    }
    let html = run(app);
    assert!(
        html.contains("tabindex=-1"),
        "should leave tab order: {html}"
    );
}

#[test]
fn reorder_buttons_render_labels_and_edge_disabling() {
    fn app() -> Element {
        rsx! {
            ReorderButtons { index: 0, total: 3, label: "Alpha", on_sort: move |_| {} }
        }
    }
    let html = run(app);
    assert!(
        html.contains(r#"aria-label="Move Alpha up""#),
        "up label: {html}"
    );
    assert!(
        html.contains(r#"aria-label="Move Alpha down""#),
        "down label: {html}"
    );
    // index 0: up disabled, down enabled
    assert!(html.contains("disabled"), "edge disabling missing: {html}");
}

#[test]
fn sortable_does_not_render_native_draggable_attrs() {
    fn app() -> Element {
        rsx! {
            SortableList {
                len: 1,
                on_sort: move |_| {},
                render: move |_| rsx! { "row" },
            }
        }
    }
    let html = run(app);
    assert!(
        !html.contains("draggable=true") && !html.contains("draggable=false"),
        "sortable should not render native drag attrs: {html}"
    );
}

thread_local! {
    static STABLE_SORTABLE_REGISTRY: RefCell<Option<ZoneRegistry<SortablePayload<u32>>>> =
        const { RefCell::new(None) };
    static STABLE_SORTABLE_EVENTS: RefCell<Vec<ReorderEvent<u32>>> = const { RefCell::new(Vec::new()) };
}

fn stable_sortable_app() -> Element {
    let record = move |event: ReorderEvent<u32>| {
        STABLE_SORTABLE_EVENTS.with_borrow_mut(|events| events.push(event));
    };
    rsx! {
        SortableProvider::<u32> {
            DragSimProbe::<SortablePayload<u32>> {}
            SortableGroup::<u32> {
                id: SortableGroupId::new(40),
                on_reorder: record,
                SortableItem::<u32> { id: 1, position: 0, "one" }
                SortableItem::<u32> { id: 2, position: 1, "two" }
                SortableItem::<u32> { id: 3, position: 2, "three" }
            }
            SortableGroup::<u32> {
                id: SortableGroupId::new(41),
                on_reorder: record,
            }
            StableSortableRegistryProbe {}
        }
    }
}

fn stable_sortable_swap_app() -> Element {
    rsx! {
        SortableProvider::<u32> {
            SortableGroup::<u32> {
                id: SortableGroupId::new(50),
                strategy: SortStrategy::GridSwap,
                on_reorder: move |event| {
                    STABLE_SORTABLE_EVENTS.with_borrow_mut(|events| events.push(event));
                },
                SortableItem::<u32> { id: 10, position: 0, "ten" }
                SortableItem::<u32> { id: 20, position: 1, "twenty" }
            }
            StableSortableRegistryProbe {}
        }
    }
}

fn stable_sortable_populated_groups_app() -> Element {
    let record = move |event: ReorderEvent<u32>| {
        STABLE_SORTABLE_EVENTS.with_borrow_mut(|events| events.push(event));
    };
    rsx! {
        SortableProvider::<u32> {
            SortableGroup::<u32> {
                id: SortableGroupId::new(60),
                on_reorder: record,
                SortableItem::<u32> { id: 1, position: 0, "one" }
            }
            SortableGroup::<u32> {
                id: SortableGroupId::new(61),
                on_reorder: record,
                SortableItem::<u32> { id: 2, position: 0, "two" }
                SortableItem::<u32> { id: 3, position: 1, "three" }
            }
            StableSortableRegistryProbe {}
        }
    }
}

#[component]
fn StableSortableRegistryProbe() -> Element {
    let registry = use_zone_registry::<SortablePayload<u32>>();
    use_hook(move || {
        STABLE_SORTABLE_REGISTRY.with_borrow_mut(|slot| *slot = Some(registry));
    });
    rsx! {}
}

fn sortable_keyboard_query(payload: SortablePayload<u32>) -> DropQuery<SortablePayload<u32>> {
    let mut query = DropQuery::new(payload);
    query.mode = DragMode::Keyboard;
    query
}

fn sortable_outcome(
    payload: SortablePayload<u32>,
    target: ZoneId,
) -> DropOutcome<SortablePayload<u32>> {
    DropOutcome::new(payload, target).with_mode(DragMode::Keyboard)
}

#[test]
fn stable_sortable_components_route_keyboard_positions_and_empty_groups() {
    STABLE_SORTABLE_EVENTS.with_borrow_mut(Vec::clear);
    let mut dom = VirtualDom::new(stable_sortable_app);
    dom.rebuild_in_place();
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
    let registry = STABLE_SORTABLE_REGISTRY
        .with_borrow(|slot| slot.expect("stable sortable registry mounted"));

    let first = SortablePayload::new(SortableGroupId::new(40), 1, 0);
    let first_targets =
        dom.in_runtime(|| registry.acceptable_query(&sortable_keyboard_query(first.clone())));
    assert_eq!(
        first_targets.len(),
        4,
        "the source append target, two later items, and empty group should be keyboard targets"
    );
    dom.in_runtime(|| {
        for target in first_targets {
            target
                .on_drop
                .call(sortable_outcome(first.clone(), target.id));
        }
    });
    STABLE_SORTABLE_EVENTS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            [
                ReorderEvent::new(
                    1,
                    SortableGroupId::new(40),
                    SortableGroupId::new(40),
                    DropPlacement::Append,
                ),
                ReorderEvent::new(
                    1,
                    SortableGroupId::new(40),
                    SortableGroupId::new(40),
                    DropPlacement::After(2),
                ),
                ReorderEvent::new(
                    1,
                    SortableGroupId::new(40),
                    SortableGroupId::new(40),
                    DropPlacement::After(3),
                ),
                ReorderEvent::new(
                    1,
                    SortableGroupId::new(40),
                    SortableGroupId::new(41),
                    DropPlacement::Append,
                ),
            ]
        )
    });

    STABLE_SORTABLE_EVENTS.with_borrow_mut(Vec::clear);
    let last = SortablePayload::new(SortableGroupId::new(40), 3, 2);
    let last_targets =
        dom.in_runtime(|| registry.acceptable_query(&sortable_keyboard_query(last.clone())));
    dom.in_runtime(|| {
        for target in last_targets {
            target
                .on_drop
                .call(sortable_outcome(last.clone(), target.id));
        }
    });
    STABLE_SORTABLE_EVENTS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            [
                ReorderEvent::new(
                    3,
                    SortableGroupId::new(40),
                    SortableGroupId::new(40),
                    DropPlacement::Append,
                ),
                ReorderEvent::new(
                    3,
                    SortableGroupId::new(40),
                    SortableGroupId::new(40),
                    DropPlacement::Before(1),
                ),
                ReorderEvent::new(
                    3,
                    SortableGroupId::new(40),
                    SortableGroupId::new(40),
                    DropPlacement::Before(2),
                ),
                ReorderEvent::new(
                    3,
                    SortableGroupId::new(40),
                    SortableGroupId::new(41),
                    DropPlacement::Append,
                ),
            ]
        )
    });
}

#[test]
fn stable_sortable_keyboard_preserves_swap_intent() {
    STABLE_SORTABLE_EVENTS.with_borrow_mut(Vec::clear);
    let mut dom = VirtualDom::new(stable_sortable_swap_app);
    dom.rebuild_in_place();
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
    let registry = STABLE_SORTABLE_REGISTRY
        .with_borrow(|slot| slot.expect("stable sortable registry mounted"));
    let active = SortablePayload::new(SortableGroupId::new(50), 10, 0);
    let targets =
        dom.in_runtime(|| registry.acceptable_query(&sortable_keyboard_query(active.clone())));
    assert_eq!(targets.len(), 2, "group background plus the other tile");

    dom.in_runtime(|| {
        targets[1]
            .on_drop
            .call(sortable_outcome(active, targets[1].id));
    });
    STABLE_SORTABLE_EVENTS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            [ReorderEvent::new(
                10,
                SortableGroupId::new(50),
                SortableGroupId::new(50),
                DropPlacement::On(20),
            )]
        );
    });
}

#[test]
fn stable_sortable_keyboard_can_append_to_populated_group() {
    STABLE_SORTABLE_EVENTS.with_borrow_mut(Vec::clear);
    let mut dom = VirtualDom::new(stable_sortable_populated_groups_app);
    dom.rebuild_in_place();
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
    let registry = STABLE_SORTABLE_REGISTRY
        .with_borrow(|slot| slot.expect("stable sortable registry mounted"));
    let records = dom.in_runtime(|| registry.records());
    let destination_group_zone = records[2].id;
    let active = SortablePayload::new(SortableGroupId::new(60), 1, 0);
    let append_target = dom.in_runtime(|| {
        registry
            .acceptable_query(&sortable_keyboard_query(active.clone()))
            .into_iter()
            .find(|record| record.id == destination_group_zone)
            .expect("populated destination append target")
    });

    dom.in_runtime(|| {
        append_target
            .on_drop
            .call(sortable_outcome(active, append_target.id));
    });
    STABLE_SORTABLE_EVENTS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            [ReorderEvent::new(
                1,
                SortableGroupId::new(60),
                SortableGroupId::new(61),
                DropPlacement::Append,
            )]
        );
    });
}

#[test]
fn stable_sortable_pointer_delivery_uses_item_edges_and_empty_group_background() {
    STABLE_SORTABLE_EVENTS.with_borrow_mut(Vec::clear);
    let mut dom = VirtualDom::new(stable_sortable_app);
    dom.rebuild_in_place();
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
    let registry = STABLE_SORTABLE_REGISTRY
        .with_borrow(|slot| slot.expect("stable sortable registry mounted"));
    let records = dom.in_runtime(|| registry.records());
    assert_eq!(
        records.len(),
        5,
        "two group targets plus three item targets"
    );

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place(&dom, records[0].id, Rect::new(0.0, 0.0, 100.0, 120.0));
    sim.place(&dom, records[1].id, Rect::new(0.0, 0.0, 100.0, 40.0));
    sim.place(&dom, records[2].id, Rect::new(0.0, 40.0, 100.0, 40.0));
    sim.place(&dom, records[3].id, Rect::new(0.0, 80.0, 100.0, 40.0));
    sim.place(&dom, records[4].id, Rect::new(200.0, 0.0, 100.0, 120.0));

    sim.pick_up(&dom, SortablePayload::new(SortableGroupId::new(40), 1, 0));
    sim.move_to(&dom, Point::new(50.0, 110.0));
    assert_eq!(sim.release(&dom), Some(records[3].id));
    STABLE_SORTABLE_EVENTS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            [ReorderEvent::new(
                1,
                SortableGroupId::new(40),
                SortableGroupId::new(40),
                DropPlacement::After(3),
            )]
        )
    });

    STABLE_SORTABLE_EVENTS.with_borrow_mut(Vec::clear);
    sim.pick_up(&dom, SortablePayload::new(SortableGroupId::new(40), 2, 1));
    sim.move_to(&dom, Point::new(50.0, 60.0));
    assert_eq!(
        sim.release(&dom),
        Some(records[2].id),
        "a pointer self-hit must not fall through to group append"
    );
    STABLE_SORTABLE_EVENTS.with_borrow(|events| assert!(events.is_empty()));

    STABLE_SORTABLE_EVENTS.with_borrow_mut(Vec::clear);
    sim.pick_up(&dom, SortablePayload::new(SortableGroupId::new(40), 2, 1));
    sim.move_to(&dom, Point::new(250.0, 60.0));
    assert_eq!(sim.release(&dom), Some(records[4].id));
    STABLE_SORTABLE_EVENTS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            [ReorderEvent::new(
                2,
                SortableGroupId::new(40),
                SortableGroupId::new(41),
                DropPlacement::Append,
            )]
        )
    });
}

#[test]
fn sortable_touch_handle_keeps_wrapper_on_one_row() {
    fn app() -> Element {
        rsx! {
            SortableList {
                len: 1,
                handle: DragHandleMode::grip(),
                render: move |_| rsx! { div { class: "row", "Alpha" } },
                on_sort: move |_| {},
            }
        }
    }
    let html = run(app);
    assert!(html.contains("data-sort-handle"), "handle missing: {html}");
    assert!(
        html.contains("data-sort-content"),
        "content slot missing: {html}"
    );
    assert!(
        html.contains("display: flex"),
        "handle wrapper must be flex: {html}"
    );
    assert!(
        html.contains("align-items: stretch"),
        "handle wrapper alignment missing: {html}"
    );
    assert!(
        html.contains("width: 100%"),
        "handle wrapper width missing: {html}"
    );
    assert!(
        html.contains("flex: 1 1 auto"),
        "rendered row slot must fill remaining width: {html}"
    );
    assert!(
        html.contains("place-items: center"),
        "handle glyph must be centered: {html}"
    );
}

#[test]
fn nested_zone_traversal() {
    fn app() -> Element {
        use_dnd_provider::<u32>();
        let mut reg = use_zone_registry::<u32>();

        let record = |id: u32, parent: Option<u32>, y: f64| {
            let mut record = ZoneRecord::<u32>::new(ZoneId::new(id), Callback::new(|_| {}));
            record.parent = parent.map(ZoneId::new);
            record.rect = Some(Rect::new(0.0, y, 100.0, 40.0));
            record
        };

        // Two root boards; the first contains two columns.
        reg.register(record(1, None, 0.0)); //   board A
        reg.register(record(2, None, 200.0)); // board B
        reg.register(record(10, Some(1), 10.0)); //  A / column 1
        reg.register(record(11, Some(1), 50.0)); //  A / column 2

        // Root siblings cycle among boards only - columns don't leak up.
        assert_eq!(
            reg.step_sibling_query(None, &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(1))
        );
        assert_eq!(
            reg.step_sibling_query(Some(ZoneId::new(1)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(2))
        );
        assert_eq!(
            reg.step_sibling_query(Some(ZoneId::new(2)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(1))
        );

        // Descend into board A → first column spatially; siblings cycle
        // within the level; ascend returns to the board.
        assert_eq!(
            reg.first_child_query(ZoneId::new(1), &DropQuery::new(0)),
            Some(ZoneId::new(10))
        );
        assert_eq!(
            reg.step_sibling_query(Some(ZoneId::new(10)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(11))
        );
        assert_eq!(
            reg.step_sibling_query(Some(ZoneId::new(11)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(10))
        );
        assert_eq!(reg.parent_of(ZoneId::new(11)), Some(ZoneId::new(1)));

        // Leaves and roots have no further depth.
        assert_eq!(
            reg.first_child_query(ZoneId::new(10), &DropQuery::new(0)),
            None
        );
        assert_eq!(reg.parent_of(ZoneId::new(1)), None);

        // ascend resolves a registered parent, and refuses one that only
        // exists in another type's registry (the parent context is shared
        // across payload types, so records can carry foreign parent ids).
        assert_eq!(reg.ascend(ZoneId::new(11)), Some(ZoneId::new(1)));
        assert_eq!(reg.ascend(ZoneId::new(1)), None, "roots have nowhere to go");
        reg.register(record(20, Some(99), 300.0)); // parent 99 lives elsewhere
        assert_eq!(reg.parent_of(ZoneId::new(20)), Some(ZoneId::new(99)));
        assert!(!reg.contains(ZoneId::new(99)));
        assert_eq!(reg.ascend(ZoneId::new(20)), None);
        // Sibling grouping under the foreign parent still works: it only
        // compares parent ids, never resolves the parent record.
        reg.register(record(21, Some(99), 340.0));
        assert_eq!(
            reg.step_sibling_query(Some(ZoneId::new(20)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(21))
        );

        rsx! { div {} }
    }
    run(app);
}

/// A `DropZone<A>` nested inside a `DropZone<B>` records B's id as its
/// parent - `ParentZone` is one context shared across payload types. That
/// foreign id must never be *entered* by keyboard ascent, or Enter would
/// silently no-op on a zone this world can't resolve.
#[test]
fn cross_type_nested_zone_ascend_stays_in_its_own_world() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u8> {
                DndProvider::<u16> {
                    DropZone::<u8> { id: ZoneId::new(1), on_drop: move |_: DropOutcome<u8>| {},
                        DropZone::<u16> { id: ZoneId::new(2), on_drop: move |_: DropOutcome<u16>| {},
                            CrossWorldProbe {}
                        }
                    }
                }
            }
        }
    }
    #[component]
    fn CrossWorldProbe() -> Element {
        let reg8 = use_zone_registry::<u8>();
        let reg16 = use_zone_registry::<u16>();
        // The u16 zone discovered the u8 zone as its parent...
        assert_eq!(reg16.parent_of(ZoneId::new(2)), Some(ZoneId::new(1)));
        // ...but that parent lives in the other world's registry,
        assert!(reg8.contains(ZoneId::new(1)));
        assert!(!reg16.contains(ZoneId::new(1)));
        // ...so ascent refuses it (the Draggable then falls back to a sibling).
        assert_eq!(reg16.ascend(ZoneId::new(2)), None);
        rsx! { div {} }
    }
    run(app);
}

#[test]
fn nested_dropzones_discover_parents_from_context() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u8> {
                DropZone::<u8> { id: ZoneId::new(1), on_drop: move |_| {},
                    DropZone::<u8> { id: ZoneId::new(2), on_drop: move |_| {},
                        NestingProbe {}
                    }
                }
            }
        }
    }
    #[component]
    fn NestingProbe() -> Element {
        let reg = use_zone_registry::<u8>();
        // The inner zone should have registered with the outer as parent.
        assert_eq!(reg.parent_of(ZoneId::new(2)), Some(ZoneId::new(1)));
        assert_eq!(reg.parent_of(ZoneId::new(1)), None);
        rsx! { div {} }
    }
    run(app);
}

#[test]
fn canvas_dropzone_registers_with_label() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u8> {
                CanvasDropZone::<u8> {
                    id: ZoneId::new(7),
                    label: "canvas",
                    on_drop: move |_| {},
                    CanvasProbe {}
                }
            }
        }
    }
    #[component]
    fn CanvasProbe() -> Element {
        let reg = use_zone_registry::<u8>();
        assert_eq!(
            reg.get(ZoneId::new(7)).unwrap().label.as_deref(),
            Some("canvas")
        );
        rsx! { div {} }
    }
    run(app);
}

#[derive(Clone, Props)]
struct DynamicCanvasProps {
    phase: Shared<u8>,
    drops: Shared<Vec<Point>>,
}

impl PartialEq for DynamicCanvasProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.phase, &other.phase) && Arc::ptr_eq(&self.drops, &other.drops)
    }
}

fn dynamic_canvas_app(props: DynamicCanvasProps) -> Element {
    let phase = *props.phase.lock().unwrap();
    let drops = props.drops.clone();
    let snap = if phase == 0 {
        SnapGrid::new(10.0)
    } else {
        SnapGrid::new(25.0)
    };
    let bounds = if phase == 0 {
        Bounds {
            width: 100.0,
            height: 50.0,
        }
    } else {
        Bounds {
            width: 60.0,
            height: 60.0,
        }
    };

    rsx! {
        DndProvider::<u8> {
            CanvasDropZone::<u8> {
                id: ZoneId::new(7),
                snap,
                bounds,
                on_drop: move |drop: CanvasDrop<u8>| drops.lock().unwrap().push(drop.position),
                DynamicCanvasProbe { phase }
            }
        }
    }
}

#[component]
fn DynamicCanvasProbe(phase: u8) -> Element {
    let reg = use_zone_registry::<u8>();

    if phase == 0 || phase == 2 {
        reg.get(ZoneId::new(7))
            .expect("canvas zone registered")
            .on_drop
            .call(
                DropOutcome::new(1, ZoneId::new(7))
                    .with_client(Point::new(107.0, 46.0))
                    .with_element(Point::new(107.0, 46.0))
                    .with_grab(Point::new(9.0, 8.0)),
            );
    }

    rsx! { div {} }
}

#[test]
fn canvas_dropzone_registered_callback_reads_latest_snap_and_bounds() {
    let phase = Arc::new(Mutex::new(0));
    let drops = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        dynamic_canvas_app,
        DynamicCanvasProps {
            phase: phase.clone(),
            drops: drops.clone(),
        },
    );

    dom.rebuild_in_place();
    assert_eq!(*drops.lock().unwrap(), vec![Point::new(100.0, 40.0)]);

    *phase.lock().unwrap() = 1;
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    assert_eq!(
        drops.lock().unwrap().len(),
        1,
        "prop update pass should not deliver a drop"
    );

    *phase.lock().unwrap() = 2;
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    assert_eq!(
        *drops.lock().unwrap(),
        vec![Point::new(100.0, 40.0), Point::new(60.0, 50.0)]
    );
}

#[derive(Clone, Props)]
struct KeyboardPolicyCanvasProps {
    policy: CanvasKeyboardPlacement,
    mode: DragMode,
    drops: Shared<Vec<Point>>,
}

impl PartialEq for KeyboardPolicyCanvasProps {
    fn eq(&self, other: &Self) -> bool {
        self.policy == other.policy
            && self.mode == other.mode
            && Arc::ptr_eq(&self.drops, &other.drops)
    }
}

fn keyboard_policy_canvas_app(props: KeyboardPolicyCanvasProps) -> Element {
    let drops = props.drops.clone();
    rsx! {
        DndProvider::<u8> {
            CanvasDropZone::<u8> {
                id: ZoneId::new(77),
                keyboard: props.policy,
                on_drop: move |drop: CanvasDrop<u8>| drops.lock().unwrap().push(drop.position),
                KeyboardPolicyProbe { mode: props.mode }
            }
        }
    }
}

#[component]
fn KeyboardPolicyProbe(mode: DragMode) -> Element {
    let reg = use_zone_registry::<u8>();
    reg.get(ZoneId::new(77))
        .expect("canvas zone registered")
        .on_drop
        .call(
            DropOutcome::new(1, ZoneId::new(77))
                .with_mode(mode)
                .with_client(Point::new(100.0, 80.0))
                .with_element(Point::new(80.0, 60.0)),
        );
    rsx! { div {} }
}

fn run_keyboard_policy(policy: CanvasKeyboardPlacement, mode: DragMode) -> Vec<Point> {
    let drops = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        keyboard_policy_canvas_app,
        KeyboardPolicyCanvasProps {
            policy,
            mode,
            drops: drops.clone(),
        },
    );
    dom.rebuild_in_place();
    let out = drops.lock().unwrap().clone();
    out
}

#[test]
fn canvas_keyboard_policy_defaults_to_core_center_geometry() {
    assert_eq!(
        run_keyboard_policy(CanvasKeyboardPlacement::default(), DragMode::Keyboard),
        vec![Point::new(80.0, 60.0)]
    );
}

#[test]
fn canvas_keyboard_policy_can_use_origin() {
    assert_eq!(
        run_keyboard_policy(CanvasKeyboardPlacement::Origin, DragMode::Keyboard),
        vec![Point::default()]
    );
}

#[test]
fn canvas_keyboard_policy_can_use_fixed_point() {
    assert_eq!(
        run_keyboard_policy(
            CanvasKeyboardPlacement::Fixed(Point::new(24.0, 36.0)),
            DragMode::Keyboard,
        ),
        vec![Point::new(24.0, 36.0)]
    );
}

#[test]
fn canvas_keyboard_policy_does_not_affect_pointer_drops() {
    assert_eq!(
        run_keyboard_policy(
            CanvasKeyboardPlacement::Origin,
            DragMode::Pointer(PointerKind::Mouse)
        ),
        vec![Point::new(80.0, 60.0)]
    );
}

#[derive(Clone, Props)]
struct DynamicKeyboardPolicyProps {
    phase: Shared<u8>,
    drops: Shared<Vec<Point>>,
}

impl PartialEq for DynamicKeyboardPolicyProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.phase, &other.phase) && Arc::ptr_eq(&self.drops, &other.drops)
    }
}

fn dynamic_keyboard_policy_app(props: DynamicKeyboardPolicyProps) -> Element {
    let phase = *props.phase.lock().unwrap();
    let drops = props.drops.clone();
    let keyboard = match phase {
        0 => CanvasKeyboardPlacement::Center,
        1 => CanvasKeyboardPlacement::Origin,
        _ => CanvasKeyboardPlacement::Fixed(Point::new(24.0, 36.0)),
    };

    rsx! {
        DndProvider::<u8> {
            CanvasDropZone::<u8> {
                id: ZoneId::new(78),
                keyboard,
                on_drop: move |drop: CanvasDrop<u8>| drops.lock().unwrap().push(drop.position),
                DynamicKeyboardPolicyProbe { phase }
            }
        }
    }
}

#[component]
fn DynamicKeyboardPolicyProbe(phase: u8) -> Element {
    let reg = use_zone_registry::<u8>();
    if phase == 0 || phase == 2 {
        reg.get(ZoneId::new(78))
            .expect("canvas zone registered")
            .on_drop
            .call(
                DropOutcome::new(1, ZoneId::new(78))
                    .with_mode(DragMode::Keyboard)
                    .with_client(Point::new(100.0, 80.0))
                    .with_element(Point::new(80.0, 60.0)),
            );
    }
    rsx! { div {} }
}

#[test]
fn canvas_dropzone_registered_callback_reads_latest_keyboard_policy() {
    let phase = Arc::new(Mutex::new(0));
    let drops = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        dynamic_keyboard_policy_app,
        DynamicKeyboardPolicyProps {
            phase: phase.clone(),
            drops: drops.clone(),
        },
    );

    dom.rebuild_in_place();
    assert_eq!(*drops.lock().unwrap(), vec![Point::new(80.0, 60.0)]);

    *phase.lock().unwrap() = 1;
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    assert_eq!(
        drops.lock().unwrap().len(),
        1,
        "prop update pass should not deliver a drop"
    );

    *phase.lock().unwrap() = 2;
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    assert_eq!(
        *drops.lock().unwrap(),
        vec![Point::new(80.0, 60.0), Point::new(24.0, 36.0)]
    );
}

// --- SortableGroup items join the zone registry and inherit accepts -------

#[derive(Clone, Props)]
struct SortableGroupRegistryProps {
    reorders: Shared<Vec<ReorderEvent<&'static str>>>,
}

impl PartialEq for SortableGroupRegistryProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.reorders, &other.reorders)
    }
}

fn sortable_group_registry_app(props: SortableGroupRegistryProps) -> Element {
    let reorders = props.reorders.clone();
    let group_id = SortableGroupId::new(90);
    rsx! {
        SortableProvider::<&'static str> {
            SortableGroup::<&'static str> {
                id: group_id,
                label: "Backlog",
                on_reorder: move |ev| reorders.lock().unwrap().push(ev),
                SortableItem::<&'static str> {
                    id: "target-card",
                    position: 1,
                    label: "Target card",
                    "target-card"
                }
                SortableGroupProbe {}
            }
        }
    }
}

#[component]
fn SortableGroupProbe() -> Element {
    let registry = use_zone_registry::<SortablePayload<&'static str>>();
    let pointer_payload = SortablePayload::new(SortableGroupId::new(10), "pointer-card", 0);
    let keyboard_payload = SortablePayload::new(SortableGroupId::new(11), "keyboard-card", 2);
    let records = registry.acceptable_query(&DropQuery::new(pointer_payload.clone()));
    let item = records
        .iter()
        .find(|r| r.label.as_deref() == Some("Target card"))
        .expect("sortable item registers with its label");
    item.on_drop.call(
        DropOutcome::new(pointer_payload, item.id)
            .with_edge(Some(Edge::Top))
            .with_client(Point::new(8.0, 12.0))
            .with_element(Point::new(8.0, 12.0)),
    );
    item.on_drop
        .call(DropOutcome::new(keyboard_payload, item.id).with_mode(DragMode::Keyboard));
    rsx! { div {} }
}

#[test]
fn sortable_item_registers_for_pointer_and_keyboard_paths() {
    let reorders = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        sortable_group_registry_app,
        SortableGroupRegistryProps {
            reorders: reorders.clone(),
        },
    );
    dom.rebuild_in_place();

    assert_eq!(
        *reorders.lock().unwrap(),
        vec![
            ReorderEvent::new(
                "pointer-card",
                SortableGroupId::new(10),
                SortableGroupId::new(90),
                DropPlacement::Before("target-card"),
            ),
            ReorderEvent::new(
                "keyboard-card",
                SortableGroupId::new(11),
                SortableGroupId::new(90),
                DropPlacement::Before("target-card"),
            ),
        ]
    );
}

#[test]
fn sortable_item_inherits_group_accepts() {
    fn app() -> Element {
        rsx! {
            SortableProvider::<&'static str> {
                SortableGroup::<&'static str> {
                    id: SortableGroupId::new(90),
                    accepts: move |p: SortablePayload<&'static str>| p.item != "blocked",
                    on_reorder: move |_| {},
                    SortableItem::<&'static str> {
                        id: "slot-item",
                        position: 0,
                        label: "Slot item",
                        "slot-item"
                    }
                    SortableAcceptsProbe {}
                }
            }
        }
    }

    #[component]
    fn SortableAcceptsProbe() -> Element {
        let registry = use_zone_registry::<SortablePayload<&'static str>>();
        let ok = SortablePayload::new(SortableGroupId::new(10), "ok", 0);
        let blocked = SortablePayload::new(SortableGroupId::new(10), "blocked", 0);

        assert_eq!(
            registry.acceptable_query(&DropQuery::new(ok)).len(),
            2,
            "both group and nested item accept an allowed payload"
        );
        assert!(
            registry
                .acceptable_query(&DropQuery::new(blocked))
                .is_empty(),
            "both group and nested item inherit rejection"
        );
        rsx! { div {} }
    }

    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
}

#[derive(Clone, Props)]
struct DynamicGroupAcceptsProps {
    allowed: Shared<bool>,
    observed: Shared<Vec<bool>>,
}

impl PartialEq for DynamicGroupAcceptsProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.allowed, &other.allowed) && Arc::ptr_eq(&self.observed, &other.observed)
    }
}

fn dynamic_group_accepts_app(props: DynamicGroupAcceptsProps) -> Element {
    let allowed = *props.allowed.lock().unwrap();
    rsx! {
        SortableProvider::<&'static str> {
            SortableGroup::<&'static str> {
                id: SortableGroupId::new(191),
                accepts: move |_: SortablePayload<&'static str>| allowed,
                on_reorder: move |_| {},
                SortableItem::<&'static str> {
                    id: "item-a",
                    position: 0,
                    "item-a"
                }
                DynamicGroupAcceptsProbe { allowed, observed: props.observed }
            }
        }
    }
}

#[derive(Clone, Props)]
struct DynamicGroupAcceptsProbeProps {
    allowed: bool,
    observed: Shared<Vec<bool>>,
}

impl PartialEq for DynamicGroupAcceptsProbeProps {
    fn eq(&self, other: &Self) -> bool {
        self.allowed == other.allowed && Arc::ptr_eq(&self.observed, &other.observed)
    }
}

#[allow(non_snake_case)]
fn DynamicGroupAcceptsProbe(props: DynamicGroupAcceptsProbeProps) -> Element {
    let registry = use_zone_registry::<SortablePayload<&'static str>>();
    let payload = SortablePayload::new(SortableGroupId::new(1), "card", 0);
    let accepted = registry.acceptable_query(&DropQuery::new(payload)).len() == 2;
    props.observed.lock().unwrap().push(accepted);
    assert_eq!(accepted, props.allowed);
    rsx! {}
}

#[test]
fn sortable_items_follow_live_group_acceptance_policy() {
    let allowed = Arc::new(Mutex::new(false));
    let observed = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        dynamic_group_accepts_app,
        DynamicGroupAcceptsProps {
            allowed: allowed.clone(),
            observed: observed.clone(),
        },
    );
    dom.rebuild_in_place();

    *allowed.lock().unwrap() = true;
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);

    assert_eq!(*observed.lock().unwrap(), vec![false, true]);
}

// --- Tree targets join the zone registry ---------------------------------

/// TreeNodeTargets register themselves as zones (that's what makes them
/// reachable by touch hit-testing and keyboard navigation), honoring the
/// permissive any-intent filter at the registry level. Registration runs
/// in `use_hook` during first render, so a probe sibling rendered *after*
/// the targets observes them synchronously.
#[test]
fn tree_targets_register_as_zones() {
    fn app() -> Element {
        use_dnd_provider::<u32>();
        rsx! {
            TreeNodeTarget::<u32> {
                node: NodeId(1),
                label: "alpha",
                on_drop: move |_| {},
            }
            TreeNodeTarget::<u32> {
                node: NodeId(2),
                // rejects everything, for every intent: filtered out of
                // acceptable() but still registered
                accepts: move |(_, _): (u32, DropIntent)| false,
                on_drop: move |_| {},
            }
            TreeProbe {}
        }
    }

    #[component]
    fn TreeProbe() -> Element {
        let registry = use_zone_registry::<u32>();
        let acceptable = registry.children_of_query(None, &DropQuery::new(7u32));
        assert_eq!(acceptable.len(), 1, "only the permissive target accepts");
        assert_eq!(acceptable[0].label.as_deref(), Some("alpha"));
        rsx! { "ok" }
    }

    run(app);
}

#[derive(Clone, Props)]
struct TreeIntentAcceptsProps {
    drops: Shared<Vec<TreeDropEvent<&'static str>>>,
}

impl PartialEq for TreeIntentAcceptsProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.drops, &other.drops)
    }
}

fn tree_intent_accepts_app(props: TreeIntentAcceptsProps) -> Element {
    let drops = props.drops.clone();
    rsx! {
        DndProvider::<&'static str> {
            TreeNodeTarget::<&'static str> {
                node: NodeId(12),
                row_height: 100.0,
                accepts: move |(_, intent): (&'static str, DropIntent)| intent == DropIntent::Into,
                on_drop: move |ev| drops.lock().unwrap().push(ev),
                "node"
            }
            TreeIntentAcceptsProbe {}
        }
    }
}

#[component]
fn TreeIntentAcceptsProbe() -> Element {
    let registry = use_zone_registry::<&'static str>();
    let zones = registry.children_of_query(None, &DropQuery::new("payload"));
    assert_eq!(
        zones.len(),
        1,
        "registry should keep a target reachable when any intent accepts"
    );

    zones[0].on_drop.call(
        DropOutcome::new("before", zones[0].id)
            .with_mode(DragMode::Keyboard)
            .with_element(Point::new(0.0, 10.0)),
    );
    zones[0].on_drop.call(
        DropOutcome::new("into", zones[0].id)
            .with_mode(DragMode::Keyboard)
            .with_element(Point::new(0.0, 50.0)),
    );

    rsx! { div {} }
}

#[test]
fn tree_target_registry_filter_is_permissive_but_drop_rechecks_exact_intent() {
    let drops = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        tree_intent_accepts_app,
        TreeIntentAcceptsProps {
            drops: drops.clone(),
        },
    );
    dom.rebuild_in_place();

    assert_eq!(
        *drops.lock().unwrap(),
        vec![TreeDropEvent::new("into", NodeId(12), DropIntent::Into)]
    );
}

#[derive(Clone, Props)]
struct DynamicTreeTargetProps {
    phase: Shared<u8>,
    drops: Shared<Vec<(u8, TreeDropEvent<&'static str>)>>,
    runs: Shared<Vec<u8>>,
}

impl PartialEq for DynamicTreeTargetProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.phase, &other.phase)
            && Arc::ptr_eq(&self.drops, &other.drops)
            && Arc::ptr_eq(&self.runs, &other.runs)
    }
}

fn dynamic_tree_target_app(props: DynamicTreeTargetProps) -> Element {
    let phase = *props.phase.lock().unwrap();
    let drops = props.drops.clone();
    let probe_runs = props.runs.clone();
    rsx! {
        DndProvider::<&'static str> {
            TreeNodeTarget::<&'static str> {
                node: if phase == 0 { NodeId(7) } else { NodeId(8) },
                label: if phase == 0 { "alpha" } else { "beta" },
                row_height: if phase == 0 { 100.0 } else { 400.0 },
                accepts: move |(payload, _): (&'static str, DropIntent)| {
                    phase == 0 || payload == "allowed"
                },
                on_drop: move |ev| drops.lock().unwrap().push((phase, ev)),
                "node"
            }
            DynamicTreeTargetProbe {
                phase,
                runs: probe_runs,
            }
        }
    }
}

#[derive(Clone, Props)]
struct DynamicTreeTargetProbeProps {
    phase: u8,
    runs: Shared<Vec<u8>>,
}

impl PartialEq for DynamicTreeTargetProbeProps {
    fn eq(&self, other: &Self) -> bool {
        self.phase == other.phase && Arc::ptr_eq(&self.runs, &other.runs)
    }
}

#[allow(non_snake_case)]
fn DynamicTreeTargetProbe(props: DynamicTreeTargetProbeProps) -> Element {
    let phase = props.phase;
    let registry = use_zone_registry::<&'static str>();
    use_effect(use_reactive!(|(phase)| {
        {
            let mut runs = props.runs.lock().unwrap();
            if runs.contains(&phase) {
                return;
            }
            runs.push(phase);
        }

        match phase {
            0 => {
                let zones = registry.children_of_query(None, &DropQuery::new("blocked"));
                assert_eq!(zones.len(), 1);
                assert_eq!(zones[0].label.as_deref(), Some("alpha"));
                zones[0].on_drop.call(
                    DropOutcome::new("first", zones[0].id)
                        .with_mode(DragMode::Keyboard)
                        .with_element(Point::new(0.0, 120.0)),
                );
            }
            1 => {
                assert!(
                    registry
                        .children_of_query(None, &DropQuery::new("blocked"))
                        .is_empty(),
                    "updated accepts callback should reject blocked payloads"
                );
                let zones = registry.children_of_query(None, &DropQuery::new("allowed"));
                assert_eq!(zones.len(), 1);
                assert_eq!(zones[0].label.as_deref(), Some("beta"));
                zones[0].on_drop.call(
                    DropOutcome::new("blocked", zones[0].id)
                        .with_mode(DragMode::Keyboard)
                        .with_element(Point::new(0.0, 120.0)),
                );
                zones[0].on_drop.call(
                    DropOutcome::new("allowed", zones[0].id)
                        .with_mode(DragMode::Keyboard)
                        .with_element(Point::new(0.0, 120.0)),
                );
            }
            other => panic!("unexpected phase {other}"),
        }
    }));

    rsx! { div {} }
}

#[test]
fn tree_target_registered_callback_reads_latest_props() {
    let phase = Arc::new(Mutex::new(0));
    let drops = Arc::new(Mutex::new(Vec::new()));
    let runs = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        dynamic_tree_target_app,
        DynamicTreeTargetProps {
            phase: phase.clone(),
            drops: drops.clone(),
            runs: runs.clone(),
        },
    );

    dom.rebuild_in_place();
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
    assert_eq!(
        *drops.lock().unwrap(),
        vec![(0, TreeDropEvent::new("first", NodeId(7), DropIntent::After))]
    );

    *phase.lock().unwrap() = 1;
    dom.mark_dirty(ScopeId::APP);
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }

    assert_eq!(
        *drops.lock().unwrap(),
        vec![
            (0, TreeDropEvent::new("first", NodeId(7), DropIntent::After)),
            (
                1,
                TreeDropEvent::new("allowed", NodeId(8), DropIntent::Into)
            ),
        ]
    );
}

// --- state data-attributes (the Tailwind contract) -----------------------
//
// State attributes must be *absent* when inactive - not `="false"` - so
// presence-based selectors (CSS `[data-dragging]`, Tailwind
// `data-dragging:opacity-50`) never match idle elements.

#[test]
fn state_attributes_absent_when_idle() {
    fn app() -> Element {
        use_dnd_provider::<String>();
        rsx! {
            Draggable::<String> { payload: "a".to_string(), "item" }
            DropZone::<String> { on_drop: move |_: DropOutcome<String>| {}, "zone" }
            FileDropZone { on_files: move |_| {}, "files" }
            SortableList {
                len: 1,
                on_sort: move |_| {},
                render: move |_| rsx! { "sortable" },
            }
        }
    }
    let html = run(app);
    for attr in [
        "data-dragging",
        "data-disabled",
        "data-over",
        "data-active",
        "data-drop-target",
    ] {
        assert!(
            !html.contains(attr),
            "{attr} must be absent when idle: {html}"
        );
    }
}

#[test]
fn file_drop_zone_renders_a_headless_native_picker() {
    fn app() -> Element {
        rsx! {
            FileDropZone {
                filter: FileFilter::new()
                    .extensions(["png"])
                    .content_types(["image/*"]),
                on_files: move |_| {},
                class: "picker-shell",
                "Click or drop"
            }
        }
    }

    let html = run(app);
    assert!(html.contains(r#"class="picker-shell""#), "missing: {html}");
    assert!(html.contains(r#"type="file""#), "missing: {html}");
    assert!(html.contains(r#"accept=".png""#), "missing: {html}");
    assert!(html.contains("multiple"), "missing: {html}");
    assert!(html.contains("hidden"), "missing: {html}");
    assert!(html.contains(r#"role="button""#), "missing: {html}");
    assert!(html.contains("tabindex=0"), "missing: {html}");
    assert!(
        !html.contains("style="),
        "FileDropZone must not ship visual styles: {html}"
    );
}

#[test]
fn handle_activation_moves_semantics_to_the_handle() {
    fn app() -> Element {
        rsx! {
            DndProvider::<String> {
                Draggable::<String> {
                    payload: "card".to_string(),
                    activation: ActivationPolicy::handle(ActivationConstraint::Distance(6.0)),
                    input { value: "editable" }
                    DragHandle { label: "Move card", "Move" }
                }
            }
        }
    }

    let html = run(app);
    assert!(html.contains("data-dnd-handle"), "missing handle: {html}");
    assert!(
        html.contains(r#"aria-label="Move card""#),
        "missing: {html}"
    );
    assert!(
        html.contains("tabindex=-1"),
        "wrapper should leave tab order: {html}"
    );
}

thread_local! {
    static MONITOR_EVENTS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    static MONITOR_EDGES: RefCell<Vec<Option<Edge>>> = const { RefCell::new(Vec::new()) };
    static MONITOR_CANCEL_REASONS: RefCell<Vec<CancelReason>> = const { RefCell::new(Vec::new()) };
    static SETTLE_CONTEXT: RefCell<Option<DndContext<String>>> = const { RefCell::new(None) };
    static DISABLED_EFFECT_CONTEXT: RefCell<Option<DndContext<String>>> = const { RefCell::new(None) };
    static REENTRANT_MONITOR_EVENTS: RefCell<Vec<(&'static str, Option<CancelReason>)>> =
        const { RefCell::new(Vec::new()) };
}

#[component]
fn SettleContextProbe() -> Element {
    let dnd = use_dnd::<String>();
    use_hook(move || SETTLE_CONTEXT.with_borrow_mut(|slot| *slot = Some(dnd)));
    rsx! {}
}

#[component]
fn DisabledEffectContextProbe() -> Element {
    let dnd = use_dnd::<String>();
    use_hook(move || DISABLED_EFFECT_CONTEXT.with_borrow_mut(|slot| *slot = Some(dnd)));
    rsx! {}
}

#[component]
fn MonitorProbe() -> Element {
    use_dnd_monitor::<String>(|event| {
        let name = match event {
            DndEvent::Started(_) => "started",
            DndEvent::Moved(_) => "moved",
            DndEvent::TargetChanged { .. } => "target",
            DndEvent::Dropped(receipt) => {
                MONITOR_EDGES.with_borrow_mut(|edges| edges.push(receipt.outcome.edge));
                "dropped"
            }
            DndEvent::Cancelled { reason, .. } => {
                MONITOR_CANCEL_REASONS.with_borrow_mut(|reasons| reasons.push(reason));
                "cancelled"
            }
            _ => "other",
        };
        MONITOR_EVENTS.with_borrow_mut(|events| events.push(name));
    });
    rsx! {}
}

#[component]
fn ReentrantMonitorProbe() -> Element {
    let mut dnd = use_dnd::<String>();
    use_dnd_monitor::<String>(move |event| {
        if matches!(event, DndEvent::Started(_)) {
            dnd.cancel_with_reason(CancelReason::PointerCancelled);
        }
    });
    use_dnd_monitor::<String>(|event| {
        let observed = match event {
            DndEvent::Started(_) => Some(("started", None)),
            DndEvent::Cancelled { reason, .. } => Some(("cancelled", Some(reason))),
            _ => None,
        };
        if let Some(observed) = observed {
            REENTRANT_MONITOR_EVENTS.with_borrow_mut(|events| events.push(observed));
        }
    });
    rsx! {}
}

#[test]
fn monitor_observes_shared_delivery_lifecycle() {
    const TARGET: ZoneId = ZoneId::new(9_001);
    fn app() -> Element {
        rsx! {
            DndProvider::<String> {
                MonitorProbe {}
                DragSimProbe::<String> {}
                DropZone::<String> {
                    id: TARGET,
                    edge: EdgeSet::Vertical,
                    on_drop: move |_| {},
                    "target"
                }
            }
        }
    }

    MONITOR_EVENTS.with_borrow_mut(Vec::clear);
    MONITOR_EDGES.with_borrow_mut(Vec::clear);
    MONITOR_CANCEL_REASONS.with_borrow_mut(Vec::clear);
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<String>();
    sim.place(&dom, TARGET, Rect::new(0.0, 0.0, 100.0, 100.0));
    sim.pick_up(&dom, "card".to_string());
    sim.move_to(&dom, Point::new(20.0, 20.0));
    assert_eq!(sim.release(&dom), Some(TARGET));

    MONITOR_EVENTS
        .with_borrow(|events| assert_eq!(events, &["started", "moved", "target", "dropped"]));
    MONITOR_EDGES.with_borrow(|edges| assert_eq!(edges, &[Some(Edge::Top)]));
}

#[test]
fn disabled_drop_effect_skips_acceptance_hover_and_delivery() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    const TARGET: ZoneId = ZoneId::new(9_000);
    static LEGACY_ACCEPTS: AtomicUsize = AtomicUsize::new(0);
    static RICH_ACCEPTS: AtomicUsize = AtomicUsize::new(0);
    static DELIVERIES: AtomicUsize = AtomicUsize::new(0);

    fn app() -> Element {
        rsx! {
            DndProvider::<String> {
                DragSimProbe::<String> {}
                DisabledEffectContextProbe {}
                DropZone::<String> {
                    id: TARGET,
                    accepts: move |_| {
                        LEGACY_ACCEPTS.fetch_add(1, Ordering::Relaxed);
                        true
                    },
                    accepts_query: move |_| {
                        RICH_ACCEPTS.fetch_add(1, Ordering::Relaxed);
                        true
                    },
                    on_drop: move |_| {
                        DELIVERIES.fetch_add(1, Ordering::Relaxed);
                    },
                    "target"
                }
            }
        }
    }

    LEGACY_ACCEPTS.store(0, Ordering::Relaxed);
    RICH_ACCEPTS.store(0, Ordering::Relaxed);
    DELIVERIES.store(0, Ordering::Relaxed);
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<String>();
    sim.place(&dom, TARGET, Rect::new(-10.0, -10.0, 100.0, 100.0));
    let mut dnd =
        DISABLED_EFFECT_CONTEXT.with_borrow(|slot| slot.expect("disabled-effect context mounted"));
    dom.in_runtime(|| {
        dnd.start(
            "card".to_string(),
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::None,
            DragMode::Pointer(PointerKind::Mouse),
        )
    });
    rerender(&mut dom);
    let html = dioxus_ssr::render(&dom);
    assert!(!html.contains("data-active"));
    assert_eq!(LEGACY_ACCEPTS.load(Ordering::Relaxed), 0);
    assert_eq!(RICH_ACCEPTS.load(Ordering::Relaxed), 0);

    assert_eq!(sim.release_as(&dom, DropEffect::None), None);
    assert_eq!(LEGACY_ACCEPTS.load(Ordering::Relaxed), 0);
    assert_eq!(RICH_ACCEPTS.load(Ordering::Relaxed), 0);
    assert_eq!(DELIVERIES.load(Ordering::Relaxed), 0);
    assert!(dom.in_runtime(|| !dnd.dragging()));
    assert!(sim.completions(&dom).is_empty());
}

#[test]
fn settled_drop_has_exactly_one_terminal_monitor_event() {
    const TARGET: ZoneId = ZoneId::new(9_002);
    fn app() -> Element {
        rsx! {
            DndProvider::<String> {
                MonitorProbe {}
                SettleContextProbe {}
                DragSimProbe::<String> {}
                DropZone::<String> {
                    id: TARGET,
                    on_drop: move |_| {},
                    "target"
                }
                DragOverlay::<String> { settle: SettleConfig::default(), "ghost" }
            }
        }
    }

    MONITOR_EVENTS.with_borrow_mut(Vec::clear);
    MONITOR_CANCEL_REASONS.with_borrow_mut(Vec::clear);
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<String>();
    sim.place(&dom, TARGET, Rect::new(0.0, 0.0, 100.0, 100.0));
    sim.pick_up(&dom, "card".to_string());
    sim.move_to(&dom, Point::new(20.0, 20.0));
    assert_eq!(sim.release(&dom), Some(TARGET));

    let mut dnd = SETTLE_CONTEXT.with_borrow(|slot| slot.expect("settle context mounted"));
    assert!(dom.in_runtime(|| dnd.settling().is_some()));
    dom.in_runtime(|| dnd.cancel());

    MONITOR_EVENTS.with_borrow(|events| {
        assert_eq!(
            events
                .iter()
                .filter(|event| **event == "dropped" || **event == "cancelled")
                .count(),
            1,
            "a visual-settle interruption cannot create a second terminal event: {events:?}"
        );
        assert_eq!(events.last(), Some(&"dropped"));
    });
    MONITOR_CANCEL_REASONS.with_borrow(|reasons| assert!(reasons.is_empty()));
    assert_eq!(sim.completions(&dom), vec![DragCompletion::Dropped]);
    assert!(dom.in_runtime(|| dnd.payload().is_none()));
}

#[test]
fn monitor_reports_no_target_and_replaced_cancellation_reasons() {
    fn app() -> Element {
        rsx! {
            DndProvider::<String> {
                MonitorProbe {}
                DragSimProbe::<String> {}
            }
        }
    }

    MONITOR_EVENTS.with_borrow_mut(Vec::clear);
    MONITOR_CANCEL_REASONS.with_borrow_mut(Vec::clear);
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<String>();

    sim.pick_up(&dom, "first".to_string());
    sim.pick_up(&dom, "replacement".to_string());
    assert_eq!(
        sim.completions(&dom),
        vec![DragCompletion::Cancelled(CancelReason::Replaced)]
    );
    sim.move_to(&dom, Point::new(100.0, 100.0));
    assert_eq!(sim.release(&dom), None);
    assert_eq!(
        sim.completions(&dom),
        vec![
            DragCompletion::Cancelled(CancelReason::Replaced),
            DragCompletion::Cancelled(CancelReason::NoTarget),
        ]
    );
    MONITOR_CANCEL_REASONS.with_borrow(|reasons| {
        assert_eq!(
            reasons.as_slice(),
            &[CancelReason::Replaced, CancelReason::NoTarget]
        );
    });
}

#[test]
fn nested_monitor_events_are_delivered_fifo_to_every_listener() {
    fn app() -> Element {
        rsx! {
            DndProvider::<String> {
                ReentrantMonitorProbe {}
                DragSimProbe::<String> {}
            }
        }
    }

    REENTRANT_MONITOR_EVENTS.with_borrow_mut(Vec::clear);
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<String>();
    sim.pick_up(&dom, "card".to_string());

    assert!(!sim.dragging(&dom));
    assert_eq!(
        sim.completions(&dom),
        vec![DragCompletion::Cancelled(CancelReason::PointerCancelled)]
    );
    REENTRANT_MONITOR_EVENTS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            &[
                ("started", None),
                ("cancelled", Some(CancelReason::PointerCancelled)),
            ]
        );
    });
}

#[test]
fn disabled_draggable_carries_data_disabled() {
    fn app() -> Element {
        use_dnd_provider::<String>();
        rsx! {
            Draggable::<String> { payload: "a".to_string(), disabled: true, "item" }
        }
    }
    let html = run(app);
    assert!(html.contains(r#"data-disabled="true""#), "missing: {html}");
}

#[test]
fn state_attributes_present_mid_drag() {
    fn app() -> Element {
        let mut dnd = use_dnd_provider::<String>();
        dnd.start(
            "x".to_string(),
            None,
            Point::new(1.0, 1.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        dnd.enter(ZoneId::new(9));
        rsx! {
            // the dragged payload lights up; the other one doesn't
            Draggable::<String> { payload: "x".to_string(), "dragged" }
            Draggable::<String> { payload: "y".to_string(), "bystander" }
            // hovered zone: data-active + data-over; other zone: active only
            DropZone::<String> { id: ZoneId::new(9), on_drop: move |_: DropOutcome<String>| {}, "over" }
            DropZone::<String> { id: ZoneId::new(10), on_drop: move |_: DropOutcome<String>| {}, "idle" }
            // a zone that rejects the payload stays dark entirely
            DropZone::<String> {
                id: ZoneId::new(11),
                accepts: move |_: String| false,
                on_drop: move |_: DropOutcome<String>| {},
                "reject"
            }
        }
    }
    let html = run(app);
    assert_eq!(
        html.matches(r#"data-dragging="true""#).count(),
        1,
        "exactly the dragged payload's wrapper lights up: {html}"
    );
    assert_eq!(
        html.matches(r#"data-over="true""#).count(),
        1,
        "exactly the hovered zone is over: {html}"
    );
    assert_eq!(
        html.matches(r#"data-active="true""#).count(),
        2,
        "both accepting zones are active, the rejecting one is not: {html}"
    );
}

// --- class forwarding & style merging ------------------------------------

#[test]
fn forwarded_attributes_cannot_replace_component_invariants() {
    fn app() -> Element {
        let mut dnd = use_dnd_provider::<u8>();
        dnd.start(
            1,
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        rsx! {
            Draggable::<u8> {
                payload: 1,
                role: "link",
                tabindex: -1_i64,
                "data-dragging": "caller-dragging",
                "aria-roledescription": "caller-desc",
                "drag"
            }
            DropZone::<u8> {
                id: ZoneId::new(42),
                "data-active": "caller-value",
                on_drop: move |_| {},
                "drop"
            }
        }
    }

    let html = run(app);
    // Explicit ARIA role and Tab stop are caller-owned (e.g. listbox options or roving tabindex).
    assert!(
        html.contains(r#"role="link""#) && !html.contains(r#"role="button""#),
        "caller draggable role was not preserved: {html}"
    );
    assert!(
        html.contains("tabindex=-1") && !html.contains("tabindex=0"),
        "caller tabindex was not preserved: {html}"
    );
    // Component-owned state markers and roledescription remain protected invariants.
    assert!(
        html.contains(r#"data-dragging="true""#) && !html.contains("caller-dragging"),
        "draggable state marker replaced: {html}"
    );
    assert!(
        html.contains(r#"aria-roledescription="draggable""#) && !html.contains("caller-desc"),
        "draggable aria-roledescription replaced: {html}"
    );
    assert!(
        html.contains(r#"data-active="true""#) && !html.contains("caller-value"),
        "drop-zone state marker replaced: {html}"
    );
}

#[test]
fn drag_overlay_forwards_class_and_merges_style() {
    fn app() -> Element {
        let mut dnd = use_dnd_provider::<String>();
        dnd.start(
            "x".to_string(),
            None,
            Point::new(10.0, 20.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        rsx! {
            DragOverlay::<String> {
                class: "rotate-3 shadow-xl",
                style: "opacity: 0.9;",
                "ghost"
            }
        }
    }
    let html = run(app);
    assert!(
        html.contains(r#"class="rotate-3 shadow-xl""#),
        "class missing: {html}"
    );
    // Functional positioning survives the user style, which is appended.
    assert!(html.contains("position: fixed"), "positioning lost: {html}");
    assert!(html.contains("opacity: 0.9"), "user style lost: {html}");
}

#[test]
fn draggable_merges_user_style_with_touch_action() {
    fn app() -> Element {
        use_dnd_provider::<String>();
        rsx! {
            Draggable::<String> {
                payload: "x".to_string(),
                style: "background: red;",
                "item"
            }
        }
    }
    let html = run(app);
    // User styling remains present, while the drag sensor's behavior-critical
    // touch declarations are emitted last.
    assert!(
        html.contains("touch-action: pan-y"),
        "touch-action must survive a user style: {html}"
    );
    assert!(
        html.contains("background: red; touch-action: pan-y"),
        "touch behavior must follow the user style: {html}"
    );
}

#[test]
fn dioxus_style_properties_cannot_replace_drag_or_flip_invariants() {
    fn app() -> Element {
        use_dnd_provider::<String>();
        rsx! {
            Draggable::<String> {
                payload: "x".to_string(),
                touch_action: "auto",
                user_select: "text",
                background_color: "red",
                "drag"
            }
            FlipItem {
                epoch: 0,
                transform: "scale(9)",
                transition: "none",
                opacity: "0.5",
                "flip"
            }
        }
    }

    let html = run(app);
    assert!(
        html.contains("touch-action: pan-y pinch-zoom"),
        "drag touch ownership missing: {html}"
    );
    assert!(!html.contains("touch-action:auto"), "caller won: {html}");
    assert!(!html.contains("user-select:text"), "caller won: {html}");
    assert!(
        html.contains("background-color:red"),
        "user style lost: {html}"
    );
    assert!(
        html.contains("transform: none"),
        "FLIP transform lost: {html}"
    );
    assert!(!html.contains("scale(9)"), "caller replaced FLIP: {html}");
    assert!(html.contains("opacity:0.5"), "unrelated style lost: {html}");
}

#[test]
fn draggable_touch_immediate_restores_touch_action_none() {
    fn app() -> Element {
        use_dnd_provider::<String>();
        rsx! {
            Draggable::<String> {
                payload: "x".to_string(),
                touch: TouchSense::Immediate,
                "item"
            }
        }
    }
    let html = run(app);
    assert!(
        html.contains("touch-action: none"),
        "Immediate must own the touch surface outright: {html}"
    );
}

#[test]
fn draggable_does_not_render_native_attrs() {
    fn app() -> Element {
        use_dnd_provider::<String>();
        rsx! {
            Draggable::<String> {
                payload: "x".to_string(),
                "item"
            }
        }
    }
    let html = run(app);
    assert!(
        !html.contains("draggable=true") && !html.contains("draggable=false"),
        "in-app draggables should not render native drag attrs: {html}"
    );
}

#[test]
fn sortable_and_selectable_draggables_do_not_render_native_attrs() {
    fn app() -> Element {
        rsx! {
            SortableProvider::<String> {
                SortableGroup::<String> {
                    id: SortableGroupId::new(1),
                    on_reorder: move |_| {},
                    SortableItem::<String> {
                        id: "sortable-default".to_string(),
                        position: 0,
                        "sortable-default"
                    }
                }
            }
        }
    }
    let html = run(app);
    assert!(
        !html.contains("draggable=true") && !html.contains("draggable=false"),
        "SortableItem should not render native drag attrs: {html}"
    );

    fn selectable_app() -> Element {
        let selection = use_selection::<u32>();
        use_dnd_provider::<Vec<u32>>();
        rsx! {
            SelectableDraggable::<u32> {
                item: 1,
                selection,
                "select-default"
            }
        }
    }
    let html = run(selectable_app);
    assert!(
        !html.contains("draggable=true") && !html.contains("draggable=false"),
        "SelectableDraggable should not render native drag attrs: {html}"
    );
}

// --- Rect refresh channel --------------------------------------------------
//
// One type-erased "re-measure your zones" channel per provider *tree*:
// nested providers inherit the outermost channel instead of creating their
// own, so a scroll surface anywhere below reaches every registry with one
// handle - and a provider unmounting takes its thunk with it.

#[derive(Clone, Props)]
struct RefreshChannelProps {
    phase: Shared<u8>,
    observed: Shared<Vec<(u8, usize)>>,
}

impl PartialEq for RefreshChannelProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.phase, &other.phase) && Arc::ptr_eq(&self.observed, &other.observed)
    }
}

fn refresh_channel_app(props: RefreshChannelProps) -> Element {
    let phase = *props.phase.lock().unwrap();
    let observed = props.observed.clone();
    rsx! {
        DndProvider::<u8> {
            if phase == 0 {
                DndProvider::<u16> {
                    InnerRefreshProbe {}
                }
            }
            OuterRefreshProbe { phase, observed }
        }
    }
}

#[component]
fn InnerRefreshProbe() -> Element {
    // Seen from inside the nested provider: the same shared channel, with
    // one thunk per provider. A per-provider channel would read 1 here.
    let bus = use_rect_refresh();
    assert_eq!(bus.len(), 2, "nested providers must share one channel");
    rsx! { div {} }
}

#[derive(Clone, Props)]
struct OuterRefreshProbeProps {
    phase: u8,
    observed: Shared<Vec<(u8, usize)>>,
}

impl PartialEq for OuterRefreshProbeProps {
    fn eq(&self, other: &Self) -> bool {
        self.phase == other.phase && Arc::ptr_eq(&self.observed, &other.observed)
    }
}

#[allow(non_snake_case)]
fn OuterRefreshProbe(props: OuterRefreshProbeProps) -> Element {
    let bus = use_rect_refresh();
    props
        .observed
        .lock()
        .unwrap()
        .push((props.phase, bus.len()));
    // Pinging is always safe, dragging or not - idle thunks are no-ops.
    bus.refresh_all();
    rsx! { div {} }
}

#[test]
fn rect_refresh_channel_is_shared_and_unregisters_on_unmount() {
    let phase = Arc::new(Mutex::new(0u8));
    let observed: Shared<Vec<(u8, usize)>> = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        refresh_channel_app,
        RefreshChannelProps {
            phase: phase.clone(),
            observed: observed.clone(),
        },
    );

    dom.rebuild_in_place();
    assert_eq!(
        observed.lock().unwrap().last(),
        Some(&(0, 2)),
        "both providers registered on one channel"
    );

    // Unmount the inner provider; its thunk must leave the channel.
    *phase.lock().unwrap() = 1;
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    // One more settled pass so the probe observes the post-unmount state.
    *phase.lock().unwrap() = 2;
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    assert_eq!(
        observed.lock().unwrap().last(),
        Some(&(2, 1)),
        "the unmounted provider's thunk is gone"
    );
}

// --- Reduced motion: animated components honor the OS preference -----------

/// Every component that animates via inline transitions marks its moving
/// element with `data-dnd-motion` and renders (once per subtree) a
/// stylesheet that collapses those transitions under
/// `prefers-reduced-motion: reduce`.
#[test]
fn animated_components_ship_the_reduced_motion_override() {
    fn app() -> Element {
        rsx! {
            SortableList {
                len: 2,
                on_sort: move |_| {},
                render: move |_| rsx! { "row" },
            }
        }
    }
    let html = run(app);
    assert_eq!(
        html.matches("prefers-reduced-motion").count(),
        1,
        "one override stylesheet: {html}"
    );
    assert_eq!(
        html.matches("data-dnd-motion=true").count(),
        2,
        "every row is marked: {html}"
    );
    // The sheet must hide itself inline: the UA's `style { display: none }`
    // has zero specificity, so an app rule like `.list > * { display: flex }`
    // would otherwise paint the CSS source as visible text (seen in the
    // gallery). An inline declaration outranks any selector.
    assert!(
        html.contains(r#"<style style="display: none;">"#),
        "stylesheet must be inline-hidden: {html}"
    );

    // FlipItems nested under a grid inherit the grid's stylesheet instead
    // of rendering their own.
    fn grid_app() -> Element {
        rsx! {
            SortableGrid {
                len: 2,
                cols: 2,
                on_sort: move |_| {},
                render: move |ix: usize| rsx! {
                    FlipItem { epoch: 0, "tile {ix}" }
                },
            }
        }
    }
    let html = run(grid_app);
    assert_eq!(
        html.matches("prefers-reduced-motion").count(),
        1,
        "grid anchors one stylesheet for its FlipItems: {html}"
    );
    assert_eq!(
        html.matches("data-dnd-motion=true").count(),
        4,
        "each grid tile wrapper and nested FlipItem is marked: {html}"
    );
}

// --- RTL: keyboard order follows the visual right-to-left flow -------------

/// With `Direction::Rtl`, spatial ordering within a row runs right-to-left,
/// so keyboard stepping visits zones in the order an RTL reader sees them.
/// The vertical order (top rows first) never changes.
#[test]
fn rtl_spatial_order_follows_reading_direction() {
    fn app() -> Element {
        use_dnd_provider::<u32>();
        let mut reg = use_zone_registry::<u32>();

        let record = |id: u32, x: f64, y: f64| {
            let mut record = ZoneRecord::<u32>::new(ZoneId::new(id), Callback::new(|_| {}));
            record.rect = Some(Rect::new(x, y, 40.0, 40.0));
            record
        };
        // One row of three zones, then one zone on a second row.
        reg.register(record(1, 0.0, 0.0));
        reg.register(record(2, 50.0, 0.0));
        reg.register(record(3, 100.0, 0.0));
        reg.register(record(4, 0.0, 100.0));

        // LTR: left-to-right within the row, then the next row.
        assert_eq!(reg.direction(), Direction::Ltr);
        assert_eq!(
            reg.step_zone_query(None, &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(1))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(1)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(2))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(3)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(4))
        );

        // RTL: the rightmost zone comes first; rows still top-to-bottom.
        reg.set_direction(Direction::Rtl);
        assert_eq!(
            reg.step_zone_query(None, &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(3))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(3)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(2))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(2)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(1))
        );
        assert_eq!(
            reg.step_zone_query(Some(ZoneId::new(1)), &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(4))
        );
        // Sibling stepping (the arrow-key path) mirrors the same way.
        assert_eq!(
            reg.step_sibling_query(None, &DropQuery::new(0), Step::Next),
            Some(ZoneId::new(3))
        );

        rsx! { div {} }
    }
    run(app);
}

/// The `dir` prop on `DndProvider` reaches the registry.
#[test]
fn provider_dir_prop_sets_registry_direction() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u8> {
                dir: Direction::Rtl,
                DirProbe {}
            }
        }
    }
    #[component]
    fn DirProbe() -> Element {
        assert_eq!(use_zone_registry::<u8>().direction(), Direction::Rtl);
        rsx! { div {} }
    }
    run(app);
}

/// Self-contained components need no DndProvider, so `AutoScroll` anchors
/// the rect-refresh channel itself when it's the outermost participant -
/// a `SortableList` (and `SortableGrid`) inside joins it, which is what
/// lets autoscrolled sortables re-measure mid-drag.
#[test]
fn autoscroll_anchors_the_refresh_channel_for_sortables() {
    fn app() -> Element {
        rsx! {
            AutoScroll {
                SortableList {
                    len: 3,
                    on_sort: move |_| {},
                    render: move |ix: usize| rsx! { "row {ix}" },
                }
                SortableGrid {
                    len: 4,
                    cols: 2,
                    on_sort: move |_| {},
                    render: move |ix: usize| rsx! { "tile {ix}" },
                }
                ChannelProbe {}
            }
        }
    }
    #[component]
    fn ChannelProbe() -> Element {
        let bus = try_use_context::<RectRefresh>().expect("AutoScroll anchors a channel");
        assert_eq!(bus.len(), 2, "the list and the grid each joined");
        // Pinging with no drag in flight is a no-op, not a panic.
        bus.refresh_all();
        rsx! { div {} }
    }
    run(app);
}

// --- Bridge zones: one box registered in two type-worlds ------------------
//
// The documented cross-type pattern (README "Mixing payload types", the
// gallery's Standup page): zone ids are process-global while registries are
// per-type, so one element registers the *same* ZoneId in two registries
// and fans one DOM measurement into both provider-owned geometry records.
// These tests pin the crate invariants that pattern depends on.

#[derive(Clone, Props)]
struct BridgeProps {
    ticket_drops: Shared<Vec<&'static str>>,
    person_drops: Shared<Vec<u32>>,
}

impl PartialEq for BridgeProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.ticket_drops, &other.ticket_drops)
            && Arc::ptr_eq(&self.person_drops, &other.person_drops)
    }
}

fn bridge_app(props: BridgeProps) -> Element {
    use_dnd_provider::<&'static str>();
    use_dnd_provider::<u32>();
    let mut reg_a = use_zone_registry::<&'static str>();
    let mut reg_b = use_zone_registry::<u32>();

    let id = ZoneId::new(500);
    let ticket_drops = props.ticket_drops.clone();
    let person_drops = props.person_drops.clone();
    use_hook(move || {
        let mut tickets = ZoneRecord::new(
            id,
            Callback::new(move |o: DropOutcome<&'static str>| {
                ticket_drops.lock().unwrap().push(o.payload)
            }),
        );
        tickets.label = Some("agenda".into());
        reg_a.register(tickets);
        let mut people = ZoneRecord::new(
            id,
            Callback::new(move |o: DropOutcome<u32>| person_drops.lock().unwrap().push(o.payload)),
        );
        people.label = Some("agenda".into());
        reg_b.register(people);
    });

    rsx! {
        BridgeProbe {}
    }
}

#[component]
fn BridgeProbe() -> Element {
    let mut reg_a = use_zone_registry::<&'static str>();
    let mut reg_b = use_zone_registry::<u32>();
    let id = ZoneId::new(500);

    // The same id resolves in both worlds.
    assert!(reg_a.contains(id) && reg_b.contains(id));

    // The element's mount callback fans one measurement into both worlds;
    // each registry owns its copy and both hit-test the same box.
    let rect = Rect::new(0.0, 0.0, 100.0, 50.0);
    reg_a.set_rect(id, rect);
    reg_b.set_rect(id, rect);
    assert_eq!(
        reg_b.cached_rect(id),
        Some(Rect::new(0.0, 0.0, 100.0, 50.0)),
    );
    let p = Point::new(10.0, 10.0);
    assert_eq!(reg_a.hit_test(p), Some(id));
    assert_eq!(reg_b.hit_test(p), Some(id));
    assert_eq!(
        reg_a
            .resolve(&DropQuery::new("ticket"), p, None, 48.0)
            .map(|(zone, _)| zone),
        Some(id)
    );
    assert_eq!(
        reg_b
            .resolve(&DropQuery::new(7), p, None, 48.0)
            .map(|(zone, _)| zone),
        Some(id)
    );

    // Keyboard navigation lists the bridge among each world's own zones.
    assert_eq!(
        reg_a.step_zone_query(None, &DropQuery::new("ticket"), Step::Next),
        Some(id)
    );
    assert_eq!(
        reg_b.step_zone_query(None, &DropQuery::new(7), Step::Next),
        Some(id)
    );

    // Each drop is delivered through its own typed callback.
    let outcome_a = DropOutcome::new("ship it", id)
        .with_client(p)
        .with_element(p);
    reg_a.get(id).unwrap().on_drop.call(outcome_a);
    let outcome_b = DropOutcome::new(7u32, id)
        .with_mode(DragMode::Keyboard)
        .with_client(p)
        .with_element(p);
    reg_b.get(id).unwrap().on_drop.call(outcome_b);

    // The registrations are independent: leaving one world doesn't touch
    // the other.
    reg_a.unregister(id);
    assert!(!reg_a.contains(id));
    assert!(reg_b.contains(id));

    rsx! { div {} }
}

#[test]
fn bridge_zone_same_id_in_two_registries_stays_typed() {
    let ticket_drops = Arc::new(Mutex::new(Vec::new()));
    let person_drops = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        bridge_app,
        BridgeProps {
            ticket_drops: ticket_drops.clone(),
            person_drops: person_drops.clone(),
        },
    );
    dom.rebuild_in_place();

    // One drop per world, each through its own callback - no crossover.
    assert_eq!(*ticket_drops.lock().unwrap(), vec!["ship it"]);
    assert_eq!(*person_drops.lock().unwrap(), vec![7]);
}

// The packaged form of the same pattern: `BridgeDropZone<A, B>` registers
// itself in both worlds with per-world acceptance and typed callbacks.

fn bridge_component_app(props: BridgeProps) -> Element {
    let ticket_drops = props.ticket_drops.clone();
    let person_drops = props.person_drops.clone();
    rsx! {
        DndProvider::<&'static str> {
            DndProvider::<u32> {
                BridgeDropZone::<&'static str, u32> {
                    id: ZoneId::new(600),
                    label: "agenda",
                    accepts_a: move |t: &'static str| t != "done",
                    on_drop_a: move |o: DropOutcome<&'static str>| {
                        ticket_drops.lock().unwrap().push(o.payload)
                    },
                    on_drop_b: move |o: DropOutcome<u32>| {
                        person_drops.lock().unwrap().push(o.payload)
                    },
                    "agenda"
                }
                BridgeComponentProbe {}
            }
        }
    }
}

#[component]
fn BridgeComponentProbe() -> Element {
    let reg_a = use_zone_registry::<&'static str>();
    let reg_b = use_zone_registry::<u32>();
    let id = ZoneId::new(600);

    // One component, registered in both worlds, label synced to each.
    assert!(reg_a.contains(id) && reg_b.contains(id));
    let rec_a = reg_a.get(id).expect("registered in world A");
    let rec_b = reg_b.get(id).expect("registered in world B");
    assert_eq!(rec_a.label.as_deref(), Some("agenda"));
    assert_eq!(rec_b.label.as_deref(), Some("agenda"));

    // Per-world acceptance: world A filters, world B takes everything.
    assert!(rec_a.accepts_payload(&"fix the ghost"));
    assert!(!rec_a.accepts_payload(&"done"));
    assert!(rec_b.accepts_payload(&7));
    // Keyboard navigation honors it too: a rejected payload finds no zone.
    assert_eq!(
        reg_a.step_zone_query(None, &DropQuery::new("fix the ghost"), Step::Next),
        Some(id)
    );
    assert_eq!(
        reg_a.step_zone_query(None, &DropQuery::new("done"), Step::Next),
        None
    );

    // Each drop is delivered through its own typed callback.
    let p = Point::new(5.0, 5.0);
    rec_a.on_drop.call(
        DropOutcome::new("fix the ghost", id)
            .with_client(p)
            .with_element(p),
    );
    rec_b.on_drop.call(
        DropOutcome::new(7u32, id)
            .with_mode(DragMode::Keyboard)
            .with_client(p)
            .with_element(p),
    );

    rsx! { div {} }
}

#[test]
fn bridge_drop_zone_component_registers_both_worlds_with_per_world_accepts() {
    let ticket_drops = Arc::new(Mutex::new(Vec::new()));
    let person_drops = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        bridge_component_app,
        BridgeProps {
            ticket_drops: ticket_drops.clone(),
            person_drops: person_drops.clone(),
        },
    );
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    assert_eq!(*ticket_drops.lock().unwrap(), vec!["fix the ghost"]);
    assert_eq!(*person_drops.lock().unwrap(), vec![7]);
    // Idle: neither styling hook is present.
    assert!(
        !html.contains("data-active"),
        "idle zone must not be active: {html}"
    );
    assert!(
        !html.contains("data-over"),
        "idle zone must not be over: {html}"
    );
}

#[derive(Clone, Props)]
struct DynamicBridgeAcceptsProps {
    allowed: Shared<bool>,
    observed: Shared<Vec<bool>>,
}

impl PartialEq for DynamicBridgeAcceptsProps {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.allowed, &other.allowed) && Arc::ptr_eq(&self.observed, &other.observed)
    }
}

fn dynamic_bridge_accepts_app(props: DynamicBridgeAcceptsProps) -> Element {
    let allowed = *props.allowed.lock().unwrap();
    rsx! {
        DndProvider::<u8> {
            DndProvider::<u16> {
                BridgeDropZone::<u8, u16> {
                    id: ZoneId::new(601),
                    accepts_a: move |_: u8| allowed,
                    on_drop_a: move |_: DropOutcome<u8>| {},
                    on_drop_b: move |_: DropOutcome<u16>| {},
                }
                DynamicBridgeAcceptsProbe { allowed, observed: props.observed }
            }
        }
    }
}

#[derive(Clone, Props)]
struct DynamicBridgeAcceptsProbeProps {
    allowed: bool,
    observed: Shared<Vec<bool>>,
}

impl PartialEq for DynamicBridgeAcceptsProbeProps {
    fn eq(&self, other: &Self) -> bool {
        self.allowed == other.allowed && Arc::ptr_eq(&self.observed, &other.observed)
    }
}

#[allow(non_snake_case)]
fn DynamicBridgeAcceptsProbe(props: DynamicBridgeAcceptsProbeProps) -> Element {
    let registry = use_zone_registry::<u8>();
    let accepted = registry
        .acceptable_query(&DropQuery::new(7))
        .iter()
        .any(|zone| zone.id == ZoneId::new(601));
    props.observed.lock().unwrap().push(accepted);
    assert_eq!(accepted, props.allowed);
    rsx! {}
}

#[test]
fn bridge_registry_delivery_follows_live_acceptance_policy() {
    let allowed = Arc::new(Mutex::new(false));
    let observed = Arc::new(Mutex::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        dynamic_bridge_accepts_app,
        DynamicBridgeAcceptsProps {
            allowed: allowed.clone(),
            observed: observed.clone(),
        },
    );
    dom.rebuild_in_place();

    *allowed.lock().unwrap() = true;
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);

    assert_eq!(*observed.lock().unwrap(), vec![false, true]);
}

// The generated form for N > 2: `bridge_drop_zone!` expands the same recipe
// to any list of payload worlds - here three - with per-world acceptance
// and typed callbacks, no `dyn Any` anywhere.

dioxus_dnd::bridge_drop_zone!(TriBridgeZone {
    (&'static str, accepts_ticket, on_drop_ticket),
    (u32, accepts_person, on_drop_person),
    (i8, accepts_alert, on_drop_alert),
});

static TRI_TICKETS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
static TRI_PEOPLE: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static TRI_ALERTS: Mutex<Vec<i8>> = Mutex::new(Vec::new());

thread_local! {
    static DYNAMIC_TRI_ID: RefCell<Option<Signal<ZoneId>>> = const { RefCell::new(None) };
    static DYNAMIC_TRI_REGISTRY: RefCell<Option<ZoneRegistry<&'static str>>> = const { RefCell::new(None) };
    static DYNAMIC_BRIDGE_PARENT: RefCell<Option<ZoneId>> = const { RefCell::new(None) };
}

const DYNAMIC_TRI_CHILD: ZoneId = ZoneId::new(704);

fn tri_bridge_app() -> Element {
    rsx! {
        DndProvider::<&'static str> {
            DndProvider::<u32> {
                DndProvider::<i8> {
                    TriBridgeZone {
                        id: ZoneId::new(700),
                        label: "agenda",
                        accepts_ticket: move |t: &'static str| t != "done",
                        on_drop_ticket: move |o: DropOutcome<&'static str>| {
                            TRI_TICKETS.lock().unwrap().push(o.payload)
                        },
                        on_drop_person: move |o: DropOutcome<u32>| {
                            TRI_PEOPLE.lock().unwrap().push(o.payload)
                        },
                        on_drop_alert: move |o: DropOutcome<i8>| {
                            TRI_ALERTS.lock().unwrap().push(o.payload)
                        },
                        "agenda"
                    }
                    TriBridgeProbe {}
                }
            }
        }
    }
}

#[component]
fn TriBridgeProbe() -> Element {
    let mut reg_a = use_zone_registry::<&'static str>();
    let mut reg_b = use_zone_registry::<u32>();
    let mut reg_c = use_zone_registry::<i8>();
    let id = ZoneId::new(700);

    // One component, registered in all three worlds, label synced to each.
    assert!(reg_a.contains(id) && reg_b.contains(id) && reg_c.contains(id));
    for label in [
        reg_a.get(id).unwrap().label.clone(),
        reg_b.get(id).unwrap().label.clone(),
        reg_c.get(id).unwrap().label.clone(),
    ] {
        assert_eq!(label.as_deref(), Some("agenda"));
    }

    // Per-world acceptance: the ticket world filters, the others take all.
    let rec_a = reg_a.get(id).unwrap();
    assert!(rec_a.accepts_payload(&"fix the ghost"));
    assert!(!rec_a.accepts_payload(&"done"));
    assert!(reg_c.get(id).unwrap().accepts_payload(&-3i8));

    // The element's mount callback fans one measurement into all three
    // provider-owned records.
    let rect = Rect::new(0.0, 0.0, 80.0, 40.0);
    reg_a.set_rect(id, rect);
    reg_b.set_rect(id, rect);
    reg_c.set_rect(id, rect);
    let p = Point::new(5.0, 5.0);
    assert_eq!(reg_a.hit_test(p), Some(id));
    assert_eq!(reg_b.hit_test(p), Some(id));
    assert_eq!(reg_c.hit_test(p), Some(id));

    // Each drop is delivered through its own typed callback.
    rec_a.on_drop.call(
        DropOutcome::new("fix the ghost", id)
            .with_client(p)
            .with_element(p),
    );
    reg_b.get(id).unwrap().on_drop.call(
        DropOutcome::new(7u32, id)
            .with_mode(DragMode::Keyboard)
            .with_client(p)
            .with_element(p),
    );
    reg_c
        .get(id)
        .unwrap()
        .on_drop
        .call(DropOutcome::new(-3i8, id).with_client(p).with_element(p));

    rsx! { div {} }
}

#[test]
fn bridge_drop_zone_macro_registers_three_worlds_with_typed_callbacks() {
    TRI_TICKETS.lock().unwrap().clear();
    TRI_PEOPLE.lock().unwrap().clear();
    TRI_ALERTS.lock().unwrap().clear();
    let mut dom = VirtualDom::new(tri_bridge_app);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    assert_eq!(*TRI_TICKETS.lock().unwrap(), vec!["fix the ghost"]);
    assert_eq!(*TRI_PEOPLE.lock().unwrap(), vec![7]);
    assert_eq!(*TRI_ALERTS.lock().unwrap(), vec![-3]);
    // Idle: neither styling hook is present.
    assert!(
        !html.contains("data-active"),
        "idle zone must not be active: {html}"
    );
    assert!(
        !html.contains("data-over"),
        "idle zone must not be over: {html}"
    );
}

fn dynamic_tri_bridge_app() -> Element {
    let id = use_signal(|| ZoneId::new(701));
    use_hook(move || DYNAMIC_TRI_ID.with_borrow_mut(|slot| *slot = Some(id)));
    rsx! {
        DndProvider::<&'static str> {
            DndProvider::<u32> {
                DndProvider::<i8> {
                    TriBridgeZone {
                        id: id(),
                        on_drop_ticket: move |_: DropOutcome<&'static str>| {},
                        on_drop_person: move |_: DropOutcome<u32>| {},
                        on_drop_alert: move |_: DropOutcome<i8>| {},
                        DynamicBridgeParentProbe {}
                        DropZone::<&'static str> {
                            id: DYNAMIC_TRI_CHILD,
                            on_drop: move |_: DropOutcome<&'static str>| {},
                            DynamicTriProbe {}
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DynamicBridgeParentProbe() -> Element {
    let parent = dioxus_dnd::core::use_parent_zone();
    DYNAMIC_BRIDGE_PARENT.with_borrow_mut(|slot| *slot = parent);
    rsx! {}
}

#[component]
fn DynamicTriProbe() -> Element {
    let registry = use_zone_registry::<&'static str>();
    use_hook(move || DYNAMIC_TRI_REGISTRY.with_borrow_mut(|slot| *slot = Some(registry)));
    rsx! {}
}

#[test]
fn bridge_macro_remounts_nested_context_when_its_id_changes() {
    let mut dom = VirtualDom::new(dynamic_tri_bridge_app);
    dom.rebuild_in_place();
    let registry = DYNAMIC_TRI_REGISTRY.with_borrow(|slot| slot.expect("nested probe mounted"));
    assert_eq!(
        dom.in_runtime(|| registry.get(DYNAMIC_TRI_CHILD).and_then(|zone| zone.parent)),
        Some(ZoneId::new(701))
    );

    let mut id = DYNAMIC_TRI_ID.with_borrow(|slot| slot.expect("dynamic id captured"));
    dom.in_runtime(|| id.set(ZoneId::new(702)));
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }

    assert!(!dom.in_runtime(|| registry.contains(ZoneId::new(701))));
    assert!(dom.in_runtime(|| registry.contains(ZoneId::new(702))));
    assert_eq!(
        DYNAMIC_BRIDGE_PARENT.with_borrow(|parent| *parent),
        Some(ZoneId::new(702)),
        "the bridge boundary must publish its current id"
    );
    assert_eq!(
        dom.in_runtime(|| registry.get(DYNAMIC_TRI_CHILD).and_then(|zone| zone.parent)),
        Some(ZoneId::new(702))
    );
}

thread_local! {
    static DYNAMIC_ID_MOUNTS: Cell<usize> = const { Cell::new(0) };
    static DYNAMIC_ID_PHASE: RefCell<Option<Signal<bool>>> = const { RefCell::new(None) };
    static DYNAMIC_CANVAS_REGISTRY: RefCell<Option<ZoneRegistry<u16>>> = const { RefCell::new(None) };
    static DYNAMIC_SORTABLE_ID_REGISTRY: RefCell<Option<ZoneRegistry<SortablePayload<u32>>>> = const { RefCell::new(None) };
}

fn dynamic_identity_app() -> Element {
    let phase = use_signal(|| false);
    use_hook(move || DYNAMIC_ID_PHASE.with_borrow_mut(|slot| *slot = Some(phase)));
    let second = phase();
    let drag_id = if second {
        DragId::new(802)
    } else {
        DragId::new(801)
    };
    let canvas_id = if second {
        ZoneId::new(812)
    } else {
        ZoneId::new(811)
    };
    let group_id = SortableGroupId::new(if second { 32 } else { 31 });
    rsx! {
        DndProvider::<u8> {
            Draggable::<u8> { payload: 1, drag_id, DynamicIdentityMountProbe {} }
        }
        DndProvider::<u16> {
            CanvasDropZone::<u16> {
                id: canvas_id,
                on_drop: move |_| {},
                DynamicCanvasIdentityProbe {}
            }
        }
        SortableProvider::<u32> {
            SortableGroup::<u32> {
                id: group_id,
                on_reorder: move |_| {},
                DynamicSortableIdentityProbe {}
            }
        }
    }
}

#[component]
fn DynamicIdentityMountProbe() -> Element {
    use_hook(|| DYNAMIC_ID_MOUNTS.with(|mounts| mounts.set(mounts.get() + 1)));
    rsx! {}
}

#[component]
fn DynamicCanvasIdentityProbe() -> Element {
    let registry = use_zone_registry::<u16>();
    use_hook(move || DYNAMIC_CANVAS_REGISTRY.with_borrow_mut(|slot| *slot = Some(registry)));
    rsx! {}
}

#[component]
fn DynamicSortableIdentityProbe() -> Element {
    let registry = use_zone_registry::<SortablePayload<u32>>();
    use_hook(move || {
        DYNAMIC_SORTABLE_ID_REGISTRY.with_borrow_mut(|slot| *slot = Some(registry));
    });
    rsx! {}
}

#[test]
fn public_identity_props_replace_their_keyed_dioxus_instances() {
    DYNAMIC_ID_MOUNTS.with(|mounts| mounts.set(0));
    let mut dom = VirtualDom::new(dynamic_identity_app);
    dom.rebuild_in_place();

    let canvas = DYNAMIC_CANVAS_REGISTRY.with_borrow(|slot| slot.expect("canvas registry"));
    let sortable =
        DYNAMIC_SORTABLE_ID_REGISTRY.with_borrow(|slot| slot.expect("sortable registry"));
    assert!(dom.in_runtime(|| canvas.contains(ZoneId::new(811))));
    let first_group_zone = dom.in_runtime(|| sortable.records()[0].id);

    let mut phase = DYNAMIC_ID_PHASE.with_borrow(|slot| slot.expect("identity phase signal"));
    dom.in_runtime(|| phase.set(true));
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }

    let canvas_ids = dom.in_runtime(|| {
        canvas
            .records()
            .into_iter()
            .map(|record| record.id)
            .collect::<Vec<_>>()
    });
    assert_eq!(canvas_ids, [ZoneId::new(812)]);
    let group_records = dom.in_runtime(|| sortable.records());
    assert_eq!(group_records.len(), 1);
    assert_ne!(group_records[0].id, first_group_zone);
    assert_eq!(DYNAMIC_ID_MOUNTS.with(Cell::get), 2);
}

// --- Headless test driver: dioxus_dnd::test ---------------------------------

/// The full pointer arc through the driver: pick up, hover (with the
/// data-attributes users style reacting mid-flight), release, handler runs
/// with the production outcome.
#[test]
fn drag_sim_drives_a_full_pointer_arc() {
    static LANDED: Mutex<Vec<(String, Option<ZoneId>)>> = Mutex::new(Vec::new());

    fn app() -> Element {
        rsx! {
            DndProvider::<String> {
                DragSimProbe::<String> {}
                DropZone::<String> {
                    id: ZoneId::new(71),
                    label: "Reading",
                    on_drop: move |o: DropOutcome<String>| {
                        LANDED.lock().unwrap().push((o.payload, o.from))
                    },
                    "reading"
                }
                DropZone::<String> {
                    id: ZoneId::new(72),
                    label: "Finished",
                    on_drop: move |o: DropOutcome<String>| {
                        LANDED.lock().unwrap().push((o.payload, o.from))
                    },
                    "finished"
                }
            }
        }
    }

    LANDED.lock().unwrap().clear();
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<String>();

    // Headless layout: the test owns the geometry.
    sim.place(&dom, ZoneId::new(71), Rect::new(0.0, 0.0, 100.0, 40.0));
    sim.place(&dom, ZoneId::new(72), Rect::new(0.0, 60.0, 100.0, 40.0));

    sim.pick_up_from(&dom, "book".to_string(), Some(ZoneId::new(71)));
    assert!(sim.dragging(&dom));
    rerender(&mut dom);
    assert!(
        dioxus_ssr::render(&dom).contains("data-active"),
        "zones lit on pickup"
    );

    sim.move_to(&dom, Point::new(50.0, 80.0));
    assert_eq!(sim.over(&dom), Some(ZoneId::new(72)));
    rerender(&mut dom);
    assert!(
        dioxus_ssr::render(&dom).contains("data-over"),
        "hovered zone highlighted"
    );

    assert_eq!(sim.release(&dom), Some(ZoneId::new(72)));
    assert!(!sim.dragging(&dom));
    rerender(&mut dom);
    assert!(
        !dioxus_ssr::render(&dom).contains("data-active"),
        "zones unlit after the drop"
    );
    assert_eq!(
        *LANDED.lock().unwrap(),
        vec![("book".to_string(), Some(ZoneId::new(71)))]
    );
}

/// Releases mirror the pointer gesture's forgiveness: a rejecting zone
/// under the pointer doesn't take the drop, a near miss within 48px snaps
/// to the closest acceptable zone, and a far miss cancels.
#[test]
fn drag_sim_release_respects_acceptance_and_snap() {
    static TAKEN: Mutex<Vec<u32>> = Mutex::new(Vec::new());

    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZoneId::new(73),
                    accepts: move |_p: u32| false,
                    on_drop: move |o: DropOutcome<u32>| TAKEN.lock().unwrap().push(o.payload),
                    "rejects"
                }
                DropZone::<u32> {
                    id: ZoneId::new(74),
                    on_drop: move |o: DropOutcome<u32>| TAKEN.lock().unwrap().push(o.payload),
                    "accepts"
                }
            }
        }
    }

    TAKEN.lock().unwrap().clear();
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<u32>();
    sim.place(&dom, ZoneId::new(73), Rect::new(0.0, 0.0, 100.0, 40.0));
    sim.place(&dom, ZoneId::new(74), Rect::new(0.0, 100.0, 100.0, 40.0));

    // Over the rejecting zone, 80px from the accepting one: cancels.
    sim.pick_up(&dom, 5);
    sim.move_to(&dom, Point::new(50.0, 20.0));
    assert_eq!(sim.release(&dom), None);
    assert!(!sim.dragging(&dom), "cancel reset the drag");
    assert!(TAKEN.lock().unwrap().is_empty());

    // In the gap, 20px from the accepting zone's edge: snaps to it.
    sim.pick_up(&dom, 5);
    sim.move_to(&dom, Point::new(50.0, 80.0));
    assert_eq!(sim.over(&dom), None, "gap hovers nothing");
    assert_eq!(sim.release(&dom), Some(ZoneId::new(74)), "48px snap");
    assert_eq!(*TAKEN.lock().unwrap(), vec![5]);
}

/// Release selection is acceptance-aware before delivery: a rejecting zone
/// later in registry order cannot mask an accepting overlapping target.
#[test]
fn drag_sim_release_falls_through_overlapping_rejector() {
    static TAKEN: Mutex<Vec<ZoneId>> = Mutex::new(Vec::new());

    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZoneId::new(83),
                    on_drop: move |_: DropOutcome<u32>| TAKEN.lock().unwrap().push(ZoneId::new(83)),
                    "accepts"
                }
                DropZone::<u32> {
                    id: ZoneId::new(84),
                    accepts: move |_: u32| false,
                    on_drop: move |_: DropOutcome<u32>| -> () {
                        panic!("rejecting zone received drop");
                    },
                    "rejects"
                }
            }
        }
    }

    TAKEN.lock().unwrap().clear();
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<u32>();
    let overlap = Rect::new(0.0, 0.0, 100.0, 40.0);
    sim.place(&dom, ZoneId::new(83), overlap);
    sim.place(&dom, ZoneId::new(84), overlap);

    sim.pick_up(&dom, 5);
    sim.move_to(&dom, Point::new(50.0, 20.0));
    assert_eq!(sim.release(&dom), Some(ZoneId::new(83)));
    assert_eq!(*TAKEN.lock().unwrap(), vec![ZoneId::new(83)]);
}

/// The one-line arc, and proof the driver ends in the production drop
/// path: the receiving zone's closest-edge enrichment and an explicit
/// copy effect both arrive in the outcome.
#[test]
fn simulate_drag_delivers_production_outcomes() {
    static GOT: Mutex<Vec<(u32, Option<Edge>, DropEffect)>> = Mutex::new(Vec::new());

    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZoneId::new(75),
                    edge: EdgeSet::Vertical,
                    on_drop: move |o: DropOutcome<u32>| {
                        GOT.lock().unwrap().push((o.payload, o.edge, o.effect))
                    },
                    "tray"
                }
            }
        }
    }

    GOT.lock().unwrap().clear();
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<u32>();
    sim.place(&dom, ZoneId::new(75), Rect::new(0.0, 0.0, 200.0, 50.0));

    // One line, low in the zone: lands with the edge the zone computed.
    let landed = simulate_drag(&mut dom, 9u32, None, &[Point::new(100.0, 45.0)]);
    assert_eq!(landed, Some(ZoneId::new(75)));

    // Granular arc with a forced copy effect.
    sim.pick_up(&dom, 10);
    sim.move_to(&dom, Point::new(100.0, 5.0));
    assert_eq!(
        sim.release_as(&dom, DropEffect::Copy),
        Some(ZoneId::new(75))
    );

    assert_eq!(
        *GOT.lock().unwrap(),
        vec![
            (9, Some(Edge::Bottom), DropEffect::Move),
            (10, Some(Edge::Top), DropEffect::Copy),
        ]
    );
}

// --- Debug overlay: the registry, drawn -------------------------------------

/// The overlay draws one outline per *measured* zone with its label and id,
/// marks the hovered zone and per-zone acceptance live during a drag, and
/// counts unmeasured zones in the status chip so absence is visible too.
#[test]
fn debug_overlay_draws_measured_zones_with_live_state() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> {
                    id: ZoneId::new(61),
                    label: "Inbox",
                    on_drop: move |_: DropOutcome<u32>| {},
                    "a"
                }
                DropZone::<u32> {
                    id: ZoneId::new(62),
                    label: "Archive",
                    accepts: move |_p: u32| false,
                    on_drop: move |_: DropOutcome<u32>| {},
                    "b"
                }
                DropZone::<u32> {
                    id: ZoneId::new(63),
                    label: "Unmeasured",
                    on_drop: move |_: DropOutcome<u32>| {},
                    "c"
                }
                DebugProbe {}
                DndDebugOverlay::<u32> {}
            }
        }
    }

    #[component]
    fn DebugProbe() -> Element {
        let mut reg = use_zone_registry::<u32>();
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            // Measure two zones; leave 63 rect-less.
            reg.set_rect(ZoneId::new(61), Rect::new(0.0, 0.0, 100.0, 40.0));
            reg.set_rect(ZoneId::new(62), Rect::new(0.0, 60.0, 100.0, 40.0));
            // A drag in flight, hovering Inbox.
            dnd.start(
                5,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            dnd.enter(ZoneId::new(61));
        });
        rsx! {
            div {}
        }
    }

    let html = run(app);
    // Hovered, accepting zone: outlined, marked over.
    assert!(
        html.contains(r#"data-debug-zone="61" data-over="true" data-accepts="true""#),
        "zone 61 over + accepting: {html}"
    );
    assert!(html.contains("Inbox #61 - over"), "labeled tag: {html}");
    // Rejecting zone: outlined, no over, acceptance false.
    assert!(
        html.contains(r#"data-debug-zone="62" data-accepts="false""#),
        "zone 62 rejects: {html}"
    );
    assert!(
        html.contains("Archive #62 - rejects"),
        "rejects tag: {html}"
    );
    // Unmeasured zone draws no outline but is counted.
    assert!(
        !html.contains(r#"data-debug-zone="63""#),
        "no rect, no outline: {html}"
    );
    assert!(
        html.contains("dragging - over zone 61"),
        "status chip: {html}"
    );
}

/// Idle: no acceptance markers, and the status chip reports the census.
#[test]
fn debug_overlay_idle_reports_census() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> {
                    id: ZoneId::new(64),
                    label: "Inbox",
                    on_drop: move |_: DropOutcome<u32>| {},
                    "a"
                }
                DndDebugOverlay::<u32> {}
            }
        }
    }
    let html = run(app);
    assert!(
        !html.contains("data-accepts"),
        "no drag, no acceptance: {html}"
    );
    assert!(!html.contains("data-over"), "no drag, no hover: {html}");
    assert!(
        html.contains("1 zones (1 unmeasured) - idle"),
        "census: {html}"
    );
}

// --- Localizable strings: the DndStrings context ---------------------------

/// Components read every phrase from the `DndStrings` context; providing
/// one whose closures read a locale swaps the whole voice. English stays
/// the built-in fallback when nothing is provided (pinned by the existing
/// `reorder_buttons_render_labels_and_edge_disabling` test).
#[test]
fn dnd_strings_context_swaps_the_locale() {
    use std::rc::Rc;

    #[derive(Clone, PartialEq, Props)]
    struct LocaleProps {
        locale: &'static str,
    }

    fn app(props: LocaleProps) -> Element {
        // A real app reads a signal (or an i18n crate) inside the closures;
        // the lookup happens per call, so a live switch re-renders readers.
        let locale = use_signal(|| props.locale);
        use_context_provider(|| DndStrings {
            move_up: Rc::new(move |name| match *locale.peek() {
                "es" => format!("Subir {name}"),
                _ => format!("Move {name} up"),
            }),
            move_down: Rc::new(move |name| match *locale.peek() {
                "es" => format!("Bajar {name}"),
                _ => format!("Move {name} down"),
            }),
            row: Rc::new(move |n| match *locale.peek() {
                "es" => format!("elemento {n}"),
                _ => format!("item {n}"),
            }),
            selection_count: Rc::new(move |n| match *locale.peek() {
                "es" => format!("{n} elementos"),
                _ => format!("{n} item(s)"),
            }),
            ..Default::default()
        });
        rsx! {
            ReorderButtons { index: 1, total: 3, on_sort: move |_| {} }
            DndProvider::<Vec<u32>> {
                SelectionBadgeProbe {}
                SelectionCount::<u32> {}
            }
        }
    }

    #[component]
    fn SelectionBadgeProbe() -> Element {
        let mut dnd = use_dnd::<Vec<u32>>();
        use_hook(move || {
            dnd.start(
                vec![7, 8, 9],
                None,
                Point::new(1.0, 1.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            )
        });
        rsx! {
            div {}
        }
    }

    for (locale, up, down, badge) in [
        ("en", "Move item 2 up", "Move item 2 down", "3 item(s)"),
        ("es", "Subir elemento 2", "Bajar elemento 2", "3 elementos"),
    ] {
        let mut dom = VirtualDom::new_with_props(app, LocaleProps { locale });
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains(&format!("aria-label=\"{up}\"")),
            "{locale}: {html}"
        );
        assert!(
            html.contains(&format!("aria-label=\"{down}\"")),
            "{locale}: {html}"
        );
        assert!(html.contains(badge), "{locale}: {html}");
    }
}

// --- Closest edge: data-edge + DropOutcome::edge ---------------------------

/// Production delivery applies a target's edge policy before both the
/// monitor receipt and the target callback observe the outcome.
#[test]
fn drop_zone_edge_prop_enriches_pointer_outcomes() {
    static RECEIVED: Mutex<Vec<Option<Edge>>> = Mutex::new(Vec::new());

    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZoneId::new(41),
                    edge: EdgeSet::Vertical,
                    on_drop: move |o: DropOutcome<u32>| RECEIVED.lock().unwrap().push(o.edge),
                    "tracked"
                }
                DropZone::<u32> {
                    id: ZoneId::new(42),
                    on_drop: move |o: DropOutcome<u32>| RECEIVED.lock().unwrap().push(o.edge),
                    "plain"
                }
            }
        }
    }

    RECEIVED.lock().unwrap().clear();
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    let mut sim = drag_sim::<u32>();
    sim.place(&dom, ZoneId::new(41), Rect::new(0.0, 0.0, 300.0, 40.0));
    sim.place(&dom, ZoneId::new(42), Rect::new(0.0, 100.0, 300.0, 40.0));

    sim.pick_up(&dom, 1);
    sim.move_to(&dom, Point::new(150.0, 31.0));
    assert_eq!(sim.release(&dom), Some(ZoneId::new(41)));

    sim.pick_up(&dom, 2);
    sim.move_to(&dom, Point::new(150.0, 131.0));
    assert_eq!(sim.release(&dom), Some(ZoneId::new(42)));

    assert_eq!(*RECEIVED.lock().unwrap(), vec![Some(Edge::Bottom), None]);
}

/// `data-edge` never renders while idle, even with the prop set.
#[test]
fn edge_attribute_absent_when_idle() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                DropZone::<u32> {
                    edge: EdgeSet::All,
                    on_drop: move |_: DropOutcome<u32>| {},
                    "zone"
                }
            }
        }
    }
    let html = run(app);
    assert!(
        !html.contains("data-edge"),
        "idle zone shows no edge: {html}"
    );
}

// --- Drop-settle: the overlay glides home after a successful drop ---------

/// The settling phase between "drop delivered" and "ghost gone": the payload
/// stays readable for the ghost's content, but the drag is over for every
/// zone and draggable.
#[test]
fn drop_settle_state_machine() {
    fn app() -> Element {
        let mut dnd = use_dnd_provider::<String>();
        dnd.start(
            "book".to_string(),
            Some(ZoneId::new(1)),
            Point::new(50.0, 60.0),
            Point::new(5.0, 5.0),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        dnd.enter(ZoneId::new(2));

        // A settling take hands the payload to the drop handler but keeps
        // it readable, records the destination, and ends the drag.
        let to = Rect::new(100.0, 100.0, 80.0, 40.0);
        let (p, from) = dnd.take_settling(to).expect("payload present");
        assert_eq!(p, "book");
        assert_eq!(from, Some(ZoneId::new(1)));
        assert!(!dnd.dragging(), "settling is not dragging");
        assert_eq!(
            dnd.payload().as_deref(),
            Some("book"),
            "ghost keeps content"
        );
        assert_eq!(dnd.settling(), Some(to));
        assert_eq!(dnd.over(), None, "hover cleared at drop");
        // The release position survives, so the overlay holds it while the
        // glide arms.
        assert_eq!(dnd.pointer(), Point::new(50.0, 60.0));
        assert_eq!(dnd.grab(), Point::new(5.0, 5.0));

        // finish_settle resets everything...
        dnd.finish_settle();
        assert_eq!(dnd.payload(), None);
        assert_eq!(dnd.settling(), None);

        // ...and is a guarded no-op otherwise: a late transitionend can't
        // clobber a drag that started after the glide.
        dnd.start(
            "next".to_string(),
            None,
            Point::new(1.0, 1.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        dnd.finish_settle();
        assert!(dnd.dragging());
        assert_eq!(dnd.payload().as_deref(), Some("next"));

        // Starting a new drag mid-settle interrupts the glide.
        dnd.take_settling(to).expect("second drop");
        assert!(dnd.settling().is_some());
        dnd.start(
            "third".to_string(),
            None,
            Point::new(1.0, 1.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        assert_eq!(dnd.settling(), None);
        assert!(dnd.dragging());

        // With no payload in flight there is nothing to settle.
        dnd.cancel();
        assert!(dnd.take_settling(to).is_none());

        rsx! {
            div {}
        }
    }
    run(app);
}

/// Mid-settle markup: the ghost renders at the release point with the
/// transition armed, marked for the reduced-motion override, with the
/// override sheet in the subtree.
#[test]
fn settle_overlay_renders_armed_ghost_with_motion_marker() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                SettleScene {}
            }
        }
    }

    #[component]
    fn SettleScene() -> Element {
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            dnd.start(
                7,
                None,
                Point::new(300.0, 200.0),
                Point::new(8.0, 8.0),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            let _ = dnd.take_settling(Rect::new(0.0, 0.0, 100.0, 100.0));
        });
        rsx! {
            DragOverlay::<u32> { settle: SettleConfig::default(), class: "ghost", "g" }
        }
    }

    let html = run(app);
    assert!(html.contains("data-dnd-motion"), "marked for 1.3: {html}");
    assert!(
        html.contains("transition: transform 200ms ease;"),
        "transition armed on the hold frame: {html}"
    );
    assert!(
        html.contains("left: 292px; top: 192px;"),
        "held at the release point (pointer - grab): {html}"
    );
    assert!(
        html.contains("prefers-reduced-motion"),
        "override sheet rendered: {html}"
    );
}

/// Without `settle`, a completed drop unmounts the overlay immediately -
/// the pre-settle behavior stays the default.
#[test]
fn overlay_without_settle_vanishes_on_drop() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                PlainScene {}
            }
        }
    }

    #[component]
    fn PlainScene() -> Element {
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            dnd.start(
                7,
                None,
                Point::new(300.0, 200.0),
                Point::new(8.0, 8.0),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            let _ = dnd.take();
        });
        rsx! {
            DragOverlay::<u32> { class: "ghost", "g" }
        }
    }

    let html = run(app);
    assert!(
        !html.contains("ghost"),
        "no ghost after a plain take: {html}"
    );
}

/// `match_source: true` dresses the ghost in the grabbed element's measured
/// rect (border-box), and stays content-sized while the measurement is
/// still pending.
#[test]
fn overlay_match_source_sizes_ghost_to_the_measured_rect() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                MatchSourceScene {}
            }
        }
    }

    #[component]
    fn MatchSourceScene() -> Element {
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            dnd.start(
                7,
                None,
                Point::new(300.0, 200.0),
                Point::new(8.0, 8.0),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            // What Draggable's post-pickup measurement would deliver.
            dnd.set_source_rect(Some(Rect::new(100.0, 50.0, 240.0, 44.0)));
        });
        rsx! {
            DragOverlay::<u32> { match_source: true, class: "ghost", "g" }
        }
    }

    let html = run(app);
    assert!(
        html.contains("width: 240px; height: 44px; box-sizing: border-box;"),
        "ghost must wear the source rect: {html}"
    );
    assert!(
        html.contains("left: 292px; top: 192px;"),
        "pointer - grab anchoring unchanged: {html}"
    );
}

/// Without a measured rect (measurement pending, or a custom source that
/// never set one), a `match_source` ghost renders nothing - showing it
/// content-sized would pop to the matched size a frame later.
#[test]
fn overlay_match_source_without_rect_renders_nothing() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                UnmeasuredScene {}
            }
        }
    }

    #[component]
    fn UnmeasuredScene() -> Element {
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            dnd.start(
                7,
                None,
                Point::new(300.0, 200.0),
                Point::new(8.0, 8.0),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
        });
        rsx! {
            DragOverlay::<u32> { match_source: true, class: "ghost", "g" }
        }
    }

    let html = run(app);
    assert!(
        !html.contains("ghost"),
        "no unsized ghost before the measurement lands: {html}"
    );
}

/// While a drop settles, a `SettleSlot` marked active holds its space
/// invisibly (no second copy beside the gliding ghost) and reveals once the
/// settle finishes; `retarget_settle` re-aims the stored rect for the
/// overlay to pick up. Inactive slots and idle providers are untouched.
#[test]
fn settle_slot_hides_while_settling_and_retargets() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                SlotScene {}
            }
        }
    }

    #[component]
    fn SlotScene() -> Element {
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            dnd.start(
                7,
                None,
                Point::new(300.0, 200.0),
                Point::new(8.0, 8.0),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            let _ = dnd.take_settling(Rect::new(0.0, 0.0, 100.0, 100.0));
            // The landed element announcing its real position.
            dnd.retarget_settle(Rect::new(40.0, 60.0, 80.0, 20.0));
        });
        assert_eq!(
            dnd.settling(),
            Some(Rect::new(40.0, 60.0, 80.0, 20.0)),
            "retarget must replace the settle rect"
        );
        rsx! {
            SettleSlot::<u32> { active: true, class: "landed", "book" }
            SettleSlot::<u32> { active: false, class: "bystander", "other" }
        }
    }

    let html = run(app);
    assert!(
        html.contains(r#"data-settling="true""#),
        "active slot marked: {html}"
    );
    assert_eq!(
        html.matches("visibility: hidden;").count(),
        1,
        "exactly the active slot hides: {html}"
    );
    assert_eq!(
        html.matches("data-settling").count(),
        1,
        "the bystander slot is untouched: {html}"
    );
}

/// Keyboard-drop focus continuity: the drop records the payload as a
/// refocus request; the matching mount claims it exactly once, a foreign
/// payload never does, and a new drag clears any unclaimed request.
#[test]
fn refocus_request_is_claimed_once_by_the_matching_payload() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                RefocusScene {}
            }
        }
    }

    #[component]
    fn RefocusScene() -> Element {
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            dnd.request_refocus(7);
            // A foreign payload doesn't claim (or consume) the request.
            assert!(!dnd.claim_refocus(&9));
            // The landing element does - exactly once.
            assert!(dnd.claim_refocus(&7));
            assert!(!dnd.claim_refocus(&7));

            // An unclaimed request dies with the next drag.
            dnd.request_refocus(7);
            dnd.start(
                8,
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            assert!(!dnd.claim_refocus(&7));
            dnd.cancel();
        });
        rsx! { div {} }
    }

    let _ = run(app);
}

/// `retarget_settle` outside a settle is a no-op, so a stale landing
/// element can never plant a rect into a fresh drag.
#[test]
fn retarget_settle_is_inert_when_not_settling() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                InertScene {}
            }
        }
    }

    #[component]
    fn InertScene() -> Element {
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            dnd.retarget_settle(Rect::new(1.0, 2.0, 3.0, 4.0));
        });
        assert_eq!(dnd.settling(), None);
        rsx! { div {} }
    }

    let _ = run(app);
}

/// A keyboard drag has no meaningful pointer, so the overlay renders
/// nothing (it used to pin the ghost to the viewport corner). Zones
/// highlight and the LiveRegion narrates instead.
#[test]
fn overlay_skips_keyboard_drags() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                KeyboardScene {}
            }
        }
    }

    #[component]
    fn KeyboardScene() -> Element {
        let mut dnd = use_dnd::<u32>();
        use_hook(move || {
            dnd.start(
                7,
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::Keyboard,
            );
        });
        rsx! {
            DragOverlay::<u32> { class: "ghost", "g" }
        }
    }

    let html = run(app);
    assert!(
        !html.contains("ghost"),
        "no corner-pinned ghost for keyboard drags: {html}"
    );
}

#[test]
fn grid_merges_user_style_after_layout_default() {
    fn app() -> Element {
        rsx! {
            SortableGrid {
                len: 2,
                cols: 2,
                style: "grid-template-columns: 2fr 1fr;",
                render: move |ix: usize| rsx! { "t{ix}" },
                on_sort: move |_| {},
            }
        }
    }
    let html = run(app);
    // One merged style attribute: default first, user override after.
    // (+1 for the hidden reduced-motion stylesheet the grid anchors.)
    assert_eq!(
        html.matches("style=").count(),
        4,
        "wrapper + 2 tiles + hidden stylesheet: {html}"
    );
    assert!(
        html.contains(
            "display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); grid-template-columns: 2fr 1fr;"
        ),
        "user tracks must land after the default: {html}"
    );
}

// --- Core review regression tests -----------------------------------------

type TrackedNode = (Option<ElementId>, Option<String>, Vec<String>, Vec<usize>);

#[derive(Default)]
struct ElementIdTracker {
    by_id: std::collections::HashMap<String, ElementId>,
    listeners: Vec<(String, ElementId)>,
    nodes: Vec<TrackedNode>,
    stack: Vec<usize>,
    by_element_id: std::collections::HashMap<ElementId, usize>,
}

impl ElementIdTracker {
    fn ensure_root(&mut self) {
        if self.nodes.is_empty() {
            self.nodes
                .push((Some(ElementId::ROOT), None, Vec::new(), Vec::new()));
            self.by_element_id.insert(ElementId::ROOT, 0);
        }
    }
}

impl dioxus::core::WriteMutations for ElementIdTracker {
    fn can_cache_template_roots(&mut self) -> bool {
        false
    }
    fn push_id(&mut self, id: ElementId) {
        self.ensure_root();
        let k = self.by_element_id[&id];
        self.stack.push(k);
    }
    fn child(&mut self, index: usize) {
        let top = self.stack.pop().unwrap();
        let c = self.nodes[top].3[index];
        self.stack.push(c);
    }
    fn pop(&mut self) {
        self.stack.pop();
    }
    fn create_element(&mut self, _tag: &str, _ns: Option<&str>) {
        self.ensure_root();
        let k = self.nodes.len();
        self.nodes.push((None, None, Vec::new(), Vec::new()));
        self.stack.push(k);
    }
    fn create_text(&mut self, _value: &str) {
        self.ensure_root();
        let k = self.nodes.len();
        self.nodes.push((None, None, Vec::new(), Vec::new()));
        self.stack.push(k);
    }
    fn clone(&mut self) {
        let top = *self.stack.last().unwrap();
        let id_attr = self.nodes[top].1.clone();
        let k = self.nodes.len();
        self.nodes.push((None, id_attr, Vec::new(), Vec::new()));
        *self.stack.last_mut().unwrap() = k;
    }
    fn append_children(&mut self, m: usize) {
        let split = self.stack.len() - m;
        let children = self.stack.split_off(split);
        let parent = *self.stack.last().unwrap();
        self.nodes[parent].3.extend(children);
    }
    fn replace_with(&mut self, m: usize) {
        let split = self.stack.len() - m;
        self.stack.truncate(split);
        self.stack.pop();
    }
    fn insert_after(&mut self, m: usize) {
        let split = self.stack.len() - m;
        self.stack.truncate(split);
    }
    fn insert_before(&mut self, m: usize) {
        let split = self.stack.len() - m;
        self.stack.truncate(split);
    }
    fn set_attribute(
        &mut self,
        name: &str,
        _ns: Option<&str>,
        value: dioxus::core::BorrowedAttributeValue<'_>,
    ) {
        if name == "id" {
            if let dioxus::core::BorrowedAttributeValue::Text(text) = value {
                let top = *self.stack.last().unwrap();
                self.nodes[top].1 = Some(text.to_string());
                if let Some(id) = self.nodes[top].0 {
                    self.by_id.insert(text.to_string(), id);
                }
            }
        }
    }
    fn set_text(&mut self, _value: &str) {}
    fn add_event_listener(&mut self, name: &str) {
        let top = *self.stack.last().unwrap();
        if let Some(id) = self.nodes[top].0 {
            self.listeners.push((name.to_string(), id));
        } else {
            self.nodes[top].2.push(name.to_string());
        }
    }
    fn remove_event_listener(&mut self, _name: &str) {}
    fn remove(&mut self) {
        self.stack.pop();
    }
    fn set_id(&mut self, id: ElementId) {
        let top = *self.stack.last().unwrap();
        self.nodes[top].0 = Some(id);
        self.by_element_id.insert(id, top);
        if let Some(ref text) = self.nodes[top].1 {
            self.by_id.insert(text.clone(), id);
        }
        let pending = std::mem::take(&mut self.nodes[top].2);
        for name in pending {
            self.listeners.push((name, id));
        }
    }
}

#[derive(Clone)]
struct TestFocus;

impl dioxus::html::HasFocusData for TestFocus {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[derive(Default)]
struct DeferredScrollSlot {
    value: Option<Point>,
    waker: Option<std::task::Waker>,
}

#[derive(Clone)]
struct DeferredScrollRead(std::rc::Rc<RefCell<DeferredScrollSlot>>);

impl DeferredScrollRead {
    fn new() -> Self {
        Self(std::rc::Rc::new(
            RefCell::new(DeferredScrollSlot::default()),
        ))
    }

    fn resolve(&self, pt: Point) {
        let waker = {
            let mut slot = self.0.borrow_mut();
            slot.value = Some(pt);
            slot.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

impl std::future::Future for DeferredScrollRead {
    type Output = dioxus::html::MountedResult<dioxus::html::geometry::PixelsVector2D>;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let mut slot = self.0.borrow_mut();
        if let Some(pt) = slot.value.take() {
            std::task::Poll::Ready(Ok(dioxus::html::geometry::PixelsVector2D::new(pt.x, pt.y)))
        } else {
            slot.waker = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

#[derive(Clone)]
struct TestMounted {
    rect: std::rc::Rc<Cell<Rect>>,
    reads: std::rc::Rc<Cell<usize>>,
    scroll: Option<std::rc::Rc<Cell<Point>>>,
    first_scroll_read: std::rc::Rc<RefCell<Option<DeferredScrollRead>>>,
}

impl TestMounted {
    fn new(rect: std::rc::Rc<Cell<Rect>>, reads: std::rc::Rc<Cell<usize>>) -> Self {
        Self {
            rect,
            reads,
            scroll: None,
            first_scroll_read: std::rc::Rc::new(RefCell::new(None)),
        }
    }

    fn with_scroll(
        rect: std::rc::Rc<Cell<Rect>>,
        reads: std::rc::Rc<Cell<usize>>,
        scroll: std::rc::Rc<Cell<Point>>,
    ) -> Self {
        Self {
            rect,
            reads,
            scroll: Some(scroll),
            first_scroll_read: std::rc::Rc::new(RefCell::new(None)),
        }
    }

    fn with_deferred_initial_scroll(
        rect: std::rc::Rc<Cell<Rect>>,
        reads: std::rc::Rc<Cell<usize>>,
        scroll: std::rc::Rc<Cell<Point>>,
        first_read: DeferredScrollRead,
    ) -> Self {
        Self {
            rect,
            reads,
            scroll: Some(scroll),
            first_scroll_read: std::rc::Rc::new(RefCell::new(Some(first_read))),
        }
    }
}

impl dioxus::html::RenderedElementBacking for TestMounted {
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
        let rect = self.rect.get();
        self.reads.set(self.reads.get() + 1);
        Box::pin(async move {
            Ok(dioxus::html::geometry::PixelsRect::new(
                dioxus::html::geometry::euclid::Point2D::new(rect.x, rect.y),
                dioxus::html::geometry::PixelsSize::new(rect.width, rect.height),
            ))
        })
    }

    fn get_scroll_offset(
        &self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                Output = dioxus::html::MountedResult<dioxus::html::geometry::PixelsVector2D>,
            >,
        >,
    > {
        if let Some(deferred) = self.first_scroll_read.borrow_mut().take() {
            return Box::pin(deferred);
        }
        let scroll = self.scroll.clone();
        Box::pin(async move {
            let Some(scroll) = scroll else {
                return Err(dioxus::html::MountedError::NotSupported);
            };
            let pos = scroll.get();
            Ok(dioxus::html::geometry::PixelsVector2D::new(pos.x, pos.y))
        })
    }

    fn scroll(
        &self,
        coordinates: dioxus::html::geometry::PixelsVector2D,
        _behavior: dioxus::html::ScrollBehavior,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = dioxus::html::MountedResult<()>>>> {
        let scroll = self.scroll.clone();
        Box::pin(async move {
            let Some(scroll) = scroll else {
                return Err(dioxus::html::MountedError::NotSupported);
            };
            scroll.set(Point::new(coordinates.x.max(0.0), coordinates.y.max(0.0)));
            Ok(())
        })
    }
}

#[derive(Clone)]
struct TestMouse {
    modifiers: Modifiers,
}

impl dioxus::html::InteractionLocation for TestMouse {
    fn client_coordinates(&self) -> dioxus::html::geometry::ClientPoint {
        dioxus::html::geometry::ClientPoint::new(0.0, 0.0)
    }
    fn screen_coordinates(&self) -> dioxus::html::geometry::ScreenPoint {
        dioxus::html::geometry::ScreenPoint::new(0.0, 0.0)
    }
    fn page_coordinates(&self) -> dioxus::html::geometry::PagePoint {
        dioxus::html::geometry::PagePoint::new(0.0, 0.0)
    }
}

impl dioxus::html::InteractionElementOffset for TestMouse {
    fn element_coordinates(&self) -> dioxus::html::geometry::ElementPoint {
        dioxus::html::geometry::ElementPoint::new(0.0, 0.0)
    }
}

impl dioxus::html::ModifiersInteraction for TestMouse {
    fn modifiers(&self) -> Modifiers {
        self.modifiers
    }
}

impl dioxus::html::PointerInteraction for TestMouse {
    fn held_buttons(&self) -> dioxus::html::input_data::MouseButtonSet {
        dioxus::html::input_data::MouseButtonSet::empty()
    }
    fn trigger_button(&self) -> Option<dioxus::html::input_data::MouseButton> {
        Some(dioxus::html::input_data::MouseButton::Primary)
    }
}

impl dioxus::html::HasMouseData for TestMouse {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[derive(Clone)]
struct TestKeyboard(Key);

impl dioxus::html::ModifiersInteraction for TestKeyboard {
    fn modifiers(&self) -> Modifiers {
        Modifiers::empty()
    }
}

impl dioxus::html::HasKeyboardData for TestKeyboard {
    fn key(&self) -> Key {
        self.0.clone()
    }
    fn code(&self) -> Code {
        Code::Unidentified
    }
    fn location(&self) -> Location {
        Location::Standard
    }
    fn is_auto_repeating(&self) -> bool {
        false
    }
    fn is_composing(&self) -> bool {
        false
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[derive(Clone, Copy)]
struct TestScroll {
    left: f64,
    top: f64,
}

impl dioxus::html::HasScrollData for TestScroll {
    fn scroll_top(&self) -> f64 {
        self.top
    }
    fn scroll_left(&self) -> f64 {
        self.left
    }
    fn scroll_width(&self) -> i32 {
        500
    }
    fn scroll_height(&self) -> i32 {
        1000
    }
    fn client_width(&self) -> i32 {
        200
    }
    fn client_height(&self) -> i32 {
        200
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct TestHtmlEventConverter;

impl dioxus::html::HtmlEventConverter for TestHtmlEventConverter {
    fn convert_animation_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::AnimationData {
        unimplemented!()
    }
    fn convert_before_input_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::BeforeInputData {
        unimplemented!()
    }
    fn convert_cancel_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::CancelData {
        unimplemented!()
    }
    fn convert_clipboard_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::ClipboardData {
        unimplemented!()
    }
    fn convert_composition_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::CompositionData {
        unimplemented!()
    }
    fn convert_drag_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::DragData {
        unimplemented!()
    }
    fn convert_focus_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::FocusData {
        let data = event
            .downcast::<TestFocus>()
            .expect("TestFocus payload")
            .clone();
        dioxus::html::FocusData::new(data)
    }
    fn convert_form_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::FormData {
        unimplemented!()
    }
    fn convert_image_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ImageData {
        unimplemented!()
    }
    fn convert_keyboard_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::KeyboardData {
        let data = event
            .downcast::<TestKeyboard>()
            .expect("TestKeyboard payload")
            .clone();
        dioxus::html::KeyboardData::new(data)
    }
    fn convert_media_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::MediaData {
        unimplemented!()
    }
    fn convert_mounted_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::MountedData {
        let data = event
            .downcast::<TestMounted>()
            .expect("TestMounted payload")
            .clone();
        dioxus::html::MountedData::new(data)
    }
    fn convert_mouse_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::MouseData {
        let data = event
            .downcast::<TestMouse>()
            .expect("TestMouse payload")
            .clone();
        dioxus::html::MouseData::new(data)
    }
    fn convert_pointer_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::PointerData {
        let data = event
            .downcast::<TestPointer>()
            .expect("TestPointer payload")
            .clone();
        dioxus::html::PointerData::new(data)
    }
    fn convert_resize_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ResizeData {
        unimplemented!()
    }
    fn convert_scroll_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::ScrollData {
        let data = *event.downcast::<TestScroll>().expect("TestScroll payload");
        dioxus::html::ScrollData::new(data)
    }
    fn convert_selection_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::SelectionData {
        unimplemented!()
    }
    fn convert_toggle_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ToggleData {
        unimplemented!()
    }
    fn convert_touch_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::TouchData {
        unimplemented!()
    }
    fn convert_transition_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::TransitionData {
        unimplemented!()
    }
    fn convert_visible_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::VisibleData {
        unimplemented!()
    }
    fn convert_wheel_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::WheelData {
        unimplemented!()
    }
}

fn init_test_event_converter() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        dioxus::html::set_event_converter(Box::new(TestHtmlEventConverter));
    });
}

fn dispatch_key(dom: &mut VirtualDom, target: ElementId, key: Key) {
    init_test_event_converter();
    let data: std::rc::Rc<dyn std::any::Any> = std::rc::Rc::new(
        dioxus::html::PlatformEventData::new(Box::new(TestKeyboard(key))),
    );
    let event = Event::new(data, true);
    dom.runtime().handle_event("keydown", event, target);
    dom.process_events();
}

#[derive(Clone)]
struct TestPointer {
    pointer_id: i32,
    client: Point,
    pointer_type: &'static str,
    is_primary: bool,
    held: dioxus::html::input_data::MouseButtonSet,
    trigger: Option<dioxus::html::input_data::MouseButton>,
}

impl dioxus::html::InteractionLocation for TestPointer {
    fn client_coordinates(&self) -> dioxus::html::geometry::ClientPoint {
        dioxus::html::geometry::ClientPoint::new(self.client.x, self.client.y)
    }
    fn screen_coordinates(&self) -> dioxus::html::geometry::ScreenPoint {
        dioxus::html::geometry::ScreenPoint::new(self.client.x, self.client.y)
    }
    fn page_coordinates(&self) -> dioxus::html::geometry::PagePoint {
        dioxus::html::geometry::PagePoint::new(self.client.x, self.client.y)
    }
}

impl dioxus::html::InteractionElementOffset for TestPointer {
    fn element_coordinates(&self) -> dioxus::html::geometry::ElementPoint {
        dioxus::html::geometry::ElementPoint::new(0.0, 0.0)
    }
}

impl dioxus::html::ModifiersInteraction for TestPointer {
    fn modifiers(&self) -> Modifiers {
        Modifiers::empty()
    }
}

impl dioxus::html::PointerInteraction for TestPointer {
    fn held_buttons(&self) -> dioxus::html::input_data::MouseButtonSet {
        self.held
    }
    fn trigger_button(&self) -> Option<dioxus::html::input_data::MouseButton> {
        self.trigger
    }
}

impl dioxus::html::HasPointerData for TestPointer {
    fn pointer_id(&self) -> i32 {
        self.pointer_id
    }
    fn width(&self) -> f64 {
        1.0
    }
    fn height(&self) -> f64 {
        1.0
    }
    fn pressure(&self) -> f32 {
        0.5
    }
    fn tangential_pressure(&self) -> f32 {
        0.0
    }
    fn tilt_x(&self) -> i32 {
        0
    }
    fn tilt_y(&self) -> i32 {
        0
    }
    fn twist(&self) -> i32 {
        0
    }
    fn pointer_type(&self) -> String {
        self.pointer_type.to_string()
    }
    fn is_primary(&self) -> bool {
        self.is_primary
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn dispatch_pointer(dom: &mut VirtualDom, target: ElementId, name: &str, data: TestPointer) {
    init_test_event_converter();
    let payload: std::rc::Rc<dyn std::any::Any> =
        std::rc::Rc::new(dioxus::html::PlatformEventData::new(Box::new(data)));
    let event = Event::new(payload, true);
    dom.runtime().handle_event(name, event, target);
    dom.process_events();
}

fn dispatch_focus(dom: &mut VirtualDom, target: ElementId) {
    init_test_event_converter();
    let payload: std::rc::Rc<dyn std::any::Any> =
        std::rc::Rc::new(dioxus::html::PlatformEventData::new(Box::new(TestFocus)));
    let event = Event::new(payload, false);
    dom.runtime().handle_event("focus", event, target);
    dom.process_events();
}

fn dispatch_focusout(dom: &mut VirtualDom, target: ElementId) {
    init_test_event_converter();
    let payload: std::rc::Rc<dyn std::any::Any> =
        std::rc::Rc::new(dioxus::html::PlatformEventData::new(Box::new(TestFocus)));
    let event = Event::new(payload, true);
    dom.runtime().handle_event("focusout", event, target);
    dom.process_events();
}

fn dispatch_mounted(dom: &mut VirtualDom, target: ElementId, data: TestMounted) {
    init_test_event_converter();
    let payload: std::rc::Rc<dyn std::any::Any> =
        std::rc::Rc::new(dioxus::html::PlatformEventData::new(Box::new(data)));
    let event = Event::new(payload, false);
    dom.runtime().handle_event("mounted", event, target);
    dom.process_events();
}

fn dispatch_click(dom: &mut VirtualDom, target: ElementId, modifiers: Modifiers) {
    init_test_event_converter();
    let payload: std::rc::Rc<dyn std::any::Any> =
        std::rc::Rc::new(dioxus::html::PlatformEventData::new(Box::new(TestMouse {
            modifiers,
        })));
    let event = Event::new(payload, true);
    dom.runtime().handle_event("click", event, target);
    dom.process_events();
}

fn dispatch_scroll(dom: &mut VirtualDom, target: ElementId, left: f64, top: f64) {
    init_test_event_converter();
    let payload: std::rc::Rc<dyn std::any::Any> =
        std::rc::Rc::new(dioxus::html::PlatformEventData::new(Box::new(TestScroll {
            left,
            top,
        })));
    let event = Event::new(payload, false);
    dom.runtime().handle_event("scroll", event, target);
    dom.process_events();
}

fn flush_dom(dom: &mut VirtualDom, ids: &mut ElementIdTracker) {
    for _ in 0..8 {
        dom.process_events();
        dom.render_immediate(ids);
    }
}

#[test]
fn prelude_exports_session_window_record_and_zone_location() {
    let _: fn(DragSessionId, ZoneLocation) = |_, _| {};
    fn _accepts_window_record(_: Option<WindowRecord<u8>>) {}
}

#[test]
fn settling_blocks_double_consume_and_mints_monotonic_generations() {
    fn app() -> Element {
        let mut dnd = use_dnd_provider::<String>();
        let to_a = Rect::new(10.0, 10.0, 50.0, 50.0);
        let to_b = Rect::new(80.0, 80.0, 50.0, 50.0);

        dnd.start(
            "item-1".to_string(),
            Some(ZoneId::new(1)),
            Point::new(20.0, 20.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        assert_eq!(dnd.settle_generation(), None);
        assert!(dnd.snapshot().is_some());

        let (p, from) = dnd.take_settling(to_a).expect("first settle succeeds");
        assert_eq!(p, "item-1");
        assert_eq!(from, Some(ZoneId::new(1)));
        let gen1 = dnd.settle_generation().expect("generation minted");

        // Double-consume attempts during settle must fail and leave settle intact.
        assert!(
            dnd.take().is_none(),
            "take() during settle must return None"
        );
        assert!(
            dnd.take_settling(to_b).is_none(),
            "second take_settling() during settle must return None"
        );
        assert_eq!(dnd.settling(), Some(to_a));
        assert_eq!(dnd.settle_generation(), Some(gen1));
        assert!(
            dnd.snapshot().is_none(),
            "snapshot() must be None while settling"
        );

        // Start a second drag and settle it: generation strictly increases.
        dnd.start(
            "item-2".to_string(),
            None,
            Point::new(30.0, 30.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        assert!(dnd.take_settling(to_b).is_some());
        let gen2 = dnd.settle_generation().expect("second generation minted");
        assert!(gen2 > gen1, "generations must be strictly increasing");

        // Stale generation cannot finish the newer settle.
        assert!(!dnd.finish_settle_generation(gen1));
        assert_eq!(dnd.settling(), Some(to_b));
        assert!(dnd.finish_settle_generation(gen2));
        assert_eq!(dnd.settling(), None);
        assert_eq!(dnd.settle_generation(), None);
        assert!(!dnd.finish_settle_generation(gen2));

        rsx! {}
    }
    run(app);
}

#[test]
fn settling_and_idle_suppress_late_hover_pointer_dupes_and_preserve_refocus() {
    let events = std::rc::Rc::new(RefCell::new(Vec::<&'static str>::new()));

    #[derive(Clone, Props)]
    struct HygieneProps {
        events: std::rc::Rc<RefCell<Vec<&'static str>>>,
    }
    impl PartialEq for HygieneProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.events, &other.events)
        }
    }

    #[component]
    fn HygieneProbe(events: std::rc::Rc<RefCell<Vec<&'static str>>>) -> Element {
        let mut dnd = use_dnd::<String>();
        let events_for_monitor = events.clone();
        use_dnd_monitor::<String>(move |event| {
            let tag = match event {
                DndEvent::Started(_) => "started",
                DndEvent::Moved(_) => "moved",
                DndEvent::TargetChanged { .. } => "target",
                DndEvent::Dropped(_) => "dropped",
                DndEvent::Cancelled { .. } => "cancelled",
                _ => "other",
            };
            events_for_monitor.borrow_mut().push(tag);
        });
        use_hook(move || {
            // Idle enter/leave are no-ops and idle cancel preserves refocus.
            dnd.request_refocus("keep-me".to_string());
            dnd.enter(ZoneId::new(1));
            assert_eq!(dnd.over(), None);
            dnd.cancel();
            assert!(
                dnd.claim_refocus(&"keep-me".to_string()),
                "idle cancel must not wipe pending refocus"
            );

            // Start drag, verify duplicate update_pointer does not emit twice.
            dnd.start(
                "card".to_string(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            dnd.update_pointer(Point::new(10.0, 10.0));
            dnd.update_pointer(Point::new(25.0, 25.0));
            dnd.update_pointer(Point::new(25.0, 25.0));

            // Enter settle: late pointer moves and enter/leave emit nothing.
            assert!(dnd.take_settling(Rect::new(0.0, 0.0, 50.0, 50.0)).is_some());
            dnd.update_pointer(Point::new(99.0, 99.0));
            dnd.enter(ZoneId::new(2));
            assert_eq!(dnd.over(), None);
            dnd.leave(ZoneId::new(2));
            dnd.finish_settle();
        });
        rsx! {}
    }

    fn app(props: HygieneProps) -> Element {
        rsx! {
            DndProvider::<String> {
                HygieneProbe { events: props.events }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        HygieneProps {
            events: events.clone(),
        },
    );
    dom.rebuild_in_place();
    assert_eq!(
        events.borrow().as_slice(),
        &["started", "moved"],
        "duplicate pointer updates and post-drop settle calls must not emit monitor events"
    );
}

#[test]
fn deliver_drop_rejects_second_delivery_during_settle_and_reentrant_replacement() {
    let delivered = std::rc::Rc::new(RefCell::new(Vec::<String>::new()));

    #[derive(Clone, Props)]
    struct DeliveryProps {
        delivered: std::rc::Rc<RefCell<Vec<String>>>,
        replace_in_accepts: bool,
    }
    impl PartialEq for DeliveryProps {
        fn eq(&self, other: &Self) -> bool {
            self.replace_in_accepts == other.replace_in_accepts
                && std::rc::Rc::ptr_eq(&self.delivered, &other.delivered)
        }
    }

    #[component]
    fn DeliveryScene(props: DeliveryProps) -> Element {
        let mut dnd = use_dnd::<String>();
        let delivered_drop = props.delivered.clone();
        let replace = props.replace_in_accepts;
        let calls = use_hook(|| std::rc::Rc::new(Cell::new(0usize)));
        rsx! {
            DragSimProbe::<String> {}
            DragOverlay::<String> { settle: SettleConfig::default(), "ghost" }
            DropZone::<String> {
                id: ZoneId::new(1),
                accepts: move |payload: String| {
                    let count = calls.get() + 1;
                    calls.set(count);
                    // Call #1 is `resolve_drag_target`; call #2 is `negotiate_zone`
                    // inside `deliver_drop`. Replace the drag on call #2 so we
                    // directly test `deliver_drop`'s post-negotiation identity check.
                    if replace && payload == "first" && count == 2 {
                        dnd.start(
                            "replacement".to_string(),
                            None,
                            Point::new(5.0, 5.0),
                            Point::default(),
                            DropEffect::Move,
                            DragMode::Pointer(PointerKind::Mouse),
                        );
                    }
                    true
                },
                on_drop: move |o: DropOutcome<String>| {
                    delivered_drop.borrow_mut().push(o.payload);
                },
                "zone"
            }
        }
    }

    fn app(props: DeliveryProps) -> Element {
        rsx! {
            DndProvider::<String> {
                DeliveryScene {
                    delivered: props.delivered,
                    replace_in_accepts: props.replace_in_accepts,
                }
            }
        }
    }

    // Case 1: second release during settle does not deliver twice.
    let mut dom = VirtualDom::new_with_props(
        app,
        DeliveryProps {
            delivered: delivered.clone(),
            replace_in_accepts: false,
        },
    );
    dom.rebuild_in_place();
    let mut sim = drag_sim::<String>();
    sim.place(&dom, ZoneId::new(1), Rect::new(0.0, 0.0, 100.0, 100.0));
    sim.pick_up(&dom, "card".to_string());
    sim.move_to(&dom, Point::new(50.0, 50.0));
    assert_eq!(sim.release(&dom), Some(ZoneId::new(1)));
    assert_eq!(
        sim.release(&dom),
        None,
        "second release during settle must fail"
    );
    assert_eq!(delivered.borrow().as_slice(), &["card"]);

    // Case 2: replacement drag started inside `deliver_drop`'s `negotiate_zone`
    // is not stolen by the outer delivery.
    delivered.borrow_mut().clear();
    let mut dom = VirtualDom::new_with_props(
        app,
        DeliveryProps {
            delivered: delivered.clone(),
            replace_in_accepts: true,
        },
    );
    dom.rebuild_in_place();
    let mut sim = drag_sim::<String>();
    sim.place(&dom, ZoneId::new(1), Rect::new(0.0, 0.0, 100.0, 100.0));
    sim.pick_up(&dom, "first".to_string());
    // Release directly at (0, 0) (inside ZoneId::new(1)) without calling `move_to`,
    // so call #1 is resolve_drag_target and call #2 is deliver_drop's negotiate_zone.
    assert_eq!(
        sim.release(&dom),
        None,
        "outer delivery must abort after negotiate_zone replaced the drag"
    );
    assert!(delivered.borrow().is_empty());
    assert!(sim.dragging(&dom), "replacement drag must remain live");
}

#[test]
fn draggable_activation_prop_updates_reactively_and_roledescription_is_surface_only() {
    let mode = std::rc::Rc::new(Cell::new(0u8));

    #[derive(Clone, Props)]
    struct ActivationProps {
        mode: std::rc::Rc<Cell<u8>>,
    }
    impl PartialEq for ActivationProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.mode, &other.mode)
        }
    }

    fn app(props: ActivationProps) -> Element {
        let policy = match props.mode.get() {
            0 => ActivationPolicy::surface(ActivationConstraint::Distance(6.0)),
            1 => ActivationPolicy::handle(ActivationConstraint::Distance(6.0)),
            _ => ActivationPolicy::manual(),
        };
        rsx! {
            DndProvider::<String> {
                Draggable::<String> {
                    payload: "card".to_string(),
                    activation: policy,
                    DragHandle { "grip" }
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(app, ActivationProps { mode: mode.clone() });
    dom.rebuild_in_place();
    let surface_html = dioxus_ssr::render(&dom);
    assert!(surface_html.contains("tabindex=0"), "{surface_html}");
    assert!(surface_html.contains(r#"role="button""#), "{surface_html}");
    assert!(
        surface_html.contains(r#"aria-roledescription="draggable""#),
        "{surface_html}"
    );
    assert!(
        surface_html.contains("-webkit-user-select: none; -webkit-touch-callout: none;"),
        "DragHandle must include WebKit callout/selection guards: {surface_html}"
    );

    // Flip to Handle without remounting DraggableInstance: must update immediately.
    mode.set(1);
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    let handle_html = dioxus_ssr::render(&dom);
    assert!(handle_html.contains("tabindex=-1"), "{handle_html}");
    assert!(!handle_html.contains(r#"role="button""#), "{handle_html}");
    assert!(
        !handle_html.contains("aria-roledescription"),
        "Handle mode must not emit aria-roledescription without a role: {handle_html}"
    );

    // Flip to Manual: stays out of tab order with no role/roledescription.
    mode.set(2);
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
    let manual_html = dioxus_ssr::render(&dom);
    assert!(manual_html.contains("tabindex=-1"), "{manual_html}");
    assert!(
        !manual_html.contains("aria-roledescription"),
        "{manual_html}"
    );
}

#[test]
fn keyboard_drag_tracks_unmount_disable_external_cancel_and_prevents_sibling_hijack() {
    let show_a = std::rc::Rc::new(Cell::new(true));
    let disable_a = std::rc::Rc::new(Cell::new(false));
    let ends_a = std::rc::Rc::new(RefCell::new(Vec::<DragCompletion>::new()));
    let ends_b = std::rc::Rc::new(RefCell::new(Vec::<DragCompletion>::new()));
    let cancels = std::rc::Rc::new(RefCell::new(Vec::<CancelReason>::new()));
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<String>>));

    #[derive(Clone, Props)]
    struct KbProps {
        show_a: std::rc::Rc<Cell<bool>>,
        disable_a: std::rc::Rc<Cell<bool>>,
        ends_a: std::rc::Rc<RefCell<Vec<DragCompletion>>>,
        ends_b: std::rc::Rc<RefCell<Vec<DragCompletion>>>,
        cancels: std::rc::Rc<RefCell<Vec<CancelReason>>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    }
    impl PartialEq for KbProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.show_a, &other.show_a)
        }
    }

    #[component]
    fn KbScene(
        show_a: bool,
        disable_a: bool,
        ends_a: std::rc::Rc<RefCell<Vec<DragCompletion>>>,
        ends_b: std::rc::Rc<RefCell<Vec<DragCompletion>>>,
        cancels: std::rc::Rc<RefCell<Vec<CancelReason>>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    ) -> Element {
        let dnd = use_dnd::<String>();
        dnd_slot.set(Some(dnd));
        let cancels_cb = cancels.clone();
        use_dnd_monitor::<String>(move |ev| {
            if let DndEvent::Cancelled { reason, .. } = ev {
                cancels_cb.borrow_mut().push(reason);
            }
        });
        rsx! {
            if show_a {
                Draggable::<String> {
                    id: "drag-a",
                    drag_id: DragId::new(1),
                    payload: "alpha".to_string(),
                    disabled: disable_a,
                    on_drag_end: move |completion| ends_a.borrow_mut().push(completion),
                    "A"
                }
            }
            Draggable::<String> {
                id: "drag-b",
                drag_id: DragId::new(2),
                payload: "beta".to_string(),
                on_drag_end: move |completion| ends_b.borrow_mut().push(completion),
                "B"
            }
            DropZone::<String> {
                id: ZoneId::new(10),
                on_drop: move |_| {},
                "target"
            }
        }
    }

    fn app(props: KbProps) -> Element {
        let show_a = props.show_a.get();
        let disable_a = props.disable_a.get();
        rsx! {
            DndProvider::<String> {
                KbScene {
                    show_a,
                    disable_a,
                    ends_a: props.ends_a,
                    ends_b: props.ends_b,
                    cancels: props.cancels,
                    dnd_slot: props.dnd_slot,
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        KbProps {
            show_a: show_a.clone(),
            disable_a: disable_a.clone(),
            ends_a: ends_a.clone(),
            ends_b: ends_b.clone(),
            cancels: cancels.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let drag_a = *ids.by_id.get("drag-a").expect("drag-a id");
    let drag_b = *ids.by_id.get("drag-b").expect("drag-b id");
    let mut dnd = dnd_slot.get().expect("dnd");

    // 1. Pick up A via keyboard; B must NOT be able to hijack (Arrow/Enter/Escape).
    dispatch_focus(&mut dom, drag_a);
    dispatch_key(&mut dom, drag_a, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging() && dnd.drag_id() == Some(DragId::new(1))));

    dispatch_focus(&mut dom, drag_b);
    dispatch_key(&mut dom, drag_b, Key::Named(NamedKey::ArrowDown));
    dispatch_key(&mut dom, drag_b, Key::Named(NamedKey::Enter));
    dispatch_key(&mut dom, drag_b, Key::Named(NamedKey::Escape));
    dom.render_immediate(&mut ids);
    assert!(
        dom.in_runtime(|| dnd.dragging() && dnd.drag_id() == Some(DragId::new(1))),
        "sibling Draggable must not hijack or cancel A's keyboard drag"
    );
    assert!(ends_a.borrow().is_empty());
    assert!(ends_b.borrow().is_empty());

    // 2. External dnd.cancel() fires A's on_drag_end once.
    dom.in_runtime(|| dnd.cancel());
    dom.render_immediate(&mut ids);
    assert!(!dom.in_runtime(|| dnd.dragging()));
    assert_eq!(
        ends_a.borrow().as_slice(),
        &[DragCompletion::Cancelled(CancelReason::User)]
    );
    assert_eq!(cancels.borrow().as_slice(), &[CancelReason::User]);

    // 3. Flipping `disabled` mid-keyboard-drag cancels A and fires on_drag_end once.
    dispatch_focus(&mut dom, drag_a);
    dispatch_key(&mut dom, drag_a, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging()));
    disable_a.set(true);
    dom.mark_dirty(ScopeId::APP);
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut ids);
    }
    assert!(
        !dom.in_runtime(|| dnd.dragging()),
        "disabling mid-keyboard-drag must cancel the owned drag"
    );
    assert_eq!(
        ends_a.borrow().as_slice(),
        &[
            DragCompletion::Cancelled(CancelReason::User),
            DragCompletion::Cancelled(CancelReason::User),
        ]
    );

    // Re-enable A, pick up again, then unmount A mid-keyboard-drag.
    disable_a.set(false);
    dom.mark_dirty(ScopeId::APP);
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut ids);
    }
    let drag_a = *ids.by_id.get("drag-a").expect("drag-a id");
    dispatch_focus(&mut dom, drag_a);
    dispatch_key(&mut dom, drag_a, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging()));

    show_a.set(false);
    dom.mark_dirty(ScopeId::APP);
    dom.render_immediate(&mut ids);
    assert!(
        !dom.in_runtime(|| dnd.dragging()),
        "unmounting mid-keyboard-drag must cancel drag"
    );
    assert_eq!(
        ends_a.borrow().as_slice(),
        &[
            DragCompletion::Cancelled(CancelReason::User),
            DragCompletion::Cancelled(CancelReason::User),
            DragCompletion::Cancelled(CancelReason::SourceUnmounted),
        ]
    );
    assert_eq!(
        cancels.borrow().last().copied(),
        Some(CancelReason::SourceUnmounted)
    );
}

#[test]
fn foreign_pointer_ids_do_not_clobber_or_abort_active_drag() {
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<String>>));
    let ends = std::rc::Rc::new(RefCell::new(Vec::<DragCompletion>::new()));

    #[derive(Clone, Props)]
    struct PtrProps {
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
        ends: std::rc::Rc<RefCell<Vec<DragCompletion>>>,
    }
    impl PartialEq for PtrProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn PtrScene(props: PtrProps) -> Element {
        let dnd = use_dnd::<String>();
        props.dnd_slot.set(Some(dnd));
        let ends = props.ends.clone();
        rsx! {
            Draggable::<String> {
                id: "ptr-drag",
                payload: "item".to_string(),
                activation: ActivationPolicy::surface(ActivationConstraint::Distance(5.0)),
                on_drag_end: move |completion| ends.borrow_mut().push(completion),
                "drag me"
            }
        }
    }

    fn app(props: PtrProps) -> Element {
        rsx! {
            DndProvider::<String> {
                PtrScene { dnd_slot: props.dnd_slot, ends: props.ends }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        PtrProps {
            dnd_slot: dnd_slot.clone(),
            ends: ends.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let el = *ids.by_id.get("ptr-drag").expect("ptr-drag");
    let dnd = dnd_slot.get().expect("dnd");

    let primary_held = dioxus::html::input_data::MouseButtonSet::from(
        dioxus::html::input_data::MouseButton::Primary,
    );
    let no_held = dioxus::html::input_data::MouseButtonSet::empty();

    // Pointer 1 presses and crosses threshold -> active drag.
    dispatch_pointer(
        &mut dom,
        el,
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(0.0, 0.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    dispatch_pointer(
        &mut dom,
        el,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(20.0, 0.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: None,
        },
    );
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging()));

    // Foreign pointer 2 sends down, empty-held moves, up, cancel, lostpointercapture.
    dispatch_pointer(
        &mut dom,
        el,
        "pointerdown",
        TestPointer {
            pointer_id: 2,
            client: Point::new(100.0, 100.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    for _ in 0..4 {
        dispatch_pointer(
            &mut dom,
            el,
            "pointermove",
            TestPointer {
                pointer_id: 2,
                client: Point::new(100.0, 100.0),
                pointer_type: "mouse",
                is_primary: true,
                held: no_held,
                trigger: None,
            },
        );
    }
    for ev in ["pointerup", "pointercancel", "lostpointercapture"] {
        dispatch_pointer(
            &mut dom,
            el,
            ev,
            TestPointer {
                pointer_id: 2,
                client: Point::new(100.0, 100.0),
                pointer_type: "mouse",
                is_primary: true,
                held: no_held,
                trigger: None,
            },
        );
    }
    dom.render_immediate(&mut ids);
    assert!(
        dom.in_runtime(|| dnd.dragging()),
        "foreign pointer events must not clobber or cancel pointer 1's drag"
    );
    assert!(ends.borrow().is_empty());

    // Pointer 1 cancel DOES abort cleanly.
    dispatch_pointer(
        &mut dom,
        el,
        "pointercancel",
        TestPointer {
            pointer_id: 1,
            client: Point::new(20.0, 0.0),
            pointer_type: "mouse",
            is_primary: true,
            held: no_held,
            trigger: None,
        },
    );
    dom.render_immediate(&mut ids);
    assert!(!dom.in_runtime(|| dnd.dragging()));
    assert_eq!(
        ends.borrow().as_slice(),
        &[DragCompletion::Cancelled(CancelReason::PointerCancelled)]
    );
}

#[test]
fn rect_refresh_does_not_clobber_keyboard_hover_and_bridge_skips_accepts_while_settling() {
    let bridge_accepts_calls = std::rc::Rc::new(Cell::new(0usize));

    #[derive(Clone, Props)]
    struct RefreshProps {
        bridge_accepts_calls: std::rc::Rc<Cell<usize>>,
    }
    impl PartialEq for RefreshProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.bridge_accepts_calls, &other.bridge_accepts_calls)
        }
    }

    #[component]
    fn RefreshProbe(bridge_accepts_calls: std::rc::Rc<Cell<usize>>) -> Element {
        let mut dnd = use_dnd::<String>();
        let mut reg = use_zone_registry::<String>();
        let refresh = use_rect_refresh();
        use_hook(|| {
            // Start a keyboard drag hovering ZoneId::new(2), with ZoneId::new(1) covering (0, 0).
            dnd.start(
                "kb-item".to_string(),
                None,
                Point::new(0.0, 0.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Keyboard,
            );
            dnd.enter(ZoneId::new(2));
        });
        let mut ran = use_signal(|| false);
        use_effect(move || {
            if *ran.peek() {
                return;
            }
            ran.set(true);
            reg.set_rect(ZoneId::new(1), Rect::new(0.0, 0.0, 100.0, 100.0));
            reg.set_rect(ZoneId::new(2), Rect::new(200.0, 0.0, 100.0, 100.0));
            refresh.refresh_all();
            assert_eq!(
                dnd.over(),
                Some(ZoneId::new(2)),
                "rect refresh during keyboard drag must not clobber keyboard hover"
            );
            // Transition to settling: bridge zone must not invoke accepts while settling.
            let _ = dnd.take_settling(Rect::new(200.0, 0.0, 100.0, 100.0));
        });
        let calls = bridge_accepts_calls.clone();
        rsx! {
            DropZone::<String> { id: ZoneId::new(1), on_drop: move |_| {}, "z1" }
            DropZone::<String> { id: ZoneId::new(2), on_drop: move |_| {}, "z2" }
            BridgeDropZone::<String, u8> {
                id: ZoneId::new(3),
                accepts_a: move |_: String| {
                    calls.set(calls.get() + 1);
                    true
                },
                on_drop_a: move |_| {},
                on_drop_b: move |_| {},
                "bridge"
            }
            SettleSlot::<String> { active: false, "slot" }
        }
    }

    fn app(props: RefreshProps) -> Element {
        rsx! {
            DndProvider::<String> {
                DndProvider::<u8> {
                    RefreshProbe { bridge_accepts_calls: props.bridge_accepts_calls }
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        RefreshProps {
            bridge_accepts_calls: bridge_accepts_calls.clone(),
        },
    );
    dom.rebuild_in_place();
    let calls_during_drag = bridge_accepts_calls.get();
    assert_eq!(
        calls_during_drag, 1,
        "called once during initial dragging render"
    );

    // Run effect (transitions to settling) and re-render.
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
    assert_eq!(
        bridge_accepts_calls.get(),
        calls_during_drag,
        "use_bridge_world must not invoke accepts while settling"
    );

    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("visibility: inherit;"),
        "idle SettleSlot must use visibility: inherit: {html}"
    );
    assert!(
        !html.contains("visibility: visible;"),
        "idle SettleSlot must not force visibility: visible: {html}"
    );
}

#[test]
fn keyboard_drag_cancels_on_focusout() {
    let ends = std::rc::Rc::new(RefCell::new(Vec::<DragCompletion>::new()));
    let cancels = std::rc::Rc::new(RefCell::new(Vec::<CancelReason>::new()));
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<String>>));

    #[derive(Clone, Props)]
    struct FocusOutProps {
        ends: std::rc::Rc<RefCell<Vec<DragCompletion>>>,
        cancels: std::rc::Rc<RefCell<Vec<CancelReason>>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    }
    impl PartialEq for FocusOutProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.ends, &other.ends)
        }
    }

    #[component]
    fn Scene(
        ends: std::rc::Rc<RefCell<Vec<DragCompletion>>>,
        cancels: std::rc::Rc<RefCell<Vec<CancelReason>>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    ) -> Element {
        let dnd = use_dnd::<String>();
        dnd_slot.set(Some(dnd));
        let cancels_cb = cancels.clone();
        use_dnd_monitor::<String>(move |ev| {
            if let DndEvent::Cancelled { reason, .. } = ev {
                cancels_cb.borrow_mut().push(reason);
            }
        });
        rsx! {
            Draggable::<String> {
                id: "kb-focus-drag",
                drag_id: DragId::new(77),
                payload: "item".to_string(),
                on_drag_end: move |completion| ends.borrow_mut().push(completion),
                "Item"
            }
        }
    }

    fn app(props: FocusOutProps) -> Element {
        rsx! {
            DndProvider::<String> {
                Scene {
                    ends: props.ends,
                    cancels: props.cancels,
                    dnd_slot: props.dnd_slot,
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        FocusOutProps {
            ends: ends.clone(),
            cancels: cancels.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let drag = *ids.by_id.get("kb-focus-drag").expect("drag id");
    let dnd = dnd_slot.get().expect("dnd");

    // Keydown without focus on the Draggable (e.g., from a nested input) must not start a drag.
    dispatch_key(&mut dom, drag, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(!dom.in_runtime(|| dnd.dragging()));

    dispatch_focus(&mut dom, drag);
    dispatch_key(&mut dom, drag, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging() && dnd.mode() == DragMode::Keyboard));

    // Focus moving away mid-keyboard-drag cancels cleanly instead of stranding.
    dispatch_focusout(&mut dom, drag);
    dom.render_immediate(&mut ids);
    assert!(!dom.in_runtime(|| dnd.dragging()));
    assert_eq!(
        ends.borrow().as_slice(),
        &[DragCompletion::Cancelled(CancelReason::User)]
    );
    assert_eq!(cancels.borrow().as_slice(), &[CancelReason::User]);
}

#[test]
fn reorder_buttons_inside_draggable_stop_keydown_activation() {
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<String>>));

    #[derive(Clone, Props)]
    struct BubbleProps {
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    }
    impl PartialEq for BubbleProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn Scene(dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>) -> Element {
        let dnd = use_dnd::<String>();
        dnd_slot.set(Some(dnd));
        rsx! {
            Draggable::<String> {
                id: "outer-drag",
                payload: "row-1".to_string(),
                ReorderButtons {
                    id: "reorder-wrap",
                    index: 1,
                    total: 3,
                    on_sort: move |_| {},
                }
            }
        }
    }

    fn app(props: BubbleProps) -> Element {
        rsx! {
            DndProvider::<String> {
                Scene { dnd_slot: props.dnd_slot }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        BubbleProps {
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let wrap = *ids.by_id.get("reorder-wrap").expect("reorder-wrap id");
    let outer = *ids.by_id.get("outer-drag").expect("outer-drag id");
    let dnd = dnd_slot.get().expect("dnd");

    // Enter and Space on ReorderButtons must stop propagation before Draggable.
    dispatch_key(&mut dom, wrap, Key::Named(NamedKey::Enter));
    dispatch_key(&mut dom, wrap, Key::Character(" ".into()));
    dom.render_immediate(&mut ids);
    assert!(
        !dom.in_runtime(|| dnd.dragging()),
        "Enter/Space on ReorderButtons must not start a drag on the enclosing Draggable"
    );

    // Sanity check: pressing Enter directly on the focused Draggable still starts a drag.
    dispatch_focus(&mut dom, outer);
    dispatch_key(&mut dom, outer, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging()));
}

#[tokio::test(start_paused = true)]
async fn autoscroll_pointer_clock_stops_on_non_held_move_and_active_false() {
    let trigger = std::rc::Rc::new(Cell::new(AutoScrollTrigger::Auto));

    #[derive(Clone, Props)]
    struct ScrollProps {
        trigger: std::rc::Rc<Cell<AutoScrollTrigger>>,
    }
    impl PartialEq for ScrollProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.trigger, &other.trigger)
        }
    }

    fn app(props: ScrollProps) -> Element {
        rsx! {
            AutoScroll {
                id: "scroll-surface",
                trigger: props.trigger.get(),
                "content"
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        ScrollProps {
            trigger: trigger.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let surface = *ids.by_id.get("scroll-surface").expect("scroll-surface id");
    let rect = std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 200.0, 200.0)));
    let reads = std::rc::Rc::new(Cell::new(0usize));
    let scroll = std::rc::Rc::new(Cell::new(Point::new(0.0, 100.0)));
    dispatch_mounted(
        &mut dom,
        surface,
        TestMounted::with_scroll(rect, reads, scroll.clone()),
    );
    flush_dom(&mut dom, &mut ids);

    let tick_once = async |dom: &mut VirtualDom, ids: &mut ElementIdTracker| {
        tokio::time::advance(std::time::Duration::from_millis(16)).await;
        tokio::task::yield_now().await;
        flush_dom(dom, ids);
    };

    // 1. Held primary button starts ClockOwner::Pointer (scrolls upward near top edge).
    dispatch_pointer(
        &mut dom,
        surface,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 10.0),
            pointer_type: "mouse",
            is_primary: true,
            held: dioxus::html::input_data::MouseButtonSet::from(
                dioxus::html::input_data::MouseButton::Primary,
            ),
            trigger: None,
        },
    );
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    let after_start = scroll.get().y;
    assert!(
        after_start < 100.0,
        "held pointermove should start the pointer scroll clock, got y={after_start}"
    );

    // 2. Non-held hover move (e.g. after releasing outside the container) stops it.
    dispatch_pointer(
        &mut dom,
        surface,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(102.0, 10.0),
            pointer_type: "mouse",
            is_primary: true,
            held: dioxus::html::input_data::MouseButtonSet::empty(),
            trigger: None,
        },
    );
    flush_dom(&mut dom, &mut ids);
    let stopped_y = scroll.get().y;
    tick_once(&mut dom, &mut ids).await;
    assert_eq!(
        scroll.get().y,
        stopped_y,
        "non-held pointermove must stop ClockOwner::Pointer"
    );

    // 3. Restart via pointermove, then flip trigger to AutoScrollTrigger::Disabled -> stops Pointer clock too.
    dispatch_pointer(
        &mut dom,
        surface,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 10.0),
            pointer_type: "mouse",
            is_primary: true,
            held: dioxus::html::input_data::MouseButtonSet::from(
                dioxus::html::input_data::MouseButton::Primary,
            ),
            trigger: None,
        },
    );
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    let restarted_y = scroll.get().y;
    assert!(
        restarted_y < stopped_y,
        "held pointermove should resume scrolling"
    );

    trigger.set(AutoScrollTrigger::Disabled);
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    let gated_off_y = scroll.get().y;
    tick_once(&mut dom, &mut ids).await;
    assert_eq!(
        scroll.get().y,
        gated_off_y,
        "AutoScrollTrigger::Disabled must stop ClockOwner::Pointer as well as External"
    );
}

#[test]
fn flip_item_captures_initial_mount_baseline_and_animates_first_epoch() {
    let epoch = std::rc::Rc::new(Cell::new(0usize));

    #[derive(Clone, Props)]
    struct FlipProps {
        epoch: std::rc::Rc<Cell<usize>>,
    }
    impl PartialEq for FlipProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.epoch, &other.epoch)
        }
    }

    fn app(props: FlipProps) -> Element {
        rsx! {
            FlipItem {
                id: "flip-row",
                epoch: props.epoch.get(),
                style: "color: teal;",
                "row"
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        FlipProps {
            epoch: epoch.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let row_id = *ids.by_id.get("flip-row").expect("flip-row id");

    let rect = std::rc::Rc::new(Cell::new(Rect::new(0.0, 10.0, 100.0, 40.0)));
    let reads = std::rc::Rc::new(Cell::new(0usize));
    // Mount fires: must capture initial baseline rect (y = 10) into `prev`.
    dispatch_mounted(
        &mut dom,
        row_id,
        TestMounted::new(rect.clone(), reads.clone()),
    );
    flush_dom(&mut dom, &mut ids);
    assert_eq!(
        reads.get(),
        1,
        "onmounted must measure initial baseline rect so the first reorder animates"
    );

    // Move item to y = 90 and bump epoch for the VERY FIRST time.
    rect.set(Rect::new(0.0, 90.0, 100.0, 40.0));
    epoch.set(1);
    dom.mark_dirty(ScopeId::APP);
    // Step 1: render with new epoch (fires epoch effect which spawns measurement).
    dom.render_immediate(&mut ids);
    // Step 2: process spawned measurement -> sets FlipPhase::Invert(0, -80) and commits it.
    dom.process_events();
    dom.render_immediate(&mut ids);
    let inverted_html = dioxus_ssr::render(&dom);
    assert!(
        inverted_html.contains("translate(0px, -80px)"),
        "first epoch bump after mount must animate from initial baseline: {inverted_html}"
    );
    assert!(
        inverted_html.contains("color: teal;"),
        "caller style must survive the inverted frame: {inverted_html}"
    );

    // Flushing the async layout-flush roundtrip transitions back to Rest.
    flush_dom(&mut dom, &mut ids);
    let rest_html = dioxus_ssr::render(&dom);
    assert!(
        rest_html.contains("transform: none; transition: transform 200ms ease;"),
        "fallback FLIP must release cleanly to Rest: {rest_html}"
    );
    assert!(
        reads.get() >= 3,
        "expected mount baseline (1) + epoch measure (2) + fallback layout flush (3), got {}",
        reads.get()
    );
}

#[test]
fn sortable_list_keyed_reorder_refreshes_when_idle_and_begin_preserves_pointerdown_rects() {
    let order = std::rc::Rc::new(RefCell::new(vec!["a", "b"]));

    #[derive(Clone, Props)]
    struct ListProps {
        order: std::rc::Rc<RefCell<Vec<&'static str>>>,
    }
    impl PartialEq for ListProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.order, &other.order)
        }
    }

    fn app(props: ListProps) -> Element {
        let items = props.order.borrow().clone();
        let keys_items = items.clone();
        rsx! {
            SortableList {
                id: "sort-list",
                len: items.len(),
                item_key: move |ix: usize| keys_items[ix].to_string(),
                render: move |ix| {
                    let key = items[ix];
                    rsx! { span { id: "child-{key}", "{key}" } }
                },
                on_sort: move |_| {},
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        ListProps {
            order: order.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let container_id = *ids.by_id.get("sort-list").expect("sort-list id");
    let row_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, id)| *name == "mounted" && *id != container_id)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(row_ids.len(), 2, "2 rows register onmounted");
    let row_a_id = row_ids[0];
    let row_b_id = row_ids[1];

    let container_rect = std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 200.0, 80.0)));
    let container_reads = std::rc::Rc::new(Cell::new(0usize));
    let rect_a = std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 200.0, 40.0)));
    let reads_a = std::rc::Rc::new(Cell::new(0usize));
    let rect_b = std::rc::Rc::new(Cell::new(Rect::new(0.0, 40.0, 200.0, 40.0)));
    let reads_b = std::rc::Rc::new(Cell::new(0usize));

    dispatch_mounted(
        &mut dom,
        container_id,
        TestMounted::new(container_rect, container_reads.clone()),
    );
    dispatch_mounted(
        &mut dom,
        row_a_id,
        TestMounted::new(rect_a.clone(), reads_a.clone()),
    );
    dispatch_mounted(
        &mut dom,
        row_b_id,
        TestMounted::new(rect_b.clone(), reads_b.clone()),
    );
    flush_dom(&mut dom, &mut ids);
    let reads_after_mount = (reads_a.get(), reads_b.get());
    assert!(reads_after_mount.0 >= 1 && reads_after_mount.1 >= 1);

    // 1. Keyed reorder while idle must trigger a fresh measurement for moved DOM nodes.
    *order.borrow_mut() = vec!["b", "a"];
    rect_b.set(Rect::new(0.0, 0.0, 200.0, 40.0));
    rect_a.set(Rect::new(0.0, 40.0, 200.0, 40.0));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    assert!(
        reads_a.get() > reads_after_mount.0 && reads_b.get() > reads_after_mount.1,
        "idle keyed reorder must refresh rects: before={reads_after_mount:?} after=({}, {})",
        reads_a.get(),
        reads_b.get()
    );

    // 2. Pointerdown measures clean rest rects once; crossing threshold into Begin
    // must NOT re-measure transformed rows on top of those clean rects.
    dispatch_pointer(
        &mut dom,
        row_b_id,
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(50.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: dioxus::html::input_data::MouseButtonSet::from(
                dioxus::html::input_data::MouseButton::Primary,
            ),
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    flush_dom(&mut dom, &mut ids);
    let reads_after_down = (reads_a.get(), reads_b.get());

    dispatch_pointer(
        &mut dom,
        container_id,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(50.0, 65.0),
            pointer_type: "mouse",
            is_primary: true,
            held: dioxus::html::input_data::MouseButtonSet::from(
                dioxus::html::input_data::MouseButton::Primary,
            ),
            trigger: None,
        },
    );
    flush_dom(&mut dom, &mut ids);
    assert_eq!(
        (reads_a.get(), reads_b.get()),
        reads_after_down,
        "GestureEffect::Begin must preserve clean pointerdown rects instead of re-measuring displaced rows"
    );
}

#[test]
fn sortable_grid_registers_pointermove_only_on_container() {
    fn app() -> Element {
        rsx! {
            SortableGrid {
                len: 4,
                cols: 2,
                render: move |ix| rsx! { "tile-{ix}" },
                on_sort: move |_| {},
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let pointermove_listeners = ids
        .listeners
        .iter()
        .filter(|(name, _)| *name == "pointermove")
        .count();
    assert_eq!(
        pointermove_listeners, 1,
        "only the grid container (not the 4 tiles) must register pointermove"
    );
}

#[test]
fn drag_overlay_dynamic_settle_toggle_and_keyboard_settle_after_pointer_drag() {
    let settle_on = std::rc::Rc::new(Cell::new(false));
    let settled_calls = std::rc::Rc::new(Cell::new(0usize));
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<String>>));

    #[derive(Clone, Props)]
    struct DynSettleProps {
        settle_on: std::rc::Rc<Cell<bool>>,
        settled_calls: std::rc::Rc<Cell<usize>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    }
    impl PartialEq for DynSettleProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.settle_on, &other.settle_on)
        }
    }

    #[component]
    fn Scene(
        settle_on: bool,
        settled_calls: std::rc::Rc<Cell<usize>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    ) -> Element {
        let dnd = use_dnd::<String>();
        dnd_slot.set(Some(dnd));
        let settle = settle_on.then(|| {
            let calls = settled_calls.clone();
            SettleConfig::new(std::time::Duration::ZERO)
                .with_on_settled(EventHandler::new(move |()| calls.set(calls.get() + 1)))
        });
        rsx! {
            DragOverlay::<String> {
                id: "dyn-overlay",
                settle,
                "ghost"
            }
        }
    }

    fn app(props: DynSettleProps) -> Element {
        rsx! {
            DndProvider::<String> {
                Scene {
                    settle_on: props.settle_on.get(),
                    settled_calls: props.settled_calls,
                    dnd_slot: props.dnd_slot,
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        DynSettleProps {
            settle_on: settle_on.clone(),
            settled_calls: settled_calls.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let mut dnd = dnd_slot.get().expect("dnd");

    // Mount a pointer drag first so `node` gets populated while `settle == false`.
    dom.in_runtime(|| {
        dnd.start(
            "p".to_string(),
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
    });
    flush_dom(&mut dom, &mut ids);
    if let Some(&overlay_id) = ids.by_id.get("dyn-overlay") {
        let rect = std::rc::Rc::new(Cell::new(Rect::new(10.0, 10.0, 40.0, 20.0)));
        let reads = std::rc::Rc::new(Cell::new(0usize));
        dispatch_mounted(&mut dom, overlay_id, TestMounted::new(rect, reads));
    }
    dom.in_runtime(|| {
        let _ = dnd.take();
    });
    flush_dom(&mut dom, &mut ids);

    // Dynamically flip `settle` false -> true and `on_settled` None -> Some.
    settle_on.set(true);
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);

    // 1. Pointer settle with duration 0.0 must finish immediately and invoke new `on_settled`.
    dom.in_runtime(|| {
        dnd.start(
            "p2".to_string(),
            None,
            Point::new(10.0, 10.0),
            Point::default(),
            DropEffect::Move,
            DragMode::Pointer(PointerKind::Mouse),
        );
        let _ = dnd.take_settling(Rect::new(50.0, 50.0, 40.0, 20.0));
    });
    flush_dom(&mut dom, &mut ids);
    assert!(
        dom.in_runtime(|| dnd.settling().is_none()),
        "dynamically enabled settle must complete instead of stranding"
    );
    assert_eq!(settled_calls.get(), 1);

    // 2. Keyboard custom settle after prior pointer drag must also finish immediately.
    dom.in_runtime(|| {
        dnd.start(
            "kb".to_string(),
            None,
            Point::default(),
            Point::default(),
            DropEffect::Move,
            DragMode::Keyboard,
        );
        let _ = dnd.take_settling(Rect::new(50.0, 50.0, 40.0, 20.0));
    });
    flush_dom(&mut dom, &mut ids);
    assert!(
        dom.in_runtime(|| dnd.settling().is_none()),
        "keyboard custom settle after a pointer drag must finish immediately"
    );
    assert_eq!(settled_calls.get(), 2);
}

#[test]
fn nested_draggables_do_not_double_fire_keyboard_pickup_or_drop() {
    let drops = std::rc::Rc::new(RefCell::new(Vec::<String>::new()));
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<String>>));

    #[derive(Clone, Props)]
    struct NestedProps {
        drops: std::rc::Rc<RefCell<Vec<String>>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    }
    impl PartialEq for NestedProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.drops, &other.drops)
        }
    }

    #[component]
    fn Scene(
        drops: std::rc::Rc<RefCell<Vec<String>>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    ) -> Element {
        let dnd = use_dnd::<String>();
        dnd_slot.set(Some(dnd));
        rsx! {
            Draggable::<String> {
                id: "outer-item",
                drag_id: DragId::new(1),
                payload: "outer".to_string(),
                Draggable::<String> {
                    id: "inner-item",
                    drag_id: DragId::new(2),
                    payload: "inner".to_string(),
                    "Inner"
                }
            }
            DropZone::<String> {
                id: ZoneId::new(10),
                on_drop: move |o: DropOutcome<String>| drops.borrow_mut().push(o.payload),
                "Target"
            }
        }
    }

    fn app(props: NestedProps) -> Element {
        rsx! {
            DndProvider::<String> {
                Scene {
                    drops: props.drops,
                    dnd_slot: props.dnd_slot,
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        NestedProps {
            drops: drops.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let inner = *ids.by_id.get("inner-item").expect("inner-item id");
    let dnd = dnd_slot.get().expect("dnd");

    // Pick up inner via Enter -> must NOT pick up outer.
    dispatch_focus(&mut dom, inner);
    dispatch_key(&mut dom, inner, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging() && dnd.drag_id() == Some(DragId::new(2))));

    // Drop inner via Enter -> must drop inner and stay idle (NOT immediately pick up outer).
    dispatch_key(&mut dom, inner, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert_eq!(drops.borrow().as_slice(), &["inner".to_string()]);
    assert!(
        !dom.in_runtime(|| dnd.dragging()),
        "dropping inner Draggable must stop propagation and not pick up outer Draggable"
    );
}

#[test]
fn tree_target_unmeasured_keyboard_drop_defaults_to_into() {
    let drops = std::rc::Rc::new(RefCell::new(Vec::<TreeDropEvent<String>>::new()));
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<String>>));

    #[derive(Clone, Props)]
    struct UnmeasuredTreeProps {
        drops: std::rc::Rc<RefCell<Vec<TreeDropEvent<String>>>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    }
    impl PartialEq for UnmeasuredTreeProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.drops, &other.drops)
        }
    }

    #[component]
    fn Scene(
        drops: std::rc::Rc<RefCell<Vec<TreeDropEvent<String>>>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    ) -> Element {
        let dnd = use_dnd::<String>();
        dnd_slot.set(Some(dnd));
        rsx! {
            Draggable::<String> {
                id: "tree-drag",
                payload: "file".to_string(),
                "File"
            }
            TreeNodeTarget::<String> {
                node: NodeId(99),
                accepts: move |(_, intent): (String, DropIntent)| intent == DropIntent::Into,
                on_drop: move |ev| drops.borrow_mut().push(ev),
                "Folder"
            }
        }
    }

    fn app(props: UnmeasuredTreeProps) -> Element {
        rsx! {
            DndProvider::<String> {
                Scene {
                    drops: props.drops,
                    dnd_slot: props.dnd_slot,
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        UnmeasuredTreeProps {
            drops: drops.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let drag = *ids.by_id.get("tree-drag").expect("tree-drag id");
    let dnd = dnd_slot.get().expect("dnd");

    dispatch_focus(&mut dom, drag);
    dispatch_key(&mut dom, drag, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(
        dom.in_runtime(|| dnd.dragging()),
        "Enter on focused Draggable must start keyboard drag"
    );

    dispatch_key(&mut dom, drag, Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(
        !dom.in_runtime(|| dnd.dragging()),
        "second Enter must complete the keyboard drop and leave drag state idle"
    );
    assert_eq!(
        drops.borrow().as_slice(),
        &[TreeDropEvent::new(
            "file".to_string(),
            NodeId(99),
            DropIntent::Into
        )]
    );
}

#[tokio::test(start_paused = true)]
async fn auto_scroll_external_trigger_tracks_pointer_and_stops_on_idle() {
    let trigger = std::rc::Rc::new(Cell::new(AutoScrollTrigger::Auto));
    let scrolled = std::rc::Rc::new(RefCell::new(Vec::<Point>::new()));

    #[derive(Clone, Props)]
    struct ExternalScrollProps {
        trigger: std::rc::Rc<Cell<AutoScrollTrigger>>,
        scrolled: std::rc::Rc<RefCell<Vec<Point>>>,
    }
    impl PartialEq for ExternalScrollProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.trigger, &other.trigger)
        }
    }

    fn app(props: ExternalScrollProps) -> Element {
        let scrolled = props.scrolled.clone();
        rsx! {
            AutoScroll {
                id: "ext-scroll",
                trigger: props.trigger.get(),
                on_scroll: move |offset| scrolled.borrow_mut().push(offset),
                "content"
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        ExternalScrollProps {
            trigger: trigger.clone(),
            scrolled: scrolled.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let surface = *ids.by_id.get("ext-scroll").expect("ext-scroll id");
    let rect = std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 200.0, 200.0)));
    let reads = std::rc::Rc::new(Cell::new(0usize));
    let scroll = std::rc::Rc::new(Cell::new(Point::new(0.0, 100.0)));
    dispatch_mounted(
        &mut dom,
        surface,
        TestMounted::with_scroll(rect, reads, scroll.clone()),
    );
    flush_dom(&mut dom, &mut ids);
    assert_eq!(scrolled.borrow().as_slice(), &[Point::new(0.0, 100.0)]);
    scrolled.borrow_mut().clear();

    let tick_once = async |dom: &mut VirtualDom, ids: &mut ElementIdTracker| {
        tokio::time::advance(std::time::Duration::from_millis(16)).await;
        tokio::task::yield_now().await;
        flush_dom(dom, ids);
    };

    tick_once(&mut dom, &mut ids).await;
    assert_eq!(
        scroll.get().y,
        100.0,
        "idle Auto trigger must not tick scroll clock"
    );

    trigger.set(AutoScrollTrigger::External(Point::new(100.0, 10.0)));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    let after_top_y = scroll.get().y;
    assert!(
        after_top_y < 100.0,
        "External(top_edge) tick must scroll upward (negative dy), got y={after_top_y}"
    );
    assert_eq!(
        scrolled.borrow().last().copied(),
        Some(Point::new(0.0, after_top_y))
    );

    trigger.set(AutoScrollTrigger::External(Point::new(100.0, 190.0)));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    let after_bottom_y = scroll.get().y;
    assert!(
        after_bottom_y > after_top_y,
        "External(bottom_edge) tick must reverse scroll direction (positive dy): {after_top_y} -> {after_bottom_y}"
    );
    assert_eq!(
        scrolled.borrow().last().copied(),
        Some(Point::new(0.0, after_bottom_y))
    );

    trigger.set(AutoScrollTrigger::External(Point::new(100.0, 100.0)));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    let center_y = scroll.get().y;
    tick_once(&mut dom, &mut ids).await;
    assert_eq!(
        scroll.get().y,
        center_y,
        "External(center) must stop the clock once the surface rect is measured"
    );

    trigger.set(AutoScrollTrigger::External(Point::new(100.0, 10.0)));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    let resumed_y = scroll.get().y;
    assert!(resumed_y < center_y);

    trigger.set(AutoScrollTrigger::Auto);
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    let auto_y = scroll.get().y;
    tick_once(&mut dom, &mut ids).await;
    assert_eq!(
        scroll.get().y,
        auto_y,
        "returning from External to Auto must stop external scroll clock"
    );

    trigger.set(AutoScrollTrigger::External(Point::new(100.0, 10.0)));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    let rearmed_y = scroll.get().y;
    assert!(rearmed_y < auto_y);

    trigger.set(AutoScrollTrigger::Disabled);
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    let disabled_y = scroll.get().y;
    tick_once(&mut dom, &mut ids).await;
    assert_eq!(
        scroll.get().y,
        disabled_y,
        "AutoScrollTrigger::Disabled must stop external scroll clock"
    );

    dispatch_pointer(
        &mut dom,
        surface,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(100.0, 10.0),
            pointer_type: "mouse",
            is_primary: true,
            held: dioxus::html::input_data::MouseButtonSet::from(
                dioxus::html::input_data::MouseButton::Primary,
            ),
            trigger: None,
        },
    );
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    assert_eq!(
        scroll.get().y,
        disabled_y,
        "held pointermove must not restart scroll clock while Disabled"
    );
}

#[test]
fn auto_scroll_native_onscroll_reports_offset_and_deduplicates() {
    let scrolled = std::rc::Rc::new(RefCell::new(Vec::<Point>::new()));

    #[derive(Clone, Props)]
    struct NativeScrollProps {
        scrolled: std::rc::Rc<RefCell<Vec<Point>>>,
    }
    impl PartialEq for NativeScrollProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.scrolled, &other.scrolled)
        }
    }

    fn app(props: NativeScrollProps) -> Element {
        let scrolled = props.scrolled.clone();
        rsx! {
            AutoScroll {
                id: "native-scroll",
                on_scroll: move |offset| scrolled.borrow_mut().push(offset),
                "content"
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        NativeScrollProps {
            scrolled: scrolled.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let surface = *ids.by_id.get("native-scroll").expect("native-scroll id");

    // Native scroll event delivers offset synchronously without needing MountedData IPC.
    dispatch_scroll(&mut dom, surface, 12.0, 140.0);
    // Duplicate offset is deduplicated.
    dispatch_scroll(&mut dom, surface, 12.0, 140.0);
    // Non-finite offsets are ignored instead of poisoning last_offset.
    dispatch_scroll(&mut dom, surface, f64::NAN, 200.0);
    dispatch_scroll(&mut dom, surface, 0.0, f64::INFINITY);
    // New offset fires again.
    dispatch_scroll(&mut dom, surface, 0.0, 260.0);

    assert_eq!(
        scrolled.borrow().as_slice(),
        &[Point::new(12.0, 140.0), Point::new(0.0, 260.0)]
    );
}

#[tokio::test(start_paused = true)]
async fn auto_scroll_live_onscroll_cancels_stale_mount_probe_clears_blocked_and_stops_external_to_active(
) {
    let scrolled = std::rc::Rc::new(RefCell::new(Vec::<Point>::new()));
    let trigger = std::rc::Rc::new(Cell::new(AutoScrollTrigger::Auto));

    #[derive(Clone, Props)]
    struct RaceProps {
        scrolled: std::rc::Rc<RefCell<Vec<Point>>>,
        trigger: std::rc::Rc<Cell<AutoScrollTrigger>>,
    }
    impl PartialEq for RaceProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.scrolled, &other.scrolled)
        }
    }
    fn app(props: RaceProps) -> Element {
        let scrolled = props.scrolled.clone();
        rsx! {
            AutoScroll {
                id: "race-scroll",
                trigger: props.trigger.get(),
                on_scroll: move |offset| scrolled.borrow_mut().push(offset),
                "content"
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        RaceProps {
            scrolled: scrolled.clone(),
            trigger: trigger.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    let surface = *ids.by_id.get("race-scroll").expect("race-scroll id");

    // 1. Mount with a slow initial offset probe, then fire a live `onscroll` before it resolves.
    let deferred = DeferredScrollRead::new();
    let rect = std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 200.0, 200.0)));
    let reads = std::rc::Rc::new(Cell::new(0usize));
    let scroll = std::rc::Rc::new(Cell::new(Point::new(0.0, 0.0)));
    dispatch_mounted(
        &mut dom,
        surface,
        TestMounted::with_deferred_initial_scroll(rect, reads, scroll.clone(), deferred.clone()),
    );
    flush_dom(&mut dom, &mut ids);
    assert!(scrolled.borrow().is_empty(), "mount probe still pending");

    dispatch_scroll(&mut dom, surface, 0.0, 240.0);
    assert_eq!(scrolled.borrow().as_slice(), &[Point::new(0.0, 240.0)]);

    // Resolving the stale mount probe (0, 50) must NOT overwrite (0, 240) or emit a stale callback.
    deferred.resolve(Point::new(0.0, 50.0));
    flush_dom(&mut dom, &mut ids);
    assert_eq!(
        scrolled.borrow().as_slice(),
        &[Point::new(0.0, 240.0)],
        "stale mount probe must be cancelled/ignored once live onscroll has fired"
    );

    let tick_once = async |dom: &mut VirtualDom, ids: &mut ElementIdTracker| {
        tokio::time::advance(std::time::Duration::from_millis(16)).await;
        tokio::task::yield_now().await;
        flush_dom(dom, ids);
    };

    // 2. Hit the top boundary (y = 0.0) so Neg Y becomes blocked; a live `onscroll` clears it.
    scroll.set(Point::new(0.0, 0.0));
    trigger.set(AutoScrollTrigger::External(Point::new(100.0, 10.0)));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    assert_eq!(scroll.get().y, 0.0);

    // User scrolls away from the top boundary; `onscroll` clears the blocked Neg Y axis.
    scroll.set(Point::new(0.0, 80.0));
    dispatch_scroll(&mut dom, surface, 0.0, 80.0);
    // Re-trigger External at top edge -> now unblocked and scrolls upward from 80.0.
    trigger.set(AutoScrollTrigger::External(Point::new(100.0, 11.0)));
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    tick_once(&mut dom, &mut ids).await;
    let unblocked_y = scroll.get().y;
    assert!(
        unblocked_y < 80.0,
        "onscroll must clear blocked boundary axes so auto-scroll resumes, got y={unblocked_y}"
    );

    // 3. Transitioning `External -> Active` stops the external clock.
    trigger.set(AutoScrollTrigger::Active);
    dom.mark_dirty(ScopeId::APP);
    flush_dom(&mut dom, &mut ids);
    let stopped_y = scroll.get().y;
    tick_once(&mut dom, &mut ids).await;
    assert_eq!(
        scroll.get().y,
        stopped_y,
        "transitioning External -> Active must stop the external clock"
    );
}

#[test]
fn sortable_group_accepts_rejects_drop_and_dynamic_wip_limit() {
    use std::collections::HashMap;

    const BACKLOG: SortableGroupId = SortableGroupId::new(8101);
    const DOING: SortableGroupId = SortableGroupId::new(8102);
    const WIP: usize = 2;

    let reorders = std::rc::Rc::new(RefCell::new(Vec::<ReorderEvent<u32>>::new()));
    let registry_slot = std::rc::Rc::new(Cell::new(None::<ZoneRegistry<SortablePayload<u32>>>));

    #[derive(Clone, Props)]
    struct WipProps {
        reorders: std::rc::Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        registry_slot: std::rc::Rc<Cell<Option<ZoneRegistry<SortablePayload<u32>>>>>,
    }
    impl PartialEq for WipProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.reorders, &other.reorders)
        }
    }

    #[component]
    fn Board(
        reorders: std::rc::Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        registry_slot: std::rc::Rc<Cell<Option<ZoneRegistry<SortablePayload<u32>>>>>,
    ) -> Element {
        let mut board =
            use_signal(|| HashMap::from([(BACKLOG, vec![1u32, 2, 3]), (DOING, vec![4u32])]));
        let registry = use_zone_registry::<SortablePayload<u32>>();
        registry_slot.set(Some(registry));

        let reorders_backlog = reorders.clone();
        let reorders_doing = reorders;

        rsx! {
            DragSimProbe::<SortablePayload<u32>> {}
            SortableGroup::<u32> {
                id: BACKLOG,
                label: "Backlog",
                on_reorder: move |ev: ReorderEvent<u32>| {
                    reorders_backlog.borrow_mut().push(ev.clone());
                    let _ = apply_group_reorder(&mut board.write(), &ev);
                },
                for (ix, id) in board.read().get(&BACKLOG).cloned().unwrap_or_default().into_iter().enumerate() {
                    SortableItem::<u32> {
                        key: "{id}",
                        id,
                        position: ix,
                        label: format!("Card {id}"),
                        "Card {id}"
                    }
                }
            }
            SortableGroup::<u32> {
                id: DOING,
                label: "Doing",
                accepts: move |p: SortablePayload<u32>| {
                    p.group == DOING || board.read().get(&DOING).map_or(0, Vec::len) < WIP
                },
                on_reorder: move |ev: ReorderEvent<u32>| {
                    reorders_doing.borrow_mut().push(ev.clone());
                    let _ = apply_group_reorder(&mut board.write(), &ev);
                },
                for (ix, id) in board.read().get(&DOING).cloned().unwrap_or_default().into_iter().enumerate() {
                    SortableItem::<u32> {
                        key: "{id}",
                        id,
                        position: ix,
                        label: format!("Card {id}"),
                        "Card {id}"
                    }
                }
            }
        }
    }

    fn app(props: WipProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                Board {
                    reorders: props.reorders,
                    registry_slot: props.registry_slot,
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        WipProps {
            reorders: reorders.clone(),
            registry_slot: registry_slot.clone(),
        },
    );
    dom.rebuild_in_place();

    let registry = registry_slot.get().expect("zone registry");
    let zone_by_label = |dom: &VirtualDom, label: &str| -> ZoneId {
        dom.in_runtime(|| {
            registry
                .records()
                .into_iter()
                .find(|r| r.label.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("zone with label {label:?}"))
                .id
        })
    };

    let mut sim = drag_sim::<SortablePayload<u32>>();
    let backlog_zone = zone_by_label(&dom, "Backlog");
    let doing_zone = zone_by_label(&dom, "Doing");
    let card_4_zone = zone_by_label(&dom, "Card 4");

    // Keep BACKLOG far from DOING so release snap never bridges between columns.
    sim.place(&dom, backlog_zone, Rect::new(0.0, 0.0, 100.0, 200.0));
    sim.place(&dom, doing_zone, Rect::new(300.0, 0.0, 150.0, 200.0));
    sim.place(&dom, card_4_zone, Rect::new(300.0, 10.0, 150.0, 40.0));

    // 1. Under WIP (1 < 2): dropping Card 1 from Backlog onto Doing's Card 4 succeeds.
    sim.pick_up(&dom, SortablePayload::new(BACKLOG, 1, 0));
    sim.move_to(&dom, Point::new(350.0, 20.0));
    assert_eq!(sim.over(&dom), Some(card_4_zone));
    assert_eq!(sim.release(&dom), Some(card_4_zone));
    rerender(&mut dom);
    assert_eq!(reorders.borrow().len(), 1);
    assert_eq!(reorders.borrow()[0].active, 1);
    assert_eq!(reorders.borrow()[0].to_group, DOING);

    // Re-place the newly mounted Card 1 inside Doing alongside Card 4.
    let card_1_zone = zone_by_label(&dom, "Card 1");
    let card_4_zone = zone_by_label(&dom, "Card 4");
    sim.place(&dom, doing_zone, Rect::new(300.0, 0.0, 150.0, 200.0));
    sim.place(&dom, card_1_zone, Rect::new(300.0, 10.0, 150.0, 40.0));
    sim.place(&dom, card_4_zone, Rect::new(300.0, 60.0, 150.0, 40.0));

    // 2. At WIP (2 == 2): dropping Card 2 from Backlog onto Doing background is rejected.
    sim.pick_up(&dom, SortablePayload::new(BACKLOG, 2, 0));
    sim.move_to(&dom, Point::new(350.0, 150.0));
    assert_eq!(
        sim.over(&dom),
        None,
        "Doing group background must reject hover at WIP cap"
    );
    assert_eq!(
        sim.release(&dom),
        None,
        "Doing group background must reject drop at WIP cap"
    );
    assert_eq!(
        reorders.borrow().len(),
        1,
        "on_reorder must not fire for rejected group background drop"
    );

    // 3. At WIP (2 == 2): dropping Card 2 from Backlog onto nested SortableItem is also rejected.
    sim.pick_up(&dom, SortablePayload::new(BACKLOG, 2, 0));
    sim.move_to(&dom, Point::new(350.0, 75.0));
    assert_eq!(
        sim.over(&dom),
        None,
        "nested SortableItem must inherit Doing group WIP rejection"
    );
    assert_eq!(
        sim.release(&dom),
        None,
        "nested SortableItem must reject drop at WIP cap"
    );
    assert_eq!(
        reorders.borrow().len(),
        1,
        "on_reorder must not fire for rejected nested item drop"
    );

    // 4. At WIP (2 == 2): same-group reorder inside Doing remains accepted.
    sim.pick_up(&dom, SortablePayload::new(DOING, 4, 1));
    sim.move_to(&dom, Point::new(350.0, 20.0));
    assert_eq!(sim.over(&dom), Some(card_1_zone));
    assert_eq!(sim.release(&dom), Some(card_1_zone));
    assert_eq!(reorders.borrow().len(), 2);
    assert_eq!(reorders.borrow()[1].active, 4);
    assert_eq!(reorders.borrow()[1].to_group, DOING);
}

#[test]
fn sortable_grid_live_preview_and_swap_mode_render_transforms() {
    #[derive(Clone, Props)]
    struct GridPreviewProps {
        live_preview: bool,
    }
    impl PartialEq for GridPreviewProps {
        fn eq(&self, other: &Self) -> bool {
            self.live_preview == other.live_preview
        }
    }

    fn app(props: GridPreviewProps) -> Element {
        rsx! {
            SortableGrid {
                id: "grid-root",
                len: 4,
                cols: 2,
                mode: ReorderMode::Swap,
                live_preview: props.live_preview,
                render: move |ix| rsx! { span { "tile-{ix}" } },
                on_sort: move |_| {},
            }
        }
    }

    let drive_swap_drag = |live_preview: bool| -> String {
        let mut dom = VirtualDom::new_with_props(app, GridPreviewProps { live_preview });
        let mut ids = ElementIdTracker::default();
        dom.rebuild(&mut ids);

        let grid_id = *ids.by_id.get("grid-root").expect("grid-root id");
        let tile_ids: Vec<ElementId> = ids
            .listeners
            .iter()
            .filter(|(name, id)| *name == "mounted" && *id != grid_id)
            .map(|(_, id)| *id)
            .collect();
        assert_eq!(tile_ids.len(), 4, "4 grid tiles register onmounted");

        let rects = [
            Rect::new(0.0, 0.0, 100.0, 100.0),
            Rect::new(100.0, 0.0, 100.0, 100.0),
            Rect::new(0.0, 100.0, 100.0, 100.0),
            Rect::new(100.0, 100.0, 100.0, 100.0),
        ];
        for (tile_id, rect) in tile_ids.iter().copied().zip(rects) {
            dispatch_mounted(
                &mut dom,
                tile_id,
                TestMounted::new(
                    std::rc::Rc::new(Cell::new(rect)),
                    std::rc::Rc::new(Cell::new(0)),
                ),
            );
        }
        flush_dom(&mut dom, &mut ids);

        dispatch_pointer(
            &mut dom,
            tile_ids[0],
            "pointerdown",
            TestPointer {
                pointer_id: 1,
                client: Point::new(50.0, 50.0),
                pointer_type: "mouse",
                is_primary: true,
                held: dioxus::html::input_data::MouseButtonSet::from(
                    dioxus::html::input_data::MouseButton::Primary,
                ),
                trigger: Some(dioxus::html::input_data::MouseButton::Primary),
            },
        );
        flush_dom(&mut dom, &mut ids);

        dispatch_pointer(
            &mut dom,
            grid_id,
            "pointermove",
            TestPointer {
                pointer_id: 1,
                client: Point::new(150.0, 150.0),
                pointer_type: "mouse",
                is_primary: true,
                held: dioxus::html::input_data::MouseButtonSet::from(
                    dioxus::html::input_data::MouseButton::Primary,
                ),
                trigger: None,
            },
        );
        flush_dom(&mut dom, &mut ids);
        dioxus_ssr::render(&dom)
    };

    let preview_html = drive_swap_drag(true);
    assert!(preview_html.contains(r#"data-mode="swap""#));
    assert!(preview_html.contains(r#"data-dragging="true""#));
    assert!(preview_html.contains(r#"data-drop-target="true""#));
    assert!(
        preview_html.contains("translate(100px, 100px); transition: transform 200ms cubic-bezier(0.2, 0, 0, 1); z-index: 10;"),
        "active swap tile must translate to hovered slot with elevated z-index: {preview_html}"
    );
    assert!(
        preview_html.contains(
            "translate(-100px, -100px); transition: transform 200ms cubic-bezier(0.2, 0, 0, 1);"
        ),
        "hovered swap tile must translate to active slot: {preview_html}"
    );
    assert!(
        !preview_html.contains("translate(-100px, 0px)")
            && !preview_html.contains("translate(100px, -100px)"),
        "swap mode must leave intermediate tiles untranslated: {preview_html}"
    );

    let static_html = drive_swap_drag(false);
    assert!(static_html.contains(r#"data-dragging="true""#));
    assert!(static_html.contains(r#"data-drop-target="true""#));
    assert!(
        !static_html.contains("translate(100px, 100px)")
            && !static_html.contains("translate(-100px, -100px)")
            && !static_html.contains("transition: transform"),
        "live_preview: false must omit preview transforms and transitions: {static_html}"
    );
    assert_eq!(
        static_html
            .matches("transform: translate(0px, 0px); transition: none;")
            .count(),
        4,
        "live_preview: false must keep all 4 tiles at zero transform: {static_html}"
    );
}

#[test]
fn canvas_drop_zone_accepts_and_effect_negotiation_gate_state_and_drop() {
    #[derive(Clone, Props)]
    struct AcceptsProps {
        drops: std::rc::Rc<RefCell<Vec<CanvasDrop<u8>>>>,
    }
    impl PartialEq for AcceptsProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.drops, &other.drops)
        }
    }

    fn accepts_app(props: AcceptsProps) -> Element {
        let drops = props.drops.clone();
        rsx! {
            DndProvider::<u8> {
                DragSimProbe::<u8> {}
                CanvasDropZone::<u8> {
                    id: ZoneId::new(9001),
                    accepts: move |v: u8| v >= 10,
                    on_drop: move |d: CanvasDrop<u8>| drops.borrow_mut().push(d),
                    "canvas"
                }
            }
        }
    }

    let drops = std::rc::Rc::new(RefCell::new(Vec::new()));
    let mut dom = VirtualDom::new_with_props(
        accepts_app,
        AcceptsProps {
            drops: drops.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u8>();
    sim.place(&dom, ZoneId::new(9001), Rect::new(0.0, 0.0, 200.0, 200.0));

    sim.pick_up(&dom, 5u8);
    sim.move_to(&dom, Point::new(50.0, 50.0));
    rerender(&mut dom);
    let rejected_html = dioxus_ssr::render(&dom);
    assert_eq!(sim.over(&dom), None);
    assert!(
        !rejected_html.contains("data-active") && !rejected_html.contains("data-over"),
        "rejected payload must suppress data-active and data-over: {rejected_html}"
    );
    assert_eq!(sim.release(&dom), None);
    assert!(drops.borrow().is_empty());

    sim.pick_up(&dom, 12u8);
    sim.move_to(&dom, Point::new(50.0, 50.0));
    rerender(&mut dom);
    let accepted_html = dioxus_ssr::render(&dom);
    assert_eq!(sim.over(&dom), Some(ZoneId::new(9001)));
    assert!(
        accepted_html.contains(r#"data-active="true""#)
            && accepted_html.contains(r#"data-over="true""#),
        "accepted payload must set data-active and data-over: {accepted_html}"
    );
    assert_eq!(sim.release(&dom), Some(ZoneId::new(9001)));
    assert_eq!(drops.borrow().len(), 1);
    assert_eq!(drops.borrow()[0].payload, 12);

    #[derive(Clone, Props)]
    struct QueryProps {
        drops: std::rc::Rc<RefCell<Vec<CanvasDrop<u8>>>>,
        accepts_calls: std::rc::Rc<Cell<usize>>,
        query_calls: std::rc::Rc<Cell<usize>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<u8>>>>,
    }
    impl PartialEq for QueryProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.drops, &other.drops)
        }
    }

    #[component]
    fn QueryScene(
        drops: std::rc::Rc<RefCell<Vec<CanvasDrop<u8>>>>,
        accepts_calls: std::rc::Rc<Cell<usize>>,
        query_calls: std::rc::Rc<Cell<usize>>,
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<u8>>>>,
    ) -> Element {
        let dnd = use_dnd::<u8>();
        dnd_slot.set(Some(dnd));
        rsx! {
            DragSimProbe::<u8> {}
            CanvasDropZone::<u8> {
                id: ZoneId::new(9002),
                allowed_effects: DropEffects::COPY,
                accepts: move |_: u8| {
                    accepts_calls.set(accepts_calls.get() + 1);
                    true
                },
                accepts_query: move |query: DropQuery<u8>| {
                    query_calls.set(query_calls.get() + 1);
                    query.proposed_effect == DropEffect::Copy
                },
                on_drop: move |d: CanvasDrop<u8>| drops.borrow_mut().push(d),
                "copy-canvas"
            }
        }
    }

    fn query_app(props: QueryProps) -> Element {
        rsx! {
            DndProvider::<u8> {
                QueryScene {
                    drops: props.drops,
                    accepts_calls: props.accepts_calls,
                    query_calls: props.query_calls,
                    dnd_slot: props.dnd_slot,
                }
            }
        }
    }

    let copy_drops = std::rc::Rc::new(RefCell::new(Vec::new()));
    let accepts_calls = std::rc::Rc::new(Cell::new(0usize));
    let query_calls = std::rc::Rc::new(Cell::new(0usize));
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<u8>>));
    let mut dom = VirtualDom::new_with_props(
        query_app,
        QueryProps {
            drops: copy_drops.clone(),
            accepts_calls: accepts_calls.clone(),
            query_calls: query_calls.clone(),
            dnd_slot: dnd_slot.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u8>();
    let mut dnd = dnd_slot.get().expect("dnd");
    sim.place(&dom, ZoneId::new(9002), Rect::new(0.0, 0.0, 200.0, 200.0));

    sim.pick_up(&dom, 7u8);
    sim.move_to(&dom, Point::new(50.0, 50.0));
    rerender(&mut dom);
    assert_eq!(sim.over(&dom), None);
    let move_html = dioxus_ssr::render(&dom);
    assert!(!move_html.contains("data-active") && !move_html.contains("data-over"));
    assert_eq!(sim.release(&dom), None);
    assert!(copy_drops.borrow().is_empty());

    sim.pick_up(&dom, 7u8);
    sim.move_to(&dom, Point::new(50.0, 50.0));
    assert_eq!(
        sim.release_as(&dom, DropEffect::Copy),
        Some(ZoneId::new(9002))
    );
    assert_eq!(copy_drops.borrow().len(), 1);
    assert_eq!(copy_drops.borrow()[0].payload, 7);

    dom.in_runtime(|| {
        dnd.start(
            7u8,
            None,
            Point::new(50.0, 50.0),
            Point::default(),
            DropEffect::None,
            DragMode::Pointer(PointerKind::Mouse),
        );
    });
    accepts_calls.set(0);
    query_calls.set(0);
    rerender(&mut dom);
    let none_html = dioxus_ssr::render(&dom);
    assert!(!none_html.contains("data-active") && !none_html.contains("data-over"));
    assert_eq!(accepts_calls.get(), 0);
    assert_eq!(query_calls.get(), 0);

    assert_eq!(sim.release_as(&dom, DropEffect::None), None);
    assert_eq!(accepts_calls.get(), 0);
    assert_eq!(query_calls.get(), 0);
    assert_eq!(copy_drops.borrow().len(), 1);
}

#[test]
fn canvas_drop_zone_reactive_policy_preserves_rect_and_viewport_reports_world_coords() {
    #[derive(Clone, Props)]
    struct ReactiveCanvasProps {
        allow: std::rc::Rc<Cell<bool>>,
        allowed_effects: std::rc::Rc<Cell<DropEffects>>,
        drops: std::rc::Rc<RefCell<Vec<CanvasDrop<u8>>>>,
        registry_slot: std::rc::Rc<Cell<Option<ZoneRegistry<u8>>>>,
    }
    impl PartialEq for ReactiveCanvasProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.allow, &other.allow)
        }
    }

    #[component]
    fn Scene(
        allow: bool,
        allowed_effects: DropEffects,
        drops: std::rc::Rc<RefCell<Vec<CanvasDrop<u8>>>>,
        registry_slot: std::rc::Rc<Cell<Option<ZoneRegistry<u8>>>>,
    ) -> Element {
        let registry = use_zone_registry::<u8>();
        registry_slot.set(Some(registry));
        rsx! {
            DragSimProbe::<u8> {}
            CanvasDropZone::<u8> {
                id: ZoneId::new(9003),
                viewport: Some(CanvasViewport::new(Point::new(100.0, 50.0), 2.0)),
                snap: Some(SnapGrid::new(16.0)),
                accepts: move |_: u8| allow,
                allowed_effects,
                on_drop: move |d: CanvasDrop<u8>| drops.borrow_mut().push(d),
                "world-canvas"
            }
        }
    }

    fn app(props: ReactiveCanvasProps) -> Element {
        rsx! {
            DndProvider::<u8> {
                Scene {
                    allow: props.allow.get(),
                    allowed_effects: props.allowed_effects.get(),
                    drops: props.drops,
                    registry_slot: props.registry_slot,
                }
            }
        }
    }

    let allow = std::rc::Rc::new(Cell::new(false));
    let allowed_effects = std::rc::Rc::new(Cell::new(DropEffects::EMPTY));
    let drops = std::rc::Rc::new(RefCell::new(Vec::new()));
    let registry_slot = std::rc::Rc::new(Cell::new(None::<ZoneRegistry<u8>>));
    let mut dom = VirtualDom::new_with_props(
        app,
        ReactiveCanvasProps {
            allow: allow.clone(),
            allowed_effects: allowed_effects.clone(),
            drops: drops.clone(),
            registry_slot: registry_slot.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u8>();
    let registry = registry_slot.get().expect("registry");
    let canvas_rect = Rect::new(20.0, 10.0, 400.0, 300.0);
    sim.place(&dom, ZoneId::new(9003), canvas_rect);

    sim.pick_up(&dom, 9u8);
    sim.move_to(&dom, Point::new(340.0, 210.0));
    rerender(&mut dom);
    assert_eq!(sim.over(&dom), None);
    let closed_html = dioxus_ssr::render(&dom);
    assert!(!closed_html.contains("data-active") && !closed_html.contains("data-over"));
    assert_eq!(sim.release(&dom), None);
    assert!(drops.borrow().is_empty());

    allow.set(true);
    allowed_effects.set(DropEffects::ALL);
    dom.mark_dirty(ScopeId::APP);
    // Two passes: render schedules use_registered_zone's sync effect, then the next pass runs it.
    rerender(&mut dom);
    rerender(&mut dom);
    assert_eq!(
        dom.in_runtime(|| registry.cached_rect(ZoneId::new(9003))),
        Some(canvas_rect),
        "reactive accepts/allowed_effects updates must not remount or clear cached rect"
    );

    sim.pick_up(&dom, 9u8);
    sim.move_to(&dom, Point::new(340.0, 210.0));
    rerender(&mut dom);
    let open_html = dioxus_ssr::render(&dom);
    assert_eq!(sim.over(&dom), Some(ZoneId::new(9003)));
    assert!(
        open_html.contains(r#"data-active="true""#) && open_html.contains(r#"data-over="true""#)
    );
    assert_eq!(sim.release(&dom), Some(ZoneId::new(9003)));

    assert_eq!(
        drops.borrow().as_slice(),
        &[CanvasDrop::new(
            9,
            Point::new(112.0, 80.0),
            Point::new(110.0, 75.0)
        )]
    );

    allow.set(false);
    dom.mark_dirty(ScopeId::APP);
    rerender(&mut dom);
    rerender(&mut dom);
    assert_eq!(
        dom.in_runtime(|| registry.cached_rect(ZoneId::new(9003))),
        Some(canvas_rect)
    );
    sim.pick_up(&dom, 9u8);
    sim.move_to(&dom, Point::new(340.0, 210.0));
    rerender(&mut dom);
    assert_eq!(sim.over(&dom), None);
    assert_eq!(sim.release(&dom), None);
    assert_eq!(drops.borrow().len(), 1);
}

#[test]
fn selectable_draggable_ordered_click_ranges_and_payload_selection() {
    #[derive(Clone, Props)]
    struct SelProps {
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<Vec<u32>>>>>,
        sel_slot: std::rc::Rc<Cell<Option<Selection<u32>>>>,
    }
    impl PartialEq for SelProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn Scene(
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<Vec<u32>>>>>,
        sel_slot: std::rc::Rc<Cell<Option<Selection<u32>>>>,
    ) -> Element {
        let dnd = use_dnd::<Vec<u32>>();
        let selection = use_selection::<u32>();
        dnd_slot.set(Some(dnd));
        sel_slot.set(Some(selection));
        let ordered = vec![1u32, 2, 3, 4];
        rsx! {
            for item in [1u32, 2, 3, 4] {
                SelectableDraggable::<u32> {
                    key: "{item}",
                    id: format!("sel-{item}"),
                    item,
                    selection,
                    ordered: SelectionOrder::from(ordered.clone()),
                    "item-{item}"
                }
            }
        }
    }

    fn app(props: SelProps) -> Element {
        rsx! {
            DndProvider::<Vec<u32>> {
                Scene {
                    dnd_slot: props.dnd_slot,
                    sel_slot: props.sel_slot,
                }
            }
        }
    }

    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<Vec<u32>>>));
    let sel_slot = std::rc::Rc::new(Cell::new(None::<Selection<u32>>));
    let mut dom = VirtualDom::new_with_props(
        app,
        SelProps {
            dnd_slot: dnd_slot.clone(),
            sel_slot: sel_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let sel_ids = [
        *ids.by_id.get("sel-1").expect("sel-1 id"),
        *ids.by_id.get("sel-2").expect("sel-2 id"),
        *ids.by_id.get("sel-3").expect("sel-3 id"),
        *ids.by_id.get("sel-4").expect("sel-4 id"),
    ];
    let keydown_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, _)| *name == "keydown")
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(keydown_ids.len(), 4);

    let mut dnd = dnd_slot.get().expect("dnd");
    let selection = sel_slot.get().expect("selection");

    dispatch_click(&mut dom, sel_ids[0], Modifiers::empty());
    dom.render_immediate(&mut ids);
    assert_eq!(dom.in_runtime(|| selection.items()), vec![1]);
    let html = dioxus_ssr::render(&dom);
    assert_eq!(html.matches(r#"data-selected="true""#).count(), 1);
    assert!(html.contains(r#"id="sel-1""#));

    dispatch_click(&mut dom, sel_ids[1], Modifiers::SHIFT);
    dom.render_immediate(&mut ids);
    assert_eq!(dom.in_runtime(|| selection.items()), vec![1, 2]);
    assert_eq!(
        dioxus_ssr::render(&dom)
            .matches(r#"data-selected="true""#)
            .count(),
        2
    );

    dispatch_click(&mut dom, sel_ids[3], Modifiers::CONTROL);
    dom.render_immediate(&mut ids);
    assert_eq!(dom.in_runtime(|| selection.items()), vec![1, 2, 4]);

    dispatch_click(&mut dom, sel_ids[2], Modifiers::CONTROL | Modifiers::SHIFT);
    dom.render_immediate(&mut ids);
    assert_eq!(dom.in_runtime(|| selection.items()), vec![1, 2, 4, 3]);
    assert_eq!(
        dioxus_ssr::render(&dom)
            .matches(r#"data-selected="true""#)
            .count(),
        4
    );

    dispatch_click(&mut dom, sel_ids[0], Modifiers::empty());
    dispatch_click(&mut dom, sel_ids[3], Modifiers::META);
    dispatch_click(&mut dom, sel_ids[2], Modifiers::META | Modifiers::SHIFT);
    dom.render_immediate(&mut ids);
    assert_eq!(dom.in_runtime(|| selection.items()), vec![1, 4, 3]);
    assert_eq!(
        dioxus_ssr::render(&dom)
            .matches(r#"data-selected="true""#)
            .count(),
        3
    );

    dispatch_focus(&mut dom, keydown_ids[0]);
    dispatch_key(&mut dom, keydown_ids[0], Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging()));
    assert_eq!(dom.in_runtime(|| dnd.payload()), Some(vec![1, 4, 3]));
    dom.in_runtime(|| dnd.cancel());
    dom.render_immediate(&mut ids);

    dispatch_focus(&mut dom, keydown_ids[1]);
    dispatch_key(&mut dom, keydown_ids[1], Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging()));
    assert_eq!(dom.in_runtime(|| dnd.payload()), Some(vec![2]));
}

#[test]
fn selectable_draggable_disabled_and_touch_immediate() {
    #[derive(Clone, Props)]
    struct FlagProps {
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<Vec<u32>>>>>,
    }
    impl PartialEq for FlagProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn Scene(dnd_slot: std::rc::Rc<Cell<Option<DndContext<Vec<u32>>>>>) -> Element {
        let dnd = use_dnd::<Vec<u32>>();
        let selection = use_selection::<u32>();
        dnd_slot.set(Some(dnd));
        rsx! {
            SelectableDraggable::<u32> {
                id: "sel-disabled",
                item: 1,
                selection,
                disabled: true,
                "disabled-item"
            }
            SelectableDraggable::<u32> {
                id: "sel-touch",
                item: 2,
                selection,
                touch: TouchSense::Immediate,
                "touch-item"
            }
        }
    }

    fn app(props: FlagProps) -> Element {
        rsx! {
            DndProvider::<Vec<u32>> {
                Scene { dnd_slot: props.dnd_slot }
            }
        }
    }

    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<Vec<u32>>>));
    let mut dom = VirtualDom::new_with_props(
        app,
        FlagProps {
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains("tabindex=-1"),
        "disabled item must leave tab order: {html}"
    );
    assert_eq!(
        html.matches(r#"data-disabled="true""#).count(),
        1,
        "only the disabled item should emit data-disabled: {html}"
    );
    assert!(
        html.contains("touch-action: none"),
        "TouchSense::Immediate must emit touch-action: none: {html}"
    );

    let keydown_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, _)| *name == "keydown")
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(keydown_ids.len(), 2);

    let dnd = dnd_slot.get().expect("dnd");
    dispatch_focus(&mut dom, keydown_ids[0]);
    dispatch_key(&mut dom, keydown_ids[0], Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(
        !dom.in_runtime(|| dnd.dragging()),
        "disabled SelectableDraggable must block keyboard pickup"
    );

    dispatch_focus(&mut dom, keydown_ids[1]);
    dispatch_key(&mut dom, keydown_ids[1], Key::Named(NamedKey::Enter));
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging()));
    assert_eq!(dom.in_runtime(|| dnd.payload()), Some(vec![2]));
}

#[test]
fn zone_registry_resolve_hover_sticky_retention() {
    fn app() -> Element {
        use_dnd_provider::<u32>();
        let mut reg = use_zone_registry::<u32>();
        reg.set_release_policy(
            ReleasePolicy::default()
                .with_retention(HoverRetention::Sticky)
                .with_recovery_radius(30.0),
        );

        let allow_zone_one = std::rc::Rc::new(Cell::new(true));
        let flag = allow_zone_one.clone();
        let mut zone_one = ZoneRecord::<u32>::new(ZoneId::new(1), Callback::new(|_| {}));
        zone_one.rect = Some(Rect::new(0.0, 0.0, 100.0, 100.0));
        zone_one.accepts = Some(Callback::new(move |_: u32| flag.get()));
        reg.register(zone_one);

        let mut zone_two = ZoneRecord::<u32>::new(ZoneId::new(2), Callback::new(|_| {}));
        zone_two.rect = Some(Rect::new(200.0, 0.0, 100.0, 100.0));
        reg.register(zone_two);

        let query = DropQuery::new(1u32);

        assert_eq!(
            reg.resolve_hover(&query, Point::new(250.0, 50.0), None, Some(ZoneId::new(1))),
            Some((ZoneId::new(2), DropEffect::Move))
        );

        assert_eq!(
            reg.resolve_hover(&query, Point::new(120.0, 50.0), None, Some(ZoneId::new(1))),
            Some((ZoneId::new(1), DropEffect::Move))
        );

        assert_eq!(
            reg.resolve_hover(&query, Point::new(140.0, 50.0), None, Some(ZoneId::new(1))),
            None
        );

        allow_zone_one.set(false);
        assert_eq!(
            reg.resolve_hover(&query, Point::new(120.0, 50.0), None, Some(ZoneId::new(1))),
            None
        );

        allow_zone_one.set(true);
        reg.set_release_policy(
            ReleasePolicy::default()
                .with_retention(HoverRetention::Exact)
                .with_recovery_radius(30.0),
        );
        assert_eq!(
            reg.resolve_hover(&query, Point::new(120.0, 50.0), None, Some(ZoneId::new(1))),
            None
        );

        rsx! { div {} }
    }
    run(app);
}

#[test]
fn no_drag_renders_contract_and_blocks_enclosing_draggable_activation() {
    let dnd_slot = std::rc::Rc::new(Cell::new(None::<DndContext<String>>));

    #[derive(Clone, Props)]
    struct NoDragProps {
        dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>,
    }
    impl PartialEq for NoDragProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn Scene(dnd_slot: std::rc::Rc<Cell<Option<DndContext<String>>>>) -> Element {
        let dnd = use_dnd::<String>();
        dnd_slot.set(Some(dnd));
        rsx! {
            Draggable::<String> {
                id: "outer-drag",
                payload: "card".to_string(),
                activation: ActivationPolicy::surface(ActivationConstraint::Distance(5.0)),
                NoDrag {
                    id: "no-drag-island",
                    "selectable text"
                }
            }
        }
    }

    fn app(props: NoDragProps) -> Element {
        rsx! {
            DndProvider::<String> {
                Scene { dnd_slot: props.dnd_slot }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        NoDragProps {
            dnd_slot: dnd_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let html = dioxus_ssr::render(&dom);
    assert!(
        html.contains(r#"data-no-drag="true""#),
        "NoDrag must render data-no-drag=true: {html}"
    );
    assert!(
        html.contains("user-select: text"),
        "NoDrag must restore user-select: text: {html}"
    );

    let island = *ids.by_id.get("no-drag-island").expect("no-drag-island id");
    let outer = *ids.by_id.get("outer-drag").expect("outer-drag id");
    let mut dnd = dnd_slot.get().expect("dnd");
    let primary_held = dioxus::html::input_data::MouseButtonSet::from(
        dioxus::html::input_data::MouseButton::Primary,
    );

    dispatch_pointer(
        &mut dom,
        island,
        "pointerdown",
        TestPointer {
            pointer_id: 1,
            client: Point::new(10.0, 10.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    dispatch_pointer(
        &mut dom,
        outer,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(40.0, 10.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: None,
        },
    );
    dom.render_immediate(&mut ids);
    assert!(
        !dom.in_runtime(|| dnd.dragging()),
        "pointerdown inside NoDrag must not start a drag on the enclosing Draggable"
    );

    dispatch_key(&mut dom, island, Key::Named(NamedKey::Enter));
    dispatch_key(&mut dom, island, Key::Character(" ".into()));
    dom.render_immediate(&mut ids);
    assert!(
        !dom.in_runtime(|| dnd.dragging()),
        "keydown inside NoDrag must not start a drag on the enclosing Draggable"
    );

    dispatch_pointer(
        &mut dom,
        outer,
        "pointerdown",
        TestPointer {
            pointer_id: 2,
            client: Point::new(10.0, 10.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    dispatch_pointer(
        &mut dom,
        outer,
        "pointermove",
        TestPointer {
            pointer_id: 2,
            client: Point::new(40.0, 10.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: None,
        },
    );
    dom.render_immediate(&mut ids);
    assert!(dom.in_runtime(|| dnd.dragging()));
    dom.in_runtime(|| dnd.cancel());
}

#[test]
fn sortable_list_in_rail_pointer_drag_translates_variable_width_items_and_sorts() {
    let sorts = std::rc::Rc::new(RefCell::new(Vec::<SortEvent>::new()));

    #[derive(Clone, Props)]
    struct RailProps {
        sorts: std::rc::Rc<RefCell<Vec<SortEvent>>>,
    }
    impl PartialEq for RailProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.sorts, &other.sorts)
        }
    }

    fn app(props: RailProps) -> Element {
        let sorts = props.sorts.clone();
        rsx! {
            SortableList {
                id: "rail-list",
                axis: Axis::Horizontal,
                len: 3,
                render: move |ix| rsx! { span { "pill-{ix}" } },
                on_sort: move |ev| sorts.borrow_mut().push(ev),
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        RailProps {
            sorts: sorts.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);

    let container_id = *ids.by_id.get("rail-list").expect("rail-list id");
    let row_ids: Vec<ElementId> = ids
        .listeners
        .iter()
        .filter(|(name, id)| *name == "mounted" && *id != container_id)
        .map(|(_, id)| *id)
        .collect();
    assert_eq!(row_ids.len(), 3);

    let rects = [
        Rect::new(0.0, 0.0, 60.0, 40.0),
        Rect::new(70.0, 0.0, 120.0, 40.0),
        Rect::new(200.0, 0.0, 80.0, 40.0),
    ];
    dispatch_mounted(
        &mut dom,
        container_id,
        TestMounted::new(
            std::rc::Rc::new(Cell::new(Rect::new(0.0, 0.0, 280.0, 40.0))),
            std::rc::Rc::new(Cell::new(0)),
        ),
    );
    for (row_id, rect) in row_ids.iter().copied().zip(rects) {
        dispatch_mounted(
            &mut dom,
            row_id,
            TestMounted::new(
                std::rc::Rc::new(Cell::new(rect)),
                std::rc::Rc::new(Cell::new(0)),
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
            client: Point::new(30.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    flush_dom(&mut dom, &mut ids);

    dispatch_pointer(
        &mut dom,
        container_id,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(150.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: None,
        },
    );
    flush_dom(&mut dom, &mut ids);
    let mid_html = dioxus_ssr::render(&dom);
    assert!(mid_html.contains(r#"data-dragging="true""#));
    assert!(mid_html.contains(r#"data-drop-target="true""#));
    assert!(
        mid_html.contains(
            "position: relative; z-index: 10; transform: translate(120px, 0px); transition: none;"
        ),
        "in-rail dragged item must follow pointer with z-index and transition: none: {mid_html}"
    );
    assert!(
        mid_html.contains(
            "transform: translate(-70px, 0px); transition: transform 200ms cubic-bezier(0.2, 0, 0, 1);"
        ),
        "displaced neighbor must shift by slot pitch (-70px): {mid_html}"
    );

    dispatch_pointer(
        &mut dom,
        container_id,
        "pointermove",
        TestPointer {
            pointer_id: 1,
            client: Point::new(260.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: primary_held,
            trigger: None,
        },
    );
    flush_dom(&mut dom, &mut ids);
    let clamped_html = dioxus_ssr::render(&dom);
    assert!(
        clamped_html.contains(
            "position: relative; z-index: 10; transform: translate(220px, 0px); transition: none;"
        ),
        "in-rail dragged item must clamp to rail bounds: {clamped_html}"
    );
    assert_eq!(
        clamped_html
            .matches("transform: translate(-70px, 0px);")
            .count(),
        2,
        "both trailing neighbors must shift by -70px: {clamped_html}"
    );

    dispatch_pointer(
        &mut dom,
        container_id,
        "pointerup",
        TestPointer {
            pointer_id: 1,
            client: Point::new(260.0, 20.0),
            pointer_type: "mouse",
            is_primary: true,
            held: dioxus::html::input_data::MouseButtonSet::empty(),
            trigger: Some(dioxus::html::input_data::MouseButton::Primary),
        },
    );
    flush_dom(&mut dom, &mut ids);
    assert_eq!(sorts.borrow().as_slice(), &[SortEvent::new(0, 2)]);
    assert!(!dioxus_ssr::render(&dom).contains("data-dragging"));
}

#[test]
fn dnd_provider_anchors_single_reduced_motion_sheet_for_sibling_flip_items() {
    fn app() -> Element {
        rsx! {
            DndProvider::<u32> {
                div { id: "list",
                    for ix in 0..4usize {
                        FlipItem { key: "{ix}", epoch: 0, "item {ix}" }
                    }
                }
            }
        }
    }
    let html = run(app);
    assert_eq!(
        html.matches("prefers-reduced-motion").count(),
        1,
        "DndProvider should anchor one stylesheet for all sibling FlipItems: {html}"
    );
    let list_inner = html.split("id=\"list\"").nth(1).expect("list container");
    assert!(
        !list_inner.contains("<style"),
        "sibling FlipItems inside DndProvider must not emit sibling <style> tags: {list_inner}"
    );
}

#[test]
fn cross_group_grid_swap_emits_drop_placement_on_and_swaps_in_place() {
    use std::collections::HashMap;

    const LEFT: SortableGroupId = SortableGroupId::new(8201);
    const RIGHT: SortableGroupId = SortableGroupId::new(8202);

    let reorders = std::rc::Rc::new(RefCell::new(Vec::<ReorderEvent<u32>>::new()));
    let registry_slot = std::rc::Rc::new(Cell::new(None::<ZoneRegistry<SortablePayload<u32>>>));

    #[derive(Clone, Props)]
    struct SwapBoardProps {
        reorders: std::rc::Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        registry_slot: std::rc::Rc<Cell<Option<ZoneRegistry<SortablePayload<u32>>>>>,
    }
    impl PartialEq for SwapBoardProps {
        fn eq(&self, other: &Self) -> bool {
            std::rc::Rc::ptr_eq(&self.reorders, &other.reorders)
        }
    }

    #[component]
    fn SwapGroups(
        reorders: std::rc::Rc<RefCell<Vec<ReorderEvent<u32>>>>,
        registry_slot: std::rc::Rc<Cell<Option<ZoneRegistry<SortablePayload<u32>>>>>,
    ) -> Element {
        let mut board =
            use_signal(|| HashMap::from([(LEFT, vec![1u32, 2]), (RIGHT, vec![3u32, 4])]));
        let registry = use_zone_registry::<SortablePayload<u32>>();
        registry_slot.set(Some(registry));

        let r_left = reorders.clone();
        let r_right = reorders;
        let on_left = move |ev: ReorderEvent<u32>| {
            r_left.borrow_mut().push(ev.clone());
            apply_group_reorder(&mut board.write(), &ev);
        };
        let on_right = move |ev: ReorderEvent<u32>| {
            r_right.borrow_mut().push(ev.clone());
            apply_group_reorder(&mut board.write(), &ev);
        };

        rsx! {
            SortableGroup::<u32> {
                id: LEFT,
                label: "Left",
                strategy: SortStrategy::GridSwap,
                on_reorder: on_left,
                for (pos, id) in board.read().get(&LEFT).cloned().unwrap_or_default().into_iter().enumerate() {
                    SortableItem::<u32> { key: "{id}", id, position: pos, "left-{id}" }
                }
            }
            SortableGroup::<u32> {
                id: RIGHT,
                label: "Right",
                strategy: SortStrategy::GridSwap,
                on_reorder: on_right,
                for (pos, id) in board.read().get(&RIGHT).cloned().unwrap_or_default().into_iter().enumerate() {
                    SortableItem::<u32> {
                        key: "{id}",
                        id,
                        position: pos,
                        label: format!("right-{id}"),
                        "right-{id}"
                    }
                }
            }
        }
    }

    fn app(props: SwapBoardProps) -> Element {
        rsx! {
            SortableProvider::<u32> {
                DragSimProbe::<SortablePayload<u32>> {}
                SwapGroups {
                    reorders: props.reorders,
                    registry_slot: props.registry_slot,
                }
            }
        }
    }

    let mut dom = VirtualDom::new_with_props(
        app,
        SwapBoardProps {
            reorders: reorders.clone(),
            registry_slot: registry_slot.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_dom(&mut dom, &mut ids);

    let registry = registry_slot.get().expect("registry captured");
    let (left_zone, target_zone) = dom.in_runtime(|| {
        let records = registry.records();
        let left_zone = records
            .iter()
            .find(|r| r.label.as_deref() == Some("Left"))
            .map(|r| r.id)
            .expect("Left group zone");
        let target_zone = records
            .iter()
            .find(|r| r.label.as_deref() == Some("right-4"))
            .map(|r| r.id)
            .expect("right-4 item zone");
        (left_zone, target_zone)
    });

    let mut sim = drag_sim::<SortablePayload<u32>>();
    sim.place(&dom, target_zone, Rect::new(200.0, 0.0, 100.0, 100.0));
    sim.pick_up_from(&dom, SortablePayload::new(LEFT, 1, 0), Some(left_zone));
    sim.move_to(&dom, Point::new(250.0, 50.0));
    let outcome = sim.release(&dom);
    assert!(outcome.is_some());
    flush_dom(&mut dom, &mut ids);

    let events = reorders.borrow();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].active, 1);
    assert_eq!(events[0].from_group, LEFT);
    assert_eq!(events[0].to_group, RIGHT);
    assert_eq!(events[0].target, DropPlacement::On(4));
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains("left-4"), "item 4 swapped into LEFT: {html}");
    assert!(
        html.contains("right-1"),
        "item 1 swapped into RIGHT: {html}"
    );
}
