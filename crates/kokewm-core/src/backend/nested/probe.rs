// SPDX-License-Identifier: GPL-3.0-or-later
//! The ledger of the start-up import probe (asynchronous `create`). Pure.

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};

/// Identifies one probe request (the user data of its `zwp_linux_buffer_params_v1`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ProbeKey(pub(crate) u32);

/// Collects the host's answers to the probe requests.
#[derive(Debug)]
pub(crate) struct ProbeLedger {
    candidates: Vec<(Fourcc, Modifier)>,
    probes: Vec<Probe>,
}

#[derive(Debug)]
struct Probe {
    key: ProbeKey,
    pair: (Fourcc, Modifier),
    answer: Answer,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Answer {
    Pending,
    Created,
    Failed,
}

impl ProbeLedger {
    /// A ledger for `candidates`; [`finish`](Self::finish) keeps their order.
    pub(crate) fn new(candidates: &[(Fourcc, Modifier)]) -> Self {
        Self {
            candidates: candidates.to_vec(),
            probes: Vec::new(),
        }
    }

    /// A request for `pair` was sent under `key`.
    pub(crate) fn sent(&mut self, key: ProbeKey, pair: (Fourcc, Modifier)) {
        self.probes.push(Probe {
            key,
            pair,
            answer: Answer::Pending,
        });
    }

    /// The host answered `created` to `key`. Unknown keys are ignored.
    pub(crate) fn created(&mut self, key: ProbeKey) {
        self.answer(key, Answer::Created);
    }

    /// The host answered `failed` to `key`. Unknown keys are ignored.
    pub(crate) fn failed(&mut self, key: ProbeKey) {
        self.answer(key, Answer::Failed);
    }

    /// The accepted candidates, in candidate order: those probed at least once and
    /// answered `created` by every probe. Requests without an answer are not accepted.
    pub(crate) fn finish(self) -> FormatSet {
        let accepted = |pair: &(Fourcc, Modifier)| {
            let mut answers = self
                .probes
                .iter()
                .filter(|p| p.pair == *pair)
                .map(|p| p.answer);
            answers.next() == Some(Answer::Created) && answers.all(|a| a == Answer::Created)
        };
        self.candidates
            .iter()
            .filter(|pair| accepted(pair))
            .map(|&(code, modifier)| Format { code, modifier })
            .collect()
    }

    fn answer(&mut self, key: ProbeKey, answer: Answer) {
        if let Some(probe) = self.probes.iter_mut().find(|p| p.key == key) {
            probe.answer = answer;
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::allocator::{Format, Fourcc, Modifier};

    use super::*;
    use crate::drm_modifiers::I915_4_TILED;

    const XR24_LINEAR: (Fourcc, Modifier) = (Fourcc::Xrgb8888, Modifier::Linear);
    const XR24_TILED: (Fourcc, Modifier) = (Fourcc::Xrgb8888, I915_4_TILED);
    const AR24_LINEAR: (Fourcc, Modifier) = (Fourcc::Argb8888, Modifier::Linear);
    const AR24_X: (Fourcc, Modifier) = (Fourcc::Argb8888, Modifier::I915_x_tiled);

    fn pairs(set: &FormatSet) -> Vec<(Fourcc, Modifier)> {
        set.iter().map(|f| (f.code, f.modifier)).collect()
    }

    #[test]
    fn ledger_accepts_created_rejects_failed_and_silent() {
        let candidates = [XR24_LINEAR, XR24_TILED, AR24_LINEAR, AR24_X];
        let mut ledger = ProbeLedger::new(&candidates);
        for (i, pair) in candidates.into_iter().enumerate() {
            ledger.sent(ProbeKey(i as u32), pair);
        }
        ledger.created(ProbeKey(2));
        ledger.failed(ProbeKey(1));
        ledger.created(ProbeKey(0));
        // Key 3 never gets an answer.

        assert_eq!(pairs(&ledger.finish()), vec![XR24_LINEAR, AR24_LINEAR]);
    }

    #[test]
    fn unsent_candidates_and_unknown_keys_are_not_accepted() {
        let mut ledger = ProbeLedger::new(&[XR24_LINEAR, AR24_LINEAR]);
        ledger.sent(ProbeKey(7), AR24_LINEAR);
        ledger.created(ProbeKey(8));
        ledger.failed(ProbeKey(9));
        assert!(ledger.finish().iter().next().is_none());
    }

    #[test]
    fn a_pair_is_accepted_only_if_every_probe_of_it_was_created() {
        let mut ledger = ProbeLedger::new(&[XR24_LINEAR, AR24_LINEAR]);
        ledger.sent(ProbeKey(1), XR24_LINEAR);
        ledger.sent(ProbeKey(2), XR24_LINEAR);
        ledger.sent(ProbeKey(3), AR24_LINEAR);
        ledger.sent(ProbeKey(4), AR24_LINEAR);
        ledger.created(ProbeKey(1));
        ledger.failed(ProbeKey(2));
        ledger.created(ProbeKey(3));
        ledger.created(ProbeKey(4));
        assert_eq!(pairs(&ledger.finish()), vec![AR24_LINEAR]);
    }

    #[test]
    fn accepted_set_keeps_candidate_order_and_contains_formats() {
        let mut ledger = ProbeLedger::new(&[AR24_X, XR24_LINEAR]);
        ledger.sent(ProbeKey(1), XR24_LINEAR);
        ledger.sent(ProbeKey(2), AR24_X);
        ledger.created(ProbeKey(1));
        ledger.created(ProbeKey(2));
        let set = ledger.finish();
        assert_eq!(pairs(&set), vec![AR24_X, XR24_LINEAR]);
        assert!(set.contains(&Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear
        }));
    }
}
