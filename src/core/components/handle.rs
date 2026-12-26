use crate::core::access::TryAccess;
use std::rc::Rc;

use dioxus::html::MountedData;
use dioxus::prelude::*;

use crate::core::monitor::CancelReason;
use crate::core::types::PointerId;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PendingActivation {
    #[default]
    None,
    Pointer(PointerId),
    Keyboard,
}

#[derive(Clone)]
pub(crate) enum HandleMount {
    Unmounted { focus_pending: bool },
    Mounted(Rc<MountedData>),
}

impl Default for HandleMount {
    fn default() -> Self {
        Self::Unmounted {
            focus_pending: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ActivatorContext {
    pub pending: CopyValue<PendingActivation>,
    pub mount: CopyValue<HandleMount>,
    /// Called on handle blur to end keyboard drags (`blur` does not bubble to the draggable).
    pub cancel: Callback<CancelReason>,
}

impl ActivatorContext {
    pub(crate) fn focus_or_defer(&mut self) {
        let current = self.mount.read().clone();
        match current {
            HandleMount::Mounted(handle) => {
                spawn(async move {
                    let _ = handle.set_focus(true).await;
                });
            }
            HandleMount::Unmounted { .. } => {
                self.mount.set(HandleMount::Unmounted {
                    focus_pending: true,
                });
            }
        }
    }

    fn attach_handle(&mut self, handle: Rc<MountedData>) {
        let should_focus = matches!(
            &*self.mount.read(),
            HandleMount::Unmounted {
                focus_pending: true
            }
        );
        self.mount.set(HandleMount::Mounted(handle.clone()));
        if should_focus {
            spawn(async move {
                let _ = handle.set_focus(true).await;
            });
        }
    }

    fn detach_if_owned(&mut self, mine: &Rc<MountedData>) {
        if let Some(mut slot) = self.mount.try_write().while_alive() {
            if matches!(&*slot, HandleMount::Mounted(current) if Rc::ptr_eq(current, mine)) {
                *slot = HandleMount::Unmounted {
                    focus_pending: false,
                };
            }
        }
    }
}

/// An accessible button that activates the nearest handle-only
/// [`super::Draggable`].
#[component]
pub fn DragHandle(
    #[props(default = "Drag".to_string())] label: String,
    #[props(default)] disabled: bool,
    #[props(extends = button, extends = GlobalAttributes)] mut attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let activator = try_use_context::<ActivatorContext>();
    let mut own_node = use_hook(|| CopyValue::new(None::<Rc<MountedData>>));
    use_effect(use_reactive!(|disabled| {
        let Some(mut context) = activator else {
            return;
        };
        let Some(mine) = own_node.try_read().while_alive().and_then(|n| n.clone()) else {
            return;
        };
        if disabled {
            context.detach_if_owned(&mine);
        } else {
            context.attach_handle(mine);
        }
    }));
    use_drop(move || {
        let Some(mine) = own_node.try_read().while_alive().and_then(|n| n.clone()) else {
            return;
        };
        if let Some(mut context) = activator {
            context.detach_if_owned(&mine);
        }
    });
    super::protect_attributes(
        &mut attributes,
        &[
            "type",
            "disabled",
            "aria-label",
            "data-dnd-handle",
            "onmounted",
            "onpointerdown",
            "onkeydown",
            "onblur",
        ],
    );
    let style = super::merge_style_invariant_last(
        &mut attributes,
        "touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none;",
        &[
            "touch-action",
            "user-select",
            "-webkit-user-select",
            "-webkit-touch-callout",
        ],
    );
    rsx! {
        button {
            r#type: "button",
            disabled,
            aria_label: label,
            "data-dnd-handle": "true",
            style,
            onmounted: move |evt: Event<MountedData>| {
                let m: Rc<MountedData> = evt.data();
                own_node.set(Some(m.clone()));
                if let Some(mut context) = activator {
                    if !disabled {
                        context.attach_handle(m);
                    }
                }
            },
            onpointerdown: move |event: PointerEvent| {
                if !super::primary_press(&event) {
                    return;
                }
                if let Some(mut context) = activator.filter(|_| !disabled) {
                    context
                        .pending
                        .set(PendingActivation::Pointer(PointerId(event.pointer_id())));
                }
            },
            onkeydown: move |_| {
                if let Some(mut context) = activator.filter(|_| !disabled) {
                    context.pending.set(PendingActivation::Keyboard);
                }
            },
            onblur: move |_| {
                if let Some(context) = activator {
                    context.cancel.call(CancelReason::User);
                }
            },
            ..attributes,
            {children}
        }
    }
}

/// Stop pointer and keyboard events in an interactive subtree from
/// activating a surface-driven draggable, and restore text selection inside
/// it (`user-select: none` is inherited from the draggable, which otherwise
/// blocks selecting in inputs and editing `contenteditable`).
#[component]
pub fn NoDrag(
    #[props(extends = span, extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let mut attributes = attributes;
    super::protect_attributes(
        &mut attributes,
        &["data-no-drag", "onpointerdown", "onkeydown"],
    );
    let style = super::merge_style_user_last(
        &mut attributes,
        "user-select: text; -webkit-user-select: text;",
    );
    rsx! {
        span {
            "data-no-drag": "true",
            style,
            onpointerdown: move |event: PointerEvent| event.stop_propagation(),
            onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
            ..attributes,
            {children}
        }
    }
}
