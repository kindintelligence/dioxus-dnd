# Mixing payload types

`DndProvider<T>` is monomorphic so payload wiring is compile-time checked. Before bridging types,
decide how many independent drag worlds your UI actually has.

API reference: [api/mixing-payload-types.md](../api/mixing-payload-types.md).
Live demo: [Standup](https://kindintelligence.github.io/dioxus-dnd/standup)

## Mental model

- **One world, several shapes (default):** Use an enum (`enum Node { File(u64), Folder(u64) }`)
  in one `DndProvider<Node>` and filter variants in `DropZone::accepts`.
- **Two independent worlds sharing one target:** Use `BridgeDropZone<A, B>`.
- **Three or more worlds:** Generate a typed bridge with `bridge_drop_zone!`.
- **Custom bridges** (e.g., `SettleSlot` or per-world styling): Build on `use_bridge_world::<T>` and
  `dioxus_dnd::core::BridgeGeometry`.

Zone ids are process-global while registries are per-type. A bridge registers one `ZoneId` into each
world and fans a single mount and measurement into every registry via `BridgeGeometry`. Each world
runs its own hit-testing, `accepts_*`, keyboard nav, and typed `on_drop_*` with no downcasting.
`data-active` and `data-over` light whenever any qualifying world matches.

## Worked example

Two independent providers (`DndProvider<Ticket>` and `DndProvider<Person>`) targeting one tray:

```rust,ignore
BridgeDropZone::<Ticket, Person> {
    label: "Standup agenda",
    accepts_a: move |q: DropQuery<Ticket>| !q.payload.done,
    on_drop_a: move |o: DropOutcome<Ticket>| discuss(o.payload),
    on_drop_b: move |o: DropOutcome<Person>| update_from(o.payload),
    "Drop a ticket or a teammate"
}
```

For three or more worlds (since Rust has no variadic generics):

```rust,ignore
dioxus_dnd::bridge_drop_zone!(pub StandupZone {
    (Ticket, accepts_ticket, on_drop_ticket),
    (Person, accepts_person, on_drop_person),
    (Alert, accepts_alert, on_drop_alert),
});
```

## Gotchas

- **A bridge is not a union type:** Bridging shapes from one interaction splits registry work for no
  benefit; use an enum instead.
- **Every bridged type needs an ancestor provider:** `use_bridge_world` panics if any listed
  `DndProvider<T>` is missing.
- **No `edge` prop on bridges:** `DropOutcome::edge` is always `None`; need insertion edges? Use an
  enum with a plain `DropZone`.
- **Announcements are per world:** Mount one `LiveRegion` per `DndProvider<T>` so keyboard drags
  never go silent.
- **Macro prelude requirement:** Invoke `bridge_drop_zone!` with `use dioxus::prelude::*;` in scope.

## Related

- [Drag and drop](drag-and-drop.md), [Architecture](architecture.md),
  [Accessibility](accessibility.md).
