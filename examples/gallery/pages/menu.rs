//! Menu: filter-driven and shuffle-driven FLIP reflow transitions with FlipItem.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn MenuPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Menu",
            primitive: "FlipItem",
            summary: "Filter or shuffle keyed grid items and let surviving nodes glide smoothly into their new slots.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Switch filter tabs or click Shuffle to animate layout changes with FLIP motion",
            MenuDemo {}
        }
        ApiSection {
            PropsTable {
                title: "FlipItem",
                rows: vec![
                    ("epoch", "usize, required", "Increment after any filter, reorder, or layout change to trigger FLIP."),
                    ("duration", "Duration = 200ms", "Transition duration for the glide."),
                    ("easing", "Easing = Easing::Ease", "CSS easing function for the glide (accepts &str/String via Into)."),
                    ("as_tag", "ElementTag = Div", "Semantic HTML tag (e.g. Li, Tr, Td) with valid reduced-motion style placement."),
                    ("key", "special attr, required", "Stable item identity so Dioxus moves existing DOM nodes."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"let active = filter();
let visible: Vec<Dish> = all
    .read()
    .iter()
    .filter(|d| active.is_none_or(|cat| d.cat == cat))
    .cloned()
    .collect();

button {
    onclick: move |_| { all.write().rotate_left(1); epoch += 1; },
    "Shuffle"
}

for dish in visible {
    FlipItem {
        key: "{dish.id}",
        epoch: epoch(),
        DishChip { dish }
    }
}"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DishCategory {
    Mains,
    SmallPlates,
    Sweets,
}

impl DishCategory {
    fn label(self) -> &'static str {
        match self {
            Self::Mains => "Mains",
            Self::SmallPlates => "Small plates",
            Self::Sweets => "Sweets",
        }
    }

    fn dot_class(self) -> &'static str {
        match self {
            Self::Mains => "bg-blue-500",
            Self::SmallPlates => "bg-emerald-500",
            Self::Sweets => "bg-amber-500",
        }
    }
}

#[component]
fn MenuDemo() -> Element {
    #[derive(Clone, PartialEq)]
    struct Dish {
        id: u32,
        name: &'static str,
        cat: DishCategory,
    }
    let mut all = use_signal(|| {
        vec![
            Dish {
                id: 1,
                name: "Wood-fired margherita",
                cat: DishCategory::Mains,
            },
            Dish {
                id: 2,
                name: "Burrata and peach",
                cat: DishCategory::SmallPlates,
            },
            Dish {
                id: 3,
                name: "Olive oil cake",
                cat: DishCategory::Sweets,
            },
            Dish {
                id: 4,
                name: "Rigatoni al ragu",
                cat: DishCategory::Mains,
            },
            Dish {
                id: 5,
                name: "Charred shishitos",
                cat: DishCategory::SmallPlates,
            },
            Dish {
                id: 6,
                name: "Affogato",
                cat: DishCategory::Sweets,
            },
            Dish {
                id: 7,
                name: "Roast chicken",
                cat: DishCategory::Mains,
            },
            Dish {
                id: 8,
                name: "Warm focaccia",
                cat: DishCategory::SmallPlates,
            },
            Dish {
                id: 9,
                name: "Tiramisu",
                cat: DishCategory::Sweets,
            },
        ]
    });
    let mut filter = use_signal(|| None::<DishCategory>);
    let mut epoch = use_signal(|| 0usize);
    let active_filter = filter();
    let visible: Vec<Dish> = all
        .read()
        .iter()
        .filter(|d| active_filter.is_none_or(|cat| d.cat == cat))
        .cloned()
        .collect();
    rsx! {
        div { class: "space-y-4",
            div { class: "flex flex-wrap items-center justify-between gap-2",
                div { class: "flex flex-wrap items-center gap-1.5",
                    for cat in [
                        None,
                        Some(DishCategory::Mains),
                        Some(DishCategory::SmallPlates),
                        Some(DishCategory::Sweets),
                    ] {
                        {
                            let label = cat.map_or("All", DishCategory::label);
                            let selected = active_filter == cat;
                            rsx! {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    aria_pressed: if selected { "true" } else { "false" },
                                    class: if selected {
                                        "h-7 rounded-md border border-zinc-900 bg-zinc-900 px-2.5 text-[11.5px] font-medium text-white transition dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950"
                                    } else {
                                        "h-7 rounded-md border border-zinc-200/90 bg-white px-2.5 text-[11.5px] font-medium text-zinc-600 shadow-2xs transition hover:border-transparent hover:bg-zinc-100 hover:text-zinc-950 hover:shadow-none dark:border-zinc-800/90 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-transparent dark:hover:bg-zinc-800/85 dark:hover:text-zinc-100"
                                    },
                                    onclick: move |_| {
                                        if filter() != cat {
                                            filter.set(cat);
                                            epoch += 1;
                                        }
                                    },
                                    "{label}"
                                }
                            }
                        }
                    }
                }
                button {
                    r#type: "button",
                    aria_label: "Shuffle",
                    title: "Shuffle",
                    onclick: move |_| {
                        all.write().rotate_left(1);
                        epoch += 1;
                    },
                    class: "grid h-7 w-7 place-items-center rounded-md border border-zinc-200/90 bg-white text-zinc-600 shadow-2xs transition hover:border-transparent hover:bg-zinc-100 hover:text-zinc-950 hover:shadow-none active:scale-[0.97] dark:border-zinc-800/90 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-transparent dark:hover:bg-zinc-800/85 dark:hover:text-zinc-50",
                    svg {
                        class: "h-3.5 w-3.5",
                        "viewBox": "0 0 18 18",
                        fill: "none",
                        stroke: "currentColor",
                        "stroke-width": "1.5",
                        "stroke-linecap": "round",
                        "stroke-linejoin": "round",
                        "aria-hidden": "true",
                        polyline { points: "13.5 16 16.25 13.25 13.5 10.5" }
                        path { d: "M9.147,11l1.253,1.521c.38,.461,.946,.729,1.544,.729h4.056" }
                        path { d: "M1.75,4.75h1.306c.598,0,1.164,.267,1.544,.729l1.253,1.521" }
                        polyline { points: "13.5 2 16.25 4.75 13.5 7.5" }
                        path { d: "M1.75,13.25h1.306c.598,0,1.164-.267,1.544-.729l5.8-7.043c.38-.461,.946-.729,1.544-.729h4.056" }
                    }
                }
            }
            div { class: "grid min-h-[132px] content-start grid-cols-2 gap-2 sm:grid-cols-3",
                for d in visible {
                    FlipItem {
                        key: "{d.id}",
                        epoch: epoch(),
                        class: "flex items-center gap-2 rounded-lg border border-zinc-200/90 bg-white px-3 py-2.5 text-[12.5px] font-medium text-zinc-800 shadow-[0_1px_2px_rgba(9,9,11,0.03)] transition hover:border-transparent hover:bg-zinc-100/90 hover:shadow-none dark:border-zinc-800/90 dark:bg-zinc-900 dark:text-zinc-200 dark:shadow-none dark:hover:border-transparent dark:hover:bg-zinc-800/85",
                        span { class: "inline-block h-2 w-2 shrink-0 rounded-[2px] {d.cat.dot_class()}" }
                        span { class: "min-w-0 truncate", "{d.name}" }
                    }
                }
            }
        }
    }
}
