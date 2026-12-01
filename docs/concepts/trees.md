# Trees

`TreeNodeTarget` splits each tree row into three drop bands - top 25% (`Before`), middle 50%
(`Into`), and bottom 25% (`After`) - and delivers the resolved `DropIntent` with the payload so one
handler covers both reordering and reparenting.

API reference: [api/trees.md](../api/trees.md).
Live demo: [Project files](https://kindintelligence.github.io/dioxus-dnd/project-files).

## The mental model

Flatten your tree into display order, wrap each row in `TreeNodeTarget<T>`, and put a `Draggable<T>`
inside. Use the node id as the payload so tree structure lives solely in your model:

- `NodeId` is a `u64` key (`NodeId::new(u64)`, `as_u64()`); `DropIntent` (`Before`, `After`,
  `Into`) is computed by `intent_from_offset(y, row_height)`.
- `TreeDropEvent<T>` delivers `payload`, `target`, `intent`, and optional `target_depth` (when
  `depth` and `indent_width` are provided) to `on_drop`. Apply drops to flat parent-linked vectors
  with `apply_tree_drop` (returns `TreeDropOutcome`).

## Worked example

```rust,ignore
#[derive(Clone, Copy, PartialEq)]
struct FsNode { id: u64, parent: Option<u64>, name: &'static str, folder: bool }

// nodes: Signal<Vec<FsNode>>; flat: depth-first Vec<(usize, FsNode)>
rsx! {
    DndProvider::<u64> {
        LiveRegion::<u64> {}
        for (depth, n) in flat {
            TreeNodeTarget::<u64> {
                key: "{n.id}", node: NodeId::new(n.id), row_height: 38.0, label: n.name,
                depth, indent_width: 16.0,
                accepts: {
                    let (target, folder) = (n.id, n.folder);
                    move |(dragged, intent): (u64, DropIntent)| {
                        if intent == DropIntent::Into && !folder { return false; }
                        let ns = nodes.read();
                        !would_create_cycle(
                            |id: NodeId| ns.iter().find(|x| x.id == id.as_u64())
                                .and_then(|x| x.parent).map(NodeId::new),
                            NodeId::new(dragged), NodeId::new(target),
                        )
                    }
                },
                on_drop: move |ev: TreeDropEvent<u64>| {
                    apply_tree_drop(
                        &mut nodes.write(), &ev, |&id| NodeId::new(id),
                        |n| NodeId::new(n.id), |n| n.parent.map(NodeId::new),
                        |n, p| n.parent = p.map(NodeId::as_u64),
                    );
                },
                class: "data-[intent=before]:shadow-[inset_0_2px_0_0_currentColor]
                        data-[intent=after]:shadow-[inset_0_-2px_0_0_currentColor]
                        data-[intent=into]:bg-blue-50",
                Draggable::<u64> { payload: n.id, label: n.name, RowFace { node: n, depth } }
            }
        }
    }
}
// In `reparent`, moving a whole subtree is one parent update:
// DropIntent::Into => (Some(target_id), ns.len()), Before => (parent, t), After => (parent, t + 1)
```

## Styling, acceptance, cycle guard, and keyboard

- **Live `data-intent`, `data-target-depth`, and `data-rejected`:** Hovered rows carry
  `data-intent="before" | "after" | "into"` for mouse, touch, and pen over accepted bands,
  `data-target-depth="<n>"` when `depth` and `indent_width` are set (allowing X-offset outdenting
  on `After`), and `data-rejected="true"` when hovered by a rejecting drag. Child chevrons react via
  `in-data-[intent=into]:rotate-90`.
- **Spring-loaded folders:** Pass `expand_after: Duration::from_millis(500)` and `on_expand` to
  auto-expand collapsed folders when hovering `Into`, automatically pinging `RectRefresh`.
- **Combined `accepts`:** Receives `(payload, intent)`. Measured pointer drags check exact band
  intent on hover and delivery, falling back from a rejected `Into` to the nearer accepted sibling
  (`Before`/`After`).
- **Cycle guard:** `would_create_cycle(parent_of, dragged, target)` walks ancestry with bounded
  detection, returning `true` for self, descendants, or corrupted cycles.
- **Keyboard:** Rows join the zone registry; keyboard drops target `Into`, falling back to `After`
  then `Before` when `Into` is rejected (e.g. leaves).

## Gotchas

- **Measured height overrides `row_height`.** `row_height` (default 28.0) is used only before the
  row's DOM rect is measured.
- **`TreeDropEvent` is `non_exhaustive`.** Destructure with `..`; build via `TreeDropEvent::new`.
- **Keep payloads as node ids** so stale payloads never carry outdated subtrees.

## Related

- [Drag and drop](drag-and-drop.md), [Sortable lists](sortable-lists.md), [Styling](styling.md),
  [Accessibility](accessibility.md).
