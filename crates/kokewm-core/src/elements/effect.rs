// SPDX-License-Identifier: GPL-3.0-or-later
//! The effect extension of a Smithay renderer: operations that Smithay's `Frame` does not
//! offer (framebuffer effects, textures drawn on transformed planes, shapes drawn by their
//! signed distance, and the cursor's tile of `elements::cursor`).
//!
//! The planes and shapes are the elements' vocabulary in the output's physical space (as
//! Smithay's `Frame` takes rectangles, before `Frame::transformation`): the adapter maps them
//! onto its framebuffer in one place, the output's transform included (corner radii swap
//! with it; ADR-027 decision 2).

use std::hash::Hasher;

use koke_color::OutputAdapt;
use koke_geom::{
    Affine2, Framebuffer, Homography, OutputPhysical, Point, ProjectionError, Rect, Size,
};
use koke_render::ops::{BlendMode, ImageAnchor, SqueezeLead, TextureColor};
use smithay::{
    backend::renderer::Color32F,
    utils::{Buffer, Physical, Rectangle, Transform},
};

use super::color::ColorRenderer;
use super::commit::{DebugText, DrawnBits};
use super::cursor::CursorOps;
use super::fold::Piece;
use super::scanout::ScanoutOps;
use super::sky::SkyLook;
use crate::geom_bridge::{rect_from_smithay, rect_to_smithay};

/// A renderer whose frames can record effect operations and the cursor's operations.
///
/// The accessor lives on the renderer rather than on the frame because a generic
/// higher-ranked bound on `R::Frame<'f, 'b>` does not compile against Smithay's frame GAT
/// (see `docs/research/evidence/gatcheck`).
pub(crate) trait EffectRenderer: ColorRenderer {
    /// A logical handle to a captured backdrop, resolved when the frame is finished.
    type Backdrop: Clone + 'static;

    /// The effect, cursor and scanout operations of one in-progress frame.
    type Ops<'a, 'f, 'b>: EffectOps<Error = Self::Error, Backdrop = Self::Backdrop, Texture = Self::TextureId>
        + CursorOps<Error = Self::Error>
        + ScanoutOps<Error = Self::Error, Texture = Self::TextureId>
    where
        Self: 'f,
        'b: 'f,
        'f: 'a;

    /// Borrows the effect, cursor and scanout operations of `frame`.
    fn effects<'a, 'f, 'b>(frame: &'a mut Self::Frame<'f, 'b>) -> Self::Ops<'a, 'f, 'b>
    where
        'b: 'f;

    /// The texture of the renderer's snapshot `key` (a closed window's ghost; m4-plan N4),
    /// whose contents fill its top-left corner: `None` if the renderer has no such
    /// snapshot (another generation's, or one whose handles are all gone).
    fn snapshot_texture(&self, key: SnapshotKey) -> Option<Self::TextureId> {
        let _ = key;
        None
    }

    /// The texture of the renderer's thumbnail `key` (a window's copy with a mip chain, which
    /// an overview mode draws small; m4-plan E9, E13), whose contents fill all of it: `None`
    /// if the renderer has no such thumbnail (another generation's, or one whose handles are
    /// all gone).
    fn thumbnail_texture(&self, key: ThumbnailKey) -> Option<Self::TextureId> {
        let _ = key;
        None
    }

    /// The texture of the scene the renderer shares under `key` (what a mirror shows:
    /// ADR-041), whose contents fill all of it: `None` if the renderer shares no such scene
    /// (another generation's, or one whose handles are all gone).
    fn shared_scene_texture(&self, key: SharedSceneKey) -> Option<Self::TextureId> {
        let _ = key;
        None
    }
}

/// Names one snapshot of a renderer (a copy of a window's surfaces, M4 N4): plain data that
/// a scene carries, which the renderer resolves while it holds the snapshot
/// ([`EffectRenderer::snapshot_texture`]). Never reused within a process.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SnapshotKey(pub(crate) u64);

/// Names one thumbnail of a renderer (a window's copy with a mip chain: m4-plan E9, E13):
/// plain data that a scene carries, which the renderer resolves while it holds the
/// thumbnail ([`EffectRenderer::thumbnail_texture`]). Never reused within a process.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ThumbnailKey(pub(crate) u64);

/// Names one scene a renderer shares with the frames of other outputs (ADR-041): plain data
/// that a scene carries, which the renderer resolves while it is shared
/// ([`EffectRenderer::shared_scene_texture`]). Never reused within a process.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SharedSceneKey(pub(crate) u64);

/// What a framebuffer effect does to the backdrop it captures.
///
/// The elements' vocabulary: the adapter converts it to its renderer's effects in one place.
/// `pub` (in this crate-private module) only because the testkit's recorded operations show
/// it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BackdropEffect {
    /// The backdrop as captured (a user's shader reads it at binding 1).
    Copy,
    /// Each color component `c` of the backdrop, NaN read as 0 and clamped to [0, 1], becomes
    /// `1 - c`; alpha is kept.
    Invert,
}

/// The radii of a rectangle's corners, in the output's physical pixels: top-left, top-right,
/// bottom-right, bottom-left (as the rectangle lies in the output's physical space). Zero is
/// a square corner; radii past half the shorter side are drawn as that.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Radii(pub [f64; 4]);

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
impl Radii {
    /// Square corners.
    pub const SQUARE: Self = Self([0.0; 4]);

    /// Converts logical radii to output pixels.
    pub(crate) fn from_logical(radii: [f32; 4], scale: koke_geom::Scale120) -> Self {
        Self(radii.map(|r| f64::from(r.max(0.0)) * scale.as_f64()))
    }
}

/// A rectangle with rounded corners, in the output's physical space.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RoundedArea {
    /// The rectangle.
    pub rect: Rect<f64, OutputPhysical>,
    /// The radii of its corners.
    pub radii: Radii,
}

/// How an element draws a texture as a plane ([`EffectOps::draw_plane`]): placed with
/// fractional coordinates, mapped by an affine or a window plane's projective map, tinted,
/// with rounded corners, and covered at its edges by the distance to them.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PlaneEffect {
    /// The plane before `transform`, where the whole sampled texture is stretched, and the
    /// radii of its corners in its own units.
    pub area: RoundedArea,
    /// The map of the plane on the output: the identity draws it where it lies.
    pub transform: Homography<OutputPhysical, OutputPhysical>,
    /// Multiplies the premultiplied texture channel by channel: `[a; 4]` is an opacity of
    /// `a` (a window's alpha, applied to each of its surfaces; ADR-027 decision 2).
    pub tint: [f32; 4],
    /// How the texture's samples become blend-space values before the tint (a color-managed
    /// surface's decode and its window's adaptation, or a layer's adaptation: ADR-029
    /// decisions 22–24); of a crossfade, the adaptation alone, once on the mix (D-3).
    pub color: TextureColor,
}

/// Why a plane is not drawn.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unprojected {
    /// A corner does not project in front of the near plane, a value is not finite, or the
    /// plane is seen edge-on.
    #[error("the plane does not project: {0}")]
    Projection(ProjectionError),
    /// The plane's rectangle is empty.
    #[error("the plane is empty")]
    Empty,
}

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
impl PlaneEffect {
    /// The plane's projected corners' bounds on the output: what it may cover before the
    /// coverage of its edges. An error if it is not drawn.
    pub fn projected(&self) -> Result<Rect<f64, OutputPhysical>, Unprojected> {
        if self.area.rect.is_empty() {
            return Err(Unprojected::Empty);
        }
        if self.transform.is_identity() {
            return Ok(self.area.rect);
        }
        let quad = self
            .transform
            .project(self.area.rect)
            .map_err(Unprojected::Projection)?;
        // Window planes are two-sided. Cube and overview cull their own back faces.
        Ok(quad.bounds())
    }

    /// The pixels the plane may change on the output: its projected bounds and a pixel
    /// around them for its edges' coverage. `None` if it is not drawn or lies past `i32`.
    pub fn reach(&self) -> Option<Rectangle<i32, Physical>> {
        let bounds = self.projected().ok()?.grown(1.0).ok()?.round_out().ok()?;
        Some(rect_to_smithay(bounds))
    }
}

/// A bent surface an element draws a texture on ([`EffectOps::draw_mesh`]), in the output's
/// physical space: over the unit square of its parameters `(u, v)` (across and down the
/// plane it bends, a window's frame).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum MeshShape {
    /// A bicubic Bézier patch of 16 control points, row by row from the top-left (wobbly's
    /// mesh; m4-plan E5).
    Bezier([Point<f64, OutputPhysical>; 16]),
    /// `from` squeezed into `to`, `t` of the way (in [0, 1]): the rows nearer the edge that
    /// leads narrow and move into it first (squeezimize; m4-plan E3).
    Squeeze {
        /// The rectangle at `t = 0`.
        from: Rect<f64, OutputPhysical>,
        /// The rectangle at `t = 1`.
        to: Rect<f64, OutputPhysical>,
        /// How far.
        t: f64,
        /// The edge of `from` that leads ([`VisualState::squeeze_leads`]).
        ///
        /// [`VisualState::squeeze_leads`]: crate::fx::VisualState::squeeze_leads
        leads: SqueezeLead,
    },
}

/// A part of a mesh's parameters: `u` from `u[0]` to `u[1]` across, `v` from `v[0]` to
/// `v[1]` down; past [0, 1] beyond the shape's own square (a client-side shadow past a
/// window's frame).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MeshPart {
    /// Across.
    pub u: [f64; 2],
    /// Down.
    pub v: [f64; 2],
}

impl MeshPart {
    /// The whole unit square.
    pub const WHOLE: Self = Self {
        u: [0.0, 1.0],
        v: [0.0, 1.0],
    };

    /// The part that `drawn` is of `frame`, where `frame` is the shape's unit square: the
    /// place of a surface (or of a window's layer) on its window's frame. `None` if `frame`
    /// is empty.
    pub fn of(drawn: Rect<f64, OutputPhysical>, frame: Rect<f64, OutputPhysical>) -> Option<Self> {
        if frame.is_empty() {
            return None;
        }
        let across = |x: f64| (x - frame.left()) / frame.width();
        let down = |y: f64| (y - frame.top()) / frame.height();
        Some(Self {
            u: [across(drawn.left()), across(drawn.right())],
            v: [down(drawn.top()), down(drawn.bottom())],
        })
    }
}

/// How an element draws a texture on a bent surface ([`EffectOps::draw_mesh`]): the texture
/// stretched over `part` of `shape`, tinted, with rounded corners.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MeshEffect {
    /// The surface of the whole plane (a window's frame), where it lies.
    pub shape: MeshShape,
    /// Where `shape` is drawn on the output: the identity where it lies, or a window's
    /// placement (slid with its group, turned by wrot: m4-plan E8, E16).
    pub map: Affine2<OutputPhysical>,
    /// The part of the shape's parameters the texture covers.
    pub part: MeshPart,
    /// The texture's plane before it is bent, in physical pixels: its corner radii and the
    /// coverage of its edges are in these units.
    pub size: Size<f64, OutputPhysical>,
    /// The radii of the plane's corners.
    pub radii: Radii,
    /// Multiplies the premultiplied texture channel by channel.
    pub tint: [f32; 4],
    /// The window's adaptation to the output, before the tint: the texture is a decoded
    /// layer, or a surface whose samples are blend-space values (a mesh does not decode).
    pub adapt: Option<OutputAdapt>,
}

impl MeshEffect {
    /// The surface koke-render draws, in the output's physical space (relabelled as the
    /// framebuffer's, which the adapter maps it onto): `part` of `shape`, drawn under `map`
    /// (a patch's control points mapped, a squeeze mapped as a whole: exact, both affine).
    pub(crate) fn surface(&self) -> koke_render::ops::MeshSurface {
        use koke_render::ops::{MeshPart as RenderPart, MeshSurface};
        let fb = |p: Point<f64, OutputPhysical>| Point::<f64, Framebuffer>::new(p.x(), p.y());
        let rect = |r: Rect<f64, OutputPhysical>| {
            Rect::<f64, Framebuffer>::from_edges(r.left(), r.top(), r.right(), r.bottom())
        };
        let whole = match self.shape {
            MeshShape::Bezier(points) => MeshSurface::Bezier(points.map(fb)),
            MeshShape::Squeeze { from, to, t, leads } => match (rect(from), rect(to)) {
                (Ok(from), Ok(to)) => MeshSurface::squeeze(from, to, t, leads),
                // Not finite: a squeeze without bounds, which draws nothing.
                _ => MeshSurface::Bezier([Point::new(f64::NAN, f64::NAN); 16]),
            },
        };
        whole
            .part(RenderPart {
                u: self.part.u,
                v: self.part.v,
            })
            .mapped(&Affine2::from_rows(self.map.rows()))
    }

    /// The pixels the texture may change on the output: the bounds of its surface's grid and
    /// a pixel. `None` if a value is not finite, the plane is empty, or it lies past `i32`.
    pub fn reach(&self) -> Option<Rectangle<i32, Physical>> {
        if self.size.is_empty() {
            return None;
        }
        let bounds = self.surface().bounds()?.round_out().ok()?;
        let bounds = Rect::<i32, OutputPhysical>::from_edges(
            bounds.left(),
            bounds.top(),
            bounds.right(),
            bounds.bottom(),
        )
        .ok()?;
        Some(rect_to_smithay(bounds))
    }
}

/// What a user's fragment shader draws on ([`EffectOps::draw_user`]): the plane or the bent
/// surface the window's built-in draw would cover, which draws instead where the frame has no
/// pipeline of the shader ready (m7-plan 4.7).
/// `pub` (in this crate-private module) only because the testkit's recorded operations show
/// it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum UserSurface {
    /// A plane.
    Plane(PlaneEffect),
    /// A bent surface.
    Mesh(MeshEffect),
}

/// How a user's fragment shader draws a window (ABI v1; [`EffectOps::draw_user`]): its
/// pipeline and the values the push block passes.
/// `pub` (in this crate-private module) only because the testkit's recorded operations show
/// it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UserShade {
    /// The pipeline the frame looks up (koke-render's `UserPipelineLookup`).
    pub pipeline: koke_render::UserDrawKey,
    /// Seconds since the effect began.
    pub time: f32,
    /// The output's scale.
    pub scale: f32,
    /// The window's layer: physical width and height, logical width and height.
    pub size: [f32; 4],
    /// The user values, static then animated.
    pub values: koke_render::ops::UserValues,
    /// What binding 1 reads.
    pub second: UserBinding,
}

/// What binding 1 of a user's shader reads, as the element says it (ABI v1; `EffectSecond`).
/// `pub` (in this crate-private module) only because the testkit's recorded operations show
/// it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UserBinding {
    /// Nothing: a transparent image.
    Clear,
    /// The window's old content: a crossfade's old texture (none: transparent).
    Old,
    /// The copy of what is drawn behind the element, captured as it draws (a bent surface
    /// has none: transparent).
    Backdrop,
}

/// What binding 1 of a user's draw reads ([`EffectOps::draw_user`]).
#[derive(Debug)]
pub enum UserSecond<'a, T, B> {
    /// A transparent image.
    Clear,
    /// A texture.
    Texture(PlaneTexture<'a, T>),
    /// A backdrop this frame captured ([`EffectOps::capture_backdrop`]).
    Backdrop(&'a B),
}

/// A texture an element draws on a plane, as `Frame::render_texture_from_to` takes it: the
/// texture, its sampled rectangle, and the transform of its contents.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
#[derive(Debug)]
pub struct PlaneTexture<'a, T> {
    /// The texture.
    pub texture: &'a T,
    /// The sampled rectangle, in buffer coordinates.
    pub src: Rectangle<f64, Buffer>,
    /// The transform of the texture's contents (the buffer transform).
    pub transform: Transform,
}

impl<T> Clone for PlaneTexture<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for PlaneTexture<'_, T> {}

/// A shape an element draws by its signed distance ([`EffectOps::draw_sdf`]), in the output's
/// physical space, with a premultiplied color: covered at its edges by the distance to them.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SdfShape {
    /// A filled rounded rectangle.
    Fill {
        /// The shape.
        area: RoundedArea,
        /// Its premultiplied color.
        color: Color32F,
    },
    /// The band `width` wide inside a rounded rectangle's edge.
    Border {
        /// The outer edge.
        area: RoundedArea,
        /// The width of the band.
        width: f64,
        /// Its premultiplied color.
        color: Color32F,
    },
    /// A rounded rectangle blurred by a Gaussian of `sigma` (a window's shadow), outside
    /// `cutout` if there is one (a shadow clipped inside the window).
    Shadow {
        /// The shape that casts the shadow.
        area: RoundedArea,
        /// The standard deviation of the blur, at least [`SdfShape::MIN_SIGMA`].
        sigma: f64,
        /// The premultiplied color where the shadow is whole.
        color: Color32F,
        /// Where the shadow is not drawn.
        cutout: Option<RoundedArea>,
    },
    /// A line segment `width` wide with round caps.
    Segment {
        /// One end.
        from: Point<f64, OutputPhysical>,
        /// The other end.
        to: Point<f64, OutputPhysical>,
        /// The width.
        width: f64,
        /// Its premultiplied color.
        color: Color32F,
    },
}

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
impl SdfShape {
    /// The smallest standard deviation of a shadow (koke-render's `SdfShape::MIN_SIGMA`).
    pub const MIN_SIGMA: f64 = 1.0 / 64.0;

    /// How many sigmas a shadow reaches past its shape (koke-render's
    /// `SdfShape::SHADOW_REACH`).
    pub const SHADOW_REACH: f64 = 3.0;

    /// The pixels the shape may change on the output: its bounding box with a pixel around
    /// it for its edges' coverage, a shadow's shape with its reach and a pixel. An element
    /// that draws the shape has at least this geometry (ADR-027 decision 2: the persistent
    /// scene redraws no pixel outside an element's geometry). `None` if a value is not
    /// finite, the shape is empty, or it lies past `i32`.
    pub fn reach(&self) -> Option<Rectangle<i32, Physical>> {
        let area_bounds = |a: &RoundedArea, by: f64| {
            let finite = a.radii.0.iter().all(|r| !r.is_infinite());
            (finite && !a.rect.is_empty()).then(|| a.rect.grown(by).ok())?
        };
        let bounds = match self {
            SdfShape::Fill { area, .. } => area_bounds(area, 1.0)?,
            SdfShape::Border { area, width, .. } => {
                (width.is_finite() && *width > 0.0).then_some(())?;
                area_bounds(area, 1.0)?
            }
            SdfShape::Shadow { area, sigma, .. } => {
                sigma.is_finite().then_some(())?;
                let reach = (Self::SHADOW_REACH * sigma.max(Self::MIN_SIGMA)).ceil();
                area_bounds(area, reach + 1.0)?
            }
            SdfShape::Segment {
                from, to, width, ..
            } => {
                let ends = [from.x(), from.y(), to.x(), to.y()];
                (width.is_finite() && *width > 0.0 && ends.iter().all(|v| v.is_finite()))
                    .then_some(())?;
                Rect::from_edges(
                    from.x().min(to.x()),
                    from.y().min(to.y()),
                    from.x().max(to.x()),
                    from.y().max(to.y()),
                )
                .ok()?
                .grown(width / 2.0 + 1.0)
                .ok()?
            }
        };
        Some(rect_to_smithay(bounds.round_out().ok()?))
    }

    /// The pixels the shape may change on the output when it is drawn at `place`: its
    /// [`SdfShape::reach`] within the place's clip, mapped, and a pixel around it (that part
    /// itself, in whole pixels, under the identity map). `None` as [`SdfShape::reach`], or
    /// if nothing is left within the clip or a corner of that part does not project.
    pub fn reach_on(&self, place: &ShapePlace) -> Option<Rectangle<i32, Physical>> {
        let reach = self.reach()?;
        if place.map.is_identity() && place.clip.is_none() {
            return Some(reach);
        }
        let reach = rect_from_smithay(reach).ok()?.to_f64();
        let reach = match place.clip {
            Some(clip) => reach.intersection(&clip)?,
            None => reach,
        };
        if place.map.is_identity() {
            return Some(rect_to_smithay(reach.round_out().ok()?));
        }
        let corners = [
            (reach.left(), reach.top()),
            (reach.right(), reach.top()),
            (reach.left(), reach.bottom()),
            (reach.right(), reach.bottom()),
        ];
        let (mut left, mut top) = (f64::INFINITY, f64::INFINITY);
        let (mut right, mut bottom) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (x, y) in corners {
            let p = place.map.map(Point::new(x, y)).ok()?;
            left = left.min(p.x());
            top = top.min(p.y());
            right = right.max(p.x());
            bottom = bottom.max(p.y());
        }
        let mapped = Rect::from_edges(left, top, right, bottom)
            .ok()?
            .grown(1.0)
            .ok()?;
        Some(rect_to_smithay(mapped.round_out().ok()?))
    }
}

/// Where a shape is drawn ([`EffectOps::draw_sdf`]): mapped from its own units (the output's
/// physical space where it lies) by `map`, and only within `clip` of those units if there is
/// one, the clip's edge covered as the shape's are.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShapePlace {
    /// The identity for a shape drawn where it lies, a turn for one on a window wrot turns
    /// (m4-plan E16), a perspective for one on a cube's face (E12).
    pub map: Homography<OutputPhysical, OutputPhysical>,
    /// Where it is drawn at all (a cube's face).
    pub clip: Option<Rect<f64, OutputPhysical>>,
}

impl ShapePlace {
    /// Where the shape lies, anywhere.
    pub fn identity() -> Self {
        Self {
            map: Homography::identity(),
            clip: None,
        }
    }

    /// Mapped by the affine `map`, anywhere.
    pub fn affine(map: &Affine2<OutputPhysical>) -> Self {
        Self {
            map: map.homography(),
            clip: None,
        }
    }
}

/// A glass of an element ([`EffectOps::glass`]; m6-plan U8, 4.12's CP-M6-1 notes): the blur
/// of what is drawn so far under `region`, kept by the renderer for reuse under `id`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GlassBlur {
    /// Which glass: the same value for the same glass from frame to frame (a decoration's
    /// node and piece), under which its blur is kept.
    pub id: u64,
    /// Where it draws.
    pub region: Rectangle<i32, Physical>,
    /// The blur's radius (a Gaussian's deviation, as a CSS `blur()`), physical px.
    pub radius: f64,
    /// Its saturation: 0 gray, 1 as it is, up to 2.
    pub saturation: f32,
    /// Multiplies the premultiplied blur channel by channel (the glass's opacity and tint).
    pub multiply: [f32; 4],
    /// The output's blur epoch its frame draws at (its render epoch, J-5335, but a new
    /// plane path's): a blur kept under another one is not drawn again
    /// ([`EffectOps::glass_kept`]; judgment-log 134, J-10098).
    pub epoch: u64,
}

/// The line of a gradient ([`FillPaint::Gradient`]), in the output's physical space where its
/// shape lies (before the shape's map).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GradientLine {
    /// From `from` (offset 0) to `to` (offset 1); a point's offset is its projection.
    Linear {
        from: Point<f64, OutputPhysical>,
        to: Point<f64, OutputPhysical>,
    },
    /// Around `center`: a point's offset is its distance over `radius`.
    Radial {
        center: Point<f64, OutputPhysical>,
        radius: f64,
    },
}

/// A gradient an element fills a shape with: its line and its stops (offset, straight
/// blend-space red, green, blue, alpha), the offsets ascending.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientFill {
    pub line: GradientLine,
    pub stops: Vec<(f32, [f32; 4])>,
}

/// An image an element fills a shape with: `texture`'s sampled rectangle stretched over
/// `copy` (the output's physical space where the shape lies before its place's map, or
/// where it is drawn: `anchor`), repeated across the shape if `tile`, multiplied by `tint`
/// (premultiplied in use).
#[derive(Debug)]
pub struct ImageFill<'a, T> {
    pub texture: PlaneTexture<'a, T>,
    pub copy: Rect<f64, OutputPhysical>,
    pub anchor: ImageAnchor,
    pub tile: bool,
    /// Opaque black lies under it.
    pub over_black: bool,
    pub tint: [f32; 4],
}

/// What an element fills a rounded rectangle with besides one color ([`EffectOps::draw_fill`]).
#[derive(Debug)]
pub enum FillPaint<'a, T> {
    Gradient(&'a GradientFill),
    Image(ImageFill<'a, T>),
}

// What each value of this vocabulary draws, as an element's commit takes it
// (`elements::commit`): every field, in the order its Debug prints them, each enum's variant
// by its tag.

impl DrawnBits for Radii {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self(radii) = self;
        radii.feed(h);
    }
}

impl DrawnBits for RoundedArea {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self { rect, radii } = self;
        rect.feed(h);
        radii.feed(h);
    }
}

impl DrawnBits for PlaneEffect {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self {
            area,
            transform,
            tint,
            color,
        } = self;
        area.feed(h);
        transform.feed(h);
        tint.feed(h);
        color.feed(h);
    }
}

impl DrawnBits for TextureColor {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self { decode, adapt } = self;
        // A decode has no accessor of its bits; no commit takes a decode today (the
        // decorations' planes draw in the blend space, the meshes and layers adapt alone).
        decode.as_ref().map(DebugText).feed(h);
        adapt.feed(h);
    }
}

impl DrawnBits for MeshShape {
    fn feed<H: Hasher>(&self, h: &mut H) {
        match self {
            Self::Bezier(points) => {
                h.write_u8(0);
                points.feed(h);
            }
            Self::Squeeze { from, to, t, leads } => {
                h.write_u8(match leads {
                    SqueezeLead::Bottom => 1,
                    SqueezeLead::Top => 2,
                });
                from.feed(h);
                to.feed(h);
                t.feed(h);
            }
        }
    }
}

impl DrawnBits for MeshPart {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self { u, v } = self;
        u.feed(h);
        v.feed(h);
    }
}

impl DrawnBits for MeshEffect {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self {
            shape,
            map,
            part,
            size,
            radii,
            tint,
            adapt,
        } = self;
        shape.feed(h);
        map.feed(h);
        part.feed(h);
        size.feed(h);
        radii.feed(h);
        tint.feed(h);
        adapt.feed(h);
    }
}

impl DrawnBits for UserShade {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self {
            pipeline,
            time,
            scale,
            size,
            values,
            second,
        } = self;
        pipeline.feed(h);
        time.feed(h);
        scale.feed(h);
        size.feed(h);
        values.get().feed(h);
        second.feed(h);
    }
}

impl DrawnBits for UserBinding {
    fn feed<H: Hasher>(&self, h: &mut H) {
        h.write_u8(match self {
            Self::Clear => 0,
            Self::Old => 1,
            Self::Backdrop => 2,
        });
    }
}

impl DrawnBits for SdfShape {
    fn feed<H: Hasher>(&self, h: &mut H) {
        match self {
            Self::Fill { area, color } => {
                h.write_u8(0);
                area.feed(h);
                color.feed(h);
            }
            Self::Border { area, width, color } => {
                h.write_u8(1);
                area.feed(h);
                width.feed(h);
                color.feed(h);
            }
            Self::Shadow {
                area,
                sigma,
                color,
                cutout,
            } => {
                h.write_u8(2);
                area.feed(h);
                sigma.feed(h);
                color.feed(h);
                cutout.feed(h);
            }
            Self::Segment {
                from,
                to,
                width,
                color,
            } => {
                h.write_u8(3);
                from.feed(h);
                to.feed(h);
                width.feed(h);
                color.feed(h);
            }
        }
    }
}

impl DrawnBits for ShapePlace {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self { map, clip } = self;
        map.feed(h);
        clip.feed(h);
    }
}

impl DrawnBits for GlassBlur {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self {
            id,
            region,
            radius,
            saturation,
            multiply,
            epoch,
        } = self;
        id.feed(h);
        region.feed(h);
        radius.feed(h);
        saturation.feed(h);
        multiply.feed(h);
        epoch.feed(h);
    }
}

impl DrawnBits for GradientLine {
    fn feed<H: Hasher>(&self, h: &mut H) {
        match self {
            Self::Linear { from, to } => {
                h.write_u8(0);
                from.feed(h);
                to.feed(h);
            }
            Self::Radial { center, radius } => {
                h.write_u8(1);
                center.feed(h);
                radius.feed(h);
            }
        }
    }
}

impl DrawnBits for GradientFill {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self { line, stops } = self;
        line.feed(h);
        stops.feed(h);
    }
}

/// Effect operations recorded into an in-progress frame.
///
/// Rectangles are in the frame's output Physical space, the same space as
/// `Frame::draw_solid`'s `dst`, before `Frame::transformation` is applied.
pub(crate) trait EffectOps {
    type Error;
    type Backdrop;
    /// The renderer's texture.
    type Texture;

    /// Captures what has been drawn so far inside `region`, processed by `effect`.
    ///
    /// `region` is the effect's whole geometry and may extend past the output, with negative
    /// coordinates or beyond its size; implementations clip it to the framebuffer.
    fn capture_backdrop(
        &mut self,
        region: Rectangle<i32, Physical>,
        effect: BackdropEffect,
    ) -> Result<Self::Backdrop, Self::Error>;

    /// Draws a previously captured backdrop into `dst`, limited to `damage` (relative to `dst`).
    ///
    /// `dst` is the effect's whole geometry and may extend past the output like `region`;
    /// `damage` lies inside the output.
    fn draw_backdrop(
        &mut self,
        backdrop: &Self::Backdrop,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
        )
    )]
    /// Draws `texture` on the plane of `effect`, blended, limited to `damage` (relative to
    /// `dst`, the element's geometry). A plane that is not drawn ([`Unprojected`]) draws
    /// nothing.
    fn draw_plane(
        &mut self,
        texture: PlaneTexture<'_, Self::Texture>,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
        )
    )]
    /// Draws `old` and `new` blended into one plane, `old · (1 − t) + new · t`, then as
    /// [`EffectOps::draw_plane`] does: at `t = 1` nothing of `old` is left (ADR-027 decision
    /// 3).
    fn draw_crossfade(
        &mut self,
        old: PlaneTexture<'_, Self::Texture>,
        new: PlaneTexture<'_, Self::Texture>,
        t: f32,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// Draws `texture` stretched over a bent surface (`effect`), blended, limited to `damage`
    /// (relative to `dst`, the element's geometry). A surface without bounds draws nothing.
    fn draw_mesh(
        &mut self,
        texture: PlaneTexture<'_, Self::Texture>,
        effect: &MeshEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// Draws `texture` on `surface` with the user's shader `shade` (binding 0), `second` at
    /// binding 1, blended, limited to `damage` (relative to `dst`, the element's geometry).
    /// Where the frame has no pipeline of the shader ready (or on an offscreen layer), the
    /// surface's built-in draw ([`EffectOps::draw_plane`], [`EffectOps::draw_mesh`]) draws
    /// instead.
    fn draw_user(
        &mut self,
        texture: PlaneTexture<'_, Self::Texture>,
        second: UserSecond<'_, Self::Texture, Self::Backdrop>,
        surface: &UserSurface,
        shade: &UserShade,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// Draws `shape` at `place` (where it lies, turned with a window wrot turns: m4-plan
    /// E16, or on a cube's face: E12), blended, limited to `damage` (relative to `dst`, the
    /// element's geometry).
    fn draw_sdf(
        &mut self,
        shape: &SdfShape,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// The blur of the glass `glass` (m6-plan U8; 4.12's CP-M6-1 notes): the one the
    /// renderer kept of an earlier frame while it still applies (the same glass, region and
    /// blur, and nothing of `below` (absolute, what changed under it as far as the caller
    /// knows) meets what it reads), else a new blur of what is drawn so far, read around
    /// `glass.region` as far as the blur reaches (what lies under it there must be drawn
    /// already). Glasses come in their drawing order, the lower first.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "m6 wave 3b: the decorations' elements are wired in by U5"
        )
    )]
    fn glass(
        &mut self,
        glass: &GlassBlur,
        below: &[Rectangle<i32, Physical>],
    ) -> Result<Self::Backdrop, Self::Error>;

    /// The blur the renderer kept of the glass `glass`, to draw in place of a new one whatever
    /// changed under it since (a glass past the output's blur area: judgment-log 134): an
    /// [`EffectOps::glass`]'s of an earlier frame of the same glass, region, blur and blur
    /// epoch whose backdrop still draws; `None` if there is none (a new or moved glass,
    /// another blur, blur epoch or backdrops table, one the renderer let go). Nothing of the
    /// scene is read. `changed_below` tells that what lies under the glass changed since the
    /// frame that last drew it: the glass is then stale, as one with no kept blur is, until an
    /// [`EffectOps::glass`] blurs it anew (koke-render's `Backdrops::stale_glasses`).
    fn glass_kept(
        &mut self,
        glass: &GlassBlur,
        changed_below: bool,
    ) -> Result<Option<Self::Backdrop>, Self::Error>;

    /// Whether the backdrops this frame draws with hold `backdrop` (a [`EffectOps::glass`]'s
    /// of an earlier frame): an output whose scene was replaced, or whose device was rebuilt,
    /// draws with new ones, and a blur of the old draws nothing there (J-4861).
    fn holds(&self, backdrop: &Self::Backdrop) -> bool;

    /// Draws the blur of `backdrop` (a [`EffectOps::glass`]'s or [`EffectOps::glass_kept`]'s)
    /// within `area` at `place` (each pixel shows the blur of what lies at that pixel,
    /// whatever the map does to the shape), blended, limited to `damage` (relative to `dst`,
    /// the element's geometry).
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "m6 wave 3b: the decorations' elements are wired in by U5"
        )
    )]
    fn draw_glass(
        &mut self,
        backdrop: &Self::Backdrop,
        area: &RoundedArea,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// Draws the blur of `backdrop` (a [`EffectOps::glass`]'s) on a bent surface (`effect`;
    /// a bent window's glass: each pixel shows the blur of what lies at that pixel), times the
    /// coverage `mask` gives through the surface as [`EffectOps::draw_mesh`] samples its
    /// texture and `effect`'s tint, blended, limited to `damage` (relative to `dst`, the
    /// element's geometry). The surface's corners are square and the mask is not adapted. A
    /// frame with nothing under it (a layer's) draws nothing.
    fn draw_mesh_glass(
        &mut self,
        backdrop: &Self::Backdrop,
        mask: PlaneTexture<'_, Self::Texture>,
        effect: &MeshEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// Draws the blur of `backdrop` (a [`EffectOps::glass`]'s) where the user's shader `shade`
    /// keeps `mask`: the shader draws the mask on `surface` as [`EffectOps::draw_user`] draws
    /// the window there, and the coverage of the blur is what it leaves of it; limited to
    /// `damage` (relative to `dst`, the element's geometry). Where the frame cannot draw the
    /// mask by the shader, and in a frame with nothing under it (a layer's), the glass draws
    /// nothing.
    fn draw_shaded_glass(
        &mut self,
        backdrop: &Self::Backdrop,
        mask: PlaneTexture<'_, Self::Texture>,
        surface: &UserSurface,
        shade: &UserShade,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// Draws `area` at `place` filled with `paint`, blended, covered at its edges as a
    /// shape's, limited to `damage` (relative to `dst`, the element's geometry).
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "m6 wave 3b: the decorations' elements are wired in by U5"
        )
    )]
    fn draw_fill(
        &mut self,
        paint: FillPaint<'_, Self::Texture>,
        area: &RoundedArea,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// Draws `texture` as the sky seen as `look` says over `dst` (the element's geometry),
    /// blended, limited to `damage` (relative to `dst`).
    fn draw_sky(
        &mut self,
        texture: &Self::Texture,
        look: &SkyLook,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), Self::Error>;

    /// Fills `target` (a decoration node's cache texture) with the user's UI fill `fill`
    /// that reads the backdrop (G6; m7-plan 4.7): binding 1 reads the copy of what is drawn so
    /// far within `backdrop` (on the output; a layer has none, and reads the transparent
    /// image). Recorded in the frame's order, within its common budget of user draws; one that
    /// does not draw keeps the target's content. A draw of the target after it shows it.
    fn draw_user_fill(
        &mut self,
        target: &Self::Texture,
        fill: &koke_render::UserFillDraw,
        backdrop: Rectangle<i32, Physical>,
    ) -> Result<(), Self::Error>;

    /// The draws until [`EffectOps::end_blend`] mix with what is under them by `blend`
    /// (m6-plan 4.3a's blend formula) instead of source-over: shapes, planes and fills;
    /// anything else drawn between draws nothing. A second call replaces the first.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "m6 wave 3b: the decorations' elements are wired in by U5"
        )
    )]
    fn begin_blend(&mut self, blend: BlendMode);

    /// The draws are source-over again.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "m6 wave 3b: the decorations' elements are wired in by U5"
        )
    )]
    fn end_blend(&mut self);

    /// The draws until [`EffectOps::end_pieces`] draw in `pieces`, each through the piece's map
    /// in place of the draw's own (what lies on a bent face of the cube: `elements::fold`):
    /// planes, shapes and fills; anything else drawn between draws nothing. A second call
    /// replaces the first.
    fn begin_pieces(&mut self, pieces: &[Piece]);

    /// The draws are whole again.
    fn end_pieces(&mut self);
}
