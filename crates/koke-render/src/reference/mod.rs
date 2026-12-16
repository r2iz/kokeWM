// SPDX-License-Identifier: GPL-3.0-or-later
//! The CPU reference of the renderer and image comparison. The expected images of GPU
//! tests are computed with it at test time; other crates' tests use it to check their
//! [`DrawOp`](crate::ops::DrawOp)s as images.
//!
//! The reference draws in f64 with the renderer's rules: premultiplied source-over, damage
//! clipped to `dst` and the scene, texture coordinates from
//! [`TextureDraw::src_point`](crate::ops::TextureDraw::src_point) sampled at pixel centers
//! (nearest, or bilinear with clamp to edge), captures processed by their
//! [`BackdropEffect`](crate::ops::BackdropEffect) and drawn back 1:1 where they were
//! captured, planes and shapes covered at their edges by the screen-space distance to the
//! edge (`shapes`), meshes rasterized as the GPU rasterizes their grids (`mesh`), a
//! texture's color ([`TextureColor`](crate::ops::TextureColor)) through koke-color's
//! `SurfaceDecode::apply` and then `OutputAdapt::apply` before the opacity, the tint and the
//! coverage (a crossfade's adaptation on the mix), a YCbCr picture ([`YcbcrPicture`]) as
//! the shader path samples it (Y with the draw's filter, CbCr bilinearly where its chroma
//! location puts it) through the same decode ([`RefFrame::record_ycbcr`]), the Aero paints
//! (a blur's chain and glass as `blur_down.frag` and `glass.frag` compute them, `blur`; a
//! gradient's or image's fill and m6-plan 4.3a's blend formula, `paint`), and an encode through koke-color's
//! [`EncodePlan::apply`](koke_color::EncodePlan::apply): for the SDR plan it scrubs NaN to
//! 0 and clamps to [0, 1]; the tone-mapped capture's adapts the scene as one opaque window
//! first. Alpha is scrubbed and clamped the same way, X formats get alpha
//! 1, and every value is rounded to the nearest 8-bit or 10-bit code (2-bit for 10-bit
//! alpha).
//!
//! The GPU keeps the scene in FP16 and may round an encode to either neighboring code, so
//! compare GPU images with [`Tolerance::PlusMinus1`] where colors blend, and with
//! [`Tolerance::Filtered`] for bilinear draws. Nearest draws whose pixel centers land
//! exactly on texel edges (for example a 2:1 downscale) may pick either texel on the GPU.
//!
//! Supported formats: `ARGB8888`, `XRGB8888`, `ABGR8888`, `XBGR8888` ([`Image8`]), and
//! `ARGB2101010`, `XRGB2101010`, `ABGR2101010`, `XBGR2101010` ([`Image10`]).

mod blur;
mod compare;
mod frame;
mod image;
mod mesh;
mod paint;
mod shapes;

pub use crate::ycbcr::YcbcrPicture;
pub use compare::{
    EdgedDiff10, EdgedMatch10, EdgedTolerance10, ImageDiff, ImageDiff10, Mismatch10, PqDiff,
    PqMatch, PqTolerance, Tolerance, compare, compare_10bit, compare_10bit_edged, compare_pq,
    compare_pq_lit, diff_image,
};
pub use frame::{RefFrame, RefTexture};
pub use image::{Image8, Image10, write_ppm};
