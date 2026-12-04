# Drag and drop

The core pattern: a `Draggable` you pick up, a `DropZone` that receives it, and a typed payload
moving between them. Sortable lists, boards, trees, and canvases all build on these pieces.

API reference: [api/drag-and-drop.md](../api/drag-and-drop.md).
Live demo: [Reading list](https://kindintelligence.github.io/dioxus-dnd/reading-list)

## Mental model

`DndProvider<T>` creates a drag world backed by a reactive store in Dioxus context for any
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
                accepts: move |q: DropQuery<Card>| q.payload.id != 0,
                on_drop: move |o: DropOutcome<Card>| tracing::info!("card {}", o.payload.id),
                "Drop here"
            }
            DragOverlay::<Card> {
                settle: SettleConfig::default(),
                match_source: true,
                render: move |c: Card| rsx! { "{c.title}" },
            }
        }
    }
}
```

## Core capabilities

- **`DropOutcome<T>`:** Delivers `payload`, `source` (`Draggable::zone`), `drag_id`, `to`, `effect`
  ([Drop effects](drop-effects.md)), `mode` (`Pointer(PointerKind)`/`Keyboard`),
  `client`/`element`/`grab` coordinates (`element - grab` is top-left placement), and `edge`.
- **`accepts`:** Cheap, pure filter over a `DropQuery<T>` (`payload`, `source` zone,
  `proposed_effect`, `mode`, `drag_id`), evaluated on hover and delivery. Rejecting zones never
  highlight, skip keyboard nav, and fall through to acceptable zones beneath.
- **Insertion edges:** Pass `edge: EdgeSet::Vertical` (or `Horizontal`) for live `data-edge` hover
  attributes and `DropOutcome::edge` (always `None` for keyboard drops; treat as append).
- **Drag ghost:** Sources stay put with `data-dragging`. Add `DragOverlay<T>` for a floating ghost
  (`render: move |p: T| ...` or `render_snapshot` avoids a separate child component,
  `settle: SettleConfig::default()` glides into target, `match_source: true` matches source rect,
  `modifiers` constrains motion; automatically skipped during `DragMode::Keyboard`).
- **Built-in defaults:** Keyboard drag (Space/Enter, arrows, Escape), scroll-friendly touch
  ([Touch and input](touch-and-input.md)), 8px click `activation` distance, 48px near-miss snap
  on freshly measured rects, `data-rejected` feedback on refusing targets, semantic `as_tag: ElementTag`
  wrappers, optional `DndProvider { on_event }`, and automatic nested zone hierarchy.

## Gotchas

- **Explicit `ZoneId`s use `ZoneId::new(u32)` (or `try_new(u64)`):** The type enforces `< 2^32` so
  explicit ids stay disjoint from auto-generated ids (`>= 2^32`).
- **Wrapper elements are real:** Forwarded `class`/`style` targets the wrapper (default `div`; set
  `as_tag: ElementTag` or use `use_drop_zone_attrs` / `use_draggable_attrs` for semantic HTML; see
  [Styling](styling.md)).
- **Set `zone` to populate `source`:** `DropOutcome::source` is `None` unless `Draggable` sets `zone`.
- **Mount one `LiveRegion` per provider:** Without it, keyboard drags work silently
  ([Accessibility](accessibility.md)).
- **Overlaps follow `priority`, then registry order:** Higher `priority` wins first, breaking ties
  by later acceptable registration regardless of CSS `z-index`, stacking contexts, or portals;
  replacing a same-id record keeps its slot.

## Related

- [Architecture](architecture.md), [Styling](styling.md), [Sortable lists](sortable-lists.md),
  [Boards](boards.md), [Trees](trees.md), [Canvas](canvas.md).
