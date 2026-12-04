//! Interactive component library showcase for dioxus-dnd.
//!
//! Run:
//! ```sh
//! dx serve --example gallery --platform web --features web,serde
//! ```

mod pages;
mod ui;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use pages::*;
use ui::*;

fn main() {
    dioxus::launch(App);
}

#[derive(Routable, Clone, PartialEq)]
#[rustfmt::skip]
enum Route {
    #[layout(Shell)]
        #[route("/")]
        Home {},
        #[route("/reading-list")]
        ReadingListPage {},
        #[route("/floating-handle")]
        FloatingHandlePage {},
        #[route("/music-folders")]
        MusicLibraryPage {},
        #[route("/mailbox")]
        MailboxPage {},
        #[route("/standup")]
        StandupPage {},
        #[route("/itinerary")]
        ItineraryPage {},
        #[route("/modifiers")]
        ModifiersPage {},
        #[route("/playlist")]
        PlaylistPage {},
        #[route("/browser-tabs")]
        BrowserTabsPage {},
        #[route("/photo-album")]
        PhotoAlbumPage {},
        #[route("/podcast-queue")]
        PodcastQueuePage {},
        #[route("/sprint-board")]
        SprintBoardPage {},
        #[route("/data-table")]
        DataTablePage {},
        #[route("/roster")]
        RosterPage {},
        #[route("/project-files")]
        ProjectFilesPage {},
        #[route("/workflow")]
        WorkflowBuilderPage {},
        #[route("/archive")]
        ArchivePage {},
        #[route("/menu")]
        MenuPage {},
        #[route("/upload")]
        UploadPage {},
        #[route("/share")]
        SharePage {},
        #[route("/inspector")]
        InspectorPage {},
}

#[derive(Clone)]
struct NavItem {
    title: &'static str,
    primitive: &'static str,
    blurb: &'static str,
    route: Route,
}

fn nav() -> Vec<(&'static str, Vec<NavItem>)> {
    vec![
        (
            "Core",
            vec![
                NavItem {
                    title: "Reading list",
                    primitive: "Draggable",
                    blurb: "Typed drag sources, drop zones, settle overlay, and localized live announcements.",
                    route: Route::ReadingListPage {},
                },
                NavItem {
                    title: "Floating handle",
                    primitive: "DragHandle",
                    blurb: "Handle-only floating drags with no reflow side effects.",
                    route: Route::FloatingHandlePage {},
                },
                NavItem {
                    title: "Music folders",
                    primitive: "DropEffect::Copy",
                    blurb: "Clone or move whole playlist folders and single tracks across drop zones.",
                    route: Route::MusicLibraryPage {},
                },
                NavItem {
                    title: "Mailbox",
                    primitive: "SelectableDraggable",
                    blurb: "Multi-select stacks with copy/move triage.",
                    route: Route::MailboxPage {},
                },
                NavItem {
                    title: "Standup",
                    primitive: "bridge_drop_zone!",
                    blurb: "Bridge two or three independent DndProvider worlds with bridge_drop_zone! and BridgeDropZone.",
                    route: Route::StandupPage {},
                },
                NavItem {
                    title: "Itinerary",
                    primitive: "EdgeSet · Headless",
                    blurb: "Closest-edge insertion lines on zero-wrapper <li> items via use_draggable_attrs and use_drop_zone_attrs.",
                    route: Route::ItineraryPage {},
                },
                NavItem {
                    title: "Modifiers",
                    primitive: "DragModifier",
                    blurb: "Axis lock, snap steps, and bounds clamping.",
                    route: Route::ModifiersPage {},
                },
            ],
        ),
        (
            "Sortable",
            vec![
                NavItem {
                    title: "Playlist",
                    primitive: "SortableList",
                    blurb: "Single-axis list reordering with live slot preview and accessible up/down buttons.",
                    route: Route::PlaylistPage {},
                },
                NavItem {
                    title: "Browser tabs",
                    primitive: "Axis::Horizontal",
                    blurb: "Horizontal tab strip reordering inside a single rail.",
                    route: Route::BrowserTabsPage {},
                },
                NavItem {
                    title: "Photo album",
                    primitive: "SortableGrid",
                    blurb: "Two-dimensional grid reordering and live reflow.",
                    route: Route::PhotoAlbumPage {},
                },
                NavItem {
                    title: "Podcast queue",
                    primitive: "AutoScroll",
                    blurb: "Edge auto-scrolling paired with touch drag handles.",
                    route: Route::PodcastQueuePage {},
                },
            ],
        ),
        (
            "Containers",
            vec![
                NavItem {
                    title: "Sprint board",
                    primitive: "SortableCollection",
                    blurb: "Multi-column kanban with SortableCollection, SortableLiveRegion, WIP limits, live shift, and batch moves.",
                    route: Route::SprintBoardPage {},
                },
                NavItem {
                    title: "Data table",
                    primitive: "ElementTag::Tr",
                    blurb: "Semantic HTML table with SortableGroup, SortableItem, reorderable columns, and multi-select rows.",
                    route: Route::DataTablePage {},
                },
                NavItem {
                    title: "Shift roster",
                    primitive: "DropZone · accepts",
                    blurb: "Seven-day shift calendar with copy-from-bench staffing, move/Alt-copy rescheduling, capacity caps, and snapshot ghosts.",
                    route: Route::RosterPage {},
                },
                NavItem {
                    title: "Project files",
                    primitive: "TreeNodeTarget · RTL",
                    blurb: "Before/into/after tree reparenting with Direction::Rtl outdent mirroring and cycle guard.",
                    route: Route::ProjectFilesPage {},
                },
                NavItem {
                    title: "Workflow",
                    primitive: "CanvasDropZone",
                    blurb: "Node-graph workflow canvas with zoom viewport, shared signal state, live wires, and palette drops.",
                    route: Route::WorkflowBuilderPage {},
                },
                NavItem {
                    title: "Archive",
                    primitive: "Virtualized",
                    blurb: "Drop targets inside a 10,000-row virtual list.",
                    route: Route::ArchivePage {},
                },
            ],
        ),
        (
            "Motion",
            vec![NavItem {
                title: "Menu",
                primitive: "FlipItem",
                blurb: "FLIP layout transitions driven by filtering and shuffling.",
                route: Route::MenuPage {},
            }],
        ),
        (
            "System",
            vec![
                NavItem {
                    title: "Upload",
                    primitive: "FileDropZone",
                    blurb: "OS file drops and picker with declarative filters.",
                    route: Route::UploadPage {},
                },
                NavItem {
                    title: "Share",
                    primitive: "ExternalDropZone",
                    blurb: "Native drag-out, typed serde payloads, and external drops.",
                    route: Route::SharePage {},
                },
                NavItem {
                    title: "Inspector",
                    primitive: "DndDebugOverlay",
                    blurb: "Built-in and custom CollisionDetector::Fn policies, hover retention, debug overlay, and on_event stream.",
                    route: Route::InspectorPage {},
                },
            ],
        ),
    ]
}

fn flat_nav() -> Vec<NavItem> {
    nav().into_iter().flat_map(|(_, items)| items).collect()
}

const TAILWIND_CSS: &str = include_str!("tailwind.css");

#[component]
fn App() -> Element {
    provide_workflow_model();
    rsx! {
        style { {TAILWIND_CSS} }
        style { {BASE_CSS} }
        document::Link { rel: "preconnect", href: "https://fonts.googleapis.com" }
        document::Link {
            rel: "preconnect",
            href: "https://fonts.gstatic.com",
            crossorigin: "",
        }
        document::Link {
            rel: "stylesheet",
            href: "https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&display=swap",
        }
        document::Link {
            rel: "stylesheet",
            href: "https://fonts.googleapis.com/css2?family=Geist+Mono:wght@400;500;600&display=swap",
        }
        Router::<Route> {}
    }
}

#[component]
fn Shell() -> Element {
    let mut nav_open = use_signal(|| false);
    let mut theme = use_signal(|| ThemeMode::System);
    let mut initialized = use_signal(|| false);

    // Apply saved/system class before first paint so dark mode never flashes white on cold load.
    use_hook(|| {
        let _ = document::eval(
            r#"(function() {
                var mode = 'system';
                try { mode = localStorage.getItem('dnd-theme') || 'system'; } catch (_) {}
                var root = document.documentElement;
                var isDark = mode === 'dark' || (mode === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches);
                root.classList.add('dnd-no-theme-transition');
                root.classList.toggle('dark', isDark);
                root.classList.toggle('light', !isDark);
                void root.offsetHeight;
                requestAnimationFrame(function() {
                    requestAnimationFrame(function() {
                        root.classList.remove('dnd-no-theme-transition');
                    });
                });
            })();"#,
        );
    });

    use_effect(move || {
        spawn(async move {
            let mut eval = document::eval(
                "try { dioxus.send(localStorage.getItem('dnd-theme') || 'system'); } catch (_) { dioxus.send('system'); }",
            );
            if let Ok(val) = eval.recv::<String>().await {
                let parsed = match val.as_str() {
                    "light" => ThemeMode::Light,
                    "dark" => ThemeMode::Dark,
                    _ => ThemeMode::System,
                };
                theme.set(parsed);
            }
            initialized.set(true);
        });
    });

    use_effect(move || {
        if !initialized() {
            return;
        }
        apply_theme_now(theme());
    });

    let current = use_route::<Route>();
    let is_home = current == Route::Home {};
    let all = flat_nav();
    let idx = all.iter().position(|item| item.route == current);
    let prev = idx.and_then(|i| i.checked_sub(1)).map(|i| all[i].clone());
    let next = idx.and_then(|i| all.get(i + 1).cloned());

    rsx! {
        div { class: "min-h-screen bg-white text-zinc-950 antialiased selection:bg-zinc-900 selection:text-white dark:bg-[#09090B] dark:text-zinc-50 dark:selection:bg-zinc-100 dark:selection:text-zinc-950",
            header { class: "sticky top-0 z-40 flex h-14 items-center justify-between border-b border-zinc-200/55 bg-white/90 px-4 backdrop-blur lg:px-5 dark:border-zinc-800/45 dark:bg-[#09090B]/90",
                div { class: "flex items-center gap-3",
                    if !is_home {
                        button {
                            r#type: "button",
                            class: "grid h-8 w-8 place-items-center rounded-md border border-zinc-200 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-950 lg:hidden dark:border-zinc-800 dark:text-zinc-400 dark:hover:bg-zinc-900 dark:hover:text-zinc-50",
                            aria_label: if nav_open() { "Close navigation" } else { "Open navigation" },
                            onclick: move |_| nav_open.toggle(),
                            MenuIcon { open: nav_open() }
                        }
                    }
                    Link {
                        to: Route::Home {},
                        onclick: move |_| nav_open.set(false),
                        class: "group flex items-center gap-2.5",
                        DndLogo {}
                        span { class: "text-[14.5px] font-semibold tracking-tight text-zinc-950 dark:text-zinc-50",
                            "dioxus"
                            span { class: "font-mono font-medium text-blue-600 dark:text-blue-400",
                                "-dnd"
                            }
                        }
                    }
                    code { class: "hidden rounded border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 text-[10.5px] text-zinc-500 sm:inline-block dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400",
                        {concat!("v", env!("CARGO_PKG_VERSION"))}
                    }
                }
                div { class: "flex items-center gap-3.5 text-[13px]",
                    Link {
                        to: Route::Home {},
                        class: if is_home {
                            "hidden font-medium text-zinc-950 sm:inline-block dark:text-zinc-50"
                        } else {
                            "hidden text-zinc-500 transition hover:text-zinc-950 sm:inline-block dark:text-zinc-400 dark:hover:text-zinc-50"
                        },
                        "Overview"
                    }
                    Link {
                        to: Route::ReadingListPage {},
                        class: if !is_home {
                            "hidden font-medium text-zinc-950 sm:inline-block dark:text-zinc-50"
                        } else {
                            "hidden text-zinc-500 transition hover:text-zinc-950 sm:inline-block dark:text-zinc-400 dark:hover:text-zinc-50"
                        },
                        "Components"
                    }
                    a {
                        href: "https://github.com/kindintelligence/dioxus-dnd",
                        target: "_blank",
                        rel: "noopener noreferrer",
                        class: "hidden text-zinc-500 transition hover:text-zinc-950 sm:inline-block dark:text-zinc-400 dark:hover:text-zinc-50",
                        "GitHub ↗"
                    }
                    a {
                        href: "https://crates.io/crates/dioxus-dnd",
                        target: "_blank",
                        rel: "noopener noreferrer",
                        class: "hidden text-zinc-500 transition hover:text-zinc-950 md:inline-block dark:text-zinc-400 dark:hover:text-zinc-50",
                        "crates.io ↗"
                    }
                    ThemeToggle { mode: theme }
                }
            }

            div { class: "flex min-h-[calc(100vh-3.5rem)]",
                if !is_home {
                    Sidebar { open: nav_open }
                }
                main {
                    class: if is_home {
                        "min-w-0 flex-1 px-4 sm:px-8 lg:px-12"
                    } else {
                        "min-w-0 flex-1 px-4 py-8 sm:px-8 lg:px-12"
                    },
                    div {
                        class: if is_home {
                            "mx-auto max-w-5xl"
                        } else {
                            "mx-auto max-w-4xl"
                        },
                        Outlet::<Route> {}
                        if prev.is_some() || next.is_some() {
                            nav {
                                aria_label: "Pagination",
                                class: "mt-12 flex items-center justify-between gap-4 border-t border-zinc-200/50 pt-5 dark:border-zinc-800/40",
                                if let Some(p) = prev {
                                    Link {
                                        to: p.route,
                                        class: "group inline-flex items-center gap-1.5 text-[13px] font-medium text-zinc-500 transition hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100",
                                        svg {
                                            class: "h-3.5 w-3.5 text-zinc-400 transition-transform group-hover:-translate-x-0.5 group-hover:text-zinc-700 dark:text-zinc-500 dark:group-hover:text-zinc-200",
                                            "viewBox": "0 0 16 16",
                                            fill: "none",
                                            stroke: "currentColor",
                                            "stroke-width": "1.6",
                                            "stroke-linecap": "round",
                                            "stroke-linejoin": "round",
                                            "aria-hidden": "true",
                                            path { d: "M10 3.5 5.5 8 10 12.5" }
                                        }
                                        span { "{p.title}" }
                                    }
                                } else {
                                    div {}
                                }
                                if let Some(n) = next {
                                    Link {
                                        to: n.route,
                                        class: "group inline-flex items-center gap-1.5 text-[13px] font-medium text-zinc-500 transition hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-zinc-100",
                                        span { "{n.title}" }
                                        svg {
                                            class: "h-3.5 w-3.5 text-zinc-400 transition-transform group-hover:translate-x-0.5 group-hover:text-zinc-700 dark:text-zinc-500 dark:group-hover:text-zinc-200",
                                            "viewBox": "0 0 16 16",
                                            fill: "none",
                                            stroke: "currentColor",
                                            "stroke-width": "1.6",
                                            "stroke-linecap": "round",
                                            "stroke-linejoin": "round",
                                            "aria-hidden": "true",
                                            path { d: "M6 3.5 10.5 8 6 12.5" }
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
}

#[component]
fn Sidebar(mut open: Signal<bool>) -> Element {
    let mut query = use_signal(String::new);
    let current = use_route::<Route>();
    let q = query.read().trim().to_lowercase();

    let groups: Vec<(&'static str, Vec<NavItem>)> = nav()
        .into_iter()
        .filter_map(|(group, items)| {
            let filtered: Vec<NavItem> = items
                .into_iter()
                .filter(|item| {
                    q.is_empty()
                        || item.title.to_lowercase().contains(&q)
                        || item.primitive.to_lowercase().contains(&q)
                        || item.blurb.to_lowercase().contains(&q)
                        || group.to_lowercase().contains(&q)
                })
                .collect();
            (!filtered.is_empty()).then_some((group, filtered))
        })
        .collect();

    let drawer = if open() {
        "translate-x-0"
    } else {
        "-translate-x-full lg:translate-x-0"
    };

    rsx! {
        if open() {
            div {
                class: "fixed inset-0 top-14 z-30 bg-zinc-950/30 backdrop-blur-[1px] lg:hidden dark:bg-black/60",
                onclick: move |_| open.set(false),
            }
        }
        aside { class: "fixed bottom-0 left-0 top-14 z-30 flex w-60 shrink-0 flex-col border-r border-zinc-200/55 bg-zinc-50/90 backdrop-blur transition-transform duration-200 lg:sticky lg:h-[calc(100vh-3.5rem)] lg:bg-zinc-50/40 dark:border-zinc-800/45 dark:bg-zinc-950/95 dark:lg:bg-zinc-950/50 {drawer}",
            div { class: "border-b border-zinc-200/50 p-3 dark:border-zinc-800/45",
                input {
                    r#type: "search",
                    aria_label: "Filter components",
                    value: "{query}",
                    placeholder: "Filter components…",
                    oninput: move |evt| query.set(evt.value()),
                    class: "w-full rounded-md border border-zinc-200 bg-white px-2.5 py-1.5 text-[12.5px] text-zinc-900 placeholder:text-zinc-400 focus:border-blue-500 focus:outline-none focus:ring-2 focus:ring-blue-500/15 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-100 dark:placeholder:text-zinc-500 dark:focus:border-blue-500",
                }
            }
            nav { aria_label: "Components", class: "flex-1 overflow-y-auto pl-2.5 pr-1 py-3 space-y-5",
                if groups.is_empty() {
                    p { class: "px-2 py-4 text-center text-[12px] text-zinc-400 dark:text-zinc-500",
                        "No matches"
                    }
                }
                for (group, items) in groups {
                    div {
                        key: "{group}",
                        p { class: "mb-1 px-2 text-[11px] font-semibold uppercase tracking-wider text-zinc-400 dark:text-zinc-500",
                            "{group}"
                        }
                        div { class: "space-y-0.5",
                            for item in items {
                                {
                                    let active = current == item.route;
                                    rsx! {
                                        Link {
                                            key: "{item.title}",
                                            to: item.route.clone(),
                                            onclick: move |_| open.set(false),
                                            class: if active {
                                                "flex items-center justify-between gap-2 rounded-md bg-zinc-100 px-2 py-1.5 text-[13px] font-medium text-zinc-950 dark:bg-zinc-800/80 dark:text-zinc-50"
                                            } else {
                                                "flex items-center justify-between gap-2 rounded-md px-2 py-1.5 text-[13px] text-zinc-600 transition hover:bg-zinc-950/[0.05] hover:text-zinc-950 dark:text-zinc-400 dark:hover:bg-white/[0.06] dark:hover:text-zinc-100"
                                            },
                                            span { class: "truncate", "{item.title}" }
                                            code { class: if active { "shrink-0 text-[10px] text-zinc-600 dark:text-zinc-300" } else { "shrink-0 text-[10px] text-zinc-400 dark:text-zinc-500" },
                                                "{item.primitive}"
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
    }
}

// --- home / component directory ----------------------------------------------

#[derive(Clone, PartialEq)]
struct Chip {
    id: u32,
    label: &'static str,
    x: f64,
    y: f64,
    dot: &'static str,
}

const HERO_BOARD: ZoneId = ZoneId::new(4200);
const HERO_DEFAULT_W: f64 = 480.0;
const HERO_HEIGHT: f64 = 296.0;

fn hero_bounds_for(stage_w: f64) -> Bounds {
    Bounds {
        width: (stage_w - 140.0).max(160.0),
        height: HERO_HEIGHT,
    }
}

fn initial_hero_chips(stage_w: f64) -> Vec<Chip> {
    if stage_w < 440.0 {
        let right = |est_w: f64| (stage_w - est_w - 16.0).max(12.0);
        vec![
            Chip {
                id: 1,
                label: "Draggable",
                x: 16.0,
                y: 36.0,
                dot: "bg-blue-500",
            },
            Chip {
                id: 2,
                label: "SortableList",
                x: 16.0,
                y: 142.0,
                dot: "bg-emerald-500",
            },
            Chip {
                id: 3,
                label: "SortableGroup",
                x: right(152.0),
                y: 36.0,
                dot: "bg-violet-500",
            },
            Chip {
                id: 4,
                label: "TreeNodeTarget",
                x: right(160.0),
                y: 248.0,
                dot: "bg-amber-500",
            },
            Chip {
                id: 5,
                label: "FlipItem",
                x: right(116.0),
                y: 142.0,
                dot: "bg-rose-500",
            },
            Chip {
                id: 6,
                label: "FileDropZone",
                x: 16.0,
                y: 248.0,
                dot: "bg-sky-500",
            },
        ]
    } else {
        vec![
            Chip {
                id: 1,
                label: "Draggable",
                x: 48.0,
                y: 44.0,
                dot: "bg-blue-500",
            },
            Chip {
                id: 2,
                label: "SortableList",
                x: 72.0,
                y: 148.0,
                dot: "bg-emerald-500",
            },
            Chip {
                id: 3,
                label: "SortableGroup",
                x: 272.0,
                y: 38.0,
                dot: "bg-violet-500",
            },
            Chip {
                id: 4,
                label: "TreeNodeTarget",
                x: 268.0,
                y: 250.0,
                dot: "bg-amber-500",
            },
            Chip {
                id: 5,
                label: "FlipItem",
                x: 304.0,
                y: 146.0,
                dot: "bg-rose-500",
            },
            Chip {
                id: 6,
                label: "FileDropZone",
                x: 48.0,
                y: 252.0,
                dot: "bg-sky-500",
            },
        ]
    }
}

#[component]
fn HeroPlayground() -> Element {
    let mut stage_w = use_signal(|| HERO_DEFAULT_W);
    let mut chips = use_signal(|| initial_hero_chips(HERO_DEFAULT_W));
    let mut moved = use_signal(|| false);
    let bounds = hero_bounds_for(stage_w());

    rsx! {
        div {
            class: "w-full overflow-hidden rounded-xl border border-zinc-200/90 bg-white text-left shadow-[0_6px_24px_-8px_rgba(9,9,11,0.08)] dark:border-zinc-800/90 dark:bg-[#0D0D10] dark:shadow-[0_24px_56px_-22px_rgba(0,0,0,0.85)]",
            onmounted: move |evt| {
                let data = evt.data();
                spawn(async move {
                    if let Ok(r) = data.get_client_rect().await {
                        let w = Rect::from(r).width;
                        if w > 0.0 {
                            stage_w.set(w);
                            if !moved() {
                                chips.set(initial_hero_chips(w));
                            }
                        }
                    }
                });
            },
            div { class: "flex h-10 items-center justify-between border-b border-zinc-200/55 bg-zinc-50/70 px-3.5 dark:border-zinc-800/45 dark:bg-[#111114]",
                div { class: "flex items-center gap-2",
                    svg {
                        class: "h-3.5 w-3.5 text-zinc-400 dark:text-zinc-500",
                        "viewBox": "0 0 16 16",
                        fill: "none",
                        stroke: "currentColor",
                        "stroke-width": "1.4",
                        "aria-hidden": "true",
                        rect { x: "2.5", y: "2.5", width: "4", height: "4", rx: "0.75" }
                        rect { x: "9.5", y: "2.5", width: "4", height: "4", rx: "0.75" }
                        rect { x: "2.5", y: "9.5", width: "4", height: "4", rx: "0.75" }
                        rect { x: "9.5", y: "9.5", width: "4", height: "4", rx: "0.75" }
                    }
                    span { class: "font-mono text-[11.5px] font-medium text-zinc-600 dark:text-zinc-300",
                        "CanvasDropZone"
                    }
                }
                div { class: "flex items-center gap-2.5",
                    if moved() {
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                chips.set(initial_hero_chips(stage_w()));
                                moved.set(false);
                            },
                            class: "rounded px-1.5 py-0.5 text-[11px] font-medium text-zinc-500 transition hover:bg-zinc-950/[0.05] hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-white/[0.06] dark:hover:text-zinc-100",
                            "Reset"
                        }
                    } else {
                        span { class: "text-[11.5px] text-zinc-400 dark:text-zinc-500",
                            "Drag any primitive"
                        }
                    }
                }
            }
            DndProvider::<Chip> {
                LiveRegion::<Chip> {}
                CanvasDropZone::<Chip> {
                    id: HERO_BOARD,
                    bounds,
                    label: "Hero playground",
                    on_drop: move |d: CanvasDrop<Chip>| {
                        let mut list = chips.write();
                        if let Some(ix) = list.iter().position(|c| c.id == d.payload.id) {
                            let mut c = list.remove(ix);
                            c.x = d.position.x;
                            c.y = d.position.y;
                            list.push(c);
                            moved.set(true);
                        }
                    },
                    class: "dnd-workflow-grid relative h-[340px] overflow-hidden transition data-over:bg-zinc-100/40 dark:data-over:bg-zinc-900/30",
                    HeroChips { chips, bounds }
                }
            }
        }
    }
}

#[component]
fn HeroChips(chips: Signal<Vec<Chip>>, bounds: Bounds) -> Element {
    let dnd = use_dnd::<Chip>();
    let registry = use_zone_registry::<Chip>();
    let active_drag: Option<(u32, Point)> = if dnd.dragging() && dnd.mode().is_pointer() {
        dnd.payload().and_then(|p| {
            registry.cached_rect(HERO_BOARD).map(|rect| {
                let pointer = client_to_canvas(dnd.pointer(), rect);
                let pos = canvas_position(pointer, dnd.grab(), None, Some(bounds));
                (p.id, pos)
            })
        })
    } else {
        None
    };
    let activation = ActivationPolicy::surface(ActivationConstraint::Distance(2.0));
    let chip_list = chips.read().clone();

    // Each list item must be the keyed `Draggable` itself. A key nested inside
    // a `for` body leaves the items unkeyed, so moving the dropped chip to the
    // end (to draw it on top) re-created it and every chip after it.
    rsx! {
        {chip_list.into_iter().map(|chip| {
            let dragging_this = active_drag.is_some_and(|(id, _)| id == chip.id);
            let p = active_drag
                .and_then(|(id, pos)| (id == chip.id).then_some(pos))
                .unwrap_or_else(|| Point::new(chip.x, chip.y));
            let will_change = if dragging_this { " will-change: transform;" } else { "" };
            rsx! {
                Draggable::<Chip> {
                    key: "{chip.id}",
                    payload: chip.clone(),
                    activation: activation.clone(),
                    touch: TouchSense::Immediate,
                    label: chip.label,
                    style: format!(
                        "position: absolute; left: 0; top: 0; transform: translate3d({:.1}px, {:.1}px, 0);{will_change}",
                        p.x, p.y
                    ),
                    class: "group inline-flex cursor-grab select-none items-center gap-2 rounded-lg border border-zinc-200/90 bg-white px-3 py-1.5 font-mono text-[12px] font-medium text-zinc-800 shadow-[0_1px_2px_rgba(9,9,11,0.06)] transition-shadow hover:border-zinc-300 hover:shadow-[0_6px_16px_-4px_rgba(9,9,11,0.1)] active:cursor-grabbing data-dragging:z-10 data-dragging:border-zinc-400 data-dragging:shadow-[0_14px_28px_-8px_rgba(9,9,11,0.2)] dark:border-zinc-800 dark:bg-[#141418] dark:text-zinc-100 dark:shadow-[0_1px_2px_rgba(0,0,0,0.5)] dark:hover:border-zinc-700 dark:data-dragging:border-zinc-500 dark:data-dragging:shadow-[0_16px_32px_-8px_rgba(0,0,0,0.85)]",
                    GripIcon {}
                    span { class: "h-2 w-2 rounded-[2px] {chip.dot}" }
                    span { "{chip.label}" }
                }
            }
        })}
    }
}

#[component]
fn Home() -> Element {
    let groups = nav();
    let total: usize = groups.iter().map(|(_, items)| items.len()).sum();
    let mut copied = use_signal(|| false);

    rsx! {
        section { class: "flex min-h-[calc(100vh-3.5rem)] items-center py-12 sm:py-16",
            div { class: "grid w-full grid-cols-1 items-center gap-10 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.08fr)] lg:gap-12",
                div { class: "text-left",
                    div { class: "inline-flex items-center gap-2 rounded-md border border-zinc-200/90 bg-zinc-50/90 px-2.5 py-1 font-mono text-[11px] font-medium text-zinc-600 dark:border-zinc-800 dark:bg-zinc-900/90 dark:text-zinc-400",
                        span { "{total} primitives" }
                        span { class: "text-zinc-300 dark:text-zinc-700", "·" }
                        span { "Accessible" }
                        span { class: "text-zinc-300 dark:text-zinc-700", "·" }
                        span { "Zero JS" }
                    }

                    h1 { class: "mt-6 text-4xl font-semibold leading-[1.06] tracking-[-0.04em] text-zinc-950 sm:text-[52px] dark:text-zinc-50",
                        span { class: "block", "Pick it up." }
                        span { class: "block text-zinc-400 dark:text-zinc-500", "Put it anywhere." }
                    }
                    p { class: "mt-5 max-w-md text-[15px] leading-relaxed text-zinc-500 sm:text-[15.5px] dark:text-zinc-400",
                        "Accessible, headless drag-and-drop primitives for Dioxus. Typed Rust components for lists, boards, trees, canvases, and native file drops."
                    }

                    div { class: "mt-7 flex flex-wrap items-center gap-2.5",
                        Link {
                            to: Route::ReadingListPage {},
                            class: "inline-flex h-10 items-center gap-1.5 rounded-lg bg-zinc-950 px-4 text-[13px] font-medium text-white shadow-xs transition hover:bg-zinc-800 dark:bg-zinc-100 dark:text-zinc-950 dark:hover:bg-zinc-200",
                            "Explore components"
                            span { "→" }
                        }
                        button {
                            r#type: "button",
                            title: "Copy install command",
                            onclick: move |_| {
                                let _ = document::eval(
                                    "navigator.clipboard && navigator.clipboard.writeText('cargo add dioxus-dnd --features web')",
                                );
                                copied.set(true);
                                spawn(async move {
                                    let _ = document::eval(
                                        "await new Promise(r => setTimeout(r, 1600));",
                                    )
                                    .await;
                                    copied.set(false);
                                });
                            },
                            class: "group inline-flex h-10 items-center gap-2 rounded-lg border border-zinc-200/90 bg-zinc-50/80 px-3 font-mono text-[11.5px] text-zinc-700 transition hover:border-transparent hover:bg-zinc-100 dark:border-zinc-800 dark:bg-zinc-900/80 dark:text-zinc-300 dark:hover:border-transparent dark:hover:bg-zinc-800/85",
                            span { "cargo add dioxus-dnd --features web" }
                            if copied() {
                                svg {
                                    class: "h-3.5 w-3.5 shrink-0 text-emerald-600 dark:text-emerald-400",
                                    "viewBox": "0 0 16 16",
                                    fill: "none",
                                    stroke: "currentColor",
                                    "stroke-width": "1.8",
                                    "stroke-linecap": "round",
                                    "stroke-linejoin": "round",
                                    "aria-hidden": "true",
                                    path { d: "M3.5 8.5 6.5 11.5 12.5 4.5" }
                                }
                            } else {
                                svg {
                                    class: "h-3.5 w-3.5 shrink-0 text-zinc-400 transition group-hover:text-zinc-700 dark:text-zinc-500 dark:group-hover:text-zinc-200",
                                    "viewBox": "0 0 16 16",
                                    fill: "none",
                                    stroke: "currentColor",
                                    "stroke-width": "1.5",
                                    "stroke-linecap": "round",
                                    "stroke-linejoin": "round",
                                    "aria-hidden": "true",
                                    rect { x: "5.5", y: "5.5", width: "8", height: "8", rx: "1.5" }
                                    path { d: "M10.5 5.5V4A1.5 1.5 0 0 0 9 2.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5" }
                                }
                            }
                        }
                    }

                    div { class: "mt-8 flex flex-wrap items-center gap-x-3.5 gap-y-1.5 border-t border-zinc-200/45 pt-5 text-[11.5px] text-zinc-400 dark:border-zinc-800/40 dark:text-zinc-500",
                        for feature in [
                            "Pointer",
                            "Touch",
                            "Keyboard",
                            "WCAG 2.2",
                            "ARIA live",
                            "RTL",
                            "i18n",
                            "Multi-window",
                        ] {
                            span { key: "{feature}", "{feature}" }
                        }
                    }
                }

                div { class: "w-full",
                    HeroPlayground {}
                }
            }
        }

        section { class: "border-t border-zinc-200/45 py-14 dark:border-zinc-800/40",
            div { class: "mb-8 flex items-baseline justify-between gap-4",
                div {
                    h2 { class: "text-xl font-semibold tracking-tight text-zinc-950 dark:text-zinc-50",
                        "Components"
                    }
                    p { class: "mt-1 text-[13.5px] text-zinc-500 dark:text-zinc-400",
                        "Click any primitive to open its interactive playground and API reference."
                    }
                }
                span { class: "font-mono text-[12px] text-zinc-400 dark:text-zinc-500",
                    "{total} demos"
                }
            }

            div { class: "space-y-9",
                for (group, items) in groups {
                    div { key: "{group}",
                        div { class: "mb-3 flex items-center justify-between border-b border-zinc-200/45 pb-2 dark:border-zinc-800/40",
                            h3 { class: "text-[13px] font-semibold text-zinc-900 dark:text-zinc-100",
                                "{group}"
                            }
                            span { class: "font-mono text-[11px] text-zinc-400 dark:text-zinc-500",
                                "{items.len()}"
                            }
                        }
                        div { class: "grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3",
                            for item in items {
                                Link {
                                    key: "{item.title}",
                                    to: item.route.clone(),
                                    class: "group flex flex-col justify-between rounded-lg border border-zinc-200/80 bg-white p-3.5 transition hover:border-transparent hover:bg-zinc-100/85 dark:border-zinc-800/80 dark:bg-zinc-900/50 dark:hover:border-transparent dark:hover:bg-zinc-800/75",
                                    div {
                                        div { class: "flex items-center justify-between gap-2",
                                            span { class: "text-[13.5px] font-medium text-zinc-950 transition-colors group-hover:text-blue-600 dark:text-zinc-100 dark:group-hover:text-blue-400",
                                                "{item.title}"
                                            }
                                            code { class: "rounded bg-zinc-100 px-1.5 py-0.5 text-[10.5px] text-zinc-600 transition-colors group-hover:bg-white/80 dark:bg-zinc-800 dark:text-zinc-300 dark:group-hover:bg-zinc-700/70",
                                                "{item.primitive}"
                                            }
                                        }
                                        p { class: "mt-1.5 text-[12.5px] leading-snug text-zinc-500 dark:text-zinc-400",
                                            "{item.blurb}"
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
}
