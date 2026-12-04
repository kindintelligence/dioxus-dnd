//! Unit-test helpers shared by the crate's test modules.

pub(crate) use super::{expect_panic, TestDom};

/// Run queued events and effects for a few passes.
pub(crate) fn flush_effects(dom: &mut TestDom) {
    for _ in 0..3 {
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
}
