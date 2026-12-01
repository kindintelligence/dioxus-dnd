# Trees API reference

Hierarchical drops for trees and outliners: `TreeNodeTarget` resolves live `DropIntent` bands,
`intent_from_offset` exposes the band math, and `would_create_cycle` guards against ancestor drops.

Concept guide: [docs/concepts/trees.md](../concepts/trees.md).

```rust,no_run
use std::collections::HashMap;
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct TreeNode {
    id: u64,
    parent: Option<u64>,
    folder: bool,
    title: &'static str,
}

#[component]
fn TreeRow(node: TreeNode, parents: HashMap<u64, Option<u64>>) -> Element {
    let target = node.id;
    let folder = node.folder;
    rsx! {
        TreeNodeTarget::<u64> {
            node: NodeId(target),
            accepts: move |(dragged, intent): (u64, DropIntent)| {
                if intent == DropIntent::Into && !folder {
                    return false;
                }
                let parent_of = |id: NodeId| parents.get(&id.0).copied().flatten().map(NodeId);
                !would_create_cycle(parent_of, NodeId(dragged), NodeId(target))
            },
            on_drop: move |_ev: TreeDropEvent<u64>| {},
            Draggable::<u64> { payload: target, "{node.title}" }
        }
    }
}
```

## `TreeNodeTarget`

Target-only wrapper `div` (forwards arbitrary attributes `class`, `style`, `id`, ...) using the
shared `DndContext<T>`. Start drags from a core `Draggable` inside it.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `node` | `NodeId` | required | Node id delivered as `TreeDropEvent::target`. |
| `row_height` | `f64` | `28.0` | Fallback height in px before DOM measurement; actual height is used once measured. |
| `accepts` | `Option<Callback<(T, DropIntent), bool>>` | accept all | Filter `(payload, intent)`; return `false` to refuse (e.g. cycles, leaf `Into`). |
| `on_drop` | `EventHandler<TreeDropEvent<T>>` | required | Fired on accepted drop with payload, target, and intent. |
| `label` | `Option<String>` | `None` | Keyboard navigation announcement name; re-synced on change. |

Data attributes: `data-intent` is `"before" | "after" | "into"` while an acceptable pointer drag
hovers (derived from shared pointer position for mouse, touch, and pen), absent otherwise. Keyboard
drags render no live band.

Behavior notes:

- Registers in the shared zone registry (measures at mount, unregisters on unmount, discovers
  `ParentZone`); all props re-sync across renders.
- Idle queries, keyboard navigation, and unmeasured rows accept if `accepts` passes for any intent.
  Active pointer drags over measured rows check exact band intent before highlight and commit; if
  `Into` is rejected (e.g. leaves), center-band drags fall back to the nearer accepted sibling
  (`Before`/`After`).
- Keyboard drops target `Into` first (including unmeasured rows), falling back to `After`, then
  `Before`.
- In a multi-window `DndWorld`, hover and pointer read from the joined window so bands track
  cross-window drags.

## Types

- `TreeDropEvent<T>` (`#[non_exhaustive]`; destructure with `..`, build with
  `TreeDropEvent::new(payload, target, intent)`): `payload: T`, `target: NodeId`,
  `intent: DropIntent`.
- `DropIntent` (`Copy`, `Eq`): `Before` (previous sibling), `After` (next sibling), `Into` (child).
- `NodeId(pub u64)` (`From<u64>`, `Copy`, `Eq`, `Hash`, `Ord`).

## Functions

| Function | Signature | What it does |
|---|---|---|
| `intent_from_offset` | `pub fn intent_from_offset(y: f64, row_height: f64) -> DropIntent` | Top 25% `Before`, bottom 25% `After`, middle 50% (quarter boundaries inclusive) `Into`. Out-of-bounds clamps to nearest end; non-finite inputs or `row_height <= 0.0` default to `Into`. |
| `would_create_cycle` | `pub fn would_create_cycle(parent_of: impl Fn(NodeId) -> Option<NodeId>, dragged: NodeId, target: NodeId) -> bool` | Returns `true` if `dragged` is `target` or any ancestor via `parent_of`. Uses Floyd's cycle detection (constant space; cyclic input returns `true`). |

## Where the rest lives

`Draggable` and `DropOutcome`: [docs/api/drag-and-drop.md](drag-and-drop.md). Zone ids, registry,
`ParentZone`: [docs/api/core.md](core.md). Keyboard announcements:
[docs/api/accessibility.md](accessibility.md).
