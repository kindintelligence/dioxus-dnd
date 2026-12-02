# Drag-out API reference

Drag content *out* of your app into other tabs or external apps by populating native `DataTransfer`
via `ExternalDragSource`, `OutboundContent`, and `TypedDragSource`.

Concept guide: [docs/concepts/drag-out.md](../concepts/drag-out.md). No `DndProvider` needed; the
browser renders the native drag image (`DragOverlay` does not apply).

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[component]
fn OutboundLink() -> Element {
    rsx! {
        ExternalDragSource {
            content: OutboundContent::url("https://dioxuslabs.com", Some("Dioxus")),
            "Drag link"
        }
    }
}
```

## `ExternalDragSource`

Wrapper element (defaults to `div`; customize via `as_tag: ElementTag`) with native `draggable` and
forwarded attributes (`class`, `style`, `id`, ...). On drag start it stops propagation, writes each
`(format, data)` pair in order (best-effort; rejected formats do not abort the rest), and sets
`effectAllowed`.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `content` | `OutboundContent` | required | Content written to `DataTransfer`. |
| `effect` | `DropEffect` | `Copy` | Effect advertised via `effectAllowed`. |
| `disabled` | `bool` | `false` | Sets `draggable: false`, `data-disabled`, and `aria-disabled`; makes drag start a no-op. |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the drag source (e.g. `ElementTag::Li`, `ElementTag::Article`). |

## `OutboundContent` and `OutboundEntry`

`OutboundEntry` (`OutboundEntry::new(format, data)`): `{ format: String, data: String }`.

| Variant / method | Formats written (in order) / behavior |
|---|---|
| `Text(String)` | `text/plain`. |
| `Url { url, title: Option<String> }` | `text/uri-list` (`\r`/`\n` stripped), `text/plain` (raw URL), plus `text/html` anchor if `title` is `Some`. |
| `Html { html, fallback_text }` | `text/html`, then `text/plain` fallback. |
| `Custom(Vec<OutboundEntry>)` | Raw `OutboundEntry` items verbatim, no escaping. |
| `url(url, title: Option<&str>)` | Convenience constructor for `OutboundContent::Url`. |
| `entries() -> Vec<OutboundEntry>` | Pure `OutboundEntry` list in write order (for testing). |

**Anchor safety (`Url`):** Escapes URL attribute and title text; emits `href` only for `http:`,
`https:`, `mailto:`, `tel:`, or relative URLs (no `:` before `/`, `?`, `#`), stripping ASCII
control chars (`\t`, `\n`, `\r`, ...) and matching case-insensitively. Other schemes omit `href`.

## `TypedDragSource` (`serde` feature)

Serializes `payload` (`T: Serialize + DndPayload`) to JSON under `external::typed::MIME` plus a
`text/plain` fallback; received by `TypedDropZone`
([docs/api/external-content.md](external-content.md)) or dioxus-html `retrieve`. (For windows of
one app use `DndWorld` in [docs/api/multi-window.md](multi-window.md).) Wrapper element (defaults
to `div`; customize via `as_tag: ElementTag`) with forwarded attributes; stops drag-start
propagation.

| Prop | Type | Default | What it does |
|---|---|---|---|
| `payload` | `T` | required | Value serialized onto `DataTransfer`. |
| `fallback_text` | `Option<String>` | `None` | `text/plain` fallback; defaults to serialized JSON. |
| `effect` | `DropEffect` | `Copy` | Advertised effect. |
| `disabled` | `bool` | `false` | Disable without unmounting; sets `draggable: false`, `data-disabled`, and `aria-disabled`. |
| `on_error` | `Option<EventHandler<TypedPayloadError>>` | `None` | Fired on serialization or `DataTransfer` write failure (degrades to explicit `fallback_text`, if any). |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the drag source (e.g. `ElementTag::Li`, `ElementTag::Article`). |

## Where the rest lives

Inbound mirror (`ExternalDropZone`, `classify`, `TypedDropZone`, `external::typed`, `MIME`):
[docs/api/external-content.md](external-content.md). `DropEffect`:
[docs/api/drop-effects.md](drop-effects.md). `DndWorld`:
[docs/api/multi-window.md](multi-window.md).
