//! Fallible signal access that tells teardown apart from bugs.
//!
//! A `try_read`/`try_peek`/`try_write` on a signal or `CopyValue` fails in one
//! of two ways. The value was dropped: normal while components unmount, so it
//! stays quiet. Or it is already borrowed: a re-entrancy bug, so it warns, and
//! panics in debug builds so tests catch it.
//!
//! The one way in: call [`TryAccess::while_alive`] on the result instead of
//! `.ok()` or `let Ok(..) = .. else`. Code that reports its own failures (the
//! zone registry's trace log) asks [`BorrowFailure::is_conflict`] and hands a
//! conflict to [`report_conflict`]. Keep a bare `.ok()` only where a borrow
//! conflict is expected, with a comment saying why.

use std::fmt::Display;

use dioxus::signals::{BorrowError, BorrowMutError};

/// The result of a fallible signal access.
pub(crate) trait TryAccess<T> {
    /// The value, or `None` if it was dropped (quietly) or is already
    /// borrowed (loudly).
    fn while_alive(self) -> Option<T>;
}

/// A failed signal access: the value was dropped, or is already borrowed.
pub(crate) trait BorrowFailure: Display {
    /// `true` for a borrow conflict (a bug), `false` for a dropped value.
    fn is_conflict(&self) -> bool;
}

impl BorrowFailure for BorrowError {
    fn is_conflict(&self) -> bool {
        match self {
            Self::Dropped(_) => false,
            Self::AlreadyBorrowedMut(_) => true,
        }
    }
}

impl BorrowFailure for BorrowMutError {
    fn is_conflict(&self) -> bool {
        match self {
            Self::Dropped(_) => false,
            Self::AlreadyBorrowed(_) | Self::AlreadyBorrowedMut(_) => true,
        }
    }
}

impl<T, E: BorrowFailure> TryAccess<T> for Result<T, E> {
    #[track_caller]
    fn while_alive(self) -> Option<T> {
        match self {
            Ok(value) => Some(value),
            Err(error) if error.is_conflict() => {
                report_conflict(&error);
                None
            }
            Err(_) => None,
        }
    }
}

/// Warn about a borrow conflict, and panic in debug builds so tests catch it.
#[track_caller]
pub(crate) fn report_conflict(error: &dyn Display) {
    let at = std::panic::Location::caller();
    tracing::warn!(%error, %at, "dioxus-dnd: signal already borrowed; skipping this access");
    debug_assert!(
        false,
        "dioxus-dnd: signal already borrowed at {at}: {error}"
    );
}

#[cfg(test)]
mod tests {
    use dioxus::prelude::*;

    use super::TryAccess;
    use crate::test::harness::TestDom;

    fn in_app_scope(f: impl FnOnce()) {
        let mut dom = TestDom::new(|| rsx! {});
        dom.rebuild_in_place();
        dom.in_scope(ScopeId::APP, f);
    }

    #[test]
    fn a_live_value_is_read_and_written() {
        in_app_scope(|| {
            let mut value = CopyValue::new(1);
            assert_eq!(value.try_read().while_alive().map(|v| *v), Some(1));
            if let Some(mut v) = value.try_write().while_alive() {
                *v = 2;
            }
            assert_eq!(value.try_peek().while_alive().map(|v| *v), Some(2));
        });
    }

    #[test]
    fn a_dropped_value_is_skipped_quietly() {
        in_app_scope(|| {
            let mut value = CopyValue::new(1);
            value.manually_drop();
            assert!(value.try_read().while_alive().is_none());
            assert!(value.try_write().while_alive().is_none());
        });
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "signal already borrowed")]
    fn reading_a_value_that_is_being_written_fails_loudly_in_debug() {
        in_app_scope(|| {
            let value = CopyValue::new(1);
            // `CopyValue` is `Copy`: a second handle to the same value.
            let mut writer = value;
            let _writing = writer.write();
            let _ = value.try_read().while_alive();
        });
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "signal already borrowed")]
    fn writing_a_value_that_is_being_read_fails_loudly_in_debug() {
        in_app_scope(|| {
            let mut value = CopyValue::new(1);
            let reader = value;
            let _reading = reader.read();
            let _ = value.try_write().while_alive();
        });
    }
}
