//! Music folders: clone or move entire playlist folders or individual tracks,
//! with a clean Replace / Duplicate prompt when dropped tracks already exist.

use std::collections::HashMap;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn MusicLibraryPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Music folders",
            primitive: "DropEffect::Copy",
            summary: "Clone an entire playlist folder or individual tracks across folders, prompting to replace or duplicate on conflicts.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Drag a folder or track across; drop an existing track again to choose Replace or Duplicate",
            MusicLibraryDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Cloning with DropEffect::Copy",
                rows: vec![
                    ("Draggable::effect", "DropEffect", "Set DropEffect::Copy to clone by default, or Move and hold Cmd / Ctrl on release to copy."),
                    ("DropZone::allowed_effects", "DropEffects", "Declare DropEffects::COPY | DropEffects::MOVE so targets accept clones and moves."),
                    ("DropZone::accepts", "Callback<T, bool>", "Rejects dropping a folder or track back onto its own source folder."),
                    ("DropOutcome::effect", "DropEffect", "Inspect o.effect == DropEffect::Copy on drop to assign fresh ids while keeping the source intact."),
                    ("try_apply_clone_or_move", "fn(&mut HashMap, DropOutcome, key, clone)", "One-call helper for cloning or moving items across HashMap<ZoneId, Vec<T>> zones."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"#[derive(Clone, Copy, PartialEq, Eq)]
enum ConflictAction {
    Replace,
    Duplicate,
}

#[derive(Clone, PartialEq)]
enum MusicDrag {
    Track { from: ZoneId, track: Track },
    Folder { from: ZoneId, name: &'static str, tracks: Vec<Track> },
}

let handle_drop = move |o: DropOutcome<MusicDrag>| {
    let Some(pending) = PendingDrop::from_outcome(&folders.read(), o) else {
        return;
    };
    if pending.duplicates > 0 {
        conflict.set(Some(pending));
    } else {
        commit_drop(&mut folders.write(), &mut next_id, pending, ConflictAction::Duplicate);
    }
};

DropZone::<MusicDrag> {
    id: folder_id,
    allowed_effects: DropEffects::COPY | DropEffects::MOVE,
    accepts: move |drag: MusicDrag| drag.source() != folder_id,
    on_drop: handle_drop,
    Draggable::<MusicDrag> {
        payload: MusicDrag::Folder { from: folder_id, name, tracks: tracks.clone() },
        zone: folder_id,
        effect: mode,
        FolderCard { name, tracks }
    }
}"#;

const LATE_NIGHT: ZoneId = ZoneId::new(7100);
const SHARED_MIX: ZoneId = ZoneId::new(7101);

#[derive(Clone, PartialEq)]
struct Track {
    id: u32,
    title: &'static str,
    artist: &'static str,
    dur: &'static str,
}

impl Track {
    fn same_song(&self, other: &Self) -> bool {
        self.title == other.title && self.artist == other.artist
    }
}

#[derive(Clone, PartialEq)]
enum MusicDrag {
    Track {
        from: ZoneId,
        track: Track,
    },
    Folder {
        from: ZoneId,
        name: &'static str,
        subtitle: &'static str,
        tracks: Vec<Track>,
    },
}

impl MusicDrag {
    fn source(&self) -> ZoneId {
        match self {
            Self::Track { from, .. } | Self::Folder { from, .. } => *from,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConflictAction {
    Replace,
    Duplicate,
}

#[derive(Clone, PartialEq)]
struct PendingDrop {
    from: ZoneId,
    to: ZoneId,
    effect: DropEffect,
    source_name: &'static str,
    tracks: Vec<Track>,
    duplicates: usize,
}

impl PendingDrop {
    fn from_outcome(
        folders: &HashMap<ZoneId, Vec<Track>>,
        outcome: DropOutcome<MusicDrag>,
    ) -> Option<Self> {
        let to = outcome.to;
        let (from, source_name, tracks) = match outcome.payload {
            MusicDrag::Track { from, track } => (from, track.title, vec![track]),
            MusicDrag::Folder {
                from, name, tracks, ..
            } => (from, name, tracks),
        };
        if from == to || tracks.is_empty() {
            return None;
        }
        let existing = folders.get(&to).map(Vec::as_slice).unwrap_or(&[]);
        let duplicates = tracks
            .iter()
            .filter(|t| existing.iter().any(|e| e.same_song(t)))
            .count();
        Some(Self {
            from,
            to,
            effect: outcome.effect,
            source_name,
            tracks,
            duplicates,
        })
    }

    fn conflict_summary(&self) -> String {
        let target = folder_name(self.to);
        if self.tracks.len() == 1 {
            format!("\"{}\" already exists in {target}.", self.tracks[0].title)
        } else if self.duplicates == 1 {
            format!(
                "1 track from {} already exists in {target}.",
                self.source_name
            )
        } else {
            format!(
                "{} tracks from {} already exist in {target}.",
                self.duplicates, self.source_name
            )
        }
    }
}

fn commit_drop(
    folders: &mut HashMap<ZoneId, Vec<Track>>,
    next_id: &mut Signal<u32>,
    drop: PendingDrop,
    action: ConflictAction,
) -> String {
    let copy = drop.effect == DropEffect::Copy;
    let count = drop.tracks.len();
    let target_name = folder_name(drop.to);

    if !copy {
        if let Some(src) = folders.get_mut(&drop.from) {
            let moved_ids: Vec<u32> = drop.tracks.iter().map(|t| t.id).collect();
            src.retain(|t| !moved_ids.contains(&t.id));
        }
    }

    let dest = folders.entry(drop.to).or_default();
    for mut track in drop.tracks {
        if copy {
            let fresh = next_id();
            *next_id += 1;
            track.id = fresh;
        }
        match action {
            ConflictAction::Replace => {
                if let Some(slot) = dest.iter_mut().find(|e| e.same_song(&track)) {
                    *slot = track;
                } else {
                    dest.push(track);
                }
            }
            ConflictAction::Duplicate => dest.push(track),
        }
    }

    let verb = match (drop.duplicates > 0, action, copy) {
        (true, ConflictAction::Replace, _) => "Replaced",
        (true, ConflictAction::Duplicate, _) => "Duplicated",
        (false, _, true) => "Cloned",
        (false, _, false) => "Moved",
    };
    if count == 1 {
        format!("{verb} \"{}\" → {target_name}", drop.source_name)
    } else {
        format!("{verb} {count} tracks → {target_name}")
    }
}

fn initial_folders() -> HashMap<ZoneId, Vec<Track>> {
    let mut map = HashMap::new();
    map.insert(
        LATE_NIGHT,
        vec![
            Track {
                id: 1,
                title: "Nightcall",
                artist: "Kavinsky",
                dur: "4:18",
            },
            Track {
                id: 2,
                title: "Midnight City",
                artist: "M83",
                dur: "4:03",
            },
            Track {
                id: 3,
                title: "Resonance",
                artist: "HOME",
                dur: "3:32",
            },
            Track {
                id: 4,
                title: "A Real Hero",
                artist: "College & Electric Youth",
                dur: "4:27",
            },
        ],
    );
    map.insert(
        SHARED_MIX,
        vec![
            Track {
                id: 5,
                title: "Redbone",
                artist: "Childish Gambino",
                dur: "5:27",
            },
            Track {
                id: 6,
                title: "Teardrop",
                artist: "Massive Attack",
                dur: "5:29",
            },
        ],
    );
    map
}

fn folder_name(id: ZoneId) -> &'static str {
    if id == LATE_NIGHT {
        "Late Night Drive"
    } else {
        "Shared Mix"
    }
}

#[component]
fn MusicNoteIcon() -> Element {
    rsx! {
        svg {
            class: "h-3.5 w-3.5 shrink-0 text-zinc-400 transition-colors group-hover:text-zinc-600 dark:text-zinc-500 dark:group-hover:text-zinc-300",
            "viewBox": "0 0 18 18",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.5",
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            "aria-hidden": "true",
            line { x1: "5.75", y1: "7.25", x2: "5.75", y2: "13.75" }
            line { x1: "14.75", y1: "5.75", x2: "14.75", y2: "12.25" }
            path { d: "M6.586,3.361l7-1.167c.61-.102,1.164,.368,1.164,.986v2.57l-9,1.5v-2.903c0-.489,.353-.906,.836-.986Z" }
            circle { cx: "3.75", cy: "13.75", r: "2" }
            circle { cx: "12.75", cy: "12.25", r: "2" }
        }
    }
}

#[component]
fn PlaylistFolderIcon() -> Element {
    rsx! {
        svg {
            class: "h-4 w-4 shrink-0 text-zinc-600 dark:text-zinc-300",
            "viewBox": "0 0 18 18",
            fill: "none",
            stroke: "currentColor",
            "stroke-width": "1.5",
            "stroke-linecap": "round",
            "stroke-linejoin": "round",
            "aria-hidden": "true",
            path { d: "M2.25,8.75V4.75c0-1.105,.895-2,2-2h1.951c.607,0,1.18,.275,1.56,.748l.603,.752h5.386c1.105,0,2,.895,2,2v2.844" }
            path { d: "M4.25,6.75H13.75c1.105,0,2,.895,2,2v4.5c0,1.105-.895,2-2,2H4.25c-1.105,0-2-.895-2-2v-4.5c0-1.105,.895-2,2-2Z" }
        }
    }
}

#[component]
fn FolderHeaderFace(name: &'static str, subtitle: &'static str, count: usize) -> Element {
    rsx! {
        div { class: "flex items-center justify-between gap-2.5 border-b border-zinc-100 bg-zinc-50/60 px-3.5 py-3 dark:border-zinc-800/80 dark:bg-zinc-900/60",
            div { class: "flex min-w-0 items-center gap-2.5",
                div { class: "grid h-8 w-8 shrink-0 place-items-center rounded-lg border border-zinc-200/80 bg-white shadow-2xs dark:border-zinc-800 dark:bg-[#141417] dark:shadow-none",
                    PlaylistFolderIcon {}
                }
                div { class: "min-w-0",
                    div { class: "truncate text-[13px] font-semibold tracking-[-0.01em] text-zinc-900 dark:text-zinc-100",
                        "{name}"
                    }
                    div { class: "truncate text-[11px] text-zinc-500 dark:text-zinc-400",
                        "{subtitle}"
                    }
                }
            }
            span { class: "shrink-0 rounded-md border border-zinc-200/80 bg-white px-1.5 py-0.5 font-mono text-[10.5px] tabular-nums text-zinc-500 dark:border-zinc-800 dark:bg-[#141417] dark:text-zinc-400",
                "{count}"
            }
        }
    }
}

#[component]
fn TrackRowFace(track: Track) -> Element {
    rsx! {
        div { class: "flex items-center gap-2.5 text-[12.5px]",
            GripIcon {}
            MusicNoteIcon {}
            div { class: "min-w-0 flex-1",
                div { class: "truncate font-medium text-zinc-900 dark:text-zinc-100",
                    "{track.title}"
                }
                div { class: "truncate text-[11px] text-zinc-500 dark:text-zinc-400",
                    "{track.artist}"
                }
            }
            span { class: "shrink-0 font-mono text-[10.5px] tabular-nums text-zinc-400 dark:text-zinc-500",
                "{track.dur}"
            }
        }
    }
}

#[component]
fn MusicLibraryDemo() -> Element {
    let mut folders = use_signal(initial_folders);
    let mut next_id = use_signal(|| 100u32);
    let mut effect_mode = use_signal(|| DropEffect::Copy);
    let mut status = use_signal(String::new);
    let mut conflict = use_signal(|| None::<PendingDrop>);

    let mode = effect_mode();
    let is_copy = mode == DropEffect::Copy;
    let is_modified = !status.read().is_empty();

    let handle_drop = move |o: DropOutcome<MusicDrag>| {
        let Some(pending) = PendingDrop::from_outcome(&folders.read(), o) else {
            return;
        };
        if pending.duplicates > 0 {
            conflict.set(Some(pending));
        } else {
            let msg = commit_drop(
                &mut folders.write(),
                &mut next_id,
                pending,
                ConflictAction::Duplicate,
            );
            status.set(msg);
        }
    };

    let mut resolve_conflict = move |action: ConflictAction| {
        if let Some(pending) = conflict.write().take() {
            let msg = commit_drop(&mut folders.write(), &mut next_id, pending, action);
            status.set(msg);
        }
    };

    rsx! {
        DndProvider::<MusicDrag> {
            LiveRegion::<MusicDrag> {}
            div { class: "mx-auto w-full max-w-2xl space-y-3.5",
                div { class: "flex flex-wrap items-center justify-between gap-2",
                    div { class: SEG_TRACK,
                        button {
                            r#type: "button",
                            aria_pressed: if is_copy { "true" } else { "false" },
                            class: seg_tab(is_copy),
                            onclick: move |_| effect_mode.set(DropEffect::Copy),
                            "Clone"
                        }
                        button {
                            r#type: "button",
                            aria_pressed: if !is_copy { "true" } else { "false" },
                            class: seg_tab(!is_copy),
                            onclick: move |_| effect_mode.set(DropEffect::Move),
                            "Move"
                        }
                    }
                    div { class: "flex items-center gap-2",
                        if is_modified {
                            span { class: "font-mono text-[11px] text-zinc-500 dark:text-zinc-400",
                                "{status}"
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| {
                                    folders.set(initial_folders());
                                    status.set(String::new());
                                    conflict.set(None);
                                },
                                class: "rounded-md border border-zinc-200 bg-white px-2 py-0.5 text-[11px] font-medium text-zinc-600 transition hover:border-zinc-300 hover:text-zinc-950 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-zinc-700 dark:hover:text-zinc-100",
                                "Reset"
                            }
                        }
                    }
                }

                if let Some(pending) = conflict.read().clone() {
                    div {
                        role: "alertdialog",
                        aria_label: "Duplicate track conflict",
                        class: "flex flex-wrap items-center justify-between gap-3 rounded-xl border border-zinc-200/90 bg-white px-3.5 py-2.5 shadow-[0_4px_16px_-6px_rgba(9,9,11,0.08)] dark:border-zinc-700/80 dark:bg-[#151519] dark:shadow-[0_10px_28px_-10px_rgba(0,0,0,0.75)]",
                        p { class: "min-w-0 flex-1 text-[12px] text-zinc-700 dark:text-zinc-200",
                            "{pending.conflict_summary()}"
                        }
                        div { class: "flex shrink-0 items-center gap-1.5",
                            button {
                                r#type: "button",
                                onclick: move |_| conflict.set(None),
                                class: "h-7 rounded-md px-2 text-[11.5px] font-medium text-zinc-500 transition hover:bg-zinc-100 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-100",
                                "Cancel"
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| resolve_conflict(ConflictAction::Duplicate),
                                class: "h-7 rounded-md border border-zinc-200 bg-white px-2.5 text-[11.5px] font-medium text-zinc-700 transition hover:border-zinc-300 hover:text-zinc-950 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:border-zinc-600 dark:hover:text-zinc-50",
                                "Duplicate"
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| resolve_conflict(ConflictAction::Replace),
                                class: "h-7 rounded-md border border-zinc-900 bg-zinc-900 px-2.5 text-[11.5px] font-medium text-white transition hover:bg-zinc-800 dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950 dark:hover:bg-zinc-200",
                                "Replace"
                            }
                        }
                    }
                }

                div { class: "grid grid-cols-1 items-start gap-4 sm:grid-cols-2",
                    for (folder_id, name, subtitle) in [
                        (LATE_NIGHT, "Late Night Drive", "Personal playlist"),
                        (SHARED_MIX, "Shared Mix", "Collaborative folder"),
                    ] {
                        {
                            let tracks = folders.read().get(&folder_id).cloned().unwrap_or_default();
                            let count = tracks.len();
                            rsx! {
                                DropZone::<MusicDrag> {
                                    key: "{folder_id:?}",
                                    id: folder_id,
                                    label: name,
                                    allowed_effects: DropEffects::COPY | DropEffects::MOVE,
                                    accepts: move |drag: MusicDrag| drag.source() != folder_id,
                                    on_drop: handle_drop,
                                    class: "rounded-xl transition data-over:ring-1 data-over:ring-zinc-400/90 dark:data-over:ring-zinc-500/80",

                                    // Full folder card is draggable; inner tracks isolate their own drags
                                    Draggable::<MusicDrag> {
                                        payload: MusicDrag::Folder {
                                            from: folder_id,
                                            name,
                                            subtitle,
                                            tracks: tracks.clone(),
                                        },
                                        zone: folder_id,
                                        effect: mode,
                                        disabled: tracks.is_empty(),
                                        label: format!("{name} ({count} tracks)"),
                                        class: "flex cursor-grab select-none flex-col overflow-hidden rounded-xl border border-zinc-200/90 bg-white shadow-[0_1px_3px_rgba(9,9,11,0.04)] transition hover:border-zinc-300/90 active:cursor-grabbing data-dragging:opacity-50 data-disabled:cursor-default data-disabled:hover:border-zinc-200/90 dark:border-zinc-800/90 dark:bg-[#111114] dark:shadow-[0_10px_28px_-14px_rgba(0,0,0,0.7)] dark:hover:border-zinc-700/90 dark:data-disabled:hover:border-zinc-800/90",

                                        FolderHeaderFace { name, subtitle, count }

                                        div { class: "divide-y divide-zinc-100/90 dark:divide-zinc-800/75",
                                            if tracks.is_empty() {
                                                div { class: "grid min-h-36 place-items-center px-4 py-8 text-center text-[12px] text-zinc-400 dark:text-zinc-500",
                                                    "Drop a track or playlist here"
                                                }
                                            } else {
                                                for track in tracks {
                                                    Draggable::<MusicDrag> {
                                                        key: "{track.id}",
                                                        payload: MusicDrag::Track {
                                                            from: folder_id,
                                                            track: track.clone(),
                                                        },
                                                        zone: folder_id,
                                                        effect: mode,
                                                        label: track.title,
                                                        class: "group block cursor-grab select-none px-3.5 py-2.5 transition hover:bg-zinc-50/90 active:cursor-grabbing data-dragging:opacity-40 dark:hover:bg-zinc-800/45",
                                                        TrackRowFace { track }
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
            DragOverlay::<MusicDrag> {
                match_source: true,
                class: "pointer-events-none",
                MusicDragGhost {}
            }
        }
    }
}

#[component]
fn MusicDragGhost() -> Element {
    let dnd = use_dnd::<MusicDrag>();
    rsx! {
        if let Some(payload) = dnd.payload() {
            match payload {
                MusicDrag::Folder {
                    name,
                    subtitle,
                    tracks,
                    ..
                } => rsx! {
                    div { class: "flex h-full w-full flex-col overflow-hidden rounded-xl border border-zinc-300 bg-white shadow-[0_22px_48px_-12px_rgba(9,9,11,0.24),0_4px_12px_rgba(9,9,11,0.08)] dark:border-zinc-700 dark:bg-[#141418] dark:shadow-[0_24px_56px_-12px_rgba(0,0,0,0.88)]",
                        FolderHeaderFace { name, subtitle, count: tracks.len() }
                        div { class: "divide-y divide-zinc-100/90 dark:divide-zinc-800/75",
                            for track in tracks {
                                div {
                                    key: "{track.id}",
                                    class: "px-3.5 py-2.5",
                                    TrackRowFace { track }
                                }
                            }
                        }
                    }
                },
                MusicDrag::Track { track, .. } => rsx! {
                    div { class: "flex h-full w-full items-center rounded-lg border border-zinc-300 bg-white px-3.5 py-2.5 shadow-[0_14px_34px_-8px_rgba(9,9,11,0.22),0_2px_8px_rgba(9,9,11,0.08)] dark:border-zinc-700 dark:bg-[#16161A] dark:shadow-[0_18px_40px_-8px_rgba(0,0,0,0.85)]",
                        div { class: "w-full",
                            TrackRowFace { track }
                        }
                    }
                },
            }
        }
    }
}
