# Dragging out

The outbound mirror of [External content in](external-content.md): drag content to other tabs, the
URL bar, editors, or desktop apps over native `DataTransfer`. No `DndProvider` is needed.

API reference: [api/drag-out.md](../api/drag-out.md).
Live demo: [Share](https://kindintelligence.github.io/dioxus-dnd/share)

## Mental model

`ExternalDragSource` writes `OutboundContent` at drag start and advertises `effect` (default
`DropEffect::Copy`):

- `Text` writes `text/plain`.
- `Url` writes `text/uri-list`, `text/plain`, and (when titled) a `text/html` anchor.
- `Html` writes `text/html` plus a `text/plain` fallback.
- `Custom` writes raw `OutboundEntry` items (`OutboundEntry::new(format, data)`) verbatim, in
  order.

## Worked example

```rust,ignore
ExternalDragSource {
    content: OutboundContent::url("https://dioxuslabs.com", Some("Dioxus")),
    class: "cursor-grab rounded-xl border p-4",
    div { "Dioxus" }
    div { "dioxuslabs.com" }
}
```

## Anchor safety and typed drag-out

- **Guarded `Url` anchors:** The generated `text/html` anchor escapes URL and title and strips
  `href` for dangerous schemes (`javascript:`, `data:`, `vbscript:`, case-insensitive, ignoring
  leading whitespace) so hostile URLs ship as inert text. Plain-text formats stay raw; `Custom`
  pairs are written verbatim (escaping and scheme checks are yours).
- **Typed drag-out (`serde` feature):** `TypedDragSource<T>` serializes `T: Serialize` as JSON
  under `external::typed::MIME` plus a `text/plain` fallback (defaults to JSON; override via
  `fallback_text`). Serialization or `DataTransfer` write failures degrade to the fallback text and
  notify `on_error` with `TypedPayloadError`. Matches `TypedDropZone` and `dioxus-html`'s
  `retrieve`. Use across separate apps/processes; between windows of one app, use `DndWorld`
  ([Multi-window drags](multi-window.md)) without serialization.

## Gotchas

- **The browser renders the drag ghost:** `DragOverlay` does not apply to native outbound drags.
- **No keyboard path:** Native drag cannot cross app boundaries via keyboard; offer a
  copy-to-clipboard button alongside it.
- **Drag start stops propagation:** Nested sources own the drag without ancestor overwrites.
- **`serde` gates the typed half only:** `ExternalDragSource` and `OutboundContent` are always
  available; `TypedDragSource` needs `features = ["serde"]`.

## Related

- [External content in](external-content.md), [Drop effects](drop-effects.md),
  [Multi-window drags](multi-window.md).
