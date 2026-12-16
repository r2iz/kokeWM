// SPDX-License-Identifier: GPL-3.0-or-later
//! A subscriber's client for the tests: every line it reads must be whole JSON, in a stream
//! [`EventStream`] finds well-formed (`seq` and the chunks).

use std::io::{ErrorKind, Read};
use std::os::unix::net::UnixStream;

use koke_ipc::event::{Event, Snapshot};
use koke_ipc::{EventStream, LineCodec, Received, Value};

/// The client's end of a subscription.
pub(in crate::app::ipc) struct StreamClient {
    pub(in crate::app::ipc) stream: UnixStream,
    codec: LineCodec,
    events: EventStream,
    /// Every byte it read.
    pub(in crate::app::ipc) bytes: Vec<u8>,
    pub(in crate::app::ipc) received: Vec<Received>,
}

impl StreamClient {
    /// The client of `stream` (made non-blocking).
    pub(in crate::app::ipc) fn new(stream: UnixStream) -> Self {
        stream.set_nonblocking(true).expect("non-blocking");
        Self {
            stream,
            codec: LineCodec::default(),
            events: EventStream::default(),
            bytes: Vec::new(),
            received: Vec::new(),
        }
    }

    /// Reads what its socket holds, at most `room` bytes: whether the server closed it.
    pub(in crate::app::ipc) fn read(&mut self, room: usize) -> bool {
        let mut buf = [0; 4096];
        let mut taken = 0;
        let closed = loop {
            if taken >= room {
                break false;
            }
            let n = buf.len().min(room - taken);
            match self.stream.read(&mut buf[..n]) {
                Ok(0) => break true,
                Ok(n) => {
                    taken += n;
                    self.codec.push(&buf[..n]);
                    self.bytes.extend_from_slice(&buf[..n]);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break false,
                Err(e) if e.kind() == ErrorKind::ConnectionReset => break true,
                Err(e) => panic!("the client cannot read: {e}"),
            }
        };
        while let Some(line) = self.codec.next_value::<Value>().expect("whole JSON lines") {
            if let Some(received) = self.events.push(line).expect("a well-formed stream") {
                self.received.push(received);
            }
        }
        closed
    }

    /// What its socket holds that it did not read yet, left there.
    pub(in crate::app::ipc) fn unread(&self) -> Vec<u8> {
        let mut buf = vec![0; 1 << 20];
        match rustix::net::recv(
            &self.stream,
            &mut buf,
            rustix::net::RecvFlags::PEEK | rustix::net::RecvFlags::DONTWAIT,
        ) {
            Ok((n, _)) => buf.truncate(n),
            Err(rustix::io::Errno::AGAIN) => buf.clear(),
            Err(e) => panic!("the client cannot peek: {e}"),
        }
        buf
    }

    /// Reads all its socket holds: whether the server closed it.
    pub(in crate::app::ipc) fn read_all(&mut self) -> bool {
        self.read(usize::MAX)
    }

    pub(in crate::app::ipc) fn syncs(&self) -> Vec<&Snapshot> {
        self.received
            .iter()
            .filter_map(|r| match r {
                Received::Sync { snapshot, .. } => Some(snapshot),
                _ => None,
            })
            .collect()
    }

    pub(in crate::app::ipc) fn lags(&self) -> Vec<u64> {
        self.received
            .iter()
            .filter_map(|r| match r {
                Received::Lagged { lost, .. } => Some(*lost),
                _ => None,
            })
            .collect()
    }

    pub(in crate::app::ipc) fn events(&self) -> Vec<&Event> {
        self.received
            .iter()
            .filter_map(|r| match r {
                Received::Event { event, .. } => Some(event),
                _ => None,
            })
            .collect()
    }
}
