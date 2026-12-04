//! The index-based face of the sortable kernel, shared by
//! [`SortableList`](crate::sortable::SortableList) and
//! [`SortableGrid`](crate::grid::SortableGrid).
//!
//! Shape: an adapter. [`use_indexed_sortable`] mounts a private
//! [`SortableProvider`] keyed by [`RowKey`], renders every row as a
//! [`SortableItem`] in one slot-targeting [`SortableGroup`], and turns the
//! kernel's [`ReorderEvent`]s back into index-based [`SortEvent`]s. Gestures,
//! geometry, keyboard drags, announcements, previews and settling all come
//! from the kernel; this module only maps indices to keys and places the
//! auxiliary elements where the container's content model allows them.
//!
//! The one way in is [`use_indexed_sortable`]; lists and grids differ only
//! in the [`SortStrategy`] and grip they pass.

use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;

use crate::a11y::{use_reduced_motion_css, LiveRegion};
use crate::core::access::TryAccess;
use crate::core::components::TagContentModel;
use crate::core::use_dnd_strings;
use crate::core::{
    ActivationConstraint, ActivationPolicy, CancelReason, Easing, ElementTag, ReleasePolicy,
    SettleConfig, TouchSense,
};
use crate::sortable::{use_sort_sim_registration, DragHandleMode, SortEvent};
use crate::sortable_kernel::keys::{unique_render_keys, KeySource};
use crate::sortable_kernel::{
    plan_single_move, use_sortable_dnd, ReorderEvent, SingleMove, SortStrategy, SortTargeting,
    SortableGroup, SortableHandle, SortableItem, SortableOverlay, SortablePayload,
    SortableProvider, SourcePreview,
};

/// Easing of the row and tile slides.
const SLIDE_EASING: Easing = Easing::CubicBezier(0.2, 0.0, 0.0, 1.0);
/// Easing of the overlay's glide into its landing slot.
const SETTLE_EASING: Easing = Easing::CubicBezier(0.22, 1.0, 0.36, 1.0);
/// Hides the auxiliary cell that carries the stylesheet, live region and
/// overlay inside table containers.
const HIDDEN_AUX: &str =
    "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;";
/// Resets box properties so container child selectors (`[&>*]:px-3`) do not
/// pad or shrink the overlay sized to the source row.
const OVERLAY_RESET: &str = "padding: 0; margin: 0; border: 0; background: transparent; \
                             box-shadow: none; display: block; box-sizing: border-box;";
/// The grip resets the native button to look like an inline glyph.
const GRIP_STYLE: &str = "display: grid; place-items: center; appearance: none; \
                          background: none; border: 0; padding: 0; margin: 0; \
                          font: inherit; color: inherit;";

/// What a row's key says about it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum RowKey {
    /// From `item_key`.
    Item(Rc<str>),
    /// No `item_key`: a row that follows the moves `on_sort` reports, until
    /// the row count changes and every row gets a new id.
    Row(u64),
}

impl RowKey {
    /// The Dioxus key: the item key, or the index for rows without one.
    fn render_key(&self, index: usize) -> String {
        match self {
            Self::Item(key) => key.to_string(),
            Self::Row(_) => index.to_string(),
        }
    }
}

/// Ids for rows without `item_key`.
#[derive(Default)]
struct RowIds {
    ids: Vec<u64>,
    next: u64,
}

impl RowIds {
    fn sync(&mut self, len: usize) -> &[u64] {
        if self.ids.len() != len {
            let first = self.next;
            self.next += len as u64;
            self.ids = (first..self.next).collect();
        }
        &self.ids
    }

    /// Follow a move the list reported.
    fn apply(&mut self, sort: SortEvent, strategy: SortStrategy) {
        let (from, to) = (sort.from, sort.to);
        if from.max(to) >= self.ids.len() {
            return;
        }
        if strategy == SortStrategy::GridSwap {
            self.ids.swap(from, to);
        } else {
            let id = self.ids.remove(from);
            self.ids.insert(to, id);
        }
    }
}

/// One key per row, unique (see [`unique_render_keys`]).
fn row_keys(
    len: usize,
    item_key: Option<Callback<usize, String>>,
    ids: &mut RowIds,
) -> Vec<RowKey> {
    match item_key {
        Some(item_key) => unique_render_keys(
            (0..len).map(|ix| item_key.call(ix)).collect(),
            KeySource::ItemKey,
        )
        .into_iter()
        .map(|key| RowKey::Item(key.into()))
        .collect(),
        None => ids.sync(len).iter().copied().map(RowKey::Row).collect(),
    }
}

/// The index-based [`SortEvent`] a kernel reorder means for `rows`, or `None`
/// when it moves nothing or names a row that is gone.
pub(crate) fn sort_event(rows: &[RowKey], event: &ReorderEvent<RowKey>) -> Option<SortEvent> {
    // Every planner outcome other than a move (`NoOp`, a row that is gone)
    // means there is no `SortEvent` to emit.
    let (from, to) = match plan_single_move(rows, &event.active, &event.target).ok()? {
        SingleMove::Move { from, to } => (from, to),
        SingleMove::Swap { from, with } => (from, with),
    };
    crate::sortable::checked_sort_event(Some(from), Some(to), rows.len())
}

/// Whether rows slide to open the gap where a drop would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GapPreview {
    /// Rows slide aside; the dragged row rides along (or glides, in a grid).
    Open,
    /// Rows stay put; only `data-drop-target` marks the landing slot.
    Highlight,
}

impl GapPreview {
    /// The list and grid `live_preview` prop.
    pub(crate) const fn from_live_preview(live_preview: bool) -> Self {
        if live_preview {
            Self::Open
        } else {
            Self::Highlight
        }
    }
}

/// The dragged row's own preview: hidden under an overlay, else riding the
/// list's axis or gliding into its grid slot while the gap opens.
const fn source_preview(
    strategy: SortStrategy,
    has_overlay: bool,
    gap: GapPreview,
) -> SourcePreview {
    match (has_overlay, gap, strategy) {
        (true, _, _) => SourcePreview::Hide,
        (false, GapPreview::Highlight, _) => SourcePreview::Stay,
        (
            false,
            GapPreview::Open,
            SortStrategy::LinearVertical | SortStrategy::LinearHorizontal,
        ) => SourcePreview::Follow,
        (false, GapPreview::Open, SortStrategy::GridInsert | SortStrategy::GridSwap) => {
            SourcePreview::Slot
        }
    }
}

/// What a list or grid asks [`use_indexed_sortable`] to render.
pub(crate) struct IndexedSortableProps {
    pub(crate) len: usize,
    pub(crate) render: Callback<usize, Element>,
    pub(crate) on_sort: EventHandler<SortEvent>,
    pub(crate) strategy: SortStrategy,
    pub(crate) gap: GapPreview,
    pub(crate) transition: Duration,
    pub(crate) overlay: Option<Callback<usize, Element>>,
    pub(crate) handle: DragHandleMode,
    pub(crate) item_key: Option<Callback<usize, String>>,
    pub(crate) as_tag: ElementTag,
    pub(crate) item_tag: ElementTag,
    pub(crate) item_class: Option<String>,
    pub(crate) attributes: Vec<Attribute>,
}

/// A self-contained index-based sortable: its own provider, one
/// slot-targeting group, one item per row.
///
/// Runs hooks, so the owning component calls it exactly once per render. It
/// is a function, not a component, because rows render through the caller's
/// callbacks, whose closures change without changing identity: a nested
/// component would never see that the rows changed, but the owner re-renders.
pub(crate) fn use_indexed_sortable(props: IndexedSortableProps) -> Element {
    let IndexedSortableProps {
        len,
        render,
        on_sort,
        strategy,
        gap,
        transition,
        overlay,
        handle,
        item_key,
        as_tag,
        item_tag,
        item_class,
        attributes,
    } = props;
    use_sort_sim_registration(len, on_sort);
    // Claim the subtree's reduced-motion sheet before the provider does, so
    // it lands where the container's content model allows.
    let motion_css = use_reduced_motion_css();
    let strings = use_dnd_strings();
    let mut row_ids = use_hook(|| CopyValue::new(RowIds::default()));
    let rerender = use_hook(dioxus::core::schedule_update);
    let keys: Rc<[RowKey]> = row_keys(len, item_key, &mut row_ids.write()).into();
    // The rows as of the latest render, for callbacks that run between renders.
    let mut rows = use_hook(|| CopyValue::new(Rc::clone(&keys)));
    if *rows.peek() != keys {
        rows.set(Rc::clone(&keys));
    }
    let on_reorder = move |event: ReorderEvent<RowKey>| {
        let Some(sort) = sort_event(&rows.peek(), &event) else {
            return;
        };
        on_sort.call(sort);
        if let Some(mut ids) = row_ids.try_write().while_alive() {
            ids.apply(sort, strategy);
            rerender();
        }
    };

    let (activation, touch, grip) = match handle {
        DragHandleMode::WholeRow(touch) => (None, touch, None),
        DragHandleMode::Grip(glyph) => (
            Some(ActivationPolicy::handle(ActivationConstraint::default())),
            TouchSense::Immediate,
            Some(glyph),
        ),
    };
    let is_table_row = item_tag == ElementTag::Tr;
    let row_style = match (grip, strategy) {
        (None, _) => None,
        (Some(_), _) if is_table_row => None,
        (Some(_), SortStrategy::LinearVertical) => {
            Some("display: flex; align-items: stretch; width: 100%;")
        }
        (Some(_), _) => Some("display: flex; align-items: stretch;"),
    };
    let item_rows = keys.iter().enumerate().map(|(ix, key)| {
        let content = match grip {
            None => render.call(ix),
            Some(glyph) => grip_row(ix, glyph, render, is_table_row),
        };
        rsx! {
            SortableItem::<RowKey> {
                key: "{key.render_key(ix)}",
                id: key.clone(),
                position: ix,
                label: (strings.row)(ix + 1),
                touch,
                as_tag: item_tag,
                class: item_class.clone(),
                style: row_style,
                {content}
            }
        }
    });

    let settle = (overlay.is_some() && !transition.is_zero())
        .then(|| SettleConfig::new(transition).with_easing(SETTLE_EASING));
    let source_preview = source_preview(strategy, overlay.is_some(), gap);
    let overlay = overlay.map(|overlay| {
        rsx! {
            SortableOverlay::<RowKey> {
                match_source: true,
                settle,
                render: move |payload: SortablePayload<RowKey>| {
                    let index = rows.peek().iter().position(|row| *row == payload.item);
                    index.map_or_else(|| rsx! {}, |index| overlay.call(index))
                },
                "data-sort-overlay": true,
                aria_hidden: "true",
                style: OVERLAY_RESET,
            }
        }
    });

    let content_model = as_tag.content_model();
    // The stylesheet, live region and overlay, in a hidden cell for table
    // containers (where only cells may hold them).
    let aux_cell = || {
        rsx! {
            td { style: "padding: 0; border: 0;",
                {motion_css.clone()}
                LiveRegion::<SortablePayload<RowKey>> {}
                {overlay.clone()}
            }
        }
    };
    let inline_aux = (content_model == TagContentModel::Table).then(|| {
        rsx! {
            tfoot { style: HIDDEN_AUX,
                tr { {aux_cell()} }
            }
        }
    });
    let group = rsx! {
        SortableGroup::<RowKey> {
            strategy,
            targeting: SortTargeting::Slot,
            source_preview,
            live_preview: gap == GapPreview::Open,
            transition,
            easing: SLIDE_EASING,
            activation,
            as_tag,
            on_reorder,
            attributes,
            {item_rows}
            {inline_aux}
        }
    };

    // Keep the stylesheet, live region and overlay out of restricted parents
    // (`<tbody>`, `<tr>`, `<ul>`) and out of the container's child selectors.
    let body = match content_model {
        TagContentModel::Table => group,
        TagContentModel::TableRow => rsx! {
            {group}
            tr { style: HIDDEN_AUX, {aux_cell()} }
        },
        TagContentModel::TableBody if as_tag == ElementTag::Tfoot => rsx! {
            {group}
            tbody { style: HIDDEN_AUX,
                tr { {aux_cell()} }
            }
        },
        TagContentModel::TableBody => rsx! {
            {group}
            tfoot { style: HIDDEN_AUX,
                tr { {aux_cell()} }
            }
        },
        TagContentModel::Flow | TagContentModel::List => rsx! {
            {motion_css.clone()}
            {group}
            LiveRegion::<SortablePayload<RowKey>> { as_tag: ElementTag::Span }
            {overlay.clone()}
        },
    };
    rsx! {
        SortableProvider::<RowKey> {
            // Every release resolves to a row or the list itself, so a release
            // outside the slots still lands (committing nothing) and the
            // overlay glides home instead of vanishing.
            release: ReleasePolicy::default().with_recovery_radius(f64::MAX),
            EndDragOfMissingRow { keys }
            {body}
        }
    }
}

/// Ends a drag whose row is gone: a keyed row was removed, or positional rows
/// changed length and can no longer tell their items apart.
#[component]
fn EndDragOfMissingRow(keys: Rc<[RowKey]>) -> Element {
    let dnd = use_sortable_dnd::<RowKey>();
    use_effect(use_reactive!(|keys| {
        let mut dnd = dnd;
        if !dnd.dragging_peek() {
            return;
        }
        let gone = dnd.with_payload_peek(|p| p.is_some_and(|p| !keys.contains(&p.item)));
        if gone {
            dnd.cancel_with_reason(CancelReason::SourceUnmounted);
        }
    }));
    rsx! {}
}

/// A grip row: the `[data-sort-handle]` grip (a focusable button that starts
/// pointer and keyboard drags) beside the row's content.
fn grip_row(
    ix: usize,
    glyph: Option<Callback<usize, Element>>,
    render: Callback<usize, Element>,
    is_table_row: bool,
) -> Element {
    let glyph = glyph.map_or_else(|| rsx! { "⠿" }, |glyph| glyph.call(ix));
    if is_table_row {
        rsx! {
            td {
                SortableHandle {
                    "data-sort-handle": true,
                    style: "{GRIP_STYLE} width: 100%;",
                    {glyph}
                }
            }
            {render.call(ix)}
        }
    } else {
        rsx! {
            SortableHandle { "data-sort-handle": true, style: GRIP_STYLE, {glyph} }
            div { "data-sort-content": true, style: "flex: 1 1 auto; min-width: 0;",
                {render.call(ix)}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sortable_kernel::DropPlacement;
    use crate::sortable_kernel::SortableGroupId;

    fn keyed(keys: &[&str]) -> Vec<RowKey> {
        keys.iter().map(|key| RowKey::Item((*key).into())).collect()
    }

    fn reorder(active: &str, target: DropPlacement<RowKey>) -> ReorderEvent<RowKey> {
        let group = SortableGroupId::new(1);
        ReorderEvent::new(RowKey::Item(active.into()), group, group, target)
    }

    fn item(key: &str) -> RowKey {
        RowKey::Item(key.into())
    }

    #[test]
    fn a_kernel_placement_becomes_the_index_the_row_lands_at() {
        let rows = keyed(&["a", "b", "c", "d"]);
        // Forward: after "c" lands at c's index; before "c" one short of it.
        assert_eq!(
            sort_event(&rows, &reorder("a", DropPlacement::After(item("c")))),
            Some(SortEvent::new(0, 2))
        );
        assert_eq!(
            sort_event(&rows, &reorder("a", DropPlacement::Before(item("c")))),
            Some(SortEvent::new(0, 1))
        );
        // Backward: before "b" lands at b's index; after "b" one past it.
        assert_eq!(
            sort_event(&rows, &reorder("d", DropPlacement::Before(item("b")))),
            Some(SortEvent::new(3, 1))
        );
        assert_eq!(
            sort_event(&rows, &reorder("d", DropPlacement::After(item("b")))),
            Some(SortEvent::new(3, 2))
        );
        // A swap names the other row's index; append the last index.
        assert_eq!(
            sort_event(&rows, &reorder("b", DropPlacement::On(item("d")))),
            Some(SortEvent::new(1, 3))
        );
        assert_eq!(
            sort_event(&rows, &reorder("a", DropPlacement::Append)),
            Some(SortEvent::new(0, 3))
        );
    }

    #[test]
    fn a_reorder_that_moves_nothing_or_names_a_missing_row_is_dropped() {
        let rows = keyed(&["a", "b", "c"]);
        assert_eq!(
            sort_event(&rows, &reorder("a", DropPlacement::Before(item("b")))),
            None,
            "before its next neighbour is where it already is"
        );
        assert_eq!(
            sort_event(&rows, &reorder("gone", DropPlacement::After(item("b")))),
            None
        );
        assert_eq!(
            sort_event(&rows, &reorder("a", DropPlacement::After(item("gone")))),
            None
        );
    }

    #[test]
    fn rows_without_item_key_follow_reported_moves_until_the_count_changes() {
        let mut ids = RowIds::default();
        let before = ids.sync(3).to_vec();
        ids.apply(SortEvent::new(0, 2), SortStrategy::LinearVertical);
        assert_eq!(ids.sync(3), [before[1], before[2], before[0]]);
        ids.apply(SortEvent::new(0, 2), SortStrategy::GridSwap);
        assert_eq!(ids.sync(3), [before[0], before[2], before[1]]);
        let after = ids.sync(2).to_vec();
        assert!(after.iter().all(|id| !before.contains(id)));
    }
}
