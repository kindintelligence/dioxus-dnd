# Multi-window API reference

Desktop windowing glue (`desktop` feature) and core world/model-lifetime APIs for cross-window
drags.

Concept guide: [docs/concepts/multi-window.md](../concepts/multi-window.md). Platform verification:
[PLATFORMS.md](../../PLATFORMS.md).

- `desktop` feature (`dioxus_dnd::desktop`, pulls `dioxus-desktop`): `MultiWindowProvider` (also in
  prelude when enabled), `use_window_geometry_feed`, `DragBridge`.
- Core (always compiled, platform-free): `DndWorld`, `use_dnd_world`, `use_dnd_world_with`,
  `DndScope`, `WindowKey`, and `Size` are in the prelude; host-level plumbing (`GlobalDrop`,
  `use_joined_window`, `JoinedWindow`, `WindowGeometry`, `FocusStamp`, `WindowRecord`,
  `ZoneLocation`, `GlobalPoint`, `ScaleFactor`) is imported from `dioxus_dnd::core`.

```rust,no_run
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
    let mut show_popup = use_signal(|| false);
    rsx! {
        MultiWindowProvider::<Card> {
            button { onclick: move |_| show_popup.set(true), "Open" }
            if show_popup() {
                Window {
                    config: WindowConfig::new()
                        .with_window(WindowBuilder::new().with_title("Popup")),
                    onclose: move |_| show_popup.set(false),
                    Popup {}
                }
            }
        }
    }
}

#[component]
fn Popup() -> Element {
    let _model = use_context::<Model>();
    rsx! { MultiWindowProvider::<Card> { div { "Popup" } } }
}
```

## `MultiWindowProvider` (`desktop`)

One-per-window desktop provider: runs `use_window_geometry_feed` above `DndProvider<T>`, forwards
`dir`, `release`, and `on_event`, and mounts `DragBridge<T>` inside. Emits one `tracing::warn!` if
no `DndWorld<T>` is in context (falls back to isolated state) or if nested under an existing
`DndProvider<T>` in the same OS window (a child `dioxus::desktop::Window` portal rendered under
another window's provider still joins `DndWorld<T>` automatically).

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `dir` | `Direction` | `Ltr` | Forwarded to `DndProvider` for keyboard navigation and spatial order. |
| `release` | `ReleasePolicy<T>` | default policy | Collision detector, recovery radius, and hover retention forwarded to `DndProvider`. |
| `on_event` | `Option<EventHandler<DndEvent<T>>>` | `None` | Optional drag lifecycle observer forwarded to `DndProvider`. |
| `children` | `Element` | required | Zones, `DragOverlay`, `LiveRegion`, and app content. |

Manual wiring for custom hosts or extra host-side observation (non-tao hosts supply their own
`WindowGeometry` and drive `DndWorld` host methods directly):

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::desktop::{use_window_geometry_feed, DragBridge};
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card(u32);

fn manually_wired_desktop_window() -> Element {
    use_window_geometry_feed(); // parent scope: available when join runs
    rsx! { DndProvider::<Card> { DragBridge::<Card> {} } }
}
```

## `use_window_geometry_feed` (`desktop`)

`fn use_window_geometry_feed() -> WindowGeometry`

Provides and feeds a window's `WindowGeometry` from tao move, resize, scale, cursor-enter, and
focus events. Call above `DndProvider`.

- Eligibility follows `is_visible() && !is_minimized()`; hidden/minimized windows keep last
  placement for restore but cannot win global hit-testing.
- Starts inert (`WindowGeometry::inert()`) until platform capability confirms global coordinates; on
  Linux, Wayland leaves geometry cleared (per-window fallback). Failed X11 position reads keep the
  X11 decision and recover on later events.
- `Destroyed` clears geometry and marks ineligible.

## `DragBridge` (`desktop`)

Zero-DOM host bridge rendered inside `DndProvider<T>` (no-op if unjoined). Prop:
`phantom: PhantomData<T>` (internal; do not set).

- **Gating and generations.** Bridges only `!PointerKind::implicitly_captured()` drags (mouse and
  pen; touch stays with browser capture so Windows touch-synthesized mouse events cannot
  double-drive or prematurely end drags). Honors the world kill switch. Every leg is idempotent and
  revalidates its composite generation (world generation + tracked source session) before acting.
- **Platform legs.** Portable cursor polling runs every 30ms from the origin window. Linux X11
  adds blind-window release plus an `x11rb` root-pointer button-mask observer for releases over
  desktop dead space; Wayland degrades to per-window drags. macOS/WKWebView normalizes into AppKit
  logical points and polls safe `objc2-app-kit` `NSEvent::pressedMouseButtons` and
  `NSEvent::modifierFlags_class` for foreign-window/dead-space releases and live modifiers.
  Windows/WebView2 uses a `WM_INPUT` raw-input leg (pointer, buttons, modifiers) that sets
  `DeviceEventFilter::Never` process-globally only while a bridged drag is in flight (it also
  delivers background input) and restores tao's default when the drag ends, plus a tripwire that
  warns once per drag without acting if tao delivers `CursorMoved`/`MouseInput`.
- **Shared tao events.** `ModifiersChanged` updates live world modifiers; `Resized` and
  `ScaleFactorChanged` refresh that window's zone rects (via `refresh_window_rects(joined.key)`).
- **Diagnostics.** `tracing` at `debug` logs `"bridge leg engaged"` with `leg` set to
  `macos-nsevent`, `x11-deadspace`, `release`, or `raw-input`.

## `DndWorld`

`Copy` shared drag world: one `DndContext<T>` plus a joined-window table. Payloads cross windows as
live Rust values (no serialization). Zones remain in per-window client CSS px; world hit-testing
operates in global desktop coordinates (`GlobalPoint`: physical px on Windows/X11, AppKit logical
points on macOS) using each window's `WindowGeometry`. Without geometry (e.g. Wayland), drags
degrade to single-window.

A world lives while the component that created it (`use_dnd_world`) is mounted, or while any
window is joined to it or was built with `vdom`, so any window close order is safe: closing a
window prunes it, aborts any drag originating there, and clears hover if it was hovered. When the
last of those goes, the world's state is freed. Declarative `dioxus::desktop::Window` children
inherit `DndWorld<T>` and join as distinct OS windows; nested same-type providers within one OS
window shadow normally.

The world keeps no drag phase of its own: whether its drag is dragging or settling is read from
its `DndContext`, joined with the window the drag started from. A drag ended through the context
alone is over for the world too.

Construction, lookup, and geometry:

| Method | Behavior |
|---|---|
| `new()` / `Default` | Creates a world (inside a Dioxus app) that lives while the owner current at the call (normally the calling component) does, or any joined/`vdom` window. Prefer `use_dnd_world`. |
| `vdom(root: fn() -> Element) -> VirtualDom` | Creates a separate `VirtualDom` with this world in root context (for custom hosts or headless tests; declarative `Window` children inherit the world), keeping the world alive until that VDOM drops; chain `with_root_context(model)` after. |
| `context() -> DndContext<T>` | Shared context re-provided by every joined provider. |
| `record(key) -> Option<WindowRecord<T>>` | Non-subscribing lookup of a joined window. |
| `joined(key) -> Option<JoinedWindow<T>>` | Non-subscribing lookup returning the `JoinedWindow` handle for a joined window. |
| `windows() -> Vec<WindowRecord<T>>` | All joined windows in join order (subscribing read). |
| `window_under(global: GlobalPoint) -> Option<WindowRecord<T>>` | Eligible window containing `global` (global desktop coordinates), most recently focused first. |
| `resolve_global(global: GlobalPoint) -> Option<(WindowRecord<T>, Point)>` | Resolves `GlobalPoint` to `(window, client CSS px)`. |
| `refresh_all_rects()` | Re-measures zones in every joined window within its own runtime. |

Host-side drive (all gated by bridging kill switch except `cancel_drag`; idempotent, serialized on
the event-loop thread, and re-checks source session/live state so synchronous replacement drags in
callbacks are preserved):

| Method | Behavior |
|---|---|
| `start_from(key, start)` | Starts a custom source's drag (`DragStart<T>`) from window `key`; `Draggable` does the same at pickup. |
| `track_global(global: GlobalPoint)` | Converts `GlobalPoint` to origin client px, updates shared pointer, and updates cross-window hover. No-op when idle or origin unknown. |
| `drop_at_global(global: GlobalPoint) -> GlobalDrop` | Completes drop (`T: PartialEq`) in the window under `global`, choosing the target exactly as the `Draggable` gesture does (re-measure that window's zones, exact hit, then its `recovery_radius`). Returns `GlobalDrop::Delivered(ZoneLocation)`, `Measuring` (rects read asynchronously, as on desktop: the drop lands or cancels when they arrive; until then further releases also return `Measuring` and `track_global` stands down), `Missed` (nothing took it; the drag was cancelled, or a callback replaced it), or `Ignored` (no bridged pointer drag in flight). `.location()` gives `Option<ZoneLocation>`. |
| `cancel_drag()` | Aborts active drag from host; stays live even when bridging is disabled. |
| `modifiers()` / `update_modifiers(m)` | Reads or updates live host modifiers (late events after completion ignored). |
| `origin_window()` / `active_record()` | Origin window's key or record for the in-flight drag. |
| `global_pointer() -> Option<GlobalPoint>` | Active pointer in global desktop coordinates, or `None` when unresolved or once the world's drag is over (however it ended). |

Drag metadata, settle routing, and bridging kill switch:

| Method | Behavior |
|---|---|
| `source_location()` / `over_location()` | Window-qualified `Option<ZoneLocation>` for active drag source or hover. |
| `rejected_locations() -> Vec<ZoneLocation>` | Window-qualified drop zones under the pointer currently rejecting the active drag. |
| `drag_session() -> Option<DragSessionId>` | Tracked pointer-drag session this world anchored, while the context still owns it (through delivery, until the source is notified). |
| `claim_settle(key)` | Elects `key` to present the next settle glide (automatic for built-ins; required before custom `take_settling`; survives origin window close). |
| `finish_settle_from(key) -> bool` | Finishes settle from its elected window and clears world metadata. |
| `settling_in() -> Option<WindowKey>` | Elected window for the active settle glide. |
| `set_bridging(enabled)` / `bridging_enabled()` | Runtime toggle for host-side bridging; when off, degrades to per-window drags (local drags/settle/delivery/`cancel_drag` stay live). Initialized once from `DIOXUS_DND_NO_BRIDGE` (any non-empty value except `"0"` disables). |

## `use_dnd_world`, `use_dnd_world_with`, and `DndScope`

- `use_dnd_world<T: Clone + 'static>() -> DndWorld<T>`: creates a world and provides it in
  context. Call once in the root window; declarative `dioxus::desktop::Window` children inherit it
  (`world.vdom(root)` remains for separate `VirtualDom`s). It lives while the calling component is
  mounted or any joined/`vdom` window is open, then is freed; a remount creates a fresh world.
- `use_dnd_world_with<T, M: Clone + 'static>(init: impl FnOnce() -> M) -> (DndWorld<T>, M)`:
  creates a world as `use_dnd_world` does and runs `init` once inside its storage, providing both
  in context. The model (its `Signal`s and `Store`s, and signals copied out of it) lives exactly as
  long as the world, so any close order is safe. Declarative `Window` children inherit `M`; seed it
  into separate `VirtualDom`s after `world.vdom(root)`. Allocate owner-backed values synchronously
  inside `init`. State for one component needs no world: use Dioxus's `use_context_provider`.
- `DndScope`: cloneable `Rc`-shared reclaimable owner pair (`DndScope::new()` / `Default`,
  `scope.with(|| ...)` inside a Dioxus runtime) for dynamic per-window state. Remove shared handles
  from the app model and ensure all read/write guards have dropped before dropping the last clone
  (active guards can panic unsync recycling or block sync recycling). See the
  [`desktop-multiwindow` example](../../examples/desktop-multiwindow/src/main.rs).

## `use_joined_window` and `JoinedWindow`

`fn use_joined_window<T: Clone + 'static>() -> Option<JoinedWindow<T>>`

Returns the enclosing `DndProvider`'s membership (`None` if isolated; shadows with nested
providers). For another joined window, call `world.joined(key) -> Option<JoinedWindow<T>>`.
`JoinedWindow<T>` (`Copy`, `#[non_exhaustive]`) exposes fields `world: DndWorld<T>`,
`key: WindowKey`, and `geometry: WindowGeometry`:

| Method | Behavior |
|---|---|
| `location(zone) -> ZoneLocation` | Qualifies a local `ZoneId` with this window's key. |
| `enter(location)` / `clear_hover()` | Sets window-qualified world hover or clears both world and legacy hover. |
| `is_over(zone) -> bool` | Whether this `(window, zone)` owns the world hover. |
| `is_rejected(zone) -> bool` | Whether this `(window, zone)` is currently rejecting a hovered drag. |
| `local_pointer() -> Option<Point>` | Global pointer in this window's client CSS px (origin window keeps context-local fallback if geometry vanishes). |

## `WindowGeometry`

`Copy` reactive placement handle per window (provider creates an unset one if none is in context).
Reads are dead-safe and degrade to unknown geometry after VDOM teardown so late OS callbacks never
panic.

| Method | Behavior |
|---|---|
| `new()` / `Default` | Fresh geometry owned by current scope; starts eligible once placement is set. |
| `inert()` | Fresh geometry starting ineligible until the host confirms global support and calls `set_eligible(true)`. |
| `set(origin: GlobalPoint, size: Size, scale: ScaleFactor)` | Updates global origin, size, and scale (equality-guarded; ignores non-finite origin or non-positive size). |
| `clear()` | Clears placement; window falls back to single-window drags. |
| `set_eligible(bool)` / `eligible()` | Toggles/reads (subscribing, dead-safe) global hit-test eligibility without discarding placement. |
| `mark_focused()` / `focus_stamp() -> Option<FocusStamp>` | Advances/reads monotonic focus stamp (`None` until focused) to break overlap ties. |
| `live() -> bool` | Subscribing, dead-safe check that placement is known and eligible. |
| `to_global(client: Point) -> Option<GlobalPoint>` | Converts client CSS px to global desktop coordinates (`None` until placement is known). |
| `to_client(global: GlobalPoint) -> Option<Point>` | Converts global desktop coordinates to client CSS px (`None` until placement is known). |
| `contains_global(global: GlobalPoint) -> bool` | Non-subscribing, edge-inclusive containment check (false if unknown or ineligible). |
| `origin() -> Option<GlobalPoint>` / `size() -> Option<Size>` | Client-area origin and size in global desktop coordinates, if known. |
| `scale() -> ScaleFactor` | Window display scale factor (`ScaleFactor::ONE` when unset). |

## `WindowKey`, `FocusStamp`, `WindowRecord`, and `ZoneLocation`

- `WindowKey`: opaque joined-window id (`WindowKey::new(u32)` / `try_new(u64)` for explicit `< 2^32`
  ids, `WindowKey::auto()` for process-unique `>= 2^32` ids, `as_u64()`, `is_auto()`, `From<u32>`,
  `Display`, `Copy`, `Eq`, `Ord`, `Hash`).
- `FocusStamp`: opaque monotonic focus counter (`as_u64()`, `Display`, `Copy`, `Eq`, `Ord`, `Hash`).
- `WindowRecord<T>` (`Copy`): public fields `key: WindowKey`, `geometry: WindowGeometry`,
  `registry: ZoneRegistry<T>` (plus private per-window settle flag and re-measure callback).
- `ZoneLocation` (`Copy`, `Hash`, `Ord`, `Display`): `{ window: WindowKey, zone: ZoneId }`,
  allowing separate windows to reuse explicit `ZoneId`s without colliding.

## Related references

- Context, registry, `Point`, `ZoneId`, `PointerKind`: [docs/api/core.md](core.md)
- Window components (`DndProvider`, `Draggable`, `DropZone`, `DragOverlay`):
  [docs/api/drag-and-drop.md](drag-and-drop.md)
- Ownership rules and example: [docs/concepts/multi-window.md](../concepts/multi-window.md),
  [`desktop-multiwindow`](../../examples/desktop-multiwindow/src/main.rs),
  [PLATFORMS.md](../../PLATFORMS.md)
