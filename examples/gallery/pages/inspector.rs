//! Inspector: two-column DevTools workbench for CollisionStrategy, HoverRetention,
//! DndDebugOverlay, and DndProvider::on_event.

use dioxus::prelude::*;
use dioxus_dnd::core::{Collision, CollisionRequest};
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn InspectorPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Inspector",
            primitive: "DndDebugOverlay · on_event",
            summary: "Switch collision strategies and hover retention live, toggle the zone debug overlay, and stream DndEvent notifications.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag tokens through the gaps between zones to compare collision and retention modes",
            InspectorDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Collision, Debug & Monitoring",
                rows: vec![
                    ("ReleasePolicy::strategy", "CollisionStrategy", "PointerWithin, ClosestCenter, ClosestCorners, or RectIntersection."),
                    ("ReleasePolicy::first_match", "Vec<CollisionStrategy>", "Tries exact hits in listed order before proximity recovery fallback."),
                    ("CollisionDetector::Fn / Custom", "fn(CollisionRequest<T>) -> Vec<Collision>", "Pure function or Dioxus Callback custom detector ranking ZoneCandidates by score (lower wins)."),
                    ("CollisionRequest<T>", "pointer, active_rect, payload, candidates, max_distance", "Input snapshot passed to custom CollisionDetector implementations."),
                    ("ReleasePolicy::with_retention", "HoverRetention", "Exact clears hover outside zones; Sticky holds the last zone across misses within recovery_radius (48px default)."),
                    ("DropZone { priority, data-rejected }", "i32 = 0, attr", "Higher priority wins overlap ties; data-rejected lights on refused hovers."),
                    ("DndDebugOverlay<T>", "component", "Click-through overlay drawing registered zone rects, ids, acceptance, and hover state."),
                    ("DndProvider { on_event } / use_dnd_monitor<T>", "DndEvent<T>", "Subscribes to Started, Moved, TargetChanged, Dropped, and Cancelled events."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"fn horizontal_band(req: CollisionRequest<Token>) -> Vec<Collision> {
    if !req.pointer.is_finite() { return Vec::new(); }
    let pad_y = req.max_distance.max(0.0);
    let pad_x = pad_y.max(24.0);
    let mut hits: Vec<Collision> = req.candidates.iter()
        .filter(|c| {
            c.rect.is_finite()
                && req.pointer.y >= c.rect.y - pad_y
                && req.pointer.y <= c.rect.y + c.rect.height + pad_y
                && req.pointer.x >= c.rect.x - pad_x
                && req.pointer.x <= c.rect.x + c.rect.width + pad_x
        })
        .map(|c| {
            let cx = c.rect.x + c.rect.width * 0.5;
            Collision::new(c.id, (req.pointer.x - cx).abs())
        })
        .collect();
    hits.sort_by(|a, b| a.score.total_cmp(&b.score));
    hits
}

let release = ReleasePolicy::<Token>::default()
    .with_collision(CollisionDetector::Fn(horizontal_band))
    .with_retention(HoverRetention::Sticky);

DndProvider::<Token> {
    release,
    on_event: move |ev: DndEvent<Token>| log_event(ev),
    if debug_on() {
        DndDebugOverlay::<Token> {}
    }
    // Draggables + DropZones (style refusals with data-rejected:...)
    DragOverlay::<Token> {
        render: move |tok: Token| rsx! { "{tok.label()}" },
    }
}"#;

const ZONE_A: ZoneId = ZoneId::new(7501);
const ZONE_B: ZoneId = ZoneId::new(7502);
const ZONE_C: ZoneId = ZoneId::new(7503);

fn zone_label(id: ZoneId) -> &'static str {
    if id == ZONE_A {
        "Zone A"
    } else if id == ZONE_B {
        "Zone B"
    } else if id == ZONE_C {
        "Zone C"
    } else {
        "Zone"
    }
}

fn horizontal_band_collision(req: CollisionRequest<Token>) -> Vec<Collision> {
    if !req.pointer.is_finite() {
        return Vec::new();
    }
    let pad_y = if req.max_distance.is_finite() && req.max_distance > 0.0 {
        req.max_distance
    } else {
        0.0
    };
    let pad_x = pad_y.max(24.0);
    let mut hits: Vec<Collision> = req
        .candidates
        .iter()
        .filter(|c| {
            c.rect.is_finite()
                && req.pointer.y >= c.rect.y - pad_y
                && req.pointer.y <= c.rect.y + c.rect.height + pad_y
                && req.pointer.x >= c.rect.x - pad_x
                && req.pointer.x <= c.rect.x + c.rect.width + pad_x
        })
        .map(|c| {
            let cx = c.rect.x + c.rect.width * 0.5;
            Collision::new(c.id, (req.pointer.x - cx).abs())
        })
        .collect();
    hits.sort_by(|a, b| a.score.total_cmp(&b.score));
    hits
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InspectorCollision {
    PointerWithin,
    ClosestCenter,
    ClosestCorners,
    RectIntersection,
    FirstMatch,
    CustomFn,
}

impl InspectorCollision {
    const ALL: [(&'static str, Self); 6] = [
        ("PointerWithin", Self::PointerWithin),
        ("ClosestCenter", Self::ClosestCenter),
        ("ClosestCorners", Self::ClosestCorners),
        ("RectIntersect", Self::RectIntersection),
        ("FirstMatch", Self::FirstMatch),
        ("Custom Fn", Self::CustomFn),
    ];

    fn release_policy(self, retention: HoverRetention) -> ReleasePolicy<Token> {
        let base = match self {
            Self::PointerWithin => ReleasePolicy::strategy(CollisionStrategy::PointerWithin),
            Self::ClosestCenter => ReleasePolicy::strategy(CollisionStrategy::ClosestCenter),
            Self::ClosestCorners => ReleasePolicy::strategy(CollisionStrategy::ClosestCorners),
            Self::RectIntersection => ReleasePolicy::strategy(CollisionStrategy::RectIntersection),
            Self::FirstMatch => ReleasePolicy::first_match([
                CollisionStrategy::PointerWithin,
                CollisionStrategy::ClosestCorners,
            ]),
            Self::CustomFn => ReleasePolicy::default()
                .with_collision(CollisionDetector::Fn(horizontal_band_collision)),
        };
        base.with_retention(retention)
    }

    fn desc(self) -> &'static str {
        match self {
            Self::PointerWithin => "Hits only when the pointer is inside a zone rect.",
            Self::ClosestCenter => "Picks the nearest zone center, even across empty gaps.",
            Self::ClosestCorners => "Ranks zones by distance from the four corners.",
            Self::RectIntersection => "Matches zones overlapping the dragged card rect.",
            Self::FirstMatch => {
                "Exact PointerWithin hit first, falling back to ClosestCorners in gaps."
            }
            Self::CustomFn => "Custom fn: matches nearest column X within the zone row band.",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token {
    A,
    B,
}

impl Token {
    const ALL: [Self; 2] = [Self::A, Self::B];

    fn label(self) -> &'static str {
        match self {
            Self::A => "Token A",
            Self::B => "Token B",
        }
    }

    fn rule(self) -> &'static str {
        match self {
            Self::A => "all zones",
            Self::B => "A & B only",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogKind {
    Start,
    Target,
    Drop,
    Cancel,
}

impl LogKind {
    fn label(self) -> &'static str {
        match self {
            Self::Start => "START",
            Self::Target => "TARGET",
            Self::Drop => "DROP",
            Self::Cancel => "CANCEL",
        }
    }

    fn badge_class(self) -> &'static str {
        match self {
            Self::Start => "bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300",
            Self::Target => "bg-blue-500/10 text-blue-700 dark:bg-blue-500/15 dark:text-blue-300",
            Self::Drop => {
                "bg-emerald-500/10 text-emerald-700 dark:bg-emerald-500/15 dark:text-emerald-300"
            }
            Self::Cancel => "bg-rose-500/10 text-rose-700 dark:bg-rose-500/15 dark:text-rose-300",
        }
    }
}

#[derive(Clone, PartialEq)]
struct LogEntry {
    seq: u32,
    kind: LogKind,
    detail: String,
}

#[component]
fn InspectorDemo() -> Element {
    let mut strategy = use_signal(|| InspectorCollision::PointerWithin);
    let mut retention = use_signal(|| HoverRetention::Exact);
    let mut debug_on = use_signal(|| false);
    let mut logs = use_signal(Vec::<LogEntry>::new);
    let mut seq = use_signal(|| 0u32);
    let mut last_drop = use_signal(|| None::<(Token, ZoneId)>);

    let active_strategy = strategy();
    let active_retention = retention();
    let is_debug = debug_on();
    let active_last_drop = last_drop();
    let release = active_strategy.release_policy(active_retention);

    let on_event = move |ev: DndEvent<Token>| {
        let (kind, detail) = match ev {
            DndEvent::Started(snap) => (LogKind::Start, snap.payload.label().to_string()),
            DndEvent::TargetChanged {
                previous, current, ..
            } => {
                let from = previous.map(zone_label).unwrap_or("none");
                let to = current.map(zone_label).unwrap_or("none");
                (LogKind::Target, format!("{from} -> {to}"))
            }
            DndEvent::Dropped(receipt) => (
                LogKind::Drop,
                format!(
                    "{} -> {}",
                    receipt.outcome.payload.label(),
                    zone_label(receipt.outcome.to)
                ),
            ),
            DndEvent::Cancelled { drag, reason } => (
                LogKind::Cancel,
                format!("{} ({:?})", drag.payload.label(), reason),
            ),
            DndEvent::Moved(_) => return,
            _ => return,
        };
        let next = seq() + 1;
        seq.set(next);
        let mut list = logs.write();
        list.insert(
            0,
            LogEntry {
                seq: next,
                kind,
                detail,
            },
        );
        list.truncate(20);
    };

    let strat_btn = |active: bool| {
        if active {
            "rounded-md border border-zinc-200/75 bg-zinc-100 px-2 py-1.5 text-left font-mono text-[11px] font-medium text-zinc-950 transition dark:border-zinc-700/50 dark:bg-zinc-800/85 dark:text-zinc-50"
        } else {
            "rounded-md border border-transparent px-2 py-1.5 text-left font-mono text-[11px] text-zinc-500 transition hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-50"
        }
    };

    rsx! {
        DndProvider::<Token> {
            release,
            on_event,
            LiveRegion::<Token> {}
            if is_debug {
                DndDebugOverlay::<Token> {}
            }

            div { class: "grid grid-cols-1 gap-5 lg:grid-cols-[minmax(0,1fr)_280px] lg:items-stretch",
                div { class: "flex flex-col gap-5 rounded-xl border border-zinc-200/80 bg-white/90 p-5 shadow-[0_1px_2px_rgba(9,9,11,0.03)] dark:border-zinc-800/80 dark:bg-[#111113]/95 dark:shadow-none",
                    div { class: "flex flex-wrap items-center justify-between gap-3 border-b border-zinc-100 pb-4 dark:border-zinc-800/70",
                        div { class: "flex flex-wrap items-center gap-2",
                            for token in Token::ALL {
                                Draggable::<Token> {
                                    key: "{token.label()}",
                                    payload: token,
                                    label: token.label(),
                                    class: "inline-flex h-9 cursor-grab select-none items-center gap-2.5 rounded-lg border border-zinc-200/90 bg-white px-3.5 text-[12.5px] text-zinc-900 shadow-[0_1px_2px_rgba(9,9,11,0.03)] transition hover:border-transparent hover:bg-zinc-100 hover:shadow-none active:cursor-grabbing data-dragging:opacity-30 dark:border-zinc-800/90 dark:bg-zinc-900 dark:text-zinc-100 dark:hover:border-transparent dark:hover:bg-zinc-800/90",
                                    span { class: "font-medium tracking-[-0.005em]", "{token.label()}" }
                                    span { class: "h-3 w-px bg-zinc-200 dark:bg-zinc-800" }
                                    span { class: "text-[11px] text-zinc-400 dark:text-zinc-500", "{token.rule()}" }
                                }
                            }
                        }

                        button {
                            r#type: "button",
                            aria_pressed: if is_debug { "true" } else { "false" },
                            onclick: move |_| debug_on.toggle(),
                            class: if is_debug {
                                "inline-flex h-9 items-center gap-1.5 rounded-lg border border-zinc-900 bg-zinc-900 px-3 text-[11.5px] font-medium text-white transition dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950"
                            } else {
                                "inline-flex h-9 items-center gap-1.5 rounded-lg border border-zinc-200/90 bg-white px-3 text-[11.5px] font-medium text-zinc-600 transition hover:border-transparent hover:bg-zinc-100 hover:text-zinc-950 dark:border-zinc-800/90 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-transparent dark:hover:bg-zinc-800/85 dark:hover:text-zinc-100"
                            },
                            svg {
                                class: "h-3.5 w-3.5 shrink-0",
                                "viewBox": "0 0 18 18",
                                fill: "none",
                                stroke: "currentColor",
                                "stroke-width": "1.5",
                                "stroke-linecap": "round",
                                "stroke-linejoin": "round",
                                "aria-hidden": "true",
                                path { d: "M2.58,6.149L8.385,1.949c.367-.266,.864-.266,1.231,0l5.805,4.2c.579,.419,.579,1.282,0,1.701l-5.805,4.2c-.367,.266-.864,.266-1.231,0L2.58,7.851c-.579-.419-.579-1.282,0-1.701Z" }
                                path { d: "M15.746,10.533c.217,.439,.109,1.003-.326,1.317l-5.805,4.2c-.184,.133-.4,.199-.615,.199-.216,0-.432-.066-.615-.199L2.58,11.851c-.434-.314-.543-.878-.326-1.317" }
                            }
                            if is_debug { "Debug overlay: On" } else { "Debug overlay" }
                        }
                    }

                    div { class: "grid flex-1 grid-cols-1 gap-5 sm:grid-cols-3",
                        for (id, title, rule, accept_b) in [
                            (ZONE_A, "Zone A", "Accepts A & B", true),
                            (ZONE_B, "Zone B", "Accepts A & B", true),
                            (ZONE_C, "Zone C", "Token A only", false),
                        ] {
                            DropZone::<Token> {
                                key: "{id}",
                                id,
                                label: title,
                                accepts: move |q: DropQuery<Token>| accept_b || q.payload == Token::A,
                                on_drop: move |o: DropOutcome<Token>| {
                                    last_drop.set(Some((o.payload, o.to)));
                                },
                                class: "dnd-rejectable group/zone flex min-h-48 flex-col justify-between rounded-xl border border-dashed border-zinc-200 bg-zinc-50/50 p-4 transition-colors data-active:border-zinc-300 data-over:border-solid data-over:border-zinc-900 data-over:bg-zinc-100/90 dark:border-zinc-800 dark:bg-zinc-950/50 dark:data-active:border-zinc-700 dark:data-over:border-zinc-200 dark:data-over:bg-zinc-800/75",
                                div { class: "flex items-start justify-between gap-2",
                                    div {
                                        div { class: "text-[13px] font-semibold text-zinc-900 dark:text-zinc-100",
                                            "{title}"
                                        }
                                        div { class: "mt-0.5 text-[11px] text-zinc-400 dark:text-zinc-500",
                                            "{rule}"
                                        }
                                    }
                                    span { class: "font-mono text-[10px] tabular-nums text-zinc-400 dark:text-zinc-600",
                                        "#{id}"
                                    }
                                }

                                div { class: "mt-6 flex min-h-7 items-end justify-between gap-2",
                                    if let Some((tok, z)) = active_last_drop {
                                        if z == id {
                                            span { class: "inline-flex items-center rounded-md border border-zinc-200/80 bg-white px-2 py-0.5 font-mono text-[11px] font-medium text-zinc-800 shadow-2xs dark:border-zinc-700/80 dark:bg-zinc-900 dark:text-zinc-200",
                                                "{tok.label()}"
                                            }
                                        } else {
                                            span {}
                                        }
                                    } else {
                                        span {}
                                    }
                                    span { class: "hidden font-mono text-[10px] font-medium uppercase tracking-wider text-zinc-700 group-data-over/zone:inline dark:text-zinc-300",
                                        "Target"
                                    }
                                    span { class: "dnd-rejected-badge font-mono text-[10px] font-medium uppercase tracking-wider text-rose-700 dark:text-rose-300",
                                        "Rejected"
                                    }
                                }
                            }
                        }
                    }

                    ArenaStatusBar {}
                }

                aside { class: "flex flex-col overflow-hidden rounded-xl border border-zinc-200/80 bg-white shadow-[0_1px_2px_rgba(9,9,11,0.03)] dark:border-zinc-800/80 dark:bg-[#111113] dark:shadow-none",
                    div { class: "border-b border-zinc-100 p-3.5 dark:border-zinc-800/70",
                        div { class: "mb-2 flex items-center justify-between",
                            span { class: "text-[10.5px] font-semibold uppercase tracking-wider text-zinc-400 dark:text-zinc-500",
                                "Collision"
                            }
                            code { class: "text-[10px] text-zinc-400 dark:text-zinc-500",
                                "ReleasePolicy"
                            }
                        }
                        div { class: "grid grid-cols-2 gap-1",
                            for (label, strat) in InspectorCollision::ALL {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    aria_pressed: if active_strategy == strat { "true" } else { "false" },
                                    class: strat_btn(active_strategy == strat),
                                    onclick: move |_| strategy.set(strat),
                                    "{label}"
                                }
                            }
                        }
                        p { class: "mt-2 min-h-[2.25rem] text-[11px] leading-relaxed text-zinc-500 dark:text-zinc-400",
                            "{active_strategy.desc()}"
                        }
                    }

                    div { class: "border-b border-zinc-100 p-3.5 dark:border-zinc-800/70",
                        div { class: "mb-2 flex items-center justify-between",
                            span { class: "text-[10.5px] font-semibold uppercase tracking-wider text-zinc-400 dark:text-zinc-500",
                                "Retention"
                            }
                            span { class: "text-[10.5px] text-zinc-400 dark:text-zinc-500",
                                if active_retention == HoverRetention::Exact { "Clears in gaps" } else { "Holds last zone" }
                            }
                        }
                        div { class: SEG_TRACK_FILL,
                            button {
                                r#type: "button",
                                aria_pressed: if active_retention == HoverRetention::Exact { "true" } else { "false" },
                                class: seg_tab_fill(active_retention == HoverRetention::Exact),
                                onclick: move |_| retention.set(HoverRetention::Exact),
                                "Exact"
                            }
                            button {
                                r#type: "button",
                                aria_pressed: if active_retention == HoverRetention::Sticky { "true" } else { "false" },
                                class: seg_tab_fill(active_retention == HoverRetention::Sticky),
                                onclick: move |_| retention.set(HoverRetention::Sticky),
                                "Sticky"
                            }
                        }
                    }

                    div { class: "flex flex-col",
                        div { class: "flex h-9 items-center justify-between border-b border-zinc-100 px-3.5 dark:border-zinc-800/70",
                            div { class: "flex items-center gap-1.5",
                                code { class: "text-[10.5px] font-medium text-zinc-500 dark:text-zinc-400",
                                    "on_event"
                                }
                                if !logs.read().is_empty() {
                                    span { class: "rounded bg-zinc-100 px-1 py-0.5 font-mono text-[9.5px] tabular-nums text-zinc-500 dark:bg-zinc-800 dark:text-zinc-400",
                                        "{logs.read().len()}"
                                    }
                                }
                            }
                            if !logs.read().is_empty() {
                                button {
                                    r#type: "button",
                                    onclick: move |_| logs.write().clear(),
                                    class: "rounded px-1.5 py-0.5 text-[10.5px] text-zinc-400 transition hover:bg-zinc-100 hover:text-zinc-700 dark:text-zinc-500 dark:hover:bg-zinc-800 dark:hover:text-zinc-200",
                                    "Clear"
                                }
                            }
                        }
                        // Fixed height so a growing log never shifts the drop zones.
                        div { class: "h-44 overflow-y-auto px-3.5 py-2.5 font-mono text-[11px]",
                            if logs.read().is_empty() {
                                div { class: "flex h-full items-center justify-center",
                                    p { class: "text-center font-sans text-[11.5px] text-zinc-400 dark:text-zinc-500",
                                        "Drag a token to inspect live events"
                                    }
                                }
                            } else {
                                div { class: "space-y-1.5",
                                    for entry in logs.read().iter() {
                                        div {
                                            key: "{entry.seq}",
                                            class: "flex items-baseline gap-2 leading-snug",
                                            span { class: "shrink-0 rounded px-1 py-0.5 text-[9.5px] font-semibold {entry.kind.badge_class()}",
                                                "{entry.kind.label()}"
                                            }
                                            span { class: "min-w-0 truncate text-zinc-600 dark:text-zinc-400",
                                                "{entry.detail}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            DragOverlay::<Token> {
                match_source: true,
                class: "pointer-events-none flex h-9 items-center gap-2.5 rounded-lg border border-zinc-200/90 bg-white px-3.5 text-[12.5px] text-zinc-900 shadow-[0_12px_28px_-6px_rgba(9,9,11,0.18),0_2px_6px_rgba(9,9,11,0.06)] dark:border-zinc-700/80 dark:bg-zinc-900 dark:text-zinc-100 dark:shadow-[0_14px_32px_-6px_rgba(0,0,0,0.75)]",
                render: move |tok: Token| rsx! {
                    span { class: "font-medium tracking-[-0.005em]", "{tok.label()}" }
                    span { class: "h-3 w-px bg-zinc-200 dark:bg-zinc-800" }
                    span { class: "text-[11px] text-zinc-400 dark:text-zinc-500", "{tok.rule()}" }
                },
            }
        }
    }
}

#[component]
fn ArenaStatusBar() -> Element {
    let dnd = use_dnd::<Token>();
    let dragging = dnd.dragging();
    let active_tok = dnd.payload();
    let over = dnd.over().map(zone_label);
    let rejected = dnd.rejected_over().into_iter().next().map(zone_label);

    rsx! {
        div { class: "flex flex-wrap items-center justify-between gap-2 border-t border-zinc-100 pt-3 font-mono text-[11px] text-zinc-400 dark:border-zinc-800/70 dark:text-zinc-500",
            if let Some(tok) = active_tok {
                span { class: "text-zinc-700 dark:text-zinc-200", "state: dragging {tok.label()}" }
            } else {
                span { "state: idle" }
            }
            span {
                if let Some(refused) = rejected {
                    span { class: "text-rose-700 dark:text-rose-300", "rejected: {refused}" }
                } else if let Some(target) = over {
                    "over: {target}"
                } else if dragging {
                    "over: none"
                } else {
                    "zones: 3"
                }
            }
        }
    }
}
