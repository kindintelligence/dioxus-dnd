//! `BridgeDropZone`, `bridge_drop_zone!` and `use_bridge_world`: one box
//! registered in several payload worlds, with per-world rejection, priority
//! and semantic tags.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use dioxus_dnd::core::{use_bridge_world, BridgeGeometry};
use dioxus_dnd::prelude::*;
use dioxus_dnd::test::{drag_sim, DragSimProbe};

use super::harness::*;

// --- BridgeDropZone, bridge_drop_zone!, and use_bridge_world ----------------

dioxus_dnd::bridge_drop_zone!(pub ParityBridge {
    (u32, accepts_a, on_drop_a),
    (String, accepts_b, on_drop_b),
});

#[test]
fn bridge_drop_zone_macro_and_world_support_data_rejected_priority_and_as_tag() {
    const BRIDGE_ID: ZoneId = ZoneId::new(101);
    const LOW_OVERLAP_BRIDGE_ID: ZoneId = ZoneId::new(102);
    const MACRO_ID: ZoneId = ZoneId::new(103);
    const LOW_OVERLAP_MACRO_ID: ZoneId = ZoneId::new(104);
    const WORLD_PROBE_ID: ZoneId = ZoneId::new(105);

    #[derive(Clone, Props)]
    struct BridgeProps {
        drops: Rc<RefCell<Vec<(&'static str, u32)>>>,
        world_state: Rc<Cell<ZoneState>>,
    }
    impl PartialEq for BridgeProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.drops, &other.drops)
                && Rc::ptr_eq(&self.world_state, &other.world_state)
        }
    }

    #[component]
    fn WorldRejectProbe(
        drops: Rc<RefCell<Vec<(&'static str, u32)>>>,
        world_state: Rc<Cell<ZoneState>>,
    ) -> Element {
        let geometry = use_hook(BridgeGeometry::default);
        let accepts = Callback::new(|query: DropQuery<u32>| query.payload >= 10);
        let on_drop = EventHandler::new(move |outcome: DropOutcome<u32>| {
            drops.borrow_mut().push(("world_probe", outcome.payload));
        });
        let world = use_bridge_world::<u32>(
            WORLD_PROBE_ID,
            None,
            Some("WorldProbe".to_string()),
            Some(accepts),
            on_drop,
            geometry,
        );
        world_state.set(world);
        rsx! {
            div {
                class: "world-probe",
                "data-rejected": if world.is_rejected() { "true" },
                "world probe"
            }
        }
    }

    fn app(props: BridgeProps) -> Element {
        let d_bridge = props.drops.clone();
        let d_low_a = props.drops.clone();
        let d_macro = props.drops.clone();
        let d_low_b = props.drops.clone();
        let d_world = props.drops.clone();
        rsx! {
            DndProvider::<u32> {
                DndProvider::<String> {
                    DragSimProbe::<u32> {}
                    BridgeDropZone::<u32, String> {
                        id: BRIDGE_ID,
                        priority: 10,
                        as_tag: ElementTag::Section,
                        class: "bridge-sec",
                        accepts_a: move |q: DropQuery<u32>| q.payload >= 10,
                        on_drop_a: move |o: DropOutcome<u32>| {
                            d_bridge.borrow_mut().push(("bridge", o.payload));
                        },
                        on_drop_b: move |_: DropOutcome<String>| {},
                        "bridge section"
                    }
                    DropZone::<u32> {
                        id: LOW_OVERLAP_BRIDGE_ID,
                        priority: 0,
                        class: "low-overlap-bridge",
                        on_drop: move |o: DropOutcome<u32>| {
                            d_low_a.borrow_mut().push(("low_bridge", o.payload));
                        },
                        "low overlap bridge"
                    }
                    ParityBridge {
                        id: MACRO_ID,
                        priority: 10,
                        as_tag: ElementTag::Article,
                        class: "bridge-art",
                        accepts_a: move |q: DropQuery<u32>| q.payload >= 10,
                        on_drop_a: move |o: DropOutcome<u32>| {
                            d_macro.borrow_mut().push(("macro", o.payload));
                        },
                        on_drop_b: move |_: DropOutcome<String>| {},
                        "macro article"
                    }
                    DropZone::<u32> {
                        id: LOW_OVERLAP_MACRO_ID,
                        priority: 0,
                        class: "low-overlap-macro",
                        on_drop: move |o: DropOutcome<u32>| {
                            d_low_b.borrow_mut().push(("low_macro", o.payload));
                        },
                        "low overlap macro"
                    }
                    WorldRejectProbe {
                        drops: d_world,
                        world_state: props.world_state,
                    }
                }
            }
        }
    }

    let drops = Rc::new(RefCell::new(Vec::new()));
    let world_state = Rc::new(Cell::new(ZoneState::default()));
    let mut dom = TestDom::new_with_props(
        app,
        BridgeProps {
            drops: drops.clone(),
            world_state: world_state.clone(),
        },
    );
    dom.rebuild_in_place();
    flush(&mut dom);

    let idle_html = dioxus_ssr::render(dom.vdom());
    let sec_idle = open_tag_with(&idle_html, "section", r#"class="bridge-sec""#);
    let art_idle = open_tag_with(&idle_html, "article", r#"class="bridge-art""#);
    assert!(
        !sec_idle.contains("data-rejected") && !art_idle.contains("data-rejected"),
        "idle bridge zones must omit data-rejected: {idle_html}"
    );
    assert!(!world_state.get().is_rejected());

    let mut sim = drag_sim::<u32>();
    let bridge_rect = Rect::new(0.0, 0.0, 120.0, 80.0);
    let macro_rect = Rect::new(200.0, 0.0, 120.0, 80.0);
    let world_rect = Rect::new(400.0, 0.0, 120.0, 80.0);
    sim.place(dom.vdom(), BRIDGE_ID, bridge_rect);
    sim.place(dom.vdom(), LOW_OVERLAP_BRIDGE_ID, bridge_rect);
    sim.place(dom.vdom(), MACRO_ID, macro_rect);
    sim.place(dom.vdom(), LOW_OVERLAP_MACRO_ID, macro_rect);
    sim.place(dom.vdom(), WORLD_PROBE_ID, world_rect);

    sim.pick_up(dom.vdom(), 42u32);
    sim.move_to(dom.vdom(), Point::new(60.0, 40.0));
    flush(&mut dom);
    let accepted_sec_html = dioxus_ssr::render(dom.vdom());
    let accepted_sec = open_tag_with(&accepted_sec_html, "section", r#"class="bridge-sec""#);
    assert!(
        accepted_sec.contains(r#"data-over="true""#)
            && accepted_sec.contains(r#"data-active="true""#)
            && !accepted_sec.contains("data-rejected"),
        "accepted hover on BridgeDropZone must omit data-rejected: <section {accepted_sec}>"
    );
    assert_eq!(sim.release(dom.vdom()), Some(BRIDGE_ID));
    flush(&mut dom);

    sim.pick_up(dom.vdom(), 43u32);
    sim.move_to(dom.vdom(), Point::new(260.0, 40.0));
    flush(&mut dom);
    let accepted_art_html = dioxus_ssr::render(dom.vdom());
    let accepted_art = open_tag_with(&accepted_art_html, "article", r#"class="bridge-art""#);
    assert!(
        accepted_art.contains(r#"data-over="true""#)
            && accepted_art.contains(r#"data-active="true""#)
            && !accepted_art.contains("data-rejected"),
        "accepted hover on ParityBridge must omit data-rejected: <article {accepted_art}>"
    );
    assert_eq!(sim.release(dom.vdom()), Some(MACRO_ID));
    flush(&mut dom);

    assert_eq!(*drops.borrow(), vec![("bridge", 42), ("macro", 43)]);

    sim.pick_up(dom.vdom(), 1u32);

    sim.move_to(dom.vdom(), Point::new(60.0, 40.0));
    flush(&mut dom);
    let rej_sec_html = dioxus_ssr::render(dom.vdom());
    let rej_sec = open_tag_with(&rej_sec_html, "section", r#"class="bridge-sec""#);
    assert!(
        rej_sec.contains(r#"data-rejected="true""#)
            && !rej_sec.contains("data-over")
            && !rej_sec.contains("data-active"),
        "rejected hover on BridgeDropZone must emit data-rejected=\"true\": <section {rej_sec}>"
    );

    sim.move_to(dom.vdom(), Point::new(260.0, 40.0));
    flush(&mut dom);
    let rej_art_html = dioxus_ssr::render(dom.vdom());
    let left_sec = open_tag_with(&rej_art_html, "section", r#"class="bridge-sec""#);
    let rej_art = open_tag_with(&rej_art_html, "article", r#"class="bridge-art""#);
    assert!(
        !left_sec.contains("data-rejected"),
        "leaving BridgeDropZone must clear data-rejected: <section {left_sec}>"
    );
    assert!(
        rej_art.contains(r#"data-rejected="true""#)
            && !rej_art.contains("data-over")
            && !rej_art.contains("data-active"),
        "rejected hover on ParityBridge must emit data-rejected=\"true\": <article {rej_art}>"
    );

    sim.move_to(dom.vdom(), Point::new(460.0, 40.0));
    flush(&mut dom);
    let rej_world_html = dioxus_ssr::render(dom.vdom());
    let left_art = open_tag_with(&rej_world_html, "article", r#"class="bridge-art""#);
    assert!(
        !left_art.contains("data-rejected"),
        "leaving ParityBridge must clear data-rejected: <article {left_art}>"
    );
    assert!(
        world_state.get().is_rejected(),
        "use_bridge_world must report world.rejected == true while hovered by rejected payload"
    );
    assert!(!world_state.get().is_over() && !world_state.get().is_active());

    sim.move_to(dom.vdom(), Point::new(900.0, 900.0));
    flush(&mut dom);
    assert!(
        !world_state.get().is_rejected(),
        "use_bridge_world must clear world.rejected after pointer leaves"
    );
    sim.cancel(dom.vdom());

    sim.pick_up(dom.vdom(), 42u32);
    sim.move_to(dom.vdom(), Point::new(460.0, 40.0));
    flush(&mut dom);
    let accepted_world = world_state.get();
    assert!(
        accepted_world == ZoneState::Over,
        "accepted hover on use_bridge_world must set active/over without rejected: {accepted_world:?}"
    );
    sim.cancel(dom.vdom());
}

#[test]
fn core_glob_does_not_export_bridge_macro_plumbing() {
    mod sentinel {
        pub fn use_parent_zone() -> bool {
            true
        }
        pub struct BridgeParentZoneBoundary;
    }
    use dioxus_dnd::core::*;
    use sentinel::*;

    assert!(use_parent_zone());
    let _boundary = BridgeParentZoneBoundary;
    let _zone = ZoneId::new(1);
}
