#![doc = include_str!("../docs/api/testing.md")]

use std::any::{Any, TypeId};
use std::borrow::Cow;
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
use crate::core::registry::UnmountedWarnContext;
use crate::core::world::{JoinedWindow, WorldMembership};
use crate::core::{
    use_dnd, use_dnd_strings, use_zone_registry, Axis, DndContext, DndPayload, DndStrings,
    DragCompletion, DragMode, DragStart, DropEffect, Point, Rect, Size, Step, WindowKey, ZoneId,
    ZoneRegistry,
};
use crate::sortable::{checked_sort_event, SortSimRegistry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProbeGeneration(u64);

impl ProbeGeneration {
    fn next() -> Self {
        static NEXT_SIM_GENERATION: AtomicU64 = AtomicU64::new(1);
        Self(NEXT_SIM_GENERATION.fetch_add(1, Ordering::Relaxed))
    }
}

struct CapturedSim {
    generation: ProbeGeneration,
    sim: Box<dyn Any>,
}

struct CapturedSortSim {
    generation: ProbeGeneration,
    sim: SortSim,
}

thread_local! {
    /// Per-type captured [`DragSim`] handles; the most recently mounted probe wins.
    static SIMS: RefCell<HashMap<TypeId, CapturedSim>> = RefCell::new(HashMap::new());
    /// Most recently mounted [`SortSimProbe`] handle.
    static SORT_SIM: RefCell<Option<CapturedSortSim>> = const { RefCell::new(None) };
}

/// Captures a [`DragSim`] for the enclosing provider. Mount one inside the
/// `DndProvider<T>` of your *test* app (it renders nothing), then retrieve
/// the handle with [`drag_sim`] after `rebuild_in_place`.
#[component]
pub fn DragSimProbe<T: DndPayload>(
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
    let current_strings = use_dnd_strings();
    let mut strings = use_hook(|| CopyValue::new(current_strings.clone()));
    strings.set(current_strings);
    let sim = DragSim {
        dnd: use_dnd::<T>(),
        registry: use_zone_registry::<T>(),
        settle: try_use_context::<SettleFlag<T>>(),
        membership: try_use_context::<WorldMembership<T>>().and_then(|m| m.0),
        completion,
        completions,
        strings,
    };
    let generation = use_hook(move || {
        let generation = ProbeGeneration::next();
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
pub fn drag_sim<T: DndPayload>() -> DragSim<T> {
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
    strings: CopyValue<DndStrings>,
}

#[derive(Clone, Copy)]
enum KeyboardNav {
    Next,
    Prev,
    Descend,
    Ascend,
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

impl<T: DndPayload> DragSim<T> {
    fn strings(&self) -> DndStrings {
        self.strings
            .try_read()
            .map(|s| s.clone())
            .unwrap_or_default()
    }

    /// Give a zone its client rect - the headless stand-in for layout.
    ///
    /// # Panics
    /// Panics when no zone with this id is registered.
    pub fn place(&self, dom: &VirtualDom, zone: ZoneId, rect: Rect) {
        dom.in_runtime(|| {
            assert!(
                self.registry.contains(zone),
                "place: no zone {zone} registered"
            );
            let mut registry = self.registry;
            registry.set_rect(zone, rect);
        });
    }

    /// Look up the first registered zone whose `label` equals `label`.
    #[must_use]
    pub fn zone_by_label(&self, dom: &VirtualDom, label: &str) -> Option<ZoneId> {
        dom.in_runtime(|| {
            self.registry
                .records()
                .into_iter()
                .find(|record| record.label.as_deref() == Some(label))
                .map(|record| record.id)
        })
    }

    /// Give the first registered zone with `label` its client rect, returning
    /// its [`ZoneId`]. Useful when zones use automatic ids.
    ///
    /// # Panics
    /// Panics when no registered zone has `label`, listing the currently
    /// registered labels in the panic message.
    pub fn place_by_label(&self, dom: &VirtualDom, label: &str, rect: Rect) -> ZoneId {
        dom.in_runtime(|| {
            let records = self.registry.records();
            let Some(id) = records
                .iter()
                .find(|record| record.label.as_deref() == Some(label))
                .map(|record| record.id)
            else {
                let registered: Vec<String> = records
                    .iter()
                    .filter_map(|record| record.label.as_deref().map(|l| format!("{l:?}")))
                    .collect();
                let available = if registered.is_empty() {
                    "(none)".to_string()
                } else {
                    registered.join(", ")
                };
                panic!(
                    "place_by_label: no zone labeled {label:?} registered \
                     (registered labels: {available}; total zones: {})",
                    records.len()
                );
            };
            let mut registry = self.registry;
            registry.set_rect(id, rect);
            id
        })
    }

    fn auto_layout(
        &self,
        dom: &VirtualDom,
        item_size: Size,
        gap: f64,
        axis: Axis,
    ) -> Vec<(ZoneId, Rect)> {
        dom.in_runtime(|| {
            let mut registry = self.registry;
            let step = match axis {
                Axis::Vertical => item_size.height + gap,
                Axis::Horizontal => item_size.width + gap,
            };
            registry
                .records()
                .into_iter()
                .enumerate()
                .map(|(i, record)| {
                    let offset = (i as f64) * step;
                    let rect = match axis {
                        Axis::Vertical => Rect::new(0.0, offset, item_size.width, item_size.height),
                        Axis::Horizontal => {
                            Rect::new(offset, 0.0, item_size.width, item_size.height)
                        }
                    };
                    registry.set_rect(record.id, rect);
                    (record.id, rect)
                })
                .collect()
        })
    }

    /// Assign non-overlapping vertically stacked rects starting at `(0.0, 0.0)`
    /// with step `item_size.height + gap` to every registered zone in
    /// registration order, returning the assigned `(ZoneId, Rect)` pairs.
    pub fn auto_layout_vertical(
        &self,
        dom: &VirtualDom,
        item_size: Size,
        gap: f64,
    ) -> Vec<(ZoneId, Rect)> {
        self.auto_layout(dom, item_size, gap, Axis::Vertical)
    }

    /// Assign non-overlapping horizontally stacked rects starting at
    /// `(0.0, 0.0)` with step `item_size.width + gap` to every registered zone
    /// in registration order, returning the assigned `(ZoneId, Rect)` pairs.
    pub fn auto_layout_horizontal(
        &self,
        dom: &VirtualDom,
        item_size: Size,
        gap: f64,
    ) -> Vec<(ZoneId, Rect)> {
        self.auto_layout(dom, item_size, gap, Axis::Horizontal)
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
                "place_in: no zone {zone} in window {window}"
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
            let session = dnd.start_tracked_generated(
                DragStart::new(payload, Point::default())
                    .with_source(from)
                    .with_effect(DropEffect::Move),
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
                        rec.registry
                            .warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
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
                registry.warn_if_unmounted(UnmountedWarnContext::DroppedWithoutTarget);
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

    /// Begin a keyboard drag (`DragMode::Keyboard`) carrying `payload`,
    /// reporting `from` as the source zone and using the default item label
    /// from [`DndStrings::item`].
    pub fn pick_up_keyboard(&mut self, dom: &VirtualDom, payload: T, from: Option<ZoneId>) {
        self.pick_up_keyboard_labeled(dom, payload, from, None);
    }

    /// Begin a keyboard drag (`DragMode::Keyboard`) carrying `payload`,
    /// reporting `from` as the source zone and announcing `label` (or
    /// [`DndStrings::item`] when `None`).
    pub fn pick_up_keyboard_labeled(
        &mut self,
        dom: &VirtualDom,
        payload: T,
        from: Option<ZoneId>,
        label: Option<&str>,
    ) {
        self.pick_up_keyboard_as(dom, payload, from, DropEffect::Move, label);
    }

    /// Begin a keyboard drag (`DragMode::Keyboard`) carrying `payload` with an
    /// explicit [`DropEffect`], reporting `from` as the source zone and
    /// announcing `label` (or [`DndStrings::item`] when `None`).
    pub fn pick_up_keyboard_as(
        &mut self,
        dom: &VirtualDom,
        payload: T,
        from: Option<ZoneId>,
        effect: DropEffect,
        label: Option<&str>,
    ) {
        let mut dnd = self.dnd;
        let membership = self.membership;
        dom.in_runtime(|| {
            let id = dnd.start_tracked_generated(
                DragStart::new(payload, Point::default())
                    .with_source(from)
                    .with_effect(effect)
                    .with_mode(DragMode::Keyboard),
                self.completion,
            );
            if !dnd.is_session(id) || !dnd.dragging_peek() || dnd.mode_peek() != DragMode::Keyboard
            {
                return;
            }
            if let Some(joined) = membership {
                joined.world.begin_from(joined.key);
            }
            let strings = self.strings();
            let name = match label {
                Some(label) => Cow::Borrowed(label),
                None => Cow::Owned((strings.item)()),
            };
            dnd.announce((strings.picked_up)(&name));
        });
    }

    fn step_keyboard(&mut self, dom: &VirtualDom, nav: KeyboardNav) -> Option<ZoneId> {
        let mut dnd = self.dnd;
        let registry = self.registry;
        let membership = self.membership;
        dom.in_runtime(|| {
            if !dnd.dragging_peek() || dnd.mode_peek() != DragMode::Keyboard {
                return None;
            }
            let payload = dnd.payload_peek()?;
            let active_effect = dnd.effect_peek();
            let over = dnd.over_peek();
            let query = drop_query(&dnd, payload, active_effect);
            let next = match nav {
                KeyboardNav::Next => registry.step_sibling_query(over, &query, Step::Next),
                KeyboardNav::Prev => registry.step_sibling_query(over, &query, Step::Prev),
                KeyboardNav::Descend => over
                    .and_then(|z| registry.first_child_query(z, &query))
                    .or_else(|| registry.step_sibling_query(over, &query, Step::Next)),
                KeyboardNav::Ascend => over
                    .and_then(|z| registry.ascend(z))
                    .or_else(|| registry.step_sibling_query(over, &query, Step::Prev)),
            };
            let strings = self.strings();
            if let Some(next) = next {
                match membership {
                    Some(joined) => joined.enter(joined.location(next)),
                    None => dnd.enter(next),
                }
                let record = registry.get(next);
                let name = record
                    .as_ref()
                    .and_then(|z| z.label.clone())
                    .unwrap_or_else(|| (strings.zone)(next));
                let inside = record
                    .as_ref()
                    .and_then(|z| z.parent)
                    .and_then(|pid| registry.get(pid))
                    .and_then(|pz| pz.label);
                match inside {
                    Some(parent) => dnd.announce((strings.over_inside)(&name, &parent)),
                    None => dnd.announce((strings.over)(&name)),
                }
            } else {
                dnd.announce((strings.no_targets)());
            }
            next
        })
    }

    /// Move keyboard selection to the next acceptable sibling zone (mirrors
    /// `ArrowDown` in `Draggable`).
    pub fn key_next(&mut self, dom: &VirtualDom) -> Option<ZoneId> {
        self.step_keyboard(dom, KeyboardNav::Next)
    }

    /// Move keyboard selection to the previous acceptable sibling zone
    /// (mirrors `ArrowUp` in `Draggable`).
    pub fn key_prev(&mut self, dom: &VirtualDom) -> Option<ZoneId> {
        self.step_keyboard(dom, KeyboardNav::Prev)
    }

    /// Descend into the first acceptable child of the hovered zone, falling
    /// back to the next sibling (mirrors `ArrowRight` in LTR / `ArrowLeft` in
    /// RTL).
    pub fn key_descend(&mut self, dom: &VirtualDom) -> Option<ZoneId> {
        self.step_keyboard(dom, KeyboardNav::Descend)
    }

    /// Ascend to the parent of the hovered zone, falling back to the previous
    /// sibling (mirrors `ArrowLeft` in LTR / `ArrowRight` in RTL).
    pub fn key_ascend(&mut self, dom: &VirtualDom) -> Option<ZoneId> {
        self.step_keyboard(dom, KeyboardNav::Ascend)
    }

    /// Drop the active keyboard drag onto the hovered zone (or the first
    /// acceptable zone in spatial order when nothing is hovered yet),
    /// mirroring `Enter`/`Space` in `Draggable`.
    pub fn drop_keyboard(&mut self, dom: &VirtualDom) -> Option<ZoneId> {
        let mut dnd = self.dnd;
        let registry = self.registry;
        let membership = self.membership;
        dom.in_runtime(|| {
            if !dnd.dragging_peek() || dnd.mode_peek() != DragMode::Keyboard {
                return None;
            }
            let strings = self.strings();
            let active_effect = dnd.effect_peek();
            let target = dnd
                .over_peek()
                .filter(|z| registry.contains(*z))
                .or_else(|| {
                    dnd.payload_peek().and_then(|payload| {
                        let query = drop_query(&dnd, payload, active_effect);
                        registry.step_zone_query(None, &query, Step::Next)
                    })
                });
            let Some(target) = target else {
                dnd.announce((strings.no_target_selected)());
                return None;
            };
            let record = registry.get(target)?;
            let payload = dnd.payload_peek()?;
            let client = registry
                .cached_rect(target)
                .map_or_else(Point::default, |r| r.center());
            let session = dnd.active_session();
            let expected_drag = dnd.active_drag_token_peek();
            let delivery = match membership {
                Some(joined) => deliver_drop(
                    registry,
                    &mut dnd,
                    SettleRoute::Disabled,
                    DropCompletion::World {
                        world: &joined.world,
                        session,
                    },
                    target,
                    client,
                    active_effect,
                ),
                None => deliver_drop(
                    registry,
                    &mut dnd,
                    SettleRoute::Disabled,
                    match session {
                        Some(session) => DropCompletion::Local(session),
                        None => DropCompletion::None,
                    },
                    target,
                    client,
                    active_effect,
                ),
            };
            if !delivery.is_delivered() {
                if expected_drag.is_some() && dnd.active_drag_token_peek() == expected_drag {
                    dnd.announce((strings.no_target_selected)());
                }
                return None;
            }
            if !dnd.dragging_peek() {
                dnd.request_refocus(payload);
            }
            let name = record.label.unwrap_or_else(|| (strings.zone)(target));
            dnd.announce((strings.dropped_in)(&name));
            Some(target)
        })
    }

    /// Cancel an active keyboard drag with [`CancelReason::User`] and announce
    /// [`DndStrings::cancelled`] (mirrors `Escape` in `Draggable`).
    pub fn cancel_keyboard(&mut self, dom: &VirtualDom) {
        let mut dnd = self.dnd;
        let membership = self.membership;
        dom.in_runtime(|| {
            if !dnd.dragging_peek() || dnd.mode_peek() != DragMode::Keyboard {
                return;
            }
            let session = dnd.active_session();
            let completion = DragCompletion::Cancelled(CancelReason::User);
            match membership {
                Some(joined) => joined.world.finish_active(session, completion),
                None => match session {
                    Some(id) => {
                        let _ = dnd.cancel_session(id, CancelReason::User);
                    }
                    None => dnd.cancel_with_reason(CancelReason::User),
                },
            }
            let strings = self.strings();
            dnd.announce((strings.cancelled)());
        });
    }

    /// Claim a pending keyboard focus-restoration request matching `payload`.
    /// Returns `true` on the first matching claim and consumes the request.
    #[must_use]
    pub fn claim_refocus(&mut self, dom: &VirtualDom, payload: &T) -> bool {
        dom.in_runtime(|| {
            let mut dnd = self.dnd;
            dnd.claim_refocus(payload)
        })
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
pub fn simulate_drag<T: DndPayload>(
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

/// Captures a [`SortSim`] for every [`crate::sortable::SortableList`] and
/// [`crate::grid::SortableGrid`] mounted inside `children`. Wrap your test
/// tree in `SortSimProbe { ... }`, call `rebuild_in_place`, then drive
/// reorders via [`sort_sim`] or [`simulate_sort`].
#[component]
pub fn SortSimProbe(#[props(default)] children: Element) -> Element {
    let registry = use_context_provider(SortSimRegistry::new);
    let sim = SortSim { registry };
    let generation = use_hook(move || {
        let generation = ProbeGeneration::next();
        SORT_SIM.with_borrow_mut(|slot| {
            *slot = Some(CapturedSortSim { generation, sim });
        });
        generation
    });
    use_drop(move || {
        SORT_SIM.with_borrow_mut(|slot| {
            if slot
                .as_ref()
                .is_some_and(|entry| entry.generation == generation)
            {
                *slot = None;
            }
        });
    });
    rsx! {
        {children}
    }
}

/// Headless driver for [`crate::sortable::SortableList`] and
/// [`crate::grid::SortableGrid`] components mounted inside [`SortSimProbe`].
#[derive(Clone, Copy)]
pub struct SortSim {
    registry: SortSimRegistry,
}

impl fmt::Debug for SortSim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SortSim").finish_non_exhaustive()
    }
}

impl SortSim {
    fn dispatch_sort(
        &self,
        dom: &mut VirtualDom,
        target: Option<usize>,
        from: usize,
        to: usize,
    ) -> bool {
        let fired = dom.in_runtime(|| {
            let entry = match target {
                Some(index) => self.registry.targets().get(index).copied(),
                None => self.registry.latest_target(),
            };
            let Some(entry) = entry else {
                return false;
            };
            let Some(event) = checked_sort_event(Some(from), Some(to), entry.len) else {
                return false;
            };
            entry.on_sort.call(event);
            true
        });
        if fired {
            rerender(dom);
        }
        fired
    }

    /// Trigger a reorder (`from -> to`) on the most recently mounted
    /// [`crate::sortable::SortableList`] or [`crate::grid::SortableGrid`] and
    /// flush reactivity via [`rerender`].
    ///
    /// Returns `true` when `on_sort` fired, or `false` when no sortable
    /// component is registered, `from == to`, or either index is out of bounds.
    pub fn sort(&self, dom: &mut VirtualDom, from: usize, to: usize) -> bool {
        self.dispatch_sort(dom, None, from, to)
    }

    /// Trigger a reorder (`from -> to`) on the `index`-th registered
    /// [`crate::sortable::SortableList`] or [`crate::grid::SortableGrid`] (in
    /// registration order) and flush reactivity via [`rerender`].
    ///
    /// Returns `true` when `on_sort` fired, or `false` when `index` is out of
    /// range, `from == to`, or either item index is out of bounds.
    pub fn sort_at(&self, dom: &mut VirtualDom, index: usize, from: usize, to: usize) -> bool {
        self.dispatch_sort(dom, Some(index), from, to)
    }

    /// Number of currently mounted [`crate::sortable::SortableList`] and
    /// [`crate::grid::SortableGrid`] instances registered under this probe.
    #[must_use]
    pub fn count(&self, dom: &VirtualDom) -> usize {
        dom.in_runtime(|| self.registry.targets().len())
    }
}

/// The handle captured by the most recently mounted [`SortSimProbe`].
///
/// # Panics
/// Panics when no [`SortSimProbe`] is currently mounted — wrap your
/// `SortableList` or `SortableGrid` in `SortSimProbe { ... }` and call
/// `rebuild_in_place` first.
#[must_use]
pub fn sort_sim() -> SortSim {
    SORT_SIM
        .with_borrow(|slot| slot.as_ref().map(|entry| entry.sim))
        .expect(
            "no SortSim captured: wrap SortableList/SortableGrid in SortSimProbe \
             and call rebuild_in_place first",
        )
}

/// Shorthand for `sort_sim().sort(dom, from, to)`: trigger a reorder on the
/// most recently mounted [`crate::sortable::SortableList`] or
/// [`crate::grid::SortableGrid`] inside a [`SortSimProbe`] and flush
/// reactivity via [`rerender`].
///
/// Returns `true` when `on_sort` fired, or `false` when no sortable
/// component is registered, `from == to`, or either index is out of bounds.
///
/// # Panics
/// Panics when no [`SortSimProbe`] is currently mounted.
pub fn simulate_sort(dom: &mut VirtualDom, from: usize, to: usize) -> bool {
    sort_sim().sort(dom, from, to)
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
                    id: ZoneId::new(91),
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
        sim.place(&dom, ZoneId::new(91), Rect::new(0.0, 0.0, 100.0, 100.0));
        sim.pick_up(&dom, EffectPayload(1));

        sim.move_to(&dom, Point::new(50.0, 50.0));
        assert_eq!(sim.over(&dom), None);

        dom.in_runtime(|| {
            let mut dnd = sim.dnd;
            dnd.set_proposed_effect(DropEffect::Copy);
        });
        sim.move_to(&dom, Point::new(50.0, 50.0));
        assert_eq!(sim.over(&dom), Some(ZoneId::new(91)));

        dom.in_runtime(|| {
            let mut dnd = sim.dnd;
            dnd.set_proposed_effect(DropEffect::Move);
        });
        let landed = sim.release_as(&dom, DropEffect::Copy);
        assert_eq!(landed, Some(ZoneId::new(91)));
        assert_eq!(seen_proposed_in_query.get(), Some(DropEffect::Copy));
        assert_eq!(delivered_effect.get(), Some(DropEffect::Copy));
        assert_eq!(sim.completions(&dom), vec![DragCompletion::Dropped]);
    }

    #[derive(Clone, PartialEq, Debug)]
    struct LabelPayload(u8);

    #[test]
    fn zone_by_label_and_place_by_label_drive_auto_id_zones() {
        #[derive(Clone, Props)]
        struct Props {
            dropped: Rc<RefCell<Vec<(ZoneId, LabelPayload)>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.dropped, &other.dropped)
            }
        }

        fn app(props: Props) -> Element {
            let dropped_backlog = props.dropped.clone();
            let dropped_done = props.dropped.clone();
            rsx! {
                DndProvider::<LabelPayload> {
                    DragSimProbe::<LabelPayload> {}
                    DropZone::<LabelPayload> {
                        label: "Backlog",
                        on_drop: move |o: DropOutcome<LabelPayload>| {
                            dropped_backlog.borrow_mut().push((o.to, o.payload));
                        },
                        "Backlog"
                    }
                    DropZone::<LabelPayload> {
                        on_drop: move |_o: DropOutcome<LabelPayload>| {},
                        "Unlabeled"
                    }
                    DropZone::<LabelPayload> {
                        label: "Done",
                        on_drop: move |o: DropOutcome<LabelPayload>| {
                            dropped_done.borrow_mut().push((o.to, o.payload));
                        },
                        "Done"
                    }
                }
            }
        }

        let dropped = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            app,
            Props {
                dropped: dropped.clone(),
            },
        );
        dom.rebuild_in_place();

        let sim = drag_sim::<LabelPayload>();
        let backlog = sim
            .zone_by_label(&dom, "Backlog")
            .expect("Backlog zone registered");
        assert!(backlog.is_auto());
        assert_eq!(sim.zone_by_label(&dom, "Missing"), None);

        let done = sim.place_by_label(&dom, "Done", Rect::new(0.0, 100.0, 200.0, 80.0));
        assert!(done.is_auto());
        assert_eq!(Some(done), sim.zone_by_label(&dom, "Done"));

        let landed = simulate_drag(
            &mut dom,
            LabelPayload(7),
            Some(backlog),
            &[Point::new(100.0, 140.0)],
        );
        assert_eq!(landed, Some(done));
        assert_eq!(*dropped.borrow(), vec![(done, LabelPayload(7))]);
    }

    #[test]
    fn place_by_label_panics_with_actionable_registered_labels() {
        fn app() -> Element {
            rsx! {
                DndProvider::<LabelPayload> {
                    DragSimProbe::<LabelPayload> {}
                    DropZone::<LabelPayload> {
                        label: "Inbox",
                        on_drop: move |_o: DropOutcome<LabelPayload>| {},
                        "Inbox"
                    }
                    DropZone::<LabelPayload> {
                        label: "Archive",
                        on_drop: move |_o: DropOutcome<LabelPayload>| {},
                        "Archive"
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let sim = drag_sim::<LabelPayload>();

        let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            sim.place_by_label(&dom, "Nonexistent", Rect::new(0.0, 0.0, 50.0, 50.0));
        }))
        .expect_err("missing label must panic");
        let msg = err
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| err.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(msg.contains("Nonexistent"), "missing target label: {msg}");
        assert!(msg.contains("Inbox"), "missing registered label: {msg}");
        assert!(msg.contains("Archive"), "missing registered label: {msg}");
    }

    #[test]
    fn auto_layout_vertical_and_horizontal_assign_non_overlapping_rects() {
        fn app() -> Element {
            rsx! {
                DndProvider::<LabelPayload> {
                    DragSimProbe::<LabelPayload> {}
                    DropZone::<LabelPayload> {
                        label: "First",
                        on_drop: move |_o: DropOutcome<LabelPayload>| {},
                        "First"
                    }
                    DropZone::<LabelPayload> {
                        label: "Second",
                        on_drop: move |_o: DropOutcome<LabelPayload>| {},
                        "Second"
                    }
                    DropZone::<LabelPayload> {
                        label: "Third",
                        on_drop: move |_o: DropOutcome<LabelPayload>| {},
                        "Third"
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let mut sim = drag_sim::<LabelPayload>();

        let v_layout = sim.auto_layout_vertical(&dom, Size::new(200.0, 40.0), 10.0);
        assert_eq!(v_layout.len(), 3);
        assert_eq!(v_layout[0].1, Rect::new(0.0, 0.0, 200.0, 40.0));
        assert_eq!(v_layout[1].1, Rect::new(0.0, 50.0, 200.0, 40.0));
        assert_eq!(v_layout[2].1, Rect::new(0.0, 100.0, 200.0, 40.0));

        sim.pick_up(&dom, LabelPayload(1));
        for &(zone, rect) in &v_layout {
            sim.move_to(&dom, rect.center());
            assert_eq!(sim.over(&dom), Some(zone));
        }
        sim.cancel(&dom);

        let h_layout = sim.auto_layout_horizontal(&dom, Size::new(120.0, 60.0), 12.0);
        assert_eq!(h_layout.len(), 3);
        assert_eq!(h_layout[0].1, Rect::new(0.0, 0.0, 120.0, 60.0));
        assert_eq!(h_layout[1].1, Rect::new(132.0, 0.0, 120.0, 60.0));
        assert_eq!(h_layout[2].1, Rect::new(264.0, 0.0, 120.0, 60.0));

        sim.pick_up(&dom, LabelPayload(2));
        for &(zone, rect) in &h_layout {
            sim.move_to(&dom, rect.center());
            assert_eq!(sim.over(&dom), Some(zone));
        }
        assert_eq!(sim.release(&dom), Some(h_layout[2].0));
    }

    #[test]
    fn auto_layout_vertical_drives_sortable_provider_without_explicit_zone_ids() {
        use crate::sortable::{
            apply_reorder, ReorderEvent, SortableGroup, SortableGroupId, SortableItem,
            SortablePayload, SortableProvider,
        };

        const GROUP: SortableGroupId = SortableGroupId::new(1);

        #[derive(Clone, Props)]
        struct Props {
            items: Rc<RefCell<Vec<&'static str>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.items, &other.items)
            }
        }

        fn app(props: Props) -> Element {
            let mut order = use_signal(|| props.items.borrow().clone());
            let mirror = props.items.clone();
            rsx! {
                SortableProvider::<&'static str> {
                    DragSimProbe::<SortablePayload<&'static str>> {}
                    SortableGroup::<&'static str> {
                        id: GROUP,
                        label: "Tasks",
                        on_reorder: move |ev: ReorderEvent<&'static str>| {
                            apply_reorder(&mut order.write(), &ev);
                            *mirror.borrow_mut() = order.peek().clone();
                        },
                        for (pos, item) in order.read().iter().copied().enumerate() {
                            SortableItem::<&'static str> {
                                key: "{item}",
                                id: item,
                                position: pos,
                                label: item,
                                "{item}"
                            }
                        }
                    }
                }
            }
        }

        let items = Rc::new(RefCell::new(vec!["Alpha", "Beta", "Gamma"]));
        let mut dom = VirtualDom::new_with_props(
            app,
            Props {
                items: items.clone(),
            },
        );
        dom.rebuild_in_place();

        let sim = drag_sim::<SortablePayload<&'static str>>();
        let layout = sim.auto_layout_vertical(&dom, Size::new(200.0, 40.0), 8.0);
        // 1 group zone + 3 item zones, all auto-generated ids.
        assert_eq!(layout.len(), 4);
        assert!(layout.iter().all(|(id, _)| id.is_auto()));

        let gamma_zone = sim
            .zone_by_label(&dom, "Gamma")
            .expect("Gamma sortable item registered");
        let gamma_rect = layout
            .iter()
            .find_map(|&(id, rect)| (id == gamma_zone).then_some(rect))
            .expect("Gamma rect laid out");
        // Drop onto the lower half of Gamma so Vertical edge resolves to Placement::After.
        let drop_point = Point::new(
            gamma_rect.x + gamma_rect.width / 2.0,
            gamma_rect.y + gamma_rect.height * 0.75,
        );

        let landed = simulate_drag(
            &mut dom,
            SortablePayload::new(GROUP, "Alpha", 0),
            None,
            &[drop_point],
        );
        assert_eq!(landed, Some(gamma_zone));
        assert_eq!(*items.borrow(), vec!["Beta", "Gamma", "Alpha"]);
    }

    #[derive(Clone, PartialEq, Debug)]
    struct KbPayload(u8);

    #[test]
    fn keyboard_drag_lifecycle_traverses_nested_parent_zones_and_delivers() {
        #[derive(Clone, Props)]
        struct Props {
            outcomes: Rc<RefCell<Vec<DropOutcome<KbPayload>>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.outcomes, &other.outcomes)
            }
        }

        fn app(props: Props) -> Element {
            let out_inbox = props.outcomes.clone();
            let out_board = props.outcomes.clone();
            let out_todo = props.outcomes.clone();
            let out_done = props.outcomes.clone();
            rsx! {
                DndProvider::<KbPayload> {
                    DragSimProbe::<KbPayload> {}
                    DropZone::<KbPayload> {
                        label: "Inbox",
                        on_drop: move |o: DropOutcome<KbPayload>| out_inbox.borrow_mut().push(o),
                        "Inbox"
                    }
                    DropZone::<KbPayload> {
                        label: "Board",
                        on_drop: move |o: DropOutcome<KbPayload>| out_board.borrow_mut().push(o),
                        DropZone::<KbPayload> {
                            label: "Todo",
                            on_drop: move |o: DropOutcome<KbPayload>| out_todo.borrow_mut().push(o),
                            "Todo"
                        }
                        DropZone::<KbPayload> {
                            label: "Done",
                            on_drop: move |o: DropOutcome<KbPayload>| out_done.borrow_mut().push(o),
                            "Done"
                        }
                    }
                }
            }
        }

        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            app,
            Props {
                outcomes: outcomes.clone(),
            },
        );
        dom.rebuild_in_place();

        let mut sim = drag_sim::<KbPayload>();
        let inbox = sim.place_by_label(&dom, "Inbox", Rect::new(0.0, 0.0, 200.0, 40.0));
        let board = sim.place_by_label(&dom, "Board", Rect::new(0.0, 50.0, 200.0, 120.0));
        let todo = sim.place_by_label(&dom, "Todo", Rect::new(10.0, 60.0, 180.0, 40.0));
        let done_rect = Rect::new(10.0, 110.0, 180.0, 40.0);
        let done = sim.place_by_label(&dom, "Done", done_rect);

        sim.pick_up_keyboard_labeled(&dom, KbPayload(42), Some(inbox), Some("Card A"));
        assert!(sim.dragging(&dom));
        assert_eq!(sim.payload(&dom), Some(KbPayload(42)));
        assert_eq!(
            sim.announcement(&dom),
            "Picked up Card A. Use arrow keys to choose a drop target, \
             Enter to drop, Escape to cancel."
        );

        assert_eq!(sim.key_next(&dom), Some(inbox));
        assert_eq!(sim.over(&dom), Some(inbox));
        assert_eq!(sim.announcement(&dom), "Over Inbox.");

        assert_eq!(sim.key_next(&dom), Some(board));
        assert_eq!(sim.announcement(&dom), "Over Board.");

        assert_eq!(sim.key_descend(&dom), Some(todo));
        assert_eq!(sim.announcement(&dom), "Over Todo, inside Board.");

        assert_eq!(sim.key_next(&dom), Some(done));
        assert_eq!(sim.announcement(&dom), "Over Done, inside Board.");

        assert_eq!(sim.key_prev(&dom), Some(todo));
        assert_eq!(sim.announcement(&dom), "Over Todo, inside Board.");

        assert_eq!(sim.key_ascend(&dom), Some(board));
        assert_eq!(sim.announcement(&dom), "Over Board.");

        assert_eq!(sim.key_descend(&dom), Some(todo));
        assert_eq!(sim.key_next(&dom), Some(done));

        assert_eq!(sim.drop_keyboard(&dom), Some(done));
        assert!(!sim.dragging(&dom));
        assert_eq!(sim.announcement(&dom), "Dropped in Done.");
        assert_eq!(sim.completions(&dom), vec![DragCompletion::Dropped]);

        let recorded = outcomes.borrow();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].payload, KbPayload(42));
        assert_eq!(recorded[0].from, Some(inbox));
        assert_eq!(recorded[0].to, done);
        assert_eq!(recorded[0].mode, DragMode::Keyboard);
        assert_eq!(recorded[0].client, done_rect.center());
        assert_eq!(recorded[0].edge, None);

        let refocused = dom.in_runtime(|| {
            let mut dnd = sim.dnd;
            (
                dnd.claim_refocus(&KbPayload(42)),
                dnd.claim_refocus(&KbPayload(42)),
            )
        });
        assert_eq!(refocused, (true, false));
    }

    #[test]
    fn keyboard_drag_cancel_no_targets_rejection_and_fallback_drop() {
        fn app() -> Element {
            rsx! {
                DndProvider::<KbPayload> {
                    DragSimProbe::<KbPayload> {}
                    DropZone::<KbPayload> {
                        label: "Parent",
                        accepts: move |p: KbPayload| p.0 == 1,
                        on_drop: move |_o: DropOutcome<KbPayload>| {},
                        DropZone::<KbPayload> {
                            label: "Child",
                            accepts: move |p: KbPayload| p.0 == 2,
                            on_drop: move |_o: DropOutcome<KbPayload>| {},
                            "Child"
                        }
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let mut sim = drag_sim::<KbPayload>();
        let parent = sim.place_by_label(&dom, "Parent", Rect::new(0.0, 0.0, 200.0, 100.0));
        let child = sim.place_by_label(&dom, "Child", Rect::new(10.0, 20.0, 180.0, 40.0));

        // Idle calls are no-ops.
        assert_eq!(sim.key_next(&dom), None);
        assert_eq!(sim.drop_keyboard(&dom), None);
        sim.cancel_keyboard(&dom);

        // No acceptable targets for payload 99.
        sim.pick_up_keyboard(&dom, KbPayload(99), None);
        assert_eq!(
            sim.announcement(&dom),
            "Picked up item. Use arrow keys to choose a drop target, \
             Enter to drop, Escape to cancel."
        );
        assert_eq!(sim.key_next(&dom), None);
        assert_eq!(sim.announcement(&dom), "No drop targets available.");
        assert_eq!(sim.drop_keyboard(&dom), None);
        assert_eq!(sim.announcement(&dom), "No drop target selected.");
        assert!(sim.dragging(&dom));

        sim.cancel_keyboard(&dom);
        assert!(!sim.dragging(&dom));
        assert_eq!(sim.announcement(&dom), "Drag cancelled.");
        assert_eq!(
            sim.completions(&dom),
            vec![DragCompletion::Cancelled(CancelReason::User)]
        );

        // Ascending from accepting Child to rejecting Parent rejects drop and keeps drag active.
        sim.pick_up_keyboard(&dom, KbPayload(2), None);
        // Enter without arrow navigation falls back to first acceptable zone (Child).
        assert_eq!(sim.drop_keyboard(&dom), Some(child));
        assert_eq!(sim.announcement(&dom), "Dropped in Child.");

        sim.pick_up_keyboard(&dom, KbPayload(2), None);
        dom.in_runtime(|| {
            let mut dnd = sim.dnd;
            dnd.enter(child);
        });
        assert_eq!(sim.key_ascend(&dom), Some(parent));
        assert_eq!(sim.drop_keyboard(&dom), None);
        assert_eq!(sim.announcement(&dom), "No drop target selected.");
        assert!(sim.dragging(&dom));
        sim.cancel_keyboard(&dom);

        // Pointer drag ignores keyboard helpers.
        sim.pick_up(&dom, KbPayload(1));
        assert_eq!(sim.key_next(&dom), None);
        assert_eq!(sim.drop_keyboard(&dom), None);
        sim.cancel_keyboard(&dom);
        assert!(sim.dragging(&dom));
        sim.cancel(&dom);

        assert_eq!(
            sim.completions(&dom),
            vec![
                DragCompletion::Cancelled(CancelReason::User),
                DragCompletion::Dropped,
                DragCompletion::Cancelled(CancelReason::User),
                DragCompletion::Cancelled(CancelReason::User),
            ]
        );
    }

    #[test]
    fn keyboard_drag_respects_custom_localized_dnd_strings() {
        fn app() -> Element {
            use_context_provider(|| DndStrings {
                picked_up: Rc::new(|name| format!("PRIS:{name}")),
                over: Rc::new(|name| format!("SUR:{name}")),
                over_inside: Rc::new(|name, parent| format!("SUR:{name}@DANS:{parent}")),
                dropped_in: Rc::new(|name| format!("DEPOSE:{name}")),
                cancelled: Rc::new(|| "ANNULE".to_string()),
                item: Rc::new(|| "element".to_string()),
                ..DndStrings::default()
            });
            rsx! {
                DndProvider::<KbPayload> {
                    DragSimProbe::<KbPayload> {}
                    DropZone::<KbPayload> {
                        label: "Colonne",
                        on_drop: move |_o: DropOutcome<KbPayload>| {},
                        DropZone::<KbPayload> {
                            label: "Carte",
                            on_drop: move |_o: DropOutcome<KbPayload>| {},
                            "Carte"
                        }
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let mut sim = drag_sim::<KbPayload>();
        let col = sim.place_by_label(&dom, "Colonne", Rect::new(0.0, 0.0, 200.0, 100.0));
        let card = sim.place_by_label(&dom, "Carte", Rect::new(10.0, 10.0, 180.0, 40.0));

        sim.pick_up_keyboard_labeled(&dom, KbPayload(1), None, Some("Tache"));
        assert_eq!(sim.announcement(&dom), "PRIS:Tache");

        assert_eq!(sim.key_next(&dom), Some(col));
        assert_eq!(sim.announcement(&dom), "SUR:Colonne");

        assert_eq!(sim.key_descend(&dom), Some(card));
        assert_eq!(sim.announcement(&dom), "SUR:Carte@DANS:Colonne");

        assert_eq!(sim.drop_keyboard(&dom), Some(card));
        assert_eq!(sim.announcement(&dom), "DEPOSE:Carte");

        sim.pick_up_keyboard(&dom, KbPayload(2), None);
        assert_eq!(sim.announcement(&dom), "PRIS:element");
        sim.cancel_keyboard(&dom);
        assert_eq!(sim.announcement(&dom), "ANNULE");
    }

    #[test]
    fn sort_sim_drives_sortable_list_and_handles_noop_and_oob() {
        use crate::sortable::{apply_sort, SortEvent, SortableList};

        fn app() -> Element {
            let mut items = use_signal(|| vec!["Alpha", "Beta", "Gamma"]);
            rsx! {
                SortSimProbe {
                    SortableList {
                        len: items.read().len(),
                        render: move |i| rsx! { span { "{items.read()[i]}" } },
                        on_sort: move |ev: SortEvent| apply_sort(&mut items.write(), ev),
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();

        assert_eq!(sort_sim().count(&dom), 1);
        assert!(simulate_sort(&mut dom, 0, 2));
        let html = dioxus_ssr::render(&dom);
        let beta = html.find("Beta").expect("Beta rendered");
        let gamma = html.find("Gamma").expect("Gamma rendered");
        let alpha = html.find("Alpha").expect("Alpha rendered");
        assert!(beta < gamma && gamma < alpha, "unexpected order: {html}");

        // No-op and out-of-bounds indices return false without panicking.
        assert!(!simulate_sort(&mut dom, 1, 1));
        assert!(!simulate_sort(&mut dom, 0, 3));
        assert!(!simulate_sort(&mut dom, 5, 0));
    }

    #[test]
    fn sort_sim_drives_sortable_grid_and_multiple_instances_via_sort_at() {
        use crate::grid::SortableGrid;
        use crate::sortable::{apply_sort, apply_swap, SortEvent, SortableList};

        #[derive(Clone, Props)]
        struct Props {
            list_out: Rc<RefCell<Vec<&'static str>>>,
            grid_out: Rc<RefCell<Vec<&'static str>>>,
        }
        impl PartialEq for Props {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.list_out, &other.list_out)
                    && Rc::ptr_eq(&self.grid_out, &other.grid_out)
            }
        }

        fn app(props: Props) -> Element {
            let mut list = use_signal(|| vec!["L0", "L1", "L2"]);
            let mut grid = use_signal(|| vec!["G0", "G1", "G2", "G3"]);
            let list_out = props.list_out.clone();
            let grid_out = props.grid_out.clone();
            rsx! {
                SortSimProbe {
                    SortableList {
                        len: list.read().len(),
                        render: move |i| rsx! { div { "{list.read()[i]}" } },
                        on_sort: move |ev: SortEvent| {
                            apply_sort(&mut list.write(), ev);
                            *list_out.borrow_mut() = list.peek().clone();
                        },
                    }
                    SortableGrid {
                        len: grid.read().len(),
                        cols: 2,
                        render: move |i| rsx! { div { "{grid.read()[i]}" } },
                        on_sort: move |ev: SortEvent| {
                            apply_swap(&mut grid.write(), ev);
                            *grid_out.borrow_mut() = grid.peek().clone();
                        },
                    }
                }
            }
        }

        let list_out = Rc::new(RefCell::new(vec!["L0", "L1", "L2"]));
        let grid_out = Rc::new(RefCell::new(vec!["G0", "G1", "G2", "G3"]));
        let mut dom = VirtualDom::new_with_props(
            app,
            Props {
                list_out: list_out.clone(),
                grid_out: grid_out.clone(),
            },
        );
        dom.rebuild_in_place();

        let sim = sort_sim();
        assert_eq!(sim.count(&dom), 2);

        assert!(sim.sort_at(&mut dom, 0, 0, 2));
        assert_eq!(*list_out.borrow(), vec!["L1", "L2", "L0"]);
        assert_eq!(*grid_out.borrow(), vec!["G0", "G1", "G2", "G3"]);

        assert!(sim.sort_at(&mut dom, 1, 0, 3));
        assert_eq!(*grid_out.borrow(), vec!["G3", "G1", "G2", "G0"]);

        // Latest mounted sortable (SortableGrid) is targeted by `sort`.
        assert!(sim.sort(&mut dom, 1, 2));
        assert_eq!(*grid_out.borrow(), vec!["G3", "G2", "G1", "G0"]);

        // Out-of-range instance index returns false.
        assert!(!sim.sort_at(&mut dom, 2, 0, 1));
    }

    #[test]
    fn sort_sim_probe_cleans_up_on_unmount_and_tracks_dynamic_unmount() {
        use crate::sortable::{SortEvent, SortableList};

        fn app_static() -> Element {
            rsx! {
                SortSimProbe {
                    SortableList {
                        len: 2,
                        render: move |i| rsx! { div { "{i}" } },
                        on_sort: move |_ev: SortEvent| {},
                    }
                }
            }
        }

        let mut dom1 = VirtualDom::new(app_static);
        dom1.rebuild_in_place();
        assert!(SORT_SIM.with_borrow(|s| s.is_some()));

        let mut dom2 = VirtualDom::new(app_static);
        dom2.rebuild_in_place();
        let gen2 = SORT_SIM.with_borrow(|s| s.as_ref().expect("probe 2").generation);

        drop(dom1);
        assert_eq!(
            SORT_SIM.with_borrow(|s| s.as_ref().map(|e| e.generation)),
            Some(gen2)
        );

        drop(dom2);
        assert!(SORT_SIM.with_borrow(|s| s.is_none()));

        let err = std::panic::catch_unwind(sort_sim).expect_err("sort_sim without probe panics");
        let msg = err
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| err.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(msg.contains("SortSimProbe"), "unexpected panic: {msg}");

        // Dynamic child unmount removes the list from the registry.
        #[derive(Clone, Props)]
        struct ToggleProps {
            show: Rc<Cell<bool>>,
        }
        impl PartialEq for ToggleProps {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.show, &other.show)
            }
        }

        fn toggle_app(props: ToggleProps) -> Element {
            let show = props.show.get();
            rsx! {
                SortSimProbe {
                    if show {
                        SortableList {
                            len: 2,
                            render: move |i| rsx! { div { "{i}" } },
                            on_sort: move |_ev: SortEvent| {},
                        }
                    }
                }
            }
        }

        let show = Rc::new(Cell::new(true));
        let mut dom = VirtualDom::new_with_props(toggle_app, ToggleProps { show: show.clone() });
        dom.rebuild_in_place();
        let sim = sort_sim();
        assert_eq!(sim.count(&dom), 1);
        assert!(sim.sort(&mut dom, 0, 1));

        show.set(false);
        dom.mark_dirty(ScopeId::APP);
        rerender(&mut dom);
        assert_eq!(sim.count(&dom), 0);
        assert!(!sim.sort(&mut dom, 0, 1));
    }
}
