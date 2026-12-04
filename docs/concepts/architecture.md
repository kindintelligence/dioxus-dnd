# Architecture

`DndProvider<T>` composes three public layers - a reactive state store, a zone registry, and a pure
gesture state machine. `Draggable` and `DropZone` consume those layers directly, so custom
components can build on the exact same primitives.

API reference: [api/core.md](../api/core.md).
Live demos: [Archive](https://kindintelligence.github.io/dioxus-dnd/archive) (live registry census
over 10,000 virtualized rows) and [Standup](https://kindintelligence.github.io/dioxus-dnd/standup)
(dual-world custom target).

## The mental model

- **State store (`DndContext<T>` via `use_dnd`):** A `Copy` handle over `Store<DragState<T>>` plus a
  private sidecar for sessions, live effect, and rejection. The drag phase (idle, dragging,
  settling, with the identity tokens minted for it) is one private field of that store: every
  handle over the store, and a multi-window `DndWorld`, reads it rather than keeping a copy, and
  only `DndContext` methods move it. Payloads travel as plain `Clone` Rust values. Per-field lenses
  keep updates granular: `dnd.over()` reruns only on hover changes, while `dnd.pointer()` reruns
  per pointer move (for overlays).
- **Zone registry (`ZoneRegistry<T>` via `use_zone_registry`):** Tracks mounted drop zones only,
  unmounting them on drop so virtualized lists stay small. Powers pointer hit-testing
  (`resolve_hover`, `resolve`, raw `hit_test`) and spatial keyboard navigation (`step_zone`,
  top-to-bottom then reading order, mirrored under `Direction::Rtl`). Cached rects measure fresh at
  pickup and re-measure on `RectRefresh` (`use_rect_refresh`, pinged by `AutoScroll`), re-resolving
  hover once measurement settles.
- **Gesture machine (`core::machine`):** Pure `transition`/`transition_with` functions over `Idle`,
  `Pressed`, and `Dragging` with `Promotion::Distance` (mouse/pen/immediate touch) and
  `Promotion::HoldOrSideways` (`TouchSense::Auto`). Native HTML5 drag events are reserved strictly
  for OS boundaries (files, external content, drag-out).

## Callback boundaries are generation boundaries

Drop delivery crosses synchronous user callbacks (`on_drop`, source completion, and cleanup) that
may unmount participants or start replacement drag N+1 before drag N returns. Protocol rules:

1. Commit N's source result before calling receiver code so a reentrant `begin_from` for N+1 mints a
   fresh world generation and refuses N's committed session.
2. Take N's completion slot before invoking its source callback so reentrancy cannot run it twice.
3. After user code returns, re-read source-session ownership and live dragging state before clearing
   metadata; never clear shared state from a pre-callback observation.
4. Host poller and release legs capture `(world generation, source session)` and revalidate both
   immediately before acting; never treat `session: None` alone as authority.

## Worked example: custom drop zone

```rust,ignore
#[component]
fn TrashZone(on_trash: EventHandler<DropOutcome<Card>>) -> Element {
    let dnd = use_dnd::<Card>();
    let mut registry = use_zone_registry::<Card>();
    let id = use_zone_id();
    let reg = use_hook(|| {
        let mut rec = ZoneRecord::new(id, Callback::new(move |o| on_trash.call(o)));
        rec.label = Some("Trash".into());
        registry.register(rec)
    });
    // Unregister this registration, not the id: a remounted zone may have
    // re-registered the same id before this drop runs.
    use_drop(move || registry.unregister_registration(reg));
    let cls = if dnd.over() == Some(id) { "hot" } else if dnd.dragging() { "armed" } else { "" };
    rsx! {
        div {
            onmounted: move |evt| {
                let m = evt.data();
                registry.set_mounted(reg, m.clone());
                spawn(async move {
                    if let Ok(r) = m.get_client_rect().await {
                        let rect = Rect::from(r);
                        registry.set_rect_if_present(reg, rect);
                    }
                });
            },
            class: "trash {cls}",
            "Trash"
        }
    }
}
```

## Gotchas

- **`records()` subscribes; id lookups peek.** Use `get`, `cached_rect`, and `mounted_handle` in hot
  components; reserve `records()` for devtools.
- **`dragging()` is false while settling.** During the drop-settle glide `payload()` stays readable
  for the ghost, while zones unlight; check `settling()` if you need both.
- **Match `non_exhaustive` enums openly.** `DragMode`, `PointerKind`, and `GestureEvent` can gain
  variants.
- **Explicit IDs are type-enforced below `2^32`.** `ZoneId::new(u32)` and `DragId::new(u32)` (or
  `try_new(u64)`) keep user-owned ids strictly below `2^32`, while `::auto()` ids start at `2^32`
  (`is_auto()` / `as_u64()`), so explicit and automatic ids can never collide.
- **Prefer headless hooks over manual registry wiring.** For custom elements without a wrapper, use
  `use_drop_zone_attrs` / `use_draggable_attrs` rather than hand-registering `ZoneRecord`s.
- **Large jumps to `(0, 0)` are ignored.** `update_pointer` drops exact `(0, 0)` jumps exceeding
  256 CSS px from the previous sample to filter synthetic webview artifacts.

## Related

- [Drag and drop](drag-and-drop.md): components built on these layers.
- [Virtualized lists](virtualized-lists.md): mount-and-measure registry scaling.
- [Multi-window desktop drags](multi-window.md): sharing a world across windows.
- [Testing](testing.md): headless `DragSim` over the same production layers.
- [Debugging](debugging.md): live registry overlay.
