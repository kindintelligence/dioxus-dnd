# Mixing payload types API reference

Drop targets shared across coexisting payload worlds: `BridgeDropZone<A, B>`, the N-world
`bridge_drop_zone!` macro, and `use_bridge_world` with `BridgeGeometry` (both in `dioxus_dnd::core`).

Concept guide: [docs/concepts/mixing-payload-types.md](../concepts/mixing-payload-types.md). All
items except `use_bridge_world` and `BridgeGeometry` (at `dioxus_dnd::core`) are in
`dioxus_dnd::prelude`; the macro is also at `dioxus_dnd::bridge_drop_zone!`.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Ticket(u32);

#[derive(Clone, PartialEq)]
struct Person(String);

#[component]
fn StandupAgenda() -> Element {
    rsx! {
        DndProvider::<Ticket> {
            DndProvider::<Person> {
                BridgeDropZone::<Ticket, Person> {
                    label: "Standup agenda",
                    on_drop_a: move |_o: DropOutcome<Ticket>| {},
                    on_drop_b: move |_o: DropOutcome<Person>| {},
                    "Drop a ticket or a teammate"
                }
            }
        }
    }
}
```

## `BridgeDropZone`

Registers one shared `ZoneId` in both `DndProvider<A>` and `DndProvider<B>` (panics without both
ancestors). Renders a wrapper element (defaults to `div`; customize via `as_tag: ElementTag`) and
forwards arbitrary attributes.

| Prop | Type | Default | Purpose |
|---|---|---|---|
| `id` | `Option<ZoneId>` | auto | Stable identity shared across both worlds. |
| `label` | `Option<String>` | `None` | Screen-reader name for both worlds; synced on change. |
| `priority` | `i32` | `0` | Collision priority for overlapping or competing zones across both worlds (higher wins). |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the wrapper (e.g. `ElementTag::Section`, `ElementTag::Li`). |
| `accepts_a` / `accepts_b` | `Option<Callback<DropQuery<A \| B>, bool>>` | accept all | Per-world acceptance filter over the drag's query (`false` rejects). |
| `on_drop_a` / `on_drop_b` | `EventHandler<DropOutcome<A \| B>>` | required | Per-world typed drop callback. |

Data attributes (ORed across worlds after each world's `accepts` check; follow pointer, touch, and
keyboard drags; use `use_bridge_world` for per-world styling):

- `data-active`: an acceptable drag from either world is in flight anywhere.
- `data-over`: an acceptable drag from either world hovers this zone.
- `data-rejected`: hovered by a drag rejected by a world's `accepts` filter (omitted otherwise).

Behavior: one mount measurement fans into both registries (works mid-drag); provides `ParentZone`
once so nested `DropZone`s of either type ascend correctly; reachable by keyboard drags from both
worlds; no `edge` prop (`DropOutcome::edge` is `None`, no `data-edge`); fully typed with no
downcasts or erased channels.

## `bridge_drop_zone!`

Generates a concrete N-world bridge component (N > 2) without `dyn Any`. Requires
`use dioxus::prelude::*;` in scope and an ancestor `DndProvider` for every listed type.

```rust,no_run
use dioxus::prelude::*;

#[derive(Clone, PartialEq)]
pub struct Ticket(pub u32);

#[derive(Clone, PartialEq)]
pub struct Person(pub String);

#[derive(Clone, PartialEq)]
pub struct Alert(pub String);

dioxus_dnd::bridge_drop_zone!(
    /// Attributes and visibility pass through to the generated component.
    pub StandupZone {
        (Ticket, accepts_ticket, on_drop_ticket),
        (Person, accepts_person, on_drop_person),
        (Alert, accepts_alert, on_drop_alert),
    }
);
```

Each row `(Type, accepts_prop, on_drop_prop)` (trailing comma allowed) adds
`accepts_prop: Option<Callback<DropQuery<Type>, bool>>` (default accept all) and
`on_drop_prop: EventHandler<DropOutcome<Type>>` (required), alongside `id: Option<ZoneId>` (auto),
`label: Option<String>` (`None`), `priority: i32` (`0`), and `as_tag: ElementTag` (`Div`).
Generated components match `BridgeDropZone` (semantic wrapper, attribute forwarding, `ParentZone`,
single-read geometry fan-out, ORed `data-active` / `data-over` / `data-rejected`, no `edge` prop).

## `use_bridge_world` and `BridgeGeometry`

Custom-bridge hook: registers a `ZoneRecord` in `T`'s registry once per mount (provider-owned plain
data), unregisters on unmount, panics without `DndProvider<T>`, syncs `label`, follows multi-window
hover, and delivers outcomes with `edge: None`.

Signature:

```text
use_bridge_world<T: DndPayload>(
    zone_id: ZoneId,
    parent: Option<ZoneId>,
    label: Option<String>,
    accepts: Option<Callback<DropQuery<T>, bool>>,
    on_drop: EventHandler<DropOutcome<T>>,
    geometry: BridgeGeometry,
) -> ZoneState
```

- `zone_id`: shared `ZoneId` passed to every world (`use_zone_id()`).
- `parent`: enclosing zone for keyboard hierarchy (`try_use_context::<ParentZone>().map(|p| p.0)`).
- `geometry`: `BridgeGeometry` created once via `use_hook(BridgeGeometry::default)` and cloned into
  each `use_bridge_world` call. Methods: `mount_and_measure(&self, Rc<MountedData>)` records the
  mounted handle across every joined registry and spawns an initial `get_client_rect` read (so
  mid-drag mounts become hit-testable immediately); `set_mounted(&self, &Rc<MountedData>)` and
  `set_rect_if_present(&self, Rect)` fan one DOM observation into all joined registries.
  `Rc`-shared; `PartialEq` compares fan-out identity; `Debug` reports joined world count.
- Returns the world's `ZoneState` (`Idle`, `Available`, `Over`, `Rejected`; `is_active()`,
  `is_over()`, `is_rejected()`): `Rejected` while hovered by a drag that fails `accepts` or has
  `DropEffect::None`.

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::core::{use_bridge_world, BridgeGeometry};
use dioxus_dnd::prelude::*;

#[derive(Clone, PartialEq)]
struct Ticket(u32);

#[derive(Clone, PartialEq)]
struct Person(String);

#[component]
fn CustomBridge(
    label: Option<String>,
    accepts_a: Option<Callback<DropQuery<Ticket>, bool>>,
    on_drop_a: EventHandler<DropOutcome<Ticket>>,
    accepts_b: Option<Callback<DropQuery<Person>, bool>>,
    on_drop_b: EventHandler<DropOutcome<Person>>,
) -> Element {
    let zone_id = use_zone_id();
    let parent = try_use_context::<ParentZone>().map(|p| p.0);
    use_context_provider(|| ParentZone(zone_id));
    let geom = use_hook(BridgeGeometry::default);
    let a = use_bridge_world::<Ticket>(zone_id, parent, label.clone(), accepts_a, on_drop_a, geom.clone());
    let b = use_bridge_world::<Person>(zone_id, parent, label, accepts_b, on_drop_b, geom.clone());
    rsx! {
        div {
            "data-active": (a.is_active() || b.is_active()).then_some("true"),
            "data-over": (a.is_over() || b.is_over()).then_some("true"),
            "data-rejected": (a.is_rejected() || b.is_rejected()).then_some("true"),
            onmounted: move |evt| { geom.mount_and_measure(evt.data()); },
            "Drop here"
        }
    }
}
```

## Related references

- `DropZone`, `DropOutcome`, `ParentZone`: [docs/api/drag-and-drop.md](drag-and-drop.md)
- `ZoneId`, `ZoneRecord`, `use_zone_id`, `use_zone_registry`: [docs/api/core.md](core.md)
