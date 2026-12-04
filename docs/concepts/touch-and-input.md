# Touch and input

In-app drags unify mouse, touch, and pen on pointer events, with keyboard drag on every
provider-backed source. Native HTML5 drag is unused, avoiding native drag images and touch shims.

API reference: `touch` / `activation` in [api/drag-and-drop.md](../api/drag-and-drop.md).
Live demo: [Podcast queue](https://kindintelligence.github.io/dioxus-dnd/podcast-queue)

## Mental model

Every drag surface feeds one gesture machine that promotes presses by device:

- **Mouse:** Promotes after 8 CSS px (`ActivationConstraint::Distance`) in any direction; shorter
  releases stay clicks.
- **Touch and pen (`TouchSense::Auto`, default):** Promotes on a 250ms still hold or a
  sideways-dominant pull past the distance constraint; vertical pulls (and exact diagonals) yield to
  scrolling. Elements pre-declare `touch-action: pan-y pinch-zoom`, suppress text selection and iOS
  callout, and cancel touch moves once dragging begins so scrolling cannot start mid-flight.
- **`TouchSense::Immediate`:** Sets `touch-action: none` so any travel past the distance constraint
  drags immediately. Use on non-scrolling canvases or game boards (`SortableGrid` is always
  immediate).
- **Keyboard:** Space/Enter picks up, arrows choose a zone, Space drops, Escape cancels, delivering
  `DragMode::Keyboard` to `on_drop` ([Accessibility](accessibility.md)).

## Worked example

Use `handle: DragHandleMode::grip()` on `SortableList` for an immediate `[data-sort-handle]` grip
while rows stay finger-scrollable (use `DragHandleMode::grip_with(cb)` to replace the default
braille grip), or `TouchSense::Immediate` on non-scrolling surfaces:

```rust,ignore
SortableList {
    len, render, on_sort, handle: DragHandleMode::grip(),
    class: "[&_[data-sort-handle]]:w-6 [&_[data-sort-handle]]:cursor-grab",
}

// Non-scrolling surface (game board / canvas):
Draggable::<Piece> { payload: piece, touch: TouchSense::Immediate, PieceFace {} }
```

## Pointer capture and `PointerKind`

Dioxus 0.8 alpha has no pointer-capture API, so off-element tracking adapts by target:

- **Web (`web` feature, recommended):** Real pointer capture engages when a mouse drag starts (or
  the pointer leaves before promotion) so child clicks/double-clicks stay intact, trailing post-drag
  clicks are swallowed, and Escape or window blur cancels pointer drags. Scrolling the page (or
  any container) mid-drag re-measures zones, so the drag keeps working on the content that moved
  under a still pointer.
- **Web (default):** Best-effort fallback; straying does not cancel, and external releases reconcile
  on return via held-button state.
- **Desktop (`dioxus-desktop`):** Renders an invisible full-viewport `position: fixed` capture
  substitute while dragging (verified on WebKitGTK).
- **Touch and pen:** Implicitly captured by browsers everywhere.

`PointerKind` (`Mouse`, `Touch`, `Pen`, non-exhaustive) is embedded in `DragMode::Pointer(kind)`
and exposed via `DndContext::pointer_kind() -> Option<PointerKind>`. Host glue calls
`implicitly_captured()` so multi-window bridges forward mouse/pen drags without double-driving touch
([Multi-window](multi-window.md)).

## Gotchas

- **`Immediate` traps scrolling inside lists:** Keep `Auto` or `DragHandleMode::Grip` in scrollable
  views.
- **`Auto` covers pens too:** Pens use hold-or-sideways; only mice promote on plain travel.
- **Two fingers never drag:** A second finger cancels an active touch press or drag into a pinch.
- **Handles drag on first movement:** Under a handle `activation` (and
  `DragHandleMode::Grip`), a touch on the handle drags without the 250ms hold; the rest of the item
  keeps native scrolling and selection.
- **Desktop capture substitute is `position: fixed`:** A transformed ancestor clips it.

## Related

- [Drag and drop](drag-and-drop.md), [Accessibility](accessibility.md),
  [Sortable lists](sortable-lists.md), [Multi-window](multi-window.md).
