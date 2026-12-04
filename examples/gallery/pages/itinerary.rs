//! Itinerary: closest-edge insertion indicators combined with zero-wrapper
//! headless `use_drop_zone_attrs` + `use_draggable_attrs` hooks.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn ItineraryPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Itinerary",
            primitive: "EdgeSet · use_draggable_attrs · use_drop_zone_attrs",
            summary: "Detect nearest top/bottom edges on a single zero-wrapper <li> combining headless drop-zone and draggable hooks.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag ideas onto the top or bottom edge of any stop, or reorder stops directly",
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
            PropsTable {
                title: "Headless Hooks",
                rows: vec![
                    ("use_draggable_attrs(DraggableOptions<T>)", "-> DraggableAttrs", "Headless drag hook returning live state, spreadable attributes, and auxiliary elements with no wrapper node."),
                    ("use_drop_zone_attrs(DropZoneOptions<T>)", "-> DropZoneAttrs", "Headless drop-zone hook exposing data-active, data-over, data-rejected, data-edge, and onmounted."),
                    ("DraggableOptions<T> / DropZoneOptions<T>", "builder structs", "Configure payload, zone, id, label, edge, accepts, activation, and semantic as_tag."),
                    ("drag.merge_with_drop_zone(&zone)", "-> Vec<Attribute>", "Merges draggable and drop-zone attributes plus chained onmounted onto one composite element (e.g. <li> or <tr>)."),
                    ("drag.aux()", "-> Element", "Renders the active capture shield and touch-hold timer adapted for as_tag (empty when idle)."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"#[component]
fn StopItem(stop: Card, index: usize, on_land: EventHandler<(Card, usize)>) -> Element {
    let zone_id = ZoneId::new(BASE + stop.id);
    let self_id = stop.id;
    let zone = use_drop_zone_attrs(
        DropZoneOptions::new(use_callback(move |o: DropOutcome<Card>| {
            let at = match o.edge {
                Some(Edge::Top) => index,
                _ => index + 1,
            };
            on_land.call((o.payload, at));
        }))
        .with_id(zone_id)
        .with_label(stop.title.clone())
        .with_edge(EdgeSet::Vertical)
        .with_accepts(use_callback(move |q: DropQuery<Card>| q.payload.id != self_id)),
    );
    let drag = use_draggable_attrs(
        DraggableOptions::new(stop.clone())
            .with_zone(zone_id)
            .with_label(stop.title.clone())
            .with_as_tag(ElementTag::Li),
    );
    let merged = drag.merge_with_drop_zone(&zone);

    rsx! {
        li {
            class: "dnd-itinerary-stop",
            ..merged,
            StopFace { stop, index }
            {drag.aux()}
        }
    }
}"#;

const EDGE_BASE: u32 = 9200;
const WRAP_UP: ZoneId = ZoneId::new(9299);

#[component]
fn StopItem(stop: Card, index: usize, on_land: EventHandler<(Card, usize)>) -> Element {
    let zone_id = ZoneId::new(EDGE_BASE + stop.id);
    let self_id = stop.id;
    let on_drop = use_callback(move |o: DropOutcome<Card>| {
        let at = match o.edge {
            Some(Edge::Top) => index,
            _ => index + 1,
        };
        on_land.call((o.payload, at));
    });
    let accepts = use_callback(move |q: DropQuery<Card>| q.payload.id != self_id);

    let zone = use_drop_zone_attrs(
        DropZoneOptions::new(on_drop)
            .with_id(zone_id)
            .with_label(stop.title.clone())
            .with_edge(EdgeSet::Vertical)
            .with_accepts(accepts),
    );
    let drag = use_draggable_attrs(
        DraggableOptions::new(stop.clone())
            .with_zone(zone_id)
            .with_label(stop.title.clone())
            .with_as_tag(ElementTag::Li),
    );
    let merged = drag.merge_with_drop_zone(&zone);

    rsx! {
        li {
            class: "dnd-itinerary-stop {ITEM} transition-shadow",
            ..merged,
            div { class: ROW,
                span { class: "w-5 text-right font-mono text-[11px] tabular-nums text-zinc-400 dark:text-zinc-500",
                    {format!("{:02}", index + 1)}
                }
                CardFace { card: stop }
            }
            {drag.aux()}
        }
    }
}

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

    let mut land = move |payload: Card, mut at: usize| {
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
    };

    rsx! {
        DndProvider::<Card> {
            LiveRegion::<Card> {}
            div { class: "grid grid-cols-1 gap-4 sm:grid-cols-2",
                div { class: "{PANEL} p-3",
                    p { class: "mb-2 text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                        "The plan"
                    }
                    ol { class: "space-y-2",
                        for (ix, stop) in plan.read().clone().into_iter().enumerate() {
                            StopItem {
                                key: "{stop.id}",
                                stop,
                                index: ix,
                                on_land: move |(payload, at)| land(payload, at),
                            }
                        }
                    }
                    DropZone::<Card> {
                        id: WRAP_UP,
                        label: "End of the day",
                        on_drop: move |o: DropOutcome<Card>| {
                            let at = plan.read().len();
                            land(o.payload, at);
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
                                class: format!("dnd-itinerary-idea {ITEM}"),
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
                class: GHOST,
                render: move |card: Card| rsx! { CardFace { card } },
            }
        }
    }
}
