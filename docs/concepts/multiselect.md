# Multi-select

Click selects one item, Ctrl/Cmd+click toggles a stack, and dragging any selected item moves the
whole stack as one payload. There is no special multi-drag engine: parameterize the standard
components with `Vec<K>` (`K: Clone + PartialEq`).

API reference: [api/multiselect.md](../api/multiselect.md).
Live demo: [Mailbox](https://kindintelligence.github.io/dioxus-dnd/mailbox)

## Mental model

- `DndProvider::<Vec<K>>` and `DropZone::<Vec<K>>` pass the selection in one `DropOutcome<Vec<K>>`.
  Drag compact keys (`u32`), not full models, and map keys back on drop.
- `use_selection::<K>()` returns a `Copy` `Selection<K>` handle shared across rows.
- `SelectableDraggable<K>` wires click conventions into `Selection<K>`: dragging a selected item
  moves the stack in selection order; an unselected item moves a 1-element `Vec<K>`.

## Worked example

```rust,ignore
let mut selection = use_selection::<u32>();
rsx! {
    DndProvider::<Vec<u32>> {
        for mail in inbox() {
            SelectableDraggable::<u32> {
                key: "{mail.id}", item: mail.id, selection, label: mail.subject,
                class: "rounded data-selected:bg-emerald-100",
                MailRow { mail }
            }
        }
        DropZone::<Vec<u32>> {
            label: "Archive",
            on_drop: move |o: DropOutcome<Vec<u32>>| {
                if o.effect == DropEffect::Copy { labeled.write().extend(o.payload); }
                else { inbox.write().retain(|m| !o.payload.contains(&m.id)); }
                selection.clear();
            },
            "Archive"
        }
        DragOverlay::<Vec<u32>> {
            render: move |_| rsx! { SelectionCount::<u32> {} },
        }
    }
}
```

## Behavior and styling

- **Selection API:** Plain click calls `select_only`, Ctrl/Cmd+click calls `toggle`
  (`Selection::click`), and passing `ordered` on `SelectableDraggable` enables Shift+click ranges
  (`Selection::click_in_order`). Public methods (`select_only`, `toggle`, `select_range`, `clear`,
  `items`) stay in sync for select-all or keyboard range controls.
- **Trailing click suppression:** Post-drag browser `click` events are swallowed so completed
  pointer drags do not collapse the stack (keyboard drags never arm suppression).
- **Counted ghost:** `SelectionCount` renders a localized count ([Localization](localization.md))
  without cloning rows; read `use_dnd::<Vec<K>>().payload()` for a custom badge.
- **Data attributes:** `SelectableDraggable` renders a single element (`as_tag`, default `Div`)
  that carries `data-selected="true"` when selected and `data-dragging="true"` directly on the same
  element while its stack is in flight (style with `data-selected:...` and `data-dragging:...`).

## Gotchas

- **Clear selection yourself:** Call `selection.clear()` in `on_drop` when drops should deselect.
- **Selection order, not document order:** Keys arrive in toggle order; sort against your model if
  destination order matters.
- **Keyboard multi-select needs a control:** Space/Enter drags without changing selection; add a
  per-row checkbox calling `selection.toggle` for keyboard/switch users.
- **Single-element host:** Forwarded `class`/`style` and both `data-selected` and `data-dragging`
  land on the same rendered element, so direct `data-selected:...` and `data-dragging:...` selectors
  work without descendant rules ([Styling](styling.md)).
- **Need `on_drag_start`?** Compose `Draggable::<Vec<K>>` directly from `selection`
  (`SelectableDraggable` already forwards `ordered`, `disabled`, `touch`, `activation`, and
  `on_drag_end`).

## Related

- [Drag and drop](drag-and-drop.md), [Drop effects](drop-effects.md),
  [Localization](localization.md), [Styling](styling.md).
