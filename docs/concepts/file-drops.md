# File drops

`FileDropZone` accepts OS file drops and native file-picker selections, runs `FileFilter`, and
delivers `FileData` batches without a `DndProvider`.

API reference: [api/file-drops.md](../api/file-drops.md).
Live demo: [Upload](https://kindintelligence.github.io/dioxus-dnd/upload)

## Mental model

- **Standalone native boundary:** Reads `Vec<FileData>` from native events (`evt.files()`), not the
  in-app drag context. In-app drags never trigger it, and OS drags never trigger `DropZone`.
- **Hover state:** `data-over="true"` and `on_hover` track OS drags only, using an enter/leave
  depth counter so hovering nested children never flickers.
- **Split callbacks:** Accepted files go to `on_files` (`FileDrop`, async supported); rejected files
  go to `on_rejected` (`Vec<(FileData, FileRejection)>`).

## Worked example

```rust,ignore
FileDropZone {
    filter: FileFilter::new()
        .content_types(["image/*"])
        .max_size(5_000_000)
        .max_files(6),
    on_files: move |drop: FileDrop| async move {
        for f in drop.files {
            let bytes = f.read_bytes().await.unwrap(); // web
            // or: let path = f.path();                // desktop
        }
    },
    on_rejected: move |bad: Vec<(FileData, FileRejection)>| { /* show f.name() + reason */ },
    class: "rounded-xl border-2 border-dashed p-8 data-over:border-blue-500",
    "Click to choose images or drop them here"
}
```

## Picker, filtering, and reading

- **Click-to-choose:** Clicking opens a headless hidden multi-file input (styling stays yours) that
  resets before each open so re-picking the same file works. Extensions and representable MIME rules
  mirror to `accept`, and every pick still runs through `FileFilter`. Picker results report
  `origin: FileDropOrigin::Picker` (`drop.client()` and `drop.element()` return `None`) and never
  toggle `data-over` or `on_hover`.
- **Filtering:** Files must pass all configured rules: `extensions` (case-insensitive terminal
  suffix), `content_types` (exact, `image/*`, `*/*`, or structured suffix wildcards like
  `application/*+json`, ignoring case/params), `max_size`, and `max_files` (rejections do not
  consume slots). Omitted/empty filter accepts all.
- **UX filter, not security:** Names, MIME types, and sizes are attacker-controllable; validate
  actual bytes server-side or via content sniffing.
- **Reading:** Metadata (`name()`, `size()`, `content_type()`, `last_modified()`) works everywhere.
  Web reads via `read_bytes()`/`read_string()`/`byte_stream()`; desktop exposes `path()`.

## Gotchas

- **Missing MIME types fail every `content_types` rule**, including `*/*`; filter by `extensions`
  when types are unreliable.
- **Suffix wildcards exclude the bare type:** `application/*+json` does not match
  `application/json`; bare subtype wildcards (`*/json`) match nothing.
- **Empty batches are silent:** Dragged text or a cancelled picker fires neither callback; use
  [External content in](external-content.md) for text and links.
- **Windows desktop (`wry`):** Native file drops and HTML5 `DataTransfer` are mutually exclusive per
  window; click-to-choose remains available.

## Related

- [External content in](external-content.md), [Drag and drop](drag-and-drop.md),
  [Styling](styling.md).
