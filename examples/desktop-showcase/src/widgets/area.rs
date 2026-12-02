//! Traffic envelope: smooth gradient area curve over recent samples.

use dioxus::prelude::*;

use crate::model::WidgetState;

#[component]
pub fn AreaBody(id: u32, state: Signal<WidgetState>) -> Element {
    let state = state();
    let start = state.samples.len().saturating_sub(28);
    let samples = &state.samples[start..];
    let step = 196.0 / samples.len().saturating_sub(1).max(1) as f64;
    let coords: Vec<(f64, f64)> = samples
        .iter()
        .enumerate()
        .map(|(index, value)| (2.0 + index as f64 * step, 52.0 - value * 44.0))
        .collect();
    let line = coords
        .iter()
        .map(|(x, y)| format!("{x:.1},{y:.1}"))
        .collect::<Vec<_>>()
        .join(" ");
    let fill = format!("2.0,55.0 {line} 198.0,55.0");
    let (end_x, end_y) = coords.last().copied().unwrap_or((198.0, 30.0));
    let (minimum, maximum) = samples
        .iter()
        .copied()
        .fold((1.0_f64, 0.0_f64), |(minimum, maximum), value| {
            (minimum.min(value), maximum.max(value))
        });
    let grad_id = format!("area-grad-{id}");

    rsx! {
        div { class: "metric-row",
            div { class: "metric-primary",
                span { class: "metric-val", {format!("{:.0}–{:.0}", minimum * 100.0, maximum * 100.0)} }
                span { class: "metric-unit", "%" }
            }
            span { class: "metric-meta", "p50–p95" }
        }
        svg {
            class: "chart-svg",
            view_box: "0 0 200 58",
            preserve_aspect_ratio: "xMidYMid meet",
            defs {
                linearGradient { id: "{grad_id}", x1: "0", y1: "0", x2: "0", y2: "1",
                    stop { offset: "0%", stop_color: "currentColor", stop_opacity: "0.28" }
                    stop { offset: "100%", stop_color: "currentColor", stop_opacity: "0.0" }
                }
            }
            line { class: "chart-grid", x1: "0", y1: "14", x2: "200", y2: "14" }
            line { class: "chart-grid", x1: "0", y1: "34", x2: "200", y2: "34" }
            line { class: "chart-baseline", x1: "0", y1: "55", x2: "200", y2: "55" }
            polygon { points: "{fill}", fill: "url(#{grad_id})" }
            polyline {
                class: "area-line",
                points: "{line}",
                stroke_linejoin: "round",
                stroke_linecap: "round",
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
