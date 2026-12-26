//! The sortable components: a provider per key type, groups that own their
//! preview, and items that are both draggables and drop zones.

use crate::core::access::TryAccess;
use crate::core::types::DragGeneration;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::components::{
    current_settle_token, duration_ms, merge_style_invariant_last, peek_settle_token,
    protect_attributes, render_element_tag, retarget_settle_node, set_or_push_attr,
    ActivatorContext, FlatDropZone, PendingActivation, DRAGGABLE_INVARIANT_STYLE_PROPS,
    DRAGGABLE_PROTECTED_ATTRS,
};
use crate::core::{
    use_draggable_attrs, use_drop_zone_attrs, use_joined_window, use_zone_id, use_zone_registry,
    ActivationPolicy, Direction, DndContext, DndEvent, DndProvider, DragModifier, DragOverlay,
    DragSnapshot, DraggableOptions, DropOutcome, DropQuery, DropZoneOptions, Easing, ElementTag,
    ParentZone, Point, ReleasePolicy, SettleConfig, SettleGeneration, TouchSense, ZoneId,
};
use crate::multiselect::Selection;

use super::keys::{report_duplicate_item_ids, unique_render_keys, KeySource};
use super::preview::{
    compute_selected_batch_from_items, pointer_over_selected_peer, use_group_preview, GroupContext,
    GroupPreview, LastDropTargetGroup, LivePreviewOffset, PreviewInputs, SelectedBatch,
    SelectedSet, Shown,
};
use super::types::{
    item_drop_placement, DropPlacement, ItemSettleState, ItemSlot, LivePreviewStyle, MountedItem,
    ReorderEvent, Revision, SettleVisibility, SortStrategy, SortTargeting, SortableGroupId,
    SortableKey, SortablePayload, SourcePreview,
};

/// Dioxus keys for `items`, one per item. Duplicate ids or render keys panic
/// in debug builds; release builds warn once and dedupe the keys.
pub(super) fn checked_render_keys<K, F>(items: &[K], render_key: F) -> Vec<String>
where
    K: Clone + Eq + Hash,
    F: FnMut(K) -> String,
{
    let mut ids = HashSet::with_capacity(items.len());
    if !items.iter().all(|item| ids.insert(item)) {
        report_duplicate_item_ids();
    }
    unique_render_keys(
        items.iter().cloned().map(render_key).collect(),
        KeySource::Collection,
    )
}

/// Grab the nearest `DndContext<SortablePayload<K>>` provided by an ancestor
/// [`SortableProvider`].
///
/// # Panics
/// Panics if no ancestor [`SortableProvider`] exists for key type `K`.
#[must_use]
pub fn use_sortable_dnd<K: Clone + 'static>() -> DndContext<SortablePayload<K>> {
    use_hook(|| {
        if let Some(ctx) = try_consume_context::<DndContext<SortablePayload<K>>>() {
            return ctx;
        }
        let ty = std::any::type_name::<K>();
        if try_consume_context::<DndContext<K>>().is_some() {
            panic!(
                "use_sortable_dnd::<{ty}>() found no `SortableProvider::<{ty}>`, but a \
                 `DndProvider<{ty}>` IS active in an ancestor component. \
                 Wrap sortable groups in `SortableProvider::<{ty}> {{ ... }}` (or call \
                 `use_dnd::<{ty}>()` for raw `DndProvider<{ty}>` drags)."
            );
        }
        panic!(
            "use_sortable_dnd::<{ty}>() called outside a `SortableProvider::<{ty}>`. \
             Wrap this component in `SortableProvider::<{ty}> {{ ... }}`. \
             Note: hooks run before a component's RSX returns, so `use_sortable_dnd` must be \
             called in a child component of `SortableProvider` — or use \
             `SortableOverlay::<{ty}> {{ render }}` / `SortableProvider::<{ty}> {{ on_event }}`."
        );
    })
}

/// Fallible counterpart to [`use_sortable_dnd`].
#[must_use]
pub fn try_use_sortable_dnd<K: Clone + 'static>() -> Option<DndContext<SortablePayload<K>>> {
    try_use_context()
}

fn use_synced_signal<V: PartialEq + 'static>(value: V) -> Signal<V> {
    let mut initial = Some(value);
    let mut sig = use_signal(|| initial.take().expect("initial signal value"));
    if let Some(next) = initial {
        if *sig.peek() != next {
            sig.set(next);
        }
    }
    sig
}

const SORTABLE_ITEM_EXTRA_PROTECTED_ATTRS: &[&str] = &[
    "data-sortable-item",
    "data-drop-target",
    "data-selected",
    "data-settling",
    "data-dnd-motion",
    "data-active",
    "data-over",
    "data-rejected",
    "data-edge",
];

/// What the dragged item itself shows this render, per [`SourcePreview`].
#[derive(Debug, Clone, Copy, PartialEq)]
enum SourceMotion {
    /// Not dragged here, or [`SourcePreview::Stay`].
    Stay,
    /// [`SourcePreview::Hide`].
    Hide,
    /// [`SourcePreview::Follow`]: raised and moved by `offset` every frame.
    Follow { offset: Point },
    /// [`SourcePreview::Slot`]: raised and animated by `offset` into its slot.
    Slot { offset: Point },
}

/// Inline style a sortable item owes the DOM this render. Each part is
/// `Unchanged` at rest and emits an explicit reset once when it ends.
struct ItemStyle<'a> {
    surface: &'static str,
    surface_props: &'static [&'static str],
    visibility: SettleVisibility,
    motion: LivePreviewStyle,
    lift: Lift,
    fade: Fade,
    easing: &'a Easing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Lift {
    Unchanged,
    Raised {
        offset: Point,
        transition_ms: Option<f64>,
    },
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fade {
    Unchanged,
    Hidden,
    Reset,
}

impl ItemStyle<'_> {
    const fn at_rest(&self) -> bool {
        !self.visibility.overrides_visibility()
            && !self.motion.overrides_motion()
            && matches!(self.lift, Lift::Unchanged)
            && matches!(self.fade, Fade::Unchanged)
    }

    /// The declarations this item owns, and the property names a caller's
    /// `style` may not override.
    fn functional(&self) -> (String, Vec<&'static str>) {
        use std::fmt::Write as _;
        let mut css = String::with_capacity(192);
        let mut props = self.surface_props.to_vec();
        css.push_str(self.surface);
        if let Some(vis) = self.visibility.css_decl() {
            css.push_str(vis);
            props.push("visibility");
        }
        match self.lift {
            Lift::Raised {
                offset,
                transition_ms,
            } => {
                let _ = write!(
                    css,
                    " position: relative; z-index: 10; transform: translate3d({}px, {}px, 0);",
                    offset.x, offset.y
                );
                match transition_ms {
                    Some(ms) => {
                        let _ = write!(css, " transition: transform {ms}ms {};", self.easing);
                    }
                    None => css.push_str(" transition: none;"),
                }
                props.extend(["position", "z-index", "transform", "transition"]);
            }
            Lift::Reset => {
                // `revert-layer` hands position and stacking back to the app's
                // stylesheets rather than pinning a value over them.
                css.push_str(
                    " position: revert-layer; z-index: revert-layer; transform: none; transition: none;",
                );
                props.extend(["position", "z-index", "transform", "transition"]);
            }
            Lift::Unchanged => match self.motion {
                LivePreviewStyle::Active(LivePreviewOffset {
                    offset,
                    transition_ms,
                }) => {
                    let _ = write!(
                        css,
                        " transform: translate3d({}px, {}px, 0); transition: transform {transition_ms}ms {};",
                        offset.x, offset.y, self.easing
                    );
                    props.extend(["transform", "transition"]);
                }
                LivePreviewStyle::Reset => {
                    css.push_str(" transform: none; transition: none;");
                    props.extend(["transform", "transition"]);
                }
                LivePreviewStyle::Unchanged => {}
            },
        }
        match self.fade {
            Fade::Hidden => {
                css.push_str(" opacity: 0;");
                props.push("opacity");
            }
            Fade::Reset => {
                css.push_str(" opacity: revert-layer;");
                props.push("opacity");
            }
            Fade::Unchanged => {}
        }
        (css, props)
    }
}

/// Where a group's zones send a pointer drop of the group's own drag: the
/// placement its preview showed, whichever zone caught it.
struct PreviewDrop<K: SortableKey> {
    group_id: SortableGroupId,
    preview: GroupPreview<K>,
    last_target: Option<LastDropTargetGroup<K>>,
    reorder: Callback<ReorderEvent<K>>,
}

impl<K: SortableKey> PreviewDrop<K> {
    /// Deliver `outcome` as the preview showed it, or hand it back when the
    /// preview showed nothing for it.
    fn deliver(
        self,
        outcome: DropOutcome<SortablePayload<K>>,
        targeting: SortTargeting,
        settle_token: Option<SettleGeneration>,
    ) -> Option<DropOutcome<SortablePayload<K>>> {
        if !outcome.mode.is_pointer() || outcome.payload.group != self.group_id {
            return Some(outcome);
        }
        let shown = match targeting {
            SortTargeting::Slot => self
                .preview
                .tracker
                .slot_drop(&outcome.payload, outcome.client)
                .map_or(Shown::Origin, Shown::Move),
            SortTargeting::Edge => {
                self.preview
                    .tracker
                    .edge_drop(&outcome.payload, outcome.client, outcome.mode)
            }
        };
        let placement = match shown {
            Shown::Nothing => return Some(outcome),
            Shown::Origin => None,
            Shown::Move(placement) => Some(placement),
        };
        if let Some(last_target) = self.last_target {
            last_target.record(settle_token, self.group_id);
        }
        if let Some(placement) = placement {
            let active = outcome.payload;
            self.reorder.call(
                ReorderEvent::new(active.item, self.group_id, self.group_id, placement)
                    .with_selected(active.selected),
            );
        }
        None
    }
}

/// A keyboard drop into another group hands focus to the item there, so the
/// card still mounted in its old group can't claim it.
fn refocus_moved_item<K: SortableKey>(
    mut dnd: DndContext<SortablePayload<K>>,
    mode: crate::core::DragMode,
    active: &SortablePayload<K>,
    group: SortableGroupId,
) {
    if mode.is_keyboard() && active.group != group {
        dnd.request_refocus(SortablePayload::new(
            group,
            active.item.clone(),
            active.position,
        ));
    }
}

#[component]
fn ProvideParentZone(zone_id: ZoneId, children: Element) -> Element {
    use_context_provider(|| ParentZone(zone_id));
    rsx! { {children} }
}

/// Screen-reader announcement region wired to an enclosing [`SortableProvider`].
#[component]
pub fn SortableLiveRegion<K: SortableKey>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<K>,
    /// Element to render (defaults to [`ElementTag::Div`]); use
    /// [`ElementTag::Span`] where only phrasing content fits.
    #[props(default)]
    as_tag: ElementTag,
) -> Element {
    let _ = phantom;
    rsx! {
        crate::a11y::LiveRegion::<SortablePayload<K>> { as_tag }
    }
}

/// Floating drag overlay scoped to an enclosing [`SortableProvider`].
///
/// Thin wrapper over [`crate::core::DragOverlay`] that avoids naming
/// [`SortablePayload`] at call sites.
#[component]
pub fn SortableOverlay<K: SortableKey>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<K>,
    /// Optional drop-settle glide configuration. Disabled (`None`) by default.
    #[props(default, into)]
    settle: Option<SettleConfig>,
    /// Size the ghost to the grabbed element's measured rect. Off by default.
    #[props(default)]
    match_source: bool,
    /// Position modifiers applied in chain order to the overlay's top-left anchor.
    #[props(default)]
    modifiers: Vec<DragModifier>,
    /// Render callback receiving the active (or settling) [`SortablePayload`].
    #[props(default)]
    render: Option<Callback<SortablePayload<K>, Element>>,
    /// Render callback receiving the active drag's [`DragSnapshot`].
    #[props(default)]
    render_snapshot: Option<Callback<DragSnapshot<SortablePayload<K>>, Element>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    #[props(default)] children: Element,
) -> Element {
    let _ = phantom;
    rsx! {
        DragOverlay::<SortablePayload<K>> {
            settle,
            match_source,
            modifiers,
            render,
            render_snapshot,
            attributes,
            {children}
        }
    }
}

/// Shared provider for one or more sortable groups. Place sibling groups
/// under the same provider to enable cross-group moves.
#[component]
pub fn SortableProvider<K: SortableKey>(
    #[props(default)] phantom: std::marker::PhantomData<K>,
    /// Layout direction: `Direction::Rtl` mirrors keyboard navigation and
    /// spatial zone ordering to follow the visual right-to-left flow.
    #[props(default)]
    dir: Direction,
    /// Collision detector, recovery radius, and sticky-hover behavior for
    /// this provider's zones.
    #[props(default)]
    release: ReleasePolicy<SortablePayload<K>>,
    /// Optional drag lifecycle observer forwarded to [`DndProvider`].
    #[props(default)]
    on_event: Option<EventHandler<DndEvent<SortablePayload<K>>>>,
    /// Mount a screen-reader [`SortableLiveRegion`] automatically inside this provider.
    /// Off by default so an app's own live region is not duplicated.
    #[props(default)]
    live_region: bool,
    children: Element,
) -> Element {
    let _ = phantom;
    use_context_provider(LastDropTargetGroup::<K>::new);
    rsx! {
        DndProvider::<SortablePayload<K>> {
            dir,
            release,
            on_event,
            if live_region {
                crate::a11y::LiveRegion::<SortablePayload<K>> {}
            }
            {children}
        }
    }
}

/// Provide one stable-ID sortable group and a layout boundary for its
/// [`SortableItem`] children.
#[component]
pub fn SortableGroup<K: SortableKey>(
    on_reorder: EventHandler<ReorderEvent<K>>,
    #[props(default)] id: Option<SortableGroupId>,
    #[props(default)] label: Option<String>,
    #[props(default)] strategy: SortStrategy,
    #[props(default)] activation: Option<ActivationPolicy>,
    /// Optional filter gating drops onto this group and all of its [`SortableItem`] children
    /// (for example, WIP limits or category rules).
    #[props(default)]
    accepts: Option<Callback<DropQuery<SortablePayload<K>>, bool>>,
    /// Collision priority for overlapping or competing groups (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// Optional multi-select state shared across one or more sortable groups.
    #[props(default)]
    selection: Option<Selection<K>>,
    /// Opt-in live layout preview translating displaced non-dragged items mid-drag;
    /// `SourcePreview::Slot` turns it on.
    #[props(default)]
    live_preview: bool,
    /// Transition duration for `live_preview` item shifts (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
    /// Easing for `live_preview` item shifts (defaults to [`Easing::Ease`]).
    #[props(default, into)]
    easing: Easing,
    /// How the pointer picks where a drag lands (defaults to
    /// [`SortTargeting::Edge`]).
    #[props(default)]
    targeting: SortTargeting,
    /// What the dragged item shows during a pointer drag in this group
    /// (defaults to [`SourcePreview::Stay`]).
    #[props(default)]
    source_preview: SourcePreview,
    /// Semantic HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let auto_group_id = use_hook(SortableGroupId::auto);
    let group_id = id.unwrap_or(auto_group_id);
    let mut label = label;
    let mut activation = activation;
    let mut easing = Some(easing);
    let mut attributes = Some(attributes);
    let mut children = Some(children);
    rsx! {
        for keyed_group_id in [group_id] {
            SortableGroupInstance::<K> {
                key: "{keyed_group_id}",
                group_id: keyed_group_id,
                label: label.take(),
                strategy,
                activation: activation.take(),
                accepts,
                priority,
                selection,
                live_preview,
                transition,
                easing: easing.take().unwrap_or_default(),
                targeting,
                source_preview,
                as_tag,
                on_reorder,
                attributes: attributes.take().unwrap_or_default(),
                {children.take().unwrap_or_else(VNode::empty)}
            }
        }
    }
}

#[component]
fn SortableGroupInstance<K: SortableKey>(
    group_id: SortableGroupId,
    label: Option<String>,
    strategy: SortStrategy,
    activation: Option<ActivationPolicy>,
    accepts: Option<Callback<DropQuery<SortablePayload<K>>, bool>>,
    priority: i32,
    selection: Option<Selection<K>>,
    live_preview: bool,
    transition: Duration,
    easing: Easing,
    targeting: SortTargeting,
    source_preview: SourcePreview,
    as_tag: ElementTag,
    on_reorder: EventHandler<ReorderEvent<K>>,
    attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let dnd = use_sortable_dnd::<K>();
    let joined = use_joined_window::<SortablePayload<K>>();
    let registry = use_zone_registry::<SortablePayload<K>>();
    let last_drop_target = try_use_context::<LastDropTargetGroup<K>>();
    let zone = use_hook(ZoneId::auto);
    let strategy_state = use_synced_signal(strategy);
    let activation_state = use_synced_signal(activation);
    let accepts_state = use_synced_signal(accepts);
    let priority_state = use_synced_signal(priority);
    let selection_state = use_synced_signal(selection);
    let live_preview_state =
        use_synced_signal(live_preview || source_preview == SourcePreview::Slot);
    let transition_state = use_synced_signal(transition);
    let easing_state = use_synced_signal(easing);
    let targeting_state = use_synced_signal(targeting);
    let source_preview_state = use_synced_signal(source_preview);
    let mounted_items = use_hook(|| CopyValue::new(HashMap::<K, MountedItem>::new()));
    let mounted_rev = use_hook(|| CopyValue::new(Revision::default()));
    let applied_offsets = use_hook(|| CopyValue::new(HashMap::<K, Point>::new()));
    let mut batch_mounted_rev = use_hook(|| CopyValue::new(Revision::default()));
    let positions_rev = use_signal(Revision::default);
    let rebaseline_rev = use_signal(Revision::default);
    let reorder = use_callback(move |event| on_reorder.call(event));

    let empty_selected_set = use_hook(SelectedSet::<K>::default);
    let selected_set = use_memo(move || -> SelectedSet<K> {
        let Some(sel) = *selection_state.read() else {
            return empty_selected_set.clone();
        };
        let items = sel.items();
        if items.is_empty() {
            return empty_selected_set.clone();
        }
        SelectedSet(Rc::new(items.into_iter().collect()))
    });

    let empty_selected_batch = use_hook(SelectedBatch::<K>::default);
    let selected_batch = use_memo(move || -> SelectedBatch<K> {
        let Some(sel) = *selection_state.read() else {
            return empty_selected_batch.clone();
        };
        let items = sel.items();
        if items.is_empty() {
            return empty_selected_batch.clone();
        }
        let _ = positions_rev.read();
        let rev = mounted_rev
            .try_read()
            .while_alive()
            .map(|r| *r)
            .unwrap_or_default();
        let batch = compute_selected_batch_from_items(&mounted_items, items);
        batch_mounted_rev.set(rev);
        SelectedBatch(Rc::new(batch))
    });

    let preview = use_group_preview(PreviewInputs {
        group_id,
        zone,
        dnd,
        joined,
        registry,
        strategy: strategy_state,
        targeting: targeting_state,
        source_preview: source_preview_state,
        live_preview: live_preview_state,
        mounted_items,
        mounted_rev,
        applied_offsets,
        rebaseline_rev,
    });

    // Clear preview offsets, then re-measure and re-baseline slots when rows
    // mount or unmount mid-drag.
    let mut mount_watch_gen = use_hook(|| CopyValue::new(None::<DragGeneration>));
    use_effect(move || {
        registry.track_mounts();
        if !dnd.dragging() {
            if let Some(mut slot) = mount_watch_gen.try_write().while_alive() {
                *slot = None;
            }
            return;
        }
        let current_gen = dnd.drag_generation_peek();
        let same_drag = mount_watch_gen
            .try_read()
            .while_alive()
            .is_some_and(|prev| *prev == current_gen);
        if !same_drag {
            if let Some(mut slot) = mount_watch_gen.try_write().while_alive() {
                *slot = current_gen;
            }
            return;
        }
        let active_here = dnd.with_payload_peek(|p| p.is_some_and(|p| p.group == group_id));
        let tracks = *live_preview_state.peek()
            || *targeting_state.peek() == SortTargeting::Slot
            || *source_preview_state.peek() == SourcePreview::Follow;
        if !active_here || !tracks {
            return;
        }
        preview.tracker.begin_remeasure();
        let mut rev_sig = rebaseline_rev;
        if let Some(mut rev) = rev_sig.try_write().while_alive() {
            rev.bump();
        };
    });
    use_effect(move || {
        let _ = rebaseline_rev.read();
        if !dnd.dragging_peek() || !preview.tracker.start_measuring() {
            return;
        }
        let expected_gen = dnd.drag_generation_peek();
        registry.refresh_rects_then(move || {
            if !dnd.alive() || dnd.drag_generation_peek() != expected_gen {
                return;
            }
            preview.tracker.finish_remeasure();
            let mut rev_sig = rebaseline_rev;
            if let Some(mut rev) = rev_sig.try_write().while_alive() {
                rev.bump();
            };
        });
    });

    use_context_provider(|| GroupContext {
        id: group_id,
        zone,
        strategy: strategy_state,
        activation: activation_state,
        accepts: accepts_state,
        priority: priority_state,
        on_reorder: reorder,
        selection: selection_state,
        selected_set,
        selected_batch,
        live_preview: live_preview_state,
        transition: transition_state,
        easing: easing_state,
        targeting: targeting_state,
        source_preview: source_preview_state,
        preview,
        mounted_items,
        mounted_rev,
        applied_offsets,
        batch_mounted_rev,
        positions_rev,
    });

    let group_accepts = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        let accepts = *accepts_state.peek();
        if let Some(cb) = accepts {
            if !cb.call(query.clone()) {
                return false;
            }
        }
        // Slot targeting gives keyboard drags within the group one stop per
        // item; the background would only repeat "after the last item".
        if *targeting_state.peek() == SortTargeting::Slot
            && !query.mode.is_pointer()
            && query.payload.group == group_id
        {
            return false;
        }
        if query.mode.is_pointer() && query.payload.is_batch() && dnd.dragging_peek() {
            let pointer = crate::core::hooks::zone_pointer_peek(&dnd, joined);
            if pointer_over_selected_peer(&mounted_items, &registry, &query.payload, pointer) {
                return false;
            }
        }
        true
    });

    let mut attributes = attributes;
    if !attributes.is_empty() {
        protect_attributes(&mut attributes, &["data-sortable-group"]);
    }

    rsx! {
        FlatDropZone::<SortablePayload<K>> {
            zone_id: zone,
            label,
            accepts: Some(group_accepts),
            priority,
            as_tag,
            on_drop: move |outcome: DropOutcome<SortablePayload<K>>| {
                let shown = PreviewDrop {
                    group_id,
                    preview,
                    last_target: last_drop_target,
                    reorder,
                };
                let Some(outcome) =
                    shown.deliver(outcome, *targeting_state.peek(), peek_settle_token(&dnd, joined))
                else {
                    return;
                };
                let active = outcome.payload;
                if outcome.mode.is_pointer()
                    && pointer_over_selected_peer(
                        &mounted_items,
                        &registry,
                        &active,
                        outcome.client,
                    )
                {
                    return;
                }
                if let Some(last_target) = last_drop_target {
                    last_target.record(peek_settle_token(&dnd, joined), group_id);
                }
                refocus_moved_item(dnd, outcome.mode, &active, group_id);
                reorder.call(
                    ReorderEvent::new(
                        active.item,
                        active.group,
                        group_id,
                        DropPlacement::Append,
                    )
                    .with_selected(active.selected),
                );
            },
            attributes,
            "data-sortable-group": "true",
            {children}
        }
    }
}

/// Render a complete stable-ID collection with one item wrapper per id.
/// Use [`SortableGroup`] and [`SortableItem`] directly for custom layouts.
#[component]
pub fn SortableCollection<K: SortableKey>(
    items: Vec<K>,
    render: Callback<K, Element>,
    /// Stable, unique Dioxus key for each semantic item id.
    item_key: Callback<K, String>,
    on_reorder: EventHandler<ReorderEvent<K>>,
    #[props(default)] id: Option<SortableGroupId>,
    #[props(default)] label: Option<String>,
    /// Optional per-item label for screen-reader announcements and `DragSim::place_by_label`.
    #[props(default)]
    item_label: Option<Callback<K, String>>,
    #[props(default)] strategy: SortStrategy,
    #[props(default)] activation: Option<ActivationPolicy>,
    #[props(default)] accepts: Option<Callback<DropQuery<SortablePayload<K>>, bool>>,
    /// Collision priority for overlapping or competing groups (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// Optional multi-select state shared across one or more sortable groups.
    #[props(default)]
    selection: Option<Selection<K>>,
    /// Opt-in live layout preview translating displaced non-dragged items mid-drag;
    /// `SourcePreview::Slot` turns it on.
    #[props(default)]
    live_preview: bool,
    /// Transition duration for `live_preview` item shifts (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
    /// Easing for `live_preview` item shifts (defaults to [`Easing::Ease`]).
    #[props(default, into)]
    easing: Easing,
    /// How the pointer picks where a drag lands (defaults to
    /// [`SortTargeting::Edge`]).
    #[props(default)]
    targeting: SortTargeting,
    /// What the dragged item shows during a pointer drag in this group
    /// (defaults to [`SourcePreview::Stay`]).
    #[props(default)]
    source_preview: SourcePreview,
    /// Semantic HTML element tag rendered for the group container (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Semantic HTML element tag rendered for each item (defaults to [`ElementTag::Div`]).
    #[props(default)]
    item_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let render_keys = checked_render_keys(&items, |item| item_key.call(item));
    rsx! {
        SortableGroup::<K> {
            id,
            label,
            strategy,
            activation,
            accepts,
            priority,
            selection,
            live_preview,
            transition,
            easing,
            targeting,
            source_preview,
            as_tag,
            on_reorder,
            attributes,
            for (position, (item, render_key)) in items.into_iter().zip(render_keys).enumerate() {
                SortableItem::<K> {
                    key: "{render_key}",
                    id: item.clone(),
                    position,
                    label: item_label.map(|cb| cb.call(item.clone())),
                    as_tag: item_tag,
                    {render.call(item)}
                }
            }
        }
    }
}

/// One stable-ID sortable item. Use inside [`SortableGroup`] for custom
/// layouts, or let [`SortableCollection`] create them automatically.
///
/// Renders a single element carrying both drop-zone and draggable attributes,
/// automatic drop-settle hiding/retargeting when paired with [`SortableOverlay`]
/// (`settle`), optional multi-select (`data-selected="true"`), and optional
/// `live_preview` displacement transforms.
#[component]
pub fn SortableItem<K: SortableKey>(
    id: K,
    /// Current zero-based position in the group.
    position: usize,
    /// Human label for screen-reader announcements.
    #[props(default)]
    label: Option<String>,
    /// Disable dragging this item without unmounting.
    #[props(default)]
    disabled: bool,
    /// Touch scroll-vs-drag policy ([`TouchSense::Auto`] default; pens follow
    /// touch rules, mice are unaffected).
    #[props(default)]
    touch: TouchSense,
    /// Semantic HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut group = try_use_context::<GroupContext<K>>().unwrap_or_else(|| {
        let ty = std::any::type_name::<K>();
        panic!(
            "SortableItem<{ty}> rendered outside a `SortableGroup<{ty}>` (or `SortableCollection<{ty}>`). \
             Wrap every `SortableItem<{ty}>` in a `SortableGroup<{ty}>` inside a `SortableProvider<{ty}>` \
             with matching key type `{ty}`."
        );
    });
    let dnd = use_sortable_dnd::<K>();
    let joined = use_joined_window::<SortablePayload<K>>();
    let registry = use_zone_registry::<SortablePayload<K>>();
    let last_drop_target = try_use_context::<LastDropTargetGroup<K>>();
    let item_zone_id = use_zone_id();

    let mut attributes = attributes;
    let mut caller_onclick = None;
    let mut custom_role = None;
    let mut custom_tabindex = None;
    if !attributes.is_empty() {
        attributes.retain(|attr| {
            if attr.name == "onclick" {
                if !matches!(attr.value, dioxus::core::AttributeValue::None) {
                    caller_onclick = Some(attr.value.clone());
                }
                return false;
            }
            if attr.name == "role" {
                if !matches!(attr.value, dioxus::core::AttributeValue::None) {
                    custom_role = Some(attr.value.clone());
                }
                return false;
            }
            if attr.name == "tabindex" {
                if !matches!(attr.value, dioxus::core::AttributeValue::None) {
                    custom_tabindex = Some(attr.value.clone());
                }
                return false;
            }
            !SORTABLE_ITEM_EXTRA_PROTECTED_ATTRS.contains(&attr.name)
                && !DRAGGABLE_PROTECTED_ATTRS.contains(&attr.name)
        });
    }

    let mut item_id_sig = use_signal(|| id.clone());
    if *item_id_sig.peek() != id {
        item_id_sig.set(id.clone());
    }

    // Register `(position, zone_id)` non-reactively; guard removal with `item_zone_id`
    // so an unmounting key never deletes a freshly mounted replacement.
    let mut prev_registered_slot = use_hook(|| CopyValue::new(None::<ItemSlot<K>>));
    let mut slot_change_rev = use_hook(|| CopyValue::new(Revision::default()));
    let mut prev_key_for_effect = use_hook(|| CopyValue::new(None::<K>));
    {
        let unchanged = prev_registered_slot
            .try_read()
            .while_alive()
            .is_some_and(|slot| {
                slot.as_ref()
                    .is_some_and(|s| s.position == position && s.key == id)
            });
        if !unchanged {
            let old_key = prev_registered_slot
                .try_read()
                .while_alive()
                .and_then(|slot| slot.as_ref().map(|s| s.key.clone()));
            if let Some(mut map) = group.mounted_items.try_write().while_alive() {
                if let Some(ref old_key) = old_key {
                    if *old_key != id
                        && map
                            .get(old_key)
                            .is_some_and(|item| item.zone == item_zone_id)
                    {
                        map.remove(old_key);
                        if let Some(mut offsets) = group.applied_offsets.try_write().while_alive() {
                            offsets.remove(old_key);
                        }
                    }
                }
                map.insert(
                    id.clone(),
                    MountedItem {
                        position,
                        zone: item_zone_id,
                    },
                );
            }
            group.bump_mounted_rev();
            prev_key_for_effect.set(old_key);
            prev_registered_slot.set(Some(ItemSlot {
                key: id.clone(),
                position,
            }));
            if let Some(mut rev) = slot_change_rev.try_write().while_alive() {
                rev.bump();
            }
        }
    }
    let current_slot_rev = slot_change_rev
        .try_read()
        .while_alive()
        .map(|r| *r)
        .unwrap_or_default();
    use_effect(use_reactive!(|current_slot_rev| {
        let _ = current_slot_rev;
        if group.selection.peek().is_none() {
            return;
        }
        let affects_selection = group
            .selected_set
            .try_peek()
            .while_alive()
            .is_some_and(|set| {
                if set.0.is_empty() {
                    return false;
                }
                let current_selected = item_id_sig
                    .try_peek()
                    .while_alive()
                    .is_some_and(|k| set.0.contains(&*k));
                let prev_selected = prev_key_for_effect
                    .try_read()
                    .while_alive()
                    .is_some_and(|old| old.as_ref().is_some_and(|k| set.0.contains(k)));
                current_selected || prev_selected
            });
        if affects_selection {
            group.bump_positions_rev();
        }
    }));
    let mut drop_group = group;
    use_drop(move || {
        let key = prev_registered_slot
            .try_read()
            .while_alive()
            .and_then(|slot| slot.as_ref().map(|s| s.key.clone()));
        if let Some(key) = key {
            let mut removed = false;
            if let Some(mut map) = drop_group.mounted_items.try_write().while_alive() {
                if map.get(&key).is_some_and(|item| item.zone == item_zone_id) {
                    map.remove(&key);
                    removed = true;
                }
            }
            if removed {
                if let Some(mut offsets) = drop_group.applied_offsets.try_write().while_alive() {
                    offsets.remove(&key);
                }
                drop_group.bump_mounted_rev();
                let should_notify = drop_group
                    .selection
                    .try_peek()
                    .while_alive()
                    .is_some_and(|sel| sel.is_some())
                    && drop_group
                        .selected_set
                        .try_peek()
                        .while_alive()
                        .is_some_and(|set| set.0.contains(&key));
                if should_notify {
                    drop_group.bump_positions_rev();
                }
            }
        }
    });

    let mut mounted_node = use_hook(|| CopyValue::new(None::<Rc<MountedData>>));
    let mut was_settling = use_hook(|| CopyValue::new(false));
    let mut was_displaced = use_hook(|| CopyValue::new(false));
    let mut was_raised = use_hook(|| CopyValue::new(false));
    let mut was_hidden = use_hook(|| CopyValue::new(false));

    let is_selected_memo = use_memo(move || {
        let set = group.selected_set.read();
        if set.0.is_empty() {
            return false;
        }
        set.0.contains(&*item_id_sig.read())
    });
    let is_selected = is_selected_memo();
    let has_selection = group.selection.read().is_some();

    let click_allowed = use_hook(|| Rc::new(Cell::new(false)));
    let click_allowed_flag = click_allowed.clone();
    let composed_click = use_callback(move |evt: MouseEvent| {
        click_allowed_flag.set(true);
        let selection = *group.selection.peek();
        if let Some(mut sel) = selection {
            let ordered = group.ordered_keys();
            let key = item_id_sig.peek().clone();
            sel.click_in_order(key, evt.modifiers(), &ordered);
        }
    });
    let has_caller_click = matches!(
        caller_onclick,
        Some(dioxus::core::AttributeValue::Listener(_))
    );

    let strategy = *group.strategy.read();
    let targeting = *group.targeting.read();
    let activation = group.activation.read().clone().unwrap_or_default();
    // A handle owns the gesture, so it drags on first movement.
    let uses_handle = activation.uses_handle();
    let touch = if uses_handle {
        TouchSense::Immediate
    } else {
        touch
    };
    let item_accepts = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        let accepts = *group.accepts.peek();
        if let Some(cb) = accepts {
            if !cb.call(query.clone()) {
                return false;
            }
        }
        let target = item_id_sig.peek();
        if query.payload.is_batch() && query.payload.carries(&*target) {
            return false;
        }
        query.mode.is_pointer() || query.payload.group != group.id || query.payload.item != *target
    });
    let on_drop = use_callback(move |outcome: DropOutcome<SortablePayload<K>>| {
        let shown = PreviewDrop {
            group_id: group.id,
            preview: group.preview,
            last_target: last_drop_target,
            reorder: group.on_reorder,
        };
        let Some(outcome) = shown.deliver(
            outcome,
            *group.targeting.peek(),
            peek_settle_token(&dnd, joined),
        ) else {
            return;
        };
        let active = outcome.payload;
        let target = item_id_sig.peek().clone();
        if (active.group == group.id && (active.item == target || active.carries(&target)))
            || (active.is_batch() && active.carries(&target))
            || (outcome.mode.is_pointer()
                && pointer_over_selected_peer(
                    &group.mounted_items,
                    &registry,
                    &active,
                    outcome.client,
                ))
        {
            return;
        }
        let strategy = *group.strategy.peek();
        let placement = item_drop_placement(
            strategy,
            outcome.mode,
            active.group,
            group.id,
            active.position,
            position,
            outcome.edge,
        );
        if let Some(last_target) = last_drop_target {
            last_target.record(peek_settle_token(&dnd, joined), group.id);
        }
        refocus_moved_item(dnd, outcome.mode, &active, group.id);
        group.on_reorder.call(
            ReorderEvent::new(
                active.item,
                active.group,
                group.id,
                DropPlacement::from_item(target, placement),
            )
            .with_selected(active.selected),
        );
    });

    let group_priority = *group.priority.read();
    let mut drop_opts = DropZoneOptions::new(on_drop)
        .with_id(item_zone_id)
        .with_edge(strategy.edges())
        .with_priority(group_priority)
        .with_accepts(item_accepts);
    if let Some(zone_label) = label.clone() {
        drop_opts = drop_opts.with_label(zone_label);
    }
    let drop_attrs = use_drop_zone_attrs(drop_opts);

    let payload_resolver = use_callback(move |()| {
        let key = item_id_sig.peek().clone();
        if dnd.dragging_peek()
            && dnd.with_payload_peek(|p| p.is_some_and(|p| p.group != group.id || p.item != key))
        {
            return SortablePayload::new(group.id, key, position);
        }
        let selected = group.selected_batch_for(&key);
        SortablePayload::new(group.id, key, position).with_selected(selected)
    });

    // Isolate per-item auto-settle state so settled drops only re-render the
    // settling item(s), not every unrelated sibling in the group.
    let settle_state = use_memo(move || -> ItemSettleState {
        let Some(generation) = current_settle_token(&dnd, joined) else {
            if let Some(last_target) = last_drop_target {
                last_target.clear();
            }
            return ItemSettleState::IDLE;
        };
        let matches_settle_group = last_drop_target
            .and_then(|lt| lt.group_for(generation))
            .is_none_or(|g| g == group.id);
        if !matches_settle_group {
            return ItemSettleState::IDLE;
        }
        let id_ref = item_id_sig.read();
        dnd.with_payload(|p| {
            p.map_or(ItemSettleState::IDLE, |p| {
                let is_primary = p.item == *id_ref;
                let auto_settling = is_primary || p.carries(&*id_ref);
                ItemSettleState {
                    auto_settling,
                    primary_settle_token: is_primary.then_some(generation),
                }
            })
        })
    });
    let ItemSettleState {
        auto_settling,
        primary_settle_token,
    } = settle_state();

    // Retarget settle when an already-mounted item becomes the landing target
    // (same-group reorder); `onmounted` handles freshly mounted cross-group moves.
    use_effect(use_reactive!(|primary_settle_token| {
        if let Some(generation) = primary_settle_token {
            if let Some(mounted) = mounted_node
                .try_read()
                .while_alive()
                .and_then(|m| m.clone())
            {
                retarget_settle_node(dnd, joined, generation, mounted);
            }
        }
    }));

    let on_drag_start = use_callback(move |()| group.preview.tracker.pick_up());
    let payload = SortablePayload::new(group.id, id, position);
    let mut drag_opts = DraggableOptions::new(payload)
        .with_zone(group.zone)
        .with_disabled(disabled)
        .with_activation(activation)
        .with_touch(touch)
        .with_as_tag(as_tag)
        .with_on_click((has_selection || has_caller_click).then_some(composed_click))
        .with_on_drag_start(on_drag_start)
        .with_payload_resolver(payload_resolver);
    if custom_role.is_some() {
        drag_opts = drag_opts.with_role(None);
    }
    if let Some(drag_label) = label {
        drag_opts = drag_opts.with_label(drag_label);
    }
    let drag_attrs = use_draggable_attrs(drag_opts);
    // Provided by `use_draggable_attrs` on this scope; the press guard below
    // must spend a handle's activation token the same way the draggable does.
    let activator = try_use_context::<ActivatorContext>();

    // Isolate per-item displacement so a target change re-renders only the
    // items whose offset changed.
    let item_offset = use_memo(move || -> Option<Point> {
        if !*group.live_preview.read() || !dnd.dragging() {
            return None;
        }
        let id_ref = item_id_sig.read();
        let active_in_group = dnd.with_payload(|p| {
            p.is_some_and(|p| p.group == group.id && p.item != *id_ref && !p.carries(&*id_ref))
        });
        if !active_in_group {
            return None;
        }
        let offsets = group.preview.offsets.read();
        Some(
            offsets
                .0
                .get(&*id_ref)
                .copied()
                .filter(|p| p.is_finite())
                .unwrap_or_default(),
        )
    });

    // The dragged item's own preview, isolated so only it re-renders per move.
    let source_motion = use_memo(move || -> SourceMotion {
        let preview = *group.source_preview.read();
        if preview == SourcePreview::Stay || !dnd.dragging() {
            return SourceMotion::Stay;
        }
        // A keyboard drag has no pointer to follow and draws no overlay.
        let preview = if dnd.mode().is_pointer() {
            preview
        } else {
            SourcePreview::Slot
        };
        let id_ref = item_id_sig.read();
        let is_source =
            dnd.with_payload(|p| p.is_some_and(|p| p.group == group.id && p.item == *id_ref));
        if !is_source {
            return SourceMotion::Stay;
        }
        match preview {
            SourcePreview::Stay => SourceMotion::Stay,
            SourcePreview::Hide => SourceMotion::Hide,
            SourcePreview::Follow => {
                let pointer = crate::core::hooks::zone_pointer(&dnd, joined);
                group
                    .preview
                    .tracker
                    .follow(&id_ref, pointer, dnd.grab())
                    .map_or(SourceMotion::Stay, |offset| SourceMotion::Follow { offset })
            }
            SourcePreview::Slot => {
                let offset = group
                    .preview
                    .offsets
                    .read()
                    .0
                    .get(&*id_ref)
                    .copied()
                    .filter(|p| p.is_finite())
                    .unwrap_or_default();
                SourceMotion::Slot { offset }
            }
        }
    });

    let in_group_drag = use_memo(move || {
        dnd.dragging() && dnd.with_payload(|p| p.is_some_and(|p| p.group == group.id))
    });

    // Slot targeting marks the item whose slot the drop takes.
    let is_drop_target = use_memo(move || {
        *group.targeting.read() == SortTargeting::Slot
            && group
                .preview
                .target_slot()
                .is_some_and(|index| group.preview.tracker.holds_slot(index, &item_id_sig.read()))
    });

    let transition_ms = duration_ms(*group.transition.read());
    let live_preview_transform = if !drag_attrs.dragging {
        item_offset().map(|offset| LivePreviewOffset {
            offset,
            transition_ms,
        })
    } else {
        None
    };

    // `dioxus-web` updates `style` incrementally via `setProperty` without removing omitted
    // properties, so every preview part explicitly resets once when it ends.
    let prev_displaced = *was_displaced.peek();
    let motion_style = match live_preview_transform {
        Some(active) => {
            if !prev_displaced {
                was_displaced.set(true);
            }
            LivePreviewStyle::Active(active)
        }
        None if prev_displaced => {
            was_displaced.set(false);
            LivePreviewStyle::Reset
        }
        None => LivePreviewStyle::Unchanged,
    };

    let source_motion = source_motion();
    let prev_raised = *was_raised.peek();
    let raised = match source_motion {
        SourceMotion::Follow { offset } => Some(Lift::Raised {
            offset,
            transition_ms: None,
        }),
        SourceMotion::Slot { offset } => Some(Lift::Raised {
            offset,
            transition_ms: Some(transition_ms),
        }),
        SourceMotion::Stay | SourceMotion::Hide => None,
    };
    let lift = match raised {
        Some(lift) => {
            if !prev_raised {
                was_raised.set(true);
            }
            lift
        }
        None if prev_raised => {
            was_raised.set(false);
            Lift::Reset
        }
        None => Lift::Unchanged,
    };
    let prev_hidden = *was_hidden.peek();
    let fade = match source_motion {
        SourceMotion::Hide => {
            if !prev_hidden {
                was_hidden.set(true);
            }
            Fade::Hidden
        }
        SourceMotion::Stay | SourceMotion::Follow { .. } | SourceMotion::Slot { .. }
            if prev_hidden =>
        {
            was_hidden.set(false);
            Fade::Reset
        }
        SourceMotion::Stay | SourceMotion::Follow { .. } | SourceMotion::Slot { .. } => {
            Fade::Unchanged
        }
    };

    let prev_settling = *was_settling.peek();
    let visibility_override = if auto_settling {
        if !prev_settling {
            was_settling.set(true);
        }
        SettleVisibility::Hidden
    } else if prev_settling {
        was_settling.set(false);
        SettleVisibility::Inherit
    } else {
        SettleVisibility::Unchanged
    };

    let applied_offset = match lift {
        Lift::Raised { offset, .. } => Some(offset),
        Lift::Reset | Lift::Unchanged => match motion_style {
            LivePreviewStyle::Active(LivePreviewOffset { offset, .. }) => Some(offset),
            LivePreviewStyle::Reset | LivePreviewStyle::Unchanged => None,
        },
    };
    if let Some(mut offsets) = group.applied_offsets.try_write().while_alive() {
        if let Some(key) = item_id_sig.try_peek().while_alive() {
            match applied_offset {
                Some(offset) if offset.is_finite() => {
                    offsets.insert(key.clone(), offset);
                }
                _ => {
                    offsets.remove(&*key);
                }
            }
        }
    }

    let easing = group.easing.read().clone();
    let item_style = ItemStyle {
        surface: if uses_handle {
            ""
        } else {
            drag_attrs.base_style()
        },
        surface_props: if uses_handle {
            &[]
        } else {
            DRAGGABLE_INVARIANT_STYLE_PROPS
        },
        visibility: visibility_override,
        motion: motion_style,
        lift,
        fade,
        easing: &easing,
    };
    let style_attr = if item_style.at_rest() && attributes.is_empty() {
        Attribute::new("style", item_style.surface, None, false)
    } else {
        let (functional, props) = item_style.functional();
        let style = if attributes.is_empty() {
            functional
        } else {
            merge_style_invariant_last(&mut attributes, &functional, &props)
        };
        Attribute::new("style", style, None, false)
    };
    let animates = motion_style.is_active()
        || matches!(
            lift,
            Lift::Raised {
                transition_ms: Some(_),
                ..
            }
        );

    let aux = drag_attrs.aux_for_tag(as_tag);
    let zone_id = drop_attrs.zone_id;
    let drag_on_mounted = drag_attrs.on_mounted_callback();
    let mut merged_attrs = drag_attrs.attrs_without_mounted_or_style();
    if let Some(dioxus::core::AttributeValue::Listener(caller_listener)) = caller_onclick {
        if let Some(slot) = merged_attrs.iter_mut().find(|attr| attr.name == "onclick") {
            if let dioxus::core::AttributeValue::Listener(drag_listener) = slot.value.clone() {
                let allowed = click_allowed.clone();
                slot.value = dioxus::core::AttributeValue::listener(
                    move |evt: Event<dioxus::html::PlatformEventData>| {
                        allowed.set(false);
                        let raw = evt.clone().into_any();
                        drag_listener.call(evt.into_any());
                        if allowed.replace(false) {
                            caller_listener.call(raw);
                        }
                    },
                );
            }
        }
    }
    // One gesture per provider: another item's press never takes over a drag
    // in flight. A press that may start one re-measures the group at rest, so
    // async renderers have clean slots by pickup.
    if let Some(slot) = merged_attrs
        .iter_mut()
        .find(|attr| attr.name == "onpointerdown")
    {
        if let dioxus::core::AttributeValue::Listener(drag_listener) = slot.value.clone() {
            let drag_id = drag_attrs.drag_id;
            let tracks_drags = *group.live_preview.peek()
                || *group.targeting.peek() == SortTargeting::Slot
                || *group.source_preview.peek() == SourcePreview::Follow;
            slot.value = dioxus::core::AttributeValue::listener(
                move |evt: Event<dioxus::html::PlatformEventData>| {
                    if dnd.dragging_peek() {
                        if dnd.drag_id_peek() != Some(drag_id) {
                            // A grip pressed here armed this item; disarm it so
                            // a later surface press cannot ride that token.
                            if let Some(mut activator) = activator {
                                activator.pending.set(PendingActivation::None);
                            }
                            return;
                        }
                    } else if tracks_drags {
                        registry.refresh_rects();
                    }
                    drag_listener.call(evt.into_any());
                },
            );
        }
    }
    if let Some(role) = custom_role {
        set_or_push_attr(&mut merged_attrs, Attribute::new("role", role, None, false));
    }
    if let Some(tabindex) = custom_tabindex {
        set_or_push_attr(
            &mut merged_attrs,
            Attribute::new("tabindex", tabindex, None, false),
        );
    }
    drop_attrs.push_data_attrs(&mut merged_attrs);
    // Slot targeting ignores edges for drags within the group (they still
    // place drags arriving from another group), so it does not show them.
    if targeting == SortTargeting::Slot && in_group_drag() {
        merged_attrs.retain(|attr| attr.name != "data-edge");
    }
    merged_attrs.push(Attribute::new("data-sortable-item", "true", None, false));
    if is_selected {
        merged_attrs.push(Attribute::new("data-selected", "true", None, false));
    }
    if auto_settling {
        merged_attrs.push(Attribute::new("data-settling", "true", None, false));
    }
    if animates {
        merged_attrs.push(Attribute::new("data-dnd-motion", "true", None, false));
    }
    if is_drop_target() {
        merged_attrs.push(Attribute::new("data-drop-target", "true", None, false));
    }
    merged_attrs.push(style_attr);
    merged_attrs.push(crate::core::components::event_attr(
        "onmounted",
        move |evt: Event<MountedData>| {
            let mounted: Rc<MountedData> = evt.data();
            drop_attrs.on_mounted(mounted.clone());
            drag_on_mounted.call(mounted.clone());
            mounted_node.set(Some(mounted.clone()));
            if let Some(generation) = peek_settle_token(&dnd, joined) {
                let matches_group = last_drop_target
                    .and_then(|lt| lt.group_for(generation))
                    .is_none_or(|g| g == group.id);
                let is_primary = matches_group
                    && item_id_sig
                        .try_peek()
                        .while_alive()
                        .is_some_and(|mounted_id| {
                            dnd.with_payload_peek(|p| p.is_some_and(|p| p.item == *mounted_id))
                        });
                if is_primary {
                    retarget_settle_node(dnd, joined, generation, mounted);
                }
            }
        },
    ));
    merged_attrs.extend(attributes);
    merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));

    render_element_tag!(
        as_tag,
        ..merged_attrs,
        ProvideParentZone { zone_id, {children} }
        {aux}
    )
}
