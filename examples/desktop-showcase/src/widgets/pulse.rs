//! Crew pulse: crisp oscilloscope-style ECG trace with fade-in tail.

use dioxus::prelude::*;

use crate::model::WidgetState;

/// One heartbeat complex, repeated and scrolled; x values in 0..50.
const BEAT: [(f64, f64); 10] = [
    (0.0, 32.0),
    (12.0, 32.0),
    (15.5, 29.0),
    (19.0, 32.0),
    (22.0, 38.0),
    (25.5, 10.0),
    (29.0, 44.0),
    (32.5, 32.0),
    (38.0, 29.5),
    (50.0, 32.0),
];

#[component]
pub fn PulseBody(id: u32, state: Signal<WidgetState>) -> Element {
    let s = state();
    let phase = (s.ticks as f64 * (s.bpm / 60.0) * 1.9) % 50.0;
    let mut points = Vec::with_capacity(BEAT.len() * 5);
    for cycle in 0..5 {
        for (x, y) in BEAT {
            points.push(format!("{:.1},{:.1}", x + cycle as f64 * 50.0 - phase, y));
        }
    }
    let points = points.join(" ");
    let grad_id = format!("pulse-grad-{id}");
    let rhythm = if s.bpm > 90.0 { "elevated" } else { "nominal" };

    rsx! {
        div { class: "metric-row",
            div { class: "metric-primary",
                span { class: "metric-val", {format!("{:.0}", s.bpm)} }
                span { class: "metric-unit", "bpm" }
            }
            span { class: "metric-meta", "{rhythm}" }
        }
        svg {
            class: "chart-svg chart-svg-clip",
            view_box: "0 0 200 58",
            preserve_aspect_ratio: "xMidYMid meet",
            defs {
                linearGradient { id: "{grad_id}", x1: "0", y1: "0", x2: "1", y2: "0",
                    stop { offset: "0%", stop_color: "currentColor", stop_opacity: "0.08" }
                    stop { offset: "30%", stop_color: "currentColor", stop_opacity: "0.75" }
                    stop { offset: "100%", stop_color: "currentColor", stop_opacity: "1.0" }
                }
            }
            line { class: "chart-grid", x1: "0", y1: "16", x2: "200", y2: "16" }
            line { class: "chart-baseline", x1: "0", y1: "32", x2: "200", y2: "32" }
            line { class: "chart-grid", x1: "0", y1: "48", x2: "200", y2: "48" }
            polyline {
                points: "{points}",
                fill: "none",
                stroke: "url(#{grad_id})",
                stroke_width: "1.35",
                stroke_linejoin: "round",
                stroke_linecap: "round",
            }
        }
    }
}
