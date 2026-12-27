// SPDX-License-Identifier: GPL-3.0-or-later
//! The byte stream to a policy process: whole frames out, without ever blocking (what the
//! peer does not read yet waits here, up to a cap), and whole frames in.

use std::io::{self, Read};
use std::os::unix::net::UnixStream;

use koke_policy::contract::{FromPolicy, ToPolicy};
use koke_policy::wire::{Decoder, Encoder, WireError};
use rustix::net::{SendFlags, Shutdown};

/// How many bytes one read takes at most.
const READ_CHUNK: usize = 64 * 1024;
/// How many bytes one [`Channel::receive`] reads at most: the rest waits for the next one,
/// so that a peer that writes without end does not hold the loop.
const READ_BUDGET: usize = 16 * READ_CHUNK;

/// Why a channel cannot go on. After any of them, the connection is over.
#[derive(Debug, thiserror::Error)]
pub(super) enum ChannelError {
    /// The peer closed its end.
    #[error("the policy closed the connection")]
    Closed,
    /// More than the cap waits for the peer to read it.
    #[error("the policy does not read: over {cap} bytes wait for it")]
    Unread { cap: usize },
    #[error(transparent)]
    Io(#[from] io::Error),
    /// A message cannot be framed, or the peer sent a frame over the cap.
    #[error(transparent)]
    Wire(#[from] WireError),
}

/// One connection's stream: see the module documentation.
#[derive(Debug)]
pub(super) struct Channel {
    stream: UnixStream,
    encoder: Encoder,
    decoder: Decoder,
    /// The bytes the peer has not taken yet, in order.
    outgoing: Vec<u8>,
    /// Reusable read scratch buffer to avoid 64 KiB heap allocation + zeroing per readable event.
    read_buf: Vec<u8>,
    /// How many bytes may wait in `outgoing`.
    cap: usize,
}

impl Channel {
    /// The channel on `stream`, made non-blocking, that lets at most `cap` bytes wait for
    /// the peer.
    pub(super) fn new(stream: UnixStream, cap: usize) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            encoder: Encoder::default(),
            decoder: Decoder::default(),
            outgoing: Vec::new(),
            read_buf: Vec::new(),
            cap,
        })
    }

    /// Sends `msg`: writes what the peer takes now, and keeps the rest for [`Self::flush`].
    pub(super) fn send(&mut self, msg: ToPolicy) -> Result<(), ChannelError> {
        let frames = self.encoder.frames(msg)?;
        if self.outgoing.is_empty() {
            self.outgoing = frames;
        } else {
            self.outgoing.extend_from_slice(&frames);
        }
        self.flush()?;
        if self.outgoing.len() > self.cap {
            return Err(ChannelError::Unread { cap: self.cap });
        }
        Ok(())
    }

    /// Writes what waits for the peer, as far as it takes it now.
    pub(super) fn flush(&mut self) -> Result<(), ChannelError> {
        let mut written = 0;
        let result = loop {
            if written == self.outgoing.len() {
                break Ok(());
            }
            // Never SIGPIPE: a peer that went is an error here.
            match rustix::net::send(&self.stream, &self.outgoing[written..], SendFlags::NOSIGNAL) {
                Ok(n) => written += n,
                Err(rustix::io::Errno::INTR) => {}
                Err(rustix::io::Errno::AGAIN) => break Ok(()),
                Err(e) => break Err(ChannelError::Io(e.into())),
            }
        };
        self.outgoing.drain(..written);
        result
    }

    /// Reads what the peer sent, up to [`READ_BUDGET`] bytes, and adds the whole messages
    /// to `out`. A frame that holds no valid message is skipped (a newer kind of message,
    /// say). An error comes after the messages read before it.
    pub(super) fn receive(&mut self, out: &mut Vec<FromPolicy>) -> Result<(), ChannelError> {
        if self.read_buf.len() != READ_CHUNK {
            self.read_buf.resize(READ_CHUNK, 0);
        }
        let mut read = 0;
        let status = loop {
            if read >= READ_BUDGET {
                break Ok(());
            }
            match self.stream.read(&mut self.read_buf) {
                Ok(0) => break Err(ChannelError::Closed),
                Ok(n) => {
                    read += n;
                    self.decoder.push(&self.read_buf[..n]);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break Ok(()),
                Err(e) => break Err(ChannelError::Io(e)),
            }
        };
        loop {
            match self.decoder.next_message::<FromPolicy>() {
                Ok(Some(msg)) => out.push(msg),
                Ok(None) => break,
                Err(e @ WireError::TooLarge { .. }) => return Err(e.into()),
                Err(e) => tracing::warn!(%e, "skipping a message of the policy"),
            }
        }
        status
    }

    /// Ends the connection both ways, for every copy of the stream: the peer reads its end,
    /// and a watch of this end sees it hang up.
    pub(super) fn shut_down(&self) {
        // Already shut down or gone, which is what was wanted.
        let _ = rustix::net::shutdown(&self.stream, Shutdown::Both);
    }
}
