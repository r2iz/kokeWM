// SPDX-License-Identifier: GPL-3.0-or-later
//! What an input capture session asks of the compositor and hears from it (ADR-042): the
//! domain's words, without D-Bus's.

use std::os::fd::OwnedFd;

use super::DeviceKinds;
use crate::Answer;

/// Names an input capture session, never the same for two of them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CaptureId(pub(super) u64);

impl CaptureId {
    /// Its number, for the logs.
    pub fn get(self) -> u64 {
        self.0
    }

    /// The id `n`, for tests of the compositor's side.
    #[cfg(any(test, feature = "testing"))]
    pub const fn from_raw(n: u64) -> Self {
        Self(n)
    }
}

/// A line on the desktop in logical pixels: (x1, y1) to (x2, y2), both included.
pub type Line = (i32, i32, i32, i32);

/// The outputs a capture's barriers may stand around.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zones {
    /// The number of this layout; it goes up with each change.
    pub serial: u32,
    /// One for each output.
    pub zones: Vec<Zone>,
}

/// An output in logical pixels.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    /// Its left edge.
    pub x: i32,
    /// Its top edge.
    pub y: i32,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
}

/// Why a barrier was not taken.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BarrierRefusal {
    /// The zones changed since the caller read them.
    OldZones,
    /// It is not on the desktop's outer edge, within one zone.
    Misplaced,
    /// The session has as many as it may.
    TooMany,
}

/// A request of an input capture session. A session that is not open is not answered.
#[derive(Debug)]
pub enum CaptureRequest {
    /// The session is there from now on, for devices of these kinds; it captures nothing yet.
    Open(CaptureId, DeviceKinds),
    /// The session goes, with its capture, its barriers and its EI connection.
    Close(CaptureId),
    /// The zones now.
    Zones(CaptureId, Answer<Zones>),
    /// A barrier for the zones numbered `serial`: its id, never 0.
    AddBarrier {
        /// The session.
        id: CaptureId,
        /// The zones it was made for ([`Zones::serial`]).
        serial: u32,
        /// Where it is.
        line: Line,
        /// Takes its id, or why there is none.
        answer: Answer<Result<u32, BarrierRefusal>>,
    },
    /// The session's barriers go; it is as after [`Self::Disable`].
    ClearBarriers(CaptureId),
    /// The pointer leaving the desktop over a barrier starts a capture from now on.
    Enable(CaptureId),
    /// No capture starts any more, and the one that goes on ends without a notice.
    Disable(CaptureId),
    /// The session's capture that goes on ends without a notice, and the pointer goes to the
    /// point told, if one is.
    Release(CaptureId, Option<(f64, f64)>),
    /// The socket the session's client receives the input on.
    ConnectToEis(CaptureId, Answer<OwnedFd>),
}

/// What the compositor tells of an input capture session.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CaptureNotice {
    /// The pointer crossed a barrier: the input is the client's from now on.
    Activated {
        /// The session.
        id: CaptureId,
        /// The barrier's id.
        barrier: u32,
        /// The capture's number, which EI gives as its sequence number.
        activation: u32,
        /// Where the pointer was going, off the desktop.
        cursor: (f64, f64),
    },
    /// A capture ended.
    Deactivated {
        /// The session.
        id: CaptureId,
        /// The capture's number.
        activation: u32,
    },
    /// No capture starts until the session is enabled again.
    Disabled(CaptureId),
    /// The zones changed; the session's barriers are gone.
    ZonesChanged(CaptureId),
    /// The compositor ended the session.
    Closed(CaptureId),
}
