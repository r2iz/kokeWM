// SPDX-License-Identifier: GPL-3.0-or-later
//! The input capture sessions of the InputCapture face (ADR-042): a program puts barriers on
//! the outer edges of the desktop, and once the user's pointer leaves over one, what the
//! user does goes to the program over EI until the capture ends. xdg-desktop-portal-gnome
//! asked the user before the session was made.
//!
//! - One capture at a time. It has the keyboard to itself: every key goes up on the desktop
//!   when it starts, and on the client's side when it ends.
//! - It ends when its program releases or disables it (which the program is not told
//!   again), and at once when the screen locks, the VT leaves, the machine sleeps or the
//!   keymap changes ([`CaptureEnd::Interrupted`]), or when the user takes the input back, the
//!   outputs change or its client gives its devices back ([`CaptureEnd::Disabled`]: no other
//!   starts until the program enables it again).
//! - A client that goes or does not keep up closes its session: the program can make no other
//!   connection of it through the portal.
//! - A change of the outputs drops every barrier: the program reads the new zones and sets
//!   others.
//!
//! What starts a capture and what it takes of the input is `app::input::capture`'s; the
//! clipboard of the sessions whose user let them have it is `app::session_clipboard`'s.

use std::collections::BTreeMap;
use std::os::fd::{AsFd, OwnedFd};
use std::time::Duration;

use koke_dbus::Answer;
use koke_dbus::mutter::{
    BarrierRefusal, CaptureId, CaptureNotice, CaptureRequest, ClipboardUser, DeviceKinds, Line,
    Zone, Zones,
};
use koke_geom::{GlobalLogical, Point, Rect};
use koke_resource::census::Tracked;
use koke_time::{Clock, MonoTime};
use smithay::input::keyboard::Keycode;

use super::census_keys::{EI_CONNECTIONS, INPUT_CAPTURES};
use super::ei_connections::{EiConnectionId, ei_modifiers};
use super::input::micros;
use super::{State, input};
use crate::ei::receiver::{Captured as Told, EiReceiver};
use crate::ei::{EiGone, EiKeymap, Kinds, Scroll};
use crate::input::barrier::Barrier;
use crate::input::captured_keys::CapturedKeys;

/// What xkb adds to an evdev code to make its keycode.
const XKB_OFFSET: u32 = 8;
/// How many barriers one session may have: more than the edges of a desk full of outputs.
const BARRIERS: usize = 256;
/// How long a client's socket may stay full before its session closes.
const PATIENCE: Duration = Duration::from_secs(2);
/// How soon a full socket is tried again.
const RETRY: Duration = Duration::from_millis(20);

/// The input capture sessions, and the capture that goes on.
#[derive(Default)]
pub(super) struct InputCaptures {
    sessions: BTreeMap<CaptureId, Session>,
    active: Option<Active>,
    zones: Vec<Rect<i32, GlobalLogical>>,
    /// The number of `zones`: 0 before a session asked for them.
    zones_serial: u32,
    /// The number of the last capture.
    activations: u32,
}

struct Session {
    kinds: Kinds,
    client: Option<Client>,
    barriers: Vec<(u32, Barrier)>,
    /// The number of the last barrier.
    made: u32,
    enabled: bool,
    _tracked: Tracked,
}

/// The program's EI connection.
struct Client {
    connection: EiConnectionId,
    ei: EiReceiver,
    /// Since when its socket is full.
    full: Option<MonoTime>,
    _tracked: Tracked,
}

struct Active {
    session: CaptureId,
    activation: u32,
    keys: CapturedKeys,
    /// The seat's keymap when it started, which `keys` and the client go by.
    keymap: Option<EiKeymap>,
}

/// What the user does while captured.
#[derive(Clone, Copy, Debug)]
pub(super) enum Captured {
    Key { code: Keycode, pressed: bool },
    Button { button: u32, pressed: bool },
    Motion(Point<f64, GlobalLogical>),
    Scroll(Scroll),
}

/// Why a capture ends, if not by its program's wish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptureEnd {
    /// The desktop needs the input; the next crossing captures again.
    Interrupted,
    /// None starts until the program enables its session again.
    Disabled,
}

impl State {
    /// Carries out what an input capture session asks.
    pub(super) fn input_capture(&mut self, request: CaptureRequest) {
        self.follow_zones();
        match request {
            CaptureRequest::Open(id, kinds) => self.open_capture(id, kinds),
            CaptureRequest::Close(id) => {
                self.release_capture(id);
                self.close_input_capture(id);
            }
            CaptureRequest::Zones(id, answer) => {
                if self.input_captures.sessions.contains_key(&id) {
                    answer.send(self.input_captures.zones());
                }
            }
            CaptureRequest::AddBarrier {
                id,
                serial,
                line,
                answer,
            } => {
                let Some(added) = self.input_captures.add_barrier(id, serial, line) else {
                    return;
                };
                // A caller that waits no more does not know of it, and would not take it away.
                if !answer.send(added)
                    && let Ok(barrier) = added
                    && let Some(session) = self.input_captures.sessions.get_mut(&id)
                {
                    session.barriers.retain(|(number, _)| *number != barrier);
                }
            }
            CaptureRequest::ClearBarriers(id) => {
                self.disable_capture(id);
                if let Some(session) = self.input_captures.sessions.get_mut(&id) {
                    session.barriers.clear();
                }
            }
            CaptureRequest::Enable(id) => {
                if let Some(session) = self.input_captures.sessions.get_mut(&id) {
                    session.enabled = true;
                }
            }
            CaptureRequest::Disable(id) => self.disable_capture(id),
            CaptureRequest::Release(id, cursor) => {
                if self.input_captures.active_is(id) {
                    self.release_capture(id);
                    if let Some((x, y)) = cursor {
                        self.warp_after_capture(Point::new(x, y));
                    }
                }
            }
            CaptureRequest::ConnectToEis(id, answer) => self.connect_capture(id, answer),
        }
    }

    fn open_capture(&mut self, id: CaptureId, kinds: DeviceKinds) {
        let session = Session {
            kinds: Kinds {
                keyboard: kinds.keyboard,
                pointer: kinds.pointer,
            },
            client: None,
            barriers: Vec::new(),
            made: 0,
            enabled: false,
            _tracked: self.census.track(INPUT_CAPTURES),
        };
        self.input_captures.sessions.entry(id).or_insert(session);
        tracing::info!(session = id.get(), "an input capture session opened");
    }

    pub(super) fn input_capture_is_open(&self, id: CaptureId) -> bool {
        self.input_captures.sessions.contains_key(&id)
    }

    /// Session `id`, which captures nothing now, goes. Returns whether it was there.
    fn close_input_capture(&mut self, id: CaptureId) -> bool {
        if self.input_captures.sessions.remove(&id).is_none() {
            return false;
        }
        self.leave_clipboard(ClipboardUser::Capture(id));
        tracing::info!(session = id.get(), "an input capture session closed");
        true
    }

    /// The client's end of the EI connection of session `id`, one at a time.
    fn connect_capture(&mut self, id: CaptureId, to: Answer<OwnedFd>) {
        let keymap = self.ei_keymap();
        let session = self.input_captures.sessions.get_mut(&id);
        let Some(session) = session.filter(|s| s.client.is_none()) else {
            return;
        };
        let opened = EiReceiver::open(session.kinds, keymap)
            .and_then(|(ei, client)| Ok((self.ei_connections.watch(ei.as_fd())?, ei, client)));
        match opened {
            Ok((connection, ei, client)) => {
                // A caller that waits no more has none: it may ask again.
                if to.send(client) {
                    session.client = Some(Client {
                        connection,
                        ei,
                        full: None,
                        _tracked: self.census.track(EI_CONNECTIONS),
                    });
                }
            }
            Err(e) => tracing::warn!(%e, "no EI connection for an input capture session"),
        }
    }

    /// EI connection `id` has something to read, if it is a capture's. Returns whether it is
    /// there still.
    pub(super) fn dispatch_capture_ei(&mut self, id: EiConnectionId) -> bool {
        let captures = &mut self.input_captures;
        let found = captures.sessions.iter_mut().find_map(|(session, s)| {
            let client = s.client.as_mut().filter(|c| c.connection == id)?;
            Some((*session, client.ei.read()))
        });
        match found {
            None => false,
            Some((session, Ok(sent))) => {
                self.end_unheard_capture(session);
                if !sent {
                    self.flush_capture_client(session, self.clock.now());
                }
                true
            }
            Some((session, Err(why))) => {
                tracing::info!(session = session.get(), %why, "an input capture's EI connection is over");
                self.lose_capture_client(session);
                false
            }
        }
    }

    /// The loop cannot watch EI connection `id`, if it is a capture's: its session closes.
    pub(super) fn lose_capture_ei(&mut self, id: EiConnectionId) {
        let is = |s: &Session| s.client.as_ref().is_some_and(|c| c.connection == id);
        let mut sessions = self.input_captures.sessions.iter();
        if let Some((&session, _)) = sessions.find(|(_, s)| is(s)) {
            self.lose_capture_client(session);
        }
    }

    /// The client of session `id` went: so does the session, whose program can make no other
    /// connection through the portal.
    fn lose_capture_client(&mut self, id: CaptureId) {
        if let Some(session) = self.input_captures.sessions.get_mut(&id) {
            session.client = None;
        }
        if self.input_captures.active_is(id) {
            self.end_capture(CaptureEnd::Interrupted);
        }
        if self.close_input_capture(id) {
            self.tell_capture(CaptureNotice::Closed(id));
        }
    }

    /// Session `id`'s client gave its devices back: nobody receives the input any more.
    fn end_unheard_capture(&mut self, id: CaptureId) {
        let client = self.input_captures.sessions.get(&id);
        let listens = client
            .and_then(|s| s.client.as_ref())
            .is_some_and(|c| c.ei.listens());
        if !listens && self.input_captures.active_is(id) {
            self.end_capture(CaptureEnd::Disabled);
        }
    }

    /// Whether the user's input goes to a program now.
    pub(super) fn captures_input(&self) -> bool {
        self.input_captures.active.is_some()
    }

    /// Whether a crossing of a barrier would start a capture.
    pub(super) fn captures_wait(&self) -> bool {
        self.input_captures.active.is_none()
            && self.input_captures.sessions.values().any(Session::waits)
    }

    /// The barrier over which the pointer was pushed on its way from `from` to `to`, which
    /// ended at `landed`.
    pub(super) fn barrier_crossed(
        &self,
        from: Point<f64, GlobalLogical>,
        to: Point<f64, GlobalLogical>,
        landed: Point<f64, GlobalLogical>,
    ) -> Option<(CaptureId, u32)> {
        let sessions = self.input_captures.sessions.iter();
        sessions.filter(|(_, s)| s.waits()).find_map(|(id, s)| {
            let mut barriers = s.barriers.iter();
            let crossed = barriers.find(|(_, b)| b.crossed(from, to, landed))?;
            Some((*id, crossed.0))
        })
    }

    /// The input goes to session `id` from now on: the pointer crossed its `barrier` on the
    /// way to `cursor`.
    pub(super) fn start_capture(
        &mut self,
        (id, barrier): (CaptureId, u32),
        cursor: Point<f64, GlobalLogical>,
    ) {
        input::cancel_gesture(self);
        input::release_keys(self);
        let seat = self.seat.keyboard.modifier_state().serialized;
        let keys = CapturedKeys::new(self.ime.keymap_text(), &seat);
        let keymap = self.ei_keymap();
        let captures = &mut self.input_captures;
        let Some(session) = captures.sessions.get_mut(&id) else {
            return;
        };
        let Some(client) = &mut session.client else {
            return;
        };
        captures.activations = captures.activations.wrapping_add(1);
        let activation = captures.activations;
        client.ei.start(activation);
        client.ei.modifiers(ei_modifiers(&keys.modifiers()));
        captures.active = Some(Active {
            session: id,
            activation,
            keys,
            keymap,
        });
        tracing::info!(session = id.get(), activation, "the input is captured");
        self.tell_capture(CaptureNotice::Activated {
            id,
            barrier,
            activation,
            cursor: (cursor.x(), cursor.y()),
        });
        self.flush_capture_client(id, self.clock.now());
    }

    /// The user did `input` at `time_us` while captured.
    pub(super) fn capture(&mut self, input: Captured, time_us: u64) {
        let captures = &mut self.input_captures;
        let Some(active) = &mut captures.active else {
            return;
        };
        let session = captures.sessions.get_mut(&active.session);
        let Some(client) = session.and_then(|s| s.client.as_mut()) else {
            return;
        };
        match input {
            Captured::Key { code, pressed } => {
                if active.keys.key(code, pressed) {
                    let code = code.raw() - XKB_OFFSET;
                    client.ei.send(Told::Key { code, pressed }, time_us);
                    client.ei.modifiers(ei_modifiers(&active.keys.modifiers()));
                }
            }
            Captured::Button { button, pressed } => {
                let code = button;
                client.ei.send(Told::Button { code, pressed }, time_us);
            }
            Captured::Motion(by) => {
                let (dx, dy) = (by.x(), by.y());
                client.ei.send(Told::Motion { dx, dy }, time_us);
            }
            Captured::Scroll(scroll) => client.ei.send(Told::Scroll(scroll), time_us),
        }
        let id = active.session;
        self.flush_capture_client(id, self.clock.now());
    }

    /// Ends the capture that goes on, if one does, and tells its program.
    pub(super) fn end_capture(&mut self, end: CaptureEnd) {
        let Some((id, activation)) = self.stop_capture() else {
            return;
        };
        tracing::info!(session = id.get(), activation, ?end, "the capture ended");
        self.tell_capture(CaptureNotice::Deactivated { id, activation });
        if end == CaptureEnd::Disabled {
            if let Some(session) = self.input_captures.sessions.get_mut(&id) {
                session.enabled = false;
            }
            self.tell_capture(CaptureNotice::Disabled(id));
        }
        self.flush_capture_client(id, self.clock.now());
    }

    /// Ends the capture of session `id` as its program asked, without telling it.
    fn release_capture(&mut self, id: CaptureId) {
        if self.input_captures.active_is(id) {
            self.stop_capture();
            tracing::info!(session = id.get(), "the capture was released");
            self.flush_capture_client(id, self.clock.now());
        }
    }

    fn disable_capture(&mut self, id: CaptureId) {
        if let Some(session) = self.input_captures.sessions.get_mut(&id) {
            session.enabled = false;
        }
        self.release_capture(id);
    }

    /// The input is the desktop's again; what is down goes up at the client, once that is
    /// flushed.
    fn stop_capture(&mut self) -> Option<(CaptureId, u32)> {
        let time = micros(self.clock.now());
        let captures = &mut self.input_captures;
        let active = captures.active.take()?;
        let session = captures.sessions.get_mut(&active.session);
        if let Some(client) = session.and_then(|s| s.client.as_mut()) {
            client.ei.stop(time);
        }
        input::capture::give_back(self);
        Some((active.session, active.activation))
    }

    /// Sends the client of session `id` what it was told; one that is gone, or whose socket
    /// was full for [`PATIENCE`], is over.
    fn flush_capture_client(&mut self, id: CaptureId, now: MonoTime) {
        let session = self.input_captures.sessions.get_mut(&id);
        let Some(client) = session.and_then(|s| s.client.as_mut()) else {
            return;
        };
        let gone = match client.ei.flush() {
            Ok(true) => {
                client.full = None;
                return;
            }
            Ok(false) => {
                let since = *client.full.get_or_insert(now);
                if now.saturating_duration_since(since) < PATIENCE {
                    return;
                }
                EiGone::Stalled
            }
            Err(gone) => gone,
        };
        tracing::info!(session = id.get(), why = %gone, "an input capture's EI connection is over");
        self.lose_capture_client(id);
    }

    /// The sessions whose client's socket is full.
    fn full_captures(&self) -> impl Iterator<Item = CaptureId> + '_ {
        let sessions = self.input_captures.sessions.iter();
        sessions.filter_map(|(id, s)| s.client.as_ref()?.full.map(|_| *id))
    }

    /// When a client's full socket is tried again: the loop's input timer.
    pub(super) fn capture_client_deadline(&self) -> Option<MonoTime> {
        self.full_captures().next()?;
        self.clock.now().checked_add(RETRY)
    }

    /// Makes the zones follow the outputs: once they changed, no barrier stands and nothing
    /// is captured until the programs read them again.
    fn follow_zones(&mut self) {
        let zones: Vec<_> = self
            .outputs
            .iter()
            .map(|(_, entry)| entry.frame.logical_rect())
            .collect();
        if self.input_captures.zones == zones {
            return;
        }
        self.end_capture(CaptureEnd::Disabled);
        let captures = &mut self.input_captures;
        captures.zones = zones;
        captures.zones_serial = captures.zones_serial.wrapping_add(1);
        let mut told = Vec::new();
        for (&id, session) in &mut captures.sessions {
            session.barriers.clear();
            if std::mem::take(&mut session.enabled) {
                told.push(CaptureNotice::Disabled(id));
            }
            told.push(CaptureNotice::ZonesChanged(id));
        }
        for notice in told {
            self.tell_capture(notice);
        }
    }

    /// Makes the sessions follow the desktop: the outputs and the keymap (once per loop
    /// iteration).
    pub(super) fn follow_input_captures(&mut self, now: MonoTime) {
        if self.input_captures.sessions.is_empty() {
            return;
        }
        self.follow_zones();
        let keymap = self.ei_keymap();
        let active = self.input_captures.active.as_ref();
        if active.is_some_and(|active| active.keymap != keymap) {
            self.end_capture(CaptureEnd::Interrupted);
        }
        let mut gone = Vec::new();
        for (&id, session) in &mut self.input_captures.sessions {
            let Some(client) = &mut session.client else {
                continue;
            };
            match client.ei.follow(keymap.clone()) {
                Ok(true) => {}
                Ok(false) => {
                    client.full.get_or_insert(now);
                }
                Err(why) => {
                    tracing::info!(session = id.get(), %why, "an input capture's EI connection is over");
                    gone.push(id);
                }
            }
        }
        for id in gone {
            self.lose_capture_client(id);
        }
        let full: Vec<CaptureId> = self.full_captures().collect();
        for id in full {
            self.flush_capture_client(id, now);
        }
    }

    /// Ends every input capture session: the faces close them.
    pub(super) fn end_input_captures(&mut self) {
        if let Some((id, _)) = self.stop_capture() {
            self.flush_capture_client(id, self.clock.now());
        }
        let ids: Vec<CaptureId> = self.input_captures.sessions.keys().copied().collect();
        for id in ids {
            self.close_input_capture(id);
            self.tell_capture(CaptureNotice::Closed(id));
        }
    }

    fn tell_capture(&self, notice: CaptureNotice) {
        if let Some(handle) = self.portal_handle() {
            handle.capture(notice);
        }
    }
}

impl InputCaptures {
    fn active_is(&self, id: CaptureId) -> bool {
        self.active.as_ref().is_some_and(|a| a.session == id)
    }

    fn zones(&self) -> Zones {
        let zone = |area: &Rect<i32, GlobalLogical>| Zone {
            x: area.left(),
            y: area.top(),
            width: area.width().unsigned_abs(),
            height: area.height().unsigned_abs(),
        };
        Zones {
            serial: self.zones_serial,
            zones: self.zones.iter().map(zone).collect(),
        }
    }

    /// The number of a new barrier of session `id`, or why there is none; None without the
    /// session.
    fn add_barrier(
        &mut self,
        id: CaptureId,
        serial: u32,
        line: Line,
    ) -> Option<Result<u32, BarrierRefusal>> {
        let session = self.sessions.get_mut(&id)?;
        if serial != self.zones_serial {
            return Some(Err(BarrierRefusal::OldZones));
        }
        if session.barriers.len() >= BARRIERS {
            return Some(Err(BarrierRefusal::TooMany));
        }
        let barrier = match Barrier::new(&self.zones, line) {
            Ok(barrier) => barrier,
            Err(why) => {
                tracing::debug!(%why, ?line, "no barrier of an input capture");
                return Some(Err(BarrierRefusal::Misplaced));
            }
        };
        session.made += 1;
        session.barriers.push((session.made, barrier));
        Some(Ok(session.made))
    }
}

impl Session {
    /// Whether a crossing starts a capture of it: enabled, with a client that listens.
    fn waits(&self) -> bool {
        self.enabled
            && !self.barriers.is_empty()
            && self.client.as_ref().is_some_and(|c| c.ei.listens())
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
