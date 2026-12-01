# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added

- **Marker traits with actionable diagnostics:** `DndPayload` (`Clone + PartialEq + 'static`) and `SortableKey` (`Clone + Eq + Hash + 'static`) with `#[diagnostic::on_unimplemented]` messages, plus context-aware panic guidance when calling `use_dnd` outside `DndProvider` or inside `SortableProvider`.
- **Inline overlay rendering & provider lifecycle prop:** `DragOverlay::{render, render_snapshot, modifiers}` (with defaulted `children` and `data-settling="true"` while settling) and `on_event: Option<EventHandler<DndEvent<...>>>` on `DndProvider`, `MultiWindowProvider`, and `SortableProvider` (zero monitor overhead when `None`).
- **Semantic HTML & headless hooks:** `ElementTag` (`as_tag` on `Draggable`, `DropZone`, `SettleSlot`, `CanvasDropZone`, `TreeNodeTarget`, `SortableGroup`, `SortableItem`, `SortableCollection`, `SortableList`, `SortableGrid`; `item_tag` on `SortableCollection`, `SortableList`, `SortableGrid`) plus zero-wrapper hooks `use_drop_zone_attrs` (`DropZoneOptions`, `DropZoneAttrs`) and `use_draggable_attrs` (`DraggableOptions`, `DraggableAttrs`).
- **Rejected-hover feedback, zone priority, and fallback collisions:** `data-rejected="true"` on `DropZone`, `CanvasDropZone`, `SortableGroup`, `SortableItem`, and `TreeNodeTarget`, `DndContext::{rejected_over, is_rejected_over}`, `priority: i32` on `DropZone`, `CanvasDropZone`, `ZoneRecord`, and `ZoneCandidate::with_priority`, and `CollisionDetector::FirstMatch` / `ReleasePolicy::first_match`.
- **Origin-aware and window-clamped modifiers:** `ModifierCtx::{origin, viewport, with_origin, with_viewport}`, `DragModifier::KeepInsideWindow`, and `DragModifier::Custom(fn(Point, &ModifierCtx) -> Point)`.
- **Sortable kernel ergonomics & parity:** `SortableOverlay<K>`, `SortableLiveRegion<K>`, `SortableProvider::live_region`, `use_sortable_dnd<K>()` / `try_use_sortable_dnd<K>()`, single-element `SortableItem` with automatic drop-settle (`data-settling`), opt-in `live_preview` and `transition` on `SortableGroup` / `SortableCollection`, and built-in multi-select (`selection`, `SortablePayload::{selected, with_selected, count, dragged_items}`, `ReorderEvent::{selected, with_selected, moved_items}`, `apply_multi_reorder`, `apply_multi_reorder_by`, `apply_multi_group_reorder`, `apply_multi_group_reorder_by`).
- **Tree primitives:** `TreeNodeTarget::{expand_after, on_expand, depth, indent_width, as_tag}` (spring-loaded folder expansion and `data-target-depth`), `TreeDropEvent::{target_depth, with_target_depth}`, `TreeDropOutcome`, `target_depth_from_offset`, `apply_tree_drop`, and `NodeId::{new, as_u64}`.
- **Testing drivers:** `DragSim::{zone_by_label, place_by_label, auto_layout_vertical, auto_layout_horizontal, pick_up_keyboard, pick_up_keyboard_labeled, key_next, key_prev, key_descend, key_ascend, drop_keyboard, cancel_keyboard}` and index-based `SortSimProbe` / `SortSim` / `sort_sim` / `simulate_sort`.
- **Docs & LLM parity:** 100% `prelude`-to-`llms.txt` automated parity test in `tests/compatibility.rs`, primitive chooser and agent pitfalls section in `llms.txt`, and GitHub Pages publishing of `/llms.txt` and `/llms-full.txt`.
- **Headless hook composition helpers:** `DropZoneAttrs::data_attrs`, `DraggableAttrs::{base_style, attrs_without_mounted_or_style, aux_for_tag}`, and `DraggableOptions::{with_as_tag, with_tabindex, with_role, with_on_click}` for composing drop-zone and draggable hooks on a single semantic element (`<tr>`, `<li>`).
- **Priority, semantic `as_tag`, and bridge rejection parity:** `priority: i32` on `BridgeDropZone`, `bridge_drop_zone!`, `TreeNodeTarget`, `SortableGroup`, and `SortableCollection`; `as_tag: ElementTag` on `BridgeDropZone`, `bridge_drop_zone!`, `FlipItem`, and `SelectableDraggable`; `BridgeWorld::rejected` and `data-rejected="true"` on `BridgeDropZone` and `bridge_drop_zone!`.
- **Sortable, multi-select, and testing parity:** `SortableCollection::item_label`, `SortableGroupId::{as_u64, is_auto}`, `SelectionCount<K>` support inside `SortableProvider<K>` / `SortableOverlay<K>`, `DragSim::{pick_up_keyboard_as, claim_refocus}`, reverse-probe diagnostic when calling `use_sortable_dnd` inside `DndProvider`, and uniform `<T: DndPayload>` bounds across `use_bridge_world`, `SelectableDraggable`, `SelectionCount`, `TypedDragSource`, `TypedDropZone`, and `DragBridge`.
- **Strong-type ergonomics & `const fn` constructors:** `const fn` upgrades across `DropOutcome`, `DragStart`, `CollisionRequest`, `ReleasePolicy`, `SettleConfig`, `DropQuery::new`, `SortablePayload::{new, count}`, `Selection::{from_signal, from_signals}`, `grid::{cell_of, index_of}`, `Size`, `Point`, `GlobalPoint`, `ScaleFactor`, and `Rect`; added `Rect::translate`, `From<dioxus::html::geometry::PixelsRect> for Rect`, `ScaleFactor::ratio`, `Display for ScaleFactor`, `ZoneRegistration::zone_id`, `Eq for Selection<K>`, and `Default`/`AsRef<[K]>`/`FromIterator<K>` for `SelectionOrder<K>`.
- **Headless single-element merge, full `as_tag` parity, and world rejection queries:** `DraggableAttrs::merge_with_drop_zone(&DropZoneAttrs)` (sorted combined attributes + chained `onmounted`), `as_tag: ElementTag` on `AutoScroll`, `FileDropZone`, `ExternalDropZone`, `TypedDropZone`, `ExternalDragSource`, and `TypedDragSource`, plus `DndWorld::rejected_locations() -> Vec<ZoneLocation>` and `JoinedWindow::is_rejected(ZoneId) -> bool`.

### Changed

- **Breaking:** Made the inner `u64` fields of `ZoneId` and `DragId` private and removed `From<u64>`, enforcing disjoint explicit (`new(u32)` / `try_new(u64)`) and automatic (`auto()` `>= 2^32`) id spaces with `as_u64()` and `is_auto()` helpers (also added `WindowKey::{try_new, is_auto}`).
- Tightened `apply_multi_reorder`, `apply_multi_reorder_by`, `apply_multi_group_reorder`, and `apply_multi_group_reorder_by` key bounds to `K: Eq + Hash` so batch reordering runs in `O(N + S)` time with single-pass key extraction.
- `DragModifier::RestrictToAxis(Axis)` now locks the orthogonal axis to `ModifierCtx::origin` when provided (falling back to `0.0` when `origin` is `None`).
- `SortableItem<K>` now renders a single DOM element combining drop-zone and draggable attributes instead of nested wrappers.

### Fixed

- Hardened hot-path performance and Dioxus subscription isolation: indexed `ZoneRegistry` by `ZoneId` in `O(1)`; fused `PointerWithin` hover/rejection resolution with lazy `DropQuery` materialization (zero payload clones on unconditional zones); staged `SortableGroup { live_preview: true }` into `projected_placement` -> `projected_offsets` + per-item memos; hoisted group `selected_set`/`selected_batch` with lazy drag-start payload resolution (`O(N^3)` -> `O(N log N)` on Select All); removed `zone_pointer` and `data-edge` subscriptions on `SortStrategy::GridSwap`; linearized `apply_tree_drop` from `O(N^3)` to `O(N)`; isolated `DragOverlay` non-presenting windows and `retarget_settle` from `state.settle` rect updates; isolated `DropZone` / `TreeNodeTarget` `over`/`rejected_over` and spring-expand `pending_refresh` subscriptions; added equality guards in `Selection` and zero-clone `SelectionCount`; and split `pointer_at` out of `SortableList` row render state.
- Hardened internal type safety: unified `SettleGeneration` onto a single process-global counter across local and `DndWorld` settles, sanitized non-finite `ReleasePolicy.recovery_radius` and `CollisionRequest.max_distance` uniformly, distinguished default vs suppressed `DraggableOptions::with_role(None)` in `Debug`/`PartialEq`, and replaced internal flag/tuple pairs with strongly typed state enums and generation newtypes.

- Hardened `DragOverlay { modifiers }`: populate `viewport` in DPI-scaled CSS px (including single-window desktop `WindowGeometry`), scale `element` across HiDPI windows, gate `origin` and `container` to the origin window, keep `KeepInside` stable across settle when the source zone unmounts, ignore non-finite `ModifierCtx::origin` in `RestrictToAxis`, and handle same-tick and replacement settle snapshots in `render_snapshot`.
- Synced `DndWorld` rejected hover locations across `track_global` / `update_modifiers` and lifecycle clears; fixed `CollisionDetector::FirstMatch` to prefer a later strategy's exact hit over an earlier strategy's recovery-radius snap.
- Fixed semantic table/list HTML and `SortableItem` fidelity: avoided invalid `<div>`/`<style>` outside cells inside `<table>`/`<tbody>`/`<tr>` (`HoldTimer`, `SortableList`, `SortableGrid`), stopped clobbering native `<tr>`/`<li>` ARIA roles with `role="button"`, preserved caller `onclick`, `role`, and idle `visibility` on `SortableItem`, scoped duplicate-key auto-settle hiding to the target group, and eliminated `live_preview` gap-hover `Append` flashes, multi-select batch displacement misses, and mid-drag `RectRefresh` offset corruption.
- Fixed multi-select and tree drops: stopped multi-select pointer drops onto selected peers from falling through to `Append`, refreshed batch order after sibling reorders, deduplicated singleton batches and checked `MissingActive` first in `apply_multi_reorder`, preserved contiguous DFS pre-order subtrees and sibling no-op detection in `apply_tree_drop`, mirrored `TreeNodeTarget` X-offset under `Direction::Rtl`, rendered children before `ExpandTimer`, and deferred zero-delay `RectRefresh` until after expanded children mount.
- Hardened testing, docs, and Pages publishing: lit up `data-dragging` on mounted sources under `DragSim`, emitted unmounted-zone warnings in `DragSim` and `DndWorld::drop_at_global`, guarded missing doc directories before `find` in `.github/workflows/pages.yml`, tightened `tests/compatibility.rs` to verify every prelude export (`>= 200`) inside `llms.txt`'s `## Module & Type Reference` section, and synchronized `docs/concepts/styling.md`, `docs/concepts/testing.md`, `docs/concepts/boards.md`, `docs/api/*.md`, `README.md`, and `llms.txt` (including `data-sort-content`, `data-sort-overlay`, `ReleasePolicy` test semantics, and `DragSim` method signatures).
- Fixed Wave 7 edge cases and doc/gallery parity: inherited `SortableGroup` and `SortableCollection` `priority` onto nested `SortableItem`s; fenced reentrant replacement drags started inside `DropZone::accepts` during hover updates; prioritized proximity strategies (`ClosestCenter`, `ClosestCorners`) during `CollisionDetector::FirstMatch` recovery; mounted `FlipItem` reduced-motion `<style>` safely for `ElementTag::Td`/`Li` outside `DndProvider`; preserved native ARIA roles on landmark/sectioning `Draggable` tags so only `Div`/`Span` default to `role="button"`; backfilled late-measured `live_preview` item rects mid-drag and tracked cross-group selection-order changes with identical set membership; stabilized inline `DropZone::accepts`, deferred `SelectableDraggable` batch cloning and idle `on_mounted` refocus resolution, avoided duplicate `DragOverlay` snapshot clones, clamped negative element dimensions in `KeepInside`/`KeepInsideWindow`, and fixed `examples/gallery/pages/mailbox.rs` (`data-dragging:opacity-40`), `examples/gallery/pages/sprint_board.rs` (`data-rejected:` WIP feedback), `llms.txt`, `README.md`, and API/concept docs.

## 4.0.0-alpha.2 - 2026-12-01

### Added

- `CanvasDropZone::{viewport, accepts, accepts_query, allowed_effects}`, `canvas_world_position`, and `CanvasViewport::zoom_at` for panned/zoomed canvas drops, cursor-anchored zoom, and payload/effect filtering.
- `SelectableDraggable::{ordered, disabled, touch}` and `SelectionOrder<K>` for shared `O(1)` Shift-click range selection, disabling drags, and forwarding touch activation policy.
- Fallible context hooks `try_use_dnd`, `try_use_zone_registry`, and `try_use_rect_refresh`.
- `CollisionDetector::Fn(fn(CollisionRequest<T>) -> Vec<Collision>)` for stateless collision detectors usable without a Dioxus runtime.
- `SortableGrid::live_preview` (default `true`) and `SortableGrid::transition` (default `200ms`) for live 2D tile sliding during drags in both `Insert` and `Swap` modes.
- `SortableGroup::accepts` (inherited by nested `SortableItem`s for WIP limits and column rules), `label` on `SortableGroup` / `SortableItem`, and `apply_reorder_by` / `apply_group_reorder` / `apply_group_reorder_by` for same-group and cross-group models.
- `WindowGeometry::inert()`, `CanvasDrop::new`, `ItemTransform::new`, `DropOutcome::new`, `ModifierCtx::new`, `FileDrop::new`, `ExternalDrop::new`, and `TypedDrop::new` constructors.
- `Copy`, `Hash`, `Display`, and `std::error::Error` on `FileRejection`; `Debug`, `Eq`, `Hash`, `Display`, and `#[must_use]` across public types and pure helpers.
- `BuildHasher` generalization on `apply_clone_or_move`, `try_apply_clone_or_move`, `apply_group_reorder`, `apply_group_reorder_by`, and `project_layout`.
- `llms.txt` with a compact API reference, RSX recipes, and full 4.0 migration table.

### Changed

Full before-and-after API replacements are listed in `llms.txt`.

- **Breaking:** `DragMode::Pointer` now embeds `PointerKind` (`DragMode::Pointer(PointerKind)`); removed redundant `pointer_kind` fields from `DragState`, `DragStart`, `DropQuery`, and `DragSnapshot`, and `DndContext::pointer_kind()` returns `Option<PointerKind>`.
- **Breaking:** `ActivationPolicy` is now an enum (`Surface(ActivationConstraint)`, `Handle(ActivationConstraint)`, `Manual`), and `ActivationConstraint::Delay` takes `duration: Duration`. `Draggable` replaces `threshold` with `activation` and changes `on_drag_end` to `EventHandler<DragCompletion>`.
- **Breaking:** `DragOverlay` replaces `settle`, `duration`, `easing`, and `on_settled` with `settle: Option<SettleConfig>` (`Duration`, `Easing`, `on_settled`).
- **Breaking:** Replaced `DragModifier::LockAxis { horizontal, vertical }` with `DragModifier::RestrictToAxis(Axis)`, and `ReleasePolicy::sticky` / `with_sticky` with `retention: HoverRetention` / `with_retention`.
- **Breaking:** Typed previously primitive IDs and tokens: `PointerId(i32)` in `GesturePhase` / `GestureEvent`, opaque `SettleGeneration`, private inner fields on `DragSessionId` and `WindowKey`, `Option<FocusStamp>` on `WindowGeometry::focus_stamp()`, `Step` (`Next` / `Prev`) on `step_zone_query` / `step_sibling_query`, `ZoneId` on `DndStrings::zone`, and `u32` on `SortableGroupId::new`.
- **Breaking:** Separated desktop global coordinates on `WindowGeometry` and `DndWorld` using `GlobalPoint`, `Size`, and `ScaleFactor`; `DndWorld::drop_at_global` now returns `Option<ZoneLocation>`.
- **Breaking:** `SortableList` replaces `touch_handle` / `touch` / `handle` with `handle: DragHandleMode` and `transition_ms: u32` with `transition: Duration`; when `overlay` is omitted, dragged rows now slide 1:1 with the pointer inside the rail; `apply_sort` takes `&mut [T]`.
- **Breaking:** `DropPlacement<K>` is now an enum (`Before(K)`, `After(K)`, `On(K)`, `Append`) on `ReorderEvent::target`; `ItemTransform` uses `offset: Point`; `apply_reorder` returns `ReorderOutcome`; cross-group `DropPlacement::On` swaps the two items in place.
- **Breaking:** Replaced positional tuples and sentinel fields with typed structs/enums: `GridCell` (`cell_of` / `index_of`), `CanvasPlacement` (`canvas_world_position`), `Bounds::clamp_item(p, Size)`, `SnapGrid::new` / `xy`, `FileDropOrigin` (`FileDrop`), `OutboundEntry` (`OutboundContent`), `TypedPayloadError` (`external::typed` / `TypedDropZone` / `TypedDragSource`), `RangeMode` / `KeyboardSelection` / `RangeSelectionOutcome` (`Selection`), and `Vec<DragCompletion>` (`DragSim::completions`).
- **Breaking:** `FlipItem` uses `duration: Duration` and `easing: Easing`; `AutoScroll` uses `trigger: AutoScrollTrigger`, `speed: ScrollSpeed`, `edge_delta -> Point`, and `frame_delta(Point, Duration) -> Point`.
- **Breaking:** Marked extensible public structs and enums `#[non_exhaustive]` (`DropOutcome`, `DragState`, `ZoneRecord`, `DragModifier`, `ModifierCtx`, `GesturePhase`, `GestureEffect`, `Promotion`, `DropEffect`, `TouchSense`, `ExternalDrop`, `TypedDrop`, `ExternalPayload`, `FileDrop`, `OutboundContent`, `CanvasKeyboardPlacement`).
- Unified internal drag, settle, handle, registry, filter, and desktop polling state into typed phase enums and shared helpers; switched `DndMonitor` dispatch to non-reactive `CopyValue`; enabled `web-sys` `TransitionEvent` under `web`; removed crate-wide `#![allow(non_snake_case)]`.
- Tightened `README.md` and `docs/`, aligned `docs/api/multi-window.md` with the current geometry/resize path, and removed obsolete macOS call-for-testers notices after verifying macOS desktop support.

### Removed

- **Breaking:** Merged the `board` module (`BoardColumn`, `BoardItem`, `BoardSlot`, `BoardPayload`, `MoveEvent`, `apply_move`, `try_apply_move`, `ApplyMoveError`) into `SortableProvider` / `SortableGroup` (`accepts`, `label`) / `SortableItem` and `apply_group_reorder` / `apply_group_reorder_by`.
- **Breaking:** Removed 3.2 deprecated `ZoneRegistry` wrappers (`acceptable`, `step_zone`, `step_sibling`, `children_of`, `first_child`, `hit_test_closest`), `ZoneRegistry::from_signal` (use `ZoneRegistry::new()`), `RectRefresh::from_signal` (use `RectRefresh::new()`), `Activator`, `ActivationConstraint::Manual`, and `MultiWindowProvider::phantom`.

### Fixed

- Synchronous web settle retargeting and `will-change: transform` prevent frame-0 snap glitches on `DragOverlay` / `SettleSlot`; `SortableList` plays a post-drop settle glide with an `onlostpointercapture` guard.
- Deferred mouse pointer capture until drag promotion or leave (preserving inner clicks/double-clicks), post-drag click swallowing on mouse/pen, `web` window `Escape`/blur drag cancellation, two-finger touch pinch cancel, uncaptured `pointerleave` cancel, keyboard focus/IME/key-repeat filtering, caller `tabindex` preservation, `DragHandle` `onblur` cancel, and `NoDrag` `user-select: text`.
- Eliminated panicking `.peek()` calls in `DndWorld::leave()`, stopped `X11PointerSampler` from spinning on disconnect while logging connect failures, and downcast `web_sys::TransitionEvent` directly in `is_transform_transition` under `web`.
- Fixed `FileFilter::picker_accept` fallthrough on empty restricted extension lists, propagated `DataTransfer::set_data` errors in `TypedDragSource`, removed unused `TypedPayloadError::InvalidFormat`, and guarded non-finite heights in `tree::intent_from_offset`.
- Removed the spurious `T: Debug` bound on `ReleasePolicy<T>`, guarded non-finite distances in `ActivationConstraint::is_unpromotable`, fixed `SortableList` variable-width last-item `slot_pitch` and O(n^2) rect scans in `SortableList`/`SortableGrid`, made `AutoScroll` `External(Point)` reactive with ownership-gated `clear_blocked` and finite `edge_delta` guards, and fixed `use_bridge_world` `geometry` reactivity.

## 4.0.0-alpha.1 - 2026-10-19

### Added

- `try_apply_move` for keyed board moves that resolve source indices at drop time and return `ApplyMoveError::SourceNotFound` on stale drops without mutating state.
- `DropEffects` set operators `&`, `&=`, `!`, `From<DropEffect>`, and `FromIterator<DropEffect>`.

### Changed

- **Breaking:** Upgraded Dioxus and Dioxus Desktop dependencies from 0.7 to `=0.8.0-alpha.1` (keeping `default-features = false` with `minimal`, `document`, and `mounted`).
- **Breaking:** Raised minimum supported Rust version (MSRV) from 1.85 to 1.88.
- Required `web-sys >= 0.3.98` and enabled `Location` under the `web` feature for minimal downstream builds.
- Generated `FileDropZone` picker IDs from a VDOM-root allocator instead of accessing `ScopeId` internals.
- Replaced `fetch_update` with a compare-exchange loop for automatic `SortableGroupId` allocation to stay warning-free on Rust 1.99.

### Deprecated

- Payload-only `ZoneRegistry` lookups (`acceptable`, `step_zone`, `step_sibling`, `children_of`, `first_child`, `hit_test_closest`) in favor of `*_query` and `resolve`.

### Fixed

- Closed forwarded `style` fragments with `;` before appending component-owned declarations.
- Unified payload-only registry lookups onto the same `accepts` / `accepts_query` / `allowed_effects` pipeline as built-in components.
- `DndContext::update_pointer` now ignores `(0, 0)` only when jumping more than 256 CSS px, allowing real drags into the viewport corner.
- `Selection::toggle` re-anchors range selection on the toggled key.
- `FileDropZone` pairs `on_hover(false)` when disabled mid-hover and avoids unpaired `false` when disabled throughout.
- Bounded `AutoScroll` scroll-offset reads to one in-flight sample and indexed custom collision registration order once for `O(n log n)` sorting.
- Cleared pointer-capture flags on every return to `Idle` in `SortableList` and `SortableGrid`.

## 3.1.0 - 2026-08-30

### Added

- Stable-ID sortable kernel (`SortableProvider`, `SortableGroup`, `SortableCollection`, `SortableItem`, `project_layout`) supporting cross-group moves, empty keyboard-reachable groups, and variable-size projections.
- Checked model helpers `try_apply_clone_or_move` and `try_apply_list_clone_or_move` rejecting unsupported effects without mutation.
- Composable `ActivationPolicy`, `DragHandle`, and `NoDrag`.
- Configurable `ReleasePolicy`, `CollisionDetector`, `DropEffects` / `DropQuery`, `DragStart`, `DndContext::start_with_id`, and `use_dnd_monitor`.
- Anchored Shift/additive/keyboard range selection on `Selection`.
- Click-to-upload native file picker support in `FileDropZone`.
- `use_dnd_model`, `DndScope`, `DndWorld::vdom`, and `desktop::MultiWindowProvider`.

### Changed

- Unified `AutoScroll` onto a single elapsed-time clock with nested handoff and `speed_px_per_second`.
- Made `FileDropZone` accessible with button semantics, Enter/Space activation, `label`, `multiple`, and `disabled`.

### Fixed

- Hardened Dioxus reactivity and lifecycle contracts: `from_parts` authority, style-attribute namespace protection, live prop synchronization, borrow-safe registry callback snapshotting, and bounded X11 pointer worker sampling.
- Fixed auto-scroll hover reconciliation after rect refresh batches, single-pass collision policy evaluation, reentrant drag replacement during cancellation, and unwind-safe owner restoration in `DndScope::with`.
- Grouped keyboard spatial traversal within 1 CSS px row bands to prevent fractional-pixel zig-zag ordering.

## 3.0.1 - 2026-07-11

### Fixed

- Repaired README hero GIF path, compatibility table, and packaged metadata links for crates.io and docs.rs.

## 3.0.0 - 2026-07-11

### Added

- Paired `docs/concepts/` and `docs/api/` documentation tree included directly in rustdoc via `#![doc = include_str!(...)]`, plus `docs/RENDERER-CONTRACT.md` and `PLATFORMS.md`.
- Multi-window desktop drag worlds (`core::world`: `DndWorld`, `WindowGeometry`, `JoinedWindow`, `ZoneLocation`) and optional `desktop` feature (`use_window_geometry_feed`, `DragBridge`), with runtime bridging kill switch (`DndWorld::set_bridging`, `DIOXUS_DND_NO_BRIDGE=1`).
- Typed `DataTransfer` components (`TypedDragSource`, `TypedDropZone`, `TypedDrop`) under the `serde` feature.
- `PointerKind` (`Mouse`, `Touch`, `Pen`) recorded per drag for host-bridging decisions.
- `DragOverlay` `match_source`, `on_settled`, and `SettleSlot` / `DndContext::retarget_settle`.
- `TouchSense` (`Auto` default with 250 ms hold or sideways pull; `Immediate` for non-scrolling surfaces) and `GestureEvent::Hold` / `transition_with`.
- `bridge_drop_zone!` macro and `use_bridge_world` hook for N coexisting payload worlds.

### Changed

- **Breaking:** Added `#[non_exhaustive]` to `GestureEvent`, `FileRejection`, `DragMode`, `PointerKind`, `CanvasDrop`, `SortEvent`, `MoveEvent`, and `TreeDropEvent`; `GestureEvent` gained `Hold`.
- **Breaking:** Default touch mode changed to `TouchSense::Auto` so vertical touch swipes scroll rather than drag (set `TouchSense::Immediate` for previous behavior).
- Replaced tao's xlib FFI re-export in the Linux X11 leg with pure-Rust `x11rb`.
- Made `FlipItem` synchronous on `web` via direct DOM measurement and style flush.
- Excluded internal working docs and Playwright browser specs from the published crate tarball.

### Fixed

- Explicit per-platform desktop bridge policy (Wayland vs X11 detection, Windows raw-input leg with modifier tracking, touch suppression to prevent double-driven jitter, and generation fencing).
- Hardened dead-signal reads/writes across window teardown (`ZoneRecord::cached_rect`, `mounted_handle`, and `WindowGeometry` try-based accessors).
- Guaranteed exactly-once source completion across local and host-side drag endings via `DragSessionId`, and fixed `AlreadyBorrowed` panics when pressing/cancelling during synchronous completion.
- Window-qualified hover/source identity (`ZoneLocation`), receiver-local pointers, receiver-owned settle claims, and hidden/minimized window eligibility gating.
- Full-viewport capture substitute when native pointer capture is unavailable, and 3-move debounce for corrupt button masks.
- Suppressed `DragOverlay` during keyboard drags, prevented mouse focus rings on `Draggable` `pointerdown`, restored keyboard focus after drops (`request_refocus` / `claim_refocus`), and swallowed trailing clicks on `SelectableDraggable`.

## 2.4.0 - 2026-07-09

### Added

- Virtualized-list support: `DropZone` and `BridgeDropZone` measure rects on mount, and `AutoScroll` exposes `on_scroll`.
- Headless virtual-DOM test driver (`dioxus_dnd::test`: `DragSim`, `DragSimProbe`, `simulate_drag`).
- Dev-only `DndDebugOverlay` and `ZoneRegistry::records()`.
- Localizable screen-reader and ARIA strings via `DndStrings` and `use_dnd_strings()`.
- Closest-edge detection (`edge_of`, `Edge`, `EdgeSet`, `DropZone::edge`, `DropOutcome::edge`).
- Drop-settle glide animation (`DragOverlay` settle support and `DndContext::{take_settling, finish_settle, settling}`).
- `BridgeDropZone<A, B>` for dual-payload drop targets.

### Fixed

- Zones mounting mid-drag are now immediately hit-testable via mount-time measurement.
- Removed dead `onscroll` handler under dioxus-web 0.7 in favor of `on_scroll` sampling and `onvisible` row sentinels.
- Measured the 48 px near-miss snap distance to the zone's nearest edge instead of its center.

## 2.3.1 - 2026-07-08

### Fixed

- Added inline `display: none` to the reduced-motion `<style>` element so app rules cannot render CSS source as visible text.

## 2.3.0 - 2026-07-08

### Added

- Right-to-left keyboard navigation and spatial ordering (`Direction::Rtl` on `DndProvider` and `ZoneRegistry::set_direction`).
- `prefers-reduced-motion` support via `data-dnd-motion`.
- Shared `RectRefresh` channel and `use_rect_refresh()` hook.

### Fixed

- Re-measured drop zones and re-anchored `SortableList` / `SortableGrid` geometry during mid-drag scrolling so hit-testing tracks live scroll offsets.

## 2.2.0 - 2026-07-08

### Added

- `ZoneRegistry::contains` and `ZoneRegistry::ascend` for safe cross-provider nesting.
- Re-exported `ParentZone` from the prelude.

### Fixed

- Prevented keyboard navigation from dead-ending when nested inside a foreign payload type's `DropZone`.

## 2.1.0 - 2026-07-08

### Changed

- Retargeted Dioxus dependency from `0.8.0-alpha.0` to `0.7` stable while keeping `default-features = false, features = ["minimal"]`.

## 2.0.1 - 2026-07-08

### Fixed

- Refreshed packaged `README.md` badges, compatibility table, and links for crates.io and docs.rs.

## 2.0.0 - 2026-07-08

### Added

- Optional `web` feature enabling native pointer capture via `web-sys`.
- Presence-based `data-*` styling attributes (`data-active`, `data-over`, `data-dragging`, `data-disabled`, `data-drop-target`, `data-selected`, `data-intent`, `data-sort-handle`).
- `SortableList::overlay`, `SortableGrid::item_class`, `effective_effect`, and `CanvasKeyboardPlacement`.
- Full MIME matching in `FileFilter::content_types` and normalized extension matching in `FileFilter::extensions`.

### Changed

- **Breaking:** Unified all in-app drag-and-drop onto pointer events and keyboard input (`Draggable`), reserving native HTML5 `DataTransfer` for app-boundary modules (`files`, `external`, `dragout`, `AutoScroll`).
- **Breaking:** Added `mode: DragMode` and `grab: Point` fields to `DropOutcome`.
- **Breaking:** Started `ZoneId::auto()` and `DragId::auto()` at `2^32` to prevent collisions with explicit `u32`-range IDs.
- Merged forwarded `style` attributes after functional defaults so component invariants survive.

### Removed

- **Breaking:** Removed `PointerDraggable`, `DragInputMode`, `DragMode::Native`, `Draggable::native`, and in-app native `ondrag*` paths.

## 1.0.0

### Added

- Core typed drag-and-drop (`DndProvider`, `Draggable`, `DropZone`, `DragOverlay`, `Store<DragState<T>>`, `ZoneRegistry`, `core::machine`, `core::modifiers`, model helpers).
- Built-in pointer, touch, pen, and spatial/nested keyboard drag support with `a11y::LiveRegion` and `a11y::ReorderButtons`.
- High-level modules: `sortable` (`SortableList`, live preview, `ReorderMode`), `grid` (`SortableGrid`), `board`, `tree`, `canvas`, `multiselect`, `autoscroll`, `animate` (`FlipItem`), `files`, `external` (optional `serde`), and `dragout`.
