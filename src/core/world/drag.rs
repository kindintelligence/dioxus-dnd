//! Drag-session anchoring: which window the in-flight drag started in,
//! and the origin-window conversion behind the global pointer.
//!
//! The world stores only a [`WorldAnchor`] (where and how a drag was picked
//! up). Whether that drag is dragging, settling or over is never stored here:
//! [`WorldPhase`] is derived from the shared context's phase on every read, so
//! a context transition needs no matching world write.

use std::sync::atomic::AtomicU64;

use dioxus::prelude::*;

use crate::core::access::TryAccess;
use crate::core::session::DragCompletion;
use crate::core::state::PhaseState;
use crate::core::types::{
    next_auto_id, DragGeneration, DragSessionId, GlobalPoint, Point, Rect, ScaleFactor, ZoneId,
};

use super::geometry::WindowKey;
use super::state::{
    clear_if_some, set_if_changed, try_peek_copy, DndWorld, WindowRecord, ZoneLocation,
};

// Identity only (no synchronization); Relaxed suffices and checked_add prevents wrap.
static NEXT_WORLD_DRAG_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Monotonic generation token minted per [`DndWorld::begin_from`] so even
/// untracked drags (`session: None`) cannot collide with a successor drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct WorldDragGeneration(u64);

impl WorldDragGeneration {
    pub(crate) fn next() -> Self {
        Self(next_auto_id(
            &NEXT_WORLD_DRAG_GENERATION,
            "world drag generation",
        ))
    }

    #[cfg(all(feature = "desktop", test))]
    pub(crate) const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}

/// Composite drag token pairing the mandatory world generation with an optional
/// tracked pointer session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct WorldDragToken {
    pub(crate) world: WorldDragGeneration,
    pub(crate) session: Option<DragSessionId>,
}

/// Where the world's current drag was picked up, recorded by
/// [`DndWorld::begin_from`]. It belongs to one context drag (`drag`); for any
/// other drag it is inert.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct WorldAnchor {
    pub(super) origin: WindowKey,
    pub(super) origin_scale: ScaleFactor,
    pub(super) generation: WorldDragGeneration,
    pub(super) session: Option<DragSessionId>,
    pub(super) source_location: Option<ZoneLocation>,
    /// The context drag this anchor was recorded for.
    drag: DragGeneration,
}

impl WorldAnchor {
    /// The world phase of this anchor while the context is in `phase`:
    /// dragging or settling *this* drag, else `None`.
    pub(super) fn phase_in(self, phase: PhaseState) -> Option<WorldPhase> {
        let owns = |generation: DragGeneration| self.drag == generation;
        match phase {
            PhaseState::Dragging { generation, .. } if owns(generation) => {
                Some(WorldPhase::Dragging(self))
            }
            PhaseState::Settling {
                drag_generation: Some(generation),
                ..
            } if owns(generation) => Some(WorldPhase::Settling(self)),
            _ => None,
        }
    }
}

/// The world's view of the active drag: the context phase joined with the
/// anchor recorded for that drag. Derived on read, never stored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum WorldPhase {
    Dragging(WorldAnchor),
    Settling(WorldAnchor),
}

impl WorldPhase {
    pub(super) const fn anchor(self) -> WorldAnchor {
        match self {
            Self::Dragging(anchor) | Self::Settling(anchor) => anchor,
        }
    }

    pub(super) const fn origin(self) -> WindowKey {
        self.anchor().origin
    }

    pub(super) const fn origin_scale(self) -> ScaleFactor {
        self.anchor().origin_scale
    }
}

/// The bridge token of a drag in flight (none once it settles).
const fn drag_token(phase: WorldPhase) -> Option<WorldDragToken> {
    match phase {
        WorldPhase::Dragging(anchor) => Some(WorldDragToken {
            world: anchor.generation,
            session: anchor.session,
        }),
        WorldPhase::Settling(_) => None,
    }
}

impl<T: Clone + 'static> DndWorld<T> {
    /// Anchor the active drag to `key` and clear stale presentation state.
    /// Called by `Draggable` at pickup; custom sources must call it, after
    /// starting the drag on [`Self::context`], so `ctx.pointer()` maps to
    /// `key`. With no drag in flight it does nothing: an anchor belongs to the
    /// drag it was recorded for.
    pub fn begin_from(&self, key: WindowKey) {
        let Some(drag) = self.ctx.drag_generation_peek() else {
            return;
        };
        let origin = self.record(key);
        let anchor = WorldAnchor {
            origin: key,
            origin_scale: origin.map_or(ScaleFactor::ONE, |record| record.geometry.scale()),
            generation: WorldDragGeneration::next(),
            // Do not attach a committed-but-unfinalized prior session if receiver
            // code synchronously started an untracked replacement drag.
            session: self
                .ctx
                .active_session()
                .filter(|session| self.ctx.session_result(*session).is_none()),
            source_location: self
                .ctx
                .source_peek()
                .map(|zone| ZoneLocation { window: key, zone }),
            drag,
        };
        set_if_changed(self.active, Some(anchor));
        set_if_changed(self.modifiers, Modifiers::empty());
        clear_if_some(self.settle_claim);
        let initial_global =
            origin.and_then(|record| record.geometry.to_global(self.ctx.pointer_peek()));
        set_if_changed(self.global_pointer, initial_global);
        self.sync_presenting_window(initial_global);
        clear_if_some(self.over_location);
        self.clear_rejected_locations();
    }

    /// Recompute the coarse window currently presenting the floating drag
    /// overlay, writing only when ownership changes.
    pub(super) fn sync_presenting_window(&self, global: Option<GlobalPoint>) {
        let next = match self.active_phase() {
            Some(WorldPhase::Dragging(anchor)) => Some(
                global
                    .and_then(|pt| self.window_under(pt))
                    .map_or(anchor.origin, |rec| rec.key),
            ),
            Some(WorldPhase::Settling(_)) | None => None,
        };
        set_if_changed(self.presenting_window, next);
    }

    /// The record of the window the in-flight drag started in.
    #[must_use]
    pub fn active_record(&self) -> Option<WindowRecord<T>> {
        let origin = self.active_phase()?.origin();
        self.record(origin)
    }

    /// The recorded anchor, whether or not its drag is still running.
    pub(super) fn anchor_peek(&self) -> Option<WorldAnchor> {
        try_peek_copy(self.active).flatten()
    }

    /// The world's view of the context's current drag (non-subscribing).
    pub(super) fn active_phase(&self) -> Option<WorldPhase> {
        self.anchor_peek()?.phase_in(self.ctx.phase_state_peek())
    }

    /// [`Self::active_phase`], subscribing to the anchor and the context phase.
    pub(super) fn active_phase_read(&self) -> Option<WorldPhase> {
        let anchor = self
            .active
            .try_read()
            .while_alive()
            .and_then(|anchor| *anchor)?;
        anchor.phase_in(self.ctx.phase_state())
    }

    /// A drop committed and is settling: hand presentation to the settle.
    fn transition_to_settling(&self) {
        self.clear_rejected_locations();
        clear_if_some(self.presenting_window);
        set_if_changed(self.modifiers, Modifiers::empty());
    }

    /// The in-flight pointer in global desktop coordinates (physical px on
    /// Windows/X11, AppKit logical points on macOS). `None` until a world
    /// pointer can be resolved, and once the world's drag is over.
    #[must_use]
    pub fn global_pointer(&self) -> Option<GlobalPoint> {
        self.active_phase_read()?;
        *self.global_pointer.read()
    }

    /// [`Self::global_pointer`] without subscribing.
    pub(super) fn global_pointer_peek(&self) -> Option<GlobalPoint> {
        self.active_phase()?;
        try_peek_copy(self.global_pointer).flatten()
    }

    /// Window-qualified source zone for the active world drag.
    #[must_use]
    pub fn source_location(&self) -> Option<ZoneLocation> {
        let anchor = self
            .active
            .try_read()
            .while_alive()
            .and_then(|anchor| *anchor)?;
        let dragging = matches!(
            anchor.phase_in(self.ctx.phase_state()),
            Some(WorldPhase::Dragging(_))
        );
        // Stay readable during a committed-but-unfinalized `on_drop` callback,
        // but clear during settle or after direct context cancellation.
        let delivering = anchor
            .session
            .is_some_and(|session| self.ctx.is_session(session));
        (dragging || delivering)
            .then_some(anchor.source_location)
            .flatten()
    }

    #[must_use]
    pub fn over_location(&self) -> Option<ZoneLocation> {
        if !self.ctx.dragging() {
            return None;
        }
        let location = (*self.over_location.read())?;
        (self.ctx.over() == Some(location.zone)).then_some(location)
    }

    pub(crate) fn over_location_peek(&self) -> Option<ZoneLocation> {
        if !self.ctx.dragging_peek() {
            return None;
        }
        let location = try_peek_copy(self.over_location).flatten()?;
        (self.ctx.over_peek() == Some(location.zone)).then_some(location)
    }

    /// Tracked pointer-drag session this world anchored, while the context
    /// still owns it (through drop delivery, until the source is notified).
    #[must_use]
    pub fn drag_session(&self) -> Option<DragSessionId> {
        self.anchor_peek()?
            .session
            .filter(|session| self.ctx.is_session(*session))
    }

    /// Subscribing token read so async pollers restart on `begin_from`.
    #[cfg_attr(
        not(all(feature = "desktop", any(target_os = "linux", target_os = "macos"))),
        allow(dead_code)
    )]
    pub(crate) fn drag_generation(&self) -> Option<WorldDragToken> {
        let anchor = self
            .active
            .try_read()
            .while_alive()
            .and_then(|anchor| *anchor)?;
        drag_token(anchor.phase_in(self.ctx.phase_state_peek())?)
    }

    pub(crate) fn drag_generation_peek(&self) -> Option<WorldDragToken> {
        drag_token(self.active_phase()?)
    }

    pub(crate) fn is_drag_generation(&self, token: WorldDragToken) -> bool {
        // A token exists only while the context is dragging the anchored drag.
        if self.drag_generation_peek() != Some(token) {
            return false;
        }
        token
            .session
            .is_none_or(|session| self.ctx.is_session(session))
    }

    pub(crate) fn is_drag_session(&self, session: DragSessionId) -> bool {
        self.drag_session() == Some(session)
    }

    pub(crate) fn commit_session(
        &self,
        session: DragSessionId,
        completion: DragCompletion,
    ) -> bool {
        if !self.is_drag_session(session) {
            return false;
        }
        let mut ctx = self.ctx;
        ctx.commit_source(session, completion)
    }

    pub(crate) fn finalize_session(&self, session: DragSessionId) -> bool {
        let Some(completion) = self.ctx.session_result(session) else {
            return false;
        };
        self.finish_session(session, completion)
    }

    pub(crate) fn finish_session(
        &self,
        session: DragSessionId,
        completion: DragCompletion,
    ) -> bool {
        let mut ctx = self.ctx;
        if !ctx.is_session(session) {
            return false;
        }
        // The anchor this session drives, if the world anchored it.
        let anchor = self
            .anchor_peek()
            .filter(|anchor| anchor.session == Some(session));
        let committed = ctx.session_result(session);
        let effective = committed.unwrap_or(completion);
        let finished = match (committed, completion) {
            (Some(_), _) => ctx.finalize_source(session),
            (None, DragCompletion::Dropped) => ctx.finish_source(session, DragCompletion::Dropped),
            (None, DragCompletion::Cancelled(reason)) => ctx.cancel_session(session, reason),
        };
        if !finished {
            return false;
        }
        // The source's completion callback may have synchronously started
        // (and re-anchored) a replacement drag; that drag owns the metadata now.
        if anchor.is_none() || self.anchor_peek() != anchor || ctx.dragging_peek() {
            return true;
        }
        if effective.is_dropped() && ctx.settling_peek() {
            self.transition_to_settling();
            self.clear_hover();
        } else {
            self.clear_world_state();
        }
        true
    }

    pub(crate) fn finish_untracked(&self, completion: DragCompletion) {
        let mut ctx = self.ctx;
        if let DragCompletion::Cancelled(reason) = completion {
            if ctx.dragging_peek() {
                ctx.cancel_with_reason(reason);
            }
        }
        if ctx.dragging_peek() {
            return;
        }
        if completion.is_dropped() && ctx.settling_peek() {
            self.transition_to_settling();
            self.clear_hover();
        } else {
            self.clear_world_state();
        }
    }

    pub(crate) fn finish_active(&self, session: Option<DragSessionId>, completion: DragCompletion) {
        match session {
            Some(session) => {
                let _ = self.finish_session(session, completion);
            }
            None => self.finish_untracked(completion),
        }
    }

    pub(crate) fn active_rect_in(
        &self,
        destination: WindowRecord<T>,
        pointer: Point,
    ) -> Option<Rect> {
        let source = self.ctx.source_rect_peek()?;
        let phase = self.active_phase()?;
        let scale = phase
            .origin_scale()
            .ratio(destination.geometry.scale())
            .get();
        let grab = self.ctx.grab_peek();
        Some(Rect::new(
            pointer.x - grab.x * scale,
            pointer.y - grab.y * scale,
            source.width * scale,
            source.height * scale,
        ))
    }

    pub(super) fn clear_world_state(&self) {
        clear_if_some(self.active);
        set_if_changed(self.modifiers, Modifiers::empty());
        clear_if_some(self.global_pointer);
        clear_if_some(self.presenting_window);
        clear_if_some(self.over_location);
        clear_if_some(self.settle_claim);
        self.clear_rejected_locations();
    }

    pub(super) fn set_rejected_locations(&self, locations: Vec<ZoneLocation>) {
        let locations = if self.ctx.dragging_peek() {
            locations
        } else {
            Vec::new()
        };
        let unchanged = self
            .rejected_locations
            .try_peek()
            .while_alive()
            .is_some_and(|current| *current == locations);
        if unchanged {
            if locations.is_empty() {
                let mut ctx = self.ctx;
                ctx.set_rejected_over(Vec::new());
            }
            return;
        }
        let mut zones: Vec<ZoneId> = locations.iter().map(|loc| loc.zone).collect();
        zones.sort_unstable();
        zones.dedup();
        let mut sig = self.rejected_locations;
        let _ = sig.try_write().while_alive().map(|mut w| *w = locations);
        let mut ctx = self.ctx;
        ctx.set_rejected_over(zones);
    }

    pub(super) fn enter_location(&self, location: ZoneLocation) {
        set_if_changed(self.over_location, Some(location));
        let mut ctx = self.ctx;
        ctx.enter(location.zone);
    }

    pub(super) fn clear_hover(&self) {
        // Clear before `ctx.leave` so monitors see consistent state and
        // synchronous re-entries are not clobbered.
        clear_if_some(self.over_location);
        let mut ctx = self.ctx;
        if let Some(over) = ctx.over_peek() {
            ctx.leave(over);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::core::monitor::CancelReason;
    use crate::core::types::{DragMode, DropEffect};
    use crate::test::harness::TestDom;

    thread_local! {
        static WORLD: RefCell<Option<DndWorld<String>>> = const { RefCell::new(None) };
        static COMPLETION: RefCell<Option<Callback<DragCompletion>>> = const { RefCell::new(None) };
        static REPLACEMENT_ORIGIN: RefCell<Option<WindowKey>> = const { RefCell::new(None) };
    }

    fn test_app() -> Element {
        let world = use_hook(DndWorld::<String>::new);
        let completion = use_callback(move |result: DragCompletion| {
            assert_eq!(result, DragCompletion::Dropped);
            let replacement =
                REPLACEMENT_ORIGIN.with_borrow(|key| key.expect("replacement origin"));
            let mut ctx = world.context();
            ctx.start(
                "replacement".to_string(),
                None,
                Point::new(20.0, 30.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            world.begin_from(replacement);
        });
        WORLD.with_borrow_mut(|slot| *slot = Some(world));
        COMPLETION.with_borrow_mut(|slot| *slot = Some(completion));
        rsx! {}
    }

    #[test]
    fn source_completion_started_drag_owns_replacement_metadata() {
        let mut dom = TestDom::new(test_app);
        dom.rebuild_in_place();
        let world = WORLD.with_borrow(|slot| slot.expect("test world"));
        let completion = COMPLETION.with_borrow(|slot| slot.expect("completion callback"));
        dom.in_runtime(|| {
            let original = WindowKey::auto();
            let replacement = WindowKey::auto();
            REPLACEMENT_ORIGIN.with_borrow_mut(|key| *key = Some(replacement));
            let mut ctx = world.context();
            let session = ctx.start_tracked(
                "original".to_string(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                completion,
            );
            world.begin_from(original);
            assert_eq!(world.drag_session(), Some(session));

            assert!(ctx.take().is_some());
            assert!(world.finish_session(session, DragCompletion::Dropped));

            assert!(ctx.dragging());
            assert_eq!(ctx.payload().as_deref(), Some("replacement"));
            assert_eq!(
                world.active_phase().map(WorldPhase::origin),
                Some(replacement)
            );
            assert_eq!(world.drag_session(), None);
            world.finish_untracked(DragCompletion::Cancelled(CancelReason::User));
        });
    }

    fn noop_completion_app() -> Element {
        let world = use_hook(DndWorld::<String>::new);
        let completion = use_callback(|_: DragCompletion| {});
        WORLD.with_borrow_mut(|slot| *slot = Some(world));
        COMPLETION.with_borrow_mut(|slot| *slot = Some(completion));
        rsx! {}
    }

    #[test]
    fn cancel_drag_falls_through_when_world_session_is_stale() {
        let mut dom = TestDom::new(noop_completion_app);
        dom.rebuild_in_place();
        let world = WORLD.with_borrow(|slot| slot.expect("test world"));
        let completion = COMPLETION.with_borrow(|slot| slot.expect("completion callback"));
        // Asserted outside the component: a panic while rendering is caught
        // and would not fail the test.
        dom.in_runtime(|| {
            let mut ctx = world.context();
            let session = ctx.start_tracked(
                "first".to_string(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                completion,
            );
            world.begin_from(WindowKey::auto());
            assert_eq!(world.drag_session(), Some(session));

            ctx.start(
                "untracked-replacement".to_string(),
                None,
                Point::new(20.0, 20.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            assert!(ctx.dragging());
            assert!(!ctx.is_session(session));
            assert_eq!(
                world.drag_session(),
                None,
                "the world never reports a session the context retired"
            );

            world.cancel_drag();
            assert!(!ctx.dragging());
            assert!(ctx.payload().is_none());
            assert_eq!(world.drag_session(), None);
        });
    }
}
