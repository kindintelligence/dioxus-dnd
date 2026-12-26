//! Podcast queue: AutoScroll container with touch drag handles.

use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn PodcastQueuePage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Podcast queue",
            primitive: "AutoScroll · DragHandleMode",
            summary: "Auto-scroll near container edges during drags while preserving touch scroll on rows.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag a row toward the top or bottom edge to auto-scroll",
            QueueDemo {}
        }
        ApiSection {
            PropsTable {
                title: "AutoScroll",
                rows: vec![
                    ("threshold", "f64 = 48.0", "Edge activation band in pixels."),
                    ("speed", "ScrollSpeed", "Maximum scroll velocity in CSS px/s (ScrollSpeed::px_per_second)."),
                    ("axis", "ScrollAxis = Y", "Scroll direction: Y, X, or Both."),
                    ("trigger", "AutoScrollTrigger", "Controls when edge scrolling activates (Auto, Disabled, Active, External(Point))."),
                    ("as_tag", "ElementTag = Div", "Semantic container tag (including Ul, Ol, Table, and Tbody)."),
                    ("on_scroll", "EventHandler<Point>", "Reports scroll offset after auto-scroll ticks."),
                ],
            }
            PropsTable {
                title: "SortableList handle mode",
                rows: vec![
                    ("handle", "DragHandleMode", "WholeRow(TouchSense) by default, or DragHandleMode::grip() / grip_with(...) for [data-sort-handle]."),
                    ("transition", "Duration = 200ms", "Row-slide and settle transition duration."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"AutoScroll {
    class: "max-h-60 overflow-y-auto pr-2.5",
    SortableList {
        len: rows.read().len(),
        handle: DragHandleMode::grip(),
        on_sort: move |ev: SortEvent| apply_sort(&mut rows.write(), ev),
        class: "overflow-hidden rounded-lg border border-zinc-200 [&_[data-sort-handle]]:w-7 [&_[data-sort-handle]]:cursor-grab",
        render: move |ix: usize| rsx! { "{rows.read()[ix]}" },
    }
}"#;

#[component]
fn QueueDemo() -> Element {
    let mut rows = use_signal(|| {
        const T: [&str; 8] = [
            "The long game",
            "Small teams",
            "Design debt",
            "Shipping fast",
            "The art of saying no",
            "On craft",
            "Growth loops",
            "Rest as strategy",
        ];
        (1..=18)
            .map(|n| format!("Ep {n:02} · {}", T[(n - 1) as usize % T.len()]))
            .collect::<Vec<_>>()
    });
    let grip = use_callback(move |_: usize| rsx! { GripIcon {} });
    rsx! {
        div { class: "dnd-podcast-wrap mx-auto w-full max-w-lg",
            AutoScroll { class: "max-h-64 overflow-y-auto pr-2.5",
                SortableList {
                    len: rows.read().len(),
                    transition: Duration::from_millis(200),
                    handle: DragHandleMode::grip_with(grip),
                    on_sort: move |ev: SortEvent| apply_sort(&mut rows.write(), ev),
                    class: "dnd-podcast-rail {SORTABLE_RAIL} [&>[data-sortable-item]]:px-2 [&_[data-sort-handle]]:w-7 [&_[data-sort-handle]]:shrink-0 [&_[data-sort-handle]]:cursor-grab [&_[data-sort-handle]]:rounded",
                    render: move |ix: usize| rsx! {
                        div {
                            class: "select-none px-1.5 py-2.5 text-[13px] text-zinc-800 dark:text-zinc-200",
                            "{rows.read()[ix]}"
                        }
                    },
                }
            }
            div { class: "dnd-podcast-fade", "aria-hidden": "true" }
        }
    }
}
