//! dioxus-dnd's integration tests: one binary, one module per thing tested.
//!
//! Every test renders through [`harness::TestDom`], which fails the test
//! when a component panics or returns `Err` while rendering (Dioxus would
//! otherwise swallow it in the root error boundary). Build doms with
//! `TestDom::new` / `TestDom::new_with_props` (or `TestDom::from` for
//! `DndWorld::vdom`), never a bare `VirtualDom`.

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
