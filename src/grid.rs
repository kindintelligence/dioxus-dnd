//! 2D tile reorder: [`SortableGrid`] displays a flat `Vec` in `cols` columns
//! and emits [`SortEvent`]s applied with [`crate::sortable::apply_sort`]
//! (insert-and-reflow) or [`crate::sortable::apply_swap`] (swap). Like
//! [`crate::sortable::SortableList`], it is a thin layer over the stable-ID
//! sortable kernel; see [`crate::sortable`] for full sortable documentation.

use std::time::Duration;

use dioxus::prelude::*;

use crate::core::components::{merge_style_user_last, protect_attributes};
use crate::core::{ElementTag, TouchSense};
use crate::indexed::{use_indexed_sortable, GapPreview, IndexedSortableProps};
use crate::sortable::{DragHandleMode, ReorderMode, SortEvent, SortStrategy};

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

/// A grid of tiles reordered (or swapped) by dragging.
///
/// Renders a `display: grid` container with `cols` equal columns; caller `style`
/// is merged last so custom track declarations override the default. A drop
/// takes the cell under the pointer: [`ReorderMode::Insert`] reflows the tiles
/// in between, [`ReorderMode::Swap`] exchanges the two (exposed as
/// `data-mode`). Tiles drag by pointer, touch (on contact) and keyboard, with
/// a built-in live region. Tiles carry `data-dragging="true"` or
/// `data-drop-target="true"` only while active (absent otherwise); pass
/// `item_class` to style tile wrappers. Geometry is measured when a drag
/// picks up and re-measured when the page or an `AutoScroll` container
/// scrolls mid-drag.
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
    /// Classes for each tile's wrapper - the element that carries
    /// `data-dragging` / `data-drop-target`.
    #[props(default)]
    item_class: Option<String>,
    /// Stable render identity for each tile. Supply this whenever tiles own
    /// hook state or focus and the backing collection can reorder. It also
    /// lets a drag follow its tile when tiles are added or removed mid-drag;
    /// without it, such a change ends the drag.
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
    let mut attributes = attributes;
    protect_attributes(&mut attributes, &["data-mode"]);
    let cols = cols.max(1);
    let style = merge_style_user_last(
        &mut attributes,
        &format!("display: grid; grid-template-columns: repeat({cols}, minmax(0, 1fr));"),
    );
    attributes.push(Attribute::new("style", style, None, false));
    // Exposed for styling; the mode itself does not change emitted `SortEvent`s.
    attributes.push(Attribute::new("data-mode", mode.as_str(), None, false));
    use_indexed_sortable(IndexedSortableProps {
        len,
        render,
        on_sort,
        strategy: match mode {
            ReorderMode::Insert => SortStrategy::GridInsert,
            ReorderMode::Swap => SortStrategy::GridSwap,
        },
        gap: GapPreview::from_live_preview(live_preview),
        transition,
        overlay: None,
        // Tiles start dragging on contact, as touch has no scroll to keep.
        handle: DragHandleMode::WholeRow(TouchSense::Immediate),
        item_key,
        as_tag,
        item_tag,
        item_class,
        attributes,
    })
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::test::harness::TestDom;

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
    fn sortable_grid_renders_tiles_and_default_insert_mode() {
        fn app() -> Element {
            rsx! {
                SortableGrid {
                    len: 3,
                    cols: 2,
                    render: move |ix: usize| rsx! { "tile-{ix}" },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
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
                    render: move |ix: usize| rsx! { "tile-{ix}" },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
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
                    render: move |ix: usize| rsx! { "tile-{ix}" },
                    on_sort: move |_| {},
                }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        let ul_start = html.find("<ul ").expect("<ul> rendered");
        let ul = &html[ul_start..ul_start + html[ul_start..].find('>').expect("tag closes")];
        assert!(
            ul.contains("display: grid; grid-template-columns: repeat(2, minmax(0, 1fr));")
                && ul.contains(r#"data-mode="insert""#)
                && ul.contains(r#"class="tile-grid""#),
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
                        render: move |ix: usize| rsx! { "tile-{ix}" },
                        on_sort: move |ev| events.borrow_mut().push(ev),
                    }
                }
            }
        }

        let registry_slot = Rc::new(Cell::new(None));
        let mounted = Rc::new(Cell::new(true));
        let len = Rc::new(Cell::new(4));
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
                    render: move |ix: usize| rsx! { "row-{ix}" },
                    on_sort: move |ev| list_events.borrow_mut().push(ev),
                }
                if props.show_grid.get() {
                    SortableGrid {
                        len: 4,
                        cols: 2,
                        render: move |ix: usize| rsx! { "tile-{ix}" },
                        on_sort: move |ev| grid_events.borrow_mut().push(ev),
                    }
                }
            }
        }

        let registry_slot = Rc::new(Cell::new(None));
        let show_grid = Rc::new(Cell::new(true));
        let list_events = Rc::new(RefCell::new(Vec::new()));
        let grid_events = Rc::new(RefCell::new(Vec::new()));

        let mut dom = TestDom::new_with_props(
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
                        render: move |ix: usize| rsx! { td { "cell-{ix}" } },
                        on_sort: move |_| {},
                    }
                }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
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
