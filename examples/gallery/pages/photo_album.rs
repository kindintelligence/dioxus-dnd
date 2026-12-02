//! Photo album: 2D SortableGrid reordering with live 2D slide preview.

use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn PhotoAlbumPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Photo album",
            primitive: "SortableGrid",
            summary: "Two-dimensional grid reordering with live 2D tile preview in both Insert and Swap modes.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Switch between Insert and Swap modes, then drag any tile to watch tiles glide live",
            AlbumDemo {}
        }
        ApiSection {
            PropsTable {
                title: "SortableGrid",
                rows: vec![
                    ("len / cols", "usize, required", "Tile count and column count (repeat(cols, 1fr))."),
                    ("render", "Callback<usize, Element>", "Renders the tile at index ix."),
                    ("on_sort", "EventHandler<SortEvent>", "Fires on drop; pair with apply_sort or apply_swap."),
                    ("mode", "ReorderMode = Insert", "Insert (reflow) or Swap (exchange two tiles) for live preview and data-mode."),
                    ("live_preview", "bool = true", "Slides tiles smoothly into their 2D preview slots while dragging."),
                    ("transition", "Duration = 200ms", "Tile slide transition duration during live preview."),
                    ("as_tag / item_tag", "ElementTag = Div", "Semantic HTML tags for the grid container and tile wrappers (e.g. Ul / Li)."),
                    ("item_class", "Option<String>", "Classes applied to each tile wrapper (data-dragging, data-drop-target)."),
                ],
            }
            PropsTable {
                title: "Keyed 2D Grids",
                rows: vec![
                    ("SortableCollection / SortableGroup", "strategy: SortStrategy", "Use keyed sortable groups with CSS grid layouts when tiles move across grids or need multi-select."),
                    ("SortStrategy::GridInsert", "enum variant", "2D reflow strategy emitting horizontal Before/After placements and live 2D slide previews."),
                    ("SortStrategy::GridSwap", "enum variant", "2D exchange strategy emitting DropPlacement::On(target) to swap two keyed tiles."),
                    ("GridCell / cell_of / index_of", "(row, col) helpers", "Pure index <-> 2D coordinate conversions for custom grid keyboard navigation and layouts."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"SortableGrid {
    len: photos.read().len(),
    cols: 3,
    mode: ReorderMode::Swap,
    live_preview: true,
    on_sort: move |ev: SortEvent| apply_swap(&mut photos.write(), ev),
    class: "gap-2.5",
    item_class: "rounded-lg overflow-hidden data-dragging:shadow-lg",
    render: move |ix: usize| rsx! {
        PhotoTile { photo: photos.read()[ix].clone() }
    },
}"#;

#[derive(Clone, PartialEq)]
struct Photo {
    label: &'static str,
    hue: usize,
}

fn photo_gradient(h: usize) -> &'static str {
    const G: [&str; 9] = [
        "bg-gradient-to-br from-blue-600 to-indigo-500",
        "bg-gradient-to-br from-emerald-600 to-teal-500",
        "bg-gradient-to-br from-violet-600 to-purple-500",
        "bg-gradient-to-br from-amber-500 to-orange-500",
        "bg-gradient-to-br from-sky-600 to-cyan-500",
        "bg-gradient-to-br from-rose-500 to-pink-500",
        "bg-gradient-to-br from-slate-700 to-zinc-600",
        "bg-gradient-to-br from-teal-600 to-emerald-500",
        "bg-gradient-to-br from-indigo-600 to-blue-500",
    ];
    G[h % G.len()]
}

#[component]
fn AlbumDemo() -> Element {
    let mut photos = use_signal(|| {
        vec![
            Photo {
                label: "Sunday hike",
                hue: 0,
            },
            Photo {
                label: "Harbor at dusk",
                hue: 1,
            },
            Photo {
                label: "The studio",
                hue: 2,
            },
            Photo {
                label: "Roadtrip",
                hue: 3,
            },
            Photo {
                label: "Back garden",
                hue: 4,
            },
            Photo {
                label: "Rooftop",
                hue: 5,
            },
            Photo {
                label: "Corner cafe",
                hue: 6,
            },
            Photo {
                label: "Coastline",
                hue: 7,
            },
            Photo {
                label: "Market day",
                hue: 8,
            },
        ]
    });
    let mut mode = use_signal(|| ReorderMode::Insert);
    rsx! {
        div { class: "space-y-3",
            div { class: "flex flex-wrap items-center justify-between gap-2",
                div {
                    role: "group",
                    aria_label: "Reorder mode",
                    class: SEG_TRACK,
                    button {
                        r#type: "button",
                        aria_pressed: if mode() == ReorderMode::Insert { "true" } else { "false" },
                        class: seg_tab(mode() == ReorderMode::Insert),
                        onclick: move |_| mode.set(ReorderMode::Insert),
                        "Insert"
                    }
                    button {
                        r#type: "button",
                        aria_pressed: if mode() == ReorderMode::Swap { "true" } else { "false" },
                        class: seg_tab(mode() == ReorderMode::Swap),
                        onclick: move |_| mode.set(ReorderMode::Swap),
                        "Swap"
                    }
                }
                code { class: "text-[11px] text-zinc-400 dark:text-zinc-500",
                    if mode() == ReorderMode::Insert { "ReorderMode::Insert · apply_sort" } else { "ReorderMode::Swap · apply_swap" }
                }
            }
            SortableGrid {
                len: photos.read().len(),
                cols: 3,
                mode: mode(),
                live_preview: true,
                transition: Duration::from_millis(200),
                item_key: move |ix: usize| photos.read()[ix].label.to_string(),
                on_sort: move |ev: SortEvent| match mode() {
                    ReorderMode::Insert => apply_sort(&mut photos.write(), ev),
                    ReorderMode::Swap => apply_swap(&mut photos.write(), ev),
                },
                class: "gap-2.5",
                item_class: "dnd-photo-tile group relative aspect-[4/3] min-w-0 rounded-lg cursor-grab select-none active:cursor-grabbing"
                    .to_string(),
                render: move |ix: usize| {
                    let p = photos.read()[ix].clone();
                    rsx! {
                        div { class: "relative h-full w-full overflow-hidden rounded-lg shadow-xs",
                            div { class: "absolute inset-0 {photo_gradient(p.hue)}" }
                            div { class: "absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/55 to-transparent p-2.5 pt-6",
                                span { class: "block truncate text-[11.5px] font-medium text-white", "{p.label}" }
                            }
                        }
                    }
                },
            }
        }
    }
}
