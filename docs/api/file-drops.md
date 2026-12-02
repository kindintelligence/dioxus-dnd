# File drops API reference

OS file drops and click-to-choose uploads (`FileDropZone`, `FileFilter`, `FileRejection`,
`FileDrop`) delivered via native `evt.files()` without a `DndProvider`.

Concept guide: [docs/concepts/file-drops.md](../concepts/file-drops.md). Web reads contents via
`read_bytes()`, `read_string()`, or `byte_stream()`; desktop also exposes `FileData::path()`.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[component]
fn ImageUploader() -> Element {
    rsx! {
        FileDropZone {
            filter: FileFilter::new().extensions(["png", "jpg"]).max_size(5_000_000),
            on_files: move |drop: FileDrop| async move {
                for f in drop.files {
                    let _bytes = f.read_bytes().await.unwrap();
                }
            },
            "Click to choose images or drop them here"
        }
    }
}
```

## `FileDropZone`

Independent of `DndContext`. Renders an unstyled wrapper element (defaults to `div`; customize via
`as_tag: ElementTag`) forwarding arbitrary attributes; picker, drag/drop, focus, and accessibility
attributes are component-owned.

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `filter` | `Option<FileFilter>` | `None` | Acceptance rules for dropped and selected files; accepts all when omitted. |
| `on_files` | `EventHandler<FileDrop>` | required | Fired when at least one file passes; supports async handlers. |
| `on_rejected` | `Option<EventHandler<Vec<(FileData, FileRejection)>>>` | `None` | Fired when at least one file fails, paired with rejection reasons. |
| `on_hover` | `Option<EventHandler<bool>>` | `None` | Balanced `true`/`false` hover callbacks (emits `false` if disabled mid-hover; silent if disabled throughout). |
| `multiple` | `bool` | `true` | Allows multiple files in native picker; drop batches still respect `FileFilter::max_files`. |
| `disabled` | `bool` | `false` | Disables picker/drop delivery, removes from tab order, sets `data-disabled`; still prevents browser file navigation. |
| `label` | `String` | `"Choose or drop files"` | Accessible name for the focusable button-like zone. |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the drop zone (e.g. `ElementTag::Section`, `ElementTag::Aside`). |

Data attributes: `data-over="true"` (OS drags only, enter/leave depth-counted across children;
never set by in-app pointer drags) and `data-disabled="true"`.

- Focusable with button semantics; click, Enter, or Space opens a hidden file input. Cancelling the
  picker is silent; file-less drops (e.g. text) fire neither callback.
- Calls `prevent_default()` on `dragover` so the browser delivers drops instead of navigating.
- Mirrors advisory `accept` hints to the hidden input without widening ANDed filters: emits only
  extensions when `extensions` is set (HTML `accept` ORs tokens while `FileFilter::check` ANDs);
  otherwise emits exact/top-level-wildcard `content_types`, omitting `accept` if any `*/*` or
  `*+suffix` wildcard is present. Full `FileFilter` always runs after selection.

## `FileFilter`

Builder (`FileFilter::new()` / `Default`; `Clone`, `Debug`, `PartialEq`). All configured rules are
ANDed; an empty filter accepts everything.

| Method | Rule | Rejection |
|---|---|---|
| `extensions(iter)` | Terminal ASCII case-insensitive extension (optional leading dot, trimmed); rejects bare dotfiles (`.png`) and non-terminal matches (`png.txt`). Non-empty list normalizing to all-empty fails closed. | `Extension` |
| `content_types(iter)` | Matches reported MIME type against patterns below. Non-empty list normalizing to all-empty fails closed. | `ContentType` |
| `max_size(bytes)` | Rejects files `> bytes` (exact `bytes` passes). | `TooLarge` |
| `max_files(n)` | Accepts at most `n` files per batch (`partition` only; ignored by `check`). | `TooMany` |

`content_types` patterns (ASCII case-insensitive, strips `; ...` parameters, whole-segment
wildcards; unsupported `*/json` and malformed `image`, `image/`, `/png` match nothing; missing MIME
fails every `content_types` filter including `*/*`):

- `application/pdf` (exact), `image/*` (subtype wildcard), `*/*` (any well-formed `type/subtype`),
  `application/*+json` (structured suffix, not `application/json`), `*/*+json` (suffix under any
  top-level type).

Direct checks:

- `check(&FileData) -> Result<(), FileRejection>`: evaluates extension, then content type, then
  size (ignores `max_files`).
- `partition(Vec<FileData>) -> (Vec<FileData>, Vec<(FileData, FileRejection)>)`: preserves order;
  `max_files` counts accepted files only so earlier rejections do not consume slots.

**Advisory only:** browser/OS-reported names, MIME types, and sizes are attacker-controllable;
validate file bytes server-side or via content sniffing before trusting uploads.

## `FileDrop`, `FileDropOrigin`, and `FileRejection`

- `FileDrop` (non-exhaustive): `files: Vec<FileData>` (`dioxus::html::FileData`: `name()`, `size()`,
  `content_type()`, `last_modified()`, plus web async readers or desktop `path()`),
  `origin: FileDropOrigin`. Helper methods `client() -> Option<Point>` and
  `element() -> Option<Point>` return drop coordinates for pointer drops and `None` for picker
  selections.
- `FileDropOrigin` (non-exhaustive): `Drop { client: Point, element: Point }` or `Picker`.
- `FileRejection` (non-exhaustive, implements `Display + Error`; keep a wildcard match arm):
  `Extension`, `ContentType` (also missing MIME), `TooLarge`, `TooMany`.

## Platform notes

- **Web:** async `read_bytes()`/`read_string()`/`byte_stream()`, no filesystem paths.
- **Desktop:** `FileData::path()` gives direct filesystem paths.
- **Windows desktop (wry):** OS file drops can be unreliable (use click-to-choose fallback), and
  wry's file drop handler and HTML5 `DataTransfer` drag-and-drop are mutually exclusive per window.

## Related references

- `Point`, `client_point`, `element_point`: [docs/api/core.md](core.md)
- Text, links, HTML from other apps: [docs/api/external-content.md](external-content.md)
