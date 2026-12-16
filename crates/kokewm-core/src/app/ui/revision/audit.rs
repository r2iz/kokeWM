// SPDX-License-Identifier: GPL-3.0-or-later
//! The tests' record of the decorations' work across threads (m7-plan C16-6): an audit begun on
//! a test's thread (the main loop's) counts the selections, layouts, scenes at rest, hit tables,
//! draw-time scenes and publications' retargets made, and the revisions made and dropped, by
//! that thread and by the layout jobs made on it, wherever they run (the layout worker's thread).
//!
//! | Who carries the audit | |
//! |---|---|
//! | the audit's thread | this module's thread-local ([`current`]) |
//! | a layout job | the handle of the thread that made it (`layouts::job::RevisionJob`), counted on the thread that runs it |
//! | a revision's parts | the handle of the thread that made it: their drop is counted on the thread it happens on |
//! | a tree a holder keeps (`revision::HeldTree`) | the handle of the thread that held it: a large tree's last drop through it is counted on the thread it happens on |
//!
//! An audit can also end the layout worker's thread: the next job made on its thread panics
//! where it runs (`RevisionAudit::end_the_worker_s_next_job`; L2-1), as a crash of the worker
//! would.
//!
//! "On the loop" is the audit's own thread; any other is the worker's. Where a tree is built is
//! what `koke_ui::presence` says of it (its [`On::Worker`] trees are never built on the loop).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use koke_ui::{Combination, Place, Tree};

/// A piece of the decorations' work.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Work {
    /// A selection made anew (not a kept one).
    Selection,
    /// A layout.
    Layout,
    /// A scene at rest (a revision's).
    Scene,
    /// A hit table.
    Hits,
    /// A scene with draw-time motion (`UiSceneRevision::scene_with`: the draw path's, while a
    /// decoration moves; m7-plan 4.11 leaves it to E2).
    MotionScene,
    /// What a publication moves worked out from the looks of two revisions (its retargets and
    /// FLIP's boxes: `playback::Prepared`; J-5922).
    Retarget,
}

impl Work {
    /// What building a revision at rest makes.
    pub(crate) const BUILT: [Work; 4] = [Work::Selection, Work::Layout, Work::Scene, Work::Hits];
}

/// A side: the main loop's, or the layout worker's.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum On {
    /// The audit's own thread.
    Loop,
    /// Another thread.
    Worker,
}

impl On {
    /// Where `tree` in `combination` is built.
    fn placed(tree: &Tree, combination: Combination) -> Self {
        match koke_ui::presence(tree, combination).place {
            Place::Worker => On::Worker,
            Place::Frame => On::Loop,
        }
    }
}

/// One audit's counts, shared by the threads that report to it.
struct Record {
    owner: ThreadId,
    work: Mutex<BTreeMap<(Work, On, On), usize>>,
    made: AtomicUsize,
    dropped: [AtomicUsize; 2],
    large_trees: [AtomicUsize; 2],
    /// The next layout job of the audit's thread ends the worker's thread.
    end_next_job: AtomicBool,
}

/// A thread's way to an audit's counts; cheap to clone, `Send`.
#[derive(Clone)]
pub(crate) struct Handle(Arc<Record>);

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("audit::Handle")
    }
}

thread_local! {
    static CURRENT: RefCell<Option<Handle>> = const { RefCell::new(None) };
}

/// Starts an audit owned by this thread.
///
/// # Panics
/// If an audit already runs on this thread.
pub(super) fn begin() -> Handle {
    let handle = Handle(Arc::new(Record {
        owner: std::thread::current().id(),
        work: Mutex::new(BTreeMap::new()),
        made: AtomicUsize::new(0),
        dropped: [AtomicUsize::new(0), AtomicUsize::new(0)],
        large_trees: [AtomicUsize::new(0), AtomicUsize::new(0)],
        end_next_job: AtomicBool::new(false),
    }));
    CURRENT.with_borrow_mut(|current| {
        assert!(current.is_none(), "an audit runs on this thread already");
        *current = Some(handle.clone());
    });
    handle
}

/// Ends this thread's audit (what still reports to it counts on, unread).
pub(super) fn end() {
    CURRENT.with_borrow_mut(|current| *current = None);
}

/// This thread's audit, if one runs.
pub(crate) fn current() -> Option<Handle> {
    CURRENT
        .try_with(|current| current.borrow().clone())
        .ok()
        .flatten()
}

impl Handle {
    fn on(&self) -> On {
        if std::thread::current().id() == self.0.owner {
            On::Loop
        } else {
            On::Worker
        }
    }

    /// `work` was done here for `tree` in `combination`.
    pub(crate) fn did(&self, work: Work, tree: &Tree, combination: Combination) {
        let key = (work, self.on(), On::placed(tree, combination));
        let mut counts = self
            .0
            .work
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *counts.entry(key).or_default() += 1;
    }

    /// The next layout job made on the audit's thread ends the thread that runs it.
    pub(super) fn end_next_job(&self) {
        self.0.end_next_job.store(true, Ordering::SeqCst);
    }

    /// Whether the job asking ends its thread (once: [`Self::end_next_job`]).
    pub(crate) fn takes_the_end(&self) -> bool {
        self.0.end_next_job.swap(false, Ordering::SeqCst)
    }

    pub(super) fn made_revision(&self) {
        self.0.made.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn dropped_revision(&self) {
        self.0.dropped[self.on() as usize].fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn dropped_large_tree(&self) {
        self.0.large_trees[self.on() as usize].fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn large_trees_dropped(&self, on: On) -> usize {
        self.0.large_trees[on as usize].load(Ordering::Relaxed)
    }

    pub(super) fn made(&self) -> usize {
        self.0.made.load(Ordering::Relaxed)
    }

    pub(super) fn dropped(&self, on: On) -> usize {
        self.0.dropped[on as usize].load(Ordering::Relaxed)
    }

    pub(super) fn live(&self) -> usize {
        self.made()
            .saturating_sub(self.dropped(On::Loop) + self.dropped(On::Worker))
    }

    pub(super) fn count(&self, work: Work, on: On, placed: On) -> usize {
        self.0
            .work
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(work, on, placed))
            .copied()
            .unwrap_or(0)
    }
}
