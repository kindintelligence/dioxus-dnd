# Auto-scroll

Wrap a scrollable container in `AutoScroll` so drags hovering near its edges scroll hidden content
into view, ramping speed by edge proximity.

API reference: [api/autoscroll.md](../api/autoscroll.md). Live demos:
[Podcast queue](https://kindintelligence.github.io/dioxus-dnd/podcast-queue),
[Archive](https://kindintelligence.github.io/dioxus-dnd/archive)

## Mental model

`AutoScroll` renders an attribute-forwarding `div` (you supply `overflow` CSS) with invisible edge
bands (`threshold` px deep, default 48) on `axis` (default `ScrollAxis::Y`). Inside a band, the
scroll velocity ramps linearly up to `speed` (default `ScrollSpeed::PxPerSecond(900.0)`) via Dioxus
`MountedData` (no JS eval; works on web and desktop).

- **Event-driven:** Native drags feed continuous `dragover`; in-app drags feed `pointermove` gated
  by contact (held mouse buttons or touch/pen pressure) so passive hovering never scrolls. Keyboard
  drags carry no pointer and never auto-scroll.
- **Automatic rect refresh:** Scrolling invalidates cached drop rects. After every performed or
  observed scroll, `AutoScroll` pings the tree's rect-refresh channel so `DropZone`s re-measure and
  sortables re-anchor (free while idle). It joins an ancestor `DndProvider`'s channel or anchors one
  standalone; for custom scroll/layout shifts call `use_rect_refresh().refresh_all()`.

## Worked example

```rust,ignore
AutoScroll {
    class: "max-h-52 overflow-y-auto overscroll-contain rounded-xl",
    SortableList {
        len: rows.read().len(),
        handle: DragHandleMode::Grip(None),
        on_sort: move |ev: SortEvent| apply_sort(&mut rows.write(), ev),
        render: move |ix: usize| rsx! { "{rows.read()[ix]}" },
    }
}
```

## Offsets and external gating

- **`on_scroll`:** Listens directly to native `onscroll` (`ScrollData`) and reports the updated
  `Point` offset after rect refresh across wheel, trackpad, scrollbar drag, touch, keyboard,
  programmatic, and auto-scroll movement (plus any restored initial offset on mount).
- **`trigger` (`AutoScrollTrigger`):** Overrides the default `Auto` contact heuristic. Use
  `Disabled` to suppress pointer scrolling (e.g., during drop-settle), `Active` to scroll on any
  pointer move, or `External(point)` to feed client coordinates from outside DOM events (used by
  multi-window desktop drags).

## Gotchas

- **Overflow CSS is yours:** Without `overflow-y: auto` (or similar), nothing scrolls.
- **Add `overscroll-behavior: contain`:** Edge-scrolling clamps at bounds, but user wheel/touch
  scrolling chains into the page without it.
- **Feed `Active` / `External` live drag state only:** A latched `Active` or retained
  `External(point)` scrolls idle or settling content.
- **Pointer outside means no scroll:** Captured moves outside container bounds (edges inclusive)
  never scroll.
- **Keyboard drags do not auto-scroll:** In virtualized lists, scroll to the target slice first.

## Related

- [Drag and drop](drag-and-drop.md), [Sortable lists](sortable-lists.md),
  [Virtualized lists](virtualized-lists.md), [Multi-window desktop drags](multi-window.md).
