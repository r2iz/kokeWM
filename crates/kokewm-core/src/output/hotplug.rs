// SPDX-License-Identifier: GPL-3.0-or-later
//! The hotplug of heads as data (m2-plan 3.25, 4.4): the backend reports which heads are
//! connected, with their facts, whenever the device says they may have changed; the
//! [`Debouncer`] lets a change through only once it has held for a while, and tells the
//! app what changed against what it took before ([`HeadChange`]). Pure: no KMS, no udev,
//! no clock (the app passes the time).
//!
//! - A head that comes (or whose facts change: another monitor on the connector, or other
//!   modes listed for the same one) settles after [`Settle::connect`] (2.5 s), one that goes
//!   after [`Settle::disconnect`] (5 s): HDMI sinks and AV amplifiers flap their hot-plug
//!   line, and a monitor switched off by its button may come back before the windows need
//!   to move.
//! - Every report that differs from the one before starts the wait anew; a head reported
//!   as the app took it again has nothing pending (a flap moves nothing).
//! - The disconnect of a head whose output is powered off (DPMS) is held until it is
//!   powered on again, and its wait starts then: a DisplayPort monitor in deep sleep looks
//!   unplugged.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use koke_time::MonoTime;

/// How long a change of a head must hold before it settles.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settle {
    /// A head that comes, or whose facts change.
    pub(crate) connect: Duration,
    /// A head that goes.
    pub(crate) disconnect: Duration,
}

impl Settle {
    /// 2.5 s for a head that comes, 5 s for one that goes (m2-plan 3.25).
    pub(crate) const DEFAULT: Self = Self {
        connect: Duration::from_millis(2_500),
        disconnect: Duration::from_secs(5),
    };
}

/// A change of a head that settled, against what the app took before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HeadChange<K, F> {
    /// The head came, with its facts.
    Added(K, F),
    /// The head went.
    Removed(K),
    /// The head is connected still, with other facts (another monitor, or other modes of
    /// the same one).
    Changed(K, F),
}

/// What the backend reports of a head otherwise than the app took it, since when.
#[derive(Clone, Debug)]
struct Pending<F> {
    /// `None`: disconnected.
    facts: Option<F>,
    since: MonoTime,
}

/// Lets the changes of the heads through once they have held (see the module
/// documentation). `K` names a head (a connector), `F` is what the backend reports of a
/// connected one.
#[derive(Debug)]
pub(crate) struct Debouncer<K: Copy + Ord, F> {
    settle: Settle,
    /// The connected heads as the app took them.
    applied: BTreeMap<K, F>,
    /// The heads reported otherwise than applied.
    pending: BTreeMap<K, Pending<F>>,
    /// The heads whose outputs are powered off.
    off: BTreeSet<K>,
}

impl<K: Copy + Ord, F: Clone + PartialEq> Debouncer<K, F> {
    /// A debouncer whose app took the heads of `connected` (at the start).
    pub(crate) fn new(settle: Settle, connected: impl IntoIterator<Item = (K, F)>) -> Self {
        Self {
            settle,
            applied: connected.into_iter().collect(),
            pending: BTreeMap::new(),
            off: BTreeSet::new(),
        }
    }

    /// The backend reports at `now` the heads of `connected`, with their facts: every other
    /// head is disconnected.
    pub(crate) fn report(&mut self, connected: impl IntoIterator<Item = (K, F)>, now: MonoTime) {
        let mut reported: BTreeMap<K, F> = connected.into_iter().collect();
        let heads: BTreeSet<K> = self
            .applied
            .keys()
            .chain(self.pending.keys())
            .chain(reported.keys())
            .copied()
            .collect();
        for head in heads {
            let facts = reported.remove(&head);
            if facts.as_ref() == self.applied.get(&head) {
                self.pending.remove(&head);
                continue;
            }
            if self.pending.get(&head).is_some_and(|p| p.facts == facts) {
                continue;
            }
            self.pending.insert(head, Pending { facts, since: now });
        }
    }

    /// The output of `head` is powered on or off from `now` on. Powered on again, a
    /// disconnect held meanwhile waits from `now`.
    pub(crate) fn set_powered(&mut self, head: K, powered: bool, now: MonoTime) {
        if !powered {
            self.off.insert(head);
            return;
        }
        if self.off.remove(&head)
            && let Some(pending) = self.pending.get_mut(&head)
            && pending.facts.is_none()
        {
            pending.since = now;
        }
    }

    /// When the next pending change settles; `None` while nothing is pending but held
    /// disconnects.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.pending
            .iter()
            .filter_map(|(head, pending)| self.due(*head, pending))
            .min()
    }

    /// The changes that settled by `now`, in head order. The app takes them: they are what
    /// it has from now on.
    pub(crate) fn settle(&mut self, now: MonoTime) -> Vec<HeadChange<K, F>> {
        let settled: Vec<K> = self
            .pending
            .iter()
            .filter(|&(head, pending)| self.due(*head, pending).is_some_and(|due| due <= now))
            .map(|(head, _)| *head)
            .collect();
        let mut changes = Vec::new();
        for head in settled {
            let Some(Pending { facts, .. }) = self.pending.remove(&head) else {
                continue;
            };
            let change = match (facts, self.applied.contains_key(&head)) {
                (Some(facts), false) => HeadChange::Added(head, facts),
                (Some(facts), true) => HeadChange::Changed(head, facts),
                (None, _) => HeadChange::Removed(head),
            };
            match &change {
                HeadChange::Added(_, facts) | HeadChange::Changed(_, facts) => {
                    self.applied.insert(head, facts.clone());
                }
                HeadChange::Removed(_) => {
                    self.applied.remove(&head);
                }
            }
            changes.push(change);
        }
        changes
    }

    /// When `pending`, a change of `head`, settles: after its wait, or never while it is a
    /// disconnect of a head that is powered off.
    fn due(&self, head: K, pending: &Pending<F>) -> Option<MonoTime> {
        let wait = match pending.facts {
            Some(_) => self.settle.connect,
            None if self.off.contains(&head) => return None,
            None => self.settle.disconnect,
        };
        pending.since.checked_add(wait)
    }

    /// The connected heads as the app took them, in head order.
    pub(crate) fn applied(&self) -> impl Iterator<Item = (K, &F)> {
        self.applied.iter().map(|(&head, facts)| (head, facts))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::{Debouncer, HeadChange, Settle};

    const DP2: u32 = 521;
    const DP4: u32 = 535;
    const HDMI: u32 = 548;

    /// `ms` milliseconds into the test.
    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    /// DP-2 and DP-4 connected at the start, each with its monitor.
    fn desk() -> Debouncer<u32, &'static str> {
        Debouncer::new(Settle::DEFAULT, [(DP2, "27M2V"), (DP4, "VG27")])
    }

    #[test]
    fn a_head_that_goes_settles_after_five_seconds() {
        let mut heads = desk();

        heads.report([(DP2, "27M2V")], at(1_000));

        assert_eq!(heads.deadline(), Some(at(6_000)));
        assert_eq!(heads.settle(at(5_999)), []);
        assert_eq!(heads.settle(at(6_000)), [HeadChange::Removed(DP4)]);
        assert_eq!(heads.deadline(), None);
        assert_eq!(heads.applied().collect::<Vec<_>>(), [(DP2, &"27M2V")]);
        assert_eq!(heads.settle(at(60_000)), [], "settled once");
    }

    #[test]
    fn a_head_that_comes_settles_after_two_and_a_half_seconds() {
        let mut heads = desk();

        heads.report([(DP2, "27M2V"), (DP4, "VG27"), (HDMI, "AVR")], at(1_000));

        assert_eq!(heads.deadline(), Some(at(3_500)));
        assert_eq!(heads.settle(at(3_499)), []);
        assert_eq!(heads.settle(at(3_500)), [HeadChange::Added(HDMI, "AVR")]);
        assert_eq!(heads.applied().count(), 3);
    }

    /// Another monitor on a connector is a change of its facts, which settles as a head
    /// that comes.
    #[test]
    fn a_head_with_other_facts_settles_as_a_change() {
        let mut heads = desk();

        heads.report([(DP2, "27M2V"), (DP4, "other")], at(0));

        assert_eq!(heads.settle(at(2_500)), [HeadChange::Changed(DP4, "other")]);
        assert_eq!(
            heads.applied().collect::<Vec<_>>(),
            [(DP2, &"27M2V"), (DP4, &"other")]
        );
    }

    /// m2-plan O4: a head that goes and comes back before it settles moves nothing, and
    /// neither does one that comes and goes again.
    #[test]
    fn a_flap_settles_nothing() {
        let mut heads = desk();

        heads.report([(DP2, "27M2V")], at(0));
        heads.report([(DP2, "27M2V"), (DP4, "VG27")], at(4_900));
        heads.report([(DP2, "27M2V"), (DP4, "VG27"), (HDMI, "AVR")], at(10_000));
        heads.report([(DP2, "27M2V"), (DP4, "VG27")], at(12_000));

        assert_eq!(heads.deadline(), None);
        assert_eq!(heads.settle(at(60_000)), []);
        assert_eq!(heads.applied().count(), 2);
    }

    /// Each report that differs from the one before starts the wait anew; one that reports
    /// the same again keeps it.
    #[test]
    fn a_report_that_differs_starts_the_wait_anew() {
        let mut heads = desk();

        heads.report([(DP2, "27M2V")], at(0));
        heads.report([(DP2, "27M2V")], at(3_000));
        assert_eq!(
            heads.deadline(),
            Some(at(5_000)),
            "the same report keeps it"
        );
        heads.report([(DP2, "27M2V"), (DP4, "other")], at(4_000));
        assert_eq!(heads.deadline(), Some(at(6_500)), "a connect from 4 s");
        heads.report([(DP2, "27M2V")], at(6_000));

        assert_eq!(heads.deadline(), Some(at(11_000)), "a disconnect from 6 s");
        assert_eq!(heads.settle(at(10_999)), []);
        assert_eq!(heads.settle(at(11_000)), [HeadChange::Removed(DP4)]);
    }

    /// The changes of several heads settle each at its own time, in head order when they
    /// settle together.
    #[test]
    fn heads_settle_each_at_its_time() {
        let mut heads = desk();

        heads.report([(DP4, "VG27"), (HDMI, "AVR")], at(0));

        assert_eq!(heads.deadline(), Some(at(2_500)));
        assert_eq!(heads.settle(at(2_500)), [HeadChange::Added(HDMI, "AVR")]);
        assert_eq!(heads.deadline(), Some(at(5_000)));
        assert_eq!(heads.settle(at(9_000)), [HeadChange::Removed(DP2)]);

        let mut together = desk();
        together.report([(HDMI, "AVR")], at(0));
        assert_eq!(
            together.settle(at(5_000)),
            [
                HeadChange::Removed(DP2),
                HeadChange::Removed(DP4),
                HeadChange::Added(HDMI, "AVR")
            ]
        );
    }

    /// m2-plan 3.25: the disconnect of a head whose output is powered off is held while it
    /// is off (DP deep sleep looks unplugged); powered on again, it waits from then.
    #[test]
    fn a_powered_off_heads_disconnect_is_held_until_it_is_powered_on() {
        let mut heads = desk();
        heads.set_powered(DP4, false, at(0));

        heads.report([(DP2, "27M2V")], at(1_000));
        assert_eq!(heads.deadline(), None, "held");
        assert_eq!(heads.settle(at(600_000)), []);
        heads.set_powered(DP4, true, at(600_000));

        assert_eq!(heads.deadline(), Some(at(605_000)));
        assert_eq!(heads.settle(at(605_000)), [HeadChange::Removed(DP4)]);
    }

    /// A head powered off while its disconnect is pending holds it too; powering off holds
    /// only disconnects, and only that head's.
    #[test]
    fn powering_off_holds_only_that_heads_disconnect() {
        let mut heads = desk();
        heads.report([(HDMI, "AVR")], at(0));
        heads.set_powered(DP4, false, at(1_000));
        heads.set_powered(HDMI, false, at(1_000));

        assert_eq!(
            heads.settle(at(5_000)),
            [HeadChange::Removed(DP2), HeadChange::Added(HDMI, "AVR")]
        );
        assert_eq!(heads.deadline(), None, "DP-4 is held");

        heads.report([(DP4, "VG27"), (HDMI, "AVR")], at(6_000));
        heads.set_powered(DP4, true, at(7_000));
        assert_eq!(heads.deadline(), None, "DP-4 came back: nothing is pending");
        assert_eq!(heads.applied().count(), 2);
    }
}
