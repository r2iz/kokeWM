// SPDX-License-Identifier: GPL-3.0-or-later
//! What stands between a client's socket and `reis`, which reads a socket until it is empty
//! and keeps every file descriptor that comes with it: a client could hold the loop, or use
//! up kokeWM's descriptors. `reis` has one end of a pair of sockets of our own instead. A
//! bounded amount at a time goes into the other, without descriptors: no request has one.
//!
//! What goes out is cut between messages only, a keymap's descriptor with its message: libei
//! takes what one read brings for whole messages, and ends the connection over half of one.

use std::collections::VecDeque;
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
/// The size of a message's header: the object (8 bytes), the length with the header (4) and
/// the opcode (4), in the machine's byte order.
const HEADER: usize = 16;
/// `ei_keyboard.keymap`, the one event with a descriptor.
const KEYMAP: u32 = 1;

pub(super) struct Relay {
    client: UnixStream,
    inner: UnixStream,
    /// What the client's socket did not take yet: whole messages, but for the last, and
    /// before them the rest of those it took a part of.
    left: Vec<u8>,
    /// How much that rest is.
    begun: usize,
    /// The descriptors of the messages in `left` and of those after them, in their order.
    fds: VecDeque<OwnedFd>,
    /// The keyboards whose keymap has not gone out yet, in order.
    keymaps: VecDeque<u64>,
    /// The client closed its end: nothing goes out to it any more.
    deaf: bool,
}

/// The messages that go out together.
#[derive(Debug, Default, PartialEq, Eq)]
struct Whole {
    len: usize,
    keymaps: usize,
}

impl Relay {
    /// A relay, the socket for `reis`, and the client's.
    pub(super) fn open() -> io::Result<(Self, UnixStream, UnixStream)> {
        let (client, theirs) = UnixStream::pair()?;
        let (inner, ours) = UnixStream::pair()?;
        client.set_nonblocking(true)?;
        inner.set_nonblocking(true)?;
        // libei reads until there is no more, and leaves the flag to who gives the socket.
        theirs.set_nonblocking(true)?;
        let relay = Self {
            client,
            inner,
            left: Vec::new(),
            begun: 0,
            fds: VecDeque::new(),
            keymaps: VecDeque::new(),
            deaf: false,
        };
        Ok((relay, ours, theirs))
    }

    /// The keyboard `object` was told its keymap: a descriptor goes with that message.
    pub(super) fn keymap_told(&mut self, object: u64) {
        self.keymaps.push_back(object);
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
        while !self.deaf {
            let whole = match self.begun {
                0 => whole(&self.left, &self.keymaps),
                len => Whole { len, keymaps: 0 },
            };
            if whole.len == 0 {
                if !self.fetch()? {
                    return Ok(true);
                }
                continue;
            }
            match self.send(&whole) {
                Ok(sent) => {
                    self.begun = whole.len - sent;
                    self.left.drain(..sent);
                    self.fds.drain(..whole.keymaps.min(self.fds.len()));
                    self.keymaps.drain(..whole.keymaps);
                }
                Err(Errno::AGAIN) => return Ok(false),
                Err(Errno::PIPE | Errno::CONNRESET) => self.deaf = true,
                Err(e) => return Err(e),
            }
        }
        loop {
            self.left.clear();
            self.fds.clear();
            self.keymaps.clear();
            if !self.fetch()? {
                return Ok(true);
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

    fn send(&self, whole: &Whole) -> rustix::io::Result<usize> {
        let fds = self.fds.iter().take(whole.keymaps);
        let fds: Vec<BorrowedFd<'_>> = fds.map(AsFd::as_fd).collect();
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MOST_FDS))];
        let mut with = SendAncillaryBuffer::new(&mut space);
        if !fds.is_empty() {
            with.push(SendAncillaryMessage::ScmRights(&fds));
        }
        let piece = [IoSlice::new(&self.left[..whole.len])];
        sendmsg(&self.client, &piece, &mut with, SendFlags::NOSIGNAL)
    }
}

/// The whole messages `bytes` begins with, and how many of them are the keymaps of the first
/// of `keymaps`, one each.
fn whole(bytes: &[u8], keymaps: &VecDeque<u64>) -> Whole {
    let mut whole = Whole::default();
    while let Some(header) = bytes[whole.len..].first_chunk::<HEADER>() {
        let [object @ .., _, _, _, _, _, _, _, _] = header;
        let word = |at: usize| {
            u32::from_ne_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
        };
        let len = usize::try_from(word(8)).unwrap_or(usize::MAX).max(HEADER);
        if len > bytes.len() - whole.len {
            break;
        }
        whole.len += len;
        let next = keymaps.get(whole.keymaps);
        if word(12) == KEYMAP && next == Some(&u64::from_ne_bytes(*object)) {
            whole.keymaps += 1;
        }
    }
    whole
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

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs::File;

    use super::*;

    fn message(object: u64, opcode: u32, len: usize) -> Vec<u8> {
        let mut message = object.to_ne_bytes().to_vec();
        message.extend(u32::try_from(len).unwrap().to_ne_bytes());
        message.extend(opcode.to_ne_bytes());
        message.resize(len, 0);
        message
    }

    /// What libei takes in at once, and how many descriptors came with it: it reads 1024
    /// bytes at a time until a read brings less.
    fn read(socket: &UnixStream) -> (Vec<u8>, usize) {
        let (mut batch, mut fds) = (Vec::new(), 0);
        loop {
            let mut bytes = [0; 1024];
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(8))];
            let mut with = RecvAncillaryBuffer::new(&mut space);
            let into = &mut [IoSliceMut::new(&mut bytes)];
            let got = recvmsg(socket, into, &mut with, RecvFlags::CMSG_CLOEXEC);
            let got = got.map_or(0, |got| got.bytes);
            for message in with.drain() {
                if let RecvAncillaryMessage::ScmRights(sent) = message {
                    fds += sent.count();
                }
            }
            batch.extend_from_slice(&bytes[..got]);
            if got < bytes.len() {
                return (batch, fds);
            }
        }
    }

    #[test]
    fn the_clients_socket_does_not_block() {
        let (_relay, _ours, theirs) = Relay::open().unwrap();
        let flags = rustix::fs::fcntl_getfl(&theirs).unwrap();
        assert!(flags.contains(rustix::fs::OFlags::NONBLOCK));
    }

    /// What `reis` writes into `ours`: `bytes`, with a descriptor at their beginning.
    fn write(ours: &UnixStream, bytes: &[u8]) {
        let file = File::open("/dev/null").unwrap();
        let fds = [file.as_fd()];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut with = SendAncillaryBuffer::new(&mut space);
        assert!(with.push(SendAncillaryMessage::ScmRights(&fds)));
        let sent = sendmsg(ours, &[IoSlice::new(bytes)], &mut with, SendFlags::empty());
        assert_eq!(sent, Ok(bytes.len()));
    }

    /// Nothing is kept for a client that hung up in the middle of what it is told, whatever
    /// it goes on to ask for.
    #[test]
    fn nothing_is_kept_for_a_client_that_reads_no_more() {
        const KEYBOARD: u64 = 7;
        let (mut relay, ours, theirs) = Relay::open().unwrap();
        // It is behind, and the last message it is to have has come in part.
        while relay.left.is_empty() {
            write(&ours, &message(3, 2, PIECE - 24).repeat(4));
            relay.send_out().unwrap();
        }
        assert_ne!(relay.left.len() % (PIECE - 24), 0, "in part");
        theirs.shutdown(std::net::Shutdown::Read).unwrap();
        for _ in 0..100 {
            relay.keymap_told(KEYBOARD);
            // What a header would be here is a length that never comes.
            write(&ours, &[0xff; 1000]);
            assert_eq!(relay.send_out(), Ok(true));
            let kept = (relay.left.len(), relay.fds.len(), relay.keymaps.len());
            assert_eq!(kept, (0, 0, 0));
        }
    }

    /// A socket that takes a part of a piece gets the rest of it next.
    #[test]
    fn a_piece_goes_on_where_the_socket_left_it() {
        let (mut relay, ours, theirs) = Relay::open().unwrap();
        rustix::net::sockopt::set_socket_send_buffer_size(&relay.client, 4096).unwrap();
        // In the middle of one, the next length would be past the end.
        let filled = |n| {
            let mut message = message(n, 2, 100);
            message[HEADER..].fill(0xff);
            message
        };
        let bytes: Vec<u8> = (0..400).flat_map(filled).collect();
        write(&ours, &bytes);
        let (mut got, mut begun) = (Vec::new(), false);
        while got.len() < bytes.len() {
            relay.send_out().unwrap();
            begun |= relay.begun > 0;
            let (batch, _) = read(&theirs);
            assert!(!batch.is_empty(), "it goes on");
            got.extend(batch);
        }
        assert_eq!(got, bytes);
        assert!(begun, "the socket took a part");
    }

    /// A client that was behind reads what there is each time its socket is full: that ends
    /// with a message, and the keymap's descriptor is there with its own.
    #[test]
    fn what_goes_out_is_cut_between_messages() {
        const KEYBOARD: u64 = 0xff00_0000_0000_0007;
        const LAST: usize = 20_000;
        let (mut relay, ours, theirs) = Relay::open().unwrap();
        ours.set_nonblocking(true).unwrap();
        let mut told: Vec<_> = (0..LAST).map(|n| message(3, 2, 20 + n % 9 * 4)).collect();
        // The first is of an object that is no keyboard with a keymap to come.
        told[3] = message(9, KEYMAP, 24);
        told[LAST - 50] = message(KEYBOARD, KEYMAP, 24);
        relay.keymap_told(KEYBOARD);
        let edges: HashSet<usize> = told
            .iter()
            .scan(0, |end, message| {
                *end += message.len();
                Some(*end)
            })
            .collect();
        let bytes = told.concat();

        // `reis` sends its descriptors with the first of what it has to write.
        let file = File::open("/dev/null").unwrap();
        let mut fds = vec![file.as_fd()];
        let (mut written, mut got, mut batches) = (0, Vec::new(), 0);
        while got.len() < bytes.len() {
            if written < bytes.len() {
                let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
                let mut with = SendAncillaryBuffer::new(&mut space);
                if !fds.is_empty() {
                    assert!(with.push(SendAncillaryMessage::ScmRights(&fds)));
                }
                let rest = [IoSlice::new(&bytes[written..])];
                if let Ok(sent) = sendmsg(&ours, &rest, &mut with, SendFlags::empty()) {
                    written += sent;
                    fds.clear();
                }
            }
            relay.send_out().unwrap();
            let (batch, fds) = read(&theirs);
            let keymap = batch
                .windows(HEADER)
                .any(|header| header == &message(KEYBOARD, KEYMAP, 24)[..HEADER]);
            assert_eq!(fds, usize::from(keymap), "the descriptor and its message");
            got.extend(batch);
            batches += 1;
            assert!(batches < LAST, "it goes on");
            assert!(edges.contains(&got.len()), "cut at {}", got.len());
        }
        assert_eq!(got, bytes);
        assert!(batches > 2, "the client was behind");
    }
}
