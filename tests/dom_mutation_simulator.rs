//! Stateful `dioxus::core::WriteMutations` DOM simulator and static CSS verifier.
//!
//! Mirrors `dioxus-web` (`dioxus-interpreter-js` `setAttributeInner`) sticky inline
//! `style` patching and live DOM tree mutations in pure Rust, catching:
//! - omitted inline CSS properties (`transform`, `transition`, `visibility`, `opacity`,
//!   `position`, `z-index`) left stuck after drag, drop, cancel, or settle;
//! - lingering transient drag `data-*` state attributes at rest;
//! - invalid HTML5 table/list content models (`<div>` or `<style>` inside `<table>`,
//!   `<thead>`, `<tbody>`, `<tfoot>`, `<tr>`, `<ul>`, or `<ol>`) on any frame;
//! - gallery RSX class tokens missing from the checked-in `tailwind.css` + `ui::BASE_CSS`.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use dioxus::core::{
    AttributeValue, ElementId, Template, TemplateAttribute, TemplateNode, WriteMutations,
};
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

// --- Event & MountedData backing ---------------------------------------------

#[derive(Clone)]
struct SimMounted {
    rect: Rc<Cell<Rect>>,
}

impl dioxus::html::RenderedElementBacking for SimMounted {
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
        Box::pin(async move {
            Ok(dioxus::html::geometry::PixelsRect::new(
                dioxus::html::geometry::euclid::Point2D::new(rect.x, rect.y),
                dioxus::html::geometry::PixelsSize::new(rect.width, rect.height),
            ))
        })
    }
}

#[derive(Clone)]
struct SimPointer {
    client: Point,
    pointer_id: i32,
    held: bool,
    pointer_type: &'static str,
}

impl SimPointer {
    fn down(client: Point, pointer_id: i32) -> Self {
        Self {
            client,
            pointer_id,
            held: true,
            pointer_type: "mouse",
        }
    }

    fn touch_down(client: Point, pointer_id: i32) -> Self {
        Self {
            client,
            pointer_id,
            held: true,
            pointer_type: "touch",
        }
    }

    fn moved(client: Point, pointer_id: i32) -> Self {
        Self {
            client,
            pointer_id,
            held: true,
            pointer_type: "mouse",
        }
    }

    fn touch_moved(client: Point, pointer_id: i32) -> Self {
        Self {
            client,
            pointer_id,
            held: true,
            pointer_type: "touch",
        }
    }

    fn up(client: Point, pointer_id: i32) -> Self {
        Self {
            client,
            pointer_id,
            held: false,
            pointer_type: "mouse",
        }
    }

    fn touch_up(client: Point, pointer_id: i32) -> Self {
        Self {
            client,
            pointer_id,
            held: false,
            pointer_type: "touch",
        }
    }
}

impl dioxus::html::InteractionLocation for SimPointer {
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

impl dioxus::html::InteractionElementOffset for SimPointer {
    fn element_coordinates(&self) -> dioxus::html::geometry::ElementPoint {
        dioxus::html::geometry::ElementPoint::new(0.0, 0.0)
    }
}

impl dioxus::html::ModifiersInteraction for SimPointer {
    fn modifiers(&self) -> Modifiers {
        Modifiers::empty()
    }
}

impl dioxus::html::PointerInteraction for SimPointer {
    fn held_buttons(&self) -> dioxus::html::input_data::MouseButtonSet {
        if self.held {
            dioxus::html::input_data::MouseButtonSet::from(
                dioxus::html::input_data::MouseButton::Primary,
            )
        } else {
            dioxus::html::input_data::MouseButtonSet::empty()
        }
    }
    fn trigger_button(&self) -> Option<dioxus::html::input_data::MouseButton> {
        Some(dioxus::html::input_data::MouseButton::Primary)
    }
}

impl dioxus::html::HasMouseData for SimPointer {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl dioxus::html::HasPointerData for SimPointer {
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
        if self.held {
            0.5
        } else {
            0.0
        }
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
        true
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[derive(Clone)]
struct SimTransition {
    property_name: &'static str,
}

impl dioxus::html::HasTransitionData for SimTransition {
    fn property_name(&self) -> String {
        self.property_name.to_string()
    }
    fn pseudo_element(&self) -> String {
        String::new()
    }
    fn elapsed_time(&self) -> f32 {
        0.2
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[derive(Clone)]
struct SimAnimation {
    name: &'static str,
}

impl dioxus::html::HasAnimationData for SimAnimation {
    fn animation_name(&self) -> String {
        self.name.to_string()
    }
    fn pseudo_element(&self) -> String {
        String::new()
    }
    fn elapsed_time(&self) -> f32 {
        0.5
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

struct SimEventConverter;

impl dioxus::html::HtmlEventConverter for SimEventConverter {
    fn convert_animation_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::AnimationData {
        let data = event
            .downcast::<SimAnimation>()
            .expect("SimAnimation")
            .clone();
        dioxus::html::AnimationData::new(data)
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
        let data = event.downcast::<SimMounted>().expect("SimMounted").clone();
        dioxus::html::MountedData::new(data)
    }
    fn convert_mouse_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::MouseData {
        let data = event.downcast::<SimPointer>().expect("SimPointer").clone();
        dioxus::html::MouseData::new(data)
    }
    fn convert_pointer_data(
        &self,
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::PointerData {
        let data = event.downcast::<SimPointer>().expect("SimPointer").clone();
        dioxus::html::PointerData::new(data)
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
        event: &dioxus::html::PlatformEventData,
    ) -> dioxus::html::TransitionData {
        let data = event
            .downcast::<SimTransition>()
            .expect("SimTransition")
            .clone();
        dioxus::html::TransitionData::new(data)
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

fn init_sim_events() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        dioxus::html::set_event_converter(Box::new(SimEventConverter));
    });
}

// --- Stateful DOM Simulator (`WriteMutations`) -------------------------------

type NodeKey = usize;

#[derive(Debug, Clone)]
enum SimNodeKind {
    Element {
        tag: &'static str,
        attrs: BTreeMap<(Option<&'static str>, &'static str), String>,
        styles: BTreeMap<String, String>,
        listeners: BTreeSet<&'static str>,
    },
    Text(String),
    Comment,
}

#[derive(Debug, Clone)]
struct SimNode {
    kind: SimNodeKind,
    parent: Option<NodeKey>,
    children: Vec<NodeKey>,
    element_id: Option<ElementId>,
}

type RectResolver = Box<dyn Fn(&SimElementView) -> Rect>;

struct SimElementView {
    tag: &'static str,
    index_in_parent: usize,
}

struct DomSimulator {
    nodes: Vec<SimNode>,
    root: NodeKey,
    stack: Vec<NodeKey>,
    by_element_id: HashMap<ElementId, NodeKey>,
    queued_mounts: Vec<ElementId>,
    mounted_rects: HashMap<NodeKey, Rc<Cell<Rect>>>,
    rect_resolver: RectResolver,
}

impl Default for DomSimulator {
    fn default() -> Self {
        Self::with_rect_resolver(|view| {
            let y = (view.index_in_parent as f64) * 44.0;
            Rect::new(0.0, y, 240.0, 40.0)
        })
    }
}

impl DomSimulator {
    fn with_rect_resolver(resolver: impl Fn(&SimElementView) -> Rect + 'static) -> Self {
        init_sim_events();
        let root_node = SimNode {
            kind: SimNodeKind::Element {
                tag: "div",
                attrs: BTreeMap::new(),
                styles: BTreeMap::new(),
                listeners: BTreeSet::new(),
            },
            parent: None,
            children: Vec::new(),
            element_id: Some(ElementId(0)),
        };
        let mut by_element_id = HashMap::new();
        by_element_id.insert(ElementId(0), 0);
        Self {
            nodes: vec![root_node],
            root: 0,
            stack: vec![0],
            by_element_id,
            queued_mounts: Vec::new(),
            mounted_rects: HashMap::new(),
            rect_resolver: Box::new(resolver),
        }
    }

    fn rebuild(&mut self, dom: &mut VirtualDom) {
        dom.rebuild(self);
        self.flush(dom);
        self.assert_valid_html5_nesting();
    }

    fn flush(&mut self, dom: &mut VirtualDom) {
        for _ in 0..10 {
            let had_mounts = !self.queued_mounts.is_empty();
            let mounts = std::mem::take(&mut self.queued_mounts);
            for id in mounts {
                let Some(&node_key) = self.by_element_id.get(&id) else {
                    continue;
                };
                if !self.is_connected(node_key) {
                    continue;
                };
                let rect = self.resolve_rect(node_key);
                let cell = self
                    .mounted_rects
                    .entry(node_key)
                    .or_insert_with(|| Rc::new(Cell::new(rect)))
                    .clone();
                cell.set(rect);
                let payload: Rc<dyn std::any::Any> =
                    Rc::new(dioxus::html::PlatformEventData::new(Box::new(SimMounted {
                        rect: cell,
                    })));
                dom.runtime()
                    .handle_event("mounted", Event::new(payload, false), id);
            }
            dom.process_events();
            let polled_work = poll_ready_tasks(dom);
            dom.process_events();
            dom.render_immediate(self);
            self.refresh_mounted_rects();
            if !had_mounts && self.queued_mounts.is_empty() && !polled_work {
                break;
            }
        }
        self.assert_valid_html5_nesting();
    }

    fn refresh_mounted_rects(&self) {
        for (&node_key, cell) in &self.mounted_rects {
            if self.is_connected(node_key) {
                cell.set(self.resolve_rect(node_key));
            }
        }
    }

    fn set_rect_by_html_id(&self, html_id: &str, rect: Rect) {
        let key = self.find_by_attr("id", html_id);
        if let Some(cell) = self.mounted_rects.get(&key) {
            cell.set(rect);
        }
    }

    fn resolve_rect(&self, key: NodeKey) -> Rect {
        let index_in_parent = self.nodes[key]
            .parent
            .and_then(|p| self.nodes[p].children.iter().position(|&c| c == key))
            .unwrap_or(0);
        match &self.nodes[key].kind {
            SimNodeKind::Element { tag, .. } => (self.rect_resolver)(&SimElementView {
                tag,
                index_in_parent,
            }),
            _ => Rect::new(0.0, 0.0, 0.0, 0.0),
        }
    }

    fn is_connected(&self, mut key: NodeKey) -> bool {
        while key != self.root {
            let Some(parent) = self.nodes[key].parent else {
                return false;
            };
            key = parent;
        }
        true
    }

    fn alloc_node(&mut self, kind: SimNodeKind) -> NodeKey {
        let key = self.nodes.len();
        self.nodes.push(SimNode {
            kind,
            parent: None,
            children: Vec::new(),
            element_id: None,
        });
        key
    }

    fn detach(&mut self, child: NodeKey) {
        if let Some(old_parent) = self.nodes[child].parent.take() {
            self.nodes[old_parent].children.retain(|&c| c != child);
        }
    }

    fn instantiate_template_node(&mut self, tmpl: &TemplateNode) -> NodeKey {
        match tmpl {
            TemplateNode::Element {
                tag,
                attrs,
                children,
                ..
            } => {
                let key = self.alloc_node(SimNodeKind::Element {
                    tag,
                    attrs: BTreeMap::new(),
                    styles: BTreeMap::new(),
                    listeners: BTreeSet::new(),
                });
                for attr in *attrs {
                    if let TemplateAttribute::Static {
                        name,
                        value,
                        namespace,
                    } = attr
                    {
                        self.apply_set_attribute(key, name, *namespace, value);
                    }
                }
                for child in *children {
                    let child_key = self.instantiate_template_node(child);
                    self.nodes[child_key].parent = Some(key);
                    self.nodes[key].children.push(child_key);
                }
                key
            }
            TemplateNode::Text { text } => self.alloc_node(SimNodeKind::Text((*text).to_string())),
            TemplateNode::Dynamic { .. } => self.alloc_node(SimNodeKind::Comment),
        }
    }

    fn load_child(&self, path: &[u8]) -> NodeKey {
        let mut cur = *self.stack.last().expect("non-empty mutation stack");
        for &idx in path {
            cur = self.nodes[cur].children[idx as usize];
        }
        cur
    }

    fn pop_many(&mut self, m: usize) -> Vec<NodeKey> {
        let split_at = self
            .stack
            .len()
            .checked_sub(m)
            .expect("stack underflow in WriteMutations");
        self.stack.split_off(split_at)
    }

    /// Mirrors `dioxus-interpreter-js`'s `setAttributeInner`: setting `style`
    /// without `AttributeValue::None` preserves any previously set inline CSS
    /// properties omitted from the new string.
    fn apply_set_attribute(
        &mut self,
        key: NodeKey,
        name: &'static str,
        ns: Option<&'static str>,
        value: &str,
    ) {
        let SimNodeKind::Element { attrs, styles, .. } = &mut self.nodes[key].kind else {
            return;
        };
        if ns == Some("style") {
            let prop = name.trim().to_ascii_lowercase();
            let val = value.trim();
            if val.is_empty() {
                styles.remove(&prop);
            } else {
                styles.insert(prop, val.to_string());
            }
            return;
        }
        if ns.is_none() && name == "style" {
            let existing = styles.clone();
            let fresh = parse_inline_styles(value);
            *styles = fresh;
            for (prop, old_val) in existing {
                styles.entry(prop).or_insert(old_val);
            }
            attrs.insert((None, "style"), value.to_string());
            return;
        }
        attrs.insert((ns, name), value.to_string());
    }

    fn apply_remove_attribute(
        &mut self,
        key: NodeKey,
        name: &'static str,
        ns: Option<&'static str>,
    ) {
        let SimNodeKind::Element { attrs, styles, .. } = &mut self.nodes[key].kind else {
            return;
        };
        if ns == Some("style") {
            styles.remove(&name.trim().to_ascii_lowercase());
        } else if ns.is_none() && name == "style" {
            styles.clear();
            attrs.remove(&(None, "style"));
        } else {
            attrs.remove(&(ns, name));
        }
    }

    // --- Queries & Events ----------------------------------------------------

    fn live_elements(&self) -> Vec<NodeKey> {
        let mut out = Vec::new();
        self.collect_live_elements(self.root, &mut out);
        out
    }

    fn collect_live_elements(&self, key: NodeKey, out: &mut Vec<NodeKey>) {
        if key != self.root && matches!(self.nodes[key].kind, SimNodeKind::Element { .. }) {
            out.push(key);
        }
        for &child in &self.nodes[key].children {
            self.collect_live_elements(child, out);
        }
    }

    fn find_by_attr(&self, attr_name: &str, expected: &str) -> NodeKey {
        self.live_elements()
            .into_iter()
            .find(|&k| self.attr(k, attr_name) == Some(expected))
            .unwrap_or_else(|| {
                panic!(
                    "no live element with {attr_name}={expected:?}; live tree:\n{}",
                    self.dump_tree()
                )
            })
    }

    fn find_all_by_tag(&self, tag_name: &str) -> Vec<NodeKey> {
        self.live_elements()
            .into_iter()
            .filter(|&k| self.tag(k) == Some(tag_name))
            .collect()
    }

    fn find_all_with_attr(&self, attr_name: &str) -> Vec<NodeKey> {
        self.live_elements()
            .into_iter()
            .filter(|&k| self.attr(k, attr_name).is_some())
            .collect()
    }

    fn element_id_of(&self, key: NodeKey) -> ElementId {
        self.nodes[key]
            .element_id
            .unwrap_or_else(|| panic!("node {key} has no assigned ElementId"))
    }

    fn tag(&self, key: NodeKey) -> Option<&'static str> {
        match &self.nodes[key].kind {
            SimNodeKind::Element { tag, .. } => Some(tag),
            _ => None,
        }
    }

    fn attr(&self, key: NodeKey, name: &str) -> Option<&str> {
        match &self.nodes[key].kind {
            SimNodeKind::Element { attrs, .. } => attrs
                .iter()
                .find(|((ns, k), _)| ns.is_none() && *k == name)
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    fn style_prop(&self, key: NodeKey, prop: &str) -> Option<&str> {
        match &self.nodes[key].kind {
            SimNodeKind::Element { styles, .. } => styles.get(prop).map(String::as_str),
            _ => None,
        }
    }

    fn dispatch_pointer(
        &mut self,
        dom: &mut VirtualDom,
        key: NodeKey,
        event: &str,
        data: SimPointer,
    ) {
        let id = self.element_id_of(key);
        let payload: Rc<dyn std::any::Any> =
            Rc::new(dioxus::html::PlatformEventData::new(Box::new(data)));
        dom.runtime()
            .handle_event(event, Event::new(payload, true), id);
        self.flush(dom);
    }

    fn dispatch_transition_end(&mut self, dom: &mut VirtualDom, key: NodeKey, prop: &'static str) {
        let id = self.element_id_of(key);
        let payload: Rc<dyn std::any::Any> = Rc::new(dioxus::html::PlatformEventData::new(
            Box::new(SimTransition {
                property_name: prop,
            }),
        ));
        dom.runtime()
            .handle_event("transitionend", Event::new(payload, true), id);
        self.flush(dom);
    }

    fn dispatch_animation_end(&mut self, dom: &mut VirtualDom, key: NodeKey, name: &'static str) {
        let id = self.element_id_of(key);
        let payload: Rc<dyn std::any::Any> = Rc::new(dioxus::html::PlatformEventData::new(
            Box::new(SimAnimation { name }),
        ));
        dom.runtime()
            .handle_event("animationend", Event::new(payload, true), id);
        self.flush(dom);
    }

    // --- Structural & Style Invariants ---------------------------------------

    /// Validates HTML5 parent-child content models across all live mounted elements.
    fn html5_nesting_violations(&self) -> Vec<String> {
        let mut violations = Vec::new();
        let mut seen_ids = HashSet::new();
        for key in self.live_elements() {
            let SimNodeKind::Element { tag, attrs, .. } = &self.nodes[key].kind else {
                continue;
            };
            if let Some(id_val) = attrs.get(&(None, "id")).filter(|v| !v.is_empty()) {
                if !seen_ids.insert(id_val.clone()) {
                    violations.push(format!("duplicate HTML id={id_val:?} on <{tag}>"));
                }
            }
            for &child in &self.nodes[key].children {
                match &self.nodes[child].kind {
                    SimNodeKind::Comment => {}
                    SimNodeKind::Text(t) => {
                        if matches!(
                            *tag,
                            "table" | "thead" | "tbody" | "tfoot" | "tr" | "colgroup" | "ul" | "ol"
                        ) && !t.trim().is_empty()
                        {
                            violations
                                .push(format!("non-whitespace text {t:?} directly inside <{tag}>"));
                        }
                    }
                    SimNodeKind::Element { tag: child_tag, .. } => {
                        let valid = match *tag {
                            "table" => matches!(
                                *child_tag,
                                "caption" | "colgroup" | "thead" | "tbody" | "tfoot" | "tr"
                            ),
                            "thead" | "tbody" | "tfoot" => *child_tag == "tr",
                            "tr" => matches!(*child_tag, "th" | "td"),
                            "colgroup" => *child_tag == "col",
                            "ul" | "ol" => *child_tag == "li",
                            _ => true,
                        };
                        if !valid {
                            violations.push(format!(
                                "invalid HTML5 child <{child_tag}> directly inside <{tag}>"
                            ));
                        }
                    }
                }
            }
        }
        violations
    }

    fn assert_valid_html5_nesting(&self) {
        let violations = self.html5_nesting_violations();
        assert!(
            violations.is_empty(),
            "HTML5 content-model violations:\n  {}\nTree:\n{}",
            violations.join("\n  "),
            self.dump_tree()
        );
    }

    /// Collects stuck inline CSS properties or lingering drag `data-*` attributes
    /// on live elements when all drags and settles have completed.
    fn resting_style_violations(&self, allow_flip_rest_transition: bool) -> Vec<String> {
        const TRANSIENT_ATTRS: &[&str] = &[
            "data-dragging",
            "data-active",
            "data-over",
            "data-rejected",
            "data-edge",
            "data-intent",
            "data-target-depth",
            "data-settling",
            "data-drop-target",
        ];

        let mut violations = Vec::new();
        for key in self.live_elements() {
            let SimNodeKind::Element {
                tag, attrs, styles, ..
            } = &self.nodes[key].kind
            else {
                continue;
            };
            let label = attrs
                .get(&(None, "id"))
                .or_else(|| attrs.get(&(None, "data-test-id")))
                .map(|s| format!("#{s}"))
                .unwrap_or_default();

            for &attr_name in TRANSIENT_ATTRS {
                if let Some(v) = attrs.get(&(None, attr_name)) {
                    violations.push(format!(
                        "<{tag}{label}> retained transient attr {attr_name}={v:?} at rest"
                    ));
                }
            }
            if attrs.contains_key(&(None, "data-sortable-item"))
                && attrs.contains_key(&(None, "data-dnd-motion"))
            {
                violations.push(format!(
                    "<{tag}{label}> retained SortableItem data-dnd-motion at rest"
                ));
            }

            if let Some(transform) = styles.get("transform") {
                let neutral = matches!(
                    transform.as_str(),
                    "none" | "translate(0px, 0px)" | "translate3d(0px, 0px, 0)"
                );
                if !neutral {
                    violations.push(format!(
                        "<{tag}{label}> leaked inline transform={transform:?} at rest"
                    ));
                }
            }

            if let Some(transition) = styles.get("transition") {
                let allowed_flip = allow_flip_rest_transition
                    && attrs.contains_key(&(None, "data-dnd-motion"))
                    && !attrs.contains_key(&(None, "data-sortable-item"))
                    && transition.starts_with("transform ");
                if transition != "none" && !allowed_flip {
                    violations.push(format!(
                        "<{tag}{label}> leaked inline transition={transition:?} at rest"
                    ));
                }
            }

            if let Some(vis) = styles.get("visibility") {
                if vis == "hidden" {
                    violations.push(format!(
                        "<{tag}{label}> leaked inline visibility=\"hidden\" at rest"
                    ));
                }
            }

            if let Some(z) = styles.get("z-index") {
                if z != "auto" {
                    violations.push(format!(
                        "<{tag}{label}> leaked inline z-index={z:?} at rest"
                    ));
                }
            }

            if let Some(pos) = styles.get("position") {
                // Hidden zero-sized semantic table/list aux shells use `position: absolute` with `width: 0`.
                let is_aux_shell = styles.get("width").map(String::as_str) == Some("0")
                    || styles.get("width").map(String::as_str) == Some("1px");
                if pos != "static" && !is_aux_shell {
                    violations.push(format!(
                        "<{tag}{label}> leaked inline position={pos:?} at rest"
                    ));
                }
            }

            if let Some(op) = styles.get("opacity") {
                if op == "0" {
                    violations.push(format!(
                        "<{tag}{label}> leaked inline opacity=\"0\" at rest"
                    ));
                }
            }
        }
        violations
    }

    fn assert_clean_at_rest(&self, allow_flip_rest_transition: bool) {
        self.assert_valid_html5_nesting();
        let violations = self.resting_style_violations(allow_flip_rest_transition);
        assert!(
            violations.is_empty(),
            "DOM simulator found leaked state at rest:\n  {}\nTree:\n{}",
            violations.join("\n  "),
            self.dump_tree()
        );
    }

    fn dump_tree(&self) -> String {
        let mut out = String::new();
        for &child in &self.nodes[self.root].children {
            self.dump_node(child, 0, &mut out);
        }
        out
    }

    fn dump_node(&self, key: NodeKey, indent: usize, out: &mut String) {
        let pad = "  ".repeat(indent);
        match &self.nodes[key].kind {
            SimNodeKind::Comment => {}
            SimNodeKind::Text(t) => {
                if !t.trim().is_empty() {
                    out.push_str(&format!("{pad}{t:?}\n"));
                }
            }
            SimNodeKind::Element {
                tag, attrs, styles, ..
            } => {
                let id_part = attrs
                    .get(&(None, "id"))
                    .map(|v| format!(" id={v:?}"))
                    .unwrap_or_default();
                let style_summary = if styles.is_empty() {
                    String::new()
                } else {
                    let pairs: Vec<String> =
                        styles.iter().map(|(k, v)| format!("{k}: {v}")).collect();
                    format!(" computed_inline_style=\"{}\"", pairs.join("; "))
                };
                out.push_str(&format!("{pad}<{tag}{id_part}{style_summary}>\n"));
                for &c in &self.nodes[key].children {
                    self.dump_node(c, indent + 1, out);
                }
            }
        }
    }
}

fn poll_ready_tasks(dom: &mut VirtualDom) -> bool {
    use std::future::Future;
    use std::task::{Context, Waker};
    let mut fut = std::pin::pin!(dom.wait_for_work());
    let mut cx = Context::from_waker(Waker::noop());
    fut.as_mut().poll(&mut cx).is_ready()
}

fn parse_inline_styles(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for decl in raw.split(';') {
        let Some((prop, val)) = decl.split_once(':') else {
            continue;
        };
        let prop = prop.trim().to_ascii_lowercase();
        let val = val.trim();
        if !prop.is_empty() && !val.is_empty() {
            map.insert(prop, val.to_string());
        }
    }
    map
}

impl WriteMutations for DomSimulator {
    fn append_children(&mut self, id: ElementId, m: usize) {
        let parent = self.by_element_id[&id];
        let children = self.pop_many(m);
        for child in children {
            self.detach(child);
            self.nodes[child].parent = Some(parent);
            self.nodes[parent].children.push(child);
        }
    }

    fn assign_node_id(&mut self, path: &'static [u8], id: ElementId) {
        let node = self.load_child(path);
        self.nodes[node].element_id = Some(id);
        self.by_element_id.insert(id, node);
    }

    fn create_placeholder(&mut self, id: ElementId) {
        let key = self.alloc_node(SimNodeKind::Comment);
        self.nodes[key].element_id = Some(id);
        self.by_element_id.insert(id, key);
        self.stack.push(key);
    }

    fn create_text_node(&mut self, value: &str, id: ElementId) {
        let key = self.alloc_node(SimNodeKind::Text(value.to_string()));
        self.nodes[key].element_id = Some(id);
        self.by_element_id.insert(id, key);
        self.stack.push(key);
    }

    fn load_template(&mut self, template: Template, index: usize, id: ElementId) {
        let root_tmpl = &template.roots()[index];
        let key = self.instantiate_template_node(root_tmpl);
        self.nodes[key].element_id = Some(id);
        self.by_element_id.insert(id, key);
        self.stack.push(key);
    }

    fn replace_node_with(&mut self, id: ElementId, m: usize) {
        let target = self.by_element_id[&id];
        let replacement = self.pop_many(m);
        let parent = self.nodes[target]
            .parent
            .expect("replace_node_with target has parent");
        for &node in &replacement {
            self.detach(node);
            self.nodes[node].parent = Some(parent);
        }
        let pos = self.nodes[parent]
            .children
            .iter()
            .position(|&c| c == target)
            .expect("target found in parent");
        self.nodes[target].parent = None;
        self.nodes[parent].children.splice(pos..=pos, replacement);
    }

    fn replace_placeholder_with_nodes(&mut self, path: &'static [u8], m: usize) {
        // Pop `m` replacement nodes before resolving `path` against the remaining stack top.
        let replacement = self.pop_many(m);
        let target = self.load_child(path);
        let parent = self.nodes[target]
            .parent
            .expect("placeholder target has parent");
        for &node in &replacement {
            self.detach(node);
            self.nodes[node].parent = Some(parent);
        }
        let pos = self.nodes[parent]
            .children
            .iter()
            .position(|&c| c == target)
            .expect("placeholder found in parent");
        self.nodes[target].parent = None;
        self.nodes[parent].children.splice(pos..=pos, replacement);
    }

    fn insert_nodes_after(&mut self, id: ElementId, m: usize) {
        let anchor = self.by_element_id[&id];
        let inserted = self.pop_many(m);
        let parent = self.nodes[anchor].parent.expect("anchor has parent");
        for &node in &inserted {
            self.detach(node);
            self.nodes[node].parent = Some(parent);
        }
        let pos = self.nodes[parent]
            .children
            .iter()
            .position(|&c| c == anchor)
            .expect("anchor found in parent");
        self.nodes[parent]
            .children
            .splice((pos + 1)..(pos + 1), inserted);
    }

    fn insert_nodes_before(&mut self, id: ElementId, m: usize) {
        let anchor = self.by_element_id[&id];
        let inserted = self.pop_many(m);
        let parent = self.nodes[anchor].parent.expect("anchor has parent");
        for &node in &inserted {
            self.detach(node);
            self.nodes[node].parent = Some(parent);
        }
        let pos = self.nodes[parent]
            .children
            .iter()
            .position(|&c| c == anchor)
            .expect("anchor found in parent");
        self.nodes[parent].children.splice(pos..pos, inserted);
    }

    fn set_attribute(
        &mut self,
        name: &'static str,
        ns: Option<&'static str>,
        value: &AttributeValue,
        id: ElementId,
    ) {
        let key = self.by_element_id[&id];
        match value {
            AttributeValue::Text(s) => self.apply_set_attribute(key, name, ns, s),
            AttributeValue::Float(f) => self.apply_set_attribute(key, name, ns, &f.to_string()),
            AttributeValue::Int(n) => self.apply_set_attribute(key, name, ns, &n.to_string()),
            AttributeValue::Bool(b) => {
                self.apply_set_attribute(key, name, ns, if *b { "true" } else { "false" })
            }
            AttributeValue::None => self.apply_remove_attribute(key, name, ns),
            _ => {}
        }
    }

    fn set_node_text(&mut self, value: &str, id: ElementId) {
        let key = self.by_element_id[&id];
        if let SimNodeKind::Text(t) = &mut self.nodes[key].kind {
            *t = value.to_string();
        }
    }

    fn create_event_listener(&mut self, name: &'static str, id: ElementId) {
        if name == "mounted" {
            self.queued_mounts.push(id);
            return;
        }
        let key = self.by_element_id[&id];
        if let SimNodeKind::Element { listeners, .. } = &mut self.nodes[key].kind {
            listeners.insert(name);
        }
    }

    fn remove_event_listener(&mut self, name: &'static str, id: ElementId) {
        if let Some(&key) = self.by_element_id.get(&id) {
            if let SimNodeKind::Element { listeners, .. } = &mut self.nodes[key].kind {
                listeners.remove(name);
            }
        }
    }

    fn remove_node(&mut self, id: ElementId) {
        if let Some(&key) = self.by_element_id.get(&id) {
            self.detach(key);
        }
    }

    fn push_root(&mut self, id: ElementId) {
        let key = self.by_element_id[&id];
        self.stack.push(key);
    }
}

// --- Tests -------------------------------------------------------------------

#[test]
fn simulator_self_test_catches_omitted_style_leak_and_foster_parented_table_children() {
    thread_local! {
        static ACTIVE: RefCell<Option<Signal<bool>>> = const { RefCell::new(None) };
        static BAD_TABLE: RefCell<Option<Signal<bool>>> = const { RefCell::new(None) };
    }

    fn buggy_app() -> Element {
        let active = use_signal(|| false);
        let bad_table = use_signal(|| false);
        ACTIVE.with_borrow_mut(|s| *s = Some(active));
        BAD_TABLE.with_borrow_mut(|s| *s = Some(bad_table));
        let style = if active() {
            "touch-action: none; transform: translate3d(0px, -44px, 0); transition: transform 200ms ease;"
        } else {
            // Bug: omits `transform` and `transition` instead of resetting to `none`.
            "touch-action: none;"
        };
        rsx! {
            div { id: "buggy-item", style: style, "row" }
            if bad_table() {
                table {
                    tbody {
                        div { "illegal foster-parented div" }
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(buggy_app);
    let mut sim = DomSimulator::default();
    sim.rebuild(&mut dom);
    sim.assert_clean_at_rest(false);

    let mut active = ACTIVE.with_borrow(|s| s.unwrap());
    dom.in_runtime(|| active.set(true));
    sim.flush(&mut dom);

    dom.in_runtime(|| active.set(false));
    sim.flush(&mut dom);

    // `dioxus_ssr` thinks the transform is gone, whereas `DomSimulator` catches the sticky property.
    let ssr = dioxus_ssr::render(&dom);
    assert!(
        !ssr.contains("translate3d"),
        "SSR hides sticky style bugs: {ssr}"
    );
    let violations = sim.resting_style_violations(false);
    assert!(
        violations
            .iter()
            .any(|v| v.contains("leaked inline transform=\"translate3d(0px, -44px, 0)\"")),
        "simulator must catch omitted transform reset: {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|v| v.contains("leaked inline transition=\"transform 200ms ease\"")),
        "simulator must catch omitted transition reset: {violations:?}"
    );

    let mut bad_table = BAD_TABLE.with_borrow(|s| s.unwrap());
    dom.in_runtime(|| bad_table.set(true));
    dom.process_events();
    dom.render_immediate(&mut sim);
    let nesting = sim.html5_nesting_violations();
    assert!(
        nesting
            .iter()
            .any(|v| v.contains("invalid HTML5 child <div> directly inside <tbody>")),
        "simulator must catch invalid table nesting: {nesting:?}"
    );
}

#[test]
fn semantic_table_sortable_groups_clean_styles_and_valid_html5_across_multi_drag_cycles() {
    const COL_GROUP: SortableGroupId = SortableGroupId::new(8101);
    const ROW_GROUP: SortableGroupId = SortableGroupId::new(8102);

    #[derive(Clone)]
    struct TableHandles {
        cols: Signal<Vec<u32>>,
        rows: Signal<Vec<u32>>,
        live: Signal<bool>,
        selection: Selection<u32>,
    }

    thread_local! {
        static HANDLES: RefCell<Option<TableHandles>> = const { RefCell::new(None) };
    }

    fn app() -> Element {
        let mut cols = use_signal(|| vec![10u32, 20, 30]);
        let mut rows = use_signal(|| vec![1u32, 2, 3, 4]);
        let live = use_signal(|| true);
        let selection = use_selection::<u32>();
        HANDLES.with_borrow_mut(|slot| {
            *slot = Some(TableHandles {
                cols,
                rows,
                live,
                selection,
            });
        });

        rsx! {
            SortableProvider::<u32> {
                live_region: true,
                DragSimProbe::<SortablePayload<u32>> {}
                AutoScroll {
                    as_tag: ElementTag::Div,
                    table { id: "sim-table",
                        thead {
                            SortableGroup::<u32> {
                                id: COL_GROUP,
                                label: "Cols",
                                as_tag: ElementTag::Tr,
                                strategy: SortStrategy::LinearHorizontal,
                                live_preview: live(),
                                on_reorder: move |ev: ReorderEvent<u32>| {
                                    let _ = apply_reorder(&mut cols.write(), &ev);
                                },
                                for (ix, col) in cols.read().iter().copied().enumerate() {
                                    SortableItem::<u32> {
                                        key: "col-{col}",
                                        id: col,
                                        position: ix,
                                        label: format!("col-{col}"),
                                        as_tag: ElementTag::Th,
                                        "id": format!("th-{col}"),
                                        "Col {col}"
                                    }
                                }
                            }
                        }
                        SortableGroup::<u32> {
                            id: ROW_GROUP,
                            label: "Rows",
                            as_tag: ElementTag::Tbody,
                            live_preview: live(),
                            selection,
                            on_reorder: move |ev: ReorderEvent<u32>| {
                                let _ = apply_multi_reorder(&mut rows.write(), &ev);
                            },
                            for (ix, row) in rows.read().iter().copied().enumerate() {
                                SortableItem::<u32> {
                                    key: "row-{row}",
                                    id: row,
                                    position: ix,
                                    label: format!("row-{row}"),
                                    as_tag: ElementTag::Tr,
                                    "id": format!("tr-{row}"),
                                    td { "Row {row}" }
                                }
                            }
                        }
                    }
                    SortableOverlay::<u32> {
                        match_source: true,
                        settle: SettleConfig::new(Duration::from_millis(180)),
                        "id": "row-overlay",
                        render: move |p: SortablePayload<u32>| rsx! {
                            span { "ghost-{p.item}" }
                            SelectionCount::<u32> {}
                        },
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    let mut sim = DomSimulator::default();
    sim.rebuild(&mut dom);
    sim.assert_clean_at_rest(false);

    let mut handles = HANDLES.with_borrow(|h| h.clone().expect("handles mounted"));
    let place_zones = |dom: &VirtualDom| {
        let dsim = drag_sim::<SortablePayload<u32>>();
        dsim.place_by_label(dom, "Cols", Rect::new(0.0, 0.0, 360.0, 36.0));
        for (i, c) in dom
            .in_runtime(|| handles.cols.read().clone())
            .into_iter()
            .enumerate()
        {
            dsim.place_by_label(
                dom,
                &format!("col-{c}"),
                Rect::new((i as f64) * 120.0, 0.0, 120.0, 36.0),
            );
        }
        dsim.place_by_label(dom, "Rows", Rect::new(0.0, 40.0, 360.0, 200.0));
        for (i, r) in dom
            .in_runtime(|| handles.rows.read().clone())
            .into_iter()
            .enumerate()
        {
            dsim.place_by_label(
                dom,
                &format!("row-{r}"),
                Rect::new(0.0, 40.0 + (i as f64) * 44.0, 360.0, 40.0),
            );
        }
    };

    // Cycle 1: Horizontal `<th>` column drag with `live_preview` -> drop & settle -> clean rest.
    place_zones(&dom);
    {
        let mut dsim = drag_sim::<SortablePayload<u32>>();
        let cols_zone = dsim.place_by_label(&dom, "Cols", Rect::new(0.0, 0.0, 360.0, 36.0));
        dsim.pick_up_from(
            &dom,
            SortablePayload::new(COL_GROUP, 10, 0),
            Some(cols_zone),
        );
        sim.flush(&mut dom);
        // Hover right half of col-20 -> displaces col-20 left by -120px.
        dsim.move_to(&dom, Point::new(200.0, 18.0));
        sim.flush(&mut dom);

        let th20 = sim.find_by_attr("id", "th-20");
        assert_eq!(
            sim.style_prop(th20, "transform"),
            Some("translate3d(-120px, 0px, 0)"),
            "col-20 must displace during horizontal live_preview"
        );

        assert!(dsim.release(&dom).is_some(), "column drop must land");
        sim.flush(&mut dom);

        // Settle is active on col-10 (`visibility: hidden`) until `transitionend` fires on overlay.
        let th10 = sim.find_by_attr("id", "th-10");
        assert_eq!(sim.style_prop(th10, "visibility"), Some("hidden"));
        let overlay = sim.find_by_attr("id", "row-overlay");
        sim.dispatch_transition_end(&mut dom, overlay, "transform");
    }
    assert_eq!(
        dom.in_runtime(|| handles.cols.read().clone()),
        vec![20, 10, 30]
    );
    sim.assert_clean_at_rest(false);

    // Cycle 2: Toggle `live_preview` off mid-drag while rows are displaced -> cancel -> clean rest.
    place_zones(&dom);
    {
        let mut dsim = drag_sim::<SortablePayload<u32>>();
        let rows_zone = dsim.place_by_label(&dom, "Rows", Rect::new(0.0, 40.0, 360.0, 200.0));
        dsim.pick_up_from(&dom, SortablePayload::new(ROW_GROUP, 1, 0), Some(rows_zone));
        sim.flush(&mut dom);
        dsim.move_to(&dom, Point::new(100.0, 155.0));
        sim.flush(&mut dom);

        let tr2 = sim.find_by_attr("id", "tr-2");
        assert_eq!(
            sim.style_prop(tr2, "transform"),
            Some("translate3d(0px, -44px, 0)")
        );

        // Toggling `live_preview` off mid-drag must immediately clear sticky transforms.
        dom.in_runtime(|| handles.live.set(false));
        sim.flush(&mut dom);
        assert_eq!(sim.style_prop(tr2, "transform"), Some("none"));
        assert_eq!(sim.style_prop(tr2, "transition"), Some("none"));

        dom.in_runtime(|| handles.live.set(true));
        // Cancel by releasing outside recovery radius.
        dsim.move_to(&dom, Point::new(9000.0, 9000.0));
        assert!(dsim.release(&dom).is_none());
        sim.flush(&mut dom);
    }
    sim.assert_clean_at_rest(false);

    // Cycle 3: Multi-select batch drag (`[1, 3]`) -> drop after row 4 -> settle -> clean rest.
    place_zones(&dom);
    {
        dom.in_runtime(|| {
            handles.selection.select_only(1);
            handles.selection.toggle(3);
        });
        sim.flush(&mut dom);

        let mut dsim = drag_sim::<SortablePayload<u32>>();
        let rows_zone = dsim.place_by_label(&dom, "Rows", Rect::new(0.0, 40.0, 360.0, 200.0));
        dsim.pick_up_from(
            &dom,
            SortablePayload::new(ROW_GROUP, 1, 0).with_selected(vec![1, 3]),
            Some(rows_zone),
        );
        sim.flush(&mut dom);
        dsim.move_to(&dom, Point::new(100.0, 205.0));
        sim.flush(&mut dom);
        assert!(dsim.release(&dom).is_some());
        sim.flush(&mut dom);

        // Both batch members (`tr-1` and `tr-3`) hide during settle and reveal cleanly after.
        let tr1 = sim.find_by_attr("id", "tr-1");
        let tr3 = sim.find_by_attr("id", "tr-3");
        assert_eq!(sim.style_prop(tr1, "visibility"), Some("hidden"));
        assert_eq!(sim.style_prop(tr3, "visibility"), Some("hidden"));

        let overlay = sim.find_by_attr("id", "row-overlay");
        sim.dispatch_transition_end(&mut dom, overlay, "transform");
    }
    assert_eq!(
        dom.in_runtime(|| handles.rows.read().clone()),
        vec![2, 4, 1, 3]
    );
    sim.assert_clean_at_rest(false);
}

#[test]
fn sortable_list_and_grid_consecutive_pointer_drags_reset_z_index_position_and_nesting() {
    thread_local! {
        static LIST_ITEMS: RefCell<Option<Signal<Vec<&'static str>>>> = const { RefCell::new(None) };
        static GRID_ITEMS: RefCell<Option<Signal<Vec<&'static str>>>> = const { RefCell::new(None) };
    }

    fn app() -> Element {
        let mut list = use_signal(|| vec!["A", "B", "C"]);
        let mut grid = use_signal(|| vec!["G1", "G2", "G3", "G4"]);
        LIST_ITEMS.with_borrow_mut(|s| *s = Some(list));
        GRID_ITEMS.with_borrow_mut(|s| *s = Some(grid));

        rsx! {
            table {
                SortableList {
                    id: "sim-table-list",
                    len: list.read().len(),
                    as_tag: ElementTag::Tbody,
                    item_tag: ElementTag::Tr,
                    item_key: move |ix: usize| list.read()[ix].to_string(),
                    on_sort: move |ev: SortEvent| apply_sort(&mut list.write(), ev),
                    render: move |ix: usize| {
                        let label = list.read()[ix];
                        rsx! { td { id: "cell-{label}", "{label}" } }
                    },
                }
            }
            SortableGrid {
                id: "sim-grid",
                len: grid.read().len(),
                cols: 2,
                as_tag: ElementTag::Ul,
                item_tag: ElementTag::Li,
                item_key: move |ix: usize| grid.read()[ix].to_string(),
                on_sort: move |ev: SortEvent| apply_sort(&mut grid.write(), ev),
                render: move |ix: usize| {
                    let label = grid.read()[ix];
                    rsx! { span { id: "tile-{label}", "{label}" } }
                },
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    let mut sim = DomSimulator::with_rect_resolver(|view| match view.tag {
        "tr" => Rect::new(0.0, (view.index_in_parent as f64) * 44.0, 240.0, 40.0),
        "li" => {
            let col = (view.index_in_parent % 2) as f64;
            let row = (view.index_in_parent / 2) as f64;
            Rect::new(col * 110.0, 200.0 + row * 90.0, 100.0, 80.0)
        }
        "tbody" => Rect::new(0.0, 0.0, 240.0, 132.0),
        "ul" => Rect::new(0.0, 200.0, 220.0, 180.0),
        _ => Rect::new(0.0, 0.0, 240.0, 40.0),
    });
    sim.rebuild(&mut dom);
    sim.assert_clean_at_rest(false);

    // Drag 1 on `SortableList`: move "A" (row 0) past "B" (row 1).
    let tbody = sim.find_by_attr("id", "sim-table-list");
    let tr_nodes = sim.find_all_by_tag("tr");
    let tr_a = tr_nodes[0];
    sim.dispatch_pointer(
        &mut dom,
        tr_a,
        "pointerdown",
        SimPointer::down(Point::new(50.0, 20.0), 1),
    );
    sim.dispatch_pointer(
        &mut dom,
        tbody,
        "pointermove",
        SimPointer::moved(Point::new(50.0, 75.0), 1),
    );
    assert_eq!(sim.style_prop(tr_a, "position"), Some("relative"));
    assert_eq!(sim.style_prop(tr_a, "z-index"), Some("10"));
    sim.dispatch_pointer(
        &mut dom,
        tbody,
        "pointerup",
        SimPointer::up(Point::new(50.0, 75.0), 1),
    );

    let list_sig = LIST_ITEMS.with_borrow(|s| s.unwrap());
    assert_eq!(
        dom.in_runtime(|| list_sig.read().clone()),
        vec!["B", "A", "C"]
    );
    sim.assert_clean_at_rest(false);

    // Drag 2 on `SortableList`: drag "B" (now row 0) over "A" (now row 1); "A" must stay `z-index: auto`.
    let tr_nodes_2 = sim.find_all_by_tag("tr");
    let tr_b = tr_nodes_2[0];
    let tr_a_after = tr_nodes_2[1];
    sim.dispatch_pointer(
        &mut dom,
        tr_b,
        "pointerdown",
        SimPointer::down(Point::new(50.0, 20.0), 2),
    );
    sim.dispatch_pointer(
        &mut dom,
        tbody,
        "pointermove",
        SimPointer::moved(Point::new(50.0, 75.0), 2),
    );
    assert_eq!(sim.style_prop(tr_b, "z-index"), Some("10"));
    assert_eq!(
        sim.style_prop(tr_a_after, "z-index"),
        Some("auto"),
        "previously dragged row must not retain stale z-index: 10 on subsequent drags"
    );
    sim.dispatch_pointer(
        &mut dom,
        tbody,
        "pointerup",
        SimPointer::up(Point::new(50.0, 75.0), 2),
    );
    assert_eq!(
        dom.in_runtime(|| list_sig.read().clone()),
        vec!["A", "B", "C"]
    );
    sim.assert_clean_at_rest(false);

    // Consecutive drags on `SortableGrid` (`<ul> > <li>`).
    let ul = sim.find_by_attr("id", "sim-grid");
    let li_nodes = sim.find_all_by_tag("li");
    let li_0 = li_nodes[0];
    sim.dispatch_pointer(
        &mut dom,
        li_0,
        "pointerdown",
        SimPointer::down(Point::new(40.0, 240.0), 3),
    );
    sim.dispatch_pointer(
        &mut dom,
        ul,
        "pointermove",
        SimPointer::moved(Point::new(160.0, 240.0), 3),
    );
    assert_eq!(sim.style_prop(li_0, "z-index"), Some("10"));
    sim.dispatch_pointer(
        &mut dom,
        ul,
        "pointerup",
        SimPointer::up(Point::new(160.0, 240.0), 3),
    );

    let grid_sig = GRID_ITEMS.with_borrow(|s| s.unwrap());
    assert_eq!(
        dom.in_runtime(|| grid_sig.read().clone()),
        vec!["G2", "G1", "G3", "G4"]
    );
    sim.assert_clean_at_rest(false);
}

#[test]
fn tree_selectable_draggable_and_flip_item_semantic_tags_clean_across_transitions() {
    type FlipState = (Signal<Vec<u32>>, Signal<usize>);
    thread_local! {
        static ORDER: RefCell<Option<FlipState>> = const { RefCell::new(None) };
        static EXPANDED: RefCell<bool> = const { RefCell::new(false) };
    }

    fn app() -> Element {
        let order = use_signal(|| vec![1u32, 2]);
        let epoch = use_signal(|| 0usize);
        let selection = use_selection::<u32>();
        ORDER.with_borrow_mut(|s| *s = Some((order, epoch)));

        rsx! {
            DndProvider::<Vec<u32>> {
                DragSimProbe::<Vec<u32>> {}
                ul { id: "tree-list",
                    TreeNodeTarget::<Vec<u32>> {
                        as_tag: ElementTag::Li,
                        node: NodeId::new(10),
                        label: "folder-10",
                        depth: Some(1),
                        indent_width: Some(16.0),
                        expand_after: Some(Duration::from_millis(400)),
                        on_expand: move |_| EXPANDED.with_borrow_mut(|e| *e = true),
                        accepts: move |(batch, _intent): (Vec<u32>, DropIntent)| {
                            !batch.contains(&10)
                        },
                        on_drop: move |_| {},
                        "id": "tree-folder",
                        "Folder"
                    }
                    for id in [1u32, 2] {
                        SelectableDraggable::<u32> {
                            key: "sel-{id}",
                            as_tag: ElementTag::Li,
                            item: id,
                            selection,
                            label: format!("item-{id}"),
                            "id": format!("sel-{id}"),
                            "Item {id}"
                        }
                    }
                }
                table {
                    tbody {
                        for id in order.read().iter().copied() {
                            FlipItem {
                                key: "flip-{id}",
                                id: format!("flip-{id}"),
                                epoch: epoch(),
                                as_tag: ElementTag::Tr,
                                duration: Duration::from_millis(180),
                                td { "Flip {id}" }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    let mut sim = DomSimulator::default();
    sim.rebuild(&mut dom);
    sim.assert_clean_at_rest(true);

    // Rejected cycle hover on `TreeNodeTarget` (`as_tag: Li`) sets `data-rejected`, then clears on cancel.
    {
        let mut dsim = drag_sim::<Vec<u32>>();
        dsim.place_by_label(&dom, "folder-10", Rect::new(0.0, 0.0, 200.0, 32.0));
        dsim.pick_up(&dom, vec![10]);
        sim.flush(&mut dom);
        dsim.move_to(&dom, Point::new(80.0, 16.0));
        sim.flush(&mut dom);

        let folder = sim.find_by_attr("id", "tree-folder");
        assert_eq!(sim.attr(folder, "data-rejected"), Some("true"));

        // Accepted hover into center band mounts valid `<ul> > <li>` spring-expand sentinel without foster parenting.
        dsim.move_to(&dom, Point::new(9000.0, 9000.0));
        let _ = dsim.release(&dom);
        sim.flush(&mut dom);
        sim.assert_clean_at_rest(true);

        dsim.pick_up(&dom, vec![1]);
        sim.flush(&mut dom);
        dsim.move_to(&dom, Point::new(80.0, 16.0));
        sim.flush(&mut dom);
        assert_eq!(sim.attr(folder, "data-intent"), Some("into"));

        // Fire spring-expand CSS sentinel animationend and release.
        let sentinels = sim.find_all_with_attr("aria-hidden");
        for s in sentinels {
            sim.dispatch_animation_end(&mut dom, s, "dnd-tree-expand");
        }
        assert!(EXPANDED.with_borrow(|e| *e));
        let _ = dsim.release(&dom);
        sim.flush(&mut dom);
    }
    sim.assert_clean_at_rest(true);

    // Reorder `FlipItem` `<tr>` rows so FLIP enters `Invert`, plays, and returns to clean rest on `transitionend`.
    sim.set_rect_by_html_id("flip-1", Rect::new(0.0, 44.0, 240.0, 40.0));
    sim.set_rect_by_html_id("flip-2", Rect::new(0.0, 0.0, 240.0, 40.0));
    let (mut order, mut epoch) = ORDER.with_borrow(|s| s.unwrap());
    dom.in_runtime(|| {
        order.set(vec![2, 1]);
        epoch.set(1);
    });
    sim.flush(&mut dom);

    for key in [
        sim.find_by_attr("id", "flip-1"),
        sim.find_by_attr("id", "flip-2"),
    ] {
        sim.dispatch_transition_end(&mut dom, key, "transform");
    }
    sim.assert_clean_at_rest(true);
}

#[test]
fn gallery_checked_in_css_covers_all_rsx_class_tokens() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/gallery");
    let stylesheet = format!(
        "{}\n{}",
        std::fs::read_to_string(root.join("tailwind.css")).expect("read tailwind.css"),
        std::fs::read_to_string(root.join("ui.rs")).expect("read ui.rs"),
    );

    let mut rs_files = Vec::new();
    collect_rs_files(&root, &mut rs_files);
    assert!(!rs_files.is_empty(), "expected gallery .rs files");

    let exempt: HashSet<&str> =
        HashSet::from(["group", "dark", "light", "dnd-no-theme-transition"]);

    let mut missing = Vec::new();
    for file in rs_files {
        let src = std::fs::read_to_string(&file).expect("read gallery file");
        let rel = file.strip_prefix(&root).unwrap_or(&file).display();
        for class_lit in extract_class_literals(&src) {
            for tok in class_lit.split_whitespace() {
                if tok.contains('{')
                    || tok.contains('}')
                    || exempt.contains(tok)
                    || tok.starts_with("group/")
                {
                    continue;
                }
                let escaped = tailwind_escape_selector(tok);
                if !stylesheet.contains(&format!(".{escaped}"))
                    && !stylesheet.contains(&format!(".{tok}"))
                {
                    missing.push(format!("{rel}: `{tok}`"));
                }
            }
        }
    }

    assert!(
        missing.is_empty(),
        "gallery references CSS class tokens missing from examples/gallery/tailwind.css + ui.rs:\n  {}",
        missing.join("\n  ")
    );
}

#[test]
fn gallery_covers_all_public_non_desktop_components_and_key_v4_apis() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src_dir = manifest_dir.join("src");
    let gallery_dir = manifest_dir.join("examples/gallery");

    let mut src_files = Vec::new();
    collect_rs_files(&src_dir, &mut src_files);
    assert!(!src_files.is_empty(), "expected src .rs files");

    let mut required_symbols = BTreeSet::new();
    for file in src_files {
        let rel = file.strip_prefix(&src_dir).unwrap_or(&file);
        let is_desktop = rel.components().next()
            == Some(std::path::Component::Normal(std::ffi::OsStr::new(
                "desktop",
            )))
            || rel == Path::new("desktop.rs");
        if is_desktop
            || rel == Path::new("test.rs")
            || rel.file_name().and_then(|n| n.to_str()) == Some("tests.rs")
        {
            continue;
        }
        let src = std::fs::read_to_string(&file).expect("read src file");
        for name in extract_public_component_names(&src) {
            required_symbols.insert(name);
        }
    }
    for canary in ["Draggable", "SettleSlot", "SortableList", "SortableGrid"] {
        assert!(
            required_symbols.contains(canary),
            "component extractor missed `{canary}` (found: {required_symbols:?})"
        );
    }
    assert!(
        required_symbols.len() >= 30,
        "expected >= 30 public components in src/, found {}: {:?}",
        required_symbols.len(),
        required_symbols
    );

    for extra in [
        "bridge_drop_zone!",
        "use_draggable_attrs",
        "use_drop_zone_attrs",
        "use_dnd_model",
        "CollisionDetector",
        "Direction::Rtl",
    ] {
        required_symbols.insert(extra.to_string());
    }

    let mut gallery_files = Vec::new();
    collect_rs_files(&gallery_dir, &mut gallery_files);
    let mut gallery_code = String::new();
    for file in gallery_files {
        let raw = std::fs::read_to_string(&file).expect("read gallery file");
        gallery_code.push_str(&strip_rust_comments_and_strings(&raw));
        gallery_code.push('\n');
    }

    let missing: Vec<String> = required_symbols
        .into_iter()
        .filter(|sym| !contains_rust_symbol(&gallery_code, sym))
        .collect();

    assert!(
        missing.is_empty(),
        "examples/gallery/ executable code is missing coverage for public dioxus-dnd API(s):\n  {}",
        missing.join("\n  ")
    );
}

fn contains_rust_symbol(code: &str, sym: &str) -> bool {
    let bytes = code.as_bytes();
    let mut offset = 0;
    while let Some(rel) = code[offset..].find(sym) {
        let start = offset + rel;
        let end = start + sym.len();
        let left_ok = start == 0 || !is_ident_char(bytes[start - 1]);
        let right_ok = sym.ends_with('!') || end == bytes.len() || !is_ident_char(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Replaces Rust comments (`//`, nested `/* */`) and string literals (`"..."`,
/// `r#"..."#`, `b"..."`, `br#"..."#`) with spaces so structural scans never
/// match text inside docs, snippets, or string props.
fn strip_rust_comments_and_strings(src: &str) -> String {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0;

    while i < n {
        // Line comment.
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        // Nested block comment.
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            out.push_str("  ");
            i += 2;
            while i < n && depth > 0 {
                if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if i + 1 < n && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                } else {
                    out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
            continue;
        }
        // Raw string (`r"..."`, `r#"..."#`, `br#"..."#`, `cr#"..."#`).
        let raw_prefix = if (bytes[i] == b'b' || bytes[i] == b'c')
            && i + 1 < n
            && bytes[i + 1] == b'r'
            && (i == 0 || !is_ident_char(bytes[i - 1]))
        {
            Some(2usize)
        } else if bytes[i] == b'r' && (i == 0 || !is_ident_char(bytes[i - 1])) {
            Some(1usize)
        } else {
            None
        };
        if let Some(prefix_len) = raw_prefix {
            let mut j = i + prefix_len;
            let mut hashes = 0usize;
            while j < n && bytes[j] == b'#' {
                hashes += 1;
                j += 1;
            }
            if j < n && bytes[j] == b'"' {
                for _ in i..=j {
                    out.push(' ');
                }
                i = j + 1;
                while i < n {
                    if bytes[i] == b'"' {
                        let mut k = 0;
                        while k < hashes && i + 1 + k < n && bytes[i + 1 + k] == b'#' {
                            k += 1;
                        }
                        if k == hashes {
                            for _ in 0..=hashes {
                                out.push(' ');
                            }
                            i += 1 + hashes;
                            break;
                        }
                    }
                    out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                    i += 1;
                }
                continue;
            }
        }
        // Standard string literal (`"..."` or `b"..."`).
        if bytes[i] == b'"' {
            out.push(' ');
            i += 1;
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    out.push(' ');
                    out.push(if bytes[i + 1] == b'\n' { '\n' } else { ' ' });
                    i += 2;
                    continue;
                }
                let ch = bytes[i];
                out.push(if ch == b'\n' { '\n' } else { ' ' });
                i += 1;
                if ch == b'"' {
                    break;
                }
            }
            continue;
        }
        // Character literal (`'x'`, `'\n'`, `'\''`), avoiding lifetimes (`'a`, `'static`).
        if bytes[i] == b'\'' {
            if i + 2 < n && bytes[i + 1] != b'\\' && bytes[i + 2] == b'\'' {
                out.push_str("   ");
                i += 3;
                continue;
            }
            if i + 2 < n && bytes[i + 1] == b'\\' {
                let mut j = i + 2;
                while j < n && bytes[j] != b'\'' && bytes[j] != b'\n' {
                    j += 1;
                }
                if j < n && bytes[j] == b'\'' {
                    for _ in i..=j {
                        out.push(' ');
                    }
                    i = j + 1;
                    continue;
                }
            }
        }

        let ch = src[i..].chars().next().expect("valid utf8");
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn extract_public_component_names(src: &str) -> Vec<String> {
    let cleaned = strip_rust_comments_and_strings(src);
    let bytes = cleaned.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;

    let mut saw_component = false;
    let mut saw_doc_hidden = false;
    let mut skip_cfg_test = false;

    while i < n {
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }

        // Parse outer attribute `#[...]`, skipping inner `#![...]`.
        if bytes[i] == b'#' {
            if i + 1 < n && bytes[i + 1] == b'[' {
                let start = i + 2;
                let mut depth = 1usize;
                i += 2;
                while i < n && depth > 0 {
                    match bytes[i] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                let attr_body: String = cleaned[start..i.saturating_sub(1)]
                    .chars()
                    .filter(|c| !c.is_ascii_whitespace())
                    .collect();
                if attr_body == "cfg(test)" {
                    skip_cfg_test = true;
                } else if attr_body == "doc(hidden)" {
                    saw_doc_hidden = true;
                } else if is_component_attr(&attr_body) {
                    saw_component = true;
                }
                continue;
            }
            if i + 2 < n && bytes[i + 1] == b'!' && bytes[i + 2] == b'[' {
                let mut depth = 1usize;
                i += 3;
                while i < n && depth > 0 {
                    match bytes[i] {
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                continue;
            }
        }

        // Skip only the item immediately annotated by `#[cfg(test)]`.
        if skip_cfg_test {
            skip_cfg_test = false;
            saw_component = false;
            saw_doc_hidden = false;
            while i < n && bytes[i] != b';' && bytes[i] != b'{' {
                i += 1;
            }
            if i < n && bytes[i] == b';' {
                i += 1;
            } else if i < n && bytes[i] == b'{' {
                let mut depth = 1usize;
                i += 1;
                while i < n && depth > 0 {
                    match bytes[i] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
            }
            continue;
        }

        if saw_component && !saw_doc_hidden {
            if let Some((name, next_i)) = parse_pub_fn_name(&cleaned, i) {
                out.push(name);
                i = next_i;
            }
        }
        saw_component = false;
        saw_doc_hidden = false;

        // Skip past current top-level item body (`{ ... }` or `;`).
        while i < n && bytes[i] != b';' && bytes[i] != b'{' {
            i += 1;
        }
        if i < n && bytes[i] == b';' {
            i += 1;
        } else if i < n && bytes[i] == b'{' {
            let mut depth = 1usize;
            i += 1;
            while i < n && depth > 0 {
                match bytes[i] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
        }
    }

    out
}

fn is_component_attr(compact: &str) -> bool {
    let head = compact.split('(').next().unwrap_or(compact);
    matches!(
        head,
        "component" | "dioxus::prelude::component" | "::dioxus::prelude::component"
    )
}

fn parse_pub_fn_name(src: &str, start: usize) -> Option<(String, usize)> {
    let rest = &src[start..];
    let after_pub = rest.strip_prefix("pub")?;
    if !after_pub.starts_with(char::is_whitespace) {
        return None;
    }
    let after_ws = after_pub.trim_start();
    let after_fn = after_ws.strip_prefix("fn")?;
    if !after_fn.starts_with(char::is_whitespace) {
        return None;
    }
    let ident_start = after_fn.trim_start();
    let name: String = ident_start
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() {
        return None;
    }
    let consumed = src.len() - ident_start.len() + name.len();
    Some((name, consumed))
}

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let entries = std::fs::read_dir(dir).expect("read gallery directory");
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
    out.sort();
}

fn extract_class_literals(src: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if let Some(idx) = trimmed.find("class:") {
            let after = trimmed[idx + "class:".len()..].trim_start();
            if let Some(lit) = first_string_literal(after) {
                out.push(lit);
            }
        }
    }
    out
}

fn first_string_literal(s: &str) -> Option<&str> {
    let rest = s.strip_prefix('"')?;
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            return Some(&rest[..i]);
        }
        i += 1;
    }
    None
}

fn tailwind_escape_selector(tok: &str) -> String {
    let mut out = String::with_capacity(tok.len() + 8);
    for ch in tok.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('\\');
            out.push(ch);
        }
    }
    out
}

#[test]
fn touch_hold_capture_shield_autoscroll_file_drop_and_settle_slot_preserve_html5_and_rest() {
    fn app() -> Element {
        let mut landed = use_signal(|| false);
        rsx! {
            DndProvider::<u32> {
                DragSimProbe::<u32> {}
                AutoScroll {
                    as_tag: ElementTag::Table,
                    thead {
                        tr {
                            Draggable::<u32> {
                                payload: 10u32,
                                as_tag: ElementTag::Th,
                                touch: TouchSense::Auto,
                                id: "touch-th",
                                "Header"
                            }
                        }
                    }
                    AutoScroll {
                        as_tag: ElementTag::Tbody,
                        Draggable::<u32> {
                            payload: 11u32,
                            as_tag: ElementTag::Tr,
                            touch: TouchSense::Auto,
                            id: "touch-tr",
                            Draggable::<u32> {
                                payload: 12u32,
                                as_tag: ElementTag::Td,
                                touch: TouchSense::Auto,
                                id: "touch-td",
                                "Cell"
                            }
                        }
                        DropZone::<u32> {
                            as_tag: ElementTag::Tr,
                            label: "target-tr",
                            on_drop: move |_| landed.set(true),
                            td { "Drop row" }
                        }
                        SettleSlot::<u32> {
                            active: landed(),
                            as_tag: ElementTag::Tr,
                            id: "settle-tr",
                            td { "Settled row" }
                        }
                    }
                }
                AutoScroll {
                    as_tag: ElementTag::Ul,
                    Draggable::<u32> {
                        payload: 13u32,
                        as_tag: ElementTag::Li,
                        touch: TouchSense::Auto,
                        id: "touch-li",
                        "List item"
                    }
                    FileDropZone {
                        as_tag: ElementTag::Li,
                        on_files: move |_| {},
                        "Drop files li"
                    }
                }
                FileDropZone {
                    as_tag: ElementTag::Table,
                    on_files: move |_| {},
                    tbody {
                        FileDropZone {
                            as_tag: ElementTag::Tr,
                            on_files: move |_| {},
                            FileDropZone {
                                as_tag: ElementTag::Td,
                                on_files: move |_| {},
                                "Drop files td"
                            }
                        }
                    }
                }
                DragOverlay::<u32> {
                    settle: SettleConfig::new(Duration::from_millis(150)),
                    id: "core-overlay",
                    render: move |v: u32| rsx! { span { "ghost-{v}" } },
                }
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    let mut sim = DomSimulator::default();
    sim.rebuild(&mut dom);
    sim.assert_clean_at_rest(false);

    // Place `target-tr` well outside the 64px forgiving recovery radius during touch cancel checks.
    {
        let dsim = drag_sim::<u32>();
        dsim.place_by_label(&dom, "target-tr", Rect::new(0.0, 500.0, 240.0, 40.0));
    }

    // Touch-press each semantic draggable (`th`, `tr`, `td`, `li`) to mount `HoldTimer`
    // and promote to `CaptureShield`, verifying HTML5 nesting on every intermediate frame.
    for (idx, html_id) in ["touch-th", "touch-tr", "touch-td", "touch-li"]
        .into_iter()
        .enumerate()
    {
        let pid = (idx as i32) + 10;
        let node = sim.find_by_attr("id", html_id);
        sim.dispatch_pointer(
            &mut dom,
            node,
            "pointerdown",
            SimPointer::touch_down(Point::new(20.0, 20.0), pid),
        );

        // Fire the touch `HoldTimer` (`dnd-hold-arm`) so drag activates and `CaptureShield` mounts.
        for sentinel in sim.find_all_with_attr("aria-hidden") {
            sim.dispatch_animation_end(&mut dom, sentinel, "dnd-hold-arm");
        }
        sim.dispatch_pointer(
            &mut dom,
            node,
            "pointermove",
            SimPointer::touch_moved(Point::new(5000.0, 5000.0), pid),
        );
        sim.dispatch_pointer(
            &mut dom,
            node,
            "pointerup",
            SimPointer::touch_up(Point::new(5000.0, 5000.0), pid),
        );
        sim.assert_clean_at_rest(false);
    }

    // Drive a drop onto `target-tr` with `SettleSlot` (`as_tag: Tr`) and verify settle reveal.
    {
        let mut dsim = drag_sim::<u32>();
        dsim.place_by_label(&dom, "target-tr", Rect::new(0.0, 100.0, 240.0, 40.0));
        dsim.pick_up(&dom, 11);
        sim.flush(&mut dom);
        dsim.move_to(&dom, Point::new(60.0, 120.0));
        sim.flush(&mut dom);
        assert!(dsim.release(&dom).is_some());
        sim.flush(&mut dom);

        let settle_tr = sim.find_by_attr("id", "settle-tr");
        assert_eq!(sim.style_prop(settle_tr, "visibility"), Some("hidden"));
        let overlay = sim.find_by_attr("id", "core-overlay");
        sim.dispatch_transition_end(&mut dom, overlay, "transform");
    }
    sim.assert_clean_at_rest(false);
}

#[test]
fn sortable_list_table_tag_with_grip_and_overlay_settles_and_resets_opacity() {
    thread_local! {
        static ITEMS: RefCell<Option<Signal<Vec<&'static str>>>> = const { RefCell::new(None) };
    }

    fn app() -> Element {
        let mut items = use_signal(|| vec!["R1", "R2", "R3"]);
        ITEMS.with_borrow_mut(|s| *s = Some(items));
        rsx! {
            SortableList {
                id: "grip-table",
                len: items.read().len(),
                as_tag: ElementTag::Table,
                item_tag: ElementTag::Tr,
                handle: DragHandleMode::grip(),
                transition: Duration::from_millis(160),
                item_key: move |ix: usize| items.read()[ix].to_string(),
                on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
                overlay: move |ix: usize| {
                    let label = items.read()[ix];
                    rsx! { span { "overlay-{label}" } }
                },
                render: move |ix: usize| {
                    let label = items.read()[ix];
                    rsx! { td { "{label}" } }
                },
            }
        }
    }

    let mut dom = VirtualDom::new(app);
    let mut sim = DomSimulator::with_rect_resolver(|view| match view.tag {
        "tr" => Rect::new(0.0, (view.index_in_parent as f64) * 44.0, 240.0, 40.0),
        "table" => Rect::new(0.0, 0.0, 240.0, 132.0),
        _ => Rect::new(0.0, 0.0, 240.0, 40.0),
    });
    sim.rebuild(&mut dom);
    sim.assert_clean_at_rest(false);

    let table = sim.find_by_attr("id", "grip-table");
    let handles = sim.find_all_with_attr("data-sort-handle");
    assert_eq!(handles.len(), 3);

    sim.dispatch_pointer(
        &mut dom,
        handles[0],
        "pointerdown",
        SimPointer::down(Point::new(10.0, 20.0), 1),
    );
    sim.dispatch_pointer(
        &mut dom,
        table,
        "pointermove",
        SimPointer::moved(Point::new(10.0, 80.0), 1),
    );
    sim.dispatch_pointer(
        &mut dom,
        table,
        "pointerup",
        SimPointer::up(Point::new(10.0, 80.0), 1),
    );

    // Settle overlay is mounted inside `<tfoot><tr><td>` until `transitionend` completes.
    for el in sim.live_elements() {
        if sim.style_prop(el, "z-index") == Some("9999") {
            sim.dispatch_transition_end(&mut dom, el, "transform");
        }
    }

    let items = ITEMS.with_borrow(|s| s.unwrap());
    assert_eq!(
        dom.in_runtime(|| items.read().clone()),
        vec!["R2", "R1", "R3"]
    );
    sim.assert_clean_at_rest(false);
}

#[test]
fn deterministic_multi_step_sortable_fuzz_sequences_never_leak_styles_or_violate_html5() {
    const G_TOP: SortableGroupId = SortableGroupId::new(8201);
    const G_BOT: SortableGroupId = SortableGroupId::new(8202);

    #[derive(Clone)]
    struct FuzzHandles {
        board: Signal<HashMap<SortableGroupId, Vec<u32>>>,
        live: Signal<bool>,
        selection: Selection<u32>,
    }

    thread_local! {
        static HANDLES: RefCell<Option<FuzzHandles>> = const { RefCell::new(None) };
    }

    fn app() -> Element {
        let mut board =
            use_signal(|| HashMap::from([(G_TOP, vec![1u32, 2, 3]), (G_BOT, vec![4u32, 5, 6])]));
        let live = use_signal(|| true);
        let selection = use_selection::<u32>();
        HANDLES.with_borrow_mut(|s| {
            *s = Some(FuzzHandles {
                board,
                live,
                selection,
            });
        });

        rsx! {
            SortableProvider::<u32> {
                live_region: true,
                DragSimProbe::<SortablePayload<u32>> {}
                table {
                    SortableGroup::<u32> {
                        id: G_TOP,
                        label: "top-group",
                        as_tag: ElementTag::Tbody,
                        live_preview: live(),
                        selection,
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            let _ = apply_multi_group_reorder(&mut board.write(), &ev);
                        },
                        for (ix, item) in board.read()[&G_TOP].iter().copied().enumerate() {
                            SortableItem::<u32> {
                                key: "item-{item}",
                                id: item,
                                position: ix,
                                label: format!("item-{item}"),
                                as_tag: ElementTag::Tr,
                                td { "Row {item}" }
                            }
                        }
                    }
                    SortableGroup::<u32> {
                        id: G_BOT,
                        label: "bot-group",
                        as_tag: ElementTag::Tbody,
                        live_preview: live(),
                        selection,
                        on_reorder: move |ev: ReorderEvent<u32>| {
                            let _ = apply_multi_group_reorder(&mut board.write(), &ev);
                        },
                        for (ix, item) in board.read()[&G_BOT].iter().copied().enumerate() {
                            SortableItem::<u32> {
                                key: "item-{item}",
                                id: item,
                                position: ix,
                                label: format!("item-{item}"),
                                as_tag: ElementTag::Tr,
                                td { "Row {item}" }
                            }
                        }
                    }
                }
                SortableOverlay::<u32> {
                    match_source: true,
                    settle: SettleConfig::new(Duration::from_millis(120)),
                    id: "fuzz-overlay",
                    render: move |p: SortablePayload<u32>| rsx! { span { "g-{p.item}" } },
                }
            }
        }
    }

    struct Rng(u64);
    impl Rng {
        fn next_usize(&mut self, upper: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 as usize) % upper
        }
    }

    let mut dom = VirtualDom::new(app);
    let mut sim = DomSimulator::default();
    sim.rebuild(&mut dom);
    sim.assert_clean_at_rest(false);

    let mut h = HANDLES.with_borrow(|s| s.clone().unwrap());
    let mut rng = Rng(0xD10C_55DD_2026_0004);

    for _round in 0..120 {
        // Place current rects for both groups and their items.
        let snapshot = dom.in_runtime(|| h.board.read().clone());
        let dsim = drag_sim::<SortablePayload<u32>>();
        let top_zone = dsim.place_by_label(&dom, "top-group", Rect::new(0.0, 0.0, 240.0, 300.0));
        for (i, id) in snapshot[&G_TOP].iter().copied().enumerate() {
            dsim.place_by_label(
                &dom,
                &format!("item-{id}"),
                Rect::new(0.0, (i as f64) * 44.0, 240.0, 40.0),
            );
        }
        let bot_zone = dsim.place_by_label(&dom, "bot-group", Rect::new(0.0, 320.0, 240.0, 300.0));
        for (i, id) in snapshot[&G_BOT].iter().copied().enumerate() {
            dsim.place_by_label(
                &dom,
                &format!("item-{id}"),
                Rect::new(0.0, 320.0 + (i as f64) * 44.0, 240.0, 40.0),
            );
        }

        let (group_id, from_zone) = if rng.next_usize(2) == 0 && !snapshot[&G_TOP].is_empty() {
            (G_TOP, top_zone)
        } else if !snapshot[&G_BOT].is_empty() {
            (G_BOT, bot_zone)
        } else {
            (G_TOP, top_zone)
        };
        let group_items = &snapshot[&group_id];
        let pos = rng.next_usize(group_items.len());
        let active_item = group_items[pos];

        let batch = if rng.next_usize(3) == 0 && group_items.len() >= 2 {
            let peer = group_items[(pos + 1) % group_items.len()];
            dom.in_runtime(|| {
                h.selection.select_only(active_item);
                h.selection.toggle(peer);
            });
            vec![active_item, peer]
        } else {
            dom.in_runtime(|| h.selection.clear());
            Vec::new()
        };
        sim.flush(&mut dom);

        let mut dsim = drag_sim::<SortablePayload<u32>>();
        let payload = if batch.is_empty() {
            SortablePayload::new(group_id, active_item, pos)
        } else {
            SortablePayload::new(group_id, active_item, pos).with_selected(batch)
        };
        dsim.pick_up_from(&dom, payload, Some(from_zone));
        sim.flush(&mut dom);

        let steps = 1 + rng.next_usize(4);
        for _ in 0..steps {
            if rng.next_usize(4) == 0 {
                let next_live = rng.next_usize(2) == 0;
                dom.in_runtime(|| h.live.set(next_live));
            }
            let y = match rng.next_usize(8) {
                0..=5 => (rng.next_usize(6) as f64) * 60.0 + 10.0,
                6 => 320.0 + (rng.next_usize(5) as f64) * 44.0 + 30.0,
                _ => 9000.0, // Outside all zones (cancel path).
            };
            dsim.move_to(&dom, Point::new(60.0, y));
            sim.flush(&mut dom);
        }

        let landed = dsim.release(&dom).is_some();
        sim.flush(&mut dom);
        if landed {
            if let Some(overlay) = sim
                .live_elements()
                .into_iter()
                .find(|&k| sim.attr(k, "id") == Some("fuzz-overlay"))
            {
                sim.dispatch_transition_end(&mut dom, overlay, "transform");
            }
        }
        sim.assert_clean_at_rest(false);

        // Total item conservation across both groups.
        let mut all: Vec<u32> = dom.in_runtime(|| {
            let b = h.board.read();
            b[&G_TOP].iter().chain(b[&G_BOT].iter()).copied().collect()
        });
        all.sort_unstable();
        assert_eq!(
            all,
            vec![1, 2, 3, 4, 5, 6],
            "items lost or duplicated in fuzz round"
        );
    }
}
