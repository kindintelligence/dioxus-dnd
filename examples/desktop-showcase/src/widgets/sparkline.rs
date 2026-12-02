//! Streaming telemetry chart: refined SVG line with gradient wash and live endpoint.

use dioxus::prelude::*;

use crate::model::WidgetState;

#[component]
pub fn SparklineBody(id: u32, state: Signal<WidgetState>) -> Element {
    let s = state();
    let count = s.samples.len().max(2);
    let step = 196.0 / (count - 1) as f64;
    let coords: Vec<(f64, f64)> = s
        .samples
        .iter()
        .enumerate()
        .map(|(i, v)| (2.0 + i as f64 * step, 52.0 - v * 44.0))
        .collect();
    let points = coords
        .iter()
        .map(|(x, y)| format!("{x:.1},{y:.1}"))
        .collect::<Vec<_>>()
        .join(" ");
    let area = format!("2.0,55.0 {points} 198.0,55.0");
    let (end_x, end_y) = coords.last().copied().unwrap_or((198.0, 30.0));
    let latest = s.samples.last().copied().unwrap_or(0.5);
    let prev = s
        .samples
        .get(s.samples.len().saturating_sub(10))
        .copied()
        .unwrap_or(latest);
    let delta = (latest - prev) * 100.0;
    let delta_label = if delta >= 0.5 {
        format!("+{delta:.0} mV")
    } else if delta <= -0.5 {
        format!("{delta:.0} mV")
    } else {
        "steady".to_string()
    };
    let grad_id = format!("spark-grad-{id}");

    rsx! {
        div { class: "metric-row",
            div { class: "metric-primary",
                span { class: "metric-val", {format!("{:.0}", latest * 100.0)} }
                span { class: "metric-unit", "mV" }
            }
            span { class: "metric-meta", "{delta_label}" }
        }
        svg {
            class: "chart-svg",
            view_box: "0 0 200 58",
            preserve_aspect_ratio: "xMidYMid meet",
            defs {
                linearGradient { id: "{grad_id}", x1: "0", y1: "0", x2: "0", y2: "1",
                    stop { offset: "0%", stop_color: "currentColor", stop_opacity: "0.22" }
                    stop { offset: "100%", stop_color: "currentColor", stop_opacity: "0.0" }
                }
            }
            line { class: "chart-grid", x1: "0", y1: "14", x2: "200", y2: "14" }
            line { class: "chart-grid", x1: "0", y1: "34", x2: "200", y2: "34" }
            line { class: "chart-baseline", x1: "0", y1: "55", x2: "200", y2: "55" }
            polygon { points: "{area}", fill: "url(#{grad_id})" }
            polyline {
                points: "{points}",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "1.45",
                stroke_linejoin: "round",
                stroke_linecap: "round",
            }
            circle {
                cx: "{end_x:.1}",
                cy: "{end_y:.1}",
                r: "4.2",
                fill: "currentColor",
                opacity: "0.22",
            }
            circle {
                cx: "{end_x:.1}",
                cy: "{end_y:.1}",
                r: "2.1",
                fill: "currentColor",
            }
        }
    }
}
