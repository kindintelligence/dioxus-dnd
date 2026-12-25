# dioxus-dnd

[![Crates.io](https://img.shields.io/crates/v/dioxus-dnd.svg)](https://crates.io/crates/dioxus-dnd)
[![Documentation](https://docs.rs/dioxus-dnd/badge.svg)](https://docs.rs/dioxus-dnd)
[![Downloads](https://img.shields.io/crates/d/dioxus-dnd.svg)](https://crates.io/crates/dioxus-dnd)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE-MIT)
[![Dioxus 0.8 alpha](https://img.shields.io/badge/dioxus-0.8.0--alpha.4-0E6B63)](https://dioxuslabs.com)
[![MSRV 1.88](https://img.shields.io/badge/rustc-1.88%2B-orange.svg)](https://releases.rs/docs/1.88.0/)
[![CI](https://github.com/kindintelligence/dioxus-dnd/actions/workflows/ci.yml/badge.svg)](https://github.com/kindintelligence/dioxus-dnd/actions/workflows/ci.yml)

![Dark-mode multi-window showcase: live charts streaming across two windows](assets/showcase.gif)

**Pick it up. Put it anywhere.** Headless, accessible drag-and-drop primitives for
[Dioxus](https://dioxuslabs.com) - pure Rust, zero JavaScript, typed payloads, pointer, touch, and
keyboard support, FLIP motion, and multi-window desktop drags.

- **[Live gallery](https://kindintelligence.github.io/dioxus-dnd/)**: 21 interactive demos with code
  and prop tables.
- **[Documentation](docs/README.md)**: concept guides and API references (mirrored on docs.rs).
- **[LLM references](https://kindintelligence.github.io/dioxus-dnd/llms.txt)**: hosted
  [llms.txt](https://kindintelligence.github.io/dioxus-dnd/llms.txt) and
  [llms-full.txt](https://kindintelligence.github.io/dioxus-dnd/llms-full.txt) (also in-repo as
  [llms.txt](llms.txt)).

> **Note:** This project is not affiliated with or endorsed by Dioxus Labs.

## Why dioxus-dnd

- **Typed Rust payloads:** carry any `Clone` value (even live signals) through Dioxus context - no
  JSON or `DataTransfer` string round-trips.
- **One input model:** pointer events serve mouse, touch, and pen; keyboard drag-and-drop is built
  into every `Draggable`.
- **Headless and Tailwind-ready:** ships no CSS; renders semantic HTML via `as_tag` / `item_tag`
  (`ElementTag`) or zero-wrapper hooks (`use_drop_zone_attrs`, `use_draggable_attrs`), and exposes
  presence-based `data-*` attributes (`data-dragging`, `data-over`, `data-active`, `data-rejected`,
  `data-edge`, `data-intent`, `data-settling`).
- **Accessible by default (WCAG 2.2 AA):** keyboard pickup/navigation, `LiveRegion` screen-reader
  announcements, `ReorderButtons` no-drag fallback, `prefers-reduced-motion`, RTL, and `DndStrings`
  i18n.
- **Native where required:** OS file drops, file picker, external HTML/URL/text drops, and drag-out
  use real browser `DataTransfer` events.
- **Unit-testable without a browser:** `DragSim` drives complete drag interactions inside a
  `VirtualDom`.

## Install

```sh
cargo add dioxus-dnd --features web
```

| dioxus-dnd | Dioxus | Rust |
|---|---|---|
| `5.0.0-alpha.1` | `=0.8.0-alpha.4` | 1.88+ |
| `4.0` | `=0.8.0-alpha.1` | 1.88+ |
| `2.1` - `3.x` | `0.7.x` | 1.85+ |

Core has no renderer dependency (pointer capture works natively via `MountedData`). Enable `web`
for synchronous FLIP/settle measurements and Escape/blur pointer-drag cancel. See
[Feature flags](#feature-flags).

## Quick start

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card {
    id: u32,
    title: String,
}

#[component]
fn App() -> Element {
    rsx! {
        DndProvider::<Card> {
            LiveRegion::<Card> {}
            Draggable::<Card> {
                payload: Card { id: 1, title: "Ship it".into() },
                label: "Ship it",
                class: "rounded border p-3 data-dragging:opacity-40",
                "Drag me"
            }
            DropZone::<Card> {
                label: "Done",
                on_drop: move |o: DropOutcome<Card>| {
                    tracing::info!("dropped card {}", o.payload.id);
                },
                accepts: move |q: DropQuery<Card>| q.payload.id != 0,
                class: "rounded border-2 border-dashed p-4 data-over:border-blue-500 data-rejected:border-red-400",
                "Drop here"
            }
            DragOverlay::<Card> {
                settle: SettleConfig::default(),
                match_source: true,
                class: "rounded border bg-white p-3 shadow-lg",
                render: move |card: Card| rsx! { "{card.title}" },
            }
        }
    }
}
```

## Patterns

| Pattern | Primitives | Guide | API |
|---|---|---|---|
| Core drag & drop | `DndProvider`, `Draggable`, `DropZone`, `DragOverlay`, `SettleSlot`, `DragHandle` | [drag-and-drop](docs/concepts/drag-and-drop.md) | [api](docs/api/drag-and-drop.md) |
| Sortable lists & grids | `SortableList`, `SortableGrid`, `SortableCollection`, `SortableGroup` | [sortable-lists](docs/concepts/sortable-lists.md) | [api](docs/api/sortable-lists.md) |
| Boards (kanban) | `SortableProvider`, `SortableGroup`, `SortableItem`, `SortableOverlay`, `apply_group_reorder_by` | [boards](docs/concepts/boards.md) | [api](docs/api/sortable-lists.md) |
| Trees | `TreeNodeTarget`, `DropIntent`, `apply_tree_drop`, `would_create_cycle` | [trees](docs/concepts/trees.md) | [api](docs/api/trees.md) |
| Canvas | `CanvasDropZone`, `SnapGrid`, `Bounds`, `DragModifier` | [canvas](docs/concepts/canvas.md) | [api](docs/api/canvas.md) |
| Multi-select | `use_selection`, `SelectableDraggable`, `SelectionCount` | [multiselect](docs/concepts/multiselect.md) | [api](docs/api/multiselect.md) |
| File drops | `FileDropZone`, `FileFilter`, `FileDrop` | [file-drops](docs/concepts/file-drops.md) | [api](docs/api/file-drops.md) |
| External in / Drag out | `ExternalDropZone`, `ExternalDragSource`, `TypedDragSource` | [external](docs/concepts/external-content.md) · [drag-out](docs/concepts/drag-out.md) | [in](docs/api/external-content.md) · [out](docs/api/drag-out.md) |
| Multi-window desktop | `DndWorld`, `MultiWindowProvider`, `use_dnd_world_with`, `DndScope` | [multi-window](docs/concepts/multi-window.md) | [api](docs/api/multi-window.md) |
| Virtualized lists | `DropZone`, `SortableGroup`, `AutoScroll`, `use_rect_refresh` | [virtualized-lists](docs/concepts/virtualized-lists.md) | [core](docs/api/core.md) |
| Mixing payload types | `BridgeDropZone`, `bridge_drop_zone!`, `use_bridge_world` | [mixing-types](docs/concepts/mixing-payload-types.md) | [api](docs/api/mixing-payload-types.md) |
| Motion & auto-scroll | `FlipItem`, `AutoScroll`, `use_rect_refresh` | [animation](docs/concepts/animation.md) · [autoscroll](docs/concepts/autoscroll.md) | [flip](docs/api/animation.md) · [scroll](docs/api/autoscroll.md) |
| Accessibility & i18n | `LiveRegion`, `ReorderButtons`, `DndStrings`, `Direction::Rtl` | [accessibility](docs/concepts/accessibility.md) · [i18n](docs/concepts/localization.md) | [a11y](docs/api/accessibility.md) · [i18n](docs/api/localization.md) |
| Testing & debugging | `DragSim`, `DragSimProbe`, `SortSim`, `SortSimProbe`, `DndDebugOverlay` | [testing](docs/concepts/testing.md) · [debugging](docs/concepts/debugging.md) | [test](docs/api/testing.md) · [debug](docs/api/debugging.md) |

### In action

A few highlights from the [live gallery](https://kindintelligence.github.io/dioxus-dnd/) (all 21
demos include source code and prop tables):

| Boards (`SortableGroup` · FLIP · WIP caps) | Native `<table>` (`ElementTag::Tr` · `Th`) |
|:---:|:---:|
| ![Sprint board: multi-column Kanban with FLIP reflow and WIP limits](assets/components/sprint-board.gif) | ![Data table: native HTML table row and column reordering](assets/components/data-table.gif) |
| **Scheduling (`accepts` · `DropEffect` · overtime rules)** | **Canvas (`CanvasDropZone` · snap · zoom & pan)** |
| ![Shift roster: dynamic acceptance rules, overtime highlights, and drop-settle](assets/components/roster.gif) | ![Workflow builder: node canvas with snap-to-grid and live edges](assets/components/workflow.gif) |
| **Nested trees (`TreeNodeTarget` · `DropIntent`)** | **Multi-select stacks (`SelectableDraggable` · `SelectionCount`)** |
| ![Project files: hierarchical tree reordering and spring-loaded folders](assets/components/project-files.gif) | ![Mailbox: multi-select email stacks dragged into triage zones](assets/components/mailbox.gif) |

## Styling contract

Every component forwards `class` and merges `style` cleanly. State attributes are **present while
active and absent otherwise** (never `="false"`), matching both Tailwind `data-*:` variants and
plain CSS `[data-*]` selectors:

| Attribute | Found on | Present while |
|---|---|---|
| `data-dragging` | `Draggable`, `SortableItem`, `SortableList` / `SortableGrid` items | that item is being dragged |
| `data-over` | `DropZone`, `SortableGroup`, `SortableItem`, `FileDropZone`, `ExternalDropZone` | a compatible drag hovers the zone |
| `data-active` | `DropZone`, `SortableGroup`, `SortableItem`, `CanvasDropZone` | a compatible drag is in flight anywhere |
| `data-rejected` | `DropZone`, `CanvasDropZone`, `BridgeDropZone`, `SortableGroup`, `SortableItem`, `TreeNodeTarget` | a rejecting drag hovers the zone |
| `data-drop-target` | `SortableList` / `SortableGrid` items | the item whose slot the drop takes |
| `data-edge` | `DropZone` with `edge` set, `SortableItem` | `"top" \| "bottom" \| "left" \| "right"` |
| `data-intent` | `TreeNodeTarget` | `"before" \| "after" \| "into"` |
| `data-selected` | `SelectableDraggable`, `SortableItem` with `selection` | item is selected |
| `data-settling` | `DragOverlay`, `SortableOverlay`, `SettleSlot`, `SortableItem` | drop-settle glide is in flight |
| `data-disabled` | `Draggable`, `SortableItem` | dragging is disabled |

Full styling guide: [docs/concepts/styling.md](docs/concepts/styling.md).

![Inspector: collision modes, hover states, and event log](assets/components/inspector.gif)

## Accessibility

Built into every `Draggable` and `DropZone`:

- **Keyboard:** `Space`/`Enter` picks up and drops, arrows traverse zones spatially (nested zones
  use `Right`/`Left`, mirrored under `Direction::Rtl`), `Escape` cancels, and focus restores after
  remount.
- **Screen readers:** `LiveRegion::<T>` voices drag instructions and state changes via
  `aria-live="polite"`; customize or localize every phrase via `DndStrings`.
- **No-drag fallback:** `ReorderButtons` emits the same `SortEvent` as drag reordering (WCAG 2.5.7).
- **Reduced motion:** every animated element carries `data-dnd-motion` and snaps automatically under
  `prefers-reduced-motion: reduce`.
- **Motor forgiveness:** 8px drag threshold, 48px near-miss drop snap, and auto-sensing touch
  (`TouchSense::Auto`: vertical swipes scroll, hold or sideways pull drags).

Details and WCAG 2.2 compliance table:
[docs/concepts/accessibility.md](docs/concepts/accessibility.md).

![Reading list: settle overlay and aria-live announcements](assets/components/reading-list.gif)

## Multi-window desktop drags

Enable `features = ["desktop"]`, create one `DndWorld<T>` with `use_dnd_world`, render sibling
windows declaratively with `dioxus_desktop::Window`, and wrap each window in
`MultiWindowProvider<T>`. Payloads stay live Rust values across windows - no serialization required:

```rust,no_run
#[cfg(feature = "desktop")]
mod multi_window {
    use dioxus::prelude::*;
    use dioxus_desktop::{Window, WindowBuilder, WindowConfig};
    use dioxus_dnd::prelude::*;

    #[derive(Clone, PartialEq)]
    struct Card(u32);

    #[derive(Clone)]
    struct Model;
    impl Model {
        fn new() -> Self { Self }
    }

    fn board_window() -> Element {
        let (_world, _model) = use_dnd_world_with::<Card, _>(Model::new);
        let mut show_tray = use_signal(|| false);
        rsx! {
            MultiWindowProvider::<Card> {
                button { onclick: move |_| show_tray.set(true), "Open tray" }
                /* zones, overlay, live region */
            }
            if show_tray() {
                Window {
                    config: WindowConfig::new()
                        .with_window(WindowBuilder::new().with_title("Tray")),
                    onclose: move |_| show_tray.set(false),
                    TrayWindow {}
                }
            }
        }
    }

    #[component]
    fn TrayWindow() -> Element {
        let _model = use_context::<Model>();
        rsx! {
            MultiWindowProvider::<Card> {
                div { "Tray" }
            }
        }
    }
}
```

See [docs/concepts/multi-window.md](docs/concepts/multi-window.md) and
[`examples/desktop-showcase/`](examples/desktop-showcase/).

## Feature flags

| Feature | Default | What it enables |
|---|---|---|
| `web` | off | Synchronous `FlipItem` / `SettleSlot` / grab-offset DOM measurements (`web-sys`), `TransitionEvent::property_name`, `Performance::now` clock, and window Escape/blur cancel hooks. Recommended for web builds (pointer capture works natively via `MountedData` without it). |
| `serde` | off | Typed JSON `DataTransfer` interop across separate apps (`TypedDragSource`, `TypedDropZone`). |
| `desktop` | off | `MultiWindowProvider`, window geometry feed, and cross-window pointer bridge (`dioxus-desktop`). |

## Platform support

| Platform | Status |
|---|---|
| Web (`features = ["web"]`) | Native pointer capture (`MountedData`), touch auto-sense, keyboard, synchronous FLIP & settle, Escape/blur cancel. |
| Desktop single-window | Native pointer capture (`MountedData`, with capture-substitute fallback), keyboard, and native file picker. |
| Desktop multi-window: Linux/X11 | Verified end-to-end (cross-window hover, ghost handoff, drops, dead-space release). |
| Desktop multi-window: Linux/Wayland | Gracefully stays per-window (Wayland forbids global cursor coordinates). |
| Desktop multi-window: Windows (WebView2) | Verified end-to-end (mouse, touch, modifiers, close-order churn). |
| Desktop multi-window: macOS (WKWebView) | Verified end-to-end (cross-window hover, ghost handoff, live modifiers, drops, dead-space release). |

Verification details and known wry/WebView2 notes: [PLATFORMS.md](PLATFORMS.md).

## Running examples and tests

```sh
dx serve --example gallery --platform web --features web,serde
dx serve --example kanban --platform web --features web
cargo test
npm ci && npm run test:web
```

## License

Licensed under the [MIT license](LICENSE-MIT).
