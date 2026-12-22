// SPDX-License-Identifier: GPL-3.0-or-later
//! Map a screencopy region in output-local logical coordinates to its readback rectangle.

use koke_geom::{Framebuffer, OutputFrame, OutputLogical, Rect};

pub(super) fn crop(
    frame: OutputFrame,
    region: Option<(i32, i32, i32, i32)>,
) -> Option<Rect<i32, Framebuffer>> {
    let Some((x, y, width, height)) = region else {
        return Some(Rect::from_size(frame.mode_size())).filter(|r| !r.is_empty());
    };
    let logical = frame.logical_size_rounded();
    let clipped = Rect::<i32, OutputLogical>::from_edges(
        x,
        y,
        x.saturating_add(width),
        y.saturating_add(height),
    )
    .ok()?
    .intersection(&Rect::from_size(logical))?;
    let physical = frame.physical_size();
    // The rounded logical extent can scale back to one pixel short of the mode, or past it.
    let edge = |value, extent, pixels| {
        if value == extent {
            Some(pixels)
        } else {
            frame.scale().logical_edge_to_physical(value).ok()
        }
    };
    let rect = Rect::from_edges(
        edge(clipped.left(), logical.w(), physical.w())?,
        edge(clipped.top(), logical.h(), physical.h())?,
        edge(clipped.right(), logical.w(), physical.w())?,
        edge(clipped.bottom(), logical.h(), physical.h())?,
    )
    .ok()?;
    frame
        .transform()
        .inverse_transform_rect_in(rect, physical)
        .ok()
        .filter(|r| !r.is_empty())
}
