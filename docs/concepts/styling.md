# Styling

`dioxus-dnd` ships no CSS or theme. Components forward `class`, `style`, `id`, and other attributes
to their wrapper element (defaults to `div`; customize with `as_tag` / `item_tag: ElementTag`, or
omit wrappers completely with headless `use_drop_zone_attrs` / `use_draggable_attrs`), and expose
drag state via `data-*` attributes that are **present while active and absent otherwise** (never
`="false"`). Plain CSS (`[data-over]`) and Tailwind (`data-over:...`) work with zero configuration
across mouse, touch, pen, keyboard, and native boundary zones (`FileDropZone`, `ExternalDropZone`,
`TypedDropZone`).

This contract table is the styling reference (no separate API file). Live examples: every page in
the [gallery](https://kindintelligence.github.io/dioxus-dnd/).

## The data-attribute contract

| Attribute | Found on | Present while |
|---|---|---|
| `data-dragging` | `Draggable`, `SortableItem`; `SortableList` / `SortableGrid` item wrappers | that element's payload is being dragged |
| `data-drop-target` | `SortableList` / `SortableGrid` item wrappers; `SortableItem` under slot targeting | the item whose slot the drop takes |
| `data-over` | `DropZone`, `SortableGroup`, `SortableItem`, `BridgeDropZone`, `CanvasDropZone`, `FileDropZone`, `ExternalDropZone`, `TypedDropZone` | a (compatible) drag hovers the zone (highlight it) |
| `data-active` | `DropZone`, `SortableGroup`, `SortableItem`, `BridgeDropZone`, `CanvasDropZone` | a compatible drag is in flight anywhere (reveal your targets) |
| `data-rejected` | `DropZone`, `BridgeDropZone`, `CanvasDropZone`, `SortableGroup`, `SortableItem`, `TreeNodeTarget` | hovered by a drag that the target rejects (failed `accepts`, `accepts_query`, or `allowed_effects`) |
| `data-edge` | `DropZone` with `edge` set, `SortableItem` | an acceptable pointer drag hovers; valued `"top" \| "right" \| "bottom" \| "left"` |
| `data-intent` | `TreeNodeTarget` | hovered over an accepted band; valued `"before" \| "after" \| "into"` |
| `data-target-depth` | `TreeNodeTarget` with `depth` and `indent_width > 0` | hovered over an accepted band during a pointer drag; valued `"<n>"` (projected nesting level) |
| `data-selected` | `SelectableDraggable`, `SortableItem` with `selection` | the item is selected |
| `data-settling` | `DragOverlay`, `SortableOverlay`, `SettleSlot`, `SortableItem` | a drop-settle glide is in progress (ghost gliding or landing slot held hidden) |
| `data-disabled` | `Draggable`, `SortableItem`, `FileDropZone`, `ExternalDragSource`, `TypedDragSource` | `disabled` is set |
| `data-no-drag` | `NoDrag` | always - marks drag-exempt interactive regions inside a draggable |
| `data-sortable-group` | `SortableGroup`, `SortableCollection` | always - marks a stable-ID sortable group container |
| `data-sortable-item` | `SortableItem` | always - marks a single-element stable-ID sortable item |
| `data-reorder` | `ReorderButtons` child `<button>` elements | always - valued `"up" \| "down"` |
| `data-sort-handle` | the grip button inside `SortableList` rows under `DragHandleMode::Grip` | always - it marks the grip element rather than tracking state |
| `data-sort-content` | content wrapper inside `SortableList` rows under `DragHandleMode::Grip` (non-`<tr>`) | always - wraps row content alongside `[data-sort-handle]` |
| `data-sort-overlay` | floating drag/settle overlay in `SortableList` when `overlay` is set | a row is dragging or settling with an overlay |
| `data-dnd-handle` | `DragHandle`, `SortableHandle` | always - marks an accessible drag handle button |

Always-present and motion metadata attributes: `SortableGrid` sets `data-mode="insert"` or `"swap"`
on its root, and `data-dnd-motion` marks animated elements for the crate's `prefers-reduced-motion`
rule (unconditionally on `FlipItem`, on `DragOverlay` when `settle` is set, and on `SortableItem`,
including `SortableList` / `SortableGrid` rows, while it is actively sliding).

Dev-only `DndDebugOverlay` attributes (`data-dnd-debug`, `data-debug-zone`, `data-accepts`,
`data-debug-status`) are documented in [Debugging](debugging.md).

## Worked example

```rust,ignore
DndProvider::<Card> {
    Draggable::<Card> {
        payload: card,
        class: "rounded-lg border p-3 data-dragging:opacity-40 data-dragging:cursor-grabbing",
        "Drag me"
    }
    DropZone::<Card> {
        on_drop: handle_drop,
        class: "rounded-xl border-2 border-dashed border-transparent p-4
                data-active:border-gray-300 data-over:border-blue-500 data-over:bg-blue-50",
        "Drop here"
    }
}
```

## Selectors, wrappers, and inline style merging

- **Value selectors:** Match `data-edge`, `data-intent`, `data-reorder`, and `data-target-depth` by
  value, e.g. `data-[intent=before]:border-t-2`, `data-[edge=top]:shadow-[0_-2px_0_0_currentColor]`,
  or plain CSS `[data-intent="into"]`.
- **Semantic HTML & headless hooks:** Pass `as_tag: ElementTag::Tr` / `ElementTag::Th` /
  `ElementTag::Li` (and `item_tag` on `SortableCollection`, `SortableList`, `SortableGrid`) to emit
  valid `<table>` rows/headers or `<ul>` items instead of `<div>` wrappers (live demo:
  [Data table](https://kindintelligence.github.io/dioxus-dnd/data-table)). When you need zero
  wrapper elements or custom
  elements, use `use_drop_zone_attrs` and `use_draggable_attrs` and spread `..zone.attrs()` /
  `..drag.attrs()` directly onto your own `<tr>`, `<li>`, or custom markup; compose both on one
  element with `drag.merge_with_drop_zone(&zone)` (or manually via `zone.data_attrs()`,
  `drag.base_style()`, `drag.attrs_without_mounted_or_style()`, and `drag.on_mounted` /
  `zone.on_mounted`), plus `{drag.aux()}` (or `{drag.aux_for_tag(tag)}`).
- **Lists and grids:** `data-dragging` and `data-drop-target` sit on the generated item wrappers.
  Style list wrappers from the root via `[&>*]` / `[&>[data-dragging]]` and grips via
  `[&_[data-sort-handle]]`; `SortableGrid` also accepts `item_class`.
- **Styling children:** `class` lands on the outer wrapper element, so put flex/grid layout on your
  own inner element. React to ancestor drag state using `group` (`group-data-dragging:...`) or
  Tailwind v4 `in-data-dragging:...`.
- **Inline style merge order:** Configurable defaults (like `SortableGrid`'s `display: grid`
  tracks) emit before forwarded `style`, so `style: "grid-template-columns: 2fr 1fr 1fr;"` wins.
  Interaction invariants (`touch-action`, overlay positioning, animation transforms) emit last so
  styling cannot break dragging.

## Gotchas

- **Never match `="false"`.** False state attributes are omitted, so `[data-over="false"]` never
  matches.
- **The wrapper `div` is real.** Layout classes on `class` apply to the wrapper, not your nested
  content.
- **Inline styles beat classes.** Override configurable defaults via `style`; for extra transforms
  alongside crate animations, style an inner child or outer wrapper.
- **Always style `data-active` alongside `data-over`** so users can see valid drop targets before
  hovering them.

## Related

- [Drag and drop](drag-and-drop.md): components emitting these attributes.
- [Sortable lists](sortable-lists.md): item wrappers and grip handles.
- [Trees](trees.md): `data-intent` in practice.
- [Touch and input](touch-and-input.md): functional `touch-action` styles.
- [Animation](animation.md): drop-settle and FLIP motion markers.
