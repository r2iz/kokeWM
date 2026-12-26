// SPDX-License-Identifier: GPL-3.0-or-later
//! The sky ([`DrawOp::Sky`](super::DrawOp::Sky)): an image wrapped around the eye, infinitely
//! far away, of which each pixel shows the direction it is seen in. The image reaches from
//! straight up (its top row) to straight down, its middle straight ahead of the sky.

use std::f64::consts::{PI, TAU};

use koke_geom::{Buffer, Framebuffer, Point, Rect, Size};

/// How the image goes round the sky.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SkyWrap {
    /// Over the half turn ahead, and mirrored over the half behind: any image joins itself.
    Mirrored,
    /// Over the whole turn, its edges joined behind. The texture's last column repeats its
    /// first, for the linear filter across the joint, and is no part of the image.
    Around,
}

/// How a sky is drawn ([`DrawOp::Sky`](super::DrawOp::Sky)).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SkyDraw {
    /// The drawn rectangle.
    pub dst: Rect<i32, Framebuffer>,
    /// The matrix, by rows, that takes a scene point `(x, y, 1)` to the direction it is seen
    /// in: right, down and ahead of the sky (of any length).
    pub view: [[f64; 3]; 3],
    /// How the image goes round.
    pub wrap: SkyWrap,
    /// Multiplies every channel: an opacity.
    pub alpha: f32,
}

impl SkyDraw {
    /// The point of a texture of `texture` size that scene point `p` shows; `None` if its
    /// direction is not finite or has no length.
    pub fn texture_point(
        &self,
        p: Point<f64, Framebuffer>,
        texture: Size<i32, Buffer>,
    ) -> Option<Point<f64, Buffer>> {
        let [right, down, ahead] = self.view.map(|[x, y, one]| x * p.x() + y * p.y() + one);
        let length = (right * right + down * down + ahead * ahead).sqrt();
        if !length.is_finite() || length <= 0.0 {
            return None;
        }
        let turn = right.atan2(ahead);
        let (w, h) = (f64::from(texture.w()), f64::from(texture.h()));
        let x = match self.wrap {
            SkyWrap::Mirrored => {
                let across = (turn / PI + 0.5).abs();
                w * if across > 1.0 { 2.0 - across } else { across }
            }
            SkyWrap::Around => 0.5 + (turn / TAU + 0.5).rem_euclid(1.0) * (w - 1.0),
        };
        let y = h * (0.5 + (down / length).clamp(-1.0, 1.0).asin() / PI);
        Some(Point::new(x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sky seen on a 200x100 scene whose middle is `turn` right of ahead, 45° half across.
    fn seen(turn: f64, wrap: SkyWrap) -> SkyDraw {
        let (s, c) = turn.sin_cos();
        SkyDraw {
            dst: Rect::from_edges(0, 0, 200, 100).unwrap(),
            view: [
                [c / 100.0, 0.0, -c + s],
                [0.0, 1.0 / 100.0, -0.5],
                [-s / 100.0, 0.0, s + c],
            ],
            wrap,
            alpha: 1.0,
        }
    }

    fn at(sky: &SkyDraw, x: f64, y: f64) -> (f64, f64) {
        let size = Size::new(361, 180).unwrap();
        let p = sky.texture_point(Point::new(x, y), size).unwrap();
        (p.x(), p.y())
    }

    fn close(a: (f64, f64), b: (f64, f64)) {
        assert!(
            (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9,
            "{a:?} != {b:?}"
        );
    }

    #[test]
    fn the_middle_of_the_image_is_ahead_and_its_right_half_to_the_right() {
        for wrap in [SkyWrap::Around, SkyWrap::Mirrored] {
            close(at(&seen(0.0, wrap), 100.0, 50.0), (180.5, 90.0));
        }
        // 45° right of ahead: an eighth of a whole turn, a quarter of the half turn.
        close(at(&seen(0.0, SkyWrap::Around), 200.0, 50.0), (225.5, 90.0));
        close(
            at(&seen(0.0, SkyWrap::Mirrored), 200.0, 50.0),
            (361.0 * 0.75, 90.0),
        );
        let above = at(&seen(0.0, SkyWrap::Around), 100.0, 0.0);
        assert!(above.1 < 90.0, "the image's top half is up: {above:?}");
    }

    /// Straight behind, both sides of the joint show the same place of the image: its edges'
    /// columns, one a copy of the other, or the same edge.
    #[test]
    fn the_image_joins_itself_behind() {
        let step = 1e-9;
        let (a, b) = (
            at(&seen(PI - step, SkyWrap::Around), 100.0, 50.0).0,
            at(&seen(PI + step, SkyWrap::Around), 100.0, 50.0).0,
        );
        assert!(
            (a - 360.5).abs() < 1e-3 && (b - 0.5).abs() < 1e-3,
            "{a} {b}"
        );
        let (a, b) = (
            at(&seen(PI / 2.0 - step, SkyWrap::Mirrored), 100.0, 50.0).0,
            at(&seen(PI / 2.0 + step, SkyWrap::Mirrored), 100.0, 50.0).0,
        );
        assert!(
            (a - 361.0).abs() < 1e-3 && (b - 361.0).abs() < 1e-3,
            "{a} {b}"
        );
        let behind = at(&seen(PI, SkyWrap::Mirrored), 100.0, 50.0).0;
        assert!((behind - 180.5).abs() < 1e-6, "its middle again: {behind}");
    }

    #[test]
    fn a_direction_without_length_shows_nothing() {
        let mut sky = seen(0.0, SkyWrap::Around);
        sky.view = [[0.0; 3]; 3];
        let size = Size::new(4, 4).unwrap();
        assert!(sky.texture_point(Point::new(1.0, 1.0), size).is_none());
        sky.view[0][0] = f64::NAN;
        assert!(sky.texture_point(Point::new(1.0, 1.0), size).is_none());
    }
}
