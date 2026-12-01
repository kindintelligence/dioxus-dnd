# Debugging API reference

**Dev-only** drag-and-drop inspector: `DndDebugOverlay` draws every zone registered in a provider
as a tinted, labeled outline pinned over the page.

Concept guide: [docs/concepts/debugging.md](../concepts/debugging.md). Unstyled, unlocalized debug
chrome; gate out of release builds:

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card(u32);

#[component]
fn App() -> Element {
    rsx! {
        DndProvider::<Card> {
            if cfg!(debug_assertions) {
                DndDebugOverlay::<Card> {}
            }
            div { "Board" }
        }
    }
}
```

## `DndDebugOverlay`

Render one per `DndProvider<T>` (anywhere inside). Draws directly from the registry as a
click-through (`pointer-events: none`, `z-index: 9998`) fixed overlay, so missing or misplaced
outlines match hit-testing. Prop: `phantom: PhantomData<T>` (default `PhantomData`, internal
marker; write `DndDebugOverlay::<Card> {}`).

| Data attribute | Where |
|---|---|
| `data-dnd-debug="true"` | Fixed full-viewport root. |
| `data-debug-zone="{id}"` | Each drawn zone outline. |
| `data-over="true"` | Hovered zone outline. |
| `data-accepts="true" \| "false"` | Every outline during a drag; absent when idle. |
| `data-debug-status="true"` | Status chip. |

- **Outlines & tags:** Stable color-wheel tint per zone id; tag shows `label` (or `zone`) and id.
  Unmeasured zones draw no outline and are counted in the status chip.
- **Acceptance & hover:** Mid-drag evaluates each zone's `accepts` (rejecting zones dim, dashed
  border, `- rejects`); hovered zone fills (`- over`) for pointer, keyboard, and cross-window
  `DndWorld` drags ([docs/api/multi-window.md](multi-window.md)).
- **Status chip:** Idle: `12 zones (0 unmeasured) - idle`; dragging: `dragging - over zone 7` or
  `dragging - over nothing`.
- **Measurement:** Re-measures when the zone set or DOM handles change (subscribes to a revision
  ignoring rect writes to prevent loops). Idle outlines can lag scroll/resize until next drag start.

## Where the rest lives

Registry (`records`, `refresh_rects`, `ZoneRecord`): [docs/api/core.md](core.md). Headless CI:
[docs/api/testing.md](testing.md). Multiple payload worlds:
[docs/api/mixing-payload-types.md](mixing-payload-types.md).
