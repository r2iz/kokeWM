// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a point of a tablet is on the desktop: the tablet as its user holds it (turned
//! round for a left hand, or turned with the output it shows), the part of it in use, and
//! the rectangle of the desktop that part spans.

use koke_geom::{GlobalLogical, Point, Rect, Transform};

use super::ToolAxes;
use crate::input::constraint::clamp;

/// How the user lays a tablet onto the desktop.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Fit {
    /// The part in use as the user sees the tablet: x, y, width and height, as fractions.
    pub(crate) area: [f64; 4],
    /// That part is cut, about its middle, to the shape of what it spans.
    pub(crate) keep_aspect: bool,
    /// The tablet lies the other way round.
    pub(crate) left_handed: bool,
}

impl Fit {
    /// All of the device onto all of what it spans.
    pub(crate) const WHOLE: Self = Self {
        area: [0.0, 0.0, 1.0, 1.0],
        keep_aspect: false,
        left_handed: false,
    };

    /// This fit of a tablet whose screen shows what it is laid onto in `picture` of itself
    /// alone (x, y, width and height, as fractions), black around it.
    pub(crate) fn within(self, picture: [f64; 4]) -> Self {
        let [x, y, w, h] = self.area;
        let [left, top, width, height] = picture;
        Self {
            area: [x + left * w, y + top * h, width * w, height * h],
            ..self
        }
    }
}

/// A tablet laid onto a rectangle of the desktop.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Space {
    turn: Transform,
    left_handed: bool,
    /// The left and top edge and the size of the part in use, as fractions of the tablet as
    /// the user sees it.
    area: [f64; 4],
    target: Rect<f64, GlobalLogical>,
}

impl Space {
    /// A tablet of `size_mm` laid onto `target` as `fit` says; `turn` is the transform of
    /// the output whose picture the tablet shows (`Normal` for one that shows none).
    pub(crate) fn new(
        fit: &Fit,
        size_mm: Option<[f64; 2]>,
        turn: Transform,
        target: Rect<f64, GlobalLogical>,
    ) -> Self {
        let [mut x, mut y, mut w, mut h] = fit.area;
        if fit.keep_aspect
            && let Some([across, down]) = size_mm
            && target.width() > 0.0
            && target.height() > 0.0
        {
            let (across, down) = if turn.swaps_axes() {
                (down, across)
            } else {
                (across, down)
            };
            let wider = (across * w * target.height()) / (down * h * target.width());
            if wider > 1.0 {
                x += (w - w / wider) / 2.0;
                w /= wider;
            } else if wider > 0.0 {
                y += (h - h * wider) / 2.0;
                h *= wider;
            }
        }
        Self {
            turn,
            left_handed: fit.left_handed,
            area: [x, y, w, h],
            target,
        }
    }

    /// Where `at` of the tablet is on the desktop: a point outside the part in use is at the
    /// edge of what it spans, whose own right and bottom edges are the next one's. None for no
    /// point at all (a device may report anything).
    pub(crate) fn place(&self, at: [f64; 2]) -> Option<Point<f64, GlobalLogical>> {
        if !at.iter().all(|v| v.is_finite()) {
            return None;
        }
        let [u, v] = self.seen(at);
        let [x, y, w, h] = self.area;
        let along = |v: f64, from: f64, size: f64| ((v - from) / size).clamp(0.0, 1.0);
        let at = Point::new(
            self.target.left() + along(u, x, w) * self.target.width(),
            self.target.top() + along(v, y, h) * self.target.height(),
        );
        Some(clamp(at, &self.target))
    }

    /// A direction on the tablet as the user sees it.
    pub(crate) fn direction(&self, d: [f64; 2]) -> [f64; 2] {
        let [x0, y0] = self.seen([0.0, 0.0]);
        let [x, y] = self.seen(d);
        [x - x0, y - y0]
    }

    /// The tilt and the rotation of `axes` as the user sees them.
    pub(crate) fn turned(&self, axes: ToolAxes) -> ToolAxes {
        ToolAxes {
            tilt: axes.tilt.map(|tilt| self.direction(tilt)),
            rotation: axes.rotation.map(|degrees| {
                if self.turn == Transform::Normal && !self.left_handed {
                    return degrees;
                }
                let (sin, cos) = degrees.to_radians().sin_cos();
                let [x, y] = self.direction([sin, -cos]);
                x.atan2(-y).to_degrees().rem_euclid(360.0)
            }),
            ..axes
        }
    }

    /// Point `at` of the tablet, as fractions of the tablet as the user sees it: the point
    /// [`Transform::transform_rect_in`] gives for a picture of size 1.
    fn seen(&self, at: [f64; 2]) -> [f64; 2] {
        let [u, v] = if self.left_handed {
            at.map(|v| 1.0 - v)
        } else {
            at
        };
        match self.turn {
            Transform::Normal => [u, v],
            Transform::_90 => [1.0 - v, u],
            Transform::_180 => [1.0 - u, 1.0 - v],
            Transform::_270 => [v, 1.0 - u],
            Transform::Flipped => [1.0 - u, v],
            Transform::Flipped90 => [v, u],
            Transform::Flipped180 => [u, 1.0 - v],
            Transform::Flipped270 => [1.0 - v, 1.0 - u],
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Size};

    use super::*;

    const WHOLE: Fit = Fit {
        area: [0.0, 0.0, 1.0, 1.0],
        keep_aspect: false,
        left_handed: false,
    };

    fn target() -> Rect<f64, GlobalLogical> {
        Rect::from_edges(100.0, 50.0, 1700.0, 950.0).expect("a rectangle")
    }

    fn placed(space: &Space, at: [f64; 2]) -> (f64, f64) {
        let at = space.place(at).expect("a point");
        (at.x(), at.y())
    }

    /// How far short of the target's right and bottom edges its last point is.
    const SHORT: f64 = 1.0 / 256.0;

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < SHORT + 1e-6 && (a.1 - b.1).abs() < SHORT + 1e-6
    }

    #[test]
    fn the_whole_tablet_spans_the_whole_target() {
        let space = Space::new(&WHOLE, None, Transform::Normal, target());
        assert_eq!(placed(&space, [0.0, 0.0]), (100.0, 50.0));
        assert_eq!(placed(&space, [0.5, 0.5]), (900.0, 500.0));
        assert_eq!(placed(&space, [1.0, 1.0]), (1700.0 - SHORT, 950.0 - SHORT));
        assert_eq!(space.place([f64::NAN, 0.5]), None);
        assert_eq!(space.place([0.5, f64::INFINITY]), None);
    }

    /// The target is half-open, as an output is: the next one begins at its right and bottom
    /// edges.
    #[test]
    fn no_point_of_the_tablet_is_off_its_target() {
        for turn in Transform::ALL {
            for left_handed in [false, true] {
                for area in [[0.0, 0.0, 1.0, 1.0], [0.25, 0.25, 0.5, 0.5]] {
                    let fit = Fit {
                        area,
                        left_handed,
                        ..WHOLE
                    };
                    let space = Space::new(&fit, None, turn, target());
                    for x in [-0.5, 0.0, 0.5, 1.0, 1.5] {
                        for y in [-0.5, 0.0, 0.5, 1.0, 1.5] {
                            let at = space.place([x, y]).expect("a point");
                            let within = target().contains_point(at);
                            assert!(within, "{turn:?} {fit:?} ({x}, {y}): {at:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_part_of_the_tablet_spans_the_target_and_the_rest_is_its_edge() {
        let fit = Fit {
            area: [0.25, 0.5, 0.5, 0.5],
            ..WHOLE
        };
        let space = Space::new(&fit, None, Transform::Normal, target());
        assert_eq!(placed(&space, [0.25, 0.5]), (100.0, 50.0));
        assert_eq!(placed(&space, [0.5, 0.75]), (900.0, 500.0));
        assert_eq!(placed(&space, [0.0, 0.0]), (100.0, 50.0));
        assert_eq!(placed(&space, [0.9, 1.2]), (1700.0 - SHORT, 950.0 - SHORT));
    }

    #[test]
    fn a_kept_aspect_makes_a_millimetre_as_long_both_ways() {
        let fit = Fit {
            keep_aspect: true,
            ..WHOLE
        };
        for size in [[200.0, 200.0], [300.0, 100.0], [160.0, 90.0]] {
            let space = Space::new(&fit, Some(size), Transform::Normal, target());
            let middle = placed(&space, [0.5, 0.5]);
            assert!(near(middle, (900.0, 500.0)), "{size:?}: {middle:?}");
            let right = placed(&space, [0.5 + 1.0 / size[0], 0.5]);
            let below = placed(&space, [0.5, 0.5 + 1.0 / size[1]]);
            let (across, down) = (right.0 - middle.0, below.1 - middle.1);
            assert!((across - down).abs() < 1e-6, "{size:?}: {across} {down}");
        }
        let unknown = Space::new(&fit, None, Transform::Normal, target());
        assert_eq!(placed(&unknown, [1.0, 0.0]), (1700.0 - SHORT, 50.0));
    }

    #[test]
    fn a_kept_aspect_of_a_turned_display_goes_by_its_turned_size() {
        let fit = Fit {
            keep_aspect: true,
            ..WHOLE
        };
        let tall = Rect::from_edges(0.0, 0.0, 900.0, 1600.0).expect("a rectangle");
        let space = Space::new(&fit, Some([160.0, 90.0]), Transform::_90, tall);
        assert!(near(placed(&space, [0.0, 0.0]), (900.0, 0.0)));
        assert!(near(placed(&space, [1.0, 1.0]), (0.0, 1600.0)));
    }

    #[test]
    fn a_left_handed_tablet_lies_the_other_way_round() {
        let fit = Fit {
            left_handed: true,
            ..WHOLE
        };
        let space = Space::new(&fit, None, Transform::Normal, target());
        assert_eq!(placed(&space, [0.0, 0.0]), (1700.0 - SHORT, 950.0 - SHORT));
        assert_eq!(space.direction([3.0, -2.0]), [-3.0, 2.0]);
        let axes = space.turned(ToolAxes {
            pressure: Some(0.5),
            tilt: Some([10.0, -20.0]),
            rotation: Some(30.0),
            ..ToolAxes::default()
        });
        assert_eq!(axes.pressure, Some(0.5));
        assert_eq!(axes.tilt, Some([-10.0, 20.0]));
        let rotation = axes.rotation.expect("a rotation");
        assert!((rotation - 210.0).abs() < 1e-6, "{rotation}");
    }

    #[test]
    fn a_turned_display_puts_the_tool_where_it_touches_the_picture() {
        let mode = Size::<i32, Framebuffer>::new(1600, 900).expect("a size");
        for turn in Transform::ALL {
            let shown = turn.transform_size::<i32, _, GlobalLogical>(mode);
            let target = Rect::from_size(shown).to_f64();
            let space = Space::new(&WHOLE, None, turn, target);
            for (x, y) in [(0, 0), (1600, 0), (400, 90), (1600, 900)] {
                let pixel = Rect::from_edges(x, y, x, y).expect("a point");
                let seen = turn.transform_rect_in(pixel, mode).expect("in range");
                let at = placed(&space, [f64::from(x) / 1600.0, f64::from(y) / 900.0]);
                let seen = (f64::from(seen.left()), f64::from(seen.top()));
                assert!(near(at, seen), "{turn:?} ({x}, {y}): {at:?} {seen:?}");
            }
        }
    }

    #[test]
    fn a_turned_display_turns_the_tilt_and_the_rotation() {
        let square = Rect::from_edges(0.0, 0.0, 100.0, 100.0).expect("a rectangle");
        let space = Space::new(&WHOLE, None, Transform::_90, square);
        let axes = space.turned(ToolAxes {
            tilt: Some([10.0, 0.0]),
            rotation: Some(0.0),
            ..ToolAxes::default()
        });
        assert_eq!(axes.tilt, Some([0.0, 10.0]), "right is down");
        let rotation = axes.rotation.expect("a rotation");
        assert!((rotation - 90.0).abs() < 1e-6, "{rotation}");

        // Both turn as a step on the picture does, however it is turned or mirrored.
        for turn in Transform::ALL {
            let space = Space::new(&WHOLE, None, turn, square);
            let axes = space.turned(ToolAxes {
                tilt: Some([10.0, 20.0]),
                rotation: Some(30.0),
                ..ToolAxes::default()
            });
            let step = |to: [f64; 2]| {
                let (from, to) = (placed(&space, [0.5, 0.5]), placed(&space, to));
                [to.0 - from.0, to.1 - from.1]
            };
            let [x, y] = step([0.6, 0.7]);
            let tilt = axes.tilt.expect("a tilt");
            assert!(near((x, y), (tilt[0], tilt[1])), "{turn:?}: {tilt:?}");
            // 30 degrees clockwise of up.
            let (sin, cos) = 30f64.to_radians().sin_cos();
            let [x, y] = step([0.5 + 0.1 * sin, 0.5 - 0.1 * cos]);
            let (sin, cos) = axes.rotation.expect("a rotation").to_radians().sin_cos();
            assert!(near((x, y), (10.0 * sin, -10.0 * cos)), "{turn:?}");
        }
    }
}
