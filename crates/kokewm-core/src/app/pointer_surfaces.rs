// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs the surfaces that follow the pointer are on, and the scale they are drawn at
//! (m2-plan B3): a client's cursor surface and a drag's icon.
//!
//! Each is on the outputs that show a pixel of its surface tree where it is on the desktop
//! (while it has no size, the output its corner is on: [`TreePlace`]): its surfaces enter those
//! outputs and leave the others. It is told the largest scale of those outputs (with that
//! output's transform), so that it is sharp on each; on no output, it keeps what it was
//! told. This follows the pointer's moves, the commits of those surfaces, a new cursor
//! surface or drag, and the changes of the outputs. A cursor surface the client no longer
//! shows, and the icon of a drag that ended, leave every output.

use koke_geom::{GlobalLogical, OutputFrame, OutputPhysical, Point, Rect};
use smithay::desktop::utils::{bbox_from_surface_tree, with_surfaces_surface_tree};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};

use super::{State, preferred_scale};
use crate::input::OutputId;

impl State {
    /// Puts the cursor surface and the drag's icon on the outputs they touch now, and tells
    /// them the scale to draw at.
    pub(super) fn show_pointer_surfaces(&self) {
        if let Some((surface, _)) = self.cursor_surface() {
            self.show_pointer_surface(&surface, self.cursor_surface_place(&surface));
        }
        if let Some(icon) = self.drag_icon() {
            self.show_pointer_surface(&icon.surface, TreePlace::at(icon.loc));
        }
    }

    /// Makes every surface of the tree of `root`, which no longer follows the pointer,
    /// leave every output.
    pub(super) fn hide_pointer_surface(&self, root: &WlSurface) {
        for (_, entry) in self.outputs.iter() {
            with_surfaces_surface_tree(root, |surface, _| entry.output.leave(surface));
        }
    }

    /// Whether output `id` is one the pointer's picture shows on: those of the desk the pointer
    /// is on, for a client's cursor or icon may be as wide as the way to another.
    pub(super) fn shows_pointer(&self, id: OutputId) -> bool {
        self.outputs.desk_of(id) == self.outputs.desk_at(self.pointer_location())
    }

    /// Puts the tree of `root`, which is at `place`, on the outputs that show it
    /// ([`Self::shows_pointer`]), and tells it the largest of their scales.
    fn show_pointer_surface(&self, root: &WlSurface, place: TreePlace) {
        let mut largest: Option<OutputFrame> = None;
        for (id, entry) in self.outputs.iter() {
            let on = self.shows_pointer(id) && place.is_on(root, &entry.frame);
            with_surfaces_surface_tree(root, |surface, _| {
                if on {
                    entry.output.enter(surface);
                } else {
                    entry.output.leave(surface);
                }
            });
            if on && largest.is_none_or(|frame| entry.frame.scale() > frame.scale()) {
                largest = Some(entry.frame);
            }
        }
        if let Some(frame) = largest {
            preferred_scale::tell_tree(root, &frame);
        }
    }
}

/// Where a surface tree is: the point `hotspot` of its root is at `tip` on the desktop. An
/// output draws that point at the pixel `tip` snaps to, and the rest from there, so whether it
/// shows any of the tree is told in its pixels: the tree's bounds on the desktop round otherwise.
#[derive(Copy, Clone, Debug)]
pub(super) struct TreePlace {
    tip: Point<f64, GlobalLogical>,
    hotspot: (i32, i32),
}

impl TreePlace {
    /// The root's top-left corner is at `corner`.
    pub(super) fn at(corner: Point<f64, GlobalLogical>) -> Self {
        Self::held(corner, (0, 0))
    }

    /// The point `hotspot` of the root, in its logical coordinates, is at `tip`.
    pub(super) fn held(tip: Point<f64, GlobalLogical>, hotspot: (i32, i32)) -> Self {
        Self { tip, hotspot }
    }

    /// The pixel of `output` the root's top-left corner is drawn at. None past `i32`.
    pub(super) fn corner_on(&self, output: &OutputFrame) -> Option<Point<i32, OutputPhysical>> {
        let tip = output.snap(self.tip).ok()?;
        let scaled = |v| output.scale().logical_edge_to_physical(v).ok();
        let (x, y) = (scaled(self.hotspot.0)?, scaled(self.hotspot.1)?);
        Some(Point::new(tip.x().checked_sub(x)?, tip.y().checked_sub(y)?))
    }

    /// Whether `output` shows a pixel of the tree of `root`, or has the corner of one without a
    /// size.
    pub(super) fn is_on(&self, root: &WlSurface, output: &OutputFrame) -> bool {
        let tree = bbox_from_surface_tree(root, (0, 0));
        if tree.is_empty() {
            let at = |tip: f64, hotspot: i32, loc: i32| tip - f64::from(hotspot) + f64::from(loc);
            let corner = Point::new(
                at(self.tip.x(), self.hotspot.0, tree.loc.x),
                at(self.tip.y(), self.hotspot.1, tree.loc.y),
            );
            return output.logical_rect().to_f64().contains_point(corner);
        }
        self.drawn_on(tree, output)
            .is_some_and(|drawn| drawn.intersects(&Rect::from_size(output.physical_size())))
    }

    /// The pixels of `output` a tree with the bounds `tree` is drawn at. None past `i32`.
    fn drawn_on(
        &self,
        tree: Rectangle<i32, Logical>,
        output: &OutputFrame,
    ) -> Option<Rect<i32, OutputPhysical>> {
        let corner = self.corner_on(output)?;
        let edge = |from: i32, to: i32| {
            from.checked_add(output.scale().logical_edge_to_physical(to).ok()?)
        };
        let right = tree.loc.x.checked_add(tree.size.w)?;
        let bottom = tree.loc.y.checked_add(tree.size.h)?;
        Rect::from_edges(
            edge(corner.x(), tree.loc.x)?,
            edge(corner.y(), tree.loc.y)?,
            edge(corner.x(), right)?,
            edge(corner.y(), bottom)?,
        )
        .ok()
    }
}
