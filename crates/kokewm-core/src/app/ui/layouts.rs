// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a decoration's layout runs and how a result finds its request (m6-plan 4.11 the
//! loop's layout row, 4.12 the CP-M6-1 note (3); the user's answer of 2026-10-23, J-3648):
//! a tree that lays out up to `koke_ui::limits::SYNC_LAYOUT_NODES` nodes at a cost of up to
//! `koke_ui::limits::SYNC_LAYOUT_COST` (`koke_ui::LayoutInput::place`; J-4253's safety net
//! for deep trees) is laid out in the loop, within [`MAX_LOOP_LAYOUTS`] and the layouts'
//! share of the loop's UI clock ([`LOOP_LAYOUT_TIME`]: `app::ui::ui_clock`); another on the
//! layout worker, through [`LayoutRunner`], whose result is installed within the installs'
//! share ([`INSTALL_SHARE`]) only when its [`LayoutToken`] is the one its window's lane
//! waits for.
//!
//! | Token part | Changes when |
//! |---|---|
//! | `generation` | the window maps (again): a result of an unmapped window, or of its earlier mapping, finds no lane |
//! | `lane` | the revision now (`Lane::Now`) and the one a configure waits on (`Lane::Configured`) wait for layouts of their own |
//! | `request` | any input of the layout changes (the declaration and its revision, the window's size, its atoms and `present`, the pointer's nodes, the facts): only the newest request's result is taken |
//!
//! A tree too large for the loop is never selected, laid out, scened or hit-tabled in it
//! (m7-plan C16-1, C16-4, CX1-9; before, J-4102 laid it out there): the loop counts it against
//! the budget and knows where it is built from its `present` markers alone
//! (`koke_ui::presence`), and the worker builds it whole ([`job`]), keeping the lane's
//! selection; a worker that refuses a request (its queue is full) is asked again next loop,
//! and with no worker running ([`LayoutRunner::running`]) the window draws the emergency frame.
//! What the worker keeps of a lane is let go by a release sent in order with the lane's
//! requests (the window draws no tree, the budget refused it) and forgotten by a cancel at the
//! window's end. What the loop lets go of a large tree (a result it does not install, the
//! revisions it released: `revision::DeferredDrops`) is dropped where the results are built
//! ([`LayoutRunner::discard`], [`LayoutRunner::let_go`]).

use std::time::Duration;

use koke_ui::{LayoutDone, LayoutWorkerError};

use self::job::{BuiltRevision, RevisionJob};

use crate::app::ui::text_cache::measure::MeasureEpoch;
use crate::wm::WindowId;

/// The most layouts a loop does (m6-plan 4.11; inferred).
pub(crate) const MAX_LOOP_LAYOUTS: usize = 64;
/// The layouts' share of the loop's UI clock: a loop starts no layout once the clock reads
/// it (m6-plan 4.11, m7-plan 4.11; inferred).
pub(crate) const LOOP_LAYOUT_TIME: Duration = Duration::from_micros(500);
/// The installs' share of the loop's UI clock, which they take first: a loop installs no
/// more of the worker's results once the clock reads it (m7-plan C16-1, J-5426's 300 µs;
/// inferred).
pub(crate) const INSTALL_SHARE: Duration = Duration::from_micros(300);

/// A window's two revisions that wait for layouts.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Lane {
    /// The one the draw and hit paths read: published once laid.
    Now,
    /// The one a configure waits on: published once laid and the configure committed.
    Configured,
}

/// Which request of which mapping of a window a layout is for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LayoutToken {
    /// The window's mapping.
    pub(crate) generation: u64,
    /// Its lane.
    pub(crate) lane: Lane,
    /// The request's number, increasing within the mapping.
    pub(crate) request: u64,
}

/// What the layout worker keys its requests on: a window's lane in one mapping (a newer
/// request of it replaces the one waiting).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct EntityKey {
    /// The window.
    pub(crate) window: WindowId,
    /// Its mapping.
    pub(crate) generation: u64,
    /// Its lane.
    pub(crate) lane: Lane,
}

impl EntityKey {
    /// The token of a result of `request` for this key.
    pub(crate) fn token(self, request: u64) -> LayoutToken {
        LayoutToken {
            generation: self.generation,
            lane: self.lane,
            request,
        }
    }
}

/// What builds the trees too large for the loop (the layout worker, [`worker`]; a fake in
/// tests).
pub(crate) trait LayoutRunner {
    /// Builds `job` for `key`'s `request`, in place of a request of `key` that waits.
    fn request(
        &self,
        key: EntityKey,
        request: u64,
        job: RevisionJob,
    ) -> Result<(), LayoutWorkerError>;
    /// Lets go of what it keeps of `key` (its selections), after the requests of `key` sent
    /// before and before those sent after.
    fn release(&self, key: &EntityKey);
    /// Forgets `key`: its requests, its results and what it keeps of it.
    fn cancel(&self, key: &EntityKey);
    /// The decorations built since the last poll; never blocks.
    fn poll(&self) -> Vec<LayoutDone<EntityKey, BuiltRevision>>;
    /// Drops `done`, a result the loop does not install, where the results are built (off the
    /// loop).
    fn discard(&self, done: LayoutDone<EntityKey, BuiltRevision>) {
        drop(done);
    }
    /// Drops `garbage`, what the loop lets go of (a decoration it does not install, the
    /// revisions it released), where the results are built (off the loop).
    fn let_go(&self, garbage: Box<dyn Send>) {
        drop(garbage);
    }
    /// The epoch of the main loop's measures its builds measure as from now on (none: it
    /// keeps no copy of them; a result of an older epoch that estimated runs may have been
    /// measured before their shapes came).
    fn measure_epoch(&self) -> Option<MeasureEpoch> {
        None
    }
    /// Whether it builds at all (a worker that could not start does not: the trees it would
    /// build draw the emergency frame).
    fn running(&self) -> bool {
        true
    }
}

pub(crate) mod job;
pub(crate) mod worker;

#[cfg(test)]
mod tests;
