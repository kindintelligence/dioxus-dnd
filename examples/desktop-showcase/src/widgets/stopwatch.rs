//! Mission clock: refined tabular readout paired with a 20-step cadence sweep.

use dioxus::prelude::*;

use crate::model::WidgetState;

const STEPS: usize = 20;

#[component]
pub fn StopwatchBody(state: Signal<WidgetState>) -> Element {
    let ticks = state().ticks;
    let ms = ticks * 50;
    let minutes = ms / 60_000;
    let seconds = (ms / 1_000) % 60;
    let tenths = (ms % 1_000) / 100;
    // 20 ticks = 1.0s cadence sweep.
    let head = (ticks % STEPS as u64) as usize;

    rsx! {
        div { class: "metric-row",
            div { class: "metric-primary",
                span { class: "metric-val", {format!("{minutes:02}:{seconds:02}.{tenths}")} }
            }
            span { class: "metric-meta", "T+ elapsed" }
        }
        div { class: "clock-footer",
            div { class: "clock-ticks",
                for ix in 0..STEPS {
                    {
                        let lit = ix <= head;
                        let is_head = ix == head;
                        let h = if is_head {
                            "18px"
                        } else if ix % 5 == 0 {
                            "13px"
                        } else {
                            "9px"
                        };
                        rsx! {
                            span {
                                key: "{ix}",
                                class: "clock-tick",
                                "data-lit": lit.then_some("true"),
                                "data-head": is_head.then_some("true"),
                                style: "height: {h};",
                            }
                        }
                    }
                }
            }
            div { class: "clock-scale",
                span { "0.0s" }
                span { "20 Hz sync" }
                span { "1.0s" }
            }
        }
    }
}
