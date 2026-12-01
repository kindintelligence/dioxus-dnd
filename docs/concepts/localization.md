# Localization

Every crate-voiced phrase - keyboard announcements, `ReorderButtons` labels and row fallbacks, and
`SelectionCount` - reads `DndStrings` from Dioxus context, defaulting to built-in English with zero
i18n dependencies.

API reference: [api/localization.md](../api/localization.md).
Live demo: [Reading list](https://kindintelligence.github.io/dioxus-dnd/reading-list)

## Mental model

Each `DndStrings` field (`picked_up`, `over`, `dropped_in`, `cancelled`, ...) is a closure returning
`String`, not a template. Translations own whole sentences, supporting word reordering, inflection,
and plural rules. Components call `use_dnd_strings()` and fall back to test-pinned English defaults.

Provide `DndStrings` once above your drag UI with `..Default::default()` to override only the
phrases you translate. Components capture `DndStrings` once at mount, so runtime language switching
works by resolving the active locale inside each closure - no re-providing or remounting. Reading a
locale signal inside a closure also re-renders `ReorderButtons` and `SelectionCount`.

## Worked example

```rust,ignore
use std::rc::Rc;
use dioxus_i18n::{prelude::*, t};
use unic_langid::langid;

let mut i18n = use_init_i18n(|| {
    I18nConfig::new(langid!("en"))
        .with_locale((langid!("en"), EN_FTL)) // picked-up = Picked up {$name}. ...
        .with_locale((langid!("es"), ES_FTL)) // picked-up = Recogiste {$name}. ...
});
use_context_provider(|| DndStrings {
    picked_up: Rc::new(|name| t!("picked-up", name: name)),
    over: Rc::new(|name| t!("over", name: name)),
    dropped_in: Rc::new(|name| t!("dropped-in", name: name)),
    cancelled: Rc::new(|| t!("cancelled")),
    ..Default::default()
});
i18n.set_language(langid!("es")); // next announcement and render speak Spanish
```

## Pairing and custom components

- **Translate `label` props:** Run item and zone `label` strings through the same translation layer.
- **Mirror RTL navigation:** Set `dir: Direction::Rtl` on `DndProvider` for right-to-left locales.
- **Custom components:** Call `use_dnd_strings()` and push formatted messages through
  `dnd.announce(...)` so they speak via the provider's `LiveRegion`.

## Gotchas

- **Keep key instructions in `picked_up`:** Preserve the arrow/Enter/Escape guidance from English.
- **Put plural rules in `selection_count`:** Default is `"{n} item(s)"`; use Fluent or a `match`.
- **Do not re-provide `DndStrings` on switch:** Already-mounted components captured it at mount;
  read the locale inside the closures instead.
- **Mount one `LiveRegion` per provider:** Without it, announcements stay silent
  ([Accessibility](accessibility.md)).
- **`DndDebugOverlay` is unlocalized:** Dev chrome only; gate it out of release builds.

## Related

- [Accessibility](accessibility.md), [Multi-select](multiselect.md),
  [Drag and drop](drag-and-drop.md).
