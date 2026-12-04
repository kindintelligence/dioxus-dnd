#![doc = include_str!("../docs/api/debugging.md")]

use dioxus::prelude::*;

use crate::core::components::{drop_query, CAPTURE_SHIELD_Z_INDEX};
use crate::core::{use_dnd, use_joined_window, use_zone_registry, DndPayload};

/// Dev-only click-through (`pointer-events: none`) overlay drawing registered
/// zone outlines, labels, and live hover/acceptance state for one payload world.
/// Render anywhere inside its `DndProvider`; unmeasured zones are counted in the
/// status chip.
#[component]
pub fn DndDebugOverlay<T: DndPayload>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<T>,
) -> Element {
    let _ = phantom;
    let dnd = use_dnd::<T>();
    let joined = use_joined_window::<T>();
    let registry = use_zone_registry::<T>();

    // Core only measures on drag start; track_mounts() excludes rect writes so
    // refreshing while idle does not loop.
    use_effect(move || {
        registry.track_mounts();
        registry.refresh_rects();
    });

    let dragging = dnd.dragging();
    let query = if dragging {
        let proposed = dnd.proposed_effect();
        dnd.payload()
            .map(|payload| drop_query(&dnd, payload, proposed))
    } else {
        None
    };
    let over = if !dragging {
        None
    } else {
        match joined {
            Some(joined) => joined
                .world
                .over_location()
                .filter(|location| location.window == joined.key)
                .map(|location| location.zone),
            None => dnd.over(),
        }
    };
    let records = registry.records();
    let total = records.len();
    let unmeasured = records.iter().filter(|z| z.rect.is_none()).count();
    let status = match (dragging, over) {
        (false, _) => format!("{total} zones ({unmeasured} unmeasured) - idle"),
        (true, Some(z)) => format!("dragging - over zone {z}"),
        (true, None) => "dragging - over nothing".to_string(),
    };
    let measured_zones: Vec<_> = records
        .into_iter()
        .filter_map(|record| {
            let r = record.cached_rect()?;
            let id = record.id;
            // Multiplier scatters adjacent zone IDs around the hue wheel.
            let hue = (id.as_u64().wrapping_mul(47)) % 360;
            let accepts = query
                .as_ref()
                .map(|q| registry.negotiate_zone(id, q).is_some());
            let is_over = over == Some(id);
            let name = record.label.unwrap_or_else(|| "zone".to_string());
            Some((id, r, hue, accepts, is_over, name))
        })
        .collect();

    rsx! {
        div {
            "data-dnd-debug": "true",
            style: format!(
                "position: fixed; inset: 0; pointer-events: none; z-index: {CAPTURE_SHIELD_Z_INDEX}; \
                 font-family: ui-monospace, SFMono-Regular, Menlo, monospace;"
            ),
            for (id, r, hue, accepts, is_over, name) in measured_zones {
                div {
                    key: "{id}",
                    "data-debug-zone": "{id}",
                    "data-over": if is_over { "true" },
                    "data-accepts": accepts.map(|a| if a { "true" } else { "false" }),
                    style: format!(
                        "position: fixed; left: {}px; top: {}px; width: {}px; height: {}px; \
                         box-sizing: border-box; border: 2px {} hsl({hue} 70% 42%); \
                         background: hsl({hue} 70% 42% / {}); opacity: {};",
                        r.x, r.y, r.width, r.height,
                        if accepts == Some(false) { "dashed" } else { "solid" },
                        if is_over { "0.18" } else { "0.04" },
                        if accepts == Some(false) { "0.45" } else { "1" },
                    ),
                    span {
                        style: "position: absolute; top: 0; left: 0; transform: translateY(-100%); \
                                background: hsl({hue} 70% 42%); color: #fff; font-size: 10px; \
                                line-height: 1.6; padding: 0 4px; white-space: nowrap;",
                        "{name} #{id}"
                        if accepts == Some(false) { " - rejects" }
                        if is_over { " - over" }
                    }
                }
            }
            div {
                "data-debug-status": "true",
                style: "position: fixed; right: 8px; bottom: 8px; background: #1a1a1a; color: #fff; \
                        font-size: 11px; line-height: 1; padding: 6px 8px; border-radius: 6px; \
                        opacity: 0.85;",
                "{status}"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::core::{
        use_dnd_world, DndProvider, DndWorld, DragMode, DropEffect, DropOutcome, DropQuery,
        DropZone, GlobalPoint, Point, Rect, ScaleFactor, Size, ZoneId,
    };
    use crate::test::harness::TestDom;
    use crate::test::{drag_sim, DragSimProbe};

    #[derive(Clone, PartialEq)]
    struct DebugWorldPayload(u8);

    thread_local! {
        static DEBUG_WORLD: RefCell<Option<DndWorld<DebugWorldPayload>>> = const { RefCell::new(None) };
    }

    #[test]
    fn debug_overlay_hides_accepts_and_over_markers_while_settling() {
        #[component]
        fn SettleProbe() -> Element {
            let mut reg = use_zone_registry::<u32>();
            let mut dnd = use_dnd::<u32>();
            use_hook(move || {
                reg.set_rect(ZoneId::new(71), Rect::new(0.0, 0.0, 100.0, 40.0));
                dnd.start(
                    9,
                    None,
                    Point::new(10.0, 10.0),
                    Point::default(),
                    DropEffect::Move,
                    DragMode::default(),
                );
                dnd.enter(ZoneId::new(71));
                // Enter settling phase: payload stays Some for DragOverlay, but
                // dragging() is now false.
                let _ = dnd.take_settling(Rect::new(0.0, 0.0, 100.0, 40.0));
            });
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<u32> {
                    DropZone::<u32> {
                        id: ZoneId::new(71),
                        label: "Rejector",
                        accepts: move |_: DropQuery<u32>| false,
                        on_drop: move |_: DropOutcome<u32>| {},
                        "z"
                    }
                    SettleProbe {}
                    DndDebugOverlay::<u32> {}
                }
            }
        }

        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        dom.rerender();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(html.contains("1 zones (0 unmeasured) - idle"), "{html}");
        assert!(
            !html.contains("data-accepts"),
            "settling zones must not show active acceptance markers: {html}"
        );
        assert!(
            !html.contains(" - rejects"),
            "settling zones must not display rejects tag: {html}"
        );
        assert!(
            !html.contains("data-over"),
            "settling zones must not display over marker: {html}"
        );
    }

    #[test]
    fn debug_overlay_status_chip_uses_world_qualified_hover() {
        fn win_a_app() -> Element {
            let world = use_dnd_world::<DebugWorldPayload>();
            DEBUG_WORLD.with_borrow_mut(|slot| *slot = Some(world));
            rsx! {
                DndProvider::<DebugWorldPayload> {
                    DragSimProbe::<DebugWorldPayload> {}
                    DropZone::<DebugWorldPayload> {
                        id: ZoneId::new(1),
                        label: "SharedId",
                        on_drop: move |_: DropOutcome<DebugWorldPayload>| {},
                        "zone-a"
                    }
                    DndDebugOverlay::<DebugWorldPayload> {}
                }
            }
        }

        fn win_b_app() -> Element {
            rsx! {
                DndProvider::<DebugWorldPayload> {
                    DropZone::<DebugWorldPayload> {
                        id: ZoneId::new(1),
                        label: "SharedId",
                        on_drop: move |_: DropOutcome<DebugWorldPayload>| {},
                        "zone-b"
                    }
                    DndDebugOverlay::<DebugWorldPayload> {}
                }
            }
        }

        let mut dom_a = TestDom::new(win_a_app);
        dom_a.rebuild_in_place();
        let world = DEBUG_WORLD
            .with_borrow(|slot| *slot)
            .expect("window A created world");
        let mut dom_b = TestDom::new(win_b_app).with_root_context(world);
        dom_b.rebuild_in_place();

        let windows = dom_a.in_runtime(|| world.windows());
        assert_eq!(windows.len(), 2);
        let (rec_a, rec_b) = (windows[0], windows[1]);
        dom_a.in_runtime(|| {
            rec_a.geometry.set(
                GlobalPoint::new(0.0, 0.0),
                Size::new(500.0, 500.0),
                ScaleFactor::ONE,
            );
        });
        dom_b.in_runtime(|| {
            rec_b.geometry.set(
                GlobalPoint::new(600.0, 0.0),
                Size::new(500.0, 500.0),
                ScaleFactor::ONE,
            );
        });

        let mut sim = drag_sim::<DebugWorldPayload>();
        sim.place(
            dom_a.vdom(),
            ZoneId::new(1),
            Rect::new(10.0, 10.0, 100.0, 40.0),
        );
        sim.place_in(
            dom_a.vdom(),
            rec_b.key,
            ZoneId::new(1),
            Rect::new(10.0, 10.0, 100.0, 40.0),
        );
        sim.pick_up(dom_a.vdom(), DebugWorldPayload(1));
        sim.move_to(dom_a.vdom(), Point::new(650.0, 30.0));
        dom_a.rerender();
        dom_b.rerender();

        let html_a = dioxus_ssr::render(dom_a.vdom());
        let html_b = dioxus_ssr::render(dom_b.vdom());

        assert!(
            html_a.contains("dragging - over nothing"),
            "window A must not claim window B's hover in status chip: {html_a}"
        );
        assert!(
            !html_a.contains("data-over"),
            "window A's zone 1 must not be marked over: {html_a}"
        );
        assert!(
            html_b.contains("dragging - over zone 1"),
            "window B must report hover over zone 1 in status chip: {html_b}"
        );
        assert!(
            html_b.contains(r#"data-over="true""#),
            "window B's zone 1 must be marked over: {html_b}"
        );
    }
}
