//! Sprint board: multi-column kanban using SortableProvider, SortableCollection,
//! SortableLiveRegion, and inherited WIP acceptance limits.

use std::collections::HashMap;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn SprintBoardPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Sprint board",
            primitive: "SortableCollection · SortableLiveRegion · selection",
            summary: "Multi-column kanban built with SortableCollection, explicit SortableLiveRegion announcements, inherited WIP limits, live preview toggle, and multi-select batch moves.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag or Cmd/Ctrl-click cards to batch-move across columns · In progress caps at 2",
            SprintDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Keyed Groups & Kanban",
                rows: vec![
                    ("SortableProvider<K>", "dir, live_region, on_event", "Shared drag context spanning one or more SortableCollection / SortableGroup instances."),
                    ("SortableLiveRegion<K>", "component", "Explicit aria-live=\"polite\" announcement region wired to the enclosing SortableProvider<K> (alternative to live_region: true)."),
                    ("SortableCollection<K>", "items, item_key, item_label, render, accepts, live_preview, selection, on_reorder", "Batteries-included keyed list that renders SortableGroup + SortableItem wrappers automatically."),
                    ("SortableGroup<K> / SortableItem<K>", "id, position, label", "Lower-level group and single-element item primitives for custom layouts (see Data table)."),
                    ("SortableOverlay<K>", "settle, match_source, render", "Floating drag ghost scoped to SortableProvider with automatic SortableItem settle retargeting."),
                    ("SortableHandle", "label", "Accessible drag handle paired with ActivationPolicy::handle(...)."),
                    ("DropPlacement<K>", "Before(K) | After(K) | On(K) | Append", "Typed placement target carried on every ReorderEvent<K>."),
                    ("apply_group_reorder / _by", "fn(&mut HashMap, &ReorderEvent)", "Applies single-card and multi-select batch moves atomically across columns."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"let selection = use_selection::<u32>();

SortableProvider::<u32> {
    SortableLiveRegion::<u32> {}
    SortableCollection::<u32> {
        id: DOING,
        label: "In progress",
        items: card_ids(DOING),
        item_key: |id| id.to_string(),
        item_label: move |id| card_title(id),
        live_preview: true,
        selection,
        accepts: move |q: DropQuery<SortablePayload<u32>>| {
            let incoming = q.payload.dragged_items().into_iter().filter(|id| !in_col(DOING, *id)).count();
            count(DOING) + incoming <= WIP
        },
        on_reorder: move |ev: ReorderEvent<u32>| {
            apply_group_reorder_by(&mut board.write(), &ev, |c| c.id);
        },
        render: move |id| rsx! { TaskCard { card: find_card(id) } },
    }
    SortableOverlay::<u32> {
        match_source: true,
        settle: SettleConfig::default(),
        render: move |p| rsx! {
            TaskCard { card: find_card(p.item) }
            if p.count() > 1 { SelectionCount::<u32> {} }
        },
    }
}"#;

const BACKLOG: SortableGroupId = SortableGroupId::new(9101);
const DOING: SortableGroupId = SortableGroupId::new(9102);
const SHIPPED: SortableGroupId = SortableGroupId::new(9103);
const WIP: usize = 2;

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect()
}

fn find_card(board: &HashMap<SortableGroupId, Vec<Card>>, id: u32) -> Option<Card> {
    board
        .values()
        .flat_map(|col| col.iter())
        .find(|card| card.id == id)
        .cloned()
}

#[component]
fn SprintDemo() -> Element {
    let board = use_signal(|| {
        let mut m: HashMap<SortableGroupId, Vec<Card>> = HashMap::new();
        m.insert(
            BACKLOG,
            vec![
                Card::new(1, "Dark mode tokens", "Priya Nair"),
                Card::new(2, "Fix drop flicker", "Sam Ortiz"),
                Card::new(3, "Touch handles", "Mara Chen"),
            ],
        );
        m.insert(DOING, vec![Card::new(4, "Keyboard traversal", "Chad N")]);
        m.insert(SHIPPED, vec![Card::new(5, "Pointer capture", "Sam Ortiz")]);
        m
    });
    let mut selection = use_selection::<u32>();
    let mut live_preview = use_signal(|| false);
    let is_live = live_preview();

    rsx! {
        div { class: "mb-3 flex flex-wrap items-center justify-between gap-2",
            div {
                role: "group",
                aria_label: "Preview mode",
                class: SEG_TRACK,
                button {
                    r#type: "button",
                    aria_pressed: if !is_live { "true" } else { "false" },
                    class: seg_tab(!is_live),
                    onclick: move |_| live_preview.set(false),
                    "Gap lines"
                }
                button {
                    r#type: "button",
                    aria_pressed: if is_live { "true" } else { "false" },
                    class: seg_tab(is_live),
                    onclick: move |_| live_preview.set(true),
                    "Live shift"
                }
            }
            if !selection.is_empty() {
                button {
                    r#type: "button",
                    class: "rounded px-1.5 py-0.5 text-[11.5px] font-medium text-blue-600 transition hover:bg-blue-50 dark:text-blue-400 dark:hover:bg-blue-950/50",
                    onclick: move |_| selection.clear(),
                    "Clear {selection.len()} selected"
                }
            } else {
                span { class: "font-mono text-[11px] text-zinc-400 dark:text-zinc-500",
                    "Cmd / Ctrl-click cards to multi-select"
                }
            }
        }
        SortableProvider::<u32> {
            SortableLiveRegion::<u32> {}
            SprintColumns {
                board,
                selection,
                live_preview: is_live,
            }
            SortableOverlay::<u32> {
                match_source: true,
                settle: gallery_settle(),
                class: GHOST,
                render: move |p: SortablePayload<u32>| {
                    let card = find_card(&board.read(), p.item);
                    let batch = p.count();
                    rsx! {
                        if let Some(card) = card {
                            SprintCardFace { card }
                        }
                        if batch > 1 {
                            SelectionCount::<u32> {
                                class: "rounded bg-zinc-900 px-1.5 py-0.5 font-mono text-[10px] font-semibold tabular-nums text-white dark:bg-zinc-100 dark:text-zinc-950",
                            }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn SprintCardFace(card: Card) -> Element {
    rsx! {
        span { class: "h-6 w-1 shrink-0 rounded-[2px] {swatch(card.id)}" }
        div { class: "min-w-0 flex-1",
            div { class: "truncate font-medium text-zinc-900 dark:text-zinc-100", "{card.title}" }
            div { class: "truncate text-[11px] text-zinc-500 dark:text-zinc-400", "{card.sub}" }
        }
        span { class: "grid h-6 w-6 shrink-0 place-items-center rounded-md bg-zinc-100 text-[9.5px] font-semibold uppercase text-zinc-700 ring-1 ring-zinc-200 dark:bg-zinc-800 dark:text-zinc-300 dark:ring-zinc-700",
            "{initials(&card.sub)}"
        }
    }
}

#[component]
fn SprintColumns(
    mut board: Signal<HashMap<SortableGroupId, Vec<Card>>>,
    mut selection: Selection<u32>,
    live_preview: bool,
) -> Element {
    let count = move |col: SortableGroupId| board.read().get(&col).map(|v| v.len()).unwrap_or(0);
    let on_reorder = move |ev: ReorderEvent<u32>| {
        if apply_group_reorder_by(&mut board.write(), &ev, |c| c.id).is_applied() {
            selection.clear();
        }
    };
    let wip_gate = move |col: SortableGroupId, p: SortablePayload<u32>| {
        if col != DOING {
            return true;
        }
        let b = board.read();
        let existing = b.get(&DOING).map(Vec::as_slice).unwrap_or(&[]);
        let incoming = p
            .dragged_items()
            .into_iter()
            .filter(|id| !existing.iter().any(|c| c.id == *id))
            .count();
        existing.len() + incoming <= WIP
    };
    let col_cls = if live_preview {
        "dnd-sprint-col flex-1 space-y-2 border border-transparent p-2.5 min-h-40 transition-colors data-over:bg-zinc-100/80 dark:data-over:bg-zinc-900/60"
    } else {
        "dnd-sprint-col dnd-sprint-col-edge flex-1 space-y-2 border border-transparent p-2.5 min-h-40 transition-colors data-over:bg-zinc-100/80 dark:data-over:bg-zinc-900/60"
    };

    rsx! {
        div { class: "dnd-sprint-board grid grid-cols-1 gap-3.5 sm:grid-cols-3",
            for (name, col) in [("Backlog", BACKLOG), ("In progress", DOING), ("Shipped", SHIPPED)] {
                div {
                    key: "{col}",
                    class: "flex flex-col overflow-hidden rounded-xl border border-zinc-200/80 bg-zinc-50/70 dark:border-zinc-800/80 dark:bg-[#111113]",
                    div { class: "flex items-center justify-between border-b border-zinc-200/70 px-3 py-2 dark:border-zinc-800/70",
                        p { class: "text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                            "{name}"
                        }
                        if col == DOING {
                            span { class: if count(DOING) >= WIP { "rounded bg-rose-600 px-1.5 py-0.5 font-mono text-[10px] font-semibold tabular-nums text-white" } else { "rounded bg-white px-1.5 py-0.5 font-mono text-[10px] font-semibold tabular-nums text-zinc-700 ring-1 ring-zinc-200 dark:bg-zinc-800 dark:text-zinc-300 dark:ring-zinc-700" },
                                "{count(DOING)}/{WIP}"
                            }
                        } else {
                            span { class: "min-w-5 rounded bg-white px-1.5 py-0.5 text-center font-mono text-[10px] font-semibold tabular-nums text-zinc-700 ring-1 ring-zinc-200 dark:bg-zinc-800 dark:text-zinc-300 dark:ring-zinc-700",
                                "{count(col)}"
                            }
                        }
                    }
                    SortableCollection::<u32> {
                        id: col,
                        label: name,
                        items: board
                            .read()
                            .get(&col)
                            .map(|cards| cards.iter().map(|c| c.id).collect::<Vec<_>>())
                            .unwrap_or_default(),
                        item_key: move |id: u32| id.to_string(),
                        item_label: move |id: u32| {
                            find_card(&board.read(), id)
                                .map(|c| c.title)
                                .unwrap_or_default()
                        },
                        live_preview,
                        selection,
                        on_reorder,
                        accepts: move |q: DropQuery<SortablePayload<u32>>| wip_gate(col, q.payload),
                        class: col_cls,
                        render: move |id: u32| {
                            let card = find_card(&board.read(), id);
                            rsx! {
                                if let Some(card) = card {
                                    div { class: ITEM,
                                        div { class: ROW,
                                            SprintCardFace { card }
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
            }
        }
    }
}
