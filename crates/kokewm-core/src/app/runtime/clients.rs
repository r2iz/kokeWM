// SPDX-License-Identifier: GPL-3.0-or-later
//! The runtime's side of its clients' connections (G1c-rt-a-2): what one wake of the
//! listening socket admits, and the clients recorded for the exit.
//!
//! - One wake admits at most [`ACCEPTS_PER_WAKE`] connections: under a flood of connections
//!   the loop goes on to its other work in between. The socket's source is level-triggered,
//!   so the next wake admits the next ones.
//! - [`TrackedClients`] keeps the clients added, and lets go of those gone only once the
//!   list doubled since it last did (at [`PRUNE_FLOOR`] at least): an addition costs about
//!   two liveness queries, where asking about every recorded client at each addition made a
//!   flood of connections quadratic. It holds at most max([`PRUNE_FLOOR`], twice the count the
//!   latest prune kept); once additions stop, the clients gone since stay recorded until the
//!   next prune (or the exit, which takes them all).

use std::io;
use std::os::unix::net::UnixStream;

use smithay::reexports::wayland_server::ListeningSocket;

/// How many connections one wake of the listening socket admits at most.
pub(super) const ACCEPTS_PER_WAKE: usize = 32;
/// The fewest recorded clients a prune waits for.
const PRUNE_FLOOR: usize = 64;

/// Hands the connections waiting on `socket` to `admit`, [`ACCEPTS_PER_WAKE`] at most;
/// returns how many. An error of an accept ends it.
pub(super) fn admit_waiting(
    socket: &ListeningSocket,
    mut admit: impl FnMut(UnixStream),
) -> io::Result<usize> {
    for admitted in 0..ACCEPTS_PER_WAKE {
        let Some(stream) = socket.accept()? else {
            return Ok(admitted);
        };
        admit(stream);
    }
    Ok(ACCEPTS_PER_WAKE)
}

/// The clients recorded as they were added, but those found gone at a prune.
#[derive(Debug)]
pub(super) struct TrackedClients<C> {
    ids: Vec<C>,
    /// How many the latest prune kept.
    pruned: usize,
}

impl<C> Default for TrackedClients<C> {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            pruned: 0,
        }
    }
}

impl<C> TrackedClients<C> {
    /// Records `id`. Once the list doubled since the latest prune ([`PRUNE_FLOOR`] at least),
    /// first lets go of those `alive` says are gone.
    pub(super) fn add(&mut self, id: C, mut alive: impl FnMut(&C) -> bool) {
        if self.ids.len() >= PRUNE_FLOOR.max(2 * self.pruned) {
            self.ids.retain(|id| alive(id));
            self.pruned = self.ids.len();
        }
        self.ids.push(id);
    }

    /// The clients recorded.
    pub(super) fn iter(&self) -> impl Iterator<Item = &C> {
        self.ids.iter()
    }

    /// Takes every client recorded (the exit).
    pub(super) fn take(&mut self) -> Vec<C> {
        self.pruned = 0;
        std::mem::take(&mut self.ids)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use calloop::generic::Generic;
    use calloop::{EventLoop, Interest, Mode, PostAction};
    use smithay::reexports::wayland_server::ListeningSocket;

    use super::{TrackedClients, admit_waiting};

    /// L0 (G1c-rt-a-2): a thousand clients added, every other one gone right after its
    /// addition, ask at most 4,000 times whether a recorded client is still there (a prune
    /// asks about the whole list, and comes once the list doubled); every live one stays
    /// recorded.
    #[test]
    fn a_thousand_additions_ask_about_the_recorded_clients_at_most_4000_times() {
        let mut tracked = TrackedClients::default();
        let mut gone = BTreeSet::new();
        let mut queries = 0_u64;
        for id in 0..1000_u32 {
            tracked.add(id, |recorded| {
                queries += 1;
                !gone.contains(recorded)
            });
            if id % 2 == 1 {
                gone.insert(id);
            }
        }
        assert!(queries <= 4000, "{queries} queries");
        let recorded: Vec<u32> = tracked.iter().copied().collect();
        assert!(recorded.len() <= 1000, "{} recorded", recorded.len());
        let live: Vec<u32> = (recorded.iter().copied())
            .filter(|id| !gone.contains(id))
            .collect();
        assert_eq!(live, (0..1000).step_by(2).collect::<Vec<u32>>());
        assert_eq!(tracked.take().len(), recorded.len());
        assert_eq!(tracked.iter().count(), 0);
    }

    /// L0 (W8-R1#9): a thousand clients added, each gone right after its addition, never
    /// leave more than [`super::PRUNE_FLOOR`] (64) recorded: the count the latest prune kept
    /// is 0, so each addition past the floor first lets go of the dead.
    #[test]
    fn tracked_clients_forget_what_went() {
        let mut tracked = TrackedClients::default();
        let mut gone = BTreeSet::new();
        let mut most = 0;
        for id in 0..1000_u32 {
            tracked.add(id, |recorded| !gone.contains(recorded));
            gone.insert(id);
            most = most.max(tracked.iter().count());
        }
        assert!(most <= 64, "at most 64 recorded, not {most}");
        let recorded: Vec<u32> = tracked.iter().copied().collect();
        assert!(
            recorded.iter().all(|id| *id >= 1000 - 64),
            "only the latest additions: {recorded:?}"
        );
    }

    /// L1 (G1c-rt-a-2): with a hundred connections waiting on a listening socket, one wake of
    /// its level-triggered source (as the runtime's) admits 32 of them; the next wakes admit
    /// the rest, 32 at a time.
    #[test]
    fn one_wake_of_the_listening_socket_admits_at_most_32_connections() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("wayland-admits");
        let socket = ListeningSocket::bind_absolute(path.clone()).expect("a socket");
        let _clients: Vec<UnixStream> = (0..100)
            .map(|_| UnixStream::connect(&path).expect("a connection"))
            .collect();
        let mut event_loop: EventLoop<Vec<UnixStream>> = EventLoop::try_new().expect("a loop");
        event_loop
            .handle()
            .insert_source(
                Generic::new(socket, Interest::READ, Mode::Level),
                |_, socket, admitted: &mut Vec<UnixStream>| {
                    admit_waiting(socket, |stream| admitted.push(stream))?;
                    Ok(PostAction::Continue)
                },
            )
            .expect("a source");
        let mut admitted = Vec::new();
        let mut wakes = Vec::new();
        while admitted.len() < 100 && wakes.len() < 10 {
            event_loop
                .dispatch(Some(Duration::ZERO), &mut admitted)
                .expect("a dispatch");
            wakes.push(admitted.len());
        }
        assert_eq!(wakes, [32, 64, 96, 100], "admitted after each wake");
    }
}
