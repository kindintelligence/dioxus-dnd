#![doc = include_str!("../docs/api/canvas.md")]

use dioxus::prelude::*;

use crate::core::hooks::is_zone_over;
use crate::core::types::clamp_axis;
use crate::core::{
    screen_delta_to_world, screen_to_world, use_dnd, use_joined_window, use_parent_zone,
    use_zone_id, use_zone_registry, CanvasViewport, DragMode, DropEffect, DropEffects, DropOutcome,
    DropQuery, ParentZone, Point, Rect, Size, ZoneId,
};

/// A payload dropped at a position on the canvas.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CanvasDrop<T> {
    pub payload: T,
    /// Top-left position for the dropped element, relative to the canvas -
    /// already corrected for grab offset, snapping, and bounds. In world
    /// units when the zone has a `viewport`.
    pub position: Point,
    /// The raw pointer position relative to the canvas, untouched (in world
    /// units when the zone has a `viewport`).
    pub pointer: Point,
}

impl<T> CanvasDrop<T> {
    #[must_use]
    pub const fn new(payload: T, position: Point, pointer: Point) -> Self {
        Self {
            payload,
            position,
            pointer,
        }
    }
}

/// Result of resolving a canvas drop through a [`CanvasViewport`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasPlacement {
    /// Raw pointer position in world units.
    pub pointer: Point,
    /// Corrected top-left placement in world units (after grab offset, snap, and bounds).
    pub position: Point,
}

impl CanvasPlacement {
    #[must_use]
    pub const fn new(pointer: Point, position: Point) -> Self {
        Self { pointer, position }
    }
}

/// Snap positions to a grid (square via [`SnapGrid::new`] or rectangular via [`SnapGrid::xy`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapGrid {
    pub x: f64,
    pub y: f64,
}

impl SnapGrid {
    /// Square snap grid with equal horizontal and vertical step.
    #[must_use]
    pub const fn new(step: f64) -> Self {
        Self { x: step, y: step }
    }

    /// Rectangular snap grid with independent horizontal and vertical steps.
    #[must_use]
    pub const fn xy(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub fn snap(&self, p: Point) -> Point {
        let snap_axis = |v: f64, step: f64| {
            if !step.is_finite() || step <= 0.0 {
                v
            } else {
                (v / step).round() * step
            }
        };
        Point::new(snap_axis(p.x, self.x), snap_axis(p.y, self.y))
    }
}

/// Where a keyboard-driven canvas drop should place its pointer.
///
/// Pointer drops use their event geometry. This policy is only applied when
/// the completed drop came from keyboard interaction.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum CanvasKeyboardPlacement {
    /// Use the selected zone geometry supplied by core keyboard navigation.
    #[default]
    Center,
    /// Place at the canvas origin.
    Origin,
    /// Place at a fixed canvas-local point.
    Fixed(Point),
}

/// Clamp top-left drop positions into `0..=width` x `0..=height`.
///
/// Does not account for the element's own size; use [`Bounds::clamp_item`] or
/// [`Bounds::clamp_rect`] to keep the whole element inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub width: f64,
    pub height: f64,
}

impl Bounds {
    #[must_use]
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    #[must_use]
    pub fn clamp(&self, p: Point) -> Point {
        Point::new(
            clamp_axis(p.x, 0.0, self.width),
            clamp_axis(p.y, 0.0, self.height),
        )
    }

    /// Clamp a top-left position so an item of `size` stays fully inside these
    /// bounds. If the item is larger than the bounds on an axis, that axis pins
    /// to zero.
    #[must_use]
    pub fn clamp_item(&self, p: Point, size: Size) -> Point {
        let width = size.width.max(0.0);
        let height = size.height.max(0.0);
        Point::new(
            clamp_axis(p.x, 0.0, self.width - width),
            clamp_axis(p.y, 0.0, self.height - height),
        )
    }

    /// Clamp a rectangle by moving its top-left corner so the whole rectangle
    /// stays inside these bounds. The returned point is the corrected
    /// top-left.
    #[must_use]
    pub fn clamp_rect(&self, rect: Rect) -> Point {
        self.clamp_item(rect.origin(), rect.size())
    }
}

/// Convert a viewport/client point to canvas-local coordinates.
#[must_use]
pub fn client_to_canvas(client: Point, canvas_rect: Rect) -> Point {
    client - canvas_rect.origin()
}

/// Convert a canvas-local point to viewport/client coordinates.
#[must_use]
pub fn canvas_to_client(point: Point, canvas_rect: Rect) -> Point {
    point + canvas_rect.origin()
}

/// Compute the corrected top-left canvas placement from a raw canvas-relative
/// pointer position and grab offset, then apply optional snap and bounds.
#[must_use]
pub fn canvas_position(
    pointer: Point,
    grab: Point,
    snap: Option<SnapGrid>,
    bounds: Option<Bounds>,
) -> Point {
    let mut position = pointer - grab;
    if let Some(g) = snap {
        position = g.snap(position);
    }
    if let Some(b) = bounds {
        position = b.clamp(position);
    }
    position
}

/// [`canvas_position`] on a panned and zoomed canvas: the canvas-local
/// `pointer` and `grab` offset (screen pixels) are converted through
/// `viewport` first so `snap` and `bounds` apply in world units. Returns the
/// world pointer and the corrected world top-left.
#[must_use]
pub fn canvas_world_position(
    pointer: Point,
    grab: Point,
    viewport: CanvasViewport,
    snap: Option<SnapGrid>,
    bounds: Option<Bounds>,
) -> CanvasPlacement {
    let pointer = screen_to_world(pointer, viewport);
    let grab = screen_delta_to_world(grab, viewport);
    CanvasPlacement::new(pointer, canvas_position(pointer, grab, snap, bounds))
}

/// Resolve the canvas-local pointer for a keyboard drop.
#[must_use]
pub fn canvas_keyboard_pointer(policy: CanvasKeyboardPlacement, element: Point) -> Point {
    match policy {
        CanvasKeyboardPlacement::Center => element,
        CanvasKeyboardPlacement::Origin => Point::default(),
        CanvasKeyboardPlacement::Fixed(point) => point,
    }
}

/// Drop zone reporting canvas-relative (or viewport world) drop positions.
///
/// Uses the shared `DndContext<T>` and `Draggable`'s grab offset. Sets
/// `data-active="true"` while an active drag is in flight and `data-over="true"`
/// when hovered (absent otherwise).
#[component]
pub fn CanvasDropZone<T: Clone + PartialEq + 'static>(
    /// Stable identity; auto-generated if omitted.
    #[props(default)]
    id: Option<ZoneId>,
    /// Snap the corrected position to a grid.
    #[props(default)]
    snap: Option<SnapGrid>,
    /// Clamp the corrected top-left position into these bounds.
    #[props(default)]
    bounds: Option<Bounds>,
    /// The canvas's pan and zoom, when content is drawn through a viewport.
    /// Drop `pointer` and `position` are then reported in world units, and
    /// `snap` and `bounds` apply in world units.
    #[props(default)]
    viewport: Option<CanvasViewport>,
    /// Placement policy for keyboard-driven canvas drops.
    #[props(default)]
    keyboard: CanvasKeyboardPlacement,
    /// Announced to screen readers when a keyboard drag targets the canvas.
    #[props(default)]
    label: Option<String>,
    /// Return `false` to reject a payload (suppresses highlight and drop).
    #[props(default)]
    accepts: Option<Callback<T, bool>>,
    /// Rich acceptance predicate with source, effect, input mode, pointer
    /// kind, and drag identity.
    #[props(default)]
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
    /// Effects this canvas zone supports. Defaults to `DropEffects::ALL`.
    #[props(default = DropEffects::ALL)]
    allowed_effects: DropEffects,
    on_drop: EventHandler<CanvasDrop<T>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let auto_id = use_zone_id();
    let zone_id = id.unwrap_or(auto_id);
    let parent = use_parent_zone();
    rsx! {
        for keyed_zone_id in [zone_id] {
            CanvasDropZoneInstance::<T> {
                key: "{keyed_zone_id.0}",
                zone_id: keyed_zone_id,
                parent,
                snap,
                bounds,
                viewport,
                keyboard,
                label: label.clone(),
                accepts,
                accepts_query,
                allowed_effects,
                on_drop,
                attributes: attributes.clone(),
                {children.clone()}
            }
        }
    }
}

#[component]
fn CanvasDropZoneInstance<T: Clone + PartialEq + 'static>(
    zone_id: ZoneId,
    parent: Option<ZoneId>,
    snap: Option<SnapGrid>,
    bounds: Option<Bounds>,
    viewport: Option<CanvasViewport>,
    keyboard: CanvasKeyboardPlacement,
    label: Option<String>,
    accepts: Option<Callback<T, bool>>,
    accepts_query: Option<Callback<DropQuery<T>, bool>>,
    allowed_effects: DropEffects,
    on_drop: EventHandler<CanvasDrop<T>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let dnd = use_dnd::<T>();
    let joined = use_joined_window::<T>();
    let registry = use_zone_registry::<T>();

    use_context_provider(|| ParentZone(zone_id));

    let registered_drop = use_callback(move |o: DropOutcome<T>| {
        let pointer = if o.mode == DragMode::Keyboard {
            canvas_keyboard_pointer(keyboard, o.element)
        } else {
            o.element
        };
        let placement = match viewport {
            Some(viewport) => canvas_world_position(pointer, o.grab, viewport, snap, bounds),
            None => CanvasPlacement::new(pointer, canvas_position(pointer, o.grab, snap, bounds)),
        };
        on_drop.call(CanvasDrop::new(
            o.payload,
            placement.position,
            placement.pointer,
        ));
    });
    let registration = crate::core::hooks::use_registered_zone(
        registry,
        zone_id,
        parent,
        label,
        registered_drop,
        accepts,
        crate::core::registry::ZonePolicy {
            accepts_query,
            allowed_effects,
            edge: None,
        },
    );
    let dragging = dnd.dragging();
    let active = if dragging {
        let proposed = dnd.proposed_effect();
        if proposed != DropEffect::None && allowed_effects.negotiate(proposed).is_some() {
            match dnd.payload() {
                Some(payload) => match (accepts, accepts_query) {
                    (Some(cb), Some(qcb)) => {
                        cb.call(payload.clone())
                            && qcb
                                .call(crate::core::components::drop_query(&dnd, payload, proposed))
                    }
                    (Some(cb), None) => cb.call(payload),
                    (None, Some(qcb)) => {
                        qcb.call(crate::core::components::drop_query(&dnd, payload, proposed))
                    }
                    (None, None) => true,
                },
                None => false,
            }
        } else {
            false
        }
    } else {
        false
    };
    let is_over = active && is_zone_over(&dnd, joined, zone_id);
    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &["data-active", "data-over", "onmounted"],
    );

    rsx! {
        div {
            "data-active": if active { "true" },
            "data-over": if is_over { "true" },
            onmounted: move |evt: Event<MountedData>| {
                crate::core::hooks::mount_and_measure_zone(registry, registration, evt.data());
            },
            ..attributes,
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_and_clamp() {
        let g = SnapGrid::new(10.0);
        let p = g.snap(Point::new(14.9, 15.1));
        assert_eq!((p.x, p.y), (10.0, 20.0));
        assert_eq!(
            SnapGrid::new(0.0).snap(Point::new(3.3, 4.4)),
            Point::new(3.3, 4.4)
        );
        assert_eq!(
            SnapGrid::xy(10.0, 25.0).snap(Point::new(14.9, 15.1)),
            Point::new(10.0, 25.0)
        );

        let b = Bounds::new(100.0, 50.0);
        let p = b.clamp(Point::new(-5.0, 999.0));
        assert_eq!((p.x, p.y), (0.0, 50.0));

        let corrected = Point::new(107.0, 46.0) - Point::new(9.0, 8.0);
        let positioned = b.clamp(g.snap(corrected));
        assert_eq!(positioned, Point::new(100.0, 40.0));
    }

    #[test]
    fn clamp_does_not_panic_on_non_finite_bounds() {
        let b = Bounds::new(f64::NAN, f64::INFINITY);
        let p = b.clamp(Point::new(25.0, 25.0));
        assert_eq!((p.x, p.y), (25.0, 25.0), "unconstrained, unchanged");
        let p = b.clamp(Point::new(-10.0, -10.0));
        assert_eq!((p.x, p.y), (0.0, 0.0), "still floored at the origin");
        let q = b.clamp_item(Point::new(-3.0, 10.0), Size::new(5.0, 5.0));
        assert_eq!(q.x, 0.0);
    }

    #[test]
    fn bounds_can_clamp_whole_items() {
        let b = Bounds::new(100.0, 50.0);

        assert_eq!(
            b.clamp_item(Point::new(90.0, 45.0), Size::new(20.0, 12.0)),
            Point::new(80.0, 38.0)
        );
        assert_eq!(
            b.clamp_rect(Rect::new(-5.0, 60.0, 20.0, 10.0)),
            Point::new(0.0, 40.0)
        );
        assert_eq!(
            b.clamp_item(Point::new(20.0, 20.0), Size::new(150.0, 80.0)),
            Point::new(0.0, 0.0)
        );
    }

    #[test]
    fn coordinate_helpers_convert_between_client_and_canvas() {
        let rect = Rect::new(40.0, 80.0, 320.0, 200.0);
        let client = Point::new(64.0, 128.0);
        let canvas = client_to_canvas(client, rect);

        assert_eq!(canvas, Point::new(24.0, 48.0));
        assert_eq!(canvas_to_client(canvas, rect), client);
    }

    #[test]
    fn canvas_position_applies_grab_snap_then_bounds() {
        let p = canvas_position(
            Point::new(107.0, 46.0),
            Point::new(9.0, 8.0),
            Some(SnapGrid::new(10.0)),
            Some(Bounds::new(100.0, 50.0)),
        );

        assert_eq!(p, Point::new(100.0, 40.0));
    }

    #[test]
    fn a_world_position_snaps_to_the_world_grid() {
        let viewport = CanvasViewport::new(Point::new(100.0, 50.0), 2.0);

        let placement = canvas_world_position(
            Point::new(320.0, 200.0),
            Point::new(20.0, 20.0),
            viewport,
            Some(SnapGrid::new(16.0)),
            None,
        );

        assert_eq!(placement.pointer, Point::new(110.0, 75.0));
        assert_eq!(placement.position, Point::new(96.0, 64.0));
    }

    #[test]
    fn canvas_keyboard_pointer_uses_center_element_by_default() {
        assert_eq!(
            canvas_keyboard_pointer(CanvasKeyboardPlacement::default(), Point::new(40.0, 20.0)),
            Point::new(40.0, 20.0)
        );
    }

    #[test]
    fn canvas_keyboard_pointer_can_use_origin() {
        assert_eq!(
            canvas_keyboard_pointer(CanvasKeyboardPlacement::Origin, Point::new(40.0, 20.0)),
            Point::default()
        );
    }

    #[test]
    fn canvas_keyboard_pointer_can_use_fixed_point() {
        assert_eq!(
            canvas_keyboard_pointer(
                CanvasKeyboardPlacement::Fixed(Point::new(12.0, 18.0)),
                Point::new(40.0, 20.0),
            ),
            Point::new(12.0, 18.0)
        );
    }

    #[test]
    fn item_clamp_composes_after_canvas_position() {
        let top_left = canvas_position(Point::new(156.0, 86.0), Point::new(4.0, 5.0), None, None);
        let constrained = Bounds::new(160.0, 90.0).clamp_item(top_left, Size::new(48.0, 32.0));

        assert_eq!(top_left, Point::new(152.0, 81.0));
        assert_eq!(constrained, Point::new(112.0, 58.0));
    }

    #[test]
    fn snap_grid_ignores_non_finite_and_non_positive_steps() {
        let p = Point::new(14.5, 27.25);
        for step in [0.0, -10.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let snapped = SnapGrid::new(step).snap(p);
            assert_eq!(snapped, p, "step {step} should pass through unchanged");
        }
    }

    #[test]
    fn clamp_item_sanitizes_negative_item_dimensions() {
        let b = Bounds::new(100.0, 50.0);
        assert_eq!(
            b.clamp_item(Point::new(130.0, 80.0), Size::new(-25.0, -15.0)),
            Point::new(100.0, 50.0)
        );
        assert_eq!(
            b.clamp_item(Point::new(130.0, 80.0), Size::new(f64::NAN, f64::NAN)),
            Point::new(100.0, 50.0)
        );
    }

    #[test]
    fn canvas_drop_zone_provides_parent_zone_without_self_parenting() {
        use crate::core::{DndProvider, DropZone, ZoneRegistry};
        use std::cell::RefCell;

        thread_local! {
            static REG: RefCell<Option<ZoneRegistry<u8>>> = const { RefCell::new(None) };
        }

        #[component]
        fn Probe() -> Element {
            let reg = use_zone_registry::<u8>();
            REG.with_borrow_mut(|slot| *slot = Some(reg));
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<u8> {
                    CanvasDropZone::<u8> {
                        id: ZoneId(500),
                        on_drop: move |_| {},
                        DropZone::<u8> {
                            id: ZoneId(501),
                            on_drop: move |_| {},
                            "nested"
                        }
                    }
                    Probe {}
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        // Re-render to verify CanvasDropZoneInstance does not self-parent from its own ParentZone.
        dom.mark_dirty(ScopeId::APP);
        for _ in 0..3 {
            dom.process_events();
            dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        }

        let reg = REG.with_borrow(|slot| slot.expect("registry mounted"));
        let records = dom.in_runtime(|| reg.records());
        let canvas = records
            .iter()
            .find(|r| r.id == ZoneId(500))
            .expect("canvas registered");
        let nested = records
            .iter()
            .find(|r| r.id == ZoneId(501))
            .expect("nested zone registered");

        assert_eq!(canvas.parent, None, "canvas must not become its own parent");
        assert_eq!(
            nested.parent,
            Some(ZoneId(500)),
            "nested DropZone must discover CanvasDropZone as its parent"
        );
    }

    #[test]
    fn canvas_drop_zone_short_circuits_callbacks_when_effect_is_disallowed() {
        use crate::core::{DndContext, DndProvider};
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        thread_local! {
            static CTX: RefCell<Option<DndContext<u8>>> = const { RefCell::new(None) };
        }

        #[component]
        fn Probe() -> Element {
            let ctx = use_dnd::<u8>();
            CTX.with_borrow_mut(|slot| *slot = Some(ctx));
            rsx! {}
        }

        #[derive(Clone, Props)]
        struct ShortCircuitProps {
            calls: Rc<Cell<usize>>,
        }
        impl PartialEq for ShortCircuitProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.calls, &other.calls)
            }
        }

        fn app(props: ShortCircuitProps) -> Element {
            let calls_a = props.calls.clone();
            let calls_b = props.calls.clone();
            rsx! {
                DndProvider::<u8> {
                    CanvasDropZone::<u8> {
                        id: ZoneId(600),
                        allowed_effects: DropEffects::EMPTY,
                        accepts: move |_: u8| {
                            calls_a.set(calls_a.get() + 1);
                            true
                        },
                        accepts_query: move |_: DropQuery<u8>| {
                            calls_b.set(calls_b.get() + 1);
                            true
                        },
                        on_drop: move |_| {},
                        "canvas"
                    }
                    Probe {}
                }
            }
        }

        let calls = Rc::new(Cell::new(0));
        let mut dom = VirtualDom::new_with_props(
            app,
            ShortCircuitProps {
                calls: calls.clone(),
            },
        );
        dom.rebuild_in_place();
        let mut ctx = CTX.with_borrow(|slot| slot.expect("probe mounted"));
        dom.in_runtime(|| {
            ctx.start(
                1,
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        assert_eq!(
            calls.get(),
            0,
            "disallowed effect must skip accepts and accepts_query callbacks"
        );
    }
}
