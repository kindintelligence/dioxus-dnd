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
            node: NodeId::new(target),
            accepts: move |(q, intent): (DropQuery<u64>, DropIntent)| {
                if intent == DropIntent::Into && !folder {
                    return false;
                }
                let parent_of =
                    |id: NodeId| parents.get(&id.as_u64()).copied().flatten().map(NodeId::new);
                !would_create_cycle(parent_of, NodeId::new(q.payload), NodeId::new(target))
            },
            on_drop: move |_ev: TreeDropEvent<u64>| {},
            Draggable::<u64> { payload: target, "{node.title}" }
        }
    }
}
```

## `TreeNodeTarget`

Target-only wrapper element (defaults to `div`; customize via `as_tag: ElementTag`, forwards
arbitrary attributes `class`, `style`, `id`, ...) using the shared `DndContext<T>`. Start drags
from a core `Draggable` inside it.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `node` | `NodeId` | required | Node id delivered as `TreeDropEvent::target`. |
| `row_height` | `f64` | `28.0` | Fallback height in px before DOM measurement; actual height is used once measured. |
| `depth` | `Option<usize>` | `None` | Current nesting depth (`0` for root). Paired with `indent_width` for `data-target-depth` and `TreeDropEvent::target_depth`. |
| `indent_width` | `Option<f64>` | `None` | Horizontal pixels per indent level (e.g. `16.0`), enabling X-offset outdenting on `DropIntent::After` (mirrored from the right edge under `Direction::Rtl`). |
| `expand_after` | `Option<Duration>` | `None` | Hover duration on `DropIntent::Into` before firing `on_expand` for spring-loaded folders. |
| `on_expand` | `Option<EventHandler<NodeId>>` | `None` | Fired once per hover entry onto `DropIntent::Into` after `expand_after` elapses (pings `RectRefresh` after expanded children mount). |
| `accepts` | `Option<Callback<(DropQuery<T>, DropIntent), bool>>` | accept all | Filter `(query, intent)`: the drag's payload, source zone, proposed effect, mode, and drag id, plus the band; return `false` to refuse (e.g. cycles, leaf `Into`). |
| `priority` | `i32` | `0` | Collision priority for overlapping or competing rows (higher wins). |
| `on_drop` | `EventHandler<TreeDropEvent<T>>` | required | Fired on accepted drop with payload, target, intent, and optional `target_depth`. |
| `label` | `Option<String>` | `None` | Keyboard navigation announcement name; re-synced on change. |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the tree row (e.g. `ElementTag::Li`, `ElementTag::Tr`). |

Data attributes: `data-intent` is `"before" | "after" | "into"` while an acceptable pointer drag
hovers (derived from shared pointer position for mouse, touch, and pen), `data-target-depth="<n>"`
when `depth` and `indent_width` are set, and `data-rejected="true"` while hovered by a rejecting
drag (all absent when inactive). Keyboard drags render no live band.

Behavior notes:

- Registers in the shared zone registry (measures at mount, unregisters on unmount, discovers
  `ParentZone`); all props re-sync across renders.
- Idle queries, keyboard navigation, and unmeasured rows accept if `accepts` passes for any intent.
  Active pointer drags over measured rows check exact band intent before highlight and commit; if
  `Into` is rejected (e.g. leaves), center-band drags fall back to the nearer accepted sibling
  (`Before`/`After`).
- Keyboard drops target `Into` first (including unmeasured rows), falling back to `After`, then
  `Before`.
- Under `Direction::Rtl`, X-offset outdenting mirrors horizontally from the row's right edge so
  dragging right outdents toward shallower ancestor levels (matching RTL indentation).
- In a multi-window `DndWorld`, hover and pointer read from the joined window so bands track
  cross-window drags.

## Types

- `TreeDropEvent<T>` (`#[non_exhaustive]`; destructure with `..`, build with
  `TreeDropEvent::new(payload, target, intent).with_target_depth(Option<usize>)`): `payload: T`,
  `target: NodeId`, `intent: DropIntent`, `target_depth: Option<usize>`.
- `TreeDropOutcome` (`#[non_exhaustive]`, `Copy`, `Eq`, `Hash`): `Applied`, `NoOp`, `Cycle`,
  `MissingDragged`, `MissingTarget` (helper `is_applied()`).
- `DropIntent` (`Copy`, `Eq`): `Before` (previous sibling), `After` (next sibling), `Into` (child).
- `NodeId(pub u64)` (`NodeId::new(u64)`, `as_u64() -> u64`, `From<u64>`, `Copy`, `Eq`, `Hash`,
  `Ord`).

## Functions

| Function | Signature | What it does |
|---|---|---|
| `intent_from_offset` (not in the prelude) | `pub fn intent_from_offset(y: f64, row_height: f64) -> DropIntent` | Top 25% `Before`, bottom 25% `After`, middle 50% (quarter boundaries inclusive) `Into`. Out-of-bounds clamps to nearest end; non-finite inputs or `row_height <= 0.0` default to `Into`. |
| `target_depth_from_offset` (not in the prelude) | `pub fn target_depth_from_offset(x: f64, row_depth: usize, indent_width: f64, intent: DropIntent) -> Option<usize>` | Projects nesting depth (`Into` -> `row_depth + 1`, `Before` -> `row_depth`, `After` -> `(x / indent_width).floor()` clamped to `0..=row_depth`); returns `None` on non-finite or `<= 0` inputs. |
| `would_create_cycle` | `pub fn would_create_cycle(parent_of: impl Fn(NodeId) -> Option<NodeId>, dragged: NodeId, target: NodeId) -> bool` | Returns `true` if `dragged` is `target` or any ancestor via `parent_of`. Uses Floyd's cycle detection (constant space; cyclic input returns `true`). |
| `apply_tree_drop` | `pub fn apply_tree_drop<N, T>(nodes: &mut Vec<N>, event: &TreeDropEvent<T>, dragged_id, id_of, parent_of, set_parent) -> TreeDropOutcome` | Applies `Before`, `After`, `Into`, and X-offset outdenting (`target_depth`) to a flat parent-linked `Vec<N>`, moving the dragged node together with its contiguous DFS pre-order descendants while guarding against cycles, missing nodes, and same-position sibling no-ops. |

## Where the rest lives

`Draggable` and `DropOutcome`: [docs/api/drag-and-drop.md](drag-and-drop.md). Zone ids, registry,
`ParentZone`: [docs/api/core.md](core.md). Keyboard announcements:
[docs/api/accessibility.md](accessibility.md).
