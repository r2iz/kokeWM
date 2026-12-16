// SPDX-License-Identifier: GPL-3.0-or-later
use crate::coord::{Coord, GeomError};
use crate::rect::Rect;
use crate::size::Size;
use crate::space::{Framebuffer, OutputPhysical};

/// A `wl_output` transform: how the framebuffer is rotated / flipped relative to
/// what the user sees on the output.
///
/// The mapping between [`Framebuffer`] and [`OutputPhysical`] matches Smithay's
/// renderers for an output with this transform: they map physical rectangles to
/// the framebuffer with `transform.invert().transform_rect_in(..)`.
#[allow(non_camel_case_types)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transform {
    /// No transform.
    #[default]
    Normal,
    /// Rotated 90 degrees counter-clockwise.
    _90,
    /// Rotated 180 degrees.
    _180,
    /// Rotated 270 degrees counter-clockwise.
    _270,
    /// Flipped around the vertical axis.
    Flipped,
    /// Flipped, then rotated 90 degrees counter-clockwise.
    Flipped90,
    /// Flipped, then rotated 180 degrees.
    Flipped180,
    /// Flipped, then rotated 270 degrees counter-clockwise.
    Flipped270,
}

impl Transform {
    /// Every transform, in `wl_output.transform` wire order.
    pub const ALL: [Self; 8] = [
        Self::Normal,
        Self::_90,
        Self::_180,
        Self::_270,
        Self::Flipped,
        Self::Flipped90,
        Self::Flipped180,
        Self::Flipped270,
    ];

    /// The inverse `wl_output` transform, as Smithay's `Transform::invert` defines it
    /// (the render transform Smithay uses for an output with this transform).
    pub fn invert(self) -> Self {
        match self {
            Self::_90 => Self::_270,
            Self::_270 => Self::_90,
            Self::Flipped90 => Self::Flipped270,
            Self::Flipped270 => Self::Flipped90,
            other => other,
        }
    }

    /// The transform whose [`map_rect`] undoes `map_rect` with `self`:
    /// rotations invert, while the flipped variants are reflections and undo themselves.
    fn undo(self) -> Self {
        if self.is_flipped() {
            self
        } else {
            self.invert()
        }
    }

    fn is_flipped(self) -> bool {
        matches!(
            self,
            Self::Flipped | Self::Flipped90 | Self::Flipped180 | Self::Flipped270
        )
    }

    /// True for the quarter turns, which swap width and height.
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::_90 | Self::_270 | Self::Flipped90 | Self::Flipped270
        )
    }

    /// The size after applying this transform (width and height swap for quarter turns).
    pub fn transform_size<N: Coord, S, T>(self, s: Size<N, S>) -> Size<N, T> {
        if self.swaps_axes() {
            Size::new_unchecked(s.h(), s.w())
        } else {
            Size::new_unchecked(s.w(), s.h())
        }
    }

    /// Maps a framebuffer rectangle into output-physical coordinates.
    ///
    /// `container` is the mode size; the result lies inside
    /// `self.transform_size(container)` when `r` lies inside `container`.
    pub fn transform_rect_in(
        self,
        r: Rect<i32, Framebuffer>,
        container: Size<i32, Framebuffer>,
    ) -> Result<Rect<i32, OutputPhysical>, GeomError> {
        map_rect(self.invert().undo(), r, container)
    }

    /// The inverse of [`Transform::transform_rect_in`]: maps an output-physical
    /// rectangle back into framebuffer coordinates. `container` is the physical size.
    pub fn inverse_transform_rect_in(
        self,
        r: Rect<i32, OutputPhysical>,
        container: Size<i32, OutputPhysical>,
    ) -> Result<Rect<i32, Framebuffer>, GeomError> {
        map_rect(self.invert(), r, container)
    }
}

/// Rotates / flips `r` inside `area` (the same formula as Smithay's
/// `Transform::transform_rect_in`), using `i64` so overflow can be detected.
fn map_rect<S, T>(
    t: Transform,
    r: Rect<i32, S>,
    area: Size<i32, S>,
) -> Result<Rect<i32, T>, GeomError> {
    let (x, y) = (i64::from(r.left()), i64::from(r.top()));
    let (w, h) = (i64::from(r.width()), i64::from(r.height()));
    let (aw, ah) = (i64::from(area.w()), i64::from(area.h()));
    let (nx, ny) = match t {
        Transform::Normal => (x, y),
        Transform::_90 => (ah - y - h, x),
        Transform::_180 => (aw - x - w, ah - y - h),
        Transform::_270 => (y, aw - x - w),
        Transform::Flipped => (aw - x - w, y),
        Transform::Flipped90 => (ah - y - h, aw - x - w),
        Transform::Flipped180 => (x, ah - y - h),
        Transform::Flipped270 => (y, x),
    };
    let (nw, nh) = if t.swaps_axes() { (h, w) } else { (w, h) };
    let edge = |v: i64| i32::try_from(v).map_err(|_| GeomError::Overflow);
    Rect::from_edges(edge(nx)?, edge(ny)?, edge(nx + nw)?, edge(ny + nh)?)
}
