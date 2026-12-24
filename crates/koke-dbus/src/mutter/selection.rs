// SPDX-License-Identifier: GPL-3.0-or-later
//! What a session does with the clipboard and hears of it (ADR-042): the types between
//! `org.gnome.Mutter.Clipboard`'s objects ([`super::MutterBackend::clipboard`]) and the
//! compositor's selection.

use std::os::fd::OwnedFd;

use super::{CaptureId, RemoteId};
use crate::Answer;

/// A session whose user let its program have the clipboard.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClipboardUser {
    /// A remote desktop session.
    Remote(RemoteId),
    /// An input capture session.
    Capture(CaptureId),
}

/// What a session does with the clipboard, in the order it asked.
#[derive(Debug)]
pub enum ClipboardRequest {
    /// The session takes part in the clipboard from now on: it is told of each owner
    /// ([`ClipboardNotice::Owner`]), starting with the present one.
    Enable,
    /// It takes no part any more: what it offered goes.
    Disable,
    /// It offers the clipboard in these types; none gives up what it offered.
    Offer(Vec<String>),
    /// Reads the clipboard in this type: the end of a pipe its owner writes to. Dropping the
    /// answer refuses it (nothing is offered in the type).
    Read(String, Answer<OwnedFd>),
    /// Where the data asked for with this serial ([`ClipboardNotice::Transfer`]) are written.
    /// Dropping the answer refuses it (nobody waits for them).
    Write(u32, Answer<OwnedFd>),
    /// The session wrote all it writes for the serial (whether it could).
    WriteDone(u32, bool),
}

/// What the compositor tells a session that takes part in the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardNotice {
    /// The clipboard is offered in these types now (none: it is empty).
    Owner {
        /// The types it is offered in.
        mime_types: Vec<String>,
        /// The session offers it itself.
        by_session: bool,
    },
    /// A program pastes what the session offers: it is to write the data in this type
    /// ([`ClipboardRequest::Write`]).
    Transfer {
        /// The type asked for.
        mime_type: String,
        /// Names the transfer.
        serial: u32,
    },
}
