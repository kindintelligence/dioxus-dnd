use crate::core::hooks::SettleFlag;
use crate::core::registry::ZoneRegistry;
use crate::core::session::DragCompletion;
use crate::core::state::{DndContext, DragPhase};
use crate::core::types::{edge_of, DragSessionId, DropEffect, DropOutcome, Point, Rect, ZoneId};
use crate::core::world::{DndWorld, JoinedWindow, WindowKey, WorldHit};
use crate::core::{DropQuery, DropReceipt};

/// Consecutive buttonless moves required before synthesizing a lost release;
/// debounces isolated corrupted button masks (e.g. WSLg/RDP).
pub(crate) const RELEASE_RECOVERY_MOVES: u8 = 3;

/// Result of attempting drop delivery on a resolved target zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DropDelivery {
    /// Target accepted the payload and `on_drop` ran.
    Delivered,
    /// Target rejected the payload or was no longer registered.
    Rejected,
    /// The drag ended or was replaced before delivery could commit.
    DragChanged,
}

impl DropDelivery {
    pub(crate) const fn is_delivered(self) -> bool {
        matches!(self, Self::Delivered)
    }
}

/// Commits source completion before `on_drop` runs, since receiver callbacks
/// may synchronously unmount the source or start a replacement drag.
pub(crate) enum DropCompletion<'a, T: Clone + 'static> {
    None,
    Local(DragSessionId),
    World {
        world: &'a DndWorld<T>,
        session: Option<DragSessionId>,
    },
}

impl<T: Clone + 'static> Copy for DropCompletion<'_, T> {}
impl<T: Clone + 'static> Clone for DropCompletion<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Clone + 'static> DropCompletion<'_, T> {
    fn commit(self, dnd: &mut DndContext<T>) {
        match self {
            Self::None => {}
            Self::Local(session) => {
                dnd.commit_source(session, DragCompletion::Dropped);
            }
            Self::World {
                world,
                session: Some(session),
            } => {
                world.commit_session(session, DragCompletion::Dropped);
            }
            Self::World {
                world: _,
                session: None,
            } => {}
        }
    }

    fn finalize(self, dnd: &mut DndContext<T>) {
        match self {
            Self::None => {}
            Self::Local(session) => {
                dnd.finalize_source(session);
            }
            Self::World {
                world,
                session: Some(session),
            } => {
                world.finalize_session(session);
            }
            Self::World {
                world,
                session: None,
            } => world.finish_untracked(DragCompletion::Dropped),
        }
    }
}

/// Carries settle capability and optional multi-window settle ownership.
pub(crate) enum SettleRoute<'a, T: Clone + 'static> {
    Disabled,
    Local(SettleFlag<T>),
    World {
        flag: SettleFlag<T>,
        world: &'a DndWorld<T>,
        key: WindowKey,
    },
}

impl<'a, T: Clone + 'static> SettleRoute<'a, T> {
    pub(crate) fn local(flag: Option<SettleFlag<T>>) -> Self {
        match flag {
            Some(flag) => Self::Local(flag),
            None => Self::Disabled,
        }
    }

    pub(crate) fn world(
        flag: Option<SettleFlag<T>>,
        world: &'a DndWorld<T>,
        key: WindowKey,
    ) -> Self {
        match flag {
            Some(flag) => Self::World { flag, world, key },
            None => Self::Disabled,
        }
    }
}

pub(crate) fn drop_query<T: Clone + 'static>(
    dnd: &DndContext<T>,
    payload: T,
    proposed_effect: DropEffect,
) -> DropQuery<T> {
    DropQuery {
        payload,
        source: dnd.source_peek(),
        proposed_effect,
        mode: dnd.mode_peek(),
        drag_id: dnd.drag_id_peek(),
    }
}

fn active_rect<T: Clone + 'static>(dnd: &DndContext<T>, point: Point) -> Option<Rect> {
    let source = dnd.source_rect_peek()?;
    let grab = dnd.grab_peek();
    Some(Rect::new(
        point.x - grab.x,
        point.y - grab.y,
        source.width,
        source.height,
    ))
}

pub(crate) fn resolve_drag_target<T: Clone + 'static>(
    registry: ZoneRegistry<T>,
    dnd: &DndContext<T>,
    point: Point,
    proposed_effect: DropEffect,
    max_distance: f64,
) -> Option<ZoneId> {
    if dnd.phase_peek() != DragPhase::Dragging {
        return None;
    }
    let payload = dnd.payload_peek()?;
    let query = drop_query(dnd, payload, proposed_effect);
    registry
        .resolve(&query, point, active_rect(dnd, point), max_distance)
        .map(|(zone, _)| zone)
}

fn resolve_drag_hover_and_rejected<T: Clone + 'static>(
    registry: ZoneRegistry<T>,
    dnd: &DndContext<T>,
    point: Point,
    proposed_effect: DropEffect,
) -> (Option<ZoneId>, Vec<ZoneId>) {
    if dnd.phase_peek() != DragPhase::Dragging {
        return (None, Vec::new());
    }
    let Some(payload) = dnd.payload_peek() else {
        return (None, Vec::new());
    };
    let query = drop_query(dnd, payload, proposed_effect);
    let (hit, rejected) = registry.resolve_hover_and_rejected(
        &query,
        point,
        active_rect(dnd, point),
        dnd.over_peek(),
    );
    (hit.map(|(zone, _)| zone), rejected)
}

/// Resolve and apply live hover across joined-world and local registries.
pub(crate) fn update_drag_hover<T: Clone + 'static>(
    registry: ZoneRegistry<T>,
    dnd: &mut DndContext<T>,
    membership: Option<JoinedWindow<T>>,
    point: Point,
    proposed: DropEffect,
) {
    // `WorldHit::Window` is authoritative so a zone covered by a foreign window stays unlit.
    match membership {
        Some(joined) => {
            let hit = dnd
                .payload_peek()
                .map(|payload| {
                    let query = drop_query(dnd, payload, proposed);
                    joined.zone_under_query(point, &query)
                })
                .unwrap_or(WorldHit::Unresolved);
            match hit {
                WorldHit::Zone { location, rejected } => {
                    joined.set_rejected_locations(rejected);
                    joined.enter(location);
                }
                WorldHit::Window { rejected } => {
                    joined.set_rejected_locations(rejected);
                    joined.clear_hover();
                }
                WorldHit::Unresolved => {
                    let (hit, rejected) =
                        resolve_drag_hover_and_rejected(registry, dnd, point, proposed);
                    let rejected_locations = rejected
                        .into_iter()
                        .map(|zone| joined.location(zone))
                        .collect();
                    joined.set_rejected_locations(rejected_locations);
                    match hit {
                        Some(zone) => joined.enter(joined.location(zone)),
                        None => joined.clear_hover(),
                    }
                }
            }
        }
        None => {
            let (hit, rejected) = resolve_drag_hover_and_rejected(registry, dnd, point, proposed);
            dnd.set_rejected_over(rejected);
            match hit {
                Some(zone) => dnd.enter(zone),
                None => {
                    if let Some(over) = dnd.over_peek() {
                        dnd.leave(over);
                    }
                }
            }
        }
    }
}

/// Shared drop-delivery path used by `Draggable`, host drops, and [`crate::test::DragSim`].
pub(crate) fn deliver_drop<T: Clone + PartialEq + 'static>(
    registry: ZoneRegistry<T>,
    dnd: &mut DndContext<T>,
    settle: SettleRoute<'_, T>,
    completion: DropCompletion<'_, T>,
    target: ZoneId,
    point: Point,
    effect: DropEffect,
) -> DropDelivery {
    if !dnd.dragging_peek() {
        return DropDelivery::DragChanged;
    }
    let Some(p) = dnd.payload_peek() else {
        return DropDelivery::DragChanged;
    };
    let expected_drag_id = dnd.drag_id_peek();
    let expected_session_id = dnd.drag_session_id_peek();
    let expected_generation = dnd.drag_generation_peek();
    let query = drop_query(dnd, p, effect);
    let Some(negotiated) = registry.negotiate_zone(target, &query) else {
        return DropDelivery::Rejected;
    };
    // Acceptance callbacks in `negotiate_zone` may synchronously cancel or
    // replace the drag; re-verify session identity before mutating state.
    if dnd.phase_peek() != DragPhase::Dragging
        || dnd.drag_id_peek() != expected_drag_id
        || dnd.drag_session_id_peek() != expected_session_id
        || dnd.drag_generation_peek() != expected_generation
    {
        return DropDelivery::DragChanged;
    }
    let effect = negotiated.effect;
    let drag = dnd
        .monitor_has_listeners()
        .then(|| dnd.snapshot_peek())
        .flatten();
    let target_rect = registry.cached_rect(target);
    let origin = target_rect.map(|r| r.origin()).unwrap_or_default();
    let mode = dnd.mode_peek();
    let grab = dnd.grab_peek();
    // Only pointer drops settle; keyboard drags render no ghost to glide.
    let taken = match (mode.is_pointer(), settle, target_rect) {
        (true, SettleRoute::Local(flag), Some(to)) if flag.is_armed() => dnd.take_settling(to),
        (true, SettleRoute::World { flag, world, key }, Some(to)) if flag.is_armed() => {
            world.claim_settle(key);
            dnd.take_settling(to)
        }
        _ => dnd.take(),
    };
    let Some((p, from)) = taken else {
        return DropDelivery::DragChanged;
    };
    completion.commit(dnd);
    let outcome = DropOutcome {
        payload: p,
        from,
        to: target,
        effect,
        mode,
        client: point,
        element: point - origin,
        grab,
        edge: match (mode.is_pointer(), negotiated.edge, target_rect) {
            (true, Some(edges), Some(rect)) => Some(edge_of(point, rect, edges)),
            _ => None,
        },
    };
    if let Some(drag) = drag {
        dnd.emit_dropped(DropReceipt {
            drag,
            outcome: outcome.clone(),
        });
    }
    negotiated.record.on_drop.call(outcome);
    completion.finalize(dnd);
    DropDelivery::Delivered
}
