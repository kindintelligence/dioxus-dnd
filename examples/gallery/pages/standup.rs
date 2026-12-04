//! Standup: three independent DndProvider worlds bridged by `bridge_drop_zone!`
//! alongside a two-world `BridgeDropZone<Ticket, Person>` pairing slot.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn StandupPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Standup",
            primitive: "bridge_drop_zone! · BridgeDropZone<A, B>",
            summary: "Register shared drop targets across two or three independent DndProvider payload worlds without unifying them into an enum.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag tickets, teammates, or blockers into the 3-world agenda, or pair tickets with teammates",
            StandupDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Multi-World Bridge Primitives",
                rows: vec![
                    ("bridge_drop_zone!", "macro (3+ worlds)", "Generates a typed drop-zone component bridging N independent DndProvider worlds with per-world accepts_* and on_drop_* props."),
                    ("BridgeDropZone<A, B>", "component (2 worlds)", "Built-in two-world bridge with accepts_a / accepts_b and on_drop_a / on_drop_b."),
                    ("use_bridge_world<T>", "fn(ZoneId, ...) -> BridgeWorld", "Low-level hook powering custom multi-world targets with shared BridgeGeometry."),
                    ("id / label", "Option<ZoneId>, Option<String>", "Shared zone identity and screen-reader label registered across every bridged world."),
                    ("priority / as_tag", "i32 = 0, ElementTag = Div", "Collision tie-break priority and semantic HTML tag shared across bridged worlds."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"bridge_drop_zone!(AgendaDropZone {
    (Ticket, accepts_ticket, on_drop_ticket),
    (Person, accepts_person, on_drop_person),
    (Blocker, accepts_blocker, on_drop_blocker),
});

DndProvider::<Ticket> {
    DndProvider::<Person> {
        DndProvider::<Blocker> {
            AgendaDropZone {
                label: "Standup agenda",
                accepts_ticket: move |q: DropQuery<Ticket>| !already_on_agenda(q.payload.id),
                on_drop_ticket: move |o: DropOutcome<Ticket>| discuss(o.payload),
                on_drop_person: move |o: DropOutcome<Person>| update_from(o.payload),
                on_drop_blocker: move |o: DropOutcome<Blocker>| flag_blocker(o.payload),
                "Drop a ticket, teammate, or blocker"
            }
            BridgeDropZone::<Ticket, Person> {
                label: "Pairing",
                on_drop_a: move |o: DropOutcome<Ticket>| pair_ticket(o.payload),
                on_drop_b: move |o: DropOutcome<Person>| pair_person(o.payload),
                "Pair ticket + teammate"
            }
        }
    }
}"#;

#[derive(Clone, PartialEq)]
struct Ticket {
    id: u32,
    key: &'static str,
    title: &'static str,
}

#[derive(Clone, PartialEq)]
struct Person {
    id: u32,
    name: &'static str,
    role: &'static str,
}

#[derive(Clone, PartialEq)]
struct Blocker {
    id: u32,
    code: &'static str,
    summary: &'static str,
}

#[derive(Clone, PartialEq)]
enum AgendaItem {
    Discuss(Ticket),
    Update(Person),
    Flag(Blocker),
}

bridge_drop_zone!(AgendaDropZone {
    (Ticket, accepts_ticket, on_drop_ticket),
    (Person, accepts_person, on_drop_person),
    (Blocker, accepts_blocker, on_drop_blocker),
});

#[component]
fn StandupDemo() -> Element {
    let mut tickets = use_signal(|| {
        vec![
            Ticket {
                id: 1,
                key: "DND-41",
                title: "Ghost lags on touch",
            },
            Ticket {
                id: 2,
                key: "DND-45",
                title: "Rects stale after resize",
            },
            Ticket {
                id: 3,
                key: "DND-52",
                title: "Keyboard skips columns",
            },
            Ticket {
                id: 4,
                key: "DND-57",
                title: "Autoscroll overshoots",
            },
        ]
    });
    let mut people = use_signal(|| {
        vec![
            Person {
                id: 1,
                name: "Mara",
                role: "core",
            },
            Person {
                id: 2,
                name: "Theo",
                role: "web",
            },
            Person {
                id: 3,
                name: "Iris",
                role: "a11y",
            },
            Person {
                id: 4,
                name: "Sam",
                role: "docs",
            },
        ]
    });
    let mut blockers = use_signal(|| {
        vec![
            Blocker {
                id: 1,
                code: "CI-12",
                summary: "WASM cache miss",
            },
            Blocker {
                id: 2,
                code: "QA-08",
                summary: "Safari touch scroll",
            },
            Blocker {
                id: 3,
                code: "SEC-3",
                summary: "CSP nonce header",
            },
        ]
    });
    let mut agenda = use_signal(Vec::<AgendaItem>::new);
    let mut pair_ticket = use_signal(|| None::<Ticket>);
    let mut pair_person = use_signal(|| None::<Person>);
    let mut shipped = use_signal(Vec::<&'static str>::new);
    let mut out = use_signal(Vec::<&'static str>::new);
    let mut resolved = use_signal(Vec::<&'static str>::new);

    let chip = "inline-flex cursor-grab select-none items-center gap-1.5 rounded-md border px-2.5 py-1 text-[12px] font-medium shadow-[0_1px_2px_rgba(9,9,11,0.04)] transition active:cursor-grabbing data-dragging:opacity-40";
    let own_zone = "mt-3 grid min-h-10 place-items-center rounded-md border border-dashed border-zinc-300 bg-zinc-50/70 px-3 py-2 text-[11.5px] font-medium text-zinc-400 transition data-active:border-blue-400 data-active:text-zinc-600 data-over:border-solid data-over:border-blue-600 data-over:bg-blue-50 data-over:text-blue-700 dark:border-zinc-700 dark:bg-zinc-950/60 dark:text-zinc-500 dark:data-active:border-blue-500/70 dark:data-active:text-zinc-300 dark:data-over:border-blue-500 dark:data-over:bg-blue-950/60 dark:data-over:text-blue-300";
    let bridge_zone = "rounded-lg border border-dashed border-zinc-300 bg-white p-3 transition data-active:border-blue-400 data-active:bg-blue-50/40 data-over:border-solid data-over:border-blue-600 data-over:bg-blue-50/80 dark:border-zinc-700 dark:bg-zinc-900 dark:data-active:border-blue-500/70 dark:data-active:bg-blue-950/30 dark:data-over:border-blue-500 dark:data-over:bg-blue-950/60";

    rsx! {
        DndProvider::<Ticket> {
            DndProvider::<Person> {
                DndProvider::<Blocker> {
                    LiveRegion::<Ticket> {}
                    LiveRegion::<Person> {}
                    LiveRegion::<Blocker> {}
                    div { class: "grid gap-3 sm:grid-cols-3",
                        div { class: "{PANEL} p-3",
                            div { class: "flex items-center justify-between",
                                p { class: "text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                                    "Open tickets"
                                }
                                code { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500", "Ticket" }
                            }
                            div { class: "mt-2.5 flex flex-wrap gap-1.5",
                                for t in tickets.read().clone() {
                                    Draggable::<Ticket> {
                                        key: "{t.id}",
                                        payload: t.clone(),
                                        label: t.key,
                                        class: "{chip} border-emerald-200 bg-emerald-50 text-emerald-800 hover:border-emerald-300 dark:border-emerald-800/80 dark:bg-emerald-950/60 dark:text-emerald-300 dark:hover:border-emerald-700",
                                        span { class: "font-mono text-[11px]", "{t.key}" }
                                    }
                                }
                                if tickets.read().is_empty() {
                                    p { class: "py-1 text-[12px] text-zinc-400 dark:text-zinc-500", "All shipped." }
                                }
                            }
                            DropZone::<Ticket> {
                                label: "Shipped",
                                on_drop: move |o: DropOutcome<Ticket>| {
                                    tickets.write().retain(|t| t.id != o.payload.id);
                                    shipped.write().push(o.payload.key);
                                },
                                class: own_zone,
                                if shipped.read().is_empty() {
                                    span { "Shipped" }
                                } else {
                                    span { class: "font-mono text-[11px] text-emerald-700 dark:text-emerald-400",
                                        {format!("Shipped: {}", shipped.read().join(", "))}
                                    }
                                }
                            }
                        }
                        div { class: "{PANEL} p-3",
                            div { class: "flex items-center justify-between",
                                p { class: "text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                                    "Team"
                                }
                                code { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500", "Person" }
                            }
                            div { class: "mt-2.5 flex flex-wrap gap-1.5",
                                for p in people.read().clone() {
                                    Draggable::<Person> {
                                        key: "{p.id}",
                                        payload: p.clone(),
                                        label: p.name,
                                        class: "{chip} border-blue-200 bg-blue-50 text-blue-800 hover:border-blue-300 dark:border-blue-800/80 dark:bg-blue-950/60 dark:text-blue-300 dark:hover:border-blue-700",
                                        "{p.name}"
                                        span { class: "font-mono text-[10px] opacity-60", "{p.role}" }
                                    }
                                }
                                if people.read().is_empty() {
                                    p { class: "py-1 text-[12px] text-zinc-400 dark:text-zinc-500", "Everyone's out." }
                                }
                            }
                            DropZone::<Person> {
                                label: "Out today",
                                on_drop: move |o: DropOutcome<Person>| {
                                    people.write().retain(|p| p.id != o.payload.id);
                                    out.write().push(o.payload.name);
                                },
                                class: own_zone,
                                if out.read().is_empty() {
                                    span { "Out today" }
                                } else {
                                    span { class: "font-mono text-[11px] text-blue-700 dark:text-blue-400",
                                        {format!("Out: {}", out.read().join(", "))}
                                    }
                                }
                            }
                        }
                        div { class: "{PANEL} p-3",
                            div { class: "flex items-center justify-between",
                                p { class: "text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                                    "Blockers"
                                }
                                code { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500", "Blocker" }
                            }
                            div { class: "mt-2.5 flex flex-wrap gap-1.5",
                                for b in blockers.read().clone() {
                                    Draggable::<Blocker> {
                                        key: "{b.id}",
                                        payload: b.clone(),
                                        label: b.code,
                                        class: "{chip} border-rose-200 bg-rose-50 text-rose-700 dark:border-rose-800 dark:bg-rose-950/60 dark:text-rose-300",
                                        span { class: "font-mono text-[11px]", "{b.code}" }
                                    }
                                }
                                if blockers.read().is_empty() {
                                    p { class: "py-1 text-[12px] text-zinc-400 dark:text-zinc-500", "Clear skies." }
                                }
                            }
                            DropZone::<Blocker> {
                                label: "Resolved",
                                on_drop: move |o: DropOutcome<Blocker>| {
                                    blockers.write().retain(|b| b.id != o.payload.id);
                                    resolved.write().push(o.payload.code);
                                },
                                class: own_zone,
                                if resolved.read().is_empty() {
                                    span { "Resolved" }
                                } else {
                                    span { class: "font-mono text-[11px] text-rose-700 dark:text-rose-300",
                                        {format!("Resolved: {}", resolved.read().join(", "))}
                                    }
                                }
                            }
                        }
                    }

                    div { class: "mt-3 grid gap-3 sm:grid-cols-2",
                        AgendaDropZone {
                            label: "Standup agenda",
                            accepts_ticket: move |q: DropQuery<Ticket>| {
                                !agenda
                                    .read()
                                    .iter()
                                    .any(|i| matches!(i, AgendaItem::Discuss(x) if x.id == q.payload.id))
                            },
                            accepts_person: move |q: DropQuery<Person>| {
                                !agenda
                                    .read()
                                    .iter()
                                    .any(|i| matches!(i, AgendaItem::Update(x) if x.id == q.payload.id))
                            },
                            accepts_blocker: move |q: DropQuery<Blocker>| {
                                !agenda
                                    .read()
                                    .iter()
                                    .any(|i| matches!(i, AgendaItem::Flag(x) if x.id == q.payload.id))
                            },
                            on_drop_ticket: move |o: DropOutcome<Ticket>| {
                                agenda.write().push(AgendaItem::Discuss(o.payload));
                            },
                            on_drop_person: move |o: DropOutcome<Person>| {
                                agenda.write().push(AgendaItem::Update(o.payload));
                            },
                            on_drop_blocker: move |o: DropOutcome<Blocker>| {
                                agenda.write().push(AgendaItem::Flag(o.payload));
                            },
                            class: "dnd-rejectable {bridge_zone}",
                            div { class: "flex items-center justify-between gap-2",
                                p { class: "text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                                    "Standup agenda"
                                }
                                code { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500", "bridge_drop_zone! (3 worlds)" }
                            }
                            if agenda.read().is_empty() {
                                p { class: "mt-2 py-2 text-center text-[12.5px] text-zinc-400 dark:text-zinc-500",
                                    "Drop a ticket, teammate, or blocker"
                                }
                            } else {
                                ol { class: "mt-2 space-y-1",
                                    for (ix, item) in agenda.read().iter().enumerate() {
                                        li {
                                            key: "{ix}",
                                            class: "flex items-baseline gap-2.5 rounded-md border border-zinc-200 bg-zinc-50/60 px-2.5 py-1.5 text-[12.5px] dark:border-zinc-800 dark:bg-zinc-950/60",
                                            code { class: "text-[10.5px] tabular-nums text-zinc-400 dark:text-zinc-500",
                                                {format!("{:02}", ix + 1)}
                                            }
                                            match item {
                                                AgendaItem::Discuss(t) => rsx! {
                                                    span { class: "font-mono text-[11px] font-medium text-emerald-700 dark:text-emerald-400", "{t.key}" }
                                                    span { class: "text-zinc-700 dark:text-zinc-300", "{t.title}" }
                                                },
                                                AgendaItem::Update(p) => rsx! {
                                                    span { class: "font-medium text-blue-700 dark:text-blue-400", "{p.name}" }
                                                    span { class: "text-zinc-600 dark:text-zinc-400", "gives an update" }
                                                },
                                                AgendaItem::Flag(b) => rsx! {
                                                    span { class: "font-mono text-[11px] font-medium text-rose-700 dark:text-rose-300", "{b.code}" }
                                                    span { class: "text-zinc-700 dark:text-zinc-300", "{b.summary}" }
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        BridgeDropZone::<Ticket, Person> {
                            label: "Pairing",
                            on_drop_a: move |o: DropOutcome<Ticket>| pair_ticket.set(Some(o.payload)),
                            on_drop_b: move |o: DropOutcome<Person>| pair_person.set(Some(o.payload)),
                            class: bridge_zone,
                            div { class: "flex items-center justify-between gap-2",
                                p { class: "text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                                    "Pairing"
                                }
                                code { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500", "BridgeDropZone<Ticket, Person>" }
                            }
                            if pair_ticket().is_none() && pair_person().is_none() {
                                p { class: "mt-2 py-2 text-center text-[12.5px] text-zinc-400 dark:text-zinc-500",
                                    "Drop a ticket + teammate to pair (ignores blockers)"
                                }
                            } else {
                                div { class: "mt-2 flex flex-wrap items-center gap-2 rounded-md border border-zinc-200 bg-zinc-50/60 px-2.5 py-2 text-[12.5px] dark:border-zinc-800 dark:bg-zinc-950/60",
                                    if let Some(t) = pair_ticket() {
                                        span { class: "font-mono text-[11px] font-medium text-emerald-700 dark:text-emerald-400", "{t.key}" }
                                        span { class: "text-zinc-700 dark:text-zinc-300", "{t.title}" }
                                    } else {
                                        span { class: "text-zinc-400 dark:text-zinc-500", "Any ticket" }
                                    }
                                    span { class: "text-zinc-400 dark:text-zinc-500", "·" }
                                    if let Some(p) = pair_person() {
                                        span { class: "font-medium text-blue-700 dark:text-blue-400", "{p.name}" }
                                    } else {
                                        span { class: "text-zinc-400 dark:text-zinc-500", "Any teammate" }
                                    }
                                }
                            }
                        }
                    }

                    DragOverlay::<Ticket> {
                        settle: gallery_settle(),
                        class: "pointer-events-none inline-flex items-center gap-1.5 rounded-md border border-emerald-400 bg-emerald-50 px-2.5 py-1 font-mono text-[11px] font-semibold text-emerald-900 shadow-lg dark:border-emerald-600 dark:bg-emerald-950 dark:text-emerald-200",
                        render: move |t: Ticket| rsx! { "{t.key}" },
                    }
                    DragOverlay::<Person> {
                        settle: gallery_settle(),
                        class: "pointer-events-none inline-flex items-center gap-1.5 rounded-md border border-blue-400 bg-blue-50 px-2.5 py-1 text-[12px] font-semibold text-blue-900 shadow-lg dark:border-blue-600 dark:bg-blue-950 dark:text-blue-200",
                        render: move |p: Person| rsx! { "{p.name}" },
                    }
                    DragOverlay::<Blocker> {
                        settle: gallery_settle(),
                        class: "pointer-events-none inline-flex items-center gap-1.5 rounded-md border border-rose-200 bg-rose-50 px-2.5 py-1 font-mono text-[11px] font-semibold text-rose-700 shadow-lg dark:border-rose-800 dark:bg-rose-950 dark:text-rose-300",
                        render: move |b: Blocker| rsx! { "{b.code}" },
                    }
                }
            }
        }
    }
}
