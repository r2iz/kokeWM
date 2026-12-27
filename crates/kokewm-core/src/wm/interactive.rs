// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's move or resize of a window (m2-plan 3.17), as geometry: where the window goes
//! as the pointer moves from where the drag started. A resize keeps the client's size
//! limits and the edges it does not move; the client takes the size it is asked for when it
//! commits, so the position that keeps those edges follows the size it took.

use koke_geom::{Affine2, GlobalLogical, Point, Rect, Size};

use super::turn::WindowTurn;

/// Which edges of a window a resize moves.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ResizeEdges {
    pub(crate) left: bool,
    pub(crate) right: bool,
    pub(crate) top: bool,
    pub(crate) bottom: bool,
}

impl ResizeEdges {
    /// The opposite corner or the midpoint of the opposite edge.
    fn anchor(self, frame: Rect<f64, GlobalLogical>) -> Point<f64, GlobalLogical> {
        let fixed = |lo, hi, first, last| match (first, last) {
            (true, _) => hi,
            (_, true) => lo,
            _ => (lo + hi) / 2.0,
        };
        Point::new(
            fixed(frame.left(), frame.right(), self.left, self.right),
            fixed(frame.top(), frame.bottom(), self.top, self.bottom),
        )
    }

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

impl SizeLimits {
    /// The size nearest `size` that the limits allow, in whole pixels, at least 1 a side.
    pub(crate) fn nearest(&self, size: Size<f64, GlobalLogical>) -> Size<f64, GlobalLogical> {
        Size::new(
            within(size.w(), (self.min.w(), self.max.w())),
            within(size.h(), (self.min.h(), self.max.h())),
        )
        .unwrap_or(size)
    }
}

/// One move or resize, from where the window and the pointer were when it started.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Drag {
    interaction: Interaction,
    start: Rect<f64, GlobalLogical>,
    pointer: Point<f64, GlobalLogical>,
    limits: SizeLimits,
    turn: WindowTurn,
}

impl Drag {
    /// A drag from `start` with the frame at its current orientation.
    pub(crate) fn new(
        interaction: Interaction,
        start: Rect<f64, GlobalLogical>,
        pointer: Point<f64, GlobalLogical>,
        limits: SizeLimits,
        turn: WindowTurn,
    ) -> Self {
        Self {
            interaction,
            start,
            pointer,
            limits,
            turn,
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

    /// Restart a resize from the committed frame only when its axes changed.
    pub(crate) fn reoriented_resize(
        &self,
        frame: Rect<f64, GlobalLogical>,
        pointer: Point<f64, GlobalLogical>,
        turn: WindowTurn,
    ) -> Option<Self> {
        if self.interaction == Interaction::Move || self.turn == turn {
            return None;
        }
        Some(Self {
            turn,
            ..self.rebased(frame, pointer)
        })
    }

    /// The same drag of a window that is turned no more, the pointer at `at`: it goes on from the
    /// size it takes the window to there, the edges it keeps where they were.
    pub(crate) fn straightened(&self, at: Point<f64, GlobalLogical>) -> Self {
        if self.interaction == Interaction::Move || self.turn == WindowTurn::default() {
            return *self;
        }
        let size = self.rect_at(at).unwrap_or(self.start).size();
        let upright = Self {
            turn: WindowTurn::default(),
            ..*self
        };
        let start = Rect::new(upright.origin_for(size), size).unwrap_or(self.start);
        upright.rebased(start, at)
    }

    /// Where the window goes with the pointer at `at`: a move takes it the pointer's way
    /// from the start; a resize moves its edges that way, to a size of whole logical pixels
    /// within its limits and at least 1 × 1. Skip motion with no stable projection.
    pub(crate) fn rect_at(
        &self,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let (dx, dy) = (at.x() - self.pointer.x(), at.y() - self.pointer.y());
        let start = self.start;
        match self.interaction {
            Interaction::Move => Rect::new(
                Point::new(start.left() + dx, start.top() + dy),
                start.size(),
            )
            .ok(),
            Interaction::Resize(edges) => {
                let size = if self.turn.tilt.is_flat() {
                    let delta = Affine2::<GlobalLogical>::rotation(-self.turn.rotation)
                        .map(Point::new(dx, dy));
                    self.resized_by(edges, delta.x(), delta.y())?
                } else {
                    self.tilted_size(edges, dx, dy)?
                };
                Rect::new(self.origin_for(size), size).ok()
            }
        }
    }

    fn resized_by(&self, edges: ResizeEdges, dx: f64, dy: f64) -> Option<Size<f64, GlobalLogical>> {
        if !dx.is_finite() || !dy.is_finite() {
            return None;
        }
        let SizeLimits { min, max } = self.limits;
        let w = resized(
            self.start.width(),
            dx,
            (edges.left, edges.right),
            (min.w(), max.w()),
        );
        let h = resized(
            self.start.height(),
            dy,
            (edges.top, edges.bottom),
            (min.h(), max.h()),
        );
        Size::new(w, h).ok()
    }

    /// The projected span from the fixed point to its opposite follows the pointer.
    fn tilted_size(
        &self,
        edges: ResizeEdges,
        dx: f64,
        dy: f64,
    ) -> Option<Size<f64, GlobalLogical>> {
        let start = self.start;
        let center = Point::new(
            start.left() + start.width() / 2.0,
            start.top() + start.height() / 2.0,
        );
        let inverse = self.turn.projection(start).inverse()?;
        let [[a, b], [c, d]] = inverse.jacobian(center).ok()?;
        let (u, v) = (a * dx + b * dy, c * dx + d * dy);
        // A nearly edge-on plane can magnify a small motion without bound.
        const MAX_GAIN: f64 = 8.0;
        let displacement = u.hypot(v);
        let limit = (MAX_GAIN * dx.hypot(dy)).min(f64::from(i32::MAX));
        if !displacement.is_finite() || displacement > limit {
            return None;
        }

        // At opposite points the perspective divisors are w and 2-w. Their
        // projected span is the centre-linearized span divided by w*(2-w).
        let divisor = |frame| {
            let w = self.turn.projection(frame).homogeneous(edges.anchor(frame))[2];
            w * (2.0 - w)
        };
        let anchor = edges.anchor(start);
        let x = 2.0 * (center.x() - anchor.x());
        let y = 2.0 * (center.y() - anchor.y());
        let mut scale = divisor(start);
        let target = (x / scale + u, y / scale + v);
        let mut size = start.size();
        // The camera distance depends on the new size. Refine only this scalar.
        for _ in 0..8 {
            size = self.resized_by(edges, target.0 * scale - x, target.1 * scale - y)?;
            let next = divisor(Rect::from_size(size));
            if (next - scale).abs() < 1e-9 {
                break;
            }
            scale += 0.75 * (next - scale);
        }
        Some(size)
    }

    /// Where a window this drag resizes goes once its client took `size`: the edges the
    /// drag does not move stay where they were. A move keeps its own position.
    pub(crate) fn origin_for(&self, size: Size<f64, GlobalLogical>) -> Point<f64, GlobalLogical> {
        let start = self.start;
        let Interaction::Resize(edges) = self.interaction else {
            return start.origin();
        };
        if !self.turn.tilt.is_flat() {
            if size == start.size() {
                return start.origin();
            }
            let frame = Rect::from_size(size);
            let fixed = self.turn.projection(start).map(edges.anchor(start));
            let local = self.turn.projection(frame).map(edges.anchor(frame));
            return match (fixed, local) {
                (Ok(a), Ok(b)) => Point::new(a.x() - b.x(), a.y() - b.y()),
                _ => start.origin(),
            };
        }
        if self.turn.rotation != 0.0 {
            // Half the accepted growth shifts the centre towards the dragged edges.
            let dw = (size.w() - start.width()) / 2.0;
            let dh = (size.h() - start.height()) / 2.0;
            let shift = Affine2::<GlobalLogical>::rotation(self.turn.rotation).map(Point::new(
                if edges.left { -dw } else { dw },
                if edges.top { -dh } else { dh },
            ));
            return Point::new(start.left() + shift.x() - dw, start.top() + shift.y() - dh);
        }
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
    within(len, (min, max))
}

/// `len` in whole pixels within the (min, max) limits (0: none), at least 1.
fn within(len: f64, (min, max): (f64, f64)) -> f64 {
    let len = len.round().max(min);
    let len = if max > 0.0 { len.min(max) } else { len };
    len.max(1.0)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, SQRT_2};

    use koke_geom::{GlobalLogical, Point, Rect, Size};

    use super::{Drag, Interaction, ResizeEdges, SizeLimits};
    use crate::wm::turn::{Tilt, WindowTurn};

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
            WindowTurn::default(),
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
            WindowTurn {
                rotation: FRAC_PI_2,
                tilt: Tilt::default().rotated(0.5, 0.3),
            },
        );
        assert_eq!(
            drag.rect_at(at(160.5, 90.0)).unwrap(),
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
            WindowTurn::default(),
        )
        .rebased(rect(600.0, 30.0, 64.0, 48.0), at(632.0, 46.0));
        assert_eq!(drag.pointer(), at(632.0, 46.0));
        assert_eq!(
            drag.rect_at(at(700.0, 100.0)).unwrap(),
            rect(668.0, 84.0, 64.0, 48.0)
        );
        assert_eq!(drag.interaction(), Interaction::Move);
    }

    #[test]
    fn a_resize_moves_its_edges_and_keeps_the_others() {
        let grow = resize(BOTTOM_RIGHT, unlimited());
        assert_eq!(
            grow.rect_at(at(140.0, 100.0)).unwrap(),
            rect(100.0, 100.0, 230.0, 130.0)
        );

        let shrink = resize(TOP_LEFT, unlimited());
        assert_eq!(
            shrink.rect_at(at(140.0, 100.0)).unwrap(),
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
            resize(right, unlimited())
                .rect_at(at(160.0, 500.0))
                .unwrap(),
            rect(100.0, 100.0, 250.0, 150.0),
            "the pointer's way down does not change the height"
        );
    }

    #[test]
    fn a_quarter_turned_right_edge_follows_vertical_motion_only() {
        let drag = Drag::new(
            Interaction::Resize(ResizeEdges {
                right: true,
                ..ResizeEdges::default()
            }),
            rect(100.0, 100.0, 200.0, 150.0),
            at(200.0, 275.0),
            unlimited(),
            WindowTurn {
                rotation: FRAC_PI_2,
                ..WindowTurn::default()
            },
        );
        assert_eq!(
            drag.rect_at(at(155.0, 305.0)).unwrap(),
            rect(85.0, 115.0, 230.0, 150.0)
        );
        assert_eq!(drag.origin_for(size(210.0, 150.0)), at(95.0, 105.0));
    }

    #[test]
    fn a_rotated_corner_keeps_the_opposite_corner_when_width_is_limited() {
        let drag = Drag::new(
            Interaction::Resize(TOP_LEFT),
            rect(100.0, 100.0, 200.0, 150.0),
            at(110.0, 120.0),
            SizeLimits {
                max: size(220.0, 0.0),
                ..unlimited()
            },
            WindowTurn {
                rotation: FRAC_PI_4,
                ..WindowTurn::default()
            },
        );
        // Local motion (-40, -20) grows both sides by 20 after clamping.
        let next = drag
            .rect_at(at(110.0 - 10.0 * SQRT_2, 120.0 - 30.0 * SQRT_2))
            .unwrap();
        assert_eq!(next.size(), size(220.0, 170.0));
        assert!((next.left() - 90.0).abs() < 1e-9);
        assert!((next.top() - (90.0 - 10.0 * SQRT_2)).abs() < 1e-9);
    }

    #[test]
    fn tilted_resize_follows_the_corner_across_a_change_in_camera_distance() {
        let turn = WindowTurn {
            rotation: 0.4,
            tilt: Tilt::default().rotated(0.7, -0.4),
        };
        let start = rect(80.0, 60.0, 360.0, 270.0);
        let project = |frame| turn.projection(frame).project(frame).unwrap().corners();
        let [fixed, _, grip, _] = project(start);
        let drag = Drag::new(
            Interaction::Resize(BOTTOM_RIGHT),
            start,
            grip,
            unlimited(),
            turn,
        );
        assert_eq!(drag.rect_at(grip), Some(start));
        assert_eq!(drag.rect_at(at(f64::INFINITY, 0.0)), None);
        assert_eq!(drag.rect_at(at(1e25, 1e25)), None);
        let [base, _, end, _] = project(rect(80.0, 60.0, 520.0, 330.0));
        let target = at(
            fixed.x() + end.x() - base.x(),
            fixed.y() + end.y() - base.y(),
        );
        let next = drag.rect_at(target).unwrap();
        let [anchor, _, corner, _] = project(next);
        assert!((anchor.x() - fixed.x()).hypot(anchor.y() - fixed.y()) < 1e-8);
        assert!((corner.x() - target.x()).hypot(corner.y() - target.y()) < 1.0);

        let accepted = size(490.0, 320.0);
        let frame = Rect::new(drag.origin_for(accepted), accepted).unwrap();
        let anchor = project(frame)[0];
        assert!((anchor.x() - fixed.x()).hypot(anchor.y() - fixed.y()) < 1e-8);
    }

    #[test]
    fn a_tilted_edge_keeps_the_opposite_midpoint_and_obeys_limits() {
        let turn = WindowTurn {
            rotation: 0.2,
            tilt: Tilt::default().rotated(0.8, 0.35),
        };
        let start = rect(100.0, 100.0, 200.0, 150.0);
        let midpoint = |frame: Rect<f64, GlobalLogical>, left| {
            let x = if left { frame.left() } else { frame.right() };
            turn.projection(frame)
                .map(at(x, frame.top() + frame.height() / 2.0))
                .unwrap()
        };
        let fixed = midpoint(start, false);
        let drag = Drag::new(
            Interaction::Resize(ResizeEdges {
                left: true,
                ..ResizeEdges::default()
            }),
            start,
            midpoint(start, true),
            SizeLimits {
                max: size(240.0, 0.0),
                ..unlimited()
            },
            turn,
        );
        for width in [220.0, 300.0] {
            let desired = rect(100.0, 100.0, width, 150.0);
            let base = midpoint(desired, false);
            let end = midpoint(desired, true);
            let next = drag
                .rect_at(at(
                    fixed.x() + end.x() - base.x(),
                    fixed.y() + end.y() - base.y(),
                ))
                .unwrap();
            assert!((next.width() - width.min(240.0)).abs() < 1e-8);
            assert!((next.height() - 150.0).abs() < 1e-8);
            let anchor = midpoint(next, false);
            assert!((anchor.x() - fixed.x()).hypot(anchor.y() - fixed.y()) < 1e-8);
        }
    }

    #[test]
    fn a_nearly_edge_on_resize_cannot_request_an_enormous_window() {
        let start = rect(100.0, 100.0, 200.0, 150.0);
        for yaw in [FRAC_PI_2, FRAC_PI_2 - 1e-8] {
            let turn = WindowTurn {
                tilt: Tilt::default().rotated(yaw, 0.0),
                ..WindowTurn::default()
            };
            let drag = Drag::new(
                Interaction::Resize(BOTTOM_RIGHT),
                start,
                at(200.0, 175.0),
                unlimited(),
                turn,
            );
            assert_eq!(drag.rect_at(at(202.0, 175.0)), None);
            assert_eq!(drag.rect_at(at(f64::NAN, 175.0)), None);
        }
    }

    #[test]
    fn a_resize_is_whole_pixels_within_the_limits_and_at_least_one() {
        let limits = SizeLimits {
            min: size(150.0, 0.0),
            max: size(0.0, 160.0),
        };
        let drag = resize(BOTTOM_RIGHT, limits);
        assert_eq!(
            drag.rect_at(at(10.0, 500.4)).unwrap(),
            rect(100.0, 100.0, 150.0, 160.0),
            "the minimum width and the maximum height"
        );
        assert_eq!(
            drag.rect_at(at(1000.4, -1000.0)).unwrap(),
            rect(100.0, 100.0, 1090.0, 1.0),
            "no maximum width; no minimum height, but 1"
        );

        let anchored = resize(TOP_LEFT, limits);
        assert_eq!(
            anchored.rect_at(at(500.0, 500.0)).unwrap(),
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
