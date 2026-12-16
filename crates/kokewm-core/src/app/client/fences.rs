// SPDX-License-Identifier: GPL-3.0-or-later
//! A client's waits for the fences of its dmabufs, and the count of the commits the client
//! makes while one lasts. A wait for a buffer's implicit fence is shared by every commit of
//! that buffer while it lasts (at most one per buffer); a wait for a commit's acquire point
//! (explicit sync) is that commit's own.
//!
//! Smithay checks a client's whole queue of held transactions on every commit and every
//! release, so the transactions held behind a wait are bounded. Smithay holds a transaction
//! back only behind an earlier held one that shares a surface with it. A commit's
//! transaction holds its surface and, unless that is a synchronized subsurface, the trees of
//! its synchronized children, whose states it takes along (Smithay's `commit`). So a wait
//! holds the surfaces of each commit that shares it (the one that began it, and later
//! commits of its buffer), and a later commit whose surfaces meet those is held behind it
//! and adds its own, as Smithay's dependency grows (G1c-sync-5). Such held surfaces may
//! queue [`MAX_TREE_COMMITS_WHILE_WAITING`] commits after the wait began, while commits that
//! meet none of them apply at once: another window's, or a parent's while only its
//! desynchronized subsurface waits. A subsurface orphaned (its wl_subsurface destroyed) or
//! made the subsurface of another parent keeps the surfaces its earlier commits held, so its
//! later commits still count (judgment-log 135, F6). A synchronized subsurface's commit
//! queues no transaction (it applies with its parent's), so it does not count against the
//! surfaces held; but until the parent commits it holds its blocker and the fds of any wait
//! it began, which are the client's. So all the client's commits after its oldest pending
//! wait began are bounded too, by [`MAX_CLIENT_COMMITS_WHILE_WAITING`]. Both counts start at
//! a wait, so they slide as waits end, and a client that always has some fence pending (a
//! GPU-bound client without vsync) stays within them. The states a synchronized subsurface
//! queues until its parent commits are bounded apart, with or without a wait
//! (`app::implicit_sync`'s `MAX_SYNCHRONIZED_QUEUE`).
//!
//! Surfaces are told apart by their objects, as Smithay's queue does in effect: it holds a
//! transaction behind an earlier one only through surfaces that are alive, and a surface
//! whose protocol id a new one took is not. A wait holds anything only while a surface whose
//! commit waits for it lives (nothing of a destroyed surface applies): once none does, the
//! wait ends before its fence, and its loop source goes with it ([`PendingFences::end_unheld`],
//! W8-R1#2; the loop owner does not register the source of one that ended before its source
//! was registered, [`PendingFences::has`]: CUDK-1 and CP2R-C1), so the counts above slide
//! then too.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use calloop::RegistrationToken;
use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};
use smithay::reexports::wayland_server::backend::ObjectId;

/// The most commits the surfaces a wait for a dmabuf fence holds (a surface tree, as
/// Smithay's queue tells them apart) may queue after the wait began, while it lasts. A real
/// client's surface stays within its swapchain depth.
pub(crate) const MAX_TREE_COMMITS_WHILE_WAITING: u64 = 32;

/// The most commits a client may make in all its surface trees after one of its commits
/// began waiting for a dmabuf fence, while that wait lasts: enough for other windows to
/// animate at a high refresh rate for seconds.
pub(crate) const MAX_CLIENT_COMMITS_WHILE_WAITING: u64 = 1024;

/// The release flag of one wait: set once the fence has signalled, read by the blockers of
/// every commit that waits for it.
pub(crate) type ReleaseFlag = Arc<AtomicBool>;

/// A client made more commits while one waited than a limit allows.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TooManyCommitsWhileWaiting {
    #[error(
        "more than {MAX_TREE_COMMITS_WHILE_WAITING} commits in a surface tree while one of its commits waits for a dmabuf fence"
    )]
    InTree,
    #[error(
        "more than {MAX_CLIENT_COMMITS_WHILE_WAITING} commits while one waits for a dmabuf fence"
    )]
    InClient,
}

/// The pending fence waits of one client, oldest first, and the numbering of its commits.
#[derive(Debug, Default)]
pub(crate) struct PendingFences {
    waits: Vec<PendingWait>,
    commits: u64,
}

#[derive(Debug)]
struct PendingWait {
    /// The buffer whose implicit fence the wait is for; `None` for an acquire point.
    buffer: Option<WeakDmabuf>,
    release: ReleaseFlag,
    /// The number of the client's commit that began the wait.
    since: u64,
    /// The surfaces whose commits the wait holds, one tree for each commit that shared it.
    trees: Vec<HeldTree>,
    /// The surfaces whose commits wait for it: that which began it, and those that shared it.
    waiting: HashSet<ObjectId>,
    /// The loop's registration of its source, once made.
    source: Option<RegistrationToken>,
}

/// The surfaces of a commit that shares a wait, and of the commits held behind it since.
#[derive(Debug)]
struct HeldTree {
    surfaces: HashSet<ObjectId>,
    /// The commits that queued a transaction on these surfaces since the wait was shared.
    commits: u64,
}

impl PendingFences {
    /// Counts a commit that queues a transaction on `surfaces`: against each wait that holds
    /// one of them, whose held surfaces then take all of them. Fails when a limit is passed.
    pub(crate) fn count_commit(
        &mut self,
        surfaces: &[ObjectId],
    ) -> Result<(), TooManyCommitsWhileWaiting> {
        self.commits += 1;
        let mut in_tree = 0;
        for held in self.waits.iter_mut().flat_map(|w| &mut w.trees) {
            if held.takes_along(surfaces) {
                held.commits += 1;
                in_tree = in_tree.max(held.commits);
            }
        }
        if in_tree > MAX_TREE_COMMITS_WHILE_WAITING {
            return Err(TooManyCommitsWhileWaiting::InTree);
        }
        self.within_client_limit()
    }

    /// Counts a synchronized subsurface's commit, which queues no transaction: against the
    /// client's limit only. Fails when that limit is passed.
    pub(crate) fn count_synchronized_commit(&mut self) -> Result<(), TooManyCommitsWhileWaiting> {
        self.commits += 1;
        self.within_client_limit()
    }

    /// Whether the client's commits since its oldest pending wait began are within its limit.
    fn within_client_limit(&self) -> Result<(), TooManyCommitsWhileWaiting> {
        match self.waits.first() {
            Some(oldest) if self.commits - oldest.since > MAX_CLIENT_COMMITS_WHILE_WAITING => {
                Err(TooManyCommitsWhileWaiting::InClient)
            }
            _ => Ok(()),
        }
    }

    /// The release flag of the pending wait on `buffer`, for a commit on `surfaces` (the
    /// committing surface first) to share: from now on the wait holds their commits too.
    pub(crate) fn share(&mut self, buffer: &Dmabuf, surfaces: &[ObjectId]) -> Option<ReleaseFlag> {
        let buffer = Some(buffer.weak());
        let wait = self.waits.iter_mut().find(|w| w.buffer == buffer)?;
        let mut held = false;
        for tree in &mut wait.trees {
            held |= tree.takes_along(surfaces);
        }
        if !held {
            wait.trees.push(HeldTree::new(surfaces));
        }
        wait.waiting.extend(surfaces.first().cloned());
        Some(Arc::clone(&wait.release))
    }

    /// Records a wait begun by the latest commit, on `surfaces` (the committing surface
    /// first): on the implicit fence of `buffer`, which later commits of the buffer share, or
    /// on the commit's acquire point for `None`.
    pub(crate) fn began(
        &mut self,
        buffer: Option<&Dmabuf>,
        surfaces: &[ObjectId],
        release: ReleaseFlag,
    ) {
        self.waits.push(PendingWait {
            buffer: buffer.map(Dmabuf::weak),
            release,
            since: self.commits,
            trees: vec![HeldTree::new(surfaces)],
            waiting: surfaces.first().cloned().into_iter().collect(),
            source: None,
        });
    }

    /// Whether a wait whose flag is `release` is pending.
    pub(crate) fn has(&self, release: &ReleaseFlag) -> bool {
        self.waits.iter().any(|w| Arc::ptr_eq(&w.release, release))
    }

    /// Keeps `source`, the loop's registration of the source of the wait whose flag is
    /// `release`, for [`Self::end_unheld`] and [`Self::take_sources`]. False if no pending
    /// wait has that flag (the wait ended before its source was registered), and the caller
    /// removes the source: a fallback, as the loop owner registers only the source of a wait
    /// that [`Self::has`] (CP2R-C1).
    pub(crate) fn registered(&mut self, release: &ReleaseFlag, source: RegistrationToken) -> bool {
        let Some(wait) = self
            .waits
            .iter_mut()
            .find(|w| Arc::ptr_eq(&w.release, release))
        else {
            return false;
        };
        wait.source = Some(source);
        true
    }

    /// Forgets the wait whose flag is `release`: its fence signalled.
    pub(crate) fn ended(&mut self, release: &ReleaseFlag) {
        self.waits.retain(|w| !Arc::ptr_eq(&w.release, release));
    }

    /// Forgets the waits none of whose waiting surfaces is `alive` any more: they hold
    /// nothing, as nothing of a destroyed surface applies. Returns the loop's registrations of
    /// their sources, for the loop owner to remove.
    pub(crate) fn end_unheld(
        &mut self,
        alive: impl Fn(&ObjectId) -> bool,
    ) -> Vec<RegistrationToken> {
        let mut sources = Vec::new();
        self.waits.retain_mut(|w| {
            let holds = w.waiting.iter().any(&alive);
            if !holds {
                sources.extend(w.source.take());
            }
            holds
        });
        sources
    }

    /// Takes the loop's registrations of the sources of all the pending waits, for the loop
    /// owner to remove: their client is ended.
    pub(crate) fn take_sources(&mut self) -> Vec<RegistrationToken> {
        self.waits
            .iter_mut()
            .filter_map(|w| w.source.take())
            .collect()
    }

    /// Whether a pending wait holds commits on `surface`.
    pub(crate) fn holds(&self, surface: &ObjectId) -> bool {
        self.waits
            .iter()
            .flat_map(|w| &w.trees)
            .any(|held| held.surfaces.contains(surface))
    }
}

impl HeldTree {
    fn new(surfaces: &[ObjectId]) -> Self {
        Self {
            surfaces: surfaces.iter().cloned().collect(),
            commits: 0,
        }
    }

    /// Whether a commit on `surfaces` is held behind these: then they take its surfaces.
    fn takes_along(&mut self, surfaces: &[ObjectId]) -> bool {
        let held = surfaces.iter().any(|s| self.surfaces.contains(s));
        if held {
            self.surfaces.extend(surfaces.iter().cloned());
        }
        held
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
    use smithay::backend::allocator::{Fourcc, Modifier};
    use smithay::reexports::wayland_server::backend::ObjectId;

    use super::{
        MAX_CLIENT_COMMITS_WHILE_WAITING, MAX_TREE_COMMITS_WHILE_WAITING, PendingFences,
        TooManyCommitsWhileWaiting,
    };

    /// A dmabuf whose one plane is a pipe.
    fn dmabuf() -> Dmabuf {
        let (plane, _writer) = rustix::pipe::pipe().expect("a pipe");
        let mut builder = Dmabuf::builder(
            (64, 48),
            Fourcc::Xrgb8888,
            Modifier::Linear,
            DmabufFlags::empty(),
        );
        assert!(builder.add_plane(plane, 0, 256));
        builder.build().expect("a dmabuf")
    }

    /// A wait on an acquire point (no buffer) is the commit's own: no later commit of the
    /// buffer shares it, but it bounds the commits held behind it like any wait.
    #[test]
    fn a_wait_of_no_buffer_is_not_shared_and_bounds_the_commits() {
        let (buffer, tree) = (dmabuf(), [ObjectId::null()]);
        let mut fences = PendingFences::default();
        fences.count_commit(&tree).expect("no wait yet");
        fences.began(None, &tree, Arc::new(AtomicBool::new(false)));
        assert!(fences.share(&buffer, &tree).is_none());

        for _ in 0..MAX_TREE_COMMITS_WHILE_WAITING {
            fences.count_commit(&tree).expect("within the limit");
        }
        assert!(matches!(
            fences.count_commit(&tree),
            Err(TooManyCommitsWhileWaiting::InTree)
        ));
    }

    /// A synchronized subsurface's commit queues no transaction in its tree, but what its
    /// waits hold is the client's.
    #[test]
    fn a_synchronized_commit_counts_against_the_client_only() {
        let tree = [ObjectId::null()];
        let mut fences = PendingFences::default();
        fences.began(None, &tree, Arc::new(AtomicBool::new(false)));
        for _ in 1..MAX_CLIENT_COMMITS_WHILE_WAITING {
            fences
                .count_synchronized_commit()
                .expect("within the client's limit");
        }
        fences
            .count_commit(&tree)
            .expect("the tree's first commit while it waits");
        assert!(matches!(
            fences.count_synchronized_commit(),
            Err(TooManyCommitsWhileWaiting::InClient)
        ));
    }

    /// A wait on the implicit fence of a buffer is shared by the buffer's later commits.
    #[test]
    fn a_wait_on_a_buffer_is_shared_by_its_commits() {
        let (buffer, tree) = (dmabuf(), [ObjectId::null()]);
        let mut fences = PendingFences::default();
        let release = Arc::new(AtomicBool::new(false));
        fences.began(Some(&buffer), &tree, Arc::clone(&release));
        let shared = fences.share(&buffer, &tree).expect("the buffer's wait");
        assert!(Arc::ptr_eq(&shared, &release));
        fences.ended(&release);
        assert!(fences.share(&buffer, &tree).is_none());
    }
}
