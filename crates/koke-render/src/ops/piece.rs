// SPDX-License-Identifier: GPL-3.0-or-later
//! A draw in pieces ([`DrawOp::Pieces`](super::DrawOp::Pieces)): what a surface of several flat
//! parts shows of a plane, a shape or a fill, each part through a map of its own.

use koke_geom::{Framebuffer, Homography, Point, Rect};

/// A convex quadrilateral of an operation's own units, and where it lies on the scene.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Piece {
    /// Its corners in the operation's units (a plane's, a shape's), in a triangle strip's order.
    pub part: [Point<f64, Framebuffer>; 4],
    /// The map of those units onto the scene, in place of the operation's own.
    pub map: Homography<Framebuffer, Framebuffer>,
}

impl Piece {
    /// Its corners on the scene, in the order of `part`; `None` if one is not in front of the
    /// near plane.
    pub(crate) fn corners(&self) -> Option<[Point<f64, Framebuffer>; 4]> {
        let [a, b, c, d] = self.part.map(|p| self.map.map(p).ok());
        Some([a?, b?, c?, d?])
    }

    /// The pixels whose centers it may hold.
    pub(crate) fn bounds(&self) -> Option<Rect<i32, Framebuffer>> {
        let corners = self.corners()?;
        let side = |of: fn(&Point<f64, Framebuffer>) -> f64, pick: fn(f64, f64) -> f64| {
            corners.iter().map(of).reduce(pick).unwrap_or(f64::NAN)
        };
        let (left, right) = (side(|p| p.x(), f64::min), side(|p| p.x(), f64::max));
        let (top, bottom) = (side(|p| p.y(), f64::min), side(|p| p.y(), f64::max));
        let bounds = Rect::from_edges(left, top, right, bottom).ok()?;
        bounds.round_out().ok()
    }
}
