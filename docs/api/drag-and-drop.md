# Drag-and-drop API reference

Ready-made components over the shared drag context: `DndProvider`, `Draggable`, `DropZone`,
`DragOverlay`, `DragHandle`, `NoDrag`, `SettleSlot`, and `ParentZone`.

Concept guide: [docs/concepts/drag-and-drop.md](../concepts/drag-and-drop.md). Multi-world
`BridgeDropZone` and `bridge_drop_zone!` (supporting `priority`, `as_tag`, and `data-rejected`)
live in [docs/api/mixing-payload-types.md](mixing-payload-types.md).

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card(u32);

#[component]
fn BasicBoard() -> Element {
    let card = Card(1);
    rsx! {
        DndProvider::<Card> {
            Draggable::<Card> { payload: card, "Drag me" }
            DropZone::<Card> {
                on_drop: move |_o: DropOutcome<Card>| {},
                "Drop here"
            }
        }
    }
}
```

All components take `T: DndPayload` (blanket-implemented for `Clone + PartialEq + 'static`). Most
render a wrapper element defaulting to `div` (`as_tag: ElementTag` customizes `Draggable`,
`DropZone`, and `SettleSlot`; `DndProvider` renders no DOM, `DragHandle` renders `<button>`, and
`NoDrag` renders `<span>`), forwarding arbitrary attributes (`class`, `style`, `id`, ...):
forwarded styles merge after configurable defaults and before behavior-critical declarations (touch
ownership, transforms). Contract attributes (event listeners, `aria-roledescription`, mounted hook,
state `data-*`) are component-owned and cannot be overridden via forwarding; caller `role` and
`tabindex` are preserved on `Draggable`.

## `DndProvider`

Provides `DndContext<T>` to its subtree; renders no DOM.

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `dir` | `Direction` | `Ltr` | `Rtl` mirrors keyboard hierarchy and spatial zone order; updates reactively. |
| `release` | `ReleasePolicy<T>` | pointer-within, 48px, `HoverRetention::Exact` | Collision detector, recovery radius, and hover retention. See [core.md](core.md#collision-and-release-policy). |
| `on_event` | `Option<EventHandler<DndEvent<T>>>` | `None` | Optional lifecycle observer; subscribes to the monitor only when `Some` (zero overhead when `None`). |

## `Draggable`

Focusable pointer and keyboard drag source.

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `payload` | `T` | required | Value delivered on drop. |
| `drag_id` | `Option<DragId>` | auto | Stable identity across remounts; HTML `id` stays forwarded. |
| `zone` | `Option<ZoneId>` | `None` | Origin zone reported in `DropOutcome::source`. |
| `effect` | `DropEffect` | `Move` | Base drop effect (modifiers override at release). |
| `disabled` | `bool` | `false` | Disables dragging; sets `data-disabled`. |
| `activation` | `ActivationPolicy` | `Surface(Distance(8.0))` | Composable surface, handle, or manual policy with distance, delay, or disjunction constraints. |
| `touch` | `TouchSense` | `Auto` | `Auto` keeps vertical scroll (hold/sideways drags); `Immediate` owns all touches. Mouse unaffected; pens follow touch. |
| `label` | `Option<String>` | `None` | Screen-reader name (`"Picked up {label}"`). |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the wrapper (e.g. `ElementTag::Li`, `ElementTag::Tr`). |
| `on_drag_start` / `on_drag_end` | `Option<EventHandler<()>>` / `Option<EventHandler<DragCompletion>>` | `None` | Fired on drag start / once on end (`DragCompletion::Dropped` or `DragCompletion::Cancelled(CancelReason)`). |

Data attributes: `data-dragging` (while this element's payload is in flight, including custom
sources) and `data-disabled` (while `disabled`). Only generic `ElementTag::Div` and
`ElementTag::Span` default to `role="button"`; landmark, sectioning, list, and table elements
(`Article`, `Section`, `Nav`, `Main`, `Aside`, `Header`, `Footer`, `Li`, `Ul`, `Ol`, `Tr`,
`Tbody`, `Td`) keep their native ARIA roles. Keyboard on focus: Space/Enter pick up and drop,
Up/Down cycle spatially, Right descends / Left ascends (mirrored under `Rtl`), Escape or losing
focus cancels; drops deliver `DragMode::Keyboard`. Keys inside nested inputs, IME composition, and
held Enter/Space repeats are ignored. Forwarded `tabindex` is preserved (for roving-tabindex
lists). On pointer drags, mouse capture defers until drag promotion (or pointer leave) so clicks
and double-clicks reach child elements, trailing post-drag mouse/pen clicks are swallowed, a second
finger cancels touch drags into a pinch, and under `web` Escape or window blur cancels pointer
drags. Also under `web`, a page or container scroll mid-drag re-measures zones and re-runs the
move at the still pointer, so hover, the drop target and `pointer()`-driven previews follow the
content.

### Activation policies, `DragHandle`, and `NoDrag`

`ActivationPolicy` (non-exhaustive) selects where activation happens and under which
`ActivationConstraint`:

- `ActivationPolicy::Surface(constraint)` (default: `Distance(8.0)`): whole draggable surface;
  shorthands `ActivationPolicy::distance(px)` and `ActivationPolicy::delay(duration, tolerance)`.
- `ActivationPolicy::Handle(constraint)`: only a nested `DragHandle` activates the drag.
- `ActivationPolicy::Manual`: no built-in pointer/keyboard activation (start drags via
  `DndContext`).
- `ActivationConstraint` (non-exhaustive): `Distance(f64)`,
  `Delay { duration: Duration, tolerance: f64 }`, or `Either(Vec<ActivationConstraint>)`.
- `DragHandle` renders an accessible, keyboard-operable `<button type="button">` (defaults
  `label = "Drag"`, `disabled = false`, sets `data-dnd-handle`) targeting the nearest
  handle-configured `Draggable`, claiming touch only on the handle while the card stays scrollable
  (blurring the handle cancels its keyboard drag).
- `NoDrag` renders a `<span>` that stops pointer/keyboard activation for controls inside a
  surface-configured `Draggable`, restores `user-select: text`, and sets `data-no-drag`.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Card(u32);

#[component]
fn HandleCard(card: Card) -> Element {
    rsx! {
        Draggable::<Card> {
            payload: card,
            activation: ActivationPolicy::Handle(ActivationConstraint::Distance(6.0)),
            DragHandle { label: "Move card", "Move" }
            div { "Editable card body" }
        }
    }
}
```

## `DropZone`

Registers in the provider's zone registry and measures on mount (virtualized rows work
immediately). Nesting is automatic via `ParentZone`.

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `id` | `Option<ZoneId>` | auto (`>= 2^32`) | Stable identity; explicit `u32`-range ids never collide. |
| `label` | `Option<String>` | `None` | Announcement name (`"Over {label}"`), synced on change. |
| `accepts` | `Option<Callback<DropQuery<T>, bool>>` | accept all | Filter on payload, source zone, proposed effect, mode (with pointer kind), and drag id; return `false` to reject (skips highlight, keyboard nav, drops). Candidates snapshot before callbacks. |
| `allowed_effects` | `DropEffects` | `DropEffects::ALL` | Supported effects; unsupported falls back Move -> Copy -> Link; `EMPTY` rejects. |
| `edge` | `Option<EdgeSet>` | `None` | Enables live `data-edge` and `DropOutcome::edge` for pointer drags. |
| `priority` | `i32` | `0` | Collision priority for overlapping or competing zones (higher wins). |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the wrapper (e.g. `ElementTag::Li`, `ElementTag::Tbody`). |
| `on_drop` | `EventHandler<DropOutcome<T>>` | required | Fired on successful drop. |

Data attributes: `data-active` (acceptable drag in flight), `data-over` (hovering this zone;
pointer, touch, and keyboard), `data-rejected` (hovered by a drag rejected by `accepts` or
`allowed_effects`), and `data-edge` (`"top" \| "right" \| "bottom" \| "left"`,
pointer drags with `edge` set only). Overlap precedence prefers higher `priority`, then later
registry order (rejecting zones skipped at release; CSS `z-index`, stacking contexts, and portals
are not inspected; replacing a same-id record keeps its slot).

## Headless attribute hooks

When you need zero wrapper elements or custom HTML tags (`<tr>`, `<li>`, custom components), use
`use_drop_zone_attrs` and `use_draggable_attrs`:

- `use_drop_zone_attrs::<T>(DropZoneOptions<T>) -> DropZoneAttrs`: construct options via
  `DropZoneOptions::new(on_drop)` plus `.with_id()`, `.with_label()`, `.with_accepts()` (a
  `Callback<DropQuery<T>, bool>`), `.with_allowed_effects()`, `.with_edge()`, `.with_priority()`. Spread
  `..zone.attrs()` onto your element (or `zone.data_attrs()` plus `zone.on_mounted(data)` when
  composing with another hook on one element) and read `zone.zone_id`, `zone.state` (a `ZoneState`:
  `Idle`, `Available`, `Over` or `Rejected`) and `zone.edge`.
- `use_draggable_attrs::<T>(DraggableOptions<T>) -> DraggableAttrs`: construct options via
  `DraggableOptions::new(payload)` plus `.with_drag_id()`, `.with_zone()`, `.with_effect()`,
  `.with_disabled()`, `.with_activation()`, `.with_touch()`, `.with_label()`,
  `.with_as_tag(ElementTag)`, `.with_tabindex(i64)`, `.with_role(impl Into<Option<&'static str>>)`
  (`None` suppresses default `role="button"`), `.with_on_click()`, `.with_on_drag_start()`, and
  `.with_on_drag_end()`. Spread `..drag.attrs()` onto your element, include `{drag.aux()}` inside
  its children (after content cells such as `<td>` inside `<tr>`) for capture shields and hold
  timers, and read `drag.drag_id`, `drag.dragging`, `drag.disabled`.
- Composing one source+target element (such as `<tr>` or `<li>`): call
  `drag.merge_with_drop_zone(&drop) -> Vec<Attribute>` to combine draggable attributes, drop-zone
  `data-*` attributes, base style, and a chained `onmounted` handler in the exact sorted order
  Dioxus requires. If you instead assemble custom attribute vectors manually (using
  `drag.base_style()`, `drag.attrs_without_mounted_or_style()`, `zone.data_attrs()`, and
  `drag.on_mounted` / `zone.on_mounted`), always sort the final `Vec<Attribute>` by
  `(a.name, a.namespace)` before spreading so Dioxus attribute diffing preserves every attribute,
  and render `{drag.aux()}` (or `{drag.aux_for_tag(tag)}`) after child cells.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Row(u32);

#[component]
fn TableDropBody(row: Row, on_drop: EventHandler<DropOutcome<Row>>) -> Element {
    let drop = use_drop_zone_attrs(DropZoneOptions::new(on_drop));
    let drag = use_draggable_attrs(
        DraggableOptions::new(row.clone())
            .with_label("Row")
            .with_as_tag(ElementTag::Tr),
    );
    let row_attrs = drag.merge_with_drop_zone(&drop);
    rsx! {
        tbody {
            tr {
                ..row_attrs,
                td { "Row #{row.0}" }
                {drag.aux()}
            }
        }
    }
}
```

## Drag monitor

`use_dnd_monitor::<T>` (or `DndProvider { on_event }`) subscribes to `DndEvent` (`Started`,
`Moved`, `TargetChanged`, `Dropped(DropReceipt<T>)`, `Cancelled`). Events carry `DragSnapshot<T>`
(with `DragId`); `DropReceipt<T>` pairs it with `DropOutcome<T>`.

## `DragOverlay`

Renders a floating ghost pinned to the pointer during pointer drags (skipped for
`DragMode::Keyboard`). Provide content via `render_snapshot`, `render`, or `children` (in that
precedence order); inline `render` avoids writing a separate child component just to call
`use_dnd::<T>()`.

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `settle` | `Option<SettleConfig>` (`into`) | `None` | Glides ghost into receiving zone on pointer drop (never on cancel or keyboard drop). Pass `SettleConfig::default()` (`200ms`, `Easing::Ease`) or build with `SettleConfig::new(Duration)`, `.with_duration(Duration)`, `.with_easing(Easing)`, `.with_on_settled(EventHandler<()>)`. |
| `match_source` | `bool` | `false` | Sizes ghost to pickup rect (custom sources must call `set_source_rect` or ghost stays hidden). |
| `render` | `Option<Callback<T, Element>>` | `None` | Inline renderer receiving the active or settling payload `T`. |
| `render_snapshot` | `Option<Callback<DragSnapshot<T>, Element>>` | `None` | Inline renderer receiving the active `DragSnapshot<T>` (cached across settle). |
| `modifiers` | `Vec<DragModifier>` | `Vec::new()` | Position modifiers applied in chain order to the overlay anchor (`origin`, `element`, `container`, and `viewport` auto-populated in DPI-scaled CSS px; `origin` and `container` are gated to the origin window). |
| `children` | `Element` | empty | Fallback static/component ghost when neither `render_snapshot` nor `render` is supplied. |

During settle, `dragging()` is false while `payload()` stays readable and `DragOverlay` emits
`data-settling="true"`; `SettleConfig::on_settled` fires when settle completes (including
degenerate no-glide cases, never on cancel or mid-glide unmount). `prefers-reduced-motion` snaps
near-instantly while still firing `transitionend` cleanup.

## `SettleSlot` and `ParentZone`

- `SettleSlot<T> { active: bool, as_tag: ElementTag (Div) }` wraps a newly landed element (inert
  when not settling): hides it while holding layout space, emits `data-settling="true"`, retargets
  the glide to its measured rect, and reveals it when the ghost unmounts.
- `ParentZone`: context marker provided by `DropZone` (`try_use_context::<ParentZone>()`) for
  custom nested zones participating in hierarchical keyboard navigation.

## `DropOutcome` and edge primitives

`#[non_exhaustive]`; construct in tests or custom targets via `DropOutcome::new(payload, to)` and
builder methods (`with_source`, `with_drag_id`, `with_effect`, `with_mode`, `with_client`,
`with_element`, `with_grab`, `with_edge`).

| Field | Type | Meaning |
|---|---|---|
| `payload` | `T` | Dragged value. |
| `source` / `to` | `Option<ZoneId>` / `ZoneId` | Source (`Draggable::zone`) and receiving zone. |
| `drag_id` | `Option<DragId>` | The drag's identity, as `accepts` saw it in `DropQuery::drag_id`. |
| `effect` / `mode` | `DropEffect` / `DragMode` | Resolved effect ([drop-effects.md](drop-effects.md)) and `Pointer(PointerKind)` or `Keyboard` (non-exhaustive). |
| `client` / `element` / `grab` | `Point` | Viewport drop point, zone-local drop point, and grab offset (`element - grab` = top-left; zero for keyboard). |
| `edge` | `Option<Edge>` | Nearest edge for pointer drops when `DropZone::edge` is set; otherwise `None`. |

`Edge` (`Top`, `Right`, `Bottom`, `Left`; `as_str()` matches `data-edge`), `EdgeSet` (`Vertical`,
`Horizontal`, `All`), and `dioxus_dnd::core::edge_of(point, rect, edges)` (clamps point into
`rect`; tie priority `Top`, `Bottom`, `Left`, `Right`).

## Related references

Context, registry, ids, and geometry: [docs/api/core.md](core.md). `DropEffect` and modifiers:
[docs/api/drop-effects.md](drop-effects.md). `TouchSense`:
[docs/concepts/touch-and-input.md](../concepts/touch-and-input.md).
