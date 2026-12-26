//! Modifiers: composable DragModifier pipeline for axis locking, grid snapping, and bounds clamping.

use dioxus::prelude::*;
use dioxus_dnd::canvas::client_to_canvas;
use dioxus_dnd::core::apply_modifiers;
use dioxus_dnd::prelude::*;

use crate::ui::*;

#[component]
pub fn ModifiersPage() -> Element {
    rsx! {
        ComponentHeader {
            title: "Modifiers",
            primitive: "DragModifier · ModifierCtx",
            summary: "Compose pure Point -> Point modifiers to lock drag axes, snap to steps, and keep elements inside bounds.",
        }
        DemoFrame {
            code: SNIPPET,
            hint: "Toggle modifiers above, then drag the handle inside the frame",
            ModifiersDemo {}
        }
        ApiSection {
            PropsTable {
                title: "DragModifier & apply_modifiers",
                rows: vec![
                    ("DragModifier::RestrictToAxis", "Axis::Horizontal | Vertical", "Locks the orthogonal axis to ModifierCtx::origin (or 0.0 if unset)."),
                    ("DragModifier::Snap", "{ x: f64, y: f64 }", "Rounds each coordinate to the nearest grid step (<= 0 leaves an axis free)."),
                    ("DragModifier::KeepInside", "unit variant", "Clamps the element rect inside ModifierCtx::container."),
                    ("DragModifier::KeepInsideWindow", "unit variant", "Clamps the element rect inside ModifierCtx::viewport."),
                    ("DragModifier::Custom", "fn(Point, &ModifierCtx) -> Point", "Runs a pure function constraint over the proposed point and context."),
                    ("ModifierCtx", "container, element, origin, viewport", "Geometry context supplied to apply_modifiers."),
                    ("apply_modifiers", "fn(&[DragModifier], Point, &ModifierCtx)", "Runs a slice of modifiers sequentially in order."),
                    ("DragOverlay { modifiers }", "Vec<DragModifier>", "Applies a modifier chain directly to the floating ghost anchor."),
                ],
            }
        }
    }
}

const SNIPPET: &str = r#"// Declarative: constrain a DragOverlay ghost directly
DragOverlay::<Card> {
    modifiers: vec![
        DragModifier::RestrictToAxis(Axis::Horizontal),
        DragModifier::Snap { x: 24.0, y: 24.0 },
        DragModifier::KeepInsideWindow,
    ],
    render: move |card: Card| rsx! { CardFace { card } },
}

// Imperative: apply modifiers directly to a proposed canvas point
let ctx = ModifierCtx::new()
    .with_container(Rect::new(0.0, 0.0, 480.0, 224.0))
    .with_element(Rect::new(0.0, 0.0, 128.0, 44.0))
    .with_origin(origin)
    .with_viewport(Size::new(1280.0, 800.0));

let chain = [
    DragModifier::RestrictToAxis(Axis::Horizontal),
    DragModifier::Snap { x: 24.0, y: 24.0 },
    DragModifier::KeepInside,
    DragModifier::KeepInsideWindow,
];
let pos = apply_modifiers(&chain, proposed, &ctx);"#;

const STAGE_ZONE: ZoneId = ZoneId::new(7400);
const STAGE_W: f64 = 480.0;
const STAGE_H: f64 = 224.0;
const PUCK_W: f64 = 128.0;
const PUCK_H: f64 = 44.0;
const INITIAL_POS: Point = Point { x: 168.0, y: 90.0 };

#[derive(Clone, Copy, PartialEq, Eq)]
enum AxisLock {
    Free,
    Horizontal,
    Vertical,
}

fn build_modifiers(
    axis_lock: AxisLock,
    snap_grid: bool,
    keep_inside: bool,
    overlay_mode: bool,
) -> Vec<DragModifier> {
    let mut chain = Vec::with_capacity(4);
    match axis_lock {
        AxisLock::Free => {}
        AxisLock::Horizontal => chain.push(DragModifier::RestrictToAxis(Axis::Horizontal)),
        AxisLock::Vertical => chain.push(DragModifier::RestrictToAxis(Axis::Vertical)),
    }
    if snap_grid {
        chain.push(DragModifier::Snap { x: 24.0, y: 24.0 });
    }
    if keep_inside {
        chain.push(DragModifier::KeepInside);
        if overlay_mode {
            chain.push(DragModifier::KeepInsideWindow);
        }
    }
    chain
}

fn constrain_point(
    proposed: Point,
    origin: Point,
    stage_w: f64,
    axis_lock: AxisLock,
    snap_grid: bool,
    keep_inside: bool,
) -> Point {
    let ctx = ModifierCtx::new()
        .with_container(Rect::new(0.0, 0.0, stage_w, STAGE_H))
        .with_element(Rect::new(0.0, 0.0, PUCK_W, PUCK_H))
        .with_origin(origin);
    let chain = build_modifiers(axis_lock, snap_grid, keep_inside, false);
    apply_modifiers(&chain, proposed, &ctx)
}

#[component]
fn ModifiersDemo() -> Element {
    let mut stage_w = use_signal(|| STAGE_W);
    let mut pos = use_signal(|| INITIAL_POS);
    let mut axis_lock = use_signal(|| AxisLock::Free);
    let mut snap_grid = use_signal(|| true);
    let mut keep_inside = use_signal(|| true);
    let mut overlay_mode = use_signal(|| false);

    let chip_btn = |active: bool| {
        if active {
            "rounded-md border border-zinc-900 bg-zinc-900 px-2.5 py-1 text-[11.5px] font-medium text-white transition dark:border-zinc-100 dark:bg-zinc-100 dark:text-zinc-950"
        } else {
            "rounded-md border border-zinc-200/90 bg-white px-2.5 py-1 text-[11.5px] font-medium text-zinc-600 transition hover:border-transparent hover:bg-zinc-100 hover:text-zinc-950 dark:border-zinc-800/90 dark:bg-zinc-900 dark:text-zinc-400 dark:hover:border-transparent dark:hover:bg-zinc-800/85 dark:hover:text-zinc-100"
        }
    };
    let is_overlay = overlay_mode();
    let overlay_modifiers = build_modifiers(axis_lock(), snap_grid(), keep_inside(), true);

    rsx! {
        DndProvider::<u32> {
            LiveRegion::<u32> {}
            div { class: "mx-auto w-full max-w-[480px] space-y-3",
                div { class: "flex flex-wrap items-center justify-between gap-2",
                    div { class: "flex flex-wrap items-center gap-2",
                        div { class: SEG_TRACK,
                            button {
                                r#type: "button",
                                class: seg_tab(axis_lock() == AxisLock::Free),
                                onclick: move |_| axis_lock.set(AxisLock::Free),
                                "Free"
                            }
                            button {
                                r#type: "button",
                                class: seg_tab(axis_lock() == AxisLock::Horizontal),
                                onclick: move |_| axis_lock.set(AxisLock::Horizontal),
                                "Lock X"
                            }
                            button {
                                r#type: "button",
                                class: seg_tab(axis_lock() == AxisLock::Vertical),
                                onclick: move |_| axis_lock.set(AxisLock::Vertical),
                                "Lock Y"
                            }
                        }
                        div { class: SEG_TRACK,
                            button {
                                r#type: "button",
                                class: seg_tab(!is_overlay),
                                onclick: move |_| overlay_mode.set(false),
                                "In-place"
                            }
                            button {
                                r#type: "button",
                                class: seg_tab(is_overlay),
                                onclick: move |_| overlay_mode.set(true),
                                "Overlay"
                            }
                        }
                    }
                    div { class: "flex items-center gap-1.5",
                        button {
                            r#type: "button",
                            class: chip_btn(snap_grid()),
                            onclick: move |_| snap_grid.toggle(),
                            "Snap 24px"
                        }
                        button {
                            r#type: "button",
                            class: chip_btn(keep_inside()),
                            onclick: move |_| keep_inside.toggle(),
                            "Keep inside"
                        }
                    }
                }

                div {
                    class: "w-full",
                    onmounted: move |evt| {
                        let data = evt.data();
                        spawn(async move {
                            if let Ok(r) = data.get_client_rect().await {
                                let w = Rect::from(r).width;
                                if w > 0.0 {
                                    stage_w.set(w);
                                    let max_x = (w - PUCK_W).max(0.0);
                                    let cur = pos();
                                    if cur.x > max_x - 16.0 {
                                        let centered = (((w - PUCK_W) * 0.5) / 24.0).floor() * 24.0;
                                        pos.set(Point::new(centered.clamp(0.0, max_x), cur.y));
                                    }
                                }
                            }
                        });
                    },
                    CanvasDropZone::<u32> {
                        id: STAGE_ZONE,
                        label: "Modifier stage",
                        on_drop: move |d: CanvasDrop<u32>| {
                            let next = constrain_point(
                                d.position,
                                pos(),
                                stage_w(),
                                axis_lock(),
                                snap_grid(),
                                keep_inside(),
                            );
                            pos.set(next);
                        },
                        class: "relative overflow-hidden rounded-xl border border-zinc-200/85 bg-white shadow-[0_1px_2px_rgba(9,9,11,0.03)] dark:border-zinc-800/85 dark:bg-[#111113] dark:shadow-none",
                        style: format!("width: 100%; height: {STAGE_H}px;"),
                        ModifierStageBody {
                            pos,
                            stage_w: stage_w(),
                            axis_lock: axis_lock(),
                            snap_grid: snap_grid(),
                            keep_inside: keep_inside(),
                            overlay_mode: is_overlay,
                        }
                    }
                }
            }
            if is_overlay {
                DragOverlay::<u32> {
                    match_source: true,
                    modifiers: overlay_modifiers,
                    class: "pointer-events-none flex items-center justify-between gap-2 rounded-lg border border-zinc-200/90 bg-white px-3 text-[12px] font-medium text-zinc-900 shadow-[0_12px_30px_-8px_rgba(9,9,11,0.16),0_2px_6px_rgba(9,9,11,0.06)] dark:border-zinc-700/80 dark:bg-zinc-800 dark:text-zinc-100 dark:shadow-[0_14px_32px_-6px_rgba(0,0,0,0.75)]",
                    render: move |_: u32| rsx! {
                        GripIcon {}
                        span { class: "font-mono text-[11px] tabular-nums text-zinc-600 dark:text-zinc-300",
                            "DragOverlay"
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn ModifierStageBody(
    pos: Signal<Point>,
    stage_w: f64,
    axis_lock: AxisLock,
    snap_grid: bool,
    keep_inside: bool,
    overlay_mode: bool,
) -> Element {
    let dnd = use_dnd::<u32>();
    let registry = use_zone_registry::<u32>();

    let is_dragging = dnd.dragging() && dnd.mode().is_pointer();
    let current = if is_dragging && !overlay_mode {
        if let Some(rect) = registry.cached_rect(STAGE_ZONE) {
            let pointer = client_to_canvas(dnd.pointer(), rect);
            let proposed = pointer - dnd.grab();
            constrain_point(
                proposed,
                pos(),
                rect.width.max(1.0),
                axis_lock,
                snap_grid,
                keep_inside,
            )
        } else {
            constrain_point(pos(), pos(), stage_w, axis_lock, snap_grid, keep_inside)
        }
    } else {
        pos()
    };
    let will_change = if is_dragging && !overlay_mode {
        " will-change: transform;"
    } else {
        ""
    };
    let puck_cls = if overlay_mode {
        "group flex cursor-grab select-none items-center justify-between gap-2 rounded-lg border border-zinc-200/90 bg-white px-3 text-[12px] font-medium text-zinc-900 shadow-[0_2px_8px_-2px_rgba(9,9,11,0.08)] transition active:cursor-grabbing data-dragging:opacity-30 dark:border-zinc-700/80 dark:bg-zinc-900 dark:text-zinc-100"
    } else {
        "group flex cursor-grab select-none items-center justify-between gap-2 rounded-lg border border-zinc-200/90 bg-white px-3 text-[12px] font-medium text-zinc-900 shadow-[0_2px_8px_-2px_rgba(9,9,11,0.08)] transition-shadow active:cursor-grabbing data-dragging:z-10 data-dragging:bg-zinc-50 data-dragging:shadow-[0_12px_28px_-6px_rgba(9,9,11,0.18)] dark:border-zinc-700/80 dark:bg-zinc-900 dark:text-zinc-100 dark:data-dragging:bg-zinc-800 dark:data-dragging:shadow-[0_14px_32px_-6px_rgba(0,0,0,0.75)]"
    };

    rsx! {
        if snap_grid {
            div {
                class: "pointer-events-none absolute inset-0 opacity-60 dark:opacity-40",
                style: "background-image: radial-gradient(var(--dnd-dot-color) 1.25px, transparent 1.25px); background-size: 24px 24px;",
            }
        }

        if axis_lock == AxisLock::Horizontal {
            div {
                class: "pointer-events-none absolute inset-x-0 h-px bg-zinc-200 dark:bg-zinc-800",
                style: format!("top: {}px;", pos().y + PUCK_H * 0.5),
            }
        } else if axis_lock == AxisLock::Vertical {
            div {
                class: "pointer-events-none absolute inset-y-0 w-px bg-zinc-200 dark:bg-zinc-800",
                style: format!("left: {}px;", pos().x + PUCK_W * 0.5),
            }
        }

        Draggable::<u32> {
            payload: 1u32,
            zone: STAGE_ZONE,
            touch: TouchSense::Immediate,
            label: "Constrained handle",
            style: format!(
                "position: absolute; left: 0; top: 0; width: {PUCK_W}px; height: {PUCK_H}px; transform: translate3d({:.1}px, {:.1}px, 0);{will_change}",
                current.x, current.y
            ),
            class: puck_cls,
            GripIcon {}
            span { class: "font-mono text-[11px] tabular-nums text-zinc-600 dark:text-zinc-300",
                {format!("{:.0}, {:.0}", current.x, current.y)}
            }
        }

        div { class: "pointer-events-none absolute bottom-2 right-2.5 font-mono text-[10.5px] tabular-nums text-zinc-400 dark:text-zinc-500",
            {format!("x:{:.0} y:{:.0}", current.x, current.y)}
        }
    }
}
