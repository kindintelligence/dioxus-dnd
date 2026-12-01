# Sortable API reference

Stable-ID sortable kernel (`SortableProvider`, `SortableGroup`, `SortableCollection`,
`SortableItem`, `ReorderEvent<K>`, `project_layout`) plus index-based compatibility components
(`SortableList`, `SortableGrid`).

Concept guide: [docs/concepts/sortable-lists.md](../concepts/sortable-lists.md). `SortableGrid`,
`GridCell`, `cell_of`, and `index_of` live in `dioxus_dnd::grid`; everything here is in the prelude
except `dioxus_dnd::sortable::pointer_target`.

## Stable-ID sortable kernel

Wrap one or more groups in `SortableProvider<K>` (`K` = unique item identity; `Eq + Hash` for
`SortableCollection`, `PartialEq` for direct `SortableGroup`/`SortableItem`; accepts optional
`dir: Direction` and `release: ReleasePolicy<SortablePayload<K>>`, forwarded to `DndProvider`).
Each item composes core `Draggable<SortablePayload<K>>` and `DropZone<SortablePayload<K>>`,
inheriting keyboard dragging, collision/release policy, monitors, effect negotiation, handles,
multi-window worlds, and cross-group delivery.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct CardId(u32);

#[component]
fn SortableBoard() -> Element {
    let mut items = use_signal(|| vec![CardId(10), CardId(20), CardId(30)]);
    rsx! {
        SortableProvider::<CardId> {
            SortableCollection::<CardId> {
                id: SortableGroupId::new(1),
                items: items(),
                item_key: move |id: CardId| id.0.to_string(),
                strategy: SortStrategy::LinearVertical,
                activation: ActivationPolicy::handle(ActivationConstraint::Distance(6.0)),
                render: move |id: CardId| rsx! {
                    SortableHandle { label: "Move card", "Move" }
                    span { "Card {id.0}" }
                },
                on_reorder: move |ev: ReorderEvent<CardId>| {
                    apply_reorder(&mut items.write(), &ev);
                },
            }
        }
    }
}
```

`SortableCollection` props:

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `items` | `Vec<K>` | required | Stable item ids in visual order. |
| `item_key` | `Callback<K, String>` | required | Unique Dioxus render key; panics on duplicate ids or keys. |
| `render` | `Callback<K, Element>` | required | Renders one item by id. |
| `on_reorder` | `EventHandler<ReorderEvent<K>>` | required | Reports reorder/cross-group intent. |
| `id` | `Option<SortableGroupId>` | auto (`>= 2^32`) | Group identity; explicit `SortableGroupId::new(u32)` stays `< 2^32` (`try_new(u64)`, `get() -> u64`). |
| `label` | `Option<String>` | `None` | Human label for screen-reader announcements. |
| `strategy` | `SortStrategy` | `LinearVertical` | `LinearVertical`, `LinearHorizontal`, `GridInsert`, or `GridSwap`. |
| `activation` | `Option<ActivationPolicy>` | core default | Forwarded to each item's `Draggable`. |
| `accepts` | `Option<Callback<SortablePayload<K>, bool>>` | `None` | Optional filter gating drops on the group and all nested `SortableItem`s (e.g. WIP limits). |

- `ReorderEvent<K>` (non-exhaustive; `ReorderEvent::new`) fields: `active: K`,
  `from_group: SortableGroupId`, `to_group: SortableGroupId`, `target: DropPlacement<K>`.
- `DropPlacement<K>` (non-exhaustive): `Before(K)`, `After(K)`, `On(K)` (`GridSwap` always emits
  `On`), or `Append` (group-background drop, always registered so empty groups stay
  keyboard-reachable). Build from `(item, Placement)` with `DropPlacement::from_item`.
- `apply_reorder(&mut Vec<K>, &ReorderEvent<K>) -> ReorderOutcome` (and `apply_reorder_by` for
  `Vec<T>` with a key extractor) applies same-group moves by stable id and returns `ReorderOutcome`
  (`Applied`, `NoOp`, `CrossGroup`, `MissingActive`, `MissingTarget`; helper `is_applied()`).
- `apply_group_reorder(&mut HashMap<SortableGroupId, Vec<K>, S>, &ReorderEvent<K>)` returning
  `ReorderOutcome`
  (and `apply_group_reorder_by` for `HashMap<SortableGroupId, Vec<T>, S>` with a key extractor)
  applies both same-group and cross-group moves atomically, leaving the map untouched on missing
  active or target IDs.
- Custom layouts use `SortableGroup<K>` (same `id`, `label`, `strategy`, `activation`, `accepts`,
  `on_reorder`, plus forwarded attributes and children) with keyed
  `SortableItem<K> { id, position, label, disabled, touch, .. }` (`disabled: bool` defaults
  `false`; `touch: TouchSense` defaults `TouchSense::Auto`). `position` is the 0-based visual index
  used for deterministic keyboard intent (later-to-earlier yields `Before`, earlier-to-later yields
  `After`, cross-group item yields `Before`, background yields `Append`, `GridSwap` yields `On`).
  `SortableHandle` aliases `DragHandle`.
- **Variable-size projection:** `project_layout(items, rects, active, &target: &DropPlacement<K>)`
  returns `Vec<ItemTransform<K>>` (`{ id: K, offset: Point }`, `ItemTransform::new`) from real
  measured rect origins, supporting variable heights, gaps, and virtualization.

## Index-based compatibility components

Self-contained gesture state emitting `SortEvent { from, to }`. The default index-text `item_key`
is safe only for stateless, position-identified rows; supply `item_key` for stateful, focusable, or
reordered items.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[component]
fn SimpleList() -> Element {
    let mut items = use_signal(|| vec!["Alpha".to_string(), "Beta".to_string()]);
    rsx! {
        SortableList {
            len: items.read().len(),
            item_key: move |ix: usize| items.read()[ix].clone(),
            render: move |ix: usize| rsx! { li { "{items.read()[ix]}" } },
            on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
        }
    }
}
```

## `SortableList`

Headless list: renders one wrapper `div` per index inside a root `div` (forwards attributes).

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `len` | `usize` | required | Number of items. |
| `render` | `Callback<usize, Element>` | required | Renders item at index. |
| `on_sort` | `EventHandler<SortEvent>` | required | Fired on drop when `from != to`. |
| `axis` | `Axis` | `Vertical` | Layout and preview-slide axis (`Vertical` or `Horizontal`). |
| `live_preview` | `bool` | `true` | Translates rows to open a drop gap; `false` styles target via `data-drop-target`. |
| `transition` | `Duration` | `Duration::from_millis(200)` | Row-slide and settle transition duration. |
| `overlay` | `Option<Callback<usize, Element>>` | `None` | Floating ghost sized to the picked-up row; hides in-flow row (`opacity: 0`) as the gap. |
| `handle` | `DragHandleMode` | `WholeRow(TouchSense::Auto)` | `WholeRow(TouchSense)` drags the whole row (`Auto` or `Immediate`); `Grip(Option<Callback<usize, Element>>)` (`DragHandleMode::grip()` / `grip_with(cb)`) adds a leading `touch-action: none` `[data-sort-handle]` grip (default braille dots) and `[data-sort-content]`. |
| `item_key` | `Option<Callback<usize, String>>` | index text | Stable render key (required for stateful/focusable rows). |

Data attributes (present when true, absent otherwise):

| Attribute | Element | Present while |
|---|---|---|
| `data-dragging` | item wrapper | row is dragged |
| `data-drop-target` | item wrapper | row is hovered landing slot (never source) |
| `data-dnd-motion` | item wrapper | always (`prefers-reduced-motion` hook) |
| `data-sort-handle` / `data-sort-content` | grip `span` / content `div` | always under `DragHandleMode::Grip` |

- **Preview & measurement:** Rows shift by measured slot pitch (margins/gaps included) once the
  pointer crosses a row's midpoint in travel direction (hovering source or leaving keeps the prior
  target). Measured at mount and drag start; `RectRefresh` pings shift cached slots by wrapper
  movement instead of re-measuring mid-transition transforms.
- **Commit & robustness:** Release outside row bounds cancels; state clears before `on_sort`.
  `overlay` activates only when source rect and press/pointer positions are known. Without native
  pointer capture (enabled by `web` feature), a full-viewport capture-substitute layer tracks moves,
  recovers off-list releases on return, and suppresses Android's long-press menu mid-gesture.

## `SortableGrid`

Flat `Vec` in `cols` columns (`display: grid; grid-template-columns: repeat(cols, 1fr)`; forwarded
`style` merges after default). Anchors the reduced-motion stylesheet for its subtree (e.g.
`FlipItem`).

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `len` / `cols` | `usize` | required | Tile count and column count. |
| `render` | `Callback<usize, Element>` | required | Renders tile at index. |
| `on_sort` | `EventHandler<SortEvent>` | required | Fired when dropping a tile on another. |
| `mode` | `ReorderMode` | `Insert` | Controls live preview (`Insert` reflow vs `Swap` two-tile exchange) and `data-mode`; pair `Insert` with `apply_sort`, `Swap` with `apply_swap`. |
| `live_preview` | `bool` | `true` | Slides tiles into their 2D preview slots while dragging. |
| `transition` | `Duration` | `Duration::from_millis(200)` | Tile slide transition duration during `live_preview`. |
| `item_class` | `Option<String>` | `None` | Classes on each tile wrapper carrying `data-dragging` / `data-drop-target`. |
| `item_key` | `Option<Callback<usize, String>>` | index text | Stable render key for stateful/focusable tiles. |

Data attributes: `data-mode` on root (`"insert"` \| `"swap"`), `data-dragging` and
`data-drop-target` (never source) on tile wrappers. Tiles use `touch-action: none` with the 8px
gesture machine, containment hit-testing (no midpoint hysteresis; element-hover fallback on rect
miss), plain re-measure on `RectRefresh`, outside-bounds cancel, pre-`on_sort` state clear, and the
same capture-substitute/recovery/context-menu handling as `SortableList`.

## Types and helpers

- `SortEvent` (non-exhaustive: `from: usize`, `to: usize`; build with `SortEvent::new(from, to)`).
- `ReorderMode`: `Insert` (default) or `Swap`. `Axis`: `Vertical` (default) or `Horizontal`.
- `GridCell`: `{ row: usize, col: usize }` (`GridCell::new(row, col)`).
- `DragHandleMode` (non-exhaustive): `WholeRow(TouchSense)` (default `Auto`) or
  `Grip(Option<Callback<usize, Element>>)`.

| Function | Behavior |
|---|---|
| `apply_sort(&mut [T], SortEvent)` | Rotates slice in place so `from` moves to `to`; no-op if `from == to` or out of range. |
| `apply_swap(&mut [T], SortEvent)` | Swaps `from` and `to` on any mutable slice; same range guards. |
| `displacement(ix, from, over, step) -> f64` | Pure live-preview CSS-px offset assuming uniform row pitch `step` (offsets sum to zero). |
| `dioxus_dnd::sortable::pointer_target(rects, from, current, at, axis) -> Option<usize>` | Pure midpoint-crossing hit-test against drag-start rects (not in prelude). |
| `cell_of(index, cols) -> GridCell` | Flat index to `GridCell { row, col }` (`cols` clamped `>= 1`). |
| `index_of(cell: GridCell, cols, len) -> Option<usize>` | `GridCell` to flat index, or `None` if `cell.col >= cols` or out of range. |

## Related references

- `ReorderButtons`: [docs/api/accessibility.md](accessibility.md)
- `TouchSense`: [docs/concepts/touch-and-input.md](../concepts/touch-and-input.md)
- `AutoScroll` and `RectRefresh`: [docs/api/autoscroll.md](autoscroll.md)
- Kanban / cross-group guide: [docs/concepts/boards.md](../concepts/boards.md)
