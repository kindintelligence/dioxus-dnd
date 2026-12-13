//! The correctly ordered per-window multi-window provider.

use dioxus::prelude::*;

use crate::core::world::WorldMembership;
use crate::core::{Direction, DndEvent, DndPayload, DndProvider, DndWorld, ReleasePolicy};

use super::{use_window_geometry_feed, DragBridge};

/// Wire a dioxus-desktop window into a [`DndWorld`], mounting the geometry
/// feed above [`DndProvider`] and [`DragBridge`] inside it.
///
/// Warns once and falls back to isolated drag state if no `DndWorld<T>` is
/// in context (create with [`crate::core::use_dnd_world`] above all
/// `dioxus::desktop::Window` children, or seed separate `VirtualDom`s with
/// [`DndWorld::vdom`]) or if nested under another `DndProvider<T>` in the
/// same OS window.
#[component]
pub fn MultiWindowProvider<T: DndPayload>(
    /// Layout direction forwarded to [`DndProvider`].
    #[props(default)]
    dir: Direction,
    /// Collision detector, recovery radius, and sticky-hover policy forwarded
    /// to [`DndProvider`].
    #[props(default)]
    release: ReleasePolicy<T>,
    /// Optional drag lifecycle observer forwarded to [`DndProvider`].
    #[props(default)]
    on_event: Option<EventHandler<DndEvent<T>>>,
    children: Element,
) -> Element {
    use_window_geometry_feed();
    use_hook(|| {
        let host_window = crate::core::platform::current_host_window_token();
        let has_world = try_consume_context::<DndWorld<T>>().is_some();
        let has_ancestor_provider = try_consume_context::<WorldMembership<T>>()
            .is_some_and(|ancestor| ancestor.is_same_window(host_window));
        if let Some(issue) = WiringIssue::detect(has_world, has_ancestor_provider) {
            tracing::warn!(
                target: "dioxus_dnd::desktop",
                payload_type = std::any::type_name::<T>(),
                ?issue,
                "{}",
                issue.message()
            );
        }
    });

    rsx! {
        DndProvider::<T> { dir, release, on_event,
            DragBridge::<T> {}
            {children}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WiringIssue {
    MissingWorld,
    NestedProvider { has_world: bool },
}

impl WiringIssue {
    const fn detect(has_world: bool, has_ancestor_provider: bool) -> Option<Self> {
        if has_ancestor_provider {
            Some(Self::NestedProvider { has_world })
        } else if !has_world {
            Some(Self::MissingWorld)
        } else {
            None
        }
    }

    const fn message(self) -> &'static str {
        match self {
            Self::NestedProvider { has_world: true } => {
                "MultiWindowProvider mounted beneath an existing DndProvider for the same payload; \
                 replace that provider instead of wrapping it; the nested provider's drags will \
                 otherwise remain isolated"
            }
            Self::NestedProvider { has_world: false } => {
                "MultiWindowProvider mounted beneath an existing DndProvider for the same payload; \
                 replace that provider instead of wrapping it, and ensure a DndWorld is in context; \
                 the nested provider's drags will otherwise remain isolated"
            }
            Self::MissingWorld => {
                "MultiWindowProvider mounted without a DndWorld in context; call use_dnd_world \
                 above your declarative Window children (or seed separate VirtualDoms with \
                 DndWorld::vdom); this window's drags will remain isolated"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wiring_diagnostic_covers_missing_world_and_nested_provider() {
        assert_eq!(WiringIssue::detect(true, false), None);

        let missing = WiringIssue::detect(false, false);
        assert_eq!(missing, Some(WiringIssue::MissingWorld));
        assert!(missing.unwrap().message().contains("without a DndWorld"));

        let nested_with_world = WiringIssue::detect(true, true);
        assert_eq!(
            nested_with_world,
            Some(WiringIssue::NestedProvider { has_world: true })
        );
        assert!(nested_with_world
            .unwrap()
            .message()
            .contains("replace that provider"));

        let nested_without_world = WiringIssue::detect(false, true);
        assert_eq!(
            nested_without_world,
            Some(WiringIssue::NestedProvider { has_world: false })
        );
        assert!(nested_without_world
            .unwrap()
            .message()
            .contains("ensure a DndWorld"));
    }

    #[allow(dead_code)]
    fn multi_window_provider_accepts_release_policy() -> Element {
        rsx! {
            MultiWindowProvider::<String> {
                dir: Direction::Rtl,
                release: ReleasePolicy::default().with_recovery_radius(0.0),
                div {}
            }
        }
    }

    #[allow(dead_code)]
    fn multi_window_provider_accepts_on_event() -> Element {
        rsx! {
            MultiWindowProvider::<String> {
                on_event: move |_evt: DndEvent<String>| {},
                div {}
            }
        }
    }
}
