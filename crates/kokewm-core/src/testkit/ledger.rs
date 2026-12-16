// SPDX-License-Identifier: GPL-3.0-or-later
//! The ledger of the effects' cycles (m4-plan 2.1 の 5 and 8): the census of a session at rest
//! after a cycle (an effect run, a device lost in it, the effect over and its images given
//! back), against the baseline taken after the warm-up. Every kind is back to its baseline
//! count, but for the stores that keep up to a bound for reuse: the idle staging buffers
//! (at most 4, koke-gpu's staging pool) and the imported render targets (`target_cache`, and
//! the images they import, at most as many as at the baseline: a full redraw may free one).
//!
//! The kinds are named as the census and `kokectl debug census` name them, so that the L2
//! tests (a [`CensusSnapshot`]) and the e2e (the IPC's census) judge alike. A kind absent
//! from a census has nothing live.

use std::collections::BTreeMap;
use std::fmt;

use koke_resource::census::CensusSnapshot;

/// The kinds kept up to a fixed bound, with it.
const BOUNDED: [(&str, u64); 1] = [("gpu.buffer.staging_idle", 4)];
/// The kinds kept up to their baseline count.
const UP_TO_BASELINE: [&str; 2] = ["vk_smithay.target_cache", "gpu.image.foreign_target"];

/// A census's count of each kind, by name.
pub type Counts = BTreeMap<String, u64>;

/// The counts of `snapshot`, by name.
pub fn counts(snapshot: &CensusSnapshot) -> Counts {
    snapshot
        .iter()
        .map(|(key, tally)| (key.name().to_owned(), tally.count))
        .collect()
}

/// The baseline of a test's cycles.
#[derive(Clone, Debug)]
pub struct Ledger {
    baseline: Counts,
}

/// A kind that is not back to the baseline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerChange {
    /// The kind, by name.
    pub kind: String,
    /// Its count at the baseline.
    pub baseline: u64,
    /// Its count now.
    pub now: u64,
}

impl fmt::Display for LedgerChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {} -> {}", self.kind, self.baseline, self.now)
    }
}

impl Ledger {
    /// The ledger of `baseline`, the census at rest after the warm-up.
    pub fn new(baseline: Counts) -> Self {
        Self { baseline }
    }

    /// The baseline.
    pub fn baseline(&self) -> &Counts {
        &self.baseline
    }

    /// The kinds of `now` (a census at rest after a cycle) that are not back to the
    /// baseline, in name order; none when it is.
    pub fn changes(&self, now: &Counts) -> Vec<LedgerChange> {
        let mut kinds: Vec<&String> = self.baseline.keys().chain(now.keys()).collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds
            .into_iter()
            .filter_map(|kind| {
                let baseline = self.baseline.get(kind).copied().unwrap_or(0);
                let count = now.get(kind).copied().unwrap_or(0);
                let bound = BOUNDED
                    .iter()
                    .find(|(name, _)| name == kind)
                    .map(|&(_, bound)| bound)
                    .or_else(|| UP_TO_BASELINE.contains(&kind.as_str()).then_some(baseline));
                let back = match bound {
                    Some(bound) => count <= bound,
                    None => count == baseline,
                };
                (!back).then(|| LedgerChange {
                    kind: kind.clone(),
                    baseline,
                    now: count,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn census(kinds: &[(&str, u64)]) -> Counts {
        kinds.iter().map(|&(k, n)| (k.to_owned(), n)).collect()
    }

    /// A census like the baseline is back; one kind more or fewer, or a kind the baseline
    /// had none of, is not, each named with its counts.
    #[test]
    fn every_kind_is_back_to_its_count() {
        let ledger = Ledger::new(census(&[("toplevels", 1), ("gpu.devices", 1)]));
        assert_eq!(
            ledger.changes(&census(&[("gpu.devices", 1), ("toplevels", 1)])),
            []
        );
        let changes = ledger.changes(&census(&[
            ("toplevels", 2),
            ("gpu.devices", 1),
            ("gpu.image.layer", 1),
        ]));
        let named: Vec<String> = changes.iter().map(ToString::to_string).collect();
        assert_eq!(named, ["gpu.image.layer: 0 -> 1", "toplevels: 1 -> 2"]);
        assert_eq!(
            ledger.changes(&census(&[("gpu.devices", 1)])),
            [LedgerChange {
                kind: "toplevels".into(),
                baseline: 1,
                now: 0,
            }],
            "fewer is not back either"
        );
    }

    /// The idle staging buffers may be up to 4 whatever the baseline; the imported render
    /// targets up to the baseline's count.
    #[test]
    fn the_bounded_stores_are_within_their_bounds() {
        let ledger = Ledger::new(census(&[
            ("gpu.buffer.staging_idle", 1),
            ("vk_smithay.target_cache", 3),
            ("gpu.image.foreign_target", 3),
        ]));
        let within = census(&[
            ("gpu.buffer.staging_idle", 4),
            ("vk_smithay.target_cache", 2),
            ("gpu.image.foreign_target", 3),
        ]);
        assert_eq!(ledger.changes(&within), []);
        assert_eq!(
            ledger.changes(&census(&[
                ("vk_smithay.target_cache", 3),
                ("gpu.image.foreign_target", 3),
            ])),
            [],
            "no idle staging buffer is within"
        );
        let over = census(&[
            ("gpu.buffer.staging_idle", 5),
            ("vk_smithay.target_cache", 4),
            ("gpu.image.foreign_target", 3),
        ]);
        let named: Vec<String> = ledger
            .changes(&over)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            named,
            [
                "gpu.buffer.staging_idle: 1 -> 5",
                "vk_smithay.target_cache: 3 -> 4"
            ]
        );
    }

    /// A snapshot's counts are its kinds with something live, by name.
    #[test]
    fn a_snapshots_counts_are_by_name() {
        use koke_resource::census::{Census, CensusKey};
        let c = Census::default();
        let _a = c.track(CensusKey::new("toplevels"));
        let _b = c.track_bytes(CensusKey::new("gpu.image.layer"), 64);
        let _c = c.track_bytes(CensusKey::new("gpu.image.layer"), 64);
        assert_eq!(
            counts(&c.snapshot()),
            census(&[("gpu.image.layer", 2), ("toplevels", 1)])
        );
    }
}
