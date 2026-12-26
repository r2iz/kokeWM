// SPDX-License-Identifier: GPL-3.0-or-later
//! One LUT of all that corrects an output ([`Correction`]).

use koke_color::{ColorError, Lut3};

use crate::cube::CubeLut;
use crate::icc::IccProfile;

/// How many nodes an axis a LUT has that is sampled: a profile bends the grays most near
/// black, where the nodes of a smaller one are too far apart (ADR-048 has the figures).
const SAMPLED_NODES: usize = 65;

/// How far apart black and white must stay, of the full range, in some channel.
const MIN_CONTRAST: f64 = 0.25;

/// What corrects an output, in the order the picture goes through it.
#[derive(Debug, Clone, Default)]
pub struct Correction {
    /// The look the user wants.
    pub look: Option<CubeLut>,
    /// The output's monitor.
    pub profile: Option<IccProfile>,
}

/// Why no LUT can be made of a [`Correction`].
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum BakeError {
    /// Black and white would look (nearly) the same: nothing could be read on the output, and
    /// the file that did it could not be mended.
    #[error("black and white would look the same with it")]
    Unreadable,
    /// The LUT cannot be made.
    #[error(transparent)]
    Lut(#[from] ColorError),
}

impl Correction {
    /// The LUT that does all of it, or `None` where it changes no color.
    pub fn bake(&self) -> Result<Option<Lut3>, BakeError> {
        let nodes = match (&self.look, &self.profile) {
            (None, None) => return Ok(None),
            (Some(look), None) => look.exact_size().unwrap_or(SAMPLED_NODES),
            (_, Some(_)) => SAMPLED_NODES,
        };
        let lut = Lut3::bake(nodes, |rgb| {
            let rgb = self.look.as_ref().map_or(rgb, |look| look.apply(rgb));
            (self.profile.as_ref()).map_or(rgb, |profile| profile.device_codes(rgb))
        })?;
        if lut.is_identity() {
            return Ok(None);
        }
        let (black, white) = (lut.apply([0.0; 3]), lut.apply([1.0; 3]));
        let contrast = (0..3).map(|c| (white[c] - black[c]).abs());
        if contrast.fold(0.0, f64::max) < MIN_CONTRAST {
            return Err(BakeError::Unreadable);
        }
        Ok(Some(lut))
    }
}
