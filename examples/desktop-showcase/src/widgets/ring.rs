//! Deploy progress: thin radial gauge paired with a 3-stage pipeline breakdown.

use dioxus::prelude::*;

use crate::model::WidgetState;

/// r = 20 -> circumference 2*pi*20.
const CIRCUMFERENCE: f64 = 125.66;

const STAGES: [&str; 3] = ["build", "test", "ship"];

#[component]
pub fn RingBody(state: Signal<WidgetState>) -> Element {
    let level = state().level;
    let offset = CIRCUMFERENCE * (1.0 - level);
    let active_ix = ((level * 3.0) as usize).min(2);
    let phase = STAGES[active_ix];

    rsx! {
        div { class: "metric-row",
            div { class: "metric-primary",
                span { class: "metric-val", {format!("{:.0}", level * 100.0)} }
                span { class: "metric-unit", "%" }
            }
            span { class: "metric-meta", "{phase}" }
        }
        div { class: "split-viz",
            svg { class: "ring-svg", view_box: "0 0 48 48",
                circle {
                    class: "ring-track",
                    cx: "24",
                    cy: "24",
                    r: "20",
                    fill: "none",
                    stroke_width: "2.2",
                }
                circle {
                    cx: "24",
                    cy: "24",
                    r: "20",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2.2",
                    stroke_linecap: "round",
                    stroke_dasharray: "{CIRCUMFERENCE}",
                    stroke_dashoffset: "{offset:.2}",
                    transform: "rotate(-90 24 24)",
                }
                text {
                    x: "24",
                    y: "26.5",
                    text_anchor: "middle",
                    fill: "#A1A1AA",
                    font_size: "9",
                    font_weight: "400",
                    {format!("{}/3", active_ix + 1)}
                }
            }
            div { class: "stage-list",
                for (ix, name) in STAGES.iter().enumerate() {
                    {
                        let stage_fill = ((level * 3.0) - ix as f64).clamp(0.0, 1.0) * 100.0;
                        let st = if ix < active_ix {
                            "done"
                        } else if ix == active_ix {
                            "active"
                        } else {
                            "idle"
                        };
                        rsx! {
                            div { key: "{name}", class: "stage-item", "data-state": "{st}",
                                span { class: "stage-name", "{name}" }
                                div { class: "stage-bar-wrap",
                                    div {
                                        class: "stage-bar-fill",
                                        style: "width: {stage_fill:.0}%;",
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
