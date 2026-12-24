// SPDX-License-Identifier: GPL-3.0-or-later
//! What koke-dbus tells the app, through the sender the app gave it (m3-plan 3 の 17, 4.4).

/// A change in what koke-dbus publishes, or an ask of logind's about the session's lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbusEvent {
    /// Every face asked for is published or was found taken (or nothing could be published):
    /// what depends on the names (the portal's activation, the autostart) may start
    /// (design 6.4's order). Sent once.
    Ready,
    /// The face of this well-known name is not published: another process owns the name
    /// (requested with DO_NOT_QUEUE, never queued for), or it could not be requested; or,
    /// after [`Self::Ready`], the face lost it (the connection to the bus closed, or the bus
    /// took it away: judgment-log 138). Sent once a name.
    NameLost(&'static str),
    /// logind asks the session to lock itself (`loginctl lock-session`, a program that calls
    /// its `Lock`).
    LockAsked,
    /// logind asks the session to unlock itself (`loginctl unlock-session`, a display manager
    /// after the user signed in there again).
    UnlockAsked,
    /// The thread of the faces panicked: nobody asks for anything through them any more, nor
    /// for the end of what they asked for before.
    Panicked,
}
