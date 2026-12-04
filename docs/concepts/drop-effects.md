# Drop effects

Modifier keys switch a drag between move, copy, and link. `dioxus-dnd` resolves those modifiers
automatically and delivers the resulting `DropEffect` in `DropOutcome::effect`, leaving data
mutation to your handler.

API reference: [api/drop-effects.md](../api/drop-effects.md).
Live demos: [Music folders](https://kindintelligence.github.io/dioxus-dnd/music-folders)
and [Mailbox](https://kindintelligence.github.io/dioxus-dnd/mailbox).

## The mental model

Each `Draggable` sets a base `effect` (default `DropEffect::Move`; use `Copy` for stamp palettes or
`None` for non-data drags). Pointer events sample modifiers continuously so the keys held at release
win (exposed as the pure helper `dioxus_dnd::core::effective_effect`):

- **Ctrl/Cmd** forces `Copy`; **Alt** forces `Link` (Ctrl wins if both are held).
- Neither held keeps the base effect; a base of `None` is never overridden.
- Multi-window desktop drags carry live modifiers across windows identically; see
  [Multi-window desktop drags](multi-window.md).

Branch directly on `o.effect` in `on_drop`, or use `try_apply_clone_or_move` (for a
`HashMap<ZoneId, Vec<T>>`) and `try_apply_list_clone_or_move` (for two plain `Vec<T>`s; pass `None`
as source when dropping from a palette).

## Worked example

```rust,ignore
use std::collections::HashMap;

const PALETTE: ZoneId = ZoneId::new(1);
const STAGE: ZoneId = ZoneId::new(2);

#[derive(Clone, PartialEq)]
struct Block { id: u32, name: String }

#[component]
fn Builder() -> Element {
    let mut zones = use_signal(|| HashMap::from([
        (PALETTE, vec![Block { id: 1, name: "Heading".into() }]),
        (STAGE, Vec::new()),
    ]));
    let mut next_id = use_signal(|| 100u32);
    let on_drop = move |o: DropOutcome<Block>| {
        let _ = try_apply_clone_or_move(
            &mut zones.write(), o, |b| b.id,
            move |mut b| { b.id = next_id(); next_id += 1; b },
        );
    };
    rsx! {
        DndProvider::<Block> {
            for (name, zone) in [("Blocks", PALETTE), ("Email", STAGE)] {
                DropZone::<Block> {
                    key: "{zone}",
                    id: zone, label: name, on_drop,
                    allowed_effects: DropEffects::MOVE | DropEffects::COPY,
                    for block in zones.read().get(&zone).cloned().unwrap_or_default() {
                        Draggable::<Block> {
                            key: "{block.id}", payload: block.clone(), zone,
                            label: block.name.clone(), "{block.name}"
                        }
                    }
                }
            }
        }
    }
}
```

## Gotchas

- **`DropEffect::None` disables targeting.** Zones neither highlight nor run `accepts`/`on_drop`.
- **Keyboard drops keep the base effect.** Modifiers are pointer-only; keyboard delivers `effect`
  unchanged.
- **Prefer checked helpers plus `allowed_effects`.** `try_apply_clone_or_move` and
  `try_apply_list_clone_or_move` return `ApplyDropError::UnsupportedEffect` for `Link`/`None`
  without mutating; the unprefixed helpers treat any non-`Copy` as a move.
- **Set `zone` on `Draggable` for moves.** `apply_clone_or_move` prunes via `DropOutcome::source`;
  without `zone`, moves only append.
- **Mint a fresh id in the clone hook.** Duplicate ids cause future moves to remove both copies.
- **Self-drops (`from == to`) append to the end.** Use [Sortable lists](sortable-lists.md) or
  [Boards](boards.md) for in-list ordering.

## Related

- [Drag and drop](drag-and-drop.md): `DropOutcome` and component props.
- [Multi-window desktop drags](multi-window.md): modifiers across desktop windows.
- [Dragging out](drag-out.md): advertising `DropEffect` via `effectAllowed`.
