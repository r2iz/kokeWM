// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows a user's drop is bringing somewhere whose place waits for the window's new
//! size: to an output (a snap zone's part of it, or its maximize), in the group that output
//! showed at the drop, or, for a window dropped before it went back to its own size from a
//! maximize, to wherever that size lands it. Each lasts until the drop's batch applies
//! ([`Arrivals::arrived`]) or something else supersedes it ([`Arrivals::forget`], and, for one
//! to wherever a dropped window lands, a switch of groups: [`Arrivals::end_switched`]). The
//! places kokectl asks for arrive the same way (`app::policy::window_requests`). A newer drop of
//! a window supersedes the older one, whose batch then no longer ends the newer one's arrival
//! (each drop has its own ticket). A window kokectl sends to another output ([`Arrival::Sent`])
//! arrives when its client took the size it has there, however late that is.
//!
//! An arrival to an output also keeps its window shown meanwhile ([`Arrivals::showing`]), until
//! that output switches to another group than the one it arrives in. That ends only the
//! showing, for good: the arrival, and the group the window joins with it, go on.
//!
//! What an arrival means for whether the window shows, and for the group it joins, is
//! `wm::Windows`' and the app's rule.

use std::collections::BTreeMap;

use super::WindowId;
use super::groups::GroupId;
use crate::input::OutputId;

/// Where a drop is bringing a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arrival {
    /// To `output`, in `group`: the one that output showed at the drop.
    On {
        output: OutputId,
        group: Option<GroupId>,
    },
    /// A request sends it to `output`, into `group` (which that output need not show), once the
    /// size its client takes puts it there. Until then it is in the group it was in, and shows
    /// wherever its old size puts it, as long as the output it left, `from`, shows that group.
    Sent {
        output: OutputId,
        group: Option<GroupId>,
        from: Option<OutputId>,
    },
    /// Wherever the place that takes it back to its own size lands it, at the size its
    /// client takes; it left output `from`.
    Landing { from: Option<OutputId> },
    /// Wherever the place a request gave it lands it, at the size its client takes; it was on
    /// output `from`. It joins what that output shows then: no switch of groups ends it.
    Placed { from: Option<OutputId> },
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
    by_window: BTreeMap<WindowId, Entry>,
}

#[derive(Debug)]
struct Entry {
    drop: u64,
    arrival: Arrival,
    /// Whether it keeps its window shown ([`Arrivals::showing`]).
    shows: bool,
}

impl Arrivals {
    /// A drop brings `window` to `arrival`, superseding an earlier drop's arrival of it.
    pub(crate) fn expect(&mut self, window: WindowId, arrival: Arrival) -> ArrivalTicket {
        self.drops += 1;
        let entry = Entry {
            drop: self.drops,
            arrival,
            shows: matches!(arrival, Arrival::On { .. } | Arrival::Sent { .. }),
        };
        self.by_window.insert(window, entry);
        ArrivalTicket {
            window,
            drop: self.drops,
        }
    }

    /// The drop of `ticket` applied its batch: its arrival ends, unless a later drop of the
    /// window superseded it. Returns whether an arrival ended.
    pub(crate) fn arrived(&mut self, ticket: ArrivalTicket) -> bool {
        let ours = self.of(ticket).is_some();
        if ours {
            self.by_window.remove(&ticket.window);
        }
        ours
    }

    /// Where the drop of `ticket` is bringing its window, unless its arrival ended (or a later
    /// drop of the window superseded it).
    pub(crate) fn of(&self, ticket: ArrivalTicket) -> Option<Arrival> {
        (self.by_window.get(&ticket.window))
            .filter(|entry| entry.drop == ticket.drop)
            .map(|entry| entry.arrival)
    }

    /// The arrival of `window` under way, if any.
    pub(crate) fn of_window(&self, window: WindowId) -> Option<Arrival> {
        self.by_window.get(&window).map(|entry| entry.arrival)
    }

    /// Outputs switched their groups (`switched`: whether any did): the arrivals to an output
    /// that no longer shows the group they arrive in stop keeping their windows shown (a
    /// switch back does not make them keep them shown again), and those to wherever a window
    /// lands end, if any output switched.
    pub(crate) fn end_switched(
        &mut self,
        switched: bool,
        shown_on: impl Fn(OutputId) -> Option<GroupId>,
    ) {
        self.by_window.retain(|_, entry| match entry.arrival {
            Arrival::On { output, group } => {
                entry.shows &= shown_on(output) == group;
                true
            }
            Arrival::Landing { .. } => !switched,
            Arrival::Sent { .. } | Arrival::Placed { .. } => true,
        });
    }

    /// Window `window`'s arrival ends without its drop's batch (it unmapped, was dragged
    /// again, or was put in another group explicitly). Returns whether it had one.
    pub(crate) fn forget(&mut self, window: WindowId) -> bool {
        self.by_window.remove(&window).is_some()
    }

    /// The arrival of `window` that keeps it shown, if one does: one to an output whose
    /// group did not switch since the drop, or a request's send.
    pub(crate) fn showing(&self, window: WindowId) -> Option<Arrival> {
        (self.by_window.get(&window))
            .filter(|entry| entry.shows)
            .map(|entry| entry.arrival)
    }
}

#[cfg(test)]
mod tests {
    use super::{Arrival, Arrivals};
    use crate::input::OutputId;
    use crate::wm::WindowRegistry;
    use crate::wm::groups::GroupId;

    fn to(output: u32, group: u32) -> Arrival {
        Arrival::On {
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
            arrivals.of(first),
            Some(to(1, 1)),
            "b's drop does not take a's place"
        );

        let again = arrivals.expect(a, to(2, 2));
        assert!(!arrivals.arrived(first), "superseded");
        assert_eq!(arrivals.of(first), None, "superseded");
        assert_eq!(arrivals.of(again), Some(to(2, 2)));
        assert!(arrivals.arrived(again));
        assert_eq!(arrivals.of(again), None);
        assert_eq!(arrivals.showing(a), None);
        assert!(!arrivals.arrived(again), "once");

        assert!(arrivals.forget(b));
        assert!(!arrivals.arrived(other));
        assert!(!arrivals.forget(b));
    }

    #[test]
    fn a_switch_ends_the_showing_of_an_arrival_to_its_output_and_a_landing() {
        let mut registry = WindowRegistry::new();
        let (a, b, c) = (
            registry.insert(()),
            registry.insert(()),
            registry.insert(()),
        );
        let mut arrivals = Arrivals::default();
        let landing = Arrival::Landing {
            from: Some(OutputId(2)),
        };
        let tickets = [
            arrivals.expect(a, to(1, 1)),
            arrivals.expect(b, to(2, 2)),
            arrivals.expect(c, landing),
        ];
        let shown = |output: OutputId| Some(GroupId(output.0));
        let of = |arrivals: &Arrivals| tickets.map(|ticket| arrivals.of(ticket));
        let showing = |arrivals: &Arrivals| [a, b, c].map(|window| arrivals.showing(window));
        assert_eq!(showing(&arrivals), [Some(to(1, 1)), Some(to(2, 2)), None]);

        arrivals.end_switched(false, shown);
        assert_eq!(
            of(&arrivals),
            [Some(to(1, 1)), Some(to(2, 2)), Some(landing)],
            "nothing switched"
        );
        assert_eq!(showing(&arrivals), [Some(to(1, 1)), Some(to(2, 2)), None]);

        let switched = |output: OutputId| {
            (output == OutputId(1))
                .then_some(GroupId(3))
                .or(shown(output))
        };
        arrivals.end_switched(true, switched);
        assert_eq!(
            of(&arrivals),
            [Some(to(1, 1)), Some(to(2, 2)), None],
            "the arrival to output 1 goes on; the landing ended"
        );
        assert_eq!(showing(&arrivals), [None, Some(to(2, 2)), None]);

        arrivals.end_switched(true, shown);
        assert_eq!(
            showing(&arrivals),
            [None, Some(to(2, 2)), None],
            "a switch back does not show it again"
        );
    }
}
