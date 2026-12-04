//! The 4.x public records stay constructible and keep their fields and
//! return types (guards against accidental breaking changes).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_dnd::canvas::{CanvasDrop, CanvasPlacement};
use dioxus_dnd::core::{
    apply_clone_or_move, apply_list_clone_or_move, apply_modifiers, use_dnd_monitor,
    CollisionDetector, CollisionStrategy, DndEvent, DndProvider, DragId, DragMode, DragModifier,
    DragSnapshot, DragState, DraggableOptions, DropEffect, DropOutcome, DropQuery, DropReceipt,
    DropZone, DropZoneOptions, ElementTag, ModifierCtx, Point, PointerKind, Rect, ReleasePolicy,
    Size, ZoneCandidate, ZoneId, ZoneRecord,
};
use dioxus_dnd::external::{ExternalDrop, ExternalPayload};
use dioxus_dnd::files::{FileDrop, FileDropOrigin};
use dioxus_dnd::multiselect::SelectionOrder;
use dioxus_dnd::sortable::{DropPlacement, ReorderEvent, SortableGroupId, SortablePayload};
use dioxus_dnd::test::{drag_sim, DragSimProbe};
use dioxus_dnd::tree::{DropIntent, NodeId, TreeDropEvent, TreeDropOutcome};

use super::harness::*;
#[cfg(feature = "serde")]
use dioxus_dnd::external::TypedDrop;
#[cfg(feature = "serde")]
use dioxus_dnd::external::TypedPayloadError;

fn outcome(payload: u32) -> DropOutcome<u32> {
    DropOutcome::new(payload, ZoneId::new(2))
        .with_from(Some(ZoneId::new(1)))
        .with_effect(DropEffect::Move)
        .with_mode(DragMode::Pointer(PointerKind::Mouse))
        .with_client(Point::default())
        .with_element(Point::default())
        .with_grab(Point::default())
        .with_edge(None)
}

fn construct_version_four_public_records(
    on_drop: Callback<DropOutcome<u32>>,
) -> (ZoneRecord<u32>, DragState<u32>) {
    let mut zone = ZoneRecord::<u32>::new(ZoneId::new(1), on_drop);
    zone.parent = None;
    zone.label = Some("target".to_string());
    zone.accepts = None;
    zone.priority = 3;
    zone.mounted = None;
    zone.rect = Some(Rect::new(0.0, 0.0, 10.0, 10.0));

    let mut drag = DragState::<u32>::default();
    drag.payload = Some(1);
    drag.source = Some(ZoneId::new(1));
    drag.over = None;
    drag.pointer = Point::default();
    drag.grab = Point::default();
    drag.effect = DropEffect::Move;
    drag.mode = DragMode::Pointer(PointerKind::Mouse);
    drag.source_rect = None;
    drag.refocus = None;
    drag.settle = None;

    (zone, drag)
}

#[test]
fn version_four_public_records_are_constructible_via_builders_and_defaults() {
    type RecordBuilder = fn(Callback<DropOutcome<u32>>) -> (ZoneRecord<u32>, DragState<u32>);
    let _contract: RecordBuilder = construct_version_four_public_records;
}

#[test]
fn model_helpers_return_unit() {
    let mut zones = HashMap::from([(ZoneId::new(1), vec![1]), (ZoneId::new(2), Vec::new())]);
    let _: () = apply_clone_or_move(&mut zones, outcome(1), |value| *value, |value| value);

    let mut source = vec![2];
    let mut target = Vec::new();
    let _: () = apply_list_clone_or_move(
        Some(&mut source),
        &mut target,
        outcome(2),
        |value| *value,
        |value| value,
    );
}

#[test]
fn version_four_value_records_and_constructors_remain_accessible() {
    let mut query = DropQuery::new(7u32);
    query.source = Some(ZoneId::new(1));
    query.proposed_effect = DropEffect::Copy;
    query.mode = DragMode::Keyboard;
    query.drag_id = Some(DragId::new(9));
    assert_eq!(query.payload, 7);
    assert_eq!(query.source, Some(ZoneId::new(1)));
    assert_eq!(query.proposed_effect, DropEffect::Copy);
    assert_eq!(query.mode, DragMode::Keyboard);
    assert_eq!(query.drag_id, Some(DragId::new(9)));

    let canvas_drop = CanvasDrop::new(42u32, Point::new(10.0, 20.0), Point::new(12.0, 24.0));
    assert_eq!(canvas_drop.payload, 42);
    assert_eq!(canvas_drop.position, Point::new(10.0, 20.0));
    assert_eq!(canvas_drop.pointer, Point::new(12.0, 24.0));

    let placement = CanvasPlacement::new(Point::new(12.0, 24.0), Point::new(10.0, 20.0));
    assert_eq!(placement.pointer, Point::new(12.0, 24.0));
    assert_eq!(placement.position, Point::new(10.0, 20.0));

    let group_a = SortableGroupId::new(1);
    let group_b = SortableGroupId::new(2);
    let sortable_payload = SortablePayload::new(group_a, 99u32, 3);
    assert_eq!(sortable_payload.group, group_a);
    assert_eq!(sortable_payload.item, 99);
    assert_eq!(sortable_payload.position, 3);

    let reorder = ReorderEvent::new(99u32, group_a, group_b, DropPlacement::Before(100));
    assert_eq!(reorder.active, 99);
    assert_eq!(reorder.from_group, group_a);
    assert_eq!(reorder.to_group, group_b);
    assert_eq!(reorder.target, DropPlacement::Before(100));

    let file_drop = FileDrop::new(
        Vec::new(),
        FileDropOrigin::Drop {
            client: Point::new(15.0, 25.0),
            element: Point::new(5.0, 6.0),
        },
    );
    assert!(file_drop.files.is_empty());
    assert_eq!(file_drop.client(), Some(Point::new(15.0, 25.0)));
    assert_eq!(file_drop.element(), Some(Point::new(5.0, 6.0)));

    let picker_drop = FileDrop::new(Vec::new(), FileDropOrigin::Picker);
    assert_eq!(picker_drop.origin, FileDropOrigin::Picker);
    assert_eq!(picker_drop.client(), None);
    assert_eq!(picker_drop.element(), None);

    let external_drop = ExternalDrop::new(
        vec![ExternalPayload::Text("hello".into())],
        Vec::new(),
        Point::new(30.0, 40.0),
        Point::new(10.0, 12.0),
    );
    assert_eq!(external_drop.text(), Some("hello"));
    assert!(external_drop.files.is_empty());
    assert_eq!(external_drop.client, Point::new(30.0, 40.0));
    assert_eq!(external_drop.element, Point::new(10.0, 12.0));

    let order = SelectionOrder::from(vec![1u32, 2, 3]);
    assert_eq!(&*order, &[1, 2, 3]);
    assert_eq!(order, order.clone());

    let explicit_zone = ZoneId::new(42);
    assert_eq!(explicit_zone.as_u64(), 42);
    assert!(!explicit_zone.is_auto());
    assert_eq!(ZoneId::try_new(42), Some(explicit_zone));
    assert_eq!(ZoneId::try_new(1u64 << 32), None);
    assert!(ZoneId::auto().is_auto());

    let explicit_drag = DragId::new(77);
    assert_eq!(explicit_drag.as_u64(), 77);
    assert!(!explicit_drag.is_auto());
    assert_eq!(DragId::try_new(77), Some(explicit_drag));
    assert_eq!(DragId::try_new(1u64 << 32), None);
    assert!(DragId::auto().is_auto());

    fn clamp_positive(p: Point, ctx: &ModifierCtx) -> Point {
        let min_x = ctx.origin.map_or(0.0, |o| o.x);
        Point::new(p.x.max(min_x), p.y.max(0.0))
    }
    let modifier_ctx = ModifierCtx::new()
        .with_origin(Point::new(10.0, 20.0))
        .with_viewport(Size::new(300.0, 200.0))
        .with_element(Rect::new(0.0, 0.0, 50.0, 40.0));
    assert_eq!(modifier_ctx.origin, Some(Point::new(10.0, 20.0)));
    assert_eq!(modifier_ctx.viewport, Some(Size::new(300.0, 200.0)));
    let modified = apply_modifiers(
        &[
            DragModifier::Custom(clamp_positive),
            DragModifier::KeepInsideWindow,
        ],
        Point::new(5.0, 500.0),
        &modifier_ctx,
    );
    assert_eq!(modified, Point::new(10.0, 160.0));

    let candidate =
        ZoneCandidate::new(explicit_zone, Rect::new(0.0, 0.0, 10.0, 10.0), 0).with_priority(7);
    assert_eq!(candidate.priority, 7);

    let policy = ReleasePolicy::<u32>::first_match([
        CollisionStrategy::PointerWithin,
        CollisionStrategy::ClosestCenter,
    ]);
    assert_eq!(
        policy.collision,
        CollisionDetector::FirstMatch(vec![
            CollisionStrategy::PointerWithin,
            CollisionStrategy::ClosestCenter,
        ])
    );

    let selected_payload = SortablePayload::new(group_a, 99u32, 3).with_selected(vec![99, 100]);
    assert_eq!(selected_payload.count(), 2);
    assert_eq!(selected_payload.dragged_items(), vec![99, 100]);

    let selected_reorder = ReorderEvent::new(99u32, group_a, group_b, DropPlacement::Append)
        .with_selected(vec![99, 100]);
    assert_eq!(selected_reorder.moved_items(), vec![99, 100]);

    let tree_event =
        TreeDropEvent::new(7u32, NodeId::new(12), DropIntent::After).with_target_depth(Some(1));
    assert_eq!(tree_event.target_depth, Some(1));
    assert!(TreeDropOutcome::Applied.is_applied());
    assert!(!TreeDropOutcome::NoOp.is_applied());
    assert!(!TreeDropOutcome::Cycle.is_applied());
    assert!(!TreeDropOutcome::MissingDragged.is_applied());
    assert!(!TreeDropOutcome::MissingTarget.is_applied());

    let tags = [
        ElementTag::Div,
        ElementTag::Span,
        ElementTag::Li,
        ElementTag::Ul,
        ElementTag::Ol,
        ElementTag::Tr,
        ElementTag::Tbody,
        ElementTag::Td,
        ElementTag::Section,
        ElementTag::Article,
        ElementTag::Aside,
        ElementTag::Main,
        ElementTag::Nav,
        ElementTag::Header,
        ElementTag::Footer,
    ];
    assert_eq!(ElementTag::default(), ElementTag::Div);
    assert_eq!(tags.len(), 15);

    let drag_opts = DraggableOptions::new(7u32)
        .with_drag_id(explicit_drag)
        .with_zone(explicit_zone)
        .with_label("card");
    assert_eq!(drag_opts.payload, 7);
    assert_eq!(drag_opts.drag_id, Some(explicit_drag));
    assert_eq!(drag_opts.zone, Some(explicit_zone));
    assert_eq!(drag_opts.label.as_deref(), Some("card"));

    let mut dom = TestDom::new(|| {
        let zone_opts = DropZoneOptions::new(EventHandler::new(|_: DropOutcome<u32>| {}))
            .with_id(ZoneId::new(42))
            .with_label("column")
            .with_priority(4);
        assert_eq!(zone_opts.id, Some(ZoneId::new(42)));
        assert_eq!(zone_opts.label.as_deref(), Some("column"));
        assert_eq!(zone_opts.priority, 4);
        rsx! {}
    });
    dom.rebuild_in_place();
}

#[test]
fn drag_snapshot_and_drop_receipt_expose_version_four_fields() {
    #[derive(Clone, Props)]
    struct MonitorProps {
        events: Rc<RefCell<Vec<DndEvent<u32>>>>,
    }
    impl PartialEq for MonitorProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.events, &other.events)
        }
    }

    #[component]
    fn Scene(events: Rc<RefCell<Vec<DndEvent<u32>>>>) -> Element {
        use_dnd_monitor::<u32>(move |event| events.borrow_mut().push(event));
        rsx! {
            DragSimProbe::<u32> {}
            DropZone::<u32> {
                id: ZoneId::new(10),
                on_drop: move |_| {},
                "zone"
            }
        }
    }

    fn app(props: MonitorProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                Scene { events: props.events }
            }
        }
    }

    let events = Rc::new(RefCell::new(Vec::new()));
    let mut dom = TestDom::new_with_props(
        app,
        MonitorProps {
            events: events.clone(),
        },
    );
    dom.rebuild_in_place();

    let mut sim = drag_sim::<u32>();
    sim.place(
        dom.vdom(),
        ZoneId::new(10),
        Rect::new(0.0, 0.0, 100.0, 100.0),
    );
    sim.pick_up_from(dom.vdom(), 55u32, Some(ZoneId::new(1)));
    sim.move_to(dom.vdom(), Point::new(40.0, 50.0));
    assert_eq!(sim.release(dom.vdom()), Some(ZoneId::new(10)));

    let captured = events.borrow();
    let started: &DragSnapshot<u32> = captured
        .iter()
        .find_map(|event| match event {
            DndEvent::Started(snapshot) => Some(snapshot),
            _ => None,
        })
        .expect("started snapshot");
    assert_eq!(started.payload, 55);
    assert_eq!(started.source, Some(ZoneId::new(1)));
    assert_eq!(started.over, None);
    assert_eq!(started.pointer, Point::default());
    assert_eq!(started.grab, Point::default());
    assert_eq!(started.effect, DropEffect::Move);
    assert_eq!(started.mode, DragMode::Pointer(PointerKind::Mouse));
    assert_eq!(started.source_rect, None);
    let _ = (started.id, started.session);

    let receipt: &DropReceipt<u32> = captured
        .iter()
        .find_map(|event| match event {
            DndEvent::Dropped(receipt) => Some(receipt),
            _ => None,
        })
        .expect("drop receipt");
    assert_eq!(receipt.drag.payload, 55);
    assert_eq!(receipt.drag.over, Some(ZoneId::new(10)));
    assert_eq!(receipt.outcome.payload, 55);
    assert_eq!(receipt.outcome.to, ZoneId::new(10));
    assert_eq!(receipt.outcome.from, Some(ZoneId::new(1)));
}

#[cfg(feature = "serde")]
#[test]
fn serde_public_records_and_errors_are_constructible() {
    let typed_drop = TypedDrop::new(7u32, Point::new(1.0, 2.0), Point::new(3.0, 4.0));
    assert_eq!(typed_drop.payload, 7);
    assert_eq!(typed_drop.client, Point::new(1.0, 2.0));
    assert_eq!(typed_drop.element, Point::new(3.0, 4.0));

    let ser = TypedPayloadError::Serialize("bad ser".into());
    let de = TypedPayloadError::Deserialize("bad de".into());
    let dt = TypedPayloadError::DataTransfer("bad dt".into());
    assert_eq!(
        ser.to_string(),
        "failed to serialize typed payload: bad ser"
    );
    assert_eq!(
        de.to_string(),
        "failed to deserialize typed payload: bad de"
    );
    assert_eq!(dt.to_string(), "DataTransfer operation failed: bad dt");
}
