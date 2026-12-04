# Canvas

For node editors, whiteboards, and floor planners, `CanvasDropZone<T>` reports exact canvas-local
coordinates so you store and position elements in your own state.

API reference: [api/canvas.md](../api/canvas.md).
Live demo: [Workflow](https://kindintelligence.github.io/dioxus-dnd/workflow).

## The mental model

Pair ordinary `Draggable<T>` sources inside `DndProvider<T>` with `CanvasDropZone<T>`. Your
`on_drop` receives `CanvasDrop<T>` with two canvas-relative points: `pointer` (raw release) and
`position` (`pointer - grab`, then optional `SnapGrid`, then optional `Bounds`, also exposed at
`dioxus_dnd::canvas::canvas_position`). Subtracting `grab` lands the element where its ghost sat
instead of jumping its top-left corner to the cursor tip.

## Worked example

```rust,ignore
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Note { id: u32, label: String, x: f64, y: f64 }

#[component]
fn Board(notes: Signal<Vec<Note>>) -> Element {
    rsx! {
        DndProvider::<Note> {
            LiveRegion::<Note> {}
            CanvasDropZone::<Note> {
                snap: SnapGrid::new(16.0),
                bounds: Bounds::new(640.0, 220.0),
                on_drop: move |d: CanvasDrop<Note>| {
                    if let Some(n) = notes.write().iter_mut().find(|n| n.id == d.payload.id) {
                        n.x = d.position.x;
                        n.y = d.position.y;
                    }
                },
                class: "relative h-56 overflow-hidden data-active:outline-dashed",
                for note in notes.read().clone() {
                    Draggable::<Note> {
                        key: "{note.id}", payload: note.clone(), label: note.label.clone(),
                        style: "position: absolute; left: {note.x}px; top: {note.y}px;",
                        "{note.label}"
                    }
                }
            }
        }
    }
}
```

## Pipeline, keyboard, pan/zoom, and live preview

- **Pipeline & item bounds:** Order is grab -> `SnapGrid` -> `Bounds` (clamped edges override snap).
  `Bounds` clamps only the top-left point; use `Bounds::clamp_item(pos, size)`,
  `Bounds::clamp_rect`, or `apply_modifiers` (`DragModifier::RestrictToAxis(Axis)`, `Snap`,
  `KeepInside`) when item size matters.
- **Keyboard placement:** Configure `keyboard: CanvasKeyboardPlacement` (`Center` default, `Origin`,
  or `Fixed(point)`). Keyboard drops use zero grab and still apply snap and bounds.
- **Pan/zoom & live preview:** Pass `viewport: CanvasViewport::new(pan, zoom)` on
  `CanvasDropZone` so drop `pointer`, `position`, `snap`, and `bounds` resolve in world units (or
  convert manually with `dioxus_dnd::core::{screen_to_world, world_to_screen}`). Preview mid-drag
  via `dioxus_dnd::canvas::{canvas_position, canvas_world_position}` from
  `registry.cached_rect(BOARD)`.

## Gotchas

- **`Bounds` clamps a point, not the item.** Use `Bounds::clamp_item` to keep elements fully inside.
- **Acceptance and effects:** Filter drops with `accepts` (a `DropQuery<T>` predicate) and
  `allowed_effects` (default `DropEffects::ALL`); rejected drags skip `data-active`, `data-over`,
  and `on_drop`.
- **Add `position: relative` to the wrapper** so absolutely positioned children match canvas coords.
- **`snap`, `bounds`, and `viewport` update live**, taking effect on the next drop even mid-drag.
- **Native drops need their own zone.** Layer `FileDropZone` or `ExternalDropZone` over the canvas
  and convert with `dioxus_dnd::canvas::{client_to_canvas, canvas_position}`.

## Related

- [Drag and drop](drag-and-drop.md), [Accessibility](accessibility.md),
  [File drops](file-drops.md), [External content](external-content.md), [Styling](styling.md).
