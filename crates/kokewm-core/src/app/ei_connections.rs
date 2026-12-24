// SPDX-License-Identifier: GPL-3.0-or-later
//! What the EI connections share, whoever they are of (`app::remote_desktop`,
//! `app::input_capture`; ADR-042): the numbers the loop knows their sockets by, and the
//! seat's keymap and modifiers as EI tells them.

use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use smithay::input::keyboard::SerializedMods;

use super::State;
use crate::ei::{EiKeymap, Modifiers};

/// How soon a client's full socket is tried again.
const RETRY: Duration = Duration::from_millis(20);

/// Names an EI connection to the loop: never the same for two of them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct EiConnectionId(u64);

#[derive(Default)]
pub(super) struct EiConnections {
    /// The number of the last connection.
    connected: u64,
    /// The sockets the loop does not watch yet.
    unwatched: Vec<(EiConnectionId, OwnedFd)>,
    /// The seat's keymap as the connections were given it.
    keymap: Option<EiKeymap>,
}

impl EiConnections {
    /// Has the loop watch the connection of `socket`, under a descriptor of its own.
    ///
    /// # Errors
    /// The descriptor cannot be duplicated.
    pub(super) fn watch(&mut self, socket: BorrowedFd<'_>) -> io::Result<EiConnectionId> {
        let watched = socket.try_clone_to_owned()?;
        self.connected += 1;
        let id = EiConnectionId(self.connected);
        self.unwatched.push((id, watched));
        Ok(id)
    }
}

impl State {
    /// The sockets of the new EI connections, for the loop to watch (once each).
    pub(crate) fn take_ei_watches(&mut self) -> Vec<(EiConnectionId, OwnedFd)> {
        std::mem::take(&mut self.ei_connections.unwatched)
    }

    /// EI connection `id` has something to read. Returns false once it is over (its socket is
    /// not watched any more).
    pub(crate) fn dispatch_ei(&mut self, id: EiConnectionId) -> bool {
        self.dispatch_remote_ei(id) || self.dispatch_capture_ei(id)
    }

    /// The loop cannot watch EI connection `id`: its session ends, as when its client goes.
    pub(crate) fn lose_ei(&mut self, id: EiConnectionId) {
        self.lose_remote_ei(id);
        self.lose_capture_ei(id);
    }

    /// When the clients whose socket was full are sent the rest: the loop's input timer.
    pub(super) fn ei_deadline(&self) -> Option<MonoTime> {
        let behind = self.remote_client_is_behind() || self.full_captures().next().is_some();
        behind.then(|| self.clock.now().checked_add(RETRY))?
    }

    /// The seat's keymap for an EI keyboard; the same one until it changes.
    pub(super) fn ei_keymap(&mut self) -> Option<EiKeymap> {
        let known = &mut self.ei_connections.keymap;
        match self.ime.keymap_text() {
            Some(text) if known.as_ref().is_some_and(|keymap| keymap.is(text)) => {}
            Some(text) => {
                *known = EiKeymap::new(text)
                    .inspect_err(|e| tracing::warn!(%e, "no keymap for the EI keyboards"))
                    .ok();
            }
            None => *known = None,
        }
        known.clone()
    }
}

/// The modifiers `held`, as EI tells them.
pub(super) fn ei_modifiers(held: &SerializedMods) -> Modifiers {
    Modifiers {
        depressed: held.depressed,
        latched: held.latched,
        locked: held.locked,
        group: held.layout_effective,
    }
}
