//! Mission Control: the polished multi-window drag-and-drop showcase.
//!
//! Live signal-backed widgets that keep animating inside the drag ghost
//! while crossing between windows - the thing serialized drag-and-drop
//! cannot do. The payload is a [`model::Widget`]: a live `Signal` handle,
//! which no OS drag protocol could carry.

mod layout;
mod model;
mod theme;
mod ticker;
mod widgets;

use std::time::Duration;

use dioxus::desktop::tao::dpi::LogicalSize;
use dioxus::desktop::{Config, Window, WindowBuilder, WindowConfig};
use dioxus::prelude::*;
use dioxus_dnd::prelude::*;

use layout::WindowRole;
use model::{Model, Satellite, Widget, DOCK};
use widgets::WidgetCard;

fn main() {
    dioxus::LaunchBuilder::new()
        .with_cfg(
            Config::new().with_window(
                WindowBuilder::new()
                    .with_title("dioxus-dnd - mission control")
                    .with_inner_size(LogicalSize::new(780.0, 640.0)),
            ),
        )
        .launch(mission_control);
}

fn mission_control() -> Element {
    let world = use_dnd_world::<Widget>();
    let model = use_dnd_model(Model::new);
    ticker::use_ticker(model.clone());
    use_demo_layout(model.clone(), WindowRole::MissionControl);

    let mut satellite_seq = use_signal(|| 0u32);
    let spawn_model = model.clone();
    let open_satellite = move |_| {
        let n = *satellite_seq.peek() + 1;
        satellite_seq.set(n);
        let satellite = spawn_model.new_satellite(n);
        let mut satellites = spawn_model.satellites;
        satellites.write().push(satellite);
    };

    let joined = world.windows().len();
    let linked = match joined {
        1 => "1 linked".to_string(),
        n => format!("{n} linked"),
    };
    let open_satellites = model.satellites.read().clone();
    rsx! {
        Chrome {
            header: rsx! {
                div { class: "brand-group",
                    span { class: "brand-logo", DndMark {} }
                    span { class: "brand", "Mission Control" }
                    span { class: "brand-sep", "/" }
                    span { class: "brand-sub", "DndWorld" }
                }
                span { class: "status-pill",
                    span { class: "status-node" }
                    "{linked}"
                }
                button { class: "spawn", onclick: open_satellite, "+ Satellite" }
            },
            WidgetZone {
                zone: DOCK,
                label: "Dock".to_string(),
                widgets: model.dock,
                empty_hint: "All widgets deployed".to_string(),
            }
        }
        for satellite in open_satellites {
            Window {
                key: "{satellite.zone}",
                config: WindowConfig::new().with_window(
                    WindowBuilder::new()
                        .with_title(format!("dioxus-dnd - satellite {}", satellite.n))
                        .with_inner_size(LogicalSize::new(400.0, 620.0)),
                ),
                onclose: {
                    let mut satellites = model.satellites;
                    move |_| {
                        // Only unmount the child `Window` here; `SatelliteWindow`'s
                        // `use_drop` returns widgets and drops `DndScope` once unmounted.
                        satellites.write().retain(|open| open.zone != satellite.zone);
                    }
                },
                SatelliteWindow { satellite }
            }
        }
    }
}

#[component]
fn SatelliteWindow(satellite: Satellite) -> Element {
    let model = use_context::<Model>();
    ticker::use_ticker(model.clone());
    use_demo_layout(model.clone(), WindowRole::Satellite(satellite.n));
    use_satellite_cleanup(model, satellite);
    rsx! {
        Chrome {
            header: rsx! {
                div { class: "brand-group",
                    span { class: "brand-logo", DndMark {} }
                    span { class: "brand", {format!("Satellite {:02}", satellite.n)} }
                    span { class: "brand-sep", "/" }
                    span { class: "brand-sub", "dock" }
                }
                span { class: "status-pill",
                    span { class: "status-node" }
                    "uplinked"
                }
            },
            WidgetZone {
                zone: satellite.zone,
                label: format!("Satellite {}", satellite.n),
                widgets: satellite.widgets,
                empty_hint: "Drop a live widget here".to_string(),
            }
        }
    }
}

/// Lifted-tile mark matching the gallery's `DndLogo`.
#[component]
fn DndMark() -> Element {
    rsx! {
        svg {
            width: "18",
            height: "18",
            view_box: "0 0 28 28",
            fill: "none",
            "aria-hidden": "true",
            rect {
                x: "2.5",
                y: "8.5",
                width: "15",
                height: "15",
                rx: "3.5",
                stroke: "#52525B",
                stroke_width: "1.5",
                stroke_dasharray: "3 2.5",
            }
            rect {
                x: "9.5",
                y: "2.5",
                width: "15.5",
                height: "15.5",
                rx: "3.5",
                fill: "#E4E4E7",
            }
            rect { x: "14", y: "7", width: "2.2", height: "2.2", rx: "0.5", fill: "#09090B" }
            rect { x: "18.3", y: "7", width: "2.2", height: "2.2", rx: "0.5", fill: "#2563EB" }
            rect { x: "14", y: "11.3", width: "2.2", height: "2.2", rx: "0.5", fill: "#09090B" }
            rect { x: "18.3", y: "11.3", width: "2.2", height: "2.2", rx: "0.5", fill: "#09090B" }
        }
    }
}

/// Watch the shared layout epoch; each bump snaps THIS window to its demo
/// slot (only a window's own runtime may touch its tao handle).
fn use_demo_layout(model: Model, role: WindowRole) {
    let epoch = model.layout_epoch;
    use_effect(move || {
        if epoch() > 0 {
            layout::snap(role);
        }
    });
}

fn use_satellite_cleanup(model: Model, satellite: Satellite) {
    // Closing a satellite returns its widgets to the dock, retires its zone,
    // and reclaims its independently owned list signal; repeats are inert.
    use_drop(move || {
        let _ = model.close_satellite(satellite);
    });
}

/// Shared per-window shell: provider, styles, bridge, ghost overlay and the
/// accessibility live region.
#[component]
fn Chrome(header: Element, children: Element) -> Element {
    let model = use_context::<Model>();
    rsx! {
        style { {theme::STYLE} }
        MultiWindowProvider::<Widget> {
            div {
                class: "chrome",
                tabindex: "0",
                autofocus: true,
                onkeydown: move |event| {
                    // `D` anywhere: snap every window to the filming layout.
                    if event.key().to_string().eq_ignore_ascii_case("d") {
                        let mut epoch = model.layout_epoch;
                        let next = *epoch.peek() + 1;
                        epoch.set(next);
                    }
                },
                header { class: "chrome-head", {header} }
                {children}
            }
            DragOverlay::<Widget> {
                match_source: true,
                settle: SettleConfig::new(Duration::from_millis(200))
                    .with_easing("cubic-bezier(0.22, 1, 0.36, 1)"),
                class: "ghost",
                // Payload is a live Signal handle, so the ghost keeps animating across windows.
                render: move |widget: Widget| rsx! { WidgetCard { widget } },
            }
            LiveRegion::<Widget> {}
        }
    }
}

/// One drop zone listing live widgets; both window kinds render this.
#[component]
fn WidgetZone(
    zone: ZoneId,
    label: String,
    widgets: Signal<Vec<Widget>>,
    empty_hint: String,
) -> Element {
    let model = use_context::<Model>();
    rsx! {
        DropZone::<Widget> {
            id: zone,
            label: label.clone(),
            class: "zone",
            on_drop: move |o: DropOutcome<Widget>| model.deliver(o.payload, o.to, o.effect),
            for widget in widgets() {
                Draggable::<Widget> {
                    key: "{widget.id}",
                    payload: widget,
                    zone,
                    label: widget.kind.title(),
                    class: "slot",
                    WidgetCard { widget }
                }
            }
            if widgets().is_empty() {
                p { class: "empty", {empty_hint.clone()} }
            }
        }
    }
}
