//! Kanban board + file drop demo - with keyboard access (Tab to a card,
//! Space to pick up, arrows to choose a column, Enter to drop, Esc to
//! cancel), touch support, auto-scrolling columns, and screen-reader
//! announcements.
//!
//! Run with the Dioxus CLI:
//! ```sh
//! dx serve --example kanban --platform web --features web
//! ```

use std::collections::HashMap;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Debug, Clone, PartialEq)]
struct Card {
    id: u32,
    title: String,
}

const TODO: SortableGroupId = SortableGroupId::new(1);
const DOING: SortableGroupId = SortableGroupId::new(2);
const DONE: SortableGroupId = SortableGroupId::new(3);

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let mut board = use_signal(|| {
        let mut m: HashMap<SortableGroupId, Vec<Card>> = HashMap::new();
        m.insert(
            TODO,
            vec![
                Card {
                    id: 1,
                    title: "Design the API".into(),
                },
                Card {
                    id: 2,
                    title: "Write the docs".into(),
                },
                Card {
                    id: 3,
                    title: "Ship it".into(),
                },
            ],
        );
        m.insert(DOING, vec![]);
        m.insert(DONE, vec![]);
        m
    });
    let mut dropped_files = use_signal(Vec::<String>::new);
    let mut tiles = use_signal(|| (1..=8).collect::<Vec<u32>>());

    let on_reorder = move |ev: ReorderEvent<u32>| {
        apply_group_reorder_by(&mut board.write(), &ev, |c| c.id);
    };

    rsx! {
        style { {CSS} }
        h1 { "dioxus-dnd demo" }

        SortableProvider::<u32> {
            // One announcer per provider: voices pick-up/over/drop/cancel
            // for screen readers.
            live_region: true,
            div { class: "board",
                for (name, col) in [("Todo", TODO), ("Doing", DOING), ("Done", DONE)] {
                    div { key: "{col}", class: "column",
                        h2 { "{name}" }
                        AutoScroll {
                            class: "column-scroll",
                            SortableGroup::<u32> {
                                id: col,
                                label: name,
                                on_reorder,
                                class: "column-items",
                                for (ix, card) in board.read().get(&col).cloned().unwrap_or_default().into_iter().enumerate() {
                                    SortableItem::<u32> {
                                        key: "{card.id}",
                                        id: card.id,
                                        position: ix,
                                        label: card.title.clone(),
                                        class: "card",
                                        "{card.title}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            SortableOverlay::<u32> {
                match_source: true,
                settle: SettleConfig::default(),
                class: "card ghost",
                render: move |p: SortablePayload<u32>| {
                    let title = board
                        .read()
                        .values()
                        .flat_map(|col| col.iter())
                        .find(|c| c.id == p.item)
                        .map(|c| c.title.clone())
                        .unwrap_or_default();
                    rsx! { "{title}" }
                },
            }
        }

        h2 { "Grid (swap mode)" }
        SortableGrid {
            class: "grid",
            len: tiles.read().len(),
            cols: 4,
            mode: ReorderMode::Swap,
            render: move |ix: usize| rsx! { div { class: "tile", "{tiles.read()[ix]}" } },
            on_sort: move |ev: SortEvent| apply_swap(&mut tiles.write(), ev),
        }

        h2 { "Drag out" }
        ExternalDragSource {
            class: "dragout",
            content: OutboundContent::url("https://dioxuslabs.com", Some("Dioxus")),
            "Drag me into another tab or your URL bar"
        }

        h2 { "File drop" }
        FileDropZone {
            class: "filezone",
            filter: FileFilter::new().max_files(5),
            on_files: move |drop: FileDrop| {
                for f in drop.files {
                    dropped_files.write().push(format!("{} ({} bytes)", f.name(), f.size()));
                }
            },
            if dropped_files.read().is_empty() {
                "Drop up to 5 files here"
            } else {
                ul {
                    for (ix, name) in dropped_files.read().iter().enumerate() {
                        li { key: "{ix}-{name}", "{name}" }
                    }
                }
            }
        }
    }
}

const CSS: &str = r#"
body { font-family: sans-serif; margin: 2rem; }
.board { display: flex; gap: 1rem; }
.column { background: #f0f0f4; border-radius: 8px; padding: .75rem; width: 220px; }
.column-scroll { max-height: 300px; overflow-y: auto; }
.column-items { min-height: 120px; display: flex; flex-direction: column; gap: 6px; }
.card { background: white; border-radius: 6px; padding: .6rem .8rem;
        box-shadow: 0 1px 3px rgba(0,0,0,.15); cursor: grab; }
.card[data-dragging] { opacity: 0; }
.card[data-edge] { position: relative; }
.card[data-edge="top"]:not([data-dragging])::before,
.card[data-edge="bottom"]:not([data-dragging])::after {
    content: ""; position: absolute; left: 2px; right: 2px; height: 2px;
    background: #18181b; z-index: 10; pointer-events: none;
}
.card[data-edge="top"]:not([data-dragging])::before { top: -4px; }
.card[data-edge="bottom"]:not([data-dragging])::after { bottom: -4px; }
.card:focus-visible { outline: 2px solid #4a7dff; outline-offset: 2px; }
.card.ghost { box-shadow: 0 10px 24px rgba(0,0,0,.2); pointer-events: none; }
.filezone { border: 2px dashed #aaa; border-radius: 8px; padding: 2rem; margin-top: .5rem; }
.grid { gap: 8px; max-width: 400px; }
.tile { background: #dfe7ff; border-radius: 6px; padding: 1rem; text-align: center; cursor: grab; }
.tile:hover { background: #cdd9ff; }
[data-drop-target] > .tile { outline: 2px solid #4a7dff; }
[data-dragging] > .tile { opacity: .4; }
.dragout { display: inline-block; background: #ffe9c7; border-radius: 6px; padding: .6rem 1rem; cursor: grab; }
"#;
