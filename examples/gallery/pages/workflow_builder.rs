//! Workflow builder: node-graph canvas combining CanvasDropZone, CanvasViewport,
//! SnapGrid, smooth GPU-translated mid-drag nodes, live SVG bezier edges, and
//! palette-to-canvas node creation.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn WorkflowBuilderPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Workflow",
            primitive: "CanvasDropZone · CanvasViewport",
            summary: "Draggable node-graph editor built on CanvasDropZone with live SVG bezier wires, zoom controls, grid snapping, and palette drops.",
        }
        DemoFrame {
            flush: true,
            code: SNIPPET,
            hint: "Drag nodes smoothly across the canvas (snaps to 16px on drop), click a node to edit, or open Nodes to add steps",
            WorkflowBuilderDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Workflow Canvas Primitives",
                rows: vec![
                    ("CanvasDropZone<T>", "viewport, snap, bounds, on_drop", "Reports zoom-corrected, grid-snapped world coordinates for both moved and newly dropped nodes."),
                    ("CanvasViewport", "pan, zoom", "Maps client pointer and grab offset into world coordinates so dragging stays accurate at any zoom."),
                    ("CanvasKeyboardPlacement", "Center | Origin | Fixed(Point)", "Controls where keyboard drops land on the canvas."),
                    ("canvas_world_position", "fn(pointer, grab, viewport, snap, bounds)", "Drives 60fps live node positions and SVG bezier connector curves mid-drag."),
                    ("DragOverlay<T>", "component", "Renders a lifted node preview when dragging new step templates from the sidebar palette."),
                    ("use_dnd_model", "fn(|| M) -> M", "Allocates a copyable Signal/Store model inside a process-lived DndScope and provides it in context."),
                    ("DndScope", "DndScope::new().with(|| ...)", "Explicit lifetime owner for Dioxus signals and stores shared outside a single component or window scope."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"#[derive(Clone, PartialEq)]
enum WorkflowDrag {
    MoveNode(u32),
    NewNode(NodeKind),
}

// Allocate shared model signals once at the app root inside a process-lived DndScope.
fn App() -> Element {
    let _ = use_dnd_model(|| WorkflowState {
        nodes: Signal::new(initial_nodes()),
        edges: Signal::new(initial_edges()),
        selected: Signal::new(Some(2)),
        next_id: Signal::new(5),
        name: Signal::new("Customer Triage".into()),
    });
    rsx! { WorkflowCanvas {} }
}

// Consume anywhere without remount churn; snap cleanly to 16px on drop.
let mut state = use_context::<WorkflowState>();
CanvasDropZone::<WorkflowDrag> {
    viewport,
    snap: snap_on().then(|| SnapGrid::new(16.0)),
    bounds: Bounds::new(512.0, 320.0),
    on_drop: move |d: CanvasDrop<WorkflowDrag>| match d.payload {
        WorkflowDrag::MoveNode(id) => state.move_node(id, d.position),
        WorkflowDrag::NewNode(kind) => { state.spawn_node(kind, d.position); }
    },
    WorkflowCanvasPlane { state, viewport, running }
}"#;

const CANVAS_ZONE: ZoneId = ZoneId::new(7900);
const NODE_W: f64 = 132.0;
const NODE_H: f64 = 96.0;
const GRID_STEP: f64 = 16.0;
const WORLD_BOUNDS: Bounds = Bounds {
    width: 512.0,
    height: 320.0,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    Trigger,
    Gateway,
    Branch,
    Database,
    Slack,
    Email,
}

impl NodeKind {
    const ALL: [Self; 6] = [
        Self::Trigger,
        Self::Gateway,
        Self::Branch,
        Self::Database,
        Self::Slack,
        Self::Email,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Trigger => "trigger",
            Self::Gateway => "gateway",
            Self::Branch => "branch",
            Self::Database => "database",
            Self::Slack => "slack",
            Self::Email => "email",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::Trigger => "Trigger",
            Self::Gateway => "AI Gateway",
            Self::Branch => "Condition",
            Self::Database => "Database",
            Self::Slack => "Slack",
            Self::Email => "Email",
        }
    }

    fn default_title(self) -> &'static str {
        match self {
            Self::Trigger => "Webhook",
            Self::Gateway => "Sentiment",
            Self::Branch => "Route",
            Self::Database => "Create Ticket",
            Self::Slack => "Send Kudos",
            Self::Email => "Send Reply",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InspectorTab {
    Properties,
    Nodes,
    Json,
}

impl InspectorTab {
    const ALL: [Self; 3] = [Self::Properties, Self::Nodes, Self::Json];

    fn label(self) -> &'static str {
        match self {
            Self::Properties => "Properties",
            Self::Nodes => "Nodes",
            Self::Json => "JSON",
        }
    }
}

#[derive(Clone, PartialEq)]
struct FlowNode {
    id: u32,
    title: String,
    kind: NodeKind,
    x: f64,
    y: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FlowEdge {
    from: u32,
    to: u32,
}

#[derive(Clone, PartialEq)]
enum WorkflowDrag {
    MoveNode(u32),
    NewNode(NodeKind),
}

#[derive(Clone, PartialEq)]
struct ConnectedStep {
    edge: FlowEdge,
    peer: FlowNode,
}

struct NodeConnections {
    incoming: Vec<ConnectedStep>,
    outgoing: Vec<ConnectedStep>,
}

/// Copyable workflow graph state handle keeping mutations cohesive and reusable.
#[derive(Clone, Copy, PartialEq)]
struct WorkflowState {
    nodes: Signal<Vec<FlowNode>>,
    edges: Signal<Vec<FlowEdge>>,
    selected: Signal<Option<u32>>,
    next_id: Signal<u32>,
    name: Signal<String>,
}

/// Provide the process-lived workflow graph model once at the gallery root so
/// edits survive route changes and `Preview <-> Code` tab switches without
/// allocating new `DndScope` owners on component remount.
pub fn use_workflow_model() {
    let _ = use_dnd_model(|| WorkflowState {
        nodes: Signal::new(initial_nodes()),
        edges: Signal::new(initial_edges()),
        selected: Signal::new(Some(2u32)),
        next_id: Signal::new(5u32),
        name: Signal::new("Customer Triage".to_string()),
    });
}

impl WorkflowState {
    fn reset(&mut self) {
        self.nodes.set(initial_nodes());
        self.edges.set(initial_edges());
        self.selected.set(Some(2));
    }

    fn move_node(&mut self, id: u32, pos: Point) {
        if let Some(n) = self.nodes.write().iter_mut().find(|n| n.id == id) {
            n.x = pos.x;
            n.y = pos.y;
        }
    }

    fn spawn_node(&mut self, kind: NodeKind, pos: Point) -> u32 {
        let id = (self.next_id)();
        self.next_id += 1;
        let prev = (self.selected)();
        self.nodes.write().push(FlowNode {
            id,
            title: kind.default_title().into(),
            kind,
            x: pos.x,
            y: pos.y,
        });
        if let Some(prev_id) = prev {
            if self.nodes.read().iter().any(|n| n.id == prev_id) {
                self.edges.write().push(FlowEdge {
                    from: prev_id,
                    to: id,
                });
            }
        }
        self.selected.set(Some(id));
        id
    }

    fn spawn_beside_selected(&mut self, kind: NodeKind) {
        let anchor = (self.selected)()
            .and_then(|sel_id| {
                self.nodes
                    .read()
                    .iter()
                    .find(|n| n.id == sel_id)
                    .map(|n| Point::new(n.x + 176.0, n.y + 48.0))
            })
            .unwrap_or_else(|| Point::new(160.0, 160.0));
        let snapped = SnapGrid::new(GRID_STEP).snap(WORLD_BOUNDS.clamp(anchor));
        self.spawn_node(kind, snapped);
    }

    fn delete_node(&mut self, id: u32) {
        self.nodes.write().retain(|n| n.id != id);
        self.edges.write().retain(|e| e.from != id && e.to != id);
        if (self.selected)() == Some(id) {
            self.selected.set(None);
        }
    }

    fn rename_node(&mut self, id: u32, title: String) {
        if let Some(n) = self.nodes.write().iter_mut().find(|n| n.id == id) {
            n.title = title;
        }
    }

    fn set_node_kind(&mut self, id: u32, kind: NodeKind) {
        if let Some(n) = self.nodes.write().iter_mut().find(|n| n.id == id) {
            n.kind = kind;
        }
    }

    fn disconnect(&mut self, edge: FlowEdge) {
        self.edges.write().retain(|e| *e != edge);
    }

    fn selected_node(&self) -> Option<FlowNode> {
        let id = (self.selected)()?;
        self.nodes.read().iter().find(|n| n.id == id).cloned()
    }

    fn connections_of(self, id: u32) -> NodeConnections {
        let ns = self.nodes.read();
        let es = self.edges.read();
        let mut incoming = Vec::new();
        let mut outgoing = Vec::new();
        for &edge in es.iter() {
            if edge.to == id {
                if let Some(peer) = ns.iter().find(|n| n.id == edge.from) {
                    incoming.push(ConnectedStep {
                        edge,
                        peer: peer.clone(),
                    });
                }
            } else if edge.from == id {
                if let Some(peer) = ns.iter().find(|n| n.id == edge.to) {
                    outgoing.push(ConnectedStep {
                        edge,
                        peer: peer.clone(),
                    });
                }
            }
        }
        NodeConnections { incoming, outgoing }
    }

    fn to_json(self) -> String {
        let ns = self.nodes.read();
        let es = self.edges.read();
        let mut out = String::from("{\n  \"nodes\": [\n");
        for (i, n) in ns.iter().enumerate() {
            let comma = if i + 1 < ns.len() { "," } else { "" };
            out.push_str(&format!(
                "    {{ \"id\": {}, \"label\": \"{}\", \"x\": {:.0}, \"y\": {:.0} }}{}\n",
                n.id,
                escape_json(&n.title),
                n.x,
                n.y,
                comma
            ));
        }
        out.push_str("  ],\n  \"edges\": [\n");
        for (i, e) in es.iter().enumerate() {
            let comma = if i + 1 < es.len() { "," } else { "" };
            out.push_str(&format!(
                "    {{ \"from\": {}, \"to\": {} }}{}\n",
                e.from, e.to, comma
            ));
        }
        out.push_str("  ]\n}");
        out
    }
}

fn initial_nodes() -> Vec<FlowNode> {
    vec![
        FlowNode {
            id: 1,
            title: "Webhook".into(),
            kind: NodeKind::Trigger,
            x: 48.0,
            y: 160.0,
        },
        FlowNode {
            id: 2,
            title: "Sentiment".into(),
            kind: NodeKind::Gateway,
            x: 256.0,
            y: 160.0,
        },
        FlowNode {
            id: 3,
            title: "Send Kudos".into(),
            kind: NodeKind::Slack,
            x: 464.0,
            y: 80.0,
        },
        FlowNode {
            id: 4,
            title: "Create Ticket".into(),
            kind: NodeKind::Database,
            x: 464.0,
            y: 240.0,
        },
    ]
}

fn initial_edges() -> Vec<FlowEdge> {
    vec![
        FlowEdge { from: 1, to: 2 },
        FlowEdge { from: 2, to: 3 },
        FlowEdge { from: 2, to: 4 },
    ]
}

fn bezier_path(from: Point, to: Point) -> String {
    let sx = from.x + NODE_W;
    let sy = from.y + NODE_H * 0.5;
    let tx = to.x;
    let ty = to.y + NODE_H * 0.5;
    let dx = tx - sx;
    let bend = if dx >= 0.0 {
        (dx * 0.5).clamp(32.0, 120.0)
    } else {
        (dx.abs() * 0.35 + 48.0).clamp(56.0, 136.0)
    };
    format!(
        "M {sx:.1} {sy:.1} C {:.1} {sy:.1}, {:.1} {ty:.1}, {tx:.1} {ty:.1}",
        sx + bend,
        tx - bend
    )
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[component]
fn NodeGlyph(kind: NodeKind, #[props(default)] small: bool) -> Element {
    let size = if small {
        "h-3.5 w-3.5"
    } else {
        "h-[19px] w-[19px]"
    };
    rsx! {
        svg {
            class: "{size} shrink-0 text-zinc-800 dark:text-zinc-200",
            "viewBox": "0 0 18 18",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.5",
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            "aria-hidden": "true",
            match kind {
                NodeKind::Trigger => rsx! {
                    path { d: "M3.804,13.278l3.721-6.444c-.91-.515-1.524-1.492-1.524-2.613,0-1.657,1.343-3,3-3s3,1.343,3,3c0,.08-.003,.159-.009,.237" }
                    path { d: "M14.246,13.25H6.805c.009,1.046-.53,2.065-1.5,2.626-1.435,.828-3.27,.337-4.098-1.098s-.337-3.27,1.098-4.098c.069-.04,.139-.077,.21-.11" }
                    path { d: "M9,4.222l3.72,6.444c.901-.531,2.054-.574,3.025-.014,1.435,.828,1.927,2.663,1.098,4.098s-2.663,1.927-4.098,1.098c-.069-.04-.136-.082-.2-.126" }
                    circle { cx: "3.804", cy: "13.278", r: "1.25", fill: "currentColor", stroke: "none" }
                    circle { cx: "9", cy: "4.222", r: "1.25", fill: "currentColor", stroke: "none" }
                    circle { cx: "14.248", cy: "13.252", r: "1.25", fill: "currentColor", stroke: "none" }
                },
                NodeKind::Gateway => rsx! {
                    path {
                        d: "M4.75 10.25L5.35 12.65L7.75 13.25L5.35 13.85L4.75 16.25L4.15 13.85L1.75 13.25L4.15 12.65L4.75 10.25Z",
                        fill: "currentColor",
                    }
                    path { d: "M11.25 1.75L12.667 5.33301L16.25 6.75L12.667 8.16699L11.25 11.75L9.833 8.16699L6.25 6.75L9.833 5.33301L11.25 1.75Z" }
                },
                NodeKind::Branch => rsx! {
                    line { x1: "4.75", y1: "5.75", x2: "4.75", y2: "12.25" }
                    path { d: "M13.25,5.75v1c0,1.105-.895,2-2,2H6.75c-1.105,0-2,.895-2,2" }
                    circle { cx: "4.75", cy: "3.75", r: "2" }
                    circle { cx: "13.25", cy: "3.75", r: "2" }
                    circle { cx: "4.75", cy: "14.25", r: "2" }
                },
                NodeKind::Database => rsx! {
                    ellipse { cx: "9", cy: "4.25", rx: "6.25", ry: "2.25" }
                    path { d: "M2.75,4.25V13.75c0,1.243,2.798,2.25,6.25,2.25s6.25-1.007,6.25-2.25V4.25" }
                    path { d: "M2.75,9c0,1.243,2.798,2.25,6.25,2.25s6.25-1.007,6.25-2.25" }
                },
                NodeKind::Slack => rsx! {
                    line { x1: "3.75", y1: "6.25", x2: "15.25", y2: "6.25" }
                    line { x1: "2.75", y1: "11.75", x2: "14.25", y2: "11.75" }
                    line { x1: "7.633", y1: "2.75", x2: "5.289", y2: "15.25" }
                    line { x1: "12.711", y1: "2.75", x2: "10.367", y2: "15.25" }
                },
                NodeKind::Email => rsx! {
                    path { d: "M1.75,5.75l6.767,3.733c.301,.166,.665,.166,.966,0l6.767-3.733" }
                    rect { x: "1.75", y: "3.25", width: "14.5", height: "11.5", rx: "2", ry: "2" }
                },
            }
        }
    }
}

#[component]
fn WorkflowBuilderDemo() -> Element {
    let mut state = use_context::<WorkflowState>();
    let mut zoom = use_signal(|| 1.0_f64);
    let mut fit_zoom = use_signal(|| 1.0_f64);
    let snap_on = use_signal(|| true);
    let mut panel_tab = use_signal(|| InspectorTab::Properties);
    let mut running = use_signal(|| false);

    let viewport = CanvasViewport::new(Point::default(), zoom());
    let snap = snap_on().then(|| SnapGrid::new(GRID_STEP));
    let active_tab = panel_tab();
    let node_count = state.nodes.read().len();
    let edge_count = state.edges.read().len();

    rsx! {
        DndProvider::<WorkflowDrag> {
            LiveRegion::<WorkflowDrag> {}
            div { class: "grid grid-cols-1 bg-white lg:grid-cols-[minmax(0,1fr)_240px] dark:bg-[#09090B]",
                div { class: "flex flex-col border-b border-zinc-200/75 lg:border-b-0 lg:border-r dark:border-zinc-800/75",
                    WorkflowToolbar {
                        name: state.name,
                        snap_on,
                        running,
                        on_reset: move |_| {
                            state.reset();
                            zoom.set(fit_zoom());
                            running.set(false);
                        },
                    }

                    div {
                        class: "relative h-[416px] overflow-hidden",
                        onmounted: move |evt| {
                            let data = evt.data();
                            spawn(async move {
                                if let Ok(r) = data.get_client_rect().await {
                                    let w = Rect::from(r).width;
                                    if w > 0.0 {
                                        let next_fit = ((w - 16.0) / 620.0).clamp(0.45, 1.0);
                                        fit_zoom.set(next_fit);
                                        zoom.set(next_fit);
                                    }
                                }
                            });
                        },
                        CanvasDropZone::<WorkflowDrag> {
                            id: CANVAS_ZONE,
                            label: "Workflow canvas",
                            bounds: WORLD_BOUNDS,
                            snap,
                            viewport,
                            on_drop: move |d: CanvasDrop<WorkflowDrag>| match d.payload {
                                WorkflowDrag::MoveNode(id) => state.move_node(id, d.position),
                                WorkflowDrag::NewNode(kind) => {
                                    state.spawn_node(kind, d.position);
                                    panel_tab.set(InspectorTab::Properties);
                                }
                            },
                            class: "dnd-workflow-grid relative h-full w-full transition-colors data-over:bg-zinc-100/50 dark:data-over:bg-zinc-900/25",
                            div {
                                onclick: move |_| state.selected.set(None),
                                style: format!(
                                    "position: absolute; inset: 0; transform: scale({}); transform-origin: 0 0;",
                                    viewport.zoom
                                ),
                                WorkflowCanvasPlane {
                                    state,
                                    viewport,
                                    running: running(),
                                }
                            }
                        }
                        WorkflowZoomDock { zoom, fit_zoom }
                        div { class: "pointer-events-none absolute bottom-3 right-3.5 z-10 font-mono text-[10.5px] tabular-nums text-zinc-400/80 dark:text-zinc-600",
                            {format!("{}%", (zoom() * 100.0).round() as i32)}
                        }
                    }
                }

                aside { class: "flex flex-col bg-white dark:bg-[#0C0C0F]",
                    div { class: "flex h-11 items-center border-b border-zinc-200/75 px-3 dark:border-zinc-800/75",
                        div { role: "tablist", aria_label: "Inspector panel", class: SEG_TRACK_FILL,
                            for tab in InspectorTab::ALL {
                                button {
                                    key: "{tab.label()}",
                                    r#type: "button",
                                    role: "tab",
                                    aria_selected: if active_tab == tab { "true" } else { "false" },
                                    onclick: move |_| panel_tab.set(tab),
                                    class: seg_tab_fill(active_tab == tab),
                                    "{tab.label()}"
                                }
                            }
                        }
                    }

                    div { class: "h-[376px] overflow-y-auto p-4",
                        match active_tab {
                            InspectorTab::Properties => rsx! { WorkflowPropertiesPanel { state } },
                            InspectorTab::Nodes => rsx! { WorkflowPalettePanel { state } },
                            InspectorTab::Json => rsx! { WorkflowJsonPanel { state } },
                        }
                    }

                    div { class: "flex h-10 items-center justify-between border-t border-zinc-200/75 px-4 text-[11px] text-zinc-400 dark:border-zinc-800/75 dark:text-zinc-500",
                        span { class: "font-mono tabular-nums",
                            "{node_count} nodes · {edge_count} edges"
                        }
                        if let Some(sel_id) = (state.selected)() {
                            if node_count > 1 {
                                button {
                                    r#type: "button",
                                    onclick: move |_| state.delete_node(sel_id),
                                    class: "rounded px-1.5 py-0.5 font-medium text-zinc-500 transition hover:bg-zinc-100 hover:text-rose-600 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-rose-400",
                                    "Delete"
                                }
                            }
                        }
                    }
                }
            }

            DragOverlay::<WorkflowDrag> {
                class: "pointer-events-none",
                render: move |drag: WorkflowDrag| match drag {
                    WorkflowDrag::NewNode(kind) => rsx! {
                        div {
                            style: "width: {NODE_W}px; height: {NODE_H}px;",
                            class: "flex flex-col items-center justify-center rounded-xl border border-zinc-900 bg-white px-3 text-center shadow-[0_16px_36px_-8px_rgba(9,9,11,0.22)] dark:border-zinc-200 dark:bg-[#151519] dark:shadow-[0_18px_40px_-8px_rgba(0,0,0,0.9)]",
                            NodeGlyph { kind }
                            div { class: "mt-2.5 text-[12px] font-semibold tracking-[-0.01em] text-zinc-900 dark:text-zinc-100",
                                "{kind.default_title()}"
                            }
                            div { class: "mt-0.5 text-[10.5px] text-zinc-400 dark:text-zinc-500",
                                "{kind.subtitle()}"
                            }
                        }
                    },
                    WorkflowDrag::MoveNode(_) => rsx! {},
                },
            }
        }
    }
}

#[component]
fn WorkflowToolbar(
    name: Signal<String>,
    mut snap_on: Signal<bool>,
    mut running: Signal<bool>,
    on_reset: EventHandler<()>,
) -> Element {
    let snap_active = snap_on();
    let is_running = running();
    rsx! {
        div { class: "flex h-11 items-center justify-between gap-2 border-b border-zinc-200/75 bg-white px-3.5 dark:border-zinc-800/75 dark:bg-[#0C0C0F]",
            div { class: "flex min-w-0 items-center gap-2",
                svg {
                    class: "h-4 w-4 shrink-0 text-zinc-400 dark:text-zinc-500",
                    "viewBox": "0 0 18 18",
                    fill: "none",
                    stroke: "currentColor",
                    "stroke-width": "1.5",
                    "stroke-linecap": "round",
                    "stroke-linejoin": "round",
                    "aria-hidden": "true",
                    path { d: "m8.25,4.75c1.1046,0,2,.8954,2,2v4.5c0,1.1046.8954,2,2,2h3.75" }
                    circle { cx: "3.75", cy: "4.75", r: "2" }
                    polyline { points: "13.5 10.5 16.25 13.25 13.5 16" }
                }
                span { class: "truncate text-[12.5px] font-medium text-zinc-900 dark:text-zinc-100",
                    "{name}"
                }
            }

            div { class: "flex shrink-0 items-center gap-1.5",
                button {
                    r#type: "button",
                    aria_label: "Toggle 16px snap grid",
                    aria_pressed: if snap_active { "true" } else { "false" },
                    title: if snap_active { "Snap to 16px grid on drop: On" } else { "Snap to 16px grid on drop: Off" },
                    onclick: move |_| snap_on.toggle(),
                    class: if snap_active {
                        "grid h-7 w-7 place-items-center rounded-md border border-zinc-200/90 bg-zinc-100 text-zinc-900 transition dark:border-zinc-700/80 dark:bg-zinc-800 dark:text-zinc-100"
                    } else {
                        "grid h-7 w-7 place-items-center rounded-md border border-zinc-200/80 bg-transparent text-zinc-400 transition hover:border-transparent hover:bg-zinc-100 hover:text-zinc-900 dark:border-zinc-800 dark:text-zinc-500 dark:hover:border-transparent dark:hover:bg-zinc-800/85 dark:hover:text-zinc-200"
                    },
                    svg {
                        class: "h-3.5 w-3.5",
                        "viewBox": "0 0 18 18",
                        fill: "none",
                        stroke: "currentColor",
                        "stroke-width": "1.5",
                        "stroke-linecap": "round",
                        "stroke-linejoin": "round",
                        "aria-hidden": "true",
                        rect { x: "2.75", y: "2.75", width: "4.5", height: "4.5", rx: "1", ry: "1" }
                        rect { x: "10.75", y: "2.75", width: "4.5", height: "4.5", rx: "1", ry: "1" }
                        rect { x: "2.75", y: "10.75", width: "4.5", height: "4.5", rx: "1", ry: "1" }
                        rect { x: "10.75", y: "10.75", width: "4.5", height: "4.5", rx: "1", ry: "1" }
                    }
                }

                button {
                    r#type: "button",
                    aria_label: "Reset workflow",
                    title: "Reset layout",
                    onclick: move |_| on_reset.call(()),
                    class: "grid h-7 w-7 place-items-center rounded-md border border-zinc-200/80 bg-transparent text-zinc-500 transition hover:border-transparent hover:bg-zinc-100 hover:text-zinc-950 dark:border-zinc-800 dark:text-zinc-400 dark:hover:border-transparent dark:hover:bg-zinc-800/85 dark:hover:text-zinc-100",
                    svg {
                        class: "h-3.5 w-3.5",
                        "viewBox": "0 0 18 18",
                        fill: "none",
                        stroke: "currentColor",
                        "stroke-width": "1.5",
                        "stroke-linecap": "round",
                        "stroke-linejoin": "round",
                        "aria-hidden": "true",
                        path { d: "M3,13.071c1.304,1.919,3.505,3.179,6,3.179,4.004,0,7.25-3.246,7.25-7.25S13.004,1.75,9,1.75c-3.031,0-5.627,1.86-6.71,4.5" }
                        polyline { points: "1.88 3.305 2.288 6.25 5.232 5.843" }
                    }
                }

                button {
                    r#type: "button",
                    aria_pressed: if is_running { "true" } else { "false" },
                    onclick: move |_| running.toggle(),
                    class: if is_running {
                        "inline-flex h-7 items-center gap-1.5 rounded-md border border-zinc-900 bg-zinc-900 px-2.5 text-[11.5px] font-medium text-white transition dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950"
                    } else {
                        "inline-flex h-7 items-center gap-1.5 rounded-md border border-zinc-200/90 bg-white px-2.5 text-[11.5px] font-medium text-zinc-700 transition hover:border-transparent hover:bg-zinc-100 hover:text-zinc-950 dark:border-zinc-800/90 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:border-transparent dark:hover:bg-zinc-800/85 dark:hover:text-zinc-50"
                    },
                    svg {
                        class: "h-3 w-3 shrink-0",
                        "viewBox": "0 0 18 18",
                        fill: "none",
                        stroke: "currentColor",
                        "stroke-width": "1.5",
                        "stroke-linecap": "round",
                        "stroke-linejoin": "round",
                        "aria-hidden": "true",
                        if is_running {
                            rect { x: "2.75", y: "2.75", width: "3.5", height: "12.5", rx: "1", ry: "1" }
                            rect { x: "11.75", y: "2.75", width: "3.5", height: "12.5", rx: "1", ry: "1" }
                        } else {
                            path { d: "M5.245,2.878l9.492,5.256c.685,.379,.685,1.353,0,1.732L5.245,15.122c-.669,.371-1.495-.108-1.495-.866V3.744c0-.758,.825-1.237,1.495-.866Z" }
                        }
                    }
                    if is_running { "Running" } else { "Run" }
                }
            }
        }
    }
}

#[component]
fn WorkflowZoomDock(mut zoom: Signal<f64>, fit_zoom: Signal<f64>) -> Element {
    const BTN: &str = "grid h-7 w-7 place-items-center text-zinc-500 transition hover:bg-zinc-100 hover:text-zinc-950 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-100";
    rsx! {
        div { class: "absolute bottom-3 left-3 z-20 flex flex-col overflow-hidden rounded-lg border border-zinc-200/90 bg-white/95 shadow-2xs backdrop-blur-sm divide-y divide-zinc-100 dark:border-zinc-800/90 dark:bg-[#111114]/95 dark:divide-zinc-800/80",
            button {
                r#type: "button",
                aria_label: "Zoom in",
                title: "Zoom in",
                onclick: move |_| zoom.set((zoom() + 0.1).min(1.3)),
                class: BTN,
                svg {
                    class: "h-3.5 w-3.5",
                    "viewBox": "0 0 18 18",
                    fill: "none",
                    stroke: "currentColor",
                    "stroke-width": "1.5",
                    "stroke-linecap": "round",
                    "stroke-linejoin": "round",
                    "aria-hidden": "true",
                    line { x1: "9", y1: "3.25", x2: "9", y2: "14.75" }
                    line { x1: "3.25", y1: "9", x2: "14.75", y2: "9" }
                }
            }
            button {
                r#type: "button",
                aria_label: "Zoom out",
                title: "Zoom out",
                onclick: move |_| zoom.set((zoom() - 0.1).max(0.45)),
                class: BTN,
                svg {
                    class: "h-3.5 w-3.5",
                    "viewBox": "0 0 18 18",
                    fill: "none",
                    stroke: "currentColor",
                    "stroke-width": "1.5",
                    "stroke-linecap": "round",
                    "stroke-linejoin": "round",
                    "aria-hidden": "true",
                    line { x1: "3.25", y1: "9", x2: "14.75", y2: "9" }
                }
            }
            button {
                r#type: "button",
                aria_label: "Fit zoom",
                title: "Fit graph to canvas",
                onclick: move |_| zoom.set(fit_zoom()),
                class: BTN,
                svg {
                    class: "h-3.5 w-3.5",
                    "viewBox": "0 0 18 18",
                    fill: "none",
                    stroke: "currentColor",
                    "stroke-width": "1.5",
                    "stroke-linecap": "round",
                    "stroke-linejoin": "round",
                    "aria-hidden": "true",
                    path { d: "M11.25,2.75h2c1.105,0,2,.895,2,2v2" }
                    path { d: "M6.75,15.25h-2c-1.105,0-2-.895-2-2v-2" }
                    path { d: "M2.75,6.75v-2c0-1.105,.895-2,2-2h2" }
                    path { d: "M15.25,11.25v2c0,1.105-.895,2-2,2h-2" }
                }
            }
        }
    }
}

#[component]
fn WorkflowCanvasPlane(state: WorkflowState, viewport: CanvasViewport, running: bool) -> Element {
    let current_nodes = state.nodes.read().clone();
    let current_edges = state.edges.read().clone();
    let sel = (state.selected)();

    rsx! {
        WorkflowEdgesLayer { state, viewport, running }

        for node in current_nodes {
            {
                let is_sel = sel == Some(node.id);
                let has_in = current_edges.iter().any(|e| e.to == node.id);
                let has_out = current_edges.iter().any(|e| e.from == node.id);
                rsx! {
                    WorkflowNodeCard {
                        key: "{node.id}",
                        state,
                        node,
                        viewport,
                        is_sel,
                        has_in,
                        has_out,
                        running,
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowEdgesLayer(state: WorkflowState, viewport: CanvasViewport, running: bool) -> Element {
    let dnd = use_dnd::<WorkflowDrag>();
    let registry = use_zone_registry::<WorkflowDrag>();

    // Track 1:1 mid-drag without grid stepping; CanvasDropZone snaps on drop.
    let active_drag: Option<(u32, Point)> = if dnd.dragging() && dnd.mode().is_pointer() {
        match dnd.payload() {
            Some(WorkflowDrag::MoveNode(id)) => registry.cached_rect(CANVAS_ZONE).map(|rect| {
                let pointer = client_to_canvas(dnd.pointer(), rect);
                let pos =
                    canvas_world_position(pointer, dnd.grab(), viewport, None, Some(WORLD_BOUNDS))
                        .position;
                (id, pos)
            }),
            _ => None,
        }
    } else {
        None
    };

    let nodes = state.nodes.read();
    let edges = state.edges.read();
    let sel = (state.selected)();

    let pos_of = |id: u32| -> Option<Point> {
        if let Some((drag_id, pos)) = active_drag {
            if drag_id == id {
                return Some(pos);
            }
        }
        nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| Point::new(n.x, n.y))
    };

    rsx! {
        svg {
            class: "pointer-events-none absolute inset-0 h-full w-full overflow-visible",
            "aria-hidden": "true",
            for edge in edges.iter().copied() {
                if let (Some(p1), Some(p2)) = (pos_of(edge.from), pos_of(edge.to)) {
                    {
                        let d = bezier_path(p1, p2);
                        let active_edge = running
                            || sel == Some(edge.from)
                            || sel == Some(edge.to);
                        let stroke_cls = if active_edge {
                            "stroke-zinc-800 dark:stroke-zinc-300"
                        } else {
                            "stroke-zinc-300 dark:stroke-zinc-700"
                        };
                        let flow_cls = if running { "dnd-edge-flow" } else { "" };
                        rsx! {
                            path {
                                key: "{edge.from}-{edge.to}",
                                d: "{d}",
                                fill: "none",
                                class: "transition-colors duration-150 {stroke_cls} {flow_cls}",
                                "stroke-width": if active_edge { "1.45" } else { "1.2" },
                                "stroke-dasharray": "4 4",
                                "stroke-linecap": "round",
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowNodeCard(
    mut state: WorkflowState,
    node: FlowNode,
    viewport: CanvasViewport,
    is_sel: bool,
    has_in: bool,
    has_out: bool,
    running: bool,
) -> Element {
    let dnd = use_dnd::<WorkflowDrag>();
    let registry = use_zone_registry::<WorkflowDrag>();

    // Subscribe to dnd.pointer() only for the single node currently being dragged.
    let dragged_pos: Option<Point> = if dnd.dragging() && dnd.mode().is_pointer() {
        match dnd.payload() {
            Some(WorkflowDrag::MoveNode(id)) if id == node.id => {
                registry.cached_rect(CANVAS_ZONE).map(|rect| {
                    let pointer = client_to_canvas(dnd.pointer(), rect);
                    canvas_world_position(pointer, dnd.grab(), viewport, None, Some(WORLD_BOUNDS))
                        .position
                })
            }
            _ => None,
        }
    } else {
        None
    };

    let p = dragged_pos.unwrap_or_else(|| Point::new(node.x, node.y));
    let will_change = if dragged_pos.is_some() {
        " will-change: transform;"
    } else {
        ""
    };
    let port_cls = if is_sel || running {
        "bg-zinc-800 dark:bg-zinc-200"
    } else {
        "bg-zinc-400 dark:bg-zinc-500"
    };
    let card_cls = if is_sel {
        "border-zinc-900 bg-white shadow-[0_6px_20px_-6px_rgba(9,9,11,0.14)] dark:border-zinc-200 dark:bg-[#151519] dark:shadow-[0_10px_28px_-8px_rgba(0,0,0,0.85)]"
    } else {
        "border-zinc-200/90 bg-white shadow-[0_1px_2px_rgba(9,9,11,0.04)] hover:border-zinc-300 dark:border-zinc-800/90 dark:bg-[#121215] dark:shadow-[0_1px_2px_rgba(0,0,0,0.5)] dark:hover:border-zinc-700"
    };
    let drag_activation = ActivationPolicy::surface(ActivationConstraint::Distance(2.0));

    rsx! {
        Draggable::<WorkflowDrag> {
            payload: WorkflowDrag::MoveNode(node.id),
            activation: drag_activation,
            touch: TouchSense::Immediate,
            label: node.title.clone(),
            style: format!(
                "position: absolute; left: 0; top: 0; width: {NODE_W}px; height: {NODE_H}px; transform: translate3d({:.1}px, {:.1}px, 0);{will_change}",
                p.x, p.y
            ),
            class: "group relative block cursor-grab select-none rounded-xl active:cursor-grabbing data-dragging:z-20",
            div {
                onpointerdown: move |_| state.selected.set(Some(node.id)),
                onclick: move |evt: MouseEvent| {
                    evt.stop_propagation();
                    state.selected.set(Some(node.id));
                },
                class: "relative flex h-full w-full flex-col items-center justify-center rounded-xl border px-3 text-center transition-colors group-data-dragging:border-zinc-900 group-data-dragging:shadow-[0_16px_36px_-8px_rgba(9,9,11,0.22)] dark:group-data-dragging:border-zinc-200 dark:group-data-dragging:shadow-[0_18px_40px_-8px_rgba(0,0,0,0.9)] {card_cls}",
                if has_in {
                    span { class: "pointer-events-none absolute -left-[3.5px] top-1/2 h-1.5 w-1.5 -translate-y-1/2 rounded-[1.5px] ring-2 ring-[#FAFAFA] transition-colors dark:ring-[#09090B] {port_cls}" }
                }
                if has_out {
                    span { class: "pointer-events-none absolute -right-[3.5px] top-1/2 h-1.5 w-1.5 -translate-y-1/2 rounded-[1.5px] ring-2 ring-[#FAFAFA] transition-colors dark:ring-[#09090B] {port_cls}" }
                }
                NodeGlyph { kind: node.kind }
                div { class: "mt-2.5 w-full truncate text-[12px] font-semibold tracking-[-0.01em] text-zinc-900 dark:text-zinc-100",
                    "{node.title}"
                }
                div { class: "mt-0.5 text-[10.5px] text-zinc-400 dark:text-zinc-500",
                    "{node.kind.subtitle()}"
                }
            }
        }
    }
}

#[component]
fn WorkflowPropertiesPanel(mut state: WorkflowState) -> Element {
    let mut kind_open = use_signal(|| false);
    use_effect(move || {
        let _ = (state.selected)();
        kind_open.set(false);
    });

    let Some(node) = state.selected_node() else {
        return rsx! {
            div { class: "space-y-4",
                div {
                    label {
                        r#for: "wf-name",
                        class: "mb-1.5 block text-[11px] font-medium text-zinc-500 dark:text-zinc-400",
                        "Workflow Name"
                    }
                    input {
                        id: "wf-name",
                        r#type: "text",
                        value: "{state.name}",
                        oninput: move |evt| state.name.set(evt.value()),
                        class: "h-8 w-full rounded-lg border border-zinc-200 bg-white px-2.5 text-[12px] text-zinc-900 transition focus:border-zinc-400 focus:outline-none dark:border-zinc-800 dark:bg-[#121215] dark:text-zinc-100 dark:focus:border-zinc-600",
                    }
                }
                div {
                    div { class: "mb-1.5 text-[11px] font-medium text-zinc-500 dark:text-zinc-400",
                        "Workflow ID"
                    }
                    div { class: "flex h-8 items-center rounded-lg border border-zinc-200/80 bg-zinc-50/70 px-2.5 font-mono text-[11px] text-zinc-500 dark:border-zinc-800 dark:bg-[#121215]/70 dark:text-zinc-400",
                        "wf_triage_01"
                    }
                }
                p { class: "text-[11.5px] leading-relaxed text-zinc-400 dark:text-zinc-500",
                    "Click any node on the canvas to edit its label or connections, or open Nodes to drag new steps onto the grid."
                }
            }
        };
    };

    let NodeConnections { incoming, outgoing } = state.connections_of(node.id);

    rsx! {
        div { class: "space-y-4",
            div { class: "flex items-center justify-between border-b border-zinc-100 pb-3 dark:border-zinc-800/75",
                div { class: "flex items-center gap-2",
                    NodeGlyph { kind: node.kind, small: true }
                    span { class: "text-[12px] font-medium text-zinc-900 dark:text-zinc-100",
                        "{node.kind.subtitle()}"
                    }
                }
                span { class: "font-mono text-[10.5px] tabular-nums text-zinc-400 dark:text-zinc-500",
                    {format!("{:.0}, {:.0}", node.x, node.y)}
                }
            }

            div {
                label {
                    r#for: "wf-node-label",
                    class: "mb-1.5 block text-[11px] font-medium text-zinc-500 dark:text-zinc-400",
                    "Label"
                }
                input {
                    id: "wf-node-label",
                    r#type: "text",
                    value: "{node.title}",
                    oninput: move |evt| state.rename_node(node.id, evt.value()),
                    class: "h-8 w-full rounded-lg border border-zinc-200 bg-white px-2.5 text-[12px] text-zinc-900 transition focus:border-zinc-400 focus:outline-none dark:border-zinc-800 dark:bg-[#121215] dark:text-zinc-100 dark:focus:border-zinc-600",
                }
            }

            div {
                label {
                    r#for: "wf-step-type",
                    class: "mb-1.5 block text-[11px] font-medium text-zinc-500 dark:text-zinc-400",
                    "Step type"
                }
                div {
                    class: "relative",
                    onkeydown: move |evt: KeyboardEvent| {
                        if evt.key() == Key::Named(NamedKey::Escape) {
                            kind_open.set(false);
                        }
                    },
                    button {
                        id: "wf-step-type",
                        r#type: "button",
                        aria_haspopup: "listbox",
                        aria_expanded: if kind_open() { "true" } else { "false" },
                        onclick: move |_| kind_open.toggle(),
                        class: "flex h-8 w-full items-center justify-between rounded-lg border border-zinc-200 bg-white px-2.5 text-[12px] text-zinc-900 transition hover:border-zinc-300 focus:border-zinc-400 focus:outline-none dark:border-zinc-800 dark:bg-[#121215] dark:text-zinc-100 dark:hover:border-zinc-700 dark:focus:border-zinc-600",
                        span { class: "truncate", "{node.kind.subtitle()}" }
                        svg {
                            class: "h-3.5 w-3.5 shrink-0 text-zinc-400 dark:text-zinc-500",
                            "viewBox": "0 0 18 18",
                            fill: "none",
                            stroke: "currentColor",
                            "stroke-width": "1.5",
                            "stroke-linecap": "round",
                            "stroke-linejoin": "round",
                            "aria-hidden": "true",
                            polyline { points: "15.25 6.5 9 12.75 2.75 6.5" }
                        }
                    }
                    if kind_open() {
                        div {
                            class: "fixed inset-0 z-20",
                            onclick: move |_| kind_open.set(false),
                        }
                        div {
                            role: "listbox",
                            class: "absolute inset-x-0 top-9 z-30 overflow-hidden rounded-lg border border-zinc-200 bg-white p-1 shadow-[0_10px_28px_-8px_rgba(9,9,11,0.16)] dark:border-zinc-800 dark:bg-[#141418] dark:shadow-[0_14px_32px_-8px_rgba(0,0,0,0.85)]",
                            for k in NodeKind::ALL {
                                button {
                                    key: "{k.key()}",
                                    r#type: "button",
                                    role: "option",
                                    aria_selected: if k == node.kind { "true" } else { "false" },
                                    onclick: move |_| {
                                        state.set_node_kind(node.id, k);
                                        kind_open.set(false);
                                    },
                                    class: if k == node.kind {
                                        "flex w-full items-center gap-2 rounded-md bg-zinc-100 px-2 py-1.5 text-left text-[12px] font-medium text-zinc-950 dark:bg-zinc-800 dark:text-zinc-50"
                                    } else {
                                        "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12px] text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-950 dark:text-zinc-400 dark:hover:bg-zinc-800/60 dark:hover:text-zinc-100"
                                    },
                                    NodeGlyph { kind: k, small: true }
                                    span { "{k.subtitle()}" }
                                }
                            }
                        }
                    }
                }
            }

            if incoming.is_empty() && outgoing.is_empty() {
                div { class: "border-t border-zinc-100 pt-3 dark:border-zinc-800/75",
                    p { class: "text-[11.5px] text-zinc-400 dark:text-zinc-500",
                        "No connected steps"
                    }
                }
            } else {
                div { class: "space-y-3 border-t border-zinc-100 pt-3 dark:border-zinc-800/75",
                    if !incoming.is_empty() {
                        ConnectionGroup { title: "Incoming", items: incoming, state }
                    }
                    if !outgoing.is_empty() {
                        ConnectionGroup { title: "Outgoing", items: outgoing, state }
                    }
                }
            }
        }
    }
}

#[component]
fn ConnectionGroup(
    title: &'static str,
    items: Vec<ConnectedStep>,
    mut state: WorkflowState,
) -> Element {
    rsx! {
        div {
            div { class: "mb-1.5 text-[10.5px] font-medium uppercase tracking-wider text-zinc-400 dark:text-zinc-500",
                "{title}"
            }
            div { class: "space-y-1",
                for step in items {
                    {
                        let edge = step.edge;
                        let peer = step.peer;
                        rsx! {
                            div {
                                key: "{edge.from}-{edge.to}",
                                class: "group flex items-center justify-between gap-2 rounded-lg border border-zinc-200/75 bg-zinc-50/60 px-2.5 py-1.5 transition hover:border-transparent hover:bg-zinc-100 dark:border-zinc-800/80 dark:bg-[#121215] dark:hover:border-transparent dark:hover:bg-zinc-800/80",
                                button {
                                    r#type: "button",
                                    onclick: move |_| state.selected.set(Some(peer.id)),
                                    class: "flex min-w-0 flex-1 items-center gap-2 text-left",
                                    NodeGlyph { kind: peer.kind, small: true }
                                    span { class: "truncate text-[12px] font-medium text-zinc-800 dark:text-zinc-200",
                                        "{peer.title}"
                                    }
                                }
                                button {
                                    r#type: "button",
                                    aria_label: format!("Disconnect {}", peer.title),
                                    title: "Remove connection",
                                    onclick: move |_| state.disconnect(edge),
                                    class: "grid h-5 w-5 shrink-0 place-items-center rounded text-zinc-400 opacity-60 transition hover:bg-zinc-200/70 hover:text-zinc-900 hover:opacity-100 dark:text-zinc-500 dark:hover:bg-zinc-800 dark:hover:text-zinc-100",
                                    svg {
                                        class: "h-3 w-3",
                                        "viewBox": "0 0 18 18",
                                        fill: "none",
                                        stroke: "currentColor",
                                        "stroke-width": "1.5",
                                        "stroke-linecap": "round",
                                        "stroke-linejoin": "round",
                                        "aria-hidden": "true",
                                        line { x1: "14", y1: "4", x2: "4", y2: "14" }
                                        line { x1: "4", y1: "4", x2: "14", y2: "14" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowPalettePanel(mut state: WorkflowState) -> Element {
    rsx! {
        div { class: "space-y-2",
            p { class: "pb-1 text-[11.5px] leading-snug text-zinc-400 dark:text-zinc-500",
                "Drag a step onto the canvas, or click + to attach to the selected node."
            }
            for kind in NodeKind::ALL {
                div {
                    key: "{kind.key()}",
                    class: "flex overflow-hidden rounded-lg border border-zinc-200/85 bg-white divide-x divide-zinc-100 transition hover:border-zinc-300 dark:border-zinc-800/90 dark:bg-[#121215] dark:divide-zinc-800/80 dark:hover:border-zinc-700",
                    Draggable::<WorkflowDrag> {
                        payload: WorkflowDrag::NewNode(kind),
                        label: kind.default_title(),
                        class: "flex min-w-0 flex-1 cursor-grab select-none items-center gap-2.5 px-2.5 py-2 text-left transition hover:bg-zinc-50/80 active:cursor-grabbing data-dragging:opacity-40 dark:hover:bg-zinc-800/40",
                        NodeGlyph { kind, small: true }
                        div { class: "min-w-0 flex-1 leading-tight",
                            div { class: "truncate text-[12px] font-medium text-zinc-900 dark:text-zinc-100",
                                "{kind.default_title()}"
                            }
                            div { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500",
                                "{kind.subtitle()}"
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        aria_label: format!("Add {} node", kind.default_title()),
                        title: "Add to canvas",
                        onclick: move |_| state.spawn_beside_selected(kind),
                        class: "grid w-8 shrink-0 place-items-center text-zinc-400 transition hover:bg-zinc-50 hover:text-zinc-900 dark:text-zinc-500 dark:hover:bg-zinc-800/70 dark:hover:text-zinc-100",
                        svg {
                            class: "h-3.5 w-3.5",
                            "viewBox": "0 0 18 18",
                            fill: "none",
                            stroke: "currentColor",
                            "stroke-width": "1.5",
                            "stroke-linecap": "round",
                            "stroke-linejoin": "round",
                            "aria-hidden": "true",
                            line { x1: "9", y1: "3.25", x2: "9", y2: "14.75" }
                            line { x1: "3.25", y1: "9", x2: "14.75", y2: "9" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowJsonPanel(state: WorkflowState) -> Element {
    let json = state.to_json();
    rsx! {
        pre { class: "overflow-x-auto rounded-lg border border-zinc-200/80 bg-zinc-50 p-3 font-mono text-[10.5px] leading-relaxed text-zinc-700 dark:border-zinc-800 dark:bg-[#111114] dark:text-zinc-300",
            "{json}"
        }
    }
}
