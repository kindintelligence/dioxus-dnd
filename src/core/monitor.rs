//! Application-wide drag lifecycle monitoring.

use crate::core::access::TryAccess;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;

use super::{DragId, DragMode, DragSessionId, DropEffect, DropOutcome, Point, Rect, ZoneId};

static NEXT_MONITOR: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MonitorId(u64);

impl MonitorId {
    fn next() -> Self {
        Self(NEXT_MONITOR.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DragSnapshot<T> {
    pub id: DragId,
    pub session: Option<DragSessionId>,
    pub payload: T,
    pub source: Option<ZoneId>,
    pub over: Option<ZoneId>,
    pub pointer: Point,
    pub grab: Point,
    pub effect: DropEffect,
    pub mode: DragMode,
    pub source_rect: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DropReceipt<T> {
    pub drag: DragSnapshot<T>,
    pub outcome: DropOutcome<T>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CancelReason {
    User,
    PointerCancelled,
    NoTarget,
    SourceUnmounted,
    Replaced,
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum DndEvent<T> {
    Started(DragSnapshot<T>),
    Moved(DragSnapshot<T>),
    TargetChanged {
        drag: DragSnapshot<T>,
        previous: Option<ZoneId>,
        current: Option<ZoneId>,
    },
    Dropped(DropReceipt<T>),
    Cancelled {
        drag: DragSnapshot<T>,
        reason: CancelReason,
    },
}

struct DispatchState<T> {
    dispatching: bool,
    queue: VecDeque<DndEvent<T>>,
}

pub(crate) struct DndMonitor<T: 'static> {
    listeners: CopyValue<Vec<(MonitorId, Callback<DndEvent<T>>)>>,
    dispatch: CopyValue<DispatchState<T>>,
}

impl<T> Copy for DndMonitor<T> {}
impl<T> Clone for DndMonitor<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> PartialEq for DndMonitor<T> {
    fn eq(&self, other: &Self) -> bool {
        self.listeners == other.listeners && self.dispatch == other.dispatch
    }
}

impl<T: Clone + 'static> DndMonitor<T> {
    pub(crate) fn new() -> Self {
        Self {
            listeners: CopyValue::new(Vec::new()),
            dispatch: CopyValue::new(DispatchState {
                dispatching: false,
                queue: VecDeque::new(),
            }),
        }
    }

    pub(crate) fn subscribe(&mut self, callback: Callback<DndEvent<T>>) -> MonitorId {
        let id = MonitorId::next();
        if let Some(mut listeners) = self.listeners.try_write().while_alive() {
            listeners.push((id, callback));
        }
        id
    }

    pub(crate) fn unsubscribe(&mut self, id: MonitorId) {
        if let Some(mut listeners) = self.listeners.try_write().while_alive() {
            listeners.retain(|(candidate, _)| *candidate != id);
        }
    }

    pub(crate) fn has_listeners(&self) -> bool {
        self.listeners
            .try_read()
            .while_alive()
            .is_some_and(|listeners| !listeners.is_empty())
    }

    pub(crate) fn emit_lazy(&self, build: impl FnOnce() -> Option<DndEvent<T>>) {
        if !self.has_listeners() {
            return;
        }
        if let Some(event) = build() {
            self.emit(event);
        }
    }

    pub(crate) fn emit(&self, event: DndEvent<T>) {
        if !self.has_listeners() {
            return;
        }
        let mut dispatch = self.dispatch;
        {
            let Some(mut state) = dispatch.try_write().while_alive() else {
                return;
            };
            state.queue.push_back(event);
            if state.dispatching {
                return;
            }
            state.dispatching = true;
        }
        let _guard = DispatchGuard { dispatch };

        loop {
            let next_event = dispatch
                .try_write()
                .while_alive()
                .and_then(|mut state| state.queue.pop_front());
            let Some(event) = next_event else {
                break;
            };

            let single = self
                .listeners
                .try_read()
                .while_alive()
                .and_then(|listeners| match listeners.as_slice() {
                    [(_, callback)] => Some(*callback),
                    _ => None,
                });
            if let Some(callback) = single {
                callback.call(event);
                continue;
            }

            let callbacks: Vec<_> = self
                .listeners
                .try_read()
                .while_alive()
                .map(|listeners| listeners.clone())
                .unwrap_or_default();
            if let Some(((last_id, last_callback), rest)) = callbacks.split_last() {
                for &(listener_id, callback) in rest {
                    let still_subscribed =
                        self.listeners
                            .try_read()
                            .while_alive()
                            .is_some_and(|listeners| {
                                listeners.iter().any(|(id, _)| *id == listener_id)
                            });
                    if still_subscribed {
                        callback.call(event.clone());
                    }
                }
                let still_subscribed = self
                    .listeners
                    .try_read()
                    .while_alive()
                    .is_some_and(|listeners| listeners.iter().any(|(id, _)| *id == *last_id));
                if still_subscribed {
                    last_callback.call(event);
                }
            }
        }
    }
}

struct DispatchGuard<T: 'static> {
    dispatch: CopyValue<DispatchState<T>>,
}

impl<T: 'static> Drop for DispatchGuard<T> {
    fn drop(&mut self) {
        if let Some(mut state) = self.dispatch.try_write().while_alive() {
            state.queue.clear();
            state.dispatching = false;
        }
    }
}

/// Observe every drag lifecycle event from the nearest provider.
pub fn use_dnd_monitor<T: Clone + 'static>(handler: impl FnMut(DndEvent<T>) + 'static) {
    let mut dnd = crate::core::use_dnd::<T>();
    let callback = use_callback(handler);
    let id = use_hook(move || dnd.monitor_mut().subscribe(callback));
    use_drop(move || dnd.monitor_mut().unsubscribe(id));
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use crate::test::harness::{expect_panic, TestDom};

    fn sample_event(id: u32) -> DndEvent<u32> {
        DndEvent::Started(DragSnapshot {
            id: DragId::new(id),
            session: None,
            payload: id,
            source: None,
            over: None,
            pointer: Point::default(),
            grab: Point::default(),
            effect: DropEffect::Move,
            mode: DragMode::default(),
            source_rect: None,
        })
    }

    fn monitor_unsubscribe_probe() -> Element {
        let mut monitor = DndMonitor::<u32>::new();
        let second_id = Rc::new(Cell::new(None));
        let second_called = Rc::new(Cell::new(0usize));

        let mut unsub_monitor = monitor;
        let target_id = second_id.clone();
        monitor.subscribe(Callback::new(move |_| {
            if let Some(id) = target_id.get() {
                unsub_monitor.unsubscribe(id);
            }
        }));
        let count = second_called.clone();
        let id2 = monitor.subscribe(Callback::new(move |_| {
            count.set(count.get() + 1);
        }));
        second_id.set(Some(id2));

        monitor.emit(sample_event(1));
        assert_eq!(
            second_called.get(),
            0,
            "listener unsubscribed during the same dispatch must not be called"
        );
        rsx! {}
    }

    #[test]
    fn emit_skips_listener_unsubscribed_by_earlier_listener() {
        let mut dom = TestDom::new(monitor_unsubscribe_probe);
        dom.rebuild_in_place();
    }

    fn monitor_panic_cleanup_probe() -> Element {
        let mut monitor = DndMonitor::<u32>::new();
        let seen = Rc::new(RefCell::new(Vec::<u64>::new()));
        let panic_once = Rc::new(Cell::new(true));

        let nested_monitor = monitor;
        let should_panic = panic_once.clone();
        monitor.subscribe(Callback::new(move |event| {
            if should_panic.replace(false) {
                nested_monitor.emit(sample_event(999));
                panic!("boom");
            }
            let _ = event;
        }));
        let observed = seen.clone();
        monitor.subscribe(Callback::new(move |event| {
            if let DndEvent::Started(snap) = event {
                observed.borrow_mut().push(snap.id.as_u64());
            }
        }));

        let message = expect_panic(|| monitor.emit(sample_event(1)));
        assert_eq!(message, "boom", "the listener's own panic resumes");

        monitor.emit(sample_event(2));
        assert_eq!(seen.borrow().as_slice(), &[2]);
        rsx! {}
    }

    #[test]
    fn emit_clears_pending_queue_after_listener_panic() {
        let mut dom = TestDom::new(monitor_panic_cleanup_probe);
        dom.rebuild_in_place();
    }
}
