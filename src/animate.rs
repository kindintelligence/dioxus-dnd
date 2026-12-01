#![doc = include_str!("../docs/api/animation.md")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dioxus::core::AttributeValue;
use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::a11y::use_reduced_motion_css;
use crate::core::{platform, Easing, ElementTag, Point, Rect};

/// Fallback-only FLIP phase; the `web` path runs the sequence synchronously on the DOM.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum FlipPhase {
    #[default]
    Rest,
    Invert(Point),
}

/// Stored non-reactively so updating `duration`, `easing`, or caller styles
/// never triggers a FLIP measurement.
#[derive(Debug, Clone, Default)]
struct FlipStyleConfig {
    caller_style: String,
    duration: Duration,
    easing: Easing,
}

/// Sub-pixel threshold (px) below which rounding noise does not trigger a transition.
const FLIP_EPSILON: f64 = 0.5;

/// Shared between web and fallback paths so both emit identical inline styles.
#[must_use]
fn invert_style(d: Point) -> String {
    format!(
        "transform: translate({}px, {}px); transition: none;",
        d.x, d.y
    )
}

/// Applied transiently during synchronous `web` measurement so an in-flight
/// transition does not skew the recorded layout rect.
const NEUTRAL_STYLE: &str = "transform: none; transition: none;";

/// Matches what [`platform::flip_step`] leaves on the DOM so VDOM style stays in sync.
#[must_use]
fn rest_style(duration: Duration, easing: &Easing) -> String {
    let duration_ms = duration.as_secs_f64() * 1000.0;
    format!("transform: none; transition: transform {duration_ms}ms {easing};")
}

/// Inverse FLIP delta from `prev` to `layout`, folding in `visual - layout`
/// so an interrupted in-flight transition redirects from its current visual
/// position instead of snapping.
#[must_use]
fn compute_flip_delta(prev: Option<Rect>, visual: Rect, layout: Rect) -> Option<Point> {
    let old = prev?;
    let active_offset = Point::new(visual.x - layout.x, visual.y - layout.y);
    let d = Point::new(
        (old.x + active_offset.x) - layout.x,
        (old.y + active_offset.y) - layout.y,
    );
    if !d.x.is_finite() || !d.y.is_finite() {
        return None;
    }
    (d.x.abs() >= FLIP_EPSILON || d.y.abs() >= FLIP_EPSILON).then_some(d)
}

#[must_use]
fn size_changed(prev: Option<Rect>, width: f64, height: f64) -> bool {
    match prev {
        None => true,
        Some(old) => {
            (old.width - width).abs() >= FLIP_EPSILON || (old.height - height).abs() >= FLIP_EPSILON
        }
    }
}

#[must_use]
fn terminated_style(style: &str) -> Option<String> {
    crate::core::components::terminated(style)
}

#[must_use]
fn format_style_namespace_attr(attribute: &Attribute) -> Option<String> {
    match &attribute.value {
        AttributeValue::Text(value) => {
            let trimmed = value.trim();
            (!trimmed.is_empty()).then(|| format!("{}:{trimmed};", attribute.name))
        }
        AttributeValue::Float(value) => Some(format!("{}:{value};", attribute.name)),
        AttributeValue::Int(value) => Some(format!("{}:{value};", attribute.name)),
        AttributeValue::Bool(value) => Some(format!("{}:{value};", attribute.name)),
        AttributeValue::None => None,
        _ => None,
    }
}

/// Fold caller `style` and non-invariant style-namespace attributes into one
/// string so `platform::flip_step`'s `set_attribute("style")` preserves them.
fn extract_caller_style(attributes: &mut Vec<Attribute>, invariant_properties: &[&str]) -> String {
    let mut fragments = Vec::new();
    attributes.retain(|attribute| {
        if attribute.namespace == Some("style") {
            if invariant_properties.contains(&attribute.name) {
                return false;
            }
            if matches!(attribute.value, AttributeValue::None) {
                return false;
            }
            if let Some(decl) = format_style_namespace_attr(attribute) {
                fragments.push(decl);
                return false;
            }
            return true;
        }
        if attribute.name == "style" {
            if let AttributeValue::Text(style) = &attribute.value {
                if let Some(fragment) = terminated_style(style) {
                    fragments.push(fragment);
                }
            }
            return false;
        }
        true
    });
    fragments.join(" ")
}

/// Appends FLIP's transform/transition last so they override any caller declaration.
#[must_use]
fn compose_flip_style(caller_style: &str, functional_style: &str) -> String {
    match terminated_style(caller_style) {
        Some(prefix) => format!("{prefix} {functional_style}"),
        None => functional_style.to_string(),
    }
}

/// Wraps one list/grid item and glides it to its new position whenever
/// `epoch` changes. See the module docs for the driving pattern.
#[component]
pub fn FlipItem(
    /// Bump this whenever the surrounding order changes.
    epoch: usize,
    /// Transition duration (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    duration: Duration,
    /// CSS easing function (defaults to [`Easing::Ease`]).
    #[props(default, into)]
    easing: Easing,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mounted = use_signal(|| None::<Rc<MountedData>>);
    let mut prev = use_signal(|| None::<Rect>);
    let mut last_epoch = use_signal(|| epoch);
    let mut has_epoch_bumped = use_signal(|| false);
    let mut phase = use_signal(FlipPhase::default);
    let mut measurement_generation = use_signal(|| 0u64);
    let style_config = use_hook(|| Rc::new(RefCell::new(FlipStyleConfig::default())));

    let mut attributes = attributes;
    crate::core::components::protect_attributes(
        &mut attributes,
        &["data-dnd-motion", "onmounted", "onresize"],
    );
    let caller_style = extract_caller_style(&mut attributes, &["transform", "transition"]);
    {
        let mut cfg = style_config.borrow_mut();
        cfg.caller_style.clone_from(&caller_style);
        cfg.duration = duration;
        cfg.easing.clone_from(&easing);
    }

    // Prefer synchronous DOM FLIP (`platform::flip_step`); fall back to an
    // async measurement + Invert/Rest render pair. Initial baseline lives in onmounted/onresize.
    let effect_config = style_config.clone();
    use_effect(use_reactive!(|epoch| {
        if *last_epoch.peek() == epoch {
            return;
        }
        last_epoch.set(epoch);
        has_epoch_bumped.set(true);
        let Some(m) = mounted.peek().clone() else {
            return;
        };
        measurement_generation += 1;
        let generation = *measurement_generation.peek();
        let cfg = effect_config.borrow().clone();
        let full_neutral = compose_flip_style(&cfg.caller_style, NEUTRAL_STYLE);
        let full_rest =
            compose_flip_style(&cfg.caller_style, &rest_style(cfg.duration, &cfg.easing));
        let old_prev = *prev.peek();
        if let Some(layout) =
            platform::flip_step(&m, &full_neutral, &full_rest, |visual, layout| {
                compute_flip_delta(old_prev, visual, layout)
                    .map(|d| compose_flip_style(&cfg.caller_style, &invert_style(d)))
            })
        {
            if matches!(*phase.peek(), FlipPhase::Invert(_)) {
                phase.set(FlipPhase::Rest);
            }
            prev.set(Some(layout));
            return;
        }
        let mut prev = prev;
        spawn(async move {
            match m.get_client_rect().await {
                Ok(r) => {
                    if *measurement_generation.peek() != generation {
                        return;
                    }
                    // Subtract any active fallback Invert transform to recover
                    // the un-transformed layout rect on rapid epoch bumps.
                    let active_invert = match *phase.peek() {
                        FlipPhase::Invert(d) => Some(d),
                        FlipPhase::Rest => None,
                    };
                    let layout_origin = match active_invert {
                        Some(d) => Point::new(r.origin.x - d.x, r.origin.y - d.y),
                        None => Point::new(r.origin.x, r.origin.y),
                    };
                    let now = Rect::new(
                        layout_origin.x,
                        layout_origin.y,
                        r.size.width,
                        r.size.height,
                    );
                    let mut entered_invert = false;
                    if let Some(d) = compute_flip_delta(*prev.peek(), now, now) {
                        phase.set(FlipPhase::Invert(d));
                        entered_invert = true;
                    }
                    if !entered_invert && active_invert.is_some() {
                        phase.set(FlipPhase::Rest);
                    }
                    prev.set(Some(now));
                }
                Err(_) => {
                    if *measurement_generation.peek() == generation
                        && matches!(*phase.peek(), FlipPhase::Invert(_))
                    {
                        phase.set(FlipPhase::Rest);
                    }
                }
            }
        });
    }));

    // Fallback Play phase: force a layout roundtrip before releasing Invert so
    // the browser does not coalesce Invert and Rest into a single paint frame.
    use_effect(move || {
        if !matches!(phase(), FlipPhase::Invert(_)) {
            return;
        }
        let generation = *measurement_generation.peek();
        if let Some(m) = mounted.peek().clone() {
            spawn(async move {
                let _ = m.get_client_rect().await;
                if *measurement_generation.peek() == generation
                    && matches!(*phase.peek(), FlipPhase::Invert(_))
                {
                    phase.set(FlipPhase::Rest);
                }
            });
        } else {
            phase.set(FlipPhase::Rest);
        }
    });

    let functional_style = match phase() {
        FlipPhase::Invert(d) => invert_style(d),
        FlipPhase::Rest => rest_style(duration, &easing),
    };
    let style = compose_flip_style(&caller_style, &functional_style);
    let reduced_motion_css = use_reduced_motion_css();

    let mut merged_attrs = Vec::with_capacity(attributes.len() + 4);
    merged_attrs.push(Attribute::new("style", style, None, false));
    merged_attrs.push(Attribute::new(
        "data-dnd-motion",
        AttributeValue::Bool(true),
        None,
        false,
    ));
    merged_attrs.push(dioxus::html::events::onmounted(
        move |evt: Event<MountedData>| {
            let data = evt.data();
            let mut mounted = mounted;
            mounted.set(Some(data.clone()));
            if prev.peek().is_some() {
                return;
            }
            if let Some(rect) = platform::flip_rect(&data) {
                prev.set(Some(rect));
                return;
            }
            measurement_generation += 1;
            let generation = *measurement_generation.peek();
            let mut prev = prev;
            spawn(async move {
                if let Ok(r) = data.get_client_rect().await {
                    if *measurement_generation.peek() != generation || prev.peek().is_some() {
                        return;
                    }
                    prev.set(Some(Rect::new(
                        r.origin.x,
                        r.origin.y,
                        r.size.width,
                        r.size.height,
                    )));
                }
            });
        },
    ));
    merged_attrs.push(dioxus::html::events::onresize(
        move |evt: Event<ResizeData>| {
            if !matches!(*phase.peek(), FlipPhase::Rest) {
                return;
            }
            let Some(m) = mounted.peek().clone() else {
                return;
            };
            let ever_bumped = *has_epoch_bumped.peek();
            if let Some(measured) = platform::flip_rect(&m) {
                if !ever_bumped || size_changed(*prev.peek(), measured.width, measured.height) {
                    prev.set(Some(measured));
                }
                return;
            }
            let should_refresh = !ever_bumped
                || evt
                    .data()
                    .get_border_box_size()
                    .ok()
                    .is_none_or(|size| size_changed(*prev.peek(), size.width, size.height));
            if !should_refresh {
                return;
            }
            measurement_generation += 1;
            let generation = *measurement_generation.peek();
            let mut prev = prev;
            spawn(async move {
                if let Ok(r) = m.get_client_rect().await {
                    if *measurement_generation.peek() != generation
                        || !matches!(*phase.peek(), FlipPhase::Rest)
                    {
                        return;
                    }
                    prev.set(Some(Rect::new(
                        r.origin.x,
                        r.origin.y,
                        r.size.width,
                        r.size.height,
                    )));
                }
            });
        },
    ));
    merged_attrs.extend(attributes);
    merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));

    let (before_css, inside_css, after_css) = match (as_tag, reduced_motion_css) {
        (_, None) => (None, None, None),
        (ElementTag::Li, Some(css)) => (None, Some(css), None),
        (ElementTag::Tr, Some(css)) => (
            None,
            Some(rsx! {
                td {
                    style: "position: absolute; width: 0; height: 0; padding: 0; border: 0; overflow: hidden;",
                    aria_hidden: true,
                    {css}
                }
            }),
            None,
        ),
        (ElementTag::Tbody, Some(css)) => (
            None,
            None,
            Some(rsx! {
                tfoot {
                    aria_hidden: true,
                    style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0;",
                    tr {
                        td {
                            style: "padding: 0; border: 0;",
                            {css}
                        }
                    }
                }
            }),
        ),
        (_, Some(css)) => (Some(css), None, None),
    };

    let item = crate::core::components::render_element_tag!(as_tag, {
        ..merged_attrs,
        {children}
        {inside_css}
    });

    rsx! {
        {before_css}
        {item}
        {after_css}
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn flip_style_preserves_inline_and_namespaced_caller_styles_in_invert_and_rest() {
        let mut attributes = vec![
            Attribute::new("style", "color: red", None, false),
            Attribute::new("transform", "scale(9)", Some("style"), false),
            Attribute::new("transition", "all 5s linear", Some("style"), false),
            Attribute::new("opacity", "0.5", Some("style"), false),
            Attribute::new("background-color", "navy", Some("style"), false),
            Attribute::new("class", "row", None, false),
        ];

        let caller_style = extract_caller_style(&mut attributes, &["transform", "transition"]);

        assert_eq!(
            caller_style,
            "color: red; opacity:0.5; background-color:navy;"
        );
        assert_eq!(attributes.len(), 1);
        assert_eq!(attributes[0].name, "class");

        let invert = compose_flip_style(&caller_style, &invert_style(Point::new(12.0, -8.0)));
        assert_eq!(
            invert,
            "color: red; opacity:0.5; background-color:navy; transform: translate(12px, -8px); transition: none;"
        );

        let rest = compose_flip_style(
            &caller_style,
            &rest_style(Duration::from_millis(180), &Easing::EaseOut),
        );
        assert_eq!(
            rest,
            "color: red; opacity:0.5; background-color:navy; transform: none; transition: transform 180ms ease-out;"
        );
    }

    #[derive(Clone, Props)]
    struct FlipConfigProps {
        state: Rc<Cell<(usize, Duration, &'static str)>>,
    }

    impl PartialEq for FlipConfigProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.state, &other.state)
        }
    }

    fn flip_config_app(props: FlipConfigProps) -> Element {
        let (epoch, duration, easing) = props.state.get();
        rsx! {
            FlipItem {
                epoch,
                duration,
                easing,
                style: "color: red",
                opacity: "0.75",
                "item"
            }
        }
    }

    #[test]
    fn changing_duration_or_easing_updates_rest_style_and_keeps_caller_styles() {
        let state = Rc::new(Cell::new((0usize, Duration::from_millis(200), "ease")));
        let mut dom = VirtualDom::new_with_props(
            flip_config_app,
            FlipConfigProps {
                state: state.clone(),
            },
        );
        dom.rebuild_in_place();
        let initial = dioxus_ssr::render(&dom);
        assert!(initial.contains(
            "color: red; opacity:0.75; transform: none; transition: transform 200ms ease;"
        ));

        state.set((0, Duration::from_millis(350), "linear"));
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        let updated = dioxus_ssr::render(&dom);
        assert!(updated.contains(
            "color: red; opacity:0.75; transform: none; transition: transform 350ms linear;"
        ));
        assert!(!updated.contains("translate("));
    }

    #[test]
    fn compute_flip_delta_handles_idle_subpixel_and_mid_flight_redirects() {
        assert_eq!(
            compute_flip_delta(
                None,
                Rect::new(200.0, 0.0, 100.0, 40.0),
                Rect::new(200.0, 0.0, 100.0, 40.0),
            ),
            None
        );

        let old = Rect::new(0.0, 46.0, 218.0, 38.0);
        let new_layout = Rect::new(226.0, 0.0, 218.0, 38.0);
        assert_eq!(
            compute_flip_delta(Some(old), new_layout, new_layout),
            Some(Point::new(-226.0, 46.0))
        );

        assert_eq!(
            compute_flip_delta(
                Some(Rect::new(10.0, 20.0, 100.0, 40.0)),
                Rect::new(10.2, 19.7, 100.0, 40.0),
                Rect::new(10.2, 19.7, 100.0, 40.0),
            ),
            None
        );

        // Mid-flight redirect: prev (226, 0) with active offset (-113, +23) returning to (0, 46).
        let prev_dest = Rect::new(226.0, 0.0, 218.0, 38.0);
        let interrupted_visual = Rect::new(-113.0, 69.0, 218.0, 38.0);
        let next_layout = Rect::new(0.0, 46.0, 218.0, 38.0);
        assert_eq!(
            compute_flip_delta(Some(prev_dest), interrupted_visual, next_layout),
            Some(Point::new(113.0, -23.0))
        );

        assert_eq!(
            compute_flip_delta(
                Some(Rect::new(f64::NAN, 0.0, 100.0, 40.0)),
                new_layout,
                new_layout,
            ),
            None
        );
    }

    #[test]
    fn size_changed_detects_css_settlement_and_ignores_subpixel_noise() {
        assert!(size_changed(None, 218.0, 38.0));
        let unstyled = Some(Rect::new(0.0, 0.0, 672.0, 18.0));
        assert!(size_changed(unstyled, 218.67, 38.0));
        let styled = Some(Rect::new(0.0, 46.0, 218.67, 38.0));
        assert!(!size_changed(styled, 218.8, 38.1));
        assert!(size_changed(styled, 332.0, 38.0));
    }

    #[test]
    fn flip_item_as_tag_renders_semantic_list_and_table_rows() {
        fn app() -> Element {
            rsx! {
                crate::core::DndProvider::<u32> {
                    ul {
                        class: "flip-ul",
                        FlipItem {
                            epoch: 0,
                            as_tag: ElementTag::Li,
                            class: "flip-li",
                            "row"
                        }
                    }
                    table {
                        tbody {
                            FlipItem {
                                epoch: 0,
                                as_tag: ElementTag::Tr,
                                class: "flip-tr",
                                td { "cell" }
                            }
                        }
                    }
                }
            }
        }

        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains(r#"<ul class="flip-ul"><li "#) && html.contains(">row</li></ul>"),
            "FlipItem(Li) must render directly inside <ul>: {html}"
        );
        assert!(
            html.contains(r#"<tbody><tr "#) && html.contains("<td>cell</td></tr></tbody>"),
            "FlipItem(Tr) must render directly inside <tbody>: {html}"
        );
    }
}
