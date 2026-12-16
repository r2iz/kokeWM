// SPDX-License-Identifier: GPL-3.0-or-later
//! The client buffers one output scans out, held by state and retired only on evidence
//! (m5a-plan 3 の 8 and 4.5, ADR-028 決定 10, m5a-tables 3.2).
//!
//! A buffer a plane took is [`Preparing`](HoldState::Preparing) from the draw, then
//! [`Queued`](HoldState::Queued) with its frame and [`OnScreen`](HoldState::OnScreen) once that
//! frame's flip is seen; [`Unknown`](HoldState::Unknown) when the flip it waited for was
//! abandoned and whether it shows cannot be told. A hold retires on one of two pieces of
//! evidence only ([`ScanoutRetirement`]): the flip of a later frame of the output, which set
//! every plane anew, or a commit that turned the CRTC off. A hold whose frame never reached KMS
//! (the queue was refused, the drawn frame was not queued) is dropped without evidence.
//! Everything else keeps the holds: a refused commit that would have turned the CRTC off, a
//! flip event older than the frame waited for, a pause of the session, a device rebuild (the
//! holds are KMS's side, ADR-021 決定 6), `LostUnproven` (ADR-021 決定 11), a color switch's
//! commit (it writes no plane's framebuffer, J-1338), a surface destroyed or its client gone.
//!
//! A hold is a copy of the buffer and nothing more: it neither releases the `wl_buffer` nor
//! signals a release point. Both happen when the last copy goes (Smithay's frame state,
//! `ClientBuffersInFlight`, the holds of other outputs, the layers and snapshots, captures;
//! ADR-021 決定 7). Each hold is counted in the census (`app.scanout_holds`), which a clean
//! turn-off brings back to zero.
//!
//! The table of events and states is m5a-tables 3.2; each method names its rows (H-E*).

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "what the events settled is read by the tests (m5a-plan F2)"
    )
)]

use koke_resource::census::{Census, Tracked};
use smithay::backend::renderer::utils::Buffer;

use super::census_keys::SCANOUT_HOLDS;
use crate::output::FrameId;

/// The plane of an output a client buffer is scanned out on. Only informs: a flip sets every
/// plane of the output, so which plane a hold is on does not change when it retires.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScanoutPlane {
    /// The primary plane.
    Primary,
    /// An overlay plane.
    Overlay,
}

/// Where a held buffer is on its way to the screen and off it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HoldState {
    /// A plane took it in the frame drawn last, not queued yet.
    Preparing,
    /// Its frame is queued; its flip is not seen yet.
    Queued(FrameId),
    /// Its frame's flip was seen: it is on screen.
    OnScreen(FrameId),
    /// The flip of its frame, or of a later one, was abandoned: it may be on screen.
    Unknown(FrameId),
}

/// The evidence a hold retired on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScanoutRetirement {
    /// The flip of this later frame of the output was seen: it set every plane anew, with
    /// another buffer or none.
    ReplacedBy(FrameId),
    /// A commit that turned the output's CRTC off (or set it anew) went through, or the
    /// device was closed.
    Disabled,
}

/// What an event did to an output's holds.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    /// The holds retired, on [`Self::evidence`].
    pub(crate) retired: usize,
    /// The evidence of the retired holds; `None` if none retired.
    pub(crate) evidence: Option<ScanoutRetirement>,
    /// The holds dropped because their frame never reached KMS.
    pub(crate) unsent: usize,
}

impl Settled {
    fn retired(retired: usize, evidence: ScanoutRetirement) -> Self {
        Self {
            retired,
            evidence: (retired > 0).then_some(evidence),
            unsent: 0,
        }
    }
}

/// The client buffers one output's planes scan out, from the draw that took them until the
/// evidence that they are off screen. `B` is the held copy (a Smithay [`Buffer`]).
#[derive(Debug)]
pub(crate) struct ScanoutHolds<B = Buffer> {
    holds: Vec<Hold<B>>,
    /// The frame queued whose flip is awaited.
    awaited: Option<FrameId>,
    census: Census,
}

#[derive(Debug)]
struct Hold<B> {
    plane: ScanoutPlane,
    state: HoldState,
    buffer: B,
    _tracked: Tracked,
}

impl<B> ScanoutHolds<B> {
    /// No holds; they will be counted in `census`.
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            holds: Vec::new(),
            awaited: None,
            census: census.clone(),
        }
    }

    /// H-E1: a frame was drawn whose planes took `scanouts`. They are
    /// [`Preparing`](HoldState::Preparing), in place of those of the frame drawn before and
    /// not queued (dropped as unsent). Called for every frame drawn, a composited one with
    /// no `scanouts`: [`Self::queued`] takes whatever is `Preparing` as its frame's.
    pub(crate) fn drawn(&mut self, scanouts: Vec<(ScanoutPlane, B)>) -> Settled {
        let settled = self.not_queued();
        self.holds
            .extend(scanouts.into_iter().map(|(plane, buffer)| Hold {
                plane,
                state: HoldState::Preparing,
                buffer,
                _tracked: self.census.track(SCANOUT_HOLDS),
            }));
        settled
    }

    /// H-E2: the frame drawn last was queued as `frame`, whose flip is now awaited.
    pub(crate) fn queued(&mut self, frame: FrameId) {
        for hold in &mut self.holds {
            if hold.state == HoldState::Preparing {
                hold.state = HoldState::Queued(frame);
            }
        }
        self.awaited = Some(frame);
    }

    /// H-E3: the frame drawn last did not reach KMS (its queue was refused: EACCES, EBUSY,
    /// an inactive device; or it was not queued). Its holds are dropped as unsent; those of
    /// frames queued before stay.
    pub(crate) fn not_queued(&mut self) -> Settled {
        let before = self.holds.len();
        self.holds.retain(|hold| hold.state != HoldState::Preparing);
        Settled {
            unsent: before - self.holds.len(),
            ..Settled::default()
        }
    }

    /// H-E4, H-E5, H-E13: the flip of `frame` was seen. If it is the frame awaited, its
    /// holds are [`OnScreen`](HoldState::OnScreen) and every hold of an earlier frame
    /// retires ([`ScanoutRetirement::ReplacedBy`]), on the plane `frame` used as on those it
    /// did not. A flip of any other frame (H-E6: the late event of a flip abandoned) changes
    /// nothing.
    pub(crate) fn flipped(&mut self, frame: FrameId) -> Settled {
        if self.awaited != Some(frame) {
            return Settled::default();
        }
        self.awaited = None;
        let before = self.holds.len();
        self.holds.retain_mut(|hold| match hold.state {
            HoldState::Preparing => true,
            HoldState::Queued(id) if id == frame => {
                hold.state = HoldState::OnScreen(frame);
                true
            }
            HoldState::Queued(_) | HoldState::OnScreen(_) | HoldState::Unknown(_) => false,
        });
        Settled::retired(
            before - self.holds.len(),
            ScanoutRetirement::ReplacedBy(frame),
        )
    }

    /// H-E7: the flip awaited was abandoned (after a wake, three refreshes on): whether its
    /// frame or the one before shows cannot be told, so their holds are
    /// [`Unknown`](HoldState::Unknown) until the next flip.
    pub(crate) fn flip_abandoned(&mut self) {
        self.awaited = None;
        for hold in &mut self.holds {
            if let HoldState::Queued(id) | HoldState::OnScreen(id) = hold.state {
                hold.state = HoldState::Unknown(id);
            }
        }
    }

    /// H-E8, H-E9, H-E11, H-E17: a commit that turned the output's CRTC off went through
    /// (DPMS off, the output let go, every output turned off, a later configuration that
    /// sets the CRTC anew after a refused one) or the device was closed. Every hold retires
    /// ([`ScanoutRetirement::Disabled`]), but those of a frame drawn and not queued, which
    /// are dropped as unsent.
    pub(crate) fn disabled(&mut self) -> Settled {
        let unsent = self.not_queued().unsent;
        let retired = self.holds.len();
        self.holds.clear();
        self.awaited = None;
        Settled {
            unsent,
            ..Settled::retired(retired, ScanoutRetirement::Disabled)
        }
    }

    /// H-E10: the commit that would have turned the CRTC off was refused, or KMS lost the
    /// connector. Holds of a frame drawn and not queued are dropped as unsent, the frame
    /// queued is [`Unknown`](HoldState::Unknown), and the rest stays until
    /// [`Self::disabled`].
    pub(crate) fn disable_unproven(&mut self) -> Settled {
        let settled = self.not_queued();
        self.awaited = None;
        for hold in &mut self.holds {
            if let HoldState::Queued(id) = hold.state {
                hold.state = HoldState::Unknown(id);
            }
        }
        settled
    }

    /// The holds, oldest first, with their planes, states and buffers.
    pub(crate) fn holds(&self) -> impl Iterator<Item = (ScanoutPlane, HoldState, &B)> {
        self.holds.iter().map(|h| (h.plane, h.state, &h.buffer))
    }

    /// True if nothing is held.
    pub(crate) fn is_empty(&self) -> bool {
        self.holds.is_empty()
    }
}

#[cfg(test)]
mod tests;
