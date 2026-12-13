//! 2D tile reorder: [`SortableGrid`] displays a flat `Vec` in `cols` columns
//! and emits [`SortEvent`]s applied with [`crate::sortable::apply_sort`]
//! (insert-and-reflow) or [`crate::sortable::apply_swap`] (swap). See
//! [`crate::sortable`] for full sortable documentation.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::a11y::use_reduced_motion_css;
use crate::core::activation::DEFAULT_DRAG_THRESHOLD_PX;
use crate::core::components::{
    duration_ms, merge_style_user_last, pointer_client, primary_press, render_element_tag,
    TagContentModel,
};
use crate::core::hooks::use_rect_refresh_thunk;
use crate::core::{
    platform, ElementTag, GestureEffect, GestureEvent, GesturePhase, Point, PointerId, Rect,
};
use crate::sortable::{
    build_render_keys, capture_anchor, check_release_recovery, checked_sort_event,
    find_containing_rect, has_any_rect, list_bounds_from_signals, measure_rect, mounted_at,
    reanchor_rects, rect_at, refresh_rects, release_mounted_pointer, retain_sortable_keys,
    use_sort_sim_registration, AnchorContext, AnchorQueue, CaptureShield, MeasureGeneration,
    RenderKey, ReorderMode, SortEvent,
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
pub const fn cell_of(index: usize, cols: usize) -> GridCell {
    let cols = if cols == 0 { 1 } else { cols };
    GridCell::new(index / cols, index % cols)
}

/// Flat index of `cell` in a grid with `cols` columns, or `None` if outside `len`.
#[must_use]
pub const fn index_of(cell: GridCell, cols: usize, len: usize) -> Option<usize> {
    let cols = if cols == 0 { 1 } else { cols };
    if cell.col >= cols {
        return None;
    }
    let Some(row_offset) = cell.row.checked_mul(cols) else {
        return None;
    };
    let Some(ix) = row_offset.checked_add(cell.col) else {
        return None;
    };
    if ix < len {
        Some(ix)
    } else {
        None
    }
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

const IDLE_TILE_STYLE: &str =
    "touch-action: none; z-index: auto; transform: translate(0px, 0px); transition: none;";

#[must_use]
fn grid_tile_style_with(
    ix: usize,
    drag: GridDragState,
    rect_for: impl Fn(usize) -> Option<Rect>,
    mode: ReorderMode,
    live_preview: bool,
    transition: Duration,
) -> Cow<'static, str> {
    match (live_preview, drag) {
        (true, GridDragState::Dragging { from, over }) => {
            let dest = over
                .map(|to| grid_preview_slot(ix, from, to, mode))
                .unwrap_or(ix);
            let (dx, dy) = if dest != ix {
                match (rect_for(ix), rect_for(dest)) {
                    (Some(cur), Some(target)) => (target.x - cur.x, target.y - cur.y),
                    _ => (0.0, 0.0),
                }
            } else {
                (0.0, 0.0)
            };
            let z = if ix == from {
                " z-index: 10;"
            } else {
                " z-index: auto;"
            };
            let ms = duration_ms(transition);
            Cow::Owned(format!(
                "touch-action: none; transform: translate({dx}px, {dy}px); transition: transform {ms}ms cubic-bezier(0.2, 0, 0, 1);{z}"
            ))
        }
        _ => Cow::Borrowed(IDLE_TILE_STYLE),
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
) -> Cow<'static, str> {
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
    /// Semantic HTML tag for the grid container (defaults to [`ElementTag::Div`],
    /// e.g. [`ElementTag::Ul`], [`ElementTag::Ol`], or [`ElementTag::Section`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Semantic HTML tag for each rendered tile wrapper (defaults to
    /// [`ElementTag::Div`], e.g. [`ElementTag::Li`]).
    #[props(default)]
    item_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let render_keys = build_render_keys(len, item_key);
    let index_keys = use_signal(|| render_keys.clone());
    use_sort_sim_registration(len, on_sort);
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
        &format!("display: grid; grid-template-columns: repeat({cols}, minmax(0, 1fr));"),
    );

    let rects = use_signal(HashMap::<RenderKey, Rect>::new);
    let mounteds = use_signal(HashMap::<RenderKey, Rc<MountedData>>::new);
    let generations = use_signal(HashMap::<RenderKey, MeasureGeneration>::new);
    use_effect(use_reactive!(|(render_keys)| {
        retain_sortable_keys(render_keys, index_keys, rects, mounteds, generations);
        if !drag_state.peek().is_dragging() {
            refresh_rects(mounteds, rects, generations);
        }
    }));

    let container = use_signal(|| None::<Rc<MountedData>>);
    let anchor = use_signal(|| None::<Point>);
    let reanchor_queue = use_hook(|| CopyValue::new(AnchorQueue::default()));
    let mut last_pointer = use_hook(|| CopyValue::new(Point::default()));
    let is_dragging_cb = use_callback(move |()| drag_state.peek().is_dragging());
    let on_shift_cb = use_callback(move |_delta: Point| {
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
        queue: reanchor_queue,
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
    let captured = platform::use_pointer_capture();
    // Consecutive empty-held moves seen mid-drag (lost-release debounce).
    let mut empty_held_moves = use_signal(|| 0u8);
    let mut step = move |event: GestureEvent| -> GestureEffect {
        let previous = *gesture.peek();
        let (next, fx) = crate::core::transition(previous, event, DEFAULT_DRAG_THRESHOLD_PX);
        if next != previous {
            gesture.set(next);
        }
        if matches!(next, GesturePhase::Idle) {
            captured.clear();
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

    let on_container_mounted = move |evt: Event<MountedData>| {
        let mut container = container;
        container.set(Some(evt.data()));
    };
    let on_pointer_move = move |evt: PointerEvent| {
        if matches!(*gesture.peek(), GesturePhase::Idle) {
            return;
        }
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
            feed(GestureEvent::Up {
                at,
                pointer_id: pid,
            });
            return;
        }
        feed(GestureEvent::Move {
            at,
            pointer_id: pid,
        });
    };
    let on_pointer_up = move |evt: PointerEvent| {
        if matches!(*gesture.peek(), GesturePhase::Idle) {
            return;
        }
        let pid = PointerId::new(evt.pointer_id());
        release_mounted_pointer(
            drag_state.peek().pressed_or_dragging_from(),
            pid,
            index_keys,
            mounteds,
        );
        feed(GestureEvent::Up {
            at: pointer_client(&evt),
            pointer_id: pid,
        });
    };
    let on_pointer_cancel = move |evt: PointerEvent| {
        if matches!(*gesture.peek(), GesturePhase::Idle) {
            return;
        }
        let pid = PointerId::new(evt.pointer_id());
        release_mounted_pointer(
            drag_state.peek().pressed_or_dragging_from(),
            pid,
            index_keys,
            mounteds,
        );
        feed(GestureEvent::Cancel);
    };
    let on_lost_pointer_capture = move |_| {
        if !matches!(*gesture.peek(), GesturePhase::Idle) {
            feed(GestureEvent::Cancel);
        }
    };
    // Block long-press context menu mid-gesture (Android); allow when idle.
    let on_context_menu = move |evt: Event<MouseData>| {
        if !matches!(*gesture.peek(), GesturePhase::Idle) {
            evt.prevent_default();
        }
    };

    let tiles: Vec<Element> = (0..len)
        .zip(render_keys)
        .map(|(ix, render_key)| {
            let key_str = render_key.as_str().to_owned();
            let tile_class = item_class.clone();
            let tile_style = grid_tile_style_with(
                ix,
                current_drag,
                |i| rect_at(i, index_keys, rects),
                mode,
                live_preview,
                transition,
            );
            let is_dragging = current_drag.drag_from() == Some(ix);
            let is_drop_target =
                current_drag.over() == Some(ix) && current_drag.drag_from() != Some(ix);
            let on_tile_mounted = move |evt: Event<MountedData>| {
                let m: Rc<MountedData> = evt.data();
                let mut mounteds = mounteds;
                mounteds.write().insert(render_key.clone(), m.clone());
                measure_rect(render_key.clone(), m, mounteds, rects, generations);
            };
            let on_tile_down = move |evt: PointerEvent| {
                if !primary_press(&evt) || !matches!(*gesture.peek(), GesturePhase::Idle) {
                    return;
                }
                // Suppress focus, text selection, and native <img>/<a> drag hijack (mirrors Draggable).
                evt.prevent_default();
                evt.stop_propagation();
                empty_held_moves.set(0);
                refresh_rects(mounteds, rects, generations);
                capture_anchor(anchor_ctx);
                let pid = PointerId::new(evt.pointer_id());
                drag_state.set(GridDragState::Pressed { from: ix });
                feed(GestureEvent::Down {
                    at: pointer_client(&evt),
                    pointer_id: pid,
                });
                if let Some(n) = mounted_at(ix, index_keys, mounteds) {
                    use crate::core::platform::TryAccess;
                    captured.acquire(
                        &n,
                        pid,
                        move || {
                            gesture.try_peek().while_alive().is_some_and(|p| {
                                matches!(
                                    *p,
                                    GesturePhase::Pressed { pointer_id, .. }
                                        | GesturePhase::Dragging { pointer_id, .. }
                                        if pointer_id == pid
                                )
                            })
                        },
                        || {},
                    );
                } else {
                    captured.clear();
                }
            };
            let tile_content = render.call(ix);
            render_element_tag!(item_tag, key: key_str, {
                class: tile_class,
                "data-dnd-motion": true,
                style: tile_style.as_ref(),
                "data-dragging": if is_dragging { "true" },
                "data-drop-target": if is_drop_target { "true" },
                onmounted: on_tile_mounted,
                onpointerdown: on_tile_down,
                {tile_content}
            })
        })
        .collect();

    let show_shield = current_drag.is_dragging() && !captured.is_captured();
    let has_aux = reduced_motion_css.is_some() || show_shield;
    let grid_aux = rsx! {
        {reduced_motion_css.clone()}
        if show_shield {
            CaptureShield {
                on_pointer_move,
                on_pointer_up,
                on_pointer_cancel,
                on_context_menu,
            }
        }
    };
    let table_inline_aux = (as_tag == ElementTag::Table && has_aux).then(|| {
        rsx! {
            tfoot {
                aria_hidden: true,
                style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                tr {
                    td {
                        style: "padding: 0; border: 0;",
                        {grid_aux.clone()}
                    }
                }
            }
        }
    });
    let grid_node = render_element_tag!(as_tag, {
        style: style,
        "data-mode": mode_str,
        onmounted: on_container_mounted,
        onpointermove: on_pointer_move,
        onpointerup: on_pointer_up,
        onpointercancel: on_pointer_cancel,
        onlostpointercapture: on_lost_pointer_capture,
        oncontextmenu: on_context_menu,
        ..attributes,
        {tiles.into_iter()}
        {table_inline_aux}
    });

    match as_tag.content_model() {
        TagContentModel::Table => rsx! { {grid_node} },
        TagContentModel::TableRow => rsx! {
            {grid_node}
            if has_aux {
                tr {
                    aria_hidden: true,
                    style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                    td {
                        style: "padding: 0; border: 0;",
                        {grid_aux}
                    }
                }
            }
        },
        TagContentModel::TableBody if as_tag == ElementTag::Tfoot => rsx! {
            {grid_node}
            if has_aux {
                tbody {
                    aria_hidden: true,
                    style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                    tr {
                        td {
                            style: "padding: 0; border: 0;",
                            {grid_aux}
                        }
                    }
                }
            }
        },
        TagContentModel::TableBody => {
            // Inside `<table>`, wrap auxiliary `<style>`/`<div>` elements in a hidden
            // `<tfoot><tr><td>` so neither `<tbody>`/`<thead>` nor `<table>` receives invalid children.
            rsx! {
                {grid_node}
                if has_aux {
                    tfoot {
                        aria_hidden: true,
                        style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0;",
                        tr {
                            td {
                                style: "padding: 0; border: 0;",
                                {grid_aux}
                            }
                        }
                    }
                }
            }
        }
        TagContentModel::Flow | TagContentModel::List => rsx! {
            // Placed outside the grid container so <style> is not counted as a grid child
            // or injected into restricted parent tags (<ul>, <ol>, <tbody>).
            {reduced_motion_css}
            {grid_node}
            if show_shield {
                CaptureShield {
                    on_pointer_move,
                    on_pointer_up,
                    on_pointer_cancel,
                    on_context_menu,
                }
            }
        },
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
            html.contains("grid-template-columns: repeat(1, minmax(0, 1fr));"),
            "cols == 0 must clamp to repeat(1, minmax(0, 1fr)): {html}"
        );
        assert!(
            !html.contains("repeat(0,"),
            "invalid repeat(0, ...) must not be emitted: {html}"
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

    #[test]
    fn sortable_grid_renders_ul_and_li_semantic_tags() {
        fn app() -> Element {
            rsx! {
                SortableGrid {
                    len: 3,
                    cols: 2,
                    as_tag: ElementTag::Ul,
                    item_tag: ElementTag::Li,
                    class: "tile-grid",
                    item_class: "tile-cell".to_string(),
                    render: move |ix| rsx! { "tile-{ix}" },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains(r#"<ul style="display: grid; grid-template-columns: repeat(2, minmax(0, 1fr));" data-mode="insert" class="tile-grid">"#),
            "root container must render <ul> with grid style, mode, and forwarded class: {html}"
        );
        assert_eq!(
            html.matches("<li ").count(),
            3,
            "each tile must render <li>: {html}"
        );
        assert_eq!(
            html.matches(r#"class="tile-cell""#).count(),
            3,
            "each <li> must carry item_class: {html}"
        );
        assert!(
            html.contains("tile-0</li>") && html.contains("tile-2</li>"),
            "tiles must render inside <li> elements: {html}"
        );
        assert!(html.contains("</ul>"), "closing </ul> tag missing: {html}");
        assert!(
            !html.contains("<div"),
            "no <div> wrapper should render for Ul/Li grid at rest: {html}"
        );
    }

    #[test]
    fn sortable_grid_registers_updates_invokes_and_unregisters_in_sort_sim_registry() {
        use std::cell::{Cell, RefCell};

        use crate::sortable::SortSimRegistry;

        #[derive(Clone, Props)]
        struct ProbeProps {
            registry: Rc<Cell<Option<SortSimRegistry>>>,
            mounted: Rc<Cell<bool>>,
            len: Rc<Cell<usize>>,
            events: Rc<RefCell<Vec<SortEvent>>>,
        }
        impl PartialEq for ProbeProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.registry, &other.registry)
            }
        }

        fn app(props: ProbeProps) -> Element {
            let reg = use_context_provider(SortSimRegistry::new);
            props.registry.set(Some(reg));
            let events = props.events.clone();
            rsx! {
                if props.mounted.get() {
                    SortableGrid {
                        len: props.len.get(),
                        cols: 2,
                        render: move |ix| rsx! { "tile-{ix}" },
                        on_sort: move |ev| events.borrow_mut().push(ev),
                    }
                }
            }
        }

        let registry_slot = Rc::new(Cell::new(None));
        let mounted = Rc::new(Cell::new(true));
        let len = Rc::new(Cell::new(4));
        let events = Rc::new(RefCell::new(Vec::new()));

        let mut dom = VirtualDom::new_with_props(
            app,
            ProbeProps {
                registry: registry_slot.clone(),
                mounted: mounted.clone(),
                len: len.clone(),
                events: events.clone(),
            },
        );
        dom.rebuild_in_place();

        let reg = registry_slot.get().expect("SortSimRegistry mounted");
        dom.in_runtime(|| {
            assert_eq!(reg.targets().len(), 1);
            let target = reg.latest_target().expect("SortableGrid registered");
            assert_eq!(target.len, 4);
            target.on_sort.call(SortEvent::new(1, 3));
        });
        assert_eq!(*events.borrow(), vec![SortEvent::new(1, 3)]);

        // Updating `len` updates the registered CopyValue synchronously on re-render.
        len.set(6);
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        dom.in_runtime(|| {
            let target = reg.latest_target().expect("SortableGrid still registered");
            assert_eq!(target.len, 6);
            target.on_sort.call(SortEvent::new(5, 0));
        });
        assert_eq!(
            *events.borrow(),
            vec![SortEvent::new(1, 3), SortEvent::new(5, 0)]
        );

        // Unmounting SortableGrid unregisters it from SortSimRegistry.
        mounted.set(false);
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        dom.in_runtime(|| {
            assert!(reg.latest_target().is_none());
            assert!(reg.targets().is_empty());
        });
    }

    #[test]
    fn sort_sim_registry_tracks_multiple_lists_and_grids_and_falls_back_on_unmount() {
        use std::cell::{Cell, RefCell};

        use crate::sortable::{SortSimRegistry, SortableList};

        #[derive(Clone, Props)]
        struct MultiProps {
            registry: Rc<Cell<Option<SortSimRegistry>>>,
            show_grid: Rc<Cell<bool>>,
            list_events: Rc<RefCell<Vec<SortEvent>>>,
            grid_events: Rc<RefCell<Vec<SortEvent>>>,
        }
        impl PartialEq for MultiProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.registry, &other.registry)
            }
        }

        fn app(props: MultiProps) -> Element {
            let reg = use_context_provider(SortSimRegistry::new);
            props.registry.set(Some(reg));
            let list_events = props.list_events.clone();
            let grid_events = props.grid_events.clone();
            rsx! {
                SortableList {
                    len: 2,
                    render: move |ix| rsx! { "row-{ix}" },
                    on_sort: move |ev| list_events.borrow_mut().push(ev),
                }
                if props.show_grid.get() {
                    SortableGrid {
                        len: 4,
                        cols: 2,
                        render: move |ix| rsx! { "tile-{ix}" },
                        on_sort: move |ev| grid_events.borrow_mut().push(ev),
                    }
                }
            }
        }

        let registry_slot = Rc::new(Cell::new(None));
        let show_grid = Rc::new(Cell::new(true));
        let list_events = Rc::new(RefCell::new(Vec::new()));
        let grid_events = Rc::new(RefCell::new(Vec::new()));

        let mut dom = VirtualDom::new_with_props(
            app,
            MultiProps {
                registry: registry_slot.clone(),
                show_grid: show_grid.clone(),
                list_events: list_events.clone(),
                grid_events: grid_events.clone(),
            },
        );
        dom.rebuild_in_place();

        let reg = registry_slot.get().expect("SortSimRegistry mounted");
        dom.in_runtime(|| {
            let all = reg.targets();
            assert_eq!(all.len(), 2);
            assert_eq!(all[0].len, 2);
            assert_eq!(all[1].len, 4);

            let latest = reg.latest_target().expect("latest registered");
            assert_eq!(latest.len, 4);
            latest.on_sort.call(SortEvent::new(0, 3));
        });
        assert_eq!(*grid_events.borrow(), vec![SortEvent::new(0, 3)]);
        assert!(list_events.borrow().is_empty());

        show_grid.set(false);
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);

        dom.in_runtime(|| {
            assert_eq!(reg.targets().len(), 1);
            let latest = reg
                .latest_target()
                .expect("list fallback after grid unmount");
            assert_eq!(latest.len, 2);
            latest.on_sort.call(SortEvent::new(1, 0));
        });
        assert_eq!(*list_events.borrow(), vec![SortEvent::new(1, 0)]);
    }

    #[test]
    fn sortable_grid_tbody_wraps_auxiliary_style_in_tfoot_cell() {
        fn app() -> Element {
            rsx! {
                table {
                    SortableGrid {
                        len: 2,
                        cols: 2,
                        as_tag: ElementTag::Tbody,
                        item_tag: ElementTag::Tr,
                        render: move |ix| rsx! { td { "cell-{ix}" } },
                        on_sort: move |_| {},
                    }
                }
            }
        }
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        let tbody_end = html.find("</tbody>").expect("</tbody> rendered");
        let style_pos = html.find("<style").expect("<style> rendered");
        assert!(
            style_pos > tbody_end
                && html[tbody_end..style_pos].contains("<tfoot")
                && html[tbody_end..style_pos].contains("<td"),
            "SortableGrid(Tbody) must wrap <style> inside <tfoot><tr><td>: {html}"
        );
    }
}
