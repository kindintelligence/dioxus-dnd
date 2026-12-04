# Core API reference

Shared primitives for model ownership, drag state, hooks, the zone registry, the gesture machine,
and core geometry and identity types.

Concept guide: [docs/concepts/architecture.md](../concepts/architecture.md). Ready-made components
re-exported here (`DndProvider`, `Draggable`, `DropZone`, `DragHandle`, `NoDrag`, `DragOverlay`,
`SettleSlot`, `ParentZone`) are documented in [docs/api/drag-and-drop.md](drag-and-drop.md).

`dioxus_dnd::prelude` re-exports only the app-facing names. Import these from `dioxus_dnd::core`
instead: geometry and viewport helpers (`edge_of`, `effective_effect`, `apply_modifiers`,
`client_point`, `element_point`, `screen_to_world`, `world_to_screen`, `screen_delta_to_world`,
`world_delta_to_screen`), the gesture machine (`transition`, `transition_with`, `GesturePhase`,
`GestureEvent`, `GestureEffect`, `Promotion`, `PointerId`), collision internals (`Collision`,
`CollisionRequest`, `ZoneCandidate`, `rank_collisions`), `Step`, `SettleGeneration`, and
multi-window plumbing (`GlobalPoint`, `ScaleFactor`, `FocusStamp`, `WindowGeometry`,
`WindowRecord`, `ZoneLocation`, `JoinedWindow`, `use_joined_window`, `BridgeGeometry`).

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card(u32);

#[component]
fn TargetInspector() -> Element {
    let dnd = use_dnd::<Card>();
    let registry = use_zone_registry::<Card>();
    let target_rect = dnd.over().and_then(|id| registry.cached_rect(id));
    rsx! { "{target_rect:?}" }
}
```

## Model ownership

Core, platform-dependency-free lifetime primitives re-exported in the prelude (wiring and teardown:
[docs/api/multi-window.md](multi-window.md)):

- `use_dnd_model(world, init)` runs `init` once inside `world`'s storage, provides the model in
  context, and returns it; it lives exactly as long as the world (any joined or `world.vdom` window
  keeps it). Allocate owner-backed values synchronously inside `init`; existing signals/stores
  cannot be reparented. For one component's state use Dioxus's `use_context_provider`.
- `DndScope::new()` creates an `Rc`-shared reclaimable owner pair; `scope.with(|| ...)` allocates
  signals or stores under it inside an active Dioxus runtime. State lives until the last clone
  drops, which must happen only after all owned read/write guards release (recycling borrowed
  storage can panic or block).

## `DndContext<T>`

`Copy` handle to shared drag state, provided by `use_dnd_provider` or `DndProvider` and consumed
via `use_dnd`. Backed by `Store<DragState<T>>` with per-field lenses so render-time reads subscribe
only to the field touched.

Read accessors:

| Method | Returns | Meaning |
|---|---|---|
| `dragging()` / `payload()` | `bool` / `Option<T>` | Active drag (`false` while settling) / clone of active or settling payload. |
| `drag_id()` / `has_explicit_drag_id()` | `Option<DragId>` / `bool` | Stable active draggable id / whether it was explicitly supplied. |
| `drag_session_id()` | `Option<DragSessionId>` | Fresh identity of the active tracked session (pointer or keyboard). |
| `over()` / `source()` | `Option<ZoneId>` | Currently hovered zone / origin zone. |
| `rejected_over()` / `is_rejected_over(zone)` | `Vec<ZoneId>` / `bool` | Zones under the pointer currently rejecting the active drag. |
| `pointer()` / `grab()` | `Point` | Last client pointer position / grab offset inside the dragged element. |
| `source_rect()` | `Option<Rect>` | Measured pickup client rect; `None` until measured or if unset. |
| `effect()` / `mode()` | `DropEffect` / `DragMode` | Base drop effect / input mode (`Pointer(PointerKind)` or `Keyboard`). |
| `pointer_kind()` | `Option<PointerKind>` | Active pointer device during `DragMode::Pointer`, or `None` for keyboard drags. |
| `settling()` / `settle_generation()` | `Option<Rect>` / `Option<SettleGeneration>` | Destination rect and monotonic generation token of an active settle glide. |
| `announcement()` | `String` | Current screen-reader announcement text. |

Drive and helper methods:

| Method | Behavior |
|---|---|
| `start(payload, source, pointer, grab, effect, mode)` | Starts a custom drag, resetting all fields (`mode` carries `PointerKind`; `source_rect` defaults to `None`). |
| `start_with_id(id, start)` | Starts a drag with explicit `DragId` and `DragStart<T>` (non-exhaustive: `DragStart::new(payload, pointer)` plus `with_source`, `with_grab`, `with_effect`, `with_mode`, `with_pointer_kind`, `with_source_rect`). |
| `update_pointer(point)` | Granular, equality-guarded pointer update. Exact `(0, 0)` is accepted only within 256 CSS px of the prior point, filtering synthetic viewport jumps. |
| `enter(zone)` / `leave(zone)` | Granular hover updates (no-op unless dragging). `leave` clears only if `zone` is still current. |
| `take()` | Consumes payload, returning `Some((payload, source))`, and resets all state. |
| `take_settling(to: Rect)` | Like `take`, but keeps `payload` readable, clears `over`, sets `dragging()` false, and records `settle`. In a joined `DndWorld`, claim settle first ([multi-window.md](multi-window.md)). |
| `retarget_settle(to: Rect)` | Equality-guarded update of an in-flight settle rect (no-op unless settling). |
| `finish_settle()` / `finish_settle_generation(gen)` | Ends settle and resets state (no-op unless settling). The generation form checks `SettleGeneration` against `settle_generation()` and returns `bool`. |
| `cancel()` / `cancel_with_reason(reason)` | Aborts the drag (`CancelReason::User` or explicit) and resets state; tracked sources complete once. |
| `set_pointer_kind(kind)` / `set_source_rect(rect)` | Sets `mode` to `DragMode::Pointer(kind)` or records pickup rect (for `DragOverlay { match_source: true }`) on custom sources. |
| `request_refocus(payload)` / `claim_refocus(&payload)` | Schedules or consumes (`T: PartialEq`, first claimant wins) post-keyboard-drop focus restoration. |
| `announce(msg)` | Pushes text to `LiveRegion`. |
| `snapshot()` | Returns `DragSnapshot<T>` with identity, session, target, geometry, and input metadata. |
| `from_parts(state, announcement)` | Wraps a caller-owned store and announcement signal. Handles over one store share its drag phase; a store already holding a `payload` (or `settle`) starts dragging (or settling). Transition through these methods: writing `payload`/`settle` directly is not a transition. Prefer `use_dnd_provider`. |

`Draggable` drags are session-tracked (`DragSessionId`) so `on_drag_end` fires once even if the
source unmounts mid-drop.

## `DragState<T>`

`#[non_exhaustive]` `Store` record (`DragState::default()` is idle: all `None`, zero points):

| Fields | Type | Meaning |
|---|---|---|
| `payload` | `Option<T>` | Active or settling payload. |
| `source` / `over` | `Option<ZoneId>` | Origin zone / currently hovered zone. |
| `pointer` / `grab` | `Point` | Client pointer position / grab offset inside dragged element. |
| `effect` / `mode` | `DropEffect` / `DragMode` | Requested effect / `Pointer(PointerKind)` or `Keyboard`. |
| `source_rect` / `settle` | `Option<Rect>` | Pickup rect for size-matched ghosts / settle destination (`dragging()` false, `payload` readable). |
| `refocus` | `Option<T>` | Payload awaiting post-keyboard-drop focus restoration. |

Stable identity, tracked session, live modifier-adjusted effect, and terminal phase are read via
`DndContext` accessors rather than `DragState` fields.

## Hooks and native event helpers

| Hook / Function | Returns | Behavior |
|---|---|---|
| `use_dnd_provider::<T>()` | `DndContext<T>` | Provides context, zone registry, and `RectRefresh`; auto-joins an ancestor `DndWorld<T>` ([multi-window.md](multi-window.md)). |
| `use_dnd::<T>()` / `try_use_dnd::<T>()` | `DndContext<T>` / `Option<DndContext<T>>` | Nearest context; `use_dnd` panics if missing, `try_use_dnd` returns `None`. |
| `use_zone_registry::<T>()` / `try_use_zone_registry::<T>()` | `ZoneRegistry<T>` / `Option<ZoneRegistry<T>>` | Provider's registry; panicking and fallible forms. |
| `use_zone_id()` | `ZoneId` | Stable auto-generated id for this component instance. |
| `use_rect_refresh()` / `try_use_rect_refresh()` | `RectRefresh` / `Option<RectRefresh>` | Provider tree's re-measure channel; panicking and fallible forms. |
| `use_dnd_monitor::<T>(handler)` | `()` | Subscribes to `DndEvent<T>` lifecycle events; unsubscribes on unmount. |
| `use_drop_zone_attrs` / `use_draggable_attrs` | `DropZoneAttrs` / `DraggableAttrs` | Headless target/source hooks without wrapper elements ([drag-and-drop.md](drag-and-drop.md#headless-attribute-hooks)). |
| `client_point(&DragEvent)` | `Point` | Viewport coordinates of a native `DragEvent`. |
| `element_point(&DragEvent)` | `Point` | Element-relative coordinates of a native `DragEvent`. |

`use_bridge_world`, `BridgeGeometry`, and `BridgeWorld` are documented in
[docs/api/mixing-payload-types.md](mixing-payload-types.md).

## Zone registry

Mirrors mounted `DropZone`s so virtualized lists work unmodified
([docs/concepts/virtualized-lists.md](../concepts/virtualized-lists.md)). Queries snapshot
candidates before invoking acceptance callbacks, making reentrant mutations safe.

### `ZoneRecord<T>`

`#[non_exhaustive]`; construct via `ZoneRecord::new(id, on_drop)` and set optional fields
(effect/edge policy is set via `DropZone` props). Methods: `cached_rect()`, `mounted_handle()`.
Fields: `id: ZoneId`, `parent: Option<ZoneId>` (enclosing zone), `label: Option<String>`,
`on_drop: Callback<DropOutcome<T>>`, `accepts: Option<Callback<DropQuery<T>, bool>>` (`None`
accepts every drag), `priority: i32`
(collision tie-breaker, higher wins, default `0`), `mounted: Option<Rc<MountedData>>` (update via
`set_mounted`), and `rect: Option<Rect>` (update via `set_rect_if_present`).

### `ZoneRegistry<T>`

`Copy` handle storing zones in registration order (replacing a same-id record retains its slot).
Mutators degrade to no-ops on teardown or borrow collision, logging a `trace` event under
`dioxus_dnd::registry`.

Registration and measurement (`ZoneRegistration` tokens expose `const fn`
`ZoneRegistration::zone_id() -> ZoneId` and drop stale async writes):

| Method | Behavior |
|---|---|
| `new()` | Creates an empty registry in the current scope (`Default` delegates to `new`). Prefer `use_dnd_provider`. |
| `register(record)` | Adds or replaces in place; returns `ZoneRegistration` (`zone_id() -> ZoneId`). |
| `unregister(id)` / `unregister_registration(reg)` | Removes zone on unmount; the registration form ignores stale tokens. |
| `sync_label(id, label)` | In-place label sync; no-op if unchanged or unknown. |
| `release_policy()` / `set_release_policy(policy)` | Reads or updates collision detector, recovery radius, and hover retention. |
| `set_mounted(reg, mounted)` / `set_rect_if_present(reg, rect)` | Updates only if `reg` is still current; never resurrects unmounted zones. |
| `set_rect(id, rect)` | Synchronous rect write for layout adapters and headless tests. |
| `refresh_rects()` / `measure_all()` | Re-measures mounted zones: fire-and-forget (`refresh_rects`) or `async` awaited (`measure_all`). With the `web` feature both read rects synchronously, so `cached_rect` is fresh when the call returns. |

Lookups (non-subscribing peeks except `records()`), spatial keyboard navigation (top-to-bottom with
1 CSS px row tolerance, then `Ltr`/`Rtl` reading order; unmeasured last), and hit-testing:

| Method | Behavior |
|---|---|
| `get(id)` / `cached_rect(id)` / `mounted_handle(id)` / `contains(id)` | Single-zone queries; check `contains` before ascending across mixed-type `parent` ids. |
| `records()` | All records in registration order (subscribing read for renderers/devtools). |
| `acceptable(&query)` | Filters and negotiates `accepts` and `allowed_effects` (`DropQuery::new(payload)` for payload-only). |
| `direction()` / `set_direction(dir)` | Spatial ordering direction (`DndProvider::dir` syncs it). |
| `step_zone(current, &query, step)` | Cyclic `Step::Next` / `Step::Prev` acceptable zone in spatial order. |
| `parent_of(id)` / `ascend(current)` | Raw parent vs parent present in this registry. |
| `children_of(parent, &query)` / `first_child(id, &query)` / `step_sibling(current, &query, step)` | Spatially ordered hierarchical queries (`parent: None` = root level; `step` is `Step::Next` / `Step::Prev`). |
| `hit_test(point)` | Last record in registry order containing `point` (CSS `z-index`, stacking contexts, and portals are not inspected). |
| `resolve(&query, point, active_rect, max_distance)` | Full target policy + collision detector + effect negotiation. Default `PointerWithin` prefers later containing zone, then nearest edge within `max_distance` (48px default). |
| `resolve_hover(&query, point, active_rect, current)` | Policy resolution with optional `HoverRetention::Sticky` retention of `current`. |

### `RectRefresh`

Type-erased re-measure channel shared across a provider tree (nested providers inherit the
outermost; `AutoScroll` pings it automatically; idle providers skip work): `RectRefresh::new()`
(`Default`), `refresh_all()`, `len()`, and `is_empty()`. Under `web`, a `Draggable` pointer drag
also re-measures on any page or container scroll by itself; ping `refresh_all()` for layout shifts
that do not scroll (an expanding panel, a resized sidebar).

## Collision and release policy

`DndProvider` accepts a `ReleasePolicy<T>`:

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card(u32);

#[component]
fn App() -> Element {
    rsx! {
        DndProvider::<Card> {
            release: ReleasePolicy::strategy(CollisionStrategy::ClosestCorners)
                .with_recovery_radius(32.0)
                .with_retention(HoverRetention::Sticky),
            div { "Board" }
        }
    }
}
```

- `CollisionStrategy`: `PointerWithin` (default), `ClosestCenter`, `ClosestCorners`,
  `RectIntersection`.
- `CollisionDetector<T>`: `BuiltIn(CollisionStrategy)` (default `PointerWithin`),
  `FirstMatch(Vec<CollisionStrategy>)` (shorthand `ReleasePolicy::first_match(strategies)` first
  tries exact hits across all listed strategies in order so a later exact hit beats an earlier
  recovery snap; when no exact hit matches and `recovery_radius > 0`, recovery tries proximity
  strategies `ClosestCenter` / `ClosestCorners` in listed order before falling back to edge-snap
  recovery on containment/intersection strategies like `PointerWithin` / `RectIntersection`),
  `Fn(fn(CollisionRequest<T>) -> Vec<Collision>)` (pure function usable without a Dioxus runtime),
  or `Custom(Callback<CollisionRequest<T>, Vec<Collision>>)`.
- `rank_collisions(detector, request) -> Vec<Collision>`: runs a detector over a `CollisionRequest`
  whose `ZoneCandidate`s carry `priority: i32` (`ZoneCandidate::new(id, rect, order)` +
  `.with_priority(i32)`). Higher `priority` wins first, then lower `score`, then later registration
  `order`.
- `HoverRetention`: `Exact` (default; hover clears immediately on miss) or `Sticky` (retains the
  current acceptable target across an exact miss within `recovery_radius`, 48px default; final
  release still runs the detector and effect negotiation).
- **Release order.** Every pointer release (a `Draggable` in its own window or over a foreign one,
  `DndWorld::drop_at_global`, and `DragSim::release`) re-measures the receiving window's zones,
  then takes an exact hit on those fresh rects (detector at `max_distance` 0), and only then the
  best acceptable zone within `recovery_radius`. Choosing the target runs each zone's `accepts`
  at most once; delivery then re-checks the receiving zone once more. Where rects can only be read asynchronously (desktop), the drop lands once they are.

## Lifecycle monitoring

`DndEvent<T>` (non-exhaustive): `Started(DragSnapshot<T>)`, `Moved`, `TargetChanged`,
`Dropped(DropReceipt<T>)`, and `Cancelled`. `DropReceipt<T>` pairs the pre-delivery
`DragSnapshot<T>` with `DropOutcome<T>`.

## Gesture machine

Pure pointer-drag state machine: `transition(phase, event, threshold)` (uses
`Promotion::Distance`) and `transition_with(phase, event, threshold, promotion)` (both in
`dioxus_dnd::core`, not the prelude). `threshold` is CSS px travel; release inside it
emits `Tap`.

```rust
use dioxus_dnd::core::{transition, GestureEffect, GestureEvent, GesturePhase, Point, PointerId};
let (phase, _) = transition(GesturePhase::Idle, GestureEvent::Down { at: Point::new(10.0, 10.0), pointer_id: PointerId(1) }, 8.0);
let (_, fx) = transition(phase, GestureEvent::Move { at: Point::new(30.0, 10.0), pointer_id: PointerId(1) }, 8.0);
assert!(matches!(fx, GestureEffect::Begin { .. }));
```

- `GesturePhase`: `Idle`, `Pressed { origin, pointer_id: PointerId }`,
  `Dragging { origin, pointer_id: PointerId }`.
- `GestureEvent` (non-exhaustive): `Down { at, pointer_id }` (second pointer does not steal),
  `Move { at, pointer_id }`, `Up { at, pointer_id }`, `Hold { pointer_id }` (promotes matching
  `Pressed` at press origin regardless of policy; inert otherwise), `Cancel` (aborts `Dragging`,
  inert otherwise). Foreign pointer ids are ignored.
- `Promotion`: `Distance` (default; mouse, pen, `touch-action: none`) or `HoldOrSideways`
  (`touch-action: pan-y`; `Hold` or sideways-dominant pull drags, vertical-dominant pull including
  exact diagonal returns to `Idle` for native scroll).
- `GestureEffect`: `None`, `Begin { origin, at }`, `Track { at }`, `Drop { at }`, `Tap`, `Abort`.

## Shared types

| Type | Details |
|---|---|
| `DndPayload` | Blanket marker trait for `T: Clone + PartialEq + 'static` with actionable compiler diagnostics. |
| `ElementTag` | Non-exhaustive semantic HTML tag enum (`Div` default, `Span`, `Li`, `Ul`, `Ol`, `Table`, `Thead`, `Tbody`, `Tfoot`, `Tr`, `Th`, `Td`, `Section`, `Article`, `Aside`, `Main`, `Nav`, `Header`, `Footer`) used by `as_tag` / `item_tag`. |
| `ZoneId` | Opaque drop zone id with private inner `u64`: `ZoneId::new(u32)` / `From<u32>` / `try_new(u64)` enforce `< 2^32`; `ZoneId::auto()` starts at `2^32` (use via `use_zone_id` / `use_hook`); helpers `as_u64()` and `is_auto()`. |
| `DragId` | Opaque draggable id with private inner `u64`: `DragId::new(u32)` / `From<u32>` / `try_new(u64)` enforce `< 2^32`; `DragId::auto()` shares the `2^32+` sequence; helpers `as_u64()` and `is_auto()`. |
| `DragSessionId` | Opaque fresh id per tracked gesture (`as_u64()`) for once-only completion. |
| `SettleGeneration` | Opaque monotonic generation token (`as_u64()`) for an active drop-settle glide. |
| `PointerId(pub i32)` | DOM `PointerEvent.pointerId` (`PointerId::new(i32)`, `as_i32()`, `From<i32>`). |
| `Point` | 2D CSS-px `{ x, y }` (`Point::new`, `is_finite`, `length`, `distance_to`, `Add`, `Sub`). |
| `Size` | 2D `{ width, height }` (`Size::new`, `is_finite`, `is_positive`). |
| `GlobalPoint` | 2D global desktop `{ x, y }` (physical px on Windows/X11, AppKit logical points on macOS; `GlobalPoint::new`, `is_finite`, `Add`, `Sub`). |
| `ScaleFactor` | Validated finite positive display scale (`const fn` `ONE`, `new`, `try_new`, `ScaleFactor::ratio`, `get`; `Display for ScaleFactor`; defaults to `1.0`). |
| `Rect` | Client-coord `{ x, y, width, height }`; `const fn` `new`, `size() -> Size`, `is_finite`, edge-inclusive `contains(point)`, `center()`, `origin()`, `Rect::translate(Point)`; `From<dioxus::html::geometry::PixelsRect> for Rect`. |
| `Axis` | `Horizontal` or `Vertical` (default). |
| `Step` | `Next` or `Prev` for cyclic keyboard zone stepping. |
| `Easing` | Non-exhaustive CSS easing (`Ease` default, `Linear`, `EaseIn`, `EaseOut`, `EaseInOut`, `CubicBezier(f64, f64, f64, f64)`, `Custom(Cow<'static, str>)`; `From<&'static str>`, `From<String>`, `Display`). |
| `Direction` | `Ltr` (default) or `Rtl` (mirrors keyboard hierarchy and row ordering). |
| `DragMode` | Non-exhaustive: `Pointer(PointerKind)` (default `Pointer(PointerKind::Mouse)`), `Keyboard`; helpers `is_pointer()`, `is_keyboard()`, `pointer_kind() -> Option<PointerKind>`. |
| `PointerKind` | Non-exhaustive: `Mouse` (default), `Touch`, `Pen`. `implicitly_captured()` is `true` only for `Touch` (unknown kinds default `false` so host glue bridges safely). `from_pointer_type(str)` falls back to `Mouse`. |
| `TouchSense` | Non-exhaustive: `Auto` (default: `touch-action: pan-y`, 250ms hold or sideways pull) or `Immediate` (`touch-action: none`). Mouse unaffected; pens follow finger rules. |
| `DragCompletion` | Non-exhaustive terminal source outcome: `Dropped` or `Cancelled(CancelReason)` (`is_dropped()`, `cancel_reason()`). |

Pure constructors, builders, and geometry helpers (`ZoneId`, `DragId`, `Point`, `GlobalPoint`,
`Size`, `ScaleFactor`, `Rect`, `DropOutcome`, `DragStart`, `DropQuery::new`, `ZoneCandidate`,
`Collision`, `CollisionRequest`, `ReleasePolicy::strategy` / `with_recovery_radius` /
`with_retention`, `ZoneRegistration::zone_id`, `SettleConfig::new` / `with_duration`) are
`const fn` for compile-time constants and zero-overhead setup.

Also in `core::types`: `Edge`, `EdgeSet`, `edge_of`, `DropOutcome`
([drag-and-drop.md](drag-and-drop.md)); `DropEffect`, `effective_effect`
([drop-effects.md](drop-effects.md)).

## Submodule map

| Submodule | Documented in |
|---|---|
| `core::state`, `core::registry`, `core::machine` | this file |
| `core::hooks` | this file; bridge items in [mixing-payload-types.md](mixing-payload-types.md) |
| `core::types` | this file, [drag-and-drop.md](drag-and-drop.md), [drop-effects.md](drop-effects.md) |
| `core::components` | [drag-and-drop.md](drag-and-drop.md); `BridgeDropZone` in [mixing-payload-types.md](mixing-payload-types.md) |
| `core::model` | this file (`DndScope`); [drop-effects.md](drop-effects.md) |
| `core::modifiers`, `core::viewport` | [canvas.md](canvas.md) |
| `core::strings` | [localization.md](localization.md) |
| `core::world` | [multi-window.md](multi-window.md) (`use_dnd_world`, `use_dnd_model`) |
