// SPDX-License-Identifier: GPL-3.0-or-later
//! The paints of a decoration's Aero fills (m6-plan 3.62, 4.3a; ADR-031 decision 38): how a
//! draw mixes with the scene ([`BlendMode`]), and what fills a rounded rectangle besides one
//! color ([`Paint`]: a gradient of up to [`Gradient::MAX_STOPS`] stops, or an image placed by
//! its [`ImageFit`]).
//!
//! Colors are blend-space values (ADR-004): a gradient interpolates its stops' straight
//! values and premultiplies after (ADR-031 decision 22); an image's samples are drawn as they
//! are, times its tint.

use koke_geom::{Framebuffer, Point, Rect, Size};

use super::{Filter, Premultiplied, Sampling};

/// How a draw mixes with the scene under it (m6-plan 4.3a's blend formula, CP-M6-0): `s` the
/// draw's premultiplied color, `d` the scene's.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    /// Source-over: `s + d(1 − αs)`, alpha alike.
    #[default]
    Normal,
    /// Added: `s + d`; alpha `αd` (a light adds the same through a transparent layer).
    Add,
    /// Screened: `cs + cd − cs·cd`; alpha `αs + αd(1 − αs)`.
    Screen,
    /// Multiplied: `cs·cd + cs(1 − αd) + cd(1 − αs)`; alpha `αs + αd(1 − αs)`. Over the
    /// scene, which is opaque, the second term is 0 and is not drawn; in a layer (an
    /// isolated group) it is.
    Multiply,
}

/// A color of a gradient's stop: straight (not premultiplied) blend-space red, green, blue
/// and alpha.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Straight(pub [f32; 4]);

impl Straight {
    /// Premultiplied.
    pub fn premultiplied(self) -> Premultiplied {
        let [r, g, b, a] = self.0;
        Premultiplied([r * a, g * a, b * a, a])
    }
}

/// One stop of a [`Gradient`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GradientStop {
    /// Where along the gradient, `0..=1`.
    pub offset: f32,
    /// Its color.
    pub color: Straight,
}

/// The geometry of a [`Gradient`], in the units of the shape it fills.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GradientShape {
    /// Along the line from `from` (offset 0) to `to` (offset 1); a point's offset is its
    /// projection on the line.
    Linear {
        /// Offset 0.
        from: Point<f64, Framebuffer>,
        /// Offset 1.
        to: Point<f64, Framebuffer>,
    },
    /// Around `center`: a point's offset is its distance over `radius`.
    Radial {
        /// Offset 0.
        center: Point<f64, Framebuffer>,
        /// The distance of offset 1.
        radius: f64,
    },
}

/// A gradient of 1 to [`Gradient::MAX_STOPS`] stops. Before its first stop it has the
/// first stop's color, past its last the last's (it pads); between two stops it mixes their
/// straight colors linearly, then premultiplies. Two stops at one offset make a hard edge.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    shape: GradientShape,
    stops: Vec<GradientStop>,
}

impl Gradient {
    /// The most stops a gradient draws (koke-ui's `limits::STOPS`).
    pub const MAX_STOPS: usize = 8;

    /// A gradient of `shape` through `stops`, `None` without a stop or with a value that is
    /// not finite. The offsets are clamped to `0..=1` and made ascending (each at least the
    /// one before it). Of more than [`Gradient::MAX_STOPS`] stops (an animation's look that
    /// went past the declared limit), the first `MAX_STOPS − 1` and the last are kept, so
    /// that the gradient still ends in its last color.
    pub fn new(shape: GradientShape, stops: &[GradientStop]) -> Option<Self> {
        let finite_shape = match shape {
            GradientShape::Linear { from, to } => [from.x(), from.y(), to.x(), to.y()]
                .iter()
                .all(|v| v.is_finite()),
            GradientShape::Radial { center, radius } => [center.x(), center.y(), radius]
                .iter()
                .all(|v| v.is_finite()),
        };
        let finite_stops = stops
            .iter()
            .all(|s| s.offset.is_finite() && s.color.0.iter().all(|c| c.is_finite()));
        if stops.is_empty() || !finite_shape || !finite_stops {
            return None;
        }
        let kept: Vec<GradientStop> = if stops.len() > Self::MAX_STOPS {
            let mut kept = stops[..Self::MAX_STOPS - 1].to_vec();
            kept.extend(stops.last().copied());
            kept
        } else {
            stops.to_vec()
        };
        let mut floor = 0.0f32;
        let stops = kept
            .into_iter()
            .map(|s| {
                floor = s.offset.clamp(0.0, 1.0).max(floor);
                GradientStop { offset: floor, ..s }
            })
            .collect();
        Some(Self { shape, stops })
    }

    /// Its geometry.
    pub fn shape(&self) -> GradientShape {
        self.shape
    }

    /// Its stops, 1 to [`Gradient::MAX_STOPS`], their offsets ascending in `0..=1`.
    pub fn stops(&self) -> &[GradientStop] {
        &self.stops
    }

    /// The offset of point `p` (unclamped): its projection on a linear gradient's line, its
    /// distance from a radial gradient's center over the radius. A line of no length or a
    /// radius of 0 puts every point at offset 1.
    pub fn offset_at(&self, p: Point<f64, Framebuffer>) -> f64 {
        match self.shape {
            GradientShape::Linear { from, to } => {
                let (dx, dy) = (to.x() - from.x(), to.y() - from.y());
                let len2 = dx * dx + dy * dy;
                if len2 <= 0.0 {
                    return 1.0;
                }
                ((p.x() - from.x()) * dx + (p.y() - from.y()) * dy) / len2
            }
            GradientShape::Radial { center, radius } => {
                if radius <= 0.0 {
                    return 1.0;
                }
                (p.x() - center.x()).hypot(p.y() - center.y()) / radius
            }
        }
    }

    /// The premultiplied color at offset `t` (clamped to `0..=1`).
    pub fn color_at(&self, t: f64) -> [f64; 4] {
        let t = t.clamp(0.0, 1.0);
        let straight = |s: &GradientStop| s.color.0.map(f64::from);
        let first = &self.stops[0];
        let color = if t < f64::from(first.offset) {
            straight(first)
        } else {
            let next = self.stops.iter().position(|s| f64::from(s.offset) > t);
            match next {
                None => straight(self.stops.last().expect("a stop")),
                Some(i) => {
                    let (a, b) = (&self.stops[i - 1], &self.stops[i]);
                    let span = f64::from(b.offset) - f64::from(a.offset);
                    let w = (t - f64::from(a.offset)) / span;
                    let (ca, cb) = (straight(a), straight(b));
                    std::array::from_fn(|c| ca[c] + (cb[c] - ca[c]) * w)
                }
            }
        };
        let [r, g, b, a] = color;
        [r * a, g * a, b * a, a]
    }
}

/// How an image fills the frame it is fixed to (koke-ui's `Fit`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImageFit {
    /// Stretched over the frame.
    Stretch,
    /// Repeated at its own size from the frame's top-left corner.
    Tile,
    /// Scaled, keeping its proportions, to the smallest size that covers the frame,
    /// centered on it; what falls outside is cut.
    Cover,
}

impl ImageFit {
    /// Where one copy of an image of `image` size (in scene px) lies when it fills `frame`,
    /// and whether it repeats.
    pub fn place(
        self,
        frame: Rect<f64, Framebuffer>,
        image: Size<f64, Framebuffer>,
    ) -> (Rect<f64, Framebuffer>, bool) {
        match self {
            Self::Stretch => (frame, false),
            Self::Tile => {
                let copy = Rect::new(frame.origin(), image).unwrap_or(frame);
                (copy, true)
            }
            Self::Cover => {
                let scale = (frame.width() / image.w()).max(frame.height() / image.h());
                let (w, h) = (image.w() * scale, image.h() * scale);
                let left = frame.left() + (frame.width() - w) / 2.0;
                let top = frame.top() + (frame.height() - h) / 2.0;
                (
                    Rect::from_edges(left, top, left + w, top + h).unwrap_or(frame),
                    false,
                )
            }
        }
    }
}

/// What an image fill is fixed to ([`ImagePaint::anchor`]).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageAnchor {
    /// The shape: the copy lies in the shape's units, and the shape's map moves, scales and
    /// turns the image with it.
    #[default]
    Shape,
    /// The target: the copy lies in the units the shape's map maps onto (the scene's, or a
    /// layer's), and the image stays there while the map moves the shape over it.
    Target,
}

/// An image fill ([`Paint::Image`]): the sampled rectangle of the texture stretched over
/// `copy` (in the shape's units, or the target's: `anchor`), repeated across the plane if
/// `tile`, else drawn once (nothing outside it), then multiplied by `tint`, over nothing or
/// `over_black`.
/// [`ImageFit::place`] gives `copy` and `tile` from the frame the image is fixed to (a
/// node's box, the window, the output).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ImagePaint {
    /// The sampled rectangle of the texture and its turn, as a plane's.
    pub sampling: Sampling,
    /// Where one copy of the image lies.
    pub copy: Rect<f64, Framebuffer>,
    /// The units `copy` lies in.
    pub anchor: ImageAnchor,
    /// Whether the copies repeat in both directions.
    pub tile: bool,
    /// Whether opaque black lies under it: the shape is opaque then, whatever the image shows
    /// there, its edges covered once.
    pub over_black: bool,
    /// Multiplies the premultiplied samples: `[a; 4]` is an opacity of `a`.
    pub tint: Premultiplied,
    /// The filter.
    pub filter: Filter,
}

/// What fills a rounded rectangle besides one color ([`DrawOp::Paint`](super::DrawOp::Paint)).
#[derive(Clone, Debug, PartialEq)]
pub enum Paint<T> {
    /// A gradient.
    Gradient(Gradient),
    /// An image.
    Image {
        /// The texture.
        tex: T,
        /// How it is placed.
        image: ImagePaint,
    },
}

impl<T> Paint<T> {
    /// The texture it samples, if any.
    pub fn texture(&self) -> Option<&T> {
        match self {
            Paint::Gradient(_) => None,
            Paint::Image { tex, .. } => Some(tex),
        }
    }
}
