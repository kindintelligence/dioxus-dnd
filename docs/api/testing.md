# Testing API reference

Headless test driver for drag-and-drop in CI: `DragSimProbe` and `DragSim` drive pointer drags and
keyboard drags through the production delivery path inside a `VirtualDom`, while `SortSimProbe` and
`SortSim` drive `on_sort` callbacks on `SortableList` and `SortableGrid`.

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
| `zone_by_label(&dom, label)` | `Option<ZoneId>` | Look up the first registered zone matching `label`. |
| `place_by_label(&dom, label, rect)` | `ZoneId` | Place the first registered zone matching `label` and return its `ZoneId` (useful for auto-id zones). Panics listing registered labels if missing. |
| `auto_layout_vertical(&dom, item_size, gap)` | `Vec<(ZoneId, Rect)>` | Flat-stack every registered zone vertically from `(0, 0)` with pitch `item_size.height + gap` (flattens nested containers; use `place` / `place_by_label` for hierarchies). |
| `auto_layout_horizontal(&dom, item_size, gap)` | `Vec<(ZoneId, Rect)>` | Flat-stack every registered zone horizontally from `(0, 0)` with pitch `item_size.width + gap` (flattens nested containers; use `place` / `place_by_label` for hierarchies). |
| `place_in(&dom, window, zone, rect)` | `()` | Set a zone's `Rect` (in **that window's** client px) in another joined window. Panics if no world, unknown window, or unregistered zone. |
| `pick_up(&dom, payload)` | `()` | Start a pointer drag carrying `payload` with no source zone. |
| `pick_up_from(&dom, payload, from)` | `()` | Start a pointer drag reporting `from: Option<ZoneId>` in `DropOutcome::from`. |
| `move_to(&dom, point)` | `()` | Update pointer position and hit-test placed rects (same logic as `pointermove`). |
| `release(&dom)` | `Option<ZoneId>` | Release at current point with `Move` effect; returns receiving zone or `None` on cancel. |
| `release_as(&dom, effect)` | `Option<ZoneId>` | Release with an explicit `DropEffect` (e.g. `DropEffect::Copy`). |
| `cancel(&dom)` | `()` | Abort the drag (like Escape or pointer cancel). |
| `pick_up_keyboard(&dom, payload, from)` | `()` | Start a `DragMode::Keyboard` drag announcing the default item label. |
| `pick_up_keyboard_labeled(&dom, payload, from, label)` | `()` | Start a `DragMode::Keyboard` drag announcing `label` (or default item label when `None`). |
| `pick_up_keyboard_as(&dom, payload, from, effect, label)` | `()` | Start a `DragMode::Keyboard` drag with an explicit base `DropEffect` and optional label. |
| `key_next(&dom)` / `key_prev(&dom)` | `Option<ZoneId>` | Step keyboard hover to next/previous acceptable sibling zone (`ArrowDown`/`ArrowUp`). |
| `key_descend(&dom)` / `key_ascend(&dom)` | `Option<ZoneId>` | Descend to first acceptable child / ascend to parent zone (`ArrowRight`/`ArrowLeft`, mirrored under RTL). |
| `drop_keyboard(&dom)` | `Option<ZoneId>` | Drop keyboard drag onto hovered zone (or first acceptable zone in spatial order), mirroring `Enter`/`Space`. |
| `cancel_keyboard(&dom)` | `()` | Cancel active keyboard drag with `CancelReason::User` and announce cancellation (`Escape`). |
| `claim_refocus(&dom, &payload)` | `bool` | Consume a pending post-keyboard-drop refocus request for `payload` (mirrors `DndContext::claim_refocus`). |
| `over(&dom)` | `Option<ZoneId>` | Currently hovered zone. |
| `dragging(&dom)` | `bool` | Whether a drag is in flight. |
| `payload(&dom)` | `Option<T>` | In-flight payload, if any. |
| `announcement(&dom)` | `String` | Latest screen-reader announcement. |
| `completions(&dom)` | `Vec<DragCompletion>` | Exactly-once source completions (`Dropped` or `Cancelled(CancelReason)`), matching `Draggable::on_drag_end`. |
| `window_key()` | `Option<WindowKey>` | `WindowKey` this provider joined its world under, if any. |

Behavior notes:

- **Release semantics:** Runs the production delivery path (acceptance filters, `DropOutcome`,
  closest-edge enrichment, settle routing) using the provider's configured `ReleasePolicy`
  (`collision` detector, zone `priority` before score and registration order, rejecting zones
  skipped, and `recovery_radius` near-miss snap defaulting to 48px), returning `None` on cancel.
- **Auto-layout scope:** `auto_layout_vertical` and `auto_layout_horizontal` stack every registered
  zone flatly in registration order, including nested containers; prefer `place` or `place_by_label`
  when testing parent/child hierarchies.
- **Not simulated:** Pointer capture, auto-scroll, and pre-snap DOM re-measure (covered by the
  Playwright suite).
- **Cross-window (`DndWorld`):** `pick_up` anchors to this sim's window. `move_to` resolves via the
  world first (hit in any joined window wins; inside a foreign window outside its zones clears
  hover; unresolved falls back to local registry). Foreign-window `release` resolves against the
  target window's `ReleasePolicy` (`collision`, `priority`, and `recovery_radius` in target-window
  CSS px). Share a `DndWorld` via `with_root_context` across per-window `VirtualDom`s, feed window
  geometry, use `place_in`, and `rerender` each dom (see `tests/multiwindow.rs` and
  [docs/api/multi-window.md](multi-window.md)).

## `SortSimProbe` and `SortSim`

Wrap index-based `SortableList` or `SortableGrid` trees in `SortSimProbe { ... }` to test reorder
wiring headlessly without a browser. Retrieve the driver with `sort_sim()` after `rebuild_in_place`,
or call `simulate_sort(&mut dom, from, to)` directly. `SortSim` validates indices (`from != to` and
in bounds) and invokes `on_sort` directly before calling `rerender` - it tests your app state and
render wiring rather than internal pointer gestures or live-preview mechanics.

| Method | Returns | What it does |
|---|---|---|
| `sort(&mut dom, from, to)` | `bool` | Fire `on_sort` (`from -> to`) on the most recently mounted `SortableList` / `SortableGrid` and call `rerender`; returns `false` when `from == to` or out of bounds. |
| `sort_at(&mut dom, index, from, to)` | `bool` | Fire `on_sort` on the `index`-th mounted list/grid in registration order and call `rerender`. |
| `count(&dom)` | `usize` | Number of mounted `SortableList` / `SortableGrid` instances registered under this probe. |

## Functions

| Function | Signature | What it does |
|---|---|---|
| `drag_sim` | `pub fn drag_sim<T: DndPayload>() -> DragSim<T>` | Returns the handle captured by the most recent `DragSimProbe<T>`. Panics if none mounted after `rebuild_in_place`. |
| `rerender` | `pub fn rerender(dom: &mut VirtualDom)` | Flushes pending reactivity so markup assertions (`dioxus_ssr::render`) see simulated state. |
| `simulate_drag` | `pub fn simulate_drag<T: DndPayload>(dom: &mut VirtualDom, payload: T, from: Option<ZoneId>, path: &[Point]) -> Option<ZoneId>` | Picks up `payload` (from `from`), moves through `path` (re-rendering between steps), and releases at the last point (or pickup point if `path` is empty). Requires a mounted `DragSimProbe<T>`. |
| `sort_sim` | `pub fn sort_sim() -> SortSim` | Returns the handle captured by the most recently mounted `SortSimProbe`. Panics if none mounted. |
| `simulate_sort` | `pub fn simulate_sort(dom: &mut VirtualDom, from: usize, to: usize) -> bool` | Shorthand for `sort_sim().sort(dom, from, to)`. |

## Where the rest lives

`Point`, `Rect`, `ZoneId`, `WindowKey`, registry: [docs/api/core.md](core.md). `DropEffect`:
[docs/api/drop-effects.md](drop-effects.md). `DndWorld` and window geometry:
[docs/api/multi-window.md](multi-window.md). `DropOutcome`:
[docs/api/drag-and-drop.md](drag-and-drop.md).
