# Canvas API reference

Free-position drops (`CanvasDropZone`, `CanvasDrop`, `SnapGrid`, `Bounds`,
`CanvasKeyboardPlacement`), pan/zoom transforms (`CanvasViewport`), and composable position
modifiers (`apply_modifiers`, `DragModifier`).

Concept guide: [docs/concepts/canvas.md](../concepts/canvas.md). `CanvasViewport` and
`DragModifier` live in `dioxus_dnd::core`; everything here is re-exported in the prelude except the
position helpers (`canvas_position`, `canvas_world_position`, `canvas_keyboard_pointer`,
`client_to_canvas`, `canvas_to_client`), imported from `dioxus_dnd::canvas`, and the viewport
functions (`screen_to_world`, `world_to_screen`, `screen_delta_to_world`, `world_delta_to_screen`)
and `apply_modifiers`, imported from `dioxus_dnd::core`.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Node {
    id: u32,
    pos: Point,
}

#[component]
fn CanvasBoard() -> Element {
    let mut nodes = use_signal(|| vec![Node { id: 1, pos: Point::new(32.0, 32.0) }]);
    rsx! {
        DndProvider::<Node> {
            CanvasDropZone::<Node> {
                snap: SnapGrid::new(16.0),
                bounds: Bounds::new(640.0, 360.0),
                on_drop: move |drop: CanvasDrop<Node>| {
                    if let Some(n) = nodes.write().iter_mut().find(|n| n.id == drop.payload.id) {
                        n.pos = drop.position;
                    }
                },
                for node in nodes.read().clone() {
                    Draggable::<Node> {
                        key: "{node.id}",
                        payload: node,
                        style: "position: absolute;",
                        "Node"
                    }
                }
            }
        }
    }
}
```

## `CanvasDropZone`

Uses `DndContext<T>` (`T: DndPayload`) and `Draggable`'s grab offset so elements land where the
ghost sat. Renders a wrapper element (defaults to `div`; customize via `as_tag: ElementTag`)
forwarding arbitrary attributes.

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `id` | `Option<ZoneId>` | auto (`>= 2^32`) | Stable identity; explicit `u32`-range ids never collide. |
| `snap` | `Option<SnapGrid>` | `None` | Snaps grab-corrected position to a square or rectangular grid. |
| `bounds` | `Option<Bounds>` | `None` | Clamps top-left position into `0..=width`, `0..=height`. |
| `viewport` | `Option<CanvasViewport>` | `None` | Pan/zoom viewport; reports drops in world units and applies `snap`/`bounds` in world units. |
| `keyboard` | `CanvasKeyboardPlacement` | `Center` | Pointer placement policy for keyboard drops. |
| `label` | `Option<String>` | `None` | Screen-reader label for keyboard drags; synced on change. |
| `accepts` | `Option<Callback<DropQuery<T>, bool>>` | `None` | Return `false` to reject a drag (suppresses highlight and drop); sees payload, source zone, proposed effect, input mode (with pointer kind), and drag id. |
| `allowed_effects` | `DropEffects` | `DropEffects::ALL` | Effects this canvas zone accepts. |
| `priority` | `i32` | `0` | Collision priority for overlapping or competing zones (higher wins). |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the wrapper. |
| `on_drop` | `EventHandler<CanvasDrop<T>>` | required | Receives the corrected drop. |

- Sets `data-active="true"` while an accepted drag with a non-`None` effect is in flight,
  `data-over="true"` while hovered by an acceptable drag, and `data-rejected="true"` while hovered
  by a rejecting drag.
- Registers in the zone registry and measures at mount; `snap`, `bounds`, `viewport`, and `keyboard`
  are live props read on same-frame drops.
- Keyboard drops resolve the pointer via `keyboard` with zero grab offset before snap and bounds.
- Consumes enclosing `ParentZone` and provides `ParentZone(zone_id)` to nested zones.

## `CanvasDrop`, `CanvasPlacement`, `SnapGrid`, `Bounds`, and `CanvasKeyboardPlacement`

- `CanvasDrop<T>` (non-exhaustive; `CanvasDrop::new(payload, position, pointer)`, canvas-local or
  world coordinates): `payload: T`, `position: Point` (`pointer - grab`, then snap, then bounds),
  `pointer: Point` (raw or keyboard-resolved).
- `CanvasPlacement` (`CanvasPlacement::new(pointer, position)`):
  `{ pointer: Point, position: Point }`
  returned by `canvas_world_position`.
- `SnapGrid { x: f64, y: f64 }`: construct square grids via `SnapGrid::new(step)` or rectangular
  grids via `SnapGrid::xy(x, y)`. `snap(p)` rounds each axis to the nearest step (`<= 0.0` or
  non-finite leaves that axis alone).
- `Bounds { width: f64, height: f64 }` (`Bounds::new(width, height)`): constrains top-left
  coordinates (non-finite/NaN bounds never panic; NaN acts unconstrained on that side, negatives
  floor at zero):
  - `clamp(p) -> Point`: clamps top-left into `0..=width` by `0..=height`.
  - `clamp_item(p, size: Size) -> Point`: keeps an item of `size` fully inside (oversized axis pins
    to `0`).
  - `clamp_rect(rect) -> Point`: returns clamped top-left keeping `rect` inside.
- `CanvasKeyboardPlacement`: `Center` (default; measured center or origin if unmeasured), `Origin`,
  or `Fixed(Point)`. Snap and bounds apply afterwards.

## Position helpers

Pure helpers at `dioxus_dnd::canvas` (not in the prelude):

| Function | Returns | Behavior |
|---|---|---|
| `canvas_position(pointer, grab, snap, bounds)` | `Point` | Runs `pointer - grab`, then `snap`, then `bounds` (edge clamps can sit off-grid). |
| `canvas_world_position(pointer, grab, viewport, snap, bounds)` | `CanvasPlacement` | Converts `pointer` and `grab` through `viewport` first, then runs `canvas_position`; returns `CanvasPlacement { pointer, position }` in world units. |
| `canvas_keyboard_pointer(policy, element)` | `Point` | Resolves keyboard drop pointer from policy and core-supplied zone-local point. |
| `client_to_canvas(client, canvas_rect)` | `Point` | `client - canvas_rect.origin()`. |
| `canvas_to_client(point, canvas_rect)` | `Point` | Converts canvas-local point back to viewport coordinates. |

## Pan and zoom: `CanvasViewport`

Pure screen/world transform in `dioxus_dnd::core`: `CanvasViewport { pan: Point, zoom: f64 }`
(`Default`: `(0, 0)`, `1.0`; `CanvasViewport::new(pan, zoom)`). Non-finite or `<= 0` `zoom` is
treated as `1.0`.

| Function / Method | Returns | Formula / Behavior |
|---|---|---|
| `screen_to_world(point, viewport)` | `Point` | `(point - pan) / zoom`. |
| `world_to_screen(point, viewport)` | `Point` | `point * zoom + pan`. |
| `screen_delta_to_world(delta, viewport)` | `Point` | `delta / zoom` (ignores `pan`). |
| `world_delta_to_screen(delta, viewport)` | `Point` | `delta * zoom`. |
| `CanvasViewport::zoom_at(at, zoom, min, max)` | `CanvasViewport` | Zooms about screen/local point `at` (clamped to `min..=max` first), keeping the world point under `at` fixed. |
| `CanvasViewport::clamped_zoom(min, max)` | `CanvasViewport` | Clamps `zoom` into `min..=max` (invalid `min` -> `0.0`; invalid `max` -> unclamped). |

## Modifier chains: `apply_modifiers`

Pure composable `Point -> Point` constraints in `dioxus_dnd::core`: `apply_modifiers(chain, p, ctx)`
runs a slice in order; `DragModifier::apply(p, &ctx)` runs one.

```rust
use dioxus_dnd::core::apply_modifiers;
use dioxus_dnd::prelude::*;

let ctx = ModifierCtx::new()
    .with_container(Rect::new(0.0, 0.0, 400.0, 300.0))
    .with_element(Rect::new(0.0, 0.0, 40.0, 40.0));
let chain = [
    DragModifier::RestrictToAxis(Axis::Vertical),
    DragModifier::Snap { x: 8.0, y: 8.0 },
    DragModifier::KeepInside,
];
let p = apply_modifiers(&chain, Point::new(123.0, 999.0), &ctx);
assert_eq!((p.x, p.y), (0.0, 260.0));
```

- `ModifierCtx` (non-exhaustive): build with `ModifierCtx::new()`, `.with_container(Rect)`,
  `.with_element(Rect)`, `.with_origin(Point)`, and `.with_viewport(Size)`.
  `DragOverlay { modifiers }` auto-populates all four (`origin`, `element`, `container`, `viewport`)
  in DPI-scaled CSS px, gating `origin` and `container` to the drag's origin window (and caching
  `container` across drop-settle if the source zone unmounts).
- `DragModifier::RestrictToAxis(Axis)`: allows movement only along `Axis::Horizontal` or
  `Axis::Vertical`, locking the orthogonal coordinate to `ModifierCtx::origin` (or `0.0` when
  `origin` is `None`).
- `DragModifier::Snap { x, y }`: per-axis grid snap (`<= 0` leaves axis unchanged).
- `DragModifier::KeepInside`: clamps `element` inside `container` (no-op if either is `None`;
  oversized element pins to container origin). Order matters: snap before `KeepInside` lets clamp
  win at edges; snap after stays on-grid but may overflow.
- `DragModifier::KeepInsideWindow`: clamps `element` (or point if `element` is `None`) inside the
  viewport `[0..viewport.width, 0..viewport.height]` using `ModifierCtx::viewport`.
- `DragModifier::Custom(fn(Point, &ModifierCtx) -> Point)`: pure custom constraint function.

## Related references

- `Point`, `Rect`, `ZoneId`, context, registry: [docs/api/core.md](core.md)
- `Draggable`, `DropZone`, `DropOutcome`: [docs/api/drag-and-drop.md](drag-and-drop.md)
- Native file/external drops: [docs/api/file-drops.md](file-drops.md),
  [docs/api/external-content.md](external-content.md)
