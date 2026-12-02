//! Upload: OS file drops and native file picker with FileFilter.

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn UploadPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Upload",
            primitive: "FileDropZone · FileFilter",
            summary: "Accept native OS file drops and click-to-browse uploads with typed rejections.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drop images from your OS or click the zone to open the file picker",
            UploadDemo {}
        }
        ApiSection {
            PropsTable {
                title: "FileDropZone & FileFilter",
                rows: vec![
                    ("on_files", "EventHandler<FileDrop>", "Receives accepted files from drops or picker."),
                    ("filter", "Option<FileFilter>", "Declarative extensions, content_types, max_size, and max_files."),
                    ("on_rejected", "EventHandler<Vec<(FileData, FileRejection)>>", "Rejected files paired with exact reason."),
                    ("as_tag", "ElementTag = Div", "Semantic HTML tag (including Li, Table, Tr, and Td) keeping the hidden file input valid."),
                    ("on_hover", "EventHandler<bool>", "Optional enter/leave callback alongside data-over."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"FileDropZone {
    filter: FileFilter::new()
        .content_types(["image/*"])
        .max_size(5_000_000)
        .max_files(6),
    on_files: move |drop: FileDrop| async move {
        for f in drop.files {
            if let Ok(bytes) = f.read_bytes().await {
                handle_upload(f.name(), bytes);
            }
        }
    },
    on_rejected: move |bad| show_reasons(bad),
    "Click to choose images or drop them here"
}"#;

#[component]
fn UploadDemo() -> Element {
    let mut accepted = use_signal(Vec::<String>::new);
    let mut refused = use_signal(Vec::<String>::new);
    let has_items = !accepted.read().is_empty() || !refused.read().is_empty();
    rsx! {
        div { class: "space-y-3",
            FileDropZone {
                filter: FileFilter::new()
                    .content_types(["image/*"])
                    .max_size(5_000_000)
                    .max_files(6),
                on_files: move |drop: FileDrop| {
                    accepted.write().extend(drop.files.iter().map(|f| f.name()));
                },
                on_rejected: move |bad: Vec<(dioxus::html::FileData, FileRejection)>| {
                    refused.write().extend(bad.into_iter().map(|(f, why)| {
                        let reason = match why {
                            FileRejection::ContentType => "not an image",
                            FileRejection::TooLarge => "over 5 MB",
                            FileRejection::TooMany => "past 6-file limit",
                            FileRejection::Extension => "wrong extension",
                            _ => "not accepted",
                        };
                        format!("{} · {reason}", f.name())
                    }));
                },
                class: "flex min-h-32 cursor-pointer flex-col items-center justify-center gap-2 rounded-lg border border-dashed border-zinc-300 bg-white p-5 text-center transition hover:border-zinc-400 data-over:border-solid data-over:border-blue-600 data-over:bg-blue-50/70 dark:border-zinc-700 dark:bg-zinc-900/70 dark:hover:border-zinc-600 dark:data-over:border-blue-500 dark:data-over:bg-blue-950/60",
                if !has_items {
                    p { class: "text-[13px] font-medium text-zinc-800 dark:text-zinc-200",
                        "Click to choose images or drop them here"
                    }
                    p { class: "font-mono text-[11.5px] text-zinc-400 dark:text-zinc-500",
                        "image/* · max 6 files · 5 MB each"
                    }
                } else {
                    if !accepted.read().is_empty() {
                        div { class: "flex flex-wrap justify-center gap-1.5",
                            for (ix, name) in accepted.read().clone().into_iter().enumerate() {
                                span {
                                    key: "{ix}-{name}",
                                    class: "inline-flex items-center gap-1.5 rounded-md border border-emerald-200 bg-emerald-50 px-2 py-1 text-[11.5px] font-medium text-emerald-700 dark:border-emerald-800 dark:bg-emerald-950/60 dark:text-emerald-300",
                                    DocGlyph {}
                                    "{name}"
                                }
                            }
                        }
                    }
                    if !refused.read().is_empty() {
                        div { class: "flex flex-wrap justify-center gap-1.5",
                            for (ix, msg) in refused.read().clone().into_iter().enumerate() {
                                span {
                                    key: "{ix}-{msg}",
                                    class: "inline-flex items-center rounded-md border border-rose-200 bg-rose-50 px-2 py-1 text-[11.5px] font-medium text-rose-700 dark:border-rose-800 dark:bg-rose-950/60 dark:text-rose-300",
                                    "{msg}"
                                }
                            }
                        }
                    }
                }
            }
            div { class: "flex min-h-7 items-center justify-between px-0.5 text-[11.5px] text-zinc-400 dark:text-zinc-500",
                if has_items {
                    span { class: "font-mono tabular-nums",
                        "{accepted.read().len()} accepted · {refused.read().len()} rejected"
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            accepted.write().clear();
                            refused.write().clear();
                        },
                        class: "rounded-md border border-zinc-200 bg-white px-2 py-0.5 text-[11px] font-medium text-zinc-600 transition hover:border-zinc-300 hover:text-zinc-950 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-zinc-700 dark:hover:text-zinc-100",
                        "Clear"
                    }
                } else {
                    span { class: "font-mono", "No files yet" }
                }
            }
        }
    }
}
