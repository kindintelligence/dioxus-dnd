//! The one way this crate's unit tests hold a `VirtualDom`.
//!
//! Dioxus catches a panic inside a component's render and parks it in the
//! root error boundary, so an `assert!` in a component body cannot fail a
//! test on its own. [`TestDom`] owns the dom: every method that renders
//! asserts afterwards that nothing reached that boundary, and dropping it
//! checks once more, so a test cannot pass while a render it caused failed.
//!
//! The raw dom is reachable only as `&VirtualDom` ([`TestDom::vdom`], which
//! cannot render) and through [`TestDom::with_vdom_mut`], which checks after
//! the closure. Never keep a bare `VirtualDom` in a test.
//!
//! A test that wants a panic catches it with [`expect_panic`], which keeps it
//! out of the output: a `panicked at` line then comes from a failure or a
//! `#[should_panic]` test, never from a panic a test caught on purpose.

use std::cell::Cell;
use std::panic::{catch_unwind, set_hook, take_hook, AssertUnwindSafe};
use std::sync::Once;

use dioxus::core::{ComponentFunction, ElementId, WriteMutations};
use dioxus::prelude::*;

use super::{assert_rendered_cleanly, rerender};

/// A `VirtualDom` that fails the test when any render it ran failed.
pub(crate) struct TestDom {
    dom: VirtualDom,
}

impl From<VirtualDom> for TestDom {
    /// Take over a dom built elsewhere (`DndWorld::vdom`), not yet rendered.
    fn from(dom: VirtualDom) -> Self {
        crate::test::capture_render_panics();
        Self { dom }
    }
}

impl TestDom {
    pub(crate) fn new(app: fn() -> Element) -> Self {
        VirtualDom::new(app).into()
    }

    pub(crate) fn new_with_props<P: Clone + 'static, M: 'static>(
        root: impl ComponentFunction<P, M>,
        props: P,
    ) -> Self {
        VirtualDom::new_with_props(root, props).into()
    }

    /// Provide `context` at the root, like `VirtualDom::with_root_context`.
    pub(crate) fn with_root_context<C: Clone + 'static>(self, context: C) -> Self {
        self.dom.provide_root_context(context);
        self
    }

    #[track_caller]
    pub(crate) fn rebuild_in_place(&mut self) {
        self.dom.rebuild_in_place();
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub(crate) fn rebuild(&mut self, to: &mut impl WriteMutations) {
        self.dom.rebuild(to);
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub(crate) fn render_immediate(&mut self, to: &mut impl WriteMutations) {
        self.dom.render_immediate(to);
        assert_rendered_cleanly(&self.dom);
    }

    #[track_caller]
    pub(crate) fn process_events(&mut self) {
        self.dom.process_events();
        assert_rendered_cleanly(&self.dom);
    }

    /// Run queued work, then render it: `dioxus_dnd::test::rerender`.
    #[track_caller]
    pub(crate) fn rerender(&mut self) {
        rerender(&mut self.dom);
    }

    pub(crate) fn mark_dirty(&mut self, scope: ScopeId) {
        self.dom.mark_dirty(scope);
    }

    /// Dispatch `event` to `target`; an `Err` its handler returns fails here.
    #[track_caller]
    pub(crate) fn handle_event(
        &self,
        name: &str,
        event: Event<dyn std::any::Any>,
        target: ElementId,
    ) {
        self.dom.runtime().handle_event(name, event, target);
        assert_rendered_cleanly(&self.dom);
    }

    pub(crate) async fn wait_for_work(&mut self) {
        self.dom.wait_for_work().await;
    }

    pub(crate) fn in_runtime<O>(&self, f: impl FnOnce() -> O) -> O {
        self.dom.in_runtime(f)
    }

    pub(crate) fn in_scope<O>(&self, scope: ScopeId, f: impl FnOnce() -> O) -> O {
        self.dom.in_scope(scope, f)
    }

    /// The dom for APIs that read it (`DragSim`, `dioxus_ssr::render`);
    /// a shared borrow cannot render.
    pub(crate) fn vdom(&self) -> &VirtualDom {
        &self.dom
    }

    /// Hand the dom to an API that renders it (`simulate_sort`), then check.
    #[track_caller]
    pub(crate) fn with_vdom_mut<O>(&mut self, f: impl FnOnce(&mut VirtualDom) -> O) -> O {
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

/// Whether this thread's panics reach the panic hook's report.
#[derive(Clone, Copy)]
enum PanicReport {
    Print,
    Silence,
}

thread_local! {
    static PANIC_REPORT: Cell<PanicReport> = const { Cell::new(PanicReport::Print) };
}

fn install_quiet_hook() {
    static QUIET_HOOK: Once = Once::new();
    QUIET_HOOK.call_once(|| {
        let report = take_hook();
        set_hook(Box::new(move |info| {
            crate::test::record_panic(info);
            match PANIC_REPORT.get() {
                PanicReport::Print => report(info),
                PanicReport::Silence => {}
            }
        }));
    });
}

/// Run `f` without printing the panics it causes on purpose (a render panic
/// Dioxus catches and turns into a render error the test then inspects).
pub(crate) fn silenced<R>(f: impl FnOnce() -> R) -> R {
    install_quiet_hook();
    let outer = PANIC_REPORT.replace(PanicReport::Silence);
    let result = catch_unwind(AssertUnwindSafe(f));
    PANIC_REPORT.set(outer);
    result.unwrap_or_else(|payload| std::panic::resume_unwind(payload))
}

/// Run `f`, which must panic, and return its message without printing it.
///
/// # Panics
/// Panics when `f` returns, or panics with a payload that is not a string.
#[track_caller]
pub(crate) fn expect_panic<R>(f: impl FnOnce() -> R) -> String {
    install_quiet_hook();
    let outer = PANIC_REPORT.replace(PanicReport::Silence);
    let caught = catch_unwind(AssertUnwindSafe(f));
    PANIC_REPORT.set(outer);
    // Caught on purpose: not a render failure for a later check to quote.
    crate::test::forget_last_panic();
    let Err(payload) = caught else {
        panic!("expected a panic, but the call returned");
    };
    match payload.downcast::<String>() {
        Ok(message) => *message,
        Err(payload) => match payload.downcast::<&'static str>() {
            Ok(message) => (*message).to_owned(),
            Err(_) => panic!("expected a panic with a string message"),
        },
    }
}
