// SPDX-License-Identifier: GPL-3.0-or-later
//! The elements that draw through the renderer's planes and shapes (`EffectOps`): a texture
//! on a transformed plane ([`PlaneElement`], the wrapper that an effect puts around a
//! surface's element) and a shape by its signed distance ([`ShapeElement`]: shadows,
//! rounded decorations, lines).
//!
//! An effect that leaves a window as it is draws Smithay's own surface element instead
//! (ADR-027 decision 2: the identity is the plain element, which direct scanout needs).
//! Each element's geometry holds every pixel it may change, its shadow's reach and its
//! edges' coverage included, because the persistent scene redraws no pixel outside an
//! element's geometry (decision 2); and its opaque regions never cover a rounded corner.

mod clip;

use std::rc::Rc;

use clip::ProjectedClip;
use koke_geom::{Homography, OutputPhysical, Rect};
use koke_render::ops::TextureColor;
use smithay::{
    backend::renderer::{
        Renderer,
        element::{
            Element, Id, RenderElement, surface::WaylandSurfaceRenderElement,
            surface::WaylandSurfaceTexture,
        },
        utils::{CommitCounter, OpaqueRegions},
    },
    utils::{Buffer, Physical, Rectangle, Scale, Transform, user_data::UserDataMap},
};

use super::commit::commit_of;
use super::effect::{
    BackdropEffect, EffectOps, EffectRenderer, MeshEffect, PlaneEffect, PlaneTexture, Radii,
    RoundedArea, SdfShape, ShapePlace, UserBinding, UserSecond, UserShade, UserSurface,
};
use super::fold::{self, Piece};
use crate::geom_bridge::{rect_from_smithay, rect_to_smithay};

/// A texture drawn on a plane ([`PlaneEffect`]): placed with fractional coordinates, mapped
/// by an affine or projective map, tinted, with rounded corners.
///
/// Its commit must advance whenever what it draws changes other than by its geometry and
/// alpha, which Smithay's damage tracker compares itself: the texture's contents, the map,
/// the tint's colors or the radii.
pub(crate) struct PlaneElement<R: Renderer> {
    id: Id,
    commit: CommitCounter,
    texture: R::TextureId,
    src: Rectangle<f64, Buffer>,
    src_transform: Transform,
    /// A crossfade's old texture, and how far it has faded towards `texture`.
    old: Option<(Sampled<R::TextureId>, f32)>,
    effect: PlaneEffect,
    clip: Option<Box<ProjectedClip>>,
    reach: Rectangle<i32, Physical>,
    /// Relative to `reach`.
    opaque: Vec<Rectangle<i32, Physical>>,
    surface_ids: Vec<Id>,
    /// The user's shader it draws with, if any (the crossfade's old texture at binding 1).
    user: Option<UserShade>,
}

impl<R: Renderer> std::fmt::Debug for PlaneElement<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaneElement")
            .field("id", &self.id)
            .field("src", &self.src)
            .field("effect", &self.effect)
            .field("crossfade", &self.old.as_ref().map(|(_, t)| t))
            .field("reach", &self.reach)
            .finish_non_exhaustive()
    }
}

impl<R: Renderer> PlaneElement<R> {
    /// `texture`'s `src` (its contents turned by `src_transform`) drawn as `effect` says.
    /// `None` if the plane does not project or is empty.
    pub(crate) fn new(
        id: Id,
        commit: CommitCounter,
        texture: R::TextureId,
        src: Rectangle<f64, Buffer>,
        src_transform: Transform,
        effect: PlaneEffect,
    ) -> Option<Self> {
        let commit = if effect.area.radii == Radii::SQUARE {
            commit
        } else {
            commit_of(&(commit, effect.area.radii.0))
        };
        Some(Self {
            id,
            commit,
            texture,
            src,
            src_transform,
            old: None,
            reach: effect.reach()?,
            clip: None,
            effect,
            opaque: Vec::new(),
            surface_ids: Vec::new(),
            user: None,
        })
    }

    /// The same plane drawn by the user's shader `shade` (m7-plan 4.7): its texture at binding
    /// 0, at binding 1 what `shade.second` says (a crossfade's old texture, or the backdrop
    /// the element captures as it draws: J-7236), nothing opaque (the shader's output may not
    /// be). Where the frame has no pipeline of the shader ready, the plane draws as it would.
    /// Its commit must advance whenever `shade` changes (its time, its values).
    pub(crate) fn with_user(mut self, shade: UserShade) -> Self {
        self.commit = shade_commit(self.commit, &shade);
        self.user = Some(shade);
        self.opaque.clear();
        self
    }

    /// The same plane, its texture's samples read in `color` (`PlaneEffect::color`).
    pub(crate) fn with_color(mut self, color: TextureColor) -> Self {
        self.effect.color = color;
        self
    }

    pub(super) fn with_commit(mut self, commit: CommitCounter) -> Self {
        self.commit = commit;
        self
    }

    /// Associates a composited plane with the surfaces it replaces.
    pub(crate) fn with_surfaces(mut self, ids: Vec<Id>) -> Self {
        self.surface_ids = ids;
        self
    }

    pub(crate) fn surface_ids(&self) -> &[Id] {
        &self.surface_ids
    }

    /// Whether its draw captures the scene under it: its user's shader reads the backdrop.
    pub(crate) fn reads_scene(&self) -> bool {
        self.user
            .as_ref()
            .is_some_and(|shade| shade.second == UserBinding::Backdrop)
    }

    /// `old` crossfading to `new` at `t` (grid's old contents to the window's new ones,
    /// E11), drawn as `effect` says: `old · (1 − t) + new · t`. `None` as
    /// [`PlaneElement::new`].
    pub(crate) fn crossfade(
        id: Id,
        commit: CommitCounter,
        old: Sampled<R::TextureId>,
        new: Sampled<R::TextureId>,
        t: f32,
        effect: PlaneEffect,
    ) -> Option<Self> {
        let mut element = Self::new(id, commit, new.texture, new.src, new.transform, effect)?;
        element.old = Some((old, t));
        Some(element)
    }

    /// The texture of `surface` (an element made for an output of `scale`) drawn on its own
    /// place there, mapped by `transform`, tinted by `tint` and rounded by `radii`. Where
    /// the map is the identity and the tint opaque, the surface's opaque regions stay opaque
    /// but for the corner squares of `radii`. `None` for a surface of a single color (a
    /// single-pixel buffer, which has no texture to sample) or a plane that is not drawn.
    #[cfg_attr(
        test,
        allow(
            dead_code,
            reason = "no test makes a Wayland surface element; N3's scene makes this one"
        )
    )]
    pub(crate) fn of_surface(
        surface: &WaylandSurfaceRenderElement<R>,
        scale: Scale<f64>,
        id: Id,
        commit: CommitCounter,
        transform: Homography<OutputPhysical, OutputPhysical>,
        tint: [f32; 4],
        radii: Radii,
    ) -> Option<Self>
    where
        R: smithay::backend::renderer::ImportAll,
        R::TextureId: Clone + smithay::backend::renderer::Texture + 'static,
    {
        Self::of_surface_inner(surface, scale, id, commit, transform, tint, radii, false)
    }

    /// As [`PlaneElement::of_surface`], using `commit` verbatim without rehashing `radii`.
    pub(crate) fn of_surface_with_commit(
        surface: &WaylandSurfaceRenderElement<R>,
        scale: Scale<f64>,
        id: Id,
        commit: CommitCounter,
        transform: Homography<OutputPhysical, OutputPhysical>,
        tint: [f32; 4],
        radii: Radii,
    ) -> Option<Self>
    where
        R: smithay::backend::renderer::ImportAll,
        R::TextureId: Clone + smithay::backend::renderer::Texture + 'static,
    {
        Self::of_surface_inner(surface, scale, id, commit, transform, tint, radii, true)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "shared implementation for of_surface and of_surface_with_commit"
    )]
    fn of_surface_inner(
        surface: &WaylandSurfaceRenderElement<R>,
        scale: Scale<f64>,
        id: Id,
        commit: CommitCounter,
        transform: Homography<OutputPhysical, OutputPhysical>,
        tint: [f32; 4],
        radii: Radii,
        commit_final: bool,
    ) -> Option<Self>
    where
        R: smithay::backend::renderer::ImportAll,
        R::TextureId: Clone + smithay::backend::renderer::Texture + 'static,
    {
        let WaylandSurfaceTexture::Texture(texture) = surface.texture() else {
            return None;
        };
        let geometry = surface.geometry(scale);
        let place = rect_from_smithay(geometry).ok()?;
        let effect = PlaneEffect {
            area: RoundedArea {
                rect: place.to_f64(),
                radii,
            },
            transform,
            tint,
            color: TextureColor::BLEND_SPACE,
        };
        let mut element = if commit_final {
            Self {
                id,
                commit,
                texture: texture.clone(),
                src: surface.src(),
                src_transform: surface.transform(),
                old: None,
                reach: effect.reach()?,
                clip: None,
                effect,
                opaque: Vec::new(),
                surface_ids: Vec::new(),
                user: None,
            }
        } else {
            Self::new(
                id,
                commit,
                texture.clone(),
                surface.src(),
                surface.transform(),
                effect,
            )?
        };
        if transform.is_identity() && tint[3] >= 1.0 {
            let opaque = surface.opaque_regions(scale);
            if !opaque.is_empty() {
                let absolute = opaque
                    .iter()
                    .filter_map(|r| {
                        surely_opaque(
                            Rectangle::new(r.loc + geometry.loc, r.size),
                            geometry,
                            scale,
                        )
                    })
                    .collect::<Vec<_>>();
                if !absolute.is_empty() {
                    element.opaque = rounded_coverage(&absolute, geometry, radii)
                        .into_iter()
                        .map(|r| Rectangle::new(r.loc - element.reach.loc, r.size))
                        .collect();
                }
            }
        }
        Some(element)
    }

    /// As [`PlaneElement::of_surface`] for a surface on a cube's face (m4-plan E12): only
    /// the part of it within `clip` (the face, in the output's physical space before
    /// `transform`), its buffer sampled there alone, mapped by `transform` and tinted by
    /// `tint`; never opaque. `None` also if nothing of it is within the clip.
    pub(crate) fn of_surface_within(
        surface: &WaylandSurfaceRenderElement<R>,
        scale: Scale<f64>,
        id: Id,
        commit: CommitCounter,
        transform: Homography<OutputPhysical, OutputPhysical>,
        tint: [f32; 4],
        clip: Rect<f64, OutputPhysical>,
    ) -> Option<Self>
    where
        R: smithay::backend::renderer::ImportAll,
        R::TextureId: Clone + smithay::backend::renderer::Texture + 'static,
    {
        let WaylandSurfaceTexture::Texture(texture) = surface.texture() else {
            return None;
        };
        let geometry = surface.geometry(scale);
        let place = rect_from_smithay(geometry).ok()?.to_f64();
        let part = place.intersection(&clip)?;
        let src = if part == place {
            surface.src()
        } else {
            cropped_src(surface.src(), surface.transform(), geometry.to_f64(), part)
        };
        let effect = PlaneEffect {
            area: RoundedArea {
                rect: part,
                radii: Radii::SQUARE,
            },
            transform,
            tint,
            color: TextureColor::BLEND_SPACE,
        };
        Self::new(
            id,
            commit,
            texture.clone(),
            src,
            surface.transform(),
            effect,
        )
    }

    pub(super) fn clip_to(&mut self, place: ShapePlace) {
        self.clip = ProjectedClip::for_reach(place, self.reach);
        if self.clip.is_some() {
            self.commit = commit_of(&(self.commit, place));
            self.opaque.clear();
        }
    }

    /// The same plane drawn over `part` of its own units instead of its rectangle (square): its
    /// texture goes on there as it lies.
    pub(super) fn over(mut self, part: Rect<f64, OutputPhysical>) -> Self {
        let own = self.effect.area.rect;
        let own = Rectangle::new(
            (own.left(), own.top()).into(),
            (own.width(), own.height()).into(),
        );
        self.src = cropped_src(self.src, self.src_transform, own, part);
        self.effect.area.rect = part;
        self
    }

    /// How it draws.
    pub(crate) fn effect(&self) -> &PlaneEffect {
        &self.effect
    }
}

/// A texture, its sampled rectangle (in buffer coordinates) and the transform of its
/// contents: what a plane stretches over itself.
#[derive(Clone, Debug)]
pub(crate) struct Sampled<T> {
    pub(crate) texture: T,
    pub(crate) src: Rectangle<f64, Buffer>,
    pub(crate) transform: Transform,
}

/// The part of `src` (a buffer's sampled rectangle, its contents turned by `transform`) that
/// shows in `part` of `geometry` (where the whole of `src` shows), as Smithay's
/// `CropRenderElement` crops an element: the part relative to the geometry, turned into the
/// buffer's space and scaled there.
pub(crate) fn cropped_src(
    src: Rectangle<f64, Buffer>,
    transform: Transform,
    geometry: Rectangle<f64, Physical>,
    part: Rect<f64, OutputPhysical>,
) -> Rectangle<f64, Buffer> {
    let relative = Rectangle::<f64, Physical>::new(
        (part.left() - geometry.loc.x, part.top() - geometry.loc.y).into(),
        (part.width(), part.height()).into(),
    );
    let to_buffer = src.size / transform.invert().transform_size(geometry.size);
    let mut cropped =
        relative
            .to_logical(1.0)
            .to_buffer(to_buffer, transform, &geometry.size.to_logical(1.0));
    cropped.loc += src.loc;
    cropped
}

/// `regions` (absolute, on the output) less the corner squares of a rectangle `rect` with
/// `radii`: what stays opaque when the rectangle's corners are rounded off.
#[cfg(test)]
pub(crate) fn without_corners(
    regions: &[Rectangle<i32, Physical>],
    rect: Rect<f64, OutputPhysical>,
    radii: Radii,
) -> Vec<Rectangle<i32, Physical>> {
    if regions.is_empty() {
        return Vec::new();
    }
    let corners = corner_squares(rect, radii);
    if corners.1 == 0 {
        return regions.to_vec();
    }
    let mut parts = Vec::with_capacity(4);
    let mut next = Vec::with_capacity(4);
    let mut out = Vec::with_capacity(regions.len() + 2);
    for r in regions {
        let Ok(region) = rect_from_smithay(*r) else {
            continue;
        };
        subtract_corners(
            region,
            &corners.0[..corners.1],
            &mut parts,
            &mut next,
            &mut out,
        );
    }
    out
}

fn corner_squares(
    rect: Rect<f64, OutputPhysical>,
    radii: Radii,
) -> ([Rect<i32, OutputPhysical>; 4], usize) {
    let fitted = (rect.width().min(rect.height()) / 2.0).max(0.0);
    let mut corners = [Rect::from_edges(0, 0, 0, 0).expect("empty rect"); 4];
    let mut count = 0;
    for (i, &r) in radii.0.iter().enumerate() {
        let r = if r.is_nan() {
            0.0
        } else {
            r.clamp(0.0, fitted)
        };
        if r <= 0.0 {
            continue;
        }
        let (left, top) = match i {
            0 => (rect.left(), rect.top()),
            1 => (rect.right() - r, rect.top()),
            2 => (rect.right() - r, rect.bottom() - r),
            _ => (rect.left(), rect.bottom() - r),
        };
        if let Some(square) = Rect::from_edges(left, top, left + r, top + r)
            .ok()
            .and_then(|s| s.round_out().ok())
        {
            corners[count] = square;
            count += 1;
        }
    }
    (corners, count)
}

fn subtract_corners(
    region: Rect<i32, OutputPhysical>,
    corners: &[Rect<i32, OutputPhysical>],
    parts: &mut Vec<Rect<i32, OutputPhysical>>,
    next: &mut Vec<Rect<i32, OutputPhysical>>,
    out: &mut Vec<Rectangle<i32, Physical>>,
) {
    parts.clear();
    parts.push(region);
    for corner in corners {
        next.clear();
        for p in parts.iter() {
            next.extend(p.subtract(corner));
        }
        std::mem::swap(parts, next);
        if parts.is_empty() {
            return;
        }
    }
    out.extend(parts.iter().copied().map(rect_to_smithay));
}

/// The part of `opaque`, an opaque rectangle of a surface drawn at `geometry` (both in the
/// same physical space, as Smithay rounds them at `scale`; `opaque` as Smithay claims it, not
/// cut to `geometry`), that surely covers what the surface draws there: at a fractional scale
/// Smithay rounds each rectangle on its own, so a side inside the surface may claim one pixel
/// more than the client's region covers (H1-2), and may even land on the surface's edge
/// (W8-R3#4); such a side gives that pixel up. A side stays only where it is surely the
/// surface's own edge: a near side on the surface's near edge, a far side past the surface's
/// far edge, or on it when the near side is on the near edge too (a surface opaque all over
/// keeps covering all of itself). A region that reaches the far edge from inside often gives
/// up a pixel it covers (about three such rectangles in four at 1.25 to 1.75; a cost only: that
/// pixel is drawn under as well, HM-5 of chapter 151's CP3 review). The rule relies on
/// Smithay's region: it moves each rectangle into the surface (`RendererSurfaceState`), so
/// that in logical px 0 <= its start < its end <= the surface's extent; a rectangle starting
/// before the surface would keep its width there and claim more than the client declared
/// (HM-1, an upstream edge recorded for the user, judgment-log 151). `None` if nothing is
/// left; never past `geometry`.
pub(crate) fn surely_opaque(
    opaque: Rectangle<i32, Physical>,
    geometry: Rectangle<i32, Physical>,
    scale: Scale<f64>,
) -> Option<Rectangle<i32, Physical>> {
    let inward = |from: i32, to: i32, start: i32, end: i32, fractional: bool| {
        let (near, far) = if fractional {
            let near = from <= start;
            (near, to > end || (near && to == end))
        } else {
            (true, true)
        };
        let from = if near { from } else { from.saturating_add(1) };
        let to = if far { to } else { to.saturating_sub(1) };
        (from.max(start), to.min(end))
    };
    let (left, right) = inward(
        opaque.loc.x,
        opaque.loc.x.saturating_add(opaque.size.w),
        geometry.loc.x,
        geometry.loc.x.saturating_add(geometry.size.w),
        scale.x.fract() != 0.0,
    );
    let (top, bottom) = inward(
        opaque.loc.y,
        opaque.loc.y.saturating_add(opaque.size.h),
        geometry.loc.y,
        geometry.loc.y.saturating_add(geometry.size.h),
        scale.y.fract() != 0.0,
    );
    (left < right && top < bottom)
        .then(|| Rectangle::new((left, top).into(), (right - left, bottom - top).into()))
}

/// What the client tree still covers after clipping it to its rounded client box.
pub(crate) fn rounded_coverage(
    regions: &[Rectangle<i32, Physical>],
    client: Rectangle<i32, Physical>,
    radii: Radii,
) -> Vec<Rectangle<i32, Physical>> {
    if regions.is_empty() {
        return Vec::new();
    }
    let Ok(rect) = rect_from_smithay(client) else {
        return Vec::new();
    };
    let corners = corner_squares(rect.to_f64(), radii);
    let mut parts = Vec::with_capacity(4);
    let mut next = Vec::with_capacity(4);
    let mut out = Vec::with_capacity(regions.len() + 2);
    for region in regions {
        let Some(within) = rect_from_smithay(*region)
            .ok()
            .and_then(|r| r.intersection(&rect))
        else {
            continue;
        };
        if corners.1 == 0 {
            out.push(rect_to_smithay(within));
        } else {
            subtract_corners(
                within,
                &corners.0[..corners.1],
                &mut parts,
                &mut next,
                &mut out,
            );
        }
    }
    out
}

impl<R: Renderer> Element for PlaneElement<R> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.src
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.reach
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.opaque.iter().copied().collect()
    }

    fn alpha(&self) -> f32 {
        self.effect.tint[3]
    }
}

impl<R: EffectRenderer> RenderElement<R> for PlaneElement<R> {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let clipped = self.clip.as_ref().map(|clip| clip.damage(dst, damage));
        let damage = clipped.as_deref().unwrap_or(damage);
        let texture = PlaneTexture {
            texture: &self.texture,
            src: self.src,
            transform: self.src_transform,
        };
        if let Some(shade) = &self.user {
            let surface = UserSurface::Plane(self.effect);
            let mut ops = R::effects(frame);
            return match (shade.second, &self.old) {
                (UserBinding::Old, Some((old, _))) => {
                    let old = PlaneTexture {
                        texture: &old.texture,
                        src: old.src,
                        transform: old.transform,
                    };
                    let second = UserSecond::Texture(old);
                    ops.draw_user(texture, second, &surface, shade, dst, damage)
                }
                (UserBinding::Backdrop, _) => {
                    // What is drawn behind it so far: the element's whole geometry, which a
                    // new commit damages whole, is drawn below it first.
                    let backdrop = ops.capture_backdrop(dst, BackdropEffect::Copy)?;
                    let second = UserSecond::Backdrop(&backdrop);
                    ops.draw_user(texture, second, &surface, shade, dst, damage)
                }
                _ => ops.draw_user(texture, UserSecond::Clear, &surface, shade, dst, damage),
            };
        }
        match &self.old {
            None => R::effects(frame).draw_plane(texture, &self.effect, dst, damage),
            Some((old, t)) => {
                let old = PlaneTexture {
                    texture: &old.texture,
                    src: old.src,
                    transform: old.transform,
                };
                R::effects(frame).draw_crossfade(old, texture, *t, &self.effect, dst, damage)
            }
        }
    }
}

/// A texture drawn on a bent surface ([`MeshEffect`]: a wobbly window's patch, a minimizing
/// window's squeeze): blended, never opaque, its geometry the reach of the surface's grid.
///
/// Its commit must advance whenever what it draws changes other than by its geometry and
/// alpha: the texture's contents (a layer's revision), the surface or the tint.
pub(crate) struct MeshElement<R: Renderer> {
    id: Id,
    commit: CommitCounter,
    texture: Sampled<R::TextureId>,
    effect: MeshEffect,
    reach: Rectangle<i32, Physical>,
    /// The user's shader it draws with, if any.
    user: Option<UserShade>,
}

impl<R: Renderer> MeshElement<R> {
    /// `texture` drawn as `effect` says; `None` if the surface has no bounds.
    pub(crate) fn new(
        id: Id,
        commit: CommitCounter,
        texture: Sampled<R::TextureId>,
        effect: MeshEffect,
    ) -> Option<Self> {
        Some(Self {
            id,
            commit,
            texture,
            reach: effect.reach()?,
            effect,
            user: None,
        })
    }

    /// The same surface drawn by the user's shader `shade` (m7-plan 4.7), as
    /// [`PlaneElement::with_user`] (binding 1 reads nothing: a bent layer has no backdrop).
    pub(crate) fn with_user(mut self, shade: UserShade) -> Self {
        self.commit = shade_commit(self.commit, &shade);
        self.user = Some(shade);
        self
    }

    /// How it draws.
    pub(crate) fn effect(&self) -> &MeshEffect {
        &self.effect
    }
}

impl<R: Renderer> Element for MeshElement<R> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.texture.src
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.reach
    }

    fn alpha(&self) -> f32 {
        self.effect.tint[3]
    }
}

impl<R: EffectRenderer> RenderElement<R> for MeshElement<R> {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let texture = PlaneTexture {
            texture: &self.texture.texture,
            src: self.texture.src,
            transform: self.texture.transform,
        };
        match &self.user {
            Some(shade) => {
                let surface = UserSurface::Mesh(self.effect);
                R::effects(frame).draw_user(
                    texture,
                    UserSecond::Clear,
                    &surface,
                    shade,
                    dst,
                    damage,
                )
            }
            None => R::effects(frame).draw_mesh(texture, &self.effect, dst, damage),
        }
    }
}

/// `commit` advanced by `shade` (its time and values change what the element draws).
fn shade_commit(commit: CommitCounter, shade: &UserShade) -> CommitCounter {
    commit_of(&(commit, shade))
}

/// A shape drawn by its signed distance ([`SdfShape`]): blended, never opaque.
///
/// Its commit must advance whenever the shape changes other than by its geometry (its
/// color, radii, width or blur): `elements::commit::commit_of` of the shape and its place.
#[derive(Debug, Clone)]
pub(crate) struct ShapeElement {
    id: Id,
    commit: CommitCounter,
    shape: SdfShape,
    place: ShapePlace,
    reach: Rectangle<i32, Physical>,
    clip: Option<Box<ProjectedClip>>,
    /// The parts of it that are drawn; `None`: all of it.
    pieces: Option<Rc<[Piece]>>,
}

impl ShapeElement {
    /// An element that draws `shape`; `None` if it draws nothing ([`SdfShape::reach`]).
    pub(crate) fn new(id: Id, commit: CommitCounter, shape: SdfShape) -> Option<Self> {
        Self::projected(id, commit, shape, ShapePlace::identity())
    }

    /// An element that draws `shape` at `place` (turned with a window wrot turns: m4-plan
    /// E16; on a cube's face: E12); `None` if it draws nothing ([`SdfShape::reach_on`]). Its
    /// commit must advance with the place too.
    pub(crate) fn projected(
        id: Id,
        commit: CommitCounter,
        shape: SdfShape,
        place: ShapePlace,
    ) -> Option<Self> {
        Some(Self {
            id,
            commit,
            reach: shape.reach_on(&place)?,
            clip: None,
            pieces: None,
            shape,
            place,
        })
    }

    /// The same shape drawn in `pieces` alone, each through its own map (the shape's place, or
    /// one after it); `None` if they draw nothing of it. Its commit advances with them.
    pub(super) fn in_pieces(self, pieces: Rc<[Piece]>) -> Option<Self> {
        let reach = self.reach.intersection(fold::reach(&pieces)?)?;
        (!reach.is_empty()).then(|| Self {
            commit: commit_of(&(self.commit, &pieces[..])),
            reach,
            pieces: Some(pieces),
            ..self
        })
    }

    pub(super) fn clip_to(&mut self, place: ShapePlace) {
        self.clip = ProjectedClip::for_reach(place, self.reach);
        if self.clip.is_some() {
            self.commit = commit_of(&(self.commit, place));
        }
    }

    /// The same fill drawn over `part` of its own units instead of its rectangle (square) and
    /// its clip; any other shape as it is.
    pub(super) fn over(mut self, part: Rect<f64, OutputPhysical>) -> Self {
        if let SdfShape::Fill { area, .. } = &mut self.shape {
            area.rect = part;
            self.place.clip = None;
            self.pieces = None;
        }
        self
    }

    /// Whether it draws a shadow.
    pub(super) fn is_shadow(&self) -> bool {
        matches!(self.shape, SdfShape::Shadow { .. })
    }

    /// The shape it draws.
    pub(crate) fn shape(&self) -> &SdfShape {
        &self.shape
    }

    /// Where its shape is drawn.
    pub(crate) fn place(&self) -> ShapePlace {
        self.place
    }
}

impl Element for ShapeElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((f64::from(self.reach.size.w), f64::from(self.reach.size.h)).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.reach
    }
}

impl<R: EffectRenderer> RenderElement<R> for ShapeElement {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let clipped = self.clip.as_ref().map(|clip| clip.damage(dst, damage));
        let mut ops = R::effects(frame);
        if let Some(pieces) = &self.pieces {
            ops.begin_pieces(pieces);
        }
        let drawn = ops.draw_sdf(
            &self.shape,
            &self.place,
            dst,
            clipped.as_deref().unwrap_or(damage),
        );
        if self.pieces.is_some() {
            ops.end_pieces();
        }
        drawn
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
