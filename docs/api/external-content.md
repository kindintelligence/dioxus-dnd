# External content API reference

Drops arriving from outside your app (links, HTML, text, files) decoded from native `DataTransfer`,
plus typed serde payloads over the same bridge for cross-app interop.

Concept guide: [docs/concepts/external-content.md](../concepts/external-content.md). For in-app
drags use the core context (zero serialization).

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[component]
fn LinkInbox() -> Element {
    let mut links = use_signal(Vec::<String>::new);
    rsx! {
        ExternalDropZone {
            on_drop: move |d: ExternalDrop| {
                if let Some(url) = d.url() {
                    links.write().push(url.to_owned());
                }
            },
            "Drop a link or text here"
        }
    }
}
```

## `ExternalDropZone`

Wrapper element (defaults to `div`; customize via `as_tag: ElementTag`, forwards arbitrary
attributes `class`, `style`, `id`, ...) that handles `preventDefault` on dragover/dragenter and
enter/leave depth counting.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `on_drop` | `EventHandler<ExternalDrop>` | required | Fired with decoded drop; skipped when the drop carries no known formats and no files. |
| `on_hover` | `Option<EventHandler<bool>>` | `None` | Fired with `true`/`false` on hover enter/leave. |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the drop zone (e.g. `ElementTag::Section`, `ElementTag::Aside`). |

Data attributes: `data-over="true"` while any drag hovers, absent otherwise. `DataTransfer`
protected mode hides payload data during hover, so filtering only happens at drop.

## `ExternalDrop` and `ExternalPayload`

`ExternalDrop` (`ExternalDrop::new`) fields: `payloads: Vec<ExternalPayload>` (most specific first),
`files: Vec<FileData>` (see `files` module), `client: Point` (viewport), `element: Point`
(zone-relative). Methods: `best() -> Option<&ExternalPayload>`, `url() -> Option<&str>` (first URL
from `text/uri-list`), `html() -> Option<&str>` (first HTML; sanitize before rendering),
`text() -> Option<&str>` (first plain text).

| `ExternalPayload` variant | Source format | Meaning |
|---|---|---|
| `Url(String)` | `text/uri-list` | One variant per URL line; `#` comment lines skipped. |
| `Html(String)` | `text/html` | Rich HTML selection. |
| `Text(String)` | `text/plain` | Plain text. |

**Untrusted input:** External payloads are attacker-controlled. Sanitize `Html` before
`dangerous_inner_html` (XSS risk) and scheme-check `Url` against `javascript:`/`data:` before
navigating or building links.

## `classify`

`classify(evt: &DragEvent) -> Vec<ExternalPayload>` decodes `text/uri-list` (non-empty, non-comment
lines as `Url`), then `text/html`, then `text/plain`, skipping empty strings (DOM `getData` returns
`""` for absent formats).

## Typed transport (`serde` feature)

Requires `features = ["serde"]`. Carries JSON payloads under `typed::MIME` across separate apps
(for windows of one app, use `DndWorld` in [docs/api/multi-window.md](multi-window.md); sending
side is `TypedDragSource` in [docs/api/drag-out.md](drag-out.md)).

### `TypedDropZone` and `TypedDrop`

`TypedDropZone<T>` (`T: DeserializeOwned + DndPayload`) shares `ExternalDropZone`'s customizable
wrapper element (`as_tag: ElementTag`, default `Div`), forwarded attributes, `preventDefault`,
depth counting, and `data-over="true"` (lights on any drag because protected mode hides data and
Dioxus exposes no `types` list).

| Prop | Type | Default | What it does |
|---|---|---|---|
| `on_drop` | `EventHandler<TypedDrop<T>>` | required | Fired when a `typed::MIME` entry decodes as `T`. |
| `on_invalid` | `Option<EventHandler<TypedPayloadError>>` | `None` | Fired with a `TypedPayloadError` when a `typed::MIME` entry fails to decode as `T`. |
| `on_hover` | `Option<EventHandler<bool>>` | `None` | Fired with `true`/`false` on hover enter/leave. |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the drop zone (e.g. `ElementTag::Section`, `ElementTag::Aside`). |

Drags with no `typed::MIME` entry are ignored silently. `TypedDrop<T>` (`TypedDrop::new`) fields:
`payload: T` (untrusted across app boundaries; validate it), `client: Point`, `element: Point`.
`TypedPayloadError` (non-exhaustive, `Display + Error`): `Serialize(String)`,
`Deserialize(String)`, `DataTransfer(String)`.

### `external::typed`

| Item | Signature | What it does |
|---|---|---|
| `MIME` | `&str` | `"application/json"`, wire-compatible with dioxus-html's `DataTransfer::store`/`retrieve`. |
| `store` | `fn(&DragEvent, &T) -> Result<(), TypedPayloadError>` (`T: Serialize`) | Serialize and write to `DataTransfer` in `ondragstart`. |
| `retrieve` | `fn(&DragEvent) -> Result<Option<T>, TypedPayloadError>` (`T: DeserializeOwned`) | Read and decode in `ondrop`. `Ok(None)` if absent or `""`; `Err` on invalid JSON. |
| `store_in` | `fn(&DataTransfer, &T) -> Result<(), TypedPayloadError>` | `store` directly on a `DataTransfer`. |
| `retrieve_from` | `fn(&DataTransfer) -> Result<Option<T>, TypedPayloadError>` | `retrieve` directly from a `DataTransfer`. |

## Where the rest lives

Outbound mirror (`ExternalDragSource`, `OutboundContent`, `TypedDragSource`):
[docs/api/drag-out.md](drag-out.md). OS file drops: [docs/api/file-drops.md](file-drops.md).
`DndWorld`: [docs/api/multi-window.md](multi-window.md). `Point`, `client_point`, `element_point`:
[docs/api/core.md](core.md).
