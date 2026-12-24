// SPDX-License-Identifier: GPL-3.0-or-later
//! The remote desktop sessions of the RemoteDesktop face (ADR-042): what a session sends,
//! by D-Bus or over its EI connections, goes to the input path as a sender's
//! (`app::input::remote`), and goes up with it. xdg-desktop-portal-gnome asked the user
//! before a session starts; a session started is taken as allowed.
//!
//! - An EI connection's devices follow the desktop once per loop iteration
//!   ([`State::follow_remote_desktops`]): a region per output, the seat's keymap and its
//!   modifiers. The sessions are told of the lock keys then too.
//! - A session whose user let it have the clipboard takes part in it (`clipboard`).
//! - The user takes the control back with Mod+Shift+F12 (`app::input::remote`'s
//!   `take_back`): every session closes. The capture badge has another color meanwhile
//!   (`app::capture`'s indicator).

mod clipboard;

use std::collections::BTreeMap;
use std::os::fd::{AsFd, OwnedFd};

use koke_dbus::mutter::{
    AxisSource as WireAxis, CastId, DeviceKinds, LockKeys, RemoteId, RemoteInput, RemoteNotice,
    RemoteRequest,
};
use koke_geom::Point;
use koke_resource::census::Tracked;

use super::State;
use super::census_keys::{EI_CONNECTIONS, REMOTE_DESKTOPS};
use super::input::remote::{SenderId, SenderInput, SenderScroll};
use crate::ei::sender::{EiInput, EiSender};
use crate::ei::{Desk, EiGone, EiKeymap, Kinds, Modifiers, Region};
use crate::input::AxisSource;

/// How many EI connections one session may hold.
const CONNECTIONS: usize = 8;
/// A wheel's step, in 120ths and in logical pixels (libinput's 15 degrees).
const STEP_V120: i32 = 120;
const STEP_PIXELS: f64 = 15.0;

/// The live sessions and their EI connections.
#[derive(Default)]
pub(super) struct RemoteDesktops {
    sessions: BTreeMap<RemoteId, Session>,
    connections: Vec<Connection>,
    /// The number of the last connection (never used twice).
    connected: u64,
    /// The sockets the loop does not watch yet.
    unwatched: Vec<(ConnectionId, OwnedFd)>,
    /// The seat's keymap as the connections were given it.
    keymap: Option<EiKeymap>,
    /// The lock keys as the sessions were told last.
    locks: LockKeys,
    clipboard: clipboard::Clipboard,
}

struct Session {
    /// The input that comes by D-Bus.
    sender: SenderId,
    _tracked: Tracked,
}

/// Names an EI connection to the loop.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConnectionId(u64);

struct Connection {
    id: ConnectionId,
    session: RemoteId,
    sender: SenderId,
    ei: EiSender,
    _tracked: Tracked,
}

impl State {
    /// Carries out what a remote desktop session asks.
    pub(super) fn remote_desktop(&mut self, request: RemoteRequest) {
        match request {
            RemoteRequest::Start(id, answer) => {
                if self.remote_desktops.sessions.contains_key(&id) {
                    return;
                }
                let session = Session {
                    sender: self.open_sender(),
                    _tracked: self.census.track(REMOTE_DESKTOPS),
                };
                self.remote_desktops.sessions.insert(id, session);
                tracing::info!(session = id.get(), "a remote desktop session started");
                answer.send(self.lock_keys());
            }
            RemoteRequest::Stop(id) => {
                if self.end_remote_desktop(id) {
                    tracing::info!(session = id.get(), "a remote desktop session stopped");
                }
            }
            RemoteRequest::Input(id, input) => {
                let Some(sender) = self.remote_desktops.sessions.get(&id).map(|s| s.sender) else {
                    return;
                };
                for input in self.notified(input) {
                    self.sender_acts(sender, input);
                }
            }
            RemoteRequest::ConnectToEis(id, kinds, answer) => {
                match self.connect_remote_desktop(id, kinds) {
                    Some(fd) => {
                        answer.send(fd);
                    }
                    None => drop(answer),
                }
            }
            RemoteRequest::Clipboard(id, request) => {
                if self.remote_desktops.sessions.contains_key(&id) {
                    self.remote_clipboard(id, request);
                }
            }
        }
    }

    /// Whether a remote desktop session may act now.
    pub(super) fn remotely_controlled(&self) -> bool {
        !self.remote_desktops.sessions.is_empty()
    }

    /// Ends every remote desktop session: the faces close them.
    pub(super) fn end_remote_desktops(&mut self) {
        let ids: Vec<RemoteId> = self.remote_desktops.sessions.keys().copied().collect();
        for id in ids {
            self.end_remote_desktop(id);
            tracing::info!(session = id.get(), "a remote desktop session ended");
            if let Some(handle) = self.portal_handle() {
                handle.remote(RemoteNotice::Closed(id));
            }
        }
    }

    /// Ends session `id`: all it holds goes up. Returns whether it was there.
    fn end_remote_desktop(&mut self, id: RemoteId) -> bool {
        let Some(session) = self.remote_desktops.sessions.remove(&id) else {
            return false;
        };
        let (gone, kept) = std::mem::take(&mut self.remote_desktops.connections)
            .into_iter()
            .partition(|c| c.session == id);
        self.remote_desktops.connections = kept;
        for connection in gone {
            self.close_sender(connection.sender);
        }
        self.close_sender(session.sender);
        self.leave_clipboard(id);
        true
    }

    /// The seat's lock keys.
    fn lock_keys(&self) -> LockKeys {
        let leds = self.keyboard_leds();
        LockKeys {
            caps: leds.caps,
            num: leds.num,
        }
    }

    /// What a `Notify*` request does, in order.
    fn notified(&self, input: RemoteInput) -> Vec<SenderInput> {
        let did = match input {
            RemoteInput::Key { code, pressed } => SenderInput::Key { code, pressed },
            RemoteInput::Keysym { keysym, pressed } => SenderInput::Keysym { keysym, pressed },
            RemoteInput::Button { code, pressed } => SenderInput::Button { code, pressed },
            RemoteInput::Motion { dx, dy } => SenderInput::Motion { dx, dy },
            RemoteInput::MotionAbsolute { cast, x, y } => {
                return self.cast_point(cast, x, y).into_iter().collect();
            }
            RemoteInput::Axis {
                dx,
                dy,
                source,
                finish,
            } => {
                let scroll = SenderScroll {
                    source: match source {
                        WireAxis::Finger => AxisSource::Finger,
                        WireAxis::Wheel => AxisSource::Wheel,
                        WireAxis::Continuous => AxisSource::Continuous,
                    },
                    value: [dx, dy],
                    v120: [0; 2],
                    stop: [false; 2],
                };
                return smooth(scroll, [finish; 2]);
            }
            RemoteInput::AxisDiscrete { horizontal, steps } => {
                let steps = if horizontal { [steps, 0] } else { [0, steps] };
                wheel(steps.map(|n| n.saturating_mul(STEP_V120)))
            }
        };
        vec![did]
    }

    /// The motion to (`x`, `y`) of what `cast` shows; none once it shows nothing.
    fn cast_point(&self, cast: CastId, x: f64, y: f64) -> Option<SenderInput> {
        let shown = self.cast_rect(cast)?;
        let at = Point::new(shown.left() + x, shown.top() + y);
        let at = crate::input::constraint::onto_desktop(at, &[shown])?;
        Some(SenderInput::MotionTo(at))
    }

    /// A new EI connection of session `id`, and its client's end.
    fn connect_remote_desktop(&mut self, id: RemoteId, kinds: DeviceKinds) -> Option<OwnedFd> {
        let desktops = &self.remote_desktops;
        let held = desktops.connections.iter().filter(|c| c.session == id);
        if !desktops.sessions.contains_key(&id) || held.count() >= CONNECTIONS {
            return None;
        }
        let kinds = Kinds {
            keyboard: kinds.keyboard,
            pointer: kinds.pointer,
        };
        let opened = EiSender::open(kinds, self.desk()).and_then(|(ei, client)| {
            let watched = ei.as_fd().try_clone_to_owned()?;
            Ok((ei, watched, client))
        });
        let (ei, watched, client) = match opened {
            Ok(opened) => opened,
            Err(e) => {
                tracing::warn!(%e, "no EI connection for a remote desktop session");
                return None;
            }
        };
        self.remote_desktops.connected += 1;
        let connection = ConnectionId(self.remote_desktops.connected);
        let sender = self.open_sender();
        let desktops = &mut self.remote_desktops;
        desktops.unwatched.push((connection, watched));
        desktops.connections.push(Connection {
            id: connection,
            session: id,
            sender,
            ei,
            _tracked: self.census.track(EI_CONNECTIONS),
        });
        Some(client)
    }

    /// The sockets of the new EI connections, for the loop to watch (once each).
    pub(crate) fn take_ei_watches(&mut self) -> Vec<(ConnectionId, OwnedFd)> {
        std::mem::take(&mut self.remote_desktops.unwatched)
    }

    /// EI connection `id` has something to read: what its client does is done. Returns false
    /// once it is over (its socket is not watched any more).
    pub(crate) fn dispatch_ei(&mut self, id: ConnectionId) -> bool {
        self.with_connection(id, EiSender::read)
    }

    /// Lets connection `id` take in something, and does what comes out of it; one that is
    /// over goes. Returns whether it is there still.
    fn with_connection(
        &mut self,
        id: ConnectionId,
        take: impl FnOnce(&mut EiSender, &mut Vec<EiInput>) -> Result<(), EiGone>,
    ) -> bool {
        let connections = &mut self.remote_desktops.connections;
        let Some(at) = connections.iter().position(|c| c.id == id) else {
            return false;
        };
        let sender = connections[at].sender;
        let mut did = Vec::new();
        let taken = take(&mut connections[at].ei, &mut did);
        if taken.is_err() {
            connections.remove(at);
        }
        for input in did.into_iter().flat_map(emulated) {
            self.sender_acts(sender, input);
        }
        if let Err(why) = &taken {
            tracing::debug!(%why, "an EI connection is over");
            self.close_sender(sender);
        }
        taken.is_ok()
    }

    /// Makes the EI connections' devices follow the desktop, and tells the sessions of the
    /// lock keys (once per loop iteration).
    pub(super) fn follow_remote_desktops(&mut self) {
        if !self.remotely_controlled() {
            return;
        }
        self.expire_pastes();
        let locks = self.lock_keys();
        if std::mem::replace(&mut self.remote_desktops.locks, locks) != locks
            && let Some(handle) = self.portal_handle()
        {
            handle.remote(RemoteNotice::LockKeys(locks));
        }
        if self.remote_desktops.connections.is_empty() {
            return;
        }
        let desk = self.desk();
        let ids: Vec<ConnectionId> = self
            .remote_desktops
            .connections
            .iter()
            .map(|c| c.id)
            .collect();
        for id in ids {
            self.with_connection(id, |ei, did| ei.follow(desk.clone(), did));
        }
    }

    /// The desktop as an EI client sees it.
    fn desk(&mut self) -> Desk {
        let regions = self
            .outputs
            .iter()
            .map(|(_, entry)| Region {
                mapping_id: entry.output.name(),
                area: entry.frame.logical_rect(),
                scale: entry.frame.scale().as_f64(),
            })
            .collect();
        let known = &mut self.remote_desktops.keymap;
        match self.ime.keymap_text() {
            Some(text) if known.as_ref().is_some_and(|keymap| keymap.is(text)) => {}
            Some(text) => {
                *known = EiKeymap::new(text)
                    .inspect_err(|e| tracing::warn!(%e, "no keymap for the EI keyboards"))
                    .ok();
            }
            None => *known = None,
        }
        let held = self.seat.keyboard.modifier_state().serialized;
        Desk {
            regions,
            keymap: known.clone(),
            modifiers: Modifiers {
                depressed: held.depressed,
                latched: held.latched,
                locked: held.locked,
                group: held.layout_effective,
            },
        }
    }
}

/// What an EI client's input does, in order.
fn emulated(input: EiInput) -> Vec<SenderInput> {
    let did = match input {
        EiInput::Key { code, pressed } => SenderInput::Key { code, pressed },
        EiInput::Button { code, pressed } => SenderInput::Button { code, pressed },
        EiInput::Motion { dx, dy } => SenderInput::Motion { dx, dy },
        EiInput::MotionAbsolute(at) => SenderInput::MotionTo(at),
        EiInput::Scroll(scroll) => {
            let mut did = Vec::new();
            if scroll.v120 != [0; 2] {
                did.push(wheel(scroll.v120));
            }
            let fingers = SenderScroll {
                source: AxisSource::Finger,
                value: scroll.smooth,
                v120: [0; 2],
                stop: [false; 2],
            };
            did.extend(smooth(fingers, scroll.stop));
            return did;
        }
    };
    vec![did]
}

/// A smooth scroll that ends on the axes `stop`: a frame says one or the other.
fn smooth(scroll: SenderScroll, stop: [bool; 2]) -> Vec<SenderInput> {
    let mut did = Vec::new();
    if scroll.value != [0.0; 2] {
        did.push(SenderInput::Scroll(scroll));
    }
    if stop != [false; 2] {
        did.push(SenderInput::Scroll(SenderScroll {
            value: [0.0; 2],
            stop,
            ..scroll
        }));
    }
    did
}

/// The turn of a wheel by `v120`.
fn wheel(v120: [i32; 2]) -> SenderInput {
    SenderInput::Scroll(SenderScroll {
        source: AxisSource::Wheel,
        value: v120.map(|v| f64::from(v) / f64::from(STEP_V120) * STEP_PIXELS),
        v120,
        stop: [false; 2],
    })
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
