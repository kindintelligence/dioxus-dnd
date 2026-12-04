//! Shared identity, geometry and result types used by every drop module.

use std::borrow::Cow;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

// Reserve 0..2^32 for explicit user ids so auto ids cannot collide and
// overwrite hand-picked zones in the registry.
pub(crate) const AUTO_ID_BASE: u64 = 1 << 32;

static NEXT_ID: AtomicU64 = AtomicU64::new(AUTO_ID_BASE);
static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

// Ids need only be unique, not ordered with other memory, so `Relaxed` suffices.
pub(crate) fn next_auto_id(counter: &AtomicU64, label: &str) -> u64 {
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        let next = current
            .checked_add(1)
            .unwrap_or_else(|| panic!("automatic {label} id space exhausted"));
        match counter.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(value) => return value,
            Err(value) => current = value,
        }
    }
}

/// Marker trait for values that can be dragged through a [`crate::core::DndProvider`].
///
/// Blanket-implemented for every `T: Clone + PartialEq + 'static`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as a `dioxus-dnd` payload",
    label = "payloads must implement `Clone + PartialEq + 'static`",
    note = "derive `#[derive(Clone, PartialEq)]` on `{Self}` (or wrap shared state in `Signal<T>`)"
)]
pub trait DndPayload: Clone + PartialEq + 'static {}

impl<T: Clone + PartialEq + 'static> DndPayload for T {}

/// Semantic HTML element tag rendered by polymorphic drag-and-drop wrappers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum ElementTag {
    #[default]
    Div,
    Span,
    Li,
    Ul,
    Ol,
    Table,
    Thead,
    Tbody,
    Tfoot,
    Tr,
    Th,
    Td,
    Section,
    Article,
    Aside,
    Main,
    Nav,
    Header,
    Footer,
}

/// Define an opaque `u64`-backed identifier with disjoint explicit (`< 2^32`)
/// and process-unique automatic (`>= 2^32`) spaces.
macro_rules! define_auto_id {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            counter: $counter:expr,
            label: $label:expr,
            new_doc: $new_doc:expr,
            try_new_doc: $try_new_doc:expr,
            auto_doc: $auto_doc:expr,
            as_u64_doc: $as_u64_doc:expr,
            is_auto_doc: $is_auto_doc:expr $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis struct $name(u64);

        impl $name {
            #[doc = $new_doc]
            #[must_use]
            pub const fn new(id: u32) -> Self {
                Self(id as u64)
            }

            #[doc = $try_new_doc]
            #[must_use]
            pub const fn try_new(id: u64) -> Option<Self> {
                if id < $crate::core::types::AUTO_ID_BASE {
                    Some(Self(id))
                } else {
                    None
                }
            }

            #[doc = $auto_doc]
            #[must_use]
            pub fn auto() -> Self {
                Self($crate::core::types::next_auto_id(&$counter, $label))
            }

            #[doc = $as_u64_doc]
            #[must_use]
            pub const fn as_u64(self) -> u64 {
                self.0
            }

            #[doc = $is_auto_doc]
            #[must_use]
            pub const fn is_auto(self) -> bool {
                self.0 >= $crate::core::types::AUTO_ID_BASE
            }
        }

        impl From<u32> for $name {
            fn from(v: u32) -> Self {
                Self::new(v)
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{}", self.0)
            }
        }
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            counter: $counter:expr,
            label: $label:expr $(,)?
        }
    ) => {
        $crate::core::types::define_auto_id! {
            $(#[$meta])*
            $vis struct $name {
                counter: $counter,
                label: $label,
                new_doc: concat!("Construct an explicit ", $label, " in the user-owned `u32` range."),
                try_new_doc: concat!(
                    "Construct an explicit ",
                    $label,
                    " from a `u64` if it lies in the user-owned range (`< 2^32`)."
                ),
                auto_doc: concat!(
                    "Generate a process-unique ",
                    $label,
                    " (`>= 2^32`, disjoint from `u32`-range explicit ids)."
                ),
                as_u64_doc: concat!("Raw numeric value of this ", $label, "."),
                is_auto_doc: "Whether this id was minted by [`Self::auto`] (`>= 2^32`).",
            }
        }
    };
}
pub(crate) use define_auto_id;

define_auto_id! {
    /// Identifies a drop zone (a list, a column, a canvas, a tree node).
    pub struct ZoneId {
        counter: NEXT_ID,
        label: "zone/drag",
        new_doc: "Construct an explicit zone id in the user-owned `u32` range.",
        try_new_doc: "Construct an explicit zone id from a `u64` if it lies in the user-owned range (`< 2^32`).",
        auto_doc: "Generate a process-unique zone id (`>= 2^32`, disjoint from `u32`-range explicit ids). Call inside `use_hook` for a stable id across renders.",
        as_u64_doc: "Raw numeric value of this zone id.",
        is_auto_doc: "Whether this id was minted by [`Self::auto`] (`>= 2^32`).",
    }
}

define_auto_id! {
    /// Identifies a draggable item.
    pub struct DragId {
        counter: NEXT_ID,
        label: "zone/drag",
        new_doc: "Construct an explicit drag id in the user-owned `u32` range.",
        try_new_doc: "Construct an explicit drag id from a `u64` if it lies in the user-owned range (`< 2^32`).",
        auto_doc: "Generate a process-unique drag id (`>= 2^32`, disjoint from `u32`-range explicit ids).",
        as_u64_doc: "Raw numeric value of this drag id.",
        is_auto_doc: "Whether this id was minted by [`Self::auto`] (`>= 2^32`).",
    }
}

/// Process-unique id minted per pointer-drag gesture (unlike [`DragId`], which
/// may identify an item).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DragSessionId(u64);

impl DragSessionId {
    pub(crate) fn auto() -> Self {
        Self(next_auto_id(&NEXT_SESSION_ID, "drag session"))
    }

    /// Raw numeric value for diagnostics.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for DragSessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Monotonic generation token minted once per drag start to distinguish
/// successive drags even when ids or sessions are omitted or reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct DragGeneration(u64);

impl DragGeneration {
    #[must_use]
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(next_auto_id(&NEXT, "drag generation"))
    }
}

/// Monotonic generation token for an active drop-settle glide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SettleGeneration(u64);

impl SettleGeneration {
    #[must_use]
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(next_auto_id(&NEXT, "settle generation"))
    }

    #[cfg(test)]
    pub(crate) const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Raw numeric value for diagnostics.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for SettleGeneration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// DOM pointer identifier (`PointerEvent.pointerId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PointerId(pub i32);

impl PointerId {
    #[must_use]
    pub const fn new(id: i32) -> Self {
        Self(id)
    }

    #[must_use]
    pub const fn as_i32(self) -> i32 {
        self.0
    }
}

impl From<i32> for PointerId {
    fn from(id: i32) -> Self {
        Self(id)
    }
}

impl fmt::Display for PointerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Primary layout or constraint axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Axis {
    Horizontal,
    #[default]
    Vertical,
}

impl Axis {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Axis::Horizontal => "horizontal",
            Axis::Vertical => "vertical",
        }
    }
}

impl AsRef<str> for Axis {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for Axis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Direction for cyclic keyboard navigation across drop zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Next,
    Prev,
}

/// CSS easing function for settle and FLIP transitions.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub enum Easing {
    #[default]
    Ease,
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    CubicBezier(f64, f64, f64, f64),
    Custom(Cow<'static, str>),
}

impl From<&'static str> for Easing {
    fn from(s: &'static str) -> Self {
        Self::Custom(Cow::Borrowed(s))
    }
}

impl From<String> for Easing {
    fn from(s: String) -> Self {
        Self::Custom(Cow::Owned(s))
    }
}

impl From<Cow<'static, str>> for Easing {
    fn from(s: Cow<'static, str>) -> Self {
        Self::Custom(s)
    }
}

impl fmt::Display for Easing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Easing::Ease => f.write_str("ease"),
            Easing::Linear => f.write_str("linear"),
            Easing::EaseIn => f.write_str("ease-in"),
            Easing::EaseOut => f.write_str("ease-out"),
            Easing::EaseInOut => f.write_str("ease-in-out"),
            Easing::CubicBezier(x1, y1, x2, y2) => {
                write!(f, "cubic-bezier({x1}, {y1}, {x2}, {y2})")
            }
            Easing::Custom(s) => f.write_str(s),
        }
    }
}

/// A 2D size with width and height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    #[must_use]
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    #[must_use]
    pub const fn is_finite(self) -> bool {
        self.width.is_finite() && self.height.is_finite()
    }

    #[must_use]
    pub const fn is_positive(self) -> bool {
        self.is_finite() && self.width > 0.0 && self.height > 0.0
    }
}

/// A 2D point in CSS pixels (client, element, or canvas coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub const fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    #[must_use]
    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    #[must_use]
    pub fn distance_to(self, other: Point) -> f64 {
        (self - other).length()
    }
}

impl std::ops::Sub for Point {
    type Output = Point;
    fn sub(self, rhs: Point) -> Point {
        Point::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl std::ops::Add for Point {
    type Output = Point;
    fn add(self, rhs: Point) -> Point {
        Point::new(self.x + rhs.x, self.y + rhs.y)
    }
}

/// A 2D point in global desktop coordinates (physical px on Windows/X11,
/// AppKit logical points on macOS). Distinct from [`Point`] (CSS px) to
/// prevent mixing window-local and desktop-global spaces.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GlobalPoint {
    pub x: f64,
    pub y: f64,
}

impl GlobalPoint {
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub const fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl std::ops::Sub for GlobalPoint {
    type Output = GlobalPoint;
    fn sub(self, rhs: GlobalPoint) -> GlobalPoint {
        GlobalPoint::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl std::ops::Add for GlobalPoint {
    type Output = GlobalPoint;
    fn add(self, rhs: GlobalPoint) -> GlobalPoint {
        GlobalPoint::new(self.x + rhs.x, self.y + rhs.y)
    }
}

/// Validated positive display scale factor (finite and `> 0.0`; defaults to `1.0`).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct ScaleFactor(f64);

impl ScaleFactor {
    /// Identity scale factor (`1.0`).
    pub const ONE: Self = Self(1.0);

    /// Construct a scale factor, falling back to `1.0` if `scale` is non-finite
    /// or non-positive.
    #[must_use]
    pub const fn new(scale: f64) -> Self {
        match Self::try_new(scale) {
            Some(valid) => valid,
            None => Self::ONE,
        }
    }

    /// Construct a scale factor if `scale` is finite and strictly positive.
    #[must_use]
    pub const fn try_new(scale: f64) -> Option<Self> {
        if scale.is_finite() && scale > 0.0 {
            Some(Self(scale))
        } else {
            None
        }
    }

    /// Relative scale ratio `self / other`, falling back to [`Self::ONE`] if
    /// division overflows or underflows to a non-positive or non-finite value.
    #[must_use]
    pub const fn ratio(self, other: Self) -> Self {
        Self::new(self.0 / other.0)
    }

    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl Default for ScaleFactor {
    fn default() -> Self {
        Self::ONE
    }
}

impl fmt::Display for ScaleFactor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// An axis-aligned rectangle in client (viewport) coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub const fn is_finite(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
    }

    #[must_use]
    pub const fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }

    /// Is the point inside (inclusive of edges)?
    #[must_use]
    pub const fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x <= self.x + self.width && p.y >= self.y && p.y <= self.y + self.height
    }

    /// Center point.
    #[must_use]
    pub const fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Top-left corner.
    #[must_use]
    pub const fn origin(&self) -> Point {
        Point::new(self.x, self.y)
    }

    /// Shift this rectangle's origin by `delta`, preserving its size.
    #[must_use]
    pub const fn translate(self, delta: Point) -> Self {
        Self {
            x: self.x + delta.x,
            y: self.y + delta.y,
            width: self.width,
            height: self.height,
        }
    }
}

impl From<dioxus::html::geometry::PixelsRect> for Rect {
    fn from(r: dioxus::html::geometry::PixelsRect) -> Self {
        Self::new(r.origin.x, r.origin.y, r.size.width, r.size.height)
    }
}

/// Panic-free clamp: NaN bounds leave that side unconstrained, and `min > max`
/// pins to `min`.
pub(crate) fn clamp_axis(v: f64, min: f64, max: f64) -> f64 {
    let lo = if min.is_nan() { f64::NEG_INFINITY } else { min };
    let hi = if max.is_nan() { f64::INFINITY } else { max };
    if lo > hi {
        return if min.is_nan() { v } else { min };
    }
    v.clamp(lo, hi)
}

/// Physical side of a drop zone rectangle (does not mirror under RTL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edge {
    Top,
    Right,
    Bottom,
    Left,
}

impl Edge {
    /// Value rendered in `data-edge` by [`crate::core::components::DropZone`].
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Edge::Top => "top",
            Edge::Right => "right",
            Edge::Bottom => "bottom",
            Edge::Left => "left",
        }
    }
}

impl AsRef<str> for Edge {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for Edge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Candidate edges for [`edge_of`], named by item stacking direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum EdgeSet {
    /// All four edges.
    #[default]
    All,
    /// Top and bottom only - items stacked vertically.
    Vertical,
    /// Left and right only - items flowing horizontally.
    Horizontal,
}

/// Nearest allowed edge of `rect` to `point`.
///
/// Clamps `point` into `rect` first so out-of-range coordinates and degenerate
/// rects still resolve. Ties break in order: `Top`, `Bottom`, `Left`, `Right`.
#[must_use]
pub fn edge_of(point: Point, rect: Rect, edges: EdgeSet) -> Edge {
    let w = rect.width.max(0.0);
    let h = rect.height.max(0.0);
    let x = (point.x - rect.x).clamp(0.0, w);
    let y = (point.y - rect.y).clamp(0.0, h);
    let top = (Edge::Top, y);
    let bottom = (Edge::Bottom, h - y);
    let left = (Edge::Left, x);
    let right = (Edge::Right, w - x);

    let pick = |first: (Edge, f64), rest: &[(Edge, f64)]| -> Edge {
        let mut best = first;
        for &candidate in rest {
            if candidate.1 < best.1 {
                best = candidate;
            }
        }
        best.0
    };

    match edges {
        EdgeSet::All => pick(top, &[bottom, left, right]),
        EdgeSet::Vertical => pick(top, &[bottom]),
        EdgeSet::Horizontal => pick(left, &[right]),
    }
}

/// Horizontal layout direction for keyboard navigation and spatial zone order
/// (`ArrowRight` ascends under RTL, rows sort right-to-left).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Direction {
    /// Left-to-right (the default).
    #[default]
    Ltr,
    /// Right-to-left (Arabic, Hebrew, ...).
    Rtl,
}

/// How the current drag is being driven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DragMode {
    /// Pointer-event driven drag carrying the active [`PointerKind`].
    Pointer(PointerKind),
    /// Keyboard-driven drag (Space/Enter to pick up, arrows to navigate).
    Keyboard,
}

impl Default for DragMode {
    fn default() -> Self {
        Self::Pointer(PointerKind::Mouse)
    }
}

impl DragMode {
    #[must_use]
    pub const fn is_pointer(self) -> bool {
        matches!(self, Self::Pointer(_))
    }

    #[must_use]
    pub const fn is_keyboard(self) -> bool {
        matches!(self, Self::Keyboard)
    }

    /// Pointer device when this is a [`Self::Pointer`] drag, or `None` for keyboard drags.
    #[must_use]
    pub const fn pointer_kind(self) -> Option<PointerKind> {
        match self {
            Self::Pointer(kind) => Some(kind),
            Self::Keyboard => None,
        }
    }
}

/// Pointer device driving a pointer drag. Use [`Self::implicitly_captured`]
/// when deciding whether host-side input bridging is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum PointerKind {
    /// Mouse, or any unrecognized device (safe default for host bridging).
    #[default]
    Mouse,
    /// A touch contact; implicitly captured by the browser.
    Touch,
    /// Pen/stylus (not implicitly captured; bridged like `Mouse`).
    Pen,
}

impl PointerKind {
    /// Map a DOM `pointerType` string (`"touch"`, `"pen"`, else `Mouse`).
    #[must_use]
    pub fn from_pointer_type(pointer_type: &str) -> Self {
        match pointer_type {
            "touch" => Self::Touch,
            "pen" => Self::Pen,
            _ => Self::Mouse,
        }
    }

    /// Whether the browser implicitly captures this pointer (true for `Touch`),
    /// meaning host-side bridging should not forward it.
    #[must_use]
    pub const fn implicitly_captured(self) -> bool {
        matches!(self, Self::Touch)
    }
}

impl From<&str> for PointerKind {
    fn from(pointer_type: &str) -> Self {
        Self::from_pointer_type(pointer_type)
    }
}

/// Touch/pen promotion policy for scrollable vs non-scrolling surfaces (mice
/// always use plain travel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum TouchSense {
    /// Sets `touch-action: pan-y`; promotes on a 250 ms hold or sideways pull,
    /// letting vertical swipes scroll.
    #[default]
    Auto,
    /// Sets `touch-action: none`; promotes on any travel past threshold (for
    /// non-scrolling surfaces like canvases).
    Immediate,
}

/// The visual/semantic effect of a drop, mirroring the HTML5
/// `dropEffect`/`effectAllowed` vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum DropEffect {
    #[default]
    Move,
    Copy,
    Link,
    None,
}

impl DropEffect {
    /// The string the native `DataTransfer` API expects.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            DropEffect::Move => "move",
            DropEffect::Copy => "copy",
            DropEffect::Link => "link",
            DropEffect::None => "none",
        }
    }
}

impl AsRef<str> for DropEffect {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for DropEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Resolve drop effect from modifier keys: Ctrl/Cmd -> `Copy`, Alt -> `Link`,
/// else `base`. `DropEffect::None` is never overridden.
#[must_use]
pub fn effective_effect(base: DropEffect, modifiers: dioxus::prelude::Modifiers) -> DropEffect {
    use dioxus::prelude::Modifiers;
    if base == DropEffect::None {
        return base;
    }
    if modifiers.contains(Modifiers::CONTROL) || modifiers.contains(Modifiers::META) {
        DropEffect::Copy
    } else if modifiers.contains(Modifiers::ALT) {
        DropEffect::Link
    } else {
        base
    }
}

/// Everything a consumer needs to know about a completed drop.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DropOutcome<T> {
    /// The payload that was being dragged.
    pub payload: T,
    /// The zone the drag originated from, if the `Draggable` declared one.
    pub source: Option<ZoneId>,
    /// The drag's identity, as the zone's `accepts` filter saw it in
    /// [`DropQuery::drag_id`](crate::core::DropQuery::drag_id).
    pub drag_id: Option<DragId>,
    /// The zone that received the drop.
    pub to: ZoneId,
    /// The resolved effect: the drag's base effect with any modifier keys
    /// applied at release. Keyboard drops carry the base effect unchanged.
    pub effect: DropEffect,
    /// Which input path produced this completed drop.
    pub mode: DragMode,
    /// Pointer position in client (viewport) coordinates at drop time.
    pub client: Point,
    /// Pointer position relative to the drop zone's element.
    pub element: Point,
    /// Pickup offset inside the dragged element (`element - grab` gives its
    /// landing top-left; zero for keyboard drops).
    pub grab: Point,
    /// Nearest zone edge at release (see [`edge_of`]); `Some` only for pointer
    /// drops on zones with `edge` enabled.
    pub edge: Option<Edge>,
}

impl<T> DropOutcome<T> {
    #[must_use]
    pub const fn new(payload: T, to: ZoneId) -> Self {
        Self {
            payload,
            source: None,
            drag_id: None,
            to,
            effect: DropEffect::Move,
            mode: DragMode::Pointer(PointerKind::Mouse),
            client: Point::new(0.0, 0.0),
            element: Point::new(0.0, 0.0),
            grab: Point::new(0.0, 0.0),
            edge: None,
        }
    }

    #[must_use]
    pub const fn with_source(mut self, source: Option<ZoneId>) -> Self {
        self.source = source;
        self
    }

    #[must_use]
    pub const fn with_drag_id(mut self, drag_id: Option<DragId>) -> Self {
        self.drag_id = drag_id;
        self
    }

    #[must_use]
    pub const fn with_effect(mut self, effect: DropEffect) -> Self {
        self.effect = effect;
        self
    }

    #[must_use]
    pub const fn with_mode(mut self, mode: DragMode) -> Self {
        self.mode = mode;
        self
    }

    #[must_use]
    pub const fn with_client(mut self, client: Point) -> Self {
        self.client = client;
        self
    }

    #[must_use]
    pub const fn with_element(mut self, element: Point) -> Self {
        self.element = element;
        self
    }

    #[must_use]
    pub const fn with_grab(mut self, grab: Point) -> Self {
        self.grab = grab;
        self
    }

    #[must_use]
    pub const fn with_edge(mut self, edge: Option<Edge>) -> Self {
        self.edge = edge;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::prelude::Modifiers;

    #[test]
    fn drag_session_ids_are_fresh_for_each_gesture() {
        let first = DragSessionId::auto();
        let second = DragSessionId::auto();

        assert_ne!(first, second);
        assert!(second.as_u64() > first.as_u64());
    }

    #[test]
    fn pointer_kind_maps_dom_pointer_types() {
        assert_eq!(PointerKind::from_pointer_type("mouse"), PointerKind::Mouse);
        assert_eq!(PointerKind::from_pointer_type("touch"), PointerKind::Touch);
        assert_eq!(PointerKind::from_pointer_type("pen"), PointerKind::Pen);
        assert_eq!(PointerKind::from_pointer_type(""), PointerKind::Mouse);
        assert_eq!(
            PointerKind::from_pointer_type("gamepad"),
            PointerKind::Mouse
        );
        assert_eq!(PointerKind::from("touch"), PointerKind::Touch);
        assert!(PointerKind::Touch.implicitly_captured());
        assert!(!PointerKind::Mouse.implicitly_captured());
        assert!(!PointerKind::Pen.implicitly_captured());
        assert_eq!(PointerKind::default(), PointerKind::Mouse);
    }

    #[test]
    fn drag_mode_embeds_pointer_kind() {
        assert_eq!(DragMode::default().pointer_kind(), Some(PointerKind::Mouse));
        assert_eq!(DragMode::Keyboard.pointer_kind(), None);
        assert!(DragMode::Pointer(PointerKind::Touch).is_pointer());
        assert!(DragMode::Keyboard.is_keyboard());
    }

    #[test]
    fn scale_factor_sanitizes_invalid_values() {
        assert_eq!(ScaleFactor::new(2.0).get(), 2.0);
        assert_eq!(ScaleFactor::new(0.0), ScaleFactor::ONE);
        assert_eq!(ScaleFactor::new(-1.5), ScaleFactor::ONE);
        assert_eq!(ScaleFactor::new(f64::NAN), ScaleFactor::ONE);
        assert_eq!(ScaleFactor::try_new(f64::INFINITY), None);
    }

    #[test]
    fn modifier_effects_follow_convention() {
        assert_eq!(
            effective_effect(DropEffect::Move, Modifiers::empty()),
            DropEffect::Move
        );
        assert_eq!(
            effective_effect(DropEffect::Move, Modifiers::CONTROL),
            DropEffect::Copy
        );
        assert_eq!(
            effective_effect(DropEffect::Move, Modifiers::META),
            DropEffect::Copy
        );
        assert_eq!(
            effective_effect(DropEffect::Move, Modifiers::ALT),
            DropEffect::Link
        );
        assert_eq!(
            effective_effect(DropEffect::Move, Modifiers::CONTROL | Modifiers::ALT),
            DropEffect::Copy
        );
        assert_eq!(
            effective_effect(DropEffect::None, Modifiers::CONTROL),
            DropEffect::None
        );
    }

    #[test]
    fn edge_of_picks_the_nearest_allowed_edge() {
        let r = Rect::new(100.0, 50.0, 200.0, 40.0);
        assert_eq!(edge_of(Point::new(200.0, 55.0), r, EdgeSet::All), Edge::Top);
        assert_eq!(
            edge_of(Point::new(200.0, 85.0), r, EdgeSet::All),
            Edge::Bottom
        );
        assert_eq!(
            edge_of(Point::new(103.0, 70.0), r, EdgeSet::All),
            Edge::Left
        );
        assert_eq!(
            edge_of(Point::new(297.0, 70.0), r, EdgeSet::All),
            Edge::Right
        );
    }

    #[test]
    fn edge_of_respects_the_edge_set() {
        let r = Rect::new(0.0, 0.0, 300.0, 40.0);
        assert_eq!(edge_of(Point::new(4.0, 15.0), r, EdgeSet::All), Edge::Left);
        assert_eq!(
            edge_of(Point::new(4.0, 15.0), r, EdgeSet::Vertical),
            Edge::Top
        );
        assert_eq!(
            edge_of(Point::new(4.0, 25.0), r, EdgeSet::Vertical),
            Edge::Bottom
        );
        assert_eq!(
            edge_of(Point::new(100.0, 39.0), r, EdgeSet::Horizontal),
            Edge::Left
        );
    }

    #[test]
    fn edge_of_clamps_and_breaks_ties_toward_top_then_left() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(edge_of(Point::new(50.0, 50.0), r, EdgeSet::All), Edge::Top);
        assert_eq!(
            edge_of(Point::new(50.0, 50.0), r, EdgeSet::Horizontal),
            Edge::Left
        );
        assert_eq!(
            edge_of(Point::new(-30.0, 50.0), r, EdgeSet::All),
            Edge::Left
        );
        assert_eq!(
            edge_of(Point::new(50.0, 500.0), r, EdgeSet::Vertical),
            Edge::Bottom
        );
        assert_eq!(
            edge_of(
                Point::new(0.0, 0.0),
                Rect::new(0.0, 0.0, -5.0, 0.0),
                EdgeSet::All
            ),
            Edge::Top
        );
    }

    #[test]
    fn edge_strings_match_the_attribute_contract() {
        assert_eq!(Edge::Top.as_str(), "top");
        assert_eq!(Edge::Right.as_str(), "right");
        assert_eq!(Edge::Bottom.as_str(), "bottom");
        assert_eq!(Edge::Left.as_str(), "left");
        assert_eq!(Edge::Top.to_string(), "top");
    }

    #[test]
    fn rect_contains_and_center() {
        let r = Rect::new(10.0, 10.0, 100.0, 50.0);
        assert!(r.contains(Point::new(10.0, 10.0)));
        assert!(r.contains(Point::new(110.0, 60.0)));
        assert!(!r.contains(Point::new(111.0, 30.0)));
        assert_eq!(r.center(), Point::new(60.0, 35.0));
    }

    #[test]
    fn auto_ids_stay_above_the_explicit_range() {
        for _ in 0..64 {
            let zone = ZoneId::auto();
            let drag = DragId::auto();
            assert!(zone.as_u64() >= super::AUTO_ID_BASE);
            assert!(drag.as_u64() >= super::AUTO_ID_BASE);
            assert!(zone.is_auto());
            assert!(drag.is_auto());
        }
    }

    #[test]
    fn zone_and_drag_ids_enforce_disjoint_explicit_and_auto_spaces() {
        let z0 = ZoneId::new(0);
        let zmax = ZoneId::new(u32::MAX);
        assert_eq!(z0.as_u64(), 0);
        assert_eq!(zmax.as_u64(), u32::MAX as u64);
        assert!(!z0.is_auto());
        assert!(!zmax.is_auto());
        assert_eq!(ZoneId::from(42u32), ZoneId::new(42));
        assert_eq!(ZoneId::try_new(0), Some(z0));
        assert_eq!(ZoneId::try_new(u32::MAX as u64), Some(zmax));
        assert_eq!(ZoneId::try_new(1u64 << 32), None);
        assert_eq!(ZoneId::try_new(u64::MAX), None);
        assert_eq!(format!("{}", ZoneId::new(7)), "7");

        let d0 = DragId::new(0);
        let dmax = DragId::new(u32::MAX);
        assert_eq!(d0.as_u64(), 0);
        assert_eq!(dmax.as_u64(), u32::MAX as u64);
        assert!(!d0.is_auto());
        assert!(!dmax.is_auto());
        assert_eq!(DragId::from(42u32), DragId::new(42));
        assert_eq!(DragId::try_new(0), Some(d0));
        assert_eq!(DragId::try_new(u32::MAX as u64), Some(dmax));
        assert_eq!(DragId::try_new(1u64 << 32), None);
        assert_eq!(DragId::try_new(u64::MAX), None);
        assert_eq!(format!("{}", DragId::new(9)), "9");

        let za = ZoneId::auto();
        let zb = ZoneId::auto();
        let da = DragId::auto();
        let db = DragId::auto();
        assert!(za.is_auto());
        assert!(da.is_auto());
        assert_ne!(za, zb);
        assert_ne!(da, db);
        assert_ne!(za, zmax);
        assert_ne!(da, dmax);
        assert!(za.as_u64() > zmax.as_u64());
        assert!(da.as_u64() > dmax.as_u64());
    }

    #[test]
    fn dnd_payload_and_element_tag_basics() {
        fn assert_payload<T: DndPayload>() {}
        assert_payload::<u32>();
        assert_payload::<String>();
        assert_eq!(ElementTag::default(), ElementTag::Div);
    }
}
