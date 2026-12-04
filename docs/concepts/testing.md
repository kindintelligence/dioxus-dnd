# Testing

Because the drag state machine runs over plain Rust signals, `dioxus_dnd::test` drives full
pick-up, hover, and drop arcs headlessly inside a `VirtualDom` in microseconds - no browser needed.

API reference: [api/testing.md](../api/testing.md).
Working suites: `tests/it/` (one integration binary: `runtime.rs` single-window,
`multiwindow.rs` cross-window, and a module per feature), and `tests/browser/` (Playwright over
`examples/regressions.rs`).

## The mental model

- Mount `DragSimProbe<T>` inside `DndProvider<T>` (renders nothing; captures the provider's world).
- Call `drag_sim::<T>()` to get a `Copy` `DragSim<T>` handle that drives the production delivery
  path: `accepts` filters, `ReleasePolicy` collision, `priority`, and recovery
  radius (default 48px), closest-edge enrichment, and `on_drop`.
- Supply deterministic headless layout with `sim.place(&dom, zone_id, rect)`, look up or place
  auto-id zones by label with `sim.zone_by_label` / `sim.place_by_label`, or stack flat zones in
  one call with `sim.auto_layout_vertical` / `sim.auto_layout_horizontal` (note: auto-layout stacks
  every registered zone flatly in registration order, including nested containers, so use `place`
  or `place_by_label` when testing nested hierarchies).

## Worked example

```rust,ignore
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{assert_rendered_cleanly, drag_sim, rerender, DragSimProbe};

fn test_app() -> Element {
    rsx! { DndProvider::<Card> { DragSimProbe::<Card> {} Shelves {} } }
}

let mut dom = VirtualDom::new(test_app);
dom.rebuild_in_place();
assert_rendered_cleanly(&dom); // a component that panicked here would otherwise pass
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

## Helpers, keyboard drags, `SortSim`, and browsers

- **One-line arcs & modifiers:** `simulate_drag(&mut dom, payload, from, &[points...])` runs
  pickup, moves (with rerenders), and release in one call. Use `release_as(&dom, DropEffect::Copy)`
  to test modifier-key drops.
- **Keyboard simulation:** Drive full keyboard arcs with `pick_up_keyboard`,
  `pick_up_keyboard_labeled`, or `pick_up_keyboard_as` (custom `DropEffect` and label), step
  through spatial/nested zones with `key_next`, `key_prev`, `key_descend`, and `key_ascend`, finish
  with `drop_keyboard` or `cancel_keyboard`, and assert post-drop focus handoff with
  `claim_refocus`.
- **Index-based sortables (`SortSim`):** Wrap `SortableList` or `SortableGrid` in `SortSimProbe`,
  retrieve `SortSim` via `sort_sim()`, or call `simulate_sort(&mut dom, from, to)`. Note that
  `SortSim` validates indices and invokes `on_sort` directly (plus `rerender`) - it tests your app
  state and render wiring rather than internal pointer gestures or live-preview mechanics.
- **Inspecting state & markup:** Query `over`, `dragging`, `payload`, `announcement`, and
  `completions` directly, or call `rerender(&mut dom)` then assert on `dioxus_ssr::render(&dom)`
  (add `dioxus-ssr = "=0.8.0-alpha.1"` as a dev-dependency).
- **Cross-window tests:** Share a `DndWorld` via `with_root_context` across multiple `VirtualDom`s,
  feed window geometry, and register foreign rects with `sim.place_in(&dom, window_key, zone, rect)`
  (see `tests/it/multiwindow.rs`).
- **What still needs a browser:** Pointer capture, auto-scroll, and live DOM re-measure are covered
  by Playwright (`npm ci && npm run test:web`), while `cargo test` covers app logic.

## Gotchas

- **A panic inside a component does not fail the test by itself.** Dioxus 0.8 catches it (and an
  `Err` a component returns) in the root `ErrorBoundary`, prints the message, renders nothing for
  that subtree and carries on, so an `assert!` in a component body, or a bug that panics while
  rendering, leaves the test green. Call `assert_rendered_cleanly(&dom)` after `rebuild_in_place`
  and after any render you trigger yourself; `rerender`, `simulate_drag` and `SortSim` already do,
  and `render_error(&dom)` returns the error for a test that expects one. Panics in event handlers,
  effects and spawned tasks are not caught, so they fail the test on their own.
- **Last probe wins.** Probes register per `T` per thread; in multi-window tests, mount the probe
  in the window you drive (or mount it last).
- **Call `rerender(&mut dom)` before SSR assertions.** State queries are live immediately, but
  rendered markup updates only after flushing.
- **Call `place` after `rebuild_in_place`.** `place` panics on unregistered zones; dynamically
  mounted rows (e.g. virtualized lists) must be placed after they mount.
- **Placed rects are the layout.** If test layout moves, call `place` again. A release re-measures
  only zones that carry a mounted element (from a test renderer), and those must agree with what
  you placed.
- **Bind `let mut sim`.** Gesture methods take `&mut self` (`DragSim` is `Copy`).

## Related

- [Drag and drop](drag-and-drop.md): components and `data-*` attributes under test.
- [Multi-window desktop drags](multi-window.md): cross-window worlds simulated by `DragSim`.
- [Accessibility](accessibility.md): announcements checked via `sim.announcement`.
- [Debugging](debugging.md): inspecting live registry state when a test fails.
