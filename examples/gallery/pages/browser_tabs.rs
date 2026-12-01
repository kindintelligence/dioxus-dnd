//! Browser tabs: horizontal SortableList strip with in-rail sliding and active tab preview.

use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn BrowserTabsPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Browser tabs",
            primitive: "SortableList · Axis::Horizontal",
            summary: "Horizontal single-axis tab reordering locked smoothly inside the tab strip.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag any tab horizontally to reorder, or click a tab to inspect it",
            BrowserTabsDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Horizontal SortableList",
                rows: vec![
                    ("axis", "Axis::Horizontal", "Measures horizontal slot pitch and translates tabs along the X axis."),
                    ("item_key", "Callback<usize, String>", "Stable key per tab id so transitions stay smooth across reorders."),
                    ("on_sort", "EventHandler<SortEvent>", "Fires on release with from and to indices."),
                    ("transition", "Duration = 200ms", "Slide animation duration for neighboring tabs."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"SortableList {
    len: tabs.read().len(),
    axis: Axis::Horizontal,
    item_key: move |ix: usize| tabs.read()[ix].id.to_string(),
    on_sort: move |ev: SortEvent| apply_sort(&mut tabs.write(), ev),
    class: "flex items-center gap-1",
    render: move |ix: usize| rsx! { TabChip { tab: tabs.read()[ix] } },
}"#;

#[derive(Clone, Copy, PartialEq)]
struct Tab {
    id: &'static str,
    name: &'static str,
    path: &'static str,
    snippet: &'static str,
}

const INITIAL_TABS: [Tab; 5] = [
    Tab {
        id: "main",
        name: "main.rs",
        path: "src/main.rs",
        snippet: "fn main() { dioxus::launch(App); }",
    },
    Tab {
        id: "machine",
        name: "machine.rs",
        path: "src/core/machine.rs",
        snippet: "pub fn transition(phase: GesturePhase, ev: GestureEvent, threshold: f64)",
    },
    Tab {
        id: "sortable",
        name: "sortable.rs",
        path: "src/sortable.rs",
        snippet: "SortableList { len, axis: Axis::Horizontal, on_sort, render }",
    },
    Tab {
        id: "canvas",
        name: "canvas.rs",
        path: "src/canvas.rs",
        snippet: "CanvasDropZone { viewport, snap, bounds, on_drop }",
    },
    Tab {
        id: "readme",
        name: "README.md",
        path: "README.md",
        snippet: "# dioxus-dnd · Modular drag-and-drop for Dioxus",
    },
];

#[component]
fn BrowserTabsDemo() -> Element {
    let mut tabs = use_signal(|| INITIAL_TABS.to_vec());
    let mut active_id = use_signal(|| INITIAL_TABS[0].id);

    let current = tabs
        .read()
        .iter()
        .copied()
        .find(|t| t.id == active_id())
        .unwrap_or(INITIAL_TABS[0]);

    rsx! {
        div { class: "mx-auto w-full max-w-2xl overflow-hidden rounded-xl border border-zinc-200/80 bg-white shadow-[0_1px_2px_rgba(9,9,11,0.04)] dark:border-zinc-800/80 dark:bg-[#111113] dark:shadow-[0_12px_32px_-16px_rgba(0,0,0,0.75)]",
            div {
                role: "tablist",
                aria_label: "Open files",
                class: "flex items-end border-b border-zinc-200/80 bg-zinc-50/80 px-2 pt-2 dark:border-zinc-800/80 dark:bg-zinc-950/60",
                SortableList {
                    len: tabs.read().len(),
                    axis: Axis::Horizontal,
                    transition: Duration::from_millis(180),
                    item_key: move |ix: usize| tabs.read()[ix].id.to_string(),
                    on_sort: move |ev: SortEvent| apply_sort(&mut tabs.write(), ev),
                    class: "flex min-w-0 flex-1 items-end gap-1 overflow-x-auto pb-0 [&>[data-dnd-motion]]:shrink-0 [&>[data-dnd-motion]]:cursor-grab [&>[data-dnd-motion]]:select-none [&>[data-dnd-motion]]:rounded-t-lg [&>[data-dnd-motion]]:transition-colors [&>[data-dnd-motion][data-dragging]]:relative [&>[data-dnd-motion][data-dragging]]:z-10 [&>[data-dnd-motion][data-dragging]]:cursor-grabbing [&>[data-dnd-motion][data-dragging]]:bg-zinc-200/90 [&>[data-dnd-motion][data-dragging]]:shadow-sm dark:[&>[data-dnd-motion][data-dragging]]:bg-zinc-800",
                    render: move |ix: usize| {
                        let tab = tabs.read()[ix];
                        let is_active = tab.id == active_id();
                        let tab_cls = if is_active {
                            "flex items-center gap-1.5 rounded-t-lg border border-b-0 border-zinc-200/90 bg-white px-3 py-1.5 text-[12px] font-medium text-zinc-900 dark:border-zinc-800 dark:bg-[#111113] dark:text-zinc-100"
                        } else {
                            "flex items-center gap-1.5 rounded-t-lg border border-transparent px-3 py-1.5 text-[12px] text-zinc-500 transition hover:bg-zinc-950/[0.05] hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-white/[0.06] dark:hover:text-zinc-200"
                        };
                        rsx! {
                            div {
                                role: "tab",
                                aria_selected: if is_active { "true" } else { "false" },
                                tabindex: "0",
                                class: "{tab_cls}",
                                onpointerdown: move |_| active_id.set(tab.id),
                                onclick: move |_| active_id.set(tab.id),
                                onkeydown: move |evt: KeyboardEvent| {
                                    if matches!(evt.key(), Key::Enter)
                                        || matches!(evt.key(), Key::Character(ref s) if s == " ")
                                    {
                                        evt.prevent_default();
                                        active_id.set(tab.id);
                                    }
                                },
                                span { class: if is_active { "text-zinc-700 dark:text-zinc-300" } else { "text-zinc-400 dark:text-zinc-600" },
                                    DocGlyph {}
                                }
                                span { class: "font-mono", "{tab.name}" }
                            }
                        }
                    },
                }
            }

            div { class: "p-4",
                div { class: "mb-2 flex items-center justify-between text-[11px] text-zinc-400 dark:text-zinc-500",
                    code { "{current.path}" }
                    span { class: "font-mono tabular-nums",
                        {
                            let list = tabs.read();
                            let pos = list.iter().position(|t| t.id == current.id).unwrap_or(0) + 1;
                            format!("tab {} of {}", pos, list.len())
                        }
                    }
                }
                div { class: "rounded-lg border border-zinc-100 bg-zinc-50/70 px-3.5 py-3 font-mono text-[12px] text-zinc-700 dark:border-zinc-800/70 dark:bg-zinc-950/60 dark:text-zinc-300",
                    "{current.snippet}"
                }
            }
        }
    }
}
