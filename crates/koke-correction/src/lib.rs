// SPDX-License-Identifier: GPL-3.0-or-later
//! What the user's files say an output's picture needs (ADR-048), as one LUT.
//!
//! A [`CubeLut`] is the look the user wants, and an [`IccProfile`] describes the output's
//! monitor. A [`Correction`] is what an output is given, and [`Correction::bake`] makes one
//! [`Lut3`](koke_color::Lut3) of it, over the code values of kokeWM's SDR signal: BT.709, D65,
//! gamma 2.2.
//!
//! The files are bytes nobody vouches for: reading one never panics, and never takes more
//! memory than a small multiple of its size.
#![warn(missing_docs)]

mod bake;
mod cube;
mod icc;

pub use bake::{BakeError, Correction};
pub use cube::{CubeError, CubeLineProblem, CubeLut};
pub use icc::{IccError, IccProfile, Signature, TagProblem};
