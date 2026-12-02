//! Share: native DataTransfer drag-out and external drop classification.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn SharePage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Share",
            primitive: "ExternalDragSource · TypedDropZone",
            summary: "Drag links, text, or typed serde structs out to other tabs and classify external drops in.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag links or typed cards across the drop zones (or into another browser tab)",
            ShareDemo {}
        }
        ApiSection {
            PropsTable {
                title: "ExternalDragSource & ExternalDropZone",
                rows: vec![
                    ("content", "OutboundContent, required", "Text, Url(url, title), Html, or Custom MIME pairs."),
                    ("effect", "DropEffect = Copy", "Advertised outbound DataTransfer effect."),
                    ("on_drop", "EventHandler<ExternalDrop>", "Delivers classified payloads, files, and coordinates."),
                    ("as_tag", "ElementTag = Div", "Semantic HTML tag on both drag-out sources and external/typed drop zones."),
                    ("url() / text() / best()", "ExternalDrop methods", "Convenience accessors ordered most-specific first."),
                ],
            }
            PropsTable {
                title: "TypedDragSource<T> & TypedDropZone<T> (serde feature)",
                rows: vec![
                    ("payload", "T: Serialize", "Serialized as JSON onto a namespaced DataTransfer MIME entry with plain-text fallback."),
                    ("on_drop", "EventHandler<TypedDrop<T>>", "Delivers the strongly typed deserialized struct on drop."),
                    ("on_invalid", "Option<EventHandler<TypedPayloadError>>", "Fires when a typed MIME payload fails JSON deserialization."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"// Raw URL / text drag-out & external drop
ExternalDragSource {
    content: OutboundContent::url("https://dioxuslabs.com", Some("Dioxus")),
    "Drag this link to another tab"
}
ExternalDropZone {
    on_drop: move |d: ExternalDrop| { /* ExternalPayload::Url, Text, Html */ },
    "Drop a link or text here"
}

// Strongly typed serde round-trip (requires `serde` feature)
TypedDragSource::<ShareCard> {
    payload: ShareCard { title: "Release 4.0".into(), priority: 1 },
    "Drag typed struct"
}
TypedDropZone::<ShareCard> {
    on_drop: move |d: TypedDrop<ShareCard>| received.set(Some(d.payload)),
    "Drop typed struct here"
}"#;

#[cfg(feature = "serde")]
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct ShareCard {
    title: String,
    priority: u8,
}

const DRAG_SOURCE_CLS: &str = "group flex cursor-grab items-center justify-between gap-3 rounded-lg border border-zinc-200/90 bg-white px-3.5 py-3.5 text-[13px] shadow-[0_1px_2px_rgba(9,9,11,0.03)] transition hover:border-transparent hover:bg-zinc-100/90 hover:shadow-none active:cursor-grabbing dark:border-zinc-800/90 dark:bg-zinc-900 dark:shadow-none dark:hover:border-transparent dark:hover:bg-zinc-800/85";
const DROP_ZONE_CLS: &str = "flex min-h-24 items-center justify-center rounded-lg border border-dashed border-zinc-300 bg-white p-4 text-center text-[13px] text-zinc-500 transition data-over:border-solid data-over:border-zinc-900 data-over:bg-zinc-100/80 data-over:text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900/70 dark:text-zinc-400 dark:data-over:border-zinc-200 dark:data-over:bg-zinc-800/80 dark:data-over:text-zinc-100";

#[component]
fn ShareDemo() -> Element {
    let mut dropped = use_signal(String::new);
    #[cfg(feature = "serde")]
    let mut typed_received = use_signal(|| None::<ShareCard>);
    #[cfg(feature = "serde")]
    let has_received = !dropped.read().is_empty() || typed_received().is_some();
    #[cfg(not(feature = "serde"))]
    let has_received = !dropped.read().is_empty();
    rsx! {
        div { class: "space-y-4",
            div { class: "grid grid-cols-1 gap-4 sm:grid-cols-2",
                ExternalDragSource {
                    content: OutboundContent::url("https://dioxuslabs.com", Some("Dioxus")),
                    class: DRAG_SOURCE_CLS,
                    div { class: "flex min-w-0 items-center gap-2.5",
                        GripIcon {}
                        div { class: "min-w-0",
                            div { class: "font-medium text-zinc-900 dark:text-zinc-100", "Dioxus" }
                            div { class: "truncate font-mono text-[11px] text-zinc-400 dark:text-zinc-500", "dioxuslabs.com" }
                        }
                    }
                    span { class: "text-zinc-400 transition group-hover:text-zinc-900 dark:text-zinc-500 dark:group-hover:text-zinc-100", "↗" }
                }
                ExternalDropZone {
                    on_drop: move |d: ExternalDrop| {
                        dropped.set(format!(
                            "{} payload(s), {} file(s)",
                            d.payloads.len(),
                            d.files.len()
                        ));
                    },
                    class: DROP_ZONE_CLS,
                    if dropped.read().is_empty() {
                        "Drop a link or text here"
                    } else {
                        span { class: "font-mono text-[12px] text-zinc-800 dark:text-zinc-200", "{dropped}" }
                    }
                }
            }
            {
                #[cfg(feature = "serde")]
                {
                    rsx! {
                        div { class: "grid grid-cols-1 gap-4 sm:grid-cols-2",
                            TypedDragSource::<ShareCard> {
                                payload: ShareCard {
                                    title: "Ship 4.0 release".into(),
                                    priority: 1,
                                },
                                fallback_text: "Ship 4.0 release (P1)".to_string(),
                                class: DRAG_SOURCE_CLS,
                                div { class: "flex min-w-0 items-center gap-2.5",
                                    GripIcon {}
                                    div { class: "min-w-0",
                                        div { class: "font-medium text-zinc-900 dark:text-zinc-100", "ShareCard (typed)" }
                                        div { class: "truncate font-mono text-[11px] text-zinc-400 dark:text-zinc-500", "priority: 1 · serde JSON" }
                                    }
                                }
                                code { class: "rounded bg-zinc-100 px-1.5 py-0.5 text-[10px] text-zinc-500 dark:bg-zinc-800 dark:text-zinc-400", "T" }
                            }
                            TypedDropZone::<ShareCard> {
                                on_drop: move |d: TypedDrop<ShareCard>| {
                                    typed_received.set(Some(d.payload));
                                },
                                class: DROP_ZONE_CLS,
                                if let Some(card) = typed_received() {
                                    span { class: "font-mono text-[12px] text-zinc-800 dark:text-zinc-200",
                                        {format!("Decoded: \"{}\" (P{})", card.title, card.priority)}
                                    }
                                } else {
                                    "Drop typed ShareCard here"
                                }
                            }
                        }
                    }
                }
                #[cfg(not(feature = "serde"))]
                {
                    rsx! {
                        p { class: "text-center font-mono text-[11px] text-zinc-400 dark:text-zinc-500",
                            "Run with --features web,serde to try TypedDragSource and TypedDropZone live."
                        }
                    }
                }
            }
            div { class: "flex min-h-7 items-center justify-between px-0.5 text-[11.5px] text-zinc-400 dark:text-zinc-500",
                if has_received {
                    span { class: "font-mono", "Drop received" }
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            dropped.set(String::new());
                            #[cfg(feature = "serde")]
                            typed_received.set(None);
                        },
                        class: "rounded-md border border-zinc-200 bg-white px-2 py-0.5 text-[11px] font-medium text-zinc-600 transition hover:border-zinc-300 hover:text-zinc-950 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-zinc-700 dark:hover:text-zinc-100",
                        "Reset"
                    }
                } else {
                    span { class: "font-mono", "Ready for drops" }
                }
            }
        }
    }
}
