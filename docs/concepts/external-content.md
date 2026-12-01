# External content in

Accept text, links, HTML, or serialized payloads dragged from outside your app over native HTML5
`DataTransfer`. No `DndProvider` or payload type parameter is needed.

API reference: [api/external-content.md](../api/external-content.md).
Live demo: [Share](https://kindintelligence.github.io/dioxus-dnd/share)

## Mental model

`ExternalDropZone` handles `preventDefault` and enter/leave depth counting (no child-hover flicker),
sets `data-over="true"` / `on_hover`, and decodes `DataTransfer` into `ExternalPayload` values
ordered most specific first: `Url` (`text/uri-list`, `#` comments skipped), `Html` (`text/html`),
and `Text` (`text/plain`). In-app pointer `Draggable`s never trigger it; OS/cross-app drags and
native `ExternalDragSource` drags ([Dragging out](drag-out.md)) do.

## Worked example

```rust,ignore
let mut links = use_signal(Vec::<String>::new);
rsx! {
    ExternalDropZone {
        class: "rounded-xl border-2 border-dashed p-6 data-over:border-blue-500",
        on_drop: move |d: ExternalDrop| {
            if let Some(url) = d.url() { links.write().push(url.to_string()); }
        },
        "Drop a link here"
    }
    for url in links() { div { "{url}" } }
}
```

## Reading, security, and typed drops

- **Reading `ExternalDrop`:** Exposes `payloads`, `files` (use `FileDropZone` in
  [File drops](file-drops.md) when files are primary), `client`/`element`, plus `best()`, `url()`,
  `html()`, and `text()`. Empty drops (no known formats, no files) never fire `on_drop`.
- **Every payload is hostile:** Sanitize `ExternalPayload::Html` before rendering (never pass raw to
  `dangerous_inner_html`) and reject dangerous `Url` schemes (`javascript:`, `data:`) before
  navigating or rendering links.
- **Typed cross-app drops (`serde` feature):** `TypedDropZone<T>` decodes JSON under
  `external::typed::MIME` (`application/json`) from `TypedDragSource` (wire-compatible with
  `dioxus-html`'s `DataTransfer::store`/`retrieve`). Non-typed drags are ignored, valid JSON calls
  `on_drop`, and decode errors call `on_invalid` with `TypedPayloadError`. Use across separate
  processes/tabs; between windows of one app, use `DndWorld` ([Multi-window drags](multi-window.md))
  without serialization.

## Gotchas

- **Hover cannot inspect payload data:** `DataTransfer` protected mode hides content until drop (and
  Dioxus exposes no `types` list), so `data-over` lights for any external drag, even ones
  `TypedDropZone` will ignore.
- **Absent formats read as `""`:** DOM `getData` returns `""`, not null. `classify` and
  `typed::retrieve` guard this; treat `""` as absent in custom handlers too.
- **Windows desktop (`wry`):** HTML5 `DataTransfer` and native file drops are mutually exclusive per
  window.
- **`serde` gates the typed half only:** `ExternalDropZone`, `ExternalDrop`, `ExternalPayload`, and
  `classify` are always available; `TypedDropZone`, `TypedDrop`, and `external::typed` need
  `features = ["serde"]`.

## Related

- [Dragging out](drag-out.md), [File drops](file-drops.md), [Multi-window drags](multi-window.md).
