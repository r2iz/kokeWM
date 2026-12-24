// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard of the remote desktop and input capture sessions whose user let them have it
//! (ADR-042): a session offers its own data as the seat's selection, is asked for them when a
//! client pastes, and reads what the clients offer. The data go through pipes between the
//! client and the session; kokeWM holds none of them.
//!
//! A client that pastes waits for the session at the pipe it gave: the pipe is closed (the
//! paste is empty) once the session has not come for it within [`PATIENCE`]. Then the pipe is
//! the session's, and its end.
//! The owner of the selection that goes without another copy is not told to the sessions
//! (Smithay does not say so); reading it is refused.

use std::os::fd::OwnedFd;
use std::time::Duration;

use koke_dbus::mutter::{ClipboardNotice, ClipboardRequest, ClipboardUser};
use koke_time::{Clock, MonoTime};
use rustix::pipe::{PipeFlags, pipe_with};
use smithay::input::Seat;
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::{SelectionSource, SelectionTarget};

use super::State;

/// How long a client that pastes waits for the session that has the data.
const PATIENCE: Duration = Duration::from_secs(10);
/// How many pastes may wait for one session; the oldest gives way.
const WAITING: usize = 16;

/// What the sessions and the clients offer each other.
#[derive(Default)]
pub(super) struct SessionClipboard {
    /// The sessions that take part.
    members: Vec<ClipboardUser>,
    owner: Option<Owner>,
    /// The number of the last paste.
    serial: u32,
    pastes: Vec<Paste>,
}

/// Who offers the seat's selection, as it was set last.
enum Owner {
    Client(SelectionSource),
    Session(ClipboardUser, Vec<String>),
}

impl Owner {
    fn mime_types(&self) -> Vec<String> {
        match self {
            Self::Client(source) => source.mime_types(),
            Self::Session(_, mime_types) => mime_types.clone(),
        }
    }

    fn is_session(&self, id: ClipboardUser) -> bool {
        matches!(self, Self::Session(owner, _) if *owner == id)
    }
}

/// A client waits for the data a session offers.
struct Paste {
    serial: u32,
    session: ClipboardUser,
    into: OwnedFd,
    since: MonoTime,
}

impl State {
    /// Carries out what session `id` does with the clipboard; one that ended does nothing.
    pub(super) fn session_clipboard(&mut self, id: ClipboardUser, request: ClipboardRequest) {
        let runs = match id {
            ClipboardUser::Remote(id) => self.remote_desktop_runs(id),
            ClipboardUser::Capture(id) => self.input_capture_is_open(id),
        };
        if !runs {
            return;
        }
        let clipboard = &mut self.session_clipboard;
        let takes_part = clipboard.members.contains(&id);
        match request {
            ClipboardRequest::Enable => {
                if !takes_part {
                    clipboard.members.push(id);
                    if clipboard.owner.is_some() {
                        self.tell_clipboard_owner(id);
                    }
                }
            }
            _ if !takes_part => {}
            ClipboardRequest::Disable => self.leave_clipboard(id),
            ClipboardRequest::Offer(mime_types) if mime_types.is_empty() => {
                self.withdraw_offer(id);
            }
            ClipboardRequest::Offer(mime_types) => {
                clipboard.pastes.retain(|paste| paste.session != id);
                clipboard.owner = Some(Owner::Session(id, mime_types.clone()));
                set_data_device_selection(&self.display, &self.seat.seat, mime_types, id);
                self.clipboard_owner_changed();
            }
            ClipboardRequest::Read(mime_type, answer) => {
                if let Some(end) = self.read_clipboard(id, mime_type) {
                    answer.send(end);
                }
            }
            ClipboardRequest::Write(serial, answer) => {
                let waits = |paste: &Paste| paste.serial == serial && paste.session == id;
                if let Some(at) = clipboard.pastes.iter().position(waits) {
                    answer.send(clipboard.pastes.remove(at).into);
                }
            }
            // The session holds the pipe already, and closes it. One it never took is let go.
            ClipboardRequest::WriteDone(serial, _) => clipboard
                .pastes
                .retain(|paste| paste.serial != serial || paste.session != id),
        }
    }

    /// Session `id` takes no part in the clipboard any more: what it offered goes.
    pub(super) fn leave_clipboard(&mut self, id: ClipboardUser) {
        let clipboard = &mut self.session_clipboard;
        clipboard.members.retain(|member| *member != id);
        self.withdraw_offer(id);
    }

    fn withdraw_offer(&mut self, id: ClipboardUser) {
        let clipboard = &mut self.session_clipboard;
        clipboard.pastes.retain(|paste| paste.session != id);
        if clipboard.owner.as_ref().is_some_and(|o| o.is_session(id)) {
            clipboard.owner = None;
            clear_data_device_selection(&self.display, &self.seat.seat);
            self.clipboard_owner_changed();
        }
    }

    /// A client set the selection of `seat`, or cleared it.
    pub(super) fn client_selected(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        seat: &Seat<Self>,
    ) {
        if target != SelectionTarget::Clipboard || *seat != self.seat.seat {
            return;
        }
        let clipboard = &mut self.session_clipboard;
        clipboard.owner = source.map(Owner::Client);
        clipboard.pastes.clear();
        self.clipboard_owner_changed();
    }

    /// A client pastes what session `id` offers, in `mime_type`, into `into`.
    pub(super) fn paste_from_session(
        &mut self,
        id: ClipboardUser,
        mime_type: String,
        into: OwnedFd,
    ) {
        let since = self.clock.now();
        let Some(handle) = self.portal_handle().cloned() else {
            return;
        };
        let clipboard = &mut self.session_clipboard;
        if !clipboard.members.contains(&id) {
            return;
        }
        let mut waiting = clipboard.pastes.iter().filter(|p| p.session == id);
        if let Some(oldest) = waiting.next().map(|paste| paste.serial)
            && waiting.count() + 1 >= WAITING
        {
            clipboard.pastes.retain(|paste| paste.serial != oldest);
        }
        clipboard.serial = clipboard.serial.wrapping_add(1);
        let serial = clipboard.serial;
        clipboard.pastes.push(Paste {
            serial,
            session: id,
            into,
            since,
        });
        handle.clipboard(id, ClipboardNotice::Transfer { mime_type, serial });
    }

    /// The end of a pipe that what the clipboard offers in `mime_type` comes out of, for
    /// session `id`; `None` if nothing is, or the session offers it itself.
    fn read_clipboard(&mut self, id: ClipboardUser, mime_type: String) -> Option<OwnedFd> {
        let owner = self.session_clipboard.owner.as_ref()?;
        if owner.is_session(id) || !owner.mime_types().contains(&mime_type) {
            return None;
        }
        let (from, into) = pipe_with(PipeFlags::CLOEXEC)
            .inspect_err(|e| tracing::warn!(%e, "no pipe to read the clipboard"))
            .ok()?;
        match owner {
            Owner::Session(other, _) => {
                let other = *other;
                self.paste_from_session(other, mime_type, into);
            }
            Owner::Client(_) => {
                request_data_device_client_selection(&self.seat.seat, mime_type, into)
                    .inspect_err(|e| tracing::debug!(%e, "a session cannot read the clipboard"))
                    .ok()?;
            }
        }
        Some(from)
    }

    /// When [`Self::expire_pastes`] has one to let go next.
    pub(super) fn paste_deadline(&self) -> Option<MonoTime> {
        let pastes = &self.session_clipboard.pastes;
        pastes.first()?.since.checked_add(PATIENCE)
    }

    /// Lets go of the pastes no session came for (once per loop iteration).
    pub(super) fn expire_pastes(&mut self, now: MonoTime) {
        let pastes = &mut self.session_clipboard.pastes;
        pastes.retain(|paste| now.saturating_duration_since(paste.since) < PATIENCE);
    }

    fn clipboard_owner_changed(&self) {
        for &id in &self.session_clipboard.members {
            self.tell_clipboard_owner(id);
        }
    }

    /// Tells session `id` who offers what.
    fn tell_clipboard_owner(&self, id: ClipboardUser) {
        let owner = self.session_clipboard.owner.as_ref();
        if let Some(handle) = self.portal_handle() {
            let notice = ClipboardNotice::Owner {
                mime_types: owner.map(Owner::mime_types).unwrap_or_default(),
                by_session: owner.is_some_and(|owner| owner.is_session(id)),
            };
            handle.clipboard(id, notice);
        }
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
