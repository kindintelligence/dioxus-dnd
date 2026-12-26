# Sortable API reference

Stable-ID sortable kernel (`SortableProvider`, `SortableGroup`, `SortableCollection`,
`SortableItem`, `ReorderEvent<K>`, `project_layout`) plus the index-based `SortableList` and
`SortableGrid`, thin layers over the same kernel.

Concept guide: [docs/concepts/sortable-lists.md](../concepts/sortable-lists.md). `SortableGrid`,
`GridCell`, `cell_of`, and `index_of` live in `dioxus_dnd::grid`; everything here is in the prelude
except `GridCell`, `cell_of`, `index_of`, and
`dioxus_dnd::sortable::{displacement, project_layout, ItemTransform, pointer_target}`.

## Stable-ID sortable kernel

Wrap one or more groups in `SortableProvider<K>` (`K: SortableKey`, blanket-implemented for
`Clone + Eq + Hash + 'static`; accepts `dir: Direction`,
`release: ReleasePolicy<SortablePayload<K>>`,
`on_event: Option<EventHandler<DndEvent<SortablePayload<K>>>>`, and `live_region: bool`, default
`false`, which mounts `SortableLiveRegion<K>` automatically). Each `SortableItem<K>` renders a
single DOM element combining draggable and drop-zone attributes, inheriting keyboard dragging,
collision/release policy, monitors, effect negotiation, handles, multi-window worlds, multi-select
batches, opt-in `live_preview`, automatic drop-settle, and cross-group delivery.

Use `use_sortable_dnd::<K>()` / `try_use_sortable_dnd::<K>()`, `SortableOverlay::<K>` (thin
wrapper over `DragOverlay<SortablePayload<K>>` supporting `settle`, `match_source`, `modifiers`,
`render`, `render_snapshot`, and `children`), and `SortableLiveRegion::<K>` (takes
`as_tag: ElementTag`, default `Div`, like `LiveRegion`) instead of naming `SortablePayload<K>`
directly.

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
| `item_key` | `Callback<K, String>` | required | Unique Dioxus render key. Duplicate ids or keys panic in debug builds; release builds log one warning and rename later duplicate keys (`key~2`, `key~3`). |
| `render` | `Callback<K, Element>` | required | Renders one item by id. |
| `on_reorder` | `EventHandler<ReorderEvent<K>>` | required | Reports reorder/cross-group intent. |
| `id` | `Option<SortableGroupId>` | auto (`>= 2^32`) | Group identity; explicit `SortableGroupId::new(u32)` stays `< 2^32` (`try_new(u64)`, `as_u64() -> u64`, `is_auto() -> bool`). |
| `label` | `Option<String>` | `None` | Human label for screen-reader announcements. |
| `item_label` | `Option<Callback<K, String>>` | `None` | Optional per-item screen-reader and `DragSim::place_by_label` label. |
| `strategy` | `SortStrategy` | `LinearVertical` | `LinearVertical`, `LinearHorizontal`, `GridInsert`, or `GridSwap`. |
| `activation` | `Option<ActivationPolicy>` | core default | Forwarded to each item's `Draggable`. |
| `accepts` | `Option<Callback<DropQuery<SortablePayload<K>>, bool>>` | `None` | Optional filter gating drops on the group and all nested `SortableItem`s (e.g. WIP limits; include `q.payload.group == col` so full columns still reorder internally). |
| `priority` | `i32` | `0` | Collision priority for overlapping or competing groups (higher wins); inherited by every nested `SortableItem`. |
| `selection` | `Option<Selection<K>>` | `None` | Optional shared multi-select state enabling click/Shift-click selection, batch drags, and `SelectionCount<K>` inside `SortableOverlay<K>`. |
| `live_preview` | `bool` | `false` | Opt-in live layout preview translating displaced non-dragged items mid-drag. |
| `transition` | `Duration` | `Duration::from_millis(200)` | Transition duration for `live_preview` item shifts. |
| `easing` | `Easing` (`into`) | `Easing::Ease` | Easing for `live_preview` item shifts. |
| `targeting` | `SortTargeting` | `Edge` | How the pointer picks where a drag lands: `Edge` (before/after the hovered item by its nearer edge) or `Slot` (the slot under the pointer; see below). |
| `source_preview` | `SourcePreview` | `Stay` | What the dragged item shows during a pointer drag in its own group: `Stay`, `Hide` (`opacity: 0` under a `SortableOverlay`), `Follow` (rides the pointer, raised, within the group), or `Slot` (glides into its landing slot; turns on `live_preview`). Keyboard drags have no pointer or overlay, so `Hide` and `Follow` act as `Slot` for them. |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML tag rendered for the group container (e.g. `ElementTag::Ul`, `ElementTag::Tbody`). |
| `item_tag` | `ElementTag` | `Div` | Semantic HTML tag rendered for each item (`SortableCollection`; `SortableItem` uses `as_tag`). |

- `SortablePayload<K>` (`#[non_exhaustive]`; `SortablePayload::new(group, item, position)`): fields
  `group`, `item`, `position`, and `selected: Vec<K>` (`.with_selected(Vec<K>)`; with
  `K: PartialEq`: `count() -> usize` and `dragged_items() -> Vec<K>` return the distinct `selected`
  batch when there are two or more, otherwise `[item]`). `PartialEq` / `Eq` compares `group` and
  `item` (ignoring `position` and `selected`).
- `ReorderEvent<K>` (non-exhaustive; `ReorderEvent::new`) fields: `active: K`,
  `from_group: SortableGroupId`, `to_group: SortableGroupId`, `target: DropPlacement<K>`, and
  `selected: Vec<K>` (`.with_selected(Vec<K>)`, `moved_items() -> Vec<K>` requiring
  `K: Clone + PartialEq`).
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
- All four require `K: Eq + Hash` for `O(N + S)` single-pass indexing, and move the whole
  multi-select batch in `event.selected` when it holds more than one item (contiguously, in batch
  order; a batch dropped `On` an item lands just before it), otherwise the single `active` item.
  They place items exactly where `live_preview` showed them.
- **Slot targeting** (`targeting: SortTargeting::Slot`): the dragged item takes the slot under the
  pointer, judged against the item positions measured at pickup, so the live preview never moves
  the target out from under the pointer. Linear strategies adopt a slot once the pointer crosses
  its midpoint in the direction of travel (turning back needs the midpoint crossed the other way);
  grid strategies take the hovered cell. Neighbours shift by the dragged item's measured pitch, so
  rows of different sizes keep their spacing. The item whose slot the drop takes carries
  `data-drop-target="true"`, a release outside the slots commits nothing, and keyboard drags step
  between items only (the group background is not a keyboard stop for its own items). Drags
  entering from another group use `Edge` targeting.
- **One gesture per provider:** while a drag is in flight, a press from another pointer on any other
  item is ignored, so a palm on a touchscreen never takes over a mouse drag.
- **Handles:** under a handle `activation` (`ActivationPolicy::handle(..)`), the `SortableHandle`
  drags on first movement (touch included) and the item surface keeps no `touch-action` or
  `user-select` restriction, so it stays scrollable and selectable; the item's `touch` is ignored.
- Custom layouts use `SortableGroup<K>` (same `id`, `label`, `strategy`, `activation`, `accepts`,
  `priority` inherited by every nested `SortableItem`, `selection`, `live_preview`, `transition`,
  `easing`, `targeting`, `source_preview`, `as_tag`, `on_reorder`, plus forwarded attributes and
  children; sets `data-sortable-group`) with
  keyed `SortableItem<K> { id, position, label, disabled, touch, as_tag, .. }` (`disabled: bool`
  defaults `false`; `touch: TouchSense` defaults `TouchSense::Auto`). `SortableItem` renders a
  single element carrying `data-sortable-item`, drop-zone and draggable `data-*` attrs,
  `data-selected` when selected, automatic drop-settle (`data-settling`) when paired with
  `SortableOverlay`, `data-drop-target` under slot targeting, and `data-dnd-motion` while it
  animates (a `live_preview` shift or a `SourcePreview::Slot` glide), while preserving caller `onclick`
  handlers and explicit `role` attributes (and keeping native ARIA roles on semantic, landmark,
  list, and table tags). `position` is the 0-based visual index used for deterministic keyboard
  intent (later-to-earlier yields `Before`, earlier-to-later yields `After`, cross-group item yields
  `Before`, background yields `Append`, `GridSwap` yields `On`). `SortableHandle` aliases
  `DragHandle`.
- **Variable-size projection:** `project_layout(items, rects, active, &target: &DropPlacement<K>)`
  returns `Vec<ItemTransform<K>>` (`{ id: K, offset: Point }`, `ItemTransform::new`) from real
  measured rect origins, supporting variable heights, gaps, and virtualization.

## Index-based components

`SortableList` and `SortableGrid` take a length, a row renderer and `on_sort`, and report
`SortEvent { from, to }`. Each is a thin layer over the kernel: it mounts its own
`SortableProvider` (no provider needed) with one slot-targeting `SortableGroup` and one
`SortableItem` per row, so rows drag by pointer, touch and keyboard (`Space`/`Enter` pick up and
drop, arrows step between rows, `Escape` cancels) and a built-in live region voices each step
(rows are named with `DndStrings::row`, "item 3"). The default index-text `item_key` is safe only
for stateless, position-identified rows; supply `item_key` for stateful, focusable, or reordered
items. With `item_key`, a drag follows its item when rows are added or removed mid-drag; without
it, such a change ends the drag rather than risk moving a different item. Duplicate `item_key`
results panic in debug builds; release builds log one warning and rename later duplicates.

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

Headless list: renders one `SortableItem` per index (`item_tag`, default `Div`) inside a root
element (`as_tag`, default `Div`; forwards attributes). Rows are focusable drag sources:
`tabindex`, plus `role="button"` and `aria-roledescription="draggable"` on `div`/`span` rows
(semantic tags such as `Li`/`Tr` keep their native roles).

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `len` | `usize` | required | Number of items. |
| `render` | `Callback<usize, Element>` | required | Renders item at index. |
| `on_sort` | `EventHandler<SortEvent>` | required | Fired on drop when `from != to`. |
| `axis` | `Axis` | `Vertical` | Layout and preview-slide axis (`Vertical` or `Horizontal`). |
| `live_preview` | `bool` | `true` | Opens a gap where the drop would land (the dragged row rides the pointer along `axis`); `false` styles the target via `data-drop-target` only. |
| `transition` | `Duration` | `Duration::from_millis(200)` | Row-slide and settle transition duration. |
| `overlay` | `Option<Callback<usize, Element>>` | `None` | Floating `[data-sort-overlay]` ghost sized to the picked-up row; the in-flow row turns invisible (`opacity: 0`) as the gap, and the ghost glides into the landing slot on drop. |
| `handle` | `DragHandleMode` | `WholeRow(TouchSense::Auto)` | `WholeRow(TouchSense)` drags the whole row (`Auto` or `Immediate`); `Grip(Option<Callback<usize, Element>>)` (`DragHandleMode::grip()` / `grip_with(cb)`) adds a leading `[data-sort-handle]` grip (a `SortableHandle` button, default braille dots) that drags on first movement and starts keyboard drags, beside a `[data-sort-content]` wrapper; the rest of the row stays scrollable. |
| `item_key` | `Option<Callback<usize, String>>` | index text | Stable render key (required for stateful/focusable rows). |
| `as_tag` / `item_tag` | `ElementTag` | `Div` | Semantic HTML tags for the container and each item wrapper (e.g. `Ul`/`Li`, `Tbody`/`Tr`). |

Data attributes (present when true, absent otherwise):

| Attribute | Element | Present while |
|---|---|---|
| `data-sortable-group` / `data-sortable-item` | container / item wrapper | always (kernel markers) |
| `data-dragging` | item wrapper | row is dragged |
| `data-drop-target` | item wrapper | row whose slot the drop takes (never the source) |
| `data-active` / `data-over` | container and item wrappers | a drag is in flight / the pointer is over it |
| `data-dnd-motion` | item wrapper and settling overlay | while the row slides; on the overlay while settling (`prefers-reduced-motion` hook) |
| `data-sort-handle` / `data-sort-content` | grip `button` (inside a `td` in `<tr>` rows) / content `div` (non-`<tr>`) | always under `DragHandleMode::Grip` |
| `data-sort-overlay` | floating overlay wrapper | a row is dragging or settling with `overlay` set |

- **Preview & measurement:** Rows are measured when a press may start a drag and again at
  pickup; the slots stay frozen for the drag and follow the list when the page or an `AutoScroll`
  container scrolls. The pointer adopts a row once it crosses the row's midpoint in its direction
  of travel; rows in between shift by the dragged row's measured pitch (margins and gaps
  included), so mixed heights and widths preview exactly.
- **Commit & robustness:** A release outside the rows commits nothing (with `overlay`, the ghost
  glides home). The stylesheet, live region (`span[role=status]` beside flow and list containers)
  and overlay render outside restricted parents (`<tbody>`, `<tr>`, `<ul>`), inside a hidden
  cell for table containers. A second pointer never takes over a drag in flight.

## `SortableGrid`

Flat `Vec` in `cols` columns (`display: grid; grid-template-columns: repeat(cols, minmax(0, 1fr))`;
forwarded `style` merges after default), on the same kernel as `SortableList`. Anchors the
reduced-motion stylesheet for its subtree (e.g. `FlipItem`).

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `len` / `cols` | `usize` | required | Tile count and column count. |
| `render` | `Callback<usize, Element>` | required | Renders tile at index. |
| `on_sort` | `EventHandler<SortEvent>` | required | Fired when dropping a tile on another. |
| `mode` | `ReorderMode` | `Insert` | Controls live preview (`Insert` reflow vs `Swap` two-tile exchange) and `data-mode`; pair `Insert` with `apply_sort`, `Swap` with `apply_swap`. |
| `live_preview` | `bool` | `true` | Slides tiles (the dragged one included) into their 2D preview slots while dragging. |
| `transition` | `Duration` | `Duration::from_millis(200)` | Tile slide transition duration during `live_preview`. |
| `item_class` | `Option<String>` | `None` | Classes on each tile wrapper carrying `data-dragging` / `data-drop-target`. |
| `item_key` | `Option<Callback<usize, String>>` | index text | Stable render key for stateful/focusable tiles. |
| `as_tag` / `item_tag` | `ElementTag` | `Div` | Semantic HTML tags for the grid root and each tile wrapper. |

Data attributes: `data-mode` on root (`"insert"` \| `"swap"`), plus the `SortableList` set on
tile wrappers. A drop takes the cell under the pointer (`data-drop-target`, never the source).
Tiles drag on contact (`touch-action: none`, `TouchSense::Immediate`) and from the keyboard; like
the list, they are measured at pickup, follow page and `AutoScroll` scrolls, commit nothing on a
release outside the tiles, and ignore a second pointer mid-drag.

## Types and helpers

- `SortEvent` (non-exhaustive: `from: usize`, `to: usize`; build with `SortEvent::new(from, to)`).
- `ReorderMode`: `Insert` (default) or `Swap`. `Axis`: `Vertical` (default) or `Horizontal`.
- `GridCell`: `{ row: usize, col: usize }` (`GridCell::new(row, col)`).
- `DragHandleMode` (non-exhaustive): `WholeRow(TouchSense)` (default `Auto`) or
  `Grip(Option<Callback<usize, Element>>)`.
- `SortTargeting` (non-exhaustive): `Edge` (default) or `Slot`. `SourcePreview` (non-exhaustive):
  `Stay` (default), `Hide`, `Follow`, or `Slot`.

| Function | Behavior |
|---|---|
| `apply_sort(&mut [T], SortEvent)` | Rotates slice in place so `from` moves to `to`; no-op if `from == to` or out of range. |
| `apply_swap(&mut [T], SortEvent)` | Swaps `from` and `to` on any mutable slice; same range guards. |
| `displacement(ix, from, over, step) -> f64` | Pure live-preview CSS-px offset assuming uniform row pitch `step` (offsets sum to zero). |
| `dioxus_dnd::sortable::pointer_target(rects, from, current, at, axis) -> Option<usize>` | Pure midpoint-crossing hit-test against drag-start rects: the rule `SortableList` and linear slot targeting use (not in prelude). |
| `cell_of(index, cols) -> GridCell` | Flat index to `GridCell { row, col }` (`cols` clamped `>= 1`). |
| `index_of(cell: GridCell, cols, len) -> Option<usize>` | `GridCell` to flat index, or `None` if `cell.col >= cols` or out of range. |

## Related references

- `ReorderButtons`: [docs/api/accessibility.md](accessibility.md)
- `TouchSense`: [docs/concepts/touch-and-input.md](../concepts/touch-and-input.md)
- `AutoScroll` and `RectRefresh`: [docs/api/autoscroll.md](autoscroll.md)
- Kanban / cross-group guide: [docs/concepts/boards.md](../concepts/boards.md)
