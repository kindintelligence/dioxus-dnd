# Animation API reference

Drop animations: `FlipItem` implements FLIP reorder transitions, gliding items to new slots
whenever an `epoch` counter bumps.

Concept guide: [docs/concepts/animation.md](../concepts/animation.md). Drop-settle is built into
`DragOverlay` (`settle: SettleConfig::default()`; see
[docs/api/drag-and-drop.md](drag-and-drop.md)).

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[component]
fn AnimatedList() -> Element {
    let mut items = use_signal(|| vec!["Alpha", "Beta", "Gamma"]);
    let mut epoch = use_signal(|| 0usize);
    rsx! {
        SortableList {
            len: items.read().len(),
            render: move |ix: usize| rsx! {
                FlipItem { epoch: epoch(), "{items.read()[ix]}" }
            },
            on_sort: move |ev: SortEvent| {
                apply_sort(&mut items.write(), ev);
                epoch += 1;
            },
        }
    }
}
```

## `FlipItem`

Wraps one keyed item in a customizable wrapper element (defaults to `div`; customize via
`as_tag: ElementTag`, forwards `class`, `id`, ...) and glides it on `epoch` changes via FLIP
(First, Last, Invert, Play). Needs no `DndProvider`; works for any keyed layout change. The wrapper
owns its inline `transform` and transition style, so style via `class` or children.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `epoch` | `usize` | required | Bump when surrounding order changes to trigger re-measure. |
| `duration` | `Duration` | `Duration::from_millis(200)` | Transition duration. |
| `easing` | `Easing` (`into`) | `Easing::Ease` | CSS easing function (also accepts string via `Into<Easing>`). |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the wrapper (e.g. `ElementTag::Li`, `ElementTag::Tr`, `ElementTag::Td`). |

Data attributes: `data-dnd-motion` is always present, opting into the reduced-motion override.

Behavior notes:

- **Measurement & rest:** Requires a stable key so the DOM node persists across reorders. First
  measurement sets the baseline; unchanged positions do nothing. At rest it carries no transform
  (only the armed transition); one `epoch` signal can drive multiple groups.
- **Two glide paths:** With the `web` feature on a web renderer, the glide arms synchronously on
  the real DOM (invert, style flush, release) as a compositor-driven CSS transition whose rest
  style matches the VDOM. Without it (or on non-web renderers), an **experimental** render-twice
  fallback stands in; validate in your target renderer and tune `duration`.
- **Reduced motion:** Ships one hidden `<style>` per subtree forcing near-zero duration
  (`transitionend` still fires) on `data-dnd-motion` under `prefers-reduced-motion: reduce`.
- **Snap-back on cancel:** Pure CSS - add `transition: transform 150ms ease` to the overlay's child
  and transition your item's `data-dragging` styles.

## Where the rest lives

`DragOverlay` drop-settle and `SettleSlot`: [docs/api/drag-and-drop.md](drag-and-drop.md). Live
sortable preview: [docs/api/sortable-lists.md](sortable-lists.md). Reduced-motion contract:
[docs/concepts/accessibility.md](../concepts/accessibility.md).
