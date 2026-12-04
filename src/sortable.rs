#![doc = include_str!("../docs/api/sortable-lists.md")]

use crate::core::access::TryAccess;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dioxus::prelude::*;

use crate::core::{ElementTag, Point, Rect, TouchSense};
use crate::indexed::{use_indexed_sortable, GapPreview, IndexedSortableProps};
use crate::sortable_kernel::slots::linear_target;

pub use crate::core::Axis;
pub use crate::sortable_kernel::{
    apply_group_reorder, apply_group_reorder_by, apply_multi_group_reorder,
    apply_multi_group_reorder_by, apply_multi_reorder, apply_multi_reorder_by, apply_reorder,
    apply_reorder_by, project_layout, try_use_sortable_dnd, use_sortable_dnd, DropPlacement,
    ItemTransform, Placement, ReorderEvent, ReorderOutcome, SortStrategy, SortableCollection,
    SortableGroup, SortableGroupId, SortableHandle, SortableItem, SortableKey, SortableLiveRegion,
    SortableOverlay, SortablePayload, SortableProvider,
};

static NEXT_SORT_SIM_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SortSimId(u64);

impl SortSimId {
    fn next() -> Self {
        Self(NEXT_SORT_SIM_ID.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SortSimTarget {
    pub(crate) len: usize,
    pub(crate) on_sort: Callback<SortEvent>,
}

#[derive(Clone, Copy)]
pub(crate) struct SortSimEntry {
    pub(crate) id: SortSimId,
    pub(crate) len: CopyValue<usize>,
    pub(crate) on_sort: Callback<SortEvent>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct SortSimRegistry {
    entries: CopyValue<Vec<SortSimEntry>>,
}

impl SortSimRegistry {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            entries: CopyValue::new(Vec::new()),
        }
    }

    pub(crate) fn register(
        &mut self,
        len: CopyValue<usize>,
        on_sort: Callback<SortEvent>,
    ) -> SortSimId {
        let id = SortSimId::next();
        if let Some(mut entries) = self.entries.try_write().while_alive() {
            entries.push(SortSimEntry { id, len, on_sort });
        }
        id
    }

    pub(crate) fn unregister(&mut self, id: SortSimId) {
        if let Some(mut entries) = self.entries.try_write().while_alive() {
            entries.retain(|entry| entry.id != id);
        }
    }

    #[must_use]
    pub(crate) fn latest_target(&self) -> Option<SortSimTarget> {
        let entries = self.entries.try_read().while_alive()?;
        entries.iter().rev().find_map(|entry| {
            let len = entry.len.try_read().while_alive().map(|len| *len)?;
            Some(SortSimTarget {
                len,
                on_sort: entry.on_sort,
            })
        })
    }

    #[must_use]
    pub(crate) fn targets(&self) -> Vec<SortSimTarget> {
        let Some(entries) = self.entries.try_read().while_alive() else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|entry| {
                let len = entry.len.try_read().while_alive().map(|len| *len)?;
                Some(SortSimTarget {
                    len,
                    on_sort: entry.on_sort,
                })
            })
            .collect()
    }
}

/// Register a [`SortableList`] or [`crate::grid::SortableGrid`] with an enclosing
/// [`SortSimRegistry`] when mounted under a headless sort test probe (no-op otherwise).
pub(crate) fn use_sort_sim_registration(len: usize, on_sort: EventHandler<SortEvent>) {
    let sort_cb = use_callback(move |ev: SortEvent| on_sort.call(ev));
    let sort_sim = use_hook(move || {
        try_consume_context::<SortSimRegistry>().map(|mut reg| {
            let len_cell = CopyValue::new(len);
            let id = reg.register(len_cell, sort_cb);
            (reg, id, len_cell)
        })
    });
    if let Some((_, _, mut len_cell)) = sort_sim {
        len_cell.set(len);
    }
    use_drop(move || {
        if let Some((mut reg, id, _)) = sort_sim {
            reg.unregister(id);
        }
    });
}

/// Move the item at `from` to index `to`. Construct via [`SortEvent::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SortEvent {
    pub from: usize,
    pub to: usize,
}

impl SortEvent {
    /// "Move the item at `from` so it ends up at index `to`."
    #[must_use]
    pub const fn new(from: usize, to: usize) -> Self {
        Self { from, to }
    }
}

/// What a completed reorder gesture means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReorderMode {
    /// Remove the item and insert it at the target index (list reorder).
    #[default]
    Insert,
    /// Exchange the two items' positions (grid/tile swap).
    Swap,
}

impl ReorderMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Insert => "insert",
            Self::Swap => "swap",
        }
    }
}

impl AsRef<str> for ReorderMode {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for ReorderMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How [`SortableList`] rows initiate pointer drags.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub enum DragHandleMode {
    /// The entire row is draggable under the given [`TouchSense`] policy.
    WholeRow(TouchSense),
    /// Only a dedicated `[data-sort-handle]` grip (a focusable button with
    /// `touch-action: none`) initiates pointer and keyboard drags, on first
    /// movement; the rest of the row stays free to scroll and select.
    Grip(Option<Callback<usize, Element>>),
}

impl Default for DragHandleMode {
    fn default() -> Self {
        Self::WholeRow(TouchSense::default())
    }
}

impl DragHandleMode {
    /// Grip-only mode with the default braille-dots glyph.
    #[must_use]
    pub const fn grip() -> Self {
        Self::Grip(None)
    }

    /// Grip-only mode with custom grip content keyed by row index.
    #[must_use]
    pub const fn grip_with(handle: Callback<usize, Element>) -> Self {
        Self::Grip(Some(handle))
    }

    #[must_use]
    pub const fn is_grip(&self) -> bool {
        matches!(self, Self::Grip(_))
    }
}

/// Apply a [`SortEvent`] as a swap: the two items exchange positions.
pub fn apply_swap<T>(list: &mut [T], ev: SortEvent) {
    if ev.from != ev.to && ev.from < list.len() && ev.to < list.len() {
        list.swap(ev.from, ev.to);
    }
}

/// Live-preview offset (CSS px along the list axis) for row `ix` while row
/// `from` is dragged over `over`.
///
/// Shifts intermediate rows by `step` and translates the source row to the
/// target slot so they do not overlap. Assumes uniform row pitch `step`.
#[must_use]
pub fn displacement(ix: usize, from: usize, over: usize, step: f64) -> f64 {
    if ix == from {
        (over as f64 - from as f64) * step
    } else if from < over && ix > from && ix <= over {
        -step
    } else if over < from && ix >= over && ix < from {
        step
    } else {
        0.0
    }
}

#[must_use]
pub(crate) fn checked_sort_event(
    from: Option<usize>,
    to: Option<usize>,
    len: usize,
) -> Option<SortEvent> {
    let (Some(from), Some(to)) = (from, to) else {
        return None;
    };
    (from != to && from < len && to < len).then_some(SortEvent::new(from, to))
}

/// Resolve the drop target row for a pointer at `at` against pre-displacement
/// `rects`. Adopts a row once `at` crosses its midpoint in the travel direction,
/// clears on the source row `from`, and keeps `current` outside all rects.
/// This is the rule [`SortableList`] uses to pick the row whose slot a drop
/// takes.
#[must_use]
pub fn pointer_target(
    rects: &HashMap<usize, Rect>,
    from: usize,
    current: Option<usize>,
    at: Point,
    axis: Axis,
) -> Option<usize> {
    let Some((&ix, &rect)) = rects
        .iter()
        .filter(|(_, r)| r.contains(at))
        .min_by_key(|(&ix, _)| ix)
    else {
        return current;
    };
    linear_target(ix, rect, from, current, at, axis)
}

/// Apply a [`SortEvent`] to a slice in place.
pub fn apply_sort<T>(list: &mut [T], ev: SortEvent) {
    if ev.from == ev.to || ev.from >= list.len() || ev.to >= list.len() {
        return;
    }
    if ev.from < ev.to {
        list[ev.from..=ev.to].rotate_left(1);
    } else {
        list[ev.to..=ev.from].rotate_right(1);
    }
}

/// Headless drag-to-reorder list keyed by index, emitting [`SortEvent`] on drop.
///
/// A thin layer over the stable-ID kernel: it mounts its own
/// [`SortableProvider`], so rows drag by pointer, touch and keyboard
/// (`Space`/`Enter` pick up and drop, arrows choose the row, `Escape`
/// cancels) and a built-in live region voices each step. Sets
/// `data-dragging="true"` on the active row and `data-drop-target="true"` on
/// the row whose slot the drop takes (both absent while idle). With
/// `overlay` set, the source row is hidden in place while `overlay(index)`
/// floats at the pointer and glides into the landing slot on drop.
#[component]
pub fn SortableList(
    /// Number of items.
    len: usize,
    /// Renders the item at the given index.
    render: Callback<usize, Element>,
    /// Fired when the user drops an item at a new position.
    on_sort: EventHandler<SortEvent>,
    /// List direction: which axis rows are laid out (and shifted) along.
    #[props(default)]
    axis: Axis,
    /// Open a live gap where the drop would land, by translating the rows
    /// in between. Set `false` for the plain highlight-only behavior.
    #[props(default = true)]
    live_preview: bool,
    /// Duration of the row-slide and settle transitions (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
    /// Floating ghost rendered at the pointer while dragging, hiding the source
    /// row in place. When omitted, the row itself slides.
    #[props(default)]
    overlay: Option<Callback<usize, Element>>,
    /// How rows initiate drags: whole row with a [`TouchSense`] policy
    /// (default), or a dedicated `[data-sort-handle]` grip.
    #[props(default)]
    handle: DragHandleMode,
    /// Stable render identity for each item. Supply this whenever rows own
    /// hook state or focus and the backing collection can reorder. It also
    /// lets a drag follow its item when rows are added or removed mid-drag;
    /// without it, such a change ends the drag.
    #[props(default)]
    item_key: Option<Callback<usize, String>>,
    /// Semantic HTML tag for the list container (defaults to [`ElementTag::Div`],
    /// e.g. [`ElementTag::Ul`], [`ElementTag::Ol`], or [`ElementTag::Tbody`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Semantic HTML tag for each rendered item wrapper (defaults to
    /// [`ElementTag::Div`], e.g. [`ElementTag::Li`] or [`ElementTag::Tr`]).
    #[props(default)]
    item_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    use_indexed_sortable(IndexedSortableProps {
        len,
        render,
        on_sort,
        strategy: SortStrategy::linear(axis),
        gap: GapPreview::from_live_preview(live_preview),
        transition,
        overlay,
        handle,
        item_key,
        as_tag,
        item_tag,
        item_class: None,
        attributes,
    })
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::test::harness::TestDom;

    /// The opening tag (`<tag ...>`) of the first `tag` element in `html`.
    fn opening_tag<'a>(html: &'a str, tag: &str) -> &'a str {
        let start = html
            .find(&format!("<{tag} "))
            .or_else(|| html.find(&format!("<{tag}>")))
            .unwrap_or_else(|| panic!("<{tag}> rendered: {html}"));
        let end = start + html[start..].find('>').expect("tag closes");
        &html[start..=end]
    }

    #[test]
    fn sort_moves_forward_and_back() {
        let mut v = vec!["a", "b", "c", "d"];
        apply_sort(&mut v, SortEvent::new(0, 2));
        assert_eq!(v, vec!["b", "c", "a", "d"]);
        apply_sort(&mut v, SortEvent::new(3, 0));
        assert_eq!(v, vec!["d", "b", "c", "a"]);

        let mut arr = [1, 2, 3];
        apply_sort(&mut arr, SortEvent::new(0, 2));
        assert_eq!(arr, [2, 3, 1]);
    }

    #[test]
    fn sort_ignores_out_of_bounds_and_noops() {
        let mut v = vec![1, 2, 3];
        apply_sort(&mut v, SortEvent::new(1, 1));
        apply_sort(&mut v, SortEvent::new(9, 0));
        apply_sort(&mut v, SortEvent::new(0, 9));
        assert_eq!(v, vec![1, 2, 3]);
    }

    #[test]
    fn checked_sort_event_guards_against_shrunk_list_and_noops() {
        assert_eq!(
            checked_sort_event(Some(0), Some(2), 3),
            Some(SortEvent::new(0, 2))
        );
        assert_eq!(checked_sort_event(Some(1), Some(1), 3), None);
        assert_eq!(checked_sort_event(Some(3), Some(0), 3), None);
        assert_eq!(checked_sort_event(Some(0), Some(3), 3), None);
        assert_eq!(checked_sort_event(None, Some(1), 3), None);
        assert_eq!(checked_sort_event(Some(0), None, 3), None);
    }

    #[test]
    fn sortable_list_renders_reduced_motion_outside_container_and_idle_transition_none() {
        fn app() -> Element {
            rsx! {
                SortableList {
                    len: 2,
                    axis: Axis::Horizontal,
                    handle: DragHandleMode::grip(),
                    class: "my-list",
                    render: move |ix: usize| rsx! { span { "row-{ix}" } },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        let style_pos = html
            .find("<style")
            .expect("reduced-motion stylesheet rendered");
        let list_pos = html
            .find(r#"class="my-list""#)
            .expect("list container rendered");
        assert!(
            style_pos < list_pos,
            "reduced-motion <style> must render outside the list container: {html}"
        );
        assert!(
            !html.contains("transition: transform"),
            "idle rows must not animate: {html}"
        );
        assert!(
            !html.contains("width: 100%;"),
            "horizontal grip rows must not emit width: 100%: {html}"
        );
    }

    #[test]
    fn sortable_list_renders_ul_and_li_semantic_tags() {
        fn app() -> Element {
            rsx! {
                SortableList {
                    len: 2,
                    as_tag: ElementTag::Ul,
                    item_tag: ElementTag::Li,
                    class: "semantic-list",
                    render: move |ix: usize| rsx! { "item-{ix}" },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            opening_tag(&html, "ul").contains(r#"class="semantic-list""#),
            "root container must render <ul> with forwarded attrs: {html}"
        );
        assert_eq!(
            html.matches("<li ").count(),
            2,
            "each item must render <li>: {html}"
        );
        assert!(
            html.contains("item-0</li>") && html.contains("item-1</li>"),
            "items must render inside <li> elements: {html}"
        );
        assert!(html.contains("</ul>"), "closing </ul> tag missing: {html}");
        assert!(
            !html.contains("<div"),
            "no <div> wrapper should render for Ul/Li at rest: {html}"
        );
    }

    #[test]
    fn sortable_list_renders_tbody_and_tr_cleanly_without_inner_divs() {
        fn app() -> Element {
            rsx! {
                table {
                    SortableList {
                        len: 2,
                        as_tag: ElementTag::Tbody,
                        item_tag: ElementTag::Tr,
                        class: "rows",
                        render: move |ix: usize| rsx! {
                            td { "cell-{ix}" }
                        },
                        on_sort: move |_| {},
                    }
                }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        let style_pos = html.find("<style").expect("<style> rendered");
        let tbody_pos = html.find("<tbody").expect("<tbody> rendered");
        assert!(
            opening_tag(&html, "tbody").contains(r#"class="rows""#),
            "<tbody> carries the forwarded class: {html}"
        );
        let tbody_end = html.find("</tbody>").expect("</tbody> rendered");
        assert!(
            style_pos > tbody_end
                && html[tbody_end..style_pos].contains("<tfoot")
                && html[tbody_end..style_pos].contains("<td"),
            "<style> must render outside <tbody> inside a hidden <tfoot><tr><td> cell: {html}"
        );
        let inner = &html[tbody_pos..tbody_end];
        assert_eq!(
            inner.matches("<tr ").count(),
            2,
            "<tbody> must contain 2 <tr> items: {inner}"
        );
        assert!(
            !inner.contains("<div") && !inner.contains("<style"),
            "<tbody> must not contain <div> or <style> children: {inner}"
        );
        assert!(
            inner.contains("<td>cell-0</td>") && inner.contains("<td>cell-1</td>"),
            "<tr> must directly wrap <td> cells: {inner}"
        );

        fn grip_table_app() -> Element {
            rsx! {
                table {
                    SortableList {
                        len: 2,
                        as_tag: ElementTag::Tbody,
                        item_tag: ElementTag::Tr,
                        handle: DragHandleMode::grip(),
                        render: move |ix: usize| rsx! {
                            td { "grip-cell-{ix}" }
                        },
                        on_sort: move |_| {},
                    }
                }
            }
        }
        let mut grip_dom = TestDom::new(grip_table_app);
        grip_dom.rebuild_in_place();
        let grip_html = dioxus_ssr::render(grip_dom.vdom());
        let grip_tbody_start = grip_html.find("<tbody").expect("<tbody> rendered");
        let grip_tbody_end = grip_html.find("</tbody>").expect("</tbody> rendered");
        let grip_inner = &grip_html[grip_tbody_start..grip_tbody_end];
        assert!(
            !grip_inner.contains("<div") && !grip_inner.contains("<span"),
            "grip-mode <tr> must use <td> handle rather than <div>/<span>: {grip_inner}"
        );
        assert_eq!(
            grip_inner.matches("data-sort-handle=true").count(),
            2,
            "each grip-mode <tr> must render a <td data-sort-handle>: {grip_inner}"
        );
        assert!(
            !grip_inner.contains("display: flex;"),
            "grip-mode <tr> must preserve native table-row display: {grip_inner}"
        );
    }

    #[test]
    fn sortable_list_registers_updates_invokes_and_unregisters_in_sort_sim_registry() {
        use std::cell::{Cell, RefCell};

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
                    SortableList {
                        len: props.len.get(),
                        render: move |ix: usize| rsx! { "item-{ix}" },
                        on_sort: move |ev| events.borrow_mut().push(ev),
                    }
                }
            }
        }

        let registry_slot = Rc::new(Cell::new(None));
        let mounted = Rc::new(Cell::new(true));
        let len = Rc::new(Cell::new(3));
        let events = Rc::new(RefCell::new(Vec::new()));

        let mut dom = TestDom::new_with_props(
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
            let target = reg.latest_target().expect("SortableList registered");
            assert_eq!(target.len, 3);
            target.on_sort.call(SortEvent::new(0, 2));
        });
        assert_eq!(*events.borrow(), vec![SortEvent::new(0, 2)]);

        // Updating `len` updates the registered CopyValue synchronously on re-render.
        len.set(5);
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        dom.in_runtime(|| {
            let target = reg.latest_target().expect("SortableList still registered");
            assert_eq!(target.len, 5);
            target.on_sort.call(SortEvent::new(4, 1));
        });
        assert_eq!(
            *events.borrow(),
            vec![SortEvent::new(0, 2), SortEvent::new(4, 1)]
        );

        // Unmounting SortableList unregisters it from SortSimRegistry.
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
    fn sortable_list_semantic_tags_preserve_keyed_item_state_across_reorder() {
        use std::cell::{Cell, RefCell};

        #[derive(Clone, Props)]
        struct KeyedProps {
            order: Rc<RefCell<Vec<&'static str>>>,
            next_token: Rc<Cell<usize>>,
        }
        impl PartialEq for KeyedProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.order, &other.order)
            }
        }

        #[component]
        fn TokenRow(label: &'static str, next_token: Rc<Cell<usize>>) -> Element {
            let token = use_hook(|| {
                let id = next_token.get();
                next_token.set(id + 1);
                id
            });
            rsx! { "{label}:{token}" }
        }

        fn app(props: KeyedProps) -> Element {
            let items = props.order.borrow().clone();
            let key_items = items.clone();
            let next_token = props.next_token.clone();
            rsx! {
                SortableList {
                    len: items.len(),
                    as_tag: ElementTag::Ul,
                    item_tag: ElementTag::Li,
                    item_key: move |ix: usize| key_items[ix].to_string(),
                    render: move |ix: usize| {
                        let label = items[ix];
                        let next_token = next_token.clone();
                        rsx! { TokenRow { label, next_token } }
                    },
                    on_sort: move |_| {},
                }
            }
        }

        let order = Rc::new(RefCell::new(vec!["alpha", "beta"]));
        let next_token = Rc::new(Cell::new(1));
        let mut dom = TestDom::new_with_props(
            app,
            KeyedProps {
                order: order.clone(),
                next_token: next_token.clone(),
            },
        );
        dom.rebuild_in_place();
        let initial = dioxus_ssr::render(dom.vdom());
        assert!(initial.contains("alpha:1</li>"), "initial: {initial}");
        assert!(initial.contains("beta:2</li>"), "initial: {initial}");

        *order.borrow_mut() = vec!["beta", "alpha"];
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        let reordered = dioxus_ssr::render(dom.vdom());
        assert!(
            reordered.contains("beta:2</li>") && reordered.contains("alpha:1</li>"),
            "keyed <li> items must preserve hook state across reorder: {reordered}"
        );
        assert!(
            reordered.find("beta:2").unwrap() < reordered.find("alpha:1").unwrap(),
            "reordered order must place beta before alpha: {reordered}"
        );
        assert_eq!(
            next_token.get(),
            3,
            "reordered keyed items must not remount"
        );
    }
}

#[cfg(test)]
mod pointer_target_tests {
    use super::*;

    fn rows() -> HashMap<usize, Rect> {
        (0..3)
            .map(|i| (i, Rect::new(0.0, i as f64 * 40.0, 200.0, 40.0)))
            .collect()
    }

    #[test]
    fn adopts_a_row_only_past_its_midpoint() {
        let r = rows();
        let t = pointer_target(&r, 0, None, Point::new(50.0, 45.0), Axis::Vertical);
        assert_eq!(t, None);
        let t = pointer_target(&r, 0, None, Point::new(50.0, 65.0), Axis::Vertical);
        assert_eq!(t, Some(1));
        let t = pointer_target(&r, 2, None, Point::new(50.0, 75.0), Axis::Vertical);
        assert_eq!(t, None);
        let t = pointer_target(&r, 2, None, Point::new(50.0, 55.0), Axis::Vertical);
        assert_eq!(t, Some(1));
    }

    #[test]
    fn reversal_back_toward_source_requires_crossing_midpoint_in_return_direction() {
        let r = rows();
        // Dragging row 0 downward to row 2, then reversing upward into row 1 (y = 40..80):
        // y = 75 is still below row 1's midpoint (60), so target stays 2 until crossing upward.
        assert_eq!(
            pointer_target(&r, 0, Some(2), Point::new(50.0, 75.0), Axis::Vertical),
            Some(2)
        );
        assert_eq!(
            pointer_target(&r, 0, Some(2), Point::new(50.0, 55.0), Axis::Vertical),
            Some(1)
        );
        // Symmetric reversal: dragging row 2 upward to row 0, then reversing downward into row 1.
        assert_eq!(
            pointer_target(&r, 2, Some(0), Point::new(50.0, 45.0), Axis::Vertical),
            Some(0)
        );
        assert_eq!(
            pointer_target(&r, 2, Some(0), Point::new(50.0, 65.0), Axis::Vertical),
            Some(1)
        );
    }

    #[test]
    fn clears_target_on_source_row_and_keeps_current_outside_all_rects() {
        let r = rows();
        let t = pointer_target(&r, 0, Some(2), Point::new(50.0, 10.0), Axis::Vertical);
        assert_eq!(t, None);
        let t = pointer_target(&r, 0, Some(2), Point::new(500.0, 500.0), Axis::Vertical);
        assert_eq!(t, Some(2));
    }

    #[test]
    fn horizontal_axis_uses_x() {
        let r: HashMap<usize, Rect> = (0..3)
            .map(|i| (i, Rect::new(i as f64 * 60.0, 0.0, 60.0, 40.0)))
            .collect();
        let t = pointer_target(&r, 0, None, Point::new(100.0, 20.0), Axis::Horizontal);
        assert_eq!(t, Some(1));
    }
}

#[cfg(test)]
mod swap_tests {
    use super::*;

    #[test]
    fn swap_exchanges_and_guards_bounds() {
        let mut v = vec![1, 2, 3, 4];
        apply_swap(&mut v, SortEvent::new(0, 3));
        assert_eq!(v, vec![4, 2, 3, 1]);
        apply_swap(&mut v, SortEvent::new(9, 0));
        assert_eq!(v, vec![4, 2, 3, 1]);
    }
}

#[cfg(test)]
mod displacement_tests {
    use super::*;

    #[test]
    fn displacement_moves_source_to_target_and_neighbors_aside() {
        let d: Vec<f64> = (0..5).map(|ix| displacement(ix, 1, 3, 40.0)).collect();
        assert_eq!(d, vec![0.0, 80.0, -40.0, -40.0, 0.0]);
        let d: Vec<f64> = (0..5).map(|ix| displacement(ix, 3, 1, 40.0)).collect();
        assert_eq!(d, vec![0.0, 40.0, 40.0, -80.0, 0.0]);
        assert!((0..5).all(|ix| displacement(ix, 2, 2, 40.0) == 0.0));
        let sum: f64 = (0..5).map(|ix| displacement(ix, 1, 3, 40.0)).sum();
        assert_eq!(sum, 0.0);
    }
}
