# Multi-window desktop drags

On desktop, create one `DndWorld<T>` and share it across windows: zones highlight across windows,
the ghost hands off under the cursor with DPI scaling, and `on_drop` receives the live Rust payload
with no serialization or native HTML5 drag-and-drop.

API reference: [api/multi-window.md](../api/multi-window.md).
Demos: [examples/desktop-showcase/](../../examples/desktop-showcase/) (live signal-backed widgets)
and [examples/desktop-multiwindow/](../../examples/desktop-multiwindow/) (board and trays).

## The mental model

- `DndWorld<T>` shares drag state across desktop windows on the main thread via Dioxus's
  thread-local signal storage, whether windows are declarative `dioxus::desktop::Window` children
  in one `VirtualDom` or separate `VirtualDom`s, so a write in window A re-renders window B
  directly.
- `use_dnd_world::<T>()` creates and provides the world once; declarative `dioxus::desktop::Window`
  children inherit it automatically from context, and `world.vdom(root)` remains available to
  pre-seed separate `VirtualDom`s while keeping normal `.with_root_context(...)` chaining. The
  world lives while its creator or any of those windows does.
- A release picks its zone the same way on every platform: the receiving window's zones are
  re-measured, then an exact hit wins, then the nearest acceptable zone within the recovery
  radius, whether the webview or the host bridge saw the release.
- `MultiWindowProvider<T>` (behind the `desktop` feature) wires geometry above `DndProvider<T>` and
  mounts `DragBridge::<T>` inside it, warning once if no world is in context or if nested under a
  same-type provider in the same OS window (providers inside child `Window` portals join
  automatically).
- Zones keep client CSS pixels (`Point`); `WindowGeometry` converts to global desktop coordinates
  (`GlobalPoint`: physical px on Windows/X11, AppKit logical points on macOS) at the world boundary
  only.

## Worked example

```rust,ignore
use dioxus::desktop::{Window, WindowBuilder, WindowConfig};
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

fn board_window() -> Element {
    let (_world, _model) = use_dnd_world_with::<Card, _>(Model::new);
    let mut tray_open = use_signal(|| false);
    rsx! {
        MultiWindowProvider::<Card> {
            button { onclick: move |_| tray_open.set(true), "Open tray" }
            // ... zones, DragOverlay, LiveRegion ...
        }
        if tray_open() {
            Window {
                config: WindowConfig::new()
                    .with_window(WindowBuilder::new().with_title("Tray")),
                onclose: move |_| tray_open.set(false),
                TrayWindow {}
            }
        }
    }
}

#[component]
fn TrayWindow() -> Element {
    let _model = use_context::<Model>();
    rsx! { MultiWindowProvider::<Card> { /* this window's zones */ } }
}
```

## Bridge, reactive state, and invariants

Pointer grabs blind non-origin webviews mid-drag, so `DragBridge` (custom hosts compose
`use_window_geometry_feed()` above `DndProvider` and `DragBridge::<T>` inside it) bridges mouse and
pen drags: cursor polling + blind-window release + `x11rb` dead-space observer on Linux X11,
AppKit `NSEvent` button/modifier polling on macOS, `WM_INPUT` raw input on Windows, and per-window
fallback on Wayland. Kill switch: `DndWorld::set_bridging(false)` or `DIOXUS_DND_NO_BRIDGE=1`
(`tracing` `debug` logs legs).

- **Reactive payloads:** Window-scoped signals die with their window. Allocate app-wide
  `Signal`/`Store` values inside `use_dnd_world_with(Model::new)` (they live in the world's
  storage, so as long as the world: while its creator or any joined window is open), or mint reclaimable
  state in a retained `DndScope` and drain handles before dropping it.
- **Lifetime:** The world and its model are freed when the creating component has unmounted and
  the last joined or `world.vdom` window has closed; nothing is kept for the life of the process.
- **Invariants:** Targets are window-qualified (`ZoneLocation { window, zone }`); receivers use
  local coords and live modifiers; hidden windows skip hit-tests; receivers own drop-settle
  (`DndWorld::claim_settle`); any close order works (origin close aborts active drag); callbacks
  revalidate ownership per
  [the callback invariant](architecture.md#callback-boundaries-are-generation-boundaries).

## Platform status

Full verification evidence lives in [PLATFORMS.md](../../PLATFORMS.md).

| Platform | Status |
|---|---|
| Linux/X11 | Verified end to end: cross-window hovers, ghost handoff, drops, dead-space release |
| Linux/Wayland | Cross-window impossible by OS design; gracefully stays per-window |
| Windows (WebView2) | Verified end to end: mouse and touch, modifiers, close-order churn |
| macOS (WKWebView) | Verified end to end: cross-window hovers, ghost handoff, modifiers, drops, dead-space release |

## Gotchas

- **Use `MultiWindowProvider` unless you own the host** (manual order: geometry above, bridge in).
- **Create drop-target windows visible** (hidden-then-shown WebView2 windows fail, wry#1639).
- **Touch is never bridged** (implicit browser capture already streams touch to the origin webview).
- **Windows sets `DeviceEventFilter::Never` only during a bridged drag** (a process-global tao
  raw-input setting that also delivers background input), restoring the default when it ends.
- **Unit-test cross-window arcs headlessly** with `DragSim`; see [Testing](testing.md).

## Related

- [api/multi-window.md](../api/multi-window.md), [Drag and drop](drag-and-drop.md),
  [Architecture](architecture.md), [Mixing payload types](mixing-payload-types.md),
  [PLATFORMS.md](../../PLATFORMS.md).
