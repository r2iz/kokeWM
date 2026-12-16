// SPDX-License-Identifier: GPL-3.0-or-later
//! The IPC connections that subscribed to the events (m6-plan 3 の 42, 3 の 43, 4.7): each
//! connection's [`koke_ipc::SubscriberQueue`] within the caps of [`koke_ipc::Subscribers`]
//! (16 subscribers, 8 MiB), written to its socket as the socket takes it.
//!
//! - Once a loop iteration the app observes the state of the kinds the subscribers picked
//!   ([`Subscriptions::wanted`]) and hands it to [`Subscriptions::publish`]: the events from
//!   the observation before go to their subscribers, the subscribers that wait for a snapshot
//!   (their first, or one after they lagged) get one of the state now when the bytes leave room
//!   for it, and every subscriber is written to until its socket would block. The revision of
//!   a snapshot is the number of events published before it.
//! - A subscriber that does not read is never cut off: its queue lags and syncs again. One
//!   whose client went away (a write fails: `EPIPE`, `ECONNRESET`) is dropped at that write;
//!   its connection sees the end too (the socket is shut down), and drops it when its client
//!   hangs up ([`Subscriptions::unsubscribe`]).
//! - The census counts each subscriber (`ipc.subscribers`) with the bytes it holds of its own
//!   (its line in mid-send and its queued events; the snapshots it shares are not counted).

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};

use koke_ipc::event::EventKind;
use koke_ipc::{
    ErrorCode, Response, SubscribeError, SubscriberLimits, SubscriberQueue, Subscribers,
};
use koke_resource::census::{Census, Tracked};
use rustix::net::SendFlags;

use super::observed::{Observed, changes};
use crate::app::census_keys::IPC_SUBSCRIBERS;

/// An IPC connection, as the subscriptions name it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ConnectionKey(u64);

impl ConnectionKey {
    /// A key no connection had before.
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Why a connection does not subscribe.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SubscribeRefused {
    /// The caps on the subscribers' number and bytes.
    #[error(transparent)]
    Limit(#[from] SubscribeError),
    /// The connection's socket cannot be written by the subscriptions.
    #[error("cannot stream to the connection: {0}")]
    Socket(#[source] io::Error),
}

impl SubscribeRefused {
    /// The error answer that tells the client.
    pub(crate) fn answer(&self) -> Response {
        let code = match self {
            Self::Limit(SubscribeError::Already) => ErrorCode::BadRequest,
            Self::Limit(_) => ErrorCode::Refused,
            Self::Socket(_) => ErrorCode::Failed,
        };
        Response::error(code, self.to_string())
    }
}

/// Whether a subscriber's client is still there after a write.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Flushed {
    /// It took what it could; the rest waits for its socket.
    Open,
    /// It went away (or was no subscriber): dropped.
    Gone,
}

/// One subscriber's socket and what the census counts of it.
#[derive(Debug)]
struct Member {
    /// A copy of the connection's socket.
    stream: UnixStream,
    /// The kinds it picked; none: every kind.
    kinds: Vec<EventKind>,
    tracked: Tracked,
    /// The bytes `tracked` counts.
    bytes: u64,
}

/// The subscribers and the state they were told of (see the module).
#[derive(Debug)]
pub(crate) struct Subscriptions {
    subscribers: Subscribers<ConnectionKey>,
    members: BTreeMap<ConnectionKey, Member>,
    /// The latest observation, while any subscriber is there.
    observed: Option<Observed>,
    /// The number of events published.
    revision: u64,
    census: Census,
}

impl Subscriptions {
    /// None yet, within the caps of m6-plan 3 の 43, counted in `census`.
    pub(crate) fn new(census: &Census) -> Self {
        Self::with_limits(census, SubscriberLimits::default())
    }

    /// None yet, within `limits`.
    pub(crate) fn with_limits(census: &Census, limits: SubscriberLimits) -> Self {
        Self {
            subscribers: Subscribers::new(limits),
            members: BTreeMap::new(),
            observed: None,
            revision: 0,
            census: census.clone(),
        }
    }

    /// Makes connection `key`, of socket `stream`, a subscriber of `kinds` (none: every
    /// kind). Its snapshot goes out at the next [`Self::publish`].
    pub(crate) fn subscribe(
        &mut self,
        key: ConnectionKey,
        kinds: &[EventKind],
        stream: &UnixStream,
    ) -> Result<(), SubscribeRefused> {
        let stream = stream.try_clone().map_err(SubscribeRefused::Socket)?;
        self.subscribers.subscribe(key, kinds)?;
        tracing::debug!(
            ?kinds,
            subscribers = self.subscribers.len(),
            "an IPC client subscribed"
        );
        self.members.insert(
            key,
            Member {
                stream,
                kinds: kinds.to_vec(),
                tracked: self.census.track(IPC_SUBSCRIBERS),
                bytes: 0,
            },
        );
        Ok(())
    }

    /// Drops connection `key`'s subscription, if it has one, and what it holds.
    pub(crate) fn unsubscribe(&mut self, key: ConnectionKey) {
        if self.members.remove(&key).is_some() {
            self.subscribers.unsubscribe(key);
            tracing::debug!(
                subscribers = self.subscribers.len(),
                "an IPC subscriber went"
            );
        }
        if self.members.is_empty() {
            self.observed = None;
        }
    }

    /// How many subscribers there are.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.members.len()
    }

    /// The kinds some subscriber picked: those to observe (none while nobody subscribes).
    pub(crate) fn wanted(&self) -> BTreeSet<EventKind> {
        let mut wanted = BTreeSet::new();
        for member in self.members.values() {
            if member.kinds.is_empty() {
                return EventKind::ALL.into_iter().collect();
            }
            wanted.extend(member.kinds.iter().copied());
        }
        wanted
    }

    /// The state observed now, of the kinds [`Self::wanted`] gave: its events since the
    /// observation before go out, the snapshots due start, and every subscriber is written to
    /// until its socket would block (see the module).
    pub(crate) fn publish(&mut self, now: Observed) {
        if self.members.is_empty() {
            self.observed = None;
            return;
        }
        if let Some(before) = &self.observed {
            for event in changes(before, &now) {
                if let Err(e) = self.subscribers.publish(&event) {
                    tracing::warn!(%e, kind = ?event.kind(), "an event is not sent");
                }
                self.revision += 1;
            }
        }
        let now = self.observed.insert(now);
        if let Err(e) = self
            .subscribers
            .resync(self.revision, || now.snapshot.clone())
        {
            tracing::warn!(%e, "no snapshot of the state can be sent");
        }
        let keys: Vec<ConnectionKey> = self.members.keys().copied().collect();
        for key in keys {
            self.flush(key);
        }
    }

    /// Writes what subscriber `key` is sent until its socket would block.
    pub(crate) fn flush(&mut self, key: ConnectionKey) -> Flushed {
        let (Some(member), Some(queue)) = (self.members.get_mut(&key), self.subscribers.queue(key))
        else {
            return Flushed::Gone;
        };
        if let Err(e) = write(&member.stream, queue) {
            tracing::debug!(%e, "an IPC subscriber went away");
            // Its connection sees the end at once.
            let _gone = member.stream.shutdown(Shutdown::Both);
            self.unsubscribe(key);
            return Flushed::Gone;
        }
        let bytes = queue.bytes() as u64;
        if bytes != member.bytes {
            member.tracked = self.census.track_bytes(IPC_SUBSCRIBERS, bytes);
            member.bytes = bytes;
        }
        Flushed::Open
    }
}

/// Writes what `queue` offers to `stream` until done or the socket would block. An error
/// means the client went away.
fn write(stream: &UnixStream, queue: &mut SubscriberQueue) -> io::Result<()> {
    loop {
        let bytes = queue.next_write();
        if bytes.is_empty() {
            return Ok(());
        }
        match rustix::net::send(stream, bytes, SendFlags::NOSIGNAL | SendFlags::DONTWAIT) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(n) => queue.wrote(n),
            Err(rustix::io::Errno::AGAIN) => return Ok(()),
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
}
