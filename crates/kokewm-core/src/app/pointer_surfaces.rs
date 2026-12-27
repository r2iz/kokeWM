// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs the surfaces that follow the pointer are on, and the scale they are drawn at
//! (m2-plan B3): a client's cursor surface and a drag's icon.
//!
//! Each is on the outputs that the bounds of its surface tree overlap where it is on the
//! desktop (while it has no size, the output its corner is on): its surfaces enter those
//! outputs and leave the others. It is told the largest scale of those outputs (with that
//! output's transform), so that it is sharp on each; on no output, it keeps what it was
//! told. This follows the pointer's moves, the commits of those surfaces, a new cursor
//! surface or drag, and the changes of the outputs. A cursor surface the client no longer
//! shows, and the icon of a drag that ended, leave every output.

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Size};
use smithay::desktop::utils::{bbox_from_surface_tree, with_surfaces_surface_tree};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::{State, preferred_scale};
use crate::input::OutputId;

impl State {
    /// Puts the cursor surface and the drag's icon on the outputs they touch now, and tells
    /// them the scale to draw at.
    pub(super) fn show_pointer_surfaces(&self) {
        if let Some((surface, _)) = self.cursor_surface()
            && let Some(bounds) = self.cursor_surface_bounds(&surface)
        {
            self.show_pointer_surface(&surface, bounds);
        }
        if let Some(icon) = self.drag_icon()
            && let Some(bounds) = tree_bounds(&icon.surface, icon.loc)
        {
            self.show_pointer_surface(&icon.surface, bounds);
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

    /// Puts the tree of `root`, whose bounds on the desktop are `bounds`, on the outputs it
    /// shows on ([`Self::shows_pointer`]), and tells it the largest of their scales.
    fn show_pointer_surface(&self, root: &WlSurface, bounds: Rect<f64, GlobalLogical>) {
        let mut largest: Option<OutputFrame> = None;
        for (id, entry) in self.outputs.iter() {
            let on = self.shows_pointer(id) && touches(bounds, entry.frame.logical_rect().to_f64());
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

/// Where the surface tree of `root` is on the desktop with `root`'s (0, 0) at `at`: the
/// bounds of its mapped surfaces. None where that cannot be a rectangle (not finite).
pub(super) fn tree_bounds(
    root: &WlSurface,
    at: Point<f64, GlobalLogical>,
) -> Option<Rect<f64, GlobalLogical>> {
    let bbox = bbox_from_surface_tree(root, (0, 0));
    let corner = Point::new(
        at.x() + f64::from(bbox.loc.x),
        at.y() + f64::from(bbox.loc.y),
    );
    let size = Size::new(f64::from(bbox.size.w.max(0)), f64::from(bbox.size.h.max(0))).ok()?;
    Rect::new(corner, size).ok()
}

/// Whether a surface whose bounds are `bounds` is on the output whose logical rectangle is
/// `output`: they overlap, or, for bounds without area, the output has their corner.
pub(super) fn touches(bounds: Rect<f64, GlobalLogical>, output: Rect<f64, GlobalLogical>) -> bool {
    if bounds.is_empty() {
        output.contains_point(bounds.origin())
    } else {
        bounds.intersects(&output)
    }
}
