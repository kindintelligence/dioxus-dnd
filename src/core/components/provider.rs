use crate::core::access::TryAccess;
use dioxus::prelude::*;

use crate::a11y::use_reduced_motion_css;
use crate::core::collision::ReleasePolicy;
use crate::core::hooks::{use_dnd_provider, use_zone_registry};
use crate::core::monitor::{DndEvent, MonitorId};
use crate::core::types::{Direction, DndPayload};

/// Provides a `DndContext<T>` to its children.
#[component]
pub fn DndProvider<T: DndPayload>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<T>,
    /// Layout direction: `Direction::Rtl` mirrors keyboard navigation and
    /// spatial zone ordering to follow the visual right-to-left flow.
    #[props(default)]
    dir: Direction,
    /// Collision detector, recovery radius, and sticky-hover behavior for
    /// this provider's zones.
    #[props(default)]
    release: ReleasePolicy<T>,
    /// Optional drag lifecycle observer. Only subscribes to the drag monitor
    /// when `Some` (zero overhead when omitted or `None`).
    #[props(default)]
    on_event: Option<EventHandler<DndEvent<T>>>,
    children: Element,
) -> Element {
    let _ = phantom;
    let mut dnd = use_dnd_provider::<T>();
    let mut registry = use_zone_registry::<T>();
    // Seed synchronously before children register or a headless VDOM drives a drag.
    let initial_release = release.clone();
    use_hook(move || {
        registry.set_direction(dir);
        registry.set_release_policy(initial_release);
    });
    use_effect(use_reactive!(|(dir, release)| {
        registry.set_direction(dir);
        registry.set_release_policy(release);
    }));

    let mut latest_on_event = use_hook(|| CopyValue::new(on_event));
    latest_on_event.set(on_event);
    let mut monitor_id = use_hook(|| CopyValue::new(None::<MonitorId>));
    let dispatch = use_hook(move || {
        Callback::new(move |event: DndEvent<T>| {
            let handler = latest_on_event.try_read().while_alive().and_then(|h| *h);
            if let Some(handler) = handler {
                handler.call(event);
            }
        })
    });
    let has_on_event = on_event.is_some();
    use_hook(move || {
        if has_on_event {
            let id = dnd.monitor_mut().subscribe(dispatch);
            monitor_id.set(Some(id));
        }
    });
    use_effect(use_reactive!(|has_on_event| {
        let current = monitor_id.try_read().while_alive().and_then(|id| *id);
        match (has_on_event, current) {
            (true, None) => {
                let id = dnd.monitor_mut().subscribe(dispatch);
                monitor_id.set(Some(id));
            }
            (false, Some(id)) => {
                dnd.monitor_mut().unsubscribe(id);
                monitor_id.set(None);
            }
            _ => {}
        }
    }));
    use_drop(move || {
        if let Some(id) = monitor_id.try_read().while_alive().and_then(|id| *id) {
            if dnd.alive() {
                dnd.monitor_mut().unsubscribe(id);
            }
            if let Some(mut slot) = monitor_id.try_write().while_alive() {
                *slot = None;
            }
        }
    });

    let reduced_motion_css = use_reduced_motion_css();
    rsx! {
        {reduced_motion_css}
        {children}
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use crate::core::components::DropZone;
    use crate::core::hooks::use_dnd;
    use crate::core::state::DndContext;
    use crate::core::types::{Point, Rect, ZoneId};
    use crate::test::harness::TestDom;
    use crate::test::{drag_sim, DragSimProbe};

    fn flush_effects(dom: &mut TestDom) {
        for _ in 0..3 {
            dom.process_events();
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }

    #[derive(Clone, Props)]
    struct ProviderEventProps {
        subscribe: Rc<Cell<bool>>,
        events: Rc<RefCell<Vec<DndEvent<u32>>>>,
        dnd_slot: Rc<Cell<Option<DndContext<u32>>>>,
    }

    impl PartialEq for ProviderEventProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.subscribe, &other.subscribe)
                && Rc::ptr_eq(&self.events, &other.events)
                && Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureDnd(dnd_slot: Rc<Cell<Option<DndContext<u32>>>>) -> Element {
        dnd_slot.set(Some(use_dnd::<u32>()));
        rsx! {}
    }

    fn provider_event_app(props: ProviderEventProps) -> Element {
        let on_event = props.subscribe.get().then(|| {
            let events = props.events.clone();
            EventHandler::new(move |evt: DndEvent<u32>| {
                events.borrow_mut().push(evt);
            })
        });
        rsx! {
            DndProvider::<u32> {
                on_event,
                CaptureDnd { dnd_slot: props.dnd_slot }
                DragSimProbe::<u32> {}
                DropZone::<u32> {
                    id: ZoneId::new(10),
                    on_drop: move |_| {},
                    "zone"
                }
            }
        }
    }

    #[test]
    fn on_event_receives_lifecycle_and_stays_unsubscribed_when_none() {
        let subscribe = Rc::new(Cell::new(false));
        let events = Rc::new(RefCell::new(Vec::new()));
        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            provider_event_app,
            ProviderEventProps {
                subscribe: subscribe.clone(),
                events: events.clone(),
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        let dnd = dnd_slot.get().unwrap();
        assert!(
            !dom.in_runtime(|| dnd.monitor_has_listeners()),
            "DndProvider with on_event: None must not subscribe to monitor"
        );

        subscribe.set(true);
        dom.mark_dirty(ScopeId::APP);
        flush_effects(&mut dom);
        assert!(dom.in_runtime(|| dnd.monitor_has_listeners()));

        let mut sim = drag_sim::<u32>();
        sim.place(
            dom.vdom(),
            ZoneId::new(10),
            Rect::new(0.0, 0.0, 100.0, 100.0),
        );
        sim.pick_up_from(dom.vdom(), 42u32, Some(ZoneId::new(1)));
        sim.move_to(dom.vdom(), Point::new(50.0, 50.0));
        assert_eq!(sim.release(dom.vdom()), Some(ZoneId::new(10)));

        let captured = events.borrow();
        assert!(
            captured
                .iter()
                .any(|e| matches!(e, DndEvent::Started(s) if s.payload == 42)),
            "expected Started event: {captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|e| matches!(e, DndEvent::Moved(s) if s.pointer == Point::new(50.0, 50.0))),
            "expected Moved event: {captured:?}"
        );
        assert!(
            captured.iter().any(|e| matches!(
                e,
                DndEvent::TargetChanged {
                    previous: None,
                    current: Some(z),
                    ..
                } if *z == ZoneId::new(10)
            )),
            "expected TargetChanged event: {captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|e| matches!(e, DndEvent::Dropped(r) if r.outcome.payload == 42 && r.outcome.to == ZoneId::new(10))),
            "expected Dropped event: {captured:?}"
        );
        drop(captured);

        subscribe.set(false);
        dom.mark_dirty(ScopeId::APP);
        flush_effects(&mut dom);
        assert!(!dom.in_runtime(|| dnd.monitor_has_listeners()));
    }

    #[test]
    fn initial_on_event_subscribes_synchronously_before_effects() {
        let subscribe = Rc::new(Cell::new(true));
        let events = Rc::new(RefCell::new(Vec::new()));
        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            provider_event_app,
            ProviderEventProps {
                subscribe,
                events: events.clone(),
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();

        let dnd = dnd_slot.get().unwrap();
        assert!(dom.in_runtime(|| dnd.monitor_has_listeners()));

        let mut sim = drag_sim::<u32>();
        sim.place(
            dom.vdom(),
            ZoneId::new(10),
            Rect::new(0.0, 0.0, 100.0, 100.0),
        );
        sim.pick_up(dom.vdom(), 7u32);
        sim.move_to(dom.vdom(), Point::new(25.0, 25.0));
        assert_eq!(sim.release(dom.vdom()), Some(ZoneId::new(10)));

        let captured = events.borrow();
        assert!(captured.iter().any(|e| matches!(e, DndEvent::Started(_))));
        assert!(captured.iter().any(|e| matches!(e, DndEvent::Moved(_))));
        assert!(captured
            .iter()
            .any(|e| matches!(e, DndEvent::TargetChanged { .. })));
        assert!(captured.iter().any(|e| matches!(e, DndEvent::Dropped(_))));
    }
}
