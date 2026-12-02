//! Data table: native HTML `<table>` with reorderable `<th>` columns, multi-select
//! `<tr>` rows, automatic drop-settle, and zero wrapper `<div>`s.

use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn DataTablePage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Data table",
            primitive: "ElementTag::Tr · Th · Tbody",
            summary: "Reorder table columns and multi-select rows on real <table>, <thead>, <tbody>, <tr>, and <th> elements with zero wrapper divs.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag column headers horizontally · Drag or Cmd/Ctrl-click rows to batch-reorder",
            DataTableDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Semantic Table Primitives",
                rows: vec![
                    ("ElementTag::Table / Thead / Tbody / Tfoot", "as_tag", "Renders valid HTML5 table containers while routing internal timers and styles into hidden table cells."),
                    ("ElementTag::Tr / Th / Td", "as_tag / item_tag", "Renders native table rows and header/data cells while preserving implicit ARIA roles."),
                    ("SortStrategy::LinearHorizontal", "SortableGroup::strategy", "Projects left/right insertion edges across horizontal <th> column headers."),
                    ("SortableGroup { selection, live_preview }", "Selection<K>, bool", "Combines multi-row batch reordering and live CSS transform previews on single-element <tr> items."),
                    ("merge_with_drop_zone", "DraggableAttrs method", "Headless zero-wrapper alternative for custom composite <tr> or <th> elements."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"SortableProvider::<ColKey> {
    SortableProvider::<u32> {
        table { class: "dnd-table",
            thead {
                SortableGroup::<ColKey> {
                    as_tag: ElementTag::Tr,
                    strategy: SortStrategy::LinearHorizontal,
                    on_reorder: move |ev| { apply_reorder(&mut cols.write(), &ev); },
                    th { style: "width: 56px;" }
                    for (ix, col) in cols.read().iter().copied().enumerate() {
                        SortableItem::<ColKey> {
                            key: "{col.id()}", id: col, position: ix, as_tag: ElementTag::Th,
                            "{col.label()}"
                        }
                    }
                }
            }
            SortableGroup::<u32> {
                as_tag: ElementTag::Tbody,
                live_preview: true,
                selection,
                on_reorder: move |ev| { apply_multi_reorder_by(&mut rows.write(), &ev, |r| r.id); },
                for (ix, row) in rows.read().iter().copied().enumerate() {
                    SortableItem::<u32> {
                        key: "{row.id}", id: row.id, position: ix, as_tag: ElementTag::Tr,
                        RowCells { row, cols: cols.read().clone() }
                    }
                }
            }
        }
    }
}"#;

const COL_GROUP: SortableGroupId = SortableGroupId::new(9401);
const ROW_GROUP: SortableGroupId = SortableGroupId::new(9402);
const LEAD_COL_STYLE: &str = "width: 56px;";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ColKey {
    Issue,
    Status,
    Owner,
    Est,
}

impl ColKey {
    const INITIAL: [Self; 4] = [Self::Issue, Self::Status, Self::Owner, Self::Est];

    const fn id(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Status => "status",
            Self::Owner => "owner",
            Self::Est => "est",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Issue => "Issue",
            Self::Status => "Status",
            Self::Owner => "Owner",
            Self::Est => "Est.",
        }
    }

    const fn width_style(self) -> &'static str {
        match self {
            Self::Issue => "width: 43%;",
            Self::Status => "width: 20%;",
            Self::Owner => "width: 24%;",
            Self::Est => "width: 13%;",
        }
    }

    const fn align_right(self) -> bool {
        matches!(self, Self::Est)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IssueStatus {
    Shipped,
    InReview,
    Active,
    Queued,
}

impl IssueStatus {
    const fn label(self) -> &'static str {
        match self {
            Self::Shipped => "Shipped",
            Self::InReview => "In review",
            Self::Active => "In progress",
            Self::Queued => "Queued",
        }
    }

    const fn dot_class(self) -> &'static str {
        match self {
            Self::Shipped => "bg-emerald-500",
            Self::InReview => "bg-violet-500",
            Self::Active => "bg-blue-500",
            Self::Queued => "bg-amber-500",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct IssueRow {
    id: u32,
    code: &'static str,
    title: &'static str,
    status: IssueStatus,
    owner: &'static str,
    est: &'static str,
}

const INITIAL_ROWS: [IssueRow; 5] = [
    IssueRow {
        id: 1,
        code: "DND-104",
        title: "Semantic <tr> and <th> tag polymorphism",
        status: IssueStatus::Shipped,
        owner: "Mara Chen",
        est: "2d",
    },
    IssueRow {
        id: 2,
        code: "DND-108",
        title: "Origin-locked DragOverlay modifiers",
        status: IssueStatus::Shipped,
        owner: "Priya Nair",
        est: "1d",
    },
    IssueRow {
        id: 3,
        code: "DND-112",
        title: "Spring-loaded tree folder expansion",
        status: IssueStatus::InReview,
        owner: "Sam Ortiz",
        est: "3d",
    },
    IssueRow {
        id: 4,
        code: "DND-119",
        title: "Multi-select Kanban batch reorder",
        status: IssueStatus::Active,
        owner: "Iris Park",
        est: "2d",
    },
    IssueRow {
        id: 5,
        code: "DND-124",
        title: "Zero-clone PointerWithin hover sweep",
        status: IssueStatus::Queued,
        owner: "Theo Vance",
        est: "1d",
    },
];

fn owner_initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect()
}

#[component]
fn DataTableDemo() -> Element {
    use_context_provider(|| DndStrings {
        selection_count: Rc::new(|n| {
            if n == 1 {
                String::from("1 row")
            } else {
                format!("{n} rows")
            }
        }),
        ..DndStrings::default()
    });
    let mut cols = use_signal(|| ColKey::INITIAL.to_vec());
    let mut rows = use_signal(|| INITIAL_ROWS.to_vec());
    let mut selection = use_selection::<u32>();
    let mut live_preview = use_signal(|| true);

    let is_live = live_preview();
    let current_cols = cols.read().clone();
    let current_rows = rows.read().clone();
    let is_modified =
        current_cols.as_slice() != ColKey::INITIAL || current_rows.as_slice() != INITIAL_ROWS;
    let all_selected =
        !current_rows.is_empty() && current_rows.iter().all(|r| selection.is_selected(&r.id));

    let body_mode_cls = if is_live {
        "dnd-table-body dnd-table-live"
    } else {
        "dnd-table-body dnd-table-edge"
    };

    rsx! {
        div { class: "space-y-3",
            div { class: "flex flex-wrap items-center justify-between gap-2",
                div { class: "flex flex-wrap items-center gap-2",
                    div { class: SEG_TRACK,
                        button {
                            r#type: "button",
                            aria_pressed: if is_live { "true" } else { "false" },
                            class: seg_tab(is_live),
                            onclick: move |_| live_preview.set(true),
                            "Live shift"
                        }
                        button {
                            r#type: "button",
                            aria_pressed: if !is_live { "true" } else { "false" },
                            class: seg_tab(!is_live),
                            onclick: move |_| live_preview.set(false),
                            "Gap lines"
                        }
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
                div { class: "flex items-center gap-2",
                    span { class: "font-mono text-[11px] text-zinc-400 dark:text-zinc-500",
                        "Cmd / Ctrl-click rows to batch"
                    }
                    if is_modified {
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                cols.set(ColKey::INITIAL.to_vec());
                                rows.set(INITIAL_ROWS.to_vec());
                                selection.clear();
                            },
                            class: "rounded-md border border-zinc-200 bg-white px-2 py-0.5 text-[11px] font-medium text-zinc-600 transition hover:border-zinc-300 hover:text-zinc-950 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-zinc-700 dark:hover:text-zinc-100",
                            "Reset"
                        }
                    }
                }
            }

            SortableProvider::<ColKey> {
                live_region: true,
                SortableProvider::<u32> {
                    live_region: true,
                    div { class: "overflow-hidden rounded-xl border border-zinc-200/85 bg-white shadow-[0_1px_2px_rgba(9,9,11,0.03)] dark:border-zinc-800/85 dark:bg-[#111113] dark:shadow-none",
                        div { class: "overflow-x-auto",
                            table { class: "dnd-table",
                                thead { class: "bg-zinc-50/80 dark:bg-zinc-900/60",
                                    SortableGroup::<ColKey> {
                                        id: COL_GROUP,
                                        label: "Table columns",
                                        as_tag: ElementTag::Tr,
                                        strategy: SortStrategy::LinearHorizontal,
                                        on_reorder: move |ev: ReorderEvent<ColKey>| {
                                            apply_reorder(&mut cols.write(), &ev);
                                        },
                                        th {
                                            style: LEAD_COL_STYLE,
                                            class: "py-2 pl-2.5 pr-2 text-left",
                                            div { class: "flex items-center gap-1.5",
                                                span {
                                                    class: "h-3.5 w-3.5 shrink-0",
                                                    "aria-hidden": "true",
                                                }
                                                button {
                                                    r#type: "button",
                                                    role: "checkbox",
                                                    aria_checked: if all_selected { "true" } else { "false" },
                                                    aria_label: "Select all rows",
                                                    onclick: move |_| {
                                                        if all_selected {
                                                            selection.clear();
                                                        } else {
                                                            let ids: Vec<u32> =
                                                                rows.read().iter().map(|r| r.id).collect();
                                                            if let (Some(&first), Some(&last)) =
                                                                (ids.first(), ids.last())
                                                            {
                                                                selection.select_only(first);
                                                                let order = SelectionOrder::from(ids);
                                                                let _ = selection.select_range(
                                                                    &order,
                                                                    &last,
                                                                    RangeMode::Replace,
                                                                );
                                                            }
                                                        }
                                                    },
                                                    class: checkbox_cls(all_selected),
                                                    CheckMarkIcon {}
                                                }
                                            }
                                        }
                                        for (ix, col) in current_cols.iter().copied().enumerate() {
                                            SortableItem::<ColKey> {
                                                key: "{col.id()}",
                                                id: col,
                                                position: ix,
                                                label: col.label(),
                                                as_tag: ElementTag::Th,
                                                style: col.width_style(),
                                                class: if col.align_right() {
                                                    "group cursor-grab select-none px-3 py-2 text-right text-[11px] font-semibold uppercase tracking-wider text-zinc-500 transition-colors hover:bg-zinc-100/90 hover:text-zinc-900 active:cursor-grabbing data-dragging:opacity-40 dark:text-zinc-400 dark:hover:bg-zinc-800/70 dark:hover:text-zinc-100"
                                                } else {
                                                    "group cursor-grab select-none px-3 py-2 text-left text-[11px] font-semibold uppercase tracking-wider text-zinc-500 transition-colors hover:bg-zinc-100/90 hover:text-zinc-900 active:cursor-grabbing data-dragging:opacity-40 dark:text-zinc-400 dark:hover:bg-zinc-800/70 dark:hover:text-zinc-100"
                                                },
                                                if col.align_right() {
                                                    div { class: "dnd-th-end",
                                                        GripIcon {}
                                                        span { "{col.label()}" }
                                                    }
                                                } else {
                                                    div { class: "dnd-th-start",
                                                        span { "{col.label()}" }
                                                        GripIcon {}
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                SortableGroup::<u32> {
                                    id: ROW_GROUP,
                                    label: "Issues",
                                    as_tag: ElementTag::Tbody,
                                    live_preview: is_live,
                                    selection,
                                    on_reorder: move |ev: ReorderEvent<u32>| {
                                        let _ =
                                            apply_multi_reorder_by(&mut rows.write(), &ev, |r| {
                                                r.id
                                            });
                                    },
                                    class: body_mode_cls,
                                    for (ix, row) in current_rows.iter().copied().enumerate() {
                                        {
                                            let is_selected = selection.is_selected(&row.id);
                                            rsx! {
                                                SortableItem::<u32> {
                                                    key: "{row.id}",
                                                    id: row.id,
                                                    position: ix,
                                                    label: format!("{} {}", row.code, row.title),
                                                    as_tag: ElementTag::Tr,
                                                    class: "group cursor-grab select-none bg-white transition-colors hover:bg-zinc-50/90 active:cursor-grabbing data-selected:bg-blue-50/80 dark:bg-[#111113] dark:hover:bg-zinc-800/45 dark:data-selected:bg-blue-950/50",
                                                    td {
                                                        style: LEAD_COL_STYLE,
                                                        class: "py-2.5 pl-2.5 pr-2",
                                                        div { class: "flex items-center gap-1.5",
                                                            GripIcon {}
                                                            NoDrag {
                                                                class: "inline-flex items-center",
                                                                button {
                                                                    r#type: "button",
                                                                    role: "checkbox",
                                                                    aria_checked: if is_selected { "true" } else { "false" },
                                                                    aria_label: format!("Select {}", row.code),
                                                                    onclick: move |evt: MouseEvent| {
                                                                        evt.stop_propagation();
                                                                        selection.toggle(row.id);
                                                                    },
                                                                    class: checkbox_cls(is_selected),
                                                                    CheckMarkIcon {}
                                                                }
                                                            }
                                                        }
                                                    }
                                                    for col in current_cols.iter().copied() {
                                                        IssueDataCell { key: "{col.id()}", row, col }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if is_live {
                        SortableOverlay::<u32> {
                            match_source: true,
                            settle: gallery_settle(),
                            class: "dnd-table-row-ghost",
                            render: move |p: SortablePayload<u32>| {
                                let row = rows.read().iter().copied().find(|r| r.id == p.item);
                                let active_cols = cols.read().clone();
                                let batch = p.count();
                                let checked = batch > 1 || selection.is_selected(&p.item);
                                rsx! {
                                    if let Some(row) = row {
                                        table { class: "dnd-table",
                                            tbody {
                                                tr {
                                                    td {
                                                        style: LEAD_COL_STYLE,
                                                        class: "py-2.5 pl-2.5 pr-2",
                                                        div { class: "flex items-center gap-1.5",
                                                            GripIcon {}
                                                            span {
                                                                class: checkbox_cls(checked),
                                                                "aria-hidden": "true",
                                                                CheckMarkIcon {}
                                                            }
                                                        }
                                                    }
                                                    for col in active_cols {
                                                        IssueDataCell { key: "{col.id()}", row, col }
                                                    }
                                                }
                                            }
                                        }
                                        if batch > 1 {
                                            span { class: "dnd-table-batch-pill rounded bg-zinc-900 px-1.5 py-0.5 font-mono text-[10px] font-semibold tabular-nums text-white dark:bg-zinc-100 dark:text-zinc-950",
                                                SelectionCount::<u32> {}
                                            }
                                        }
                                    }
                                }
                            },
                        }
                    } else {
                        SortableOverlay::<u32> {
                            class: "dnd-table-chip pointer-events-none inline-flex items-center gap-2 rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 text-[12px] text-zinc-900 shadow-[0_12px_28px_-6px_rgba(9,9,11,0.18),0_2px_6px_rgba(9,9,11,0.06)] dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100 dark:shadow-[0_14px_32px_-6px_rgba(0,0,0,0.75)]",
                            render: move |p: SortablePayload<u32>| {
                                let row = rows.read().iter().copied().find(|r| r.id == p.item);
                                let batch = p.count();
                                rsx! {
                                    if let Some(row) = row {
                                        GripIcon {}
                                        span { class: "shrink-0 font-mono text-[11px] font-medium text-zinc-400 dark:text-zinc-500",
                                            "{row.code}"
                                        }
                                        span { class: "truncate font-medium", "{row.title}" }
                                        if batch > 1 {
                                            span { class: "shrink-0 rounded bg-zinc-900 px-1.5 py-0.5 font-mono text-[10px] font-semibold tabular-nums text-white dark:bg-zinc-100 dark:text-zinc-950",
                                                SelectionCount::<u32> {}
                                            }
                                        }
                                    }
                                }
                            },
                        }
                    }
                }

                SortableOverlay::<ColKey> {
                    class: "pointer-events-none inline-flex items-center gap-1.5 rounded-md border border-zinc-200 bg-white px-2.5 py-1.5 text-[11px] font-semibold uppercase tracking-wider text-zinc-900 shadow-[0_12px_28px_-6px_rgba(9,9,11,0.18),0_2px_6px_rgba(9,9,11,0.06)] dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100 dark:shadow-[0_14px_32px_-6px_rgba(0,0,0,0.75)]",
                    render: move |p: SortablePayload<ColKey>| rsx! {
                        GripIcon {}
                        span { "{p.item.label()}" }
                    },
                }
            }
        }
    }
}

fn checkbox_cls(checked: bool) -> &'static str {
    if checked {
        "grid h-4 w-4 shrink-0 place-items-center rounded-[4px] border border-zinc-900 bg-zinc-900 text-white transition dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950"
    } else {
        "grid h-4 w-4 shrink-0 place-items-center rounded-[4px] border border-zinc-300 bg-white text-transparent transition hover:border-zinc-400 dark:border-zinc-700 dark:bg-zinc-900 dark:hover:border-zinc-500"
    }
}

#[component]
fn IssueDataCell(row: IssueRow, col: ColKey) -> Element {
    match col {
        ColKey::Issue => rsx! {
            td {
                style: col.width_style(),
                class: "px-3 py-2.5 text-[12.5px]",
                div { class: "flex min-w-0 items-center gap-2",
                    span { class: "shrink-0 font-mono text-[11px] font-medium text-zinc-400 dark:text-zinc-500",
                        "{row.code}"
                    }
                    span { class: "truncate font-medium text-zinc-900 dark:text-zinc-100",
                        "{row.title}"
                    }
                }
            }
        },
        ColKey::Status => rsx! {
            td {
                style: col.width_style(),
                class: "px-3 py-2.5 text-[12px]",
                span { class: "inline-flex items-center gap-1.5 rounded-md border border-zinc-200/80 bg-zinc-50/80 px-2 py-0.5 text-[11px] font-medium text-zinc-700 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-300",
                    span { class: "h-2 w-2 shrink-0 rounded-[2px] {row.status.dot_class()}" }
                    "{row.status.label()}"
                }
            }
        },
        ColKey::Owner => rsx! {
            td {
                style: col.width_style(),
                class: "px-3 py-2.5 text-[12.5px] text-zinc-600 dark:text-zinc-400",
                div { class: "flex min-w-0 items-center gap-2",
                    span { class: "grid h-6 w-6 shrink-0 place-items-center rounded-md bg-zinc-100 text-[9.5px] font-semibold uppercase text-zinc-700 ring-1 ring-zinc-200 dark:bg-zinc-800 dark:text-zinc-300 dark:ring-zinc-700",
                        "{owner_initials(row.owner)}"
                    }
                    span { class: "truncate", "{row.owner}" }
                }
            }
        },
        ColKey::Est => rsx! {
            td {
                style: col.width_style(),
                class: "px-3 py-2.5 text-right font-mono text-[11.5px] tabular-nums text-zinc-500 dark:text-zinc-400",
                "{row.est}"
            }
        },
    }
}

#[component]
fn CheckMarkIcon() -> Element {
    rsx! {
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
