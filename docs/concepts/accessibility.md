# Accessibility

Keyboard drags are not a separate mode - they run on the exact same context, `accepts` filters,
`data-active`/`data-over` styling, and `on_drop` (`mode: DragMode::Keyboard`) as pointer drags.
Wire two props and accessibility works everywhere: `label` on sources/zones, and one `LiveRegion`
per provider.

API reference: [api/accessibility.md](../api/accessibility.md).
Live demos: [Playlist](https://kindintelligence.github.io/dioxus-dnd/playlist)
(`ReorderButtons`) and [Archive](https://kindintelligence.github.io/dioxus-dnd/archive) (virtualized
`aria-setsize`/`aria-posinset`).

## Worked example

```rust,ignore
rsx! {
    DndProvider::<Card> {
        LiveRegion::<Card> {}
        Draggable::<Card> { payload: card.clone(), label: "Ship it", "Ship it" }
        DropZone::<Card> { label: "Done", on_drop, "Done" }
    }
}
// Screen reader hears:
// "Picked up Ship it. Use arrow keys to choose a drop target, Enter to drop, Escape to cancel."
// "Over Done."  ->  "Dropped in Done." (Enter) or "Drag cancelled." (Escape)
```

## Keyboard, announcements, and motion

- **Keyboard path:** Surface `Draggable`s default to `tabindex="0"` (preserving caller `tabindex`
  for roving-tabindex lists), `role="button"`, and `aria-roledescription="draggable"`. Space/Enter
  picks up and drops (ignoring nested input keys, IME composition, and held repeats); Up/Down cycle
  acceptable zones in measured spatial order; Right/Left descend and ascend nested zones (mirrored
  under `dir: Direction::Rtl`); Escape, losing focus, or unmounting cancels without trapping focus.
  When a drop remounts the moved item elsewhere, the landing `Draggable` restores focus.
- **Screen readers:** One `LiveRegion::<T>` per provider voices every step and dead end via
  `aria-live="polite"`. Push custom messages with `dnd.announce("...")`, localize all phrases with
  `DndStrings` ([Localization](localization.md)), and forward `aria-setsize`/`aria-posinset` on
  virtualized rows.
- **No-drag reordering:** Render `ReorderButtons { index, total, label, on_sort }` inside a
  sortable row to provide real move-up/down buttons emitting the same `SortEvent`.
- **Reduced motion & motor forgiveness:** Built-in animations mark `data-dnd-motion` and snap under
  `prefers-reduced-motion: reduce` (using a near-zero duration so `transitionend` cleanup still
  runs). An 8px `activation` distance, 48px near-miss snap, and `TouchSense::Auto` prevent
  accidental drags; see [Touch and input](touch-and-input.md).

## WCAG 2.2 compliance

| Criterion | How it's met |
|---|---|
| 2.1.1 Keyboard (A) | complete keyboard path on every draggable, built in |
| 2.1.2 No Keyboard Trap (A) | focus stays on the item; Escape always cancels |
| 2.5.7 Dragging Movements (AA) | keyboard operation on everything, plus `ReorderButtons` as a no-gesture, single-pointer alternative for reordering |
| 4.1.2 Name, Role, Value (A) | `role="button"` + `aria-roledescription="draggable"`, accessible names from `label` props, real buttons in `ReorderButtons` |
| 4.1.3 Status Messages (AA) | `LiveRegion`'s polite live region announces every state change without moving focus |
| 2.3.3 Animation from Interactions (AAA) | `prefers-reduced-motion` honored across every built-in animation |

App-level compliance remains yours: focus visibility (2.4.7), contrast, target sizes, and
meaningful `label` values.

## Gotchas

- **Exactly one `LiveRegion::<T>` per provider.** Match `T` to the provider; multi-provider apps
  need one per provider ([Mixing payload types](mixing-payload-types.md)).
- **Keep key instructions in `picked_up`.** When localizing `DndStrings`, preserve arrow, Enter,
  and Escape guidance.
- **Always pass `label`.** Unlabeled items/zones fall back to `"item"` and `"zone {n}"`.
- **Keyboard drops carry `edge: None` and zero `grab`.** Treat `None` as neutral (usually append).

## Related

- [Drag and drop](drag-and-drop.md): components carrying the keyboard path and `DropOutcome`.
- [Localization](localization.md): translating announced phrases.
- [Styling](styling.md): `data-*` attributes lit identically by keyboard drags.
- [Sortable lists](sortable-lists.md): `SortEvent` and `on_sort` used with `ReorderButtons`.
