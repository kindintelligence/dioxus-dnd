# Accessibility API reference

Accessibility helpers: `LiveRegion` voices `DndContext` announcements to screen readers, and
`ReorderButtons` provides a no-gesture button-press reordering fallback.

Concept guide: [docs/concepts/accessibility.md](../concepts/accessibility.md). Keyboard dragging
(Space/Enter pick up/drop, arrows choose target, Escape cancel) is built into core `Draggable`; see
[docs/api/drag-and-drop.md](drag-and-drop.md). Set `label` on `Draggable` and `DropZone` for clear
announcements, or push custom messages via `DndContext::announce`.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card(&'static str);

#[component]
fn AccessibleBoard() -> Element {
    let card = Card("Ship it");
    rsx! {
        DndProvider::<Card> {
            LiveRegion::<Card> {}
            Draggable::<Card> { payload: card, label: "Ship it", "Ship it" }
            DropZone::<Card> {
                label: "Done",
                on_drop: move |_o: DropOutcome<Card>| {},
                "Done"
            }
        }
    }
}
```

## `LiveRegion`

Visually-hidden element (`aria-live="polite"`, `aria-atomic="true"`, `role="status"`) voicing
built-in keyboard announcements and `DndContext::announce` messages without moving focus. Render
exactly one per `DndProvider<T>` (anywhere inside). Forwards no attributes and needs no styling.
`SortableList` and `SortableGrid` mount their own.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `phantom` | `PhantomData<T>` | `PhantomData` | Internal type marker; never set (`LiveRegion::<Card> {}`). |
| `as_tag` | `ElementTag` | `Div` | Element to render; `ElementTag::Span` where only phrasing content fits. |

## `ReorderButtons`

Headless move-up/move-down buttons emitting `SortEvent` (pairs with `SortableList`, `SortableGrid`,
or any custom list). Wrapper `span` forwards extra attributes (`class`, `style`, ...); renders two
unstyled `<button type="button">` children with arrow glyphs and `data-reorder="up" | "down"`.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `index` | `usize` | required | Row index. |
| `total` | `usize` | required | Total rows; drives edge disabling. |
| `label` | `Option<String>` | `None` | Accessible item name; falls back to localized `row` (`"item {n}"`, 1-based). |
| `on_sort` | `EventHandler<SortEvent>` | required | Up emits `SortEvent { from: index, to: index - 1 }`; down emits `{ from: index, to: index + 1 }`. |

Behavior notes:

- Up is `disabled` when `index == 0`; down is `disabled` when `index + 1 >= total`.
- Wrapper stops `pointerdown` propagation and buttons stop `click` propagation, so taps do not
  trigger or get captured by enclosing drag rows.
- `aria-label`s read `DndStrings` (`move_up`, `move_down`, `row`); see
  [docs/api/localization.md](localization.md).

## Reduced-motion override

Crate-animated elements carry `data-dnd-motion`. The outermost animated component in a subtree
renders one hidden `<style>` setting `transition-duration: 0.01ms` under `prefers-reduced-motion`
(near-zero so `transitionend` still fires). Mark your own animated elements with `data-dnd-motion`
to opt in. (`use_reduced_motion_css` and `REDUCED_MOTION_CSS` are crate-internal.)

## Where the rest lives

`DndContext::announce` and `announcement`: [docs/api/core.md](core.md). `DndStrings`:
[docs/api/localization.md](localization.md). Keyboard interaction and `label` props:
[docs/api/drag-and-drop.md](drag-and-drop.md). `SortEvent`:
[docs/api/sortable-lists.md](sortable-lists.md).
