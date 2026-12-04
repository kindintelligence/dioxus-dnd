use std::cell::Cell;
use std::panic::{catch_unwind, set_hook, take_hook, AssertUnwindSafe};
use std::sync::Once;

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

/// Run `f`, which must panic, and return its message without printing it,
/// for a test that checks a panic it causes on purpose.
///
/// # Panics
/// Panics when `f` returns, or panics with a payload that is not a string.
#[track_caller]
pub fn expect_panic<R>(f: impl FnOnce() -> R) -> String {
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
