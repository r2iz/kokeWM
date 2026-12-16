// SPDX-License-Identifier: GPL-3.0-or-later
use crate::coord::GeomError;
use crate::point::Point;
use crate::rect::Rect;
use crate::scale::Scale120;
use crate::size::Size;
use crate::space::{Framebuffer, GlobalLogical, OutputLogical, OutputPhysical};
use crate::transform::Transform;

/// Where an output sits in the global logical space, and how its pixels relate to it.
///
/// Construction guarantees that the rounded logical rectangle of the output is
/// representable, so the size queries cannot overflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutputFrame {
    origin: Point<i32, GlobalLogical>,
    mode_size: Size<i32, Framebuffer>,
    scale: Scale120,
    transform: Transform,
    logical_rect: Rect<i32, GlobalLogical>,
}

/// The output's physical size is not a whole number of logical pixels at its scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error(
    "physical size {}x{} is not a whole number of logical pixels at scale {}/120",
    .physical.w(), .physical.h(), .scale.wire()
)]
pub struct NonIntegralLogicalSize {
    /// The output's physical size (after its transform).
    pub physical: Size<i32, OutputPhysical>,
    /// The output's scale.
    pub scale: Scale120,
}

impl OutputFrame {
    /// Creates an output frame. Fails with [`GeomError::Overflow`] if the rounded
    /// logical size, or the logical rectangle placed at `origin`, does not fit in `i32`.
    pub fn new(
        origin: Point<i32, GlobalLogical>,
        mode_size: Size<i32, Framebuffer>,
        scale: Scale120,
        transform: Transform,
    ) -> Result<Self, GeomError> {
        let physical: Size<i32, OutputPhysical> = transform.transform_size(mode_size);
        let to_logical = |v| {
            scale
                .physical_edge_to_logical(v)
                .map_err(|_| GeomError::Overflow)
        };
        let logical_size = Size::new(to_logical(physical.w())?, to_logical(physical.h())?)?;
        Ok(Self {
            origin,
            mode_size,
            scale,
            transform,
            logical_rect: Rect::new(origin, logical_size)?,
        })
    }

    /// The output's top-left corner in global logical coordinates.
    pub fn origin(&self) -> Point<i32, GlobalLogical> {
        self.origin
    }

    /// The mode size, in framebuffer orientation.
    pub fn mode_size(&self) -> Size<i32, Framebuffer> {
        self.mode_size
    }

    /// The output scale.
    pub fn scale(&self) -> Scale120 {
        self.scale
    }

    /// The output transform.
    pub fn transform(&self) -> Transform {
        self.transform
    }

    /// The size in physical pixels after the transform.
    pub fn physical_size(&self) -> Size<i32, OutputPhysical> {
        self.transform.transform_size(self.mode_size)
    }

    /// The exact logical size, or an error when the physical size is not a
    /// whole number of logical pixels at this scale.
    pub fn logical_size(&self) -> Result<Size<i32, OutputLogical>, NonIntegralLogicalSize> {
        let physical = self.physical_size();
        if self.scale.divides_physical(physical.w()) && self.scale.divides_physical(physical.h()) {
            Ok(self.logical_size_rounded())
        } else {
            Err(NonIntegralLogicalSize {
                physical,
                scale: self.scale,
            })
        }
    }

    /// The logical size with each extent rounded half away from zero; use this for layout.
    pub fn logical_size_rounded(&self) -> Size<i32, OutputLogical> {
        Size::new_unchecked(self.logical_rect.width(), self.logical_rect.height())
    }

    /// The output's area in global logical coordinates, using the rounded logical size.
    ///
    /// When [`OutputFrame::logical_size`] is an error, converting this rectangle back
    /// with [`OutputFrame::rect_to_physical`] can miss the physical size by up to about
    /// half the scale in pixels, in either direction (2560px at scale 1.5 → 1707 →
    /// 2561px; 2561px at scale 4 → 640 → 2560px).
    pub fn logical_rect(&self) -> Rect<i32, GlobalLogical> {
        self.logical_rect
    }

    /// Snaps a global logical position to this output's physical pixel grid,
    /// rounding half away from zero.
    pub fn snap(
        &self,
        p: Point<f64, GlobalLogical>,
    ) -> Result<Point<i32, OutputPhysical>, GeomError> {
        Ok(Point::new(
            self.snap_axis(p.x(), self.origin.x())?,
            self.snap_axis(p.y(), self.origin.y())?,
        ))
    }

    /// The global logical position of a physical pixel corner of this output
    /// (the inverse of [`OutputFrame::snap`] on grid points).
    pub fn physical_to_global(&self, p: Point<i32, OutputPhysical>) -> Point<f64, GlobalLogical> {
        let axis = |v: i32, origin: i32| {
            self.scale.physical_to_logical_f64(f64::from(v)) + f64::from(origin)
        };
        Point::new(axis(p.x(), self.origin.x()), axis(p.y(), self.origin.y()))
    }

    /// Converts a global logical rectangle to this output's physical pixels by
    /// snapping each edge independently, so rectangles sharing an edge still
    /// share it after conversion.
    ///
    /// The result is not clipped to the output. For a non-integral logical size a
    /// rectangle touching the far edge of [`OutputFrame::logical_rect`] can end past
    /// the physical output (by up to about half the scale in pixels), so callers
    /// drawing into the output must intersect the result with
    /// `Rect::from_size(self.physical_size())`.
    pub fn rect_to_physical(
        &self,
        r: Rect<f64, GlobalLogical>,
    ) -> Result<Rect<i32, OutputPhysical>, GeomError> {
        let top_left = self.snap(r.origin())?;
        let bottom_right = self.snap(Point::new(r.right(), r.bottom()))?;
        Rect::from_edges(
            top_left.x(),
            top_left.y(),
            bottom_right.x(),
            bottom_right.y(),
        )
    }

    fn snap_axis(&self, v: f64, origin: i32) -> Result<i32, GeomError> {
        if !v.is_finite() {
            return Err(GeomError::NotFinite);
        }
        let snapped = self
            .scale
            .logical_to_physical_f64(v - f64::from(origin))
            .round();
        if snapped < f64::from(i32::MIN) || snapped > f64::from(i32::MAX) {
            return Err(GeomError::Overflow);
        }
        Ok(snapped as i32)
    }
}
