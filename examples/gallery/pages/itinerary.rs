//! Itinerary: closest-edge insertion indicators via DropZone::edge.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn ItineraryPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Itinerary",
            primitive: "EdgeSet · data-edge",
            summary: "Detect nearest top/bottom or left/right edges on any DropZone for insertion lines.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag ideas onto the top or bottom edge of any stop, or reorder stops",
            ItineraryDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Closest-edge API",
                rows: vec![
                    ("edge", "Option<EdgeSet>", "Vertical (top/bottom), Horizontal (left/right), or All."),
                    ("data-edge", "\"top\" | \"bottom\" | \"left\" | \"right\"", "Live attribute for CSS insertion indicators."),
                    ("DropOutcome::edge", "Option<Edge>", "Nearest edge at release (None for keyboard drops)."),
                    ("edge_of(point, rect, edges)", "-> Edge", "Pure edge classifier for custom zones."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"for (ix, stop) in plan.read().clone().into_iter().enumerate() {
    DropZone::<Card> {
        key: "{stop.id}",
        id: ZoneId(BASE + stop.id as u64),
        label: stop.title.clone(),
        edge: EdgeSet::Vertical,
        class: "data-[edge=top]:shadow-[0_-3px_0_0_#2563EB]
                data-[edge=bottom]:shadow-[0_3px_0_0_#2563EB]",
        on_drop: move |o: DropOutcome<Card>| {
            let at = match o.edge {
                Some(Edge::Top) => ix,
                _ => ix + 1,
            };
            insert_stop(o.payload, at);
        },
        StopRow { stop }
    }
}"#;

const EDGE_BASE: u64 = 9200;
const WRAP_UP: ZoneId = ZoneId(9299);

#[component]
fn ItineraryDemo() -> Element {
    let mut plan = use_signal(|| {
        vec![
            Card::new(1, "Morning market", "coffee first"),
            Card::new(2, "Old town walk", "2 hours"),
            Card::new(3, "Lunch by the river", "book ahead"),
            Card::new(4, "Museum of maps", "closes at five"),
        ]
    });
    let mut ideas = use_signal(|| {
        vec![
            Card::new(5, "Kayak tour", "morning slots"),
            Card::new(6, "Night food stalls", "cash only"),
            Card::new(7, "Hilltop lookout", "sunset"),
        ]
    });

    let mut landing = use_signal(|| None::<u32>);
    let on_settled = use_callback(move |()| landing.set(None));
    let mut land = move |payload: Card, mut at: usize, mode: DragMode| {
        let id = payload.id;
        ideas.write().retain(|c| c.id != id);
        let mut p = plan.write();
        if let Some(old) = p.iter().position(|c| c.id == id) {
            p.remove(old);
            if old < at {
                at -= 1;
            }
        }
        let at = at.min(p.len());
        p.insert(at, payload);
        drop(p);
        if mode != DragMode::Keyboard {
            landing.set(Some(id));
        }
    };

    let landing_id = landing();

    rsx! {
        DndProvider::<Card> {
            LiveRegion::<Card> {}
            div { class: "grid grid-cols-1 gap-4 sm:grid-cols-2",
                div {
                    p { class: "mb-2 text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                        "The plan"
                    }
                    ol { class: "space-y-2",
                        for (ix, stop) in plan.read().clone().into_iter().enumerate() {
                            li { key: "{stop.id}",
                                DropZone::<Card> {
                                    id: ZoneId(EDGE_BASE + stop.id as u64),
                                    label: stop.title.clone(),
                                    edge: EdgeSet::Vertical,
                                    accepts: {
                                        let self_id = stop.id;
                                        move |c: Card| c.id != self_id
                                    },
                                    on_drop: move |o: DropOutcome<Card>| {
                                        let at = match o.edge {
                                            Some(Edge::Top) => ix,
                                            _ => ix + 1,
                                        };
                                        land(o.payload, at, o.mode);
                                    },
                                    class: "block rounded-lg transition-shadow data-[edge=top]:shadow-[0_-3px_0_0_#2563EB] data-[edge=bottom]:shadow-[0_3px_0_0_#2563EB]",
                                    SettleSlot::<Card> {
                                        active: landing_id == Some(stop.id),
                                        Draggable::<Card> {
                                            payload: stop.clone(),
                                            zone: ZoneId(EDGE_BASE + stop.id as u64),
                                            label: stop.title.clone(),
                                            class: format!("{ITEM} data-dragging:!opacity-0"),
                                            div { class: ROW,
                                                span { class: "w-5 text-right font-mono text-[11px] tabular-nums text-zinc-400 dark:text-zinc-500",
                                                    {format!("{:02}", ix + 1)}
                                                }
                                                CardFace { card: stop.clone() }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    DropZone::<Card> {
                        id: WRAP_UP,
                        label: "End of the day",
                        on_drop: move |o: DropOutcome<Card>| {
                            let at = plan.read().len();
                            land(o.payload, at, o.mode);
                        },
                        class: "mt-2 grid min-h-10 place-items-center rounded-lg border border-dashed border-zinc-300 bg-white/80 text-[12px] font-medium text-zinc-400 transition data-active:border-blue-400 data-active:text-zinc-600 data-over:border-solid data-over:border-blue-600 data-over:bg-blue-50 data-over:text-blue-700 dark:border-zinc-700 dark:bg-zinc-900/60 dark:text-zinc-500 dark:data-active:border-blue-500/70 dark:data-active:text-zinc-300 dark:data-over:border-blue-500 dark:data-over:bg-blue-950/60 dark:data-over:text-blue-300",
                        "End of the day"
                    }
                }
                div { class: "{PANEL} p-3",
                    p { class: "mb-2 text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                        "Ideas"
                    }
                    div { class: "space-y-2",
                        for idea in ideas.read().clone() {
                            Draggable::<Card> {
                                key: "{idea.id}",
                                payload: idea.clone(),
                                label: idea.title.clone(),
                                class: format!("{ITEM} data-dragging:!opacity-0"),
                                div { class: ROW,
                                    CardFace { card: idea.clone() }
                                }
                            }
                        }
                        if ideas.read().is_empty() {
                            p { class: "py-4 text-center text-[12px] text-zinc-400 dark:text-zinc-500",
                                "All scheduled."
                            }
                        }
                    }
                }
            }
            DragOverlay::<Card> {
                match_source: true,
                settle: gallery_settle().with_on_settled(on_settled),
                class: GHOST,
                CardGhost {}
            }
        }
    }
}
