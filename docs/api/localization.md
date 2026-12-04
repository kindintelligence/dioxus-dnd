# Localization API reference

Localizable strings for screen-reader announcements, `ReorderButtons` labels, and `SelectionCount`
badges, read from `DndStrings` in context with built-in English defaults.

Concept guide: [docs/concepts/localization.md](../concepts/localization.md). Live dioxus-i18n demo:
[Reading list](https://kindintelligence.github.io/dioxus-dnd/reading-list).

```rust,no_run
use std::rc::Rc;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[component]
fn LocalizedApp() -> Element {
    use_context_provider(|| DndStrings {
        dropped_in: Rc::new(|name| format!("Déposé dans {name}.")),
        ..Default::default()
    });
    rsx! { div { "Localized board" } }
}
```

## `DndStrings`

Dependency-free `Rc<dyn Fn(..) -> String>` fields (`Clone`, opaque `Debug` printing `DndStrings`,
`Default` pinned to English by tests). Override selectively with `..Default::default()`.

| Field | Signature | English default | Used for |
|---|---|---|---|
| `picked_up` | `Rc<dyn Fn(&str) -> String>` | `Picked up {name}. Use arrow keys to choose a drop target, Enter to drop, Escape to cancel.` | Keyboard pick-up (keep key instructions). |
| `over` | `Rc<dyn Fn(&str) -> String>` | `Over {name}.` | Keyboard navigation over zone. |
| `over_inside` | `TwoNamePhrase` | `Over {name}, inside {parent}.` | Keyboard navigation over nested zone (zone, parent). |
| `no_targets` | `Rc<dyn Fn() -> String>` | `No drop targets available.` | Arrow key finds no target. |
| `no_target_selected` | `Rc<dyn Fn() -> String>` | `No drop target selected.` | Enter pressed with no zone selected. |
| `dropped_in` | `Rc<dyn Fn(&str) -> String>` | `Dropped in {name}.` | Keyboard drop landed. |
| `cancelled` | `Rc<dyn Fn() -> String>` | `Drag cancelled.` | Escape cancelled drag. |
| `item` | `Rc<dyn Fn() -> String>` | `item` | Unlabeled draggable fallback. |
| `zone` | `Rc<dyn Fn(ZoneId) -> String>` | `zone {n}` | Unlabeled zone fallback (receives `ZoneId`). |
| `move_up` | `Rc<dyn Fn(&str) -> String>` | `Move {name} up` | `ReorderButtons` up `aria-label`. |
| `move_down` | `Rc<dyn Fn(&str) -> String>` | `Move {name} down` | `ReorderButtons` down `aria-label`. |
| `row` | `Rc<dyn Fn(usize) -> String>` | `item {n}` | `SortableList` / `SortableGrid` row names in announcements, and the `ReorderButtons` unlabeled fallback (1-based). |
| `selection_count` | `Rc<dyn Fn(usize) -> String>` | `{n} item(s)` | `SelectionCount` badge (in-flight count; pluralizable). |

The first nine fields drive `Draggable` keyboard announcements (voiced by `LiveRegion`; custom
flows call `dnd.announce(...)`). `a11y::ReorderButtons` and `SelectionCount` read via
`use_dnd_strings`.

## `TwoNamePhrase` and `use_dnd_strings`

- `TwoNamePhrase`: `Rc<dyn Fn(&str, &str) -> String>` (zone, parent); type of `over_inside`. Not
  in prelude; import from `dioxus_dnd::core::strings::TwoNamePhrase`.
- `pub fn use_dnd_strings() -> DndStrings`: reads subtree `DndStrings` or English defaults.
  Captured once at mount, so have closures read your locale signal (e.g. dioxus-i18n `t!` or a
  locale `Signal`) rather than re-providing the struct.

## Where the rest lives

`LiveRegion`, `ReorderButtons`: [docs/api/accessibility.md](accessibility.md). `SelectionCount`:
[docs/api/multiselect.md](multiselect.md). `announce`/`announcement`: [docs/api/core.md](core.md).
`DndProvider` `dir: Direction::Rtl`: [docs/api/drag-and-drop.md](drag-and-drop.md).
`DndDebugOverlay` (not localized): [docs/api/debugging.md](debugging.md).
