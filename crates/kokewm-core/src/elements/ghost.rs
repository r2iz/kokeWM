// SPDX-License-Identifier: GPL-3.0-or-later
//! A closed window's ghost on an output (M4 N4): the renderer's snapshot of the window's last
//! contents, stretched over where fx draws it, at its alpha. The snapshot is decoded (its
//! surfaces' last colors, m5b-plan 4.2's table of roots): it is adapted to the output as its
//! window was (from its decodes' headroom; CP-M5b-0's D-3).
//!
//! The ghost of a window kokeWM decorates holds its decoration in its image, the glasses' tints
//! among it, and the glasses where they lay ([`GhostGlass`]): each output's frame makes them
//! as the ghost is drawn, behind it (judgment-log 139): under its map and at its alpha, as a
//! window's glasses while fx draws it mapped (judgment-log 136), or through their masks
//! ([`GhostMask`]).

use koke_color::OutputAdapt;
use koke_geom::Scale120;
use koke_render::ops::TextureColor;
use smithay::backend::renderer::Frame;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Rectangle, Scale, Transform};

use super::color::ColorRenderer;
use super::effect::SnapshotKey;
use super::ui::UiPiece;
use super::ui::aero::{AeroFrame, GlassDrawn, GlassElement, GlassLie, LyingImage};
use crate::wm::WindowId;

/// A glass of a closed window's decoration as its ghost's image holds it (judgment-log 139):
/// where it lay, moved into the image's physical px ([`GlassLie`]), its element's id while the
/// ghost lasts (named in each output's effect namespace where it is drawn), and the scale the
/// image was taken at. Its blur is kept under the ghost's own piece ([`GhostGlass::glass`]).
#[derive(Clone, Debug)]
pub(crate) struct GhostGlass {
    lie: GlassLie,
    id: Id,
    scale: Scale120,
}

impl GhostGlass {
    /// The glass that lay at `lie` on an output of `scale` (a decoration's, or its client's), moved
    /// by `by` whole physical px from the output into the ghost's image; `None` if it does not
    /// fit the coordinates.
    pub(crate) fn of(lie: &GlassLie, by: (i32, i32), scale: Scale120) -> Option<Self> {
        Some(Self {
            lie: lie.moved(by)?,
            id: Id::new(),
            scale,
        })
    }

    /// The window whose decoration, or client, it was of.
    pub(crate) fn window(&self) -> Option<WindowId> {
        self.lie.window()
    }

    /// Whether it is the glass of the element `id`, before an output names it.
    pub(crate) fn is(&self, id: &Id) -> bool {
        self.id == *id
    }

    /// Its glass in `frame`, an output's of `scale`, where the ghost whose image is `ghost` is
    /// drawn as `drawn` says (from the image's px to the output's), its blur's radius at the
    /// output's scale, one whole piece kept as the ghost's own ([`GlassLie::for_ghost`],
    /// [`GlassLie::glass`]); none where that makes none.
    pub(crate) fn glass(
        &self,
        ghost: SnapshotKey,
        drawn: &GlassDrawn,
        scale: Scale120,
        frame: &AeroFrame,
    ) -> Option<GlassElement> {
        self.lie
            .rescaled(self.scale, scale)
            .for_ghost(ghost)
            .glass(drawn, &[None], frame, || self.id.clone())
    }

    /// Its shape in the image, but the client it leaves out, in the colors `image` (the ghost's
    /// own, where it lies) shows there over opaque black: what its mask holds ([`GhostMask`]),
    /// front to back.
    pub(crate) fn coverage_showing<T: Clone>(&self, image: &LyingImage<T>) -> Vec<UiPiece<T>> {
        self.lie.coverage_showing(image)
    }

    /// Where it lies in the image (tests only).
    #[cfg(test)]
    pub(crate) fn lie(&self) -> &GlassLie {
        &self.lie
    }

    /// Its element's id, before an output names it (tests only).
    #[cfg(test)]
    pub(crate) fn id(&self) -> &Id {
        &self.id
    }

    /// The scale its image was taken at (tests only).
    #[cfg(test)]
    pub(crate) fn scale(&self) -> Scale120 {
        self.scale
    }
}

/// The mask of one of a ghost's glasses, for a ghost bent on a mesh or drawn by a user's shader:
/// an image of the ghost's image's size that shows it in the glass's shape, clear elsewhere (`I`:
/// the renderer's snapshot, or what a scene names it by), and its element's id while the ghost
/// lasts. The first frame that draws the glass so settles it.
#[derive(Clone, Debug)]
pub(crate) struct GhostMask<I> {
    /// The id of the glass it is of ([`GhostGlass::glass`]'s element's).
    pub(crate) glass: Id,
    /// `None`: none was to be had, and the glass goes without its blur wherever it needs one.
    pub(crate) image: Option<I>,
    pub(crate) id: Id,
}

impl<I> GhostMask<I> {
    /// Whether it is the mask of `glass`.
    pub(crate) fn is_of(&self, glass: &GhostGlass) -> bool {
        self.glass == glass.id
    }

    /// The mask of `glass` in `image`, if one was to be had.
    pub(crate) fn of(glass: &GhostGlass, image: Option<I>) -> Self {
        Self {
            glass: glass.id.clone(),
            image,
            id: Id::new(),
        }
    }

    /// The same mask, its image named by what `name` gives.
    pub(crate) fn named<J>(&self, name: impl FnOnce(&I) -> J) -> GhostMask<J> {
        GhostMask {
            glass: self.glass.clone(),
            image: self.image.as_ref().map(name),
            id: self.id.clone(),
        }
    }
}

/// A snapshot's contents (`src` of `texture`) drawn over `geometry` at `alpha`. Its pixels
/// are premultiplied and it has no opaque region. Its id stays the same across frames for
/// one ghost on one output, so that a frame redraws only where it changed.
#[derive(Debug)]
pub(crate) struct GhostElement<T> {
    id: Id,
    texture: T,
    src: Rectangle<f64, Buffer>,
    geometry: Rectangle<i32, Physical>,
    alpha: f32,
    adapt: Option<OutputAdapt>,
}

impl<T> GhostElement<T> {
    /// `src` of `texture` over `geometry`, at `alpha` (in (0, 1]).
    pub(crate) fn new(
        id: Id,
        texture: T,
        src: Rectangle<f64, Buffer>,
        geometry: Rectangle<i32, Physical>,
        alpha: f32,
    ) -> Self {
        Self {
            id,
            texture,
            src,
            geometry,
            alpha,
            adapt: None,
        }
    }

    /// The same ghost, its snapshot adapted to the output by `adapt` (`None`: as it is).
    pub(crate) fn adapted(self, adapt: Option<OutputAdapt>) -> Self {
        Self { adapt, ..self }
    }
}

impl<T> Element for GhostElement<T> {
    fn id(&self) -> &Id {
        &self.id
    }

    /// The snapshot never changes: its geometry and alpha, which the damage tracker
    /// compares itself, are all that move.
    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        self.src
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn alpha(&self) -> f32 {
        self.alpha
    }
}

impl<R, T> RenderElement<R> for GhostElement<T>
where
    R: ColorRenderer<TextureId = T>,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        match self.adapt {
            None => frame.render_texture_from_to(
                &self.texture,
                src,
                dst,
                damage,
                &[],
                Transform::Normal,
                self.alpha,
            ),
            Some(adapt) => R::draw_surface_color(
                frame,
                &self.texture,
                src,
                dst,
                damage,
                &[],
                Transform::Normal,
                self.alpha,
                TextureColor::adapted(adapt),
            ),
        }
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
