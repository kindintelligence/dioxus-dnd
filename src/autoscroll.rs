#![doc = include_str!("../docs/api/autoscroll.md")]

use crate::core::access::TryAccess;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dioxus::core::Task;
use dioxus::html::geometry::PixelsVector2D;
use dioxus::html::{MountedData, ScrollBehavior};
use dioxus::prelude::*;

use crate::core::blitz_rect::use_container_rect;
use crate::core::components::pointer_client;
use crate::core::hooks::{use_rect_refresh_provider, use_rect_refresh_thunk};
use crate::core::{client_point, platform, ElementTag, Point, PointerKind, Rect};

static NEXT_SCROLL_CONTAINER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ScrollContainerId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Neg,
    Pos,
}

#[must_use]
fn delta_sign(delta: f64) -> Option<Sign> {
    if delta < 0.0 {
        Some(Sign::Neg)
    } else if delta > 0.0 {
        Some(Sign::Pos)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ScrollEntry {
    id: ScrollContainerId,
    rect: Rect,
    available: bool,
    dir_x: Option<Sign>,
    dir_y: Option<Sign>,
    blocked_x: Option<Sign>,
    blocked_y: Option<Sign>,
}

impl ScrollEntry {
    #[must_use]
    fn is_blocked(&self) -> bool {
        if self.dir_x.is_none() && self.dir_y.is_none() {
            self.blocked_x.is_some() || self.blocked_y.is_some()
        } else {
            (self.dir_x.is_none() || self.blocked_x == self.dir_x)
                && (self.dir_y.is_none() || self.blocked_y == self.dir_y)
        }
    }
}

/// Coordinates nested auto-scroll surfaces: the smallest unblocked containing rect
/// owns scrolling, handing off to outer surfaces when its requested axes hit a boundary.
pub(crate) struct ScrollCoordinator {
    entries: Signal<Vec<ScrollEntry>>,
}

impl Copy for ScrollCoordinator {}
impl Clone for ScrollCoordinator {
    fn clone(&self) -> Self {
        *self
    }
}
impl PartialEq for ScrollCoordinator {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl ScrollCoordinator {
    fn new() -> Self {
        Self {
            entries: Signal::new(Vec::new()),
        }
    }

    fn update(
        &mut self,
        id: ScrollContainerId,
        rect: Rect,
        available: bool,
        dir_x: Option<Sign>,
        dir_y: Option<Sign>,
    ) {
        let mut entries = self.entries.write();
        if let Some(entry) = entries.iter_mut().find(|entry| entry.id == id) {
            if entry.rect != rect {
                entry.blocked_x = None;
                entry.blocked_y = None;
            }
            entry.rect = rect;
            entry.available = available;
            entry.dir_x = dir_x;
            entry.dir_y = dir_y;
        } else {
            entries.push(ScrollEntry {
                id,
                rect,
                available,
                dir_x,
                dir_y,
                blocked_x: None,
                blocked_y: None,
            });
        }
    }

    fn rect(&self, id: ScrollContainerId) -> Option<Rect> {
        self.entries
            .peek()
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.rect)
    }

    fn set_blocked_axes(
        &mut self,
        id: ScrollContainerId,
        blocked_x: Option<Sign>,
        blocked_y: Option<Sign>,
    ) {
        if let Some(entry) = self.entries.write().iter_mut().find(|entry| entry.id == id) {
            entry.blocked_x = blocked_x;
            entry.blocked_y = blocked_y;
        }
    }

    fn clear_blocked(&mut self, id: ScrollContainerId) {
        if let Some(mut entries) = self.entries.try_write().while_alive() {
            if let Some(entry) = entries.iter_mut().find(|entry| entry.id == id) {
                entry.blocked_x = None;
                entry.blocked_y = None;
            }
        }
    }

    fn note_pointer_direction(
        &mut self,
        id: ScrollContainerId,
        dir_x: Option<Sign>,
        dir_y: Option<Sign>,
    ) -> bool {
        let mut entries = self.entries.write();
        let Some(entry) = entries.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        if entry.blocked_x.is_some() && dir_x != entry.blocked_x {
            entry.blocked_x = None;
        }
        if entry.blocked_y.is_some() && dir_y != entry.blocked_y {
            entry.blocked_y = None;
        }
        entry.dir_x = dir_x;
        entry.dir_y = dir_y;
        entry.is_blocked()
    }

    fn owner(&self, point: Point) -> Option<ScrollContainerId> {
        self.entries
            .peek()
            .iter()
            .filter(|entry| entry.available && !entry.is_blocked() && entry.rect.contains(point))
            .min_by(|a, b| {
                let aa = a.rect.width.max(0.0) * a.rect.height.max(0.0);
                let ba = b.rect.width.max(0.0) * b.rect.height.max(0.0);
                aa.total_cmp(&ba)
            })
            .map(|entry| entry.id)
    }

    fn unregister(&mut self, id: ScrollContainerId) {
        if let Some(mut entries) = self.entries.try_write().while_alive() {
            entries.retain(|entry| entry.id != id);
        }
    }
}

/// Which axes to auto-scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrollAxis {
    /// Vertical only (the common case for lists).
    #[default]
    Y,
    /// Horizontal only.
    X,
    /// Both.
    Both,
}

/// How [`AutoScroll`] decides whether an active drag should drive edge scrolling.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum AutoScrollTrigger {
    /// Built-in pointer contact heuristic (held mouse button or touch/pen pressure).
    #[default]
    Auto,
    /// Suppress pointer and external auto-scrolling.
    Disabled,
    /// Always scroll on pointer movement inside the edge bands.
    Active,
    /// Drive scrolling from an external client-coordinate pointer feed.
    External(Point),
}

/// Maximum auto-scroll velocity specification.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ScrollSpeed {
    /// Maximum scroll velocity in CSS pixels per second.
    PxPerSecond(f64),
}

impl Default for ScrollSpeed {
    fn default() -> Self {
        Self::PxPerSecond(900.0)
    }
}

impl ScrollSpeed {
    /// Construct a speed in CSS pixels per second.
    #[must_use]
    pub const fn px_per_second(px_per_second: f64) -> Self {
        Self::PxPerSecond(px_per_second)
    }

    #[must_use]
    pub fn as_px_per_second(self) -> f64 {
        match self {
            Self::PxPerSecond(value) if value.is_finite() => value.max(0.0),
            Self::PxPerSecond(_) => 0.0,
        }
    }
}

/// Per-axis scroll delta in `-speed..=speed` for `pos` inside `rect`,
/// ramped across the `threshold` edge band.
#[must_use]
pub fn edge_delta(pos: Point, rect: Rect, threshold: f64, speed: f64, axis: ScrollAxis) -> Point {
    // Gate to rect (edge-inclusive) so captured pointermove outside the container does not scroll forever.
    if !rect.contains(pos) || !speed.is_finite() || speed <= 0.0 {
        return Point::default();
    }
    let threshold = if threshold.is_finite() {
        threshold.max(1.0)
    } else {
        1.0
    };
    let ramp = |dist_into_band: f64| (dist_into_band / threshold).clamp(0.0, 1.0) * speed;
    // Pick the nearer edge so containers narrower than 2 * threshold still scroll both ways.
    let edge = |lo: f64, hi: f64| -> f64 {
        if lo <= hi {
            if lo < threshold {
                -ramp(threshold - lo)
            } else {
                0.0
            }
        } else if hi < threshold {
            ramp(threshold - hi)
        } else {
            0.0
        }
    };
    let mut dx = 0.0;
    let mut dy = 0.0;
    if matches!(axis, ScrollAxis::X | ScrollAxis::Both) {
        dx = edge(pos.x - rect.x, rect.x + rect.width - pos.x);
    }
    if matches!(axis, ScrollAxis::Y | ScrollAxis::Both) {
        dy = edge(pos.y - rect.y, rect.y + rect.height - pos.y);
    }
    Point::new(dx, dy)
}

/// Convert a pixels-per-second velocity into one frame's movement, capping
/// `elapsed` at 100 ms.
#[must_use]
pub fn frame_delta(velocity: Point, elapsed: Duration) -> Point {
    let elapsed = elapsed.as_secs_f64().clamp(0.0, 0.1);
    Point::new(velocity.x * elapsed, velocity.y * elapsed)
}

/// Frame cadence used by the async auto-scroll clock (`~60 Hz`).
const SCROLL_TICK: Duration = Duration::from_millis(16);

/// Mouse drags report held buttons; touch/pen commonly report pressure > 0.
#[must_use]
fn pointer_move_should_scroll(
    pointer_type: &str,
    pressure: f32,
    has_held_button: bool,
    trigger: AutoScrollTrigger,
) -> bool {
    match trigger {
        AutoScrollTrigger::Auto => {
            let kind = PointerKind::from_pointer_type(pointer_type);
            has_held_button || (kind != PointerKind::Mouse && pressure > 0.0)
        }
        AutoScrollTrigger::Active => true,
        AutoScrollTrigger::Disabled | AutoScrollTrigger::External(_) => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClockOwner {
    Pointer,
    NativeDrag,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClockToken {
    owner: ClockOwner,
    epoch: u64,
}

#[derive(Clone, Copy)]
struct ScrollParams {
    threshold: f64,
    max_velocity: f64,
    axis: ScrollAxis,
}

struct ResetFlag(CopyValue<bool>);

impl Drop for ResetFlag {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Whether reporting a scroll offset should clear previously blocked edge axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockedAxes {
    Keep,
    Clear,
}

/// Origin of a reported scroll offset so live events cancel stale mount probes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrollSource {
    InitialMount,
    Live,
}

/// Monotonic timestamp for measuring elapsed auto-scroll frame deltas.
#[derive(Clone, Copy)]
enum MonotonicStamp {
    #[cfg(not(target_family = "wasm"))]
    Native(tokio::time::Instant),
    #[cfg(all(target_family = "wasm", feature = "web"))]
    WebMs(f64),
    Fallback,
}

impl MonotonicStamp {
    fn now() -> Self {
        #[cfg(not(target_family = "wasm"))]
        {
            if tokio::runtime::Handle::try_current().is_ok() {
                Self::Native(tokio::time::Instant::now())
            } else {
                Self::Fallback
            }
        }
        #[cfg(all(target_family = "wasm", feature = "web"))]
        {
            web_sys::window()
                .and_then(|w| w.performance())
                .map(|p| p.now())
                .filter(|ms| ms.is_finite())
                .map_or(Self::Fallback, Self::WebMs)
        }
        #[cfg(all(target_family = "wasm", not(feature = "web")))]
        {
            Self::Fallback
        }
    }

    fn elapsed_since(self, earlier: Self) -> Duration {
        let delta = match (self, earlier) {
            #[cfg(not(target_family = "wasm"))]
            (Self::Native(now), Self::Native(prev)) => now.saturating_duration_since(prev),
            #[cfg(all(target_family = "wasm", feature = "web"))]
            (Self::WebMs(now), Self::WebMs(prev)) => {
                let ms = (now - prev).max(0.0);
                if ms.is_finite() {
                    Duration::from_secs_f64((ms / 1000.0).min(1.0))
                } else {
                    Duration::ZERO
                }
            }
            _ => SCROLL_TICK,
        };
        if delta.is_zero() {
            SCROLL_TICK
        } else {
            delta
        }
    }
}

/// Leaf timer loop isolated from `AutoScroll` so starting/stopping the 60 Hz
/// tick loop does not re-render `{children}` and emits zero DOM nodes.
#[component]
fn ScrollClock(
    active_clock: Signal<Option<ClockToken>>,
    latest_pointer: Signal<Option<Point>>,
    on_tick: Callback<(Point, Duration, ClockToken)>,
) -> Element {
    let mut task = use_hook(|| CopyValue::new(None::<Task>));
    use_effect(move || {
        let prev = task.write().take();
        if let Some(prev) = prev {
            prev.cancel();
        }
        let Some(token) = active_clock() else {
            return;
        };
        let handle = spawn(async move {
            let mut last_tick = MonotonicStamp::now();
            loop {
                crate::core::components::sleep_or_pending(SCROLL_TICK).await;
                if *active_clock.peek() != Some(token) {
                    break;
                }
                let now = MonotonicStamp::now();
                let elapsed = now.elapsed_since(last_tick);
                last_tick = now;
                let point = *latest_pointer.peek();
                if let Some(point) = point {
                    on_tick.call((point, elapsed, token));
                }
                if *active_clock.peek() != Some(token) {
                    break;
                }
            }
        });
        task.set(Some(handle));
    });
    use_drop(move || {
        let prev = task
            .try_write()
            .while_alive()
            .and_then(|mut slot| slot.take());
        if let Some(prev) = prev {
            prev.cancel();
        }
    });
    rsx! {}
}

/// Scrollable container that auto-scrolls while a drag hovers near its edges.
/// Supply `overflow` CSS via `style`/`class` (and optionally
/// `overscroll-behavior: contain` to prevent wheel/touch scroll chaining).
#[component]
pub fn AutoScroll(
    /// Edge band size in px.
    #[props(default = 48.0)]
    threshold: f64,
    /// Maximum scroll velocity (defaults to `900 px/s`).
    #[props(default)]
    speed: ScrollSpeed,
    /// Axes to scroll.
    #[props(default)]
    axis: ScrollAxis,
    /// Controls how drags activate edge scrolling (built-in heuristic,
    /// disabled, always active on pointer move, or driven by an external point).
    #[props(default)]
    trigger: AutoScrollTrigger,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Fired with the scroll offset when it changes (on mount, auto-scroll,
    /// or native `scroll` events), following the rect-refresh ping. Suitable
    /// for driving windowed lists.
    #[props(default)]
    on_scroll: Option<EventHandler<Point>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut params = use_hook(|| {
        CopyValue::new(ScrollParams {
            threshold,
            max_velocity: speed.as_px_per_second(),
            axis,
        })
    });
    params.set(ScrollParams {
        threshold,
        max_velocity: speed.as_px_per_second(),
        axis,
    });
    let mut mounted = use_signal(|| None::<Rc<MountedData>>);
    let container_rect = use_container_rect();
    // Prevents overlapping async scroll steps from rapid ticks.
    let busy = use_signal(|| false);
    let mut latest_pointer = use_signal(|| None::<Point>);
    let mut active_clock = use_signal(|| None::<ClockToken>);
    let mut last_owner = use_hook(|| CopyValue::new(None::<ClockOwner>));
    let mut rect_fresh = use_hook(|| CopyValue::new(false));
    let mut next_clock_epoch = use_signal(|| 0u64);
    let mut native_drag_depth = use_signal(|| 0u32);
    let scroll_id =
        use_hook(|| ScrollContainerId(NEXT_SCROLL_CONTAINER.fetch_add(1, Ordering::Relaxed)));
    let coordinator = use_hook(|| {
        try_consume_context::<ScrollCoordinator>().unwrap_or_else(ScrollCoordinator::new)
    });
    use_context_provider(|| coordinator);
    use_drop(move || {
        let mut coordinator = coordinator;
        coordinator.unregister(scroll_id);
    });
    // Join an ancestor rect-refresh channel or anchor one here so scrolling invalidates child rects.
    let refresh = use_rect_refresh_provider();
    let self_refreshing = use_hook(|| CopyValue::new(false));
    use_rect_refresh_thunk(move |_| {
        if !*self_refreshing.read() {
            rect_fresh.set(false);
        }
    });
    let notify_refresh = move || {
        let mut self_refreshing = self_refreshing;
        self_refreshing.set(true);
        let _reset = ResetFlag(self_refreshing);
        refresh.refresh_all();
    };
    let last_offset = use_signal(Point::default);
    // Cancel/ignore the initial mount-time offset probe once any live scroll arrives.
    let mount_probe_task = use_hook(|| CopyValue::new(None::<Task>));
    let has_live_scroll = use_hook(|| CopyValue::new(false));
    use_drop(move || {
        let mut mount_probe_task = mount_probe_task;
        let prev = mount_probe_task
            .try_write()
            .while_alive()
            .and_then(|mut slot| slot.take());
        if let Some(prev) = prev {
            prev.cancel();
        }
    });
    let report_scroll = move |now: Point, blocked: BlockedAxes, source: ScrollSource| {
        if !now.x.is_finite() || !now.y.is_finite() {
            return;
        }
        if matches!(source, ScrollSource::Live) {
            let mut has_live_scroll = has_live_scroll;
            has_live_scroll.set(true);
            let mut mount_probe_task = mount_probe_task;
            let prev = mount_probe_task.write().take();
            if let Some(prev) = prev {
                prev.cancel();
            }
        }
        let mut last_offset = last_offset;
        if *last_offset.peek() != now {
            last_offset.set(now);
            if matches!(blocked, BlockedAxes::Clear) {
                let mut coordinator = coordinator;
                coordinator.clear_blocked(scroll_id);
            }
            notify_refresh();
            if let Some(h) = &on_scroll {
                h.call(now);
            }
        }
    };

    let on_tick = use_callback(
        move |(point, elapsed, token): (Point, Duration, ClockToken)| {
            let Some(m) = mounted.peek().clone() else {
                return;
            };
            let still_owned = move || *active_clock.peek() == Some(token);
            if !still_owned() {
                return;
            }
            if *busy.peek() {
                return;
            }
            let mut busy = busy;
            let mut active_clock = active_clock;
            let mut coordinator = coordinator;

            let evaluate = move |rect: Rect| -> Option<(Point, Option<Sign>, Option<Sign>)> {
                let mut coordinator = coordinator;
                let mut rect_fresh = rect_fresh;
                let mut active_clock = active_clock;
                let current = *params.read();
                let velocity = edge_delta(
                    point,
                    rect,
                    current.threshold,
                    current.max_velocity,
                    current.axis,
                );
                let delta = frame_delta(velocity, elapsed);
                let available = delta.x != 0.0 || delta.y != 0.0;
                let dir_x = delta_sign(delta.x);
                let dir_y = delta_sign(delta.y);
                coordinator.update(scroll_id, rect, available, dir_x, dir_y);
                rect_fresh.set(true);
                if !available {
                    if still_owned() {
                        active_clock.set(None);
                    }
                    return None;
                }
                if coordinator.owner(point) != Some(scroll_id) {
                    return None;
                }
                Some((delta, dir_x, dir_y))
            };

            let cached_or_sync = if *rect_fresh.read() {
                coordinator
                    .rect(scroll_id)
                    .or_else(|| platform::client_rect(&m))
            } else {
                platform::client_rect(&m)
            };
            let initial_step = match cached_or_sync {
                Some(rect) => match evaluate(rect) {
                    Some(step) => Some(step),
                    None => return,
                },
                None => None,
            };

            busy.set(true);
            spawn(async move {
                let step = match initial_step {
                    Some(step) => Some(step),
                    None => match container_rect.read(&m).await {
                        Ok(rect) if still_owned() => evaluate(rect),
                        _ => None,
                    },
                };
                if let Some((delta, dir_x, dir_y)) = step {
                    if let Ok(offset) = m.get_scroll_offset().await {
                        if !still_owned() {
                            busy.set(false);
                            return;
                        }
                        let _ = m
                            .scroll(
                                PixelsVector2D::new(offset.x + delta.x, offset.y + delta.y),
                                ScrollBehavior::Instant,
                            )
                            .await;
                        if !still_owned() {
                            busy.set(false);
                            return;
                        }
                        let after = m.get_scroll_offset().await.ok();
                        if !still_owned() {
                            busy.set(false);
                            return;
                        }
                        let (moved_x, moved_y, moved) = match after {
                            Some(after) => {
                                let mx = after.x != offset.x;
                                let my = after.y != offset.y;
                                (mx, my, mx || my)
                            }
                            None => (delta.x != 0.0, delta.y != 0.0, true),
                        };
                        // Require >= 1 CSS px delta before marking a boundary: sub-pixel
                        // steps truncate to 0 on 1x DPR displays and must not lock the axis.
                        let hit_boundary_x = delta.x.abs() >= 1.0 && !moved_x;
                        let hit_boundary_y = delta.y.abs() >= 1.0 && !moved_y;
                        let blocked_x = if hit_boundary_x { dir_x } else { None };
                        let blocked_y = if hit_boundary_y { dir_y } else { None };
                        coordinator.set_blocked_axes(scroll_id, blocked_x, blocked_y);
                        if !moved && (hit_boundary_x || hit_boundary_y) {
                            active_clock.set(None);
                        } else if moved {
                            if let Some(after) = after {
                                // Reuse the already-read offset so the subsequent native scroll
                                // event deduplicates cleanly without clearing blocked axes.
                                report_scroll(
                                    Point::new(after.x, after.y),
                                    BlockedAxes::Keep,
                                    ScrollSource::Live,
                                );
                            } else {
                                notify_refresh();
                            }
                        }
                    }
                }
                busy.set(false);
            });
        },
    );

    let mut start_clock = move |point: Point, owner: ClockOwner| {
        latest_pointer.set(Some(point));
        // Keep a maxed-out inner container blocked under pointer jitter so outer containers are not starved.
        let mut coordinator = coordinator;
        if let Some(rect) = coordinator.rect(scroll_id) {
            let current = *params.read();
            let delta = edge_delta(
                point,
                rect,
                current.threshold,
                current.max_velocity,
                current.axis,
            );
            let still_blocked = coordinator.note_pointer_direction(
                scroll_id,
                delta_sign(delta.x),
                delta_sign(delta.y),
            );
            if still_blocked {
                return;
            }
            if *rect_fresh.read() && delta.x == 0.0 && delta.y == 0.0 {
                if (*active_clock.peek()).map(|token| token.owner) == Some(owner) {
                    active_clock.set(None);
                }
                return;
            }
        }
        if (*active_clock.peek()).map(|token| token.owner) != Some(owner) {
            let epoch = next_clock_epoch.peek().wrapping_add(1);
            next_clock_epoch.set(epoch);
            last_owner.set(Some(owner));
            active_clock.set(Some(ClockToken { owner, epoch }));
        }
    };
    let mut stop_clock = move |owner: ClockOwner| -> bool {
        if (*active_clock.peek()).map(|token| token.owner) == Some(owner) {
            active_clock.set(None);
            last_owner.set(None);
            let mut coordinator = coordinator;
            coordinator.clear_blocked(scroll_id);
            true
        } else {
            false
        }
    };
    let mut end_gesture = move |owner: ClockOwner| {
        if stop_clock(owner) {
            rect_fresh.set(false);
        } else if active_clock.peek().is_none() && *last_owner.read() == Some(owner) {
            last_owner.set(None);
            rect_fresh.set(false);
            let mut coordinator = coordinator;
            coordinator.clear_blocked(scroll_id);
        }
    };

    use_effect(use_reactive!(|trigger| {
        match trigger {
            AutoScrollTrigger::External(point) => {
                start_clock(point, ClockOwner::External);
            }
            AutoScrollTrigger::Disabled => {
                end_gesture(ClockOwner::External);
                end_gesture(ClockOwner::Pointer);
            }
            AutoScrollTrigger::Auto | AutoScrollTrigger::Active => {
                end_gesture(ClockOwner::External);
            }
        }
    }));
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &[
            "onmounted",
            "onscroll",
            "ondragenter",
            "ondragover",
            "ondragleave",
            "ondrop",
            "onpointermove",
            "onpointerup",
            "onpointercancel",
        ],
    );

    let mut merged_attrs = Vec::with_capacity(attributes.len() + 9);
    // Omit prevent_default so child drop zones control native drop acceptance.
    merged_attrs.push(crate::core::components::event_attr(
        "ondragenter",
        move |_: DragEvent| {
            native_drag_depth += 1;
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragleave",
        move |_: DragEvent| {
            let next = native_drag_depth.peek().saturating_sub(1);
            native_drag_depth.set(next);
            if next == 0 {
                end_gesture(ClockOwner::NativeDrag);
            }
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondragover",
        move |evt: DragEvent| {
            if *native_drag_depth.peek() == 0 {
                native_drag_depth.set(1);
            }
            start_clock(client_point(&evt), ClockOwner::NativeDrag);
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "ondrop",
        move |_: DragEvent| {
            native_drag_depth.set(0);
            end_gesture(ClockOwner::NativeDrag);
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "onmounted",
        move |evt: Event<MountedData>| {
            let m = evt.data();
            mounted.set(Some(m.clone()));
            let container = m.clone();
            spawn(async move { container_rect.watch(&container).await });
            let mut mount_probe_task = mount_probe_task;
            let prev = mount_probe_task.write().take();
            if let Some(prev) = prev {
                prev.cancel();
            }
            if *has_live_scroll.read() {
                return;
            }
            // Report any restored initial scroll offset so windowed lists start aligned.
            let handle = spawn(async move {
                // `NotSupported` / `OperationFailed` simply omit initial offset reporting;
                // subsequent `onscroll` events still deliver live offsets.
                if let Ok(o) = m.get_scroll_offset().await {
                    let already_scrolled = has_live_scroll
                        .try_read()
                        .while_alive()
                        .is_none_or(|flag| *flag);
                    if !already_scrolled {
                        report_scroll(
                            Point::new(o.x, o.y),
                            BlockedAxes::Clear,
                            ScrollSource::InitialMount,
                        );
                    }
                }
            });
            mount_probe_task.set(Some(handle));
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "onpointercancel",
        move |_: PointerEvent| {
            end_gesture(ClockOwner::Pointer);
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "onpointermove",
        move |evt: PointerEvent| {
            if pointer_move_should_scroll(
                &evt.pointer_type(),
                evt.pressure(),
                !evt.held_buttons().is_empty(),
                trigger,
            ) {
                start_clock(pointer_client(&evt), ClockOwner::Pointer);
            } else if !matches!(trigger, AutoScrollTrigger::External(_)) {
                end_gesture(ClockOwner::Pointer);
            } else {
                stop_clock(ClockOwner::Pointer);
            }
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "onpointerup",
        move |_: PointerEvent| {
            end_gesture(ClockOwner::Pointer);
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "onscroll",
        move |evt: ScrollEvent| {
            let data = evt.data();
            if let Some(container) = mounted.peek().clone() {
                container_rect.scrolled(&container);
            }
            report_scroll(
                Point::new(data.scroll_left(), data.scroll_top()),
                BlockedAxes::Clear,
                ScrollSource::Live,
            );
        },
    ));
    if !attributes.is_empty() {
        merged_attrs.extend(attributes);
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    }
    debug_assert!(merged_attrs.is_sorted_by_key(|attr| (attr.name, attr.namespace)));

    crate::core::components::render_element_tag!(
        as_tag,
        ..merged_attrs,
        {children}
        ScrollClock {
            active_clock,
            latest_pointer,
            on_tick,
        }
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::test::harness::{flush_effects, TestDom};

    #[derive(Clone, Props)]
    struct DynamicPointerProps {
        state: Rc<Cell<AutoScrollTrigger>>,
    }

    impl PartialEq for DynamicPointerProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.state, &other.state)
        }
    }

    fn dynamic_pointer_app(props: DynamicPointerProps) -> Element {
        let trigger = props.state.get();
        rsx! {
            AutoScroll { trigger, "receiver" }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn scroll_clock_ticks_at_cadence_and_stops_when_cleared() {
        let ticks = Rc::new(Cell::new(0usize));
        let token_handle: Rc<std::cell::RefCell<Option<Signal<Option<ClockToken>>>>> =
            Rc::new(std::cell::RefCell::new(None));

        #[derive(Clone, Props)]
        struct ClockAppProps {
            ticks: Rc<Cell<usize>>,
            token_handle: Rc<std::cell::RefCell<Option<Signal<Option<ClockToken>>>>>,
        }
        impl PartialEq for ClockAppProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.ticks, &other.ticks)
            }
        }
        fn clock_app(props: ClockAppProps) -> Element {
            let active_clock = use_signal(|| None::<ClockToken>);
            let latest_pointer = use_signal(|| Some(Point::new(5.0, 5.0)));
            *props.token_handle.borrow_mut() = Some(active_clock);
            let ticks = props.ticks.clone();
            let on_tick =
                use_callback(move |(_pt, elapsed, _tok): (Point, Duration, ClockToken)| {
                    assert_eq!(elapsed, SCROLL_TICK);
                    ticks.set(ticks.get() + 1);
                });
            rsx! {
                ScrollClock { active_clock, latest_pointer, on_tick }
            }
        }

        let mut dom = TestDom::new_with_props(
            clock_app,
            ClockAppProps {
                ticks: ticks.clone(),
                token_handle: token_handle.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_effects(&mut dom);
        tokio::time::advance(Duration::from_millis(50)).await;
        dom.process_events();
        assert_eq!(ticks.get(), 0, "idle clock must not tick");

        let mut active = token_handle.borrow().expect("signal captured");
        dom.in_runtime(|| {
            active.set(Some(ClockToken {
                owner: ClockOwner::External,
                epoch: 1,
            }));
        });
        flush_effects(&mut dom);
        for _ in 0..2 {
            tokio::time::advance(SCROLL_TICK).await;
            tokio::task::yield_now().await;
            dom.process_events();
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
        let after_start = ticks.get();
        assert!(after_start >= 1, "active clock must tick on 16ms cadence");

        dom.in_runtime(|| {
            active.set(None);
        });
        flush_effects(&mut dom);
        let at_stop = ticks.get();
        tokio::time::advance(Duration::from_millis(100)).await;
        tokio::task::yield_now().await;
        dom.process_events();
        assert_eq!(ticks.get(), at_stop, "cleared clock must stop ticking");
    }

    #[test]
    fn scroll_speed_defaults_and_sanitizes_invalid_values() {
        assert_eq!(ScrollSpeed::default().as_px_per_second(), 900.0);
        assert_eq!(ScrollSpeed::px_per_second(720.0).as_px_per_second(), 720.0);
        assert_eq!(ScrollSpeed::px_per_second(-10.0).as_px_per_second(), 0.0);
        assert_eq!(ScrollSpeed::px_per_second(f64::NAN).as_px_per_second(), 0.0);
    }

    #[test]
    fn deltas_ramp_toward_edges() {
        let rect = Rect::new(0.0, 0.0, 200.0, 400.0);
        assert_eq!(
            edge_delta(Point::new(100.0, 200.0), rect, 48.0, 24.0, ScrollAxis::Both),
            Point::new(0.0, 0.0)
        );
        let delta = edge_delta(Point::new(100.0, 10.0), rect, 48.0, 24.0, ScrollAxis::Y);
        assert!((-24.0..0.0).contains(&delta.y));
        let delta = edge_delta(Point::new(100.0, 400.0), rect, 48.0, 24.0, ScrollAxis::Y);
        assert_eq!(delta.y, 24.0);
        let delta = edge_delta(Point::new(1.0, 200.0), rect, 48.0, 24.0, ScrollAxis::Y);
        assert_eq!(delta.x, 0.0);
    }

    #[test]
    fn velocity_is_scaled_by_elapsed_time() {
        assert_eq!(
            frame_delta(Point::new(600.0, -300.0), Duration::from_millis(20)),
            Point::new(12.0, -6.0)
        );
        assert_eq!(
            frame_delta(Point::new(100.0, 100.0), Duration::from_secs(5)),
            Point::new(10.0, 10.0)
        );
    }

    fn coordinator_probe() -> Element {
        let mut coordinator = ScrollCoordinator::new();
        let outer = ScrollContainerId(1);
        let inner = ScrollContainerId(2);
        let point = Point::new(50.0, 50.0);
        coordinator.update(
            outer,
            Rect::new(0.0, 0.0, 200.0, 200.0),
            true,
            None,
            Some(Sign::Pos),
        );
        coordinator.update(
            inner,
            Rect::new(25.0, 25.0, 50.0, 50.0),
            true,
            None,
            Some(Sign::Pos),
        );
        assert_eq!(coordinator.owner(point), Some(inner));
        coordinator.set_blocked_axes(inner, None, Some(Sign::Pos));
        assert_eq!(coordinator.owner(point), Some(outer));

        assert!(coordinator.note_pointer_direction(inner, None, Some(Sign::Pos)));
        assert_eq!(coordinator.owner(point), Some(outer));

        assert!(!coordinator.note_pointer_direction(inner, None, Some(Sign::Neg)));
        assert_eq!(coordinator.owner(point), Some(inner));

        coordinator.update(
            inner,
            Rect::new(25.0, 25.0, 50.0, 50.0),
            true,
            Some(Sign::Pos),
            Some(Sign::Pos),
        );
        coordinator.set_blocked_axes(inner, None, Some(Sign::Pos));
        assert_eq!(coordinator.owner(point), Some(inner));
        coordinator.set_blocked_axes(inner, Some(Sign::Pos), Some(Sign::Pos));
        assert_eq!(coordinator.owner(point), Some(outer));

        coordinator.update(
            inner,
            Rect::new(25.0, 15.0, 50.0, 50.0),
            true,
            Some(Sign::Pos),
            Some(Sign::Pos),
        );
        assert_eq!(coordinator.owner(point), Some(inner));
        rsx! {}
    }

    #[test]
    fn nested_coordinator_hands_boundary_to_outer_container() {
        let mut dom = TestDom::new(coordinator_probe);
        dom.rebuild_in_place();
    }

    #[test]
    fn autoscroll_emits_no_sentinel_dom_nodes_or_keyframes() {
        let state = Rc::new(Cell::new(AutoScrollTrigger::External(Point::new(5.0, 5.0))));
        let mut dom = TestDom::new_with_props(dynamic_pointer_app, DynamicPointerProps { state });
        dom.rebuild_in_place();
        flush_effects(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            !html.contains("<style") && !html.contains("aria-hidden"),
            "AutoScroll timer must not inject <style> or sentinel DOM nodes: {html}"
        );
    }

    #[test]
    fn no_scroll_when_pointer_leaves_the_container() {
        let rect = Rect::new(0.0, 0.0, 200.0, 400.0);
        assert_eq!(
            edge_delta(Point::new(100.0, 900.0), rect, 48.0, 24.0, ScrollAxis::Both),
            Point::new(0.0, 0.0)
        );
        assert_eq!(
            edge_delta(Point::new(-50.0, 200.0), rect, 48.0, 24.0, ScrollAxis::Both),
            Point::new(0.0, 0.0)
        );
    }

    #[test]
    fn narrow_container_scrolls_toward_the_nearer_edge() {
        let rect = Rect::new(0.0, 0.0, 40.0, 400.0);
        let delta = edge_delta(Point::new(35.0, 200.0), rect, 48.0, 24.0, ScrollAxis::X);
        assert!(
            delta.x > 0.0,
            "near the right edge should scroll right, got {}",
            delta.x
        );
        let delta = edge_delta(Point::new(5.0, 200.0), rect, 48.0, 24.0, ScrollAxis::X);
        assert!(
            delta.x < 0.0,
            "near the left edge should scroll left, got {}",
            delta.x
        );
    }

    #[test]
    fn pointer_scroll_predicate_matches_active_pointer_drags() {
        assert!(
            pointer_move_should_scroll("mouse", 0.0, true, AutoScrollTrigger::Auto),
            "default mouse pointer drags keep a held button during movement"
        );
        assert!(
            !pointer_move_should_scroll("mouse", 0.0, false, AutoScrollTrigger::Auto),
            "passive mouse hover must not scroll"
        );
        assert!(
            pointer_move_should_scroll("touch", 0.5, false, AutoScrollTrigger::Auto),
            "touch contact can report pressure instead of held buttons"
        );
        assert!(
            pointer_move_should_scroll("pen", 0.0, true, AutoScrollTrigger::Auto),
            "pen contact can also surface as held buttons"
        );
        assert!(
            !pointer_move_should_scroll("touch", 0.5, false, AutoScrollTrigger::Disabled),
            "callers that track drag state can explicitly gate scrolling off"
        );
        assert!(
            pointer_move_should_scroll("mouse", 0.0, false, AutoScrollTrigger::Active),
            "callers that track drag state can explicitly gate scrolling on"
        );
        assert!(
            !pointer_move_should_scroll(
                "mouse",
                0.0,
                true,
                AutoScrollTrigger::External(Point::new(10.0, 10.0)),
            ),
            "external trigger suppresses DOM pointermove auto-scrolling"
        );
    }

    #[test]
    fn edge_delta_guards_non_finite_and_non_positive_speed() {
        let rect = Rect::new(0.0, 0.0, 200.0, 400.0);
        for bad_speed in [0.0, -50.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                edge_delta(
                    Point::new(100.0, 5.0),
                    rect,
                    48.0,
                    bad_speed,
                    ScrollAxis::Both,
                ),
                Point::default(),
                "speed {bad_speed} must yield zero delta"
            );
        }
    }

    #[test]
    fn autoscroll_as_tag_emits_no_sentinel_or_style_in_list_and_table_tags() {
        fn list_app() -> Element {
            rsx! {
                AutoScroll {
                    as_tag: ElementTag::Ul,
                    trigger: AutoScrollTrigger::External(Point::new(5.0, 5.0)),
                    li { "row" }
                }
            }
        }
        let mut list_dom = TestDom::new(list_app);
        list_dom.rebuild_in_place();
        flush_effects(&mut list_dom);
        let list_html = dioxus_ssr::render(list_dom.vdom());
        assert!(
            !list_html.contains("<div")
                && !list_html.contains("<style")
                && !list_html.contains("aria-hidden"),
            "AutoScroll(Ul) must not emit <div>, <style>, or sentinel nodes: {list_html}"
        );

        fn tbody_app() -> Element {
            rsx! {
                table {
                    AutoScroll {
                        as_tag: ElementTag::Tbody,
                        trigger: AutoScrollTrigger::External(Point::new(5.0, 5.0)),
                        tr { td { "cell" } }
                    }
                }
            }
        }
        let mut tbody_dom = TestDom::new(tbody_app);
        tbody_dom.rebuild_in_place();
        flush_effects(&mut tbody_dom);
        let tbody_html = dioxus_ssr::render(tbody_dom.vdom());
        assert!(
            !tbody_html.contains("<div")
                && !tbody_html.contains("<style")
                && !tbody_html.contains("<tfoot")
                && !tbody_html.contains("aria-hidden"),
            "AutoScroll(Tbody) must not emit <div>, <style>, <tfoot>, or sentinel nodes: {tbody_html}"
        );
    }
}
