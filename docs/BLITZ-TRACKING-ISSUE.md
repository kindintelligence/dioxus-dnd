# Draft tracking issue: dioxus-native (Blitz) readiness

> Draft only - not filed. File once someone has run the crate under
> dioxus-native and can replace at least one "unknown" below with an
> observation. Numbers like (1)-(14) reference the dependency inventory in
> `docs/RENDERER-CONTRACT.md`, which carries file:line citations for every
> claim here.

---

Dioxus is shipping Blitz/dioxus-native (winit-based, no webview) as a
sibling render target. This crate's core was built renderer-honest - the
in-app drag path deliberately depends on pointer events, mounted-element
measurement and CSS, never on `DataTransfer`, JS eval or browser globals -
so a Blitz port is an audit problem, not a rewrite. This issue tracks that
audit per module.

**This is not a commitment to build a Blitz backend.** The desktop module's
tao/wry glue is explicitly out of scope here (a winit host would be its own
`HostBackend`-shaped effort, owned by the desktop architecture
reconciliation).

## Blocking questions (everything else hangs on these)

Answered by running it at alpha.4 (Blitz `0.3.0-beta.6`, macOS); see the honesty
rule in the contract for how each was tried:

1. Does Blitz deliver pointer events with `pointer_id` and `pointerType`,
   including `pointercancel`? **Yes** for mouse and touch; `pointercancel` and
   pen are in its source but were not tried. (Contract #1)
2. Does `MountedData::get_client_rect` return real layout rects? **Yes, after the
   first layout.** `onmounted` fires before it, so core waits for one. (#3)
3. Does `transitionend` fire? **No**, so a settle glide ends on core's own
   timer, 100ms after its duration. (#4)

## Module map

| Module | Verdict under Blitz | Why |
|---|---|---|
| `core::machine`, `core::modifiers`, `core::model`, `core::registry`, `core::strings`, `core::viewport` | **works as is** | pure Rust, no renderer contact |
| `core::world` + `DragSim` (`test`) | **works as is** | host-neutral by design; headless tests already prove it |
| `core::components` pointer path (`Draggable`, `DropZone`, `DndProvider`, delivery) | **works (mouse)** | pointer events in, rect measurement for hit-testing; `MountedData` pointer capture when supported (#2), with capture substitute covering `NotSupported`/in-flight |
| `core::components::overlay` (ghost + settle) | **works** | settle ends on a timer without `transitionend` (#4) |
| `core::components::pointer` hold clock (`TouchSense::Auto` long-press) | **works as is** | `dioxus-timers::sleep` (Tokio on native, zero DOM/CSS animations) (#6) |
| `a11y` reorder buttons | **works as is** | plain click handlers |
| `a11y` live region / keyboard drags | **keyboard works; live region unknown** | rows take focus from Tab, not a click (#7); `aria-live`→AccessKit mapping unverified (#8) |
| `animate` (`FlipItem`) | **works** | inline CSS transitions (#4); already the documented no-`web`-feature caveat |
| `autoscroll` | **works until its container has scrolled** (Blitz rect bug, #3) | 60 Hz clock uses `dioxus-timers` (#6), scrolls via `MountedData::scroll` (#3), and observes offsets via native `onscroll` (`ScrollEvent`) (#10) |
| `sortable`, `grid`, `tree`, `multiselect`, `canvas` | **`sortable` boards and lists and `tree` work; the rest should** | pure consumers of core + data-attribute styling (#9); `tree` spring-expand uses `dioxus-timers` (#6) |
| `files` (OS drops + click picker) | **drops work; picker does not** | drop events carry files (#11); click-to-choose relies on `document::eval`, which does nothing there (#14) |
| `dragout` (drag out to other apps) | **N/A under Blitz** | no `dragstart` event (#11) |
| `external` + `external::typed` (`serde`) | **should work** | drop events carry a `DataTransfer` (#11) |
| virtualized-list recipe (`docs/concepts/virtualized-lists.md` + gallery Archive) | **`onscroll` windowing should work; `onvisible` sentinels do not** | recipe-level only; core unaffected (#10) |
| `debug` (`DndDebugOverlay`) | **works if #13 holds** | fixed-position divs |
| `desktop` (tao/wry glue) | **N/A under Blitz, out of scope** | winit host = separate backend effort |

## Next verification pass

Mouse, keyboard and touch drags, settling, lists, boards, trees, `FlipItem` and
file drops work. Next: a real touchscreen, a real OS file drag, `SortableGrid`,
the canvas and multi-select.
