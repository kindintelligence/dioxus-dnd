# Drag and drop

The core pattern: a `Draggable` you pick up, a `DropZone` that receives it, and a typed payload
moving between them. Sortable lists, boards, trees, and canvases all build on these pieces.

API reference: [api/drag-and-drop.md](../api/drag-and-drop.md).
Live demo: [Reading list](https://kindintelligence.github.io/dioxus-dnd/reading-list)

## Mental model

`DndProvider<T>` creates a drag world backed by `Store<DragState<T>>` in Dioxus context for any
`T: Clone + PartialEq` - no serialization or `DataTransfer`. `Draggable<T>` pushes its `payload` on
pickup; `DropZone<T>` receives `DropOutcome<T>` in `on_drop`. The compiler ensures `Draggable<Card>`
only lands on `DropZone<Card>`. Need multiple types? See
[Mixing payload types](mixing-payload-types.md).

## Worked example

```rust,ignore
#[derive(Clone, PartialEq)]
struct Card { id: u32, title: String }

#[component]
fn App() -> Element {
    rsx! {
        DndProvider::<Card> {
            Draggable::<Card> {
                payload: Card { id: 1, title: "hello".into() },
                label: "hello",
                "Drag me"
            }
            DropZone::<Card> {
                label: "Archive",
                accepts: move |c: Card| c.id != 0,
                on_drop: move |o: DropOutcome<Card>| tracing::info!("card {}", o.payload.id),
                "Drop here"
            }
            DragOverlay::<Card> { settle: SettleConfig::default(), match_source: true, GhostCard {} }
        }
    }
}
```

## Core capabilities

- **`DropOutcome<T>`:** Delivers `payload`, `from` (`Draggable::zone`), `to`, `effect`
  ([Drop effects](drop-effects.md)), `mode` (`Pointer(PointerKind)`/`Keyboard`),
  `client`/`element`/`grab` coordinates (`element - grab` is top-left placement), and `edge`.
- **`accepts`:** Cheap, pure payload filter evaluated on hover and delivery. Rejecting zones never
  highlight, skip keyboard nav, and fall through to acceptable zones beneath.
- **Insertion edges:** Pass `edge: EdgeSet::Vertical` (or `Horizontal`) for live `data-edge` hover
  attributes and `DropOutcome::edge` (always `None` for keyboard drops; treat as append).
- **Drag ghost:** Sources stay put with `data-dragging`. Add `DragOverlay<T>` for a floating ghost
  (`settle: SettleConfig::default()` glides into target, `match_source: true` matches source rect;
  automatically skipped during `DragMode::Keyboard`).
- **Built-in defaults:** Keyboard drag (Space/Enter, arrows, Escape), scroll-friendly touch
  ([Touch and input](touch-and-input.md)), 8px click `activation` distance, 48px near-miss snap
  with re-measure retry, and automatic nested zone hierarchy.

## Gotchas

- **Keep explicit `ZoneId`s below `2^32`:** Auto-generated ids start at `2^32`.
- **Wrapper div is real:** Forwarded `class`/`style` targets the wrapper `div`, not nested children
  ([Styling](styling.md)).
- **Set `zone` to populate `from`:** `DropOutcome::from` is `None` unless `Draggable` sets `zone`.
- **Mount one `LiveRegion` per provider:** Without it, keyboard drags work silently
  ([Accessibility](accessibility.md)).
- **Overlaps follow registry order, not paint order:** Later acceptable records win regardless of
  CSS `z-index`, stacking contexts, or portals; replacing a same-id record keeps its slot.

## Related

- [Architecture](architecture.md), [Styling](styling.md), [Sortable lists](sortable-lists.md),
  [Boards](boards.md), [Trees](trees.md), [Canvas](canvas.md).
