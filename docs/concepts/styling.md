# Styling

`dioxus-dnd` ships no CSS or theme. Components forward `class`, `style`, `id`, and other attributes
to their wrapper `div`, and expose drag state via `data-*` attributes that are **present while
active and absent otherwise** (never `="false"`). Plain CSS (`[data-over]`) and Tailwind
(`data-over:...`) work with zero configuration across mouse, touch, pen, keyboard, and native
boundary zones (`FileDropZone`, `ExternalDropZone`, `TypedDropZone`).

This contract table is the styling reference (no separate API file). Live examples: every page in
the [gallery](https://kindintelligence.github.io/dioxus-dnd/).

## The data-attribute contract

| Attribute | Found on | Present while |
|---|---|---|
| `data-dragging` | `Draggable`; `SortableList` / `SortableGrid` item wrappers | that element's payload is being dragged |
| `data-drop-target` | `SortableList` / `SortableGrid` item wrappers | hovered as the drop slot |
| `data-over` | `DropZone`, `SortableGroup`, `BridgeDropZone`, `CanvasDropZone`, `FileDropZone`, `ExternalDropZone`, `TypedDropZone` | a (compatible) drag hovers the zone (highlight it) |
| `data-active` | `DropZone`, `SortableGroup`, `BridgeDropZone`, `CanvasDropZone` | a compatible drag is in flight anywhere (reveal your targets) |
| `data-edge` | `DropZone` with `edge` set | an acceptable pointer drag hovers; valued `"top" \| "right" \| "bottom" \| "left"` |
| `data-intent` | `TreeNodeTarget` | hovered; valued `"before" \| "after" \| "into"` |
| `data-selected` | `SelectableDraggable` | the item is selected |
| `data-disabled` | `Draggable`, `FileDropZone`, `ExternalDragSource`, `TypedDragSource` | `disabled` is set |
| `data-sort-handle` | the grip inside `SortableList` rows under `DragHandleMode::Grip` | always - it marks the grip element rather than tracking state |

Always-present metadata attributes: `SortableGrid` sets `data-mode="insert"` or `"swap"` on its
root, and animated elements carry `data-dnd-motion` for the crate's `prefers-reduced-motion` rule.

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

- **Value selectors:** Match `data-edge` and `data-intent` by value, e.g.
  `data-[intent=before]:border-t-2`, `data-[edge=top]:shadow-[0_-2px_0_0_currentColor]`, or plain
  CSS `[data-intent="into"]`.
- **Lists and grids:** `data-dragging` and `data-drop-target` sit on the generated item wrappers.
  Style list wrappers from the root via `[&>*]` / `[&>[data-dragging]]` and grips via
  `[&_[data-sort-handle]]`; `SortableGrid` also accepts `item_class`.
- **Styling children:** `class` lands on the outer wrapper `div`, so put flex/grid layout on your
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
