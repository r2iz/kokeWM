// SPDX-License-Identifier: GPL-3.0-or-later
//! Ending the processes a command left behind, by their identity: rounds of TERM, a grace,
//! then KILL, over the reaper's own children (R-03).
//!
//! Each child comes as a handle opened while it was an unreaped child of the reaper, and
//! every signal goes through such a handle, never through a number read elsewhere: a number
//! that another process took meanwhile is never signalled.

use std::io;
use std::time::Duration;

/// The signals that end a leftover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// SIGTERM, which the process may handle.
    Term,
    /// SIGKILL.
    Kill,
}

/// The reaper's own children, and the signals they get. Implemented on the process table
/// (`procfs`) and by the tests' fake.
pub(crate) trait Children {
    /// A child, by its identity.
    type Child;

    /// The reaper's children now (the ended ones reaped first).
    fn adopted(&mut self) -> io::Result<Vec<Self::Child>>;

    /// Sends `stop` to `child`, and to its process group when it leads one.
    fn signal(&mut self, child: &Self::Child, stop: Stop) -> io::Result<()>;

    /// Waits up to `limit` for `children` to end: those still running.
    fn wait_for_end(
        &mut self,
        children: Vec<Self::Child>,
        limit: Duration,
    ) -> io::Result<Vec<Self::Child>>;

    /// The child's name for the report.
    fn name(&self, child: &Self::Child) -> String;
}

/// How long the leftovers get.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Patience {
    /// From TERM to KILL.
    pub(crate) grace: Duration,
    /// From KILL to giving up on a process.
    pub(crate) after_kill: Duration,
    /// How many rounds (TERM, grace, KILL): each ends the children the round before
    /// orphaned.
    pub(crate) rounds: usize,
}

/// Whether the leftovers ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// Nothing is left.
    All,
    /// This many were still running when the rounds ran out.
    NotAll(usize),
}

/// Ends the reaper's children: in each round, TERM to each (and its group), KILL after
/// `patience.grace` to those still running, until none is left or the rounds run out. Each
/// step is a line of `report`.
pub(crate) fn end_leftovers<C: Children>(
    children: &mut C,
    patience: Patience,
    report: &mut Vec<String>,
) -> io::Result<Ended> {
    for _ in 0..patience.rounds {
        let left = children.adopted()?;
        if left.is_empty() {
            return Ok(Ended::All);
        }
        for child in &left {
            report.push(format!("{}: TERM", children.name(child)));
            children.signal(child, Stop::Term)?;
        }
        let stubborn = children.wait_for_end(left, patience.grace)?;
        for child in &stubborn {
            report.push(format!("{}: KILL", children.name(child)));
            children.signal(child, Stop::Kill)?;
        }
        children.wait_for_end(stubborn, patience.after_kill)?;
    }
    let left = children.adopted()?;
    for child in &left {
        report.push(format!("{}: still running", children.name(child)));
    }
    Ok(if left.is_empty() {
        Ended::All
    } else {
        Ended::NotAll(left.len())
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const PATIENCE: Patience = Patience {
        grace: Duration::from_secs(2),
        after_kill: Duration::from_secs(5),
        rounds: 4,
    };

    /// A process's identity in the fake: what a pidfd pins, unlike its number.
    type Identity = usize;

    /// Who a fake process is the child of.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Parent {
        /// The reaper (a child subreaper adopts the orphans).
        Reaper,
        /// Another process of the fake.
        Process(Identity),
        /// Something outside the reaper's tree.
        Outside,
    }

    #[derive(Clone, Debug)]
    struct Process {
        pid: u32,
        /// The leader of its process group, by identity.
        group: Identity,
        parent: Parent,
        running: bool,
        /// The weakest stop that ends it; `None`: nothing does (a process stuck in the
        /// kernel).
        ends_on: Option<Stop>,
    }

    /// A process table where numbers come back: `then_spawn` makes a process take a number
    /// once the one that had it ended.
    #[derive(Default)]
    struct FakeTable {
        processes: Vec<Process>,
        signalled: Vec<(Identity, Stop)>,
        /// Spawned once the process of the key ended: (pid, parent).
        then_spawn: BTreeMap<Identity, (u32, Parent)>,
    }

    impl FakeTable {
        fn spawn(
            &mut self,
            pid: u32,
            group: Option<Identity>,
            parent: Parent,
            ends_on: Option<Stop>,
        ) -> Identity {
            let identity = self.processes.len();
            self.processes.push(Process {
                pid,
                group: group.unwrap_or(identity),
                parent,
                running: true,
                ends_on,
            });
            identity
        }

        fn deliver(&mut self, to: Identity, stop: Stop) {
            self.signalled.push((to, stop));
            let process = &self.processes[to];
            let ends = process.running
                && match process.ends_on {
                    Some(Stop::Term) => true,
                    Some(Stop::Kill) => stop == Stop::Kill,
                    None => false,
                };
            if !ends {
                return;
            }
            self.processes[to].running = false;
            for p in &mut self.processes {
                if p.parent == Parent::Process(to) {
                    p.parent = Parent::Reaper;
                }
            }
            if let Some((pid, parent)) = self.then_spawn.remove(&to) {
                self.spawn(pid, None, parent, Some(Stop::Term));
            }
        }

        fn stops_of(&self, identity: Identity) -> Vec<Stop> {
            self.signalled
                .iter()
                .filter(|(i, _)| *i == identity)
                .map(|(_, s)| *s)
                .collect()
        }
    }

    impl Children for FakeTable {
        type Child = Identity;

        fn adopted(&mut self) -> io::Result<Vec<Identity>> {
            Ok((0..self.processes.len())
                .filter(|&i| {
                    self.processes[i].running && self.processes[i].parent == Parent::Reaper
                })
                .collect())
        }

        fn signal(&mut self, child: &Identity, stop: Stop) -> io::Result<()> {
            let leads = self.processes[*child].group == *child;
            self.deliver(*child, stop);
            if leads {
                let members: Vec<Identity> = (0..self.processes.len())
                    .filter(|&i| i != *child && self.processes[i].group == *child)
                    .collect();
                for member in members {
                    self.deliver(member, stop);
                }
            }
            Ok(())
        }

        fn wait_for_end(
            &mut self,
            children: Vec<Identity>,
            _limit: Duration,
        ) -> io::Result<Vec<Identity>> {
            Ok(children
                .into_iter()
                .filter(|&i| self.processes[i].running)
                .collect())
        }

        fn name(&self, child: &Identity) -> String {
            format!("pid={}", self.processes[*child].pid)
        }
    }

    /// R-03: kokewm's client 41 (a group of its own) ended at the TERM, and an unrelated
    /// process took the number 41 and leads a group of it: it gets neither TERM nor KILL,
    /// though a cleanup by numbers would KILL "group 41" after the grace.
    #[test]
    fn a_process_that_took_a_leftovers_number_is_never_signalled() {
        let mut table = FakeTable::default();
        let client = table.spawn(41, None, Parent::Reaper, Some(Stop::Term));
        let member = table.spawn(42, Some(client), Parent::Process(client), Some(Stop::Term));
        table.then_spawn.insert(client, (41, Parent::Outside));

        let mut report = Vec::new();
        let ended = end_leftovers(&mut table, PATIENCE, &mut report).expect("no error");

        assert_eq!(ended, Ended::All, "{report:?}");
        let recycled = table.processes.len() - 1;
        assert_eq!(table.processes[recycled].pid, 41);
        assert!(table.processes[recycled].running, "{report:?}");
        assert_eq!(table.stops_of(recycled), [], "{report:?}");
        assert_eq!(table.stops_of(client), [Stop::Term]);
        assert_eq!(table.stops_of(member), [Stop::Term], "the client's group");
        assert_eq!(report, ["pid=41: TERM"]);
    }

    /// A leftover that handles TERM gets KILL after the grace.
    #[test]
    fn a_leftover_that_outlives_term_gets_kill() {
        let mut table = FakeTable::default();
        let stubborn = table.spawn(50, None, Parent::Reaper, Some(Stop::Kill));

        let mut report = Vec::new();
        let ended = end_leftovers(&mut table, PATIENCE, &mut report).expect("no error");

        assert_eq!(ended, Ended::All);
        assert_eq!(table.stops_of(stubborn), [Stop::Term, Stop::Kill]);
        assert_eq!(report, ["pid=50: TERM", "pid=50: KILL"]);
    }

    /// A leftover's child in a group of its own, which handles TERM, comes to the reaper
    /// when its parent ends, and ends in the next round.
    #[test]
    fn the_orphans_of_a_round_end_in_the_next() {
        let mut table = FakeTable::default();
        let parent = table.spawn(60, None, Parent::Reaper, Some(Stop::Term));
        let child = table.spawn(61, None, Parent::Process(parent), Some(Stop::Kill));

        let mut report = Vec::new();
        let ended = end_leftovers(&mut table, PATIENCE, &mut report).expect("no error");

        assert_eq!(ended, Ended::All);
        assert_eq!(table.stops_of(parent), [Stop::Term]);
        assert_eq!(table.stops_of(child), [Stop::Term, Stop::Kill]);
        assert_eq!(report, ["pid=60: TERM", "pid=61: TERM", "pid=61: KILL"]);
    }

    /// A leftover that not even KILL ends (stuck in the kernel) is reported when the rounds
    /// run out; nothing else is signalled again and again.
    #[test]
    fn the_rounds_end_and_report_what_is_left() {
        let mut table = FakeTable::default();
        let stuck = table.spawn(70, None, Parent::Reaper, None);

        let mut report = Vec::new();
        let ended = end_leftovers(&mut table, PATIENCE, &mut report).expect("no error");

        assert_eq!(ended, Ended::NotAll(1));
        assert_eq!(table.stops_of(stuck).len(), 2 * PATIENCE.rounds);
        assert_eq!(
            report.last().map(String::as_str),
            Some("pid=70: still running")
        );
    }

    /// With nothing left, nothing is signalled or reported.
    #[test]
    fn nothing_left_is_nothing_to_do() {
        let mut table = FakeTable::default();
        let outside = table.spawn(80, None, Parent::Outside, Some(Stop::Term));

        let mut report = Vec::new();
        let ended = end_leftovers(&mut table, PATIENCE, &mut report).expect("no error");

        assert_eq!(ended, Ended::All);
        assert!(report.is_empty());
        assert_eq!(table.stops_of(outside), []);
    }
}
