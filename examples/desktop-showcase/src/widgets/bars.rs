//! Channel load rendered as sleek 12-slot vertical bars with recessed tracks.

use dioxus::prelude::*;

use crate::model::WidgetState;

const SLOTS: usize = 12;

#[component]
pub fn BarsBody(id: u32, state: Signal<WidgetState>) -> Element {
    let state = state();
    let samples: Vec<f64> = state
        .samples
        .iter()
        .rev()
        .take(SLOTS)
        .rev()
        .copied()
        .collect();
    let pitch = 200.0 / SLOTS as f64;
    let bar_w = 8.5;
    let inset = (pitch - bar_w) * 0.5;
    let bars: Vec<(usize, f64, f64, f64)> = samples
        .iter()
        .enumerate()
        .map(|(index, &value)| {
            let height = (value * 46.0).max(2.0);
            let x = index as f64 * pitch + inset;
            (index, x, 54.0 - height, height)
        })
        .collect();
    let average = samples.iter().sum::<f64>() / samples.len().max(1) as f64;
    let peak = samples.iter().copied().fold(0.0_f64, f64::max);
    let grad_id = format!("bars-grad-{id}");

    rsx! {
        div { class: "metric-row",
            div { class: "metric-primary",
                span { class: "metric-val", {format!("{:.0}", average * 100.0)} }
                span { class: "metric-unit", "% avg" }
            }
            span { class: "metric-meta", {format!("peak {:.0}%", peak * 100.0)} }
        }
        svg {
            class: "chart-svg",
            view_box: "0 0 200 58",
            preserve_aspect_ratio: "xMidYMid meet",
            defs {
                linearGradient { id: "{grad_id}", x1: "0", y1: "0", x2: "0", y2: "1",
                    stop { offset: "0%", stop_color: "currentColor", stop_opacity: "0.95" }
                    stop { offset: "100%", stop_color: "currentColor", stop_opacity: "0.28" }
                }
            }
            line { class: "chart-baseline", x1: "0", y1: "54", x2: "200", y2: "54" }
            for (index, x, y, height) in bars {
                g { key: "{index}",
                    rect {
                        class: "chart-bar-track",
                        x: "{x:.1}",
                        y: "6",
                        width: "{bar_w:.1}",
                        height: "48",
                        rx: "1.8",
                    }
                    rect {
                        x: "{x:.1}",
                        y: "{y:.1}",
                        width: "{bar_w:.1}",
                        height: "{height:.1}",
                        rx: "1.8",
                        fill: "url(#{grad_id})",
                    }
                }
            }
        }
    }
}
