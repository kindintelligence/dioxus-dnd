# Animation

Drag and drop uses motion in three places: drop-settle, reorder glide, and cancel snap-back. Only
the reorder glide needs a component from this module: `FlipItem`.

API reference: [api/animation.md](../api/animation.md). Live demo:
[Menu](https://kindintelligence.github.io/dioxus-dnd/menu).

## Mental model

`FlipItem` runs FLIP (First, Last, Invert, Play) on a wrapped node with no `DndProvider`: it caches
the previous rect, measures the new layout after an `epoch` bump, instantly transforms back to the
old spot, then releases with an armed CSS transition. Bump `epoch` on any order change (drag
reorders, filters, sorts, insertions); survivors that moved glide, stationary items stay inert.

## Worked example

Stable identity keys plus one `epoch` bump per change is the entire integration (for `SortableList`,
bump `epoch += 1` inside `on_sort`):

```rust,ignore
let mut tiles = use_signal(|| (1..=6).collect::<Vec<u32>>());
let mut epoch = use_signal(|| 0usize);

rsx! {
    button { onclick: move |_| { tiles.write().rotate_left(1); epoch += 1; }, "Shuffle" }
    div { class: "grid grid-cols-6 gap-2",
        for n in tiles.read().iter().copied() {
            FlipItem { key: "{n}", epoch: epoch(), Tile { n } }
        }
    }
}
```

## Glide paths, reduced motion, and other animations

- **With `web` feature:** Writes the inverted transform synchronously on the DOM, forces a layout
  flush, and transitions on the compositor without paint races.
- **Without `web` feature:** Uses an **experimental** two-render fallback dependent on paint timing
  between commits; validate in your target renderer and tune `duration`.
- **Reduced motion:** `FlipItem` marks its wrapper `data-dnd-motion` and ships a
  `prefers-reduced-motion: reduce` override so glides snap automatically; add `data-dnd-motion` to
  opt your own animations in ([Accessibility](accessibility.md)).
- **Drop-settle and snap-back:** Set `settle: SettleConfig::default()` on `DragOverlay` with
  `SettleSlot` on landed items ([api/drag-and-drop.md](../api/drag-and-drop.md)). For cancel
  snap-back, add CSS `transition: transform 150ms ease` to the overlay child and transition
  `data-dragging` styles.

## Gotchas

- **Key by identity, never by position:** Positional keys reuse nodes in place, leaving no move to
  measure.
- **Entering items do not animate:** Only surviving nodes that moved glide; add your own enter
  transition for new items.
- **Do not fight the inline `transform`:** `FlipItem` owns its wrapper's inline `transform` and
  `transition`; keep drop-completion effects shadow- or color-only.
- **Enable `web` for web builds:** Avoids the timing-dependent fallback path.

## Related

- [Drag and drop](drag-and-drop.md), [Sortable lists](sortable-lists.md),
  [Accessibility](accessibility.md).
