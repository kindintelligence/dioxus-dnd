//! Shift roster: 7-day weekly calendar built with DndProvider, DropZone::accepts_query,
//! DropEffect::Copy (bench assign) vs DropEffect::Move (reschedule / Alt-copy),
//! DragOverlay::render_snapshot + SettleSlot, segmented overtime progress bars, and live
//! rejection diagnostics.

use std::collections::HashMap;

use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn RosterPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Shift roster",
            primitive: "DropZone · accepts_query · render_snapshot",
            summary: "Seven-day Morning, Evening, and On Call shift calendar with segmented overtime progress bars, copy-from-bench staffing, move/Alt-copy rescheduling, and snapshot settle ghosts.",
        }
        DemoFrame {
            flush: true,
            code: SNIPPET,
            hint: "Drag staff from the left rail onto Morning, Evening, or On Call shifts · Hold Alt/Option to duplicate · Drag back left to unassign",
            RosterDemo {}
        }
        ApiSection {
            PropsTable {
                title: "Roster Calendar Primitives",
                rows: vec![
                    ("DropZone { accepts_query }", "Callback<DropQuery<T>, bool>", "Inspects payload, source zone (source), and proposed_effect to enforce slot capacity, duplicate, and weekly-hour caps."),
                    ("Draggable { effect: Copy / Move }", "DropEffect", "Bench staff copy onto multiple days while scheduled shifts move between slots (Alt/Option upgrades Move to Copy)."),
                    ("DropZone { allowed_effects }", "DropEffects", "Calendar cells accept MOVE | COPY; the Team unassign zone accepts MOVE only when query.source.is_some()."),
                    ("DragOverlay { render_snapshot, settle }", "Callback<DragSnapshot<T>, Element>", "Reads live snapshot.effect to display a Move or Copy badge on the floating ghost while settling into SettleSlot."),
                    ("ReleasePolicy::first_match + Sticky", "ReleasePolicy<T>", "Keeps hover smooth across thin 1px calendar grid hairlines without dropping target highlight."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"let release = ReleasePolicy::<RosterDrag>::first_match([
    CollisionStrategy::PointerWithin,
    CollisionStrategy::ClosestCorners,
])
.with_retention(HoverRetention::Sticky);

DndProvider::<RosterDrag> {
    release,
    LiveRegion::<RosterDrag> {}

    // Bench staff copy onto any open shift; scheduled shifts move across days.
    Draggable::<RosterDrag> {
        payload: RosterDrag { staff_id: person.id, assignment_id: None },
        effect: DropEffect::Copy,
        disabled: shift_count(person.id) >= MAX_SHIFTS,
        StaffCard { person, shifts: staff_shifts(person.id) }
    }

    // Each of the 7 days x 3 shifts (Morning, Evening, On Call) enforces rules via accepts_query.
    DropZone::<RosterDrag> {
        id: slot.zone_id(),
        label: slot.label(),
        allowed_effects: DropEffects::MOVE | DropEffects::COPY,
        accepts_query: move |q: DropQuery<RosterDrag>| can_assign(&roster.read(), slot, &q),
        on_drop: move |o: DropOutcome<RosterDrag>| assign_shift(&mut roster.write(), slot, o),
        for entry in slot_entries(slot) {
            SettleSlot::<RosterDrag> {
                key: "{entry.id}",
                active: landing() == Some(entry.id),
                Draggable::<RosterDrag> {
                    payload: RosterDrag { staff_id: entry.staff_id, assignment_id: Some(entry.id) },
                    zone: slot.zone_id(),
                    effect: DropEffect::Move,
                    ShiftCard { entry, shift: slot.shift }
                }
            }
        }
    }

    DragOverlay::<RosterDrag> {
        settle: SettleConfig::default().with_on_settled(on_settled),
        modifiers: vec![DragModifier::KeepInsideWindow],
        render_snapshot: move |snap: DragSnapshot<RosterDrag>| rsx! {
            RosterGhost { staff_id: snap.payload.staff_id, effect: snap.effect }
        },
    }
}"#;

const ROSTER_ZONE_BASE: u32 = 9600;
const BENCH_ZONE: ZoneId = ZoneId::new(9699);
const SLOT_CAP: usize = 2;
const REGULAR_SHIFTS: usize = 3;
const MAX_SHIFTS_PER_STAFF: usize = 4;
const HOURS_PER_SHIFT: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum ShiftKind {
    Morning,
    Evening,
    OnCall,
}

impl ShiftKind {
    const ALL: [Self; 3] = [Self::Morning, Self::Evening, Self::OnCall];

    const fn index(self) -> u32 {
        match self {
            Self::Morning => 0,
            Self::Evening => 1,
            Self::OnCall => 2,
        }
    }

    const fn from_index(ix: usize) -> Option<Self> {
        match ix {
            0 => Some(Self::Morning),
            1 => Some(Self::Evening),
            2 => Some(Self::OnCall),
            _ => None,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Morning => "Morning",
            Self::Evening => "Evening",
            Self::OnCall => "On Call",
        }
    }

    const fn hours(self) -> &'static str {
        match self {
            Self::Morning => "07–15",
            Self::Evening => "15–23",
            Self::OnCall => "23–07",
        }
    }

    const fn seg_class(self, overtime: bool) -> &'static str {
        match (self, overtime) {
            (Self::OnCall, true) => "dnd-roster-seg-ot-oncall",
            (_, true) => "dnd-roster-seg-ot",
            (Self::Morning, false) => "dnd-roster-seg-morning",
            (Self::Evening, false) => "dnd-roster-seg-evening",
            (Self::OnCall, false) => "dnd-roster-seg-oncall",
        }
    }

    const fn card_class(self, overtime: bool) -> &'static str {
        if overtime {
            return "dnd-roster-shift-card dnd-roster-shift-ot";
        }
        match self {
            Self::Morning => "dnd-roster-shift-card dnd-roster-shift-morning",
            Self::Evening => "dnd-roster-shift-card dnd-roster-shift-evening",
            Self::OnCall => "dnd-roster-shift-card dnd-roster-shift-oncall",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct RosterSlot {
    day: usize,
    shift: ShiftKind,
}

impl RosterSlot {
    const fn new(day: usize, shift: ShiftKind) -> Self {
        Self { day, shift }
    }

    const fn zone_id(self) -> ZoneId {
        ZoneId::new(ROSTER_ZONE_BASE + (self.day as u32) * 3 + self.shift.index())
    }

    fn from_zone(id: ZoneId) -> Option<Self> {
        let raw = id.as_u64();
        let base = u64::from(ROSTER_ZONE_BASE);
        if raw < base {
            return None;
        }
        let offset = (raw - base) as usize;
        let day = offset / 3;
        if day >= DAYS.len() {
            return None;
        }
        let shift = ShiftKind::from_index(offset % 3)?;
        Some(Self { day, shift })
    }

    fn label(self) -> String {
        let d = DAYS[self.day];
        format!("{} {} · {}", d.short, d.date, self.shift.label())
    }
}

#[derive(Clone, Copy)]
struct DayInfo {
    short: &'static str,
    date: u8,
    weekend: bool,
    today: bool,
}

const DAYS: [DayInfo; 7] = [
    DayInfo {
        short: "Mon",
        date: 30,
        weekend: false,
        today: false,
    },
    DayInfo {
        short: "Tue",
        date: 1,
        weekend: false,
        today: false,
    },
    DayInfo {
        short: "Wed",
        date: 2,
        weekend: false,
        today: true,
    },
    DayInfo {
        short: "Thu",
        date: 3,
        weekend: false,
        today: false,
    },
    DayInfo {
        short: "Fri",
        date: 4,
        weekend: false,
        today: false,
    },
    DayInfo {
        short: "Sat",
        date: 5,
        weekend: true,
        today: false,
    },
    DayInfo {
        short: "Sun",
        date: 6,
        weekend: true,
        today: false,
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
struct StaffMember {
    id: u32,
    name: &'static str,
    first: &'static str,
    initials: &'static str,
    role: &'static str,
    short_role: &'static str,
}

const STAFF: [StaffMember; 6] = [
    StaffMember {
        id: 1,
        name: "Maya Chen",
        first: "Maya",
        initials: "MC",
        role: "Shift Lead",
        short_role: "Lead",
    },
    StaffMember {
        id: 2,
        name: "Liam O'Connor",
        first: "Liam",
        initials: "LO",
        role: "Platform Eng",
        short_role: "Eng",
    },
    StaffMember {
        id: 3,
        name: "Priya Nair",
        first: "Priya",
        initials: "PN",
        role: "Site Ops",
        short_role: "Ops",
    },
    StaffMember {
        id: 4,
        name: "Sam Ortiz",
        first: "Sam",
        initials: "SO",
        role: "Product Design",
        short_role: "Design",
    },
    StaffMember {
        id: 5,
        name: "Iris Park",
        first: "Iris",
        initials: "IP",
        role: "Infra Eng",
        short_role: "Eng",
    },
    StaffMember {
        id: 6,
        name: "Noah Reid",
        first: "Noah",
        initials: "NR",
        role: "Field Ops",
        short_role: "Ops",
    },
];

fn staff_by_id(id: u32) -> Option<StaffMember> {
    STAFF.iter().find(|s| s.id == id).copied()
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ShiftEntry {
    id: u32,
    staff_id: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RosterDrag {
    staff_id: u32,
    assignment_id: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RejectReason {
    SameSlot,
    AlreadyOnShift,
    SlotFull,
    WeeklyCap,
}

impl RejectReason {
    fn describe(self, staff_name: &str, slot: RosterSlot) -> String {
        match self {
            Self::SameSlot => format!("{staff_name} is already in {}", slot.label()),
            Self::AlreadyOnShift => format!("{staff_name} is already on {}", slot.label()),
            Self::SlotFull => format!("{} is full ({SLOT_CAP}/{SLOT_CAP})", slot.label()),
            Self::WeeklyCap => format!(
                "{staff_name} reached the {}h overtime cap",
                MAX_SHIFTS_PER_STAFF * HOURS_PER_SHIFT
            ),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BenchFilter {
    All,
    Available,
}

fn initial_roster() -> HashMap<RosterSlot, Vec<ShiftEntry>> {
    let mut map: HashMap<RosterSlot, Vec<ShiftEntry>> = HashMap::new();
    let seed: &[(usize, ShiftKind, &[u32])] = &[
        (0, ShiftKind::Morning, &[1, 2]),
        (0, ShiftKind::Evening, &[3]),
        (0, ShiftKind::OnCall, &[6]),
        (1, ShiftKind::Morning, &[4, 5]),
        (1, ShiftKind::Evening, &[6]),
        (2, ShiftKind::Morning, &[1, 5]),
        (2, ShiftKind::Evening, &[2]),
        (2, ShiftKind::OnCall, &[3]),
        (3, ShiftKind::Morning, &[2]),
        (3, ShiftKind::Evening, &[4]),
        (3, ShiftKind::OnCall, &[1]),
        (4, ShiftKind::Morning, &[4]),
        (4, ShiftKind::Evening, &[6]),
        (5, ShiftKind::Morning, &[6]),
        (6, ShiftKind::Evening, &[3]),
    ];
    let mut next_id = 1u32;
    for &(day, shift, people) in seed {
        let entries = people
            .iter()
            .map(|&staff_id| {
                let entry = ShiftEntry {
                    id: next_id,
                    staff_id,
                };
                next_id += 1;
                entry
            })
            .collect();
        map.insert(RosterSlot::new(day, shift), entries);
    }
    map
}

fn staff_assigned_shifts(
    roster: &HashMap<RosterSlot, Vec<ShiftEntry>>,
    staff_id: u32,
) -> Vec<ShiftKind> {
    let mut out = Vec::new();
    for day in 0..DAYS.len() {
        for shift in ShiftKind::ALL {
            if let Some(entries) = roster.get(&RosterSlot::new(day, shift)) {
                for entry in entries {
                    if entry.staff_id == staff_id {
                        out.push(shift);
                    }
                }
            }
        }
    }
    out
}

/// Returns the entry IDs that fall past the 24h regular threshold (4th+ shift)
/// in chronological week order, so overtime shifts carry the amber OT card tint.
fn overtime_entry_ids(
    roster: &HashMap<RosterSlot, Vec<ShiftEntry>>,
) -> std::collections::HashSet<u32> {
    let mut counts: HashMap<u32, usize> = HashMap::new();
    let mut ot = std::collections::HashSet::new();
    for day in 0..DAYS.len() {
        for shift in ShiftKind::ALL {
            if let Some(entries) = roster.get(&RosterSlot::new(day, shift)) {
                for entry in entries {
                    let seen = counts.entry(entry.staff_id).or_insert(0);
                    *seen += 1;
                    if *seen > REGULAR_SHIFTS {
                        ot.insert(entry.id);
                    }
                }
            }
        }
    }
    ot
}

fn staff_shift_count(roster: &HashMap<RosterSlot, Vec<ShiftEntry>>, staff_id: u32) -> usize {
    roster
        .values()
        .flat_map(|entries| entries.iter())
        .filter(|e| e.staff_id == staff_id)
        .count()
}

fn slot_rejection(
    roster: &HashMap<RosterSlot, Vec<ShiftEntry>>,
    slot: RosterSlot,
    payload: RosterDrag,
    from: Option<ZoneId>,
    effect: DropEffect,
) -> Option<RejectReason> {
    let target_zone = slot.zone_id();
    if from == Some(target_zone) {
        return Some(RejectReason::SameSlot);
    }
    let entries = roster.get(&slot).map(Vec::as_slice).unwrap_or(&[]);
    if entries.iter().any(|e| e.staff_id == payload.staff_id) {
        return Some(RejectReason::AlreadyOnShift);
    }
    if entries.len() >= SLOT_CAP {
        return Some(RejectReason::SlotFull);
    }
    let adds_shift = from.is_none() || effect == DropEffect::Copy;
    if adds_shift && staff_shift_count(roster, payload.staff_id) >= MAX_SHIFTS_PER_STAFF {
        return Some(RejectReason::WeeklyCap);
    }
    None
}

#[component]
fn RosterDemo() -> Element {
    let mut roster = use_signal(initial_roster);
    let next_entry_id = use_signal(|| 100u32);
    let mut filter = use_signal(|| BenchFilter::All);
    let mut landing = use_signal(|| None::<u32>);
    let mut modified = use_signal(|| false);

    let on_settled = use_callback(move |()| landing.set(None));
    let on_drag_end = move |completion: DragCompletion| {
        if !completion.is_dropped() {
            landing.set(None);
        }
    };

    let release = ReleasePolicy::<RosterDrag>::first_match([
        CollisionStrategy::PointerWithin,
        CollisionStrategy::ClosestCorners,
    ])
    .with_retention(HoverRetention::Sticky);

    let roster_snap = roster.read().clone();
    let total_assignments: usize = roster_snap.values().map(Vec::len).sum();
    let covered_shifts: usize = DAYS
        .iter()
        .enumerate()
        .flat_map(|(day, _)| {
            ShiftKind::ALL
                .into_iter()
                .map(move |shift| RosterSlot::new(day, shift))
        })
        .filter(|slot| roster_snap.get(slot).is_some_and(|v| !v.is_empty()))
        .count();
    let total_shifts = DAYS.len() * ShiftKind::ALL.len();
    let active_filter = filter();

    rsx! {
        DndProvider::<RosterDrag> {
            release,
            LiveRegion::<RosterDrag> {}

            div { class: "dnd-roster-shell",
                // Unified top bar: prominent date on left, Reset + All staff | Available on right
                div { class: "dnd-roster-topbar",
                    div { class: "space-y-0.5",
                        div { class: "flex items-baseline gap-2",
                            h3 { class: "dnd-roster-date-title font-semibold text-zinc-950 dark:text-zinc-50",
                                "Nov 30 – Dec 6"
                            }
                            span { class: "dnd-roster-date-title font-medium text-zinc-400 dark:text-zinc-500",
                                "2026"
                            }
                        }
                        div { class: "font-mono text-[11px] tabular-nums text-zinc-500 dark:text-zinc-400",
                            "{covered_shifts}/{total_shifts} shifts covered · {total_assignments * HOURS_PER_SHIFT}h scheduled"
                        }
                    }

                    div { class: "flex items-center gap-2",
                        if modified() {
                            button {
                                r#type: "button",
                                onclick: move |_| {
                                    roster.set(initial_roster());
                                    landing.set(None);
                                    modified.set(false);
                                },
                                class: "rounded-md border border-zinc-200 bg-white px-2.5 py-1 text-[11.5px] font-medium text-zinc-600 transition hover:border-transparent hover:bg-zinc-100 hover:text-zinc-950 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-transparent dark:hover:bg-zinc-800 dark:hover:text-zinc-100",
                                "Reset"
                            }
                        }
                        div {
                            role: "group",
                            aria_label: "Filter team",
                            class: SEG_TRACK,
                            button {
                                r#type: "button",
                                aria_pressed: if active_filter == BenchFilter::All { "true" } else { "false" },
                                class: seg_tab(active_filter == BenchFilter::All),
                                onclick: move |_| filter.set(BenchFilter::All),
                                "All staff"
                            }
                            button {
                                r#type: "button",
                                aria_pressed: if active_filter == BenchFilter::Available { "true" } else { "false" },
                                class: seg_tab(active_filter == BenchFilter::Available),
                                onclick: move |_| filter.set(BenchFilter::Available),
                                "Available"
                            }
                        }
                    }
                }

                // Split workspace: compact Team rail on left + 7-day x 3-shift calendar on right
                div { class: "dnd-roster-body",
                    // Left Team sidebar (copy sources + unassign drop zone)
                    DropZone::<RosterDrag> {
                        id: BENCH_ZONE,
                        label: "Team bench (unassign)",
                        allowed_effects: DropEffects::MOVE,
                        accepts_query: move |q: DropQuery<RosterDrag>| q.source.is_some(),
                        on_drop: move |o: DropOutcome<RosterDrag>| {
                            if let (Some(from_zone), Some(entry_id)) = (o.from, o.payload.assignment_id) {
                                if let Some(slot) = RosterSlot::from_zone(from_zone) {
                                    if let Some(list) = roster.write().get_mut(&slot) {
                                        list.retain(|e| e.id != entry_id);
                                    }
                                    modified.set(true);
                                }
                            }
                        },
                        class: "dnd-roster-bench",
                        div { class: "dnd-roster-bench-head",
                            span { class: "text-[10.5px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400",
                                "Team"
                            }
                            span { class: "dnd-roster-bench-count font-mono text-[10.5px] tabular-nums text-zinc-400 dark:text-zinc-500",
                                "{STAFF.len()}"
                            }
                            span { class: "dnd-roster-bench-hint items-center font-mono text-[10.5px] font-medium text-zinc-500 dark:text-zinc-400",
                                "Drop to unassign"
                            }
                        }

                        div { class: "dnd-roster-bench-list",
                            for person in STAFF {
                                {
                                    let shifts = staff_assigned_shifts(&roster_snap, person.id);
                                    let count = shifts.len();
                                    let at_cap = count >= MAX_SHIFTS_PER_STAFF;
                                    let in_overtime = count > REGULAR_SHIFTS;
                                    if active_filter == BenchFilter::Available && at_cap {
                                        rsx! {}
                                    } else {
                                        let hours = count * HOURS_PER_SHIFT;
                                        let reg_hours = REGULAR_SHIFTS * HOURS_PER_SHIFT;
                                        rsx! {
                                            Draggable::<RosterDrag> {
                                                key: "bench-{person.id}",
                                                payload: RosterDrag {
                                                    staff_id: person.id,
                                                    assignment_id: None,
                                                },
                                                effect: DropEffect::Copy,
                                                disabled: at_cap,
                                                label: format!("{} ({})", person.name, person.role),
                                                on_drag_end,
                                                class: "dnd-roster-card",
                                                div { class: "dnd-roster-card-top",
                                                    span { class: "dnd-roster-avatar",
                                                        "{person.initials}"
                                                    }
                                                    div { class: "min-w-0 flex-1",
                                                        div { class: "flex items-center justify-between gap-1.5",
                                                            span { class: "truncate text-[12.5px] font-medium leading-tight text-zinc-900 dark:text-zinc-100",
                                                                "{person.name}"
                                                            }
                                                            span {
                                                                class: if in_overtime {
                                                                    "dnd-roster-ot-text shrink-0 font-mono text-[11px] font-semibold tabular-nums"
                                                                } else {
                                                                    "shrink-0 font-mono text-[11px] tabular-nums text-zinc-400 dark:text-zinc-500"
                                                                },
                                                                "{hours}h"
                                                            }
                                                        }
                                                        div { class: "mt-0.5 flex items-center justify-between gap-1.5 text-[10.5px] leading-tight",
                                                            span { class: "truncate text-zinc-500 dark:text-zinc-400",
                                                                "{person.role}"
                                                            }
                                                            if in_overtime {
                                                                span { class: "dnd-roster-ot-text shrink-0 font-mono text-[9.5px] font-semibold uppercase",
                                                                    "OT"
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                div {
                                                    class: "dnd-roster-bar-track",
                                                    title: format!(
                                                        "{hours}h scheduled ({reg_hours}h regular · {}h overtime cap)",
                                                        MAX_SHIFTS_PER_STAFF * HOURS_PER_SHIFT
                                                    ),
                                                    for slot_ix in 0..REGULAR_SHIFTS {
                                                        if let Some(&kind) = shifts.get(slot_ix) {
                                                            span {
                                                                key: "reg-{slot_ix}",
                                                                class: "dnd-roster-seg {kind.seg_class(false)}",
                                                            }
                                                        } else {
                                                            span {
                                                                key: "reg-{slot_ix}",
                                                                class: "dnd-roster-seg",
                                                            }
                                                        }
                                                    }
                                                    span { class: "dnd-roster-ot-tick" }
                                                    if let Some(&kind) = shifts.get(REGULAR_SHIFTS) {
                                                        span { class: "dnd-roster-seg {kind.seg_class(true)}" }
                                                    } else {
                                                        span { class: "dnd-roster-seg-ot-empty" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Right 7-day x 3-shift calendar
                    RosterCalendar {
                        roster,
                        next_entry_id,
                        landing,
                        modified,
                        on_drag_end,
                    }
                }

                // Footer bar: Legend when idle, live drag/rejection status when dragging
                RosterStatusBar { roster }
            }

            DragOverlay::<RosterDrag> {
                settle: gallery_settle().with_on_settled(on_settled),
                modifiers: vec![DragModifier::KeepInsideWindow],
                class: GHOST,
                render_snapshot: move |snap: DragSnapshot<RosterDrag>| {
                    let Some(person) = staff_by_id(snap.payload.staff_id) else {
                        return rsx! {};
                    };
                    let is_copy = snap.effect == DropEffect::Copy;
                    rsx! {
                        span { class: "dnd-roster-avatar",
                            "{person.initials}"
                        }
                        div { class: "min-w-0",
                            div { class: "text-[12.5px] font-medium leading-tight text-zinc-900 dark:text-zinc-100",
                                "{person.name}"
                            }
                            div { class: "text-[10.5px] leading-tight text-zinc-500 dark:text-zinc-400",
                                "{person.role}"
                            }
                        }
                        span { class: "rounded bg-zinc-100 px-1.5 py-0.5 font-mono text-[10px] font-medium text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300",
                            if is_copy { "Copy" } else { "Move" }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn RosterCalendar(
    mut roster: Signal<HashMap<RosterSlot, Vec<ShiftEntry>>>,
    mut next_entry_id: Signal<u32>,
    mut landing: Signal<Option<u32>>,
    mut modified: Signal<bool>,
    on_drag_end: EventHandler<DragCompletion>,
) -> Element {
    let dnd = use_dnd::<RosterDrag>();
    let roster_snap = roster.read().clone();
    let ot_entries = overtime_entry_ids(&roster_snap);
    let landing_id = landing();
    let drag_enters_ot = dnd.payload().is_some_and(|payload| {
        let adds_shift = dnd.source().is_none() || dnd.effect() == DropEffect::Copy;
        adds_shift && staff_shift_count(&roster_snap, payload.staff_id) == REGULAR_SHIFTS
    });

    rsx! {
        div { class: "dnd-roster-cal-wrap",
            div { class: "dnd-roster-grid",
                // Header row
                div { class: "dnd-roster-head dnd-roster-shift-head flex items-end bg-zinc-50/80 px-2.5 py-2 text-[10px] font-semibold uppercase tracking-wider text-zinc-400 dark:bg-zinc-900/50 dark:text-zinc-500",
                    "Shift"
                }
                for (day_ix, day) in DAYS.iter().enumerate() {
                    {
                        let head_cls = if day.today {
                            "dnd-roster-head dnd-roster-day-head dnd-roster-today-head flex flex-col justify-center gap-0.5 bg-zinc-50/80 px-2.5 dark:bg-zinc-900/50"
                        } else {
                            "dnd-roster-head dnd-roster-day-head flex flex-col justify-center gap-0.5 bg-zinc-50/80 px-2.5 dark:bg-zinc-900/50"
                        };
                        let short_cls = if day.today {
                            "dnd-roster-today-text text-[10px] font-semibold uppercase tracking-wider"
                        } else {
                            "text-[10px] font-semibold uppercase tracking-wider text-zinc-400 dark:text-zinc-500"
                        };
                        let num_cls = if day.today {
                            "dnd-roster-day-num dnd-roster-today-text font-mono font-semibold tabular-nums"
                        } else {
                            "dnd-roster-day-num font-mono font-semibold tabular-nums text-zinc-900 dark:text-zinc-100"
                        };
                        rsx! {
                            div {
                                key: "day-{day_ix}",
                                class: head_cls,
                                span { class: short_cls,
                                    "{day.short}"
                                }
                                span { class: num_cls,
                                    "{day.date}"
                                }
                            }
                        }
                    }
                }

                // Shift rows (Morning, Evening, On Call)
                for (shift_ix, shift) in ShiftKind::ALL.into_iter().enumerate() {
                    {
                        let is_last_row = shift_ix + 1 == ShiftKind::ALL.len();
                        let rail_cls = if is_last_row {
                            "dnd-roster-rail dnd-roster-rail-last"
                        } else {
                            "dnd-roster-rail"
                        };
                        rsx! {
                            div {
                                key: "rail-{shift_ix}",
                                class: rail_cls,
                                span { class: "dnd-roster-rail-bar mt-0.5 {shift.seg_class(false)}" }
                                div { class: "min-w-0",
                                    div { class: "text-[12px] font-medium leading-tight text-zinc-800 dark:text-zinc-200",
                                        "{shift.label()}"
                                    }
                                    div { class: "mt-0.5 font-mono text-[10px] tabular-nums text-zinc-400 dark:text-zinc-500",
                                        "{shift.hours()}"
                                    }
                                }
                            }
                            for (day_ix, day) in DAYS.iter().enumerate() {
                                {
                                    let slot = RosterSlot::new(day_ix, shift);
                                    let zone_id = slot.zone_id();
                                    let entries = roster_snap.get(&slot).cloned().unwrap_or_default();
                                    let base_cls = match (day.weekend, is_last_row) {
                                        (true, true) => "dnd-roster-cell dnd-roster-weekend dnd-roster-cell-last",
                                        (true, false) => "dnd-roster-cell dnd-roster-weekend",
                                        (false, true) => "dnd-roster-cell dnd-roster-cell-last",
                                        (false, false) => "dnd-roster-cell",
                                    };
                                    let cell_cls = if drag_enters_ot {
                                        format!("{base_cls} dnd-roster-cell-ot")
                                    } else {
                                        base_cls.to_string()
                                    };
                                    rsx! {
                                        DropZone::<RosterDrag> {
                                            key: "slot-{day_ix}-{shift_ix}",
                                            id: zone_id,
                                            label: slot.label(),
                                            allowed_effects: DropEffects::MOVE | DropEffects::COPY,
                                            accepts_query: move |q: DropQuery<RosterDrag>| {
                                                slot_rejection(
                                                    &roster.read(),
                                                    slot,
                                                    q.payload,
                                                    q.source,
                                                    q.proposed_effect,
                                                )
                                                .is_none()
                                            },
                                            on_drop: move |o: DropOutcome<RosterDrag>| {
                                                if slot_rejection(&roster.read(), slot, o.payload, o.from, o.effect).is_some() {
                                                    return;
                                                }
                                                let mut r = roster.write();
                                                let new_id = if o.effect == DropEffect::Move {
                                                    if let (Some(from_zone), Some(existing_id)) = (o.from, o.payload.assignment_id) {
                                                        if let Some(from_slot) = RosterSlot::from_zone(from_zone) {
                                                            if let Some(list) = r.get_mut(&from_slot) {
                                                                list.retain(|e| e.id != existing_id);
                                                            }
                                                        }
                                                        existing_id
                                                    } else {
                                                        let id = next_entry_id();
                                                        next_entry_id += 1;
                                                        id
                                                    }
                                                } else {
                                                    let id = next_entry_id();
                                                    next_entry_id += 1;
                                                    id
                                                };
                                                r.entry(slot).or_default().push(ShiftEntry {
                                                    id: new_id,
                                                    staff_id: o.payload.staff_id,
                                                });
                                                drop(r);
                                                modified.set(true);
                                                if o.mode != DragMode::Keyboard {
                                                    landing.set(Some(new_id));
                                                }
                                            },
                                            class: cell_cls,
                                            for entry in entries.iter().copied() {
                                                if let Some(person) = staff_by_id(entry.staff_id) {
                                                    {
                                                        let is_ot_shift = ot_entries.contains(&entry.id);
                                                        let shift_card_cls = shift.card_class(is_ot_shift);
                                                        rsx! {
                                                            SettleSlot::<RosterDrag> {
                                                                key: "entry-{entry.id}",
                                                                active: landing_id == Some(entry.id),
                                                                Draggable::<RosterDrag> {
                                                                    payload: RosterDrag {
                                                                        staff_id: entry.staff_id,
                                                                        assignment_id: Some(entry.id),
                                                                    },
                                                                    zone: zone_id,
                                                                    effect: DropEffect::Move,
                                                                    label: format!("{} on {}", person.name, slot.label()),
                                                                    on_drag_end,
                                                                    class: shift_card_cls,
                                                                    span { class: "dnd-roster-shift-bar {shift.seg_class(is_ot_shift)}" }
                                                                    div { class: "min-w-0 flex-1",
                                                                        div { class: "truncate text-[12px] font-medium leading-tight text-zinc-900 dark:text-zinc-100",
                                                                            "{person.first}"
                                                                        }
                                                                        div { class: "mt-0.5 flex items-center gap-1 text-[10px] leading-tight",
                                                                            span { class: "truncate text-zinc-500 dark:text-zinc-400",
                                                                                "{person.short_role}"
                                                                            }
                                                                            if is_ot_shift {
                                                                                span { class: "dnd-roster-ot-text font-mono text-[9.5px] font-semibold uppercase",
                                                                                    "OT"
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                    NoDrag {
                                                                        button {
                                                                            r#type: "button",
                                                                            aria_label: format!("Remove {} from {}", person.name, slot.label()),
                                                                            onclick: move |_| {
                                                                                if let Some(list) = roster.write().get_mut(&slot) {
                                                                                    list.retain(|e| e.id != entry.id);
                                                                                }
                                                                                modified.set(true);
                                                                            },
                                                                            class: "dnd-roster-remove grid h-4 w-4 shrink-0 place-items-center rounded",
                                                                            svg {
                                                                                class: "h-2.5 w-2.5",
                                                                                "viewBox": "0 0 12 12",
                                                                                fill: "none",
                                                                                stroke: "currentColor",
                                                                                "stroke-width": "1.6",
                                                                                "stroke-linecap": "round",
                                                                                "aria-hidden": "true",
                                                                                path { d: "M3 3l6 6M9 3l-6 6" }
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
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusTone {
    Neutral,
    Overtime,
    Rejected,
}

#[component]
fn RosterStatusBar(roster: Signal<HashMap<RosterSlot, Vec<ShiftEntry>>>) -> Element {
    let dnd = use_dnd::<RosterDrag>();
    let active = dnd.payload();
    let over = dnd.over();
    let rejected = dnd.rejected_over();
    let from = dnd.source();
    let effect = dnd.effect();

    let (tone, message) = if let Some(payload) = active {
        let name = staff_by_id(payload.staff_id).map_or("Staff", |s| s.name);
        if let Some(rej_zone) = rejected.into_iter().next() {
            if let Some(slot) = RosterSlot::from_zone(rej_zone) {
                let reason = slot_rejection(&roster.read(), slot, payload, from, effect)
                    .map(|r| r.describe(name, slot))
                    .unwrap_or_else(|| format!("Cannot assign {name} to {}", slot.label()));
                (StatusTone::Rejected, reason)
            } else {
                (StatusTone::Rejected, format!("Cannot drop {name} here"))
            }
        } else if let Some(target_zone) = over {
            if target_zone == BENCH_ZONE {
                (StatusTone::Neutral, format!("Unassign {name}"))
            } else if let Some(slot) = RosterSlot::from_zone(target_zone) {
                let current_count = staff_shift_count(&roster.read(), payload.staff_id);
                let enters_ot = (from.is_none() || effect == DropEffect::Copy)
                    && current_count == REGULAR_SHIFTS;
                let verb = if effect == DropEffect::Copy {
                    "Assign"
                } else {
                    "Move"
                };
                if enters_ot {
                    (
                        StatusTone::Overtime,
                        format!("{verb} {name} -> {} (enters 32h OT)", slot.label()),
                    )
                } else {
                    (
                        StatusTone::Neutral,
                        format!("{verb} {name} -> {}", slot.label()),
                    )
                }
            } else {
                (StatusTone::Neutral, format!("Dragging {name}"))
            }
        } else {
            let verb = if effect == DropEffect::Copy {
                "Assigning"
            } else {
                "Moving"
            };
            (
                StatusTone::Neutral,
                format!("{verb} {name} — choose a day shift"),
            )
        }
    } else {
        (
            StatusTone::Neutral,
            "Hold Alt/Option while moving a shift to duplicate · Space + arrows for keyboard"
                .to_string(),
        )
    };

    let status_cls = match tone {
        StatusTone::Rejected => "truncate font-mono text-rose-700 dark:text-rose-300",
        StatusTone::Overtime => "dnd-roster-ot-text truncate font-mono font-medium",
        StatusTone::Neutral => "truncate font-mono text-zinc-800 dark:text-zinc-200",
    };

    rsx! {
        div { class: "flex flex-wrap items-center justify-between gap-2 border-t border-zinc-200/75 bg-zinc-50/55 px-4 py-2 text-[11px] dark:border-zinc-800/75 dark:bg-zinc-900/45",
            if active.is_some() {
                span {
                    class: status_cls,
                    "{message}"
                }
            } else {
                div { class: "flex flex-wrap items-center gap-3 text-zinc-500 dark:text-zinc-400",
                    span { class: "inline-flex items-center gap-1.5",
                        span { class: "dnd-roster-swatch dnd-roster-seg-morning" }
                        "Morning"
                    }
                    span { class: "inline-flex items-center gap-1.5",
                        span { class: "dnd-roster-swatch dnd-roster-seg-evening" }
                        "Evening"
                    }
                    span { class: "inline-flex items-center gap-1.5",
                        span { class: "dnd-roster-swatch dnd-roster-seg-oncall" }
                        "On Call"
                    }
                    span { class: "inline-flex items-center gap-1.5",
                        span { class: "dnd-roster-swatch dnd-roster-seg-ot" }
                        "OT (>24h)"
                    }
                }
            }
            span { class: "shrink-0 font-mono text-[10.5px] text-zinc-400 dark:text-zinc-500",
                "Alt+drag to copy · cap {SLOT_CAP}/shift"
            }
        }
    }
}
