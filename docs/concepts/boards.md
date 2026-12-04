# Boards (kanban)

Boards move cards across columns and reorder within a column using `SortableProvider`,
`SortableGroup`, and `SortableItem`. Column rules like WIP limits live on `SortableGroup::accepts`
and inherit automatically to every nested item.

API reference: [api/sortable-lists.md](../api/sortable-lists.md).
Live demo: [Sprint board](https://kindintelligence.github.io/dioxus-dnd/sprint-board).

## The mental model

Wrap the board in `SortableProvider<K>` where `K` is your stable card ID (`u32`, `Uuid`, etc.),
then compose two components:

- `SortableGroup<K>`: one column drop target (`id: SortableGroupId`, `label`, `accepts`,
  `live_preview`, `selection`, `on_reorder`). Drops on empty space append to the column
  (`DropPlacement::Append`).
- `SortableItem<K>`: one keyed single-element card (`id: K`, `position`, `label`) combining
  draggable and drop-zone attributes, automatic drop-settle (`data-settling`) with
  `SortableOverlay<K>`, and `data-edge="top" | "bottom"` for `DropPlacement::Before(K)` /
  `DropPlacement::After(K)`.

`apply_group_reorder_by(&mut map, &ev, |c| c.id)` applies both same-column and cross-column moves
directly to a `HashMap<SortableGroupId, Vec<T>>` (or `apply_group_reorder` for `Vec<K>`).

## Worked example

```rust,ignore
use std::collections::HashMap;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Task { id: u32, title: String }

const BACKLOG: SortableGroupId = SortableGroupId::new(1);
const DOING: SortableGroupId = SortableGroupId::new(2);
const WIP: usize = 3;

#[component]
fn Board() -> Element {
    let mut board = use_signal(|| HashMap::from([
        (BACKLOG, vec![Task { id: 1, title: "Dark mode tokens".into() }]),
        (DOING, Vec::new()),
    ]));
    let on_reorder = move |ev: ReorderEvent<u32>| {
        apply_group_reorder_by(&mut board.write(), &ev, |t| t.id);
    };
    let count = move |col: SortableGroupId| board.read().get(&col).map(|v| v.len()).unwrap_or(0);
    rsx! {
        SortableProvider::<u32> {
            live_region: true,
            for (name, col) in [("Backlog", BACKLOG), ("Doing", DOING)] {
                SortableGroup::<u32> {
                    key: "{col}",
                    id: col,
                    label: name,
                    on_reorder,
                    accepts: move |q: DropQuery<SortablePayload<u32>>| {
                        col != DOING || q.payload.group == DOING || count(DOING) < WIP
                    },
                    for (pos, task) in board.read().get(&col).cloned().unwrap_or_default().into_iter().enumerate() {
                        SortableItem::<u32> {
                            key: "{task.id}",
                            id: task.id,
                            position: pos,
                            label: task.title.clone(),
                            TaskCard { task }
                        }
                    }
                }
            }
        }
    }
}
```

## WIP limits and gap insertion lines

- **Inherited `accepts`:** A group's `accepts` callback gates both empty-group appends and every
  nested `SortableItem`. It receives a `DropQuery<SortablePayload<K>>`; include
  `q.payload.group == col` so full columns still allow internal reordering.
- **Zero-reflow gap indicators:** Style `[data-sortable-item][data-edge="top"]::before` and
  `[data-sortable-item][data-edge="bottom"]::after` with `position: absolute; z-index: 20;` inside
  the gap between cards, and suppress lines on the active card with `:not([data-dragging])`.
- **Handles:** Pass `activation: ActivationPolicy::handle(ActivationConstraint::Distance(4.0))` on
  `SortableGroup` and render `SortableHandle` inside each card.
- **Ghost & settle:** Render `SortableOverlay::<K> { settle: SettleConfig::default(), render }` -
  `SortableItem` automatically hides and retargets drop-settle with no manual `SettleSlot`.

## Gotchas

- **Explicit group IDs use `SortableGroupId::new(u32)`.** Automatic IDs start at `2^32` so they
  never collide with explicit IDs.
- **Keep `position` fresh each render** so keyboard reordering resolves `Before` vs `After`
  accurately.
- **Enable `live_region: true` on `SortableProvider<K>`** (or mount `SortableLiveRegion::<K> {}`)
  for screen-reader announcements, and use `use_sortable_dnd::<K>()` instead of `use_dnd::<K>()`.
- **Use `apply_group_reorder` / `apply_group_reorder_by`** for multi-column boards, with or
  without `selection`; both leave the map untouched on missing IDs.

## Related

- [Drag and drop](drag-and-drop.md), [Sortable lists](sortable-lists.md),
  [Auto-scroll](autoscroll.md), [Accessibility](accessibility.md).
