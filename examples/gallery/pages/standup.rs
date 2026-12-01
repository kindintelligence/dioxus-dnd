//! Standup: two independent DndProvider worlds bridged by BridgeDropZone.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn StandupPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Standup",
            primitive: "BridgeDropZone<A, B>",
            summary: "Register one shared drop target across two independent DndProvider payload worlds.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag tickets or teammates into the shared agenda tray",
            StandupDemo {}
        }
        ApiSection {
            PropsTable {
                title: "BridgeDropZone<A, B>",
                rows: vec![
                    ("id", "Option<ZoneId>", "Shared zone identity registered in both worlds."),
                    ("label", "Option<String>", "Accessible name announced in both worlds."),
                    ("accepts_a / accepts_b", "Option<Callback<_, bool>>", "Independent acceptance filters per payload world."),
                    ("on_drop_a / on_drop_b", "EventHandler<DropOutcome<_>>", "Typed drop handlers; no downcasting required."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"DndProvider::<Ticket> {
    DndProvider::<Person> {
        BridgeDropZone::<Ticket, Person> {
            label: "Standup agenda",
            on_drop_a: move |o: DropOutcome<Ticket>| discuss(o.payload),
            on_drop_b: move |o: DropOutcome<Person>| update_from(o.payload),
            accepts_a: move |t: Ticket| !t.done,
            "Drop a ticket or a teammate"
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
enum AgendaItem {
    Discuss(Ticket),
    Update(Person),
}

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
    let mut agenda = use_signal(Vec::<AgendaItem>::new);
    let mut shipped = use_signal(Vec::<&'static str>::new);
    let mut out = use_signal(Vec::<&'static str>::new);

    let chip = "inline-flex cursor-grab select-none items-center gap-1.5 rounded-md border px-2.5 py-1 text-[12px] font-medium shadow-[0_1px_2px_rgba(9,9,11,0.04)] transition active:cursor-grabbing data-dragging:opacity-40";
    let own_zone = "mt-3 grid min-h-10 place-items-center rounded-md border border-dashed border-zinc-300 bg-zinc-50/70 px-3 py-2 text-[11.5px] font-medium text-zinc-400 transition data-active:border-blue-400 data-active:text-zinc-600 data-over:border-solid data-over:border-blue-600 data-over:bg-blue-50 data-over:text-blue-700 dark:border-zinc-700 dark:bg-zinc-950/60 dark:text-zinc-500 dark:data-active:border-blue-500/70 dark:data-active:text-zinc-300 dark:data-over:border-blue-500 dark:data-over:bg-blue-950/60 dark:data-over:text-blue-300";

    rsx! {
        DndProvider::<Ticket> {
            DndProvider::<Person> {
                LiveRegion::<Ticket> {}
                LiveRegion::<Person> {}
                div { class: "grid gap-3 sm:grid-cols-2",
                    div { class: "{PANEL} p-3",
                        div { class: "flex items-center justify-between",
                            p { class: "text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                                "Open tickets"
                            }
                            code { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500", "Provider<Ticket>" }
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
                            code { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500", "Provider<Person>" }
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
                }
                BridgeDropZone::<Ticket, Person> {
                    label: "Standup agenda",
                    on_drop_a: move |o: DropOutcome<Ticket>| {
                        let mut a = agenda.write();
                        if !a.iter().any(|i| matches!(i, AgendaItem::Discuss(t) if t.id == o.payload.id)) {
                            a.push(AgendaItem::Discuss(o.payload));
                        }
                    },
                    on_drop_b: move |o: DropOutcome<Person>| {
                        let mut a = agenda.write();
                        if !a.iter().any(|i| matches!(i, AgendaItem::Update(p) if p.id == o.payload.id)) {
                            a.push(AgendaItem::Update(o.payload));
                        }
                    },
                    class: "mt-3 rounded-lg border border-dashed border-zinc-300 bg-white p-3 transition data-active:border-blue-400 data-active:bg-blue-50/40 data-over:border-solid data-over:border-blue-600 data-over:bg-blue-50/80 dark:border-zinc-700 dark:bg-zinc-900 dark:data-active:border-blue-500/70 dark:data-active:bg-blue-950/30 dark:data-over:border-blue-500 dark:data-over:bg-blue-950/60",
                    div { class: "flex items-center justify-between",
                        p { class: "text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                            "Standup agenda"
                        }
                        code { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500", "BridgeDropZone<Ticket, Person>" }
                    }
                    if agenda.read().is_empty() {
                        p { class: "mt-2 py-2 text-center text-[12.5px] text-zinc-400 dark:text-zinc-500",
                            "Drop a ticket or a teammate here"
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
                                    }
                                }
                            }
                        }
                    }
                }
                DragOverlay::<Ticket> {
                    settle: gallery_settle(),
                    class: "pointer-events-none inline-flex items-center gap-1.5 rounded-md border border-emerald-400 bg-emerald-50 px-2.5 py-1 font-mono text-[11px] font-semibold text-emerald-900 shadow-lg dark:border-emerald-600 dark:bg-emerald-950 dark:text-emerald-200",
                    TicketGhost {}
                }
                DragOverlay::<Person> {
                    settle: gallery_settle(),
                    class: "pointer-events-none inline-flex items-center gap-1.5 rounded-md border border-blue-400 bg-blue-50 px-2.5 py-1 text-[12px] font-semibold text-blue-900 shadow-lg dark:border-blue-600 dark:bg-blue-950 dark:text-blue-200",
                    PersonGhost {}
                }
            }
        }
    }
}

#[component]
fn TicketGhost() -> Element {
    let dnd = use_dnd::<Ticket>();
    rsx! {
        if let Some(t) = dnd.payload() {
            "{t.key}"
        }
    }
}

#[component]
fn PersonGhost() -> Element {
    let dnd = use_dnd::<Person>();
    rsx! {
        if let Some(p) = dnd.payload() {
            "{p.name}"
        }
    }
}
