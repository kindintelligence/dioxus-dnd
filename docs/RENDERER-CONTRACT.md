# The renderer contract

- Date: 2026-12-26 (module/symbol references against `dioxus 0.8.0-alpha.4`; Blitz
  status read from `dioxus-native-dom` at `v0.8.0-alpha.4` and Blitz `0.3.0-beta.6`)
- Purpose: enumerate every browser/DOM behavior this crate depends on, so a
  non-webview render target (Blitz / dioxus-native today, anything else
  tomorrow) can be assessed dependency-by-dependency instead of by trial
  and error.
- Companion: `BLITZ-TRACKING-ISSUE.md` (draft issue body mapping each
  module to works-as-is / needs-native-impl / N-A-under-Blitz).

**Honesty rule**: **works** means this crate was seen doing it on
dioxus-native (macOS, 2026-12-26). Mouse, keyboard and auto-scroll ran in a
real window. Touch and file drops were sent as events to the real engine
(`DioxusDocument`), with no touchscreen or OS drag. **In source** means
dioxus-native implements it in the version above but nobody has run it with
this crate; **missing** means its source lacks it; everything else is
**unknown**. Only a run promotes a status to "works".

## Summary table

| # | Behavior | Depended on by | Without it | Blitz status |
|---|---|---|---|---|
| 1 | Pointer events (`pointerdown/move/up/cancel`) | the entire pointer path | no pointer drags at all | works |
| 2 | Native pointer capture (`MountedData::{set,release}_pointer_capture`) | capture-solid mouse drags | falls back to capture substitute; already optional | in source |
| 3 | `MountedData::get_client_rect` | every rect measurement | no hit-testing: drags never find zones | works, except on a scrolled drop zone; reads the last layout |
| 4 | CSS transitions + `transitionend` | settle glide, FLIP | settle ends on a timer; FLIP jumps | transitions work; `transitionend` missing |
| 5 | `prefers-reduced-motion` media query | all motion | motion plays for users who opted out | unknown |
| 6 | Async timers (`dioxus-timers`: hold, spring-expand, auto-scroll clock) | touch hold-to-drag, tree expand, auto-scroll | none (renderer-independent via `dioxus-timers`) | structurally works (uses Tokio on native) |
| 7 | `tabindex` / keyboard focus / `keydown` | keyboard drags | no keyboard operation | works; focus rows with Tab, not a click |
| 8 | `aria-live` region | screen-reader voice | silent drags for SR users | unknown (AccessKit mapping unverified) |
| 9 | `data-*` attributes as styling contract | all visual states | unstyled states if attr selectors don't match | unknown, structurally likely (Stylo) |
| 10 | `onscroll` (`ScrollEvent`) + `onvisible` / IntersectionObserver | `AutoScroll::on_scroll`, virtualized-list recipe | `AutoScroll::on_scroll` silent on manual scrolls; virtualization recipe dead; core unaffected | `onscroll` works; `onvisible` missing |
| 11 | HTML5 `DataTransfer` / `DragEvent` | native boundary modules | file drops, drag-out, typed transport dead | drops work; drag-out missing |
| 12 | `touch-action` CSS | touch scroll-vs-drag arbitration | page pans fight drags on touch | works |
| 13 | `position: fixed` + `transform` | ghost, capture substitute | ghost mispositioned / substitute dead | works (ghost) |
| 14 | HTML file input + `document::eval` | `FileDropZone` click-to-choose | picker path dead; OS drops still work if #11 does | missing (`eval` does nothing) |

## 1. Pointer events and their fields

The whole pointer path is driven by `pointerdown/move/up/cancel` with
`pointer_id`, `pointerType`, client coordinates, and button state.

- `Draggable`: `src/core/components/draggable/options.rs` and
  `pointer_handlers.rs`
- Sortable rows and grid tiles: `src/sortable.rs`, `src/grid.rs`
- `PointerKind::from_pointer_type` (bridging policy rides `pointerType`):
  `src/core/types.rs` (`from_pointer_type`)

Without it: nothing drags by pointer. Keyboard drags (7) would be the only
input. This is the load-bearing dependency; everything else degrades,
this one doesn't.

Blitz status: **works** with a mouse and with touch; pen is in source.
`pointerdown/move/up/cancel` are delivered with
`pointer_id`, `is_primary` and a `mouse`/`pen`/`touch` pointer type.

## 2. Native pointer capture (`MountedData::{set,release}_pointer_capture`)

`src/core/platform.rs` (`PointerCapture::acquire` / `PointerCapture::release` /
`release_pointer`) uses Dioxus 0.8's native `MountedData::set_pointer_capture`
and `MountedData::release_pointer_capture` across all renderers (web, desktop,
and native) with no `web-sys` downcast required. Still optional by design: while
an async capture IPC call is in flight or when a renderer returns
`MountedError::NotSupported`, the same components render a full-viewport
"capture substitute" while a drag is in flight.

Without it: nothing new breaks that the substitute doesn't already cover;
mouse releases outside the app window reconcile by held-button state
instead of committing.

Blitz status: **in source** since alpha.4. Both calls resolve on the first poll,
as on web.

## 3. Rect measurement: `MountedData::get_client_rect`

The registry measures every zone, draggable, overlay and scroll container
through `onmounted` + `get_client_rect`:

- Zones: `src/core/hooks.rs` (`mount_and_measure_zone`) and
  `src/core/registry/mod.rs`
- Draggables (grab offset, ghost size):
  `src/core/components/draggable/pointer_handlers.rs`
- Overlay settle target & FLIP: `src/core/components/overlay.rs`, `src/animate.rs`
- Auto-scroll containers: `src/autoscroll.rs`
- Canvas: `src/canvas.rs`

Without it: rects stay empty, hit-testing finds nothing, drags pick up and
never drop. (This is a documented failure mode already: dioxus-web without
the `mounted` feature behaves exactly this way - see `Cargo.toml`'s
dev-dependency comment.)

Blitz status: **works**, with three differences from the web:

- Rects come from the last layout, and `onmounted` fires before the first one
  (all zeros). Reads that follow a render go through `platform::laid_out_rect`,
  which waits for the next layout.
- Rects ignore `transform`.
- A scrolled element's own rect is wrong: Blitz subtracts the element's own scroll
  offset from its position (`physical_unrounded_geometry`, still so in Blitz
  `0.3.0-beta.8`). `AutoScroll` undoes that (`src/core/blitz_rect.rs`) only while
  it sees its container's rect move with its own scrolling, so the correction
  stops by itself once Blitz is fixed. A drop zone that scrolls its own content is
  not corrected and is missed once scrolled.

`MountedData::scroll` works; `scroll_to` is in source.

## 4. CSS transitions + `transitionend`

The settle glide is an inline `transform` transition whose completion
handshake is `ontransitionend` (`src/core/components/overlay.rs`,
`src/sortable.rs`); `FlipItem` reorder glides are inline transitions too
(`src/animate.rs`). The near-zero-duration trick for reduced motion exists
precisely because `transitionend` still fires for a 0.01ms transition
(`src/a11y.rs`).

Without it: `FlipItem` degrades to a jump (visual only), and a settle glide
finishes on a timer instead, 100ms after its configured duration
(`TRANSITION_END_GRACE` in `src/core/components/overlay.rs`).

Blitz status: **transitions work, `transitionend` missing** in alpha.4, where
`convert_transition_data` is `unimplemented!`, so settles there end on that
timer. Blitz `0.3.0-beta.8` adds the event. `FlipItem` animates.

## 5. `prefers-reduced-motion`

Honored as an injected `@media` rule, not a JS query:
`src/a11y.rs` (`REDUCED_MOTION_CSS` / `use_reduced_motion_css`), consumed in
`src/core/components/provider.rs`, `src/core/components/overlay.rs`,
`src/animate.rs`, `src/sortable.rs`, and `src/grid.rs`.

Without it: motion plays for users who asked the OS for none - an
accessibility regression, not a functional one.

Blitz status: **unknown**.

## 6. Async timers (`dioxus-timers`): hold, spring-expand, and auto-scroll clocks

`TouchSense::Auto`'s long-press pickup (`HoldTimer`), `Tree` spring-expand
(`ExpandTimer`), and `AutoScroll`'s 60 Hz tick loop (`ScrollClock`) run on
`dioxus-timers::sleep` (`src/core/components/pointer.rs`, `src/tree.rs`,
`src/autoscroll.rs`) and emit zero DOM nodes or `<style>` keyframes.

Blitz status: **structurally works** (`dioxus-timers` runs on Tokio on native
targets and `gloo-timers` on wasm32, independent of CSS animation support).

## 7. `tabindex`, keyboard focus, `keydown`

Keyboard drags ride focusable sources: `src/core/components/draggable/options.rs`
(`tabindex`, `onkeydown`) and `keyboard.rs`; sortable rows carry the same
contract. The a11y reorder buttons (`src/a11y.rs`, `ReorderButtons`) are plain
clicks and carry no extra dependency.

Without it: no keyboard operation - which is the crate's compliance story,
so a renderer without focus/keydown is an accessibility non-starter, not a
degraded mode.

Blitz status: **works**: pick up, step, drop and cancel, with focus following the
moved row. Tab reaches any enabled element with a `tabindex` of 0 or more, but a
click does not focus one, unlike on the web. `MountedData::set_focus` works.

## 8. `aria-live` announcements

`src/a11y.rs` (`LiveRegion`): a visually-hidden `aria-live="polite"` /
`role="status"` region voices pickup/move/drop. Depends on the renderer mapping
DOM-ish attributes to a platform accessibility tree.

Without it: drags work but are silent to screen readers.

Blitz status: **unknown** (Blitz integrates AccessKit; whether live-region
semantics are mapped is unverified).

## 9. `data-*` attributes as the styling contract

All visual state is presence-based data attributes, styled by the consumer:
`data-over`/`data-active`/`data-rejected` (`src/core/components/drop_zone.rs`,
`src/sortable_kernel/components.rs`, `src/canvas.rs`),
`data-dragging`/`data-disabled` (`src/core/components/draggable/options.rs`),
`data-reorder` (`src/a11y.rs`), `data-dnd-motion` (`src/animate.rs`).

Without attribute-selector styling: functional behavior is intact but every
state is invisible. Setting the attribute itself is plain VDOM; the risk
is only on the CSS side.

Blitz status: **unknown, structurally likely to work** - attribute
selectors are core Stylo. Left unverified per the honesty rule.

## 10. `onscroll` and `onvisible` (auto-scroll and virtualized lists)

`AutoScroll` observes scrolling directly via native `onscroll` (`ScrollEvent` /
`ScrollData`), reporting offsets synchronously with zero polling
(`docs/api/autoscroll.md`). The *documented recipe* for virtualized lists
(`docs/concepts/virtualized-lists.md`; gallery Archive page,
`examples/gallery/pages/archive.rs`) also demonstrates `onvisible` sentinels.

Without it: without `onscroll`, `AutoScroll::on_scroll` and manual-scroll rect
refreshes stop firing (edge auto-scrolling via `MountedData::scroll` in
`src/autoscroll.rs` still works to the extent (3) holds); without `onvisible`,
sentinel-driven virtualization is dead.

Blitz status: **`onscroll` works** (a full `ScrollData`); **`onvisible`
missing** (`convert_visible_data` is `unimplemented!`).

## 11. HTML5 `DataTransfer` / `DragEvent` (the native boundary)

Everything that crosses the app boundary rides the native drag protocol:

- OS file drops: `src/files.rs` (`ondragover/enter/leave/drop`)
- Drag-out to other apps: `src/dragout.rs` (`ondragstart` + outbound
  `DataTransfer`)
- Typed/plain interop transport: `src/external.rs` and `external::typed`
  (`serde` feature)

Without it: these three modules are inert. In-app drags (the entire core)
never touch `DataTransfer` by design - the 2.0 "one input model" split
exists precisely so the pointer path has zero native-DnD dependency.

Blitz status: **drops work, drag-out missing**. `FileDropZone` highlights and
delivers dropped files; there is no `dragstart` event for `dragout`.

## 12. `touch-action`

Scroll-vs-drag arbitration on touch is CSS-declared:
`touch-action: pan-y pinch-zoom` for `TouchSense::Auto`
(`src/core/components/pointer.rs`), `none` for `Immediate`, and `none` on every
capture-substitute shield (`src/core/components/draggable/options.rs`,
`src/sortable.rs`, `src/grid.rs`).

Without it: on a touch-capable renderer, native panning and drag gestures
fight (the browser starts a pan mid-drag). On a renderer with no native touch
panning there is nothing to arbitrate and the dependency vanishes.

Blitz status: **works**: a swipe scrolls, and a hold or a sideways pull drags.
Touch panning honors `touch-action`, including `none` and `pan-y`.

## 13. `position: fixed` + `transform` layout semantics

The drag ghost is a `position: fixed` element following the pointer
(`src/core/components/overlay.rs`), the settle glide is pure `transform` on top
of a stationary layout rect (`src/core/components/overlay.rs`), and the capture
substitute is a fixed full-viewport shield (see 2).

Without correct fixed-positioning/transform: the ghost detaches from the
pointer or the substitute fails to cover the viewport - both visually
fatal for pointer drags.

Blitz status: **works** for the ghost and its settle glide. The capture
substitute has not been exercised, as native capture succeeds.

## 14. HTML file input + `document::eval`

`FileDropZone` keeps its headless wrapper and renders a hidden
`input[type=file][multiple]` (`src/files.rs`). Its wrapper click handler uses
Dioxus's document evaluator to clear and click that input; `onchange` then
reads `FormEvent::files()` and enters the same filtering/callback path as a
drop. No CSS or layout behavior is part of this dependency.

Without it: clicking the zone cannot open a picker. The OS-drop path remains
independent and continues to work to the extent (11) holds; `FileFilter`
itself is pure Rust.

Blitz status: **missing in the current implementation**. dioxus-native's
`document::eval` does nothing, so our click handler cannot open the picker.

## What core explicitly does NOT depend on

Worth stating so ports don't defend against ghosts: no `document.*` /
`window.*` globals, no JS `eval` on the core drag path, no native HTML5 DnD
for in-app drags, and - outside the optional `web` feature - no `web-sys` at
all (timers use `dioxus-timers`, pointer capture uses `MountedData`, and
`AutoScroll` uses native `onscroll`).
The gesture machine (`src/core/machine.rs`), modifiers
(`src/core/modifiers.rs`), registry, world, and `DragSim` test harness are
pure Rust and renderer-independent by construction.
