//! Mailbox: multi-select drag stacks with copy/move triage.

use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn MailboxPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Mailbox",
            primitive: "SelectableDraggable · Selection<K>",
            summary: "Build a multi-select stack with Cmd / Ctrl click and drag the selection as Vec<K>.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Check rows, click, Shift-click a range, or ⌘-click to multi-select, then drag to triage · ⌘ copies to Receipts",
            MailboxDemo {}
        }
        ApiSection {
            PropsTable {
                title: "SelectableDraggable<K>",
                rows: vec![
                    ("item", "K, required", "Item key added to Selection<K> and dragged as Vec<K>."),
                    ("selection", "Selection<K>, required", "Shared selection handle from use_selection::<K>()."),
                    ("ordered", "Option<SelectionOrder<K>>", "Shared O(1) visual item order enabling Shift-click contiguous range selection."),
                    ("zone", "Option<ZoneId>", "Source zone forwarded to DropOutcome::from."),
                    ("effect", "DropEffect = Move", "Base drop effect; modifiers override at release."),
                    ("as_tag", "ElementTag = Div", "Semantic HTML tag (e.g. ElementTag::Li or ElementTag::Tr) with zero wrapper divs."),
                    ("data-selected", "attribute", "Present while item is in selection."),
                ],
            }
            PropsTable {
                title: "Selection<K>",
                rows: vec![
                    ("click / click_in_order", "", "Single-select on click, toggle on Cmd / Ctrl click, range on Shift click."),
                    ("toggle / clear / is_selected", "", "Direct selection state control and queries (ideal for checkboxes)."),
                    ("SelectionCount::<K>", "component", "Built-in count badge for DragOverlay::<Vec<K>> and SortableOverlay::<K>."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"let mut selection = use_selection::<u32>();
let list = inbox.read().clone();
let ordered = SelectionOrder::from(list.iter().map(|m| m.id).collect::<Vec<_>>());

rsx! {
    DndProvider::<Vec<u32>> {
        for mail in list {
            SelectableDraggable::<u32> {
                key: "{mail.id}",
                as_tag: ElementTag::Li,
                item: mail.id,
                selection,
                ordered: ordered.clone(),
                NoDrag {
                    button { onclick: move |_| selection.toggle(mail.id), "Select" }
                }
                MailRow { mail }
            }
        }
        DropZone::<Vec<u32>> {
            label: "Receipts",
            on_drop: move |o: DropOutcome<Vec<u32>>| {
                if o.effect == DropEffect::Copy {
                    labeled.write().extend(o.payload);
                } else {
                    inbox.write().retain(|m| !o.payload.contains(&m.id));
                }
            },
        }
        DragOverlay::<Vec<u32>> {
            render: move |_| rsx! { SelectionCount::<u32> {} },
        }
    }
}"#;

#[derive(Clone, Copy, PartialEq)]
struct Email {
    id: u32,
    from: &'static str,
    subject: &'static str,
    time: &'static str,
    unread: bool,
}

fn messages(n: usize) -> String {
    if n == 1 {
        "1 message".to_string()
    } else {
        format!("{n} messages")
    }
}

#[component]
fn MailboxDemo() -> Element {
    use_context_provider(|| DndStrings {
        selection_count: Rc::new(messages),
        ..DndStrings::default()
    });
    let mut selection = use_selection::<u32>();
    let mut inbox = use_signal(|| {
        vec![
            Email {
                id: 1,
                from: "Stripe",
                subject: "Your March invoice is ready",
                time: "9:12",
                unread: true,
            },
            Email {
                id: 2,
                from: "Mara Chen",
                subject: "Re: offsite agenda",
                time: "8:47",
                unread: true,
            },
            Email {
                id: 3,
                from: "GitHub",
                subject: "dioxus-dnd v4.0-alpha released",
                time: "8:02",
                unread: false,
            },
            Email {
                id: 4,
                from: "Aeropress Club",
                subject: "Order #1180 has shipped",
                time: "7:31",
                unread: false,
            },
            Email {
                id: 5,
                from: "Linear",
                subject: "Weekly digest: 12 issues closed",
                time: "6:58",
                unread: false,
            },
        ]
    });
    let mut labeled = use_signal(HashSet::<u32>::new);
    let mut archived = use_signal(|| 0usize);
    let mut filed = use_signal(|| 0usize);
    let mut trashed = use_signal(|| 0usize);
    let mut status = use_signal(String::new);

    const TRIAGE_ZONE: &str = "flex items-center justify-between gap-2 rounded-lg border border-dashed border-zinc-300 bg-white px-3 py-2.5 text-[12.5px] font-medium text-zinc-700 transition data-active:border-blue-400 data-active:bg-blue-50/40 data-over:border-solid data-over:border-blue-600 data-over:bg-blue-50 data-over:text-blue-950 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300 dark:data-active:border-blue-500/70 dark:data-active:bg-blue-950/30 dark:data-over:border-blue-500 dark:data-over:bg-blue-950/60 dark:data-over:text-blue-200";

    rsx! {
        DndProvider::<Vec<u32>> {
            LiveRegion::<Vec<u32>> {}
            div { class: "grid grid-cols-1 gap-4 sm:grid-cols-3",
                div { class: "sm:col-span-2",
                    div { class: "mb-2 flex items-center justify-between px-0.5",
                        p { class: "text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                            "Inbox · {inbox.read().len()}"
                        }
                        if !selection.is_empty() {
                            button {
                                r#type: "button",
                                class: "rounded px-1.5 py-0.5 text-[11.5px] font-medium text-blue-600 transition hover:bg-blue-50 dark:text-blue-400 dark:hover:bg-blue-950/50",
                                onclick: move |_| selection.clear(),
                                "Clear {selection.len()} selected"
                            }
                        }
                    }
                    ul { class: "dnd-mailbox-list overflow-hidden rounded-lg border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900",
                        if inbox.read().is_empty() {
                            li { class: "py-8 text-center text-[12.5px] text-zinc-400 dark:text-zinc-500",
                                "Inbox zero"
                            }
                        }
                        {
                            let list = inbox.read().clone();
                            let ordered =
                                SelectionOrder::from(list.iter().map(|m| m.id).collect::<Vec<_>>());
                            rsx! {
                                for e in list {
                                    {
                                        let is_selected = selection.is_selected(&e.id);
                                        rsx! {
                                            SelectableDraggable::<u32> {
                                                key: "{e.id}",
                                                as_tag: ElementTag::Li,
                                                item: e.id,
                                                selection,
                                                ordered: ordered.clone(),
                                                label: e.subject,
                                                class: "block cursor-grab select-none border-b border-zinc-100 px-3 py-2.5 text-[13px] transition last:border-0 hover:bg-zinc-50 active:cursor-grabbing data-selected:bg-blue-50/80 data-dragging:opacity-40 dark:border-zinc-800/80 dark:hover:bg-zinc-800/60 dark:data-selected:bg-blue-950/50",
                                                div { class: "flex w-full items-center gap-2.5",
                                                    NoDrag {
                                                        class: "inline-flex shrink-0 items-center",
                                                        button {
                                                            r#type: "button",
                                                            role: "checkbox",
                                                            aria_checked: if is_selected { "true" } else { "false" },
                                                            aria_label: format!("Select {}", e.subject),
                                                            onclick: move |evt: MouseEvent| {
                                                                evt.stop_propagation();
                                                                selection.toggle(e.id);
                                                            },
                                                            class: if is_selected {
                                                                "grid h-4 w-4 shrink-0 place-items-center rounded-[4px] border border-zinc-900 bg-zinc-900 text-white transition dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950"
                                                            } else {
                                                                "grid h-4 w-4 shrink-0 place-items-center rounded-[4px] border border-zinc-300 bg-white text-transparent transition hover:border-zinc-400 dark:border-zinc-700 dark:bg-zinc-900 dark:hover:border-zinc-500"
                                                            },
                                                            svg {
                                                                class: "h-2.5 w-2.5",
                                                                "viewBox": "0 0 12 12",
                                                                fill: "none",
                                                                stroke: "currentColor",
                                                                "stroke-width": "2",
                                                                "stroke-linecap": "round",
                                                                "stroke-linejoin": "round",
                                                                "aria-hidden": "true",
                                                                path { d: "M2.5 6.2 5 8.7 9.5 3.5" }
                                                            }
                                                        }
                                                    }
                                                    span { class: if e.unread { "h-2 w-2 shrink-0 rounded-[2px] bg-blue-600 dark:bg-blue-500" } else { "h-2 w-2 shrink-0 rounded-[2px] bg-transparent" } }
                                                    span { class: if e.unread { "w-24 shrink-0 truncate font-semibold text-zinc-950 dark:text-zinc-50" } else { "w-24 shrink-0 truncate font-medium text-zinc-600 dark:text-zinc-400" },
                                                        "{e.from}"
                                                    }
                                                    span { class: if e.unread { "min-w-0 flex-1 truncate text-zinc-800 dark:text-zinc-200" } else { "min-w-0 flex-1 truncate text-zinc-500 dark:text-zinc-400" },
                                                        "{e.subject}"
                                                    }
                                                    if labeled.read().contains(&e.id) {
                                                        span { class: "shrink-0 rounded bg-emerald-50 px-1.5 py-0.5 text-[10px] font-medium text-emerald-700 ring-1 ring-emerald-200 dark:bg-emerald-950/60 dark:text-emerald-300 dark:ring-emerald-800",
                                                            "Receipts"
                                                        }
                                                    }
                                                    span { class: "shrink-0 font-mono text-[11px] tabular-nums text-zinc-400 dark:text-zinc-500",
                                                        "{e.time}"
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
                div { class: "flex flex-col gap-2",
                    p { class: "px-0.5 text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                        "Triage"
                    }
                    DropZone::<Vec<u32>> {
                        label: "Archive",
                        on_drop: move |o: DropOutcome<Vec<u32>>| {
                            let n = o.payload.len();
                            inbox.write().retain(|e| !o.payload.contains(&e.id));
                            selection.clear();
                            archived += n;
                            status.set(format!("Archived {}.", messages(n)));
                        },
                        class: TRIAGE_ZONE,
                        span { "Archive" }
                        span { class: "min-w-5 rounded bg-zinc-100 px-1.5 py-0.5 text-center font-mono text-[10.5px] font-medium tabular-nums text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300",
                            "{archived}"
                        }
                    }
                    DropZone::<Vec<u32>> {
                        label: "Receipts",
                        on_drop: move |o: DropOutcome<Vec<u32>>| {
                            let n = o.payload.len();
                            if o.effect == DropEffect::Copy {
                                labeled.write().extend(o.payload.iter().copied());
                                selection.clear();
                                status.set(format!("Copied {} to Receipts.", messages(n)));
                            } else {
                                inbox.write().retain(|e| !o.payload.contains(&e.id));
                                selection.clear();
                                filed += n;
                                status.set(format!("Moved {} to Receipts.", messages(n)));
                            }
                        },
                        class: TRIAGE_ZONE,
                        span {
                            "Receipts"
                            span { class: "ml-1.5 font-mono text-[10px] font-normal text-zinc-400 dark:text-zinc-500",
                                "⌘ copy"
                            }
                        }
                        span { class: "min-w-5 rounded bg-zinc-100 px-1.5 py-0.5 text-center font-mono text-[10.5px] font-medium tabular-nums text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300",
                            "{filed}"
                        }
                    }
                    DropZone::<Vec<u32>> {
                        label: "Trash",
                        on_drop: move |o: DropOutcome<Vec<u32>>| {
                            let n = o.payload.len();
                            inbox.write().retain(|e| !o.payload.contains(&e.id));
                            labeled.write().retain(|id| !o.payload.contains(id));
                            selection.clear();
                            trashed += n;
                            status.set(format!("Deleted {}.", messages(n)));
                        },
                        class: TRIAGE_ZONE,
                        span { "Trash" }
                        span { class: "min-w-5 rounded bg-zinc-100 px-1.5 py-0.5 text-center font-mono text-[10.5px] font-medium tabular-nums text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300",
                            "{trashed}"
                        }
                    }
                    if !status.read().is_empty() {
                        p { class: "mt-auto px-0.5 pt-1 text-[11.5px] text-zinc-500 dark:text-zinc-400",
                            "{status}"
                        }
                    }
                }
            }
            MailboxDragOverlay { inbox }
        }
    }
}

#[component]
fn MailboxDragOverlay(inbox: Signal<Vec<Email>>) -> Element {
    let dnd = use_dnd::<Vec<u32>>();
    let mut last_grab = use_hook(|| CopyValue::new(Point::default()));
    if dnd.dragging() {
        last_grab.set(dnd.grab());
    }
    let grab = last_grab();
    let anchor_style = format!(
        "margin-left: {}px; margin-top: {}px;",
        grab.x - 24.0,
        grab.y - 18.0
    );

    rsx! {
        DragOverlay::<Vec<u32>> {
            settle: gallery_settle(),
            style: anchor_style,
            class: "pointer-events-none",
            render: move |ids: Vec<u32>| {
                let lead = ids
                    .first()
                    .and_then(|id| inbox.read().iter().copied().find(|e| e.id == *id));
                let stacked = ids.len() > 1;
                let card_cls = if stacked {
                    "dnd-mail-ghost dnd-mail-ghost-stack px-3 py-2"
                } else {
                    "dnd-mail-ghost px-3 py-2"
                };
                rsx! {
                    div { class: card_cls,
                        div { class: "flex items-center gap-2.5",
                            GripIcon {}
                            div { class: "min-w-0 flex-1",
                                if let Some(email) = lead {
                                    div { class: "truncate text-[12.5px] font-medium leading-tight",
                                        "{email.from}"
                                    }
                                    div { class: "mt-0.5 truncate text-[11px] leading-tight text-zinc-500 dark:text-zinc-400",
                                        "{email.subject}"
                                    }
                                } else {
                                    div { class: "truncate text-[12.5px] font-medium leading-tight",
                                        "Mail stack"
                                    }
                                }
                            }
                            span { class: "shrink-0 rounded-md bg-blue-600 px-1.5 py-0.5 font-mono text-[10px] font-semibold tabular-nums text-white dark:bg-blue-500",
                                SelectionCount::<u32> {}
                            }
                        }
                    }
                }
            },
        }
    }
}
