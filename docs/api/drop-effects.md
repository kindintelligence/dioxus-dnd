# Drop effects API reference

Move/copy/link drop vocabulary (`DropEffect`, `DropEffects`, `DropQuery`), modifier-key resolution
(`effective_effect`), and app-model apply helpers.

Concept guide: [docs/concepts/drop-effects.md](../concepts/drop-effects.md). All items here except
`effective_effect` (at `dioxus_dnd::core::effective_effect`) are re-exported in the prelude; the
model helpers impose no `Clone` or `PartialEq` bounds on `T`.

```rust,no_run
use std::collections::HashMap;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card {
    id: u32,
}

#[component]
fn BoardZone() -> Element {
    let mut zones = use_signal(HashMap::<ZoneId, Vec<Card>>::new);
    let mut next_id = use_signal(|| 100u32);
    rsx! {
        DropZone::<Card> {
            on_drop: move |o: DropOutcome<Card>| {
                try_apply_clone_or_move(
                    &mut zones.write(),
                    o,
                    |c| c.id,
                    |mut c| {
                        let id = *next_id.peek();
                        next_id.set(id + 1);
                        c.id = id;
                        c
                    },
                )
                .expect("target accepts only move or copy");
            },
            "Drop here"
        }
    }
}
```

## `DropEffect`

| Variant | `as_str()` | Meaning |
|---|---|---|
| `Move` | `"move"` | Default; item moves from source to target. |
| `Copy` | `"copy"` | Target receives a copy; source keeps original (Ctrl/Cmd at release). |
| `Link` | `"link"` | Reference drop (Alt at release). |
| `None` | `"none"` | Disabled effect; never overridden by modifiers and rejected before callbacks, hover, collision, or delivery. |

Set base effect via `Draggable::effect` (default `Move`), read resolved effect on
`DropOutcome::effect` ([drag-and-drop.md](drag-and-drop.md)), and advertise externally via
`effectAllowed` ([drag-out.md](drag-out.md)).

## Target effect negotiation

`DropEffects` is a flag set (`MOVE`, `COPY`, `LINK`, `STANDARD`, `ALL`, `EMPTY`) supporting `|`,
`&`, `!` (complement within `STANDARD`, e.g. `!DropEffects::COPY == MOVE | LINK`),
`From<DropEffect>`, and `collect()`.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

const ARCHIVE: ZoneId = ZoneId::new(99);

#[derive(Clone, PartialEq)]
struct Card(u32);

#[component]
fn FilteredZone() -> Element {
    rsx! {
        DropZone::<Card> {
            allowed_effects: DropEffects::MOVE | DropEffects::COPY,
            accepts: move |q: DropQuery<Card>| {
                q.source != Some(ARCHIVE) && q.mode.pointer_kind() != Some(PointerKind::Pen)
            },
            on_drop: move |_o: DropOutcome<Card>| {},
            "Drop here"
        }
    }
}
```

Supported proposed effects are preserved; unsupported ones fall back deterministically in
`Move -> Copy -> Link` order. `EMPTY` rejects the drag; `DropEffect::None` is rejected before
acceptance callbacks, hover, collision, or delivery. `DropQuery<T>` carries `payload`, `source`,
`proposed_effect`, `mode` (embedding `PointerKind`), and `drag_id`, evaluated identically across
highlights, collision, keyboard navigation, cross-window hits, and delivery.

## `effective_effect`

Signature: `effective_effect(base: DropEffect, modifiers: dioxus::prelude::Modifiers) -> DropEffect`

```rust
use dioxus::prelude::Modifiers;
use dioxus_dnd::core::effective_effect;
use dioxus_dnd::prelude::*;

assert_eq!(effective_effect(DropEffect::Move, Modifiers::CONTROL), DropEffect::Copy);
assert_eq!(effective_effect(DropEffect::Move, Modifiers::ALT), DropEffect::Link);
assert_eq!(effective_effect(DropEffect::None, Modifiers::CONTROL), DropEffect::None);
```

| Held at release | Result |
|---|---|
| Ctrl or Cmd (Meta) | `Copy` |
| Alt | `Link` |
| Ctrl + Alt | `Copy` (Ctrl wins) |
| Neither | `base` |
| Anything, when `base == DropEffect::None` | `None` |

Applied automatically at release for pointer drags (including host-side multi-window deliveries
using the world's modifier snapshot). Keyboard drops deliver `base` unchanged.

## Model helpers

- `apply_clone_or_move<T, K: PartialEq, S: BuildHasher>(zones, outcome, key, clone_item)`
- `try_apply_clone_or_move<T, K: PartialEq, S: BuildHasher>(zones, outcome, key, clone_item)`
  returning `Result<(), ApplyDropError>`
- `apply_list_clone_or_move<T, K: PartialEq>(source, target, outcome, key, clone_item)`
- `try_apply_list_clone_or_move<T, K: PartialEq>(source, target, outcome, key, clone_item)`
  returning `Result<(), ApplyDropError>`

```rust
use std::collections::HashMap;
use dioxus_dnd::prelude::*;

#[derive(Clone, Debug, PartialEq)]
struct Card {
    id: u32,
}

let from = ZoneId::new(1);
let to = ZoneId::new(2);
let mut zones = HashMap::from([
    (from, vec![Card { id: 1 }]),
    (to, vec![]),
]);

let copy_drop = DropOutcome::new(Card { id: 1 }, to)
    .with_source(Some(from))
    .with_effect(DropEffect::Copy);
try_apply_clone_or_move(&mut zones, copy_drop, |c| c.id, |_| Card { id: 2 }).unwrap();
assert_eq!(zones[&from], vec![Card { id: 1 }]);
assert_eq!(zones[&to], vec![Card { id: 2 }]);

let mut src = vec![Card { id: 10 }];
let mut dst = vec![];
let move_drop = DropOutcome::new(Card { id: 10 }, to);
apply_list_clone_or_move(Some(&mut src), &mut dst, move_drop, |c| c.id, |c| c);
assert!(src.is_empty());
assert_eq!(dst, vec![Card { id: 10 }]);
```

`try_apply_list_clone_or_move` takes the same arguments as `apply_list_clone_or_move` and returns
`Result<(), ApplyDropError>`; both `try_*` helpers reject `Link` and `None` without mutating state
(prefer them when `allowed_effects` is not restricted to Move/Copy).

- `Move` removes **every** item in the source matching `key` and appends `outcome.payload` to the
  target (creating an unknown `outcome.to` entry in `zones`; same-zone `from == Some(to)` moves the
  item to the end; `from: None` / `source: None` skips removal).
- `Copy` leaves source untouched and appends `clone_item(outcome.payload)` (assign fresh ids here).
- `apply_*` treats any non-`Copy` effect as a move and returns `()`.
- `*_list_clone_or_move` ignores `outcome.source` and `outcome.to`, reading only `payload` and
  `effect`.

## Related references

`DropOutcome`, `Draggable`, and `DropZone`: [drag-and-drop.md](drag-and-drop.md). `ZoneId` and
registry: [core.md](core.md). Outbound `effectAllowed`: [drag-out.md](drag-out.md). Cross-window
modifiers: [multi-window.md](multi-window.md).
