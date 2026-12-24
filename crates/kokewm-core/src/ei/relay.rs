// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands between a client's socket and `reis`, which reads a socket until it is empty
//! and keeps every file descriptor that comes with it: a client could hold the loop, or use
//! up kokeWM's descriptors. `reis` has one end of a pair of sockets of our own instead. A
//! bounded amount at a time goes into the other, without descriptors: no request has one.

use std::io::{self, ErrorKind, IoSlice, IoSliceMut, Read as _, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use rustix::io::Errno;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, Shutdown, recvmsg, sendmsg, shutdown,
};

/// How much goes through at a time: far less than a socket holds.
const PIECE: usize = 16 * 1024;
/// How many descriptors one message has at most (Linux's `SCM_MAX_FD`).
const MOST_FDS: usize = 253;

pub(super) struct Relay {
    client: UnixStream,
    inner: UnixStream,
    /// What the client's socket did not take yet, and the descriptors that go with it.
    left: Vec<u8>,
    fds: Vec<OwnedFd>,
}

impl Relay {
    /// A relay, the socket for `reis`, and the client's.
    pub(super) fn open() -> io::Result<(Self, UnixStream, UnixStream)> {
        let (client, theirs) = UnixStream::pair()?;
        let (inner, ours) = UnixStream::pair()?;
        client.set_nonblocking(true)?;
        inner.set_nonblocking(true)?;
        let relay = Self {
            client,
            inner,
            left: Vec::new(),
            fds: Vec::new(),
        };
        Ok((relay, ours, theirs))
    }

    /// Hands `reis` the next piece of what the client sent; false once the client closed its
    /// end and all of it came.
    pub(super) fn take_in(&mut self) -> io::Result<bool> {
        let mut piece = [0; PIECE];
        // Descriptors that come with what `read` takes are closed.
        match self.client.read(&mut piece) {
            Ok(0) => Ok(false),
            // `reis` empties its end each time: there is room.
            Ok(len) => self.inner.write_all(&piece[..len]).map(|()| true),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                Ok(true)
            }
            Err(e) if e.kind() == ErrorKind::ConnectionReset => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Sends the client what `reis` wrote; false while the client's socket is full. To a
    /// client that closed its end it goes nowhere: what that sent before is to be read still.
    pub(super) fn send_out(&mut self) -> rustix::io::Result<bool> {
        loop {
            if self.left.is_empty() && !self.fetch()? {
                return Ok(true);
            }
            match self.send() {
                Ok(sent) => {
                    self.fds.clear();
                    self.left.drain(..sent);
                }
                Err(Errno::AGAIN) => return Ok(false),
                Err(Errno::PIPE | Errno::CONNRESET) => {
                    self.fds.clear();
                    self.left.clear();
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Takes the next piece of what `reis` wrote; false without one.
    fn fetch(&mut self) -> rustix::io::Result<bool> {
        let mut piece = [0; PIECE];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MOST_FDS))];
        let mut with = RecvAncillaryBuffer::new(&mut space);
        let mut into = [IoSliceMut::new(&mut piece)];
        let got = match recvmsg(&self.inner, &mut into, &mut with, RecvFlags::CMSG_CLOEXEC) {
            Ok(got) => got.bytes,
            Err(Errno::AGAIN) => 0,
            Err(e) => return Err(e),
        };
        for message in with.drain() {
            if let RecvAncillaryMessage::ScmRights(fds) = message {
                self.fds.extend(fds);
            }
        }
        self.left.extend_from_slice(&piece[..got]);
        Ok(got != 0)
    }

    fn send(&self) -> rustix::io::Result<usize> {
        let fds: Vec<BorrowedFd<'_>> = self.fds.iter().map(AsFd::as_fd).collect();
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MOST_FDS))];
        let mut with = SendAncillaryBuffer::new(&mut space);
        if !fds.is_empty() {
            with.push(SendAncillaryMessage::ScmRights(&fds));
        }
        let piece = [IoSlice::new(&self.left)];
        sendmsg(&self.client, &piece, &mut with, SendFlags::NOSIGNAL)
    }
}

/// The client's socket, to wait for what it sends.
impl AsFd for Relay {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.client.as_fd()
    }
}

impl Drop for Relay {
    /// The client hears of the end also under a duplicate of its socket's descriptor that is
    /// still polled.
    fn drop(&mut self) {
        let _ = shutdown(&self.client, Shutdown::Both);
    }
}
