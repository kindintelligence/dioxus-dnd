use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Whether this thread's panics reach the panic hook's report.
#[derive(Clone, Copy)]
pub(super) enum PanicReport {
    Print,
    Silence,
}

thread_local! {
    static PANIC_REPORT: Cell<PanicReport> = const { Cell::new(PanicReport::Print) };
}

pub(super) fn panic_report() -> PanicReport {
    PANIC_REPORT.get()
}

/// Run `f`, which must panic, and return its message without printing it,
/// for a test that checks a panic it causes on purpose.
///
/// # Panics
/// Panics when `f` returns, or panics with a payload that is not a string.
#[track_caller]
pub fn expect_panic<R>(f: impl FnOnce() -> R) -> String {
    crate::test::capture_render_panics();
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
