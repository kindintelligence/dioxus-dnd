//! Project files: hierarchical TreeNodeTarget with before/into/after bands and cycle guard.

use std::collections::HashSet;
use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn ProjectFilesPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Project files",
            primitive: "TreeNodeTarget · apply_tree_drop · would_create_cycle",
            summary: "Tree reparenting with top/middle/bottom DropIntent bands, spring-loaded folders, X-offset outdenting, and cycle prevention.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag onto a row edge to reorder, left along the bottom edge to outdent, or hover a collapsed folder to open it",
            FilesTreeDemo {}
        }
        ApiSection {
            PropsTable {
                title: "TreeNodeTarget<T>",
                rows: vec![
                    ("node", "NodeId, required", "Node identity returned in TreeDropEvent::target."),
                    ("row_height", "f64 = 28.0", "Fallback row height before DOM measurement."),
                    ("depth", "Option<usize>", "Current nesting depth paired with indent_width for X-offset outdenting."),
                    ("indent_width", "Option<f64>", "Indentation width per level in px for data-target-depth and target_depth."),
                    ("expand_after", "Option<Duration>", "Hover duration on DropIntent::Into before firing on_expand."),
                    ("on_expand", "Option<EventHandler<NodeId>>", "Fired once per Into hover after expand_after elapses."),
                    ("accepts", "Option<Callback<(T, DropIntent), bool>>", "Per-intent filter for cycle guards and leaf rules."),
                    ("on_drop", "EventHandler<TreeDropEvent<T>>", "Delivers payload, target NodeId, DropIntent, and target_depth."),
                    ("data-intent", "\"before\" | \"into\" | \"after\"", "Live hover band attribute for CSS indicators."),
                    ("data-target-depth", "\"<n>\"", "Projected nesting depth when depth and indent_width are set."),
                    ("apply_tree_drop", "fn(&mut Vec<N>, &TreeDropEvent<T>, ...) -> TreeDropOutcome", "Cycle-safe flat-tree reparenting, reordering, and outdenting."),
                    ("would_create_cycle", "fn(parent_of, dragged, target) -> bool", "Cycle-safe ancestor walk via Floyd detection."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"TreeNodeTarget::<u64> {
    node: NodeId(n.id),
    row_height: 28.0,
    depth: Some(depth),
    indent_width: Some(16.0),
    expand_after: Some(Duration::from_millis(500)),
    on_expand: move |id: NodeId| { collapsed.write().remove(&id.0); },
    accepts: move |(dragged, intent): (u64, DropIntent)| {
        if intent == DropIntent::Into && !n.folder { return false; }
        !would_create_cycle(parent_of, NodeId(dragged), NodeId(n.id))
    },
    on_drop: move |ev: TreeDropEvent<u64>| {
        apply_tree_drop(
            &mut nodes.write(), &ev,
            |&id| NodeId(id), |x| NodeId(x.id),
            |x| x.parent.map(NodeId),
            |x, p| x.parent = p.map(NodeId::as_u64),
        );
    },
    Draggable::<u64> { payload: n.id, TreeRow { node: n, depth } }
}"#;

#[derive(Clone, Copy, PartialEq)]
struct FsNode {
    id: u64,
    parent: Option<u64>,
    name: &'static str,
    folder: bool,
}

fn initial_nodes() -> Vec<FsNode> {
    vec![
        FsNode {
            id: 1,
            parent: None,
            name: "src",
            folder: true,
        },
        FsNode {
            id: 2,
            parent: Some(1),
            name: "components",
            folder: true,
        },
        FsNode {
            id: 3,
            parent: Some(2),
            name: "button.rs",
            folder: false,
        },
        FsNode {
            id: 4,
            parent: Some(2),
            name: "card.rs",
            folder: false,
        },
        FsNode {
            id: 5,
            parent: Some(1),
            name: "main.rs",
            folder: false,
        },
        FsNode {
            id: 6,
            parent: None,
            name: "assets",
            folder: true,
        },
        FsNode {
            id: 7,
            parent: Some(6),
            name: "logo.svg",
            folder: false,
        },
        FsNode {
            id: 8,
            parent: None,
            name: "README.md",
            folder: false,
        },
    ]
}

fn flatten_tree(
    nodes: &[FsNode],
    collapsed: &HashSet<u64>,
    parent: Option<u64>,
    depth: usize,
    out: &mut Vec<(usize, FsNode)>,
) {
    for n in nodes.iter().filter(|n| n.parent == parent) {
        out.push((depth, *n));
        if n.folder && !collapsed.contains(&n.id) {
            flatten_tree(nodes, collapsed, Some(n.id), depth + 1, out);
        }
    }
}

fn descendant_count(nodes: &[FsNode], folder_id: u64) -> usize {
    let mut count = 0;
    for n in nodes.iter().filter(|n| n.parent == Some(folder_id)) {
        count += 1;
        if n.folder {
            count += descendant_count(nodes, n.id);
        }
    }
    count
}

#[component]
fn TreeChevron(expanded: bool) -> Element {
    let rot = if expanded { "rotate-90" } else { "" };
    rsx! {
        svg {
            class: "h-2.5 w-2.5 shrink-0 text-zinc-400 transition-transform duration-150 dark:text-zinc-500 {rot}",
            "viewBox": "0 0 12 12",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.6",
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            "aria-hidden": "true",
            path { d: "M4.25 2.5 7.75 6l-3.5 3.5" }
        }
    }
}

#[component]
fn TreeFolderGlyph(open: bool) -> Element {
    rsx! {
        svg {
            class: "h-3.5 w-3.5 shrink-0 text-zinc-500 transition-colors group-hover/row:text-zinc-700 dark:text-zinc-400 dark:group-hover/row:text-zinc-200",
            "viewBox": "0 0 16 16",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.4",
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            "aria-hidden": "true",
            if open {
                path { d: "M1.75 4.25A1.25 1.25 0 0 1 3 3h2.4c.34 0 .66.14.9.38l.67.67c.23.23.55.37.88.37H13A1.25 1.25 0 0 1 14.25 5.67V6.5H3.6a1.25 1.25 0 0 0-1.2.9L1.75 9.6V4.25Z" }
                path { d: "M2.4 7.4a1.25 1.25 0 0 1 1.2-.9h10.25a.9.9 0 0 1 .87 1.15l-.95 3.45a1.5 1.5 0 0 1-1.45 1.15H3a1.25 1.25 0 0 1-1.2-1.6l.6-3.25Z" }
            } else {
                path { d: "M1.75 4.25A1.25 1.25 0 0 1 3 3h2.4c.34 0 .66.14.9.38l.67.67c.23.23.55.37.88.37H13A1.25 1.25 0 0 1 14.25 5.67v5.58A1.25 1.25 0 0 1 13 12.5H3a1.25 1.25 0 0 1-1.25-1.25v-7Z" }
            }
        }
    }
}

#[component]
fn TreeFileGlyph() -> Element {
    rsx! {
        svg {
            class: "h-3.5 w-3.5 shrink-0 text-zinc-400 transition-colors group-hover/row:text-zinc-600 dark:text-zinc-500 dark:group-hover/row:text-zinc-300",
            "viewBox": "0 0 16 16",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.35",
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            "aria-hidden": "true",
            path { d: "M4 2.25h4.75L12.5 6v7.75A1 1 0 0 1 11.5 14.75H4a1 1 0 0 1-1-1V3.25a1 1 0 0 1 1-1Z" }
            path { d: "M8.5 2.25V6h4" }
        }
    }
}

#[component]
fn FilesTreeDemo() -> Element {
    let mut nodes = use_signal(initial_nodes);
    let mut collapsed = use_signal(HashSet::<u64>::new);
    let mut msg = use_signal(String::new);

    let mut flat = Vec::new();
    {
        let ns = nodes.read();
        let col = collapsed.read();
        flatten_tree(&ns, &col, None, 0, &mut flat);
    }
    let is_modified = !msg.read().is_empty();

    rsx! {
        DndProvider::<u64> {
            LiveRegion::<u64> {}
            div { class: "mx-auto w-full max-w-[300px]",
                div { class: "overflow-hidden rounded-xl border border-zinc-200/80 bg-white shadow-[0_1px_2px_rgba(9,9,11,0.04)] dark:border-zinc-800/80 dark:bg-[#111113] dark:shadow-[0_12px_32px_-16px_rgba(0,0,0,0.75)]",
                    div { class: "flex h-9 items-center justify-between border-b border-zinc-100 px-3 dark:border-zinc-800/70",
                        div { class: "flex items-center gap-2 text-[12px] font-medium text-zinc-700 dark:text-zinc-300",
                            svg {
                                class: "h-3.5 w-3.5 text-zinc-400 dark:text-zinc-500",
                                "viewBox": "0 0 16 16",
                                fill: "none",
                                stroke: "currentColor",
                                "stroke-width": "1.4",
                                "stroke-linecap": "round",
                                "stroke-linejoin": "round",
                                "aria-hidden": "true",
                                rect { x: "2", y: "2.5", width: "12", height: "11", rx: "2" }
                                path { d: "M6 2.5v11" }
                            }
                            span { "dioxus-dnd" }
                        }
                        if is_modified {
                            button {
                                r#type: "button",
                                onclick: move |_| {
                                    nodes.set(initial_nodes());
                                    collapsed.write().clear();
                                    msg.set(String::new());
                                },
                                class: "rounded px-1.5 py-0.5 text-[11px] font-medium text-zinc-400 transition hover:bg-zinc-100 hover:text-zinc-700 dark:text-zinc-500 dark:hover:bg-zinc-800 dark:hover:text-zinc-200",
                                "Reset"
                            }
                        }
                    }

                    div { class: "p-1.5",
                        for (depth, n) in flat {
                            {
                                let is_expanded = n.folder && !collapsed.read().contains(&n.id);
                                let pad_left = depth * 16 + 6;
                                let line_x = pad_left + 14;
                                rsx! {
                                    TreeNodeTarget::<u64> {
                                        key: "{n.id}",
                                        node: NodeId(n.id),
                                        row_height: 28.0,
                                        depth: Some(depth),
                                        indent_width: Some(16.0),
                                        expand_after: Some(Duration::from_millis(500)),
                                        on_expand: move |id: NodeId| {
                                            let is_collapsed = collapsed.peek().contains(&id.0);
                                            if is_collapsed {
                                                collapsed.write().remove(&id.0);
                                            }
                                        },
                                        label: n.name,
                                        style: format!("--tree-line-x: {line_x}px;"),
                                        accepts: {
                                            let target = n.id;
                                            let folder = n.folder;
                                            move |(dragged, intent): (u64, DropIntent)| {
                                                if intent == DropIntent::Into && !folder {
                                                    return false;
                                                }
                                                let ns = nodes.read();
                                                !would_create_cycle(
                                                    |id: NodeId| {
                                                        ns.iter()
                                                            .find(|x| x.id == id.0)
                                                            .and_then(|x| x.parent)
                                                            .map(NodeId)
                                                    },
                                                    NodeId(dragged),
                                                    NodeId(target),
                                                )
                                            }
                                        },
                                        on_drop: {
                                            let target_id = n.id;
                                            let target_name = n.name;
                                            move |ev: TreeDropEvent<u64>| {
                                                let mut ns = nodes.write();
                                                let outcome = apply_tree_drop(
                                                    &mut ns,
                                                    &ev,
                                                    |&id| NodeId(id),
                                                    |x| NodeId(x.id),
                                                    |x| x.parent.map(NodeId),
                                                    |x, parent| {
                                                        x.parent = parent.map(NodeId::as_u64);
                                                    },
                                                );
                                                if !outcome.is_applied() {
                                                    return;
                                                }
                                                let name = ns
                                                    .iter()
                                                    .find(|x| x.id == ev.payload)
                                                    .map(|x| x.name)
                                                    .unwrap_or("");
                                                drop(ns);
                                                if ev.intent == DropIntent::Into {
                                                    collapsed.write().remove(&target_id);
                                                }
                                                if ev.intent == DropIntent::After
                                                    && ev.target_depth.is_some_and(|d| d < depth)
                                                {
                                                    let outdented = ev.target_depth.unwrap_or(0);
                                                    msg.set(format!(
                                                        "Outdented {name} to depth {outdented}"
                                                    ));
                                                } else {
                                                    let verb = match ev.intent {
                                                        DropIntent::Before => "before",
                                                        DropIntent::Into => "into",
                                                        DropIntent::After => "after",
                                                    };
                                                    msg.set(format!(
                                                        "Moved {name} {verb} {target_name}"
                                                    ));
                                                }
                                            }
                                        },
                                        class: "dnd-tree-row rounded-md transition-colors data-[intent=into]:bg-zinc-900/[0.06] dark:data-[intent=into]:bg-white/[0.08] data-rejected:bg-rose-500/10 data-rejected:ring-1 data-rejected:ring-rose-500/40",
                                        Draggable::<u64> {
                                            payload: n.id,
                                            label: n.name,
                                            class: "group/row block cursor-grab select-none rounded-md transition-[opacity,background-color] duration-150 hover:bg-zinc-100/80 active:cursor-grabbing data-dragging:opacity-30 dark:hover:bg-white/[0.05]",
                                            div {
                                                class: "relative flex h-7 items-center gap-1.5 pr-2.5 text-[12.5px] tracking-[-0.005em]",
                                                style: format!("padding-left: {pad_left}px;"),
                                                for level in 0..depth {
                                                    span {
                                                        key: "{level}",
                                                        class: "pointer-events-none absolute inset-y-0 w-px bg-zinc-200/70 dark:bg-zinc-800/80",
                                                        style: format!("left: {}px;", level * 16 + 13),
                                                    }
                                                }
                                                if n.folder {
                                                    NoDrag {
                                                        button {
                                                            r#type: "button",
                                                            aria_label: if is_expanded { "Collapse folder" } else { "Expand folder" },
                                                            onclick: move |_| {
                                                                let mut col = collapsed.write();
                                                                if !col.remove(&n.id) {
                                                                    col.insert(n.id);
                                                                }
                                                            },
                                                            class: "grid h-3.5 w-3.5 shrink-0 place-items-center rounded text-zinc-400 transition hover:text-zinc-700 dark:hover:text-zinc-200",
                                                            TreeChevron { expanded: is_expanded }
                                                        }
                                                    }
                                                    TreeFolderGlyph { open: is_expanded }
                                                    span { class: "min-w-0 flex-1 truncate font-medium text-zinc-800 group-hover/row:text-zinc-950 dark:text-zinc-200 dark:group-hover/row:text-zinc-50",
                                                        "{n.name}"
                                                    }
                                                } else {
                                                    span { class: "w-3.5 shrink-0" }
                                                    TreeFileGlyph {}
                                                    span { class: "min-w-0 flex-1 truncate text-zinc-600 group-hover/row:text-zinc-900 dark:text-zinc-400 dark:group-hover/row:text-zinc-100",
                                                        "{n.name}"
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
                if is_modified {
                    p { class: "mt-2.5 text-center font-mono text-[11px] text-zinc-400 dark:text-zinc-500",
                        "{msg}"
                    }
                }
            }
            DragOverlay::<u64> {
                class: "pointer-events-none",
                TreeRowGhost { nodes }
            }
        }
    }
}

#[component]
fn TreeRowGhost(nodes: Signal<Vec<FsNode>>) -> Element {
    let dnd = use_dnd::<u64>();
    let node = dnd
        .payload()
        .and_then(|id| nodes.read().iter().find(|n| n.id == id).copied());
    rsx! {
        if let Some(n) = node {
            div { class: "inline-flex h-7 items-center gap-1.5 rounded-md border border-zinc-200/90 bg-white/95 px-2.5 text-[12.5px] font-medium tracking-[-0.005em] text-zinc-900 shadow-[0_10px_26px_-6px_rgba(9,9,11,0.18),0_2px_6px_rgba(9,9,11,0.06)] backdrop-blur-sm dark:border-zinc-700/80 dark:bg-zinc-900/95 dark:text-zinc-100 dark:shadow-[0_12px_28px_-6px_rgba(0,0,0,0.75)]",
                if n.folder {
                    TreeFolderGlyph { open: false }
                    span { "{n.name}" }
                    {
                        let count = descendant_count(&nodes.read(), n.id);
                        rsx! {
                            if count > 0 {
                                span { class: "ml-0.5 font-mono text-[10.5px] tabular-nums text-zinc-400 dark:text-zinc-500",
                                    "+{count}"
                                }
                            }
                        }
                    }
                } else {
                    TreeFileGlyph {}
                    span { "{n.name}" }
                }
            }
        }
    }
}
