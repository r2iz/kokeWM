// SPDX-License-Identifier: GPL-3.0-or-later
//! What an image-copy frame into a client's dmabuf waits for before it rides (ADR-010
//! decision 11 as amended by CP-M3-1b's E1-01; ADR-015): the pending readers and writers of
//! its buffer, as one sync_file per plane (`EXPORT_SYNC_FILE(WRITE)`, a snapshot when the
//! frame came), waited for in the loop. The renderer then writes the buffer without waiting
//! for its implicit fences on the GPU (`koke_gpu::GpuDevice::import_awaited_target`), so a
//! client that keeps its buffer busy holds its own frame, not the one queue of every output.
//!
//! A wait belongs to its frame: the sink holds its [`DestWaitHandle`], and dropping that
//! (the frame ended, was destroyed, or its session went) removes the wait from the loop at
//! its next dispatch, or before it is registered. A session holds one frame, so one wait.

use std::cell::Cell;
use std::io;
#[cfg(test)]
use std::os::fd::BorrowedFd;
use std::os::fd::OwnedFd;
use std::rc::Rc;

use calloop::generic::Generic;
use calloop::ping::{Ping, PingSource, make_ping};
use calloop::{EventSource, Interest, Mode, Poll, PostAction, Readiness, Token, TokenFactory};
use koke_resource::census::{Census, Tracked};
use smithay::backend::allocator::dmabuf::Dmabuf;

use crate::app::census_keys::CAPTURE_WAITS;

/// One wait of a frame's buffer, among those of the loop.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct DestWaitId(u64);

/// The sink's side of a wait: dropping it gives the wait up.
#[derive(Debug)]
pub(crate) struct DestWaitHandle {
    id: DestWaitId,
    cancelled: Rc<Cell<bool>>,
    ping: Ping,
}

impl DestWaitHandle {
    /// The wait's identity, which the loop's callback is given once it ends.
    pub(crate) fn id(&self) -> DestWaitId {
        self.id
    }
}

impl Drop for DestWaitHandle {
    fn drop(&mut self) {
        self.cancelled.set(true);
        self.ping.ping();
    }
}

/// A one-shot event source that yields its [`DestWaitId`] once every fence fd it watches
/// is readable, and removes itself without yielding once its handle is dropped.
#[derive(Debug)]
pub(crate) struct DestWait {
    id: DestWaitId,
    fences: Vec<Fence>,
    cancel: PingSource,
    cancelled: Rc<Cell<bool>>,
    _tracked: Tracked,
}

#[derive(Debug)]
struct Fence {
    fd: Generic<OwnedFd>,
    readable: bool,
}

/// Makes the waits of one compositor: their identities and their census.
#[derive(Debug)]
pub(crate) struct DestWaits {
    next: u64,
    census: Census,
}

impl DestWaits {
    /// Waits counted in `census` (`capture.waits`).
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            next: 0,
            census: census.clone(),
        }
    }

    /// The wait of a frame into `dmabuf`: its pending readers' and writers' fences, one
    /// sync_file per plane; `None` if none is pending (the frame rides at once). An error if
    /// a plane's fences cannot be exported (it is no dma-buf, or kokeWM is out of fds), or
    /// the wait cannot be made.
    pub(crate) fn for_dmabuf(
        &mut self,
        dmabuf: &Dmabuf,
    ) -> io::Result<Option<(DestWaitHandle, DestWait)>> {
        let mut pending = Vec::new();
        for plane in dmabuf.handles() {
            let users = koke_gpu::pending_users(plane).map_err(io::Error::other)?;
            if !users.is_signaled() {
                pending.push(users.into_fd());
            }
        }
        self.on(pending)
    }

    /// A wait until each of `fds` is readable (a test's stand-in for a buffer's fences);
    /// `None` if each is readable already.
    #[cfg(test)]
    pub(crate) fn for_fds(
        &mut self,
        fds: &[BorrowedFd<'_>],
    ) -> io::Result<Option<(DestWaitHandle, DestWait)>> {
        let pending = fds
            .iter()
            .filter(|fd| !is_readable(**fd))
            .map(|fd| fd.try_clone_to_owned())
            .collect::<io::Result<Vec<_>>>()?;
        self.on(pending)
    }

    fn on(&mut self, fences: Vec<OwnedFd>) -> io::Result<Option<(DestWaitHandle, DestWait)>> {
        if fences.is_empty() {
            return Ok(None);
        }
        let (ping, cancel) = make_ping()?;
        let id = DestWaitId(self.next);
        self.next += 1;
        let cancelled = Rc::new(Cell::new(false));
        let wait = DestWait {
            id,
            fences: fences
                .into_iter()
                .map(|fd| Fence {
                    fd: Generic::new(fd, Interest::READ, Mode::OneShot),
                    readable: false,
                })
                .collect(),
            cancel,
            cancelled: Rc::clone(&cancelled),
            _tracked: self.census.track(CAPTURE_WAITS),
        };
        let handle = DestWaitHandle {
            id,
            cancelled,
            ping,
        };
        Ok(Some((handle, wait)))
    }
}

impl DestWait {
    /// The wait's identity.
    pub(crate) fn id(&self) -> DestWaitId {
        self.id
    }

    /// True once its handle was dropped: nothing waits for it any more.
    pub(crate) fn is_given_up(&self) -> bool {
        self.cancelled.get()
    }
}

#[cfg(test)]
fn is_readable(fd: BorrowedFd<'_>) -> bool {
    use rustix::event::{PollFd, PollFlags, poll};
    use rustix::time::Timespec;
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    matches!(poll(&mut fds, Some(&Timespec::default())), Ok(1))
}

impl EventSource for DestWait {
    type Event = DestWaitId;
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
        F: FnMut(DestWaitId, &mut ()),
    {
        self.cancel
            .process_events(readiness, token, |(), _| {})
            .map_err(io::Error::other)?;
        if self.cancelled.get() {
            return Ok(PostAction::Remove);
        }
        for fence in self.fences.iter_mut().filter(|f| !f.readable) {
            let readable = &mut fence.readable;
            fence.fd.process_events(readiness, token, |_, _| {
                *readable = true;
                Ok(PostAction::Continue)
            })?;
        }
        if !self.fences.iter().all(|f| f.readable) {
            return Ok(PostAction::Continue);
        }
        callback(self.id, &mut ());
        Ok(PostAction::Remove)
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.cancel.register(poll, factory)?;
        for fence in &mut self.fences {
            fence.fd.register(poll, factory)?;
        }
        Ok(())
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.cancel.reregister(poll, factory)?;
        for fence in &mut self.fences {
            fence.fd.reregister(poll, factory)?;
        }
        Ok(())
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.cancel.unregister(poll)?;
        for fence in &mut self.fences {
            fence.fd.unregister(poll)?;
        }
        Ok(())
    }
}
