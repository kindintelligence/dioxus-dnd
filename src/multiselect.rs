#![doc = include_str!("../docs/api/multiselect.md")]

use std::fmt;

use dioxus::prelude::*;

use crate::core::{
    use_dnd, ActivationPolicy, DragCompletion, Draggable, DropEffect, TouchSense, ZoneId,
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

/// Selection state for keys of type `K`. Cheap to copy.
pub struct Selection<K: Clone + PartialEq + 'static> {
    items: Signal<Vec<K>>,
    anchor: Option<Signal<Option<K>>>,
}

impl<K: Clone + PartialEq + 'static> Copy for Selection<K> {}
impl<K: Clone + PartialEq + 'static> Clone for Selection<K> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<K: Clone + PartialEq + 'static> PartialEq for Selection<K> {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items && self.anchor == other.anchor
    }
}
impl<K: Clone + PartialEq + 'static> fmt::Debug for Selection<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let len = self.items.try_peek().ok().map(|items| items.len());
        f.debug_struct("Selection")
            .field("len", &len)
            .field("has_anchor", &self.anchor.is_some())
            .finish()
    }
}

impl<K: Clone + PartialEq + 'static> Selection<K> {
    /// Wrap an existing item signal without hook state (safe outside renders).
    /// Range operations anchor on the first selected item; use
    /// [`use_selection_from_signal`] or [`Self::from_signals`] for an independent anchor.
    #[must_use]
    pub fn from_signal(items: Signal<Vec<K>>) -> Self {
        Self {
            items,
            anchor: None,
        }
    }

    /// Non-hook constructor wrapping externally owned item and range-anchor signals.
    #[must_use]
    pub fn from_signals(items: Signal<Vec<K>>, anchor: Signal<Option<K>>) -> Self {
        Self {
            items,
            anchor: Some(anchor),
        }
    }

    /// Is `key` currently selected?
    #[must_use]
    pub fn is_selected(&self, key: &K) -> bool {
        self.items.read().contains(key)
    }

    /// Replace the selection with just `key`.
    pub fn select_only(&mut self, key: K) {
        self.items.set(vec![key.clone()]);
        if let Some(mut anchor) = self.anchor {
            anchor.set(Some(key));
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
        if let Some(mut anchor) = self.anchor {
            anchor.set(Some(key));
        }
    }

    /// Clear the selection.
    pub fn clear(&mut self) {
        if !self.items.peek().is_empty() {
            self.items.write().clear();
        }
        if let Some(mut anchor) = self.anchor {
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
        let anchor = self
            .anchor
            .and_then(|anchor| anchor.peek().clone())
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
                let mut selected = self.items.write();
                for item in range {
                    if !selected.contains(item) {
                        selected.push(item.clone());
                    }
                }
            }
            RangeMode::Replace => {
                self.items.set(range.to_vec());
            }
        }
        if let Some(mut anchor_state) = self.anchor {
            anchor_state.set(Some(anchor));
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
                if let Some(mut anchor) = self.anchor {
                    let anchor_valid = anchor.peek().as_ref().is_some_and(|a| ordered.contains(a));
                    if !anchor_valid {
                        anchor.set(Some(ordered[current].clone()));
                    }
                } else {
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
pub fn use_selection_from_signal<K: Clone + PartialEq + 'static>(
    items: Signal<Vec<K>>,
) -> Selection<K> {
    Selection::from_signals(items, use_signal(|| None))
}

/// Create selection state owned by this component.
#[must_use]
pub fn use_selection<K: Clone + PartialEq + 'static>() -> Selection<K> {
    Selection {
        items: use_signal(Vec::new),
        anchor: Some(use_signal(|| None)),
    }
}

use std::ops::Deref;
use std::rc::Rc;

/// Shared, cheaply cloneable visual item order for the `ordered` prop of [`SelectableDraggable`].
///
/// Cloning is `O(1)` (reference-count bump) and equality short-circuits on pointer
/// identity so passing the same order to every row avoids `O(N^2)` work.
#[derive(Debug)]
pub struct SelectionOrder<K>(Rc<[K]>);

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
pub fn SelectableDraggable<K: Clone + PartialEq + 'static>(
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
    /// Touch activation policy forwarded to [`Draggable`].
    #[props(default)]
    touch: TouchSense,
    /// Composable activation policy (defaults to 8 px surface distance).
    #[props(default)]
    activation: ActivationPolicy,
    /// Label for screen-reader announcements.
    #[props(default)]
    label: Option<String>,
    /// Fired when the drag ends with a [`DragCompletion`].
    #[props(default)]
    on_drag_end: Option<EventHandler<DragCompletion>>,
    #[props(extends = div, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let _ = use_dnd::<Vec<K>>(); // fail fast with a clear panic if unprovided
    let selected = selection.is_selected(&item);
    let payload = if selected {
        selection.items()
    } else {
        vec![item.clone()]
    };
    let click_key = item.clone();
    let mut selection = selection;
    // Draggable suppresses the post-drag click, so onclick won't collapse the selection.
    let mut attributes = attributes;
    crate::core::components::protect_attributes(&mut attributes, &["data-selected", "onclick"]);

    rsx! {
        div {
            "data-selected": if selected { "true" },
            onclick: move |evt: MouseEvent| {
                if let Some(ordered) = ordered.as_deref() {
                    selection.click_in_order(click_key.clone(), evt.modifiers(), ordered);
                } else {
                    selection.click(click_key.clone(), evt.modifiers());
                }
            },
            ..attributes,
            Draggable::<Vec<K>> {
                payload,
                zone,
                effect,
                disabled,
                touch,
                activation,
                label,
                on_drag_end,
                div { {children} }
            }
        }
    }
}

/// A "N items" badge for the drag ghost. Render inside
/// `DragOverlay::<Vec<K>>`; shows the size of the payload being dragged.
#[component]
pub fn SelectionCount<K: Clone + PartialEq + 'static>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<K>,
    #[props(extends = span, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let _ = phantom;
    let dnd = use_dnd::<Vec<K>>();
    let strings = crate::core::use_dnd_strings();
    let n = dnd.payload().map(|p| p.len()).unwrap_or(0);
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
}
