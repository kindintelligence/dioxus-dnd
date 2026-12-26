//! Works around a Blitz bug: a scroll container's own rect moves by its own
//! scroll offset (`physical_unrounded_geometry`, still in `0.3.0-beta.8`).
//!
//! It corrects a container only after seeing its rect move that way, so it does
//! nothing on other renderers, or on dioxus-native once Blitz is fixed. Delete
//! it when the pinned Dioxus ships that fix.

use std::pin::pin;

use dioxus::html::{MountedData, MountedResult};
use dioxus::prelude::*;
use futures_util::FutureExt;

use super::access::TryAccess;
use super::platform::laid_out_rect;
use super::types::{Point, Rect};

/// Scrolls shorter than this are too small to judge the rect by.
const MIN_SCROLL: f64 = 1.0;
/// Blitz snaps rects to 1/64px.
const TOLERANCE: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Reading {
    rect: Rect,
    offset: Point,
}

impl Reading {
    /// `None` if the renderer does not answer at once: only dioxus-native does,
    /// and asking a webview on every scroll would cost two round trips.
    fn take(node: &MountedData) -> Option<Self> {
        let rect = pin!(node.get_client_rect()).now_or_never()?.ok()?;
        let offset = pin!(node.get_scroll_offset()).now_or_never()?.ok()?;
        Some(Self {
            rect: Rect::from(rect),
            offset: Point::new(offset.x, offset.y),
        })
    }
}

/// What two readings of one container say about its rect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// It moved by exactly the scrolled distance: the bug.
    MovesWithOwnScroll,
    StaysPut,
    /// It barely scrolled, or something else moved it too.
    Unclear,
}

fn compare(before: Reading, after: Reading) -> Verdict {
    let scrolled = after.offset - before.offset;
    let moved = after.rect.origin() - before.rect.origin();
    let near = |a: Point, b: Point| a.distance_to(b) <= TOLERANCE;
    if scrolled.distance_to(Point::default()) < MIN_SCROLL {
        Verdict::Unclear
    } else if near(moved, Point::new(-scrolled.x, -scrolled.y)) {
        Verdict::MovesWithOwnScroll
    } else if near(moved, Point::default()) {
        Verdict::StaysPut
    } else {
        Verdict::Unclear
    }
}

/// Reads a scroll container's rect, undoing the bug where it shows.
#[derive(Clone, Copy)]
pub(crate) struct ContainerRect {
    /// The latest reading; `None` until [`Self::watch`] finds an instant renderer.
    last: CopyValue<Option<Reading>>,
    moves_with_own_scroll: CopyValue<bool>,
}

pub(crate) fn use_container_rect() -> ContainerRect {
    use_hook(|| ContainerRect {
        last: CopyValue::new(None),
        moves_with_own_scroll: CopyValue::new(false),
    })
}

impl ContainerRect {
    /// Take the reading later scrolls are compared with, once `node` is laid out.
    pub(crate) async fn watch(mut self, node: &MountedData) {
        if cfg!(target_family = "wasm") || Reading::take(node).is_none() {
            return;
        }
        let _ = laid_out_rect(node).await;
        if let Some(mut last) = self.last.try_write().while_alive() {
            *last = Reading::take(node);
        }
    }

    /// Call on every scroll event of `node`.
    pub(crate) fn scrolled(mut self, node: &MountedData) {
        let before = *self.last.peek();
        let Some((before, after)) = before.zip(Reading::take(node)) else {
            return;
        };
        match compare(before, after) {
            Verdict::MovesWithOwnScroll => self.moves_with_own_scroll.set(true),
            Verdict::StaysPut => self.moves_with_own_scroll.set(false),
            Verdict::Unclear => {}
        }
        self.last.set(Some(after));
    }

    pub(crate) async fn read(self, node: &MountedData) -> MountedResult<Rect> {
        let rect = Rect::from(node.get_client_rect().await?);
        let shifted = self
            .moves_with_own_scroll
            .try_peek()
            .while_alive()
            .is_some_and(|shifted| *shifted);
        if !shifted {
            return Ok(rect);
        }
        let offset = node.get_scroll_offset().await?;
        Ok(rect.translate(Point::new(offset.x, offset.y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(y: f64, scrolled: f64) -> Reading {
        Reading {
            rect: Rect::new(0.0, y, 200.0, 300.0),
            offset: Point::new(0.0, scrolled),
        }
    }

    #[test]
    fn only_a_rect_that_moves_by_its_own_scroll_is_the_bug() {
        let before = reading(100.0, 0.0);
        assert_eq!(
            compare(before, reading(60.0, 40.0)),
            Verdict::MovesWithOwnScroll
        );
        assert_eq!(compare(before, reading(100.0, 40.0)), Verdict::StaysPut);
        // The page scrolled as well, or the container barely did.
        assert_eq!(compare(before, reading(35.0, 40.0)), Verdict::Unclear);
        assert_eq!(compare(before, reading(99.5, 0.5)), Verdict::Unclear);
    }
}
