// SPDX-License-Identifier: GPL-3.0-or-later
//! The fences of client dmabufs that commits wait for: a commit that attaches a dmabuf is
//! applied only once the buffer is ready. With an acquire point (explicit sync,
//! `app::explicit_sync`) that is when the point signals, and the buffer's implicit fence is
//! not waited for. Otherwise every plane must be readable, i.e. the buffer's implicit write
//! fence has signalled (as in anvil). The wait is deferred to `process_deferred`, which
//! registers it with the loop.
//!
//! Only real dma-buf planes are waited for: a buffer with a plane of another kind applies
//! at once, and the deferred import check rejects it. A client has at most one wait per
//! buffer's implicit fence, which every commit of the buffer shares while it lasts; a wait
//! for an acquire point is its commit's own. A wait polls its own fds (duplicates of the
//! plane fds, as the buffer may be destroyed meanwhile, or the point's eventfd) and ends
//! without applying the commits when its client disconnects; a fence its loop sees after its
//! client was ended applies nothing (G1c-sync-7). A wait holds the commits of a surface only
//! while the surface lives: nothing of a destroyed surface applies, so the commits taken
//! along with its commit (its parent's) go once dispatch has let it go (G1c-sync-4). Once no
//! surface whose commit waits for it lives, the wait ends then, before its fence: its client's
//! later commits no longer count against it, and its loop source (with its fds) goes
//! (W8-R1#2). The runtime's loop runs that retry among its idles, before its owner registers
//! what the dispatch deferred, so a wait begun and left in a batch that is dispatched while an
//! earlier batch's retry is pending ends before its source is registered (otherwise the batch's
//! own destroy arms the retry and the source goes an iteration later). Such a wait is not
//! registered at all, so a refused registration cannot end its client; were one registered,
//! no pending wait would take it and the source would go as it is made (CUDK-1 and CP2R-C1 of
//! chapter 151's CP2 review).
//!
//! A client that makes too many commits while one waits is disconnected (`client::fences`),
//! and so is one whose commit needs a wait that cannot be made or registered with the loop
//! (out of fds, memory or epoll watches): that commit is never applied, as its buffer may not
//! be ready, nor is the commit past the limit (G1c-sync-6). A client whose wait the loop
//! cannot register is ended outside dispatch, once, its other waits going with it at once
//! (W8-R1#6), and the loop owner lets it go at once (`app::deferred::clean_up_ended`). A
//! synchronized subsurface's commits queue its states until its parent's commit applies: one
//! whose parent never commits may queue [`MAX_SYNCHRONIZED_QUEUE`] states, and its next commit
//! ends its client with `wl_display.error(no_memory)` (G1c-sync-3, the user's Q9 (a)). The
//! bound is per surface, checked on the surface's own commits only (W8-R1#3): the number of
//! subsurfaces a client makes is not bounded, and the states its parent's commits push into
//! the queue while the parent's transaction is held (Smithay's `commit_sync_surface_tree`)
//! are not checked.
//!
//! The renderer relies on these waits: it imports client dmabufs with their writers awaited
//! (`vk_smithay`'s `dmabuf_texture`), so frames do not wait for the buffers' implicit fences
//! on the GPU. No commit skips its wait: one that cannot wait is never applied (above).

use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use calloop::generic::Generic;
use calloop::{
    EventSource, Interest, Mode, Poll, PostAction, Readiness, RegistrationToken, Token,
    TokenFactory,
};
use koke_resource::census::{Census, Tracked};
use koke_time::{Clock as _, MonoTime};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::time::Timespec;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::sync::Fence;
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource, Weak};
use smithay::wayland::compositor::{
    Blocker, BlockerState, BufferAssignment, Cacheable, SurfaceAttributes, add_blocker,
    add_destruction_hook, add_pre_commit_hook, get_children, is_sync_subsurface, with_states,
};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::drm_syncobj::DrmSyncPoint;

use super::State;
use super::census_keys::FENCE_WAITS;
use super::client::{
    ClientProcess, ClientState, PendingFences, ReleaseFlag, TooManyCommitsWhileWaiting,
};
use super::deferred::PendingReadiness;
use super::explicit_sync::pending_acquire_point;

/// `DMA_BUF_MAGIC` (`linux/magic.h`): the file system type of dma-buf fds.
const DMA_BUF_MAGIC: u64 = 0x444d_4142;

/// The most states a synchronized subsurface may have queued (committed, waiting for its
/// parent's commit), per surface: a client whose parent never commits cannot grow one
/// surface's queue in Smithay without bound (G1c-sync-3, the user's Q9 (a)).
pub(crate) const MAX_SYNCHRONIZED_QUEUE: usize = 1024;

/// Why a client's commit cannot be held until its buffer is ready: the client is
/// disconnected instead.
#[derive(Debug, thiserror::Error)]
enum CannotHoldCommit {
    #[error(transparent)]
    TooMany(#[from] TooManyCommitsWhileWaiting),
    #[error("cannot wait for a dmabuf fence: {0}")]
    Unwaitable(io::Error),
}

/// Which dmabuf plane fds carry an implicit fence that commits wait for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FencedPlanes {
    /// Only dma-bufs: a buffer with a plane of another kind holds no commit, and the
    /// deferred import check rejects it.
    #[default]
    Dmabufs,
    /// Any fd, whose readability stands in for the fence (test clients pass pipes).
    #[cfg(any(test, feature = "testkit"))]
    AnyFd,
}

impl FencedPlanes {
    fn carries_fence(self, plane: BorrowedFd<'_>) -> bool {
        match self {
            Self::Dmabufs => is_dmabuf(plane),
            #[cfg(any(test, feature = "testkit"))]
            Self::AnyFd => true,
        }
    }
}

fn is_dmabuf(fd: BorrowedFd<'_>) -> bool {
    rustix::fs::fstatfs(fd).is_ok_and(|fs| u64::try_from(fs.f_type).ok() == Some(DMA_BUF_MAGIC))
}

#[cfg(any(test, feature = "testkit"))]
impl State {
    /// Lets any fd stand in for a dma-buf plane, its readability for the implicit fence:
    /// for tests whose clients pass pipes and memfds as planes.
    pub(crate) fn fence_any_plane_fd(&mut self) {
        self.fenced_planes = FencedPlanes::AnyFd;
    }
}

#[cfg(test)]
impl State {
    /// Makes the next `n` fence waits fail as they are made, as when kokeWM is out of fds.
    pub(crate) fn fail_fence_waits(&mut self, n: usize) {
        self.fence_waits_to_fail = n;
    }

    /// Makes the loop refuse to register the next `n` fence waits made, as when kokeWM is
    /// out of epoll watches (`app::deferred::process_deferred`).
    pub(crate) fn refuse_fence_registrations(&mut self, n: usize) {
        self.fence_registrations_to_refuse = n;
    }

    /// Whether a test asked the loop to refuse the registration of the wait just made.
    fn fence_registration_refused(&mut self) -> bool {
        let refused = self.fence_registrations_to_refuse > 0;
        self.fence_registrations_to_refuse = self.fence_registrations_to_refuse.saturating_sub(1);
        refused
    }
}

impl State {
    /// Makes commits on `surface` wait for a newly attached dmabuf: for its acquire point if
    /// the commit sets one, else for its implicit fence.
    pub(super) fn sync_implicitly(surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |state, _, surface| {
            state.block_until_readable(surface);
        });
        add_destruction_hook::<Self, _>(surface, |state, surface| {
            state.fence_surface_destroyed(surface);
        });
    }

    fn block_until_readable(&mut self, surface: &WlSurface) {
        let Some(client) = surface.client() else {
            return;
        };
        let Some(client_state) = client.get_data::<ClientState>() else {
            return;
        };
        let synchronized = is_sync_subsurface(surface);
        if synchronized && queue_is_full(surface) {
            // Never applied: its client is ended.
            add_blocker(surface, NeverApplied);
            self.end_queue_too_long(&client.id());
            return;
        }
        let own = [surface.id()];
        let tree = (!synchronized).then(|| transaction_tree(surface)).flatten();
        let surfaces = tree.as_deref().unwrap_or(&own);
        let mut fences = client_state.pending_fences();
        // A synchronized subsurface's commit queues no transaction (its parent's next
        // commit takes the state along), but until then its blocker and wait are held.
        let counted = if synchronized {
            fences.count_synchronized_commit()
        } else {
            fences.count_commit(surfaces)
        };
        if let Err(e) = counted {
            drop(fences);
            // Never applied: the window it may map would take the keyboard, and vanish as
            // its client is ended.
            add_blocker(surface, NeverApplied);
            disconnect(&self.display, &client.id(), &e.into());
            return;
        }
        let Some(dmabuf) = pending_dmabuf(surface) else {
            return;
        };
        let acquire = pending_acquire_point(surface);
        // A wait for the implicit fence is shared by the buffer's commits; a wait for an
        // acquire point is this commit's own.
        let implicit = acquire.is_none().then_some(&dmabuf);
        if let Some(buffer) = implicit
            && let Some(release) = fences.share(buffer, surfaces)
        {
            add_blocker(surface, FenceBlocker::new(release, surface));
            self.fence_held(surface);
            return;
        }
        let (client_id, census) = (client.id(), &self.census);
        let wait = match &acquire {
            Some(point) => FenceWait::for_acquire_point(point, client_state, client_id, census),
            None => FenceWait::for_unready_planes(
                &dmabuf,
                self.fenced_planes,
                client_state,
                client_id,
                census,
            ),
        };
        let wait = match wait {
            Ok(Some(_)) => self.fence_wait_fault().map_or(wait, Err),
            wait => wait,
        };
        match wait {
            Ok(Some((released, source))) => {
                fences.began(implicit, surfaces, Arc::clone(&released));
                add_blocker(surface, FenceBlocker::new(released, surface));
                #[cfg(test)]
                let refused = self.fence_registration_refused();
                self.deferred.readiness.push(PendingReadiness {
                    source,
                    #[cfg(test)]
                    refused,
                });
                self.fence_held(surface);
            }
            Ok(None) => {}
            Err(e) => {
                // Never applied: the commit must not apply before its buffer is ready.
                add_blocker(surface, NeverApplied);
                drop(fences);
                disconnect(
                    &self.display,
                    &client.id(),
                    &CannotHoldCommit::Unwaitable(e),
                );
            }
        }
    }

    /// Ends `client`, a synchronized subsurface of which has [`MAX_SYNCHRONIZED_QUEUE`]
    /// states queued and commits again, with `wl_display.error(no_memory)`, as kokeWM's other
    /// bounds that the protocol does not have end a client.
    fn end_queue_too_long(&self, client: &ClientId) {
        tracing::warn!(
            pid = %ClientProcess::pid_of(client, &self.display)
                .map_or_else(|| "unknown".to_owned(), |pid| pid.to_string()),
            limit = MAX_SYNCHRONIZED_QUEUE,
            "a client is ended: past the queue of a synchronized subsurface (no_memory)"
        );
        crate::protocols::no_memory::end_client(
            &self.display,
            client,
            format!(
                "more than {MAX_SYNCHRONIZED_QUEUE} unapplied states queued on a \
                 synchronized subsurface"
            ),
        );
    }

    /// The commit of `surface` being made is held for its buffer's fence: its state keeps
    /// when it was requested ([`Self::fence_wait_of`]).
    fn fence_held(&self, surface: &WlSurface) {
        let now = self.clock.now();
        with_states(surface, |states| {
            states
                .cached_state
                .get::<FenceHeld>()
                .pending()
                .0
                .get_or_insert(now);
        });
    }

    /// How long the commit of `surface` applied at `now` was held for its client's fence
    /// (m5b-plan E3: the client's fence is waited for in the loop, apart from kokeWM's GPU
    /// time), from the request of the earliest of the commits applied with it that were held
    /// for their fences; `None` if none was (G1c-sync-13: a commit held otherwise, by a commit
    /// timer or a fifo barrier, carries no later commit's time). Taken once.
    pub(super) fn fence_wait_of(surface: &WlSurface, now: MonoTime) -> Option<Duration> {
        let held = with_states(surface, |states| {
            states.cached_state.get::<FenceHeld>().current().0.take()
        })?;
        Some(now.saturating_duration_since(held))
    }

    /// `surface` is being destroyed: if a wait of its client holds commits on it, the
    /// surface's blocker is released once dispatch has let it go ([`FenceBlocker`]), and the
    /// client's held commits are tried again then (`app::deferred`): nothing else would try
    /// them before the client's next commit or fence.
    fn fence_surface_destroyed(&mut self, surface: &WlSurface) {
        let Some(client) = surface.client() else {
            return;
        };
        let held = client
            .get_data::<ClientState>()
            .is_some_and(|state| state.pending_fences().holds(&surface.id()));
        if held {
            self.deferred.held_by_destroyed.push(client.id());
        }
    }

    /// Tries again the held commits of each of `clients`, a surface of which that a wait held
    /// commits on was destroyed: first the client's waits whose waiting surfaces are all gone
    /// end, and their sources go at the loop owner's next processing (W8-R1#2); a wait whose
    /// source is not registered yet is not registered at all by that processing (CUDK-1 and
    /// CP2R-C1).
    pub(crate) fn retry_held_commits(&mut self, clients: Vec<ClientId>) {
        let mut tried = Vec::with_capacity(clients.len());
        for client in clients {
            if !tried.contains(&client) {
                self.apply_unheld(&client, WaitsEnded::Unheld);
                tried.push(client);
            }
        }
    }

    /// The failure a test asked of the fence wait just made, if any: EMFILE.
    fn fence_wait_fault(&mut self) -> Option<io::Error> {
        #[cfg(test)]
        if self.fence_waits_to_fail > 0 {
            self.fence_waits_to_fail -= 1;
            return Some(rustix::io::Errno::MFILE.into());
        }
        None
    }

    /// Applies the commits of `client` that no blocker holds any more, its waits `ended`
    /// forgotten first. Nothing of a client gone applies: one ended outside dispatch stays in
    /// the display until a dispatch lets it go (G1c-sync-7).
    fn apply_unheld(&mut self, client: &ClientId, ended: WaitsEnded<'_>) {
        let Ok(data) = self
            .display
            .backend_handle()
            .get_client_data(client.clone())
        else {
            return;
        };
        let Some(client_state) = data.downcast_ref::<ClientState>() else {
            return;
        };
        if client_state.is_gone() {
            return;
        }
        match ended {
            WaitsEnded::Signalled(release) => client_state.pending_fences().ended(release),
            WaitsEnded::Unheld => {
                let handle = self.display.backend_handle();
                let sources = client_state
                    .pending_fences()
                    .end_unheld(|surface| handle.object_info(surface.clone()).is_ok());
                self.deferred.ended_fence_waits.extend(sources);
            }
        }
        let display = self.display.clone();
        client_state.compositor().blocker_cleared(self, &display);
        self.settle_pointer();
    }
}

/// The waits of a client that end before its held commits are tried again.
enum WaitsEnded<'a> {
    /// The wait whose release flag this is: its fence signalled.
    Signalled(&'a ReleaseFlag),
    /// Those none of whose waiting surfaces lives: they hold nothing any more.
    Unheld,
}

/// Ends `client` on `display` with `wl_display.error(no_memory)`, which tells it `reason`
/// (judgment-log 135, J-10138).
fn disconnect(display: &DisplayHandle, client: &ClientId, reason: &CannotHoldCommit) {
    tracing::warn!(%reason, "disconnecting a client");
    crate::protocols::no_memory::end_client(display, client, reason.to_string());
}

/// Whether `surface` has [`MAX_SYNCHRONIZED_QUEUE`] states queued.
fn queue_is_full(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        states
            .cached_state
            .get::<SurfaceAttributes>()
            .queued()
            .take(MAX_SYNCHRONIZED_QUEUE)
            .count()
            == MAX_SYNCHRONIZED_QUEUE
    })
}

/// The surfaces whose states a commit of `surface` (no synchronized subsurface: the commit
/// of one queues no transaction of its own) puts in its transaction with its own (Smithay's
/// `commit`, G1c-sync-5): the surface and the trees of its synchronized children, which the
/// commit takes along; `None` without one, its own state alone. The walk does not recurse.
fn transaction_tree(surface: &WlSurface) -> Option<Vec<ObjectId>> {
    let mut to_walk = get_children(surface);
    to_walk.retain(is_sync_subsurface);
    if to_walk.is_empty() {
        return None;
    }
    let mut surfaces = vec![surface.id()];
    while let Some(at) = to_walk.pop() {
        surfaces.push(at.id());
        to_walk.extend(get_children(&at));
    }
    Some(surfaces)
}

/// The client dmabuf the pending state of `surface` attaches, if any.
pub(super) fn pending_dmabuf(surface: &WlSurface) -> Option<Dmabuf> {
    with_states(surface, |states| {
        match &states
            .cached_state
            .get::<SurfaceAttributes>()
            .pending()
            .buffer
        {
            Some(BufferAssignment::NewBuffer(buffer)) => get_dmabuf(buffer).ok().cloned(),
            _ => None,
        }
    })
}

/// When a commit held for its buffer's fence was requested, kept in the commit's state (a
/// surface's cached state): the commits applied together tell the earliest, and one held
/// otherwise tells none.
#[derive(Clone, Copy, Debug, Default)]
struct FenceHeld(Option<MonoTime>);

impl Cacheable for FenceHeld {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        std::mem::take(self)
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        into.0 = match (into.0, self.0) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
}

/// Holds a commit of a surface until its [`FenceRelease`] is released, or the surface is
/// gone: nothing of a destroyed surface applies, so its wait no longer holds what its commit
/// was taken along with (its parent's commit).
struct FenceBlocker {
    released: ReleaseFlag,
    surface: Weak<WlSurface>,
}

impl FenceBlocker {
    fn new(released: ReleaseFlag, surface: &WlSurface) -> Self {
        Self {
            released,
            surface: surface.downgrade(),
        }
    }
}

impl Blocker for FenceBlocker {
    fn state(&self) -> BlockerState {
        if self.released.load(Ordering::SeqCst) || !self.surface.is_alive() {
            BlockerState::Released
        } else {
            BlockerState::Pending
        }
    }
}

/// Holds a commit for ever: one whose buffer may not be ready, or whose client is ended.
struct NeverApplied;

impl Blocker for NeverApplied {
    fn state(&self) -> BlockerState {
        BlockerState::Pending
    }
}

/// Releases the commits held by the [`FenceBlocker`]s of one wait.
#[derive(Debug)]
pub(crate) struct FenceRelease {
    client: ClientId,
    released: ReleaseFlag,
}

impl FenceRelease {
    /// Releases the blockers and applies the client's commits that are no longer held.
    pub(crate) fn release(self, state: &mut State) {
        self.released.store(true, Ordering::SeqCst);
        state.apply_unheld(&self.client, WaitsEnded::Signalled(&self.released));
    }
}

/// Which pending wait of which client a [`FenceWait`] is, taken before the loop takes the
/// wait: the client's pending wait keeps the loop's registration of its source.
#[derive(Debug)]
pub(crate) struct FenceWaitKey {
    client: ClientId,
    released: ReleaseFlag,
}

impl FenceWaitKey {
    /// The client whose commits the wait holds.
    pub(crate) fn client(&self) -> &ClientId {
        &self.client
    }

    /// Whether the wait is still pending for its client on `display`: false if it ended
    /// already (its surfaces went before its source was registered: CUDK-1) or the client is
    /// gone. Such a wait's source is not registered: nothing waits for its fence.
    pub(crate) fn pending(&self, display: &DisplayHandle) -> bool {
        with_pending_fences(display, &self.client, |fences| fences.has(&self.released))
            .unwrap_or(false)
    }

    /// The loop registered the wait's source as `source`: the client's pending wait on
    /// `display` keeps it, so that the source goes if the wait ends before its fence. False
    /// if no pending wait took it (the wait ended already, or its client is gone): the source
    /// is the caller's to remove.
    pub(crate) fn registered(&self, display: &DisplayHandle, source: RegistrationToken) -> bool {
        with_pending_fences(display, &self.client, |fences| {
            fences.registered(&self.released, source)
        })
        .unwrap_or(false)
    }

    /// The loop's registrations of the sources of the client's pending waits on `display`,
    /// taken: the client is ended, so they go with it at once.
    pub(crate) fn take_client_sources(&self, display: &DisplayHandle) -> Vec<RegistrationToken> {
        with_pending_fences(display, &self.client, PendingFences::take_sources).unwrap_or_default()
    }
}

/// Runs `f` on the pending fence waits of `client` on `display`, if it is there.
fn with_pending_fences<R>(
    display: &DisplayHandle,
    client: &ClientId,
    f: impl FnOnce(&mut PendingFences) -> R,
) -> Option<R> {
    let data = display
        .backend_handle()
        .get_client_data(client.clone())
        .ok()?;
    let client_state = data.downcast_ref::<ClientState>()?;
    Some(f(&mut client_state.pending_fences()))
}

/// A one-shot event source that yields its [`FenceRelease`] once every watched fd (the
/// planes of a dmabuf, or the eventfd of an acquire point) is readable, and removes itself
/// without yielding when the client disconnects.
#[derive(Debug)]
pub(crate) struct FenceWait {
    planes: Vec<Plane>,
    departure: Generic<OwnedFd>,
    release: Option<FenceRelease>,
    _tracked: Tracked,
}

#[derive(Debug)]
struct Plane {
    fd: Generic<OwnedFd>,
    readable: bool,
}

impl FenceWait {
    /// The release flag of a wait and the wait, if every plane of `dmabuf` carries a fence
    /// (`fenced`) and one of them has not signalled yet.
    fn for_unready_planes(
        dmabuf: &Dmabuf,
        fenced: FencedPlanes,
        client_state: &ClientState,
        client: ClientId,
        census: &Census,
    ) -> io::Result<Option<(ReleaseFlag, Self)>> {
        if !dmabuf.handles().all(|fd| fenced.carries_fence(fd)) {
            tracing::trace!("a dmabuf plane is not a dma-buf; not waiting for a fence");
            return Ok(None);
        }
        let planes = dmabuf
            .handles()
            .filter(|&fd| !is_readable(fd))
            .map(|fd| fd.try_clone_to_owned())
            .collect::<io::Result<Vec<_>>>()?;
        if planes.is_empty() {
            return Ok(None);
        }
        let departure = client_state.watch_departure()?;
        Ok(Some(Self::new(planes, departure, client, census)))
    }

    /// The release flag of a wait and the wait, if the acquire point `point` has not
    /// signalled yet.
    fn for_acquire_point(
        point: &DrmSyncPoint,
        client_state: &ClientState,
        client: ClientId,
        census: &Census,
    ) -> io::Result<Option<(ReleaseFlag, Self)>> {
        if point.is_signaled() {
            return Ok(None);
        }
        // Smithay keeps only a weak reference to the eventfd; the kernel signals it however
        // many fds of it are open.
        let eventfd = Arc::try_unwrap(point.eventfd()?).or_else(|shared| shared.try_clone())?;
        let departure = client_state.watch_departure()?;
        Ok(Some(Self::new(vec![eventfd], departure, client, census)))
    }

    /// A wait until every fd of `planes` is readable, ending early once `departure` is, and
    /// the flag it sets then.
    fn new(
        planes: Vec<OwnedFd>,
        departure: OwnedFd,
        client: ClientId,
        census: &Census,
    ) -> (ReleaseFlag, Self) {
        let released = Arc::new(AtomicBool::new(false));
        let wait = Self {
            planes: planes
                .into_iter()
                .map(|fd| Plane {
                    fd: Generic::new(fd, Interest::READ, Mode::OneShot),
                    readable: false,
                })
                .collect(),
            departure: Generic::new(departure, Interest::READ, Mode::OneShot),
            release: Some(FenceRelease {
                client,
                released: released.clone(),
            }),
            _tracked: census.track(FENCE_WAITS),
        };
        (released, wait)
    }

    /// Which pending wait of which client this is, unless it released its commits already.
    pub(crate) fn key(&self) -> Option<FenceWaitKey> {
        let release = self.release.as_ref()?;
        Some(FenceWaitKey {
            client: release.client.clone(),
            released: Arc::clone(&release.released),
        })
    }

    /// Gives up waiting, as the wait cannot be registered with the loop (`e`): the commits
    /// it holds are never applied, and their client is ended on `display`. Returns that
    /// client, which the loop owner lets go at once (`app::deferred::clean_up_ended`).
    pub(crate) fn abandon(mut self, display: &DisplayHandle, e: io::Error) -> Option<ClientId> {
        let release = self.release.take()?;
        disconnect(display, &release.client, &CannotHoldCommit::Unwaitable(e));
        Some(release.client)
    }
}

fn is_readable(fd: BorrowedFd<'_>) -> bool {
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    matches!(poll(&mut fds, Some(&Timespec::default())), Ok(1))
}

impl EventSource for FenceWait {
    type Event = FenceRelease;
    type Metadata = ();
    type Ret = ();
    type Error = io::Error;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        mut callback: F,
    ) -> Result<PostAction, io::Error>
    where
        F: FnMut(FenceRelease, &mut ()),
    {
        let mut departed = false;
        self.departure.process_events(readiness, token, |_, _| {
            departed = true;
            Ok(PostAction::Continue)
        })?;
        if departed {
            return Ok(PostAction::Remove);
        }
        for plane in self.planes.iter_mut().filter(|plane| !plane.readable) {
            let readable = &mut plane.readable;
            plane.fd.process_events(readiness, token, |_, _| {
                *readable = true;
                Ok(PostAction::Continue)
            })?;
        }
        if !self.planes.iter().all(|plane| plane.readable) {
            return Ok(PostAction::Continue);
        }
        if let Some(release) = self.release.take() {
            callback(release, &mut ());
        }
        Ok(PostAction::Remove)
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.departure.register(poll, factory)?;
        for plane in &mut self.planes {
            plane.fd.register(poll, factory)?;
        }
        Ok(())
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.departure.reregister(poll, factory)?;
        for plane in &mut self.planes {
            plane.fd.reregister(poll, factory)?;
        }
        Ok(())
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.departure.unregister(poll)?;
        for plane in &mut self.planes {
            plane.fd.unregister(poll)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::time::Duration;

    use std::sync::atomic::Ordering;

    use calloop::EventLoop;
    use koke_resource::census::Census;
    use smithay::reexports::wayland_server::Display;
    use smithay::reexports::wayland_server::backend::ClientId;

    use super::{FenceRelease, FenceWait, ReleaseFlag};
    use crate::app::census_keys::FENCE_WAITS;
    use crate::app::client::ClientState;

    struct Harness {
        census: Census,
        event_loop: EventLoop<'static, Vec<FenceRelease>>,
        released: Vec<FenceRelease>,
        client: ClientId,
        _display: Display<()>,
        _client_end: UnixStream,
    }

    impl Harness {
        fn new() -> Self {
            let census = Census::default();
            let display = Display::<()>::new().unwrap();
            let (server_end, client_end) = UnixStream::pair().unwrap();
            let state = Arc::new(ClientState::new(&census).unwrap());
            let client = display.handle().insert_client(server_end, state).unwrap();
            Self {
                census,
                event_loop: EventLoop::try_new().unwrap(),
                released: Vec::new(),
                client: client.id(),
                _display: display,
                _client_end: client_end,
            }
        }

        fn wait(&self, planes: Vec<OwnedFd>, departure: OwnedFd) -> ReleaseFlag {
            let (released, wait) =
                FenceWait::new(planes, departure, self.client.clone(), &self.census);
            self.event_loop
                .handle()
                .insert_source(wait, |release, (), released: &mut Vec<FenceRelease>| {
                    released.push(release);
                })
                .unwrap();
            released
        }

        fn dispatch(&mut self) {
            self.event_loop
                .dispatch(Some(Duration::ZERO), &mut self.released)
                .unwrap();
        }

        fn waits(&self) -> u64 {
            self.census.snapshot().count(FENCE_WAITS)
        }
    }

    #[test]
    fn yields_release_once_every_plane_is_readable() {
        let mut harness = Harness::new();
        let (first, first_writer) = rustix::pipe::pipe().unwrap();
        let (second, second_writer) = rustix::pipe::pipe().unwrap();
        let (departure, _departure_writer) = rustix::pipe::pipe().unwrap();
        let released = harness.wait(vec![first, second], departure);

        rustix::io::write(&first_writer, b"x").unwrap();
        harness.dispatch();
        assert!(harness.released.is_empty(), "one plane is still busy");
        assert_eq!(harness.waits(), 1);

        rustix::io::write(&second_writer, b"x").unwrap();
        harness.dispatch();
        assert_eq!(harness.released.len(), 1);
        assert_eq!(harness.released[0].client, harness.client);
        assert_eq!(harness.waits(), 0, "the source removed itself");
        assert!(!released.load(Ordering::SeqCst), "released by the callback");
    }

    #[test]
    fn ends_without_release_when_client_departs() {
        let mut harness = Harness::new();
        let (plane, _plane_writer) = rustix::pipe::pipe().unwrap();
        let (departure, departure_writer) = rustix::pipe::pipe().unwrap();
        let released = harness.wait(vec![plane], departure);

        rustix::io::write(&departure_writer, b"x").unwrap();
        harness.dispatch();
        assert!(harness.released.is_empty());
        assert_eq!(harness.waits(), 0);
        assert!(!released.load(Ordering::SeqCst));
    }
}

/// The dma-buf check on a real dma-buf, which only the GPU tests can make.
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use std::os::fd::AsFd;

    use koke_gpu::testing::{GbmUsage, GpuTestEnv};
    use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};

    use super::FencedPlanes;
    use crate::vk_smithay::formats::{fourcc_to_gpu, modifier_to_gpu};

    #[test]
    fn a_gbm_buffer_is_a_fenced_plane_and_a_pipe_is_not() {
        let env = GpuTestEnv::new("a_gbm_buffer_is_a_fenced_plane_and_a_pipe_is_not");
        let buffer = env.buffers().allocate(
            64,
            64,
            fourcc_to_gpu(DrmFourcc::Xrgb8888),
            modifier_to_gpu(DrmModifier::Linear),
            GbmUsage::Rendering,
        );
        let (pipe, _writer) = rustix::pipe::pipe().expect("a pipe");

        assert!(FencedPlanes::Dmabufs.carries_fence(buffer.fd()));
        assert!(!FencedPlanes::Dmabufs.carries_fence(pipe.as_fd()));
        drop(buffer);
        env.finish();
    }
}

#[cfg(all(test, feature = "testkit"))]
mod bound_tests;

/// The implicit-sync policy as a client of the headless fixture sees it.
#[cfg(test)]
mod client_tests {
    use std::os::fd::OwnedFd;
    use std::time::Duration;

    use koke_resource::census::CensusSnapshot;

    use super::FencedPlanes;
    use crate::app::census_keys::{CLIENTS, FENCE_WAITS};
    use crate::app::client::{MAX_CLIENT_COMMITS_WHILE_WAITING, MAX_TREE_COMMITS_WHILE_WAITING};
    use crate::assert_census_eq;
    use crate::testkit::client::{
        ClientBuffer, ClientToplevel, DmabufCreate, SeatEvent, ShmContents, TestClient,
    };
    use crate::testkit::fixture::Fixture;

    pub(super) fn configured(fixture: &mut Fixture, client: &mut TestClient) -> ClientToplevel {
        let toplevel = client.create_toplevel().expect("a toplevel");
        fixture
            .roundtrip(client)
            .expect("the toplevel is configured");
        toplevel
    }

    /// A client dmabuf whose one plane is a pipe: its fence has signalled while the pipe
    /// holds a byte.
    pub(super) struct PipeBuffer {
        pub(super) buffer: ClientBuffer,
        reader: OwnedFd,
        writer: OwnedFd,
    }

    impl PipeBuffer {
        pub(super) fn new(client: &mut TestClient) -> Self {
            let (read, writer) = rustix::pipe::pipe().expect("a pipe");
            let reader = read.try_clone().expect("a second read end");
            let buffer = client
                .create_dmabuf(read, DmabufCreate::Immediate)
                .expect("a dmabuf");
            Self {
                buffer,
                reader,
                writer,
            }
        }

        pub(super) fn signal(&self) {
            rustix::io::write(&self.writer, b"x").expect("the fence signals");
        }

        /// A new fence, pending until the next `signal`.
        fn rearm(&self) {
            rustix::io::read(&self.reader, &mut [0; 1]).expect("the pipe drains");
        }
    }

    pub(super) fn is_mapped(fixture: &Fixture) -> bool {
        let state = fixture.state();
        state.windows().iter().all(|(id, _)| state.is_mapped(id))
    }

    /// Dispatches what `client` sent, then checks on the compositor's side that the client
    /// is disconnected and all it held is freed. When the client itself reads EOF depends on
    /// other tests of this binary, whose forked children briefly hold the socket too.
    fn assert_disconnects(fixture: &mut Fixture, client: TestClient, base: &CensusSnapshot) {
        fixture
            .dispatch_requests(&client)
            .expect("the commits are dispatched");
        assert_eq!(
            fixture.census().count(CLIENTS),
            base.count(CLIENTS),
            "the client is disconnected"
        );
        drop(client);
        fixture.settle(&mut []).expect("settled");
        assert_census_eq!(base, fixture.census());
    }

    #[test]
    fn a_plane_that_is_not_a_dmabuf_holds_no_commit() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().fenced_planes = FencedPlanes::Dmabufs;
        let mut client = fixture.connect().expect("a client");
        let toplevel = configured(&mut fixture, &mut client);

        let never_readable = PipeBuffer::new(&mut client);
        client
            .ack_configure_and_attach_buffer(toplevel, never_readable.buffer)
            .expect("the buffer commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(fixture.census().count(FENCE_WAITS), 0);
        assert!(
            is_mapped(&fixture),
            "applied at once: the import check judges the buffer"
        );
    }

    /// The fixture's wait for a fence that signals in its own time, as the GPU's does.
    #[test]
    fn a_fence_that_signals_later_is_awaited() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = configured(&mut fixture, &mut client);
        let written = PipeBuffer::new(&mut client);
        client
            .ack_configure_and_attach_buffer(toplevel, written.buffer)
            .expect("the buffer commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(!is_mapped(&fixture), "it waits");

        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                written.signal();
            });
            fixture.await_fences(&mut client).expect("it signals");
        });
        assert!(is_mapped(&fixture), "applied");
    }

    #[test]
    fn commits_past_the_limit_while_one_waits_disconnect_the_client() {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        let toplevel = configured(&mut fixture, &mut client);

        let never_readable = PipeBuffer::new(&mut client);
        client
            .ack_configure_and_attach_buffer(toplevel, never_readable.buffer)
            .expect("the waiting commit");
        for _ in 0..MAX_TREE_COMMITS_WHILE_WAITING {
            client.unmap(toplevel).expect("a commit queued behind it");
        }
        fixture.roundtrip(&mut client).expect("within the limit");
        assert_eq!(fixture.census().count(FENCE_WAITS), 1);
        assert_eq!(fixture.census().count(CLIENTS), 1);

        client.unmap(toplevel).expect("one commit too many");
        assert_disconnects(&mut fixture, client, &base);
    }

    /// Another surface tree's commits are not held behind the wait (Smithay applies them at
    /// once): a client's window may animate while its other window waits.
    #[test]
    fn commits_on_another_toplevel_while_one_waits_do_not_count() {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        let waiting = configured(&mut fixture, &mut client);
        let animating = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");

        let never_readable = PipeBuffer::new(&mut client);
        client
            .ack_configure_and_attach_buffer(waiting, never_readable.buffer)
            .expect("the waiting commit");
        for _ in 0..4 * MAX_TREE_COMMITS_WHILE_WAITING {
            client
                .rewrite(animating, [0, 0, 1, 1])
                .expect("a frame of the other toplevel");
        }
        fixture.roundtrip(&mut client).expect("still connected");
        assert_eq!(fixture.census().count(CLIENTS), 1);
        assert_eq!(fixture.census().count(FENCE_WAITS), 1);

        fixture.disconnect(client).expect("disconnected");
        assert_census_eq!(base, fixture.census());
    }

    /// A surface tree that commits a buffer another tree waits for shares the wait, and its
    /// later commits are held behind it: they count against the wait too.
    #[test]
    fn a_toplevel_sharing_a_waiting_buffer_counts_its_commits() {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        let first = configured(&mut fixture, &mut client);
        let second = configured(&mut fixture, &mut client);

        let never_readable = PipeBuffer::new(&mut client);
        client
            .ack_configure_and_attach_buffer(first, never_readable.buffer)
            .expect("the waiting commit");
        client
            .ack_configure_and_attach_buffer(second, never_readable.buffer)
            .expect("a commit sharing the wait");
        for _ in 0..MAX_TREE_COMMITS_WHILE_WAITING {
            client.unmap(second).expect("a commit held behind it");
        }
        fixture.roundtrip(&mut client).expect("within the limit");
        assert_eq!(fixture.census().count(FENCE_WAITS), 1);
        assert_eq!(fixture.census().count(CLIENTS), 1);

        client.unmap(second).expect("one commit too many");
        assert_disconnects(&mut fixture, client, &base);
    }

    /// However a client spreads its commits over surface trees, it may make only so many
    /// while one of them waits: a subsurface can carry held state from one tree to another.
    #[test]
    fn commits_past_the_client_limit_while_one_waits_disconnect_the_client() {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        let waiting = configured(&mut fixture, &mut client);
        let other = configured(&mut fixture, &mut client);

        let never_readable = PipeBuffer::new(&mut client);
        client
            .ack_configure_and_attach_buffer(waiting, never_readable.buffer)
            .expect("the waiting commit");
        for _ in 0..MAX_CLIENT_COMMITS_WHILE_WAITING / MAX_TREE_COMMITS_WHILE_WAITING {
            for _ in 0..MAX_TREE_COMMITS_WHILE_WAITING {
                client.unmap(other).expect("a commit in another tree");
            }
            fixture.roundtrip(&mut client).expect("within the limit");
        }
        assert_eq!(fixture.census().count(CLIENTS), 1);

        client.unmap(other).expect("one commit too many");
        assert_disconnects(&mut fixture, client, &base);
    }

    /// A synchronized subsurface's commits queue nothing of their own (they apply with its
    /// parent's next commit), so a burst of them, one per subsurface in a frame, does not
    /// count against the tree that waits.
    #[test]
    fn synchronized_subsurface_commits_while_their_parent_waits_do_not_count_against_their_tree() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let parent = configured(&mut fixture, &mut client);
        let subsurface = client
            .create_subsurface(parent, (0, 0))
            .expect("a subsurface");
        client
            .set_subsurface_sync(subsurface, true)
            .expect("synchronized");

        let buffer = PipeBuffer::new(&mut client);
        client
            .ack_configure_and_attach_buffer(parent, buffer.buffer)
            .expect("the waiting commit");
        for _ in 0..4 * MAX_TREE_COMMITS_WHILE_WAITING {
            client
                .attach_subsurface_shm(subsurface, ShmContents::Zero)
                .expect("a subsurface commit");
        }
        fixture.roundtrip(&mut client).expect("still connected");
        assert_eq!(fixture.census().count(CLIENTS), 1);

        buffer.signal();
        fixture.roundtrip(&mut client).expect("still connected");
        assert_eq!(fixture.census().count(FENCE_WAITS), 0);
        assert!(is_mapped(&fixture));
    }

    /// m5b-plan E3 (6.4): the client's fence is waited for in the loop, not on the GPU, and
    /// the frame that shows a commit first tells how long the commit was held for it, apart
    /// from the compositor's GPU time: a commit applied at once waited for nothing, one held
    /// until its fence signalled tells the hold (from its request to its application), once.
    #[test]
    fn a_commit_held_by_its_fence_tells_how_long_it_waited() {
        use std::time::Duration;

        use koke_time::Clock as _;

        use crate::app::clock::MonotonicClock;

        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        let output = fixture.output_id();
        client.request_frame(toplevel).expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let commit = fixture
            .state_mut()
            .take_client_commit(output)
            .expect("applied at once");
        assert_eq!(commit.fence_wait, None, "{commit:?}");

        let buffer = PipeBuffer::new(&mut client);
        let requested = MonotonicClock.now();
        client
            .attach_buffer(toplevel, buffer.buffer)
            .expect("a commit that waits");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(fixture.census().count(FENCE_WAITS), 1);
        assert_eq!(fixture.state_mut().take_client_commit(output), None, "held");
        std::thread::sleep(Duration::from_millis(20));
        buffer.signal();
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let applied = MonotonicClock.now();
        assert_eq!(fixture.census().count(FENCE_WAITS), 0);
        let commit = fixture
            .state_mut()
            .take_client_commit(output)
            .expect("applied once its fence signalled");
        let waited = commit.fence_wait.expect("it waited for its fence");
        assert!(
            Duration::from_millis(20) <= waited
                && waited <= applied.saturating_duration_since(requested),
            "{commit:?}"
        );

        client.request_frame(toplevel).expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let commit = fixture
            .state_mut()
            .take_client_commit(output)
            .expect("applied at once");
        assert_eq!(commit.fence_wait, None, "told once: {commit:?}");
    }

    /// Until their parent commits, synchronized subsurfaces' commits hold what their waits
    /// hold (blockers, and the fds of each new wait): they count against the client's limit.
    /// They are spread over two subsurfaces, each of whose queue stays within its own bound
    /// (`MAX_SYNCHRONIZED_QUEUE`, G1c-sync-3).
    #[test]
    fn synchronized_subsurface_commits_past_the_client_limit_while_one_waits_disconnect_the_client()
    {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        let parent = configured(&mut fixture, &mut client);
        let subsurfaces = [(); 2].map(|()| {
            let subsurface = client
                .create_subsurface(parent, (0, 0))
                .expect("a subsurface");
            client
                .set_subsurface_sync(subsurface, true)
                .expect("synchronized");
            subsurface
        });

        let never_readable = PipeBuffer::new(&mut client);
        client
            .attach_subsurface_buffer(subsurfaces[0], never_readable.buffer)
            .expect("the waiting commit");
        for _ in 0..MAX_CLIENT_COMMITS_WHILE_WAITING / MAX_TREE_COMMITS_WHILE_WAITING {
            for commit in 0..MAX_TREE_COMMITS_WHILE_WAITING {
                let subsurface = subsurfaces[usize::from(commit % 2 == 1)];
                client
                    .attach_subsurface_buffer(subsurface, never_readable.buffer)
                    .expect("a commit sharing the wait");
            }
            fixture.roundtrip(&mut client).expect("within the limit");
        }
        assert_eq!(fixture.census().count(CLIENTS), 1);
        assert_eq!(fixture.census().count(FENCE_WAITS), 1);

        client
            .attach_subsurface_buffer(subsurfaces[1], never_readable.buffer)
            .expect("one commit too many");
        assert_disconnects(&mut fixture, client, &base);
    }

    /// A frame may have more synchronized subsurfaces whose commits wait than a tree may
    /// make commits while one waits: they count against the client's limit only.
    #[test]
    fn a_frame_of_synchronized_subsurfaces_that_wait_keeps_the_client() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let parent = configured(&mut fixture, &mut client);
        let count = 2 * MAX_TREE_COMMITS_WHILE_WAITING + 2;
        let mut buffers = Vec::new();
        for _ in 0..count {
            let subsurface = client
                .create_subsurface(parent, (0, 0))
                .expect("a subsurface");
            client
                .set_subsurface_sync(subsurface, true)
                .expect("synchronized");
            let buffer = PipeBuffer::new(&mut client);
            client
                .attach_subsurface_buffer(subsurface, buffer.buffer)
                .expect("a commit that waits");
            buffers.push(buffer);
        }
        client
            .ack_configure_and_attach(parent)
            .expect("the parent's commit");
        fixture.roundtrip(&mut client).expect("still connected");
        assert_eq!(fixture.census().count(CLIENTS), 1);
        assert_eq!(fixture.census().count(FENCE_WAITS), count);
        assert!(!is_mapped(&fixture), "held by the subsurfaces' waits");

        for buffer in &buffers {
            buffer.signal();
        }
        fixture.roundtrip(&mut client).expect("still connected");
        assert_eq!(fixture.census().count(FENCE_WAITS), 0);
        assert!(is_mapped(&fixture));
    }

    /// A subsurface desynchronized after the waiting commit of its parent took its state
    /// along is held behind that commit: its commits count against the wait of its tree.
    #[test]
    fn desynchronized_subsurface_commits_count_against_their_tree() {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        let parent = configured(&mut fixture, &mut client);
        let subsurface = client
            .create_subsurface(parent, (0, 0))
            .expect("a subsurface");
        client
            .set_subsurface_sync(subsurface, true)
            .expect("synchronized");

        let never_readable = PipeBuffer::new(&mut client);
        client
            .ack_configure_and_attach_buffer(parent, never_readable.buffer)
            .expect("the waiting commit, which takes the subsurface along");
        client
            .set_subsurface_sync(subsurface, false)
            .expect("desynchronized");
        for _ in 0..MAX_TREE_COMMITS_WHILE_WAITING {
            client
                .attach_subsurface_shm(subsurface, ShmContents::Zero)
                .expect("a commit held behind it");
        }
        fixture.roundtrip(&mut client).expect("within the limit");
        assert_eq!(fixture.census().count(CLIENTS), 1);

        client
            .attach_subsurface_shm(subsurface, ShmContents::Zero)
            .expect("one commit too many");
        assert_disconnects(&mut fixture, client, &base);
    }

    /// G1c-sync-5: Smithay holds a transaction back only behind an earlier held one that
    /// shares a surface with it. A desynchronized subsurface's commit holds only its own
    /// surface, so while it waits its parent's commits apply at once and do not count
    /// against its wait, however many there are.
    #[test]
    fn a_parents_commits_while_its_desynchronized_subsurface_waits_do_not_count() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let parent = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        let output = fixture.output_id();
        let subsurface = client
            .create_subsurface(parent, (0, 0))
            .expect("a subsurface");
        client
            .set_subsurface_sync(subsurface, false)
            .expect("desynchronized");
        client.commit(parent).expect("the subsurface applies");

        let never_readable = PipeBuffer::new(&mut client);
        client
            .attach_subsurface_buffer(subsurface, never_readable.buffer)
            .expect("the waiting commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(fixture.census().count(FENCE_WAITS), 1);
        fixture.state_mut().take_client_commit(output);
        for commit in 0..2 * MAX_TREE_COMMITS_WHILE_WAITING {
            client
                .request_frame(parent)
                .expect("a commit of the parent");
            fixture.roundtrip(&mut client).expect("still connected");
            assert!(
                fixture.state_mut().take_client_commit(output).is_some(),
                "the parent's commit {commit} applies at once"
            );
        }

        assert_eq!(fixture.census().count(CLIENTS), 1);
        assert_eq!(
            fixture.census().count(FENCE_WAITS),
            1,
            "the subsurface waits"
        );
    }

    /// judgment-log 135 (F6): an orphaned subsurface (its wl_subsurface destroyed) is
    /// desynchronized, the root of a tree of its own: with a wait pending on its own commit,
    /// its later commits are held behind it and count against that tree, as a toplevel's do;
    /// its old parent's commits apply at once and do not (G1c-sync-5).
    #[test]
    fn an_orphaned_subsurfaces_commits_count_against_its_own_tree() {
        use wayland_client::backend::WaylandError;

        use crate::testkit::client::ClientError;
        use crate::testkit::fixture::FixtureError;

        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let parent = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        let subsurface = client
            .create_subsurface(parent, (0, 0))
            .expect("a subsurface");
        client.commit(parent).expect("the subsurface applies");
        client
            .destroy_subsurface_role(subsurface)
            .expect("an orphan");

        let never_readable = PipeBuffer::new(&mut client);
        client
            .attach_subsurface_buffer(subsurface, never_readable.buffer)
            .expect("the waiting commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let output = fixture.output_id();
        fixture.state_mut().take_client_commit(output);
        for commit in 0..=MAX_TREE_COMMITS_WHILE_WAITING {
            client
                .request_frame(parent)
                .expect("a commit of the old parent");
            fixture.roundtrip(&mut client).expect("still connected");
            assert!(
                fixture.state_mut().take_client_commit(output).is_some(),
                "the old parent's commit {commit} applies at once"
            );
        }
        for _ in 0..MAX_TREE_COMMITS_WHILE_WAITING {
            client
                .unmap_subsurface(subsurface)
                .expect("a commit held behind it");
        }
        fixture.roundtrip(&mut client).expect("within the limit");
        assert_eq!(fixture.census().count(CLIENTS), 1);

        client
            .unmap_subsurface(subsurface)
            .expect("one commit too many");
        let error = match fixture.roundtrip(&mut client) {
            Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => e,
            other => panic!("not a protocol error: {other:?}"),
        };
        assert_eq!(
            (error.object_interface.as_str(), error.code),
            ("wl_display", 2)
        );
        let in_tree =
            format!("more than {MAX_TREE_COMMITS_WHILE_WAITING} commits in a surface tree");
        assert!(error.message.starts_with(&in_tree), "{error:?}");
    }

    /// The limit counts from the oldest wait still pending: a client that always has a
    /// fence pending, as a GPU-bound client without vsync does, is never disconnected.
    #[test]
    fn a_client_whose_fences_keep_signalling_stays_connected() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = configured(&mut fixture, &mut client);
        let buffers = [PipeBuffer::new(&mut client), PipeBuffer::new(&mut client)];

        client
            .ack_configure_and_attach_buffer(toplevel, buffers[0].buffer)
            .expect("the first commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        for round in 0..2 * MAX_TREE_COMMITS_WHILE_WAITING as usize {
            let (waiting, next) = (&buffers[round % 2], &buffers[(round + 1) % 2]);
            client
                .attach_buffer(toplevel, next.buffer)
                .expect("a commit that waits too");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            waiting.signal();
            fixture.roundtrip(&mut client).expect("still connected");
            assert_eq!(fixture.census().count(FENCE_WAITS), 1, "round {round}");
            waiting.rearm();
        }

        buffers[0].signal();
        buffers[1].signal();
        fixture.roundtrip(&mut client).expect("still connected");
        assert_eq!(fixture.census().count(FENCE_WAITS), 0);
        assert!(is_mapped(&fixture));
    }

    /// J-10138 (judgment-log 135): the client whose commit's fence wait cannot be made is
    /// told why before it is disconnected: wl_display's `no_memory`, with the reason.
    #[test]
    fn a_client_whose_fence_wait_cannot_be_made_is_told_no_memory() {
        use wayland_client::backend::WaylandError;

        use crate::testkit::client::ClientError;
        use crate::testkit::fixture::FixtureError;

        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = configured(&mut fixture, &mut client);
        let never_readable = PipeBuffer::new(&mut client);
        fixture.state_mut().fail_fence_waits(1);
        client
            .ack_configure_and_attach_buffer(toplevel, never_readable.buffer)
            .expect("the buffer commit");

        let error = match fixture.roundtrip(&mut client) {
            Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => e,
            other => panic!("not a protocol error: {other:?}"),
        };

        assert_eq!(
            (error.object_interface.as_str(), error.code),
            ("wl_display", 2)
        );
        assert!(
            error
                .message
                .starts_with("cannot wait for a dmabuf fence: "),
            "{error:?}"
        );
    }

    /// A commit whose fence wait cannot be made (kokeWM is out of fds: a plane, the acquire
    /// point's eventfd or the departure pipe cannot be duplicated) is never applied, as its
    /// buffer may not be ready, and its client is disconnected (B2-03). The window that
    /// commit would map would take the keyboard: another client's window keeps it throughout.
    #[test]
    fn a_commit_whose_fence_wait_cannot_be_made_is_never_applied_and_its_client_is_cut() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut witness = fixture.connect().expect("a witness");
        fixture
            .map_toplevel(&mut witness)
            .expect("the witness's window, which takes the keyboard");
        assert!(
            witness.keyboard_focus().is_some(),
            "the premise: the witness has the keyboard"
        );
        witness.take_seat_events();
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        let toplevel = configured(&mut fixture, &mut client);

        let never_readable = PipeBuffer::new(&mut client);
        fixture.state_mut().fail_fence_waits(1);
        client
            .ack_configure_and_attach_buffer(toplevel, never_readable.buffer)
            .expect("the buffer commit");
        fixture
            .dispatch_requests(&client)
            .expect("the commit is dispatched");
        assert_eq!(fixture.census().count(FENCE_WAITS), 0, "no wait is made");
        assert_disconnects(&mut fixture, client, &base);

        fixture.roundtrip(&mut witness).expect("the witness stays");
        let lost_keyboard = witness
            .take_seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::KeyboardLeave { .. }));
        assert!(
            !lost_keyboard,
            "the commit was applied: its window took the keyboard"
        );
    }
}
