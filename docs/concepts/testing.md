# Testing

Because the drag state machine runs over plain Rust signals, `dioxus_dnd::test` drives full
pick-up, hover, and drop arcs headlessly inside a `VirtualDom` in microseconds - no browser needed.

API reference: [api/testing.md](../api/testing.md).
Working suites: `tests/runtime.rs` (single-window), `tests/multiwindow.rs` (cross-window), and
`tests/browser/` (Playwright over `examples/regressions.rs`).

## The mental model

- Mount `DragSimProbe<T>` inside `DndProvider<T>` (renders nothing; captures the provider's world).
- Call `drag_sim::<T>()` to get a `Copy` `DragSim<T>` handle that drives the production delivery
  path: `accepts` filters, exact-hit/48px near-miss snap, closest-edge enrichment, and `on_drop`.
- Supply deterministic headless layout with `sim.place(&dom, zone_id, rect)`.

## Worked example

```rust,ignore
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, rerender, DragSimProbe};

fn test_app() -> Element {
    rsx! { DndProvider::<Card> { DragSimProbe::<Card> {} Shelves {} } }
}

let mut dom = VirtualDom::new(test_app);
dom.rebuild_in_place();
let mut sim = drag_sim::<Card>();

sim.place(&dom, READING, Rect::new(0.0, 0.0, 200.0, 80.0));
sim.place(&dom, FINISHED, Rect::new(0.0, 100.0, 200.0, 80.0));

sim.pick_up_from(&dom, card.clone(), Some(READING));
sim.move_to(&dom, Point::new(100.0, 140.0));
assert_eq!(sim.over(&dom), Some(FINISHED));

rerender(&mut dom);
assert!(dioxus_ssr::render(&dom).contains("data-over"));

assert_eq!(sim.release(&dom), Some(FINISHED)); // runs on_drop; None if cancelled
```

## Helpers, markup assertions, multi-window, and browsers

- **One-line arcs & modifiers:** `simulate_drag(&mut dom, payload, from, &[points...])` runs
  pickup, moves (with rerenders), and release in one call. Use `release_as(&dom, DropEffect::Copy)`
  to test modifier-key drops.
- **Inspecting state & markup:** Query `over`, `dragging`, `payload`, `announcement`, and
  `completions` directly, or call `rerender(&mut dom)` then assert on `dioxus_ssr::render(&dom)`
  (add `dioxus-ssr = "=0.8.0-alpha.1"` as a dev-dependency).
- **Cross-window tests:** Share a `DndWorld` via `with_root_context` across multiple `VirtualDom`s,
  feed window geometry, and register foreign rects with `sim.place_in(&dom, window_key, zone, rect)`
  (see `tests/multiwindow.rs`).
- **What still needs a browser:** Pointer capture, auto-scroll, and live DOM re-measure are covered
  by Playwright (`npm ci && npm run test:web`), while `cargo test` covers app logic.

## Gotchas

- **Last probe wins.** Probes register per `T` per thread; in multi-window tests, mount the probe
  in the window you drive (or mount it last).
- **Call `rerender(&mut dom)` before SSR assertions.** State queries are live immediately, but
  rendered markup updates only after flushing.
- **Call `place` after `rebuild_in_place`.** `place` panics on unregistered zones; dynamically
  mounted rows (e.g. virtualized lists) must be placed after they mount.
- **No automatic re-measure.** If test layout moves, call `place` again.
- **Bind `let mut sim`.** Gesture methods take `&mut self` (`DragSim` is `Copy`).

## Related

- [Drag and drop](drag-and-drop.md): components and `data-*` attributes under test.
- [Multi-window desktop drags](multi-window.md): cross-window worlds simulated by `DragSim`.
- [Accessibility](accessibility.md): announcements checked via `sim.announcement`.
- [Debugging](debugging.md): inspecting live registry state when a test fails.
