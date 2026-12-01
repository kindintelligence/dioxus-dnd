# Debugging

When a zone ignores a drag or drops miss, inspect what the crate sees rather than the DOM.
`DndDebugOverlay<T>` renders the provider's live zone registry directly over your page.

API reference: [api/debugging.md](../api/debugging.md).
Live demo: [Inspector](https://kindintelligence.github.io/dioxus-dnd/inspector).

## Mental model

Hit-testing, keyboard navigation, and 48px near-miss snapping all read the provider's zone registry
(ids, labels, `accepts` callbacks, and cached rects). `DndDebugOverlay<T>` draws that registry
directly, so missing or offset outlines show the exact geometry hit-testing sees. Render one per
`DndProvider<T>` (in multi-window `DndWorld` setups, hover state also tracks cross-window drags):

```rust,ignore
DndProvider::<Card> {
    if cfg!(debug_assertions) { DndDebugOverlay::<Card> {} }
    // ... your app ...
}
```

## Reading the overlay

- **Idle:** Measured zones draw stable per-id tinted outlines with label + id tags; the corner chip
  reads e.g. `12 zones (0 unmeasured) - idle` (unmeasured zones draw no outline).
- **Mid-drag:** Evaluates `accepts` live. Rejecting zones dim with dashed borders (`- rejects`),
  the hovered zone fills (`- over`, tracking pointer and keyboard drags), and the chip shows
  `dragging - over zone 7` or `dragging - over nothing`.

| You see | Registry cause |
|---|---|
| No outline where a zone should be | Wrong provider/payload type, or still unmeasured (check the chip's unmeasured count). |
| Outline in the wrong place | Stale cached rect; drag start re-measures all zones, so drag to see if it corrects. |
| Zone dims and goes dashed mid-drag | `accepts` returned `false`; never highlights, skips keyboard nav, falls through. |
| Drop lands on an earlier overlapping zone | Later registry record rejected, so release walked backward in registry order (not CSS paint order). |
| `dragging - over nothing` in a gap | Outside all zones; release snaps to closest acceptable zone within 48px or drops unconsumed. |

## Gotchas

- **Click-through (`pointer-events: none`):** Never alters hit-testing, focus, or scrolling.
- **Idle outlines lag scroll/resize:** Cached rects refresh on mount/unmount and every drag start.
- **Fixed at `z-index: 9998`:** Higher modals cover outlines.
- **Gate out of release builds:** Dev-only, unlocalized chrome; wrap in `cfg!(debug_assertions)`.

## Related

- [Testing](testing.md), [Architecture](architecture.md), [Drag and drop](drag-and-drop.md),
  [Mixing payload types](mixing-payload-types.md), [Multi-window desktop drags](multi-window.md).
