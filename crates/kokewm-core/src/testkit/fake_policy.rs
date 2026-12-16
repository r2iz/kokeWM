// SPDX-License-Identifier: GPL-3.0-or-later
//! A policy host as a test plays it: the far end of a policy connection, speaking the
//! contract's frames (`koke_policy::wire`) on the test's own thread. kokeWM's end never
//! blocks, so what it sent is there to read at once.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use koke_policy::contract::{FromPolicy, Hello, ToPolicy};
use koke_policy::wire::{Decoder, Encoder};

/// How long [`FakePolicy::recv`] waits for a message.
const PATIENCE: Duration = Duration::from_secs(5);

/// The host end of a policy connection: see the module documentation.
pub(crate) struct FakePolicy {
    stream: UnixStream,
    decoder: Decoder,
    /// The peer closed the connection.
    closed: bool,
}

impl FakePolicy {
    /// A connected pair: kokeWM's end, and the host's.
    pub(crate) fn pair() -> io::Result<(UnixStream, Self)> {
        let (ours, theirs) = UnixStream::pair()?;
        Ok((
            ours,
            Self {
                stream: theirs,
                decoder: Decoder::default(),
                closed: false,
            },
        ))
    }

    /// Sends `msg` to kokeWM.
    pub(crate) fn send(&mut self, msg: FromPolicy) {
        let frame = Encoder::default().encode(msg).expect("a frame");
        self.stream
            .write_all(&frame)
            .expect("kokeWM's end takes it");
    }

    /// Sends `bytes` to kokeWM as they are (a frame that is not one, say).
    pub(crate) fn send_raw(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).expect("kokeWM's end takes it");
    }

    /// Says `Hello` as a host of the second stage of the contract (version 2 only), the lowest
    /// kokeWM speaks (k = 2).
    pub(crate) fn hello(&mut self) {
        self.hello_in(2);
    }

    /// Says `Hello` as a host that speaks `version` only.
    pub(crate) fn hello_in(&mut self, version: u32) {
        self.send(FromPolicy::Hello(Hello {
            protocol_version: version,
            host_name: "fake".into(),
            min_version: 0,
        }));
    }

    /// The next message kokeWM sent, waiting for it [`PATIENCE`] at most; `None` once
    /// kokeWM closed the connection (or nothing came).
    pub(crate) fn recv(&mut self) -> Option<ToPolicy> {
        self.read_until(PATIENCE)
    }

    /// The messages kokeWM has sent and this end has not read, without waiting.
    pub(crate) fn pending(&mut self) -> Vec<ToPolicy> {
        std::iter::from_fn(|| self.read_until(Duration::ZERO)).collect()
    }

    /// Whether kokeWM closed the connection, once what it sent before is read (waits
    /// [`PATIENCE`] at most).
    pub(crate) fn is_closed(&mut self) -> bool {
        while !self.closed {
            if self.read_until(PATIENCE).is_none() {
                break;
            }
        }
        self.closed
    }

    /// Asks the kernel to keep as little as it can of what kokeWM sends unread, so that
    /// kokeWM's own queue fills soon when this end does not read.
    pub(crate) fn shrink_buffers(&self, kokewm: &UnixStream) {
        for stream in [&self.stream, kokewm] {
            rustix::net::sockopt::set_socket_send_buffer_size(stream, 0).expect("SO_SNDBUF");
            rustix::net::sockopt::set_socket_recv_buffer_size(stream, 0).expect("SO_RCVBUF");
        }
    }

    /// The next whole message, reading for `patience` at most (not at all for zero).
    fn read_until(&mut self, patience: Duration) -> Option<ToPolicy> {
        loop {
            if let Some(msg) = self.decoder.next_message().expect("a valid frame") {
                return Some(msg);
            }
            if self.closed {
                return None;
            }
            let mut chunk = [0; 4096];
            let read = if patience.is_zero() {
                self.stream.set_nonblocking(true).expect("non-blocking");
                let read = self.stream.read(&mut chunk);
                self.stream.set_nonblocking(false).expect("blocking");
                read
            } else {
                self.stream
                    .set_read_timeout(Some(patience))
                    .expect("a timeout");
                self.stream.read(&mut chunk)
            };
            match read {
                Ok(0) => self.closed = true,
                Ok(n) => self.decoder.push(&chunk[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return None;
                }
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => self.closed = true,
                Err(e) => panic!("reading kokeWM's messages: {e}"),
            }
        }
    }
}

/// The host hangs up as it goes: its end is shut down, not only closed, since a process
/// another test forks holds a copy of the socket until it execs.
impl Drop for FakePolicy {
    fn drop(&mut self) {
        // Already shut down by kokeWM's end, which is what was wanted.
        let _ = rustix::net::shutdown(&self.stream, rustix::net::Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{ErrorKind, Read};

    use super::FakePolicy;

    /// A host the test drops hangs up though a copy of its socket lives on: a process
    /// another test forks holds one until it execs, so the close of the last descriptor
    /// would come late.
    #[test]
    fn a_host_dropped_hangs_up_while_a_copy_of_its_socket_lives() {
        let (mut ours, host) = FakePolicy::pair().expect("a socket pair");
        let forked = host.stream.try_clone().expect("a copy");
        drop(host);
        ours.set_nonblocking(true).expect("non-blocking");
        let read = ours.read(&mut [0; 1]);
        assert!(
            matches!(read, Ok(0))
                || read
                    .as_ref()
                    .is_err_and(|e| e.kind() == ErrorKind::ConnectionReset),
            "kokeWM's end reads the hang-up: {read:?}"
        );
        drop(forked);
    }
}
