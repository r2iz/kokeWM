// SPDX-License-Identifier: GPL-3.0-or-later
//! Composition operations of one frame, in the scene's Framebuffer space.
//!
//! Pure data shared by the GPU `FrameRecorder`, the CPU reference `RefFrame` and the
//! Smithay adapter's conversion functions. The texture handle is a type parameter.
//!
//! Besides M1a's integer quads, an operation may draw a texture on a plane placed with
//! fractional coordinates and mapped by a homography ([`DrawOp::Plane`], one texture, and
//! [`DrawOp::Crossfade`], two blended into one), or a shape given by its signed distance
//! ([`DrawOp::Sdf`]: rounded rectangles filled or bordered, their Gaussian shadows, line
//! segments), or on a bent surface ([`DrawOp::Mesh`]: wobbly's Bézier patch, squeezimize's
//! squeeze; [`MeshSurface`]). Those operations blend, and cover the pixels along their edges by the
//! screen-space distance to the edge (no multisampling): a pixel whose center lies half a
//! pixel inside is covered, one half a pixel outside is not, so an axis-aligned shape on
//! whole pixels draws exactly as an integer quad (m4-plan 3 の 12, 3 の 14).
//!
//! A texture's samples are blend-space values unless its draw says how they become ones
//! ([`TextureColor`]: a color-managed surface's decode and its window's adaptation to the
//! output, ADR-029 decisions 22–24); a crossfade or a mesh only adapts (its textures are
//! layers and snapshots of decoded surfaces). A YCbCr texture of two planes is drawn by
//! [`DrawOp::TextureYuv`].
//!
//! A window's effect drawn by a user's fragment shader (M7, m7-plan 4.7) is
//! [`DrawOp::User`]: the plane or mesh of the built-in draw with the user's pipeline, which
//! draws that built-in draw instead where no pipeline is ready ([`UserDraw::fallback`]).
//!
//! A decoration's Aero paints (M6, ADR-031 decision 38) add a rounded rectangle filled by a
//! gradient or an image ([`DrawOp::Paint`]), a blend mode besides source-over for any
//! blending operation ([`DrawOp::Blended`]), and the backdrop blur: a capture blurred by a
//! [`BlurFilter`] ([`BackdropEffect::Blur`]) drawn back within a rounded rectangle
//! ([`DrawOp::Glass`]), or on a bent surface where a mask says ([`DrawOp::MeshGlass`]: a
//! window's glass while fx bends it).
//!
//! A sky ([`DrawOp::Sky`]) shows an image by the direction each pixel is seen in, behind a
//! cube. What a cube's bent face shows is drawn in pieces ([`DrawOp::Pieces`]).

use koke_color::{AdaptKind, OutputAdapt, SurfaceDecode, YcbcrDecode};
use koke_geom::{Buffer, Framebuffer, Homography, Point, Rect, Size, Transform};

use crate::backdrop::BackdropKey;

mod blur;
mod mesh;
mod paint;
mod piece;
mod sky;
mod user;

pub use blur::{BlurFilter, Glass, GlassId};
pub(crate) use mesh::MESH_MARGIN_PX;
#[cfg(any(test, feature = "testing"))]
pub(crate) use mesh::MeshVertex;
pub(crate) use mesh::bottom_leads;
pub use mesh::{MESH_CELLS, MeshDraw, MeshPart, MeshSurface};
pub use paint::{
    BlendMode, Gradient, GradientShape, GradientStop, ImageAnchor, ImageFit, ImagePaint, Paint,
    Straight,
};
pub use piece::Piece;
pub use sky::{SkyDraw, SkyWrap};
pub use user::{MAX_MESH_VALUES, MAX_PLANE_VALUES, UserDraw, UserSecond, UserSurface, UserValues};

/// A color with premultiplied alpha: red, green, blue, alpha.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Premultiplied(pub [f32; 4]);

/// Texture filtering.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    /// Nearest texel.
    Nearest,
    /// Bilinear.
    Linear,
    /// Trilinear over the texture's mip levels, anisotropic (koke-gpu's `LinearMipmap`): for
    /// a texture with a mip chain drawn smaller than it is. On a texture of one level it is
    /// [`Filter::Linear`].
    LinearMipmap,
}

/// How a texture is mapped onto its destination.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TextureDraw {
    /// The sampled rectangle of the texture, in buffer pixels.
    pub src: Rect<f64, Buffer>,
    /// The drawn rectangle.
    pub dst: Rect<i32, Framebuffer>,
    /// The buffer transform composed with the output transform: how `src` is turned
    /// before it is stretched over `dst` (see [`TextureDraw::src_point`]).
    pub uv_transform: Transform,
    /// The texture's rows are stored bottom-up: buffer row `y` is stored at
    /// `height - 1 - y`.
    pub y_invert: bool,
    /// The rows a y-inverted picture's `src` was moved down by, onto its image's rows
    /// ([`TextureDraw::within_picture`]: the image's rows past the picture); 0 otherwise. The
    /// chroma of a 4:2:0 picture is not moved: its plane is the picture's own.
    pub added_rows: u32,
    /// The opacity multiplied into the texture.
    pub alpha: f32,
    /// The filter.
    pub filter: Filter,
    /// How the samples become blend-space values; the default leaves them as they are.
    pub color: TextureColor,
}

/// How the samples of a drawn texture become blend-space values (ADR-029 decisions 9, 10,
/// 22–24): a color-managed surface's decode, then its window's adaptation to the output,
/// both optional. Without either (the default), the samples are blend-space values already
/// and are drawn as they are: untagged content, and M4's layers and snapshots.
///
/// The decode is the same on every output; the adaptation is the window's on this output.
/// The window's opacity and the edge's coverage come after both.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TextureColor {
    /// How the surface's samples read into the blend space; `None`: they are blend-space
    /// values (a layer, a snapshot, untagged content).
    pub decode: Option<SurfaceDecode>,
    /// The window's adaptation to the output, after the decode; `None`: none.
    pub adapt: Option<OutputAdapt>,
}

impl TextureColor {
    /// Samples that are blend-space values, drawn as they are.
    pub const BLEND_SPACE: Self = Self {
        decode: None,
        adapt: None,
    };

    /// A surface's `decode`, then its window's `adapt` (if any).
    pub fn decoded(decode: SurfaceDecode, adapt: Option<OutputAdapt>) -> Self {
        Self {
            decode: Some(decode),
            adapt,
        }
    }

    /// Blend-space samples (a window's layer of decoded surfaces) adapted to the output.
    pub fn adapted(adapt: OutputAdapt) -> Self {
        Self {
            decode: None,
            adapt: Some(adapt),
        }
    }

    /// Whether drawing leaves the samples as they are: no decode, the identity
    /// ([`SurfaceDecode::is_identity`]) or untagged content (an FP16 buffer's values as they
    /// are: CP-M5b-2 I2-2), and no adaptation or one that does nothing. Such a texture is
    /// drawn as M1a to M4 draw every texture.
    pub fn is_blend_space(&self) -> bool {
        self.decode
            .is_none_or(|d| d.is_identity() || d.is_untagged())
            && self.adapt.is_none_or(|a| a.kind() == AdaptKind::None)
    }

    /// The YCbCr part of the decode, for a YCbCr surface ([`DrawOp::TextureYuv`]).
    pub fn ycbcr(&self) -> Option<YcbcrDecode> {
        self.decode.and_then(|d| d.ycbcr())
    }
}

/// The color paths of the draws (m5b-plan E3, 6.4): which of the color-managed parts of the
/// draw shaders they take, beyond drawing their samples as they are. The estimate of a
/// frame's cost keeps frames apart by them (a frame that takes a path none before it took
/// may cost more than any of them), and the measurement of the paths' cost compares frames
/// with and without each.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ColorPaths {
    /// A color-managed surface's samples are decoded into the blend space (its transfer
    /// function, primaries and luminances; not the identity or untagged content).
    pub decode: bool,
    /// A YCbCr surface's two planes are sampled and converted to RGB
    /// ([`DrawOp::TextureYuv`]).
    pub yuv: bool,
    /// A window is adapted to the output (the clamp or the tone curve, and the gamut map).
    pub adapt: bool,
}

impl ColorPaths {
    /// No color path: the samples are drawn as they are.
    pub const NONE: Self = Self {
        decode: false,
        yuv: false,
        adapt: false,
    };
}

impl std::ops::BitOr for ColorPaths {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self {
            decode: self.decode || other.decode,
            yuv: self.yuv || other.yuv,
            adapt: self.adapt || other.adapt,
        }
    }
}

/// The radii of the corners of a rectangle, in its units: top-left, top-right,
/// bottom-right, bottom-left. Zero is a square corner.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct CornerRadii(pub [f64; 4]);

impl CornerRadii {
    /// Square corners.
    pub const SQUARE: Self = Self([0.0; 4]);

    /// The same radius at every corner.
    pub fn uniform(r: f64) -> Self {
        Self([r; 4])
    }

    /// Whether every corner is square.
    pub fn is_square(&self) -> bool {
        self.0.iter().all(|&r| r == 0.0)
    }

    /// The radii a `width`x`height` rectangle can have: each within 0 and half the shorter
    /// side, NaN read as 0.
    pub fn fitted(self, width: f64, height: f64) -> Self {
        let max = (width.min(height) / 2.0).max(0.0);
        Self(
            self.0
                .map(|r| if r.is_nan() { 0.0 } else { r.clamp(0.0, max) }),
        )
    }
}

/// A rectangle with rounded corners, in the scene's Framebuffer space.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RoundedRect {
    /// The rectangle.
    pub rect: Rect<f64, Framebuffer>,
    /// The radii of its corners ([`CornerRadii::fitted`] to it when drawn).
    pub radii: CornerRadii,
}

impl RoundedRect {
    /// The shape spread by `by` (a shadow's or a glow's spread; negative shrinks it): each
    /// edge moved out by `by`, and each rounded corner's radius grown by `by` (a square
    /// corner stays square), as CSS spreads a box shadow. A rectangle shrunk past its middle
    /// is empty at its middle. `by` not finite leaves the shape as it is.
    pub fn spread(self, by: f64) -> Self {
        if !by.is_finite() || by == 0.0 {
            return self;
        }
        let r = &self.rect;
        let (cx, cy) = ((r.left() + r.right()) / 2.0, (r.top() + r.bottom()) / 2.0);
        let left = (r.left() - by).min(cx);
        let top = (r.top() - by).min(cy);
        let rect = Rect::from_edges(
            left,
            top,
            (r.right() + by).max(left),
            (r.bottom() + by).max(top),
        )
        .unwrap_or(self.rect);
        let radii = CornerRadii(
            self.radii
                .0
                .map(|v| if v > 0.0 { (v + by).max(0.0) } else { v }),
        );
        Self { rect, radii }
    }
}

/// Which rectangle of a texture is sampled, and how it is turned: as in [`TextureDraw`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Sampling {
    /// The sampled rectangle of the texture, in buffer pixels.
    pub src: Rect<f64, Buffer>,
    /// How `src` is turned before it is stretched over the plane (see
    /// [`TextureDraw::uv_transform`]).
    pub uv_transform: Transform,
    /// The texture's rows are stored bottom-up.
    pub y_invert: bool,
}

/// Where a plane is drawn: a rectangle of the scene's Framebuffer space mapped by a
/// homography, with rounded corners.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PlanePlace {
    /// The plane before `transform`: where an identity `transform` draws it.
    pub plane: Rect<f64, Framebuffer>,
    /// The map of the plane onto the scene: the identity for a plain (fractional)
    /// placement, an affine map for a 2D effect, a projective one for a window plane seen
    /// in perspective. A plane any of whose corners does not project in front of the near
    /// plane, or that is seen edge-on, draws nothing ([`koke_geom::ProjectionError`]).
    pub transform: Homography<Framebuffer, Framebuffer>,
    /// The radii of the plane's corners, in the plane's units (before `transform`).
    pub radii: CornerRadii,
}

/// How far past a plane, in screen pixels, its drawn quad reaches: the pixels whose centers lie
/// less than half a pixel outside its edge are drawn.
pub(crate) const PLANE_MARGIN_PX: f64 = 1.0;

/// A texture drawn on a plane ([`DrawOp::Plane`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PlaneDraw {
    /// The sampled rectangle, stretched over the whole plane.
    pub sampling: Sampling,
    /// The plane.
    pub place: PlanePlace,
    /// Multiplies the premultiplied texture, channel by channel: `[a; 4]` is an opacity of
    /// `a`, other values tint it.
    pub tint: Premultiplied,
    /// The filter.
    pub filter: Filter,
    /// How the samples become blend-space values (before the tint). A YCbCr decode draws
    /// nothing: a YCbCr surface under a plane's effect is drawn through its window's layer.
    pub color: TextureColor,
}

/// Two textures blended into one plane ([`DrawOp::Crossfade`]): `old · (1 − t) + new · t`,
/// premultiplied, then tinted and blended over the scene, so that at `t = 1` nothing of
/// `old` is left even where `new` is translucent (ADR-027 decision 3).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CrossfadeDraw {
    /// The sampled rectangle of the old texture, stretched over the whole plane.
    pub old: Sampling,
    /// The sampled rectangle of the new texture, stretched over the whole plane.
    pub new: Sampling,
    /// The plane.
    pub place: PlanePlace,
    /// How far from `old` to `new`, in [0, 1] (clamped).
    pub t: f32,
    /// As [`PlaneDraw::tint`].
    pub tint: Premultiplied,
    /// The filter of both textures.
    pub filter: Filter,
    /// The window's adaptation to the output, once on the mix and before the tint
    /// (ADR-029 decision 23: the textures are decoded snapshots and layers); `None`: none.
    pub adapt: Option<OutputAdapt>,
}

/// A shape drawn by its signed distance ([`DrawOp::Sdf`]), in the scene's Framebuffer space.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SdfShape {
    /// A filled rounded rectangle.
    Fill {
        /// The shape.
        shape: RoundedRect,
        /// Its premultiplied color.
        color: Premultiplied,
    },
    /// The border of a rounded rectangle: the band `width` wide inside its edge, whose
    /// inner edge has the radii less `width`.
    Border {
        /// The outer edge.
        shape: RoundedRect,
        /// The width of the band.
        width: f64,
        /// Its premultiplied color.
        color: Premultiplied,
    },
    /// The shadow of a rounded rectangle: its shape blurred by a Gaussian of standard
    /// deviation `sigma` (at least [`SdfShape::MIN_SIGMA`]), colored by `color`, and drawn
    /// only outside `cutout` if there is one (a window's own shape: a shadow clipped
    /// inside). It reaches [`SdfShape::SHADOW_REACH`] sigmas past the shape.
    Shadow {
        /// The shape that casts the shadow.
        shape: RoundedRect,
        /// The standard deviation of the blur.
        sigma: f64,
        /// The premultiplied color where the shadow is whole.
        color: Premultiplied,
        /// Where the shadow is not drawn, covered by the shape's edge coverage.
        cutout: Option<RoundedRect>,
    },
    /// A line segment `width` wide with round caps.
    Segment {
        /// One end.
        from: Point<f64, Framebuffer>,
        /// The other end.
        to: Point<f64, Framebuffer>,
        /// The width.
        width: f64,
        /// Its premultiplied color.
        color: Premultiplied,
    },
}

impl SdfShape {
    /// The smallest standard deviation of a shadow; a smaller one is drawn with this one.
    pub const MIN_SIGMA: f64 = 1.0 / 64.0;

    /// How many sigmas a shadow reaches past its shape: beyond, less than 0.14 % of its
    /// color is left, under half an 8-bit code of any shadow color.
    pub const SHADOW_REACH: f64 = 3.0;

    /// The part of the scene the shape may change: its bounding box, with a pixel around it
    /// for the coverage of its edges, or [`SdfShape::SHADOW_REACH`] sigmas (and a pixel)
    /// around a shadow's shape. `None` if a value is not finite, or the shape is empty.
    pub fn bounds(&self) -> Option<Rect<f64, Framebuffer>> {
        let grown = |r: &Rect<f64, Framebuffer>, by: f64| r.grown(by).ok();
        let edge = 1.0;
        let bounds = match self {
            SdfShape::Fill { shape, .. } => grown(&shape.rect, edge)?,
            SdfShape::Border { shape, width, .. } => {
                if !width.is_finite() || *width <= 0.0 {
                    return None;
                }
                grown(&shape.rect, edge)?
            }
            SdfShape::Shadow { shape, sigma, .. } => {
                if !sigma.is_finite() {
                    return None;
                }
                let reach = Self::SHADOW_REACH * sigma.max(Self::MIN_SIGMA);
                grown(&shape.rect, reach.ceil() + edge)?
            }
            SdfShape::Segment {
                from, to, width, ..
            } => {
                let ends = [from.x(), from.y(), to.x(), to.y()];
                if !width.is_finite() || *width <= 0.0 || !ends.iter().all(|v| v.is_finite()) {
                    return None;
                }
                let r = Rect::from_edges(
                    from.x().min(to.x()),
                    from.y().min(to.y()),
                    from.x().max(to.x()),
                    from.y().max(to.y()),
                )
                .ok()?;
                grown(&r, width / 2.0 + edge)?
            }
        };
        let shape_empty = match self {
            SdfShape::Fill { shape, .. }
            | SdfShape::Border { shape, .. }
            | SdfShape::Shadow { shape, .. } => shape.rect.is_empty(),
            SdfShape::Segment { .. } => false,
        };
        (!shape_empty && self.radii_finite()).then_some(bounds)
    }

    fn radii_finite(&self) -> bool {
        let finite = |r: &RoundedRect| r.radii.0.iter().all(|v| !v.is_infinite());
        match self {
            SdfShape::Fill { shape, .. } | SdfShape::Border { shape, .. } => finite(shape),
            SdfShape::Shadow { shape, cutout, .. } => finite(shape) && cutout.iter().all(finite),
            SdfShape::Segment { .. } => true,
        }
    }

    /// The part of the shape's bounds that it leaves as it is (it draws transparent black
    /// there, whatever the scale): inside a border's inner edge, and inside a shadow's
    /// cut-out, each by a pixel and its radii. `None` for a shape that may draw anywhere in
    /// its bounds.
    pub fn hole(&self) -> Option<Rect<f64, Framebuffer>> {
        // Inside a rounded rectangle's edge by `by`, its largest radius and a pixel.
        let inside = |r: &RoundedRect, by: f64| {
            let radii = r.radii.fitted(r.rect.width(), r.rect.height());
            let largest = radii.0.into_iter().fold(by, f64::max);
            r.rect
                .grown(-(largest + 1.0))
                .ok()
                .filter(|hole| !hole.is_empty())
        };
        match self {
            SdfShape::Border { shape, width, .. } => inside(shape, *width),
            SdfShape::Shadow {
                cutout: Some(cutout),
                ..
            } => inside(cutout, 0.0),
            SdfShape::Fill { .. } | SdfShape::Shadow { .. } | SdfShape::Segment { .. } => None,
        }
    }

    /// The part of the scene the shape may change under `map` within `clip` (in the shape's
    /// units; none: anywhere): its [`SdfShape::bounds`] within the clip, projected, and a
    /// pixel around them for the coverage of its edges (that part itself under the
    /// identity). `None` if nothing is left within the clip, or a corner of that part does
    /// not project (on or behind the near plane, or not finite).
    pub fn scene_bounds(
        &self,
        map: &Homography<Framebuffer, Framebuffer>,
        clip: Option<Rect<f64, Framebuffer>>,
    ) -> Option<Rect<f64, Framebuffer>> {
        let bounds = self.bounds()?;
        let bounds = match clip {
            Some(clip) => bounds.intersection(&clip)?,
            None => bounds,
        };
        if map.is_identity() {
            return Some(bounds);
        }
        let corners = [
            (bounds.left(), bounds.top()),
            (bounds.right(), bounds.top()),
            (bounds.left(), bounds.bottom()),
            (bounds.right(), bounds.bottom()),
        ];
        let (mut left, mut top) = (f64::INFINITY, f64::INFINITY);
        let (mut right, mut bottom) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (x, y) in corners {
            let p = map.map(Point::new(x, y)).ok()?;
            left = left.min(p.x());
            top = top.min(p.y());
            right = right.max(p.x());
            bottom = bottom.max(p.y());
        }
        Rect::from_edges(left, top, right, bottom)
            .ok()?
            .grown(1.0)
            .ok()
    }

    /// The part of the scene the shape leaves as it is under `map` ([`SdfShape::hole`],
    /// whatever its clip): none but under the identity.
    pub fn scene_hole(
        &self,
        map: &Homography<Framebuffer, Framebuffer>,
    ) -> Option<Rect<f64, Framebuffer>> {
        map.is_identity().then(|| self.hole()).flatten()
    }

    /// Its color.
    pub fn color(&self) -> Premultiplied {
        match self {
            SdfShape::Fill { color, .. }
            | SdfShape::Border { color, .. }
            | SdfShape::Shadow { color, .. }
            | SdfShape::Segment { color, .. } => *color,
        }
    }
}

/// What a capture does to the part of the scene it captures
/// ([`FrameRecorder::capture`](crate::FrameRecorder::capture)).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BackdropEffect {
    /// The scene as captured.
    Copy,
    /// Each color component `c` of the scene, NaN read as 0 and clamped to [0, 1], becomes
    /// `1 - c`; alpha is kept.
    Invert,
    /// The scene blurred by `BlurFilter` (its module says how). The capture reads the scene
    /// around its region too, as far as [`BlurFilter::read_region`]: what lies under the
    /// glass there must be drawn before it. Its backdrop draws with [`DrawOp::Glass`], or
    /// with [`DrawOp::Backdrop`] as a rectangle.
    Blur(BlurFilter),
}

/// One composition operation, in the scene's Framebuffer space.
///
/// Damage rectangles are absolute. Each one is clipped to `dst` and to the scene when
/// drawn. The damage rectangles of one blending operation must not overlap, because
/// each rectangle is drawn once.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawOp<T> {
    /// Writes `color` to `at`, without blending.
    Clear {
        /// The color.
        color: Premultiplied,
        /// The cleared rectangles.
        at: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends `color` over `dst` (premultiplied source-over), limited to `damage`.
    Solid {
        /// The filled rectangle.
        dst: Rect<i32, Framebuffer>,
        /// The drawn parts of `dst`.
        damage: Vec<Rect<i32, Framebuffer>>,
        /// The color.
        color: Premultiplied,
    },
    /// Draws a texture, limited to `damage`; blended over the scene if `blend`, written otherwise.
    /// A YCbCr decode in `draw.color` draws nothing: [`DrawOp::TextureYuv`] draws those.
    Texture {
        /// The texture.
        tex: T,
        /// The mapping.
        draw: TextureDraw,
        /// The drawn parts of `draw.dst`.
        damage: Vec<Rect<i32, Framebuffer>>,
        /// Premultiplied source-over if true; replace if false (opaque regions).
        blend: bool,
    },
    /// Writes the backdrop of `key` where it was captured, without blending, limited to
    /// `dst` and `damage`. Draws nothing if the key draws nothing in this frame (see
    /// [`Backdrops`](crate::Backdrops)). A blurred backdrop ([`BackdropEffect::Blur`]) draws
    /// its blur of each pixel.
    Backdrop {
        /// The backdrop.
        key: BackdropKey,
        /// The drawn rectangle.
        dst: Rect<i32, Framebuffer>,
        /// The drawn parts of `dst`.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends a texture over its plane (premultiplied source-over), limited to `damage`.
    Plane {
        /// The texture.
        tex: T,
        /// The mapping.
        draw: PlaneDraw,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends two textures into one plane, and that over the scene, limited to `damage`
    /// ([`CrossfadeDraw`]).
    Crossfade {
        /// The old texture (`t = 0`).
        old: T,
        /// The new texture (`t = 1`).
        new: T,
        /// The mapping.
        draw: CrossfadeDraw,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends a shape over the scene (premultiplied source-over), limited to `damage` and
    /// to [`SdfShape::scene_bounds`].
    Sdf {
        /// The shape, in its own units.
        shape: SdfShape,
        /// The map of the shape's units onto the scene: the identity for a shape drawn where
        /// it is, a turn (and a uniform scale) for one on a window wrot turns (m4-plan E16),
        /// a perspective for one on a cube's face (E12). The coverage of its edges is a
        /// scene pixel's.
        map: Homography<Framebuffer, Framebuffer>,
        /// Where in its own units it is drawn at all (a cube's face), its edge covered as
        /// the shape's are; `None`: anywhere.
        clip: Option<Rect<f64, Framebuffer>>,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends a texture over a bent surface (premultiplied source-over), limited to
    /// `damage` and to [`MeshDraw::bounds`]. Where the surface folds over itself, it is
    /// blended once for each layer.
    Mesh {
        /// The texture.
        tex: T,
        /// The mapping.
        draw: MeshDraw,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends the blurred backdrop of `key` (a [`BackdropEffect::Blur`] capture) over the
    /// scene within `shape` (premultiplied source-over, covered at its edges as an SDF fill),
    /// limited to `damage`, to the captured region and to `clip`: each pixel shows the blur
    /// of the scene at that pixel, whatever `map` does to the shape. Draws nothing for a key
    /// that draws nothing in this frame, or of another effect.
    Glass {
        /// The blurred backdrop.
        key: BackdropKey,
        /// Where it shows, in its own units.
        shape: RoundedRect,
        /// The map of the shape's units onto the scene, as [`DrawOp::Sdf::map`].
        map: Homography<Framebuffer, Framebuffer>,
        /// Where in its own units it is drawn at all; `None`: anywhere.
        clip: Option<Rect<f64, Framebuffer>>,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends the blurred backdrop of `key` (a [`BackdropEffect::Blur`] capture) over a bent
    /// surface (premultiplied source-over), limited to `damage`, to [`MeshDraw::bounds`] and
    /// to the captured region: each pixel shows the blur of the scene at that pixel (as
    /// [`DrawOp::Glass`]), times the alpha of `mask` sampled through the surface as
    /// [`DrawOp::Mesh`] samples its texture (where a bent window's glass lies in its bent
    /// layer) and times `draw.tint`, its edges covered as a mesh's with square corners (the
    /// mask carries the shape: `draw.radii` and `draw.adapt` are not read). Draws nothing for
    /// a key that draws nothing in this frame, or of another effect.
    MeshGlass {
        /// The blurred backdrop.
        key: BackdropKey,
        /// The mask: its alpha is the glass's coverage.
        mask: T,
        /// The surface, and how the mask is sampled.
        draw: MeshDraw,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends the blurred backdrop of `key` over the scene as [`DrawOp::MeshGlass`] does, its
    /// coverage the alpha of what a user's shader draws of `mask` on the surface of `draw`, a
    /// plane or a bent one, as it draws the window there ([`DrawOp::User`], with a clear second
    /// image): where the shader makes the window clear, no blur is left. The frame counts that
    /// draw in its common budget after its other user draws
    /// ([`UserBudget`](crate::UserBudget)); refused there, without a ready pipeline or without
    /// an image to draw the mask in, the glass draws nothing (never the mask as it lies).
    ShadedGlass {
        /// The blurred backdrop.
        key: BackdropKey,
        /// What the shader draws, as it draws the window's texture.
        mask: T,
        /// The shader, its surface and its values.
        draw: UserDraw,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends a rounded rectangle filled by `paint` over the scene (premultiplied
    /// source-over), covered at its edges as an SDF fill, limited to `damage` and to the
    /// shape's bounds (and `clip`), mapped by `map` as [`DrawOp::Sdf`] is.
    Paint {
        /// The shape, in its own units; the paint is placed in the same units.
        shape: RoundedRect,
        /// What fills it.
        paint: Paint<T>,
        /// The map of the shape's units onto the scene.
        map: Homography<Framebuffer, Framebuffer>,
        /// Where in its own units it is drawn at all; `None`: anywhere.
        clip: Option<Rect<f64, Framebuffer>>,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Blends a texture that surrounds the eye over `draw.dst` (premultiplied source-over),
    /// limited to `damage`: each pixel shows the direction it is seen in ([`SkyDraw`]), its
    /// samples being blend-space values, filtered linearly.
    Sky {
        /// The texture.
        tex: T,
        /// The mapping.
        draw: SkyDraw,
        /// The drawn parts of `draw.dst`.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// Draws `op`, a [`DrawOp::Plane`], a [`DrawOp::Sdf`], a [`DrawOp::Paint`] or a
    /// [`DrawOp::Glass`], in `pieces` (any other operation inside draws nothing): each draws
    /// what `op` would with the piece's map in place of its own, at the pixels whose centers lie
    /// in the piece. A piece's edges are hard: two that share an edge draw every pixel along it
    /// once. `op` still covers its own edges, where a piece reaches past them.
    Pieces {
        /// What is drawn.
        op: Box<DrawOp<T>>,
        /// Its parts.
        pieces: Vec<Piece>,
    },
    /// Draws `op` mixed with the scene by `blend` instead of source-over (m6-plan 4.3a): `op`
    /// is a [`DrawOp::Solid`], a blending [`DrawOp::Texture`], a [`DrawOp::Plane`], a
    /// [`DrawOp::Sdf`] or a [`DrawOp::Paint`], or one of the last three in
    /// [`DrawOp::Pieces`]; any other operation inside draws nothing. A `Blended` inside another
    /// draws with its own mode.
    Blended {
        /// How it mixes.
        blend: BlendMode,
        /// What it draws.
        op: Box<DrawOp<T>>,
    },
    /// Draws a YCbCr texture of two color planes (NV12, P010: Y, and CbCr at half its size
    /// in both directions) on the shader path (ADR-029 decision 29, CP-M5b-1 (a), (b)),
    /// limited to `damage`; blended over the scene if `blend`, written otherwise. `draw.src`
    /// is in luma samples, and `draw.color.decode` is the surface's YCbCr decode, with the
    /// chroma samples where its location puts them; a decode without YCbCr (or none) draws
    /// nothing.
    TextureYuv {
        /// The texture of the two planes.
        tex: T,
        /// The mapping, and the decode.
        draw: TextureDraw,
        /// The drawn parts of `draw.dst`.
        damage: Vec<Rect<i32, Framebuffer>>,
        /// Premultiplied source-over if true; replace if false (opaque regions).
        blend: bool,
    },
    /// Blends the window's texture (its layer or snapshot) drawn by a user's fragment shader
    /// over a plane or a mesh (premultiplied source-over), limited to `damage` ([`UserDraw`]).
    /// The frame's lookup gives its pipeline (`FrameRecorder::user_pipelines`); with none
    /// ready, past the frame's `MAX_USER_DRAWS`, or outside the scene's passes (the cursor's,
    /// a layer's) it draws its fallback ([`UserDraw::fallback`]).
    User {
        /// The window's texture (binding 0).
        tex: T,
        /// What binding 1 reads.
        second: UserSecond<T>,
        /// The draw.
        draw: UserDraw,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
}

/// What a frame draws on its own target alone, after the target's encode
/// ([`FrameRecorder::draw_on_scanout`](crate::FrameRecorder::draw_on_scanout)), in the
/// scene's coordinates. Its colors are premultiplied blend-space values, written in the
/// target's encoding: the straight color encoded, times its alpha.
#[derive(Clone, Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "a frame holds few of them, as long as it is recorded"
)]
pub enum ScanoutOp<T> {
    /// A shape, as [`DrawOp::Sdf`].
    Shape {
        /// The shape, in its own units.
        shape: SdfShape,
        /// The map of the shape's units onto the scene.
        map: Homography<Framebuffer, Framebuffer>,
        /// Where in its own units it is drawn at all; `None`: anywhere.
        clip: Option<Rect<f64, Framebuffer>>,
        /// The drawn parts of the scene.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
    /// A whole RGB texture (a text's raster), sampled at the nearest texel: `dst` is its size,
    /// turned by `uv_transform`, to draw it texel for pixel. A YCbCr texture draws nothing.
    Texture {
        /// The texture.
        tex: T,
        /// The drawn rectangle.
        dst: Rect<i32, Framebuffer>,
        /// How the texture is turned before it is stretched over `dst`
        /// ([`TextureDraw::uv_transform`]).
        uv_transform: Transform,
        /// Multiplies the texture channel by channel: a premultiplied color for a white mask,
        /// an opacity in every channel for a picture.
        tint: Premultiplied,
        /// The drawn parts of `dst`.
        damage: Vec<Rect<i32, Framebuffer>>,
    },
}

impl<T> ScanoutOp<T> {
    /// The parts of the scene the operation draws in.
    pub(crate) fn drawn(&self) -> impl Iterator<Item = Rect<i32, Framebuffer>> {
        let (damage, dst) = match self {
            Self::Shape { damage, .. } => (damage, None),
            Self::Texture { damage, dst, .. } => (damage, Some(dst)),
        };
        (damage.iter()).filter_map(move |d| dst.map_or(Some(*d), |dst| d.intersection(dst)))
    }
}

impl<T> DrawOp<T> {
    /// The textures the operation samples: one for a texture (of one or two planes), plane,
    /// mesh or sky, a mesh glass's mask, the old and the new one for a crossfade, none otherwise.
    pub fn textures(&self) -> impl Iterator<Item = &T> {
        let (first, second) = self.texture_pair();
        first.into_iter().chain(second)
    }

    /// The first and the second texture the operation samples.
    fn texture_pair(&self) -> (Option<&T>, Option<&T>) {
        match self {
            DrawOp::Texture { tex, .. }
            | DrawOp::TextureYuv { tex, .. }
            | DrawOp::Plane { tex, .. }
            | DrawOp::Sky { tex, .. }
            | DrawOp::Mesh { tex, .. } => (Some(tex), None),
            DrawOp::MeshGlass { mask, .. } | DrawOp::ShadedGlass { mask, .. } => (Some(mask), None),
            DrawOp::Crossfade { old, new, .. } => (Some(old), Some(new)),
            DrawOp::User { tex, second, .. } => match second {
                UserSecond::Texture(second) => (Some(tex), Some(second)),
                UserSecond::Clear | UserSecond::Backdrop(_) => (Some(tex), None),
            },
            DrawOp::Paint { paint, .. } => (paint.texture(), None),
            DrawOp::Pieces { op, .. } | DrawOp::Blended { op, .. } => op.texture_pair(),
            DrawOp::Clear { .. }
            | DrawOp::Solid { .. }
            | DrawOp::Backdrop { .. }
            | DrawOp::Glass { .. }
            | DrawOp::Sdf { .. } => (None, None),
        }
    }

    /// The color paths the operation takes where it draws ([`ColorPaths`]).
    pub fn color_paths(&self) -> ColorPaths {
        let adapts =
            |adapt: Option<OutputAdapt>| adapt.is_some_and(|a| a.kind() != AdaptKind::None);
        let of = |color: &TextureColor| ColorPaths {
            decode: color
                .decode
                .is_some_and(|d| !d.is_identity() && !d.is_untagged()),
            yuv: false,
            adapt: adapts(color.adapt),
        };
        match self {
            DrawOp::Texture { draw, .. } => of(&draw.color),
            DrawOp::TextureYuv { draw, .. } => ColorPaths {
                yuv: true,
                ..of(&draw.color)
            },
            DrawOp::Plane { draw, .. } => of(&draw.color),
            DrawOp::Crossfade { draw, .. } => ColorPaths {
                adapt: adapts(draw.adapt),
                ..ColorPaths::NONE
            },
            DrawOp::Mesh { draw, .. } => ColorPaths {
                adapt: adapts(draw.adapt),
                ..ColorPaths::NONE
            },
            DrawOp::Pieces { op, .. } | DrawOp::Blended { op, .. } => op.color_paths(),
            // A user's shader reads the decoded layer's samples as they are (m7-plan 4.7).
            DrawOp::Clear { .. }
            | DrawOp::Solid { .. }
            | DrawOp::Backdrop { .. }
            | DrawOp::Glass { .. }
            | DrawOp::MeshGlass { .. }
            | DrawOp::ShadedGlass { .. }
            | DrawOp::Paint { .. }
            | DrawOp::Sky { .. }
            | DrawOp::User { .. }
            | DrawOp::Sdf { .. } => ColorPaths::NONE,
        }
    }

    /// The parts of the scene the operation draws: its rectangles or damage, unclipped.
    pub fn damage(&self) -> &[Rect<i32, Framebuffer>] {
        match self {
            DrawOp::Clear { at, .. } => at,
            DrawOp::Solid { damage, .. }
            | DrawOp::Texture { damage, .. }
            | DrawOp::TextureYuv { damage, .. }
            | DrawOp::Backdrop { damage, .. }
            | DrawOp::Plane { damage, .. }
            | DrawOp::Crossfade { damage, .. }
            | DrawOp::Sdf { damage, .. }
            | DrawOp::Glass { damage, .. }
            | DrawOp::MeshGlass { damage, .. }
            | DrawOp::ShadedGlass { damage, .. }
            | DrawOp::Paint { damage, .. }
            | DrawOp::Sky { damage, .. }
            | DrawOp::User { damage, .. }
            | DrawOp::Mesh { damage, .. } => damage,
            DrawOp::Pieces { op, .. } | DrawOp::Blended { op, .. } => op.damage(),
        }
    }
}

/// The extent, in texels, of the src [`TextureDraw::within_picture`] keeps of a crop that lies
/// within the picture's last half texel: a sliver up to the edge texel's center, where the
/// linear filter reads that texel (all but a 256th of each sample).
const EDGE_EPS: f64 = 1.0 / 256.0;

impl TextureDraw {
    /// The buffer point shown at framebuffer point `p`: `src` is stretched over `dst`
    /// after `uv_transform` is applied to it, so this is the mapping of Smithay's
    /// `build_texture_mat` for a transform of `uv_transform`. `y_invert` is not applied.
    ///
    /// Affine in `p`; `dst` must not be empty.
    pub fn src_point(&self, p: Point<f64, Framebuffer>) -> Point<f64, Buffer> {
        let dst = self.dst.to_f64();
        let s = (p.x() - dst.left()) / dst.width();
        let t = (p.y() - dst.top()) / dst.height();
        self.sampling().at(s, t)
    }

    /// Its sampled rectangle and turn.
    pub fn sampling(&self) -> Sampling {
        Sampling {
            src: self.src,
            uv_transform: self.uv_transform,
            y_invert: self.y_invert,
        }
    }

    /// This draw of a texture whose picture of `picture` pixels is the top-left part of its
    /// image of `image` texels ([`Texture::sampled_size`](crate::Texture::sampled_size): a
    /// 4:2:0 import of odd size has an added column or row), as the image is sampled. A
    /// y-inverted picture's rows are moved onto the image's (its rows are the image's top
    /// ones, stored bottom-up). On an axis where the image is larger and the draw scales,
    /// `src` keeps half a texel off the added column or row, so that the linear filter
    /// takes nothing of it; a draw 1:1 on that axis samples texel centers and is unchanged.
    /// Unchanged too where the image is the picture.
    pub fn within_picture(self, picture: Size<i32, Buffer>, image: Size<i32, Buffer>) -> Self {
        let added = (image.w() - picture.w(), image.h() - picture.h());
        if added.0 <= 0 && added.1 <= 0 {
            return self;
        }
        let (dst_w, dst_h) = (f64::from(self.dst.width()), f64::from(self.dst.height()));
        let (along_x, along_y) = if self.uv_transform.swaps_axes() {
            (dst_h, dst_w)
        } else {
            (dst_w, dst_h)
        };
        let scales = (self.src.width() != along_x, self.src.height() != along_y);
        let (mut left, mut top, mut right, mut bottom) = (
            self.src.left(),
            self.src.top(),
            self.src.right(),
            self.src.bottom(),
        );
        // A crop within the edge's last half texel would be left empty by the clamp, and not
        // drawn: it keeps EDGE_EPS of the edge texel's center (CXM4-3).
        let up_to = |a: f64, b: f64, last: f64| {
            let (a, b) = (a.min(last), b.min(last));
            if b > a {
                (a, b)
            } else {
                (last - EDGE_EPS, last)
            }
        };
        if added.0 > 0 && scales.0 {
            (left, right) = up_to(left, right, f64::from(picture.w()) - 0.5);
        }
        if added.1 > 0 {
            let (h, shift) = (f64::from(picture.h()), f64::from(added.1));
            if self.y_invert {
                (top, bottom) = (top + shift, bottom + shift);
                if scales.1 {
                    let first = shift + 0.5;
                    (top, bottom) = (top.max(first), bottom.max(first));
                    if bottom <= top {
                        bottom = first + EDGE_EPS;
                    }
                }
            } else if scales.1 {
                (top, bottom) = up_to(top, bottom, h - 0.5);
            }
        }
        let added_rows = match u32::try_from(added.1) {
            Ok(rows) if self.y_invert => rows,
            _ => 0,
        };
        match Rect::from_edges(left, top, right, bottom) {
            Ok(src) => Self {
                src,
                added_rows,
                ..self
            },
            Err(_) => self,
        }
    }
}

impl Sampling {
    /// The buffer point shown at `(s, t)` of the plane, its fraction of the way across and
    /// down: `src` turned by `uv_transform` and stretched over the unit square, as
    /// [`TextureDraw::src_point`] maps a dst. `y_invert` is not applied.
    pub fn at(&self, s: f64, t: f64) -> Point<f64, Buffer> {
        let (a, b) = match self.uv_transform {
            Transform::Normal => (s, t),
            Transform::_90 => (t, 1.0 - s),
            Transform::_180 => (1.0 - s, 1.0 - t),
            Transform::_270 => (1.0 - t, s),
            Transform::Flipped => (1.0 - s, t),
            Transform::Flipped90 => (t, s),
            Transform::Flipped180 => (s, 1.0 - t),
            Transform::Flipped270 => (1.0 - t, 1.0 - s),
        };
        Point::new(
            self.src.left() + a * self.src.width(),
            self.src.top() + b * self.src.height(),
        )
    }
}

impl PlanePlace {
    /// A plain placement of `plane`: no transform, square corners.
    pub fn at(plane: Rect<f64, Framebuffer>) -> Self {
        Self {
            plane,
            transform: Homography::identity(),
            radii: CornerRadii::SQUARE,
        }
    }

    /// The fraction `(s, t)` of the way across and down the plane shown at scene point `p`,
    /// unclamped; `None` where the plane does not show (the inverse map fails).
    pub fn fraction_at(&self, p: Point<f64, Framebuffer>) -> Option<(f64, f64)> {
        let local = self.transform.inverse()?.map(p).ok()?;
        Some((
            (local.x() - self.plane.left()) / self.plane.width(),
            (local.y() - self.plane.top()) / self.plane.height(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Affine2, Size};

    use super::*;

    fn draw(uv_transform: Transform) -> TextureDraw {
        TextureDraw {
            src: Rect::from_edges(2.0, 3.0, 12.0, 8.0).unwrap(),
            dst: Rect::new(Point::new(100, 50), Size::new(40, 20).unwrap()).unwrap(),
            uv_transform,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Nearest,
            color: Default::default(),
            added_rows: 0,
        }
    }

    /// The src corners shown at the dst corners top-left, top-right, bottom-left, as
    /// Smithay's `build_texture_mat` maps them.
    fn expected_corners(t: Transform) -> [(f64, f64); 3] {
        let (l, tp, r, b) = (2.0, 3.0, 12.0, 8.0);
        match t {
            Transform::Normal => [(l, tp), (r, tp), (l, b)],
            Transform::_90 => [(l, b), (l, tp), (r, b)],
            Transform::_180 => [(r, b), (l, b), (r, tp)],
            Transform::_270 => [(r, tp), (r, b), (l, tp)],
            Transform::Flipped => [(r, tp), (l, tp), (r, b)],
            Transform::Flipped90 => [(l, tp), (l, b), (r, tp)],
            Transform::Flipped180 => [(l, b), (r, b), (l, tp)],
            Transform::Flipped270 => [(r, b), (r, tp), (l, b)],
        }
    }

    fn picture_draw(
        src: (f64, f64, f64, f64),
        dst: (i32, i32),
        uv_transform: Transform,
        y_invert: bool,
    ) -> TextureDraw {
        TextureDraw {
            src: Rect::from_edges(src.0, src.1, src.2, src.3).unwrap(),
            dst: Rect::new(Point::new(0, 0), Size::new(dst.0, dst.1).unwrap()).unwrap(),
            uv_transform,
            y_invert,
            alpha: 1.0,
            filter: Filter::Linear,
            color: Default::default(),
            added_rows: 0,
        }
    }

    fn edges(d: &TextureDraw) -> (f64, f64, f64, f64) {
        (d.src.left(), d.src.top(), d.src.right(), d.src.bottom())
    }

    /// A Meet frame of 853 x 135 in an image of 854 x 136 (dog3): scaled up, its src keeps
    /// half a texel off the added column and row; 1:1 it is unchanged; a draw of a texture
    /// whose image is its picture is unchanged whatever its scale.
    #[test]
    fn a_scaled_draw_keeps_off_the_added_column_and_row() {
        let (picture, image) = (Size::new(853, 135).unwrap(), Size::new(854, 136).unwrap());
        let whole = (0.0, 0.0, 853.0, 135.0);
        let scaled = picture_draw(whole, (1280, 203), Transform::Normal, false);
        assert_eq!(
            edges(&scaled.within_picture(picture, image)),
            (0.0, 0.0, 852.5, 134.5)
        );
        let same = picture_draw(whole, (853, 135), Transform::Normal, false);
        assert_eq!(same.within_picture(picture, image), same);
        assert_eq!(scaled.within_picture(picture, picture), scaled);
        let wide = picture_draw(whole, (1280, 135), Transform::Normal, false);
        assert_eq!(
            edges(&wide.within_picture(picture, image)),
            (0.0, 0.0, 852.5, 135.0),
            "only the axis that scales"
        );
        let turned = picture_draw(whole, (135, 1280), Transform::_90, false);
        assert_eq!(
            edges(&turned.within_picture(picture, image)),
            (0.0, 0.0, 852.5, 135.0),
            "a turned draw scales the src's width along the dst's height"
        );
        let inner = picture_draw(
            (10.0, 10.0, 400.0, 100.0),
            (780, 180),
            Transform::Normal,
            false,
        );
        assert_eq!(
            inner.within_picture(picture, image),
            inner,
            "a crop away from the added column and row"
        );
    }

    /// A y-inverted picture's rows are the image's top ones stored bottom-up: its src moves
    /// down by the added row, and keeps half a texel below it when the draw scales.
    #[test]
    fn a_y_inverted_picture_is_read_from_the_images_rows() {
        let (picture, image) = (Size::new(240, 135).unwrap(), Size::new(240, 136).unwrap());
        let same = picture_draw(
            (0.0, 0.0, 240.0, 135.0),
            (240, 135),
            Transform::Normal,
            true,
        );
        assert_eq!(
            edges(&same.within_picture(picture, image)),
            (0.0, 1.0, 240.0, 136.0)
        );
        let scaled = picture_draw(
            (0.0, 0.0, 240.0, 135.0),
            (480, 270),
            Transform::Normal,
            true,
        );
        assert_eq!(
            edges(&scaled.within_picture(picture, image)),
            (0.0, 1.5, 240.0, 136.0)
        );
    }

    /// CXM4-3: a scaled draw of a sub-texel crop inside the picture's last half texel (a
    /// viewport's src of x 852.75..853 drawn 64 wide) keeps a src that is not empty and lies
    /// within the last column's half towards the picture, so that something is drawn; so for
    /// a y-inverted picture's top edge (the first picture row of the image's).
    #[test]
    fn a_crop_within_the_last_half_texel_keeps_a_src() {
        let (picture, image) = (Size::new(853, 135).unwrap(), Size::new(854, 136).unwrap());
        let right = picture_draw(
            (852.75, 0.0, 853.0, 135.0),
            (64, 135),
            Transform::Normal,
            false,
        )
        .within_picture(picture, image);
        let (l, _, r, _) = edges(&right);
        assert!(r > l, "not empty: {l}..{r}");
        assert!(r <= 852.5 && l >= 852.0, "within the last column: {l}..{r}");

        let bottom = picture_draw(
            (0.0, 134.75, 853.0, 135.0),
            (853, 64),
            Transform::Normal,
            false,
        )
        .within_picture(picture, image);
        let (_, t, _, b) = edges(&bottom);
        assert!(b > t && b <= 134.5 && t >= 134.0, "{t}..{b}");

        let top = picture_draw((0.0, 0.0, 853.0, 0.25), (853, 64), Transform::Normal, true)
            .within_picture(picture, image);
        let (_, t, _, b) = edges(&top);
        assert!(
            b > t && t >= 1.5 && b <= 2.0,
            "the first picture row's: {t}..{b}"
        );
    }

    #[test]
    fn src_point_maps_dst_corners_for_all_8() {
        for t in Transform::ALL {
            let d = draw(t);
            let corners = [(100.0, 50.0), (140.0, 50.0), (100.0, 70.0)]
                .map(|(x, y)| d.src_point(Point::new(x, y)))
                .map(|p| (p.x(), p.y()));
            assert_eq!(corners, expected_corners(t), "{t:?}");
        }
    }

    #[test]
    fn src_point_is_affine_inside_dst() {
        let d = draw(Transform::_90);
        let p = d.src_point(Point::new(110.0, 55.0));
        // A quarter across and down the dst; _90 shows the src's left column along the
        // dst's top edge, bottom first.
        assert_eq!((p.x(), p.y()), (2.0 + 10.0 * 0.25, 8.0 - 5.0 * 0.25));
    }

    fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    #[test]
    fn a_shadows_bounds_hold_three_sigmas_around_its_shape() {
        for sigma in [0.0, 0.5, 6.7, 20.0, 40.0] {
            let shape = RoundedRect {
                rect: frect(10.0, 20.0, 410.0, 320.0),
                radii: CornerRadii::uniform(8.0),
            };
            let b = SdfShape::Shadow {
                shape,
                sigma,
                color: Premultiplied([0.0, 0.0, 0.0, 0.44]),
                cutout: Some(shape),
            }
            .bounds()
            .unwrap();
            let reach = 3.0 * f64::max(sigma, SdfShape::MIN_SIGMA);
            assert!(
                b.left() <= 10.0 - reach && b.top() <= 20.0 - reach,
                "{sigma}: {b:?}"
            );
            assert!(
                b.right() >= 410.0 + reach && b.bottom() >= 320.0 + reach,
                "{sigma}: {b:?}"
            );
            assert!(
                b.left() >= 10.0 - reach - 2.0,
                "no more than a pixel past: {b:?}"
            );
        }
    }

    #[test]
    fn shapes_reach_a_pixel_past_their_edge_and_refuse_bad_values() {
        let shape = RoundedRect {
            rect: frect(1.5, 2.0, 5.0, 6.0),
            radii: CornerRadii::SQUARE,
        };
        let color = Premultiplied([1.0; 4]);
        assert_eq!(
            SdfShape::Fill { shape, color }.bounds(),
            Some(frect(0.5, 1.0, 6.0, 7.0))
        );
        let segment = SdfShape::Segment {
            from: Point::new(4.0, 1.0),
            to: Point::new(0.0, 3.0),
            width: 2.0,
            color,
        };
        assert_eq!(segment.bounds(), Some(frect(-2.0, -1.0, 6.0, 5.0)));
        let bad_radii = RoundedRect {
            rect: shape.rect,
            radii: CornerRadii([f64::INFINITY, 0.0, 0.0, 0.0]),
        };
        for bad in [
            SdfShape::Border {
                shape,
                width: -1.0,
                color,
            },
            SdfShape::Shadow {
                shape,
                sigma: f64::INFINITY,
                color,
                cutout: None,
            },
            SdfShape::Segment {
                from: Point::new(f64::NAN, 0.0),
                to: Point::new(0.0, 0.0),
                width: 1.0,
                color,
            },
            SdfShape::Fill {
                shape: bad_radii,
                color,
            },
        ] {
            assert_eq!(bad.bounds(), None, "{bad:?}");
        }
    }

    #[test]
    fn radii_are_fitted_to_half_the_shorter_side() {
        let r = CornerRadii([3.0, 100.0, f64::NAN, -2.0]).fitted(40.0, 10.0);
        assert_eq!(r, CornerRadii([3.0, 5.0, 0.0, 0.0]));
        assert!(CornerRadii::SQUARE.is_square());
        assert!(!CornerRadii::uniform(1.0).is_square());
    }

    #[test]
    fn operations_name_the_textures_they_sample() {
        let place = PlanePlace::at(frect(0.0, 0.0, 1.0, 1.0));
        let sampling = draw(Transform::Normal).sampling();
        let crossfade = DrawOp::Crossfade {
            old: 1,
            new: 2,
            draw: CrossfadeDraw {
                old: sampling,
                new: sampling,
                place,
                t: 0.5,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                adapt: None,
            },
            damage: vec![],
        };
        assert_eq!(crossfade.textures().copied().collect::<Vec<_>>(), [1, 2]);
        let plane = DrawOp::Plane {
            tex: 3,
            draw: PlaneDraw {
                sampling,
                place,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                color: Default::default(),
            },
            damage: vec![],
        };
        assert_eq!(plane.textures().copied().collect::<Vec<_>>(), [3]);
        let sdf: DrawOp<u32> = DrawOp::Sdf {
            shape: SdfShape::Fill {
                shape: RoundedRect {
                    rect: frect(0.0, 0.0, 1.0, 1.0),
                    radii: CornerRadii::SQUARE,
                },
                color: Premultiplied([1.0; 4]),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![],
        };
        assert_eq!(sdf.textures().count(), 0);
    }

    /// m5b-plan E3 (6.4): the color paths of an operation. A texture or a plane whose
    /// samples are blend-space values (none, the identity, untagged content) takes none; a
    /// color-managed surface's decodes; a YCbCr surface is also sampled as YCbCr; a
    /// window's adaptation that does something adapts, on a texture, a plane, a crossfade
    /// or a mesh; shapes and fills take none.
    #[test]
    fn operations_tell_the_color_paths_they_take() {
        use koke_color::ycbcr::{CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
        use koke_color::{
            AdaptTarget, BufferFormat, ImageDescription, NamedPrimaries, OutputAdapt,
            ParametricParams, PrimariesParam, Representation, SurfaceColorState, SurfaceDecode, Tf,
        };

        let decode = |tf, format, ycbcr| {
            SurfaceDecode::from_state(&SurfaceColorState {
                description: Some(
                    ImageDescription::parametric(ParametricParams {
                        tf: Some(tf),
                        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
                        ..Default::default()
                    })
                    .unwrap(),
                ),
                representation: Representation {
                    ycbcr,
                    ..Representation::default()
                },
                format,
            })
            .unwrap()
        };
        let pq = decode(Tf::St2084Pq, BufferFormat::Unorm8Rgb, None);
        let yuv = decode(
            Tf::St2084Pq,
            BufferFormat::Ycbcr420(CodeDepth::Bits10),
            Some(YcbcrModel::new(
                YcbcrCoefficients::Bt2020,
                YcbcrRange::Limited,
            )),
        );
        let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&pq]);
        assert_ne!(adapt.kind(), AdaptKind::None, "PQ on SDR is adapted");
        let nothing =
            OutputAdapt::for_window(AdaptTarget::sdr(), std::iter::empty::<&SurfaceDecode>());
        assert_eq!(nothing.kind(), AdaptKind::None);

        let texture = |color: TextureColor| DrawOp::Texture {
            tex: 1,
            draw: TextureDraw {
                color,
                ..draw(Transform::Normal)
            },
            damage: vec![],
            blend: true,
        };
        let paths = |decode, yuv, adapt| ColorPaths { decode, yuv, adapt };
        assert_eq!(
            texture(TextureColor::BLEND_SPACE).color_paths(),
            ColorPaths::NONE
        );
        assert_eq!(
            texture(TextureColor::decoded(pq, None)).color_paths(),
            paths(true, false, false)
        );
        assert_eq!(
            texture(TextureColor::decoded(pq, Some(adapt))).color_paths(),
            paths(true, false, true)
        );
        assert_eq!(
            texture(TextureColor::adapted(nothing)).color_paths(),
            ColorPaths::NONE,
            "an adaptation that does nothing is none"
        );
        assert_eq!(
            texture(TextureColor::adapted(adapt)).color_paths(),
            paths(false, false, true)
        );
        let yuv_op = DrawOp::TextureYuv {
            tex: 2,
            draw: TextureDraw {
                color: TextureColor::decoded(yuv, Some(adapt)),
                ..draw(Transform::Normal)
            },
            damage: vec![],
            blend: false,
        };
        assert_eq!(yuv_op.color_paths(), paths(true, true, true));

        let place = PlanePlace::at(frect(0.0, 0.0, 1.0, 1.0));
        let sampling = draw(Transform::Normal).sampling();
        let plane = DrawOp::Plane {
            tex: 3,
            draw: PlaneDraw {
                sampling,
                place,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                color: TextureColor::decoded(pq, None),
            },
            damage: vec![],
        };
        assert_eq!(plane.color_paths(), paths(true, false, false));
        let crossfade = |adapt| DrawOp::Crossfade {
            old: 1,
            new: 2,
            draw: CrossfadeDraw {
                old: sampling,
                new: sampling,
                place,
                t: 0.5,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                adapt,
            },
            damage: vec![],
        };
        assert_eq!(crossfade(None).color_paths(), ColorPaths::NONE);
        assert_eq!(
            crossfade(Some(adapt)).color_paths(),
            paths(false, false, true)
        );
        let mesh = DrawOp::Mesh {
            tex: 4,
            draw: MeshDraw {
                sampling,
                surface: MeshSurface::flat(frect(0.0, 0.0, 1.0, 1.0)),
                size: koke_geom::Size::new(1.0, 1.0).unwrap(),
                radii: CornerRadii::SQUARE,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                adapt: Some(adapt),
            },
            damage: vec![],
        };
        assert_eq!(mesh.color_paths(), paths(false, false, true));
        let solid: DrawOp<u32> = DrawOp::Solid {
            dst: Rect::new(Point::new(0, 0), Size::new(1, 1).unwrap()).unwrap(),
            damage: vec![],
            color: Premultiplied([1.0; 4]),
        };
        assert_eq!(solid.color_paths(), ColorPaths::NONE);
        assert_eq!(
            paths(true, false, false) | paths(false, true, true),
            paths(true, true, true)
        );
    }

    /// m4-plan E16: a shape's bounds on the scene under a map hold its mapped bounds and a
    /// pixel around them; it leaves no hole but drawn where it is.
    #[test]
    fn a_mapped_shapes_scene_bounds_hold_its_mapped_corners() {
        let border = SdfShape::Border {
            shape: RoundedRect {
                rect: frect(0.0, 0.0, 20.0, 20.0),
                radii: CornerRadii::SQUARE,
            },
            width: 3.0,
            color: Premultiplied([1.0; 4]),
        };
        let identity = Homography::identity();
        assert_eq!(border.scene_bounds(&identity, None), border.bounds());
        assert!(border.scene_hole(&identity).is_some());
        let turn = Affine2::rotation(std::f64::consts::FRAC_PI_4)
            .about(Point::new(10.0, 10.0))
            .homography();
        let bounds = border.scene_bounds(&turn, None).expect("bounds");
        let reach = 11.0 * std::f64::consts::SQRT_2;
        for edge in [bounds.left(), bounds.top()] {
            assert!(edge <= 10.0 - reach - 1.0 + 1e-9, "{bounds:?}");
        }
        for edge in [bounds.right(), bounds.bottom()] {
            assert!(edge >= 10.0 + reach + 1.0 - 1e-9, "{bounds:?}");
        }
        assert_eq!(border.scene_hole(&turn), None);
    }

    /// m4-plan E12: a shape on a cube's face is drawn in perspective and only within the
    /// face (its clip, in the shape's units): its bounds on the scene are those of its
    /// bounds and clip's common part, projected, and a pixel; under the identity, that part
    /// itself. A clip that leaves nothing, or a map that puts a corner behind the eye,
    /// leaves no bounds. Its hole is still a hole under a clip.
    #[test]
    fn a_projected_shapes_scene_bounds_hold_its_clipped_projected_corners() {
        let fill = SdfShape::Fill {
            shape: RoundedRect {
                rect: frect(0.0, 0.0, 20.0, 20.0),
                radii: CornerRadii::SQUARE,
            },
            color: Premultiplied([1.0; 4]),
        };
        let clip = frect(-5.0, -5.0, 10.0, 30.0);
        let identity = Homography::identity();
        assert_eq!(
            fill.scene_bounds(&identity, Some(clip)),
            Some(frect(-1.0, -1.0, 10.0, 21.0))
        );
        // x' = x / (1 + x / 100): the far side shrinks.
        let tilt = Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.01, 0.0, 1.0]]);
        let bounds = fill.scene_bounds(&tilt, Some(clip)).expect("bounds");
        let right = 10.0 / 1.1;
        assert!((bounds.right() - (right + 1.0)).abs() < 1e-9, "{bounds:?}");
        assert!(
            (bounds.left() - (-1.0 / 0.99 - 1.0)).abs() < 1e-9,
            "{bounds:?}"
        );
        assert!(bounds.bottom() >= 21.0 / 0.99 + 1.0 - 1e-9, "{bounds:?}");
        assert_eq!(
            fill.scene_bounds(&tilt, Some(frect(30.0, 0.0, 40.0, 10.0))),
            None
        );
        let behind = Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.1, 0.0, 1.0]]);
        assert_eq!(fill.scene_bounds(&behind, None), None, "w < 0 at x = 21");
        let border = SdfShape::Border {
            shape: RoundedRect {
                rect: frect(0.0, 0.0, 20.0, 20.0),
                radii: CornerRadii::SQUARE,
            },
            width: 3.0,
            color: Premultiplied([1.0; 4]),
        };
        assert_eq!(border.scene_hole(&identity), border.hole());
        assert_eq!(border.scene_hole(&tilt), None);
    }

    #[test]
    fn a_planes_sampling_maps_like_a_texture_draw() {
        for t in Transform::ALL {
            let d = draw(t);
            for (x, y) in [(100.0, 50.0), (113.0, 61.5), (140.0, 70.0)] {
                let s = (x - 100.0) / 40.0;
                let v = (y - 50.0) / 20.0;
                assert_eq!(
                    d.sampling().at(s, v),
                    d.src_point(Point::new(x, y)),
                    "{t:?}"
                );
            }
        }
    }

    #[test]
    fn a_place_tells_the_fraction_of_the_plane_at_a_point() {
        let mut place = PlanePlace::at(frect(10.0, 20.0, 30.0, 60.0));
        assert_eq!(
            place.fraction_at(Point::new(15.0, 50.0)),
            Some((0.25, 0.75))
        );
        place.transform = koke_geom::Affine2::scaling(2.0, 2.0).homography();
        assert_eq!(
            place.fraction_at(Point::new(30.0, 100.0)),
            Some((0.25, 0.75))
        );
        place.transform = Homography::from_rows([[0.0; 3]; 3]);
        assert_eq!(place.fraction_at(Point::new(0.0, 0.0)), None);
    }

    #[test]
    fn a_plane_shrunk_far_from_the_origin_still_tells_its_fraction() {
        let place = PlanePlace {
            plane: frect(2600.0, 500.0, 3800.0, 1500.0),
            transform: koke_geom::Affine2::scaling(0.1, 0.1)
                .about(Point::new(3600.0, 1000.0))
                .homography(),
            radii: CornerRadii::SQUARE,
        };
        let (s, t) = place.fraction_at(Point::new(3560.0, 1000.0)).unwrap();
        assert!((s - 0.5).abs() < 1e-9 && (t - 0.5).abs() < 1e-9, "{s} {t}");
    }

    #[test]
    fn a_border_and_a_clipped_shadow_leave_their_inside_alone() {
        let shape = RoundedRect {
            rect: frect(0.0, 0.0, 100.0, 60.0),
            radii: CornerRadii([6.0, 2.0, 0.0, 1.0]),
        };
        let color = Premultiplied([1.0; 4]);
        let border = SdfShape::Border {
            shape,
            width: 3.0,
            color,
        };
        // The inner edge (3, 3, 97, 57) with radii up to 3, and a pixel.
        assert_eq!(border.hole(), Some(frect(7.0, 7.0, 93.0, 53.0)));
        let shadow = |cutout| SdfShape::Shadow {
            shape,
            sigma: 4.0,
            color,
            cutout,
        };
        assert_eq!(
            shadow(Some(shape)).hole(),
            Some(frect(7.0, 7.0, 93.0, 53.0))
        );
        assert_eq!(shadow(None).hole(), None);
        assert_eq!(SdfShape::Fill { shape, color }.hole(), None);
        let wide = SdfShape::Border {
            shape,
            width: 30.0,
            color,
        };
        assert_eq!(wide.hole(), None, "no inner edge");
    }
}
