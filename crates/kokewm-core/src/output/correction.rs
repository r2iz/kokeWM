// SPDX-License-Identifier: GPL-3.0-or-later
//! What corrects an output's picture between its composition and its display (ADR-046, ADR-048):
//! one [`OutputCorrection`] an output, whose stages apply in order. The LUT is the first stage
//! and mixes the channels of the SDR signal; the gamma ramp is the last one, a curve of each
//! channel. What draws or scans out the output applies the stages, and decides where.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use koke_color::Lut3;

/// A gamma ramp: what each channel's signal becomes, at equally spaced steps from 0 to full.
/// Cheap to clone.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct GammaRamp {
    /// Red's steps, then green's, then blue's.
    table: Rc<[u16]>,
}

impl GammaRamp {
    /// The ramp of `table` (red's steps, then green's, then blue's); `None` unless it holds
    /// as many of each channel, and some.
    pub(crate) fn from_table(table: &[u16]) -> Option<Self> {
        (!table.is_empty() && table.len().is_multiple_of(3)).then(|| Self {
            table: table.into(),
        })
    }

    /// The number of steps of each channel.
    pub(crate) fn steps(&self) -> usize {
        self.table.len() / 3
    }

    /// Each step's red, green and blue, from 0 to full.
    pub(crate) fn entries(&self) -> impl Iterator<Item = [u16; 3]> {
        let steps = self.steps();
        (0..steps).map(move |i| [0, steps, 2 * steps].map(|channel| self.table[channel + i]))
    }
}

impl fmt::Debug for GammaRamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GammaRamp")
            .field("steps", &self.steps())
            .field("full", &self.entries().last())
            .finish()
    }
}

/// The corrections of one output; none by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OutputCorrection {
    /// The first stage: every correction the user set for the monitor, in one LUT.
    pub(crate) lut: Option<Arc<Lut3>>,
    /// The last stage: a client's ramp (wlr-gamma-control).
    pub(crate) ramp: Option<GammaRamp>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_reads_its_table_channel_by_channel() {
        let ramp = GammaRamp::from_table(&[0, 9, 1, 8, 2, 7]).unwrap();
        assert_eq!(ramp.steps(), 2);
        assert_eq!(ramp.entries().collect::<Vec<_>>(), [[0, 1, 2], [9, 8, 7]]);
    }

    #[test]
    fn a_table_without_three_equal_channels_is_no_ramp() {
        for table in [&[][..], &[1], &[1, 2], &[1, 2, 3, 4]] {
            assert_eq!(GammaRamp::from_table(table), None, "{table:?}");
        }
    }

    #[test]
    fn ramps_of_the_same_values_are_equal() {
        let ramp = GammaRamp::from_table(&[1, 2, 3]).unwrap();
        assert_eq!(ramp, GammaRamp::from_table(&[1, 2, 3]).unwrap());
        assert_ne!(ramp, GammaRamp::from_table(&[1, 2, 4]).unwrap());
    }
}
