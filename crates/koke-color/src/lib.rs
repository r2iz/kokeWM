// SPDX-License-Identifier: GPL-3.0-or-later
//! The one definition of color in kokeWM, with a CPU reference.
//!
//! Content is composited in the [`BlendSpace`] (ADR-004): BT.709 primaries, signed gamma
//! 2.2, 1.0 = reference white, extended range. An output's [`OutputColor`] gives the
//! [`EncodePlan`] that turns blend-space values into the output's code values: its
//! [`EncodePlan::apply`] is the formula the GPU encode runs and the reference its tests
//! compare against. [`blend_models`] holds kokeWM's model and the models M1b compares it
//! with, and `metrics` (feature `testing`) the measures of that comparison.
//!
//! Color management (M5b) reads a client's content through an [`ImageDescription`]: a
//! checked parametric set of color-management-v1 with its named transfer function ([`Tf`],
//! the appendix's formulas read against a [`SignalLuminance`]), its primaries
//! ([`NamedPrimaries`], [`Primaries::validated`], [`rgb_to_rgb_adapted`] with Bradford's
//! chromatic adaptation) and its metadata. A surface's [`SurfaceColorPlan`] holds its
//! [`SurfaceDecode`] into the blend space, the same on every output, and its
//! [`ScanoutEligibility`]. Each window is adapted to each output with one [`OutputAdapt`]:
//! nothing, a clamp, or the closed-form [`ToneCurve`] toward the output's [`AdaptTarget`],
//! then the gamut map of its [`TargetGamut`]. The capture of an HDR output tone maps with
//! the same function ([`OutputColor::SdrToneMapped`]).
//!
//! What an output's panel needs beyond its encoding is one [`Lut3`] over its code values
//! (ADR-048): a cube of colors read by [`tetrahedral`] interpolation, as the GPU reads it.
#![warn(missing_docs)]

mod adapt;
pub mod alpha;
pub mod blend_models;
mod blend_space;
mod cursor;
mod decode;
mod description;
mod error;
mod luminance;
mod lut3;
mod mat3;
#[cfg(any(test, feature = "testing"))]
pub mod metrics;
mod output;
mod primaries;
mod tonemap;
mod transfer;
pub mod ycbcr;

pub use adapt::{AdaptKind, AdaptStage, AdaptTarget, OutputAdapt, TargetGamut};
pub use blend_models::BlendModel;
pub use blend_space::BlendSpace;
pub use cursor::HdrCursorEncoder;
pub use decode::{
    AlphaMode, BufferFormat, DecodeError, Representation, ScanoutBlock, ScanoutEligibility,
    ScanoutTarget, SurfaceColorPlan, SurfaceColorState, SurfaceDecode, YcbcrDecode,
};
pub use description::{
    DescriptionError, DescriptionKey, DescriptionKind, ImageDescription, Luminances,
    MasteringLuminance, ParametricParams, PrimariesParam,
};
pub use error::ColorError;
pub use luminance::{DisplayLuminance, Nits, SignalLuminance};
pub use lut3::{Lut3, tetrahedral};
pub use mat3::Mat3;
pub use output::{EncodePlan, OutputColor, PqParams};
pub use primaries::{
    NamedPrimaries, PCS_WHITE, Primaries, rgb_to_pcs, rgb_to_rgb, rgb_to_rgb_adapted,
};
pub use tonemap::ToneCurve;
pub use transfer::{Tf, TransferFunction, sanitize};
