// SPDX-License-Identifier: GPL-3.0-or-later
//! How a frame draws the glasses of a window ([`GlassDrawn`]), and what those drawn through masks
//! may cover ([`MaskReach`]): what a glass blurs, what of the output's blur area it takes and
//! what it damages are all of this one range.

use std::rc::Rc;

use koke_geom::{Homography, OutputPhysical, Rect, Size};
use smithay::utils::{Physical, Rectangle};

use crate::elements::effect::{MeshEffect, MeshPart};
use crate::geom_bridge::rect_from_smithay;

/// How fx draws a window this frame whose glasses are mapped with it (`SceneWindow::glass_map`;
/// judgment-log 136): where its frame is drawn from where it rests, in the output's physical px
/// (the map its tints are drawn under: scaled, moved, turned or tilted), and its alpha (its
/// glasses' too: none at 0).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct GlassMap {
    pub(crate) map: Homography<OutputPhysical, OutputPhysical>,
    /// In `[0, 1]`.
    pub(crate) alpha: f32,
}

/// How the glasses of a window, or of a closed window's ghost, are drawn in a frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GlassDrawn {
    /// Where they lie.
    Lying,
    /// Mapped with their window.
    Mapped(GlassMap),
    /// Each through a mask, on the surface that draws the window's picture (a mesh, a plane of a
    /// user's shader), at that surface's alpha.
    Masked(MaskReach),
}

/// Where a surface draws the picture the masks of a window's glasses lie in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MaskReach {
    /// Bent on a mesh: each part of the picture on its part of the mesh.
    Bent(Rc<BentPicture>),
    /// Anywhere in these px of the output: a user's shader draws the picture.
    Anywhere(Rectangle<i32, Physical>),
}

/// A picture of a window drawn on the mesh that bends it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BentPicture {
    /// The mesh of the picture's window (its part of the picture is not looked at).
    pub(crate) mesh: MeshEffect,
    /// The window's frame that is the mesh's unit square, where the picture lies.
    pub(crate) frame: Rect<f64, OutputPhysical>,
    /// The most that the picture covers, where it lies.
    pub(crate) size: Size<f64, OutputPhysical>,
}

impl GlassDrawn {
    /// Its map, if the glasses are mapped with their window.
    pub(crate) fn mapped(&self) -> Option<&GlassMap> {
        match self {
            Self::Mapped(mapped) => Some(mapped),
            Self::Lying | Self::Masked(_) => None,
        }
    }
}

impl MaskReach {
    /// The px of the output that what lies in `part` of the picture may cover; `None` if it
    /// covers none.
    pub(crate) fn of(&self, part: Rectangle<i32, Physical>) -> Option<Rectangle<i32, Physical>> {
        let BentPicture { mesh, frame, size } = match self {
            Self::Anywhere(reach) => return Some(*reach),
            Self::Bent(picture) => &**picture,
        };
        // The picture is drawn on a grid of flat cells, whose corners lie on the mesh: the part
        // is within the cells it touches.
        let cells = f64::from(koke_render::ops::MESH_CELLS);
        let (across, down) = (size.w() / cells, size.h() / cells);
        let part = rect_from_smithay(part).ok()?.to_f64();
        let touched = Rect::from_edges(
            part.left() - across,
            part.top() - down,
            part.right() + across,
            part.bottom() + down,
        );
        let part = MeshPart::of(touched.ok()?, *frame)?;
        MeshEffect { part, ..*mesh }.reach()
    }
}

#[cfg(test)]
mod tests;
