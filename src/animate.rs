#![doc = include_str!("../docs/api/animation.md")]

use crate::core::access::TryAccess;
use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::time::Duration;

use dioxus::core::AttributeValue;
use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::a11y::use_reduced_motion_css;
use crate::core::components::{duration_ms, TagContentModel};
use crate::core::{platform, Easing, ElementTag, Point, Rect};

/// Fallback-only FLIP phase; the `web` path runs the sequence synchronously on the DOM.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum FlipPhase {
    #[default]
    Rest,
    Invert(Point),
}

/// Tracks the last observed `epoch` and whether any reorder bump has occurred.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EpochState {
    Initial(usize),
    Bumped(usize),
}

impl EpochState {
    const fn epoch(self) -> usize {
        match self {
            Self::Initial(e) | Self::Bumped(e) => e,
        }
    }

    const fn ever_bumped(self) -> bool {
        matches!(self, Self::Bumped(_))
    }
}

/// Monotonic token cancelling stale async `get_client_rect` completions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct MeasureGeneration(u64);

impl MeasureGeneration {
    fn advance(&mut self) -> Self {
        self.0 = self.0.wrapping_add(1);
        *self
    }
}

/// Where the shared reduced-motion stylesheet mounts relative to the host tag
/// so restricted parents (`<ul>`, `<ol>`, `<tbody>`, `<table>`) stay valid HTML.
enum ReducedMotionSlot {
    None,
    Before(Element),
    Inside(Element),
    After(Element),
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

/// Static fast-path rest style matching the default `FlipItem` props (`200ms`, `Ease`).
const DEFAULT_REST_STYLE: &str = "transform: none; transition: transform 200ms ease;";

/// Matches what [`platform::flip_step`] leaves on the DOM so VDOM style stays in sync.
#[must_use]
fn rest_style(duration: Duration, easing: &Easing) -> Cow<'static, str> {
    if duration == Duration::from_millis(200) && *easing == Easing::Ease {
        Cow::Borrowed(DEFAULT_REST_STYLE)
    } else {
        let ms = duration_ms(duration);
        Cow::Owned(format!(
            "transform: none; transition: transform {ms}ms {easing};"
        ))
    }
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
    if !d.is_finite() {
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

fn push_style_fragment(out: &mut String, fragment: &str) {
    let trimmed = fragment.trim();
    if trimmed.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(trimmed);
    if !trimmed.ends_with(';') {
        out.push(';');
    }
}

fn push_style_namespace_attr(out: &mut String, attribute: &Attribute) -> bool {
    let sep = !out.is_empty();
    match &attribute.value {
        AttributeValue::Text(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return false;
            }
            if sep {
                out.push(' ');
            }
            let _ = write!(out, "{}:{trimmed};", attribute.name);
            true
        }
        AttributeValue::Float(value) => {
            if sep {
                out.push(' ');
            }
            let _ = write!(out, "{}:{value};", attribute.name);
            true
        }
        AttributeValue::Int(value) => {
            if sep {
                out.push(' ');
            }
            let _ = write!(out, "{}:{value};", attribute.name);
            true
        }
        AttributeValue::Bool(value) => {
            if sep {
                out.push(' ');
            }
            let _ = write!(out, "{}:{value};", attribute.name);
            true
        }
        AttributeValue::None => false,
        _ => false,
    }
}

/// Fold caller `style` and non-invariant style-namespace attributes into one
/// string so `platform::flip_step`'s `set_attribute("style")` preserves them.
fn extract_caller_style(attributes: &mut Vec<Attribute>, invariant_properties: &[&str]) -> String {
    let mut out = String::new();
    attributes.retain(|attribute| {
        if attribute.namespace == Some("style") {
            if invariant_properties.contains(&attribute.name) {
                return false;
            }
            if matches!(attribute.value, AttributeValue::None) {
                return false;
            }
            return !push_style_namespace_attr(&mut out, attribute);
        }
        if attribute.name == "style" {
            if let AttributeValue::Text(style) = &attribute.value {
                push_style_fragment(&mut out, style);
            }
            return false;
        }
        true
    });
    out
}

/// Appends FLIP's transform/transition last so they override any caller declaration.
#[must_use]
fn compose_flip_style<'a>(caller_style: &str, functional_style: Cow<'a, str>) -> Cow<'a, str> {
    let trimmed = caller_style.trim();
    if trimmed.is_empty() {
        return functional_style;
    }
    let needs_semi = !trimmed.ends_with(';');
    let mut out =
        String::with_capacity(trimmed.len() + usize::from(needs_semi) + 1 + functional_style.len());
    out.push_str(trimmed);
    if needs_semi {
        out.push(';');
    }
    out.push(' ');
    out.push_str(&functional_style);
    Cow::Owned(out)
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
    let mut mounted = use_hook(|| CopyValue::new(None::<Rc<MountedData>>));
    let mut prev = use_hook(|| CopyValue::new(None::<Rect>));
    let mut epoch_state = use_hook(|| CopyValue::new(EpochState::Initial(epoch)));
    let mut phase = use_signal(FlipPhase::default);
    let mut measurement_generation = use_hook(|| CopyValue::new(MeasureGeneration::default()));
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
        if epoch_state.read().epoch() == epoch {
            return;
        }
        epoch_state.set(EpochState::Bumped(epoch));
        let Some(m) = mounted.read().clone() else {
            return;
        };
        let generation = measurement_generation.write().advance();
        if cfg!(feature = "web") {
            let cfg = effect_config.borrow();
            let full_neutral = compose_flip_style(&cfg.caller_style, Cow::Borrowed(NEUTRAL_STYLE));
            let full_rest =
                compose_flip_style(&cfg.caller_style, rest_style(cfg.duration, &cfg.easing));
            let old_prev = *prev.read();
            if let Some(layout) =
                platform::flip_step(&m, &full_neutral, &full_rest, |visual, layout| {
                    compute_flip_delta(old_prev, visual, layout).map(|d| {
                        compose_flip_style(&cfg.caller_style, Cow::Owned(invert_style(d)))
                            .into_owned()
                    })
                })
            {
                if matches!(*phase.peek(), FlipPhase::Invert(_)) {
                    phase.set(FlipPhase::Rest);
                }
                prev.set(Some(layout));
                return;
            }
        }
        spawn(async move {
            match m.get_client_rect().await {
                Ok(r) => {
                    if !measurement_generation
                        .try_read()
                        .while_alive()
                        .is_some_and(|g| *g == generation)
                    {
                        return;
                    }
                    // Subtract any active fallback Invert transform to recover
                    // the un-transformed layout rect on rapid epoch bumps, while
                    // passing the transformed visual rect so the active offset
                    // is folded into the redirected delta.
                    let active_invert = match phase.try_peek().while_alive().map(|p| *p) {
                        Some(FlipPhase::Invert(d)) => Some(d),
                        Some(FlipPhase::Rest) | None => None,
                    };
                    let raw = Rect::from(r);
                    let now = match active_invert {
                        Some(d) => raw.translate(Point::new(-d.x, -d.y)),
                        None => raw,
                    };
                    let old_prev = prev.try_read().while_alive().and_then(|p| *p);
                    let mut entered_invert = false;
                    if let Some(d) = compute_flip_delta(old_prev, raw, now) {
                        if let Some(mut p) = phase.try_write().while_alive() {
                            *p = FlipPhase::Invert(d);
                        }
                        entered_invert = true;
                    }
                    if !entered_invert && active_invert.is_some() {
                        if let Some(mut p) = phase.try_write().while_alive() {
                            *p = FlipPhase::Rest;
                        }
                    }
                    if let Some(mut slot) = prev.try_write().while_alive() {
                        *slot = Some(now);
                    }
                }
                Err(_) => {
                    if measurement_generation
                        .try_read()
                        .while_alive()
                        .is_some_and(|g| *g == generation)
                        && phase
                            .try_peek()
                            .while_alive()
                            .is_some_and(|p| matches!(*p, FlipPhase::Invert(_)))
                    {
                        if let Some(mut p) = phase.try_write().while_alive() {
                            *p = FlipPhase::Rest;
                        }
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
        let generation = *measurement_generation.read();
        if let Some(m) = mounted.read().clone() {
            spawn(async move {
                let _ = m.get_client_rect().await;
                if measurement_generation
                    .try_read()
                    .while_alive()
                    .is_some_and(|g| *g == generation)
                    && phase
                        .try_peek()
                        .while_alive()
                        .is_some_and(|p| matches!(*p, FlipPhase::Invert(_)))
                {
                    if let Some(mut p) = phase.try_write().while_alive() {
                        *p = FlipPhase::Rest;
                    }
                }
            });
        } else {
            phase.set(FlipPhase::Rest);
        }
    });

    let functional_style = match phase() {
        FlipPhase::Invert(d) => Cow::Owned(invert_style(d)),
        FlipPhase::Rest => rest_style(duration, &easing),
    };
    let style = compose_flip_style(&caller_style, functional_style);
    let reduced_motion_css = use_reduced_motion_css();

    let mut merged_attrs = Vec::with_capacity(attributes.len() + 4);
    // Pushed in sorted name order: data-dnd-motion < onmounted < onresize < style.
    merged_attrs.push(Attribute::new(
        "data-dnd-motion",
        AttributeValue::Bool(true),
        None,
        false,
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "onmounted",
        move |evt: Event<MountedData>| {
            let data = evt.data();
            mounted.set(Some(data.clone()));
            if prev.read().is_some() {
                return;
            }
            if let Some(rect) = platform::flip_rect(&data) {
                prev.set(Some(rect));
                return;
            }
            let generation = measurement_generation.write().advance();
            spawn(async move {
                if let Ok(r) = data.get_client_rect().await {
                    if !measurement_generation
                        .try_read()
                        .while_alive()
                        .is_some_and(|g| *g == generation)
                        || prev.try_read().while_alive().is_some_and(|p| p.is_some())
                    {
                        return;
                    }
                    if let Some(mut slot) = prev.try_write().while_alive() {
                        *slot = Some(Rect::from(r));
                    }
                }
            });
        },
    ));
    merged_attrs.push(crate::core::components::event_attr(
        "onresize",
        move |evt: Event<ResizeData>| {
            if !matches!(*phase.peek(), FlipPhase::Rest) {
                return;
            }
            let Some(m) = mounted.read().clone() else {
                return;
            };
            let ever_bumped = epoch_state.read().ever_bumped();
            if let Some(measured) = platform::flip_rect(&m) {
                if !ever_bumped || size_changed(*prev.read(), measured.width, measured.height) {
                    prev.set(Some(measured));
                }
                return;
            }
            let should_refresh = !ever_bumped
                || evt
                    .data()
                    .get_border_box_size()
                    .ok()
                    .is_none_or(|size| size_changed(*prev.read(), size.width, size.height));
            if !should_refresh {
                return;
            }
            let generation = measurement_generation.write().advance();
            spawn(async move {
                if let Ok(r) = m.get_client_rect().await {
                    if !measurement_generation
                        .try_read()
                        .while_alive()
                        .is_some_and(|g| *g == generation)
                        || !phase
                            .try_peek()
                            .while_alive()
                            .is_some_and(|p| matches!(*p, FlipPhase::Rest))
                    {
                        return;
                    }
                    if let Some(mut slot) = prev.try_write().while_alive() {
                        *slot = Some(Rect::from(r));
                    }
                }
            });
        },
    ));
    merged_attrs.push(match style {
        Cow::Borrowed(s) => Attribute::new("style", s, None, false),
        Cow::Owned(s) => Attribute::new("style", s, None, false),
    });
    if !attributes.is_empty() {
        merged_attrs.extend(attributes);
        merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    }
    debug_assert!(merged_attrs.is_sorted_by_key(|attr| (attr.name, attr.namespace)));

    let reduced_motion = match (as_tag, as_tag.content_model(), reduced_motion_css) {
        (_, _, None) => ReducedMotionSlot::None,
        (ElementTag::Li | ElementTag::Th | ElementTag::Td, _, Some(css)) => {
            ReducedMotionSlot::Inside(css)
        }
        (_, TagContentModel::Table, Some(css)) => ReducedMotionSlot::Inside(rsx! {
            tfoot {
                aria_hidden: true,
                style: "position: absolute; width: 0; height: 0; border: 0; padding: 0; margin: 0; overflow: hidden;",
                tr {
                    td {
                        style: "padding: 0; border: 0;",
                        {css}
                    }
                }
            }
        }),
        (_, TagContentModel::TableRow, Some(css)) => ReducedMotionSlot::Inside(rsx! {
            td {
                style: "position: absolute; width: 0; height: 0; padding: 0; border: 0; overflow: hidden;",
                aria_hidden: true,
                {css}
            }
        }),
        (ElementTag::Tfoot, TagContentModel::TableBody, Some(css)) => {
            ReducedMotionSlot::Inside(rsx! {
                tr {
                    aria_hidden: true,
                    style: "position: absolute; width: 0; height: 0; overflow: hidden;",
                    td {
                        style: "padding: 0; border: 0;",
                        {css}
                    }
                }
            })
        }
        (_, TagContentModel::TableBody, Some(css)) => ReducedMotionSlot::After(rsx! {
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
        (_, _, Some(css)) => ReducedMotionSlot::Before(css),
    };
    let (before_css, inside_css, after_css) = match reduced_motion {
        ReducedMotionSlot::None => (None, None, None),
        ReducedMotionSlot::Before(el) => (Some(el), None, None),
        ReducedMotionSlot::Inside(el) => (None, Some(el), None),
        ReducedMotionSlot::After(el) => (None, None, Some(el)),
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
    use crate::test::harness::TestDom;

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

        let invert = compose_flip_style(
            &caller_style,
            Cow::Owned(invert_style(Point::new(12.0, -8.0))),
        );
        assert_eq!(
            invert,
            "color: red; opacity:0.5; background-color:navy; transform: translate(12px, -8px); transition: none;"
        );

        let rest = compose_flip_style(
            &caller_style,
            rest_style(Duration::from_millis(180), &Easing::EaseOut),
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
        let mut dom = TestDom::new_with_props(
            flip_config_app,
            FlipConfigProps {
                state: state.clone(),
            },
        );
        dom.rebuild_in_place();
        let initial = dioxus_ssr::render(dom.vdom());
        assert!(initial.contains(
            "color: red; opacity:0.75; transform: none; transition: transform 200ms ease;"
        ));

        state.set((0, Duration::from_millis(350), "linear"));
        dom.mark_dirty(ScopeId::APP);
        dom.process_events();
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
        let updated = dioxus_ssr::render(dom.vdom());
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

        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            html.contains(r#"<ul class="flip-ul"><li "#) && html.contains(">row</li></ul>"),
            "FlipItem(Li) must render directly inside <ul>: {html}"
        );
        assert!(
            html.contains(r#"<tbody><tr "#) && html.contains("<td>cell</td></tr></tbody>"),
            "FlipItem(Tr) must render directly inside <tbody>: {html}"
        );
    }

    #[test]
    fn flip_item_outside_provider_places_reduced_motion_style_validly_for_semantic_tags() {
        fn render_tag(tag: ElementTag) -> String {
            #[derive(Clone, Copy, PartialEq, Props)]
            struct TagProps {
                tag: ElementTag,
            }
            fn app(props: TagProps) -> Element {
                rsx! {
                    FlipItem {
                        epoch: 0,
                        as_tag: props.tag,
                        "content"
                    }
                }
            }
            let mut dom = TestDom::new_with_props(app, TagProps { tag });
            dom.rebuild_in_place();
            dioxus_ssr::render(dom.vdom())
        }

        let td_html = render_tag(ElementTag::Td);
        assert!(
            td_html.starts_with("<td") && td_html.contains("<style") && td_html.ends_with("</td>"),
            "FlipItem(Td) outside DndProvider must place <style> inside <td>: {td_html}"
        );

        let li_html = render_tag(ElementTag::Li);
        assert!(
            li_html.starts_with("<li") && li_html.contains("<style") && li_html.ends_with("</li>"),
            "FlipItem(Li) outside DndProvider must place <style> inside <li>: {li_html}"
        );

        let tr_html = render_tag(ElementTag::Tr);
        assert!(
            tr_html.starts_with("<tr")
                && tr_html.contains("<td")
                && tr_html.contains("<style")
                && tr_html.ends_with("</tr>"),
            "FlipItem(Tr) outside DndProvider must wrap <style> inside a hidden <td>: {tr_html}"
        );

        let tbody_html = render_tag(ElementTag::Tbody);
        let tbody_end = tbody_html.find("</tbody>").expect("</tbody> present");
        let style_pos = tbody_html.find("<style").expect("<style> present");
        assert!(
            tbody_html.starts_with("<tbody")
                && style_pos > tbody_end
                && tbody_html[tbody_end..style_pos].contains("<tfoot")
                && tbody_html[tbody_end..style_pos].contains("<td"),
            "FlipItem(Tbody) outside DndProvider must wrap <style> in <tfoot><tr><td>: {tbody_html}"
        );

        let div_html = render_tag(ElementTag::Div);
        let div_start = div_html.find("<div").expect("<div> present");
        let div_style = div_html.find("<style").expect("<style> present");
        assert!(
            div_style < div_start && div_html.ends_with("</div>"),
            "FlipItem(Div) outside DndProvider must mount <style> before <div>: {div_html}"
        );
    }

    #[test]
    fn fallback_mid_flight_invert_redirect_preserves_active_offset() {
        // Initial rect at y=0; first bump moves layout to y=100 -> Invert(0, -100), prev = y=100.
        let r0 = Rect::new(0.0, 0.0, 100.0, 40.0);
        let r1 = Rect::new(0.0, 100.0, 100.0, 40.0);
        let d1 = compute_flip_delta(Some(r0), r1, r1).expect("first bump delta");
        assert_eq!(d1, Point::new(0.0, -100.0));

        // Second bump while Invert(0, -100) is still active moves layout further to y=200.
        // Measured client rect carries the active invert transform: raw = layout + d1 = y=100.
        let r2_layout = Rect::new(0.0, 200.0, 100.0, 40.0);
        let r2_raw = r2_layout.translate(d1);
        let recovered = r2_raw.translate(Point::new(-d1.x, -d1.y));
        assert_eq!(recovered, r2_layout);
        assert_eq!(
            compute_flip_delta(Some(r1), r2_raw, recovered),
            Some(Point::new(0.0, -200.0))
        );

        // Rapid round-trip back to y=0 while Invert(0, -100) is still active: visual is already at y=0.
        let back_raw = r0.translate(d1);
        let back_recovered = back_raw.translate(Point::new(-d1.x, -d1.y));
        assert_eq!(back_recovered, r0);
        assert_eq!(compute_flip_delta(Some(r1), back_raw, back_recovered), None);
    }
}
