//! Archive: 10,000-row virtualized list with dynamic DropZone registration.

use std::collections::HashMap;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn ArchivePage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Archive",
            primitive: "AutoScroll · onvisible",
            summary: "Mount only the visible DropZone slice across 10,000 rows with live auto-scroll.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag a tag chip onto any row, or hold near the top/bottom edge to scroll",
            ArchiveDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Virtualization hooks",
                rows: vec![
                    ("AutoScroll::trigger", "AutoScrollTrigger::External(Point)", "Drives edge auto-scroll when the Draggable starts outside the scroll container."),
                    ("AutoScroll::on_scroll", "EventHandler<Point>", "Updates window scroll_top during edge auto-scrolling."),
                    ("DropZone::id", "ZoneId::new(BASE + ix)", "Stable index-derived id for recycled row mounts."),
                    ("onvisible", "VisibleEvent", "Resyncs scroll_top when rows cross the viewport clip."),
                    ("use_rect_refresh()", "-> RectRefresh", "Triggers geometry refresh for custom scroll containers."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"// Isolate dnd.pointer() in a thin wrapper so 120Hz moves do not re-render chips or rows.
#[component]
fn DragAutoScroll(mut scroll_top: Signal<f64>, children: Element) -> Element {
    let dnd = use_dnd::<Tag>();
    let trigger = if dnd.dragging() && dnd.mode().is_pointer() {
        AutoScrollTrigger::External(dnd.pointer())
    } else {
        AutoScrollTrigger::Auto
    };
    rsx! {
        AutoScroll {
            trigger,
            style: "height: 340px; overflow-y: auto;",
            on_scroll: move |offset: Point| scroll_top.set(offset.y),
            {children}
        }
    }
}

DragAutoScroll {
    scroll_top,
    RowSlice { first, last, scroll_top, tagged }
}"#;

const ROWS: usize = 10_000;
const ROW_H: f64 = 40.0;
const VIEW_H: f64 = 340.0;
const BUFFER: usize = 6;
const ROW_BASE: u32 = 20_000;

const DEPARTMENTS: [&str; 8] = [
    "Cartography",
    "Botany",
    "Acquisitions",
    "Restoration",
    "Field notes",
    "Correspondence",
    "Instruments",
    "Expeditions",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArchiveTag {
    Urgent,
    Review,
    Digitize,
}

impl ArchiveTag {
    const ALL: [Self; 3] = [Self::Urgent, Self::Review, Self::Digitize];

    fn label(self) -> &'static str {
        match self {
            Self::Urgent => "Urgent",
            Self::Review => "Review",
            Self::Digitize => "Digitize",
        }
    }

    fn badge_class(self) -> &'static str {
        match self {
            Self::Urgent => "bg-rose-600 text-white",
            Self::Review => "bg-amber-500 text-white",
            Self::Digitize => "bg-blue-600 text-white",
        }
    }
}

#[component]
fn ArchiveDemo() -> Element {
    let scroll_top = use_signal(|| 0.0f64);
    let tagged = use_signal(HashMap::<usize, ArchiveTag>::new);
    let status = use_signal(String::new);

    rsx! {
        DndProvider::<ArchiveTag> {
            LiveRegion::<ArchiveTag> {}
            ArchiveWorkspace { scroll_top, tagged, status }
            ArchiveDragOverlay {}
        }
    }
}

#[component]
fn ArchiveDragOverlay() -> Element {
    let dnd = use_dnd::<ArchiveTag>();
    let mut last_grab = use_hook(|| CopyValue::new(Point::default()));
    if dnd.dragging() {
        last_grab.set(dnd.grab());
    }
    let grab = last_grab();
    let offset_style = format!(
        "margin-left: {}px; margin-top: {}px;",
        grab.x + 14.0,
        grab.y + 10.0
    );
    rsx! {
        DragOverlay::<ArchiveTag> {
            style: offset_style,
            class: "pointer-events-none",
            render: move |tag: ArchiveTag| rsx! {
                span { class: "inline-block rounded-md px-2.5 py-1 text-[12px] font-medium shadow-lg ring-1 ring-black/10 {tag.badge_class()}",
                    "{tag.label()}"
                }
            },
        }
    }
}

#[component]
fn ArchiveWorkspace(
    scroll_top: Signal<f64>,
    tagged: Signal<HashMap<usize, ArchiveTag>>,
    status: Signal<String>,
) -> Element {
    let mut container = use_signal(|| None::<std::rc::Rc<dioxus::html::MountedData>>);

    let first = ((scroll_top() / ROW_H) as usize).saturating_sub(BUFFER);
    let visible = (VIEW_H / ROW_H).ceil() as usize + 2 * BUFFER;
    let last = (first + visible).min(ROWS);

    rsx! {
        div { class: "mx-auto w-full max-w-2xl",
            div { class: "mb-3 flex flex-wrap items-center justify-between gap-2",
                div { class: "flex flex-wrap items-center gap-1.5",
                    for tag in ArchiveTag::ALL {
                        Draggable::<ArchiveTag> {
                            key: "{tag.label()}",
                            payload: tag,
                            label: tag.label(),
                            class: "cursor-grab select-none rounded-md px-2.5 py-1 text-[12px] font-medium shadow-xs transition active:cursor-grabbing data-dragging:opacity-40 {tag.badge_class()}",
                            "{tag.label()}"
                        }
                    }
                    if !status.read().is_empty() {
                        span { class: "ml-1 font-mono text-[11px] text-zinc-500 dark:text-zinc-400", "{status}" }
                    }
                }
                MountedCounter { window: last - first }
            }
            div {
                onmounted: move |evt: Event<dioxus::html::MountedData>| {
                    container.set(Some(evt.data()));
                },
                ArchiveAutoScroll {
                    scroll_top,
                    ArchiveRowSlice {
                        first,
                        last,
                        scroll_top,
                        tagged,
                        status,
                        container,
                    }
                }
            }
        }
    }
}

#[component]
fn ArchiveAutoScroll(mut scroll_top: Signal<f64>, children: Element) -> Element {
    let dnd = use_dnd::<ArchiveTag>();
    // Tag chips start outside AutoScroll (so pointer capture keeps moves off the scroll div);
    // isolate dnd.pointer() here so pointer moves do not re-render the chips or row slice.
    let trigger = if dnd.dragging() && dnd.mode().is_pointer() {
        AutoScrollTrigger::External(dnd.pointer())
    } else {
        AutoScrollTrigger::Auto
    };

    rsx! {
        AutoScroll {
            trigger,
            class: "pr-2.5",
            style: "height: {VIEW_H}px; overflow-y: auto;",
            on_scroll: move |offset: Point| scroll_top.set(offset.y),
            {children}
        }
    }
}

#[component]
fn ArchiveRowSlice(
    first: usize,
    last: usize,
    mut scroll_top: Signal<f64>,
    mut tagged: Signal<HashMap<usize, ArchiveTag>>,
    mut status: Signal<String>,
    container: Signal<Option<std::rc::Rc<dioxus::html::MountedData>>>,
) -> Element {
    rsx! {
        div {
            class: "overflow-hidden rounded-lg border border-zinc-200 bg-white shadow-[0_1px_2px_rgba(9,9,11,0.03)] dark:border-zinc-800 dark:bg-zinc-900 dark:shadow-none",
            style: "position: relative; height: {ROWS as f64 * ROW_H}px;",
            role: "list",
            div {
                style: "position: absolute; top: 0; left: 0; width: 100%; transform: translateY({first as f64 * ROW_H}px);",
                for ix in first..last {
                    DropZone::<ArchiveTag> {
                        key: "{ix}",
                        id: ZoneId::new(ROW_BASE + ix as u32),
                        label: format!("Record {}", ix + 1),
                        on_drop: move |o: DropOutcome<ArchiveTag>| {
                            tagged.write().insert(ix, o.payload);
                            status.set(format!("{} → record {}", o.payload.label(), ix + 1));
                        },
                        class: "block border-b border-zinc-100 px-3.5 transition-colors hover:bg-zinc-50 data-over:bg-zinc-100 dark:border-zinc-800/80 dark:hover:bg-zinc-800/45 dark:data-over:bg-zinc-800",
                        style: "height: {ROW_H}px;",
                        role: "listitem",
                        aria_setsize: "{ROWS}",
                        aria_posinset: "{ix + 1}",
                        div {
                            class: "flex h-full items-center gap-3 text-[12.5px]",
                            onvisible: move |evt: VisibleEvent| {
                                let Ok(r) = evt.data().get_bounding_client_rect() else {
                                    return;
                                };
                                let row_y = r.origin.y;
                                spawn(async move {
                                    let Some(c) = container.peek().clone() else { return };
                                    if let Ok(cr) = c.get_client_rect().await {
                                        let s = (ix as f64 * ROW_H) - (row_y - cr.origin.y);
                                        scroll_top.set(s.max(0.0));
                                    }
                                });
                            },
                            span { class: "w-14 shrink-0 text-right font-mono text-[11px] tabular-nums text-zinc-400 dark:text-zinc-500",
                                {format!("{:05}", ix + 1)}
                            }
                            span { class: "min-w-0 flex-1 truncate text-zinc-700 dark:text-zinc-300",
                                {format!("Record of {}", DEPARTMENTS[ix % DEPARTMENTS.len()])}
                            }
                            if let Some(tag) = tagged.read().get(&ix).copied() {
                                span { class: "shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium {tag.badge_class()}",
                                    "{tag.label()}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn MountedCounter(window: usize) -> Element {
    let registry = use_zone_registry::<ArchiveTag>();
    let mounted = registry.records().len();
    rsx! {
        span { class: "font-mono text-[11px] tabular-nums text-zinc-500 dark:text-zinc-400",
            "{mounted} zones / 10,000 rows (window {window})"
        }
    }
}
