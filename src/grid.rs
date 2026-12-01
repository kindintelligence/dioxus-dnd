//! 2D tile reorder: [`SortableGrid`] displays a flat `Vec` in `cols` columns
//! and emits [`SortEvent`]s applied with [`crate::sortable::apply_sort`]
//! (insert-and-reflow) or [`crate::sortable::apply_swap`] (swap). See
//! [`crate::sortable`] for full sortable documentation.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::a11y::use_reduced_motion_css;
use crate::core::activation::DEFAULT_DRAG_THRESHOLD_PX;
use crate::core::components::{merge_style_user_last, pointer_client, primary_press};
use crate::core::hooks::use_rect_refresh_thunk;
use crate::core::{platform, GestureEffect, GestureEvent, GesturePhase, Point, PointerId, Rect};
use crate::sortable::{
    build_render_keys, capture_anchor, check_release_recovery, checked_sort_event,
    find_containing_rect, has_any_rect, list_bounds_from_signals, measure_rect, mounted_at,
    reanchor_rects, rect_at, refresh_rects, release_mounted_pointer, retain_sortable_keys,
    AnchorAction, AnchorContext, CaptureShield, RenderKey, ReorderMode, SortEvent,
};

/// 2D cell coordinate within a [`SortableGrid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GridCell {
    pub row: usize,
    pub col: usize,
}

impl GridCell {
    #[must_use]
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// Grid cell `(row, col)` of a flat index in a grid with `cols` columns.
#[must_use]
pub fn cell_of(index: usize, cols: usize) -> GridCell {
    let cols = cols.max(1);
    GridCell::new(index / cols, index % cols)
}

/// Flat index of `cell` in a grid with `cols` columns, or `None` if outside `len`.
#[must_use]
pub fn index_of(cell: GridCell, cols: usize, len: usize) -> Option<usize> {
    let cols = cols.max(1);
    if cell.col >= cols {
        return None;
    }
    let ix = cell.row.checked_mul(cols)?.checked_add(cell.col)?;
    (ix < len).then_some(ix)
}

#[cfg(test)]
#[must_use]
fn grid_target(
    rects: &HashMap<usize, Rect>,
    from: usize,
    current: Option<usize>,
    at: Point,
) -> Option<usize> {
    match rects
        .iter()
        .filter(|(_, r)| r.contains(at))
        .min_by_key(|(&i, _)| i)
    {
        Some((&i, _)) if i == from => None,
        Some((&i, _)) => Some(i),
        None => current,
    }
}

#[must_use]
fn grid_target_from_signals(
    index_keys: Signal<Vec<RenderKey>>,
    rects: Signal<HashMap<RenderKey, Rect>>,
    from: usize,
    current: Option<usize>,
    at: Point,
) -> Option<usize> {
    match find_containing_rect(index_keys, rects, at) {
        Some((i, _)) if i == from => None,
        Some((i, _)) => Some(i),
        None => current,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum GridDragState {
    #[default]
    Idle,
    Pressed {
        from: usize,
    },
    Dragging {
        from: usize,
        over: Option<usize>,
    },
}

impl GridDragState {
    #[must_use]
    const fn drag_from(self) -> Option<usize> {
        match self {
            Self::Dragging { from, .. } => Some(from),
            Self::Idle | Self::Pressed { .. } => None,
        }
    }

    #[must_use]
    const fn pressed_or_dragging_from(self) -> Option<usize> {
        match self {
            Self::Pressed { from } | Self::Dragging { from, .. } => Some(from),
            Self::Idle => None,
        }
    }

    #[must_use]
    const fn over(self) -> Option<usize> {
        match self {
            Self::Dragging { over, .. } => over,
            Self::Idle | Self::Pressed { .. } => None,
        }
    }

    #[must_use]
    const fn is_dragging(self) -> bool {
        matches!(self, Self::Dragging { .. })
    }
}

#[must_use]
fn grid_preview_slot(ix: usize, from: usize, over: usize, mode: ReorderMode) -> usize {
    if from == over {
        return ix;
    }
    match mode {
        ReorderMode::Swap => {
            if ix == from {
                over
            } else if ix == over {
                from
            } else {
                ix
            }
        }
        ReorderMode::Insert => {
            if ix == from {
                over
            } else if from < over && ix > from && ix <= over {
                ix - 1
            } else if over < from && ix >= over && ix < from {
                ix + 1
            } else {
                ix
            }
        }
    }
}

#[must_use]
fn grid_tile_style_with(
    ix: usize,
    drag: GridDragState,
    rect_for: impl Fn(usize) -> Option<Rect>,
    mode: ReorderMode,
    live_preview: bool,
    transition: Duration,
) -> String {
    let duration_ms = transition.as_secs_f64() * 1000.0;
    match (live_preview, drag) {
        (true, GridDragState::Dragging { from, over }) => {
            let dest = over
                .map(|to| grid_preview_slot(ix, from, to, mode))
                .unwrap_or(ix);
            let (dx, dy) = match (rect_for(ix), rect_for(dest)) {
                (Some(cur), Some(target)) if dest != ix => (target.x - cur.x, target.y - cur.y),
                _ => (0.0, 0.0),
            };
            let z = if ix == from { " z-index: 10;" } else { "" };
            format!(
                "touch-action: none; transform: translate({dx}px, {dy}px); transition: transform {duration_ms}ms cubic-bezier(0.2, 0, 0, 1);{z}"
            )
        }
        _ => "touch-action: none; transform: translate(0px, 0px); transition: none;".to_string(),
    }
}

#[cfg(test)]
#[must_use]
fn grid_tile_style(
    ix: usize,
    drag: GridDragState,
    rects: &HashMap<usize, Rect>,
    mode: ReorderMode,
    live_preview: bool,
    transition: Duration,
) -> String {
    grid_tile_style_with(
        ix,
        drag,
        |i| rects.get(&i).copied(),
        mode,
        live_preview,
        transition,
    )
}

/// A grid of tiles reordered (or swapped) by dragging.
///
/// Renders a `display: grid` container with `cols` equal columns; caller `style`
/// is merged last so custom track declarations override the default. Tiles carry
/// `data-dragging="true"` or `data-drop-target="true"` only while active (absent
/// otherwise); pass `item_class` to style tile wrappers.
#[component]
pub fn SortableGrid(
    /// Number of tiles.
    len: usize,
    /// Number of columns.
    cols: usize,
    /// Renders the tile at the given index.
    render: Callback<usize, Element>,
    /// Fired when the user drops a tile on another.
    on_sort: EventHandler<SortEvent>,
    /// Insert-and-reflow (gallery) or swap (dashboard). Default: insert.
    #[props(default)]
    mode: ReorderMode,
    /// Slide tiles into their preview slots while dragging (respecting `mode`).
    /// Default: `true`.
    #[props(default = true)]
    live_preview: bool,
    /// Tile slide transition duration while `live_preview` is enabled.
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
    /// Classes for each tile's wrapper div - the element that carries
    /// `data-dragging` / `data-drop-target`.
    #[props(default)]
    item_class: Option<String>,
    /// Stable render identity for each tile. Supply this whenever tiles own
    /// hook state or focus and the backing collection can reorder.
    #[props(default)]
    item_key: Option<Callback<usize, String>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let render_keys = build_render_keys(len, item_key);
    let index_keys = use_signal(|| render_keys.clone());
    // Exposed as data-mode for styling; mode itself does not change emitted SortEvents.
    let mode_str = mode.as_str();
    let mut drag_state = use_signal(GridDragState::default);
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &[
            "data-mode",
            "onmounted",
            "onpointermove",
            "onpointerup",
            "onpointercancel",
            "onlostpointercapture",
            "oncontextmenu",
        ],
    );
    let cols = cols.max(1);
    let style = merge_style_user_last(
        &mut attributes,
        &format!("display: grid; grid-template-columns: repeat({cols}, 1fr);"),
    );

    let rects = use_signal(HashMap::<RenderKey, Rect>::new);
    let mounteds = use_signal(HashMap::<RenderKey, Rc<MountedData>>::new);
    let generations = use_signal(HashMap::<RenderKey, u64>::new);
    use_effect(use_reactive!(|(render_keys)| {
        retain_sortable_keys(render_keys, index_keys, rects, mounteds, generations);
        if !drag_state.peek().is_dragging() {
            refresh_rects(mounteds, rects, generations);
        }
    }));

    let container = use_signal(|| None::<Rc<MountedData>>);
    let anchor = use_signal(|| None::<Point>);
    let reanchor_busy = use_signal(|| false);
    let reanchor_pending = use_signal(|| None::<AnchorAction>);
    let mut last_pointer = use_hook(|| CopyValue::new(Point::default()));
    let is_dragging_cb = use_callback(move |()| drag_state.peek().is_dragging());
    let on_shift_cb = use_callback(move |(_dx, _dy): (f64, f64)| {
        let current = *drag_state.peek();
        if let GridDragState::Dragging { from, over } = current {
            let at = *last_pointer.read();
            let next = grid_target_from_signals(index_keys, rects, from, over, at);
            if next != over {
                drag_state.set(GridDragState::Dragging { from, over: next });
            }
        }
    });
    let anchor_ctx = AnchorContext {
        container,
        anchor,
        rects,
        busy: reanchor_busy,
        pending: reanchor_pending,
        is_dragging: is_dragging_cb,
        on_shift: on_shift_cb,
    };
    use_rect_refresh_thunk(move |_| {
        if drag_state.peek().is_dragging() {
            reanchor_rects(anchor_ctx);
        }
    });
    let mut gesture = use_signal(|| GesturePhase::Idle);
    // Whether native pointer capture engaged; gates the capture-substitute overlay.
    let mut captured = use_signal(|| false);
    // Consecutive empty-held moves seen mid-drag (lost-release debounce).
    let mut empty_held_moves = use_signal(|| 0u8);
    let mut step = move |event: GestureEvent| -> GestureEffect {
        let (next, fx) = crate::core::transition(*gesture.peek(), event, DEFAULT_DRAG_THRESHOLD_PX);
        gesture.set(next);
        if matches!(next, GesturePhase::Idle) && *captured.peek() {
            captured.set(false);
        }
        fx
    };
    let mut feed = move |event: GestureEvent| match step(event) {
        GestureEffect::Begin { at, .. } => {
            let GridDragState::Pressed { from: ix } = *drag_state.peek() else {
                return;
            };
            last_pointer.set(at);
            let over = grid_target_from_signals(index_keys, rects, ix, None, at);
            drag_state.set(GridDragState::Dragging { from: ix, over });
            if !has_any_rect(index_keys, rects) {
                refresh_rects(mounteds, rects, generations);
            }
            if anchor.peek().is_none() {
                capture_anchor(anchor_ctx);
            }
        }
        GestureEffect::Track { at } => {
            let GridDragState::Dragging { from, over } = *drag_state.peek() else {
                return;
            };
            last_pointer.set(at);
            let next = grid_target_from_signals(index_keys, rects, from, over, at);
            if next != over {
                drag_state.set(GridDragState::Dragging { from, over: next });
            }
        }
        GestureEffect::Drop { at } => {
            let state = *drag_state.peek();
            let (from_opt, prev_over) = match state {
                GridDragState::Dragging { from, over } => (Some(from), over),
                GridDragState::Idle | GridDragState::Pressed { .. } => (None, None),
            };
            let to = if list_bounds_from_signals(index_keys, rects)
                .map(|b| b.contains(at))
                .unwrap_or(false)
            {
                from_opt.and_then(|from| {
                    grid_target_from_signals(index_keys, rects, from, prev_over, at)
                })
            } else {
                None
            };
            // Clear drag state before calling on_sort so re-renders never observe a stale active drag.
            drag_state.set(GridDragState::Idle);
            empty_held_moves.set(0);
            if let Some(event) = checked_sort_event(from_opt, to, len) {
                on_sort.call(event);
            }
        }
        GestureEffect::Abort | GestureEffect::Tap => {
            drag_state.set(GridDragState::Idle);
            empty_held_moves.set(0);
        }
        GestureEffect::None => {}
    };
    // Anchor reduced-motion CSS once for FlipItem children, which cannot deduplicate across siblings.
    let reduced_motion_css = use_reduced_motion_css();
    let current_drag = drag_state();

    rsx! {
        // Placed outside the grid container so <style> is not counted as a grid child.
        {reduced_motion_css}
        div {
            style: style,
            "data-mode": mode_str,
            onmounted: move |evt: Event<MountedData>| {
                let mut container = container;
                container.set(Some(evt.data()));
            },
            onpointermove: move |evt: PointerEvent| {
                let at = pointer_client(&evt);
                let pid = PointerId::new(evt.pointer_id());
                if check_release_recovery(
                    &evt,
                    drag_state.peek().drag_from(),
                    pid,
                    empty_held_moves,
                    index_keys,
                    mounteds,
                ) {
                    feed(GestureEvent::Up { at, pointer_id: pid });
                    return;
                }
                feed(GestureEvent::Move { at, pointer_id: pid });
            },
            onpointerup: move |evt: PointerEvent| {
                let pid = PointerId::new(evt.pointer_id());
                release_mounted_pointer(
                    drag_state.peek().pressed_or_dragging_from(),
                    pid,
                    index_keys,
                    mounteds,
                );
                feed(GestureEvent::Up { at: pointer_client(&evt), pointer_id: pid });
            },
            onpointercancel: move |evt: PointerEvent| {
                let pid = PointerId::new(evt.pointer_id());
                release_mounted_pointer(
                    drag_state.peek().pressed_or_dragging_from(),
                    pid,
                    index_keys,
                    mounteds,
                );
                feed(GestureEvent::Cancel);
            },
            onlostpointercapture: move |_| feed(GestureEvent::Cancel),
            // Block long-press context menu mid-gesture (Android); allow when idle.
            oncontextmenu: move |evt: Event<MouseData>| {
                if !matches!(*gesture.peek(), GesturePhase::Idle) {
                    evt.prevent_default();
                }
            },
            ..attributes,
            if current_drag.is_dragging() && !captured() {
                CaptureShield {}
            }
            for (ix, render_key) in (0..len).zip(render_keys) {
                div {
                    key: "{render_key}",
                    class: item_class.clone(),
                    "data-dnd-motion": true,
                    style: grid_tile_style_with(
                        ix,
                        current_drag,
                        |i| rect_at(i, index_keys, rects),
                        mode,
                        live_preview,
                        transition,
                    ),
                    "data-dragging": if current_drag.drag_from() == Some(ix) { "true" },
                    "data-drop-target": if current_drag.over() == Some(ix) && current_drag.drag_from() != Some(ix) { "true" },
                    onmounted: move |evt: Event<MountedData>| {
                        let m: Rc<MountedData> = evt.data();
                        let mut mounteds = mounteds;
                        mounteds.write().insert(render_key.clone(), m.clone());
                        measure_rect(render_key.clone(), m, mounteds, rects, generations);
                    },
                    onpointerdown: move |evt: PointerEvent| {
                        if !primary_press(&evt) { return; }
                        // Suppress focus, text selection, and native <img>/<a> drag hijack (mirrors Draggable).
                        evt.prevent_default();
                        evt.stop_propagation();
                        empty_held_moves.set(0);
                        refresh_rects(mounteds, rects, generations);
                        capture_anchor(anchor_ctx);
                        let pid = PointerId::new(evt.pointer_id());
                        drag_state.set(GridDragState::Pressed { from: ix });
                        captured.set(match mounted_at(ix, index_keys, mounteds) {
                            Some(n) => platform::capture_pointer(&n, pid),
                            None => false,
                        });
                        feed(GestureEvent::Down { at: pointer_client(&evt), pointer_id: pid });
                    },
                    {render.call(ix)}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_coordinates_round_trip() {
        assert_eq!(cell_of(0, 4), GridCell::new(0, 0));
        assert_eq!(cell_of(5, 4), GridCell::new(1, 1));
        assert_eq!(index_of(GridCell::new(1, 1), 4, 12), Some(5));
        assert_eq!(index_of(GridCell::new(0, 4), 4, 12), None);
        assert_eq!(index_of(GridCell::new(3, 0), 4, 12), None);
        assert_eq!(cell_of(7, 0), GridCell::new(7, 0));
    }

    #[test]
    fn index_of_guards_against_overflow() {
        assert_eq!(index_of(GridCell::new(usize::MAX, 0), 2, usize::MAX), None);
        assert_eq!(
            index_of(GridCell::new(usize::MAX / 2, 1), 2, usize::MAX),
            None
        );
        assert_eq!(index_of(GridCell::new(usize::MAX, 0), 1, usize::MAX), None);
        assert_eq!(index_of(GridCell::new(0, 0), 0, 1), Some(0));
    }

    #[test]
    fn grid_target_resolves_hit_and_falls_back_cleanly() {
        let rects = HashMap::from([
            (0, Rect::new(0.0, 0.0, 50.0, 50.0)),
            (1, Rect::new(60.0, 0.0, 50.0, 50.0)),
            (2, Rect::new(0.0, 60.0, 50.0, 50.0)),
        ]);

        assert_eq!(
            grid_target(&rects, 0, Some(1), Point::new(25.0, 80.0)),
            Some(2)
        );
        assert_eq!(
            grid_target(&rects, 0, Some(1), Point::new(55.0, 25.0)),
            Some(1)
        );
        assert_eq!(
            grid_target(&rects, 0, Some(1), Point::new(10.0, 10.0)),
            None
        );
        assert_eq!(grid_target(&rects, 0, None, Point::new(10.0, 10.0)), None);
    }

    #[test]
    fn sortable_grid_renders_tiles_and_default_insert_mode() {
        fn app() -> Element {
            rsx! {
                SortableGrid {
                    len: 3,
                    cols: 2,
                    render: move |ix| rsx! { "tile-{ix}" },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("tile-0"));
        assert!(html.contains("tile-2"));
        assert!(html.contains(r#"data-mode="insert""#));
    }

    #[test]
    fn sortable_grid_clamps_zero_cols_in_css() {
        fn app() -> Element {
            rsx! {
                SortableGrid {
                    len: 2,
                    cols: 0,
                    render: move |ix| rsx! { "tile-{ix}" },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains("grid-template-columns: repeat(1, 1fr);"),
            "cols == 0 must clamp to repeat(1, 1fr): {html}"
        );
        assert!(
            !html.contains("repeat(0, 1fr)"),
            "invalid repeat(0, 1fr) must not be emitted: {html}"
        );
    }

    #[test]
    fn grid_preview_slot_maps_insert_and_swap_modes() {
        // Insert: moving 3 -> 1 shifts 1 -> 2 and 2 -> 3.
        assert_eq!(grid_preview_slot(0, 3, 1, ReorderMode::Insert), 0);
        assert_eq!(grid_preview_slot(1, 3, 1, ReorderMode::Insert), 2);
        assert_eq!(grid_preview_slot(2, 3, 1, ReorderMode::Insert), 3);
        assert_eq!(grid_preview_slot(3, 3, 1, ReorderMode::Insert), 1);
        assert_eq!(grid_preview_slot(4, 3, 1, ReorderMode::Insert), 4);

        // Insert forward: moving 1 -> 3 shifts 2 -> 1 and 3 -> 2.
        assert_eq!(grid_preview_slot(1, 1, 3, ReorderMode::Insert), 3);
        assert_eq!(grid_preview_slot(2, 1, 3, ReorderMode::Insert), 1);
        assert_eq!(grid_preview_slot(3, 1, 3, ReorderMode::Insert), 2);

        // Swap: only 3 and 1 exchange slots; 2 stays in place.
        assert_eq!(grid_preview_slot(1, 3, 1, ReorderMode::Swap), 3);
        assert_eq!(grid_preview_slot(2, 3, 1, ReorderMode::Swap), 2);
        assert_eq!(grid_preview_slot(3, 3, 1, ReorderMode::Swap), 1);
    }

    #[test]
    fn grid_tile_style_translates_active_and_target_in_2d() {
        let rects = HashMap::from([
            (0, Rect::new(0.0, 0.0, 100.0, 80.0)),
            (1, Rect::new(110.0, 0.0, 100.0, 80.0)),
            (3, Rect::new(0.0, 90.0, 100.0, 80.0)),
        ]);
        let drag = GridDragState::Dragging {
            from: 3,
            over: Some(1),
        };
        let dur = Duration::from_millis(200);

        let moved_src = grid_tile_style(3, drag, &rects, ReorderMode::Swap, true, dur);
        assert!(moved_src.contains("translate(110px, -90px)"));
        assert!(moved_src.contains("z-index: 10;"));

        let moved_dst = grid_tile_style(1, drag, &rects, ReorderMode::Swap, true, dur);
        assert!(moved_dst.contains("translate(-110px, 90px)"));
        assert!(!moved_dst.contains("z-index: 10;"));

        let idle = grid_tile_style(3, GridDragState::Idle, &rects, ReorderMode::Swap, true, dur);
        assert!(idle.contains("transition: none;"));

        let disabled = grid_tile_style(3, drag, &rects, ReorderMode::Swap, false, dur);
        assert!(disabled.contains("translate(0px, 0px); transition: none;"));
    }
}
