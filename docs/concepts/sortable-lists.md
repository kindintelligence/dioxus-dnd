# Sortable lists and grids

`SortableList` reorders rows and `SortableGrid` reorders multi-column tiles. You supply a length
and a row renderer; a drop reports `SortEvent { from, to }`. The component owns the gesture, and
you own the data.

API reference: [api/sortable-lists.md](../api/sortable-lists.md).
Live demos: [Playlist](https://kindintelligence.github.io/dioxus-dnd/playlist),
[Photo album](https://kindintelligence.github.io/dioxus-dnd/photo-album),
[Podcast queue](https://kindintelligence.github.io/dioxus-dnd/podcast-queue), and
[Browser tabs](https://kindintelligence.github.io/dioxus-dnd/browser-tabs).

## The mental model

- **Three core props:** `len` (item count), `render` (draw index `ix`), and `on_sort` (commits
  `SortEvent { from, to }`). Pair `on_sort` with `apply_sort` (insert/shift) or `apply_swap`
  (exchange two items).
- **Self-contained:** Neither component needs a `DndProvider`. They reorder within one container
  only; for cross-container moves, see [Boards](boards.md).
- **Unified pointer gesture:** Mouse, touch, and pen use the same 8px threshold gesture machine as
  `Draggable`, with no native drag image.

## Worked example

```rust,ignore
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[component]
fn Playlist() -> Element {
    let mut items = use_signal(|| vec!["alpha".to_string(), "beta".into(), "gamma".into()]);
    rsx! {
        SortableList {
            len: items.read().len(),
            render: move |ix: usize| rsx! { "{items.read()[ix]}" },
            on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
            class: "[&>*]:rounded [&>*]:border [&>*]:p-2
                    [&>[data-dragging]]:opacity-40 [&>[data-drop-target]]:border-blue-500",
        }
    }
}
```

## Preview, overlay, grids, and input

- **Live preview:** Rows shift with `transform: translate` (no reparenting) using measured slot
  pitch and midpoint hysteresis (`transition` defaults to `200ms`; honors
  `prefers-reduced-motion`). Set `live_preview: false` for highlight-only `data-drop-target`.
- **Floating ghost:** Pass `overlay: move |ix| rsx! { ... }` to float a custom ghost pinned to the
  pointer while the in-flow row turns invisible and opens the landing gap.
- **Grids:** `SortableGrid` adds `cols` and `mode` (`ReorderMode::Insert` or `Swap`, exposed as
  `data-mode`), plus `item_class` for tile wrappers. Forwarded `style` merges after `display: grid`
  for custom `grid-template-columns`; `cell_of` and `index_of` map flat indices to
  `GridCell { row, col }`.
- **Touch and scrolling:** Lists default to `handle: DragHandleMode::WholeRow(TouchSense::Auto)`
  (vertical swipe scrolls, hold or sideways pull drags). Use
  `DragHandleMode::WholeRow(TouchSense::Immediate)` for non-scrolling lists, or
  `DragHandleMode::grip()` / `DragHandleMode::grip_with(cb)` to confine drags to a
  `[data-sort-handle]` grip. Grids use `touch-action: none`. Wrap scrolling lists in `AutoScroll`
  (or call `use_rect_refresh()` after custom layout shifts).
- **Accessible fallback:** Index-based `SortableList` and `SortableGrid` have no built-in keyboard
  drag; render `ReorderButtons` inside `render` to emit the same `SortEvent` from real buttons (for
  built-in keyboard DnD, use `SortableCollection` or `SortableGroup` inside `SortableProvider`).

## Gotchas

- **Preview assumes uniform row heights.** Mixed heights preview approximately, though drop
  hit-testing uses each row's exact measured rect.
- **Match `on_sort` to `mode`.** `SortableGrid::mode` drives 2D `live_preview` (`Insert` reflow vs
  `Swap` two-tile exchange) and `data-mode`, while your `on_sort` handler still pairs
  `ReorderMode::Insert` with `apply_sort` and `ReorderMode::Swap` with `apply_swap`.
- **Releasing outside cancels.** Dropping outside the list or grid fires no `on_sort`.
- **`DragHandleMode::Grip` changes DOM structure.** Each row becomes a flex row containing
  `[data-sort-handle]` and a `[data-sort-content]` wrapper around your content.
- **Single container only.** Use [Boards](boards.md) when items move between containers.

## Related

- [Drag and drop](drag-and-drop.md): provider-based drags with typed payloads.
- [Boards](boards.md): cross-column reordering.
- [Touch and input](touch-and-input.md): full `TouchSense` behavior.
- [Auto-scroll](autoscroll.md): scrolling sortables mid-drag.
- [Styling](styling.md): wrapper selectors and `data-*` attributes.
- [Accessibility](accessibility.md): `ReorderButtons` and screen-reader announcements.
