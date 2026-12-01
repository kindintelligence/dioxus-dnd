# Multi-select API reference

Select multiple items and drag them as one `Vec<K>` payload using `use_selection`, `Selection`,
`SelectableDraggable`, and `SelectionCount`.

Concept guide: [docs/concepts/multiselect.md](../concepts/multiselect.md). Uses standard
`DndProvider::<Vec<K>>`, `DropZone::<Vec<K>>`, and `DragOverlay::<Vec<K>>`
([docs/api/drag-and-drop.md](drag-and-drop.md)).

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, Copy, PartialEq)]
struct FileId(u32);

#[derive(Clone, PartialEq)]
struct FileItem {
    id: FileId,
    name: &'static str,
}

#[component]
fn FileBrowser() -> Element {
    let selection = use_selection::<FileId>();
    let mut files = use_signal(|| vec![
        FileItem { id: FileId(1), name: "notes.md" },
        FileItem { id: FileId(2), name: "plan.md" },
    ]);
    rsx! {
        DndProvider::<Vec<FileId>> {
            for f in files.read().clone() {
                SelectableDraggable::<FileId> {
                    key: "{f.id.0}",
                    item: f.id,
                    selection,
                    "{f.name}"
                }
            }
            DropZone::<Vec<FileId>> {
                on_drop: move |o: DropOutcome<Vec<FileId>>| {
                    files.write().retain(|f| !o.payload.contains(&f.id));
                },
                "Trash"
            }
            DragOverlay::<Vec<FileId>> { SelectionCount::<FileId> {} }
        }
    }
}
```

## `SelectableDraggable`

Wrapper element (defaults to `div`; customize via `as_tag: ElementTag`, with forwarded attributes,
click handling, `data-selected="true"` when selected, absent otherwise) around `Draggable::<Vec<K>>`
(`data-dragging`, keyboard support). Panics on first render without an ancestor
`DndProvider::<Vec<K>>`.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `item` | `K` | required | Item key (`DndPayload`: `Clone + PartialEq + 'static`). |
| `selection` | `Selection<K>` | required | Shared selection handle from `use_selection`. |
| `ordered` | `Option<SelectionOrder<K>>` | `None` | Shared `O(1)` visual item order enabling Shift-click contiguous range selection via `Selection::click_in_order` (also accepts `Vec<K>` via `Into`). |
| `zone` | `Option<ZoneId>` | `None` | Source zone reported in `DropOutcome::from`. |
| `effect` | `DropEffect` | `Move` | Base drop effect; modifier keys can override at release. |
| `disabled` | `bool` | `false` | Disables dragging when `true` (forwarded to `Draggable`). |
| `touch` | `TouchSense` | `TouchSense::Auto` | Touch activation policy forwarded to `Draggable`. |
| `activation` | `ActivationPolicy` | `Surface(Distance(8.0))` | Composable surface, handle, or manual activation policy forwarded to `Draggable`. |
| `label` | `Option<String>` | `None` | Screen-reader name ("Picked up {label}"). |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the wrapper (e.g. `ElementTag::Li`, `ElementTag::Tr`). |
| `on_drag_end` | `Option<EventHandler<DragCompletion>>` | `None` | Fired when the drag ends (`Dropped` or `Cancelled(CancelReason)`). |

- **Click & payload:** Plain click selects only this item; Ctrl/Cmd toggles (`Selection::click`),
  and when `ordered` is provided, Shift-click selects contiguous ranges via
  `Selection::click_in_order`. Selected items drag `selection.items()` in selection order;
  unselected items drag `vec![item]`.
- **Trailing-click guard:** Pointer drag start arms a flag consumed by the trailing `click` so
  multi-selection does not collapse; keyboard drags never arm it, and idle `pointerdown` clears it.
- **Input:** `disabled`, `touch`, and `activation` forward to the inner `Draggable`. Compose
  `Draggable::<Vec<K>>` directly if you need `on_drag_start`.

## `SelectionCount`

Renders a `span` using `DndStrings::selection_count` (default `"{n} item(s)"`;
[docs/api/localization.md](localization.md)), staying readable through drop-settle. Works inside
both `DndProvider::<Vec<K>>` (e.g. `DragOverlay::<Vec<K>>`) and `SortableProvider::<K>` (e.g.
`SortableOverlay::<K>`), displaying the dragged batch count (`Vec::len()` or
`SortablePayload::count()`). Prop: `phantom: PhantomData<K>` (default `PhantomData`, internal
marker; write `SelectionCount::<K> {}`).

## Multi-select in sortable lists and boards

Pass `selection: Some(sel)` (or `selection: sel`) to `SortableGroup::<K>` or
`SortableCollection::<K>` inside `SortableProvider::<K>` to enable click/Ctrl/Cmd/Shift range
selection, `data-selected`, multi-item batch dragging, and `SelectionCount::<K>` inside
`SortableOverlay::<K>`. Apply resulting `ReorderEvent<K>` batches with:

- `apply_multi_reorder(&mut Vec<K>, &ReorderEvent<K>) -> ReorderOutcome` and
  `apply_multi_reorder_by(&mut Vec<T>, &ReorderEvent<K>, key) -> ReorderOutcome` for single lists.
- `apply_multi_group_reorder(&mut HashMap<SortableGroupId, Vec<K>, S>, &ReorderEvent<K>)` and
  `apply_multi_group_reorder_by(&mut HashMap<SortableGroupId, Vec<T>, S>, &ReorderEvent<K>, key)`
  for multi-column boards (both returning `ReorderOutcome` and delegating to single-item helpers
  when `event.selected.len() <= 1`). See [docs/api/sortable-lists.md](sortable-lists.md).

## `Selection`, `use_selection`, and `use_selection_from_signal`

`Copy + Clone + PartialEq` handle aliasing shared signal state; reads subscribe reactively and
mutating methods take `&mut self`. Hooks: `use_selection::<K>() -> Selection<K>` (component-owned),
`use_selection_from_signal(items) -> Selection<K>` (external item signal, component-owned anchor).

| Method | Signature | What it does |
|---|---|---|
| `from_signal` | `(Signal<Vec<K>>) -> Selection<K>` | Non-hook wrapper; range anchor defaults to first selected item. |
| `from_signals` | `(Signal<Vec<K>>, Signal<Option<K>>) -> Selection<K>` | Non-hook wrapper for external item and anchor signals. |
| `is_selected` | `(&K) -> bool` | Membership check. |
| `select_only` | `(K)` | Replace selection with this key. |
| `toggle` | `(K)` | Add or remove key and move range anchor to it. |
| `clear` | `()` | Empty selection. |
| `items` | `() -> Vec<K>` | Snapshot of selected keys in selection order. |
| `len` | `() -> usize` | Selected count. |
| `is_empty` | `() -> bool` | Whether nothing is selected. |
| `click` | `(K, Modifiers)` | Toggles on `Modifiers::CONTROL` or `Modifiers::META`, else `select_only`. |
| `select_range` | `(&[K], &K, RangeMode) -> RangeSelectionOutcome` | Inclusive range from anchor in visual order (`RangeMode::Replace` or `Additive`); returns `Updated`, `MissingAnchor`, or `MissingTarget` (`is_updated()`). |
| `click_in_order` | `(K, Modifiers, &[K])` | Plain/Ctrl/Cmd click plus Shift and Ctrl/Cmd+Shift ranges. |
| `keyboard_range` | `(&[K], usize, isize, KeyboardSelection) -> Option<usize>` | Clamped focus move (`KeyboardSelection::Move` or `Extend`) from the anchor. |

Enums (non-exhaustive): `RangeMode` (`Replace` default, `Additive`), `KeyboardSelection` (`Move`
default, `Extend`), `RangeSelectionOutcome` (`Updated`, `MissingAnchor`, `MissingTarget`).

## Where the rest lives

`DndProvider`, `DropZone`, `DragOverlay`, `Draggable`, `DropOutcome`:
[docs/api/drag-and-drop.md](drag-and-drop.md). `DropEffect`:
[docs/api/drop-effects.md](drop-effects.md). `ZoneId`: [docs/api/core.md](core.md).
`DndStrings::selection_count`: [docs/api/localization.md](localization.md).
