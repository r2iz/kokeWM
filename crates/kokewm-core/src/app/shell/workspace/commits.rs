// SPDX-License-Identifier: GPL-3.0-or-later
//! The commits of ext-workspace's activates (m6-plan 3 の 16, 12 の 28; ADR-030 decision 14):
//! a manager's `activate`s wait for its `commit`, which makes them one bundle; the bundle
//! asks the policy one switch for each output, and applies the answers together once every
//! one is in.
//!
//! - An activate does nothing until its manager commits. Of a commit's activates, each
//!   output keeps its last one (of the workspaces in its group at the commit: one in no group
//!   cannot be activated); the bundle's outputs are in the order their first activate came.
//! - Each output asks the policy (`Request::ActivateGroup { cause: ExtWorkspace }`: an
//!   [`Ask`]). Once every output is answered or dropped, the bundle settles: its answers, with
//!   what the policy decided along them, apply in the bundle's order of outputs to one world,
//!   whatever order they came in, and the change is told once ([`Commits::settle`]).
//! - An output's switch is dropped when a later bundle (of any manager) asks for the same
//!   output, and when its workspace leaves the output's group (or goes) before the bundle
//!   settles ([`Commits::follow`]). An answer to a dropped switch is handed back, to be dropped
//!   (`AnswerDropped`).
//! - While the session is locked, a commit is held without asking, and no bundle settles;
//!   the unlock asks for the held ones ([`Commits::unlock`]), and the answered ones settle at
//!   the next [`Commits::settle`] (the caller's, after the unlock). A manager's commit
//!   while locked replaces its bundles that wait (their answers are dropped). A commit with
//!   no activate to ask for changes nothing.
//!
//! kokectl's `workspace activate` (m6-plan I4) commits the same way, as one more committer
//! ([`Committer::Kokectl`]): its activate and commit at once, its bundles dropped and held by
//! the same rules as a manager's.
//!
//! What applies an answer is the caller's: `A` is what it keeps of one (the answer and what
//! was decided along it, or the stand-in's answer when the policy was late or away).

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use super::Model;
use crate::input::OutputId;
use crate::wm::groups::GroupId;

// A client's bound `ext_workspace_manager_v1` (each bind its own): the protocol numbers them.
pub(crate) use crate::protocols::workspace::ManagerId;

/// Who activates workspaces and commits them: a bound manager, or kokectl (its own committer:
/// none of its activates waits for a manager's commit, nor a manager's for its).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Committer {
    Manager(ManagerId),
    Kokectl,
}

impl From<ManagerId> for Committer {
    fn from(manager: ManagerId) -> Self {
        Self::Manager(manager)
    }
}

/// One commit's bundle of activates.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct BundleId(u64);

/// A switch to ask the policy for: output `output` to show group `group`. Its answer goes to
/// [`Commits::answer`] with `bundle` and `output`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) bundle: BundleId,
    pub(crate) output: OutputId,
    pub(crate) group: GroupId,
}

/// An answered switch of a bundle that settled, to apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step<A> {
    pub(crate) output: OutputId,
    pub(crate) group: GroupId,
    pub(crate) answer: A,
}

/// What a commit did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Committed<A> {
    /// The switches to ask for now (none while the session is locked).
    pub(crate) asks: Vec<Ask>,
    /// The answers of the switches it dropped, to be dropped.
    pub(crate) dropped: Vec<A>,
}

/// The activates waiting for their managers' commits and the bundles waiting to settle (see
/// the module documentation).
#[derive(Debug)]
pub(crate) struct Commits<A> {
    next: u64,
    /// Each committer's activates since its last commit, in the order they came.
    activates: BTreeMap<Committer, Vec<GroupId>>,
    /// In the order of their commits.
    bundles: Vec<Bundle<A>>,
    locked: bool,
}

#[derive(Debug)]
struct Bundle<A> {
    id: BundleId,
    committer: Committer,
    /// Committed while the session was locked, and not asked yet.
    held: bool,
    /// One for each output, in the order of its first activate.
    switches: Vec<Switch<A>>,
}

#[derive(Debug)]
struct Switch<A> {
    output: OutputId,
    group: GroupId,
    answer: Slot<A>,
}

#[derive(Debug)]
enum Slot<A> {
    Waiting,
    Answered(A),
    Dropped,
}

impl<A> Switch<A> {
    /// Drops the switch: the answer it had, if any.
    fn drop_answer(&mut self) -> Option<A> {
        match std::mem::replace(&mut self.answer, Slot::Dropped) {
            Slot::Answered(answer) => Some(answer),
            Slot::Waiting | Slot::Dropped => None,
        }
    }
}

impl<A> Bundle<A> {
    fn asks(&self) -> impl Iterator<Item = Ask> + '_ {
        self.switches
            .iter()
            .filter(|s| matches!(s.answer, Slot::Waiting))
            .map(|s| Ask {
                bundle: self.id,
                output: s.output,
                group: s.group,
            })
    }

    fn is_settled(&self) -> bool {
        !self.held
            && self
                .switches
                .iter()
                .all(|s| !matches!(s.answer, Slot::Waiting))
    }
}

impl<A> Default for Commits<A> {
    fn default() -> Self {
        Self {
            next: 0,
            activates: BTreeMap::new(),
            bundles: Vec::new(),
            locked: false,
        }
    }
}

impl<A> Commits<A> {
    /// Whether any committed bundles are waiting to follow or settle.
    pub(crate) fn has_bundles(&self) -> bool {
        !self.bundles.is_empty()
    }

    /// `by` asks to activate `workspace` at its next commit.
    pub(crate) fn activate(&mut self, by: impl Into<Committer>, workspace: GroupId) {
        self.activates.entry(by.into()).or_default().push(workspace);
    }

    /// The client destroyed manager `manager`'s handle of `workspace`: its activates not yet
    /// committed are forgotten (the committed ones go on).
    pub(crate) fn forget_activate(&mut self, manager: ManagerId, workspace: GroupId) {
        if let Some(activates) = self.activates.get_mut(&Committer::Manager(manager)) {
            activates.retain(|&w| w != workspace);
        }
    }

    /// Manager `manager` stopped or went: its activates not yet committed are forgotten (its
    /// bundles still settle).
    pub(crate) fn forget_manager(&mut self, manager: ManagerId) {
        self.activates.remove(&Committer::Manager(manager));
    }

    /// `by` commits, with the workspaces as `model` has them.
    pub(crate) fn commit(&mut self, by: impl Into<Committer>, model: &Model) -> Committed<A> {
        let committer = by.into();
        let mut switches: Vec<Switch<A>> = Vec::new();
        for workspace in self.activates.remove(&committer).unwrap_or_default() {
            let Some(output) = model.workspace(workspace).and_then(|w| w.group) else {
                continue;
            };
            match switches.iter_mut().find(|s| s.output == output) {
                Some(switch) => switch.group = workspace,
                None => switches.push(Switch {
                    output,
                    group: workspace,
                    answer: Slot::Waiting,
                }),
            }
        }
        let mut dropped = Vec::new();
        if switches.is_empty() {
            return Committed {
                asks: Vec::new(),
                dropped,
            };
        }
        if self.locked {
            let (replaced, kept) = std::mem::take(&mut self.bundles)
                .into_iter()
                .partition(|b: &Bundle<A>| b.committer == committer);
            self.bundles = kept;
            dropped.extend(
                replaced
                    .into_iter()
                    .flat_map(|b| b.switches)
                    .filter_map(|mut s| s.drop_answer()),
            );
        }
        for earlier in self.bundles.iter_mut().flat_map(|b| &mut b.switches) {
            if switches.iter().any(|s| s.output == earlier.output) {
                dropped.extend(earlier.drop_answer());
            }
        }
        let bundle = Bundle {
            id: BundleId(self.next),
            committer,
            held: self.locked,
            switches,
        };
        self.next += 1;
        let asks = if bundle.held {
            Vec::new()
        } else {
            bundle.asks().collect()
        };
        self.bundles.push(bundle);
        Committed { asks, dropped }
    }

    /// The policy answered the switch of `output` in `bundle`: kept for the bundle, or handed
    /// back to be dropped (a switch dropped, or of no bundle waiting).
    pub(crate) fn answer(&mut self, bundle: BundleId, output: OutputId, answer: A) -> Option<A> {
        let switch = self
            .bundles
            .iter_mut()
            .filter(|b| b.id == bundle && !b.held)
            .flat_map(|b| &mut b.switches)
            .find(|s| s.output == output && matches!(s.answer, Slot::Waiting));
        match switch {
            Some(switch) => {
                switch.answer = Slot::Answered(answer);
                None
            }
            None => Some(answer),
        }
    }

    /// The workspaces are as `model` has them now: the switches whose workspace left its
    /// output's group are dropped, and the answers they had are handed back to be dropped.
    pub(crate) fn follow(&mut self, model: &Model) -> Vec<A> {
        self.bundles
            .iter_mut()
            .flat_map(|b| &mut b.switches)
            .filter(|s| !matches!(s.answer, Slot::Dropped))
            .filter(|s| model.workspace(s.group).and_then(|w| w.group) != Some(s.output))
            .filter_map(Switch::drop_answer)
            .collect()
    }

    /// The session locked.
    pub(crate) fn lock(&mut self) {
        self.locked = true;
    }

    /// The session unlocked: the switches of the bundles held meanwhile, to ask for now.
    pub(crate) fn unlock(&mut self) -> Vec<Ask> {
        self.locked = false;
        let mut asks = Vec::new();
        for bundle in self.bundles.iter_mut().filter(|b| b.held) {
            bundle.held = false;
            asks.extend(bundle.asks());
        }
        asks
    }

    /// The answered switches of the bundles that settled (every switch answered or dropped,
    /// and the session unlocked), in the bundles' order and each bundle's order of outputs:
    /// to apply to one world in this order, then tell the change once.
    pub(crate) fn settle(&mut self) -> Vec<Step<A>> {
        if self.locked {
            return Vec::new();
        }
        let (settled, waiting) = std::mem::take(&mut self.bundles)
            .into_iter()
            .partition(Bundle::is_settled);
        self.bundles = waiting;
        settled
            .into_iter()
            .flat_map(|b: Bundle<A>| b.switches)
            .filter_map(|s| match s.answer {
                Slot::Answered(answer) => Some(Step {
                    output: s.output,
                    group: s.group,
                    answer,
                }),
                Slot::Waiting | Slot::Dropped => None,
            })
            .collect()
    }
}
