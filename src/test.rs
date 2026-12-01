#![doc = include_str!("../docs/api/testing.md")]

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;

use crate::core::components::{
    deliver_drop, drop_query, resolve_drag_target, update_drag_hover, DropCompletion, SettleRoute,
};
use crate::core::hooks::SettleFlag;
use crate::core::monitor::CancelReason;
use crate::core::world::{JoinedWindow, WorldMembership};
use crate::core::{
    use_dnd, use_zone_registry, DndContext, DragCompletion, DropEffect, Point, Rect, WindowKey,
    ZoneId, ZoneRegistry,
};

struct CapturedSim {
    generation: u64,
    sim: Box<dyn Any>,
}

static NEXT_SIM_GENERATION: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// Per-type captured [`DragSim`] handles; the most recently mounted probe wins.
    static SIMS: RefCell<HashMap<TypeId, CapturedSim>> = RefCell::new(HashMap::new());
}

/// Captures a [`DragSim`] for the enclosing provider. Mount one inside the
/// `DndProvider<T>` of your *test* app (it renders nothing), then retrieve
/// the handle with [`drag_sim`] after `rebuild_in_place`.
#[component]
pub fn DragSimProbe<T: Clone + PartialEq + 'static>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<T>,
) -> Element {
    let _ = phantom;
    let completions = use_signal(Vec::<DragCompletion>::new);
    let completion = use_callback(move |result: DragCompletion| {
        let mut completions = completions;
        completions.write().push(result);
    });
    let sim = DragSim {
        dnd: use_dnd::<T>(),
        registry: use_zone_registry::<T>(),
        settle: try_use_context::<SettleFlag<T>>(),
        membership: try_use_context::<WorldMembership<T>>().and_then(|m| m.0),
        completion,
        completions,
    };
    let generation = use_hook(move || {
        let generation = NEXT_SIM_GENERATION.fetch_add(1, Ordering::Relaxed);
        SIMS.with_borrow_mut(|m| {
            m.insert(
                TypeId::of::<T>(),
                CapturedSim {
                    generation,
                    sim: Box::new(sim),
                },
            );
        });
        generation
    });
    use_drop(move || {
        SIMS.with_borrow_mut(|m| {
            if m.get(&TypeId::of::<T>())
                .is_some_and(|entry| entry.generation == generation)
            {
                m.remove(&TypeId::of::<T>());
            }
        });
    });
    rsx! {}
}

/// The handle the most recent [`DragSimProbe<T>`] captured.
///
/// # Panics
/// Panics when no probe for `T` has mounted - add `DragSimProbe::<T> {}`
/// inside the provider and `rebuild_in_place` first.
#[must_use]
pub fn drag_sim<T: Clone + PartialEq + 'static>() -> DragSim<T> {
    SIMS.with_borrow(|m| {
        m.get(&TypeId::of::<T>())
            .and_then(|entry| entry.sim.downcast_ref::<DragSim<T>>())
            .copied()
    })
    .expect("no DragSim captured: mount DragSimProbe::<T> inside the provider and rebuild first")
}

/// Headless driver for one provider's drag world. Every method takes the
/// `VirtualDom` so the underlying signal operations run inside its runtime;
/// call [`rerender`] between actions and markup assertions.
pub struct DragSim<T: Clone + 'static> {
    dnd: DndContext<T>,
    registry: ZoneRegistry<T>,
    settle: Option<SettleFlag<T>>,
    membership: Option<JoinedWindow<T>>,
    completion: Callback<DragCompletion>,
    completions: Signal<Vec<DragCompletion>>,
}

impl<T: Clone + 'static> Copy for DragSim<T> {}
impl<T: Clone + 'static> Clone for DragSim<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Clone + 'static> fmt::Debug for DragSim<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DragSim")
            .field("has_settle", &self.settle.is_some())
            .field("window_key", &self.membership.map(|j| j.key))
            .finish()
    }
}

impl<T: Clone + PartialEq + 'static> DragSim<T> {
    /// Give a zone its client rect - the headless stand-in for layout.
    ///
    /// # Panics
    /// Panics when no zone with this id is registered.
    pub fn place(&self, dom: &VirtualDom, zone: ZoneId, rect: Rect) {
        dom.in_runtime(|| {
            assert!(
                self.registry.contains(zone),
                "place: no zone {} registered",
                zone.0
            );
            let mut registry = self.registry;
            registry.set_rect(zone, rect);
        });
    }

    /// The key this sim's provider joined its world under, when it did.
    #[must_use]
    pub fn window_key(&self) -> Option<WindowKey> {
        self.membership.map(|j| j.key)
    }

    /// [`Self::place`] for a zone living in another joined window's
    /// registry - `rect` is in **that window's** client px.
    ///
    /// # Panics
    /// Panics when this sim's provider joined no world, the window is
    /// unknown, or the zone isn't registered there.
    pub fn place_in(&self, dom: &VirtualDom, window: WindowKey, zone: ZoneId, rect: Rect) {
        let world = self
            .membership
            .expect("place_in: this provider joined no DndWorld")
            .world;
        dom.in_runtime(|| {
            let rec = world
                .record(window)
                .unwrap_or_else(|| panic!("place_in: no window {window} joined"));
            assert!(
                rec.registry.contains(zone),
                "place_in: no zone {} in window {window}",
                zone.0,
            );
            let mut registry = rec.registry;
            registry.set_rect(zone, rect);
        });
    }

    /// Begin a pointer drag carrying `payload`, from no particular zone.
    pub fn pick_up(&mut self, dom: &VirtualDom, payload: T) {
        self.pick_up_from(dom, payload, None);
    }

    /// Begin a pointer drag, reporting `from` as the source zone
    /// (arrives in `DropOutcome::from`).
    pub fn pick_up_from(&mut self, dom: &VirtualDom, payload: T, from: Option<ZoneId>) {
        let mut dnd = self.dnd;
        let membership = self.membership;
        dom.in_runtime(|| {
            let session = dnd.start_tracked(
                payload,
                from,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                self.completion,
            );
            // Mirrors gesture: anchor world drags to this window.
            if dnd.is_session(session) {
                if let Some(j) = membership {
                    j.world.begin_from(j.key);
                }
            }
        });
    }

    /// Move the pointer: updates the tracked position and enters/leaves
    /// zones by hit-testing the placed rects - the same logic the pointer
    /// gesture runs per `pointermove`.
    pub fn move_to(&mut self, dom: &VirtualDom, point: Point) {
        let mut dnd = self.dnd;
        let registry = self.registry;
        let membership = self.membership;
        dom.in_runtime(|| {
            let session = dnd.active_session();
            dnd.update_pointer(point);
            if session.is_some_and(|session| !dnd.is_session(session)) {
                return;
            }
            let proposed = dnd.proposed_effect_peek();
            update_drag_hover(registry, &mut dnd, membership, point, proposed);
        });
    }

    /// Release at the current pointer position. Returns the zone that
    /// received the drop, or `None` when the drag cancelled (no acceptable
    /// zone under the pointer or within the provider's configured recovery
    /// radius).
    pub fn release(&mut self, dom: &VirtualDom) -> Option<ZoneId> {
        self.release_as(dom, DropEffect::Move)
    }

    /// [`Self::release`] with an explicit effect - simulate the Ctrl-held
    /// copy drop with `DropEffect::Copy`.
    pub fn release_as(&mut self, dom: &VirtualDom, effect: DropEffect) -> Option<ZoneId> {
        let mut dnd = self.dnd;
        let registry = self.registry;
        let settle = self.settle;
        let membership = self.membership;
        dom.in_runtime(|| {
            let point = dnd.pointer();
            let session = dnd.active_session();
            if dnd.dragging() {
                dnd.set_proposed_effect(effect);
            }
            // Mirrors gesture foreign-window delivery in target CSS px;
            // skips pre-snap re-measure since headless rects are placed directly.
            if let Some(j) = membership {
                j.sync_global_pointer(point);
                if let Some((rec, local)) = j.foreign_window_under(point) {
                    let target = dnd.payload_peek().and_then(|payload| {
                        let query = drop_query(&dnd, payload, effect);
                        rec.registry
                            .resolve(
                                &query,
                                local,
                                j.world.active_rect_in(rec, local),
                                rec.registry.release_policy().recovery_radius,
                            )
                            .map(|(zone, _)| zone)
                    });
                    let delivered = target
                        .filter(|t| {
                            deliver_drop(
                                rec.registry,
                                &mut dnd,
                                SettleRoute::world(Some(rec.settle), &j.world, rec.key),
                                DropCompletion::World {
                                    world: &j.world,
                                    session,
                                },
                                *t,
                                local,
                                effect,
                            )
                            .is_delivered()
                        })
                        .is_some();
                    if !delivered {
                        j.world.finish_active(
                            session,
                            DragCompletion::Cancelled(CancelReason::NoTarget),
                        );
                        return None;
                    }
                    return target;
                }
            }
            let target = resolve_drag_target(
                registry,
                &dnd,
                point,
                effect,
                registry.release_policy().recovery_radius,
            );
            let delivered = target
                .filter(|t| {
                    match membership {
                        Some(j) => deliver_drop(
                            registry,
                            &mut dnd,
                            SettleRoute::world(settle, &j.world, j.key),
                            DropCompletion::World {
                                world: &j.world,
                                session,
                            },
                            *t,
                            point,
                            effect,
                        ),
                        None => deliver_drop(
                            registry,
                            &mut dnd,
                            SettleRoute::local(settle),
                            match session {
                                Some(session) => DropCompletion::Local(session),
                                None => DropCompletion::None,
                            },
                            *t,
                            point,
                            effect,
                        ),
                    }
                    .is_delivered()
                })
                .is_some();
            if !delivered {
                match membership {
                    Some(j) => j
                        .world
                        .finish_active(session, DragCompletion::Cancelled(CancelReason::NoTarget)),
                    None => match session {
                        Some(session) => {
                            dnd.cancel_session(session, CancelReason::NoTarget);
                        }
                        None => dnd.cancel_with_reason(CancelReason::NoTarget),
                    },
                }
                return None;
            }
            target
        })
    }

    /// Abort the drag, as Escape or a pointer cancel would.
    pub fn cancel(&mut self, dom: &VirtualDom) {
        let mut dnd = self.dnd;
        let membership = self.membership;
        dom.in_runtime(|| {
            let session = dnd.active_session();
            match membership {
                Some(j) => j
                    .world
                    .finish_active(session, DragCompletion::Cancelled(CancelReason::User)),
                None => match session {
                    Some(session) => {
                        dnd.cancel_session(session, CancelReason::User);
                    }
                    None => dnd.cancel(),
                },
            }
        });
    }

    /// Exactly-once source completion results observed by the simulated source.
    #[must_use]
    pub fn completions(&self, dom: &VirtualDom) -> Vec<DragCompletion> {
        dom.in_runtime(|| self.completions.read().clone())
    }

    /// The zone currently hovered.
    #[must_use]
    pub fn over(&self, dom: &VirtualDom) -> Option<ZoneId> {
        dom.in_runtime(|| self.dnd.over())
    }

    /// Is a drag in flight?
    #[must_use]
    pub fn dragging(&self, dom: &VirtualDom) -> bool {
        dom.in_runtime(|| self.dnd.dragging())
    }

    /// The in-flight payload, if any.
    #[must_use]
    pub fn payload(&self, dom: &VirtualDom) -> Option<T> {
        dom.in_runtime(|| self.dnd.payload())
    }

    /// The latest screen-reader announcement.
    #[must_use]
    pub fn announcement(&self, dom: &VirtualDom) -> String {
        dom.in_runtime(|| self.dnd.announcement())
    }
}

/// Flush pending reactivity so the tree reflects the simulated state -
/// call between driver actions and markup assertions
/// (`dioxus_ssr::render`).
pub fn rerender(dom: &mut VirtualDom) {
    dom.process_events();
    dom.render_immediate(&mut dioxus::core::NoOpMutations);
}

/// One whole pointer drag: pick `payload` up (from `from`), glide through
/// `path`, release at its last point, re-rendering between steps so zone
/// reactions run just as they would live. Returns the receiving zone, or
/// `None` when the drag cancelled. Needs a mounted [`DragSimProbe<T>`];
/// an empty `path` releases at the pickup point.
pub fn simulate_drag<T: Clone + PartialEq + 'static>(
    dom: &mut VirtualDom,
    payload: T,
    from: Option<ZoneId>,
    path: &[Point],
) -> Option<ZoneId> {
    let mut sim = drag_sim::<T>();
    sim.pick_up_from(dom, payload, from);
    rerender(dom);
    for p in path {
        sim.move_to(dom, *p);
        rerender(dom);
    }
    let delivered = sim.release(dom);
    rerender(dom);
    delivered
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::core::{DndProvider, DropOutcome, DropQuery, DropZone};

    #[derive(Clone, PartialEq)]
    struct ProbePayload(u8);

    #[test]
    fn drag_sim_probe_cleans_up_sims_on_unmount_without_evicting_newer_probe() {
        fn app() -> Element {
            rsx! {
                DndProvider::<ProbePayload> {
                    DragSimProbe::<ProbePayload> {}
                }
            }
        }

        let mut dom1 = VirtualDom::new(app);
        dom1.rebuild_in_place();
        assert!(SIMS.with_borrow(|m| m.contains_key(&TypeId::of::<ProbePayload>())));

        let mut dom2 = VirtualDom::new(app);
        dom2.rebuild_in_place();
        let gen2 = SIMS.with_borrow(|m| m[&TypeId::of::<ProbePayload>()].generation);

        drop(dom1);
        assert_eq!(
            SIMS.with_borrow(|m| m.get(&TypeId::of::<ProbePayload>()).map(|e| e.generation)),
            Some(gen2)
        );

        drop(dom2);
        assert!(!SIMS.with_borrow(|m| m.contains_key(&TypeId::of::<ProbePayload>())));
    }

    #[derive(Clone, PartialEq)]
    struct EffectPayload(u8);

    #[test]
    fn drag_sim_move_to_and_release_as_use_proposed_effect() {
        #[derive(Clone, Props)]
        struct Props {
            seen_proposed_in_query: Rc<Cell<Option<DropEffect>>>,
            delivered_effect: Rc<Cell<Option<DropEffect>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.seen_proposed_in_query, &other.seen_proposed_in_query)
                    && Rc::ptr_eq(&self.delivered_effect, &other.delivered_effect)
            }
        }

        fn app(props: Props) -> Element {
            let seen_proposed_in_query = props.seen_proposed_in_query.clone();
            let delivered_effect = props.delivered_effect.clone();
            rsx! {
                DndProvider::<EffectPayload> {
                    EffectZone {
                        seen_proposed_in_query,
                        delivered_effect,
                    }
                    DragSimProbe::<EffectPayload> {}
                }
            }
        }

        #[component]
        fn EffectZone(
            seen_proposed_in_query: Rc<Cell<Option<DropEffect>>>,
            delivered_effect: Rc<Cell<Option<DropEffect>>>,
        ) -> Element {
            let dnd = use_dnd::<EffectPayload>();
            rsx! {
                DropZone::<EffectPayload> {
                    id: ZoneId(91),
                    accepts_query: move |query: DropQuery<EffectPayload>| {
                        seen_proposed_in_query.set(Some(dnd.proposed_effect()));
                        query.proposed_effect == DropEffect::Copy
                    },
                    on_drop: move |outcome: DropOutcome<EffectPayload>| {
                        delivered_effect.set(Some(outcome.effect));
                    },
                    "copy-only"
                }
            }
        }

        let seen_proposed_in_query = Rc::new(Cell::new(None));
        let delivered_effect = Rc::new(Cell::new(None));
        let mut dom = VirtualDom::new_with_props(
            app,
            Props {
                seen_proposed_in_query: seen_proposed_in_query.clone(),
                delivered_effect: delivered_effect.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut sim = drag_sim::<EffectPayload>();
        sim.place(&dom, ZoneId(91), Rect::new(0.0, 0.0, 100.0, 100.0));
        sim.pick_up(&dom, EffectPayload(1));

        sim.move_to(&dom, Point::new(50.0, 50.0));
        assert_eq!(sim.over(&dom), None);

        dom.in_runtime(|| {
            let mut dnd = sim.dnd;
            dnd.set_proposed_effect(DropEffect::Copy);
        });
        sim.move_to(&dom, Point::new(50.0, 50.0));
        assert_eq!(sim.over(&dom), Some(ZoneId(91)));

        dom.in_runtime(|| {
            let mut dnd = sim.dnd;
            dnd.set_proposed_effect(DropEffect::Move);
        });
        let landed = sim.release_as(&dom, DropEffect::Copy);
        assert_eq!(landed, Some(ZoneId(91)));
        assert_eq!(seen_proposed_in_query.get(), Some(DropEffect::Copy));
        assert_eq!(delivered_effect.get(), Some(DropEffect::Copy));
        assert_eq!(sim.completions(&dom), vec![DragCompletion::Dropped]);
    }
}
