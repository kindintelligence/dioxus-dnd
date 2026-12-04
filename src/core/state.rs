//! Shared drag state held in a Dioxus [`struct@Store`] for per-field
//! reactive subscriptions. Payloads stay in Rust memory (zero serialization);
//! browser `DataTransfer` interop lives in [`crate::external`].
//!
//! State machine: the drag phase (`Idle` / `Dragging` / `Settling`, with the
//! identity tokens minted for it) is one private field of [`DragState`], so it
//! lives in the store beside the data it describes. Every [`DndContext`] over
//! that store, and the multi-window world built on one, reads that field; none
//! keeps its own copy. Transition only through `DndContext` methods.

use std::fmt;

use dioxus::prelude::*;

use futures_util::future::AbortHandle;

use super::access::TryAccess;
use super::monitor::{CancelReason, DndEvent, DndMonitor, DragSnapshot, DropReceipt};
use super::session::{SourceCompletion, StartPrep};
use super::types::{
    DragGeneration, DragId, DragMode, DragSessionId, DropEffect, Point, PointerKind, Rect,
    SettleGeneration, ZoneId,
};
use super::world::WindowKey;

// Max CSS px jump to exact (0, 0) accepted as real motion; larger jumps to the
// origin are treated as synthetic webview artifacts.
const SYNTHETIC_ORIGIN_JUMP: f64 = 256.0;

/// Reactive state of an in-flight drag, backed by per-field [`macro@Store`] lenses.
#[derive(Store, Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DragState<T: 'static> {
    /// The payload currently being dragged, if any.
    pub payload: Option<T>,
    /// Zone the drag started from.
    pub source: Option<ZoneId>,
    /// Zone the pointer is currently over.
    pub over: Option<ZoneId>,
    /// Last known pointer position (client coordinates).
    pub pointer: Point,
    /// Where inside the dragged element the user grabbed it.
    pub grab: Point,
    /// Effect requested by the draggable.
    pub effect: DropEffect,
    /// How this drag is being driven (pointer with [`PointerKind`] vs keyboard).
    pub mode: DragMode,
    /// Client rect of the dragged element measured at pickup (`None` until
    /// measured or when unset by custom sources).
    pub source_rect: Option<Rect>,
    /// Payload of a completed keyboard drop awaiting focus restoration on
    /// remount; cleared when claimed or when the next drag starts.
    pub refocus: Option<T>,
    /// Destination rect of an active drop-settle glide. While `Some`,
    /// `dragging()` is false but `payload` stays readable.
    pub settle: Option<Rect>,
    /// The one record of where the drag lifecycle is. Private: only
    /// `DndContext` transitions move it.
    phase: PhaseState,
}

/// Input for starting a drag with an explicit identity; construct via
/// [`DragStart::new`] and builder methods.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DragStart<T> {
    pub payload: T,
    pub source: Option<ZoneId>,
    pub pointer: Point,
    pub grab: Point,
    pub effect: DropEffect,
    pub mode: DragMode,
    pub source_rect: Option<Rect>,
}

impl<T> DragStart<T> {
    /// Create a pointer drag at `pointer` with default grab and move effect.
    #[must_use]
    pub const fn new(payload: T, pointer: Point) -> Self {
        Self {
            payload,
            source: None,
            pointer,
            grab: Point::new(0.0, 0.0),
            effect: DropEffect::Move,
            mode: DragMode::Pointer(PointerKind::Mouse),
            source_rect: None,
        }
    }

    #[must_use]
    pub const fn with_source(mut self, source: Option<ZoneId>) -> Self {
        self.source = source;
        self
    }

    #[must_use]
    pub const fn with_grab(mut self, grab: Point) -> Self {
        self.grab = grab;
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

    /// Shorthand for `with_mode(DragMode::Pointer(pointer_kind))`.
    #[must_use]
    pub const fn with_pointer_kind(mut self, pointer_kind: PointerKind) -> Self {
        self.mode = DragMode::Pointer(pointer_kind);
        self
    }

    #[must_use]
    pub const fn with_source_rect(mut self, source_rect: Option<Rect>) -> Self {
        self.source_rect = source_rect;
        self
    }
}

pub(super) enum DragIdentity {
    Generated,
    Explicit(DragId),
}

impl<T> Default for DragState<T> {
    fn default() -> Self {
        Self {
            payload: None,
            source: None,
            over: None,
            pointer: Point::default(),
            grab: Point::default(),
            effect: DropEffect::default(),
            mode: DragMode::default(),
            source_rect: None,
            refocus: None,
            settle: None,
            phase: PhaseState::Idle,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DragPhase {
    #[default]
    Idle,
    Dragging,
    Settling,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ActiveDragIdentity {
    Unassigned,
    Generated(DragId),
    Explicit(DragId),
}

impl ActiveDragIdentity {
    const fn id(self) -> Option<DragId> {
        match self {
            Self::Unassigned => None,
            Self::Generated(id) | Self::Explicit(id) => Some(id),
        }
    }

    const fn is_explicit(self) -> bool {
        matches!(self, Self::Explicit(_))
    }
}

/// Composite identity token for an in-flight drag used to detect cancellation
/// or replacement across async boundaries and reentrant user callbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DragToken {
    id: Option<DragId>,
    session: Option<DragSessionId>,
    generation: DragGeneration,
}

/// The drag phase plus the identity tokens minted for it. Stored in
/// [`DragState`], so there is exactly one per store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PhaseState {
    #[default]
    Idle,
    Dragging {
        identity: ActiveDragIdentity,
        session: Option<DragSessionId>,
        generation: DragGeneration,
    },
    Settling {
        generation: SettleGeneration,
        /// The drag whose drop is settling (`None` when a store was handed to
        /// [`DndContext::from_parts`] already settling).
        drag_generation: Option<DragGeneration>,
    },
}

impl PhaseState {
    pub(crate) const fn phase(self) -> DragPhase {
        match self {
            Self::Idle => DragPhase::Idle,
            Self::Dragging { .. } => DragPhase::Dragging,
            Self::Settling { .. } => DragPhase::Settling,
        }
    }

    const fn drag_id(self) -> Option<DragId> {
        match self {
            Self::Dragging { identity, .. } => identity.id(),
            Self::Idle | Self::Settling { .. } => None,
        }
    }

    const fn identity_explicit(self) -> bool {
        match self {
            Self::Dragging { identity, .. } => identity.is_explicit(),
            Self::Idle | Self::Settling { .. } => false,
        }
    }

    const fn session(self) -> Option<DragSessionId> {
        match self {
            Self::Dragging { session, .. } => session,
            Self::Idle | Self::Settling { .. } => None,
        }
    }

    pub(crate) const fn drag_generation(self) -> Option<DragGeneration> {
        match self {
            Self::Dragging { generation, .. } => Some(generation),
            Self::Idle | Self::Settling { .. } => None,
        }
    }

    const fn active_drag_token(self) -> Option<DragToken> {
        match self {
            Self::Dragging {
                identity,
                session,
                generation,
            } => Some(DragToken {
                id: identity.id(),
                session,
                generation,
            }),
            Self::Idle | Self::Settling { .. } => None,
        }
    }

    pub(crate) const fn active_or_settle_drag_generation(self) -> Option<DragGeneration> {
        match self {
            Self::Dragging { generation, .. } => Some(generation),
            Self::Settling {
                drag_generation, ..
            } => drag_generation,
            Self::Idle => None,
        }
    }

    const fn settle_generation(self) -> Option<SettleGeneration> {
        match self {
            Self::Settling { generation, .. } => Some(generation),
            Self::Idle | Self::Dragging { .. } => None,
        }
    }

    /// The phase a store already holding `payload`/`settle` data is in when it
    /// has no recorded phase (a store built by hand for [`DndContext::from_parts`]).
    fn implied_by<T>(state: &DragState<T>) -> Self {
        if state.settle.is_some() {
            Self::Settling {
                generation: SettleGeneration::next(),
                drag_generation: None,
            }
        } else if state.payload.is_some() {
            Self::Dragging {
                identity: ActiveDragIdentity::Unassigned,
                session: None,
                generation: DragGeneration::next(),
            }
        } else {
            Self::Idle
        }
    }
}

/// A release waiting on rect reads before it lands: the drag it belongs to,
/// the joined window it lands in, and the handle that stops its reads.
#[derive(Clone)]
pub(crate) struct PendingRelease {
    pub(crate) token: DragToken,
    pub(crate) session: Option<DragSessionId>,
    pub(crate) window: Option<WindowKey>,
    pub(crate) reads: AbortHandle,
}

/// Per-handle sidecar: effect negotiation, rejection, source completion,
/// settle snapshot, a release waiting on rect reads, and monitors. Holds no
/// phase.
pub(super) struct DragRuntime<T: 'static> {
    /// The drag whose release is waiting on rect reads; inert once that drag
    /// is over.
    pending_release: CopyValue<Option<PendingRelease>>,
    proposed_effect: Signal<DropEffect>,
    rejected_over: Signal<Vec<ZoneId>>,
    pub(super) completion: CopyValue<Option<SourceCompletion>>,
    settle_snapshot: CopyValue<Option<DragSnapshot<T>>>,
    monitor: DndMonitor<T>,
}

impl<T> Copy for DragRuntime<T> {}
impl<T> Clone for DragRuntime<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> PartialEq for DragRuntime<T> {
    fn eq(&self, other: &Self) -> bool {
        self.pending_release == other.pending_release
            && self.proposed_effect == other.proposed_effect
            && self.rejected_over == other.rejected_over
            && self.completion == other.completion
            && self.settle_snapshot == other.settle_snapshot
            && self.monitor == other.monitor
    }
}

impl<T: Clone + 'static> DragRuntime<T> {
    fn new(initial_effect: DropEffect) -> Self {
        Self {
            pending_release: CopyValue::new(None),
            proposed_effect: Signal::new(initial_effect),
            rejected_over: Signal::new(Vec::new()),
            completion: CopyValue::new(None),
            settle_snapshot: CopyValue::new(None),
            monitor: DndMonitor::new(),
        }
    }
}

/// Handle to the shared drag state. Cheap to copy: it contains only Dioxus
/// store and signal keys.
pub struct DndContext<T: Clone + 'static> {
    state: Store<DragState<T>>,
    /// Screen-reader announcement channel, rendered by
    /// [`crate::a11y::LiveRegion`].
    announcement: Signal<String>,
    pub(super) runtime: DragRuntime<T>,
}

// Manual impls avoid derive adding `T: Copy` / `T: PartialEq` bounds.
impl<T: Clone + 'static> Copy for DndContext<T> {}
impl<T: Clone + 'static> Clone for DndContext<T> {
    fn clone(&self) -> Self {
        *self
    }
}
/// Compares provider handle identity (via the announcement signal), not drag state.
impl<T: Clone + 'static> PartialEq for DndContext<T> {
    fn eq(&self, other: &Self) -> bool {
        // Deliberately ignores private runtime sidecars so two `from_parts` handles stay equal.
        self.announcement == other.announcement
    }
}
impl<T: Clone + 'static> Eq for DndContext<T> {}
impl<T: Clone + 'static> fmt::Debug for DndContext<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DndContext")
            .field("phase", &self.phase_peek())
            .finish_non_exhaustive()
    }
}

impl<T: Clone + 'static> DndContext<T> {
    /// Wrap existing state. Prefer [`crate::core::hooks::use_dnd_provider`].
    ///
    /// Handles built over the same store share its data and drag phase. A
    /// store that already holds a `payload` (or `settle` rect) starts out
    /// dragging (or settling); after that only `DndContext` methods move the
    /// phase, so writing `payload` or `settle` on the store directly does not
    /// start, settle or end a drag (replacing the whole value does replace the
    /// phase: `DragState::default()` is idle). Source completion, monitors,
    /// the proposed effect and the settle snapshot stay with the handle that
    /// started the drag, so drive one drag through one handle.
    #[must_use]
    pub fn from_parts(state: Store<DragState<T>>, announcement: Signal<String>) -> Self {
        let (recorded, effect) = {
            let current = state.peek();
            (current.phase, current.effect)
        };
        let phase = match recorded {
            PhaseState::Idle => {
                let implied = PhaseState::implied_by(&state.peek());
                if implied != PhaseState::Idle {
                    state.phase().set(implied);
                }
                implied
            }
            recorded => recorded,
        };
        let initial_effect = match phase.phase() {
            DragPhase::Dragging => effect,
            DragPhase::Idle | DragPhase::Settling => DropEffect::default(),
        };
        Self {
            state,
            announcement,
            runtime: DragRuntime::new(initial_effect),
        }
    }

    /// Begin a drag. Notifies all fields (state transition).
    pub fn start(
        &mut self,
        payload: T,
        source: Option<ZoneId>,
        pointer: Point,
        grab: Point,
        effect: DropEffect,
        mode: DragMode,
    ) {
        if self.prepare_start() == StartPrep::Preempted {
            return;
        }
        self.start_with_metadata(
            DragIdentity::Generated,
            None,
            DragStart::new(payload, pointer)
                .with_source(source)
                .with_grab(grab)
                .with_effect(effect)
                .with_mode(mode),
        );
    }

    /// Begin a drag with a stable source identity.
    pub fn start_with_id(&mut self, id: DragId, start: DragStart<T>) {
        if self.prepare_start() == StartPrep::Preempted {
            return;
        }
        self.start_with_metadata(DragIdentity::Explicit(id), None, start);
    }

    pub(super) fn start_with_metadata(
        &mut self,
        identity: DragIdentity,
        session: Option<DragSessionId>,
        start: DragStart<T>,
    ) {
        let identity = match identity {
            DragIdentity::Generated => ActiveDragIdentity::Generated(DragId::auto()),
            DragIdentity::Explicit(id) => ActiveDragIdentity::Explicit(id),
        };
        self.clear_settle_snapshot();
        self.write_proposed_effect(start.effect);
        self.clear_rejected_over();
        self.state.set(DragState {
            payload: Some(start.payload),
            source: start.source,
            over: None,
            pointer: start.pointer,
            grab: start.grab,
            effect: start.effect,
            mode: start.mode,
            source_rect: start.source_rect,
            refocus: None,
            settle: None,
            phase: PhaseState::Dragging {
                identity,
                session,
                generation: DragGeneration::next(),
            },
        });
        self.runtime
            .monitor
            .emit_lazy(|| self.snapshot_peek().map(DndEvent::Started));
    }

    /// Record which pointer device drives the current drag for custom pointer sources.
    pub fn set_pointer_kind(&mut self, kind: PointerKind) {
        self.state.mode().set(DragMode::Pointer(kind));
    }

    /// Mark `payload` for focus restoration after a keyboard drop (see
    /// [`DragState::refocus`]).
    pub fn request_refocus(&mut self, payload: T) {
        self.state.refocus().set(Some(payload));
    }

    /// Claim a pending focus restoration if it matches `payload`; returns
    /// whether the caller should focus itself. First matching claimant
    /// wins - the request is consumed.
    #[must_use]
    pub fn claim_refocus(&mut self, payload: &T) -> bool
    where
        T: PartialEq,
    {
        let mut refocus = self.state.refocus();
        let hit = refocus.peek().as_ref() == Some(payload);
        if hit {
            refocus.set(None);
        }
        hit
    }

    /// Whether a keyboard focus-restoration request is pending (subscribes).
    pub(crate) fn has_refocus(&self) -> bool {
        self.alive() && self.state.refocus().read().is_some()
    }

    /// Whether a keyboard focus-restoration request is pending (non-reactive).
    #[must_use]
    pub(crate) fn has_refocus_peek(&self) -> bool {
        self.alive()
            && self
                .state
                .refocus()
                .try_peek()
                .while_alive()
                .is_some_and(|refocus| refocus.is_some())
    }

    /// Whether the active drag was released and is waiting on rect reads
    /// before it lands; host tracking and further releases stand down.
    pub(crate) fn release_pending(&self) -> bool {
        let Some(active) = self.active_drag_token_peek() else {
            return false;
        };
        self.runtime
            .pending_release
            .try_peek()
            .while_alive()
            .is_some_and(|pending| pending.as_ref().is_some_and(|p| p.token == active))
    }

    /// Record the active drag's release waiting on rect reads (`None` once it landed).
    pub(crate) fn set_pending_release(&mut self, release: Option<PendingRelease>) {
        if let Some(mut pending) = self.runtime.pending_release.try_write().while_alive() {
            *pending = release;
        }
    }

    /// Stop the active drag's release if it is waiting to land in `window`,
    /// which closed: its rect reads would never answer. Returns the abandoned
    /// release, which the caller must cancel.
    pub(crate) fn abandon_release_into(&mut self, window: WindowKey) -> Option<PendingRelease> {
        let active = self.active_drag_token_peek()?;
        let mut pending = self.runtime.pending_release.try_write().while_alive()?;
        let abandoned =
            pending.take_if(|release| release.token == active && release.window == Some(window))?;
        abandoned.reads.abort();
        Some(abandoned)
    }

    /// Stop any release waiting on rect reads: its provider is unmounting.
    pub(crate) fn abandon_release(&mut self) {
        if let Some(mut pending) = self.runtime.pending_release.try_write().while_alive() {
            if let Some(release) = pending.take() {
                release.reads.abort();
            }
        }
    }

    /// Record the dragged element's client rect for custom drag sources (see
    /// [`DragState::source_rect`]).
    pub fn set_source_rect(&mut self, rect: Option<Rect>) {
        self.state.source_rect().set(rect);
    }

    /// Updates grab offset when async source-rect measurement resolves after promotion.
    pub(crate) fn set_grab(&mut self, grab: Point) {
        self.state.grab().set(grab);
    }

    /// Update the tracked pointer position (granular: only `pointer`
    /// subscribers rerun).
    ///
    /// Exact `(0, 0)` jumps exceeding 256 CSS px from the previous sample are
    /// ignored to filter synthetic webview artifacts.
    pub fn update_pointer(&mut self, pointer: Point) {
        if !pointer.is_finite() {
            return;
        }
        let previous = *self.state.pointer().peek();
        if previous == pointer {
            return;
        }
        if pointer.x == 0.0
            && pointer.y == 0.0
            && previous.distance_to(pointer) > SYNTHETIC_ORIGIN_JUMP
        {
            return;
        }
        self.state.pointer().set(pointer);
        self.runtime
            .monitor
            .emit_lazy(|| self.snapshot_peek().map(DndEvent::Moved));
    }

    /// Wake `pointer()` subscribers without moving the pointer, for when the
    /// zones moved under it (a scroll): views that place things from the
    /// pointer and a cached zone rect recompute against the fresh rects.
    pub(crate) fn renotify_pointer(&mut self) {
        if self.phase_peek() != DragPhase::Dragging {
            return;
        }
        let pointer = *self.state.pointer().peek();
        self.state.pointer().set(pointer);
    }

    fn write_proposed_effect(&mut self, effect: DropEffect) {
        if self
            .runtime
            .proposed_effect
            .try_peek()
            .while_alive()
            .is_some_and(|current| *current != effect)
        {
            if let Some(mut slot) = self.runtime.proposed_effect.try_write().while_alive() {
                *slot = effect;
            }
        }
    }

    /// Records the modifier-adjusted effect so async rect refreshes reuse it.
    pub(crate) fn set_proposed_effect(&mut self, effect: DropEffect) {
        if self.phase_peek() == DragPhase::Dragging {
            self.write_proposed_effect(effect);
        }
    }

    fn clear_rejected_over(&mut self) {
        if self
            .runtime
            .rejected_over
            .try_peek()
            .while_alive()
            .is_some_and(|current| !current.is_empty())
        {
            if let Some(mut slot) = self.runtime.rejected_over.try_write().while_alive() {
                slot.clear();
            }
        }
    }

    fn clear_settle_snapshot(&mut self) {
        if self
            .runtime
            .settle_snapshot
            .try_read()
            .while_alive()
            .is_some_and(|snap| snap.is_some())
        {
            if let Some(mut slot) = self.runtime.settle_snapshot.try_write().while_alive() {
                *slot = None;
            }
        }
    }

    /// Record zones under the pointer that rejected the active drag (equality-guarded).
    pub(crate) fn set_rejected_over(&mut self, zones: Vec<ZoneId>) {
        if self.phase_peek() != DragPhase::Dragging {
            self.clear_rejected_over();
            return;
        }
        if self
            .runtime
            .rejected_over
            .try_peek()
            .while_alive()
            .is_some_and(|current| *current == zones)
        {
            return;
        }
        if let Some(mut slot) = self.runtime.rejected_over.try_write().while_alive() {
            *slot = zones;
        }
    }

    /// Mark `zone` as hovered. Granular: only `over` subscribers rerun.
    /// A no-op unless a drag is currently in flight.
    pub fn enter(&mut self, zone: ZoneId) {
        if self.phase_peek() != DragPhase::Dragging {
            return;
        }
        let previous = self.over_peek();
        if previous == Some(zone) {
            return;
        }
        self.state.over().set(Some(zone));
        self.runtime.monitor.emit_lazy(|| {
            self.snapshot_peek().map(|drag| DndEvent::TargetChanged {
                drag,
                previous,
                current: Some(zone),
            })
        });
    }

    /// Clear hover, but only if `zone` is still the hovered one (avoids
    /// enter/leave races between adjacent zones). A no-op unless a drag is
    /// currently in flight.
    pub fn leave(&mut self, zone: ZoneId) {
        if self.phase_peek() != DragPhase::Dragging {
            return;
        }
        let previous = self.over_peek();
        if previous == Some(zone) {
            self.state.over().set(None);
            self.runtime.monitor.emit_lazy(|| {
                self.snapshot_peek().map(|drag| DndEvent::TargetChanged {
                    drag,
                    previous,
                    current: None,
                })
            });
        }
    }

    /// Reset the per-handle sidecar after the store went back to idle.
    fn reset_runtime_to_idle(&mut self) {
        self.clear_settle_snapshot();
        self.write_proposed_effect(DropEffect::default());
        self.clear_rejected_over();
    }

    /// Consume the payload on a successful drop. Returns `(payload, source)`.
    /// After this, `dragging()` is false.
    #[must_use]
    pub fn take(&mut self) -> Option<(T, Option<ZoneId>)> {
        if self.phase_peek() != DragPhase::Dragging {
            return None;
        }
        let (payload, source) = {
            let mut s = self.state.write();
            let payload = s.payload.take()?;
            let source = s.source;
            *s = DragState::default();
            (payload, source)
        };
        self.reset_runtime_to_idle();
        Some((payload, source))
    }

    /// Consume the payload like [`Self::take`], entering the settling phase
    /// instead of resetting: `dragging()` becomes false and `over()` clears,
    /// while `payload()` stays readable until [`Self::finish_settle`].
    ///
    /// In a joined [`crate::core::world::DndWorld`], call
    /// [`crate::core::world::DndWorld::claim_settle`] first.
    #[must_use]
    pub fn take_settling(&mut self, to: Rect) -> Option<(T, Option<ZoneId>)> {
        if self.phase_peek() != DragPhase::Dragging {
            return None;
        }
        let snapshot = self.snapshot_peek();
        let mut s = self.state.write();
        let payload = s.payload.clone()?;
        let source = s.source;
        s.over = None;
        s.settle = Some(to);
        s.phase = PhaseState::Settling {
            generation: SettleGeneration::next(),
            drag_generation: s.phase.drag_generation(),
        };
        drop(s);
        if let Some(mut slot) = self.runtime.settle_snapshot.try_write().while_alive() {
            *slot = snapshot;
        }
        self.write_proposed_effect(DropEffect::default());
        self.clear_rejected_over();
        Some((payload, source))
    }

    /// Retarget an in-flight settle glide to `to`. No-op unless settling.
    pub fn retarget_settle(&mut self, to: Rect) {
        let mut settle = self.state.settle();
        // Equality guard prevents an infinite effect -> write -> effect loop, since
        // signal writes notify even on equal values.
        if settle.peek().is_some() && *settle.peek() != Some(to) {
            settle.set(Some(to));
        }
    }

    /// End the settling phase and reset all state. A no-op unless currently
    /// settling, so a late `transitionend` can never clobber a new drag.
    pub fn finish_settle(&mut self) {
        if self.phase_peek() == DragPhase::Settling {
            self.state.set(DragState::default());
            self.reset_runtime_to_idle();
        }
    }

    /// Monotonic generation token of the active settle, if any, used to reject
    /// stale completions via [`Self::finish_settle_generation`].
    #[must_use]
    pub fn settle_generation(&self) -> Option<SettleGeneration> {
        self.phase_state().settle_generation()
    }

    pub(crate) fn settle_generation_peek(&self) -> Option<SettleGeneration> {
        self.phase_state_peek().settle_generation()
    }

    /// End the settling phase only if `generation` still matches the active
    /// settle. Returns whether this call actually finished the settle.
    #[must_use]
    pub fn finish_settle_generation(&mut self, generation: SettleGeneration) -> bool {
        if self.settle_generation_peek() != Some(generation) {
            return false;
        }
        self.finish_settle();
        true
    }

    pub(crate) fn phase_peek(&self) -> DragPhase {
        self.phase_state_peek().phase()
    }

    /// The stored phase (subscribes to it); `Idle` once the store is gone.
    pub(crate) fn phase_state(&self) -> PhaseState {
        if !self.alive() {
            return PhaseState::Idle;
        }
        self.state.phase().cloned()
    }

    /// The stored phase without subscribing; `Idle` once the store is gone.
    pub(crate) fn phase_state_peek(&self) -> PhaseState {
        if !self.alive() {
            return PhaseState::Idle;
        }
        *self.state.phase().peek()
    }

    /// Dead-safe liveness check for destructors: `Store` lens reads panic on a
    /// dropped store (even `try_` variants), whereas `Signal::try_peek` does not.
    pub(crate) fn alive(&self) -> bool {
        self.announcement.try_peek().while_alive().is_some()
    }

    /// Abort the drag and reset all state.
    pub fn cancel(&mut self) {
        self.cancel_with_reason(CancelReason::User);
    }

    /// Abort the drag with an explicit reason for monitor consumers.
    pub fn cancel_with_reason(&mut self, reason: CancelReason) {
        if self.phase_peek() == DragPhase::Settling {
            self.finish_settle();
            return;
        }
        if let Some(session) = self.drag_session_id_peek() {
            if self.cancel_session(session, reason) {
                return;
            }
        }
        self.cancel_state(reason);
    }

    pub(super) fn cancel_state(&mut self, reason: CancelReason) {
        if self.phase_peek() == DragPhase::Idle {
            return;
        }
        let snapshot = (self.phase_peek() == DragPhase::Dragging
            && self.runtime.monitor.has_listeners())
        .then(|| self.snapshot_peek())
        .flatten();
        self.state.set(DragState::default());
        self.reset_runtime_to_idle();
        if let Some(drag) = snapshot {
            self.runtime
                .monitor
                .emit(DndEvent::Cancelled { drag, reason });
        }
    }

    // --- read accessors -----------------------------------------------
    // Field-lens reads subscribe only to the accessed field.

    /// Is a drag currently in flight? False while a completed drop is still
    /// settling, even though [`Self::payload`] remains readable.
    #[must_use]
    pub fn dragging(&self) -> bool {
        self.phase_state().phase() == DragPhase::Dragging
    }

    /// Destination rect of a drop currently settling (see
    /// [`Self::take_settling`]), if any.
    #[must_use]
    pub fn settling(&self) -> Option<Rect> {
        (self.phase_state().phase() == DragPhase::Settling)
            .then(|| self.state.settle().cloned())
            .flatten()
    }

    pub(crate) fn dragging_peek(&self) -> bool {
        self.phase_peek() == DragPhase::Dragging
    }

    pub(crate) fn settling_peek(&self) -> bool {
        self.phase_peek() == DragPhase::Settling
    }

    pub(crate) fn settling_rect_peek(&self) -> Option<Rect> {
        if self.phase_peek() != DragPhase::Settling {
            return None;
        }
        *self.state.settle().peek()
    }

    /// Clone of the current payload, if dragging or settling.
    #[must_use]
    pub fn payload(&self) -> Option<T> {
        self.state.payload().cloned()
    }

    pub(crate) fn payload_peek(&self) -> Option<T> {
        self.state.payload().peek().clone()
    }

    /// Inspect the active or settling payload by reference without cloning `T`
    /// (subscribes to the `payload` field lens; `f` must not mutate drag state).
    pub(crate) fn with_payload<R>(&self, f: impl FnOnce(Option<&T>) -> R) -> R {
        let payload = self.state.payload();
        let guard = payload.read();
        f(guard.as_ref())
    }

    /// Whether a drag or settle payload is currently present (subscribes to
    /// `payload`, without cloning `T`).
    pub(crate) fn has_payload(&self) -> bool {
        self.with_payload(|payload| payload.is_some())
    }

    /// Inspect the active or settling payload by reference without subscribing
    /// or cloning `T` (`f` must not mutate drag state).
    pub(crate) fn with_payload_peek<R>(&self, f: impl FnOnce(Option<&T>) -> R) -> R {
        let payload = self.state.payload();
        let guard = payload.peek();
        f(guard.as_ref())
    }

    /// Stable identity of the active draggable.
    #[must_use]
    pub fn drag_id(&self) -> Option<DragId> {
        self.phase_state().drag_id()
    }

    pub(crate) fn drag_id_peek(&self) -> Option<DragId> {
        self.phase_state_peek().drag_id()
    }

    /// Whether the active source deliberately supplied its stable id.
    #[must_use]
    pub fn has_explicit_drag_id(&self) -> bool {
        self.phase_state().identity_explicit()
    }

    /// Fresh identity of the active tracked pointer gesture.
    #[must_use]
    pub fn drag_session_id(&self) -> Option<DragSessionId> {
        self.phase_state().session()
    }

    pub(crate) fn drag_session_id_peek(&self) -> Option<DragSessionId> {
        self.phase_state_peek().session()
    }

    pub(crate) fn active_drag_token_peek(&self) -> Option<DragToken> {
        self.phase_state_peek().active_drag_token()
    }

    pub(crate) fn drag_generation_peek(&self) -> Option<DragGeneration> {
        self.phase_state_peek().drag_generation()
    }

    pub(crate) fn active_or_settle_drag_generation_peek(&self) -> Option<DragGeneration> {
        self.phase_state_peek().active_or_settle_drag_generation()
    }

    pub(crate) fn settle_snapshot(&self) -> Option<DragSnapshot<T>> {
        if !self.settling_peek() {
            return None;
        }
        self.runtime
            .settle_snapshot
            .try_read()
            .while_alive()
            .and_then(|snap| snap.clone())
    }

    /// Zone currently hovered.
    #[must_use]
    pub fn over(&self) -> Option<ZoneId> {
        self.state.over().cloned()
    }

    pub(crate) fn over_peek(&self) -> Option<ZoneId> {
        *self.state.over().peek()
    }

    /// Zones under the pointer that rejected the active drag.
    #[must_use]
    pub fn rejected_over(&self) -> Vec<ZoneId> {
        if !self.dragging() {
            return Vec::new();
        }
        self.runtime
            .rejected_over
            .try_read()
            .while_alive()
            .map(|zones| zones.clone())
            .unwrap_or_default()
    }

    /// Whether `zone` is currently under the pointer and rejecting the active drag.
    #[must_use]
    pub fn is_rejected_over(&self, zone: ZoneId) -> bool {
        if !self.dragging() {
            return false;
        }
        self.runtime
            .rejected_over
            .try_read()
            .while_alive()
            .is_some_and(|zones| zones.contains(&zone))
    }

    /// Zone the drag started from.
    #[must_use]
    pub fn source(&self) -> Option<ZoneId> {
        self.state.source().cloned()
    }

    pub(crate) fn source_peek(&self) -> Option<ZoneId> {
        *self.state.source().peek()
    }

    /// Last known pointer position.
    #[must_use]
    pub fn pointer(&self) -> Point {
        self.state.pointer().cloned()
    }

    pub(crate) fn pointer_peek(&self) -> Point {
        *self.state.pointer().peek()
    }

    /// Grab offset inside the dragged element.
    #[must_use]
    pub fn grab(&self) -> Point {
        self.state.grab().cloned()
    }

    pub(crate) fn grab_peek(&self) -> Point {
        *self.state.grab().peek()
    }

    /// Client rect of the dragged element measured at pickup, if available.
    #[must_use]
    pub fn source_rect(&self) -> Option<Rect> {
        self.state.source_rect().cloned()
    }

    pub(crate) fn source_rect_peek(&self) -> Option<Rect> {
        *self.state.source_rect().peek()
    }

    /// Effect the drag was started with.
    #[must_use]
    pub fn effect(&self) -> DropEffect {
        self.state.effect().cloned()
    }

    pub(crate) fn effect_peek(&self) -> DropEffect {
        *self.state.effect().peek()
    }

    pub(crate) fn proposed_effect(&self) -> DropEffect {
        *self.runtime.proposed_effect.read()
    }

    pub(crate) fn proposed_effect_peek(&self) -> DropEffect {
        if self.phase_peek() != DragPhase::Dragging {
            return DropEffect::default();
        }
        self.runtime
            .proposed_effect
            .try_peek()
            .while_alive()
            .map(|effect| *effect)
            .unwrap_or_default()
    }

    /// How the current drag is being driven.
    #[must_use]
    pub fn mode(&self) -> DragMode {
        self.state.mode().cloned()
    }

    pub(crate) fn mode_peek(&self) -> DragMode {
        *self.state.mode().peek()
    }

    /// Which pointer device drives the current drag (`None` for keyboard drags).
    #[must_use]
    pub fn pointer_kind(&self) -> Option<PointerKind> {
        self.mode().pointer_kind()
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn pointer_kind_peek(&self) -> Option<PointerKind> {
        self.mode_peek().pointer_kind()
    }

    /// Complete monitor snapshot of the active drag. Returns `None` when
    /// idle or settling.
    #[must_use]
    pub fn snapshot(&self) -> Option<DragSnapshot<T>> {
        if !self.dragging() {
            return None;
        }
        Some(DragSnapshot {
            id: self.drag_id()?,
            session: self.drag_session_id(),
            payload: self.payload()?,
            source: self.source(),
            over: self.over(),
            pointer: self.pointer(),
            grab: self.grab(),
            effect: self.effect(),
            mode: self.mode(),
            source_rect: self.source_rect(),
        })
    }

    pub(crate) fn snapshot_peek(&self) -> Option<DragSnapshot<T>> {
        let phase = self.phase_state_peek();
        if phase.phase() != DragPhase::Dragging {
            return None;
        }
        Some(DragSnapshot {
            id: phase.drag_id()?,
            session: phase.session(),
            payload: self.state.payload().peek().clone()?,
            source: *self.state.source().peek(),
            over: *self.state.over().peek(),
            pointer: *self.state.pointer().peek(),
            grab: *self.state.grab().peek(),
            effect: *self.state.effect().peek(),
            mode: *self.state.mode().peek(),
            source_rect: *self.state.source_rect().peek(),
        })
    }

    pub(crate) fn monitor_mut(&mut self) -> DndMonitor<T> {
        self.runtime.monitor
    }

    pub(crate) fn emit_dropped(&self, receipt: DropReceipt<T>) {
        self.runtime.monitor.emit(DndEvent::Dropped(receipt));
    }

    pub(crate) fn monitor_has_listeners(&self) -> bool {
        self.runtime.monitor.has_listeners()
    }

    /// Push a screen-reader announcement rendered by [`crate::a11y::LiveRegion`].
    pub fn announce(&mut self, msg: impl Into<String>) {
        self.announcement.set(msg.into());
    }

    /// The current announcement text.
    #[must_use]
    pub fn announcement(&self) -> String {
        self.announcement.read().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::harness::TestDom;

    #[test]
    fn update_pointer_ignores_non_finite_and_proposed_effect_tracks_lifecycle() {
        let mut dom = TestDom::new(|| {
            let state = use_store(DragState::<u8>::default);
            let announcement = use_signal(String::new);
            let mut dnd = use_hook(|| DndContext::from_parts(state, announcement));

            dnd.start(
                1,
                None,
                Point::new(12.0, 34.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            dnd.update_pointer(Point::new(f64::NAN, 10.0));
            dnd.update_pointer(Point::new(10.0, f64::INFINITY));
            assert_eq!(dnd.pointer_peek(), Point::new(12.0, 34.0));

            assert_eq!(dnd.proposed_effect_peek(), DropEffect::Move);
            dnd.set_proposed_effect(DropEffect::Copy);
            assert_eq!(dnd.proposed_effect_peek(), DropEffect::Copy);
            assert_eq!(dnd.settling_rect_peek(), None);

            dnd.set_rejected_over(vec![ZoneId::new(4)]);
            assert_eq!(dnd.rejected_over(), vec![ZoneId::new(4)]);
            assert!(dnd.is_rejected_over(ZoneId::new(4)));
            assert!(!dnd.is_rejected_over(ZoneId::new(5)));

            let dest = Rect::new(50.0, 60.0, 40.0, 20.0);
            assert!(dnd.settle_snapshot().is_none());
            assert!(dnd.take_settling(dest).is_some());
            assert_eq!(dnd.settling_rect_peek(), Some(dest));
            assert_eq!(dnd.settle_snapshot().map(|s| s.payload), Some(1));
            assert_eq!(dnd.proposed_effect_peek(), DropEffect::default());
            assert!(dnd.rejected_over().is_empty());
            assert!(!dnd.is_rejected_over(ZoneId::new(4)));

            dnd.finish_settle();
            assert_eq!(dnd.settling_rect_peek(), None);
            assert!(dnd.settle_snapshot().is_none());

            // Starting a replacement drag clears any prior settle snapshot.
            dnd.start(
                2,
                None,
                Point::new(1.0, 2.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            assert!(dnd.take_settling(dest).is_some());
            assert_eq!(dnd.settle_snapshot().map(|s| s.payload), Some(2));
            dnd.start(
                3,
                None,
                Point::new(3.0, 4.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            assert!(dnd.settle_snapshot().is_none());
            dnd.cancel();
            assert!(dnd.settle_snapshot().is_none());

            // Non-reactive refocus presence probe tracks request/claim/start lifecycle.
            assert!(!dnd.has_refocus_peek());
            dnd.request_refocus(9);
            assert!(dnd.has_refocus_peek());
            assert!(!dnd.claim_refocus(&8));
            assert!(dnd.has_refocus_peek());
            assert!(dnd.claim_refocus(&9));
            assert!(!dnd.has_refocus_peek());
            dnd.request_refocus(10);
            assert!(dnd.has_refocus_peek());
            dnd.start(
                4,
                None,
                Point::new(0.0, 0.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            assert!(!dnd.has_refocus_peek());
            dnd.cancel();
            rsx! {}
        });
        dom.rebuild_in_place();
    }
}
