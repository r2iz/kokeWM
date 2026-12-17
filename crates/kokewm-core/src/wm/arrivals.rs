// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows a user's drop is bringing to an output (a snap zone's part of it, or its
//! maximize) whose place waits for the window's new size: each with the output and the group
//! it arrives in, until the drop's batch applies ([`Arrivals::arrived`]) or something else
//! supersedes it ([`Arrivals::forget`]). A newer drop of a window supersedes the older one,
//! whose batch then no longer ends the newer one's arrival (each drop has its own ticket).
//!
//! What an arrival means for whether the window shows is `wm::Windows`' rule.

use std::collections::BTreeMap;

use super::WindowId;
use super::groups::GroupId;
use crate::input::OutputId;

/// Where a drop is bringing a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Arrival {
    /// The output the drop's place puts it on.
    pub(crate) output: OutputId,
    /// The group it is in when it gets there: the one that output showed at the drop.
    pub(crate) group: Option<GroupId>,
}

/// One drop's claim on its window's arrival: the drop's batch hands it back once it applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArrivalTicket {
    window: WindowId,
    drop: u64,
}

impl ArrivalTicket {
    /// The window the drop brings.
    pub(crate) fn window(&self) -> WindowId {
        self.window
    }
}

/// The arrivals under way, at most one per window (its latest drop's).
#[derive(Debug, Default)]
pub(crate) struct Arrivals {
    drops: u64,
    by_window: BTreeMap<WindowId, (u64, Arrival)>,
}

impl Arrivals {
    /// A drop brings `window` to `arrival`, superseding an earlier drop's arrival of it.
    pub(crate) fn expect(&mut self, window: WindowId, arrival: Arrival) -> ArrivalTicket {
        self.drops += 1;
        self.by_window.insert(window, (self.drops, arrival));
        ArrivalTicket {
            window,
            drop: self.drops,
        }
    }

    /// The drop of `ticket` applied its batch: its arrival ends, unless a later drop of the
    /// window superseded it. Returns whether an arrival ended.
    pub(crate) fn arrived(&mut self, ticket: ArrivalTicket) -> bool {
        let ours = self
            .by_window
            .get(&ticket.window)
            .is_some_and(|&(drop, _)| drop == ticket.drop);
        if ours {
            self.by_window.remove(&ticket.window);
        }
        ours
    }

    /// The arrivals whose output switched to another group than the one they arrive in end:
    /// a switch back does not bring them back.
    pub(crate) fn end_switched(&mut self, shown_on: impl Fn(OutputId) -> Option<GroupId>) {
        self.by_window
            .retain(|_, (_, arrival)| shown_on(arrival.output) == arrival.group);
    }

    /// Window `window`'s arrival ends without its drop's batch (it unmapped, was dragged
    /// again, or was put in another group explicitly). Returns whether it had one.
    pub(crate) fn forget(&mut self, window: WindowId) -> bool {
        self.by_window.remove(&window).is_some()
    }

    /// Where a drop is bringing `window`, if one is.
    pub(crate) fn get(&self, window: WindowId) -> Option<Arrival> {
        self.by_window.get(&window).map(|&(_, arrival)| arrival)
    }
}

#[cfg(test)]
mod tests {
    use super::{Arrival, Arrivals};
    use crate::input::OutputId;
    use crate::wm::WindowRegistry;
    use crate::wm::groups::GroupId;

    fn to(output: u32, group: u32) -> Arrival {
        Arrival {
            output: OutputId(output),
            group: Some(GroupId(group)),
        }
    }

    #[test]
    fn each_window_arrives_by_its_latest_drop() {
        let mut registry = WindowRegistry::new();
        let (a, b) = (registry.insert(()), registry.insert(()));
        let mut arrivals = Arrivals::default();
        let first = arrivals.expect(a, to(1, 1));
        let other = arrivals.expect(b, to(2, 2));
        assert_eq!(
            arrivals.get(a),
            Some(to(1, 1)),
            "b's drop does not take a's place"
        );

        let again = arrivals.expect(a, to(2, 2));
        assert!(!arrivals.arrived(first), "superseded");
        assert_eq!(arrivals.get(a), Some(to(2, 2)));
        assert!(arrivals.arrived(again));
        assert_eq!(arrivals.get(a), None);
        assert!(!arrivals.arrived(again), "once");

        assert!(arrivals.forget(b));
        assert!(!arrivals.arrived(other));
        assert!(!arrivals.forget(b));
    }
}
