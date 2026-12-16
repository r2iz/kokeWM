// SPDX-License-Identifier: GPL-3.0-or-later
//! How long a unit of the loop's UI clock is estimated to take from its size (m7-plan 4.11;
//! J-5816 (a)): a conservative rate a kind, learned on this machine from the units the loops
//! ran.
//!
//! | Rule | |
//! |---|---|
//! | the size | a main-loop layout's `koke_ui::presence` cost (what J-4253's cost bounds), an install's present nodes, a publication's work (`playback::publication_work`, J-5918 (i)); a unit of no size (a relayout that only asks the worker) is neither estimated nor learned from |
//! | until learned | the kind's seed ([`UnitRates::default`]), a safe rate, until [`LEARNED_AFTER`] of its units ran |
//! | learned | a decaying maximum of the time a unit of size per unit of size: each unit's rate raises it, and it falls by [`DECAY`] a unit |
//! | an outlier | a unit's rate raises it at most [`GROWTH`] times (from at least a sixteenth of the seed) and never past [`CEILING`] times the seed: one slow unit holds the later ones back for a few dozen units at most |

use std::time::Duration;

use super::UnitKind;

/// The units of a kind it runs on its seed.
pub(crate) const LEARNED_AFTER: u32 = 16;
/// How much a learned rate falls a unit (a decaying maximum; inferred).
pub(crate) const DECAY: f64 = 1.0 / 32.0;
/// The most one unit raises a learned rate, times it (inferred).
pub(crate) const GROWTH: f64 = 2.0;
/// The most a learned rate reaches, times the seed (inferred).
pub(crate) const CEILING: f64 = 4.0;
/// The least rate a unit's growth is bounded from, times the seed: a rate learned near none
/// still grows (inferred).
const GROWTH_FLOOR: f64 = 1.0 / 16.0;

/// The seeds, ns a unit of size: a main-loop layout's 1 µs a unit of cost (J-4253's costliest
/// shape took up to about 0.95 µs at the p99 on a loaded machine), an install's 25 ns a present
/// node (C16-6's installs of the largest tree took up to about 21 µs a window of 4096 nodes),
/// a publication's 500 ns a unit of its work (a unit is about a channel's retarget, 0.25 µs, and
/// a window's own part 16 units; the loop tree's publication took about 16 µs of 80 units at the
/// p99: J-5996).
const SEEDS: [f64; 3] = [25.0, 1_000.0, 500.0];

/// A kind's rate.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Rate {
    /// ns a unit of size, learned.
    learned: f64,
    /// The units it learned from (to [`LEARNED_AFTER`]).
    seen: u32,
}

/// What a unit of each kind is estimated to take (the table of
/// [`self`](crate::app::ui::ui_clock::rates)).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct UnitRates {
    rates: [Rate; 3],
}

impl Default for UnitRates {
    /// Every kind on its seed.
    fn default() -> Self {
        Self {
            rates: [Rate {
                learned: 0.0,
                seen: 0,
            }; 3],
        }
    }
}

fn index(kind: UnitKind) -> usize {
    match kind {
        UnitKind::Install => 0,
        UnitKind::Layout => 1,
        UnitKind::Publication => 2,
    }
}

impl UnitRates {
    /// What a unit of `kind` and `size` is estimated to take (none for a unit of no size).
    pub(crate) fn estimate(&self, kind: UnitKind, size: usize) -> Duration {
        let i = index(kind);
        let rate = self.rates[i];
        let ns = if rate.seen < LEARNED_AFTER {
            SEEDS[i]
        } else {
            rate.learned
        };
        Duration::from_nanos((ns * size as f64).ceil() as u64)
    }

    /// A unit of `kind` and `size` took `took` (one of no size teaches nothing).
    pub(crate) fn learn(&mut self, kind: UnitKind, size: usize, took: Duration) {
        if size == 0 {
            return;
        }
        let i = index(kind);
        let ceiling = SEEDS[i] * CEILING;
        let observed = (took.as_nanos() as f64 / size as f64).min(ceiling);
        let rate = &mut self.rates[i];
        rate.learned = if rate.seen == 0 {
            observed
        } else {
            observed
                .min(rate.learned.max(SEEDS[i] * GROWTH_FLOOR) * GROWTH)
                .max(rate.learned * (1.0 - DECAY))
        };
        rate.seen = rate.seen.saturating_add(1).min(LEARNED_AFTER);
    }

    /// Rates on which every unit is estimated to take nothing (what a CPU that stands still
    /// would teach: the unit tests' loops).
    #[cfg(test)]
    pub(crate) fn free() -> Self {
        Self {
            rates: [Rate {
                learned: 0.0,
                seen: LEARNED_AFTER,
            }; 3],
        }
    }

    /// Whether `kind` runs on its learned rate (not its seed).
    #[cfg(test)]
    pub(crate) fn learned(&self, kind: UnitKind) -> bool {
        self.rates[index(kind)].seen >= LEARNED_AFTER
    }
}

#[cfg(test)]
mod tests;
