//! Host-neutral pointer drive operations (no OS or windowing-toolkit types).

use crate::core::access::TryAccess;
use dioxus::prelude::*;

use crate::core::components::{drop_query, DropCompletion, SettleRoute};
use crate::core::monitor::CancelReason;
use crate::core::registry::UnmountedWarnContext;
use crate::core::session::DragCompletion;
use crate::core::types::{effective_effect, DropEffect, GlobalPoint};

use super::drag::WorldPhase;
use super::geometry::WindowKey;
use super::state::{set_if_changed, try_peek_copy, DndWorld, ZoneLocation};

impl<T: Clone + 'static> DndWorld<T> {
    /// Active drag modifiers, or empty when no world drag is in flight.
    #[must_use]
    pub fn modifiers(&self) -> Modifiers {
        if !self.ctx.dragging() {
            return Modifiers::empty();
        }
        self.modifiers
            .try_read()
            .while_alive()
            .map(|m| *m)
            .unwrap_or_else(Modifiers::empty)
    }

    /// Update live modifiers for the active world drag, immediately
    /// re-evaluating proposed effect and hover at the last global pointer.
    pub fn update_modifiers(&self, modifiers: Modifiers) {
        let _ = self.update_modifiers_refreshed(modifiers);
    }

    /// Update live modifiers for the active world drag, returning `true` when
    /// `refresh_hover_at_global` ran against a resolved live window so callers
    /// can skip a duplicate hover resolution pass.
    #[must_use]
    pub(crate) fn update_modifiers_refreshed(&self, modifiers: Modifiers) -> bool {
        let mut ctx = self.ctx;
        if !ctx.dragging_peek() {
            return false;
        }
        if !matches!(self.active_phase(), Some(WorldPhase::Dragging { .. })) {
            return false;
        }
        if try_peek_copy(self.modifiers).unwrap_or_else(Modifiers::empty) == modifiers {
            return false;
        }
        set_if_changed(self.modifiers, modifiers);
        if !ctx.mode_peek().is_pointer() || !self.bridging_enabled() {
            return false;
        }
        let Some(global) = try_peek_copy(self.global_pointer).flatten() else {
            return false;
        };
        let effect = effective_effect(ctx.effect_peek(), modifiers);
        ctx.set_proposed_effect(effect);
        self.refresh_hover_at_global(global, effect)
    }

    fn refresh_hover_at_global(&self, global: GlobalPoint, effect: DropEffect) -> bool {
        let ctx = self.ctx;
        let Some(drag_token) = ctx.active_drag_token_peek() else {
            return false;
        };
        if !ctx.with_payload_peek(|payload| payload.is_some()) {
            return false;
        }
        let token = self.drag_generation_peek();
        let resolved = self.resolve_global(global).map(|(rec, local)| {
            let current = self
                .over_location_peek()
                .filter(|location| location.window == rec.key)
                .map(|location| location.zone);
            let resolution = rec.registry.resolve_hover_and_rejected_lazy(
                local,
                self.active_rect_in(rec, local),
                current,
                effect,
                || {
                    ctx.payload_peek()
                        .map(|payload| drop_query(&ctx, payload, effect))
                },
            );
            let location = resolution.hit.map(|hit| ZoneLocation {
                window: rec.key,
                zone: hit.zone,
            });
            let rejected = resolution
                .rejected
                .into_iter()
                .map(|zone| ZoneLocation {
                    window: rec.key,
                    zone,
                })
                .collect();
            (location, rejected)
        });
        if ctx.active_drag_token_peek() != Some(drag_token)
            || token.is_some_and(|t| !self.is_drag_generation(t))
        {
            return true;
        }
        match resolved {
            Some((location, rejected)) => {
                self.set_rejected_locations(rejected);
                match location {
                    Some(location) => self.enter_location(location),
                    None => self.clear_hover(),
                }
                true
            }
            None => {
                self.set_rejected_locations(Vec::new());
                self.clear_hover();
                false
            }
        }
    }

    /// Update an in-flight pointer drag from a host-reported cursor position
    /// (`global`, in global desktop coordinates: physical px on Windows/X11,
    /// AppKit logical points on macOS), syncing the origin-local pointer and
    /// cross-window hover. Idempotent; no-op when idle, bridging is disabled,
    /// or origin is unknown.
    pub fn track_global(&self, global: GlobalPoint) {
        if !global.is_finite() || !self.bridging_enabled() {
            return;
        }
        let mut ctx = self.ctx;
        if !ctx.dragging_peek() || !ctx.mode_peek().is_pointer() {
            return;
        }
        let Some(origin) = self.active_record() else {
            return;
        };
        let Some(token) = self.drag_generation_peek() else {
            return;
        };
        set_if_changed(self.global_pointer, Some(global));
        self.sync_presenting_window(Some(global));
        if let Some(local) = origin.geometry.to_client(global) {
            ctx.update_pointer(local);
        }
        if !self.is_drag_generation(token) {
            return;
        }
        let modifiers = try_peek_copy(self.modifiers).unwrap_or_else(Modifiers::empty);
        let effect = effective_effect(ctx.effect_peek(), modifiers);
        ctx.set_proposed_effect(effect);
        let _ = self.refresh_hover_at_global(global, effect);
    }

    /// Complete an in-flight pointer drag at `global` (global desktop
    /// coordinates: physical px on Windows/X11, AppKit logical points on macOS)
    /// using the receiving window's drop policy, returning the receiving
    /// window-qualified zone. Idempotent no-op returning `None` when idle or
    /// bridging is disabled.
    #[must_use]
    pub fn drop_at_global(&self, global: GlobalPoint) -> Option<ZoneLocation>
    where
        T: PartialEq,
    {
        if !self.bridging_enabled() {
            return None;
        }
        let mut ctx = self.ctx;
        if !ctx.dragging_peek() || !ctx.mode_peek().is_pointer() {
            return None;
        }
        let token = self.drag_generation_peek()?;
        // The release is authoritative even when no final tracking tick ran.
        self.track_global(global);
        if !self.is_drag_generation(token) {
            return None;
        }
        let session = self.drag_session();
        let Some((rec, local)) = self.resolve_global(global) else {
            self.finish_active(session, DragCompletion::Cancelled(CancelReason::NoTarget));
            return None;
        };
        // Peek so imperative drop delivery does not subscribe the caller.
        let modifiers = try_peek_copy(self.modifiers).unwrap_or_else(Modifiers::empty);
        let effect = effective_effect(ctx.effect_peek(), modifiers);
        let target = ctx.payload_peek().and_then(|payload| {
            let query = drop_query(&ctx, payload, effect);
            let radius = rec.registry.release_policy().recovery_radius;
            rec.registry
                .resolve(&query, local, self.active_rect_in(rec, local), radius)
                .map(|(zone, _)| zone)
        });
        let delivered = target.filter(|zone| {
            crate::core::components::deliver_drop(
                rec.registry,
                &mut ctx,
                SettleRoute::world(Some(rec.settle), self, rec.key),
                DropCompletion::World {
                    world: self,
                    session,
                },
                *zone,
                local,
                effect,
            )
            .is_delivered()
        });
        match delivered {
            Some(zone) => Some(ZoneLocation {
                window: rec.key,
                zone,
            }),
            None => {
                // Re-check generation: an `accepts` or `on_drop` callback may have
                // synchronously started a replacement drag.
                if self.is_drag_generation(token) {
                    rec.registry
                        .warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
                    self.finish_active(session, DragCompletion::Cancelled(CancelReason::NoTarget));
                }
                None
            }
        }
    }

    /// Abort an active world drag from the host, bypassing the bridging kill switch.
    /// If a committed drop is only settling, finishes the settle instead of
    /// cancelling. No-op when idle.
    pub fn cancel_drag(&self) {
        if self.ctx.settling_peek() {
            let mut ctx = self.ctx;
            ctx.finish_settle();
            self.clear_world_state();
            return;
        }
        if let Some(session) = self.drag_session() {
            if self.finish_session(session, DragCompletion::Cancelled(CancelReason::User)) {
                return;
            }
        }
        if self.ctx.dragging_peek() {
            self.finish_untracked(DragCompletion::Cancelled(CancelReason::User));
        }
    }

    /// Origin window of the active drag or settle, if any (subscribing read).
    #[must_use]
    pub fn origin_window(&self) -> Option<WindowKey> {
        if !self.ctx.dragging() && self.ctx.settle_generation().is_none() {
            return None;
        }
        self.active
            .try_read()
            .ok()
            .and_then(|phase| (*phase).map(WorldPhase::origin))
    }

    pub(crate) fn origin_window_peek(&self) -> Option<WindowKey> {
        if !self.ctx.dragging_peek() && !self.ctx.settling_peek() {
            return None;
        }
        self.active_phase().map(WorldPhase::origin)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use dioxus::prelude::*;

    use crate::core::components::{DndProvider, DropZone};
    use crate::core::effects::{DropEffects, DropQuery};
    use crate::core::types::{
        DragMode, DropEffect, GlobalPoint, Point, PointerKind, Rect, ScaleFactor, Size, ZoneId,
    };
    use crate::core::world::{use_dnd_world, DndWorld, ZoneLocation};
    use crate::test::harness::TestDom;

    struct WarnCounter(Arc<AtomicUsize>);

    impl tracing::Subscriber for WarnCounter {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() <= tracing::Level::WARN
        }
        fn max_level_hint(&self) -> Option<tracing::metadata::LevelFilter> {
            Some(tracing::metadata::LevelFilter::WARN)
        }
        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let meta = event.metadata();
            if *meta.level() == tracing::Level::WARN && meta.target() == "dioxus_dnd::registry" {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        fn enter(&self, _span: &tracing::span::Id) {}
        fn exit(&self, _span: &tracing::span::Id) {}
    }

    #[derive(Clone, Props)]
    struct WorldSlotProps {
        slot: Rc<Cell<Option<DndWorld<u32>>>>,
    }
    impl PartialEq for WorldSlotProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.slot, &other.slot)
        }
    }

    fn origin_window(props: WorldSlotProps) -> Element {
        let world = use_dnd_world::<u32>();
        props.slot.set(Some(world));
        rsx! { DndProvider::<u32> { div { "origin" } } }
    }

    #[test]
    fn track_global_and_update_modifiers_sync_and_clear_rejected_locations() {
        const COPY_ZONE: ZoneId = ZoneId::new(20);
        fn target_window() -> Element {
            rsx! {
                DndProvider::<u32> {
                    DropZone::<u32> {
                        id: COPY_ZONE,
                        allowed_effects: DropEffects::COPY,
                        accepts_query: move |q: DropQuery<u32>| {
                            q.proposed_effect == DropEffect::Copy
                        },
                        on_drop: move |_| {},
                        "copy-only"
                    }
                }
            }
        }

        let slot = Rc::new(Cell::new(None));
        let mut dom_a =
            TestDom::new_with_props(origin_window, WorldSlotProps { slot: slot.clone() });
        dom_a.rebuild_in_place();
        let world = slot.get().unwrap();
        let mut dom_b = TestDom::from(world.vdom(target_window));
        dom_b.rebuild_in_place();

        let (key_a, key_b) = dom_a.in_runtime(|| {
            let windows = world.windows();
            let (rec_a, mut rec_b) = (windows[0], windows[1]);
            rec_a.geometry.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(400.0, 400.0),
                ScaleFactor::ONE,
            );
            rec_b.geometry.set(
                GlobalPoint::new(500.0, 0.0),
                Size::new(400.0, 400.0),
                ScaleFactor::ONE,
            );
            rec_b
                .registry
                .set_rect(COPY_ZONE, Rect::new(0.0, 0.0, 200.0, 200.0));
            (rec_a.key, rec_b.key)
        });

        dom_a.in_runtime(|| {
            let mut ctx = world.context();
            ctx.start(
                1u32,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            world.begin_from(key_a);
            world.track_global(GlobalPoint::new(550.0, 50.0));
            assert_eq!(
                world.rejected_locations(),
                vec![ZoneLocation {
                    window: key_b,
                    zone: COPY_ZONE,
                }]
            );
            assert_eq!(world.over_location(), None);

            world.update_modifiers(Modifiers::CONTROL);
            assert!(world.rejected_locations().is_empty());
            assert_eq!(
                world.over_location(),
                Some(ZoneLocation {
                    window: key_b,
                    zone: COPY_ZONE,
                })
            );

            world.update_modifiers(Modifiers::empty());
            assert_eq!(world.rejected_locations().len(), 1);
            assert_eq!(world.over_location(), None);

            // Leaving all windows clears rejected_locations.
            world.track_global(GlobalPoint::new(900.0, 900.0));
            assert!(world.rejected_locations().is_empty());

            // cancel_drag clears rejected_locations.
            world.track_global(GlobalPoint::new(550.0, 50.0));
            assert_eq!(world.rejected_locations().len(), 1);
            world.cancel_drag();
            assert!(world.rejected_locations().is_empty());

            // Replacement begin_from clears prior rejected_locations.
            ctx.start(
                2u32,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            world.begin_from(key_a);
            world.track_global(GlobalPoint::new(550.0, 50.0));
            assert_eq!(world.rejected_locations().len(), 1);
            ctx.start(
                3u32,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            world.begin_from(key_a);
            assert!(world.rejected_locations().is_empty());

            // Rejected drop_at_global clears rejected_locations.
            world.track_global(GlobalPoint::new(550.0, 50.0));
            assert_eq!(world.rejected_locations().len(), 1);
            assert_eq!(world.drop_at_global(GlobalPoint::new(550.0, 50.0)), None);
            assert!(world.rejected_locations().is_empty());
        });
    }

    #[test]
    fn drop_at_global_warns_once_for_unmounted_foreign_window_zones() {
        let warns = Arc::new(AtomicUsize::new(0));
        tracing::subscriber::with_default(WarnCounter(warns.clone()), || {
            fn unplaced_window() -> Element {
                rsx! {
                    DndProvider::<u32> {
                        DropZone::<u32> {
                            id: ZoneId::new(2),
                            on_drop: move |_| {},
                            "unplaced"
                        }
                    }
                }
            }

            let slot = Rc::new(Cell::new(None));
            let mut dom_a =
                TestDom::new_with_props(origin_window, WorldSlotProps { slot: slot.clone() });
            dom_a.rebuild_in_place();
            let world = slot.get().unwrap();
            let mut dom_b = TestDom::from(world.vdom(unplaced_window));
            dom_b.rebuild_in_place();

            dom_a.in_runtime(|| {
                let windows = world.windows();
                let (rec_a, rec_b) = (windows[0], windows[1]);
                rec_a.geometry.set(
                    GlobalPoint::new(0.0, 0.0),
                    Size::new(400.0, 400.0),
                    ScaleFactor::ONE,
                );
                rec_b.geometry.set(
                    GlobalPoint::new(500.0, 0.0),
                    Size::new(400.0, 400.0),
                    ScaleFactor::ONE,
                );
                let mut ctx = world.context();
                ctx.start(
                    1u32,
                    None,
                    Point::new(10.0, 10.0),
                    Point::default(),
                    DropEffect::Move,
                    DragMode::Pointer(PointerKind::Mouse),
                );
                world.begin_from(rec_a.key);
                assert_eq!(world.drop_at_global(GlobalPoint::new(550.0, 50.0)), None);
            });
            assert_eq!(warns.load(Ordering::Relaxed), 1);
        });
    }

    #[test]
    fn update_modifiers_refreshed_reports_whether_hover_ran() {
        let slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(origin_window, WorldSlotProps { slot: slot.clone() });
        dom.rebuild_in_place();
        let world = slot.get().unwrap();

        dom.in_runtime(|| {
            let rec = world.windows()[0];
            // Idle: does not refresh.
            assert!(!world.update_modifiers_refreshed(Modifiers::CONTROL));

            let mut ctx = world.context();
            ctx.start(
                1u32,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::Pointer(PointerKind::Mouse),
            );
            world.begin_from(rec.key);
            // No geometry / global_pointer recorded yet: updates modifier state but cannot refresh hover.
            assert!(!world.update_modifiers_refreshed(Modifiers::CONTROL));
            assert_eq!(world.modifiers(), Modifiers::CONTROL);

            rec.geometry.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(400.0, 400.0),
                ScaleFactor::ONE,
            );
            // Tracked inside the window: changing modifiers refreshes hover once.
            world.track_global(GlobalPoint::new(50.0, 50.0));
            assert!(world.update_modifiers_refreshed(Modifiers::empty()));
            // Unchanged modifiers: no-op.
            assert!(!world.update_modifiers_refreshed(Modifiers::empty()));

            // Tracked in dead space outside all windows: does not resolve a live window.
            world.track_global(GlobalPoint::new(900.0, 900.0));
            assert!(!world.update_modifiers_refreshed(Modifiers::ALT));

            // Bridging disabled: updates modifiers without refreshing global hover.
            world.track_global(GlobalPoint::new(50.0, 50.0));
            world.set_bridging(false);
            assert!(!world.update_modifiers_refreshed(Modifiers::SHIFT));
            assert_eq!(world.modifiers(), Modifiers::SHIFT);

            world.cancel_drag();
        });
    }
}
