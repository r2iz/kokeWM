// SPDX-License-Identifier: GPL-3.0-or-later
//! The post-processing of an output's frame (ADR-027 decision 12, m4-plan E17 and E18): the
//! frame's encodes show the scene through a [`Warp`], each target pixel sampling the scene
//! where the warp maps its center. The scene itself is drawn as without it; the encode
//! reads all of it ([`FrameRecorder::post_process`](crate::FrameRecorder::post_process)).

use koke_geom::{Framebuffer, Point};

use crate::ops::Filter;

/// How a frame's encodes show its scene.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Warp {
    /// The scene magnified by `factor` (at least 1) about `center`: the point at `center`
    /// stays there, a target point `d` away from it shows the scene `d / factor` away (a
    /// screen zoom about the pointer: Wayfire's zoom, m4-plan E18).
    Zoom {
        /// The fixed point, in the scene's pixels.
        center: Point<f64, Framebuffer>,
        /// The magnification.
        factor: f64,
        /// How the scene is sampled: [`Filter::Nearest`] or [`Filter::Linear`].
        filter: Filter,
    },
    /// The scene magnified within `radius` of `center`, by `zoom` at the center and less
    /// towards the edge, where it is 1 with no seam (a fisheye lens: m4-plan E17). Outside
    /// the circle, the scene as it is. Sampled linearly.
    Fisheye {
        /// The middle of the lens, in the scene's pixels.
        center: Point<f64, Framebuffer>,
        /// The lens's radius, in the scene's pixels.
        radius: f64,
        /// The magnification at the middle (at least 1).
        zoom: f64,
    },
}

impl Warp {
    /// The scene point a target point `p` shows.
    pub fn source(&self, p: Point<f64, Framebuffer>) -> Point<f64, Framebuffer> {
        match *self {
            Warp::Zoom { center, factor, .. } => {
                let magnifies = factor > 1.0 && factor.is_finite();
                if !magnifies {
                    return p;
                }
                Point::new(
                    center.x() + (p.x() - center.x()) / factor,
                    center.y() + (p.y() - center.y()) / factor,
                )
            }
            Warp::Fisheye {
                center,
                radius,
                zoom,
            } => {
                let (dx, dy) = (p.x() - center.x(), p.y() - center.y());
                let d = dx.hypot(dy);
                let magnifies = radius > 0.0 && zoom > 1.0 && zoom.is_finite();
                if !magnifies || d >= radius {
                    return p;
                }
                let k = lens_scale(d / radius, zoom);
                Point::new(center.x() + dx * k, center.y() + dy * k)
            }
        }
    }

    /// How the scene is sampled.
    pub fn filter(&self) -> Filter {
        match self {
            Warp::Zoom { filter, .. } => *filter,
            Warp::Fisheye { .. } => Filter::Linear,
        }
    }
}

/// How much of its distance from a fisheye's middle a target point `r` of the way to its
/// edge (in [0, 1)) shows: `1 / zoom` at the middle, rising by a smoothstep of `r` to 1 at
/// the edge, where the lens's slope is 1 too, so the scene joins it without a seam. (The
/// curve is kokeWM's: Wayfire's lens is matched by its values, not its formula; 推論.)
/// `encode.frag` computes the same.
fn lens_scale(r: f64, zoom: f64) -> f64 {
    let least = 1.0 / zoom;
    least + (1.0 - least) * r * r * (3.0 - 2.0 * r)
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Point};

    use super::Warp;
    use crate::ops::Filter;

    fn at(x: f64, y: f64) -> Point<f64, Framebuffer> {
        Point::new(x, y)
    }

    fn close(a: Point<f64, Framebuffer>, b: (f64, f64)) -> bool {
        (a.x() - b.0).abs() < 1e-9 && (a.y() - b.1).abs() < 1e-9
    }

    /// A zoom keeps its center and shows each point's distance from it shrunk by its factor;
    /// a factor of 1 (or less, or not finite) is the scene as it is.
    #[test]
    fn a_zoom_magnifies_about_its_center() {
        let zoom = |factor| Warp::Zoom {
            center: at(100.0, 50.0),
            factor,
            filter: Filter::Nearest,
        };
        assert!(close(zoom(2.0).source(at(100.0, 50.0)), (100.0, 50.0)));
        assert!(close(zoom(2.0).source(at(140.0, 30.0)), (120.0, 40.0)));
        assert!(close(zoom(4.0).source(at(0.0, 0.0)), (75.0, 37.5)));
        for factor in [1.0, 0.5, f64::NAN] {
            assert!(
                close(zoom(factor).source(at(7.0, 9.0)), (7.0, 9.0)),
                "{factor}"
            );
        }
    }

    /// A fisheye magnifies by its zoom at its middle, less towards its edge, and leaves the
    /// scene as it is on and past the edge; the source moves outwards with the target point
    /// (no fold), and towards the edge its distance meets the target's.
    #[test]
    fn a_fisheye_magnifies_most_at_its_middle_and_not_past_its_edge() {
        let lens = Warp::Fisheye {
            center: at(500.0, 400.0),
            radius: 450.0,
            zoom: 7.0,
        };
        assert!(close(lens.source(at(500.0, 400.0)), (500.0, 400.0)));
        let near = lens.source(at(500.7, 400.0));
        assert!(((near.x() - 500.0) - 0.1).abs() < 1e-3, "{near:?}");
        for p in [at(950.0, 400.0), at(500.0, 900.0), at(10.0, 10.0)] {
            assert!(close(lens.source(p), (p.x(), p.y())), "{p:?}");
        }
        let mut last = 0.0;
        for i in 1..=450 {
            let d = f64::from(i);
            let s = lens.source(at(500.0 + d, 400.0)).x() - 500.0;
            assert!(s > last && s <= d + 1e-9, "at {d}: {s}");
            last = s;
        }
        let edge = lens.source(at(949.0, 400.0)).x() - 500.0;
        assert!((edge - 449.0).abs() < 0.01, "{edge}");
        let flat = Warp::Fisheye {
            center: at(0.0, 0.0),
            radius: 0.0,
            zoom: 7.0,
        };
        assert!(close(flat.source(at(3.0, 4.0)), (3.0, 4.0)));
    }
}
