#![doc = include_str!("../docs/api/accessibility.md")]

use dioxus::prelude::*;

use crate::core::components::render_element_tag;
use crate::core::{use_dnd, DndPayload, ElementTag};

/// Visually hidden, so it stays in the accessibility tree.
const VISUALLY_HIDDEN: &str = "position: absolute; width: 1px; height: 1px; padding: 0; \
                               margin: -1px; overflow: hidden; clip: rect(0 0 0 0); \
                               white-space: nowrap; border: 0;";

/// Visually-hidden `aria-live="polite"` region voicing drag announcements.
#[component]
pub fn LiveRegion<T: DndPayload>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<T>,
    /// Element to render (defaults to [`ElementTag::Div`]); use
    /// [`ElementTag::Span`] where only phrasing content fits.
    #[props(default)]
    as_tag: ElementTag,
) -> Element {
    let _ = phantom;
    let dnd = use_dnd::<T>();
    let text = dnd.announcement();

    render_element_tag!(as_tag, {
        aria_live: "polite",
        aria_atomic: "true",
        role: "status",
        style: VISUALLY_HIDDEN,
        {text}
    })
}

#[must_use]
pub(crate) fn is_activation_key(key: &Key) -> bool {
    matches!(key, Key::Named(NamedKey::Enter)) || matches!(key, Key::Character(c) if c == " ")
}

#[must_use]
fn can_move_up(index: usize, total: usize) -> bool {
    index > 0 && index < total
}

#[must_use]
fn can_move_down(index: usize, total: usize) -> bool {
    index.checked_add(1).is_some_and(|next| next < total)
}

/// Headless move-up / move-down buttons for non-drag reordering.
///
/// Renders two ARIA-labeled buttons (`data-reorder="up" | "down"`), disabled at
/// the list edges, emitting [`crate::sortable::SortEvent`] via `on_sort`.
#[component]
pub fn ReorderButtons(
    /// This row's index.
    index: usize,
    /// Total number of rows.
    total: usize,
    /// Accessible name of the item, used in the button labels.
    #[props(default)]
    label: Option<String>,
    /// Fired with the same event shape as drag-reordering.
    on_sort: EventHandler<crate::sortable::SortEvent>,
    #[props(extends = span, extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let strings = crate::core::use_dnd_strings();
    let name = label.unwrap_or_else(|| (strings.row)(index.saturating_add(1)));
    let up_label = (strings.move_up)(&name);
    let down_label = (strings.move_down)(&name);
    let mut attributes = attributes;
    crate::core::components::protect_attributes(&mut attributes, &["onpointerdown", "onkeydown"]);

    rsx! {
        span {
            // Prevent an enclosing draggable row from capturing the pointer and swallowing clicks.
            onpointerdown: move |evt: PointerEvent| evt.stop_propagation(),
            // Prevent Enter/Space from bubbling to an enclosing Draggable and starting a keyboard drag.
            onkeydown: move |evt: KeyboardEvent| {
                if is_activation_key(&evt.key()) {
                    evt.stop_propagation();
                }
            },
            ..attributes,
            button {
                r#type: "button",
                "data-reorder": "up",
                aria_label: "{up_label}",
                disabled: !can_move_up(index, total),
                onclick: move |evt| {
                    evt.stop_propagation();
                    if can_move_up(index, total) {
                        on_sort.call(crate::sortable::SortEvent::new(index, index - 1));
                    }
                },
                "↑"
            }
            button {
                r#type: "button",
                "data-reorder": "down",
                aria_label: "{down_label}",
                disabled: !can_move_down(index, total),
                onclick: move |evt| {
                    evt.stop_propagation();
                    if can_move_down(index, total) {
                        on_sort.call(crate::sortable::SortEvent::new(
                            index,
                            index.saturating_add(1),
                        ));
                    }
                },
                "↓"
            }
        }
    }
}

/// Snaps `[data-dnd-motion]` elements under `prefers-reduced-motion: reduce`.
/// Uses `0.01ms` instead of `0` so `transitionend` still fires.
pub(crate) const REDUCED_MOTION_CSS: &str = "@media (prefers-reduced-motion: reduce) { \
     [data-dnd-motion] { transition-duration: 0.01ms !important; } }";

/// Context marker preventing nested animated components from duplicating the reduced-motion `<style>`.
#[derive(Clone, Copy)]
pub(crate) struct MotionCssProvided;

/// Emits one `<style>` with [`REDUCED_MOTION_CSS`] per subtree (returning `None`
/// for nested callers). Inline `display: none` beats app child selectors (e.g.
/// `.list > * { display: flex }`) that would otherwise reveal the `<style>` text.
pub(crate) fn use_reduced_motion_css() -> Option<Element> {
    let first = use_hook(|| {
        if try_consume_context::<MotionCssProvided>().is_none() {
            provide_context(MotionCssProvided);
            true
        } else {
            false
        }
    });
    first.then(|| {
        rsx! {
            style { style: "display: none;", {REDUCED_MOTION_CSS} }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::harness::TestDom;

    #[test]
    fn reorder_bounds_and_overflow_checks() {
        assert!(!can_move_up(0, 3));
        assert!(can_move_up(1, 3));
        assert!(can_move_up(2, 3));
        assert!(!can_move_up(3, 3));
        assert!(!can_move_up(1, 0));
        assert!(!can_move_up(usize::MAX, usize::MAX));

        assert!(can_move_down(0, 3));
        assert!(can_move_down(1, 3));
        assert!(!can_move_down(2, 3));
        assert!(!can_move_down(0, 0));
        assert!(!can_move_down(usize::MAX, usize::MAX));
    }

    #[test]
    fn activation_keys_match_enter_and_space_only() {
        assert!(is_activation_key(&Key::Named(NamedKey::Enter)));
        assert!(is_activation_key(&Key::Character(" ".into())));
        assert!(!is_activation_key(&Key::Named(NamedKey::Escape)));
        assert!(!is_activation_key(&Key::Named(NamedKey::ArrowDown)));
        assert!(!is_activation_key(&Key::Character("a".into())));
    }

    #[test]
    fn reorder_buttons_disable_both_when_out_of_bounds_or_max_index() {
        fn app() -> Element {
            rsx! {
                ReorderButtons { index: 5, total: 3, on_sort: move |_| {} }
                ReorderButtons { index: usize::MAX, total: usize::MAX, on_sort: move |_| {} }
            }
        }
        let mut dom = TestDom::new(app);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(dom.vdom());
        assert_eq!(
            html.matches("disabled=true").count() + html.matches("disabled=\"true\"").count(),
            4,
            "all four buttons should be disabled for out-of-bounds/usize::MAX indices: {html}"
        );
    }
}
