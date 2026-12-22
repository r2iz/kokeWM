// SPDX-License-Identifier: GPL-3.0-or-later
//! A scroll as wl_pointer frames. An app may move by a page at most for each event, however
//! far it says, so a long scroll comes in several.

use super::{Delivery, valid_delta};
use crate::app::agent::{Scroll, ScrollUnit};

/// What one frame moves at most, unless [`MAX_STEPS`] of them are too few; also what a notch of
/// a wheel moves. In logical pixels.
const STEP: f64 = 15.;
const MAX_STEPS: f64 = 64.;
const MAX_NOTCHES: f64 = 64.;

/// What one frame moves, horizontal first.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Step {
    /// In logical pixels.
    pub(super) value: [f64; 2],
    /// The notches of a wheel in it; none in a continuous scroll.
    pub(super) notches: [i32; 2],
}

impl Scroll {
    pub(super) fn check(self) -> Delivery {
        let Self { x, y, unit } = self;
        let fits = match unit {
            ScrollUnit::Pixel => valid_delta(x, y),
            ScrollUnit::Notch => [x, y]
                .iter()
                .all(|n| n.fract() == 0. && n.abs() <= MAX_NOTCHES),
        };
        if !fits || (x == 0. && y == 0.) {
            return Err("invalid scroll");
        }
        Ok(())
    }

    /// The frames of a scroll that passed [`Self::check`], to be sent with one time: GTK makes
    /// a fling of what moved between two times when the scroll stops.
    pub(super) fn steps(self) -> Vec<Step> {
        let total = [self.x, self.y];
        match self.unit {
            ScrollUnit::Pixel => {
                let n = (self.x.abs().max(self.y.abs()) / STEP).ceil();
                let n = n.clamp(1., MAX_STEPS);
                // The wire cuts each value down to 256ths, so the parts are whole ones.
                let until = |i: u32| total.map(|by| (by * 256. * f64::from(i) / n).round());
                (0..n as u32)
                    .map(|i| {
                        let (from, to) = (until(i), until(i + 1));
                        Step {
                            value: [0, 1].map(|axis| (to[axis] - from[axis]) / 256.),
                            ..Step::default()
                        }
                    })
                    .collect()
            }
            // A wheel turns on one axis at a time.
            ScrollUnit::Notch => (0..2)
                .flat_map(|axis| {
                    let mut notch = Step::default();
                    notch.value[axis] = STEP.copysign(total[axis]);
                    notch.notches[axis] = total[axis].signum() as i32;
                    vec![notch; total[axis].abs() as usize]
                })
                .collect(),
        }
    }
}
