// SPDX-License-Identifier: GPL-3.0-or-later
//! The remote desktop sessions of the RemoteDesktop face (ADR-042): what a session sends,
//! by D-Bus or over its EI connections, goes to the input path as a sender's
//! (`app::input::remote`), and goes up with it. xdg-desktop-portal-gnome asked the user
//! before a session starts; a session started is taken as allowed.
//!
//! - An EI connection's devices follow the desktop once per loop iteration
//!   ([`State::follow_remote_desktops`]): a region per output, the seat's keymap and its
//!   modifiers. The sessions are told of the lock keys then too.
//! - A session whose user let it have the clipboard takes part in it
//!   (`app::session_clipboard`).
//! - The user takes the control back with Mod+Shift+F12 (`app::input::remote`'s
//!   `take_back`): every session closes. The capture badge has another color meanwhile
//!   (`app::capture`'s indicator).

use std::collections::BTreeMap;
use std::os::fd::{AsFd, OwnedFd};

use koke_dbus::Answer;
use koke_dbus::mutter::{
    AxisSource as WireAxis, CastId, ClipboardUser, DeviceKinds, LockKeys, RemoteId, RemoteInput,
    RemoteNotice, RemoteRequest,
};
use koke_geom::Point;
use koke_resource::census::Tracked;

use super::State;
use super::census_keys::{EI_CONNECTIONS, REMOTE_DESKTOPS};
use super::ei_connections::{EiConnectionId, ei_modifiers};
use super::input::remote::{SenderId, SenderInput, SenderScroll};
use crate::ei::sender::{EiInput, EiSender};
use crate::ei::{Desk, EiGone, Kinds, Region};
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
    /// The lock keys as the sessions were told last.
    locks: LockKeys,
}

struct Session {
    /// The input that comes by D-Bus.
    sender: SenderId,
    _tracked: Tracked,
}

struct Connection {
    id: EiConnectionId,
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
                self.connect_remote_desktop(id, kinds, answer);
            }
        }
    }

    pub(super) fn remote_desktop_runs(&self, id: RemoteId) -> bool {
        self.remote_desktops.sessions.contains_key(&id)
    }

    /// Whether a remote desktop session may act now.
    pub(super) fn remotely_controlled(&self) -> bool {
        !self.remote_desktops.sessions.is_empty()
    }

    /// Ends every remote desktop session: the faces close them.
    pub(super) fn end_remote_desktops(&mut self) {
        let ids: Vec<RemoteId> = self.remote_desktops.sessions.keys().copied().collect();
        for id in ids {
            self.close_remote_desktop(id);
        }
    }

    /// Ends session `id`, if it is there, and has the faces close it.
    fn close_remote_desktop(&mut self, id: RemoteId) {
        if !self.end_remote_desktop(id) {
            return;
        }
        tracing::info!(session = id.get(), "a remote desktop session ended");
        if let Some(handle) = self.portal_handle() {
            handle.remote(RemoteNotice::Closed(id));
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
        self.leave_clipboard(ClipboardUser::Remote(id));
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
    fn connect_remote_desktop(&mut self, id: RemoteId, kinds: DeviceKinds, to: Answer<OwnedFd>) {
        let desktops = &self.remote_desktops;
        let held = desktops.connections.iter().filter(|c| c.session == id);
        if !desktops.sessions.contains_key(&id) || held.count() >= CONNECTIONS {
            return;
        }
        let kinds = Kinds {
            keyboard: kinds.keyboard,
            pointer: kinds.pointer,
        };
        let opened = EiSender::open(kinds, self.desk())
            .and_then(|(ei, client)| Ok((self.ei_connections.watch(ei.as_fd())?, ei, client)));
        let (connection, ei, client) = match opened {
            Ok(opened) => opened,
            Err(e) => {
                tracing::warn!(%e, "no EI connection for a remote desktop session");
                return;
            }
        };
        // A caller that waits no more has none: the session goes on without.
        if !to.send(client) {
            return;
        }
        let sender = self.open_sender();
        self.remote_desktops.connections.push(Connection {
            id: connection,
            session: id,
            sender,
            ei,
            _tracked: self.census.track(EI_CONNECTIONS),
        });
    }

    /// EI connection `id` has something to read, if it is a remote desktop's: what its client
    /// does is done. Returns whether it is there still.
    pub(super) fn dispatch_remote_ei(&mut self, id: EiConnectionId) -> bool {
        self.with_connection(id, EiSender::read)
    }

    /// Lets connection `id` take in something, and does what comes out of it; one that is
    /// over ends its session, whose program can make no other through the portal. Returns
    /// whether it is there still.
    fn with_connection(
        &mut self,
        id: EiConnectionId,
        take: impl FnOnce(&mut EiSender, &mut Vec<EiInput>) -> Result<(), EiGone>,
    ) -> bool {
        let connections = &mut self.remote_desktops.connections;
        let Some(at) = connections.iter().position(|c| c.id == id) else {
            return false;
        };
        let Connection {
            session,
            sender,
            ref mut ei,
            ..
        } = connections[at];
        let mut did = Vec::new();
        let taken = take(ei, &mut did);
        for input in did.into_iter().flat_map(emulated) {
            self.sender_acts(sender, input);
        }
        if let Err(why) = &taken {
            tracing::info!(session = session.get(), %why, "a remote desktop's EI connection is over");
            self.close_remote_desktop(session);
        }
        taken.is_ok()
    }

    /// The loop cannot watch EI connection `id`, if it is a remote desktop's: its session ends.
    pub(super) fn lose_remote_ei(&mut self, id: EiConnectionId) {
        let mut connections = self.remote_desktops.connections.iter();
        if let Some(session) = connections.find(|c| c.id == id).map(|c| c.session) {
            self.close_remote_desktop(session);
        }
    }

    /// Whether an EI connection's client has not taken all it was told.
    pub(super) fn remote_client_is_behind(&self) -> bool {
        let mut connections = self.remote_desktops.connections.iter();
        connections.any(|c| c.ei.is_behind())
    }

    /// Makes the EI connections' devices follow the desktop, and tells the sessions of the
    /// lock keys (once per loop iteration).
    pub(super) fn follow_remote_desktops(&mut self) {
        if !self.remotely_controlled() {
            return;
        }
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
        let ids: Vec<EiConnectionId> = self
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
        Desk {
            regions,
            keymap: self.ei_keymap(),
            modifiers: ei_modifiers(&self.seat.keyboard.modifier_state().serialized),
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
pub(super) mod tests;
