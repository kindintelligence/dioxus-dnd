# Auto-scroll API reference

Edge-scrolling for drags: `AutoScroll` scrolls a container when a drag hovers within `threshold` px
of an edge, refreshes hit-test rects after scrolling, and reports offsets via `on_scroll`.

Concept guide: [docs/concepts/autoscroll.md](../concepts/autoscroll.md). Uses Dioxus `MountedData`
with no JS eval (works on web, desktop webviews, and Dioxus 0.8 alpha).

```rust,no_run
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

#[component]
fn ScrollableList() -> Element {
    rsx! {
        AutoScroll {
            style: "height: 300px; overflow-y: auto;",
            for item in 0..50 {
                div { key: "{item}", "Row {item}" }
            }
        }
    }
}
```

## `AutoScroll`

Renders a wrapper element (defaults to `div`; customize via `as_tag: ElementTag`) and forwards
arbitrary attributes (`class`, `style`, `id`, ...), except component-owned mounted, wheel, drag,
and pointer listeners. Provide your own `overflow` CSS (and optionally
`overscroll-behavior: contain` to stop wheel/touch chaining; edge-scrolling itself clamps and never
chains).

| Prop | Type | Default | What it does |
|---|---|---|---|
| `threshold` | `f64` | `48.0` | Edge band size in px. |
| `speed` | `ScrollSpeed` | `ScrollSpeed::PxPerSecond(900.0)` | Maximum scroll velocity (`ScrollSpeed::px_per_second(f64)`). |
| `axis` | `ScrollAxis` | `Y` | Axes to scroll (`Y`, `X`, or `Both`). |
| `trigger` | `AutoScrollTrigger` | `Auto` | Controls edge-scroll activation: `Auto` (contact heuristic), `Disabled`, `Active` (any pointer move), or `External(Point)` (host-supplied client coordinates). |
| `on_scroll` | `Option<EventHandler<Point>>` | `None` | Fired with changed scroll offset after rect refresh (on mount, auto-scroll, wheel/trackpad, or pointer move). Drives virtualized lists via `offset.y`. |
| `as_tag` | `ElementTag` | `Div` | Semantic HTML element rendered for the scroll container (e.g. `ElementTag::Section`, `ElementTag::Ul`). |

Behavior notes:

- **Clock and feeds:** A 16ms clock runs from `dragover` (never calls `prevent_default`),
  `pointermove` (when `trigger` is `Auto` with contact or `Active`), and
  `AutoScrollTrigger::External(point)`.
  The pointer must be inside the container (edges inclusive) so captured pointers outside do not pin
  velocity. Scrolls via `ScrollBehavior::Instant`, one async scroll in flight, elapsed time capped
  at 100ms.
- **Nested ownership:** The outermost `AutoScroll` creates a coordinator inherited by descendants.
  The smallest containing surface moves first; hitting an axis boundary marks that direction
  blocked so the parent scrolls until direction changes, the container scrolls/moves, or the
  gesture ends.
- **Rect refresh:** Joins the enclosing `DndProvider`'s rect-refresh channel or anchors its own,
  calling `refresh_all()` after every scroll (idle participants ignore the ping).
- **Scroll observation:** Wheel events (even under pointer capture) and every `pointermove` (hover
  or contact) sample offsets through `MountedData`, coalescing to one in-flight read and re-arming
  once so bursts settle accurately. Initial offset is reported at mount. Programmatic scrolls with
  no accompanying wheel/pointer event are not observed automatically (update own state or use
  `onvisible` sentinels).

## `ScrollAxis`, `AutoScrollTrigger`, and `ScrollSpeed`

- `ScrollAxis`: `Y` (default; vertical lists), `X` (horizontal strips), `Both` (2D panes).
- `AutoScrollTrigger` (non-exhaustive): `Auto` (default; held mouse button or touch/pen pressure),
  `Disabled`, `Active` (any pointer move), `External(Point)` (client-coordinate feed for
  event-blind receivers such as multi-window drags).
- `ScrollSpeed` (non-exhaustive): `PxPerSecond(f64)` (default `900.0`; `px_per_second`,
  `as_px_per_second` clamps non-finite or negative values to `0.0`).

## `edge_delta` and `frame_delta`

Pure helpers at `dioxus_dnd::autoscroll` (not in the prelude):

- `edge_delta(pos: Point, rect: Rect, threshold: f64, speed: f64, axis: ScrollAxis) -> Point`
- `frame_delta(velocity: Point, elapsed: Duration) -> Point`

```rust
use std::time::Duration;
use dioxus_dnd::autoscroll::{edge_delta, frame_delta};
use dioxus_dnd::prelude::*;

let rect = Rect::new(0.0, 0.0, 200.0, 300.0);
let velocity = edge_delta(Point::new(100.0, 290.0), rect, 40.0, 400.0, ScrollAxis::Y);
let step = frame_delta(velocity, Duration::from_millis(16));
assert!(velocity.y > 0.0 && step.y > 0.0);
```

Pure velocity math returning `Point` `(vx, vy)` in `-speed..=speed`: `Point::default()` outside
`rect` (edges inclusive); scrolls toward the nearer edge per allowed axis (handles containers
narrower than `2 * threshold`); ramps linearly as `(depth / threshold).clamp(0.0, 1.0) * speed`
with divisor floored at `1.0`. `frame_delta(velocity, elapsed)` converts velocity into one tick's
movement, clamping `elapsed` to `0.1s` (100ms).

## Where the rest lives

`use_rect_refresh()`, `RectRefresh`, `Point`, `Rect`: [docs/api/core.md](core.md). Sortables:
[docs/api/sortable-lists.md](sortable-lists.md). Multi-window external pointer feed:
[docs/api/multi-window.md](multi-window.md).
