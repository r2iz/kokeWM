// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a mesh draws what rests around a window's frame ([`VisualState::on_the_mesh`]): the
//! range of the surface the renderer draws, so that an output draws the window, or its ghost,
//! wherever a part of it comes to lie on that output, inside the line between the frame and
//! what it is squeezed into or not.

use koke_geom::{Affine2, Framebuffer, GlobalLogical, Point, Rect};
use koke_render::ops::{MeshPart, MeshSurface, SqueezeLead};

use super::look::VisualState;

/// The box that `placement` takes over `corners`: what a window's frame is squeezed into before it
/// is placed (a rectangle's box, under a turn).
pub(crate) fn before_placement<S>(
    placement: &Affine2<S>,
    corners: [Point<f64, S>; 4],
) -> Option<Rect<f64, S>> {
    let unplaced = placement.inverse().unwrap_or(Affine2::identity());
    let (mut left, mut top) = (f64::MAX, f64::MAX);
    let (mut right, mut bottom) = (f64::MIN, f64::MIN);
    for p in corners.map(|p| unplaced.map(p)) {
        (left, top) = (left.min(p.x()), top.min(p.y()));
        (right, bottom) = (right.max(p.x()), bottom.max(p.y()));
    }
    Rect::from_edges(left, top, right, bottom).ok()
}

impl VisualState {
    /// What the frame squeezes into, before its placement; `None` unless it squeezes.
    fn squeezed_into(&self) -> Option<Rect<f64, GlobalLogical>> {
        let into = self.squeeze?.into;
        let corners = [
            Point::new(into.left(), into.top()),
            Point::new(into.right(), into.top()),
            Point::new(into.left(), into.bottom()),
            Point::new(into.right(), into.bottom()),
        ];
        before_placement(&self.placement(), corners)
    }

    /// The edge of the frame that leads as it squeezes: the bottom one, unless what it squeezes
    /// into lies above its middle. `None` unless it squeezes.
    ///
    /// Everything that draws this frame, or asks where it lies, takes the edge told here: a
    /// target that lies beside the middle is on the other side of it once either is rounded to
    /// a grid of pixels.
    pub(crate) fn squeeze_leads(&self) -> Option<SqueezeLead> {
        let (from, to) = (self.rest, self.squeezed_into()?);
        Some(if to.top() + to.bottom() >= from.top() + from.bottom() {
            SqueezeLead::Bottom
        } else {
            SqueezeLead::Top
        })
    }

    /// The bounds of where the mesh that bends the frame draws `part`, which rests with it;
    /// `None` if none does, or if it draws nothing.
    pub(crate) fn on_the_mesh(
        &self,
        part: Rect<f64, GlobalLogical>,
    ) -> Option<Rect<f64, GlobalLogical>> {
        if self.squeeze.is_none() && self.mesh.is_none() {
            return None;
        }
        let placement = self.placement();
        let point = |p: Point<f64, GlobalLogical>| Point::<f64, Framebuffer>::new(p.x(), p.y());
        let rect = |r: Rect<f64, GlobalLogical>| {
            Rect::<f64, Framebuffer>::from_edges(r.left(), r.top(), r.right(), r.bottom()).ok()
        };
        let surface = match (self.squeeze, &self.mesh) {
            (Some(squeeze), _) => {
                let into = rect(self.squeezed_into()?)?;
                MeshSurface::squeeze(rect(self.rest)?, into, squeeze.t, self.squeeze_leads()?)
            }
            (None, Some(mesh)) => MeshSurface::Bezier(mesh.points().map(point)),
            (None, None) => return None,
        };
        let rest = self.rest;
        let across = |x: f64| (x - rest.left()) / rest.width();
        let down = |y: f64| (y - rest.top()) / rest.height();
        let part = MeshPart {
            u: [across(part.left()), across(part.right())],
            v: [down(part.top()), down(part.bottom())],
        };
        let drawn = surface
            .part(part)
            .mapped(&Affine2::from_rows(placement.rows()))
            .bounds()?;
        Rect::from_edges(drawn.left(), drawn.top(), drawn.right(), drawn.bottom()).ok()
    }
}

#[cfg(test)]
mod tests;
