//! Host-neutral pointer drive operations (no OS or windowing-toolkit types).

use dioxus::prelude::*;

use crate::core::components::{drop_query, DropCompletion, SettleRoute};
use crate::core::monitor::CancelReason;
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
            .map(|m| *m)
            .unwrap_or_else(|_| Modifiers::empty())
    }

    /// Update live modifiers for the active world drag, immediately
    /// re-evaluating proposed effect and hover at the last global pointer.
    pub fn update_modifiers(&self, modifiers: Modifiers) {
        let mut ctx = self.ctx;
        if !ctx.dragging_peek() {
            return;
        }
        if !matches!(self.active_phase(), Some(WorldPhase::Dragging { .. })) {
            return;
        }
        if try_peek_copy(self.modifiers).unwrap_or_else(Modifiers::empty) == modifiers {
            return;
        }
        set_if_changed(self.modifiers, modifiers);
        if !ctx.mode_peek().is_pointer() || !self.bridging_enabled() {
            return;
        }
        let Some(global) = try_peek_copy(self.global_pointer).flatten() else {
            return;
        };
        let effect = effective_effect(ctx.effect_peek(), modifiers);
        ctx.set_proposed_effect(effect);
        self.refresh_hover_at_global(global, effect);
    }

    fn refresh_hover_at_global(&self, global: GlobalPoint, effect: DropEffect) {
        let ctx = self.ctx;
        let location = self.resolve_global(global).and_then(|(rec, local)| {
            let payload = ctx.payload_peek()?;
            let query = drop_query(&ctx, payload, effect);
            let current = self
                .over_location_peek()
                .filter(|location| location.window == rec.key)
                .map(|location| location.zone);
            rec.registry
                .resolve_hover(&query, local, self.active_rect_in(rec, local), current)
                .map(|(zone, _)| ZoneLocation {
                    window: rec.key,
                    zone,
                })
        });
        match location {
            Some(location) => self.enter_location(location),
            None => self.clear_hover(),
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
        if let Some(local) = origin.geometry.to_client(global) {
            ctx.update_pointer(local);
        }
        if !self.is_drag_generation(token) {
            return;
        }
        let modifiers = try_peek_copy(self.modifiers).unwrap_or_else(Modifiers::empty);
        let effect = effective_effect(ctx.effect_peek(), modifiers);
        ctx.set_proposed_effect(effect);
        self.refresh_hover_at_global(global, effect);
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
        if !self.ctx.dragging() && self.ctx.settling().is_none() {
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
