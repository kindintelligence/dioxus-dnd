//! Sprint board: multi-column kanban using SortableProvider, SortableGroup,
//! SortableItem, and inherited WIP acceptance limits.

use std::collections::HashMap;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn SprintBoardPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Sprint board",
            primitive: "SortableGroup · accepts",
            summary: "Multi-column kanban built with SortableGroup, inherited WIP limits, and gap insertion indicators.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag cards between columns or reorder within a column · In progress caps at 2",
            SprintDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Keyed Groups & Kanban",
                rows: vec![
                    ("SortableProvider<K>", "component", "Shared drag context spanning one or more SortableGroup instances."),
                    ("SortableGroup<K>", "id, label, accepts, on_reorder", "Named group boundary; accepts is inherited by every nested SortableItem."),
                    ("SortableItem<K>", "id, position, label", "Keyed item wrapper exposing data-edge=\"top\" | \"bottom\" for gap insertion lines."),
                    ("SortableHandle", "label", "Accessible drag handle paired with ActivationPolicy::handle(...)."),
                    ("DropPlacement<K>", "Before(K) | After(K) | On(K) | Append", "Typed placement target carried on every ReorderEvent<K>."),
                    ("apply_group_reorder / _by", "fn(&mut HashMap, &ReorderEvent)", "Applies same-group and cross-group moves atomically to id or struct Vecs."),
                    ("SettleSlot<SortablePayload<K>>", "active", "Hides the landing card until DragOverlay finishes its settle glide."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"SortableProvider::<u32> {
    SortableGroup::<u32> {
        id: DOING,
        label: "In progress",
        accepts: move |p: SortablePayload<u32>| {
            p.group == DOING || count(DOING) < WIP
        },
        on_reorder: move |ev: ReorderEvent<u32>| {
            apply_group_reorder_by(&mut board.write(), &ev, |c| c.id);
        },
        for (pos, card) in cards.iter().enumerate() {
            SortableItem::<u32> { key: "{card.id}", id: card.id, position: pos,
                TaskCard { card: card.clone() }
            }
        }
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
    let mut landing = use_signal(|| None::<u32>);
    let on_settled = use_callback(move |()| landing.set(None));
    rsx! {
        SortableProvider::<u32> {
            LiveRegion::<SortablePayload<u32>> {}
            SprintColumns { board, landing }
            DragOverlay::<SortablePayload<u32>> {
                match_source: true,
                settle: gallery_settle().with_on_settled(on_settled),
                class: GHOST,
                SprintCardGhost { board }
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
fn SprintCardGhost(board: Signal<HashMap<SortableGroupId, Vec<Card>>>) -> Element {
    let dnd = use_dnd::<SortablePayload<u32>>();
    let card = dnd.payload().and_then(|p| find_card(&board.read(), p.item));
    rsx! {
        if let Some(card) = card {
            SprintCardFace { card }
        }
    }
}

#[component]
fn SprintColumns(
    mut board: Signal<HashMap<SortableGroupId, Vec<Card>>>,
    mut landing: Signal<Option<u32>>,
) -> Element {
    let dnd = use_dnd::<SortablePayload<u32>>();
    let count = move |col: SortableGroupId| board.read().get(&col).map(|v| v.len()).unwrap_or(0);
    let on_reorder = move |ev: ReorderEvent<u32>| {
        if apply_group_reorder_by(&mut board.write(), &ev, |c| c.id) == ReorderOutcome::Applied
            && dnd.settling().is_some()
            && dnd.mode().is_pointer()
        {
            landing.set(Some(ev.active));
        }
    };
    let wip_gate = move |col: SortableGroupId, p: SortablePayload<u32>| {
        col != DOING || p.group == DOING || count(DOING) < WIP
    };
    let landing_id = landing();

    rsx! {
        div { class: "grid grid-cols-1 gap-3.5 sm:grid-cols-3",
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
                    SortableGroup::<u32> {
                        id: col,
                        label: name,
                        on_reorder,
                        accepts: move |p: SortablePayload<u32>| wip_gate(col, p),
                        class: "flex-1 space-y-2 p-2.5 min-h-40 transition-colors data-over:bg-zinc-100/80 dark:data-over:bg-zinc-900/60",
                        for (ix, card) in board.read().get(&col).cloned().unwrap_or_default().into_iter().enumerate() {
                            SettleSlot::<SortablePayload<u32>> {
                                key: "{card.id}",
                                active: landing_id == Some(card.id),
                                SortableItem::<u32> {
                                    id: card.id,
                                    position: ix,
                                    label: card.title.clone(),
                                    class: "dnd-sortable-item [&_[data-dragging]]:!opacity-0",
                                    div { class: "{ITEM} cursor-grab",
                                        div { class: ROW,
                                            SprintCardFace { card }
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
}
