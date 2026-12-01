//! Settle-glide presentation routing across joined windows.

use std::sync::atomic::{AtomicU64, Ordering};

use dioxus::prelude::*;

use crate::core::types::SettleGeneration;

use super::geometry::WindowKey;
use super::state::{try_peek_copy, DndWorld};

// Identity only (no synchronization); Relaxed suffices. Must stay u64 so it never wraps.
static NEXT_SETTLE_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SettleClaim {
    presenter: WindowKey,
    generation: SettleGeneration,
}

impl<T: Clone + 'static> DndWorld<T> {
    /// Elect `key` to present the next world settle. Built-in delivery claims
    /// automatically; custom delivery must call this before
    /// [`crate::core::DndContext::take_settling`] or no overlay will present the glide.
    pub fn claim_settle(&self, key: WindowKey) {
        let generation =
            SettleGeneration::from_raw(NEXT_SETTLE_GENERATION.fetch_add(1, Ordering::Relaxed));
        let mut claim = self.settle_claim;
        let _ = claim.try_write().map(|mut w| {
            *w = Some(SettleClaim {
                presenter: key,
                generation,
            });
        });
    }

    // Gate on `ctx.settling` so a direct context cancel/reset immediately
    // invalidates a lingering claim and never leaves a `SettleSlot` hidden.

    pub(crate) fn settle_token(&self, key: WindowKey) -> Option<SettleGeneration> {
        self.ctx.settling()?;
        self.settle_claim
            .try_read()
            .ok()
            .and_then(|claim| *claim)
            .filter(|claim| claim.presenter == key)
            .map(|claim| claim.generation)
    }

    pub(crate) fn peek_settle_token(&self, key: WindowKey) -> Option<SettleGeneration> {
        if !self.ctx.settling_peek() {
            return None;
        }
        try_peek_copy(self.settle_claim)
            .flatten()
            .filter(|claim| claim.presenter == key)
            .map(|claim| claim.generation)
    }

    pub(super) fn settle_presenter_is(&self, key: WindowKey) -> bool {
        self.peek_settle_token(key).is_some()
    }

    pub(super) fn settle_presenter(&self) -> Option<WindowKey> {
        try_peek_copy(self.settle_claim)
            .flatten()
            .map(|claim| claim.presenter)
    }

    /// Finish the active settle from its elected window and clear world metadata.
    /// Prefer this over `DndContext::finish_settle` in custom world overlays.
    #[must_use]
    pub fn finish_settle_from(&self, key: WindowKey) -> bool {
        let Some(generation) = self.peek_settle_token(key) else {
            return false;
        };
        self.finish_settle_generation(key, generation)
    }

    pub(crate) fn finish_settle_generation(
        &self,
        key: WindowKey,
        generation: SettleGeneration,
    ) -> bool {
        if try_peek_copy(self.settle_claim).flatten()
            != Some(SettleClaim {
                presenter: key,
                generation,
            })
            || !self.ctx.settling_peek()
        {
            return false;
        }
        let mut ctx = self.ctx;
        ctx.finish_settle();
        self.clear_world_state();
        true
    }

    /// The window elected to present the current settle glide.
    #[must_use]
    pub fn settling_in(&self) -> Option<WindowKey> {
        self.ctx.settling().and_then(|_| {
            self.settle_claim
                .try_read()
                .ok()
                .and_then(|claim| *claim)
                .map(|claim| claim.presenter)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::core::{DragMode, DropEffect, Point, Rect};

    thread_local! {
        static WORLD: RefCell<Option<DndWorld<String>>> = const { RefCell::new(None) };
    }

    fn test_app() -> Element {
        let world = use_hook(DndWorld::<String>::new);
        WORLD.with_borrow_mut(|slot| *slot = Some(world));
        rsx! {}
    }

    #[test]
    fn stale_generation_cannot_finish_its_successor() {
        let mut dom = VirtualDom::new(test_app);
        dom.rebuild_in_place();
        let world = WORLD.with_borrow(|slot| slot.expect("test world"));
        dom.in_runtime(|| {
            let origin = WindowKey::auto();
            let presenter = WindowKey::auto();
            let mut ctx = world.context();
            ctx.start(
                "payload".to_string(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            world.begin_from(origin);
            world.claim_settle(presenter);
            assert!(ctx.take_settling(Rect::new(0.0, 0.0, 10.0, 10.0)).is_some());
            let stale = world.settle_token(presenter).unwrap();

            world.claim_settle(presenter);
            let successor = world.settle_token(presenter).unwrap();
            assert_ne!(stale, successor);
            assert!(!world.finish_settle_generation(presenter, stale));
            assert!(ctx.settling().is_some());
            assert!(world.finish_settle_generation(presenter, successor));
            assert!(ctx.payload().is_none());
        });
    }

    #[test]
    fn cancelled_context_settle_retires_the_claim_tokens() {
        let mut dom = VirtualDom::new(test_app);
        dom.rebuild_in_place();
        let world = WORLD.with_borrow(|slot| slot.expect("test world"));
        dom.in_runtime(|| {
            let origin = WindowKey::auto();
            let presenter = WindowKey::auto();
            let mut ctx = world.context();
            ctx.start(
                "payload".to_string(),
                None,
                Point::new(10.0, 10.0),
                Point::default(),
                DropEffect::Move,
                DragMode::default(),
            );
            world.begin_from(origin);
            world.claim_settle(presenter);
            assert!(ctx.take_settling(Rect::new(0.0, 0.0, 10.0, 10.0)).is_some());
            assert!(world.settle_token(presenter).is_some());

            ctx.cancel();
            assert_eq!(world.settle_token(presenter), None);
            assert_eq!(world.peek_settle_token(presenter), None);
            assert_eq!(world.settling_in(), None);
            assert!(!world.finish_settle_from(presenter));
        });
    }
}
