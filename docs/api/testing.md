# Testing API reference

Headless test driver for drag-and-drop in CI: `DragSimProbe` captures a provider's drag world and
`DragSim` drives pointer gestures through the production delivery path inside a `VirtualDom`.

Concept guide: [docs/concepts/testing.md](../concepts/testing.md).

```rust
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, DragSimProbe};

const SHELF: ZoneId = ZoneId::new(1);

#[derive(Clone, PartialEq)]
struct Card(u32);

fn test_app() -> Element {
    rsx! {
        DndProvider::<Card> {
            DragSimProbe::<Card> {}
            DropZone::<Card> {
                id: SHELF,
                on_drop: move |_o: DropOutcome<Card>| {},
                "Shelf"
            }
        }
    }
}

let mut dom = VirtualDom::new(test_app);
dom.rebuild_in_place();
let mut sim = drag_sim::<Card>();

sim.place(&dom, SHELF, Rect::new(0.0, 100.0, 200.0, 80.0));
sim.pick_up(&dom, Card(1));
sim.move_to(&dom, Point::new(100.0, 140.0));
assert_eq!(sim.over(&dom), Some(SHELF));
rerender(&mut dom);
assert!(dioxus_ssr::render(&dom).contains("data-over"));
assert_eq!(sim.release(&dom), Some(SHELF));
```

## `DragSimProbe`

Mount inside the `DndProvider<T>` under test to capture a `DragSim<T>` (renders nothing). Retrieve
it with `drag_sim::<T>()` after `rebuild_in_place`.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `phantom` | `PhantomData<T>` | default | Internal type marker; never set this. |

Handles live in a thread-local slot keyed by `T` (most recently mounted probe wins). In
multi-window tests with two providers of the same `T`, mount the probe in the `VirtualDom` you
intend to drive, or mount it last.

## `DragSim`

Headless driver for one provider (`Copy`, `Clone`; bind `let mut sim` for gesture methods). Every
method takes `&VirtualDom` to run inside its runtime; call `rerender` before markup assertions.
Drags start at the coordinate origin with zero grab offset and a `Move` base effect.

| Method | Returns | What it does |
|---|---|---|
| `place(&dom, zone, rect)` | `()` | Set `zone`'s client `Rect` (stand-in for layout). Panics if unregistered. |
| `place_in(&dom, window, zone, rect)` | `()` | Set a zone's `Rect` (in **that window's** client px) in another joined window. Panics if no world, unknown window, or unregistered zone. |
| `pick_up(&dom, payload)` | `()` | Start a pointer drag carrying `payload` with no source zone. |
| `pick_up_from(&dom, payload, from)` | `()` | Start a pointer drag reporting `from: Option<ZoneId>` in `DropOutcome::from`. |
| `move_to(&dom, point)` | `()` | Update pointer position and hit-test placed rects (same logic as `pointermove`). |
| `release(&dom)` | `Option<ZoneId>` | Release at current point with `Move` effect; returns receiving zone or `None` on cancel. |
| `release_as(&dom, effect)` | `Option<ZoneId>` | Release with an explicit `DropEffect` (e.g. `DropEffect::Copy`). |
| `cancel(&dom)` | `()` | Abort the drag (like Escape or pointer cancel). |
| `over(&dom)` | `Option<ZoneId>` | Currently hovered zone. |
| `dragging(&dom)` | `bool` | Whether a drag is in flight. |
| `payload(&dom)` | `Option<T>` | In-flight payload, if any. |
| `announcement(&dom)` | `String` | Latest screen-reader announcement. |
| `completions(&dom)` | `Vec<DragCompletion>` | Exactly-once source completions (`Dropped` or `Cancelled(CancelReason)`), matching `Draggable::on_drag_end`. |
| `window_key()` | `Option<WindowKey>` | `WindowKey` this provider joined its world under, if any. |

Behavior notes:

- **Release semantics:** Runs the production delivery path (acceptance filters, `DropOutcome`,
  closest-edge enrichment, settle routing). Last acceptable exact hit in registry order wins
  (rejecting overlaps skipped); else snaps to closest acceptable zone within 48px, else cancels
  (`None`).
- **Not simulated:** Pointer capture, auto-scroll, and pre-snap DOM re-measure (covered by the
  Playwright suite).
- **Cross-window (`DndWorld`):** `pick_up` anchors to this sim's window. `move_to` resolves via the
  world first (hit in any joined window wins; inside a foreign window outside its zones clears
  hover; unresolved falls back to local registry). Foreign-window `release` delivers there with
  48px snap in target-window CSS px. Share a `DndWorld` via `with_root_context` across per-window
  `VirtualDom`s, feed window geometry, use `place_in`, and `rerender` each dom (see
  `tests/multiwindow.rs` and [docs/api/multi-window.md](multi-window.md)).

## Functions

| Function | Signature | What it does |
|---|---|---|
| `drag_sim` | `pub fn drag_sim<T: Clone + PartialEq + 'static>() -> DragSim<T>` | Returns the handle captured by the most recent `DragSimProbe<T>`. Panics if none mounted after `rebuild_in_place`. |
| `rerender` | `pub fn rerender(dom: &mut VirtualDom)` | Flushes pending reactivity so markup assertions (`dioxus_ssr::render`) see simulated state. |
| `simulate_drag` | `pub fn simulate_drag<T: Clone + PartialEq + 'static>(dom: &mut VirtualDom, payload: T, from: Option<ZoneId>, path: &[Point]) -> Option<ZoneId>` | Picks up `payload` (from `from`), moves through `path` (re-rendering between steps), and releases at the last point (or pickup point if `path` is empty). Requires a mounted `DragSimProbe<T>`. |

## Where the rest lives

`Point`, `Rect`, `ZoneId`, `WindowKey`, registry: [docs/api/core.md](core.md). `DropEffect`:
[docs/api/drop-effects.md](drop-effects.md). `DndWorld` and window geometry:
[docs/api/multi-window.md](multi-window.md). `DropOutcome`:
[docs/api/drag-and-drop.md](drag-and-drop.md).
