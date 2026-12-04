//! Two headless `VirtualDom`s on one thread stand in for two dioxus-desktop
//! windows: desktop polls every window's vdom on the main thread.

use std::cell::RefCell;

use dioxus::dioxus_core::NoOpMutations;
use dioxus::prelude::*;

use crate::harness::*;

thread_local! {
    static SIGNAL_SLOT: RefCell<Option<Signal<i32>>> = const { RefCell::new(None) };
    static CALLBACK_SLOT: RefCell<Option<Callback<i32>>> = const { RefCell::new(None) };
}

/// Window A: owns the shared signal, parks a handle for the test to grab.
fn window_a() -> Element {
    let sig = use_hook(|| Signal::new_in_scope(0i32, ScopeId::ROOT));
    SIGNAL_SLOT.with(|s| *s.borrow_mut() = Some(sig));
    rsx! {
        div { "a:{sig}" }
    }
}

/// Window B: joins the signal it was handed through root context.
fn window_b() -> Element {
    let sig = use_context::<Signal<i32>>();
    rsx! {
        div { "b:{sig}" }
    }
}

#[test]
fn signal_written_in_window_a_rerenders_window_b() {
    let mut dom_a = TestDom::new(window_a);
    dom_a.rebuild_in_place();
    let sig = SIGNAL_SLOT
        .with(|s| *s.borrow())
        .expect("window A parked its signal");

    let mut dom_b = TestDom::new(window_b).with_root_context(sig);
    dom_b.rebuild_in_place();
    assert!(dioxus_ssr::render(dom_b.vdom()).contains("b:0"));

    // The write happens inside A's runtime, like a drag event handler would.
    let mut sig_in_a = sig;
    dom_a.in_runtime(|| sig_in_a.set(42));

    dom_b.render_immediate(&mut NoOpMutations);
    assert!(
        dioxus_ssr::render(dom_b.vdom()).contains("b:42"),
        "window B did not observe window A's signal write"
    );

    dom_a.render_immediate(&mut NoOpMutations);
    assert!(dioxus_ssr::render(dom_a.vdom()).contains("a:42"));
}

/// Window B for the callback test: exposes an `on_drop`-shaped callback
/// that writes one of B's own signals.
fn window_b_with_callback() -> Element {
    let mut received = use_signal(|| -1i32);
    let cb = use_callback(move |v: i32| received.set(v));
    CALLBACK_SLOT.with(|s| *s.borrow_mut() = Some(cb));
    rsx! {
        div { "got:{received}" }
    }
}

#[test]
fn callback_made_in_window_b_fires_from_window_a() {
    let mut dom_a = TestDom::new(window_a);
    dom_a.rebuild_in_place();

    let mut dom_b = TestDom::new(window_b_with_callback);
    dom_b.rebuild_in_place();
    assert!(dioxus_ssr::render(dom_b.vdom()).contains("got:-1"));
    let cb = CALLBACK_SLOT
        .with(|s| *s.borrow())
        .expect("window B parked its callback");

    // The way a shared registry invokes the target zone's on_drop.
    dom_a.in_runtime(|| cb.call(7));

    dom_b.render_immediate(&mut NoOpMutations);
    assert!(
        dioxus_ssr::render(dom_b.vdom()).contains("got:7"),
        "window B's callback did not run / did not re-render B when \
         invoked from window A's runtime"
    );
}
