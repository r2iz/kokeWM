// SPDX-License-Identifier: GPL-3.0-or-later
//! Coordinate spaces, exact fractional scales and output layout arithmetic.
//!
//! Geometry values carry their coordinate space as a type parameter
//! ([`GlobalLogical`], [`OutputLogical`], [`OutputPhysical`], [`Framebuffer`],
//! [`Buffer`]), so values from different spaces cannot be mixed by accident.
//! Conversions between spaces are domain operations on [`Scale120`],
//! [`Transform`] and [`OutputFrame`]. Integer overflow is always reported as an
//! error, never saturated. Effects map planes with [`Affine2`], [`Homography`] and
//! [`Projective`] (glam inside, never in the API).
#![warn(missing_docs)]

mod coord;
mod layout;
mod output;
mod point;
mod projective;
mod rect;
mod repack;
mod scale;
mod selector;
mod size;
mod space;
mod transform;

pub use coord::{Coord, GeomError};
pub use layout::{LayoutError, validate_layout};
pub use output::{NonIntegralLogicalSize, OutputFrame};
pub use point::Point;
pub use projective::{
    Affine2, Homography, MIN_AREA, MIN_W, Orientation, ProjectedQuad, ProjectionError, Projective,
};
pub use rect::Rect;
pub use repack::{OutputPlacement, RepackError, repack};
pub use scale::{Scale120, ScaleError};
pub use selector::ScaleSelector;
pub use size::Size;
pub use space::{Buffer, Framebuffer, GlobalLogical, OutputLogical, OutputPhysical};
pub use transform::Transform;
