#![doc = include_str!("../../../docs/api/drag-and-drop.md")]

use std::rc::Rc;
use std::time::Duration;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::state::DndContext;
use crate::core::types::{ElementTag, Rect, SettleGeneration};
use crate::core::world::JoinedWindow;

mod delivery;
mod draggable;
mod drop_zone;
mod handle;
mod overlay;
mod pointer;
mod provider;
mod release;

pub use draggable::{use_draggable_attrs, Draggable, DraggableAttrs, DraggableOptions};
pub use drop_zone::{
    use_drop_zone_attrs, BridgeDropZone, DropZone, DropZoneAttrs, DropZoneOptions, ParentZone,
    ZoneState,
};
pub(crate) use drop_zone::{use_parent_zone, FlatDropZone};
pub use handle::{DragHandle, NoDrag};
pub use overlay::{DragOverlay, SettleConfig, SettleSlot};
pub use provider::DndProvider;

/// Macro plumbing for [`crate::bridge_drop_zone!`].
#[doc(hidden)]
pub mod __private {
    pub use super::drop_zone::{use_parent_zone, BridgeParentZoneBoundary};
}

/// Render an HTML element selected by [`crate::core::ElementTag`] with arbitrary
/// attributes and children (unkeyed or keyed). Build attributes before invoking
/// so closures are not duplicated across tag arms.
macro_rules! render_element_tag {
    (@emit $tag:expr, $($body:tt)*) => {
        match $tag {
            $crate::core::ElementTag::Div => ::dioxus::prelude::rsx! { div { $($body)* } },
            $crate::core::ElementTag::Span => ::dioxus::prelude::rsx! { span { $($body)* } },
            $crate::core::ElementTag::Li => ::dioxus::prelude::rsx! { li { $($body)* } },
            $crate::core::ElementTag::Ul => ::dioxus::prelude::rsx! { ul { $($body)* } },
            $crate::core::ElementTag::Ol => ::dioxus::prelude::rsx! { ol { $($body)* } },
            $crate::core::ElementTag::Table => ::dioxus::prelude::rsx! { table { $($body)* } },
            $crate::core::ElementTag::Thead => ::dioxus::prelude::rsx! { thead { $($body)* } },
            $crate::core::ElementTag::Tbody => ::dioxus::prelude::rsx! { tbody { $($body)* } },
            $crate::core::ElementTag::Tfoot => ::dioxus::prelude::rsx! { tfoot { $($body)* } },
            $crate::core::ElementTag::Tr => ::dioxus::prelude::rsx! { tr { $($body)* } },
            $crate::core::ElementTag::Th => ::dioxus::prelude::rsx! { th { $($body)* } },
            $crate::core::ElementTag::Td => ::dioxus::prelude::rsx! { td { $($body)* } },
            $crate::core::ElementTag::Section => ::dioxus::prelude::rsx! { section { $($body)* } },
            $crate::core::ElementTag::Article => ::dioxus::prelude::rsx! { article { $($body)* } },
            $crate::core::ElementTag::Aside => ::dioxus::prelude::rsx! { aside { $($body)* } },
            $crate::core::ElementTag::Main => ::dioxus::prelude::rsx! { main { $($body)* } },
            $crate::core::ElementTag::Nav => ::dioxus::prelude::rsx! { nav { $($body)* } },
            $crate::core::ElementTag::Header => ::dioxus::prelude::rsx! { header { $($body)* } },
            $crate::core::ElementTag::Footer => ::dioxus::prelude::rsx! { footer { $($body)* } },
        }
    };
    ($tag:expr, key: $key:expr, { $($body:tt)* }) => {{
        let dnd_key = $key;
        match $tag {
            $crate::core::ElementTag::Div => ::dioxus::prelude::rsx! { div { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Span => ::dioxus::prelude::rsx! { span { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Li => ::dioxus::prelude::rsx! { li { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Ul => ::dioxus::prelude::rsx! { ul { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Ol => ::dioxus::prelude::rsx! { ol { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Table => ::dioxus::prelude::rsx! { table { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Thead => ::dioxus::prelude::rsx! { thead { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Tbody => ::dioxus::prelude::rsx! { tbody { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Tfoot => ::dioxus::prelude::rsx! { tfoot { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Tr => ::dioxus::prelude::rsx! { tr { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Th => ::dioxus::prelude::rsx! { th { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Td => ::dioxus::prelude::rsx! { td { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Section => ::dioxus::prelude::rsx! { section { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Article => ::dioxus::prelude::rsx! { article { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Aside => ::dioxus::prelude::rsx! { aside { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Main => ::dioxus::prelude::rsx! { main { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Nav => ::dioxus::prelude::rsx! { nav { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Header => ::dioxus::prelude::rsx! { header { key: "{dnd_key}", $($body)* } },
            $crate::core::ElementTag::Footer => ::dioxus::prelude::rsx! { footer { key: "{dnd_key}", $($body)* } },
        }
    }};
    ($tag:expr, { $($body:tt)* }) => {
        $crate::core::components::render_element_tag!(@emit $tag, $($body)*)
    };
    ($tag:expr, $($body:tt)*) => {
        $crate::core::components::render_element_tag!(@emit $tag, $($body)*)
    };
}
pub(crate) use render_element_tag;

/// Construct an HTML event listener attribute using `AttributeValue::listener`
/// so programmatic attribute builders work across both Dioxus `0.8.0-alpha.1`
/// and newer `0.8` git snapshots where `dioxus::html::events::on*` free
/// functions were replaced by builder trait methods.
pub(crate) fn event_attr<Data>(
    name: &'static str,
    mut handler: impl FnMut(Event<Data>) + 'static,
) -> Attribute
where
    Data: for<'a> From<&'a dioxus::html::PlatformEventData> + 'static,
{
    Attribute::new(
        name,
        dioxus::core::AttributeValue::listener(
            move |evt: Event<dioxus::html::PlatformEventData>| {
                handler(evt.map(|data| Data::from(data)));
            },
        ),
        None,
        false,
    )
}

#[cfg(test)]
pub(crate) use delivery::DropDelivery;
pub(crate) use delivery::{
    deliver_drop, drop_query, update_drag_hover, DropCompletion, SettleRoute,
};
pub(crate) use handle::{ActivatorContext, PendingActivation};
pub(crate) use pointer::{pointer_client, primary_press, CssAnimationTimer};
pub(crate) use release::{release, release_pointer, ReceivingWindow, Released};

/// Z-index for full-viewport pointer-capture fallback shields (below `OVERLAY_Z_INDEX`).
pub(crate) const CAPTURE_SHIELD_Z_INDEX: u32 = 9998;

/// HTML content-model category governing how auxiliary elements (capture shields,
/// CSS timers, reduced-motion stylesheets) must be wrapped inside an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TagContentModel {
    Flow,
    Table,
    TableRow,
    TableBody,
    List,
}

impl ElementTag {
    #[must_use]
    pub(crate) const fn content_model(self) -> TagContentModel {
        match self {
            Self::Table => TagContentModel::Table,
            Self::Tr => TagContentModel::TableRow,
            Self::Thead | Self::Tbody | Self::Tfoot => TagContentModel::TableBody,
            Self::Ul | Self::Ol => TagContentModel::List,
            Self::Div
            | Self::Span
            | Self::Li
            | Self::Th
            | Self::Td
            | Self::Section
            | Self::Article
            | Self::Aside
            | Self::Main
            | Self::Nav
            | Self::Header
            | Self::Footer => TagContentModel::Flow,
        }
    }
}

/// Attribute and listener names owned by [`Draggable`] and composite draggable
/// wrappers (`SelectableDraggable`, `SortableItem`).
pub(crate) const DRAGGABLE_PROTECTED_ATTRS: &[&str] = &[
    "data-dragging",
    "data-disabled",
    "onmounted",
    "onpointerdown",
    "onpointermove",
    "onpointerup",
    "onpointercancel",
    "onlostpointercapture",
    "onpointerleave",
    "onclick",
    "onfocus",
    "onblur",
    "ontouchmove",
    "oncontextmenu",
    "aria-roledescription",
    "onkeydown",
    "onfocusout",
];

/// Invariant CSS property names stripped from style-namespace spreads on
/// draggable hosts so touch/selection ergonomics stay intact.
pub(crate) const DRAGGABLE_INVARIANT_STYLE_PROPS: &[&str] = &[
    "touch-action",
    "user-select",
    "-webkit-user-select",
    "-webkit-touch-callout",
];

/// Update an existing attribute matching `(name, namespace)` in place, or
/// append `attr` when absent.
pub(crate) fn set_or_push_attr(attrs: &mut Vec<Attribute>, attr: Attribute) {
    if let Some(slot) = attrs
        .iter_mut()
        .find(|existing| existing.name == attr.name && existing.namespace == attr.namespace)
    {
        slot.value = attr.value;
    } else {
        attrs.push(attr);
    }
}

/// Convert `duration` into CSS milliseconds.
#[must_use]
pub(crate) fn duration_ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Subscribing read of the active settle generation owned by this window/provider.
#[must_use]
pub(crate) fn current_settle_token<T: Clone + 'static>(
    dnd: &DndContext<T>,
    membership: Option<JoinedWindow<T>>,
) -> Option<SettleGeneration> {
    match membership {
        Some(joined) => joined.world.settle_token(joined.key),
        None => dnd.settle_generation(),
    }
}

/// Non-subscribing read of the active settle generation owned by this window/provider.
#[must_use]
pub(crate) fn peek_settle_token<T: Clone + 'static>(
    dnd: &DndContext<T>,
    membership: Option<JoinedWindow<T>>,
) -> Option<SettleGeneration> {
    match membership {
        Some(joined) => joined.world.peek_settle_token(joined.key),
        None => dnd.settle_generation_peek(),
    }
}

/// Measure `mounted` and retarget the active settle glide if `expected` still matches.
pub(crate) fn retarget_settle_node<T: Clone + 'static>(
    mut dnd: DndContext<T>,
    membership: Option<JoinedWindow<T>>,
    expected: SettleGeneration,
    mounted: Rc<MountedData>,
) {
    // Sync path on web avoids a frame-0 glide toward zone center before retargeting.
    if let Some(rect) = crate::core::platform::client_rect(&mounted) {
        if peek_settle_token(&dnd, membership) == Some(expected) {
            dnd.retarget_settle(rect);
        }
        return;
    }
    spawn(async move {
        if let Ok(r) = mounted.get_client_rect().await {
            if peek_settle_token(&dnd, membership) == Some(expected) {
                dnd.retarget_settle(Rect::from(r));
            }
        }
    });
}

fn push_terminated_style(out: &mut String, style: &str) {
    let style = style.trim();
    if style.is_empty() {
        return;
    }
    if !out.is_empty() {
        out.push(' ');
    }
    out.push_str(style);
    if !style.ends_with(';') {
        out.push(';');
    }
}

fn take_text_styles(attributes: &mut Vec<Attribute>, out: &mut String) {
    attributes.retain(|attribute| {
        if attribute.name != "style" {
            return true;
        }
        if let dioxus::core::AttributeValue::Text(style) = &attribute.value {
            push_terminated_style(out, style);
        }
        false
    });
}

pub(crate) fn merge_style_user_last(attributes: &mut Vec<Attribute>, defaults: &str) -> String {
    let mut out = String::with_capacity(defaults.len() + 1);
    push_terminated_style(&mut out, defaults);
    take_text_styles(attributes, &mut out);
    out
}

/// Strips caller `style` attributes from the spread and appends `invariant`
/// last, because Dioxus spreads override earlier static attributes.
pub(crate) fn merge_style_invariant_last(
    attributes: &mut Vec<Attribute>,
    invariant: &str,
    invariant_properties: &[&str],
) -> String {
    // Strip individual CSS attributes (`namespace == Some("style")`, e.g.
    // `touch_action:`), which would otherwise overwrite `invariant` in the spread.
    let mut out = String::with_capacity(invariant.len() + 1);
    attributes.retain(|attribute| {
        if attribute.namespace == Some("style") && invariant_properties.contains(&attribute.name) {
            return false;
        }
        if attribute.name != "style" {
            return true;
        }
        if let dioxus::core::AttributeValue::Text(style) = &attribute.value {
            push_terminated_style(&mut out, style);
        }
        false
    });
    push_terminated_style(&mut out, invariant);
    out
}

/// Strips caller attributes that would override component-owned ones in the spread.
pub(crate) fn protect_attributes(attributes: &mut Vec<Attribute>, protected: &[&str]) {
    attributes.retain(|attribute| !protected.contains(&attribute.name));
}

/// Extracts the last set `name` attribute from `attributes` (removing all
/// occurrences, including `AttributeValue::None`).
pub(crate) fn take_attribute(
    attributes: &mut Vec<Attribute>,
    name: &str,
) -> Option<dioxus::core::AttributeValue> {
    let mut taken = None;
    attributes.retain(|attribute| {
        if attribute.name != name {
            return true;
        }
        if !matches!(attribute.value, dioxus::core::AttributeValue::None) {
            taken = Some(attribute.value.clone());
        }
        false
    });
    taken
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unset_attribute_counts_as_not_given() {
        let mut attributes = vec![
            Attribute::new("tabindex", dioxus::core::AttributeValue::None, None, false),
            Attribute::new("class", "card", None, false),
        ];
        assert_eq!(take_attribute(&mut attributes, "tabindex"), None);
        assert_eq!(attributes.len(), 1, "the unset one is still taken out");
        let mut attributes = vec![Attribute::new("tabindex", "-1", None, false)];
        assert!(take_attribute(&mut attributes, "tabindex").is_some());
    }

    #[test]
    fn protected_listener_and_state_names_are_removed_but_other_attrs_survive() {
        let mut attributes = vec![
            Attribute::new("onclick", "caller", None, false),
            Attribute::new("data-active", "caller", None, false),
            Attribute::new("class", "card", None, false),
        ];

        protect_attributes(&mut attributes, &["onclick", "data-active"]);

        assert_eq!(attributes.len(), 1);
        assert_eq!(attributes[0].name, "class");
    }

    #[test]
    fn every_forwarded_style_is_consumed_in_order() {
        let mut attributes = vec![
            Attribute::new("style", "color: red;", None, false),
            Attribute::new("class", "card", None, false),
            Attribute::new("style", "opacity: .5;", None, false),
        ];

        let style = merge_style_user_last(&mut attributes, "display: grid;");

        assert_eq!(style, "display: grid; color: red; opacity: .5;");
        assert_eq!(attributes.len(), 1);
        assert_eq!(attributes[0].name, "class");
    }

    #[test]
    fn an_unterminated_caller_style_does_not_swallow_the_next_declaration() {
        let mut attributes = vec![Attribute::new("style", "color:blue", None, false)];

        let style =
            merge_style_invariant_last(&mut attributes, "touch-action: none;", &["touch-action"]);

        assert_eq!(style, "color:blue; touch-action: none;");
        let mut attributes = vec![Attribute::new("style", "  ", None, false)];
        assert_eq!(
            merge_style_user_last(&mut attributes, "display: grid"),
            "display: grid;"
        );
    }

    #[test]
    fn invariant_styles_are_emitted_after_user_declarations() {
        let mut attributes = vec![Attribute::new(
            "style",
            "touch-action: auto; transform: scale(2);",
            None,
            false,
        )];

        let style = merge_style_invariant_last(
            &mut attributes,
            "touch-action: none; transform: translate(4px);",
            &["touch-action", "transform"],
        );

        assert_eq!(
            style,
            "touch-action: auto; transform: scale(2); touch-action: none; transform: translate(4px);"
        );
        assert!(attributes.is_empty());
    }

    #[test]
    fn invariant_style_namespace_properties_are_removed_selectively() {
        let mut attributes = vec![
            Attribute::new("touch-action", "auto", Some("style"), false),
            Attribute::new("transform", "scale(2)", Some("style"), false),
            Attribute::new("opacity", "0.5", Some("style"), false),
        ];

        let style = merge_style_invariant_last(
            &mut attributes,
            "touch-action: none; transform: none;",
            &["touch-action", "transform"],
        );

        assert_eq!(style, "touch-action: none; transform: none;");
        assert_eq!(attributes.len(), 1);
        assert_eq!(attributes[0].name, "opacity");
        assert_eq!(attributes[0].namespace, Some("style"));
    }
}
