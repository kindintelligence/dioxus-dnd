//! Playlist: single-axis SortableList with in-rail drag reordering, live slot
//! preview, and accessible ReorderButtons sharing SortEvent.

use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn PlaylistPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Playlist",
            primitive: "SortableList · ReorderButtons",
            summary: "Index-based list reordering locked to the list axis with live slot preview and accessible up/down buttons.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag any track up or down, or click ↑ / ↓ buttons to reorder",
            PlaylistDemo {}
        }
        ApiSection {
            PropsTable {
                title: "SortableList",
                rows: vec![
                    ("len", "usize, required", "Number of items in the list."),
                    ("render", "Callback<usize, Element>", "Renders the row at index ix."),
                    ("on_sort", "EventHandler<SortEvent>", "Fires on drop with from and to indices."),
                    ("overlay", "Option<Callback<usize, Element>>", "Optional pointer-following ghost; omit to keep dragged rows inside the list rail."),
                    ("axis", "Axis = Vertical", "Vertical list or Horizontal strip."),
                    ("as_tag / item_tag", "ElementTag = Div", "Semantic HTML tags (e.g. ElementTag::Ul and ElementTag::Li)."),
                    ("live_preview", "bool = true", "Slides neighboring rows to preview the landing slot."),
                    ("apply_sort / apply_swap", "helpers", "Applies SortEvent to any &mut [T] by insert or swap."),
                ],
            }
            PropsTable {
                title: "ReorderButtons",
                rows: vec![
                    ("index", "usize, required", "Current row index."),
                    ("total", "usize, required", "Total item count; disables edge buttons automatically."),
                    ("label", "Option<String>", "Accessible item name for button aria-labels."),
                    ("on_sort", "EventHandler<SortEvent>", "Shared handler with SortableList or SortableGrid."),
                    ("data-reorder", "\"up\" | \"down\"", "Attribute on each button for targeted styling."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"SortableList {
    len: items.read().len(),
    as_tag: ElementTag::Ul,
    item_tag: ElementTag::Li,
    item_key: move |ix: usize| items.read()[ix].title.to_string(),
    on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
    render: move |ix: usize| rsx! {
        TrackRow { track: items.read()[ix].clone(), index: ix }
        ReorderButtons {
            index: ix,
            total: items.read().len(),
            label: items.read()[ix].title.to_string(),
            on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
        }
    },
}"#;

#[derive(Clone, PartialEq)]
struct Track {
    title: &'static str,
    artist: &'static str,
    dur: &'static str,
}

#[component]
fn PlaylistDemo() -> Element {
    let mut items = use_signal(|| {
        vec![
            Track {
                title: "Nightcall",
                artist: "Kavinsky",
                dur: "4:18",
            },
            Track {
                title: "Redbone",
                artist: "Childish Gambino",
                dur: "5:27",
            },
            Track {
                title: "Midnight City",
                artist: "M83",
                dur: "4:03",
            },
            Track {
                title: "Teardrop",
                artist: "Massive Attack",
                dur: "5:29",
            },
            Track {
                title: "Weird Fishes",
                artist: "Radiohead",
                dur: "5:18",
            },
        ]
    });
    rsx! {
        div { class: "mx-auto w-full max-w-lg",
            SortableList {
                len: items.read().len(),
                as_tag: ElementTag::Ul,
                item_tag: ElementTag::Li,
                transition: Duration::from_millis(200),
                item_key: move |ix: usize| items.read()[ix].title.to_string(),
                on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
                class: "{SORTABLE_RAIL} [&>[data-sortable-item]]:flex [&>[data-sortable-item]]:items-center [&>[data-sortable-item]]:gap-3 [&>[data-sortable-item]]:px-3.5 [&>[data-sortable-item]]:py-2.5 [&>[data-sortable-item]]:text-[13px] [&>[data-sortable-item]]:cursor-grab [&>[data-sortable-item]]:select-none [&>[data-sortable-item][data-dragging]]:cursor-grabbing",
                render: move |ix: usize| {
                    let list = items.read();
                    let t = list[ix].clone();
                    let total = list.len();
                    drop(list);
                    rsx! {
                        GripIcon {}
                        span { class: "w-4 shrink-0 text-center font-mono text-[11px] font-medium tabular-nums text-zinc-400 dark:text-zinc-500",
                            "{ix + 1}"
                        }
                        div { class: "min-w-0 flex-1",
                            div { class: "truncate font-medium text-zinc-900 dark:text-zinc-100", "{t.title}" }
                            div { class: "truncate text-[11.5px] text-zinc-500 dark:text-zinc-400", "{t.artist}" }
                        }
                        span { class: "shrink-0 font-mono text-[11px] tabular-nums text-zinc-400 dark:text-zinc-500", "{t.dur}" }
                        ReorderButtons {
                            index: ix,
                            total,
                            label: t.title.to_string(),
                            on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
                            class: "flex shrink-0 gap-1 [&_button]:grid [&_button]:h-6 [&_button]:w-6 [&_button]:place-items-center [&_button]:rounded-md [&_button]:border [&_button]:border-zinc-200 [&_button]:bg-white [&_button]:text-zinc-500 [&_button]:transition [&_button:not(:disabled)]:hover:border-zinc-300 [&_button:not(:disabled)]:hover:bg-zinc-100 [&_button:not(:disabled)]:hover:text-zinc-950 [&_button:disabled]:opacity-30 dark:[&_button]:border-zinc-700/80 dark:[&_button]:bg-zinc-900 dark:[&_button]:text-zinc-400 dark:[&_button:not(:disabled)]:hover:border-zinc-600 dark:[&_button:not(:disabled)]:hover:bg-zinc-800 dark:[&_button:not(:disabled)]:hover:text-zinc-50",
                        }
                    }
                },
            }
        }
    }
}
