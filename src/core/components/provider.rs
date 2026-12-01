use dioxus::prelude::*;

use crate::a11y::use_reduced_motion_css;
use crate::core::collision::ReleasePolicy;
use crate::core::hooks::{use_dnd_provider, use_zone_registry};
use crate::core::types::Direction;

/// Provides a `DndContext<T>` to its children.
#[component]
pub fn DndProvider<T: Clone + PartialEq + 'static>(
    /// Internal marker; never set this.
    #[props(default)]
    phantom: std::marker::PhantomData<T>,
    /// Layout direction: `Direction::Rtl` mirrors keyboard navigation and
    /// spatial zone ordering to follow the visual right-to-left flow.
    #[props(default)]
    dir: Direction,
    /// Collision detector, recovery radius, and sticky-hover behavior for
    /// this provider's zones.
    #[props(default)]
    release: ReleasePolicy<T>,
    children: Element,
) -> Element {
    let _ = phantom;
    use_dnd_provider::<T>();
    let mut registry = use_zone_registry::<T>();
    // Seed synchronously before children register or a headless VDOM drives a drag.
    use_hook(move || {
        registry.set_direction(dir);
        registry.set_release_policy(release);
    });
    use_effect(use_reactive!(|(dir, release)| {
        registry.set_direction(dir);
        registry.set_release_policy(release);
    }));
    let reduced_motion_css = use_reduced_motion_css();
    rsx! {
        {reduced_motion_css}
        {children}
    }
}
