use std::any::Any;
use std::future::Future;
use std::pin::{pin, Pin};
use std::task::{Context, Waker};

use dioxus::core::{ComponentFunction, ElementId, WriteMutations};
use dioxus::prelude::*;

use super::{assert_rendered_cleanly, capture_render_panics, rerender};

/// A `VirtualDom` that fails the test when any render it ran failed.
///
/// Every method that renders checks [`assert_rendered_cleanly`] afterwards,
/// and dropping it checks once more, so a panic or `Err` Dioxus caught in a
/// component cannot pass unnoticed.
pub struct TestDom {
    dom: VirtualDom,
}

impl From<VirtualDom> for TestDom {
    /// Take over a dom built elsewhere (`DndWorld::vdom`), not yet rendered.
    fn from(dom: VirtualDom) -> Self {
        capture_render_panics();
        Self { dom }
    }
}

impl TestDom {
    #[must_use]
    pub fn new(app: fn() -> Element) -> Self {
        VirtualDom::new(app).into()
    }

    #[must_use]
    pub fn new_with_props<P: Clone + 'static, M: 'static>(
        root: impl ComponentFunction<P, M>,
        props: P,
    ) -> Self {
        VirtualDom::new_with_props(root, props).into()
    }

    /// Provide `context` at the root, like `VirtualDom::with_root_context`.
    #[must_use]
    pub fn with_root_context<C: Clone + 'static>(self, context: C) -> Self {
        self.dom.provide_root_context(context);
        self
    }

    #[track_caller]
    pub fn rebuild_in_place(&mut self) {
        self.dom.rebuild_in_place();
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub fn rebuild(&mut self, to: &mut impl WriteMutations) {
        self.dom.rebuild(to);
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub fn render_immediate(&mut self, to: &mut impl WriteMutations) {
        self.dom.render_immediate(to);
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub fn process_events(&mut self) {
        self.dom.process_events();
        assert_rendered_cleanly(&self.dom);
    }

    /// Run queued work, then render it (see [`rerender`]).
    #[track_caller]
    pub fn rerender(&mut self) {
        rerender(&mut self.dom);
    }

    /// Poll the scheduler once, running any task that is ready, and report
    /// whether a scope is now waiting to re-render.
    #[track_caller]
    pub fn has_pending_work(&mut self) -> bool {
        let mut cx = Context::from_waker(Waker::noop());
        let ready = {
            let mut work = pin!(self.dom.wait_for_work());
            Pin::as_mut(&mut work).poll(&mut cx).is_ready()
        };
        assert_rendered_cleanly(&self.dom);
        ready
    }

    pub fn mark_dirty(&mut self, scope: ScopeId) {
        self.dom.mark_dirty(scope);
    }

    /// Dispatch `event` to `target`; an `Err` its handler returns fails here.
    #[track_caller]
    pub fn handle_event(&self, name: &str, event: Event<dyn Any>, target: ElementId) {
        self.dom.runtime().handle_event(name, event, target);
        assert_rendered_cleanly(&self.dom);
    }

    pub async fn wait_for_work(&mut self) {
        self.dom.wait_for_work().await;
    }

    pub fn in_runtime<O>(&self, f: impl FnOnce() -> O) -> O {
        self.dom.in_runtime(f)
    }

    pub fn in_scope<O>(&self, scope: ScopeId, f: impl FnOnce() -> O) -> O {
        self.dom.in_scope(scope, f)
    }

    /// The dom for APIs that read it ([`super::DragSim`], `dioxus_ssr::render`);
    /// a shared borrow cannot render.
    #[must_use]
    pub fn vdom(&self) -> &VirtualDom {
        &self.dom
    }

    /// Hand the dom to an API that renders it ([`super::simulate_sort`]),
    /// then check.
    #[track_caller]
    pub fn with_vdom_mut<O>(&mut self, f: impl FnOnce(&mut VirtualDom) -> O) -> O {
        let out = f(&mut self.dom);
        assert_rendered_cleanly(&self.dom);
        out
    }
}

impl Drop for TestDom {
    /// The backstop: a failed render no method caught still fails the test.
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_rendered_cleanly(&self.dom);
        }
    }
}
