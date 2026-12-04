//! Linux/X11 backend policy and root-pointer button observer.
//!
//! Tao's live event-loop target decides X11 vs Wayland once (Wayland disables
//! global legs). Uses a read-only `x11rb` connection rather than tao's
//! non-semver xlib FFI re-export.

use crate::core::access::TryAccess;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::OnceLock;

use dioxus::prelude::*;
use dioxus_desktop::tao::platform::unix::EventLoopWindowTargetExtUnix;
use dioxus_desktop::use_wry_event_handler;
use tokio::sync::oneshot;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt, KeyButMask, Window};
use x11rb::rust_connection::RustConnection;

use crate::core::{DndContext, GlobalPoint, JoinedWindow};

use super::fallback::{self, ForeignEnterPolicy, PointerSample, SampleOutcome};
use super::GlobalCapability;

/// Lives on the dedicated sampler thread so X11 roundtrips never block the UI executor.
struct X11Pointer {
    connection: RustConnection,
    root: Window,
}

fn query_x11_pointer(pointer: &X11Pointer) -> Option<PointerSample> {
    // Transient miss; never reclassifies X11 as Wayland.
    let reply = pointer
        .connection
        .query_pointer(pointer.root)
        .ok()?
        .reply()
        .ok()?;
    Some(PointerSample {
        global: GlobalPoint::new(f64::from(reply.root_x), f64::from(reply.root_y)),
        primary_pressed: u16::from(reply.mask) & u16::from(KeyButMask::BUTTON1) != 0,
        modifiers: None,
    })
}

type X11SampleReply = oneshot::Sender<Option<PointerSample>>;

/// Process-wide bounded X11 worker (depth 1); congested ticks drop and retry in 30 ms.
struct X11PointerSampler {
    requests: SyncSender<X11SampleReply>,
}

impl X11PointerSampler {
    fn new() -> Self {
        let (requests, receiver) = sync_channel::<X11SampleReply>(1);
        if let Err(error) = std::thread::Builder::new()
            .name("dioxus-dnd-x11-pointer".to_string())
            .spawn(move || run_x11_sampler(receiver))
        {
            tracing::warn!(%error, "failed to start X11 pointer sampler");
        }
        Self { requests }
    }

    async fn sample(&self) -> SampleOutcome {
        let (reply, response) = oneshot::channel();
        match self.requests.try_send(reply) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return SampleOutcome::Busy,
            Err(TrySendError::Disconnected(_)) => return SampleOutcome::Disconnected,
        }
        match response.await {
            Ok(Some(sample)) => SampleOutcome::Sample(sample),
            Ok(None) => SampleOutcome::Busy,
            Err(_) => SampleOutcome::Disconnected,
        }
    }
}

fn run_x11_sampler(receiver: Receiver<X11SampleReply>) {
    let pointer = match x11rb::connect(None) {
        Ok((connection, screen)) => {
            let Some(root) = connection.setup().roots.get(screen).map(|info| info.root) else {
                tracing::warn!(
                    screen,
                    "X11 display reported no root window for default screen; disabling X11 pointer sampler"
                );
                return;
            };
            X11Pointer { connection, root }
        }
        Err(error) => {
            tracing::warn!(%error, "failed to connect to X11 display for pointer sampler");
            return;
        }
    };
    while let Ok(reply) = receiver.recv() {
        let _ = reply.send(query_x11_pointer(&pointer));
    }
}

fn x11_pointer() -> &'static X11PointerSampler {
    static POINTER: OnceLock<X11PointerSampler> = OnceLock::new();
    POINTER.get_or_init(X11PointerSampler::new)
}

static BACKEND_CAPABILITY: OnceLock<GlobalCapability> = OnceLock::new();

fn global_capability_for_backend(is_wayland: bool) -> GlobalCapability {
    if is_wayland {
        GlobalCapability::Unavailable
    } else {
        GlobalCapability::Available
    }
}

pub(super) fn use_global_capability() -> Signal<GlobalCapability> {
    let mut capability = use_signal(|| {
        BACKEND_CAPABILITY
            .get()
            .copied()
            .unwrap_or(GlobalCapability::Unknown)
    });
    use_wry_event_handler(move |_, target| {
        if capability
            .try_peek()
            .while_alive()
            .is_some_and(|value| *value == GlobalCapability::Unknown)
        {
            // Latched once from Tao's event-loop target; later API errors never reclassify.
            let resolved = *BACKEND_CAPABILITY
                .get_or_init(|| global_capability_for_backend(target.is_wayland()));
            if let Some(mut value) = capability.try_write().while_alive() {
                *value = resolved;
            };
        }
    });
    capability
}

pub(super) fn use_pointer_legs<T: Clone + PartialEq + 'static>(
    joined: JoinedWindow<T>,
    ctx: DndContext<T>,
    capability: Signal<GlobalCapability>,
) {
    // Tracking and release share one off-thread x11rb query instead of a UI-thread GTK roundtrip.
    fallback::use_release_leg(joined, ctx, capability, ForeignEnterPolicy::Deliver);
    fallback::use_polled_pointer_leg(
        joined,
        ctx,
        capability,
        "x11-deadspace",
        x11_pointer,
        |sampler| sampler.sample(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_capability_selection_is_explicit() {
        assert_eq!(
            global_capability_for_backend(true),
            GlobalCapability::Unavailable
        );
        assert_eq!(
            global_capability_for_backend(false),
            GlobalCapability::Available
        );
    }
}
