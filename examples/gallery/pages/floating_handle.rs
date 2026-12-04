//! Floating handle: handle-only drags that float cleanly without reflow effects.

use std::time::Duration;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn FloatingHandlePage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Floating handle",
            primitive: "DragHandle · live_preview: false",
            summary: "Handle-only drags that float smoothly with the pointer without shifting neighboring items.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Grab the handle on either panel: free float (left) or calm non-shifting reorder (right)",
            FloatingHandleDemo {}
        }
        ApiSection {
            PropsTable {
                title: "DragHandle & ActivationPolicy",
                rows: vec![
                    ("ActivationPolicy::handle", "constraint -> ActivationPolicy", "Restricts drag startup to a nested DragHandle."),
                    ("ActivationConstraint::delay_for", "Duration, tolerance -> Constraint", "Promotes a press after holding still for a duration."),
                    ("ActivationPolicy::Manual", "unit variant", "Disables automatic pointer and keyboard startup so drags only start programmatically via DndContext."),
                    ("DragHandle", "label, disabled", "Accessible handle button that activates its parent Draggable."),
                    ("NoDrag", "component", "Blocks drag startup inside interactive children of a surface Draggable."),
                    ("live_preview", "bool = true (SortableList)", "Set false to float with the handle without sliding rows mid-drag."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"// 1. Handle-only drag with an interactive NoDrag control inside
DndProvider::<Card> {
    Draggable::<Card> {
        payload: card.clone(),
        activation: ActivationPolicy::handle(ActivationConstraint::Distance(4.0)),
        DragHandle { label: "Drag item", GripIcon {} }
        span { "{card.title}" }
        NoDrag { button { onclick: move |_| toggle_pin(), "Pin" } }
    }
    DragOverlay::<Card> {
        match_source: true,
        render: move |card: Card| rsx! { CardFace { card } },
    }
}

// 2. Calm handle-only reorder (floats with handle, no live-preview shifting)
let grip = use_callback(|_: usize| rsx! { GripIcon {} });
SortableList {
    len: rows.read().len(),
    handle: DragHandleMode::grip_with(grip),
    live_preview: false,
    item_key: move |ix: usize| rows.read()[ix].clone(),
    on_sort: move |ev: SortEvent| apply_sort(&mut rows.write(), ev),
    overlay: move |ix: usize| rsx! { FloatingRow { text: rows.read()[ix].clone() } },
    render: move |ix: usize| rsx! { "{rows.read()[ix]}" },
}"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PolicyTab {
    Handle,
    Delay,
    Manual,
}

#[component]
fn FloatingHandleDemo() -> Element {
    let cards = use_signal(|| {
        vec![
            Card::new(1, "Inspector panel", "Handle-only · inert release"),
            Card::new(2, "Metrics widget", "Body stays selectable"),
            Card::new(3, "Quick notes", "Floats with DragOverlay"),
        ]
    });
    let mut pinned = use_signal(|| vec![false, true, false]);
    let mut policy_tab = use_signal(|| PolicyTab::Handle);
    let mut calm_rows = use_signal(|| {
        [
            "Release checklist",
            "Design tokens",
            "Keyboard audit",
            "Changelog draft",
        ]
        .map(String::from)
        .to_vec()
    });

    let grip = use_callback(move |_: usize| rsx! { GripIcon {} });
    let active_tab = policy_tab();
    let policy = match active_tab {
        PolicyTab::Delay => ActivationPolicy::surface(ActivationConstraint::delay_for(
            Duration::from_millis(250),
            6.0,
        )),
        PolicyTab::Manual => ActivationPolicy::Manual,
        PolicyTab::Handle => ActivationPolicy::handle(ActivationConstraint::Distance(4.0)),
    };

    rsx! {
        div { class: "grid grid-cols-1 gap-4 sm:grid-cols-2",
            div { class: "{PANEL} p-3",
                div { class: "mb-2.5 flex flex-wrap items-center justify-between gap-2",
                    p { class: "text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                        "Activation policy"
                    }
                    div { class: SEG_TRACK,
                        button {
                            r#type: "button",
                            aria_pressed: if active_tab == PolicyTab::Handle { "true" } else { "false" },
                            class: seg_tab_sm(active_tab == PolicyTab::Handle),
                            onclick: move |_| policy_tab.set(PolicyTab::Handle),
                            "Handle"
                        }
                        button {
                            r#type: "button",
                            aria_pressed: if active_tab == PolicyTab::Delay { "true" } else { "false" },
                            class: seg_tab_sm(active_tab == PolicyTab::Delay),
                            onclick: move |_| policy_tab.set(PolicyTab::Delay),
                            "Hold 250ms"
                        }
                        button {
                            r#type: "button",
                            aria_pressed: if active_tab == PolicyTab::Manual { "true" } else { "false" },
                            class: seg_tab_sm(active_tab == PolicyTab::Manual),
                            onclick: move |_| policy_tab.set(PolicyTab::Manual),
                            "Manual"
                        }
                    }
                }
                DndProvider::<Card> {
                    LiveRegion::<Card> {}
                    div { class: "space-y-2",
                        for (ix, card) in cards.read().clone().into_iter().enumerate() {
                            {
                                let is_pinned = pinned.read().get(ix).copied().unwrap_or(false);
                                rsx! {
                                    Draggable::<Card> {
                                        key: "{card.id}",
                                        payload: card.clone(),
                                        label: card.title.clone(),
                                        activation: policy.clone(),
                                        class: if active_tab == PolicyTab::Delay {
                                            "group block cursor-grab rounded-lg border border-zinc-200/80 bg-white px-2.5 py-2 text-[13px] text-zinc-900 shadow-[0_1px_2px_rgba(9,9,11,0.03)] transition active:cursor-grabbing data-dragging:opacity-35 dark:border-zinc-800/80 dark:bg-zinc-900/90 dark:text-zinc-100"
                                        } else {
                                            "group block rounded-lg border border-zinc-200/80 bg-white px-2.5 py-2 text-[13px] text-zinc-900 shadow-[0_1px_2px_rgba(9,9,11,0.03)] transition data-dragging:opacity-35 dark:border-zinc-800/80 dark:bg-zinc-900/90 dark:text-zinc-100"
                                        },
                                        div { class: ROW,
                                            DragHandle {
                                                label: format!("Drag {}", card.title),
                                                class: "grid h-6 w-6 shrink-0 cursor-grab place-items-center rounded-md text-zinc-400 transition hover:bg-zinc-100 hover:text-zinc-700 active:cursor-grabbing dark:text-zinc-500 dark:hover:bg-zinc-800 dark:hover:text-zinc-200",
                                                GripIcon {}
                                            }
                                            span { class: "h-6 w-1 shrink-0 rounded-[2px] {swatch(card.id)}" }
                                            div { class: "min-w-0 flex-1 select-text",
                                                div { class: "truncate font-medium text-zinc-900 dark:text-zinc-100",
                                                    "{card.title}"
                                                }
                                                div { class: "truncate text-[11px] text-zinc-500 dark:text-zinc-400",
                                                    "{card.sub}"
                                                }
                                            }
                                            NoDrag {
                                                class: "shrink-0",
                                                button {
                                                    r#type: "button",
                                                    aria_pressed: if is_pinned { "true" } else { "false" },
                                                    onclick: move |_| {
                                                        let mut p = pinned.write();
                                                        if let Some(flag) = p.get_mut(ix) {
                                                            *flag = !*flag;
                                                        }
                                                    },
                                                    class: if is_pinned {
                                                        "shrink-0 rounded border border-blue-500/30 bg-blue-500/10 px-1.5 py-0.5 font-mono text-[10px] font-medium text-blue-600 dark:text-blue-400"
                                                    } else {
                                                        "shrink-0 rounded border border-zinc-200/80 bg-zinc-50 px-1.5 py-0.5 font-mono text-[10px] text-zinc-500 hover:text-zinc-800 dark:border-zinc-800 dark:bg-zinc-950 dark:text-zinc-400"
                                                    },
                                                    if is_pinned { "Pinned" } else { "Pin" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    DragOverlay::<Card> {
                        match_source: true,
                        class: GHOST,
                        render: move |card: Card| rsx! {
                            span { class: "grid h-6 w-6 shrink-0 place-items-center text-zinc-500 dark:text-zinc-400",
                                GripIcon {}
                            }
                            span { class: "h-6 w-1 shrink-0 rounded-[2px] {swatch(card.id)}" }
                            div { class: "min-w-0 flex-1",
                                div { class: "truncate font-medium", "{card.title}" }
                                div { class: "truncate text-[11px] text-zinc-500 dark:text-zinc-400", "{card.sub}" }
                            }
                        },
                    }
                }
            }

            div { class: "{PANEL} p-3",
                div { class: "mb-2.5 flex flex-wrap items-center justify-between gap-2",
                    p { class: "text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                        "Handle float · quiet drop"
                    }
                    code { class: "shrink-0 text-[10.5px] text-zinc-400 dark:text-zinc-500", "live_preview: false" }
                }
                SortableList {
                    len: calm_rows.read().len(),
                    transition: Duration::from_millis(200),
                    handle: DragHandleMode::grip_with(grip),
                    live_preview: false,
                    item_key: move |ix: usize| calm_rows.read()[ix].clone(),
                    on_sort: move |ev: SortEvent| apply_sort(&mut calm_rows.write(), ev),
                    overlay: move |ix: usize| {
                        let text = calm_rows.read()[ix].clone();
                        rsx! {
                            div { class: "flex h-full w-full items-center rounded-lg border border-zinc-200 bg-white px-2 text-[13px] font-medium text-zinc-900 shadow-[0_12px_30px_-8px_rgba(9,9,11,0.18),0_2px_6px_rgba(9,9,11,0.06)] dark:border-zinc-700/80 dark:bg-zinc-900 dark:text-zinc-100 dark:shadow-[0_14px_34px_-8px_rgba(0,0,0,0.65)]",
                                span { class: "grid h-6 w-6 shrink-0 place-items-center", GripIcon {} }
                                span { class: "truncate pl-1.5", "{text}" }
                            }
                        }
                    },
                    class: "space-y-1.5 [&>[data-sortable-item]]:rounded-lg [&>[data-sortable-item]]:border [&>[data-sortable-item]]:border-zinc-200/80 dark:[&>[data-sortable-item]]:border-zinc-800/80 [&>[data-sortable-item]]:bg-white dark:[&>[data-sortable-item]]:bg-zinc-900/90 [&>[data-sortable-item]]:px-2 [&>[data-sortable-item]]:py-2 [&>[data-sortable-item]]:text-[13px] [&>[data-sortable-item]]:transition-colors [&>[data-sortable-item][data-drop-target]]:border-zinc-400 dark:[&>[data-sortable-item][data-drop-target]]:border-zinc-600 [&>[data-sortable-item][data-drop-target]]:bg-zinc-50 dark:[&>[data-sortable-item][data-drop-target]]:bg-zinc-800/60 [&_[data-sort-handle]]:h-6 [&_[data-sort-handle]]:w-6 [&_[data-sort-handle]]:shrink-0 [&_[data-sort-handle]]:cursor-grab [&_[data-sort-handle]]:rounded-md [&_[data-sort-handle]:hover]:bg-zinc-100 dark:[&_[data-sort-handle]:hover]:bg-zinc-800",
                    render: move |ix: usize| rsx! {
                        div { class: "select-text pl-1.5 font-medium text-zinc-800 dark:text-zinc-200",
                            "{calm_rows.read()[ix]}"
                        }
                    },
                }
            }
        }
    }
}
