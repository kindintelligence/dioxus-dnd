# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added

- `dioxus_dnd::test::expect_panic`: run a closure that must panic and get its message, without the panic printing.
- `dioxus_dnd::test::TestDom`: a `VirtualDom` wrapper that runs `assert_rendered_cleanly` after every render and on drop, so a test cannot pass while a component it rendered failed.
- `dioxus_dnd::test::capture_render_panics`: `assert_rendered_cleanly` (and the helpers that call it) now quote a caught render panic's own message and `file:line:column` instead of only Dioxus's "Encountered panic: Any { .. }". The test helpers install the recording panic hook for you.
- `SortableList` and `SortableGrid` drag from the keyboard (`Space`/`Enter` pick up and drop, arrows step between rows, `Escape` cancels) and announce each step in a built-in live region, naming rows with `DndStrings::row`.
- `SortTargeting` and `SortableGroup` / `SortableCollection` `targeting`: `Slot` makes the dragged item take the slot under the pointer, judged against the positions measured at pickup (midpoint hysteresis for rows, the hovered cell for grids), marks the target with `data-drop-target`, commits nothing on a release outside the slots, and steps keyboard drags between items only.
- `SourcePreview` and `SortableGroup` / `SortableCollection` `source_preview`: `Hide` (invisible under an overlay), `Follow` (rides the pointer within the group, axis-locked for linear strategies) or `Slot` (glides into its landing slot) for the dragged item itself.
- `SortableGroup` / `SortableCollection` `easing` for `live_preview` shifts, and `as_tag` on `LiveRegion` and `SortableLiveRegion`.
- `DropOutcome::drag_id` (and `with_drag_id`): the drag identity the zone's `accepts` saw, so a drop handler can rebuild the `DropQuery` it was accepted with.
- `dioxus_dnd::test::render_error` and `assert_rendered_cleanly`: Dioxus 0.8 catches a panic inside a component's render (an `assert!` in a component body included), and an `Err` a component or event handler returns, in the root `ErrorBoundary`, so a headless test that rendered it still passed. `render_error(&dom)` returns that error; `assert_rendered_cleanly(&dom)` fails the test on it.

### Changed

- **Breaking:** Upgraded `dioxus`, `dioxus-desktop`, `dioxus-ssr`, and added `dioxus-timers` at `=0.8.0-alpha.4` (matching `dx` CLI `0.8.0-alpha.4`), narrowing library `dioxus` features from `["minimal", "document", "mounted"]` to `["macro", "html", "signals", "hooks", "document", "mounted"]` (dropping `launch`).
- Replaced `web-sys`-only pointer capture (`features = ["web"]`) with Dioxus 0.8 native `MountedData::{set,release}_pointer_capture` (generation-fenced `PointerCapture`), enabling native pointer capture across web (even without the `web` feature), `dioxus-desktop`, and native renderers; narrowed the `web` feature to synchronous FLIP/settle/grab-offset rects, `TransitionEvent::property_name`, `Performance::now` clock, and window Escape/blur cancel hooks.
- Replaced CSS `@keyframes` / `animationend` timers (`HoldTimer`, `ExpandTimer`, and `AutoScroll`'s 60 Hz clock) with zero-DOM `dioxus-timers::sleep` (`gloo-timers` on wasm32, Tokio on native; no injected `<style>` keyframes or sentinel DOM nodes).
- Replaced `AutoScroll` `onwheel`/hover `get_scroll_offset` polling with native `onscroll` (`ScrollEvent` / `ScrollData`) so scrollbar drags, touch, wheel, keyboard, and programmatic scrolls fire `on_scroll` synchronously.
- Migrated standalone desktop examples (`desktop-showcase`, `desktop-multiwindow`, `probe`) from the removed `window().new_window(dom, cfg)` API to declarative `dioxus::desktop::Window` children, and updated internal key/VDOM APIs to `Key::Named(NamedKey::...)` and `dioxus::core::NoOpMutations`.
- Debug builds panic when dioxus-dnd finds one of its signals already borrowed, naming where, instead of skipping the read or write; release builds still skip it, now with a `warn` event.
- **Breaking:** `SortablePayload::count`, `dragged_items` and `ReorderEvent::moved_items` follow the rule `apply_reorder` moves by (the distinct `selected` keys when there are two or more, otherwise the active item): `count` is no longer `const`, and all three now need `K: PartialEq`. Migrate: move `count()` out of `const` contexts and add `K: PartialEq` to generic callers.
- **Breaking:** `SortablePayload` equality compares `group` and `item` only (not `position` or `selected`). Migrate: compare `position` / `selected` explicitly if you relied on `==`.
- **Breaking:** The `ZoneRegistry` spatial queries drop their `_query` suffix: `acceptable_query` → `acceptable`, `step_zone_query` → `step_zone`, `step_sibling_query` → `step_sibling`, `children_of_query` → `children_of`, `first_child_query` → `first_child`. Arguments are unchanged (they still take a `&DropQuery<T>`); 4.0 added the suffix to tell them apart from the payload-only versions it removed, so it no longer means anything. Migrate: delete `_query` from those calls.
- **Breaking:** Drop targets take one filter, `accepts: Callback<DropQuery<T>, bool>`, which sees the payload, source zone, proposed effect, input mode and drag id. The payload-only `accepts: Callback<T, bool>` and the separate `accepts_query` are merged into it on `DropZone`, `DropZoneOptions` (`with_accepts`; `with_accepts_query` is removed), `CanvasDropZone`, `BridgeDropZone` (`accepts_a` / `accepts_b`), `bridge_drop_zone!` props, `use_bridge_world`, `ZoneRecord::accepts`, and `SortableGroup` / `SortableCollection` (`Callback<DropQuery<SortablePayload<K>>, bool>`, still inherited by every `SortableItem`). `TreeNodeTarget::accepts` takes `(DropQuery<T>, DropIntent)`. `ZoneRecord::accepts_payload` is removed. Migrate: `accepts: move |card: Card| card.ok` becomes `accepts: move |q: DropQuery<Card>| q.payload.ok`; an `accepts_query` closure moves to `accepts` unchanged; `record.accepts_payload(&p)` becomes `record.accepts.is_none_or(|accepts| accepts.call(DropQuery::new(p)))`.
- **Breaking:** `DropOutcome::from` is `source` (and `with_from` is `with_source`), the name `DropQuery` uses for the same zone.
- **Breaking:** `JoinedWindow` is `#[non_exhaustive]`, so only a window that joined has one. Migrate: `world.joined(key)` (new) instead of a struct literal.
- **Breaking:** `ZoneRegistry::unregister(id)` is removed, `unregister_registration` is renamed `unregister(registration)`, and `ZoneRegistration` (returned by `register`) is `#[must_use]`. Migrate: keep the `ZoneRegistration` returned by `register` and pass it to `unregister(registration)`.
- **Breaking:** `DropZoneAttrs`'s `active`, `over` and `rejected` are one `state: ZoneState` (`Idle`, `Available`, `Over`, `Rejected`), and `use_bridge_world` returns a `ZoneState` instead of `BridgeWorld`, which is removed. Migrate: `attrs.over` becomes `attrs.state.is_over()` (also `is_active()`, `is_rejected()`).
- **Breaking:** `dioxus_dnd::prelude` re-exports only app-facing names. These moved out and stay public at their module paths: `dioxus_dnd::core::{apply_modifiers, client_point, element_point, edge_of, effective_effect, rank_collisions, screen_delta_to_world, screen_to_world, world_delta_to_screen, world_to_screen, transition, transition_with, Step, GestureEffect, GestureEvent, GesturePhase, Promotion, BridgeGeometry, WindowGeometry, WindowRecord, ZoneLocation, ZoneCandidate, Collision, CollisionRequest, FocusStamp, SettleGeneration, PointerId, GlobalPoint, GlobalDrop, ScaleFactor, JoinedWindow, use_joined_window, use_bridge_world}`, `dioxus_dnd::canvas::{client_to_canvas, canvas_to_client, canvas_position, canvas_world_position, canvas_keyboard_pointer}`, `dioxus_dnd::autoscroll::{edge_delta, frame_delta}`, `dioxus_dnd::sortable::{displacement, project_layout, ItemTransform}`, `dioxus_dnd::tree::{intent_from_offset, target_depth_from_offset}` and `dioxus_dnd::grid::{cell_of, index_of, GridCell}`. Migrate: add `use dioxus_dnd::core::{..};` (or the module above) for the names you use.
- **Breaking:** `bridge_drop_zone!` plumbing `use_parent_zone` and `BridgeParentZoneBoundary` are no longer exported at `dioxus_dnd::core` or `dioxus_dnd::core::components`. Migrate: use `ParentZone` or `bridge_drop_zone!`.
- **Breaking:** `apply_reorder`, `apply_reorder_by`, `apply_group_reorder` and `apply_group_reorder_by` now move the whole multi-select batch in `event.selected`. They used to move only `active`, so adding `selection` to a collection whose handler called them dropped the rest of the selection without an error. They now require `K: Eq + Hash` (every `SortableKey` already is), and place items with the same planner as `live_preview`. The `apply_multi_*` helpers they absorb are removed: rename `apply_multi_reorder` to `apply_reorder`, `apply_multi_reorder_by` to `apply_reorder_by`, `apply_multi_group_reorder` to `apply_group_reorder` and `apply_multi_group_reorder_by` to `apply_group_reorder_by`.
- **Breaking:** `DndWorld::drop_at_global` returns `GlobalDrop` (`Delivered(ZoneLocation)`, `Measuring`, `Missed`, `Ignored`) instead of `Option<ZoneLocation>`, because a release may now land after the receiving window re-measures its zones. Migrate: `drop_at_global(p).location()` gives the old `Option` for a drop that landed during the call.
- **Breaking:** `DragState` and `DndContext::from_parts` are private, so the drag phase has one owner. Migrate: get a context from `DndProvider` / `use_dnd_provider` and read the drag through its accessors (`payload()`, `over()`, `pointer()`, ...).
- **Breaking:** `use_dnd_world` no longer keeps its world for the life of the process: a world lives while the component that called `use_dnd_world` is mounted or any window joined to it (or built with `DndWorld::vdom`) is open. `DndWorld::new()` follows the same rule, with the creating owner in place of the component. Migrate: open windows with `world.vdom(...)`.
- **Breaking:** `use_dnd_model` is replaced by `use_dnd_world_with(init) -> (DndWorld<T>, M)`, which creates the world and the model in its storage together, so the model lives exactly as long as the world instead of for the life of the process, and cannot be made before the world or outside its creator. Migrate: `let world = use_dnd_world::<T>(); let model = use_dnd_model(Model::new);` becomes `let (world, model) = use_dnd_world_with::<T, _>(Model::new);`; a model for one component's state, with no world, becomes Dioxus's `use_context_provider(init)`.
- **Breaking:** `DndWorld::drag_session()` reports a session only while the context still owns it, so it is `None` once a replacement drag retired that session. Migrate: no change needed unless you relied on reading a retired session.
- **Breaking:** Custom sources start a world drag with `DndWorld::start_from(key, DragStart)`, which starts it and anchors it to window `key`; `begin_from` is internal. Migrate: replace `ctx.start(..)` followed by `world.begin_from(key)` with `world.start_from(key, ..)`.
- **Breaking:** `ActivationConstraint`'s readers `distance()` and `delay()` are `min_distance()` and `min_delay()`, so they no longer share names with the `ActivationPolicy::distance` / `delay` constructors. `SortableGroupId::get` is removed; use `as_u64`.
- **Breaking:** `DndContext::start` takes a `DragStart<T>`, like `start_with_id`. Migrate: `start(payload, source, pointer, grab, effect, mode)` becomes `start(DragStart::new(payload, pointer).with_source(source).with_grab(grab).with_effect(effect).with_mode(mode))`.
- Every pointer release picks its target in one order: re-measure the receiving window's zones, take an exact hit on those fresh rects, else the best acceptable zone within its recovery radius. The `Draggable` gesture (in its own window or a foreign one), `DndWorld::drop_at_global` (the Windows release path) and `DragSim::release` now share that code, so the same release lands in the same zone on every platform. Before, the host path used cached rects with the radius at once, and the gesture tried a cached exact hit before re-measuring. Zones carrying a mounted element are re-measured by `DragSim::release` too, so a test's placed rects must agree with the layout its renderer reports.
- A `DndWorld` derives its drag phase from its `DndContext` instead of keeping its own copy, so ending a drag through the context alone (say `world.context().cancel()`) ends it for the world too: `active_record()`, `origin_window()`, `source_location()` and `global_pointer()` stop reporting it.
- A release waiting on asynchronous rect reads (desktop) marks the drag released: further releases of it return `GlobalDrop::Measuring`, host `track_global` stands down, and the drop lands once, from the fresh rects (a drag cancelled meanwhile never lands).
- **Breaking:** `SortableList` and `SortableGrid` are now thin layers over the stable-ID sortable kernel: each mounts its own `SortableProvider` and renders rows as `SortableItem`s. Rows are focusable drag sources (`tabindex`, plus `role="button"` and `aria-roledescription="draggable"` on `div`/`span` rows) and carry kernel attributes (`data-sortable-item`; `data-active` / `data-over` while dragging); the container carries `data-sortable-group`. Migration: select rows with `[data-sortable-item]`, and use `item_tag: ElementTag::Li` / `Tr` to keep native roles.
- **Breaking:** `data-dnd-motion` on `SortableList` / `SortableGrid` rows is present only while a row slides, no longer on every row at rest. Migration: select rows with `[data-sortable-item]` instead.
- **Breaking:** `DragHandleMode::Grip`'s grip is a `SortableHandle` `<button aria-label="Drag">` carrying `[data-sort-handle]` (inside a plain `<td>` for `<tr>` rows) instead of an `aria-hidden` `<span>` / `<td>`, so it takes focus and starts keyboard drags. Migration: style `[data-sort-handle]` as the button (its UA look is reset inline); target the cell with `td:has([data-sort-handle])`.
- **Breaking:** `SortableList` and `SortableGrid` render a visually hidden `role="status"` live region next to the container (a `<span>` beside flow and list containers, inside the hidden auxiliary cell for table containers). Migration: account for it in sibling selectors such as `:last-child` or `+`.
- **Breaking:** Pointer events for `SortableList` / `SortableGrid` drags are handled by the pressed row (as with every `Draggable`), not by the container. Migration: headless tests that dispatch synthetic `pointermove` / `pointerup` to the container dispatch them to the pressed row, as pointer capture does in a browser.
- **Breaking:** Under a handle `activation` (`ActivationPolicy::handle(..)`), a `SortableItem`'s handle drags on first movement for touch too, and the item surface no longer sets `touch-action` or `user-select`; the item's `touch` prop is ignored. Migration: for hold-to-drag on a handle, use `ActivationPolicy::handle(ActivationConstraint::delay_for(duration, tolerance))`.
- A `SortableItem` press re-measures its group while it is still at rest when the group tracks drags (`live_preview`, `Slot` targeting or `Follow`), and the group freezes its order and slots at pickup, so renderers that measure asynchronously (desktop) preview and drop against current positions.
- While a drag is in flight, a press from another pointer on any other `SortableItem` of the same provider is ignored, so it can no longer take over the drag after a long-press.
- **Breaking:** `dioxus_dnd::test::rerender`, and `simulate_drag`, `SortSim::sort`, `SortSim::sort_at` and `simulate_sort` (which call it), now panic when a component failed to render, instead of leaving the test green with that subtree missing. Migration: a test that renders a failing component on purpose reads `render_error(&dom)` after its own `render_immediate` instead of calling `rerender`.

### Fixed

- A keyboard drag in `SortableList` / `SortableGrid` (and `source_preview: Follow` or `Hide`) shows the dragged item in the slot it would take; it used to stay in its old slot, hidden behind the item that slid over it.
- `AutoScroll` keeps working on Dioxus Native after its container has scrolled, where Blitz reports the container at the wrong position. The correction turns itself off once Blitz is fixed.
- Drag and drop works on Dioxus Native, which answers rect reads from its last layout and fires `onmounted` before the first one. Rects read right after a render now wait for the next layout there. Before, a settling ghost flew off-screen or back to the slot it left, `FlipItem` never animated, a zone added mid-drag could not be hit, and rows shifted by a spring-opened tree folder lost their highlight.
- A `DragOverlay` settle glide ends 100ms after its duration when the renderer never sends `transitionend` (Dioxus Native has no such event), instead of leaving the drop settling forever.
- Scoped `WorldMembership` by OS host window (`HostWindowToken` / `tao::window::WindowId`) so declarative `dioxus::desktop::Window { MultiWindowProvider { ... } }` portals nested inside another window's provider automatically join `DndWorld` as fresh windows without inheriting the outer window's `WindowGeometry`.
- Hardened Dioxus 0.8 task lifecycles: dropped `CopyValue` write guards before `Task::cancel()`, guarded `AutoScroll`'s initial mount offset probe against overwriting live `onscroll` updates, and moved `DragBridge` hooks into `DragBridgeLegs` for unconditional hook order.
- A sortable `Edge` drop resolves at release from the frozen at-rest rects and release pointer, so a move and release without a render in between lands where released.
- Rows added or removed mid-drag re-baseline frozen slots instead of stranding `SortTargeting::Slot` targeting.
- `SortTargeting::Slot` ignores selected peers during batch drags and works right-to-left (`Direction::Rtl`).
- Cross-group keyboard drops in a sortable restore focus to the moved item, even when `on_reorder` applies the move later; a drop handler that requests refocus itself is no longer overridden.
- A cancelled or replaced drag stops its pending release rect reads (and a release measuring into a closing origin window cancels with `CancelReason::SourceUnmounted`).
- On Windows, closing the last bridged window or unmounting its bridge restores tao's default raw-input filter (and a replacement bridged drag re-seeds button and modifier tracking).
- A provider that unmounts while its release waits on rect reads drops those reads instead of leaving a task holding them.
- A keyboard drop in a sortable gives focus back to the dropped item. Keyed rows move without remounting, so focus used to stay behind or fall to the page.
- A desktop release that is waiting on a window's rect reads no longer hangs when that window closes first: the drag is cancelled (`CancelReason::NoTarget`) and the reads are stopped, so the next drag releases normally.
- On Windows, a multi-window app no longer receives raw mouse and keyboard input while it is in the background. The bridge used to install tao's `DeviceEventFilter::Never` process-wide on the first event and never remove it; it now installs it only while a bridged drag is in flight and restores the default when the drag ends. A drag whose starting press happened before raw input was on ends on the first release of a button not pressed during the drag (so left-handed mice work too), and modifiers held from before the drag stay held until their key-up. A button press left over from an earlier drag no longer latches the wrong button, and with several worlds the filter stays installed while any of them has a bridged drag in flight.
- Docs: the multi-window diagnostics list the real bridge leg names (`macos-nsevent`, not `cursor-poller`), and the architecture guide's zone example unregisters with the generation-safe `unregister`.
- Duplicate keys no longer crash release builds: `SortableList` / `SortableGrid` `item_key` and `SortableCollection` ids and `item_key` still panic in debug builds, but release builds log one warning and rename later duplicate keys (`key~2`, `key~3`) so keyed diffing stays sound. Both messages name the row, never the key, since keys are often user data such as emails.
- `SortableList` live previews shift rows of mixed sizes by the dragged row's measured pitch, so variable-width tabs and variable-height rows keep their spacing.
- `SortableGrid`'s docs and code agree: tiles are measured at pickup and follow page and `AutoScroll` scrolls mid-drag, and a drop takes the cell under the pointer.
- With the `web` feature, scrolling the page or any container during a `Draggable` pointer drag no longer strands the drag on pre-scroll geometry: zones re-measure and the move re-runs at the still pointer, so hover, the drop target (and a `CanvasDropZone` drop position) and live previews drawn from `cached_rect` and `pointer()` follow the content. Before, a canvas chip drifted off the pointer by the scroll distance, clamped to its `bounds`, and landed offset.
- With the `web` feature, `ZoneRegistry::refresh_rects` and `measure_all` read zone rects synchronously, so a drag that starts after the page scrolled hit-tests, and draws live previews from `cached_rect`, against where zones are now rather than where they sat before the scroll (seen as a one-frame jump when picking up a canvas chip on a phone).
- `SortableList` and `SortableGrid` ignore a press from a second pointer while another pointer's drag is in flight (a palm on a touchscreen during a mouse drag, say) instead of abandoning that drag, matching `Draggable`.
- `SortableList` and `SortableGrid` keep a drag on the item that was picked up when rows are inserted or removed mid-drag (matched by `item_key`): the drop moves that item, `overlay` is never called for another item or an index past the end, and removing the dragged row ends the drag. Without `item_key`, adding or removing rows mid-drag ends the drag rather than risk moving a different item.

## 4.0.0 - 2026-12-03

### Added

- **Inline overlay rendering & provider lifecycle callbacks:** `DragOverlay::{render, render_snapshot, modifiers}` (with defaulted `children` and `data-settling="true"` while settling) and `on_event: Option<EventHandler<DndEvent<...>>>` on `DndProvider`, `MultiWindowProvider`, and `SortableProvider` (zero monitor overhead when `None`).
- **Origin-aware and window-clamped modifiers:** `ModifierCtx::{origin, viewport, with_origin, with_viewport}`, `DragModifier::KeepInsideWindow`, and `DragModifier::Custom(fn(Point, &ModifierCtx) -> Point)`.
- **Sortable kernel unification & multi-select Kanban:** `SortableOverlay<K>`, `SortableLiveRegion<K>`, `SortableProvider::live_region`, `use_sortable_dnd<K>()` / `try_use_sortable_dnd<K>()`, single-element `SortableItem<K>` with automatic drop-settle (`data-settling`), opt-in `live_preview` and `transition` on `SortableGroup` / `SortableCollection`, `SortableCollection::item_label`, `SortableGroupId::{as_u64, is_auto}`, and built-in multi-select (`selection`, `SortablePayload::{selected, with_selected, count, dragged_items}`, `ReorderEvent::{selected, with_selected, moved_items}`, `SelectionCount<K>` inside `SortableOverlay<K>`, `apply_multi_reorder`, `apply_multi_reorder_by`, `apply_multi_group_reorder`, `apply_multi_group_reorder_by`).
- **Rejected-hover feedback, zone priority, and fallback collisions:** `data-rejected="true"` across `DropZone`, `BridgeDropZone`, `bridge_drop_zone!`, `CanvasDropZone`, `SortableGroup`, `SortableItem`, and `TreeNodeTarget`; `DndContext::{rejected_over, is_rejected_over}`, `BridgeWorld::rejected`, `DndWorld::rejected_locations`, and `JoinedWindow::is_rejected`; `priority: i32` across `DropZone`, `BridgeDropZone`, `bridge_drop_zone!`, `CanvasDropZone`, `TreeNodeTarget`, `SortableGroup` (inherited by `SortableItem`), `SortableCollection`, `ZoneRecord`, and `ZoneCandidate::with_priority`; and `CollisionDetector::FirstMatch` / `ReleasePolicy::first_match`.
- **Tree spring-expand, X-offset outdent, and model helper:** `TreeNodeTarget::{expand_after, on_expand, depth, indent_width}` (spring-loaded folder expansion and RTL-mirrored `data-target-depth`), `TreeDropEvent::{target_depth, with_target_depth}`, `TreeDropOutcome`, `target_depth_from_offset`, `apply_tree_drop` (`O(N)` contiguous DFS subtree moves), and `NodeId::{new, as_u64}`.
- **Semantic HTML tags & zero-wrapper headless hooks:** `ElementTag` (`Div`, `Span`, `Li`, `Ul`, `Ol`, `Table`, `Thead`, `Tbody`, `Tfoot`, `Tr`, `Th`, `Td`, `Section`, `Article`, `Aside`, `Main`, `Nav`, `Header`, `Footer`) via `as_tag` / `item_tag` across every interactive and boundary component (`Draggable`, `DropZone`, `BridgeDropZone`, `bridge_drop_zone!`, `SettleSlot`, `CanvasDropZone`, `TreeNodeTarget`, `SortableGroup`, `SortableCollection`, `SortableItem`, `SortableList`, `SortableGrid`, `FlipItem`, `SelectableDraggable`, `AutoScroll`, `FileDropZone`, `ExternalDropZone`, `TypedDropZone`, `ExternalDragSource`, `TypedDragSource`), plus `use_drop_zone_attrs` (`DropZoneOptions`, `DropZoneAttrs::data_attrs`), `use_draggable_attrs` (`DraggableOptions::{with_as_tag, with_tabindex, with_role, with_on_click}`, `DraggableAttrs::{merge_with_drop_zone, base_style, attrs_without_mounted_or_style, aux_for_tag}`).
- **Compiler & runtime diagnostics:** Blanket marker traits `DndPayload` (`Clone + PartialEq + 'static`) and `SortableKey` (`Clone + Eq + Hash + 'static`) with `#[diagnostic::on_unimplemented]` messages (applied uniformly across core, bridge, multiselect, desktop, and typed external surfaces), bidirectional context panic guidance between `DndProvider` and `SortableProvider`, and a one-shot `tracing::warn!` when drags run against registered zones with zero mounted handles.
- **Headless testing drivers:** `DragSim::{zone_by_label, place_by_label, auto_layout_vertical, auto_layout_horizontal, pick_up_keyboard, pick_up_keyboard_labeled, pick_up_keyboard_as, key_next, key_prev, key_descend, key_ascend, drop_keyboard, cancel_keyboard, claim_refocus}` and index-based `SortSimProbe` / `SortSim` / `sort_sim` / `simulate_sort`.
- **Strong-type ergonomics & `const fn` constructors:** `const fn` upgrades across `DropOutcome`, `DragStart`, `CollisionRequest`, `ReleasePolicy`, `SettleConfig`, `DropQuery::new`, `SortablePayload::{new, count}`, `Selection::{from_signal, from_signals}`, `grid::{cell_of, index_of}`, `Size`, `Point`, `GlobalPoint`, `ScaleFactor`, and `Rect`; added `Rect::translate`, `From<dioxus::html::geometry::PixelsRect> for Rect`, `ScaleFactor::ratio`, `Display for ScaleFactor`, `ZoneRegistration::zone_id`, `WindowKey::{try_new, is_auto}`, `Eq for Selection<K>`, and `Default`/`AsRef<[K]>`/`FromIterator<K>` for `SelectionOrder<K>`.
- **Docs, examples, and LLM parity:** CI-enforced 100% `prelude`-to-`llms.txt` parity test in `tests/compatibility.rs`, primitive chooser and virtualized-list recipes in `llms.txt` and `docs/concepts/virtualized-lists.md`, GitHub Pages publishing of `/llms.txt` and `/llms-full.txt`, and 4.0 gallery/example dogfooding.

### Changed

- **Breaking:** Made the inner `u64` fields of `ZoneId` and `DragId` private and removed `From<u64>`, enforcing disjoint explicit (`new(u32)` / `try_new(u64)`) and automatic (`auto()` `>= 2^32`) id spaces with `as_u64()` and `is_auto()` helpers.
- **Breaking:** `CollisionDetector<T>` and `ReleasePolicy<T>` now implement `Clone` instead of `Copy` to support owned strategy chains in `CollisionDetector::FirstMatch`.
- **Breaking:** Tightened `SortableProvider`, `SortableGroup`, and `SortableItem` key bounds from `Clone + PartialEq + 'static` to `SortableKey` (`Clone + Eq + Hash + 'static`), and `apply_multi_reorder*` helpers to `K: Eq + Hash`, enabling `O(N + S)` single-pass indexing.
- `DragModifier::RestrictToAxis(Axis)` now locks the orthogonal axis to `ModifierCtx::origin` when finite and provided (falling back to `0.0` when `origin` is `None`).
- `SortableItem<K>` now renders a single DOM element combining drop-zone and draggable attributes instead of nested wrappers.

### Fixed

- **Hot-path scaling & Dioxus subscription isolation:** Indexed `ZoneRegistry` by `ZoneId` in `O(1)`; fused `PointerWithin` hover/rejection resolution with lazy `DropQuery` materialization (zero payload clones on unconditional zones); staged `SortableGroup { live_preview: true }` into `projected_placement` -> `projected_offsets` + per-item memos with mid-drag late-rect backfill; hoisted group `selected_set`/`selected_batch` with lazy drag-start payload resolution (`O(N^3)` -> `O(N log N)` on Select All); pruned `zone_pointer` and `data-edge` subscriptions on `SortStrategy::GridSwap`; isolated non-presenting `DragOverlay` windows, `retarget_settle`, `DropZone`/`TreeNodeTarget` `over` vs `rejected_over`, spring-expand `pending_refresh`, idle `on_mounted` refocus, and `SortableList` `pointer_at`; and added equality guards in `Selection` and zero-clone `SelectionCount`.
- **HiDPI, multi-window, and collision fidelity:** Populated `DragOverlay` modifier `viewport` and `element` in DPI-scaled CSS px (gating `origin`/`container` to the origin window, clamping negative element sizes, and keeping `KeepInside` stable when source zones unmount during settle); handled same-tick and replacement settle snapshots in `render_snapshot`; synced `DndWorld` rejected locations across `track_global`, `update_modifiers`, and lifecycle clears; fenced reentrant replacement drags started inside `DropZone::accepts`; and ordered `CollisionDetector::FirstMatch` so exact hits beat recovery snaps and proximity strategies run first during recovery.
- **Semantic HTML, multi-select, and tree edge cases:** Wrapped internal timers, capture shields, file inputs, and reduced-motion `<style>` tags safely inside restricted table (`<table>`, `<thead>`, `<tbody>`, `<tfoot>`, `<tr>`, `<th>`, `<td>`) and list (`<ul>`, `<ol>`, `<li>`) elements; preserved native ARIA roles on semantic/landmark/table/list tags and caller `onclick`/`role`/idle `visibility` on `SortableItem`; scoped duplicate-key `SortableItem` settle hiding to the target group; eliminated `live_preview` gap-hover `Append` flashes, multi-select batch displacement misses, and mid-drag `RectRefresh` offset drift; prevented multi-select pointer drops onto selected peers from falling through to `Append` and tracked cross-group selection-order changes; and deferred zero-delay `TreeNodeTarget` `RectRefresh` until expanded children mount.
- **Internal state & test diagnostics:** Unified `SettleGeneration` onto a single process-global counter across local and `DndWorld` settles; sanitized non-finite `recovery_radius` and `max_distance` uniformly; lit up `data-dragging` on mounted sources under `DragSim`; and surfaced unmounted-zone warnings in `DragSim` and `DndWorld::drop_at_global`.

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
