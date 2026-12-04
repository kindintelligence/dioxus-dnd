//! Pointer-session completion: commit a result before receiver code runs,
//! then notify the originating source exactly once.

use crate::core::access::TryAccess;
use dioxus::prelude::*;

use super::monitor::CancelReason;
use super::state::{DndContext, DragIdentity, DragPhase, DragStart};
use super::types::{DragId, DragSessionId};
#[cfg(test)]
use super::types::{DropEffect, Point, ZoneId};

/// Terminal outcome reported to a drag source when its gesture ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DragCompletion {
    /// A drop target accepted the payload.
    Dropped,
    /// The drag ended without a drop.
    Cancelled(CancelReason),
}

impl DragCompletion {
    #[must_use]
    pub const fn is_dropped(self) -> bool {
        matches!(self, Self::Dropped)
    }

    #[must_use]
    pub const fn cancel_reason(self) -> Option<CancelReason> {
        match self {
            Self::Dropped => None,
            Self::Cancelled(reason) => Some(reason),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StartPrep {
    Ready,
    Preempted,
}

#[derive(Clone, Copy)]
enum CompletionStatus {
    Pending,
    Committed(DragCompletion),
}

#[derive(Clone, Copy)]
pub(super) struct SourceCompletion {
    id: DragSessionId,
    callback: Callback<DragCompletion>,
    status: CompletionStatus,
}

impl<T: Clone + 'static> DndContext<T> {
    /// Begin a pointer drag whose source must be completed exactly once.
    #[cfg(test)]
    pub(crate) fn start_tracked(
        &mut self,
        payload: T,
        source: Option<ZoneId>,
        pointer: Point,
        grab: Point,
        effect: DropEffect,
        callback: Callback<DragCompletion>,
    ) -> DragSessionId {
        self.start_tracked_with_metadata(
            DragId::auto(),
            DragStart::new(payload, pointer)
                .with_source(source)
                .with_grab(grab)
                .with_effect(effect),
            callback,
        )
    }

    /// Begin a tracked pointer drag with full initial metadata installed before
    /// `Started` is emitted.
    pub(crate) fn start_tracked_with_metadata(
        &mut self,
        drag_id: DragId,
        start: DragStart<T>,
        callback: Callback<DragCompletion>,
    ) -> DragSessionId {
        self.start_tracked_inner(DragIdentity::Explicit(drag_id), start, callback)
    }

    /// Begin a tracked drag with a generated identity so mounted sources match
    /// by payload rather than explicit `DragId`.
    pub(crate) fn start_tracked_generated(
        &mut self,
        start: DragStart<T>,
        callback: Callback<DragCompletion>,
    ) -> DragSessionId {
        self.start_tracked_inner(DragIdentity::Generated, start, callback)
    }

    fn start_tracked_inner(
        &mut self,
        identity: DragIdentity,
        start: DragStart<T>,
        callback: Callback<DragCompletion>,
    ) -> DragSessionId {
        let id = DragSessionId::auto();
        if self.prepare_start() == StartPrep::Preempted {
            // Cancellation synchronously started a replacement; retire this source locally.
            callback.call(DragCompletion::Cancelled(CancelReason::Replaced));
            return id;
        }
        let mut completion = self.runtime.completion;
        completion.set(Some(SourceCompletion {
            id,
            callback,
            status: CompletionStatus::Pending,
        }));
        self.start_with_metadata(identity, Some(id), start);
        // Retire this session if a `Started` monitor synchronously replaced the drag.
        if self.drag_session_id_peek() != Some(id) && self.active_session() == Some(id) {
            self.cancel_session(id, CancelReason::Replaced);
        }
        id
    }

    /// Retire the active drag before starting a new one. Returns `Preempted` if
    /// cancellation synchronously started a replacement that must not be clobbered.
    pub(super) fn prepare_start(&mut self) -> StartPrep {
        if let Some(previous) = self.active_session() {
            self.cancel_session(previous, CancelReason::Replaced);
        } else if self.phase_peek() == DragPhase::Dragging {
            self.cancel_state(CancelReason::Replaced);
        } else if self.phase_peek() == DragPhase::Settling {
            // Drop already completed; interrupt only the visual settle glide.
            self.finish_settle();
        }
        if self.active_session().is_none() && self.phase_peek() != DragPhase::Dragging {
            StartPrep::Ready
        } else {
            StartPrep::Preempted
        }
    }

    /// Current pointer-gesture generation, if the source registered one.
    pub(crate) fn active_session(&self) -> Option<DragSessionId> {
        self.runtime
            .completion
            .try_read()
            .while_alive()?
            .as_ref()
            .map(|completion| completion.id)
    }

    pub(crate) fn is_session(&self, id: DragSessionId) -> bool {
        self.active_session() == Some(id)
    }

    pub(crate) fn session_result(&self, id: DragSessionId) -> Option<DragCompletion> {
        let completion = self
            .runtime
            .completion
            .try_read()
            .while_alive()?
            .filter(|completion| completion.id == id)?;
        match completion.status {
            CompletionStatus::Pending => None,
            CompletionStatus::Committed(result) => Some(result),
        }
    }

    /// Commit outcome before receiver callbacks run so a synchronous unmount
    /// finalizes this result instead of cancelling it.
    pub(crate) fn commit_source(&mut self, id: DragSessionId, result: DragCompletion) -> bool {
        let Some(mut slot) = self.runtime.completion.try_write().while_alive() else {
            return false;
        };
        let Some(completion) = slot.as_mut().filter(|c| c.id == id) else {
            return false;
        };
        if matches!(completion.status, CompletionStatus::Pending) {
            completion.status = CompletionStatus::Committed(result);
        }
        true
    }

    /// Fire a previously committed result exactly once.
    pub(crate) fn finalize_source(&mut self, id: DragSessionId) -> bool {
        let completion = {
            let Some(mut slot) = self.runtime.completion.try_write().while_alive() else {
                return false;
            };
            let Some(entry) = slot.as_ref().filter(|c| c.id == id) else {
                return false;
            };
            let CompletionStatus::Committed(result) = entry.status else {
                return false;
            };
            slot.take().map(|entry| (entry.callback, result))
        };
        let Some((callback, result)) = completion else {
            return false;
        };
        callback.call(result);
        true
    }

    pub(crate) fn finish_source(&mut self, id: DragSessionId, result: DragCompletion) -> bool {
        if !self.commit_source(id, result) {
            return false;
        }
        self.finalize_source(id)
    }

    /// Cancel this generation and notify its source exactly once.
    pub(crate) fn cancel_session(&mut self, id: DragSessionId, reason: CancelReason) -> bool {
        if !self.is_session(id) {
            return false;
        }
        if self.session_result(id).is_none() {
            self.cancel_state(reason);
            self.commit_source(id, DragCompletion::Cancelled(reason));
        }
        self.finalize_source(id)
    }

    /// Cancel a session during teardown without invoking its source callback
    /// (safety net when a source did not cancel itself).
    pub(crate) fn abandon_session(&mut self, id: DragSessionId, reason: CancelReason) -> bool {
        // Detach before `cancel_state` emits so a reentrant replacement drag
        // neither invokes this dead callback nor gets its own completion cleared.
        let Some(should_cancel) = (match self.runtime.completion.try_write().while_alive() {
            Some(mut slot) => match slot.as_ref().filter(|c| c.id == id) {
                Some(entry) => {
                    let pending = matches!(entry.status, CompletionStatus::Pending);
                    *slot = None;
                    Some(pending)
                }
                None => None,
            },
            None => None,
        }) else {
            return false;
        };
        if should_cancel {
            self.cancel_state(reason);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::core::state::DragState;
    use crate::core::types::Rect;
    use crate::test::harness::TestDom;

    thread_local! {
        static CONTEXT: RefCell<Option<DndContext<String>>> = const { RefCell::new(None) };
        static CALLBACK: RefCell<Option<Callback<DragCompletion>>> = const { RefCell::new(None) };
        static REPLACEMENT_CALLBACK: RefCell<Option<Callback<DragCompletion>>> = const { RefCell::new(None) };
        static COMPLETIONS: RefCell<Vec<DragCompletion>> = const { RefCell::new(Vec::new()) };
    }

    fn probe() -> Element {
        let state = use_store(DragState::<String>::default);
        let announcement = use_signal(String::new);
        let context = use_hook(|| DndContext::from_parts(state, announcement));
        let callback =
            use_callback(|result| COMPLETIONS.with_borrow_mut(|calls| calls.push(result)));
        let replacement_callback = use_callback(|result: DragCompletion| {
            assert!(!result.is_dropped());
            CONTEXT.with_borrow_mut(|slot| {
                slot.as_mut().expect("probe context").start_with_id(
                    DragId::new(777),
                    DragStart::new("callback replacement".to_string(), Point::default()),
                );
            });
        });
        CONTEXT.with_borrow_mut(|slot| *slot = Some(context));
        CALLBACK.with_borrow_mut(|slot| *slot = Some(callback));
        REPLACEMENT_CALLBACK.with_borrow_mut(|slot| *slot = Some(replacement_callback));
        rsx! {}
    }

    fn context() -> DndContext<String> {
        CONTEXT.with_borrow(|slot| slot.expect("probe context"))
    }

    fn completion_callback() -> Callback<DragCompletion> {
        CALLBACK.with_borrow(|slot| slot.expect("probe callback"))
    }

    fn replacement_callback() -> Callback<DragCompletion> {
        REPLACEMENT_CALLBACK.with_borrow(|slot| slot.expect("replacement callback"))
    }

    #[test]
    fn tracked_source_completion_is_exactly_once() {
        COMPLETIONS.with_borrow_mut(|calls| calls.clear());
        let mut dom = TestDom::new(probe);
        dom.rebuild_in_place();
        let mut dnd = context();

        let first = dom.in_runtime(|| {
            dnd.start_tracked(
                "first".into(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                completion_callback(),
            )
        });
        dom.in_runtime(|| {
            assert!(dnd.take().is_some());
            assert!(dnd.finish_source(first, DragCompletion::Dropped));
            assert!(!dnd.finish_source(first, DragCompletion::Cancelled(CancelReason::User)));
        });
        COMPLETIONS.with_borrow(|calls| assert_eq!(calls.as_slice(), &[DragCompletion::Dropped]));

        let second = dom.in_runtime(|| {
            dnd.start_tracked(
                "second".into(),
                None,
                Point::new(20.0, 20.0),
                Point::default(),
                DropEffect::Move,
                completion_callback(),
            )
        });
        dom.in_runtime(|| {
            assert!(
                !dnd.finish_source(first, DragCompletion::Dropped),
                "stale generation completed"
            );
            assert!(dnd.cancel_session(second, CancelReason::User));
            assert!(!dnd.cancel_session(second, CancelReason::User));
        });
        COMPLETIONS.with_borrow(|calls| {
            assert_eq!(
                calls.as_slice(),
                &[
                    DragCompletion::Dropped,
                    DragCompletion::Cancelled(CancelReason::User)
                ]
            )
        });
    }

    #[test]
    fn successful_source_completion_preserves_settle_payload() {
        COMPLETIONS.with_borrow_mut(|calls| calls.clear());
        let mut dom = TestDom::new(probe);
        dom.rebuild_in_place();
        let mut dnd = context();
        let session = dom.in_runtime(|| {
            dnd.start_tracked(
                "card".into(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                completion_callback(),
            )
        });
        dom.in_runtime(|| {
            assert!(dnd
                .take_settling(Rect::new(100.0, 100.0, 40.0, 40.0))
                .is_some());
            assert!(dnd.finish_source(session, DragCompletion::Dropped));
            assert!(!dnd.dragging());
            assert!(dnd.settling().is_some());
            assert_eq!(dnd.payload().as_deref(), Some("card"));
            dnd.finish_settle();
            assert!(dnd.payload().is_none());
        });
        COMPLETIONS.with_borrow(|calls| assert_eq!(calls.as_slice(), &[DragCompletion::Dropped]));
    }

    #[test]
    fn cancellation_callback_replacement_is_not_overwritten_by_outer_start() {
        let mut dom = TestDom::new(probe);
        dom.rebuild_in_place();
        let mut dnd = context();

        dom.in_runtime(|| {
            dnd.start_tracked(
                "first".into(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                replacement_callback(),
            );
            dnd.start_with_id(
                DragId::new(999),
                DragStart::new("outer start".to_string(), Point::default()),
            );

            assert_eq!(dnd.drag_id(), Some(DragId::new(777)));
            assert_eq!(dnd.payload().as_deref(), Some("callback replacement"));
            assert!(dnd.dragging());
            dnd.cancel();
        });
    }

    #[test]
    fn committed_success_survives_source_cleanup_during_delivery() {
        COMPLETIONS.with_borrow_mut(|calls| calls.clear());
        let mut dom = TestDom::new(probe);
        dom.rebuild_in_place();
        let mut dnd = context();
        let session = dom.in_runtime(|| {
            dnd.start_tracked(
                "card".into(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                completion_callback(),
            )
        });
        dom.in_runtime(|| {
            assert!(dnd.take().is_some());
            assert!(dnd.commit_source(session, DragCompletion::Dropped));
        });
        COMPLETIONS.with_borrow(|calls| assert!(calls.is_empty()));

        dom.in_runtime(|| assert!(dnd.cancel_session(session, CancelReason::SourceUnmounted)));
        COMPLETIONS.with_borrow(|calls| assert_eq!(calls.as_slice(), &[DragCompletion::Dropped]));
        dom.in_runtime(|| assert!(!dnd.finalize_source(session)));
    }

    #[test]
    fn abandon_session_preserves_monitor_started_replacement_completion() {
        COMPLETIONS.with_borrow_mut(|calls| calls.clear());
        let mut dom = TestDom::new(probe);
        dom.rebuild_in_place();
        let mut dnd = context();

        let replacement_session = std::rc::Rc::new(std::cell::Cell::new(None::<DragSessionId>));
        let monitor_replacement = replacement_session.clone();
        let monitor_id = dom.in_scope(ScopeId::APP, || {
            let mut monitor_dnd = dnd;
            let cb = completion_callback();
            let monitor_cb = Callback::new(move |event: crate::core::DndEvent<String>| {
                if matches!(event, crate::core::DndEvent::Cancelled { .. })
                    && monitor_replacement.get().is_none()
                {
                    let id = monitor_dnd.start_tracked(
                        "replacement".into(),
                        None,
                        Point::new(5.0, 5.0),
                        Point::default(),
                        DropEffect::Move,
                        cb,
                    );
                    monitor_replacement.set(Some(id));
                }
            });
            dnd.monitor_mut().subscribe(monitor_cb)
        });

        let first = dom.in_runtime(|| {
            dnd.start_tracked(
                "first".into(),
                None,
                Point::new(1.0, 1.0),
                Point::default(),
                DropEffect::Move,
                completion_callback(),
            )
        });
        dom.in_runtime(|| {
            assert!(dnd.abandon_session(first, CancelReason::SourceUnmounted));
            let replacement = replacement_session.get().expect("replacement started");
            assert!(dnd.is_session(replacement));
            assert!(dnd.dragging());
            assert_eq!(dnd.payload().as_deref(), Some("replacement"));
            assert!(dnd.take().is_some());
            assert!(dnd.finish_source(replacement, DragCompletion::Dropped));
            dnd.monitor_mut().unsubscribe(monitor_id);
        });
        COMPLETIONS.with_borrow(|calls| assert_eq!(calls.as_slice(), &[DragCompletion::Dropped]));
    }

    #[test]
    fn start_tracked_generated_uses_generated_identity_and_tracks_completion() {
        COMPLETIONS.with_borrow_mut(|calls| calls.clear());
        let mut dom = TestDom::new(probe);
        dom.rebuild_in_place();
        let mut dnd = context();

        let session = dom.in_runtime(|| {
            dnd.start_tracked_generated(
                DragStart::new("sim".into(), Point::new(15.0, 25.0)),
                completion_callback(),
            )
        });
        dom.in_runtime(|| {
            assert!(dnd.dragging());
            assert!(!dnd.has_explicit_drag_id());
            assert!(dnd.drag_id().is_some_and(DragId::is_auto));
            assert_eq!(dnd.drag_session_id(), Some(session));
            assert!(dnd.take().is_some());
            assert!(dnd.finish_source(session, DragCompletion::Dropped));
            assert!(!dnd.finish_source(session, DragCompletion::Dropped));
        });
        COMPLETIONS.with_borrow(|calls| assert_eq!(calls.as_slice(), &[DragCompletion::Dropped]));
    }
}
