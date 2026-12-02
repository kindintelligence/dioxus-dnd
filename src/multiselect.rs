#![doc = include_str!("../docs/api/multiselect.md")]

use std::fmt;
use std::ops::Deref;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::core::components::{
    merge_style_invariant_last, protect_attributes, render_element_tag, set_or_push_attr,
    take_attribute, DRAGGABLE_INVARIANT_STYLE_PROPS, DRAGGABLE_PROTECTED_ATTRS,
};
use crate::core::{
    try_use_dnd, use_draggable_attrs, ActivationPolicy, DndPayload, DragCompletion,
    DraggableOptions, DropEffect, ElementTag, TouchSense, ZoneId,
};

/// Whether range selection replaces the current selection or adds to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum RangeMode {
    /// Replace the selection with the range.
    #[default]
    Replace,
    /// Add items in the range to the existing selection.
    Additive,
}

/// Whether keyboard range navigation moves the selection or extends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum KeyboardSelection {
    /// Move focus and replace selection with the newly focused item.
    #[default]
    Move,
    /// Extend selection from the current anchor to the newly focused item.
    Extend,
}

/// Result of calling [`Selection::select_range`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RangeSelectionOutcome {
    /// Selection was updated to cover the range.
    Updated,
    /// The current anchor was not present in `ordered`.
    MissingAnchor,
    /// The target key was not present in `ordered`.
    MissingTarget,
}

impl RangeSelectionOutcome {
    #[must_use]
    pub const fn is_updated(self) -> bool {
        matches!(self, Self::Updated)
    }
}

enum AnchorBacking<K: 'static> {
    ImplicitFirst,
    Tracked(Signal<Option<K>>),
}

impl<K: 'static> Copy for AnchorBacking<K> {}
impl<K: 'static> Clone for AnchorBacking<K> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K: 'static> PartialEq for AnchorBacking<K> {
    fn eq(&self, other: &Self) -> bool {
        match (*self, *other) {
            (Self::ImplicitFirst, Self::ImplicitFirst) => true,
            (Self::Tracked(a), Self::Tracked(b)) => a == b,
            _ => false,
        }
    }
}
impl<K: 'static> Eq for AnchorBacking<K> {}

/// Selection state for keys of type `K`. Cheap to copy.
pub struct Selection<K: DndPayload> {
    items: Signal<Vec<K>>,
    anchor: AnchorBacking<K>,
}

impl<K: DndPayload> Copy for Selection<K> {}
impl<K: DndPayload> Clone for Selection<K> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K: DndPayload> PartialEq for Selection<K> {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items && self.anchor == other.anchor
    }
}
impl<K: DndPayload> Eq for Selection<K> {}
impl<K: DndPayload> fmt::Debug for Selection<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let len = self.items.try_peek().ok().map(|items| items.len());
        f.debug_struct("Selection")
            .field("len", &len)
            .field(
                "has_anchor",
                &matches!(self.anchor, AnchorBacking::Tracked(_)),
            )
            .finish()
    }
}

impl<K: DndPayload> Selection<K> {
    /// Wrap an existing item signal without hook state (safe outside renders).
    /// Range operations anchor on the first selected item; use
    /// [`use_selection_from_signal`] or [`Self::from_signals`] for an independent anchor.
    #[must_use]
    pub const fn from_signal(items: Signal<Vec<K>>) -> Self {
        Self {
            items,
            anchor: AnchorBacking::ImplicitFirst,
        }
    }

    /// Non-hook constructor wrapping externally owned item and range-anchor signals.
    #[must_use]
    pub const fn from_signals(items: Signal<Vec<K>>, anchor: Signal<Option<K>>) -> Self {
        Self {
            items,
            anchor: AnchorBacking::Tracked(anchor),
        }
    }

    /// Is `key` currently selected?
    #[must_use]
    pub fn is_selected(&self, key: &K) -> bool {
        self.items.read().contains(key)
    }

    pub(crate) fn is_selected_peek(&self, key: &K) -> bool {
        self.items.try_peek().is_ok_and(|items| items.contains(key))
    }

    /// Replace the selection with just `key`.
    pub fn select_only(&mut self, key: K) {
        let items_changed = {
            let current = self.items.peek();
            current.len() != 1 || current[0] != key
        };
        if items_changed {
            self.items.set(vec![key.clone()]);
        }
        if let AnchorBacking::Tracked(mut anchor) = self.anchor {
            if anchor.peek().as_ref() != Some(&key) {
                anchor.set(Some(key));
            }
        }
    }

    /// Add or remove `key` (Ctrl/Cmd+click semantics), moving the range anchor
    /// to `key` either way.
    pub fn toggle(&mut self, key: K) {
        {
            let mut items = self.items.write();
            if let Some(ix) = items.iter().position(|k| *k == key) {
                items.remove(ix);
            } else {
                items.push(key.clone());
            }
        }
        if let AnchorBacking::Tracked(mut anchor) = self.anchor {
            if anchor.peek().as_ref() != Some(&key) {
                anchor.set(Some(key));
            }
        }
    }

    /// Clear the selection.
    pub fn clear(&mut self) {
        if !self.items.peek().is_empty() {
            self.items.write().clear();
        }
        if let AnchorBacking::Tracked(mut anchor) = self.anchor {
            if anchor.peek().is_some() {
                anchor.set(None);
            }
        }
    }

    /// Snapshot of the selected keys, in selection order.
    #[must_use]
    pub fn items(&self) -> Vec<K> {
        self.items.read().clone()
    }

    pub(crate) fn items_peek(&self) -> Vec<K> {
        self.items
            .try_peek()
            .map(|items| items.clone())
            .unwrap_or_default()
    }

    /// Number of selected keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.read().len()
    }

    /// Is nothing selected?
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.read().is_empty()
    }

    /// Apply the standard click convention: plain click selects only this
    /// key; a click with Ctrl or Cmd held toggles it.
    pub fn click(&mut self, key: K, modifiers: Modifiers) {
        if modifiers.contains(Modifiers::CONTROL) || modifiers.contains(Modifiers::META) {
            self.toggle(key);
        } else {
            self.select_only(key);
        }
    }

    /// Select the inclusive range from the current anchor to `to` in the
    /// caller's stable visual order.
    pub fn select_range(
        &mut self,
        ordered: &[K],
        to: &K,
        mode: RangeMode,
    ) -> RangeSelectionOutcome {
        let tracked_anchor = match self.anchor {
            AnchorBacking::Tracked(anchor) => anchor.peek().clone(),
            AnchorBacking::ImplicitFirst => None,
        };
        let anchor = tracked_anchor
            .or_else(|| self.items.peek().first().cloned())
            .unwrap_or_else(|| to.clone());
        let Some(from_index) = ordered.iter().position(|item| item == &anchor) else {
            return RangeSelectionOutcome::MissingAnchor;
        };
        let Some(to_index) = ordered.iter().position(|item| item == to) else {
            return RangeSelectionOutcome::MissingTarget;
        };
        let (start, end) = if from_index <= to_index {
            (from_index, to_index)
        } else {
            (to_index, from_index)
        };
        let range = &ordered[start..=end];
        match mode {
            RangeMode::Additive => {
                let has_missing = {
                    let current = self.items.peek();
                    range.iter().any(|item| !current.contains(item))
                };
                if has_missing {
                    let mut selected = self.items.write();
                    for item in range {
                        if !selected.contains(item) {
                            selected.push(item.clone());
                        }
                    }
                }
            }
            RangeMode::Replace => {
                let changed = self.items.peek().as_slice() != range;
                if changed {
                    self.items.set(range.to_vec());
                }
            }
        }
        if let AnchorBacking::Tracked(mut anchor_state) = self.anchor {
            if anchor_state.peek().as_ref() != Some(&anchor) {
                anchor_state.set(Some(anchor));
            }
        }
        RangeSelectionOutcome::Updated
    }

    /// Standard click behavior plus Shift-range selection.
    pub fn click_in_order(&mut self, key: K, modifiers: Modifiers, ordered: &[K]) {
        if modifiers.contains(Modifiers::SHIFT) {
            let mode =
                if modifiers.contains(Modifiers::CONTROL) || modifiers.contains(Modifiers::META) {
                    RangeMode::Additive
                } else {
                    RangeMode::Replace
                };
            if self.select_range(ordered, &key, mode).is_updated() {
                return;
            }
        }
        self.click(key, modifiers);
    }

    /// Move a keyboard focus index and optionally extend selection from the
    /// anchor. Returns the new index, clamped to the collection.
    pub fn keyboard_range(
        &mut self,
        ordered: &[K],
        current: usize,
        step: isize,
        mode: KeyboardSelection,
    ) -> Option<usize> {
        if ordered.is_empty() {
            return None;
        }
        let current = current.min(ordered.len() - 1);
        let next = current.saturating_add_signed(step).min(ordered.len() - 1);
        match mode {
            KeyboardSelection::Extend => {
                match self.anchor {
                    AnchorBacking::Tracked(mut anchor) => {
                        let anchor_valid =
                            anchor.peek().as_ref().is_some_and(|a| ordered.contains(a));
                        if !anchor_valid {
                            anchor.set(Some(ordered[current].clone()));
                        }
                    }
                    AnchorBacking::ImplicitFirst => {
                        let first_valid = self
                            .items
                            .peek()
                            .first()
                            .is_some_and(|a| ordered.contains(a));
                        if !first_valid {
                            // Without an anchor signal, seed items[0] so select_range derives current as the anchor.
                            self.items.set(vec![ordered[current].clone()]);
                        }
                    }
                }
                let _ = self.select_range(ordered, &ordered[next], RangeMode::Replace);
            }
            KeyboardSelection::Move => {
                self.select_only(ordered[next].clone());
            }
        }
        Some(next)
    }
}

/// Wrap an existing item signal with a range anchor owned by this component.
/// Call this unconditionally during render, like [`use_selection`].
#[must_use]
pub fn use_selection_from_signal<K: DndPayload>(items: Signal<Vec<K>>) -> Selection<K> {
    Selection::from_signals(items, use_signal(|| None))
}

/// Create selection state owned by this component.
#[must_use]
pub fn use_selection<K: DndPayload>() -> Selection<K> {
    Selection::from_signals(use_signal(Vec::new), use_signal(|| None))
}

/// Shared, cheaply cloneable visual item order for the `ordered` prop of [`SelectableDraggable`].
///
/// Cloning is `O(1)` (reference-count bump) and equality short-circuits on pointer
/// identity so passing the same order to every row avoids `O(N^2)` work.
#[derive(Debug)]
pub struct SelectionOrder<K>(Rc<[K]>);

impl<K> Default for SelectionOrder<K> {
    fn default() -> Self {
        Self(Rc::from([]))
    }
}

impl<K> SelectionOrder<K> {
    #[must_use]
    pub fn new(items: impl Into<Rc<[K]>>) -> Self {
        Self(items.into())
    }

    #[must_use]
    pub fn as_slice(&self) -> &[K] {
        &self.0
    }
}

impl<K> Clone for SelectionOrder<K> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<K: PartialEq> PartialEq for SelectionOrder<K> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl<K: Eq> Eq for SelectionOrder<K> {}

impl<K> Deref for SelectionOrder<K> {
    type Target = [K];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<K> AsRef<[K]> for SelectionOrder<K> {
    fn as_ref(&self) -> &[K] {
        &self.0
    }
}

impl<K> FromIterator<K> for SelectionOrder<K> {
    fn from_iter<I: IntoIterator<Item = K>>(iter: I) -> Self {
        Self(Rc::from_iter(iter))
    }
}

impl<K> From<Vec<K>> for SelectionOrder<K> {
    fn from(items: Vec<K>) -> Self {
        Self(Rc::from(items))
    }
}

impl<K: Clone> From<&[K]> for SelectionOrder<K> {
    fn from(items: &[K]) -> Self {
        Self(Rc::from(items))
    }
}

impl<K> From<Rc<[K]>> for SelectionOrder<K> {
    fn from(items: Rc<[K]>) -> Self {
        Self(items)
    }
}

/// Draggable item participating in a [`Selection`]. Requires a `DndProvider::<Vec<K>>` ancestor.
///
/// Click / Cmd+click / Ctrl+click update the selection (and Shift+click selects a
/// contiguous range when `ordered` is provided). Dragging a selected item picks up
/// the full selection, while dragging an unselected item picks up only itself.
/// Sets `data-selected="true"` when selected (omitted otherwise).
#[component]
pub fn SelectableDraggable<K: DndPayload>(
    /// This item's key.
    item: K,
    /// Shared selection state from [`use_selection`].
    selection: Selection<K>,
    /// Visual item order used for Shift+click range selection via [`Selection::click_in_order`].
    #[props(default, into)]
    ordered: Option<SelectionOrder<K>>,
    /// The zone this item lives in.
    #[props(default)]
    zone: Option<ZoneId>,
    /// Drop effect. Defaults to `Move`.
    #[props(default)]
    effect: DropEffect,
    /// Disables dragging when `true`.
    #[props(default)]
    disabled: bool,
    /// Touch activation policy forwarded to [`crate::core::Draggable`].
    #[props(default)]
    touch: TouchSense,
    /// Composable activation policy (defaults to 8 px surface distance).
    #[props(default)]
    activation: ActivationPolicy,
    /// Label for screen-reader announcements.
    #[props(default)]
    label: Option<String>,
    /// HTML element tag to render (defaults to [`ElementTag::Div`]).
    #[props(default)]
    as_tag: ElementTag,
    /// Fired when the drag ends with a [`DragCompletion`].
    #[props(default)]
    on_drag_end: Option<EventHandler<DragCompletion>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let item = Rc::new(item);
    let item_for_memo = Rc::clone(&item);
    let selected_memo = use_memo(use_reactive!(|(selection, item_for_memo)| {
        selection.is_selected(item_for_memo.as_ref())
    }));
    let selected = selected_memo();
    let resolver_item = Rc::clone(&item);
    let payload_resolver = use_callback(move |()| {
        if selection.is_selected_peek(resolver_item.as_ref()) {
            selection.items_peek()
        } else {
            vec![(*resolver_item).clone()]
        }
    });
    let click_key = Rc::clone(&item);
    let mut selection = selection;
    let on_select_click = use_callback(move |evt: MouseEvent| {
        let key = (*click_key).clone();
        if let Some(ordered) = ordered.as_deref() {
            selection.click_in_order(key, evt.modifiers(), ordered);
        } else {
            selection.click(key, evt.modifiers());
        }
    });

    let mut drag_opts = DraggableOptions::new(vec![(*item).clone()])
        .with_payload_resolver(payload_resolver)
        .with_zone(zone)
        .with_effect(effect)
        .with_disabled(disabled)
        .with_touch(touch)
        .with_activation(activation)
        .with_as_tag(as_tag)
        .with_on_click(on_select_click);
    if let Some(label) = label {
        drag_opts = drag_opts.with_label(label);
    }
    if let Some(on_drag_end) = on_drag_end {
        drag_opts = drag_opts.with_on_drag_end(on_drag_end);
    }
    let drag = use_draggable_attrs(drag_opts);

    let mut attributes = attributes;
    let custom_tabindex = take_attribute(&mut attributes, "tabindex");
    let custom_role = take_attribute(&mut attributes, "role");
    protect_attributes(&mut attributes, DRAGGABLE_PROTECTED_ATTRS);
    protect_attributes(&mut attributes, &["data-selected"]);
    let style = merge_style_invariant_last(
        &mut attributes,
        drag.base_style(),
        DRAGGABLE_INVARIANT_STYLE_PROPS,
    );

    let mut merged_attrs = drag.attrs_without_mounted_or_style();
    if let Some(tabindex) = custom_tabindex {
        set_or_push_attr(
            &mut merged_attrs,
            Attribute::new("tabindex", tabindex, None, false),
        );
    }
    if let Some(role) = custom_role {
        set_or_push_attr(&mut merged_attrs, Attribute::new("role", role, None, false));
    }
    if selected {
        merged_attrs.push(Attribute::new("data-selected", "true", None, false));
    }
    merged_attrs.push(Attribute::new("style", style, None, false));
    let on_mounted = drag.on_mounted_callback();
    merged_attrs.push(crate::core::components::event_attr(
        "onmounted",
        move |evt: Event<dioxus::html::MountedData>| {
            on_mounted.call(evt.data());
        },
    ));
    merged_attrs.extend(attributes);
    merged_attrs.sort_by_key(|attr| (attr.name, attr.namespace));
    let aux = drag.aux();

    render_element_tag!(as_tag, {
        ..merged_attrs,
        {children}
        {aux}
    })
}

/// A "N items" badge for the drag ghost. Render inside
/// `DragOverlay::<Vec<K>>` or `SortableOverlay::<K>`; shows the number of
/// items carried by the active drag.
#[component]
pub fn SelectionCount<K: DndPayload>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<K>,
    #[props(extends = span, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let _ = phantom;
    let vec_dnd = try_use_dnd::<Vec<K>>();
    let sortable_dnd = crate::sortable::try_use_sortable_dnd::<K>();
    let n = if let Some(dnd) = vec_dnd {
        dnd.with_payload(|p| p.map_or(0, Vec::len))
    } else if let Some(dnd) = sortable_dnd {
        dnd.with_payload(|p| p.map_or(0, |s| s.count()))
    } else {
        let ty = std::any::type_name::<K>();
        panic!(
            "SelectionCount::<{ty}>() called outside a `DndProvider<Vec<{ty}>>` or \
             `SortableProvider<{ty}>`. Wrap this component in `DndProvider::<Vec<{ty}>> {{ ... }}` \
             or `SortableProvider::<{ty}> {{ ... }}` — hooks run before a component's RSX returns, \
             so render `SelectionCount` inside a child component, `DragOverlay`, or `SortableOverlay`."
        );
    };
    let strings = crate::core::use_dnd_strings();
    let text = (strings.selection_count)(n);
    rsx! {
        span { ..attributes, "{text}" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctrl_click_anchor_probe() -> Element {
        let mut selection = use_selection::<u8>();
        let ordered = [1u8, 2, 3, 4, 5];
        selection.click_in_order(1, Modifiers::empty(), &ordered);
        selection.click_in_order(3, Modifiers::CONTROL, &ordered);
        assert_eq!(selection.items(), vec![1, 3]);
        selection.click_in_order(5, Modifiers::SHIFT, &ordered);
        assert_eq!(selection.items(), vec![3, 4, 5]);
        selection.click_in_order(4, Modifiers::CONTROL, &ordered);
        assert_eq!(selection.items(), vec![3, 5]);
        selection.click_in_order(2, Modifiers::SHIFT, &ordered);
        assert_eq!(selection.items(), vec![2, 3, 4]);
        assert_eq!(
            selection.select_range(&ordered, &99, RangeMode::Replace),
            RangeSelectionOutcome::MissingTarget
        );
        rsx! {}
    }

    #[test]
    fn ctrl_click_moves_the_range_anchor() {
        let mut dom = VirtualDom::new(ctrl_click_anchor_probe);
        dom.rebuild_in_place();
    }

    fn keyboard_range_stale_anchor_probe() -> Element {
        let mut selection = use_selection::<u8>();
        selection.select_only(1);
        let after_delete = [2u8, 3, 4];
        assert_eq!(
            selection.select_range(&after_delete, &3, RangeMode::Replace),
            RangeSelectionOutcome::MissingAnchor
        );
        let next = selection.keyboard_range(&after_delete, 0, 1, KeyboardSelection::Extend);
        assert_eq!(next, Some(1));
        assert_eq!(selection.items(), vec![2, 3]);

        let next = selection.keyboard_range(&after_delete, 1, 1, KeyboardSelection::Extend);
        assert_eq!(next, Some(2));
        assert_eq!(selection.items(), vec![2, 3, 4]);

        let raw = use_signal(|| vec![99u8]);
        let mut compat = Selection::from_signal(raw);
        let next = compat.keyboard_range(&after_delete, 0, 1, KeyboardSelection::Extend);
        assert_eq!(next, Some(1));
        assert_eq!(compat.items(), vec![2, 3]);
        rsx! {}
    }

    #[test]
    fn keyboard_range_reanchors_when_anchored_item_leaves_ordered() {
        let mut dom = VirtualDom::new(keyboard_range_stale_anchor_probe);
        dom.rebuild_in_place();
    }

    #[test]
    fn selectable_draggable_as_tag_and_selection_count_in_sortable_provider() {
        use crate::sortable::{
            SortableGroupId, SortableOverlay, SortablePayload, SortableProvider,
        };
        use crate::test::{drag_sim, rerender, DragSimProbe};

        #[derive(Clone, PartialEq)]
        struct Minimal(u32);

        fn sel_app() -> Element {
            let selection = use_selection::<Minimal>();
            rsx! {
                crate::core::DndProvider::<Vec<Minimal>> {
                    ul {
                        class: "sel-ul",
                        SelectableDraggable::<Minimal> {
                            item: Minimal(1),
                            selection,
                            as_tag: ElementTag::Li,
                            class: "sel-li",
                            "sel"
                        }
                    }
                }
            }
        }

        let mut sel_dom = VirtualDom::new(sel_app);
        sel_dom.rebuild_in_place();
        let sel_html = dioxus_ssr::render(&sel_dom);
        assert!(
            sel_html.contains(r#"<ul class="sel-ul"><li "#) && sel_html.contains(">sel</li></ul>"),
            "SelectableDraggable(Li) must render a single <li> without inner divs: {sel_html}"
        );
        assert!(!sel_html.contains(r#"role="button""#), "{sel_html}");

        const G: SortableGroupId = SortableGroupId::new(1);
        fn sortable_count_app() -> Element {
            rsx! {
                SortableProvider::<u32> {
                    DragSimProbe::<SortablePayload<u32>> {}
                    SortableOverlay::<u32> {
                        SelectionCount::<u32> {}
                    }
                }
            }
        }
        let mut sdom = VirtualDom::new(sortable_count_app);
        sdom.rebuild_in_place();
        let mut sim = drag_sim::<SortablePayload<u32>>();
        sim.pick_up(
            &sdom,
            SortablePayload::new(G, 1, 0).with_selected(vec![1, 2, 3]),
        );
        rerender(&mut sdom);
        let html = dioxus_ssr::render(&sdom);
        let expected = (crate::core::DndStrings::default().selection_count)(3);
        assert!(html.contains(&expected), "expected {expected:?} in: {html}");
        sim.cancel(&sdom);
    }

    #[test]
    fn selection_count_outside_providers_panics_mentioning_both_providers() {
        let mut dom = VirtualDom::new(|| rsx! {});
        dom.rebuild_in_place();
        let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            dom.in_scope(ScopeId::APP, || {
                let _ = SelectionCount(SelectionCountProps {
                    phantom: std::marker::PhantomData::<u32>,
                    attributes: Vec::new(),
                });
            });
        }))
        .expect_err("SelectionCount outside any provider must panic");
        let msg = err
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| err.downcast_ref::<&'static str>().copied())
            .unwrap_or("");
        assert!(
            msg.contains("DndProvider<Vec<u32>>") && msg.contains("SortableProvider<u32>"),
            "unexpected panic message: {msg}"
        );
    }
}
