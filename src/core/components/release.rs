//! Pointer release: re-measure the receiving window's zones, then take an
//! exact hit, else the nearest acceptable zone within the recovery radius.

use dioxus::core::spawn_forever;
use futures_util::future::abortable;

use crate::core::hooks::SettleFlag;
use crate::core::monitor::CancelReason;
use crate::core::registry::{UnmountedWarnContext, ZoneRegistry};
use crate::core::session::DragCompletion;
use crate::core::state::{DndContext, DragToken, PendingRelease};
use crate::core::types::{DragSessionId, DropEffect, Point, Rect, ZoneId};
use crate::core::world::{DndWorld, JoinedWindow, WindowKey, WindowRecord};

use super::delivery::{
    active_rect, deliver_drop, drop_query, DropCompletion, DropDelivery, SettleRoute,
};

/// The window a release is delivered into.
pub(crate) struct ReceivingWindow<T: Clone + 'static> {
    registry: ZoneRegistry<T>,
    settle: Option<SettleFlag<T>>,
    /// The joined world and this window's key; `None` for a local provider.
    joined: Option<(DndWorld<T>, WindowKey)>,
}

impl<T: Clone + 'static> Copy for ReceivingWindow<T> {}
impl<T: Clone + 'static> Clone for ReceivingWindow<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + 'static> ReceivingWindow<T> {
    /// The provider's own window: joined to `membership`'s world, or local.
    pub(crate) fn own(
        registry: ZoneRegistry<T>,
        settle: Option<SettleFlag<T>>,
        membership: Option<JoinedWindow<T>>,
    ) -> Self {
        Self {
            registry,
            settle,
            joined: membership.map(|joined| (joined.world, joined.key)),
        }
    }

    /// A joined window, as the world records it.
    pub(crate) fn window(world: DndWorld<T>, record: WindowRecord<T>) -> Self {
        Self {
            registry: record.registry,
            settle: Some(record.settle),
            joined: Some((world, record.key)),
        }
    }

    /// The dragged element's rect at `point` in this window's CSS px (scaled
    /// from the origin window's DPI when the world anchored the drag).
    fn active_rect(self, dnd: &DndContext<T>, point: Point) -> Option<Rect> {
        self.joined
            .and_then(|(world, key)| world.active_rect_in(world.record(key)?, point))
            .or_else(|| active_rect(dnd, point))
    }

    fn deliver(
        self,
        dnd: &mut DndContext<T>,
        session: Option<DragSessionId>,
        target: ZoneId,
        point: Point,
        effect: DropEffect,
    ) -> DropDelivery
    where
        T: PartialEq,
    {
        match self.joined {
            Some((world, key)) => deliver_drop(
                self.registry,
                dnd,
                SettleRoute::world(self.settle, &world, key),
                DropCompletion::World {
                    world: &world,
                    session,
                },
                target,
                point,
                effect,
            ),
            None => deliver_drop(
                self.registry,
                dnd,
                SettleRoute::local(self.settle),
                session.map_or(DropCompletion::None, DropCompletion::Local),
                target,
                point,
                effect,
            ),
        }
    }

    fn cancel(self, dnd: &mut DndContext<T>, session: Option<DragSessionId>) {
        let reason = CancelReason::NoTarget;
        match (self.joined, session) {
            (Some((world, _)), session) => {
                world.finish_active(session, DragCompletion::Cancelled(reason));
            }
            (None, Some(session)) => {
                dnd.cancel_session(session, reason);
            }
            (None, None) => dnd.cancel_with_reason(reason),
        }
    }
}

/// What [`release`] did with the drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Released {
    /// The drop landed in this zone of the receiving window.
    Delivered(ZoneId),
    /// Nothing took it, so the drag was cancelled (`NoTarget`).
    Cancelled,
    /// A callback ended or replaced the drag while it was being delivered.
    Superseded,
    /// Rect reads are in flight; the drop lands or cancels when they finish.
    Measuring,
    /// No drag was in flight.
    Idle,
}

/// Release a gesture at `point` (its own window's client CSS px) into the
/// foreign window under the pointer, else into `own`.
pub(crate) fn release_pointer<T: Clone + PartialEq + 'static>(
    dnd: DndContext<T>,
    own: ReceivingWindow<T>,
    membership: Option<JoinedWindow<T>>,
    session: Option<DragSessionId>,
    point: Point,
    effect: DropEffect,
) -> Released {
    if let Some(joined) = membership {
        joined.sync_global_pointer(point);
    }
    match membership.and_then(|joined| Some((joined, joined.foreign_window_under(point)?))) {
        Some((joined, (record, local))) => release(
            dnd,
            ReceivingWindow::window(joined.world, record),
            session,
            local,
            effect,
        ),
        None => release(dnd, own, session, point, effect),
    }
}

/// Release the active drag at `point` (the receiver's client CSS px) with
/// `effect`, completing `session` for its source.
pub(crate) fn release<T: Clone + PartialEq + 'static>(
    dnd: DndContext<T>,
    receiver: ReceivingWindow<T>,
    session: Option<DragSessionId>,
    point: Point,
    effect: DropEffect,
) -> Released {
    let Some(token) = dnd.active_drag_token_peek() else {
        return Released::Idle;
    };
    // The first release of a drag is the one that lands; echoes wait for it.
    if dnd.release_pending() {
        return Released::Measuring;
    }
    let pending = receiver.registry.measure_now();
    if pending.is_empty() {
        return land(dnd, receiver, session, point, effect, token);
    }
    let mut dnd = dnd;
    let (measured, reads) = abortable(pending.finish(receiver.registry));
    dnd.set_pending_release(Some(PendingRelease {
        token,
        session,
        window: receiver.joined.map(|(_, key)| key),
        reads,
    }));
    spawn_forever(async move {
        // Aborted when the drag ends, is replaced, or the receiving window closes mid-measure.
        if measured.await.is_err() {
            return;
        }
        if dnd.alive() && dnd.active_drag_token_peek() == Some(token) {
            dnd.set_pending_release(None);
            // No caller is left to report to; `land` already delivered or cancelled.
            let _ = land(dnd, receiver, session, point, effect, token);
        }
    });
    Released::Measuring
}

/// Deliver to the release target on the freshly measured rects, or cancel.
fn land<T: Clone + PartialEq + 'static>(
    mut dnd: DndContext<T>,
    receiver: ReceivingWindow<T>,
    session: Option<DragSessionId>,
    point: Point,
    effect: DropEffect,
    token: DragToken,
) -> Released {
    let target = dnd.payload_peek().and_then(|payload| {
        let query = drop_query(&dnd, payload, effect);
        receiver
            .registry
            .release_target(&query, point, receiver.active_rect(&dnd, point))
            .map(|(zone, _)| zone)
    });
    let delivery = target.map_or(DropDelivery::Rejected, |zone| {
        receiver.deliver(&mut dnd, session, zone, point, effect)
    });
    match (target, delivery) {
        (Some(zone), DropDelivery::Delivered) => Released::Delivered(zone),
        (_, DropDelivery::DragChanged) => Released::Superseded,
        // An `accepts` callback may have replaced the drag: cancel only this one.
        _ if dnd.active_drag_token_peek() != Some(token) => Released::Superseded,
        _ => {
            receiver
                .registry
                .warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
            receiver.cancel(&mut dnd, session);
            Released::Cancelled
        }
    }
}
