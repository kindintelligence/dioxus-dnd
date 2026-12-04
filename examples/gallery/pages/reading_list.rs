//! Reading list: core Draggable / DropZone + DragOverlay / SettleSlot +
//! localized DndStrings / LiveRegion screen-reader announcements.

use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_i18n::{prelude::*, t};
use unic_langid::langid;

use crate::ui::*;

#[component]
pub fn ReadingListPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Reading list",
            primitive: "Draggable · DropZone · LiveRegion",
            summary: "Move typed Rust values between zones with a size-matched settle overlay and localized live announcements.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag books between shelves, or press Space + arrows + Enter to inspect live announcements",
            ReadingListDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Draggable<T>",
                rows: vec![
                    ("payload", "T, required", "Typed value delivered to the receiving zone."),
                    ("zone", "Option<ZoneId>", "Source zone reported in DropOutcome::source."),
                    ("effect", "DropEffect = Move", "Base drop effect (Move, Copy, Link, None)."),
                    ("disabled", "bool = false", "Disables dragging and sets data-disabled."),
                    ("activation", "ActivationPolicy", "Drag startup policy (Surface/Handle/Manual and distance or delay)."),
                    ("as_tag", "ElementTag = Div", "Semantic HTML tag (e.g. Li, Tr, Td) without wrapper divs."),
                    ("label", "Option<String>", "Accessible name announced on keyboard pickup."),
                ],
            }
            PropsTable {
                title: "DropZone<T> & DragOverlay<T>",
                rows: vec![
                    ("on_drop", "EventHandler<DropOutcome<T>>", "Invoked when an accepted payload drops here."),
                    ("accepts", "Option<Callback<DropQuery<T>, bool>>", "Predicate over payload, source zone, effect, input mode, and drag id controlling zone eligibility and highlights (sets data-rejected on refusals)."),
                    ("render / render_snapshot", "Callback<T | DragSnapshot<T>, Element>", "Renders the DragOverlay ghost directly from the active payload without a child hook."),
                    ("settle", "Option<SettleConfig>", "Glides DragOverlay into the landing slot on pointer drop."),
                    ("match_source", "bool = false", "Sizes DragOverlay to the grabbed element's exact rect."),
                ],
            }
            PropsTable {
                title: "DndStrings, Direction & LiveRegion<T>",
                rows: vec![
                    ("DndProvider / SortableProvider { dir }", "Direction = Ltr", "Direction::Ltr (default) or Direction::Rtl; mirrors keyboard Left/Right traversal and spatial zone sorting."),
                    ("LiveRegion<T>", "component", "Renders an accessible aria-live=\"polite\" status region inside DndProvider."),
                    ("picked_up / dropped_in", "Rc<dyn Fn(&str) -> String>", "Keyboard pickup and drop announcement formatters."),
                    ("over / over_inside", "Rc<dyn Fn(...) -> String>", "Target zone navigation announcements (flat and nested)."),
                    ("cancelled / no_targets", "Rc<dyn Fn() -> String>", "Escape cancellation and empty-target feedback."),
                    ("move_up / move_down", "Rc<dyn Fn(&str) -> String>", "Localized aria-labels for ReorderButtons."),
                    ("selection_count", "Rc<dyn Fn(usize) -> String>", "Localized plural badge formatter for SelectionCount."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"use_context_provider(|| DndStrings {
    picked_up: Rc::new(|name| t!("picked-up", name: name)),
    over: Rc::new(|name| t!("over", name: name)),
    dropped_in: Rc::new(|name| t!("dropped-in", name: name)),
    cancelled: Rc::new(|| t!("cancelled")),
    ..Default::default()
});

DndProvider::<Card> {
    LiveRegion::<Card> {}
    Draggable::<Card> {
        payload: card.clone(),
        zone: SHELF_A,
        label: card.title.clone(),
        CardFace { card }
    }
    DropZone::<Card> {
        id: SHELF_B,
        label: t!("finished"),
        on_drop: move |o: DropOutcome<Card>| shelve(o.payload, o.to),
        "Drop here"
    }
    DragOverlay::<Card> {
        settle: SettleConfig::default(),
        match_source: true,
        render: move |card: Card| rsx! { CardFace { card } },
    }
}"#;

const EN_FTL: &str = r#"
picked-up = Picked up { $name }. Use arrow keys to choose a shelf, Enter to drop, Escape to cancel.
dragging-book = Moving { $name } — drop on a shelf.
dragging-over = Moving { $name } → { $zone }.
over = Over { $name }.
over-inside = Over { $name }, inside { $parent }.
no-targets = No shelves available.
no-target-selected = No shelf selected.
dropped-in = Dropped in { $name }.
cancelled = Drag cancelled.
item = book
zone-n = shelf { $n }
reading = Reading
reading-hint = In progress
finished = Finished
finished-hint = Done
quiet = Drag or use Space + arrows to inspect live aria-live announcements
"#;

const ES_FTL: &str = r#"
picked-up = Recogiste { $name }. Usa las flechas para elegir un estante, Enter para soltar, Escape para cancelar.
dragging-book = Moviendo { $name } — suéltalo en un estante.
dragging-over = Moviendo { $name } → { $zone }.
over = Sobre { $name }.
over-inside = Sobre { $name }, dentro de { $parent }.
no-targets = No hay estantes disponibles.
no-target-selected = Ningún estante seleccionado.
dropped-in = Soltado en { $name }.
cancelled = Arrastre cancelado.
item = libro
zone-n = estante { $n }
reading = Leyendo
reading-hint = En curso
finished = Terminados
finished-hint = Listo
quiet = Arrastra o usa Espacio + flechas para ver los anuncios aria-live
"#;

const TODO: ZoneId = ZoneId::new(9001);
const DONE: ZoneId = ZoneId::new(9002);

#[component]
fn ReadingListDemo() -> Element {
    let mut i18n = use_init_i18n(|| {
        I18nConfig::new(langid!("en"))
            .with_locale((langid!("en"), EN_FTL))
            .with_locale((langid!("es"), ES_FTL))
            .with_fallback(langid!("en"))
    });
    use_context_provider(|| DndStrings {
        picked_up: Rc::new(|name| t!("picked-up", name: name)),
        over: Rc::new(|name| t!("over", name: name)),
        over_inside: Rc::new(|name, parent| t!("over-inside", name: name, parent: parent)),
        no_targets: Rc::new(|| t!("no-targets")),
        no_target_selected: Rc::new(|| t!("no-target-selected")),
        dropped_in: Rc::new(|name| t!("dropped-in", name: name)),
        cancelled: Rc::new(|| t!("cancelled")),
        item: Rc::new(|| t!("item")),
        zone: Rc::new(|id: ZoneId| t!("zone-n", n: id.as_u64())),
        ..Default::default()
    });

    let mut bins = use_signal(|| {
        let mut m: HashMap<ZoneId, Vec<Card>> = HashMap::new();
        m.insert(
            TODO,
            vec![
                Card::new(1, "The Creative Act", "Rick Rubin"),
                Card::new(2, "Piranesi", "Susanna Clarke"),
                Card::new(3, "Klara and the Sun", "Kazuo Ishiguro"),
            ],
        );
        m.insert(
            DONE,
            vec![Card::new(4, "Tomorrow, and Tomorrow", "Gabrielle Zevin")],
        );
        m
    });
    let mut landing = use_signal(|| None::<u32>);
    let mut pointer_status = use_signal(String::new);
    let on_settled = use_callback(move |()| landing.set(None));
    let move_card = move |o: DropOutcome<Card>| {
        let id = o.payload.id;
        let mut b = bins.write();
        for cards in b.values_mut() {
            cards.retain(|c| c.id != id);
        }
        b.entry(o.to).or_default().push(o.payload);
        drop(b);
        if o.mode != DragMode::Keyboard {
            landing.set(Some(id));
            let shelf = if o.to == TODO {
                t!("reading")
            } else {
                t!("finished")
            };
            pointer_status.set(t!("dropped-in", name: shelf));
        } else {
            pointer_status.set(String::new());
        }
    };
    let language = i18n.language();
    let landing_id = landing();

    rsx! {
        div { class: "mb-3 flex flex-wrap items-center justify-between gap-2",
            div { class: SEG_TRACK,
                for (label, id) in [("English", langid!("en")), ("Español", langid!("es"))] {
                    button {
                        key: "{label}",
                        r#type: "button",
                        class: seg_tab(language == id),
                        aria_pressed: if language == id { "true" } else { "false" },
                        onclick: {
                            let id = id.clone();
                            move |_| i18n.set_language(id.clone())
                        },
                        "{label}"
                    }
                }
            }
            span { class: "font-mono text-[11px] text-zinc-400 dark:text-zinc-500",
                "DndStrings locale"
            }
        }
        DndProvider::<Card> {
            LiveRegion::<Card> {}
            div { class: "grid grid-cols-1 gap-4 sm:grid-cols-2",
                for (title_key, zone, hint_key) in [
                    ("reading", TODO, "reading-hint"),
                    ("finished", DONE, "finished-hint"),
                ] {
                    DropZone::<Card> {
                        key: "{zone}",
                        id: zone,
                        label: t!(title_key),
                        on_drop: move_card,
                        class: "dnd-reading-shelf {ZONE}",
                        div { class: "mb-1.5 flex items-center justify-between",
                            p { class: "text-[11.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                                {t!(title_key)}
                            }
                            span { class: "text-[11px] text-zinc-400 dark:text-zinc-500", {t!(hint_key)} }
                        }
                        for card in bins.read().get(&zone).cloned().unwrap_or_default() {
                            SettleSlot::<Card> {
                                key: "{card.id}",
                                active: landing_id == Some(card.id),
                                Draggable::<Card> {
                                    payload: card.clone(),
                                    zone,
                                    label: card.title.clone(),
                                    class: format!("dnd-reading-card {ITEM}"),
                                    div { class: ROW,
                                        CardFace { card: card.clone() }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            DragOverlay::<Card> {
                settle: gallery_settle().with_on_settled(on_settled),
                match_source: true,
                class: GHOST,
                render: move |card: Card| rsx! { CardFace { card } },
            }
            LiveAnnouncementBar { pointer_status }
        }
    }
}

#[component]
fn LiveAnnouncementBar(pointer_status: Signal<String>) -> Element {
    let dnd = use_dnd::<Card>();
    let announcement = dnd.announcement();
    let live_text = if !announcement.is_empty() {
        announcement
    } else if let Some(card) = dnd.payload() {
        if let Some(zone) = dnd.over() {
            let shelf = if zone == TODO {
                t!("reading")
            } else {
                t!("finished")
            };
            t!("dragging-over", name: card.title, zone: shelf)
        } else {
            t!("dragging-book", name: card.title)
        }
    } else {
        pointer_status.read().clone()
    };

    rsx! {
        div {
            aria_hidden: "true",
            class: "mt-3.5 flex items-center gap-2.5 rounded-lg border border-zinc-200/85 bg-zinc-50/85 px-3 py-2 font-mono text-[11.5px] text-zinc-700 dark:border-zinc-800/90 dark:bg-[#111114] dark:text-zinc-200",
            span { class: "shrink-0 rounded bg-zinc-200/80 px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-wider text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400",
                "aria-live"
            }
            if live_text.is_empty() {
                span { class: "truncate text-zinc-400 dark:text-zinc-500", {t!("quiet")} }
            } else {
                span { class: "truncate", "{live_text}" }
            }
        }
    }
}
