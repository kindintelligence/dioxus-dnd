#![doc = include_str!("../docs/api/trees.md")]

use std::fmt;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::hooks::is_zone_over;
use crate::core::{
    use_dnd, use_joined_window, use_parent_zone, use_zone_id, use_zone_registry, DragMode,
    DropOutcome, Rect,
};

/// Identifies a tree node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

impl From<u64> for NodeId {
    fn from(v: u64) -> Self {
        Self(v)
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Where, relative to the target node, the payload should land.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropIntent {
    /// Insert as the target's previous sibling.
    Before,
    /// Insert as the target's next sibling.
    After,
    /// Insert as the target's child.
    Into,
}

impl DropIntent {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Before => "before",
            Self::After => "after",
            Self::Into => "into",
        }
    }
}

impl AsRef<str> for DropIntent {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for DropIntent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A completed tree drop. Construct via [`TreeDropEvent::new`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TreeDropEvent<T> {
    pub payload: T,
    pub target: NodeId,
    pub intent: DropIntent,
}

impl<T> TreeDropEvent<T> {
    /// A drop of `payload` landing relative to `target` per `intent`.
    #[must_use]
    pub const fn new(payload: T, target: NodeId, intent: DropIntent) -> Self {
        Self {
            payload,
            target,
            intent,
        }
    }
}

/// Derive a [`DropIntent`] from the pointer's Y offset within a row of the
/// given height. Top 25% -> `Before`, bottom 25% -> `After`, middle -> `Into`.
/// Non-finite inputs or non-positive heights default to `Into`.
///
/// If your rows can't receive children (a flat outline), map `Into` to
/// whichever sibling intent you prefer.
#[must_use]
pub fn intent_from_offset(y: f64, row_height: f64) -> DropIntent {
    if !y.is_finite() || !row_height.is_finite() || row_height <= 0.0 {
        return DropIntent::Into;
    }
    let ratio = (y / row_height).clamp(0.0, 1.0);
    if ratio < 0.25 {
        DropIntent::Before
    } else if ratio > 0.75 {
        DropIntent::After
    } else {
        DropIntent::Into
    }
}

/// Would attaching `dragged` under `target` create a cycle? Walks `target`'s
/// ancestry via the `parent_of` lookup you provide.
#[must_use]
pub fn would_create_cycle(
    parent_of: impl Fn(NodeId) -> Option<NodeId>,
    dragged: NodeId,
    target: NodeId,
) -> bool {
    if dragged == target {
        return true;
    }
    let mut slow = Some(target);
    let mut fast = Some(target);
    while let Some(fast_node) = fast {
        let Some(step1) = parent_of(fast_node) else {
            return false;
        };
        if step1 == dragged {
            return true;
        }
        let Some(step2) = parent_of(step1) else {
            return false;
        };
        if step2 == dragged {
            return true;
        }
        fast = Some(step2);
        slow = slow.and_then(&parent_of);
        if slow == fast {
            // The caller's parent map itself contains a cycle; treat as unsafe.
            return true;
        }
    }
    false
}

#[must_use]
fn effective_row_height(measured_rect: Option<Rect>, row_height: f64) -> f64 {
    match measured_rect {
        Some(rect) if rect.height.is_finite() && rect.height > 0.0 => rect.height,
        _ => row_height,
    }
}

#[must_use]
fn resolve_drop_intent<T: Clone + 'static>(
    y: f64,
    height: f64,
    measured: bool,
    mode: DragMode,
    payload: &T,
    accepts: Option<Callback<(T, DropIntent), bool>>,
) -> Option<DropIntent> {
    let is_accepted = |intent: DropIntent| match accepts {
        Some(cb) => cb.call((payload.clone(), intent)),
        None => true,
    };
    // Unmeasured keyboard drops receive (0, 0) from keyboard_drop_points(None);
    // map that to center Into rather than Before.
    let primary = if mode == DragMode::Keyboard && !measured && y == 0.0 {
        DropIntent::Into
    } else {
        intent_from_offset(y, height)
    };
    if is_accepted(primary) {
        return Some(primary);
    }
    // If Into is rejected (e.g. leaf nodes), fall back to an accepted sibling
    // intent: nearer half for pointer, After then Before for keyboard.
    if primary == DropIntent::Into {
        let fallbacks =
            if mode.is_pointer() && height.is_finite() && height > 0.0 && y < height * 0.5 {
                [DropIntent::Before, DropIntent::After]
            } else {
                [DropIntent::After, DropIntent::Before]
            };
        for fallback in fallbacks {
            if is_accepted(fallback) {
                return Some(fallback);
            }
        }
    }
    None
}

/// Tree row drop target with `Before` / `Into` / `After` intent detection.
///
/// Uses the shared `DndContext<T>` and zone registry (reachable by pointer and
/// keyboard drags). Sets `data-intent="before" | "after" | "into"` while a
/// pointer drag hovers an accepted band (absent otherwise). Keyboard drops use
/// `Into`, falling back to `After` then `Before` when `Into` is rejected.
#[component]
pub fn TreeNodeTarget<T: Clone + PartialEq + 'static>(
    /// The node this row represents.
    node: NodeId,
    /// Fallback row height in pixels, used for the before/into/after bands
    /// before the row's DOM rect has been measured. Once mounted and measured,
    /// the element's actual height is used automatically.
    #[props(default = 28.0)]
    row_height: f64,
    /// Reject drops (typically: cycle prevention). Receives `(payload, intent)`.
    #[props(default)]
    accepts: Option<Callback<(T, DropIntent), bool>>,
    on_drop: EventHandler<TreeDropEvent<T>>,
    /// Announced to screen readers during keyboard navigation.
    #[props(default)]
    label: Option<String>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let dnd = use_dnd::<T>();
    let joined = use_joined_window::<T>();
    let registry = use_zone_registry::<T>();

    let zone_id = use_zone_id();
    let parent = use_parent_zone();
    // Gate band checks to pointers inside this row; outside (e.g. sticky
    // recovery_radius) or non-pointer queries fall back to coarse acceptance.
    let registered_accepts_query = use_callback(move |query: crate::core::DropQuery<T>| {
        let Some(cb) = accepts else {
            return true;
        };
        if query.mode.is_pointer() && dnd.dragging_peek() {
            if let Some(r) = registry.cached_rect(zone_id) {
                let pointer = crate::core::hooks::zone_pointer_peek(&dnd, joined);
                if r.contains(pointer) {
                    let height = effective_row_height(Some(r), row_height);
                    return resolve_drop_intent(
                        pointer.y - r.y,
                        height,
                        true,
                        query.mode,
                        &query.payload,
                        accepts,
                    )
                    .is_some();
                }
            }
        }
        cb.call((query.payload.clone(), DropIntent::Before))
            || cb.call((query.payload.clone(), DropIntent::After))
            || cb.call((query.payload, DropIntent::Into))
    });
    let registered_drop = use_callback(move |o: DropOutcome<T>| {
        let measured_rect = registry.cached_rect(zone_id);
        let measured = measured_rect.is_some_and(|r| r.height.is_finite() && r.height > 0.0);
        let height = effective_row_height(measured_rect, row_height);
        if let Some(intent) =
            resolve_drop_intent(o.element.y, height, measured, o.mode, &o.payload, accepts)
        {
            on_drop.call(TreeDropEvent::new(o.payload, node, intent));
        }
    });
    let policy = crate::core::registry::ZonePolicy {
        accepts_query: accepts.is_some().then_some(registered_accepts_query),
        ..Default::default()
    };
    let registration = crate::core::hooks::use_registered_zone(
        registry,
        zone_id,
        parent,
        label,
        registered_drop,
        None,
        policy,
    );

    let display_intent = move || -> Option<DropIntent> {
        if !dnd.dragging() || !is_zone_over(&dnd, joined, zone_id) {
            return None;
        }
        let mode = dnd.mode();
        if dnd.proposed_effect() == crate::core::DropEffect::None || !mode.is_pointer() {
            return None;
        }
        let r = registry.cached_rect(zone_id)?;
        let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
        let height = effective_row_height(Some(r), row_height);
        let payload = dnd.payload()?;
        resolve_drop_intent(pointer.y - r.y, height, true, mode, &payload, accepts)
    };
    let intent_str = move || display_intent().map(DropIntent::as_str);
    let mut attributes = attributes;
    crate::core::components::protect_attributes(&mut attributes, &["data-intent", "onmounted"]);
    rsx! {
        div {
            "data-intent": intent_str(),
            onmounted: move |evt: Event<MountedData>| {
                crate::core::hooks::mount_and_measure_zone(registry, registration, evt.data());
            },
            ..attributes,
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_id_from_u64() {
        assert_eq!(NodeId::from(42), NodeId(42));
        assert_eq!(NodeId(42).to_string(), "42");
    }

    #[test]
    fn intent_bands() {
        assert_eq!(intent_from_offset(2.0, 28.0), DropIntent::Before);
        assert_eq!(intent_from_offset(14.0, 28.0), DropIntent::Into);
        assert_eq!(intent_from_offset(26.0, 28.0), DropIntent::After);
        assert_eq!(intent_from_offset(0.0, 0.0), DropIntent::Into);
        assert_eq!(intent_from_offset(f64::NAN, 28.0), DropIntent::Into);
        assert_eq!(intent_from_offset(10.0, f64::NAN), DropIntent::Into);
        assert_eq!(intent_from_offset(10.0, f64::INFINITY), DropIntent::Into);
    }

    #[test]
    fn intent_bands_use_quarter_boundaries() {
        assert_eq!(intent_from_offset(24.9, 100.0), DropIntent::Before);
        assert_eq!(intent_from_offset(25.0, 100.0), DropIntent::Into);
        assert_eq!(intent_from_offset(75.0, 100.0), DropIntent::Into);
        assert_eq!(intent_from_offset(75.1, 100.0), DropIntent::After);
    }

    #[test]
    fn intent_bands_clamp_out_of_range_offsets() {
        assert_eq!(intent_from_offset(-20.0, 100.0), DropIntent::Before);
        assert_eq!(intent_from_offset(120.0, 100.0), DropIntent::After);
        assert_eq!(intent_from_offset(50.0, -10.0), DropIntent::Into);
    }

    #[test]
    fn cycle_detection() {
        let parent = |n: NodeId| match n.0 {
            3 => Some(NodeId(2)),
            2 => Some(NodeId(1)),
            _ => None,
        };
        assert!(would_create_cycle(parent, NodeId(1), NodeId(3)));
        assert!(would_create_cycle(parent, NodeId(2), NodeId(2)));
        assert!(!would_create_cycle(parent, NodeId(3), NodeId(1)));
    }

    #[test]
    fn cycle_detection_handles_missing_parents() {
        let parent = |n: NodeId| match n.0 {
            9 => Some(NodeId(8)),
            _ => None,
        };

        assert!(!would_create_cycle(parent, NodeId(1), NodeId(9)));
        assert!(!would_create_cycle(parent, NodeId(9), NodeId(1)));
    }

    #[test]
    fn cycle_detection_treats_parent_map_cycles_as_unsafe() {
        let parent = |n: NodeId| match n.0 {
            2 => Some(NodeId(3)),
            3 => Some(NodeId(2)),
            _ => None,
        };

        assert!(would_create_cycle(parent, NodeId(1), NodeId(2)));
    }

    #[test]
    fn cycle_detection_supports_deep_non_cyclic_trees_and_lasso_cycles() {
        let deep_chain = |n: NodeId| n.0.checked_sub(1).map(NodeId);
        assert!(!would_create_cycle(
            deep_chain,
            NodeId(99_999),
            NodeId(15_000)
        ));
        assert!(would_create_cycle(deep_chain, NodeId(0), NodeId(15_000)));

        let lasso = |n: NodeId| match n.0 {
            5 => Some(NodeId(4)),
            4 => Some(NodeId(3)),
            3 => Some(NodeId(2)),
            2 => Some(NodeId(3)),
            _ => None,
        };
        assert!(would_create_cycle(lasso, NodeId(99), NodeId(5)));
        assert!(would_create_cycle(lasso, NodeId(4), NodeId(5)));
    }

    #[test]
    fn effective_row_height_prefers_positive_measured_rect() {
        assert_eq!(
            effective_row_height(Some(Rect::new(0.0, 0.0, 200.0, 80.0)), 28.0),
            80.0
        );
        assert_eq!(
            effective_row_height(Some(Rect::new(0.0, 0.0, 200.0, 0.0)), 28.0),
            28.0
        );
        assert_eq!(
            effective_row_height(Some(Rect::new(0.0, 0.0, 200.0, f64::NAN)), 28.0),
            28.0
        );
        assert_eq!(effective_row_height(None, 28.0), 28.0);
    }

    #[test]
    fn tree_target_resolves_leaf_fallbacks_uses_measured_height_and_rejects_disallowed_bands() {
        use crate::core::components::{deliver_drop, DropCompletion, DropDelivery, SettleRoute};
        use crate::core::{DndContext, DndProvider, DropEffect, Point, ZoneRegistry};
        use std::cell::RefCell;

        thread_local! {
            static STATE: RefCell<Option<(DndContext<&'static str>, ZoneRegistry<&'static str>)>> =
                const { RefCell::new(None) };
            static DROPS: RefCell<Vec<TreeDropEvent<&'static str>>> = const { RefCell::new(Vec::new()) };
        }

        #[component]
        fn Probe() -> Element {
            let ctx = use_dnd::<&'static str>();
            let reg = use_zone_registry::<&'static str>();
            STATE.with_borrow_mut(|slot| *slot = Some((ctx, reg)));
            rsx! {}
        }

        fn app() -> Element {
            rsx! {
                DndProvider::<&'static str> {
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(42),
                        accepts: move |(_, intent): (&'static str, DropIntent)| {
                            intent != DropIntent::Into
                        },
                        on_drop: move |ev| DROPS.with_borrow_mut(|d| d.push(ev)),
                        "leaf"
                    }
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(43),
                        accepts: move |(_, intent): (&'static str, DropIntent)| {
                            intent == DropIntent::Before
                        },
                        on_drop: move |ev| DROPS.with_borrow_mut(|d| d.push(ev)),
                        "before-only"
                    }
                    TreeNodeTarget::<&'static str> {
                        node: NodeId(44),
                        accepts: move |(_, intent): (&'static str, DropIntent)| {
                            intent == DropIntent::Into
                        },
                        on_drop: move |ev| DROPS.with_borrow_mut(|d| d.push(ev)),
                        "into-only"
                    }
                    Probe {}
                }
            }
        }

        DROPS.with_borrow_mut(Vec::clear);
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        let (mut ctx, mut reg) = STATE.with_borrow(|slot| slot.expect("probe mounted"));
        let zones = dom.in_runtime(|| reg.records());
        let leaf_zone = zones[0].id;
        let before_only_zone = zones[1].id;
        let into_only_zone = zones[2].id;

        dom.in_runtime(|| {
            reg.set_rect(leaf_zone, Rect::new(0.0, 0.0, 200.0, 100.0));
            reg.set_rect(before_only_zone, Rect::new(0.0, 100.0, 200.0, 100.0));
            reg.set_rect(into_only_zone, Rect::new(0.0, 200.0, 200.0, 100.0));
            ctx.start(
                "card",
                None,
                Point::default(),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            ctx.enter(leaf_zone);
            ctx.update_pointer(Point::new(50.0, 40.0));
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let upper_center_html = dioxus_ssr::render(&dom);
        assert!(
            upper_center_html.contains(r#"data-intent="before""#),
            "upper center of 100px leaf row should fall back to before: {upper_center_html}"
        );

        dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 60.0));
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let lower_center_html = dioxus_ssr::render(&dom);
        assert!(
            lower_center_html.contains(r#"data-intent="after""#),
            "lower center of 100px leaf row should fall back to after: {lower_center_html}"
        );

        dom.in_runtime(|| {
            ctx.enter(into_only_zone);
            ctx.update_pointer(Point::new(50.0, 210.0));
        });
        dom.render_immediate(&mut dioxus::dioxus_core::NoOpMutations);
        let rejected_band_html = dioxus_ssr::render(&dom);
        assert!(
            !rejected_band_html.contains("data-intent"),
            "rejected Before band on Into-only node must not set data-intent: {rejected_band_html}"
        );
        let delivered_rejected = dom.in_runtime(|| {
            deliver_drop(
                reg,
                &mut ctx,
                SettleRoute::Disabled,
                DropCompletion::None,
                into_only_zone,
                Point::new(50.0, 210.0),
                DropEffect::Move,
            )
        });
        assert_eq!(
            delivered_rejected,
            DropDelivery::Rejected,
            "deliver_drop must reject a pointer drop on a disallowed band instead of swallowing it"
        );
        assert!(
            dom.in_runtime(|| ctx.dragging()),
            "rejected band drop must leave the drag uncommitted"
        );

        // Pointer outside the row rect (e.g. sticky recovery_radius) falls back to coarse acceptance.
        let outside_accepted = dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 310.0));
            let query = crate::core::components::drop_query(&ctx, "card", DropEffect::Move);
            reg.negotiate_zone(into_only_zone, &query).is_some()
        });
        assert!(
            outside_accepted,
            "pointer outside an Into-only row rect must fall back to coarse acceptance"
        );

        let delivered_leaf = dom.in_runtime(|| {
            ctx.update_pointer(Point::new(50.0, 40.0));
            deliver_drop(
                reg,
                &mut ctx,
                SettleRoute::Disabled,
                DropCompletion::None,
                leaf_zone,
                Point::new(50.0, 40.0),
                DropEffect::Move,
            )
        });
        assert_eq!(delivered_leaf, DropDelivery::Delivered);

        dom.in_runtime(|| {
            zones[0].on_drop.call(
                DropOutcome::new("kb-leaf", leaf_zone)
                    .with_mode(DragMode::Keyboard)
                    .with_client(Point::new(50.0, 50.0))
                    .with_element(Point::new(50.0, 50.0)),
            );
            zones[1].on_drop.call(
                DropOutcome::new("kb-before", before_only_zone)
                    .with_mode(DragMode::Keyboard)
                    .with_client(Point::new(50.0, 150.0))
                    .with_element(Point::new(50.0, 50.0)),
            );
        });

        DROPS.with_borrow(|drops| {
            assert_eq!(
                drops.as_slice(),
                [
                    TreeDropEvent::new("card", NodeId(42), DropIntent::Before),
                    TreeDropEvent::new("kb-leaf", NodeId(42), DropIntent::After),
                    TreeDropEvent::new("kb-before", NodeId(43), DropIntent::Before),
                ]
            );
        });
    }
}
