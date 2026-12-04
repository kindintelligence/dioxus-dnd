//! The sortable components: `SortableProvider` owns one drag context for a
//! key type; each `SortableGroup` registers as a drop zone and owns its
//! preview (`GroupContext`); each `SortableItem` is both a `Draggable` and a
//! drop zone inside its group. The one way in for apps is these components
//! (or `SortableCollection`); groups report drops as `ReorderEvent`s and never
//! mutate the caller's data.

use crate::core::access::TryAccess;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::rc::Rc;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::components::{
    current_settle_token, duration_ms, merge_style_invariant_last, peek_settle_token,
    protect_attributes, render_element_tag, retarget_settle_node, set_or_push_attr, FlatDropZone,
    DRAGGABLE_INVARIANT_STYLE_PROPS, DRAGGABLE_PROTECTED_ATTRS,
};
use crate::core::{
    use_draggable_attrs, use_drop_zone_attrs, use_joined_window, use_zone_id, use_zone_registry,
    ActivationPolicy, Direction, DndContext, DndEvent, DndProvider, DragModifier, DragOverlay,
    DragSnapshot, DraggableOptions, DropOutcome, DropQuery, DropZoneOptions, ElementTag,
    ParentZone, Point, ReleasePolicy, SettleConfig, TouchSense, ZoneId,
};
use crate::multiselect::Selection;

use super::preview::{
    compute_selected_batch_from_items, pointer_over_selected_peer, use_projected_offsets,
    GroupContext, LastDropTargetGroup, LivePreviewOffset, PreviewInputs, SelectedBatch,
    SelectedSet,
};
use super::types::{
    item_drop_placement, DropPlacement, ItemSettleState, ItemSlot, LivePreviewStyle, MountedItem,
    ReorderEvent, Revision, SettleVisibility, SortStrategy, SortableGroupId, SortableKey,
    SortablePayload,
};

pub(super) fn checked_render_keys<K, F>(items: &[K], mut render_key: F) -> Vec<String>
where
    K: Clone + Eq + Hash,
    F: FnMut(K) -> String,
{
    let mut ids = HashSet::with_capacity(items.len());
    for item in items {
        assert!(
            ids.insert(item),
            "SortableCollection item ids must be unique"
        );
    }
    let rendered: Vec<String> = items.iter().cloned().map(&mut render_key).collect();
    let mut keys = HashSet::with_capacity(rendered.len());
    for key in &rendered {
        assert!(
            keys.insert(key.as_str()),
            "SortableCollection render keys must be unique"
        );
    }
    rendered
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
    use_hook(try_consume_context)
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
    "data-selected",
    "data-settling",
    "data-dnd-motion",
    "data-active",
    "data-over",
    "data-rejected",
    "data-edge",
];

const SORTABLE_ITEM_SETTLE_STYLE_PROPS: &[&str] = &[
    "touch-action",
    "user-select",
    "-webkit-user-select",
    "-webkit-touch-callout",
    "visibility",
];

const SORTABLE_ITEM_MOTION_STYLE_PROPS: &[&str] = &[
    "touch-action",
    "user-select",
    "-webkit-user-select",
    "-webkit-touch-callout",
    "transform",
    "transition",
];

const SORTABLE_ITEM_MOTION_SETTLE_STYLE_PROPS: &[&str] = &[
    "touch-action",
    "user-select",
    "-webkit-user-select",
    "-webkit-touch-callout",
    "visibility",
    "transform",
    "transition",
];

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
) -> Element {
    let _ = phantom;
    rsx! {
        crate::a11y::LiveRegion::<SortablePayload<K>> {}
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
    /// Defaults to `false` so existing apps with an explicit live region do not duplicate it.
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
    accepts: Option<Callback<SortablePayload<K>, bool>>,
    /// Collision priority for overlapping or competing groups (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// Optional multi-select state shared across one or more sortable groups.
    #[props(default)]
    selection: Option<Selection<K>>,
    /// Opt-in live layout preview translating displaced non-dragged items mid-drag.
    #[props(default)]
    live_preview: bool,
    /// Transition duration for `live_preview` item shifts (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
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
    accepts: Option<Callback<SortablePayload<K>, bool>>,
    priority: i32,
    selection: Option<Selection<K>>,
    live_preview: bool,
    transition: Duration,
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
    let live_preview_state = use_synced_signal(live_preview);
    let transition_state = use_synced_signal(transition);
    let mounted_items = use_hook(|| CopyValue::new(HashMap::<K, MountedItem>::new()));
    let mounted_rev = use_hook(|| CopyValue::new(Revision::default()));
    let mut batch_mounted_rev = use_hook(|| CopyValue::new(Revision::default()));
    let positions_rev = use_signal(Revision::default);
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

    let projected_offsets = use_projected_offsets(PreviewInputs {
        group_id,
        zone,
        dnd,
        joined,
        registry,
        strategy: strategy_state,
        live_preview: live_preview_state,
        mounted_items,
        mounted_rev,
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
        projected_offsets,
        mounted_items,
        mounted_rev,
        batch_mounted_rev,
        positions_rev,
    });

    let accepts_query = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        if let Some(cb) = *accepts_state.peek() {
            if !cb.call(query.payload.clone()) {
                return false;
            }
        }
        if query.mode.is_pointer() && query.payload.selected.len() > 1 && dnd.dragging_peek() {
            let pointer = crate::core::hooks::zone_pointer_peek(&dnd, joined);
            if pointer_over_selected_peer(
                &mounted_items,
                &registry,
                &query.payload.selected,
                pointer,
            ) {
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
            accepts_query: Some(accepts_query),
            priority,
            as_tag,
            on_drop: move |outcome: DropOutcome<SortablePayload<K>>| {
                let active = outcome.payload;
                if outcome.mode.is_pointer()
                    && pointer_over_selected_peer(
                        &mounted_items,
                        &registry,
                        &active.selected,
                        outcome.client,
                    )
                {
                    return;
                }
                if let Some(last_target) = last_drop_target {
                    last_target.record(peek_settle_token(&dnd, joined), group_id);
                }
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
    #[props(default)] accepts: Option<Callback<SortablePayload<K>, bool>>,
    /// Collision priority for overlapping or competing groups (higher wins; default `0`).
    #[props(default)]
    priority: i32,
    /// Optional multi-select state shared across one or more sortable groups.
    #[props(default)]
    selection: Option<Selection<K>>,
    /// Opt-in live layout preview translating displaced non-dragged items mid-drag.
    #[props(default)]
    live_preview: bool,
    /// Transition duration for `live_preview` item shifts (defaults to `200ms`).
    #[props(default = Duration::from_millis(200))]
    transition: Duration,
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
        if let Some(mut sel) = *group.selection.peek() {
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
    let activation = group.activation.read().clone().unwrap_or_default();
    let accepts_query = use_callback(move |query: DropQuery<SortablePayload<K>>| {
        if let Some(cb) = *group.accepts.peek() {
            if !cb.call(query.payload.clone()) {
                return false;
            }
        }
        let target = item_id_sig.peek();
        if query.payload.selected.len() > 1 && query.payload.selected.contains(&*target) {
            return false;
        }
        query.mode.is_pointer() || query.payload.group != group.id || query.payload.item != *target
    });
    let on_drop = use_callback(move |outcome: DropOutcome<SortablePayload<K>>| {
        let active = outcome.payload;
        let target = item_id_sig.peek().clone();
        if (active.group == group.id && active.item == target)
            || (active.selected.len() > 1 && active.selected.contains(&target))
            || (outcome.mode.is_pointer()
                && pointer_over_selected_peer(
                    &group.mounted_items,
                    &registry,
                    &active.selected,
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
        .with_accepts_query(accepts_query);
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
                let auto_settling = is_primary || p.selected.contains(&*id_ref);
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

    let payload = SortablePayload::new(group.id, id, position);
    let mut drag_opts = DraggableOptions::new(payload)
        .with_zone(group.zone)
        .with_disabled(disabled)
        .with_activation(activation)
        .with_touch(touch)
        .with_as_tag(as_tag)
        .with_on_click((has_selection || has_caller_click).then_some(composed_click))
        .with_payload_resolver(payload_resolver);
    if custom_role.is_some() {
        drag_opts = drag_opts.with_role(None);
    }
    if let Some(drag_label) = label {
        drag_opts = drag_opts.with_label(drag_label);
    }
    let drag_attrs = use_draggable_attrs(drag_opts);

    // Isolate per-item displacement so crossing one slot boundary only re-renders
    // the 1-2 items whose offset actually changed.
    let item_offset = use_memo(move || -> Option<Point> {
        if !*group.live_preview.read() || !dnd.dragging() {
            return None;
        }
        let id_ref = item_id_sig.read();
        let active_in_group = dnd.with_payload(|p| {
            p.is_some_and(|p| {
                p.group == group.id && p.item != *id_ref && !p.selected.contains(&*id_ref)
            })
        });
        if !active_in_group {
            return None;
        }
        let offsets = group.projected_offsets.read();
        Some(
            offsets
                .0
                .get(&*id_ref)
                .copied()
                .filter(|p| p.is_finite())
                .unwrap_or_default(),
        )
    });

    let live_preview_transform = if !drag_attrs.dragging {
        item_offset().map(|offset| LivePreviewOffset {
            offset,
            transition_ms: duration_ms(*group.transition.read()),
        })
    } else {
        None
    };

    // `dioxus-web` updates `style` incrementally via `setProperty` without removing omitted
    // properties, so items leaving `live_preview` must explicitly reset `transform`/`transition`.
    let prev_displaced = was_displaced.try_read().is_ok_and(|v| *v);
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

    let prev_settling = was_settling.try_read().is_ok_and(|v| *v);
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

    let style_attr = match (motion_style, visibility_override.css_decl()) {
        (LivePreviewStyle::Unchanged, None) if attributes.is_empty() => {
            Attribute::new("style", drag_attrs.base_style(), None, false)
        }
        (LivePreviewStyle::Unchanged, None) => Attribute::new(
            "style",
            merge_style_invariant_last(
                &mut attributes,
                drag_attrs.base_style(),
                DRAGGABLE_INVARIANT_STYLE_PROPS,
            ),
            None,
            false,
        ),
        (motion, vis_decl) => {
            let mut functional_style = String::with_capacity(160);
            functional_style.push_str(drag_attrs.base_style());
            if let Some(vis) = vis_decl {
                functional_style.push_str(vis);
            }
            match motion {
                LivePreviewStyle::Active(LivePreviewOffset {
                    offset,
                    transition_ms,
                }) => {
                    let _ = std::fmt::Write::write_fmt(
                        &mut functional_style,
                        format_args!(
                            " transform: translate3d({}px, {}px, 0); transition: transform {transition_ms}ms ease;",
                            offset.x, offset.y
                        ),
                    );
                }
                LivePreviewStyle::Reset => {
                    functional_style.push_str(" transform: none; transition: none;");
                }
                LivePreviewStyle::Unchanged => {}
            }
            let style = if attributes.is_empty() {
                functional_style
            } else {
                let invariant_props = match (
                    motion.overrides_motion(),
                    visibility_override.overrides_visibility(),
                ) {
                    (true, true) => SORTABLE_ITEM_MOTION_SETTLE_STYLE_PROPS,
                    (true, false) => SORTABLE_ITEM_MOTION_STYLE_PROPS,
                    (false, true) => SORTABLE_ITEM_SETTLE_STYLE_PROPS,
                    (false, false) => DRAGGABLE_INVARIANT_STYLE_PROPS,
                };
                merge_style_invariant_last(&mut attributes, &functional_style, invariant_props)
            };
            Attribute::new("style", style, None, false)
        }
    };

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
    merged_attrs.push(Attribute::new("data-sortable-item", "true", None, false));
    if is_selected {
        merged_attrs.push(Attribute::new("data-selected", "true", None, false));
    }
    if auto_settling {
        merged_attrs.push(Attribute::new("data-settling", "true", None, false));
    }
    if motion_style.is_active() {
        merged_attrs.push(Attribute::new("data-dnd-motion", "true", None, false));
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
