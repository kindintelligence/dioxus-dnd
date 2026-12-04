//! dioxus-dnd's integration tests: one binary, one module per thing tested.
//! Render through [`harness::TestDom`], never a bare `VirtualDom`, so a
//! panicking render fails the test.

mod harness;

mod bridge;
mod collision;
mod compatibility;
mod context_panics;
mod docs;
mod dom_mutations;
mod drag_sim;
mod gallery;
mod multiselect;
mod multiwindow;
mod overlay;
mod performance;
mod runtime;
mod semantic_html;
mod sortable;
mod sortable_list;
mod tree;
#[cfg(feature = "serde")]
mod typed_transport;
mod types;
