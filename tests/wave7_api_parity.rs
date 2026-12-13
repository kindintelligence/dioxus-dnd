//! API parity tests covering semantic `as_tag` support on OS-boundary and
//! `AutoScroll` components plus `DraggableAttrs::merge_with_drop_zone`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use dioxus::core::ElementId;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, DragSimProbe};

// --- Minimal headless mounted-event harness ---------------------------------

#[derive(Default)]
struct ElementIdTracker {
    by_id: HashMap<String, ElementId>,
    nodes: Vec<(Option<ElementId>, Option<String>, Vec<usize>)>,
    stack: Vec<usize>,
    by_element_id: HashMap<ElementId, usize>,
}

impl ElementIdTracker {
    fn ensure_root(&mut self) {
        if self.nodes.is_empty() {
            self.nodes.push((Some(ElementId::ROOT), None, Vec::new()));
            self.by_element_id.insert(ElementId::ROOT, 0);
        }
    }

    fn id(&self, key: &str) -> ElementId {
        *self
            .by_id
            .get(key)
            .unwrap_or_else(|| panic!("element `{key}` not found in tracked mutations"))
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
        let c = self.nodes[top].2[index];
        self.stack.push(c);
    }
    fn pop(&mut self) {
        self.stack.pop();
    }
    fn create_element(&mut self, _tag: &str, _ns: Option<&str>) {
        self.ensure_root();
        let k = self.nodes.len();
        self.nodes.push((None, None, Vec::new()));
        self.stack.push(k);
    }
    fn create_text(&mut self, _value: &str) {
        self.ensure_root();
        let k = self.nodes.len();
        self.nodes.push((None, None, Vec::new()));
        self.stack.push(k);
    }
    fn clone(&mut self) {
        let top = *self.stack.last().unwrap();
        let id_attr = self.nodes[top].1.clone();
        let k = self.nodes.len();
        self.nodes.push((None, id_attr, Vec::new()));
        *self.stack.last_mut().unwrap() = k;
    }
    fn append_children(&mut self, m: usize) {
        let split = self.stack.len() - m;
        let children = self.stack.split_off(split);
        let parent = *self.stack.last().unwrap();
        self.nodes[parent].2.extend(children);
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
    fn add_event_listener(&mut self, _name: &str) {}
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
    }
}

#[derive(Clone)]
struct TestMounted {
    rect: Rc<Cell<Rect>>,
    reads: Rc<Cell<usize>>,
}

impl TestMounted {
    fn new(rect: Rect, reads: Rc<Cell<usize>>) -> Self {
        Self {
            rect: Rc::new(Cell::new(rect)),
            reads,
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
}

struct ParityEventConverter;

impl dioxus::html::HtmlEventConverter for ParityEventConverter {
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
    fn convert_focus_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::FocusData {
        unimplemented!()
    }
    fn convert_form_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::FormData {
        unimplemented!()
    }
    fn convert_image_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ImageData {
        unimplemented!()
    }
    fn convert_keyboard_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::KeyboardData {
        unimplemented!()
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
    fn convert_mouse_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::MouseData {
        unimplemented!()
    }
    fn convert_pointer_data(
        &self,
        _: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::PointerData {
        unimplemented!()
    }
    fn convert_resize_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ResizeData {
        unimplemented!()
    }
    fn convert_scroll_data(&self, _: &dioxus::html::PlatformEventData) -> dioxus::html::ScrollData {
        unimplemented!()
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

fn init_event_converter() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        dioxus::html::set_event_converter(Box::new(ParityEventConverter));
    });
}

fn dispatch_mounted(dom: &mut VirtualDom, target: ElementId, data: TestMounted) {
    init_event_converter();
    let payload: Rc<dyn std::any::Any> =
        Rc::new(dioxus::html::PlatformEventData::new(Box::new(data)));
    let event = Event::new(payload, false);
    dom.runtime().handle_event("mounted", event, target);
    dom.process_events();
}

fn poll_pending_work(dom: &mut VirtualDom) -> bool {
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = std::pin::pin!(dom.wait_for_work());
    Pin::as_mut(&mut fut).poll(&mut cx).is_ready()
}

fn flush(dom: &mut VirtualDom) {
    for _ in 0..8 {
        rerender(dom);
        if !poll_pending_work(dom) {
            break;
        }
    }
    rerender(dom);
}

fn flush_dom(dom: &mut VirtualDom, ids: &mut ElementIdTracker) {
    for _ in 0..8 {
        dom.process_events();
        dom.render_immediate(ids);
        if !poll_pending_work(dom) {
            break;
        }
    }
    dom.process_events();
    dom.render_immediate(ids);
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

// --- Semantic `as_tag` parity on OS-boundary and AutoScroll -----------------

#[test]
fn os_boundary_and_autoscroll_components_support_as_tag() {
    fn base_app() -> Element {
        rsx! {
            DndProvider::<u32> {
                ExternalDropZone {
                    as_tag: ElementTag::Section,
                    class: "ext-drop",
                    on_drop: move |_| {},
                    "ext-drop"
                }
                ExternalDragSource {
                    as_tag: ElementTag::Article,
                    class: "ext-drag",
                    content: "hi",
                    "ext-drag"
                }
                FileDropZone {
                    as_tag: ElementTag::Main,
                    class: "file-drop",
                    on_files: move |_| {},
                    "file-drop"
                }
                AutoScroll {
                    as_tag: ElementTag::Ul,
                    class: "auto-scroll",
                    li { "scroll" }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(base_app);
    dom.rebuild_in_place();
    flush(&mut dom);
    let html = dioxus_ssr::render(&dom);

    let _ = open_tag_with(&html, "section", r#"class="ext-drop""#);
    assert!(html.contains(">ext-drop</section>"), "{html}");

    let _ = open_tag_with(&html, "article", r#"class="ext-drag""#);
    assert!(html.contains(">ext-drag</article>"), "{html}");

    let _ = open_tag_with(&html, "main", r#"class="file-drop""#);
    assert!(html.contains("</main>"), "{html}");

    let _ = open_tag_with(&html, "ul", r#"class="auto-scroll""#);
    assert!(html.contains("<li>scroll</li>"), "{html}");
    assert!(html.contains("</ul>"), "{html}");

    #[cfg(feature = "serde")]
    {
        fn serde_app() -> Element {
            rsx! {
                DndProvider::<u32> {
                    TypedDropZone::<u32> {
                        as_tag: ElementTag::Aside,
                        class: "typed-drop",
                        on_drop: move |_| {},
                        "typed-drop"
                    }
                    ul {
                        TypedDragSource::<u32> {
                            as_tag: ElementTag::Li,
                            class: "typed-drag",
                            payload: 7u32,
                            "typed-drag"
                        }
                    }
                }
            }
        }

        let mut serde_dom = VirtualDom::new(serde_app);
        serde_dom.rebuild_in_place();
        flush(&mut serde_dom);
        let serde_html = dioxus_ssr::render(&serde_dom);

        let _ = open_tag_with(&serde_html, "aside", r#"class="typed-drop""#);
        assert!(serde_html.contains(">typed-drop</aside>"), "{serde_html}");

        let _ = open_tag_with(&serde_html, "li", r#"class="typed-drag""#);
        assert!(serde_html.contains(">typed-drag</li>"), "{serde_html}");
    }
}

// --- DraggableAttrs::merge_with_drop_zone on <tr> ---------------------------

#[test]
fn draggable_attrs_merge_with_drop_zone_composes_sorted_tr_attrs() {
    const TR_ZONE: ZoneId = ZoneId::new(42);

    #[derive(Clone, Props)]
    struct MergedTrProps {
        delivered: Rc<RefCell<Vec<DropOutcome<u32>>>>,
        dnd_out: Rc<Cell<Option<DndContext<u32>>>>,
        registry_out: Rc<Cell<Option<ZoneRegistry<u32>>>>,
    }
    impl PartialEq for MergedTrProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.delivered, &other.delivered)
                && Rc::ptr_eq(&self.dnd_out, &other.dnd_out)
                && Rc::ptr_eq(&self.registry_out, &other.registry_out)
        }
    }

    #[component]
    fn MergedTrRow(props: MergedTrProps) -> Element {
        let dnd = use_dnd::<u32>();
        let registry = use_zone_registry::<u32>();
        props.dnd_out.set(Some(dnd));
        props.registry_out.set(Some(registry));

        let delivered = props.delivered.clone();
        let on_drop = EventHandler::new(move |outcome: DropOutcome<u32>| {
            delivered.borrow_mut().push(outcome);
        });
        let drop = use_drop_zone_attrs(
            DropZoneOptions::new(on_drop)
                .with_id(TR_ZONE)
                .with_label("MergedTr"),
        );
        let drag = use_draggable_attrs(DraggableOptions::new(1u32).with_as_tag(ElementTag::Tr));
        let merged: Vec<Attribute> = drag.merge_with_drop_zone(&drop);
        assert!(
            merged.is_sorted_by_key(|a| (a.name, a.namespace)),
            "merge_with_drop_zone must return attributes sorted by (name, namespace)"
        );

        let row_id = "merged-tr";
        rsx! {
            tr {
                id: "{row_id}",
                class: "merged-tr",
                ..merged,
                td { "Cell" }
                {drag.aux()}
            }
        }
    }

    fn app(props: MergedTrProps) -> Element {
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                table {
                    tbody {
                        MergedTrRow {
                            delivered: props.delivered,
                            dnd_out: props.dnd_out,
                            registry_out: props.registry_out,
                        }
                    }
                }
            }
        }
    }

    let delivered = Rc::new(RefCell::new(Vec::new()));
    let dnd_out = Rc::new(Cell::new(None::<DndContext<u32>>));
    let registry_out = Rc::new(Cell::new(None::<ZoneRegistry<u32>>));
    let mut dom = VirtualDom::new_with_props(
        app,
        MergedTrProps {
            delivered: delivered.clone(),
            dnd_out: dnd_out.clone(),
            registry_out: registry_out.clone(),
        },
    );
    let mut ids = ElementIdTracker::default();
    dom.rebuild(&mut ids);
    flush_dom(&mut dom, &mut ids);

    let mut dnd = dnd_out.get().expect("DndContext captured");
    let registry = registry_out.get().expect("ZoneRegistry captured");
    let mut sim = drag_sim::<u32>();

    let idle_html = dioxus_ssr::render(&dom);
    let tbody_slice = &idle_html[idle_html.find("<tbody>").expect("<tbody>")
        ..idle_html.find("</tbody>").expect("</tbody>")];
    assert!(
        !tbody_slice.contains("<div"),
        "merged <tr> inside <tbody> must not emit <div> wrappers: {tbody_slice}"
    );
    let idle_tr = open_tag_with(&idle_html, "tr", r#"class="merged-tr""#);
    assert!(
        idle_tr.contains("touch-action"),
        "merged <tr> must include draggable base_style: <tr {idle_tr}>"
    );
    assert!(
        !idle_tr.contains(r#"role="button""#) && !idle_tr.contains("role=button"),
        "merged <tr> must not emit role=\"button\": <tr {idle_tr}>"
    );

    let expected_rect = Rect::new(10.0, 20.0, 200.0, 40.0);
    dom.in_runtime(|| dnd.request_refocus(1u32));
    assert!(
        dom.in_runtime(|| registry.mounted_handle(TR_ZONE).is_none()),
        "zone handle should be absent prior to mount"
    );
    let reads = Rc::new(Cell::new(0usize));
    dispatch_mounted(
        &mut dom,
        ids.id("merged-tr"),
        TestMounted::new(expected_rect, reads.clone()),
    );
    flush_dom(&mut dom, &mut ids);

    assert!(
        dom.in_runtime(|| registry.mounted_handle(TR_ZONE).is_some()),
        "chained onmounted must invoke drop.on_mounted to record mounted handle"
    );
    assert_eq!(
        dom.in_runtime(|| registry.cached_rect(TR_ZONE)),
        Some(expected_rect),
        "chained onmounted must measure drop zone rect"
    );
    assert!(
        !sim.claim_refocus(&dom, &1u32),
        "chained onmounted must invoke drag.on_mounted to claim pending refocus"
    );

    sim.pick_up(&dom, 1u32);
    flush_dom(&mut dom, &mut ids);
    let active_html = dioxus_ssr::render(&dom);
    let active_tr = open_tag_with(&active_html, "tr", r#"class="merged-tr""#);
    assert!(
        active_tr.contains(r#"data-active="true""#),
        "merged <tr> must emit data-active=\"true\": <tr {active_tr}>"
    );
    assert!(
        active_tr.contains(r#"data-dragging="true""#),
        "merged <tr> must emit data-dragging=\"true\": <tr {active_tr}>"
    );
    assert!(
        active_tr.contains("touch-action"),
        "merged <tr> must keep style while dragging: <tr {active_tr}>"
    );
    assert!(
        !active_tr.contains(r#"role="button""#) && !active_tr.contains("role=button"),
        "merged <tr> must keep native role while dragging: <tr {active_tr}>"
    );

    sim.move_to(&dom, Point::new(100.0, 35.0));
    flush_dom(&mut dom, &mut ids);
    let over_html = dioxus_ssr::render(&dom);
    let over_tr = open_tag_with(&over_html, "tr", r#"class="merged-tr""#);
    assert!(
        over_tr.contains(r#"data-over="true""#),
        "merged <tr> must emit data-over=\"true\" when hovered: <tr {over_tr}>"
    );

    assert_eq!(sim.release(&dom), Some(TR_ZONE));
    flush_dom(&mut dom, &mut ids);
    let outcomes = delivered.borrow();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].payload, 1u32);
    assert_eq!(outcomes[0].to, TR_ZONE);
}
