//! Unit-test helpers: [`TestDom`], and [`expect_panic`] for a panic a test
//! causes on purpose, kept out of the output.

use std::cell::Cell;
use std::panic::{catch_unwind, set_hook, take_hook, AssertUnwindSafe};
use std::sync::Once;

pub(crate) use super::TestDom;

/// Run queued events and effects for a few passes.
pub(crate) fn flush_effects(dom: &mut TestDom) {
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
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
