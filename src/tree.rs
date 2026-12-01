#![doc = include_str!("../docs/api/trees.md")]

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Duration;

use dioxus::prelude::*;

use crate::core::components::CssAnimationTimer;
use crate::core::hooks::is_zone_over;
use crate::core::{
    try_use_rect_refresh, use_dnd, use_joined_window, use_parent_zone, use_zone_id,
    use_zone_registry, Direction, DndPayload, DragMode, DropEffect, DropOutcome, ElementTag, Rect,
};

/// Identifies a tree node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

impl NodeId {
    /// Construct a node id.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// Raw numeric value of this node id.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl From<u64> for NodeId {
    fn from(v: u64) -> Self {
        Self(v)
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Where, relative to the target node, the payload should land.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropIntent {
    /// Insert as the target's previous sibling.
    Before,
    /// Insert as the target's next sibling.
    After,
    /// Insert as the target's child.
    Into,
}

impl DropIntent {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::After => "after",
            Self::Into => "into",
        }
    }
}

impl AsRef<str> for DropIntent {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for DropIntent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A completed tree drop. Construct via [`TreeDropEvent::new`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TreeDropEvent<T> {
    pub payload: T,
    pub target: NodeId,
    pub intent: DropIntent,
    /// Projected target nesting depth when the row provides `depth` and
    /// `indent_width` (see [`target_depth_from_offset`]), or `None` otherwise.
    pub target_depth: Option<usize>,
}

impl<T> TreeDropEvent<T> {
    /// A drop of `payload` landing relative to `target` per `intent`.
    #[must_use]
    pub const fn new(payload: T, target: NodeId, intent: DropIntent) -> Self {
        Self {
            payload,
            target,
            intent,
            target_depth: None,
        }
    }

    /// Attach a projected nesting depth (typically from [`target_depth_from_offset`]).
    #[must_use]
    pub const fn with_target_depth(mut self, target_depth: Option<usize>) -> Self {
        self.target_depth = target_depth;
        self
    }
}

/// Outcome of applying a [`TreeDropEvent`] to a flat node list via [`apply_tree_drop`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TreeDropOutcome {
    /// The node was reparented and/or repositioned.
    Applied,
    /// The drop was a no-op (e.g. dropping a node onto itself).
    NoOp,
    /// Moving the node onto `target` would introduce a cycle.
    Cycle,
    /// The dragged node was not found.
    MissingDragged,
    /// The target node was not found.
    MissingTarget,
}

impl TreeDropOutcome {
    /// Whether `nodes` was updated by [`apply_tree_drop`].
    #[must_use]
    pub const fn is_applied(self) -> bool {
        matches!(self, Self::Applied)
    }
}

/// Derive a [`DropIntent`] from the pointer's Y offset within a row of the
/// given height. Top 25% -> `Before`, bottom 25% -> `After`, middle -> `Into`.
/// Non-finite inputs or non-positive heights default to `Into`.
///
/// If your rows can't receive children (a flat outline), map `Into` to
/// whichever sibling intent you prefer.
#[must_use]
pub fn intent_from_offset(y: f64, row_height: f64) -> DropIntent {
    if !y.is_finite() || !row_height.is_finite() || row_height <= 0.0 {
        return DropIntent::Into;
    }
    let ratio = (y / row_height).clamp(0.0, 1.0);
    if ratio < 0.25 {
        DropIntent::Before
    } else if ratio > 0.75 {
        DropIntent::After
    } else {
        DropIntent::Into
    }
}

/// Compute the projected nesting depth from a pointer's horizontal X offset
/// within a tree row, given the row's current `depth` and `indent_width`.
///
/// - `DropIntent::Into` returns `Some(row_depth + 1)`.
/// - `DropIntent::Before` returns `Some(row_depth)`.
/// - `DropIntent::After` maps `x / indent_width` floored and clamped to `0..=row_depth`,
///   letting users drag left along the bottom band of a subtree's last row to outdent
///   to an ancestor level without collapsing folders first.
///
/// Returns `None` if `x` or `indent_width` is non-finite or `indent_width <= 0.0`.
#[must_use]
pub fn target_depth_from_offset(
    x: f64,
    row_depth: usize,
    indent_width: f64,
    intent: DropIntent,
) -> Option<usize> {
    if !x.is_finite() || !indent_width.is_finite() || indent_width <= 0.0 {
        return None;
    }
    match intent {
        DropIntent::Into => Some(row_depth.saturating_add(1)),
        DropIntent::Before => Some(row_depth),
        DropIntent::After => {
            let raw = (x / indent_width).floor();
            if raw <= 0.0 {
                Some(0)
            } else if raw >= row_depth as f64 {
                Some(row_depth)
            } else {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let depth = raw as usize;
                Some(depth.min(row_depth))
            }
        }
    }
}

/// Would attaching `dragged` under `target` create a cycle? Walks `target`'s
/// ancestry via the `parent_of` lookup you provide.
#[must_use]
pub fn would_create_cycle(
    parent_of: impl Fn(NodeId) -> Option<NodeId>,
    dragged: NodeId,
    target: NodeId,
) -> bool {
    if dragged == target {
        return true;
    }
    let mut slow = Some(target);
    let mut fast = Some(target);
    while let Some(fast_node) = fast {
        let Some(step1) = parent_of(fast_node) else {
            return false;
        };
        if step1 == dragged {
            return true;
        }
        let Some(step2) = parent_of(step1) else {
            return false;
        };
        if step2 == dragged {
            return true;
        }
        fast = Some(step2);
        slow = slow.and_then(&parent_of);
        if slow == fast {
            // The caller's parent map itself contains a cycle; treat as unsafe.
            return true;
        }
    }
    false
}

/// Classify which indices in `ids` are strict descendants of `ancestor` in `O(N)`.
fn compute_descendants(
    ids: &[NodeId],
    parents: &[Option<NodeId>],
    id_to_idx: &HashMap<NodeId, usize>,
    ancestor: NodeId,
) -> Vec<bool> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    #[repr(u8)]
    enum DescendantState {
        Unknown = 0,
        Visiting = 1,
        No = 2,
        Yes = 3,
    }

    let n = ids.len();
    let mut state = vec![DescendantState::Unknown; n];
    let mut path = Vec::new();

    for start in 0..n {
        let canonical = id_to_idx[&ids[start]];
        if state[canonical] != DescendantState::Unknown {
            continue;
        }
        if ids[canonical] == ancestor {
            state[canonical] = DescendantState::No;
            continue;
        }
        path.clear();
        let mut cur = canonical;
        let outcome = loop {
            match state[cur] {
                DescendantState::Yes => break DescendantState::Yes,
                DescendantState::Visiting | DescendantState::No => break DescendantState::No,
                DescendantState::Unknown => {}
            }
            state[cur] = DescendantState::Visiting;
            path.push(cur);
            let Some(parent_id) = parents[cur] else {
                break DescendantState::No;
            };
            if parent_id == ancestor {
                break DescendantState::Yes;
            }
            let Some(&parent_idx) = id_to_idx.get(&parent_id) else {
                break DescendantState::No;
            };
            cur = parent_idx;
        };
        for &idx in &path {
            state[idx] = outcome;
        }
    }

    ids.iter()
        .map(|id| state[id_to_idx[id]] == DescendantState::Yes)
        .collect()
}

/// Apply a [`TreeDropEvent`] to a flat `Vec<N>` of parent-linked tree nodes.
///
/// Guards against cycles (via [`would_create_cycle`]) and missing nodes before
/// mutating `nodes`. Supports `Before`, `After`, `Into`, and X-offset outdenting
/// when `event.intent == DropIntent::After` and `event.target_depth` is `Some(d)`
/// shallower than `target`'s current depth.
pub fn apply_tree_drop<N, T>(
    nodes: &mut Vec<N>,
    event: &TreeDropEvent<T>,
    dragged_id: impl Fn(&T) -> NodeId,
    id_of: impl Fn(&N) -> NodeId,
    parent_of: impl Fn(&N) -> Option<NodeId>,
    mut set_parent: impl FnMut(&mut N, Option<NodeId>),
) -> TreeDropOutcome {
    let dragged = dragged_id(&event.payload);
    let n = nodes.len();
    let mut ids = Vec::with_capacity(n);
    let mut parents = Vec::with_capacity(n);
    let mut id_to_idx = HashMap::with_capacity(n);
    for (idx, node) in nodes.iter().enumerate() {
        let id = id_of(node);
        ids.push(id);
        parents.push(parent_of(node));
        // Preserve first-match semantics on duplicate ids.
        id_to_idx.entry(id).or_insert(idx);
    }

    let Some(&drag_pos) = id_to_idx.get(&dragged) else {
        return TreeDropOutcome::MissingDragged;
    };
    if dragged == event.target {
        return TreeDropOutcome::NoOp;
    }
    if !id_to_idx.contains_key(&event.target) {
        return TreeDropOutcome::MissingTarget;
    }

    let lookup_parent =
        |id: NodeId| -> Option<NodeId> { id_to_idx.get(&id).and_then(|&idx| parents[idx]) };

    // Outdent along `After` when `target_depth` is shallower than `target`'s depth.
    let effective_target = if event.intent == DropIntent::After {
        if let Some(desired) = event.target_depth {
            let mut chain = vec![event.target];
            let mut seen = HashSet::new();
            seen.insert(event.target);
            let mut cur = event.target;
            while let Some(parent) = lookup_parent(cur) {
                if !seen.insert(parent) {
                    return TreeDropOutcome::Cycle;
                }
                if !id_to_idx.contains_key(&parent) {
                    break;
                }
                chain.push(parent);
                cur = parent;
            }
            let current_depth = chain.len() - 1;
            if desired < current_depth {
                chain[current_depth - desired]
            } else {
                event.target
            }
        } else {
            event.target
        }
    } else {
        event.target
    };

    if effective_target == dragged {
        return TreeDropOutcome::NoOp;
    }
    if would_create_cycle(lookup_parent, dragged, effective_target) {
        return TreeDropOutcome::Cycle;
    }

    let Some(&target_pos) = id_to_idx.get(&effective_target) else {
        return TreeDropOutcome::MissingTarget;
    };
    let old_parent = parents[drag_pos];
    let new_parent = match event.intent {
        DropIntent::Into => Some(effective_target),
        DropIntent::Before | DropIntent::After => parents[target_pos],
    };

    // Extract `[dragged, ...descendants]` together so subtrees move intact in DFS pre-order.
    let is_dragged_desc = compute_descendants(&ids, &parents, &id_to_idx, dragged);
    let mut is_dragged = vec![false; n];
    is_dragged[drag_pos] = true;
    let mut dragged_indices = vec![drag_pos];
    for (idx, &desc) in is_dragged_desc.iter().enumerate() {
        if idx != drag_pos && desc {
            is_dragged[idx] = true;
            dragged_indices.push(idx);
        }
    }
    let remaining_indices: Vec<usize> = (0..n).filter(|&idx| !is_dragged[idx]).collect();
    let Some(rem_target_pos) = remaining_indices
        .iter()
        .position(|&idx| ids[idx] == effective_target)
    else {
        return TreeDropOutcome::MissingTarget;
    };

    let insert_at = match event.intent {
        DropIntent::Before => rem_target_pos,
        DropIntent::After | DropIntent::Into => {
            let is_target_desc = compute_descendants(&ids, &parents, &id_to_idx, effective_target);
            remaining_indices
                .iter()
                .enumerate()
                .filter(|&(_, &orig_idx)| {
                    ids[orig_idx] == effective_target || is_target_desc[orig_idx]
                })
                .map(|(rem_pos, _)| rem_pos + 1)
                .max()
                .unwrap_or(rem_target_pos + 1)
        }
    };

    let mut new_order = remaining_indices;
    new_order.splice(insert_at..insert_at, dragged_indices);
    if old_parent == new_parent
        && new_order
            .iter()
            .enumerate()
            .all(|(pos, &orig_idx)| pos == orig_idx)
    {
        return TreeDropOutcome::NoOp;
    }

    let mut slots: Vec<Option<N>> = nodes.drain(..).map(Some).collect();
    for orig_idx in new_order {
        let mut node = slots[orig_idx].take().expect("valid permutation index");
        if orig_idx == drag_pos {
            set_parent(&mut node, new_parent);
        }
        nodes.push(node);
    }
    TreeDropOutcome::Applied
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum RowHeight {
    Measured(f64),
    Fallback(f64),
}

impl RowHeight {
    #[must_use]
    fn from_rect(measured_rect: Option<Rect>, fallback: f64) -> Self {
        match measured_rect {
            Some(rect) if rect.height.is_finite() && rect.height > 0.0 => {
                Self::Measured(rect.height)
            }
            _ => Self::Fallback(fallback),
        }
    }

    #[must_use]
    const fn px(self) -> f64 {
        match self {
            Self::Measured(height) | Self::Fallback(height) => height,
        }
    }

    #[must_use]
    const fn is_measured(self) -> bool {
        matches!(self, Self::Measured(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TreeHoverState {
    intent: DropIntent,
    target_depth: Option<usize>,
}

struct TreeHoverProps<T: Clone + 'static> {
    row_height_bits: u64,
    depth: Option<usize>,
    indent_width_bits: Option<u64>,
    accepts: Option<Callback<(T, DropIntent), bool>>,
}

impl<T: Clone + 'static> Copy for TreeHoverProps<T> {}
impl<T: Clone + 'static> Clone for TreeHoverProps<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Clone + 'static> PartialEq for TreeHoverProps<T> {
    fn eq(&self, other: &Self) -> bool {
        self.row_height_bits == other.row_height_bits
            && self.depth == other.depth
            && self.indent_width_bits == other.indent_width_bits
            && self.accepts == other.accepts
    }
}

impl<T: Clone + 'static> TreeHoverProps<T> {
    fn new(
        row_height: f64,
        depth: Option<usize>,
        indent_width: Option<f64>,
        accepts: Option<Callback<(T, DropIntent), bool>>,
    ) -> Self {
        Self {
            row_height_bits: row_height.to_bits(),
            depth,
            indent_width_bits: indent_width.map(f64::to_bits),
            accepts,
        }
    }

    fn row_height(self) -> f64 {
        f64::from_bits(self.row_height_bits)
    }

    fn indent_width(self) -> Option<f64> {
        self.indent_width_bits.map(f64::from_bits)
    }

    const fn has_accepts(self) -> bool {
        self.accepts.is_some()
    }
}

const DEPTH_STRS: [&str; 32] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
];

#[must_use]
fn depth_attr(depth: usize) -> Cow<'static, str> {
    DEPTH_STRS
        .get(depth)
        .map_or_else(|| Cow::Owned(depth.to_string()), |&s| Cow::Borrowed(s))
}

#[must_use]
fn projected_target_depth(
    local_x: f64,
    direction: Direction,
    measured_rect: Option<Rect>,
    depth: Option<usize>,
    indent_width: Option<f64>,
    intent: DropIntent,
) -> Option<usize> {
    let (row_depth, width) = depth.zip(indent_width)?;
    let x_from_start = match (direction, measured_rect) {
        (Direction::Rtl, Some(r)) if r.width.is_finite() => r.width - local_x,
        _ => local_x,
    };
    target_depth_from_offset(x_from_start, row_depth, width, intent)
}

#[must_use]
fn resolve_drop_intent<T: Clone + 'static>(
    y: f64,
    row_height: RowHeight,
    mode: DragMode,
    payload: Option<T>,
    accepts: Option<Callback<(T, DropIntent), bool>>,
) -> Option<DropIntent> {
    let height = row_height.px();
    // Unmeasured keyboard drops receive (0, 0) from keyboard_drop_points(None);
    // map that to center Into rather than Before.
    let primary = if mode == DragMode::Keyboard && !row_height.is_measured() && y == 0.0 {
        DropIntent::Into
    } else {
        intent_from_offset(y, height)
    };
    let Some(cb) = accepts else {
        return Some(primary);
    };
    let payload = payload?;
    if primary != DropIntent::Into {
        return cb.call((payload, primary)).then_some(primary);
    }
    if cb.call((payload.clone(), DropIntent::Into)) {
        return Some(DropIntent::Into);
    }
    // If Into is rejected (e.g. leaf nodes), fall back to an accepted sibling
    // intent: nearer half for pointer, After then Before for keyboard.
    let [first, second] =
        if mode.is_pointer() && height.is_finite() && height > 0.0 && y < height * 0.5 {
            [DropIntent::Before, DropIntent::After]
        } else {
            [DropIntent::After, DropIntent::Before]
        };
    if cb.call((payload.clone(), first)) {
        return Some(first);
    }
    cb.call((payload, second)).then_some(second)
}

/// Renderer-neutral spring-loaded folder timer using a zero-size CSS animation
/// sentinel; unmounting cancels any pending `animationend` automatically.
#[component]
fn ExpandTimer(delay: Duration, as_tag: ElementTag, on_fire: EventHandler<()>) -> Element {
    rsx! {
        CssAnimationTimer {
            key_name: "dnd-tree-expand",
            delay,
            as_tag,
            on_fire,
        }
    }
}

/// Tree row drop target with `Before` / `Into` / `After` intent detection,
/// spring-loaded folder expansion, and X-offset outdent projection.
///
/// Uses the shared `DndContext<T>` and zone registry (reachable by pointer and
/// keyboard drags). Sets `data-intent="before" | "after" | "into"` while a
/// pointer drag hovers an accepted band, `data-rejected="true"` while hovered
/// by a rejecting drag (such as a cycle or disallowed band), and
/// `data-target-depth="<n>"` when both `depth` and `indent_width` are provided
/// (all attributes omitted when inactive). Keyboard drops use `Into`, falling
/// back to `After` then `Before` when `Into` is rejected.
#[component]
pub fn TreeNodeTarget<T: DndPayload>(
    /// The node this row represents.
    node: NodeId,
    /// Fallback row height in pixels, used for the before/into/after bands
    /// before the row's DOM rect has been measured. Once mounted and measured,
    /// the element's actual height is used automatically.
    #[props(default = 28.0)]
    row_height: f64,
    /// Current nesting depth of this row (`0` for root rows). Paired with
    /// `indent_width` to project `data-target-depth` and
    /// [`TreeDropEvent::target_depth`] from the pointer's horizontal X offset.
    #[props(default)]
    depth: Option<usize>,
    /// Horizontal indentation per nesting level in pixels (e.g. `16.0`).
    /// Paired with `depth` to enable X-offset outdenting on [`DropIntent::After`].
    #[props(default)]
    indent_width: Option<f64>,
    /// Hover duration on [`DropIntent::Into`] before firing `on_expand` for
    /// spring-loaded folder expansion.
    #[props(default)]
    expand_after: Option<Duration>,
    /// Fired once per hover entry onto [`DropIntent::Into`] after
    /// `expand_after` elapses.
    #[props(default)]
    on_expand: Option<EventHandler<NodeId>>,
    /// Reject drops (typically: cycle prevention). Receives `(payload, intent)`.
    #[props(default)]
    accepts: Option<Callback<(T, DropIntent), bool>>,
    on_drop: EventHandler<TreeDropEvent<T>>,
    /// Announced to screen readers during keyboard navigation.
    #[props(default)]
    label: Option<String>,
    /// Collision priority for overlapping or competing targets (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// Semantic HTML element rendered for this tree row. Defaults to [`ElementTag::Div`].
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let dnd = use_dnd::<T>();
    let joined = use_joined_window::<T>();
    let registry = use_zone_registry::<T>();
    let rect_refresh = try_use_rect_refresh();
    let mut expanded_for = use_signal(|| Option::<NodeId>::None);
    let mut pending_refresh_gen = use_signal(|| 0u64);
    let mut handled_refresh_gen = use_hook(|| CopyValue::new(0u64));

    let next_hover_props = TreeHoverProps::new(row_height, depth, indent_width, accepts);
    let mut hover_props = use_signal(|| next_hover_props);
    if *hover_props.peek() != next_hover_props {
        hover_props.set(next_hover_props);
    }

    let zone_id = use_zone_id();
    let parent = use_parent_zone();
    // Gate band checks to pointers inside this row; outside (e.g. sticky
    // recovery_radius) or non-pointer queries fall back to coarse acceptance.
    let registered_accepts_query = use_callback(move |query: crate::core::DropQuery<T>| {
        let Some(cb) = accepts else {
            return true;
        };
        if query.mode.is_pointer() && dnd.dragging_peek() {
            if let Some(r) = registry.cached_rect(zone_id) {
                let pointer = crate::core::hooks::zone_pointer_peek(&dnd, joined);
                if r.contains(pointer) {
                    let resolved_height = RowHeight::from_rect(Some(r), row_height);
                    return resolve_drop_intent(
                        pointer.y - r.y,
                        resolved_height,
                        query.mode,
                        Some(query.payload),
                        Some(cb),
                    )
                    .is_some();
                }
            }
        }
        cb.call((query.payload.clone(), DropIntent::Before))
            || cb.call((query.payload.clone(), DropIntent::After))
            || cb.call((query.payload, DropIntent::Into))
    });
    let registered_drop = use_callback(move |o: DropOutcome<T>| {
        let measured_rect = registry.cached_rect(zone_id);
        let resolved_height = RowHeight::from_rect(measured_rect, row_height);
        let payload_for_accepts = accepts.is_some().then(|| o.payload.clone());
        if let Some(intent) = resolve_drop_intent(
            o.element.y,
            resolved_height,
            o.mode,
            payload_for_accepts,
            accepts,
        ) {
            let target_depth = if o.mode.is_pointer() {
                projected_target_depth(
                    o.element.x,
                    registry.direction(),
                    measured_rect,
                    depth,
                    indent_width,
                    intent,
                )
            } else {
                None
            };
            on_drop
                .call(TreeDropEvent::new(o.payload, node, intent).with_target_depth(target_depth));
        }
    });
    let policy = crate::core::registry::ZonePolicy {
        accepts_query: accepts.is_some().then_some(registered_accepts_query),
        ..Default::default()
    };
    let registration = crate::core::hooks::use_registered_zone_args(
        registry,
        crate::core::hooks::RegisteredZoneArgs {
            zone_id,
            parent,
            label,
            priority,
            on_drop: registered_drop,
            accepts: None,
            policy,
        },
    );

    let is_over = use_memo(move || dnd.dragging() && is_zone_over(&dnd, joined, zone_id));
    let current_hover = use_memo(move || -> Option<TreeHoverState> {
        if !is_over() {
            return None;
        }
        let mode = dnd.mode();
        if dnd.proposed_effect() == DropEffect::None || !mode.is_pointer() {
            return None;
        }
        let r = registry.cached_rect(zone_id)?;
        let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
        let props = *hover_props.read();
        let resolved_height = RowHeight::from_rect(Some(r), props.row_height());
        let intent = match props.accepts {
            Some(cb) => {
                let payload = dnd.payload()?;
                resolve_drop_intent(
                    pointer.y - r.y,
                    resolved_height,
                    mode,
                    Some(payload),
                    Some(cb),
                )?
            }
            None => {
                if !dnd.has_payload() {
                    return None;
                }
                resolve_drop_intent::<T>(pointer.y - r.y, resolved_height, mode, None, None)?
            }
        };
        let target_depth = projected_target_depth(
            pointer.x - r.x,
            registry.direction(),
            Some(r),
            props.depth,
            props.indent_width(),
            intent,
        );
        Some(TreeHoverState {
            intent,
            target_depth,
        })
    });
    // Gate rejected check so idle, accepted, or unconditionally-accepting rows
    // never subscribe to `rejected_over`, and isolate `false == false` via `Memo`.
    let is_rejected = use_memo(move || {
        if !dnd.dragging() || is_over() {
            return false;
        }
        if !hover_props.read().has_accepts() && dnd.proposed_effect() != DropEffect::None {
            return false;
        }
        crate::core::hooks::is_zone_rejected(&dnd, joined, zone_id)
    });

    let current_hover_state = current_hover();
    let current_intent = current_hover_state.map(|h| h.intent);
    let current_target_depth = current_hover_state.and_then(|h| h.target_depth);
    let is_rejected_now = is_rejected();
    let hovering_into = current_intent == Some(DropIntent::Into);

    use_effect(use_reactive!(|(
        hovering_into,
        node,
        expand_after,
        on_expand,
    )| {
        if !hovering_into {
            let has_expanded = expanded_for.peek().is_some();
            if has_expanded {
                expanded_for.set(None);
            }
            return;
        }
        let Some(delay) = expand_after else {
            return;
        };
        if !delay.is_zero() {
            return;
        }
        let Some(handler) = on_expand else {
            return;
        };
        let already_expanded = *expanded_for.peek() == Some(node);
        if !already_expanded {
            expanded_for.set(Some(node));
            handler.call(node);
            if rect_refresh.is_some() {
                let next = pending_refresh_gen.peek().wrapping_add(1);
                pending_refresh_gen.set(next);
            }
        }
    }));

    // Defer `RectRefresh` to a post-render effect read only here (never in render)
    // so newly revealed children mount before measuring without re-rendering this row.
    use_effect(move || {
        let generation = pending_refresh_gen();
        if generation != *handled_refresh_gen.peek() {
            handled_refresh_gen.set(generation);
            if let Some(refresh) = rect_refresh {
                refresh.refresh_all();
            }
        }
    });

    let still_hovering_into = move || -> bool {
        if !dnd.dragging_peek() {
            return false;
        }
        let over = match joined {
            Some(j) => j.world.over_location_peek() == Some(j.location(zone_id)),
            None => dnd.over_peek() == Some(zone_id),
        };
        if !over {
            return false;
        }
        let mode = dnd.mode_peek();
        if dnd.proposed_effect_peek() == DropEffect::None || !mode.is_pointer() {
            return false;
        }
        let Some(r) = registry.cached_rect(zone_id) else {
            return false;
        };
        let pointer = crate::core::hooks::zone_pointer_peek(&dnd, joined);
        let resolved_height = RowHeight::from_rect(Some(r), row_height);
        let intent = match accepts {
            Some(cb) => {
                let Some(payload) = dnd.payload_peek() else {
                    return false;
                };
                resolve_drop_intent(
                    pointer.y - r.y,
                    resolved_height,
                    mode,
                    Some(payload),
                    Some(cb),
                )
            }
            None => {
                if !dnd.with_payload_peek(|p| p.is_some()) {
                    return false;
                }
                resolve_drop_intent::<T>(pointer.y - r.y, resolved_height, mode, None, None)
            }
        };
        intent == Some(DropIntent::Into)
    };

    let on_expand_fire = use_callback(move |()| {
        let Some(handler) = on_expand else {
            return;
        };
        let already_expanded = *expanded_for.peek() == Some(node);
        if already_expanded || !still_hovering_into() {
            return;
        }
        expanded_for.set(Some(node));
        handler.call(node);
        if rect_refresh.is_some() {
            let next = pending_refresh_gen.peek().wrapping_add(1);
            pending_refresh_gen.set(next);
        }
    });

    let timer_delay = match (hovering_into, expand_after, on_expand) {
        (true, Some(delay), Some(_)) if !delay.is_zero() && expanded_for() != Some(node) => {
            Some(delay)
        }
        _ => None,
    };

    let intent_str = current_intent.map(DropIntent::as_str);
    let target_depth_cow = current_target_depth.map(depth_attr);
    let target_depth_str = target_depth_cow.as_deref();
    let mut attributes = attributes;
    if !attributes.is_empty() {
        crate::core::components::protect_attributes(
            &mut attributes,
            &[
                "data-intent",
                "data-rejected",
                "data-target-depth",
                "onmounted",
            ],
        );
    }
    let content = rsx! {
        {children}
        if let Some(delay) = timer_delay {
            ExpandTimer {
                delay,
                as_tag,
                on_fire: on_expand_fire,
            }
        }
    };
    let on_mounted = use_callback(move |evt: MountedEvent| {
        if let Ok(reg) = registration.try_read() {
            crate::core::hooks::mount_and_measure_zone(registry, *reg, evt.data());
        }
    });
    crate::core::components::render_element_tag!(
        as_tag,
        "data-intent": intent_str,
        "data-rejected": if is_rejected_now { "true" },
        "data-target-depth": target_depth_str,
        onmounted: on_mounted,
        ..attributes,
        {content}
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_id_from_u64() {
        assert_eq!(NodeId::new(42), NodeId(42));
        assert_eq!(NodeId::new(42).as_u64(), 42);
        assert_eq!(NodeId::from(42), NodeId(42));
        assert_eq!(NodeId(42).to_string(), "42");
    }

    #[test]
    fn intent_bands() {
        assert_eq!(intent_from_offset(2.0, 28.0), DropIntent::Before);
        assert_eq!(intent_from_offset(14.0, 28.0), DropIntent::Into);
        assert_eq!(intent_from_offset(26.0, 28.0), DropIntent::After);
        assert_eq!(intent_from_offset(0.0, 0.0), DropIntent::Into);
        assert_eq!(intent_from_offset(f64::NAN, 28.0), DropIntent::Into);
        assert_eq!(intent_from_offset(10.0, f64::NAN), DropIntent::Into);
        assert_eq!(intent_from_offset(10.0, f64::INFINITY), DropIntent::Into);
    }

    #[test]
    fn intent_bands_use_quarter_boundaries() {
        assert_eq!(intent_from_offset(24.9, 100.0), DropIntent::Before);
        assert_eq!(intent_from_offset(25.0, 100.0), DropIntent::Into);
        assert_eq!(intent_from_offset(75.0, 100.0), DropIntent::Into);
        assert_eq!(intent_from_offset(75.1, 100.0), DropIntent::After);
    }

    #[test]
    fn intent_bands_clamp_out_of_range_offsets() {
        assert_eq!(intent_from_offset(-20.0, 100.0), DropIntent::Before);
        assert_eq!(intent_from_offset(120.0, 100.0), DropIntent::After);
        assert_eq!(intent_from_offset(50.0, -10.0), DropIntent::Into);
    }

    #[test]
    fn cycle_detection() {
        let parent = |n: NodeId| match n.0 {
            3 => Some(NodeId(2)),
            2 => Some(NodeId(1)),
            _ => None,
        };
        assert!(would_create_cycle(parent, NodeId(1), NodeId(3)));
        assert!(would_create_cycle(parent, NodeId(2), NodeId(2)));
        assert!(!would_create_cycle(parent, NodeId(3), NodeId(1)));
    }

    #[test]
    fn cycle_detection_handles_missing_parents() {
        let parent = |n: NodeId| match n.0 {
            9 => Some(NodeId(8)),
            _ => None,
        };

        assert!(!would_create_cycle(parent, NodeId(1), NodeId(9)));
        assert!(!would_create_cycle(parent, NodeId(9), NodeId(1)));
    }

    #[test]
    fn cycle_detection_treats_parent_map_cycles_as_unsafe() {
        let parent = |n: NodeId| match n.0 {
            2 => Some(NodeId(3)),
            3 => Some(NodeId(2)),
            _ => None,
        };

        assert!(would_create_cycle(parent, NodeId(1), NodeId(2)));
    }

    #[test]
    fn cycle_detection_supports_deep_non_cyclic_trees_and_lasso_cycles() {
        let deep_chain = |n: NodeId| n.0.checked_sub(1).map(NodeId);
        assert!(!would_create_cycle(
            deep_chain,
            NodeId(99_999),
            NodeId(15_000)
        ));
        assert!(would_create_cycle(deep_chain, NodeId(0), NodeId(15_000)));

        let lasso = |n: NodeId| match n.0 {
            5 => Some(NodeId(4)),
            4 => Some(NodeId(3)),
            3 => Some(NodeId(2)),
            2 => Some(NodeId(3)),
            _ => None,
        };
        assert!(would_create_cycle(lasso, NodeId(99), NodeId(5)));
        assert!(would_create_cycle(lasso, NodeId(4), NodeId(5)));
    }

    #[test]
    fn effective_row_height_prefers_positive_measured_rect() {
        let measured = RowHeight::from_rect(Some(Rect::new(0.0, 0.0, 200.0, 80.0)), 28.0);
        assert_eq!(measured, RowHeight::Measured(80.0));
        assert_eq!(measured.px(), 80.0);
        assert!(measured.is_measured());

        let zero = RowHeight::from_rect(Some(Rect::new(0.0, 0.0, 200.0, 0.0)), 28.0);
        assert_eq!(zero, RowHeight::Fallback(28.0));
        assert_eq!(zero.px(), 28.0);
        assert!(!zero.is_measured());

        let nan = RowHeight::from_rect(Some(Rect::new(0.0, 0.0, 200.0, f64::NAN)), 28.0);
        assert_eq!(nan, RowHeight::Fallback(28.0));

        let none = RowHeight::from_rect(None, 28.0);
        assert_eq!(none, RowHeight::Fallback(28.0));
    }

    #[test]
    fn tree_target_resolves_leaf_fallbacks_uses_measured_height_and_rejects_disallowed_bands() {
        use crate::core::components::{deliver_drop, DropCompletion, DropDelivery, SettleRoute};
        use crate::core::{DndContext, DndProvider, DropEffect, Point, ZoneRegistry};
        use std::cell::RefCell;

        thread_local! {
            static STATE: RefCell<Option<(DndContext<&'static str>, ZoneRegistry<&'static str>)>> =
                const { RefCell::new(None) };
            static DROPS: RefCell<Vec<TreeDropEvent<&'static str>>> = const { RefCell::new(Vec::new()) };
        }

        #[component]
        fn Probe() -> Element {
            let ctx = use_dnd::<&'static str>();
            let reg = use_zone_registry::<&'static str>();
            STATE.with_borrow_mut(|slot| *slot = Some((ctx, reg)));
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<&'static str> {
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(42),
                        accepts: move |(_, intent): (&'static str, DropIntent)| {
                            intent != DropIntent::Into
                        },
                        on_drop: move |ev| DROPS.with_borrow_mut(|d| d.push(ev)),
                        "leaf"
                    }
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(43),
                        accepts: move |(_, intent): (&'static str, DropIntent)| {
                            intent == DropIntent::Before
                        },
                        on_drop: move |ev| DROPS.with_borrow_mut(|d| d.push(ev)),
                        "before-only"
                    }
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(44),
                        accepts: move |(_, intent): (&'static str, DropIntent)| {
                            intent == DropIntent::Into
                        },
                        on_drop: move |ev| DROPS.with_borrow_mut(|d| d.push(ev)),
                        "into-only"
                    }
                    Probe {}
                }
            }
        }

        DROPS.with_borrow_mut(Vec::clear);
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let (mut ctx, mut reg) = STATE.with_borrow(|slot| slot.expect("probe mounted"));
        let zones = dom.in_runtime(|| reg.records());
        let leaf_zone = zones[0].id;
        let before_only_zone = zones[1].id;
        let into_only_zone = zones[2].id;

        dom.in_runtime(|| {
            reg.set_rect(leaf_zone, Rect::new(0.0, 0.0, 200.0, 100.0));
            reg.set_rect(before_only_zone, Rect::new(0.0, 100.0, 200.0, 100.0));
            reg.set_rect(into_only_zone, Rect::new(0.0, 200.0, 200.0, 100.0));
            ctx.start(
                "card",
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            ctx.enter(leaf_zone);
            ctx.update_pointer(Point::new(50.0, 40.0));
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let upper_center_html = dioxus_ssr::render(&dom);
        assert!(
            upper_center_html.contains(r#"data-intent="before""#),
            "upper center of 100px leaf row should fall back to before: {upper_center_html}"
        );

        dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 60.0));
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let lower_center_html = dioxus_ssr::render(&dom);
        assert!(
            lower_center_html.contains(r#"data-intent="after""#),
            "lower center of 100px leaf row should fall back to after: {lower_center_html}"
        );

        dom.in_runtime(|| {
            ctx.enter(into_only_zone);
            ctx.update_pointer(Point::new(50.0, 210.0));
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let rejected_band_html = dioxus_ssr::render(&dom);
        assert!(
            !rejected_band_html.contains("data-intent"),
            "rejected Before band on Into-only node must not set data-intent: {rejected_band_html}"
        );
        let delivered_rejected = dom.in_runtime(|| {
            deliver_drop(
                reg,
                &mut ctx,
                SettleRoute::Disabled,
                DropCompletion::None,
                into_only_zone,
                Point::new(50.0, 210.0),
                DropEffect::Move,
            )
        });
        assert_eq!(
            delivered_rejected,
            DropDelivery::Rejected,
            "deliver_drop must reject a pointer drop on a disallowed band instead of swallowing it"
        );
        assert!(
            dom.in_runtime(|| ctx.dragging()),
            "rejected band drop must leave the drag uncommitted"
        );

        // Pointer outside the row rect (e.g. sticky recovery_radius) falls back to coarse acceptance.
        let outside_accepted = dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 310.0));
            let query = crate::core::components::drop_query(&ctx, "card", DropEffect::Move);
            reg.negotiate_zone(into_only_zone, &query).is_some()
        });
        assert!(
            outside_accepted,
            "pointer outside an Into-only row rect must fall back to coarse acceptance"
        );

        let delivered_leaf = dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 40.0));
            deliver_drop(
                reg,
                &mut ctx,
                SettleRoute::Disabled,
                DropCompletion::None,
                leaf_zone,
                Point::new(50.0, 40.0),
                DropEffect::Move,
            )
        });
        assert_eq!(delivered_leaf, DropDelivery::Delivered);

        dom.in_runtime(|| {
            zones[0].on_drop.call(
                DropOutcome::new("kb-leaf", leaf_zone)
                    .with_mode(DragMode::Keyboard)
                    .with_client(Point::new(50.0, 50.0))
                    .with_element(Point::new(50.0, 50.0)),
            );
            zones[1].on_drop.call(
                DropOutcome::new("kb-before", before_only_zone)
                    .with_mode(DragMode::Keyboard)
                    .with_client(Point::new(50.0, 150.0))
                    .with_element(Point::new(50.0, 50.0)),
            );
        });

        DROPS.with_borrow(|drops| {
            assert_eq!(
                drops.as_slice(),
                [
                    TreeDropEvent::new("card", NodeId(42), DropIntent::Before),
                    TreeDropEvent::new("kb-leaf", NodeId(42), DropIntent::After),
                    TreeDropEvent::new("kb-before", NodeId(43), DropIntent::Before),
                ]
            );
        });
    }

    #[test]
    fn target_depth_from_offset_handles_intents_clamping_and_invalid_inputs() {
        // Into always returns row_depth + 1 (saturating).
        assert_eq!(
            target_depth_from_offset(0.0, 0, 16.0, DropIntent::Into),
            Some(1)
        );
        assert_eq!(
            target_depth_from_offset(80.0, 2, 16.0, DropIntent::Into),
            Some(3)
        );
        assert_eq!(
            target_depth_from_offset(8.0, usize::MAX, 16.0, DropIntent::Into),
            Some(usize::MAX)
        );

        // Before always preserves row_depth.
        assert_eq!(
            target_depth_from_offset(0.0, 3, 16.0, DropIntent::Before),
            Some(3)
        );
        assert_eq!(
            target_depth_from_offset(99.0, 0, 16.0, DropIntent::Before),
            Some(0)
        );

        // After floors x / indent_width and clamps to 0..=row_depth.
        assert_eq!(
            target_depth_from_offset(-20.0, 2, 16.0, DropIntent::After),
            Some(0)
        );
        assert_eq!(
            target_depth_from_offset(0.0, 2, 16.0, DropIntent::After),
            Some(0)
        );
        assert_eq!(
            target_depth_from_offset(15.9, 2, 16.0, DropIntent::After),
            Some(0)
        );
        assert_eq!(
            target_depth_from_offset(16.0, 2, 16.0, DropIntent::After),
            Some(1)
        );
        assert_eq!(
            target_depth_from_offset(31.9, 2, 16.0, DropIntent::After),
            Some(1)
        );
        assert_eq!(
            target_depth_from_offset(32.0, 2, 16.0, DropIntent::After),
            Some(2)
        );
        assert_eq!(
            target_depth_from_offset(120.0, 2, 16.0, DropIntent::After),
            Some(2)
        );
        assert_eq!(
            target_depth_from_offset(f64::MAX, 2, 0.1, DropIntent::After),
            Some(2)
        );
        assert_eq!(
            target_depth_from_offset(10.0, 0, 16.0, DropIntent::After),
            Some(0)
        );

        // Non-finite x or non-positive/non-finite indent_width returns None for all intents.
        for intent in [DropIntent::Before, DropIntent::Into, DropIntent::After] {
            assert_eq!(target_depth_from_offset(f64::NAN, 2, 16.0, intent), None);
            assert_eq!(
                target_depth_from_offset(f64::INFINITY, 2, 16.0, intent),
                None
            );
            assert_eq!(
                target_depth_from_offset(f64::NEG_INFINITY, 2, 16.0, intent),
                None
            );
            assert_eq!(target_depth_from_offset(10.0, 2, 0.0, intent), None);
            assert_eq!(target_depth_from_offset(10.0, 2, -16.0, intent), None);
            assert_eq!(target_depth_from_offset(10.0, 2, f64::NAN, intent), None);
            assert_eq!(
                target_depth_from_offset(10.0, 2, f64::INFINITY, intent),
                None
            );
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct TestNode {
        id: u64,
        parent: Option<u64>,
    }

    fn test_node(id: u64, parent: Option<u64>) -> TestNode {
        TestNode { id, parent }
    }

    fn run_apply(nodes: &mut Vec<TestNode>, event: &TreeDropEvent<u64>) -> TreeDropOutcome {
        apply_tree_drop(
            nodes,
            event,
            |&id| NodeId(id),
            |n| NodeId(n.id),
            |n| n.parent.map(NodeId),
            |n, p| n.parent = p.map(NodeId::as_u64),
        )
    }

    #[test]
    fn apply_tree_drop_before_after_into_and_noop() {
        assert!(TreeDropOutcome::Applied.is_applied());
        assert!(!TreeDropOutcome::NoOp.is_applied());
        assert!(!TreeDropOutcome::Cycle.is_applied());
        assert!(!TreeDropOutcome::MissingDragged.is_applied());
        assert!(!TreeDropOutcome::MissingTarget.is_applied());

        // Before: reparents and places immediately before target.
        let mut nodes = vec![
            test_node(1, None),
            test_node(2, Some(1)),
            test_node(3, Some(1)),
            test_node(4, None),
        ];
        let outcome = run_apply(
            &mut nodes,
            &TreeDropEvent::new(4, NodeId(2), DropIntent::Before),
        );
        assert_eq!(outcome, TreeDropOutcome::Applied);
        assert_eq!(
            nodes,
            vec![
                test_node(1, None),
                test_node(4, Some(1)),
                test_node(2, Some(1)),
                test_node(3, Some(1)),
            ]
        );
        // Repeating the exact same Before drop is a NoOp.
        let before_repeat = nodes.clone();
        assert_eq!(
            run_apply(
                &mut nodes,
                &TreeDropEvent::new(4, NodeId(2), DropIntent::Before)
            ),
            TreeDropOutcome::NoOp
        );
        assert_eq!(nodes, before_repeat);

        // After: reparents and places immediately after target.
        let outcome = run_apply(
            &mut nodes,
            &TreeDropEvent::new(4, NodeId(3), DropIntent::After),
        );
        assert_eq!(outcome, TreeDropOutcome::Applied);
        assert_eq!(
            nodes,
            vec![
                test_node(1, None),
                test_node(2, Some(1)),
                test_node(3, Some(1)),
                test_node(4, Some(1)),
            ]
        );
        assert_eq!(
            run_apply(
                &mut nodes,
                &TreeDropEvent::new(4, NodeId(3), DropIntent::After)
            ),
            TreeDropOutcome::NoOp
        );

        // Into: appends after last existing child (and returns NoOp if already last child).
        assert_eq!(
            run_apply(
                &mut nodes,
                &TreeDropEvent::new(4, NodeId(1), DropIntent::Into)
            ),
            TreeDropOutcome::NoOp
        );
        let outcome = run_apply(
            &mut nodes,
            &TreeDropEvent::new(2, NodeId(1), DropIntent::Into),
        );
        assert_eq!(outcome, TreeDropOutcome::Applied);
        assert_eq!(
            nodes,
            vec![
                test_node(1, None),
                test_node(3, Some(1)),
                test_node(4, Some(1)),
                test_node(2, Some(1)),
            ]
        );

        // Into a childless target inserts right after the target.
        let outcome = run_apply(
            &mut nodes,
            &TreeDropEvent::new(2, NodeId(3), DropIntent::Into),
        );
        assert_eq!(outcome, TreeDropOutcome::Applied);
        assert_eq!(
            nodes,
            vec![
                test_node(1, None),
                test_node(3, Some(1)),
                test_node(2, Some(3)),
                test_node(4, Some(1)),
            ]
        );
    }

    #[test]
    fn apply_tree_drop_outdents_via_target_depth_on_after() {
        // Tree:
        // 1 (root)
        //   2 (child of 1)
        //     3 (child of 2)
        //     4 (child of 2)
        //   5 (child of 1)
        // 6 (root)
        let base = vec![
            test_node(1, None),
            test_node(2, Some(1)),
            test_node(3, Some(2)),
            test_node(4, Some(2)),
            test_node(5, Some(1)),
            test_node(6, None),
        ];

        // Outdent node 3 from depth 2 to depth 1 (lands after node 2's subtree [2, 4], parent 1).
        let mut nodes = base.clone();
        let ev = TreeDropEvent::new(3, NodeId(4), DropIntent::After).with_target_depth(Some(1));
        assert_eq!(run_apply(&mut nodes, &ev), TreeDropOutcome::Applied);
        assert_eq!(
            nodes,
            vec![
                test_node(1, None),
                test_node(2, Some(1)),
                test_node(4, Some(2)),
                test_node(3, Some(1)),
                test_node(5, Some(1)),
                test_node(6, None),
            ]
        );

        // Outdent node 3 from depth 2 to depth 0 (lands after node 1's subtree at root).
        let mut nodes = base.clone();
        let ev = TreeDropEvent::new(3, NodeId(4), DropIntent::After).with_target_depth(Some(0));
        assert_eq!(run_apply(&mut nodes, &ev), TreeDropOutcome::Applied);
        assert_eq!(
            nodes,
            vec![
                test_node(1, None),
                test_node(2, Some(1)),
                test_node(4, Some(2)),
                test_node(5, Some(1)),
                test_node(3, None),
                test_node(6, None),
            ]
        );

        // Outdenting a folder (2) onto its own descendant (4) at depth 0 lifts subtree [2, 3, 4] to root after 1's subtree.
        let mut nodes = base.clone();
        let ev = TreeDropEvent::new(2, NodeId(4), DropIntent::After).with_target_depth(Some(0));
        assert_eq!(run_apply(&mut nodes, &ev), TreeDropOutcome::Applied);
        assert_eq!(
            nodes,
            vec![
                test_node(1, None),
                test_node(5, Some(1)),
                test_node(2, None),
                test_node(3, Some(2)),
                test_node(4, Some(2)),
                test_node(6, None),
            ]
        );

        // Outdenting node 2 onto its descendant 4 at depth 1 resolves effective_target == 2 -> NoOp.
        let mut nodes = base.clone();
        let ev = TreeDropEvent::new(2, NodeId(4), DropIntent::After).with_target_depth(Some(1));
        assert_eq!(run_apply(&mut nodes, &ev), TreeDropOutcome::NoOp);
        assert_eq!(nodes, base);

        // Outdenting root 1 onto descendant 4 at depth 1 targets node 2 (still under 1) -> Cycle.
        let mut nodes = base.clone();
        let ev = TreeDropEvent::new(1, NodeId(4), DropIntent::After).with_target_depth(Some(1));
        assert_eq!(run_apply(&mut nodes, &ev), TreeDropOutcome::Cycle);
        assert_eq!(nodes, base);
    }

    #[test]
    fn apply_tree_drop_rejects_cycles_missing_nodes_and_self_without_mutating() {
        let base = vec![
            test_node(1, None),
            test_node(2, Some(1)),
            test_node(3, Some(2)),
        ];

        // Self-drop -> NoOp.
        let mut nodes = base.clone();
        assert_eq!(
            run_apply(
                &mut nodes,
                &TreeDropEvent::new(2, NodeId(2), DropIntent::Into)
            ),
            TreeDropOutcome::NoOp
        );
        assert_eq!(nodes, base);

        // Missing dragged -> MissingDragged.
        let mut nodes = base.clone();
        assert_eq!(
            run_apply(
                &mut nodes,
                &TreeDropEvent::new(99, NodeId(1), DropIntent::After)
            ),
            TreeDropOutcome::MissingDragged
        );
        assert_eq!(nodes, base);

        // Missing target -> MissingTarget.
        let mut nodes = base.clone();
        assert_eq!(
            run_apply(
                &mut nodes,
                &TreeDropEvent::new(1, NodeId(99), DropIntent::After)
            ),
            TreeDropOutcome::MissingTarget
        );
        assert_eq!(nodes, base);

        // Ancestor onto descendant -> Cycle (for Into, Before, After).
        for intent in [DropIntent::Into, DropIntent::Before, DropIntent::After] {
            let mut nodes = base.clone();
            assert_eq!(
                run_apply(&mut nodes, &TreeDropEvent::new(1, NodeId(3), intent)),
                TreeDropOutcome::Cycle
            );
            assert_eq!(nodes, base);
        }

        // Pre-existing cycle in caller parent pointers is rejected safely.
        let cyclic = vec![
            test_node(1, None),
            test_node(2, Some(3)),
            test_node(3, Some(2)),
        ];
        let mut nodes = cyclic.clone();
        assert_eq!(
            run_apply(
                &mut nodes,
                &TreeDropEvent::new(1, NodeId(2), DropIntent::After).with_target_depth(Some(0))
            ),
            TreeDropOutcome::Cycle
        );
        assert_eq!(nodes, cyclic);
    }

    fn flush_effects(dom: &mut VirtualDom) {
        for _ in 0..3 {
            dom.process_events();
            dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        }
    }

    #[test]
    fn tree_target_spring_loaded_expand_zero_delay_and_css_sentinel() {
        use crate::core::hooks::use_rect_refresh_thunk;
        use crate::core::{DndContext, DndProvider, DropEffect, Point, ZoneRegistry};
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        thread_local! {
            static STATE: RefCell<Option<(DndContext<&'static str>, ZoneRegistry<&'static str>)>> =
                const { RefCell::new(None) };
            static EXPANDED: RefCell<Vec<NodeId>> = const { RefCell::new(Vec::new()) };
            static REFRESH_PINGS: RefCell<Option<Rc<Cell<usize>>>> = const { RefCell::new(None) };
        }

        #[component]
        fn Probe() -> Element {
            let ctx = use_dnd::<&'static str>();
            let reg = use_zone_registry::<&'static str>();
            let pings = use_hook(|| {
                let counter = Rc::new(Cell::new(0usize));
                REFRESH_PINGS.with_borrow_mut(|slot| *slot = Some(counter.clone()));
                counter
            });
            use_rect_refresh_thunk(move |_| {
                pings.set(pings.get() + 1);
            });
            STATE.with_borrow_mut(|slot| *slot = Some((ctx, reg)));
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<&'static str> {
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(10),
                        expand_after: Some(Duration::ZERO),
                        on_expand: move |id| EXPANDED.with_borrow_mut(|v| v.push(id)),
                        on_drop: move |_| {},
                        "instant-folder"
                    }
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(20),
                        expand_after: Some(Duration::from_millis(500)),
                        on_expand: move |id| EXPANDED.with_borrow_mut(|v| v.push(id)),
                        on_drop: move |_| {},
                        "delayed-folder"
                    }
                    table {
                        tbody {
                            TreeNodeTarget::<&'static str> {
                                node: NodeId(30),
                                as_tag: ElementTag::Tr,
                                expand_after: Some(Duration::from_millis(350)),
                                on_expand: move |id| EXPANDED.with_borrow_mut(|v| v.push(id)),
                                on_drop: move |_| {},
                                td { "table-folder" }
                            }
                        }
                    }
                    Probe {}
                }
            }
        }

        EXPANDED.with_borrow_mut(Vec::clear);
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let (mut ctx, mut reg) = STATE.with_borrow(|slot| slot.expect("probe mounted"));
        let pings = REFRESH_PINGS.with_borrow(|slot| slot.clone().expect("refresh probe"));
        let zones = dom.in_runtime(|| reg.records());
        let instant_zone = zones[0].id;
        let delayed_zone = zones[1].id;
        let table_zone = zones[2].id;

        dom.in_runtime(|| {
            reg.set_rect(instant_zone, Rect::new(0.0, 0.0, 200.0, 100.0));
            reg.set_rect(delayed_zone, Rect::new(0.0, 100.0, 200.0, 100.0));
            reg.set_rect(table_zone, Rect::new(0.0, 200.0, 200.0, 100.0));
            ctx.start(
                "file",
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            // Hovering Before band must NOT expand or mount sentinel.
            ctx.enter(instant_zone);
            ctx.update_pointer(Point::new(50.0, 10.0));
        });
        flush_effects(&mut dom);
        assert!(EXPANDED.with_borrow(|v| v.is_empty()));
        assert_eq!(pings.get(), 0);

        // Enter Into band on zero-delay folder -> expands once and pings RectRefresh.
        dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 50.0));
        });
        flush_effects(&mut dom);
        assert_eq!(EXPANDED.with_borrow(|v| v.clone()), vec![NodeId(10)]);
        assert!(
            pings.get() >= 1,
            "zero-delay expand must ping RectRefresh so revealed children measure mid-drag"
        );
        let instant_html = dioxus_ssr::render(&dom);
        assert!(
            !instant_html.contains("dnd-tree-expand"),
            "zero-delay expand must not mount a CSS animation sentinel: {instant_html}"
        );

        // Moving inside Into band must NOT double-fire on_expand.
        dom.in_runtime(|| {
            ctx.update_pointer(Point::new(60.0, 55.0));
        });
        flush_effects(&mut dom);
        assert_eq!(EXPANDED.with_borrow(|v| v.clone()), vec![NodeId(10)]);

        // Leaving Into (to Before) resets state; re-entering Into fires once more.
        dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 10.0));
        });
        flush_effects(&mut dom);
        dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 50.0));
        });
        flush_effects(&mut dom);
        assert_eq!(
            EXPANDED.with_borrow(|v| v.clone()),
            vec![NodeId(10), NodeId(10)]
        );

        // Hover Into on delayed folder -> renders CSS @keyframes sentinel for 500ms.
        dom.in_runtime(|| {
            ctx.enter(delayed_zone);
            ctx.update_pointer(Point::new(50.0, 150.0));
        });
        flush_effects(&mut dom);
        let delayed_html = dioxus_ssr::render(&dom);
        assert!(
            delayed_html.contains("@keyframes dnd-tree-expand"),
            "delayed spring-load must inject @keyframes sentinel: {delayed_html}"
        );
        assert!(
            delayed_html.contains("animation: dnd-tree-expand 500ms linear forwards;"),
            "delayed spring-load must animate for delay ms: {delayed_html}"
        );
        assert!(
            delayed_html.contains("aria-hidden=true")
                || delayed_html.contains(r#"aria-hidden="true""#),
            "sentinel must be aria-hidden: {delayed_html}"
        );

        // Moving to After band unmounts the sentinel cleanly.
        dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 190.0));
        });
        flush_effects(&mut dom);
        let after_html = dioxus_ssr::render(&dom);
        assert!(
            !after_html.contains("dnd-tree-expand"),
            "leaving Into band must unmount the CSS sentinel: {after_html}"
        );

        // Hover Into on ElementTag::Tr row -> uses valid hidden <td> inside <tr>.
        dom.in_runtime(|| {
            ctx.enter(table_zone);
            ctx.update_pointer(Point::new(50.0, 250.0));
        });
        flush_effects(&mut dom);
        let tr_html = dioxus_ssr::render(&dom);
        assert!(
            tr_html.contains(r#"<tr data-intent="into"><td>table-folder</td><td "#),
            "ElementTag::Tr must place its spring-load sentinel inside a valid <td> after children: {tr_html}"
        );
        assert!(
            tr_html.contains("animation: dnd-tree-expand 350ms linear forwards;"),
            "table-row sentinel must carry the 350ms animation: {tr_html}"
        );
    }

    #[test]
    fn tree_target_emits_target_depth_populates_pointer_drops_and_supports_as_tag() {
        use crate::core::components::{deliver_drop, DropCompletion, DropDelivery, SettleRoute};
        use crate::core::{DndContext, DndProvider, DropEffect, Point, ZoneRegistry};
        use std::cell::RefCell;

        thread_local! {
            static STATE: RefCell<Option<(DndContext<&'static str>, ZoneRegistry<&'static str>)>> =
                const { RefCell::new(None) };
            static DROPS: RefCell<Vec<TreeDropEvent<&'static str>>> = const { RefCell::new(Vec::new()) };
        }

        #[component]
        fn Probe() -> Element {
            let ctx = use_dnd::<&'static str>();
            let reg = use_zone_registry::<&'static str>();
            STATE.with_borrow_mut(|slot| *slot = Some((ctx, reg)));
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<&'static str> {
                    ul {
                        TreeNodeTarget::<&'static str> {
                            node: NodeId(7),
                            as_tag: ElementTag::Li,
                            depth: Some(2),
                            indent_width: Some(16.0),
                            // Caller-supplied data-target-depth must be stripped by protect_attributes.
                            "data-target-depth": "99",
                            on_drop: move |ev| DROPS.with_borrow_mut(|d| d.push(ev)),
                            "nested-item"
                        }
                    }
                    Probe {}
                }
            }
        }

        DROPS.with_borrow_mut(Vec::clear);
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();

        // Idle: renders <li> with no data-intent or data-target-depth (caller override stripped).
        let idle_html = dioxus_ssr::render(&dom);
        assert!(
            idle_html.contains("<li>nested-item</li>"),
            "as_tag: ElementTag::Li must render an <li> without stale data attributes: {idle_html}"
        );

        let (mut ctx, mut reg) = STATE.with_borrow(|slot| slot.expect("probe mounted"));
        let zones = dom.in_runtime(|| reg.records());
        let row_zone = zones[0].id;

        dom.in_runtime(|| {
            reg.set_rect(row_zone, Rect::new(10.0, 20.0, 200.0, 100.0));
            ctx.start(
                "item",
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            ctx.enter(row_zone);
            // Pointer at local (x = 18.0, y = 90.0) -> After band, floor(18 / 16) = 1.
            ctx.update_pointer(Point::new(28.0, 110.0));
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let after_html = dioxus_ssr::render(&dom);
        assert!(
            after_html.contains(r#"<li data-intent="after" data-target-depth="1">"#),
            "After hover at x=18 (indent 16) on depth-2 row should emit data-target-depth=1 on <li>: {after_html}"
        );

        // Pointer at local (x = 4.0, y = 90.0) -> After band, floor(4 / 16) = 0 (outdent to root).
        dom.in_runtime(|| {
            ctx.update_pointer(Point::new(14.0, 110.0));
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let outdent_html = dioxus_ssr::render(&dom);
        assert!(
            outdent_html.contains(r#"data-target-depth="0""#),
            "After hover near left edge should emit data-target-depth=0: {outdent_html}"
        );

        // Pointer drop populates TreeDropEvent::target_depth from o.element.x.
        let delivered = dom.in_runtime(|| {
            deliver_drop(
                reg,
                &mut ctx,
                SettleRoute::Disabled,
                DropCompletion::None,
                row_zone,
                Point::new(14.0, 110.0),
                DropEffect::Move,
            )
        });
        assert_eq!(delivered, DropDelivery::Delivered);

        // Keyboard drop leaves target_depth as None.
        dom.in_runtime(|| {
            zones[0].on_drop.call(
                DropOutcome::new("kb-item", row_zone)
                    .with_mode(DragMode::Keyboard)
                    .with_client(Point::new(14.0, 110.0))
                    .with_element(Point::new(4.0, 90.0)),
            );
        });

        DROPS.with_borrow(|drops| {
            assert_eq!(
                drops.as_slice(),
                [
                    TreeDropEvent::new("item", NodeId(7), DropIntent::After)
                        .with_target_depth(Some(0)),
                    TreeDropEvent::new("kb-item", NodeId(7), DropIntent::After),
                ]
            );
        });
    }

    #[test]
    fn tree_target_emits_data_rejected_on_cycle_and_disallowed_band_and_clears_on_accept_or_leave()
    {
        use crate::core::components::update_drag_hover;
        use crate::core::{DndContext, DndProvider, DropEffect, Point, ZoneRegistry};
        use std::cell::RefCell;

        thread_local! {
            static STATE: RefCell<Option<(DndContext<&'static str>, ZoneRegistry<&'static str>)>> =
                const { RefCell::new(None) };
        }

        #[component]
        fn Probe() -> Element {
            let ctx = use_dnd::<&'static str>();
            let reg = use_zone_registry::<&'static str>();
            STATE.with_borrow_mut(|slot| *slot = Some((ctx, reg)));
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<&'static str> {
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(10),
                        id: "cycle-row",
                        "data-rejected": "fake",
                        accepts: move |_: (&'static str, DropIntent)| false,
                        on_drop: move |_| {},
                        "cycle"
                    }
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(20),
                        id: "into-only-row",
                        accepts: move |(_, intent): (&'static str, DropIntent)| {
                            intent == DropIntent::Into
                        },
                        on_drop: move |_| {},
                        "into-only"
                    }
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(30),
                        id: "open-row",
                        on_drop: move |_| {},
                        "open"
                    }
                    Probe {}
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();

        // Idle: caller-supplied `data-rejected` must be stripped and no row is rejected.
        let idle_html = dioxus_ssr::render(&dom);
        assert!(
            !idle_html.contains("data-rejected"),
            "idle tree rows must omit data-rejected (and strip caller overrides): {idle_html}"
        );

        let (mut ctx, mut reg) = STATE.with_borrow(|slot| slot.expect("probe mounted"));
        let zones = dom.in_runtime(|| reg.records());
        let cycle_zone = zones[0].id;
        let into_only_zone = zones[1].id;
        let open_zone = zones[2].id;

        dom.in_runtime(|| {
            reg.set_rect(cycle_zone, Rect::new(0.0, 0.0, 200.0, 100.0));
            reg.set_rect(into_only_zone, Rect::new(0.0, 100.0, 200.0, 100.0));
            reg.set_rect(open_zone, Rect::new(0.0, 200.0, 200.0, 100.0));
            ctx.start(
                "dragged",
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            // 1. Hover cycle-rejected node.
            let p = Point::new(50.0, 50.0);
            ctx.update_pointer(p);
            update_drag_hover(reg, &mut ctx, None, p, DropEffect::Move);
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let cycle_html = dioxus_ssr::render(&dom);
        assert!(
            cycle_html.contains(r#"data-rejected="true" id="cycle-row""#)
                || cycle_html.contains(r#"id="cycle-row" data-rejected="true""#),
            "cycle-rejected row must emit data-rejected=\"true\": {cycle_html}"
        );
        assert!(
            !cycle_html.contains("data-intent"),
            "rejected row must not emit data-intent: {cycle_html}"
        );

        // 2. Hover disallowed Before band (top 25%) on Into-only node.
        dom.in_runtime(|| {
            let p = Point::new(50.0, 110.0);
            ctx.update_pointer(p);
            update_drag_hover(reg, &mut ctx, None, p, DropEffect::Move);
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let disallowed_band_html = dioxus_ssr::render(&dom);
        assert!(
            disallowed_band_html.contains(r#"data-rejected="true" id="into-only-row""#)
                || disallowed_band_html.contains(r#"id="into-only-row" data-rejected="true""#),
            "disallowed band must emit data-rejected=\"true\": {disallowed_band_html}"
        );
        assert!(
            !disallowed_band_html.contains(r#"data-rejected="true" id="cycle-row""#)
                && !disallowed_band_html.contains(r#"id="cycle-row" data-rejected="true""#),
            "leaving cycle row must clear its data-rejected: {disallowed_band_html}"
        );

        // 3. Move into accepted Into band on Into-only node -> data-intent="into", no data-rejected.
        dom.in_runtime(|| {
            let p = Point::new(50.0, 150.0);
            ctx.update_pointer(p);
            update_drag_hover(reg, &mut ctx, None, p, DropEffect::Move);
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let accepted_html = dioxus_ssr::render(&dom);
        assert!(
            accepted_html.contains(r#"data-intent="into""#),
            "accepted Into band must emit data-intent=\"into\": {accepted_html}"
        );
        assert!(
            !accepted_html.contains("data-rejected"),
            "accepted band must clear data-rejected: {accepted_html}"
        );

        // 4. Hover open node with DropEffect::None -> rejected; moving off clears it.
        dom.in_runtime(|| {
            let p = Point::new(50.0, 250.0);
            ctx.update_pointer(p);
            ctx.set_proposed_effect(DropEffect::None);
            update_drag_hover(reg, &mut ctx, None, p, DropEffect::None);
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let none_effect_html = dioxus_ssr::render(&dom);
        assert!(
            none_effect_html.contains(r#"data-rejected="true" id="open-row""#)
                || none_effect_html.contains(r#"id="open-row" data-rejected="true""#),
            "DropEffect::None over open row must emit data-rejected=\"true\": {none_effect_html}"
        );

        dom.in_runtime(|| {
            let p = Point::new(500.0, 500.0);
            ctx.update_pointer(p);
            ctx.set_proposed_effect(DropEffect::Move);
            update_drag_hover(reg, &mut ctx, None, p, DropEffect::Move);
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let left_html = dioxus_ssr::render(&dom);
        assert!(
            !left_html.contains("data-rejected") && !left_html.contains("data-intent"),
            "leaving all rows must clear data-rejected and data-intent: {left_html}"
        );
    }
}
