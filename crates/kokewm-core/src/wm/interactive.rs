// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's move or resize of a window (m2-plan 3.17), as geometry: where the window goes
//! as the pointer moves from where the drag started. A resize keeps the client's size
//! limits and the edges it does not move; the client takes the size it is asked for when it
//! commits, so the position that keeps those edges follows the size it took.

use koke_geom::{GlobalLogical, Point, Rect, Size};

/// Which edges of a window a resize moves.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ResizeEdges {
    pub(crate) left: bool,
    pub(crate) right: bool,
    pub(crate) top: bool,
    pub(crate) bottom: bool,
}

impl ResizeEdges {
    /// The corner of `rect` nearest `at`: its left or right edge by the half `at` is in
    /// across, its top or bottom edge by the half down.
    pub(crate) fn nearest_corner(
        rect: Rect<f64, GlobalLogical>,
        at: Point<f64, GlobalLogical>,
    ) -> Self {
        let left = at.x() < rect.left() + rect.width() / 2.0;
        let top = at.y() < rect.top() + rect.height() / 2.0;
        Self {
            left,
            right: !left,
            top,
            bottom: !top,
        }
    }
}

/// What the user does to a window with the pointer.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Interaction {
    Move,
    Resize(ResizeEdges),
}

/// The sizes a client allows its window: each side of `min` and of `max` is 0 when the
/// client set none.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct SizeLimits {
    pub(crate) min: Size<f64, GlobalLogical>,
    pub(crate) max: Size<f64, GlobalLogical>,
}

/// One move or resize, from where the window and the pointer were when it started.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Drag {
    interaction: Interaction,
    start: Rect<f64, GlobalLogical>,
    pointer: Point<f64, GlobalLogical>,
    limits: SizeLimits,
}

impl Drag {
    /// A drag of a window at `start` (its geometry) with the pointer at `pointer`.
    pub(crate) fn new(
        interaction: Interaction,
        start: Rect<f64, GlobalLogical>,
        pointer: Point<f64, GlobalLogical>,
        limits: SizeLimits,
    ) -> Self {
        Self {
            interaction,
            start,
            pointer,
            limits,
        }
    }

    pub(crate) fn interaction(&self) -> Interaction {
        self.interaction
    }

    /// Where the pointer was when the drag started.
    pub(crate) fn pointer(&self) -> Point<f64, GlobalLogical> {
        self.pointer
    }

    /// Where the window was when the drag started.
    pub(crate) fn start(&self) -> Rect<f64, GlobalLogical> {
        self.start
    }

    /// The same drag, as if it had started with the window at `start` and the pointer at
    /// `pointer`: it goes on with a window that changed its size and place under the pointer.
    pub(crate) fn rebased(
        &self,
        start: Rect<f64, GlobalLogical>,
        pointer: Point<f64, GlobalLogical>,
    ) -> Self {
        Self {
            start,
            pointer,
            ..*self
        }
    }

    /// Where the window goes with the pointer at `at`: a move takes it the pointer's way
    /// from the start; a resize moves its edges that way, to a size of whole logical pixels
    /// within its limits and at least 1 × 1, the other edges where they were.
    pub(crate) fn rect_at(&self, at: Point<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
        let (dx, dy) = (at.x() - self.pointer.x(), at.y() - self.pointer.y());
        let start = self.start;
        let rect = match self.interaction {
            Interaction::Move => Rect::new(
                Point::new(start.left() + dx, start.top() + dy),
                start.size(),
            ),
            Interaction::Resize(edges) => {
                let SizeLimits { min, max } = self.limits;
                let w = resized(
                    start.width(),
                    dx,
                    (edges.left, edges.right),
                    (min.w(), max.w()),
                );
                let h = resized(
                    start.height(),
                    dy,
                    (edges.top, edges.bottom),
                    (min.h(), max.h()),
                );
                let size = Size::new(w, h).expect("a size of at least 1 × 1");
                Rect::new(self.origin_for(size), size)
            }
        };
        rect.expect("a finite rectangle")
    }

    /// Where a window this drag resizes goes once its client took `size`: the edges the
    /// drag does not move stay where they were. A move keeps its own position.
    pub(crate) fn origin_for(&self, size: Size<f64, GlobalLogical>) -> Point<f64, GlobalLogical> {
        let start = self.start;
        let Interaction::Resize(edges) = self.interaction else {
            return start.origin();
        };
        Point::new(
            if edges.left {
                start.right() - size.w()
            } else {
                start.left()
            },
            if edges.top {
                start.bottom() - size.h()
            } else {
                start.top()
            },
        )
    }
}

/// One side of a resized window, `len` long at the start, the pointer `d` along it, which
/// of its (start, end) edges move: whole pixels within the (min, max) limits (0: none) and
/// at least 1. With neither edge moving, `len`.
fn resized(len: f64, d: f64, moves: (bool, bool), (min, max): (f64, f64)) -> f64 {
    let len = match moves {
        (true, _) => len - d,
        (false, true) => len + d,
        (false, false) => return len,
    };
    let len = len.round().max(min);
    let len = if max > 0.0 { len.min(max) } else { len };
    len.max(1.0)
}

#[cfg(test)]
mod tests {
    use koke_geom::{GlobalLogical, Point, Rect, Size};

    use super::{Drag, Interaction, ResizeEdges, SizeLimits};

    fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
        Point::new(x, y)
    }

    fn size(w: f64, h: f64) -> Size<f64, GlobalLogical> {
        Size::new(w, h).expect("a valid size")
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(at(x, y), size(w, h)).expect("a valid rect")
    }

    fn unlimited() -> SizeLimits {
        SizeLimits {
            min: size(0.0, 0.0),
            max: size(0.0, 0.0),
        }
    }

    fn resize(edges: ResizeEdges, limits: SizeLimits) -> Drag {
        Drag::new(
            Interaction::Resize(edges),
            rect(100.0, 100.0, 200.0, 150.0),
            at(110.0, 120.0),
            limits,
        )
    }

    const BOTTOM_RIGHT: ResizeEdges = ResizeEdges {
        left: false,
        right: true,
        top: false,
        bottom: true,
    };
    const TOP_LEFT: ResizeEdges = ResizeEdges {
        left: true,
        right: false,
        top: true,
        bottom: false,
    };

    #[test]
    fn the_nearest_corner_is_by_the_halves_of_the_window() {
        let window = rect(100.0, 100.0, 200.0, 150.0);
        assert_eq!(
            ResizeEdges::nearest_corner(window, at(110.0, 120.0)),
            TOP_LEFT
        );
        assert_eq!(
            ResizeEdges::nearest_corner(window, at(200.0, 175.0)),
            BOTTOM_RIGHT,
            "the middle belongs to the right and bottom halves"
        );
    }

    #[test]
    fn a_move_takes_the_window_the_pointers_way() {
        let drag = Drag::new(
            Interaction::Move,
            rect(100.0, 100.0, 200.0, 150.0),
            at(110.0, 120.0),
            unlimited(),
        );
        assert_eq!(
            drag.rect_at(at(160.5, 90.0)),
            rect(150.5, 70.0, 200.0, 150.0)
        );
        assert_eq!(drag.origin_for(size(10.0, 10.0)), at(100.0, 100.0));
    }

    #[test]
    fn a_rebased_move_goes_on_from_its_new_start() {
        let drag = Drag::new(
            Interaction::Move,
            rect(0.0, 0.0, 1280.0, 800.0),
            at(640.0, 16.0),
            unlimited(),
        )
        .rebased(rect(600.0, 30.0, 64.0, 48.0), at(632.0, 46.0));
        assert_eq!(drag.pointer(), at(632.0, 46.0));
        assert_eq!(
            drag.rect_at(at(700.0, 100.0)),
            rect(668.0, 84.0, 64.0, 48.0)
        );
        assert_eq!(drag.interaction(), Interaction::Move);
    }

    #[test]
    fn a_resize_moves_its_edges_and_keeps_the_others() {
        let grow = resize(BOTTOM_RIGHT, unlimited());
        assert_eq!(
            grow.rect_at(at(140.0, 100.0)),
            rect(100.0, 100.0, 230.0, 130.0)
        );

        let shrink = resize(TOP_LEFT, unlimited());
        assert_eq!(
            shrink.rect_at(at(140.0, 100.0)),
            rect(130.0, 80.0, 170.0, 170.0),
            "the right and bottom edges stay at 300 and 250"
        );
    }

    #[test]
    fn a_resize_moves_only_its_edges() {
        let right = ResizeEdges {
            right: true,
            ..ResizeEdges::default()
        };
        assert_eq!(
            resize(right, unlimited()).rect_at(at(160.0, 500.0)),
            rect(100.0, 100.0, 250.0, 150.0),
            "the pointer's way down does not change the height"
        );
    }

    #[test]
    fn a_resize_is_whole_pixels_within_the_limits_and_at_least_one() {
        let limits = SizeLimits {
            min: size(150.0, 0.0),
            max: size(0.0, 160.0),
        };
        let drag = resize(BOTTOM_RIGHT, limits);
        assert_eq!(
            drag.rect_at(at(10.0, 500.4)),
            rect(100.0, 100.0, 150.0, 160.0),
            "the minimum width and the maximum height"
        );
        assert_eq!(
            drag.rect_at(at(1000.4, -1000.0)),
            rect(100.0, 100.0, 1090.0, 1.0),
            "no maximum width; no minimum height, but 1"
        );

        let anchored = resize(TOP_LEFT, limits);
        assert_eq!(
            anchored.rect_at(at(500.0, 500.0)),
            rect(150.0, 249.0, 150.0, 1.0),
            "the right and bottom edges stay where they were"
        );
    }

    #[test]
    fn the_size_the_client_took_keeps_the_edges_the_resize_does_not_move() {
        let anchored = resize(TOP_LEFT, unlimited());
        assert_eq!(anchored.origin_for(size(180.0, 90.0)), at(120.0, 160.0));

        let grow = resize(BOTTOM_RIGHT, unlimited());
        assert_eq!(grow.origin_for(size(180.0, 90.0)), at(100.0, 100.0));
    }
}
