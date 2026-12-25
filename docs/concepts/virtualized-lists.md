# Virtualized lists

Windowed lists mount only the visible slice of rows, so drop zones constantly appear and disappear.
No special virtualization mode is needed: rows are plain `DropZone`s, and the zone registry absorbs
the churn.

API reference: registry section of [api/core.md](../api/core.md).
Live demo: [Archive](https://kindintelligence.github.io/dioxus-dnd/archive) (10,000 rows)

## Mental model

- **Mount-time measurement:** Every `DropZone` registers and measures on mount, so rows entering
  mid-drag are immediately hit-testable even though they missed pickup.
- **Automatic cleanup:** Unmounting unregisters the zone via `use_drop`.
- **Stable index-derived ids:** Assign `ZoneId::new(BASE + ix as u32)` (type-enforced in the `u32`
  range below the `2^32` auto-id floor) and `key: "{ix}"` so recycled rows replace registrations in
  place and handlers write straight to `ix`.

## Worked example

```rust,ignore
AutoScroll {
    style: "height: 420px; overflow-y: auto;",
    on_scroll: move |offset: Point| scroll_top.set(offset.y),
    div { style: "position: relative; height: {ROWS as f64 * ROW_H}px;",
        div {
            style: "position: absolute; top: 0; width: 100%;
                    transform: translateY({first as f64 * ROW_H}px);",
            for ix in first..last {
                DropZone::<Tag> {
                    key: "{ix}", id: ZoneId::new(BASE + ix as u32),
                    label: format!("Record {}", ix + 1),
                    on_drop: move |o: DropOutcome<Tag>| tag_row(ix, o.payload),
                    "aria-setsize": "{ROWS}", "aria-posinset": "{ix + 1}",
                    div { onvisible: move |evt| resync_window(ix, evt), Row { ix } }
                }
            }
        }
    }
}
```

## Scrolling, sentinels, and ARIA

- **Windowing signal:** `AutoScroll::on_scroll` listens directly to native `onscroll` (`ScrollData`)
  across wheel, scrollbar drag, touch, keyboard, programmatic, and edge auto-scroll movement. Keep
  an overscan buffer on both sides so rows mount before scrolling into view; row `onvisible`
  sentinels remain an optional alternative for custom non-`AutoScroll` containers.
- **Mid-drag scrolling:** `AutoScroll` fires `on_scroll` to re-slice and pings the rect-refresh
  channel so mounted zones re-measure; custom scroll surfaces should call
  `use_rect_refresh().refresh_all()` ([Auto-scroll](autoscroll.md)).
- **Screen-reader position:** Forward `aria-setsize` and `aria-posinset` alongside `label` and
  `role: "list"` / `role: "listitem"` ([Accessibility](accessibility.md)).

## Virtualized sortable lists

To reorder rows inside a windowed list rather than only dropping onto them, pair `SortableProvider`
and `SortableGroup` with `SortableItem`:

- **Full-list `position`:** Pass the row's index in the full backing `Vec` (`position: ix`, not
  `ix - first`) and key by stable item identity (`key: "{item.id}"`) so `ReorderEvent` resolves
  exact before/after placements across slices.
- **Ghost survival across slices:** Mount `SortableOverlay<K>` at the provider level. `SortableItem`
  drags stay live in `DndContext` even if auto-scroll moves the origin slice off-screen and unmounts
  the source row (`CancelReason::SourceUnmounted` fires only if a gesture was still unpromoted).
- **Late-measured `live_preview`:** When `SortableGroup { live_preview: true }` scrolls mid-drag,
  newly mounted `SortableItem`s measure on mount and automatically backfill into layout projection.

## Gotchas

- **Keyboard drags reach mounted rows only:** Scroll the target slice into view before picking up.
- **Auto ids break recycling:** Derive explicit `ZoneId`s from the row index.
- **Key rows by index:** `key: "{ix}"` aligns remounts with zone replacement.
- **`onvisible` is edge-triggered:** Never shrink the overscan buffer to zero.

## Related

- [Auto-scroll](autoscroll.md), [Drag and drop](drag-and-drop.md),
  [Architecture](architecture.md), [Accessibility](accessibility.md).
