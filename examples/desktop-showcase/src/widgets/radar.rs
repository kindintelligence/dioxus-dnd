//! Six-axis systems-health radar with true regular-hex geometry and live axis breakdown.

use dioxus::prelude::*;

use crate::model::WidgetState;

const AXES: usize = 6;
const AXIS_LABELS: [&str; AXES] = ["CPU", "MEM", "NET", "IO", "LAT", "SLA"];
const CENTER_X: f64 = 30.0;
const CENTER_Y: f64 = 28.0;
const RADIUS: f64 = 22.0;

fn point(index: usize, value: f64) -> (f64, f64) {
    let angle = -std::f64::consts::FRAC_PI_2 + index as f64 * std::f64::consts::TAU / AXES as f64;
    (
        CENTER_X + angle.cos() * RADIUS * value,
        CENTER_Y + angle.sin() * RADIUS * value,
    )
}

fn polygon(values: &[f64]) -> String {
    values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let (x, y) = point(index, *value);
            format!("{x:.1},{y:.1}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[component]
pub fn RadarBody(state: Signal<WidgetState>) -> Element {
    let state = state();
    let values = state
        .samples
        .chunks(state.samples.len().div_ceil(AXES).max(1))
        .take(AXES)
        .map(|chunk| chunk.iter().sum::<f64>() / chunk.len() as f64)
        .collect::<Vec<_>>();
    let outer = polygon(&[1.0; AXES]);
    let mid = polygon(&[0.66; AXES]);
    let inner = polygon(&[0.33; AXES]);
    let reading = polygon(&values);
    let vertices: Vec<(usize, f64, f64)> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let (x, y) = point(index, *value);
            (index, x, y)
        })
        .collect();
    let spokes = (0..AXES).map(|index| point(index, 1.0));
    let average = values.iter().sum::<f64>() / values.len().max(1) as f64;

    rsx! {
        div { class: "metric-row",
            div { class: "metric-primary",
                span { class: "metric-val", {format!("{:.0}", average * 100.0)} }
                span { class: "metric-unit", "%" }
            }
            span { class: "metric-meta", "6 axes" }
        }
        div { class: "split-viz",
            svg { class: "radar-svg", view_box: "0 0 60 56",
                polygon { class: "radar-ring", points: "{outer}" }
                polygon { class: "radar-ring", points: "{mid}" }
                polygon { class: "radar-ring", points: "{inner}" }
                for (index, (x, y)) in spokes.enumerate() {
                    line {
                        key: "{index}",
                        class: "radar-spoke",
                        x1: "{CENTER_X}",
                        y1: "{CENTER_Y}",
                        x2: "{x:.1}",
                        y2: "{y:.1}",
                    }
                }
                polygon { class: "radar-fill", points: "{reading}" }
                polygon {
                    class: "radar-line",
                    points: "{reading}",
                    stroke_linejoin: "round",
                }
                for (index, x, y) in vertices {
                    circle {
                        key: "{index}",
                        cx: "{x:.1}",
                        cy: "{y:.1}",
                        r: "1.6",
                        fill: "currentColor",
                    }
                }
            }
            div { class: "axis-grid",
                for (ix, label) in AXIS_LABELS.iter().enumerate() {
                    {
                        let pct = values.get(ix).copied().unwrap_or(0.0) * 100.0;
                        rsx! {
                            div { key: "{label}", class: "axis-cell",
                                span { class: "axis-key", "{label}" }
                                span { class: "axis-num", {format!("{pct:.0}")} }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_scale_polygon_has_one_point_per_axis() {
        assert_eq!(polygon(&[1.0; AXES]).split_whitespace().count(), AXES);
    }
}
