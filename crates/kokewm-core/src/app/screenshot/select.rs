// SPDX-License-Identifier: GPL-3.0-or-later
//! What the user's pointer selects on a pick's cover (m6-plan 4.6, X2 and X3): an area
//! dragged out with the left button, held once the button is let go and dragged again by a
//! corner's handle, or a click (which the pick reads as the window or the screen under it).
//! Pure: points are the desktop's logical pixels, and the selection is whole pixels.
//!
//! | Press on | Then | Release |
//! |---|---|---|
//! | a held area's corner handle | the corner follows the pointer, the opposite one stays | the area is held ([`Released::Area`]) |
//! | anywhere else | past [`DRAG`] logical pixels, an area from the press to the pointer | the area is held ([`Released::Area`]), or none if it has no pixel |
//! | anywhere else | not past [`DRAG`] | a click there ([`Released::Click`]); a held area stays |

use koke_geom::{GlobalLogical, Point, Rect};

/// How far the pointer moves from its press before the press is a drag, in logical pixels.
pub(crate) const DRAG: f64 = 3.0;
/// How near a corner of the held area a press takes its handle, in logical pixels.
pub(crate) const HANDLE_REACH: f64 = 8.0;

/// What the pointer selects on a cover.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Selection {
    /// The area the user let go of, until another press drags anew.
    held: Option<Rect<i32, GlobalLogical>>,
    /// What the button down does.
    gesture: Option<Gesture>,
}

/// What the left button down does.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Gesture {
    /// Pressed at `at`, not dragged yet.
    Pressed { at: Point<f64, GlobalLogical> },
    /// An area from `fixed` to the pointer at `to`.
    Dragging {
        fixed: Point<f64, GlobalLogical>,
        to: Point<f64, GlobalLogical>,
    },
}

/// What a release of the left button made of its press.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Released {
    /// Nothing (no press, or a drag that ended with no pixel).
    Nothing,
    /// A click at the point (the press and the release no more than [`DRAG`] apart).
    Click(Point<f64, GlobalLogical>),
    /// The area dragged out, held now.
    Area(Rect<i32, GlobalLogical>),
}

impl Selection {
    /// The area shown: the one being dragged, else the one held.
    pub(crate) fn area(&self) -> Option<Rect<i32, GlobalLogical>> {
        match self.gesture {
            Some(Gesture::Dragging { fixed, to }) => spanned(fixed, to),
            _ => self.held,
        }
    }

    /// Whether an area is being dragged or held (the window under the pointer is no
    /// candidate then).
    pub(crate) fn has_area(&self) -> bool {
        self.area().is_some() || matches!(self.gesture, Some(Gesture::Dragging { .. }))
    }

    /// The left button went down at `at`.
    pub(crate) fn pressed(&mut self, at: Point<f64, GlobalLogical>) {
        let handle = self.held.and_then(|held| {
            corners(held)
                .into_iter()
                .enumerate()
                .find(|(_, corner)| distance(*corner, at) <= HANDLE_REACH)
                .map(|(n, _)| corners(held)[(n + 2) % 4])
        });
        self.gesture = Some(match handle {
            Some(fixed) => Gesture::Dragging { fixed, to: at },
            None => Gesture::Pressed { at },
        });
    }

    /// The pointer moved to `at`: whether the area shown changed.
    pub(crate) fn moved(&mut self, at: Point<f64, GlobalLogical>) -> bool {
        let before = self.area();
        self.gesture = match self.gesture {
            Some(Gesture::Pressed { at: from }) if distance(from, at) > DRAG => {
                Some(Gesture::Dragging {
                    fixed: from,
                    to: at,
                })
            }
            Some(Gesture::Dragging { fixed, .. }) => Some(Gesture::Dragging { fixed, to: at }),
            other => other,
        };
        self.area() != before
    }

    /// The left button went up at `at`: what its press made.
    pub(crate) fn released(&mut self, at: Point<f64, GlobalLogical>) -> Released {
        self.moved(at);
        match self.gesture.take() {
            None => Released::Nothing,
            Some(Gesture::Pressed { at }) => Released::Click(at),
            Some(Gesture::Dragging { fixed, to }) => match spanned(fixed, to) {
                Some(area) => {
                    self.held = Some(area);
                    Released::Area(area)
                }
                None => {
                    self.held = None;
                    Released::Nothing
                }
            },
        }
    }

    /// The press of the left button is taken back: it made nothing.
    pub(crate) fn forget_press(&mut self) {
        self.gesture = None;
    }

    /// The area held, if one is (what Enter chooses).
    pub(crate) fn held(&self) -> Option<Rect<i32, GlobalLogical>> {
        self.held
    }
}

/// The corners of `area`, clockwise from the top left.
pub(crate) fn corners(area: Rect<i32, GlobalLogical>) -> [Point<f64, GlobalLogical>; 4] {
    let (l, t) = (f64::from(area.left()), f64::from(area.top()));
    let (r, b) = (f64::from(area.right()), f64::from(area.bottom()));
    [
        Point::new(l, t),
        Point::new(r, t),
        Point::new(r, b),
        Point::new(l, b),
    ]
}

/// The whole pixels between `a` and `b` (each edge rounded); none without a pixel.
fn spanned(
    a: Point<f64, GlobalLogical>,
    b: Point<f64, GlobalLogical>,
) -> Option<Rect<i32, GlobalLogical>> {
    let edge = |v: f64| v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let (left, right) = (edge(a.x().min(b.x())), edge(a.x().max(b.x())));
    let (top, bottom) = (edge(a.y().min(b.y())), edge(a.y().max(b.y())));
    if right <= left || bottom <= top {
        return None;
    }
    Rect::from_edges(left, top, right, bottom).ok()
}

fn distance(a: Point<f64, GlobalLogical>, b: Point<f64, GlobalLogical>) -> f64 {
    (a.x() - b.x()).hypot(a.y() - b.y())
}

#[cfg(test)]
mod tests {
    use koke_geom::Size;

    use super::*;

    fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
        Point::new(x, y)
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
    }

    /// A drag past the threshold is an area from the press to the pointer, in whole pixels
    /// whichever way it goes; released, it is held.
    #[test]
    fn a_drag_selects_an_area_and_holds_it() {
        let mut s = Selection::default();
        s.pressed(at(100.4, 50.6));
        assert!(!s.moved(at(102.0, 51.0)), "within the threshold");
        assert_eq!(s.area(), None);
        assert!(s.moved(at(40.2, 10.0)), "a drag up and left");
        assert_eq!(s.area(), Some(rect(40, 10, 60, 41)));
        assert_eq!(
            s.released(at(30.0, 20.0)),
            Released::Area(rect(30, 20, 70, 31))
        );
        assert_eq!(s.held(), Some(rect(30, 20, 70, 31)));
        assert_eq!(s.area(), s.held());
        assert!(!s.moved(at(500.0, 500.0)), "the held area stays");
    }

    /// A press and a release no more than the threshold apart is a click there, and a held
    /// area stays through it.
    #[test]
    fn a_press_that_does_not_drag_is_a_click() {
        let mut s = Selection::default();
        s.pressed(at(10.0, 10.0));
        s.moved(at(12.0, 11.0));
        assert_eq!(s.released(at(12.0, 11.0)), Released::Click(at(10.0, 10.0)));
        assert_eq!(s.held(), None);

        s.pressed(at(0.0, 0.0));
        s.released(at(50.0, 40.0));
        s.pressed(at(200.0, 200.0));
        assert_eq!(
            s.released(at(201.0, 200.0)),
            Released::Click(at(200.0, 200.0))
        );
        assert_eq!(s.held(), Some(rect(0, 0, 50, 40)));
        assert_eq!(s.released(at(0.0, 0.0)), Released::Nothing, "no press");
    }

    /// A press on a held area's corner takes its handle: that corner follows the pointer,
    /// the opposite one stays (also past it: the area turns over).
    #[test]
    fn a_handle_drags_its_corner() {
        let mut s = Selection::default();
        s.pressed(at(10.0, 10.0));
        s.released(at(110.0, 60.0));
        s.pressed(at(106.0, 64.0));
        assert!(s.moved(at(150.0, 90.0)));
        assert_eq!(s.area(), Some(rect(10, 10, 140, 80)));
        assert_eq!(
            s.released(at(150.0, 90.0)),
            Released::Area(rect(10, 10, 140, 80))
        );
        s.pressed(at(12.0, 8.0));
        s.released(at(200.0, 100.0));
        assert_eq!(
            s.held(),
            Some(rect(150, 90, 50, 10)),
            "turned over the fixed corner"
        );
    }

    /// A press elsewhere drags a new area; a drag that ends with no pixel holds none.
    #[test]
    fn a_new_drag_replaces_the_held_area_and_an_empty_one_clears_it() {
        let mut s = Selection::default();
        s.pressed(at(0.0, 0.0));
        s.released(at(50.0, 50.0));
        s.pressed(at(300.0, 300.0));
        s.moved(at(320.0, 330.0));
        assert_eq!(s.area(), Some(rect(300, 300, 20, 30)));
        assert!(s.has_area());
        assert_eq!(
            s.released(at(320.0, 330.0)),
            Released::Area(rect(300, 300, 20, 30))
        );
        s.pressed(at(0.0, 0.0));
        s.moved(at(10.0, 0.2));
        assert!(s.has_area(), "a drag with no pixel yet");
        assert_eq!(s.area(), None);
        assert_eq!(s.released(at(10.0, 0.2)), Released::Nothing);
        assert_eq!(s.held(), None);
        assert!(!s.has_area());
    }

    #[test]
    fn the_corners_go_clockwise_from_the_top_left() {
        assert_eq!(
            corners(rect(-5, 2, 10, 20)),
            [at(-5.0, 2.0), at(5.0, 2.0), at(5.0, 22.0), at(-5.0, 22.0)]
        );
    }
}
