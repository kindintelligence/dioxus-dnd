//! The widget cards: shared chrome + one body module per kind.

mod area;
mod bars;
mod pulse;
mod radar;
mod ring;
mod sparkline;
mod stopwatch;

use dioxus::prelude::*;

use crate::model::{Widget, WidgetKind};

/// Six-square grip matching the gallery's `GripIcon`.
#[component]
fn GripSquares() -> Element {
    rsx! {
        svg {
            width: "11",
            height: "11",
            view_box: "0 0 12 12",
            fill: "currentColor",
            "aria-hidden": "true",
            rect { x: "2.5", y: "1.5", width: "1.8", height: "1.8", rx: "0.5" }
            rect { x: "7.5", y: "1.5", width: "1.8", height: "1.8", rx: "0.5" }
            rect { x: "2.5", y: "5", width: "1.8", height: "1.8", rx: "0.5" }
            rect { x: "7.5", y: "5", width: "1.8", height: "1.8", rx: "0.5" }
            rect { x: "2.5", y: "8.5", width: "1.8", height: "1.8", rx: "0.5" }
            rect { x: "7.5", y: "8.5", width: "1.8", height: "1.8", rx: "0.5" }
        }
    }
}

/// One live widget card. The SAME component renders in the dock, in a
/// satellite, and inside the drag ghost - it reads the widget's live signal,
/// so it keeps animating wherever it is presented, mid-drag included.
#[component]
pub fn WidgetCard(widget: Widget) -> Element {
    rsx! {
        div { class: "widget", "data-kind": widget.kind.name(),
            header { class: "widget-head",
                span { class: "widget-title", {widget.kind.title()} }
                span { class: "widget-grip", GripSquares {} }
            }
            div { class: "widget-body",
                match widget.kind {
                    WidgetKind::Sparkline => rsx! { sparkline::SparklineBody { id: widget.id, state: widget.state } },
                    WidgetKind::Stopwatch => rsx! { stopwatch::StopwatchBody { state: widget.state } },
                    WidgetKind::Ring => rsx! { ring::RingBody { state: widget.state } },
                    WidgetKind::Pulse => rsx! { pulse::PulseBody { id: widget.id, state: widget.state } },
                    WidgetKind::Bars => rsx! { bars::BarsBody { id: widget.id, state: widget.state } },
                    WidgetKind::Area => rsx! { area::AreaBody { id: widget.id, state: widget.state } },
                    WidgetKind::Radar => rsx! { radar::RadarBody { state: widget.state } },
                }
            }
        }
    }
}
