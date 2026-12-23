// SPDX-License-Identifier: GPL-3.0-or-later
//! A Unix socket read together with the file descriptors its peer sends.

use std::collections::VecDeque;
use std::io::{self, IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use rustix::io::retry_on_intr;
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, recvmsg};

/// Its peer sends at most one file descriptor at a time. Linux delivers it with the first of the
/// bytes it was sent with, and ends that read after them: bytes sent earlier may be in the same
/// read, bytes sent later are not.
pub(crate) struct FdStream {
    stream: UnixStream,
    /// In the order received. `None` is one that did not get here, so that those after it keep
    /// their places.
    received: VecDeque<Option<OwnedFd>>,
}

impl FdStream {
    pub(crate) fn new(stream: UnixStream) -> Self {
        Self {
            stream,
            received: VecDeque::new(),
        }
    }

    pub(crate) fn socket(&self) -> &UnixStream {
        &self.stream
    }

    /// The first file descriptor not taken yet; `None` if there is none or it was cut off.
    pub(crate) fn take_fd(&mut self) -> Option<OwnedFd> {
        self.received.pop_front().flatten()
    }

    /// Closes those not taken.
    pub(crate) fn drop_fds(&mut self) {
        self.received.clear();
    }
}

impl Read for FdStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut ancillary = RecvAncillaryBuffer::new(&mut space);
        let mut buf = [IoSliceMut::new(buf)];
        let read = retry_on_intr(|| {
            let flags = RecvFlags::CMSG_CLOEXEC;
            recvmsg(&self.stream, &mut buf, &mut ancillary, flags)
        })?;
        let mut fds = Vec::new();
        for message in ancillary.drain() {
            if let RecvAncillaryMessage::ScmRights(more) = message {
                fds.extend(more);
            }
        }
        // Some were cut off if there was no room for them here, or no number left for them in
        // this process.
        let cut = read.flags.contains(ReturnFlags::CTRUNC);
        if cut || !fds.is_empty() {
            let whole = !cut && fds.len() == 1;
            self.received.push_back(fds.pop().filter(|_| whole));
        }
        Ok(read.bytes)
    }
}

impl Write for FdStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
