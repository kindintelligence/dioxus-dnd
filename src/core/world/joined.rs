//! A provider's world membership and the joined-window handle: qualified
//! zone resolution, foreign-window lookup, and overlay presentation.

use crate::core::access::TryAccess;
use std::fmt;

use dioxus::prelude::ReadableExt;

use crate::core::platform::HostWindowToken;
use crate::core::types::{DropEffect, GlobalPoint, Point, ScaleFactor, ZoneId};
use crate::core::DropQuery;

use super::geometry::{WindowGeometry, WindowKey};
use super::state::{set_if_changed, DndWorld, WindowRecord, ZoneLocation};

/// Wrapped `Option` so isolated nested providers shadow an ancestor's world
/// membership instead of inheriting it via `try_use_context`, while tracking
/// the enclosing desktop OS window token so a declarative
/// `dioxus::desktop::Window` child inside a provider still joins the world.
pub(crate) struct WorldMembership<T: Clone + 'static> {
    pub(crate) joined: Option<JoinedWindow<T>>,
    pub(crate) host_window: Option<HostWindowToken>,
}

impl<T: Clone + 'static> WorldMembership<T> {
    pub(crate) fn is_same_window(&self, current_host: Option<HostWindowToken>) -> bool {
        self.host_window == current_host
    }
}

impl<T: Clone + 'static> Copy for WorldMembership<T> {}
impl<T: Clone + 'static> Clone for WorldMembership<T> {
    fn clone(&self) -> Self {
        *self
    }
}

/// Handle to the [`DndWorld`] joined by the enclosing `DndProvider`.
#[non_exhaustive]
pub struct JoinedWindow<T: Clone + 'static> {
    pub world: DndWorld<T>,
    pub key: WindowKey,
    pub geometry: WindowGeometry,
}

impl<T: Clone + 'static> Copy for JoinedWindow<T> {}
impl<T: Clone + 'static> Clone for JoinedWindow<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Clone + 'static> PartialEq for JoinedWindow<T> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.world == other.world
    }
}
impl<T: Clone + 'static> Eq for JoinedWindow<T> {}
impl<T: Clone + 'static> fmt::Debug for JoinedWindow<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinedWindow")
            .field("key", &self.key)
            .field("geometry", &self.geometry)
            .field("world", &self.world)
            .finish()
    }
}

/// Result of resolving a client-px point across the world.
pub(crate) enum WorldHit {
    Zone {
        location: ZoneLocation,
        rejected: Vec<ZoneLocation>,
    },
    /// Inside a joined window, but over no accepting zone.
    Window { rejected: Vec<ZoneLocation> },
    /// Missing geometry or outside all windows; callers fall back to window-local hit-testing.
    Unresolved,
}

/// Lifecycle phase governing which window presents the floating drag overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayPhase {
    Dragging,
    Settling,
}

/// Whether the floating drag overlay scales grab/size to match the source
/// window's DPI across monitors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OverlayScaling {
    MatchSource,
    Unscaled,
}

/// Computed overlay placement in the presenting window's client CSS px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OverlayPresentation {
    pub(crate) top_left: Point,
    pub(crate) scale: ScaleFactor,
}

impl<T: Clone + 'static> JoinedWindow<T> {
    /// Project a client-px point from this window into global desktop coordinates
    /// and update the world's shared `global_pointer` without hit-testing zones.
    pub(crate) fn sync_global_pointer(&self, client: Point) {
        if let Some(global) = self.geometry.to_global(client) {
            set_if_changed(self.world.global_pointer, Some(global));
            self.world.sync_presenting_window(Some(global));
        }
    }

    /// Resolve `client` to a `WorldHit` across the joined windows.
    /// Builds the `DropQuery` lazily, so unconditional zones never clone `T`.
    pub(crate) fn zone_under_query_lazy(
        &self,
        client: Point,
        proposed: DropEffect,
        make_query: impl FnMut() -> Option<DropQuery<T>>,
    ) -> WorldHit {
        let Some(global) = self.geometry.to_global(client) else {
            return WorldHit::Unresolved;
        };
        set_if_changed(self.world.global_pointer, Some(global));
        self.world.sync_presenting_window(Some(global));
        let Some((rec, local)) = self.world.resolve_global(global) else {
            return WorldHit::Unresolved;
        };
        let current = self
            .world
            .over_location_peek()
            .filter(|location| location.window == rec.key)
            .map(|location| location.zone);
        let resolution = rec.registry.resolve_hover_and_rejected_lazy(
            local,
            self.world.active_rect_in(rec, local),
            current,
            proposed,
            make_query,
        );
        let rejected = resolution
            .rejected
            .into_iter()
            .map(|zone| ZoneLocation {
                window: rec.key,
                zone,
            })
            .collect();
        match resolution.hit {
            Some(hit) => WorldHit::Zone {
                location: ZoneLocation {
                    window: rec.key,
                    zone: hit.zone,
                },
                rejected,
            },
            None => WorldHit::Window { rejected },
        }
    }

    /// Qualify one of this window's local zone ids for world state.
    #[must_use]
    pub fn location(&self, zone: ZoneId) -> ZoneLocation {
        ZoneLocation {
            window: self.key,
            zone,
        }
    }

    /// Set world-qualified hover; prefer over `DndContext::enter` in custom world sources.
    pub fn enter(&self, location: ZoneLocation) {
        self.world.enter_location(location);
    }

    /// Clear both the world-qualified hover and the context's `over` zone.
    pub fn clear_hover(&self) {
        self.world.clear_hover();
    }

    /// Whether this exact window/zone pair owns the world hover.
    #[must_use]
    pub fn is_over(&self, zone: ZoneId) -> bool {
        self.world.over_location() == Some(self.location(zone))
    }

    /// Record window-qualified zones currently rejecting a hovered drag.
    pub(crate) fn set_rejected_locations(&self, locations: Vec<ZoneLocation>) {
        self.world.set_rejected_locations(locations);
    }

    /// Whether this exact window/zone pair is currently rejecting a hovered drag.
    #[must_use]
    pub fn is_rejected(&self, zone: ZoneId) -> bool {
        if !self.world.ctx.dragging() {
            return false;
        }
        if !self.world.ctx.is_rejected_over(zone) {
            return false;
        }
        self.world
            .rejected_locations
            .try_read()
            .while_alive()
            .is_some_and(|locations| locations.contains(&self.location(zone)))
    }

    /// Active pointer in this window's client CSS px. Falls back to the
    /// context-local pointer in the origin window if geometry disappears.
    #[must_use]
    pub fn local_pointer(&self) -> Option<Point> {
        if let Some(local) = self
            .world
            .global_pointer()
            .and_then(|global| self.geometry.to_client(global))
        {
            return Some(local);
        }
        (self.world.origin_window() == Some(self.key)).then(|| self.world.ctx.pointer())
    }

    pub(crate) fn local_pointer_peek(&self) -> Option<Point> {
        if let Some(local) = self
            .world
            .global_pointer_peek()
            .and_then(|global| self.geometry.to_client(global))
        {
            return Some(local);
        }
        (self.world.origin_window_peek() == Some(self.key)).then(|| self.world.ctx.pointer_peek())
    }

    /// Resolve a client-px point to a *foreign* window and its client-px point, or `None` for this window.
    pub(crate) fn foreign_window_under(&self, client: Point) -> Option<(WindowRecord<T>, Point)> {
        let global = self.geometry.to_global(client)?;
        let (rec, local) = self.world.resolve_global(global)?;
        (rec.key != self.key).then_some((rec, local))
    }

    /// Whether this window is currently elected to present the floating overlay.
    /// Subscribes only to coarse presenter ownership so intra-window pointer
    /// moves and settle rect retargets never wake non-presenting sibling windows.
    pub(crate) fn is_presenting_overlay(&self, phase: OverlayPhase) -> bool {
        match phase {
            OverlayPhase::Settling => self.world.settle_token(self.key).is_some(),
            OverlayPhase::Dragging => {
                if let Some(presenter) = self
                    .world
                    .presenting_window
                    .try_read()
                    .while_alive()
                    .and_then(|value| *value)
                {
                    return presenter == self.key;
                }
                match self.world.active_phase_read() {
                    Some(phase) => phase.origin() == self.key,
                    None => true,
                }
            }
        }
    }

    /// Compute overlay placement if this window presents the ghost this frame,
    /// or `None` if another window presents it.
    /// When `scaling` is [`OverlayScaling::MatchSource`], both size and grab
    /// offset scale by `origin_scale.ratio(own_scale)`; otherwise scale is
    /// [`ScaleFactor::ONE`] and `grab` is unscaled.
    pub(crate) fn present_overlay(
        &self,
        pointer: Point,
        grab: Point,
        phase: OverlayPhase,
        scaling: OverlayScaling,
    ) -> Option<OverlayPresentation> {
        let raw = pointer - grab;
        let Some(active) = self.world.active_phase() else {
            // Unregistered custom source: fall back to raw anchoring.
            return Some(OverlayPresentation {
                top_left: raw,
                scale: ScaleFactor::ONE,
            });
        };
        let origin_key = active.origin();
        let origin = self.world.record(origin_key);
        let origin_scale = origin
            .map(|record| record.geometry.scale())
            .unwrap_or_else(|| active.origin_scale());
        let pointer_global = origin
            .and_then(|record| record.geometry.to_global(pointer))
            .or_else(|| self.world.global_pointer());
        let Some(pointer_global) = pointer_global else {
            // Origin geometry unknown: only the origin window can place it.
            return (self.key == origin_key).then_some(OverlayPresentation {
                top_left: raw,
                scale: ScaleFactor::ONE,
            });
        };
        let presenting = match phase {
            OverlayPhase::Settling => self.world.settling_in()?,
            OverlayPhase::Dragging => {
                let hit_global = if origin.is_none() {
                    self.world.global_pointer().unwrap_or(pointer_global)
                } else {
                    pointer_global
                };
                self.world
                    .window_under(hit_global)
                    .map(|r| r.key)
                    .unwrap_or(origin_key)
            }
        };
        if presenting != self.key {
            return None;
        }
        let own_scale = self.geometry.scale();
        match scaling {
            OverlayScaling::MatchSource => {
                let global_anchor = origin
                    .and_then(|record| record.geometry.to_global(raw))
                    .unwrap_or_else(|| {
                        GlobalPoint::new(
                            pointer_global.x - grab.x * origin_scale.get(),
                            pointer_global.y - grab.y * origin_scale.get(),
                        )
                    });
                match self.geometry.to_client(global_anchor) {
                    Some(local) => Some(OverlayPresentation {
                        top_left: local,
                        scale: origin_scale.ratio(own_scale),
                    }),
                    None => (self.key == origin_key).then_some(OverlayPresentation {
                        top_left: raw,
                        scale: ScaleFactor::ONE,
                    }),
                }
            }
            OverlayScaling::Unscaled => match self.geometry.to_client(pointer_global) {
                Some(local_pointer) => Some(OverlayPresentation {
                    top_left: local_pointer - grab,
                    scale: ScaleFactor::ONE,
                }),
                None => (self.key == origin_key).then_some(OverlayPresentation {
                    top_left: raw,
                    scale: ScaleFactor::ONE,
                }),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::core::DragStart;
    use dioxus::prelude::*;

    use super::*;
    use crate::core::hooks::{use_dnd_provider, SettleFlag};
    use crate::core::registry::ZoneRegistry;
    use crate::core::types::{DragMode, Rect, ScaleFactor, Size};
    use crate::test::harness::TestDom;

    #[test]
    fn present_overlay_with_scaling_anchors_scaled_and_unscaled_ghosts_across_mixed_dpi() {
        let mut dom = TestDom::new(|| {
            let world = use_hook(DndWorld::<String>::new);
            use_dnd_provider::<String>();
            let settle = use_context::<SettleFlag<String>>();
            let geom_a = use_hook(WindowGeometry::new);
            let geom_b = use_hook(WindowGeometry::new);
            let reg_a = use_hook(ZoneRegistry::<String>::new);
            let reg_b = use_hook(ZoneRegistry::<String>::new);
            let noop = use_callback(|_: ()| {});
            let key_a = use_hook(|| world.join(geom_a, reg_a, settle, noop).unwrap().0);
            let key_b = use_hook(|| world.join(geom_b, reg_b, settle, noop).unwrap().0);

            // 1x origin -> 2x destination.
            geom_a.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(800.0, 600.0),
                ScaleFactor::new(1.0),
            );
            geom_b.set(
                GlobalPoint::new(1000.0, 0.0),
                Size::new(800.0, 600.0),
                ScaleFactor::new(2.0),
            );

            let joined_a = JoinedWindow {
                world,
                key: key_a,
                geometry: geom_a,
            };
            let joined_b = JoinedWindow {
                world,
                key: key_b,
                geometry: geom_b,
            };

            let mut ctx = world.context();
            let grab = Point::new(20.0, 10.0);
            ctx.start(
                DragStart::new("card".to_string(), Point::new(1200.0, 200.0))
                    .with_grab(grab)
                    .with_mode(DragMode::default()),
            );
            world.begin_from(key_a);

            // Global (1200, 200) -> B-local pointer (100, 100), scale ratio 0.5.
            assert!(!joined_a.is_presenting_overlay(OverlayPhase::Dragging));
            assert!(joined_b.is_presenting_overlay(OverlayPhase::Dragging));
            assert_eq!(
                joined_a.present_overlay(
                    Point::new(1200.0, 200.0),
                    grab,
                    OverlayPhase::Dragging,
                    OverlayScaling::MatchSource,
                ),
                None
            );
            // MatchSource: grab scaled by 0.5 -> (10, 5) -> anchor (90, 95).
            assert_eq!(
                joined_b.present_overlay(
                    Point::new(1200.0, 200.0),
                    grab,
                    OverlayPhase::Dragging,
                    OverlayScaling::MatchSource,
                ),
                Some(OverlayPresentation {
                    top_left: Point::new(90.0, 95.0),
                    scale: ScaleFactor::new(0.5),
                })
            );
            // Unscaled: ghost anchors at local_pointer - grab = (80, 90).
            assert_eq!(
                joined_b.present_overlay(
                    Point::new(1200.0, 200.0),
                    grab,
                    OverlayPhase::Dragging,
                    OverlayScaling::Unscaled,
                ),
                Some(OverlayPresentation {
                    top_left: Point::new(80.0, 90.0),
                    scale: ScaleFactor::ONE,
                })
            );

            // Reverse DPI: 2x origin -> 1x destination.
            geom_a.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(800.0, 600.0),
                ScaleFactor::new(2.0),
            );
            geom_b.set(
                GlobalPoint::new(1000.0, 0.0),
                Size::new(800.0, 600.0),
                ScaleFactor::new(1.0),
            );
            world.begin_from(key_a);
            // Origin client (600, 100) -> global (1200, 200) -> B-local (200, 200).
            assert_eq!(
                joined_b.present_overlay(
                    Point::new(600.0, 100.0),
                    grab,
                    OverlayPhase::Dragging,
                    OverlayScaling::MatchSource,
                ),
                Some(OverlayPresentation {
                    top_left: Point::new(160.0, 180.0),
                    scale: ScaleFactor::new(2.0),
                })
            );
            assert_eq!(
                joined_b.present_overlay(
                    Point::new(600.0, 100.0),
                    grab,
                    OverlayPhase::Dragging,
                    OverlayScaling::Unscaled,
                ),
                Some(OverlayPresentation {
                    top_left: Point::new(180.0, 190.0),
                    scale: ScaleFactor::ONE,
                })
            );

            // Settle after origin closes: snapshotted global_pointer + origin_scale drive both modes.
            world.track_global(GlobalPoint::new(1200.0, 200.0));
            world.claim_settle(key_b);
            assert!(ctx
                .take_settling(Rect::new(50.0, 50.0, 100.0, 100.0))
                .is_some());
            assert!(!joined_a.is_presenting_overlay(OverlayPhase::Settling));
            assert!(joined_b.is_presenting_overlay(OverlayPhase::Settling));
            world.leave(key_a);
            assert_eq!(
                joined_b.present_overlay(
                    Point::new(600.0, 100.0),
                    grab,
                    OverlayPhase::Settling,
                    OverlayScaling::MatchSource,
                ),
                Some(OverlayPresentation {
                    top_left: Point::new(160.0, 180.0),
                    scale: ScaleFactor::new(2.0),
                })
            );
            assert_eq!(
                joined_b.present_overlay(
                    Point::new(600.0, 100.0),
                    grab,
                    OverlayPhase::Settling,
                    OverlayScaling::Unscaled,
                ),
                Some(OverlayPresentation {
                    top_left: Point::new(180.0, 190.0),
                    scale: ScaleFactor::ONE,
                })
            );
            assert!(world.finish_settle_from(key_b));
            rsx! {}
        });
        dom.rebuild_in_place();
    }

    #[test]
    fn nested_provider_isolates_within_same_window_but_joins_across_distinct_host_window() {
        use std::cell::RefCell;
        use std::rc::Rc;

        use crate::core::world::{use_dnd_world, use_joined_window};

        #[derive(Default, PartialEq)]
        struct Observed {
            outer: Option<JoinedWindow<u8>>,
            same_window_nested: Option<JoinedWindow<u8>>,
            portal_without_feed: Option<JoinedWindow<u8>>,
            portal_with_feed: Option<JoinedWindow<u8>>,
            portal_own_geom: Option<WindowGeometry>,
        }

        #[component]
        fn SameWindowNested(out: Rc<RefCell<Observed>>) -> Element {
            use_dnd_provider::<u8>();
            out.borrow_mut().same_window_nested = use_joined_window::<u8>();
            rsx! {}
        }

        #[component]
        fn PortalWindowWithoutFeed(out: Rc<RefCell<Observed>>) -> Element {
            use_context_provider(|| HostWindowToken::for_test(2));
            rsx! { PortalInnerWithoutFeed { out } }
        }

        #[component]
        fn PortalInnerWithoutFeed(out: Rc<RefCell<Observed>>) -> Element {
            use_dnd_provider::<u8>();
            out.borrow_mut().portal_without_feed = use_joined_window::<u8>();
            rsx! {}
        }

        #[component]
        fn PortalWindowWithFeed(out: Rc<RefCell<Observed>>) -> Element {
            use_context_provider(|| HostWindowToken::for_test(3));
            let own_geom = use_context_provider(WindowGeometry::new);
            out.borrow_mut().portal_own_geom = Some(own_geom);
            rsx! { PortalInnerWithFeed { out } }
        }

        #[component]
        fn PortalInnerWithFeed(out: Rc<RefCell<Observed>>) -> Element {
            use_dnd_provider::<u8>();
            out.borrow_mut().portal_with_feed = use_joined_window::<u8>();
            rsx! {}
        }

        #[component]
        fn OuterWindow(out: Rc<RefCell<Observed>>) -> Element {
            use_dnd_provider::<u8>();
            out.borrow_mut().outer = use_joined_window::<u8>();
            rsx! {
                SameWindowNested { out: out.clone() }
                PortalWindowWithoutFeed { out: out.clone() }
                PortalWindowWithFeed { out }
            }
        }

        fn app(out: Rc<RefCell<Observed>>) -> Element {
            use_dnd_world::<u8>();
            use_context_provider(|| HostWindowToken::for_test(1));
            use_context_provider(WindowGeometry::new);
            rsx! {
                OuterWindow { out }
            }
        }

        let observed = Rc::new(RefCell::new(Observed::default()));
        let mut dom = TestDom::new_with_props(app, observed.clone());
        dom.rebuild_in_place();

        let obs = observed.borrow();
        let outer = obs.outer.expect("outer window must join world");
        assert!(
            obs.same_window_nested.is_none(),
            "nested provider in same host window must remain isolated"
        );
        let portal_no_feed = obs
            .portal_without_feed
            .expect("provider in distinct host window portal must join world");
        assert_ne!(portal_no_feed.key, outer.key);
        assert_ne!(
            portal_no_feed.geometry, outer.geometry,
            "portal provider without its own feed must not inherit outer window geometry"
        );
        let portal_with_feed = obs
            .portal_with_feed
            .expect("portal provider with its own feed must join world");
        assert_ne!(portal_with_feed.key, outer.key);
        assert_eq!(
            Some(portal_with_feed.geometry),
            obs.portal_own_geom,
            "portal provider must use its own fresh WindowGeometry"
        );
    }
}
