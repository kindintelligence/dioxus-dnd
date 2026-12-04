# dioxus-dnd documentation

Targets dioxus-dnd `5.0.0` (unreleased; 4.0.0 is on crates.io) with Dioxus `0.8.0-alpha.1` (`cargo add dioxus-dnd`).

Two paired layers:

- **`concepts/`** - mental models, worked examples, and gotchas.
- **`api/`** - exact props, hooks, types, and defaults. Every module file in `api/` is included
  directly as rustdoc via `#![doc = include_str!(...)]` so GitHub and docs.rs stay in sync.
- **[`llms.txt`](../llms.txt)** - compact single-file API summary for coding agents.

## Directory

| Topic | Guide | API reference |
|---|---|---|
| Drag and drop | [concepts/drag-and-drop.md](concepts/drag-and-drop.md) | [api/drag-and-drop.md](api/drag-and-drop.md) |
| Architecture & core | [concepts/architecture.md](concepts/architecture.md) | [api/core.md](api/core.md) |
| Styling | [concepts/styling.md](concepts/styling.md) | contract table in guide |
| Accessibility | [concepts/accessibility.md](concepts/accessibility.md) | [api/accessibility.md](api/accessibility.md) |
| Localization | [concepts/localization.md](concepts/localization.md) | [api/localization.md](api/localization.md) |
| Touch and input | [concepts/touch-and-input.md](concepts/touch-and-input.md) | [api/drag-and-drop.md](api/drag-and-drop.md) |
| Auto-scroll | [concepts/autoscroll.md](concepts/autoscroll.md) | [api/autoscroll.md](api/autoscroll.md) |
| Drop effects | [concepts/drop-effects.md](concepts/drop-effects.md) | [api/drop-effects.md](api/drop-effects.md) |
| Sortable lists & grids | [concepts/sortable-lists.md](concepts/sortable-lists.md) | [api/sortable-lists.md](api/sortable-lists.md) |
| Boards (kanban) | [concepts/boards.md](concepts/boards.md) | [api/sortable-lists.md](api/sortable-lists.md) |
| Trees | [concepts/trees.md](concepts/trees.md) | [api/trees.md](api/trees.md) |
| Canvas | [concepts/canvas.md](concepts/canvas.md) | [api/canvas.md](api/canvas.md) |
| Multi-select | [concepts/multiselect.md](concepts/multiselect.md) | [api/multiselect.md](api/multiselect.md) |
| File drops | [concepts/file-drops.md](concepts/file-drops.md) | [api/file-drops.md](api/file-drops.md) |
| External content in | [concepts/external-content.md](concepts/external-content.md) | [api/external-content.md](api/external-content.md) |
| Dragging out | [concepts/drag-out.md](concepts/drag-out.md) | [api/drag-out.md](api/drag-out.md) |
| Mixing payload types | [concepts/mixing-payload-types.md](concepts/mixing-payload-types.md) | [api/mixing-payload-types.md](api/mixing-payload-types.md) |
| Multi-window desktop | [concepts/multi-window.md](concepts/multi-window.md) | [api/multi-window.md](api/multi-window.md) |
| Virtualized lists | [concepts/virtualized-lists.md](concepts/virtualized-lists.md) | [api/core.md](api/core.md) |
| Animation (FLIP) | [concepts/animation.md](concepts/animation.md) | [api/animation.md](api/animation.md) |
| Testing | [concepts/testing.md](concepts/testing.md) | [api/testing.md](api/testing.md) |
| Debugging | [concepts/debugging.md](concepts/debugging.md) | [api/debugging.md](api/debugging.md) |

20 interactive demos run live in the [gallery](https://kindintelligence.github.io/dioxus-dnd/).

## Linting & conventions

CI checks markdown with [rumdl](https://github.com/rvben/rumdl):

```console
cargo install rumdl --locked --version 0.2.52
rumdl check .
```

Contributor rules:

- Keep prose tight, present tense, active voice; wrap lines at 100 chars (code/tables exempt).
- Use ` - ` instead of em dashes; no emojis or filler adjectives.
- Start `api/*.md` with an H1 title and a one-sentence summary paragraph (used by rustdoc).
- Use `rust,ignore` fences for component snippets; use plain backticks (not `` [`X`] ``) for item
  names so GitHub renders cleanly.
- Verify every prop default in `api/*.md` against source.
