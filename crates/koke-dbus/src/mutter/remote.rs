// SPDX-License-Identifier: GPL-3.0-or-later
//! What a remote desktop session (ADR-042) asks of the compositor, and what the compositor
//! tells of it: the types between `org.gnome.Mutter.RemoteDesktop`'s objects
//! ([`super::MutterBackend::remote_desktop`]) and the compositor's input path.

use std::os::fd::OwnedFd;

use super::CastId;
use crate::Answer;

/// A remote desktop session: never the same for two sessions of one service.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RemoteId(pub(crate) u64);

impl RemoteId {
    /// The id as a number (for logs, and to tell the session's keys and buttons apart).
    pub fn get(self) -> u64 {
        self.0
    }

    /// The session numbered `n` (a test's).
    #[cfg(feature = "testing")]
    pub fn from_raw(n: u64) -> Self {
        Self(n)
    }
}

/// The kinds of input device a session may use, as the portal's bits.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceKinds {
    /// A keyboard.
    pub keyboard: bool,
    /// A pointer: its motion, buttons and wheel.
    pub pointer: bool,
}

impl DeviceKinds {
    /// Every kind a session has (no touchscreen).
    pub const ALL: Self = Self {
        keyboard: true,
        pointer: true,
    };
    const KEYBOARD: u32 = 1;
    const POINTER: u32 = 2;

    /// The kinds of `bits` kokeWM has; the others are left out.
    pub fn from_bits(bits: u32) -> Self {
        Self {
            keyboard: bits & Self::KEYBOARD != 0,
            pointer: bits & Self::POINTER != 0,
        }
    }

    /// The kinds as bits.
    pub fn bits(self) -> u32 {
        let bit = |on, bit| if on { bit } else { 0 };
        bit(self.keyboard, Self::KEYBOARD) | bit(self.pointer, Self::POINTER)
    }
}

/// What a session asks, in the order it asked. A session that was not started, or ended, is
/// answered by dropping the answer.
#[derive(Debug)]
pub enum RemoteRequest {
    /// Starts the session, with the casts of the screen cast session that goes with it (each
    /// is started after it): its input is taken from now on.
    Start(RemoteId, Vec<CastId>, Answer<LockKeys>),
    /// The session ended: everything it holds goes up. One that is not there is no error.
    Stop(RemoteId),
    /// An input of the session.
    Input(RemoteId, RemoteInput),
    /// A socket the caller speaks EI on, for devices of these kinds. Dropping the answer
    /// refuses it.
    ConnectToEis(RemoteId, DeviceKinds, Answer<OwnedFd>),
}

/// One input of a session (`Notify*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RemoteInput {
    /// The key of this evdev code.
    Key {
        /// Linux's `KEY_*`.
        code: u32,
        /// Down, else up.
        pressed: bool,
    },
    /// The key that gives this keysym in the seat's keymap.
    Keysym {
        /// An XKB keysym.
        keysym: u32,
        /// Down, else up.
        pressed: bool,
    },
    /// A button of the pointer.
    Button {
        /// Linux's `BTN_*`.
        code: u32,
        /// Down, else up.
        pressed: bool,
    },
    /// The pointer moves by this much, in the desktop's logical pixels.
    Motion {
        /// To the right.
        dx: f64,
        /// Down.
        dy: f64,
    },
    /// The pointer moves to a point of what a cast of the session shows.
    MotionAbsolute {
        /// The cast.
        cast: CastId,
        /// From the left edge of what it shows, in logical pixels.
        x: f64,
        /// From its top edge.
        y: f64,
    },
    /// A smooth scroll, in logical pixels.
    Axis {
        /// To the right.
        dx: f64,
        /// Down.
        dy: f64,
        /// What scrolls.
        source: AxisSource,
        /// The scroll ends here (a finger lifted).
        finish: bool,
    },
    /// Steps of a wheel.
    AxisDiscrete {
        /// The horizontal wheel, else the vertical one.
        horizontal: bool,
        /// Down or to the right when positive.
        steps: i32,
    },
}

/// What a smooth scroll comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AxisSource {
    /// Fingers on a touchpad.
    #[default]
    Finger,
    /// A wheel.
    Wheel,
    /// Another continuous motion.
    Continuous,
}

/// The lock keys' state in the seat's keymap (`CapsLockState`, `NumLockState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LockKeys {
    /// Caps Lock is on.
    pub caps: bool,
    /// Num Lock is on.
    pub num: bool,
}

/// What the compositor tells a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteNotice {
    /// The compositor ended the session (`Closed`).
    Closed(RemoteId),
    /// The lock keys changed; told to every session.
    LockKeys(LockKeys),
}
