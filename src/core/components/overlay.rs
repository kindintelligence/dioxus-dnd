use std::borrow::Cow;
use std::rc::Rc;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::access::TryAccess;
use crate::core::hooks::{try_use_zone_registry, use_dnd, SettleCapability, SettleFlag};
use crate::core::modifiers::{apply_modifiers, DragModifier, ModifierCtx};
use crate::core::monitor::DragSnapshot;
use crate::core::registry::ZoneRegistry;
use crate::core::state::DndContext;
use crate::core::types::{
    DndPayload, DragGeneration, DragMode, Easing, ElementTag, Point, Rect, ScaleFactor,
    SettleGeneration, Size,
};
use crate::core::world::{
    JoinedWindow, OverlayPhase, OverlayScaling, WindowGeometry, WorldMembership,
};

use super::{
    current_settle_token, duration_ms, merge_style_invariant_last, peek_settle_token,
    retarget_settle_node,
};

/// Z-index used by floating drag overlays (above capture shields).
pub(crate) const OVERLAY_Z_INDEX: u32 = 9999;

const BASE_OVERLAY_PROPS: &[&str] = &[
    "position",
    "left",
    "top",
    "pointer-events",
    "z-index",
    "will-change",
];
const SIZED_OVERLAY_PROPS: &[&str] = &[
    "position",
    "left",
    "top",
    "pointer-events",
    "z-index",
    "will-change",
    "width",
    "height",
    "box-sizing",
];
const SETTLING_OVERLAY_PROPS: &[&str] = &[
    "position",
    "left",
    "top",
    "pointer-events",
    "z-index",
    "will-change",
    "transform",
    "transition",
];
const SIZED_SETTLING_OVERLAY_PROPS: &[&str] = &[
    "position",
    "left",
    "top",
    "pointer-events",
    "z-index",
    "will-change",
    "width",
    "height",
    "box-sizing",
    "transform",
    "transition",
];

/// Shared inline positioning style for all crate overlays (`pos` is viewport top-left).
pub(crate) fn overlay_style(pos: Point) -> String {
    format!(
        "position: fixed; left: {}px; top: {}px; pointer-events: none; z-index: {OVERLAY_Z_INDEX}; will-change: transform;",
        pos.x, pos.y
    )
}

/// Configuration for drop-settle glide animations on [`DragOverlay`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct SettleConfig {
    /// Settle transition duration (defaults to `200ms`). A zero duration settles immediately.
    pub duration: Duration,
    /// CSS easing function for the settle glide (defaults to [`Easing::Ease`]).
    pub easing: Easing,
    /// Fired when drop-settle completes (including degenerate no-glide cases).
    /// Never fires on cancelled drags or if the overlay unmounts mid-glide.
    pub on_settled: Option<EventHandler<()>>,
}

impl Default for SettleConfig {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(200),
            easing: Easing::Ease,
            on_settled: None,
        }
    }
}

impl SettleConfig {
    #[must_use]
    pub const fn new(duration: Duration) -> Self {
        Self {
            duration,
            easing: Easing::Ease,
            on_settled: None,
        }
    }

    #[must_use]
    pub const fn with_duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    #[must_use]
    pub fn with_easing(mut self, easing: impl Into<Easing>) -> Self {
        self.easing = easing.into();
        self
    }

    #[must_use]
    pub const fn with_on_settled(mut self, on_settled: EventHandler<()>) -> Self {
        self.on_settled = Some(on_settled);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SettlePhase {
    Idle,
    Measuring(SettleGeneration),
    Measured {
        generation: SettleGeneration,
        from: Rect,
        glide: Option<Point>,
    },
}

impl SettlePhase {
    fn glide_for(self, generation: Option<SettleGeneration>) -> Option<(SettleGeneration, Point)> {
        match (self, generation) {
            (
                Self::Measured {
                    generation: phase_gen,
                    glide: Some(delta),
                    ..
                },
                Some(target_gen),
            ) if phase_gen == target_gen => Some((phase_gen, delta)),
            _ => None,
        }
    }
}

fn overlay_generation_key(generation: Option<SettleGeneration>) -> Cow<'static, str> {
    generation.map_or(Cow::Borrowed("drag"), |generation| {
        Cow::Owned(format!("settle-{generation}"))
    })
}

fn cleanup_generation(
    owned: Option<SettleGeneration>,
    live: Option<SettleGeneration>,
) -> Option<SettleGeneration> {
    live.or(owned)
}

fn finish_settle_token<T: Clone + 'static>(
    dnd: &mut DndContext<T>,
    membership: Option<JoinedWindow<T>>,
    generation: SettleGeneration,
) -> bool {
    match membership {
        Some(joined) => joined
            .world
            .finish_settle_generation(joined.key, generation),
        None => dnd.finish_settle_generation(generation),
    }
}

fn finish_owned_settle<T: Clone + 'static>(
    dnd: &mut DndContext<T>,
    membership: Option<JoinedWindow<T>>,
    owned: Option<SettleGeneration>,
) {
    if let Some(generation) = cleanup_generation(owned, peek_settle_token(dnd, membership)) {
        let _ = finish_settle_token(dnd, membership, generation);
    }
}

pub(crate) fn is_transform_transition(evt: &TransitionEvent) -> bool {
    if let Some(property) = crate::core::platform::transition_property_name(evt) {
        return property == "transform";
    }
    // Non-web / headless fallback: Dioxus 0.8.0-alpha.1 lacks `HasTransitionData`
    // on `TransitionData`, and `Debug` delegates to `inner.property_name()`.
    let debug = format!("{:?}", evt.data());
    debug.starts_with(r#"TransitionData { property_name: "transform","#)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum WindowLocality {
    Origin { container_rect: Option<Rect> },
    Foreign,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SourceSizing {
    Unscaled,
    MatchSource(ScaleFactor),
}

#[derive(Clone)]
struct SettlingNode {
    generation: SettleGeneration,
    node: Rc<MountedData>,
}

#[derive(Clone, Copy)]
struct CachedForDrag<V> {
    generation: Option<DragGeneration>,
    value: V,
}

fn clear_cached<T: Clone + 'static>(
    last_snapshot: &mut CopyValue<Option<CachedForDrag<DragSnapshot<T>>>>,
    last_drag_anchor: &mut CopyValue<Option<CachedForDrag<Point>>>,
) {
    if last_snapshot.try_read().is_ok_and(|s| s.is_some()) {
        last_snapshot.set(None);
    }
    if last_drag_anchor.try_read().is_ok_and(|a| a.is_some()) {
        last_drag_anchor.set(None);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct OverlayModifierInputs {
    source_rect: Option<Rect>,
    locality: WindowLocality,
    window_size: Option<(Size, ScaleFactor)>,
    platform_viewport: Option<Size>,
    sizing: SourceSizing,
}

fn build_overlay_modifier_ctx(inputs: OverlayModifierInputs) -> ModifierCtx {
    let mut ctx = ModifierCtx::new();
    let is_origin_window = matches!(inputs.locality, WindowLocality::Origin { .. });
    if let Some(rect) = inputs.source_rect {
        let scale = match inputs.sizing {
            SourceSizing::MatchSource(factor) => factor.get(),
            SourceSizing::Unscaled => 1.0,
        };
        let element = if is_origin_window {
            Rect::new(rect.x, rect.y, rect.width * scale, rect.height * scale)
        } else {
            Rect::new(0.0, 0.0, rect.width * scale, rect.height * scale)
        };
        ctx = ctx.with_element(element);
        if is_origin_window {
            ctx = ctx.with_origin(rect.origin());
        }
    }
    if let WindowLocality::Origin {
        container_rect: Some(container),
    } = inputs.locality
    {
        ctx = ctx.with_container(container);
    }
    let viewport = inputs
        .window_size
        .map(|(raw, scale)| Size::new(raw.width / scale.get(), raw.height / scale.get()))
        .or(inputs.platform_viewport);
    if let Some(vp) = viewport {
        ctx = ctx.with_viewport(vp);
    }
    ctx
}

struct ModifierResolveArgs<'a, T: Clone + 'static> {
    dnd: &'a DndContext<T>,
    registry: Option<ZoneRegistry<T>>,
    membership: Option<JoinedWindow<T>>,
    window_geometry_ctx: Option<WindowGeometry>,
    modifiers: &'a [DragModifier],
    cached_source_rect: Option<Rect>,
    sizing: SourceSizing,
    settling: bool,
}

fn resolve_overlay_modifier_ctx<T: Clone + 'static>(
    args: ModifierResolveArgs<'_, T>,
) -> ModifierCtx {
    let ModifierResolveArgs {
        dnd,
        registry,
        membership,
        window_geometry_ctx,
        modifiers,
        cached_source_rect,
        sizing,
        settling,
    } = args;
    let needs_container = modifiers
        .iter()
        .any(|m| matches!(m, DragModifier::KeepInside | DragModifier::Custom(_)));
    let needs_viewport = modifiers
        .iter()
        .any(|m| matches!(m, DragModifier::KeepInsideWindow | DragModifier::Custom(_)));
    let needs_source_rect = modifiers
        .iter()
        .any(|m| !matches!(m, DragModifier::Snap { .. }));
    let is_origin_window = membership.is_none_or(|j| {
        j.world
            .origin_window_peek()
            .is_none_or(|orig| orig == j.key)
    });
    let locality = if is_origin_window {
        let container_rect = if needs_container {
            let source_zone = match membership {
                Some(j) if j.world.origin_window_peek().is_some() => j
                    .world
                    .source_location()
                    .filter(|loc| loc.window == j.key)
                    .map(|loc| loc.zone)
                    .or_else(|| settling.then(|| dnd.source()).flatten()),
                _ => dnd.source(),
            };
            source_zone.and_then(|z| registry.and_then(|r| r.cached_rect(z)))
        } else {
            None
        };
        WindowLocality::Origin { container_rect }
    } else {
        WindowLocality::Foreign
    };
    let (window_size, platform_viewport) = if needs_viewport {
        let active_geometry = membership.map(|j| j.geometry).or(window_geometry_ctx);
        let window_size = active_geometry.and_then(|g| g.size().map(|size| (size, g.scale())));
        let platform_viewport = if window_size.is_none() {
            crate::core::platform::viewport_size()
        } else {
            None
        };
        (window_size, platform_viewport)
    } else {
        (None, None)
    };
    let source_rect = if needs_source_rect {
        cached_source_rect.or_else(|| dnd.source_rect())
    } else {
        None
    };
    build_overlay_modifier_ctx(OverlayModifierInputs {
        source_rect,
        locality,
        window_size,
        platform_viewport,
        sizing,
    })
}

/// Renders a floating ghost pinned to the pointer while a pointer drag is in
/// flight (skips rendering during `DragMode::Keyboard`).
///
/// Provide ghost content via `render`, `render_snapshot`, or `children` (with
/// precedence `render_snapshot` -> `render` -> `children`).
///
/// Forwarded attributes apply to the wrapper div; forwarded `style` is
/// preserved, with positioning and settle properties (`position`, `left`,
/// `top`, `pointer-events`, `z-index`, and during settle
/// `transform`/`transition`) taking precedence.
///
/// Pass `settle: SettleConfig::default()` (or a custom [`SettleConfig`]) to
/// glide the ghost into the receiving zone on drop instead of vanishing
/// (`dragging()` is false while `payload()` remains readable and the wrapper
/// emits `data-settling="true"`, honoring `prefers-reduced-motion` via
/// `data-dnd-motion`). Cancelled drags and keyboard drops never settle.
#[component]
pub fn DragOverlay<T: DndPayload>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<T>,
    /// Optional drop-settle glide configuration. Disabled (`None`) by default.
    #[props(default, into)]
    settle: Option<SettleConfig>,
    /// Size the ghost to the grabbed element's measured rect. Stays hidden
    /// until `source_rect` is available (custom sources must call
    /// `set_source_rect`). Off by default.
    #[props(default)]
    match_source: bool,
    /// Render callback receiving the active (or settling) payload.
    #[props(default)]
    render: Option<Callback<T, Element>>,
    /// Render callback receiving the active drag's [`DragSnapshot`] (cached
    /// across drop-settle so the ghost stays rendered until settle completes).
    #[props(default)]
    render_snapshot: Option<Callback<DragSnapshot<T>, Element>>,
    /// Position modifiers applied in chain order to the overlay's top-left anchor.
    #[props(default)]
    modifiers: Vec<DragModifier>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    #[props(default)] children: Element,
) -> Element {
    let _ = phantom;
    let mut dnd = use_dnd::<T>();
    let registry = try_use_zone_registry::<T>();
    let membership = try_use_context::<WorldMembership<T>>().and_then(|m| m.0);
    let window_geometry_ctx = try_use_context::<WindowGeometry>();
    let mut last_snapshot = use_hook(|| CopyValue::new(None::<CachedForDrag<DragSnapshot<T>>>));
    let mut last_drag_anchor = use_hook(|| CopyValue::new(None::<CachedForDrag<Point>>));
    let settle_enabled = settle.is_some();
    let settle_duration = settle
        .as_ref()
        .map_or(Duration::ZERO, |config| config.duration);
    let on_settled = settle.as_ref().and_then(|config| config.on_settled);

    // `use_drop` captures its initial closure; keep this scope's generation in
    // a `CopyValue` so an old scope never finishes a successor's settle token.
    // Gate `current_settle_token` on `settle.as_ref()` so settle-disabled
    // overlays never subscribe to settle claims.
    let mut owned_settle_generation = use_hook(|| CopyValue::new(None::<SettleGeneration>));
    let active_settle = settle
        .as_ref()
        .and_then(|config| current_settle_token(&dnd, membership).map(|gen| (config, gen)));
    if settle_enabled {
        owned_settle_generation.set(active_settle.map(|(_, generation)| generation));
    }
    let mut latest_duration = use_hook(|| CopyValue::new(settle_duration));
    latest_duration.set(settle_duration);
    let settle_capability = use_hook(SettleCapability::next);

    let flag = try_use_context::<SettleFlag<T>>();
    // Arm synchronously before effects run so immediate drags after mount see it.
    use_hook(move || {
        if settle_enabled {
            if let Some(flag) = flag {
                flag.arm(settle_capability);
            }
        }
    });
    use_effect(use_reactive!(|settle_enabled| {
        if settle_enabled {
            if let Some(f) = flag {
                f.arm(settle_capability);
            }
        } else if flag.is_some_and(|flag| flag.release(settle_capability)) && dnd.alive() {
            let owned = owned_settle_generation
                .try_read()
                .while_alive()
                .and_then(|g| *g);
            finish_owned_settle(&mut dnd, membership, owned);
            owned_settle_generation.set(None);
        }
    }));
    use_drop(move || {
        // A replacement overlay mounts and supersedes this capability before the
        // old scope drops; only the still-armed scope may clear a pending settle.
        let still_armed = flag.is_some_and(|flag| flag.release(settle_capability));
        // Unmounting mid-glide loses `transitionend`; `alive()` guards against
        // shared state dying first during multi-window shutdown.
        if still_armed && dnd.alive() {
            let owned = owned_settle_generation
                .try_read()
                .while_alive()
                .and_then(|g| *g);
            finish_owned_settle(&mut dnd, membership, owned);
        }
    });

    // Tagged with settle generation so a successor never measures a detached predecessor.
    let mut node = use_signal(|| None::<SettlingNode>);
    let mut settle_phase = use_signal(|| SettlePhase::Idle);
    // Anchored unconditionally; rules only match elements with `data-dnd-motion`.
    let reduced_motion_css = crate::a11y::use_reduced_motion_css();

    // `use_callback` keeps the handle `Copy` while refreshing `on_settled` across renders.
    let settled = use_callback(move |generation: SettleGeneration| {
        let mut dnd = dnd;
        if finish_settle_token(&mut dnd, membership, generation) {
            if let Some(h) = &on_settled {
                h.call(());
            }
        }
    });

    use_effect(use_reactive!(|settle_enabled| {
        // Gate `dnd.settling()` on `settle_enabled` AND `current_settle_token`
        // so non-presenting sibling windows never subscribe to `retarget_settle`.
        let active = settle_enabled
            .then(|| current_settle_token(&dnd, membership))
            .flatten()
            .and_then(|generation| dnd.settling().map(|to| (to, generation)));
        let Some((to, generation)) = active else {
            if *settle_phase.peek() != SettlePhase::Idle {
                settle_phase.set(SettlePhase::Idle);
            }
            if node.peek().is_some() {
                node.set(None);
            }
            return;
        };
        // Keyboard drags render no ghost, so finish before checking any stale `node`.
        if dnd.mode() == DragMode::Keyboard {
            settled(generation);
            return;
        }
        if latest_duration.read().is_zero() {
            settled(generation);
            return;
        }
        let current_phase = *settle_phase.peek();
        match current_phase {
            SettlePhase::Measured {
                generation: phase_gen,
                from,
                glide,
            } if phase_gen == generation => {
                let d = to.center() - from.center();
                // Sub-pixel or non-finite deltas fire no `transitionend` unless a glide
                // is already in flight (retargeting a running transition still fires it).
                if !d.is_finite() || (d.x.abs() < 1.0 && d.y.abs() < 1.0 && glide.is_none()) {
                    settled(generation);
                } else {
                    settle_phase.set(SettlePhase::Measured {
                        generation,
                        from,
                        glide: Some(d),
                    });
                }
                return;
            }
            SettlePhase::Measuring(phase_gen) if phase_gen == generation => {
                // Pending measure will read the latest `settling()` rect on completion.
                return;
            }
            _ => {}
        }
        // Subscribe via `.read()` so the keyed remount's `onmounted` wakes this effect.
        let mounted_node = node.read().clone();
        let Some(SettlingNode {
            generation: node_generation,
            node: m,
        }) = mounted_node
        else {
            return;
        };
        if node_generation != generation {
            return;
        }
        settle_phase.set(SettlePhase::Measuring(generation));
        spawn(async move {
            let r = m.get_client_rect().await;
            if peek_settle_token(&dnd, membership) != Some(generation) {
                return;
            }
            if latest_duration
                .try_read()
                .while_alive()
                .is_some_and(|d| d.is_zero())
            {
                settled(generation);
                return;
            }
            let Ok(r) = r else {
                settled(generation);
                return;
            };
            let from = Rect::from(r);
            // Re-read the settle target in case a retarget arrived during measurement.
            let Some(to) = dnd.settling_rect_peek() else {
                settled(generation);
                return;
            };
            let d = to.center() - from.center();
            if !d.is_finite() || (d.x.abs() < 1.0 && d.y.abs() < 1.0) {
                if let Some(mut phase) = settle_phase.try_write().while_alive() {
                    *phase = SettlePhase::Measured {
                        generation,
                        from,
                        glide: None,
                    };
                }
                settled(generation);
            } else if let Some(mut phase) = settle_phase.try_write().while_alive() {
                *phase = SettlePhase::Measured {
                    generation,
                    from,
                    glide: Some(d),
                };
            }
        });
    }));

    let settle_generation = active_settle.map(|(_, generation)| generation);
    let settling = active_settle.is_some();
    let dragging = dnd.dragging();
    if !dragging && !settling {
        clear_cached(&mut last_snapshot, &mut last_drag_anchor);
        return rsx! {};
    }
    let overlay_phase = if settling {
        OverlayPhase::Settling
    } else {
        OverlayPhase::Dragging
    };
    // Gate on coarse presenter ownership BEFORE reading `dnd.mode()`, `dnd.source_rect()`,
    // `dnd.pointer()`, `dnd.grab()`, or `j.present_overlay(...)` so non-presenting sibling
    // windows never subscribe to per-move pointer updates.
    if let Some(j) = membership {
        if !j.is_presenting_overlay(overlay_phase) {
            if dragging
                && last_drag_anchor
                    .try_read()
                    .while_alive()
                    .is_some_and(|a| a.is_some())
            {
                last_drag_anchor.set(None);
            }
            return rsx! {};
        }
    }
    if dnd.mode() == DragMode::Keyboard {
        clear_cached(&mut last_snapshot, &mut last_drag_anchor);
        return rsx! {};
    }
    // Wait for `source_rect` to avoid a content-sized pop-in frame.
    let source_rect = match_source.then(|| dnd.source_rect()).flatten();
    if match_source && dragging && source_rect.is_none() {
        return rsx! {};
    }
    let (mut anchor, scale_factor) = match membership {
        Some(j) => {
            let scaling = if match_source {
                OverlayScaling::MatchSource
            } else {
                OverlayScaling::Unscaled
            };
            match j.present_overlay(dnd.pointer(), dnd.grab(), overlay_phase, scaling) {
                Some(placed) => (placed.top_left, placed.scale),
                None => {
                    if dragging
                        && last_drag_anchor
                            .try_read()
                            .while_alive()
                            .is_some_and(|a| a.is_some())
                    {
                        last_drag_anchor.set(None);
                    }
                    return rsx! {};
                }
            }
        }
        None => (dnd.pointer() - dnd.grab(), ScaleFactor::ONE),
    };
    let sizing = if match_source {
        SourceSizing::MatchSource(scale_factor)
    } else {
        SourceSizing::Unscaled
    };
    let drag_gen = dnd.active_or_settle_drag_generation_peek();
    if !modifiers.is_empty() {
        if settling {
            if let Some(frozen) = last_drag_anchor
                .try_read()
                .while_alive()
                .and_then(|cached| *cached)
                .filter(|cached| cached.generation == drag_gen)
                .map(|cached| cached.value)
            {
                anchor = frozen;
            } else {
                let modifier_ctx = resolve_overlay_modifier_ctx(ModifierResolveArgs {
                    dnd: &dnd,
                    registry,
                    membership,
                    window_geometry_ctx,
                    modifiers: &modifiers,
                    cached_source_rect: source_rect,
                    sizing,
                    settling,
                });
                let modified = apply_modifiers(&modifiers, anchor, &modifier_ctx);
                if modified.is_finite() {
                    anchor = modified;
                }
            }
        } else {
            let modifier_ctx = resolve_overlay_modifier_ctx(ModifierResolveArgs {
                dnd: &dnd,
                registry,
                membership,
                window_geometry_ctx,
                modifiers: &modifiers,
                cached_source_rect: source_rect,
                sizing,
                settling,
            });
            let modified = apply_modifiers(&modifiers, anchor, &modifier_ctx);
            if modified.is_finite() {
                anchor = modified;
            }
            if settle_enabled {
                last_drag_anchor.set(Some(CachedForDrag {
                    generation: drag_gen,
                    value: anchor,
                }));
            }
        }
    } else if last_drag_anchor
        .try_read()
        .while_alive()
        .is_some_and(|a| a.is_some())
    {
        last_drag_anchor.set(None);
    }
    let snapshot_for_render = if render_snapshot.is_some() {
        if dragging {
            let live = dnd.snapshot();
            // Managed drags capture `runtime.settle_snapshot` once in `take_settling`;
            // only cache per-frame here for untracked `from_parts` mutations.
            if settle_enabled && drag_gen.is_none() {
                last_snapshot.set(live.clone().map(|snap| CachedForDrag {
                    generation: drag_gen,
                    value: snap,
                }));
            }
            live
        } else {
            dnd.settle_snapshot().or_else(|| {
                let current_payload = dnd.payload();
                last_snapshot
                    .try_read()
                    .ok()
                    .and_then(|cached| cached.clone())
                    .filter(|cached| {
                        cached.generation == drag_gen
                            && current_payload.as_ref() == Some(&cached.value.payload)
                    })
                    .map(|cached| cached.value)
            })
        }
    } else {
        if last_snapshot.try_read().is_ok_and(|s| s.is_some()) {
            last_snapshot.set(None);
        }
        None
    };
    let content = if let (Some(cb), Some(snap)) = (render_snapshot, snapshot_for_render) {
        cb.call(snap)
    } else if let Some(cb) = render {
        if let Some(payload) = dnd.payload() {
            cb.call(payload)
        } else {
            children
        }
    } else {
        children
    };

    let mut functional = String::with_capacity(if settling { 192 } else { 128 });
    let _ = std::fmt::Write::write_fmt(
        &mut functional,
        format_args!(
            "position: fixed; left: {}px; top: {}px; pointer-events: none; z-index: {OVERLAY_Z_INDEX}; will-change: transform;",
            anchor.x, anchor.y
        ),
    );
    if let Some(r) = source_rect {
        let scale = scale_factor.get();
        let _ = std::fmt::Write::write_fmt(
            &mut functional,
            format_args!(
                " width: {}px; height: {}px; box-sizing: border-box;",
                r.width * scale,
                r.height * scale
            ),
        );
    }
    let played_glide =
        active_settle.and_then(|(_, generation)| settle_phase().glide_for(Some(generation)));
    if let Some((config, _)) = active_settle {
        let ms = duration_ms(config.duration);
        let easing = &config.easing;
        match played_glide {
            Some((_, delta)) => {
                let _ = std::fmt::Write::write_fmt(
                    &mut functional,
                    format_args!(
                        " transform: translate({}px, {}px); transition: transform {ms}ms {easing};",
                        delta.x, delta.y
                    ),
                );
            }
            None => {
                let _ = std::fmt::Write::write_fmt(
                    &mut functional,
                    format_args!(" transform: none; transition: transform {ms}ms {easing};"),
                );
            }
        }
    }
    let overlay_key = overlay_generation_key(settle_generation);
    let mut attributes = attributes;
    super::protect_attributes(
        &mut attributes,
        &[
            "data-dnd-motion",
            "data-settling",
            "onmounted",
            "ontransitionend",
        ],
    );
    let invariant_properties = match (match_source, settling) {
        (false, false) => BASE_OVERLAY_PROPS,
        (true, false) => SIZED_OVERLAY_PROPS,
        (false, true) => SETTLING_OVERLAY_PROPS,
        (true, true) => SIZED_SETTLING_OVERLAY_PROPS,
    };
    let style = merge_style_invariant_last(&mut attributes, &functional, invariant_properties);
    rsx! {
        // Single-item keyed `for` forces DOM-node replacement on generation change
        // (a `key` on a static child can be reused in place).
        for (node_key, style, attributes, content) in [(overlay_key, style, attributes, content)] {
            div {
                key: "{node_key}",
                style,
                "data-dnd-motion": if settle_enabled { "true" },
                "data-settling": if settling { "true" },
                onmounted: move |evt: Event<MountedData>| {
                    // Guard against a retired keyed node's `onmounted` arriving after its successor.
                    if let Some(generation) = settle_generation {
                        if peek_settle_token(&dnd, membership) == Some(generation) {
                            node.set(Some(SettlingNode {
                                generation,
                                node: evt.data(),
                            }));
                        }
                    }
                },
                ontransitionend: move |evt: TransitionEvent| {
                    if !is_transform_transition(&evt) {
                        return;
                    }
                    // Keyed remount isolates queued old events; live token check covers the inverse order.
                    if let Some((generation, _)) = played_glide {
                        if peek_settle_token(&dnd, membership) == Some(generation) {
                            settled(generation);
                        }
                    }
                },
                ..attributes,
                {content}
            }
        }
        {reduced_motion_css}
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::test::harness::TestDom;

    #[derive(Clone, Props)]
    struct DynamicSettleProps {
        enabled: Rc<Cell<bool>>,
        captured: Rc<Cell<Option<SettleFlag<u8>>>>,
    }

    impl PartialEq for DynamicSettleProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.enabled, &other.enabled) && Rc::ptr_eq(&self.captured, &other.captured)
        }
    }

    #[allow(non_snake_case)]
    fn SettleFlagProbe(props: DynamicSettleProps) -> Element {
        let mut dnd = use_dnd::<u8>();
        props.captured.set(try_use_context::<SettleFlag<u8>>());
        use_hook(move || {
            dnd.start(
                1,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                crate::core::DropEffect::Move,
                DragMode::default(),
            );
        });
        rsx! {}
    }

    fn dynamic_settle_app(props: DynamicSettleProps) -> Element {
        let settle = props.enabled.get().then(SettleConfig::default);
        rsx! {
            crate::core::DndProvider::<u8> {
                SettleFlagProbe { enabled: props.enabled, captured: props.captured }
                DragOverlay::<u8> { settle, "ghost" }
            }
        }
    }

    fn flush_effects(dom: &mut TestDom) {
        for _ in 0..3 {
            dom.process_events();
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
        }
    }

    #[test]
    fn settle_prop_arms_releases_and_renders_motion_css_dynamically() {
        let enabled = Rc::new(Cell::new(false));
        let captured = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            dynamic_settle_app,
            DynamicSettleProps {
                enabled: enabled.clone(),
                captured: captured.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_effects(&mut dom);
        assert!(!dom.in_runtime(|| captured.get().unwrap().is_armed()));
        let html = dioxus_ssr::render(dom.vdom());
        assert!(html.contains("prefers-reduced-motion"));
        assert!(!html.contains(r#"data-dnd-motion="true""#));

        enabled.set(true);
        dom.mark_dirty(ScopeId::APP);
        flush_effects(&mut dom);
        assert!(dom.in_runtime(|| captured.get().unwrap().is_armed()));
        let html = dioxus_ssr::render(dom.vdom());
        assert!(html.contains("prefers-reduced-motion"));
        assert!(html.contains(r#"data-dnd-motion="true""#), "{html}");

        enabled.set(false);
        dom.mark_dirty(ScopeId::APP);
        flush_effects(&mut dom);
        assert!(!dom.in_runtime(|| captured.get().unwrap().is_armed()));
        let html = dioxus_ssr::render(dom.vdom());
        assert!(html.contains("prefers-reduced-motion"));
        assert!(!html.contains(r#"data-dnd-motion="true""#));
    }

    #[test]
    fn stale_glide_is_not_relabelled_as_its_successor() {
        let g7 = SettleGeneration::from_raw(7);
        let g8 = SettleGeneration::from_raw(8);
        let stale = SettlePhase::Measured {
            generation: g7,
            from: Rect::default(),
            glide: Some(Point::new(10.0, 20.0)),
        };
        assert_eq!(
            stale.glide_for(Some(g7)),
            Some((g7, Point::new(10.0, 20.0)))
        );
        assert_eq!(stale.glide_for(Some(g8)), None);
        assert_ne!(
            overlay_generation_key(Some(g7)),
            overlay_generation_key(Some(g8))
        );
        assert_eq!(cleanup_generation(None, Some(g8)), Some(g8));
        assert_eq!(cleanup_generation(Some(g7), Some(g8)), Some(g8));
        assert_eq!(cleanup_generation(Some(g7), None), Some(g7));
    }

    #[derive(Clone, Props)]
    struct ZeroDurationSettleProps {
        settled_count: Rc<Cell<usize>>,
        dnd_slot: Rc<Cell<Option<crate::core::DndContext<u8>>>>,
    }

    impl PartialEq for ZeroDurationSettleProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.settled_count, &other.settled_count)
                && Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[allow(non_snake_case)]
    fn ZeroDurationSettleScene(props: ZeroDurationSettleProps) -> Element {
        let mut dnd = use_dnd::<u8>();
        props.dnd_slot.set(Some(dnd));
        use_hook(move || {
            dnd.start(
                1,
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                crate::core::DropEffect::Move,
                DragMode::default(),
            );
            let _ = dnd.take_settling(Rect::new(100.0, 100.0, 40.0, 40.0));
        });
        let settled_count = props.settled_count.clone();
        let config =
            SettleConfig::new(Duration::ZERO).with_on_settled(EventHandler::new(move |_| {
                settled_count.set(settled_count.get() + 1);
            }));
        rsx! {
            DragOverlay::<u8> {
                settle: config,
                "ghost"
            }
        }
    }

    fn zero_duration_settle_app(props: ZeroDurationSettleProps) -> Element {
        rsx! {
            crate::core::DndProvider::<u8> {
                ZeroDurationSettleScene {
                    settled_count: props.settled_count,
                    dnd_slot: props.dnd_slot,
                }
            }
        }
    }

    #[test]
    fn zero_duration_settles_immediately() {
        let settled_count = Rc::new(Cell::new(0));
        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            zero_duration_settle_app,
            ZeroDurationSettleProps {
                settled_count: settled_count.clone(),
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_effects(&mut dom);
        assert_eq!(settled_count.get(), 1);
        let dnd = dnd_slot.get().unwrap();
        assert!(dom.in_runtime(|| dnd.settling().is_none()));
    }

    struct StubTransition(&'static str);

    impl dioxus::html::HasTransitionData for StubTransition {
        fn property_name(&self) -> String {
            self.0.to_string()
        }
        fn pseudo_element(&self) -> String {
            String::new()
        }
        fn elapsed_time(&self) -> f32 {
            0.2
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    #[test]
    fn is_transform_transition_filters_non_transform_properties() {
        let opacity = Event::new(
            Rc::new(dioxus::html::TransitionData::new(StubTransition("opacity"))),
            true,
        );
        let transform_origin = Event::new(
            Rc::new(dioxus::html::TransitionData::new(StubTransition(
                "transform-origin",
            ))),
            true,
        );
        let transform = Event::new(
            Rc::new(dioxus::html::TransitionData::new(StubTransition(
                "transform",
            ))),
            true,
        );
        assert!(!is_transform_transition(&opacity));
        assert!(!is_transform_transition(&transform_origin));
        assert!(is_transform_transition(&transform));
    }

    #[derive(Clone, Props)]
    struct DndCaptureProps {
        dnd_slot: Rc<Cell<Option<DndContext<u32>>>>,
    }

    impl PartialEq for DndCaptureProps {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.dnd_slot, &other.dnd_slot)
        }
    }

    #[component]
    fn CaptureDndU32(dnd_slot: Rc<Cell<Option<DndContext<u32>>>>) -> Element {
        dnd_slot.set(Some(use_dnd::<u32>()));
        rsx! {}
    }

    #[test]
    fn overlay_render_prop_and_data_settling_work_across_drag_and_settle() {
        fn app(props: DndCaptureProps) -> Element {
            rsx! {
                crate::core::DndProvider::<u32> {
                    CaptureDndU32 { dnd_slot: props.dnd_slot }
                    DragOverlay::<u32> {
                        settle: SettleConfig::default(),
                        render: move |payload| rsx! { span { "payload-{payload}" } },
                    }
                }
            }
        }

        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            DndCaptureProps {
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        let html = dioxus_ssr::render(dom.vdom());
        assert!(!html.contains("payload-"), "{html}");
        assert!(!html.contains("data-settling"), "{html}");

        let mut dnd = dnd_slot.get().unwrap();
        dom.in_runtime(|| {
            dnd.start(
                42,
                None,
                Point::new(30.0, 40.0),
                Point::default(),
                crate::core::DropEffect::Move,
                DragMode::default(),
            );
        });
        flush_effects(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());
        assert!(html.contains("payload-42"), "{html}");
        assert!(
            !html.contains("data-settling"),
            "data-settling must be omitted while dragging: {html}"
        );

        dom.in_runtime(|| {
            let _ = dnd.take_settling(Rect::new(150.0, 160.0, 40.0, 40.0));
        });
        flush_effects(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            html.contains("payload-42"),
            "render prop must keep rendering during settle: {html}"
        );
        assert!(
            html.contains(r#"data-settling="true""#),
            "data-settling must be present while settling: {html}"
        );

        dom.in_runtime(|| dnd.finish_settle());
        flush_effects(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());
        assert!(!html.contains("payload-42"), "{html}");
        assert!(!html.contains("data-settling"), "{html}");
    }

    #[test]
    fn overlay_render_snapshot_preserves_snapshot_during_settle() {
        fn app(props: DndCaptureProps) -> Element {
            rsx! {
                crate::core::DndProvider::<u32> {
                    CaptureDndU32 { dnd_slot: props.dnd_slot }
                    DragOverlay::<u32> {
                        settle: SettleConfig::default(),
                        render_snapshot: move |snap: DragSnapshot<u32>| {
                            let source = snap.source.map_or(0, |z| z.as_u64());
                            rsx! { span { "snap-{snap.payload}-from-{source}" } }
                        },
                    }
                }
            }
        }

        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            DndCaptureProps {
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        let mut dnd = dnd_slot.get().unwrap();
        dom.in_runtime(|| {
            dnd.start(
                99,
                Some(crate::core::ZoneId::new(7)),
                Point::new(50.0, 60.0),
                Point::default(),
                crate::core::DropEffect::Move,
                DragMode::default(),
            );
        });
        flush_effects(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());
        assert!(html.contains("snap-99-from-7"), "{html}");
        assert!(!html.contains("data-settling"), "{html}");

        dom.in_runtime(|| {
            let _ = dnd.take_settling(Rect::new(200.0, 220.0, 50.0, 30.0));
        });
        flush_effects(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            html.contains("snap-99-from-7"),
            "render_snapshot must preserve last live snapshot during settle: {html}"
        );
        assert!(html.contains(r#"data-settling="true""#), "{html}");

        dom.in_runtime(|| dnd.finish_settle());
        flush_effects(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());
        assert!(!html.contains("snap-99-from-7"), "{html}");
    }

    #[test]
    fn overlay_modifiers_lock_horizontal_axis_to_source_rect_origin() {
        fn app(props: DndCaptureProps) -> Element {
            rsx! {
                crate::core::DndProvider::<u32> {
                    CaptureDndU32 { dnd_slot: props.dnd_slot }
                    DragOverlay::<u32> {
                        modifiers: vec![DragModifier::RestrictToAxis(crate::core::Axis::Horizontal)],
                        "ghost"
                    }
                }
            }
        }

        let dnd_slot = Rc::new(Cell::new(None));
        let mut dom = TestDom::new_with_props(
            app,
            DndCaptureProps {
                dnd_slot: dnd_slot.clone(),
            },
        );
        dom.rebuild_in_place();
        flush_effects(&mut dom);

        let mut dnd = dnd_slot.get().unwrap();
        dom.in_runtime(|| {
            dnd.start_with_id(
                crate::core::DragId::new(1),
                crate::core::DragStart::new(1, Point::new(220.0, 350.0))
                    .with_grab(Point::new(20.0, 10.0))
                    .with_source_rect(Some(Rect::new(40.0, 125.0, 80.0, 32.0))),
            );
        });
        flush_effects(&mut dom);
        let html = dioxus_ssr::render(dom.vdom());
        assert!(
            html.contains("left: 200px; top: 125px;"),
            "horizontal modifier must lock top to source_rect.y: {html}"
        );
    }

    #[test]
    fn settle_slot_as_tag_renders_semantic_element() {
        fn app() -> Element {
            rsx! {
                crate::core::DndProvider::<u32> {
                    table {
                        tbody {
                            SettleSlot::<u32> {
                                active: false,
                                as_tag: ElementTag::Tr,
                                class: "slot-row",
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
            html.contains("<tr ") && html.contains(r#"class="slot-row""#),
            "SettleSlot with ElementTag::Tr must render <tr>: {html}"
        );
        assert!(html.contains("<td>cell</td></tr>"), "{html}");
    }

    #[test]
    fn build_overlay_modifier_ctx_scales_viewport_and_element_and_isolates_foreign_windows() {
        // HiDPI origin window: physical 1600x1200 at 2x = 800x600 CSS px.
        let origin_ctx = build_overlay_modifier_ctx(OverlayModifierInputs {
            source_rect: Some(Rect::new(15.0, 25.0, 100.0, 50.0)),
            locality: WindowLocality::Origin {
                container_rect: Some(Rect::new(0.0, 0.0, 400.0, 300.0)),
            },
            window_size: Some((Size::new(1600.0, 1200.0), ScaleFactor::new(2.0))),
            platform_viewport: Some(Size::new(1920.0, 1080.0)),
            sizing: SourceSizing::MatchSource(ScaleFactor::ONE),
        });
        assert_eq!(origin_ctx.viewport, Some(Size::new(800.0, 600.0)));
        assert_eq!(origin_ctx.element, Some(Rect::new(15.0, 25.0, 100.0, 50.0)));
        assert_eq!(origin_ctx.origin, Some(Point::new(15.0, 25.0)));
        assert_eq!(
            origin_ctx.container,
            Some(Rect::new(0.0, 0.0, 400.0, 300.0))
        );

        // Foreign window at different DPI: scales element when match_source is true,
        // and strips origin + container so origin-local coordinates never bleed.
        let foreign_scaled = build_overlay_modifier_ctx(OverlayModifierInputs {
            source_rect: Some(Rect::new(15.0, 25.0, 100.0, 50.0)),
            locality: WindowLocality::Foreign,
            window_size: Some((Size::new(400.0, 400.0), ScaleFactor::ONE)),
            platform_viewport: None,
            sizing: SourceSizing::MatchSource(ScaleFactor::new(2.0)),
        });
        assert_eq!(foreign_scaled.viewport, Some(Size::new(400.0, 400.0)));
        assert_eq!(
            foreign_scaled.element,
            Some(Rect::new(0.0, 0.0, 200.0, 100.0))
        );
        assert_eq!(foreign_scaled.origin, None);
        assert_eq!(foreign_scaled.container, None);

        // Unscaled mode ignores scale_ratio and falls back to platform viewport when window size is absent.
        let unscaled_fallback = build_overlay_modifier_ctx(OverlayModifierInputs {
            source_rect: Some(Rect::new(10.0, 20.0, 80.0, 40.0)),
            locality: WindowLocality::Origin {
                container_rect: None,
            },
            window_size: None,
            platform_viewport: Some(Size::new(1024.0, 768.0)),
            sizing: SourceSizing::Unscaled,
        });
        assert_eq!(unscaled_fallback.viewport, Some(Size::new(1024.0, 768.0)));
        assert_eq!(
            unscaled_fallback.element,
            Some(Rect::new(10.0, 20.0, 80.0, 40.0))
        );
    }
}

/// Hides a newly landed element in place while [`DragOverlay`] glides to its
/// measured rect, then reveals it as the ghost unmounts.
///
/// Set `active: true` only on the just-landed element (e.g. matching the id
/// recorded in `on_drop`). Inert when nothing is settling.
///
/// ```text
/// on_drop: move |o: DropOutcome<Card>| { landed.set(Some(o.payload.id)); /* model */ },
/// // ...
/// SettleSlot::<Card> { active: landing() == Some(card.id),
///     Draggable::<Card> { payload: card.clone(), CardFace { card } }
/// }
/// ```
#[component]
pub fn SettleSlot<T: DndPayload>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<T>,
    /// True on the element the current settle is delivering.
    active: bool,
    /// Semantic HTML element tag to render (defaults to `<div>`).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let _ = phantom;
    let dnd = use_dnd::<T>();
    let membership = try_use_context::<WorldMembership<T>>().and_then(|m| m.0);
    let mut node = use_hook(|| CopyValue::new(None::<Rc<MountedData>>));

    // Handles `active` flipping true on an already-mounted element (`onmounted` covers fresh mounts).
    use_effect(use_reactive!(|active| {
        if active {
            if let (Some(m), Some(generation)) =
                (node.read().clone(), current_settle_token(&dnd, membership))
            {
                retarget_settle_node(dnd, membership, generation, m);
            }
        }
    }));

    // Write explicit `visibility: inherit` when revealed; clearing `style` to "" can leave `hidden` standing.
    let hidden = active && current_settle_token(&dnd, membership).is_some();
    let mut attributes = attributes;
    super::protect_attributes(&mut attributes, &["data-settling", "onmounted"]);
    let style = merge_style_invariant_last(
        &mut attributes,
        if hidden {
            "visibility: hidden;"
        } else {
            "visibility: inherit;"
        },
        &["visibility"],
    );
    let onmounted = move |evt: Event<MountedData>| {
        let m: Rc<MountedData> = evt.data();
        node.set(Some(m.clone()));
        if active {
            if let Some(generation) = peek_settle_token(&dnd, membership) {
                retarget_settle_node(dnd, membership, generation, m);
            }
        }
    };

    super::render_element_tag!(
        as_tag,
        style: style,
        "data-settling": if hidden { "true" },
        onmounted: onmounted,
        ..attributes,
        {children}
    )
}
