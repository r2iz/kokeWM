// SPDX-License-Identifier: GPL-3.0-or-later
//! Variable refresh rate switched only where KMS needs no modeset for it (m5a-plan 3 の 14,
//! ADR-028 決定 15): an on-demand switch that would black the screen for a modeset is never
//! made, and one KMS refuses leaves everything as it was. A modeset made anyway (a head lit,
//! powered on, or after the session's activation) carries the value wanted of the output.
//!
//! A CRTC's switch is part of its scanout chain (`ScanoutChain::try_vrr` and
//! `ScanoutChain::vrr_in_modeset`): `KmsScanout` (Smithay's
//! `DrmCompositor::try_vrr_without_modeset` of kokeWM's Smithay patch 13, and `use_vrr`) in
//! production, the testkit's `FakeScanout` in tests. A prepared value reaches KMS only with a
//! page flip; the presenter (`DrmPresenter`) tries it before a frame is drawn, makes the
//! draw after it give a frame to queue also when nothing else changed, and follows the
//! value through the queue and the flip ([`VrrState`]). The app asks for a frame of the
//! output once a try prepared a value (`app::tty::vrr`).

use std::time::Duration;

use koke_time::MonoTime;

use crate::output::FrameId;

/// The outcome of `ScanoutChain::try_vrr`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VrrTry {
    /// KMS takes the value without a modeset: the next queued frame's page flip carries it,
    /// and a draw after the try gives a frame to queue even when nothing else changed. A
    /// queue that fails, a resume and turning the CRTC off before then put it back. (On an
    /// inactive device the try fails instead; a value prepared before the pause stays until
    /// the resume, which puts it back: a queue the inactive device refuses does not.)
    Prepared,
    /// KMS refused the value without a modeset (it may need one); nothing changed.
    Refused,
    /// The next commit is a modeset already (the first one, after the session's activation,
    /// after DPMS off); nothing was tested or changed. That modeset carries the value wanted
    /// of the output (`ScanoutChain::vrr_in_modeset`).
    Busy,
}

/// The outcome of `ScanoutChain::vrr_in_modeset`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModesetVrr {
    /// The next commit, a modeset, writes the value (KMS took it in an ALLOW_MODESET
    /// TEST_ONLY commit of the CRTC).
    Set,
    /// KMS refused the value even with a modeset; the next commit writes the value it had.
    Refused,
    /// The next commit is no modeset: nothing was tested or changed (a switch without a
    /// modeset is `ScanoutChain::try_vrr`'s).
    NoModeset,
}

/// Where one CRTC's VRR_ENABLED stands, as its presenter follows it (m5a-tables 4.4: `P`,
/// `Q` and `A`; the value wanted, `D`, is the app's).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct VrrState {
    /// The value the next commit or page flip writes (`P`): a value a try prepared, or the
    /// CRTC's.
    pub(crate) prepared: bool,
    /// The value the frame whose flip is pending wrote, and that frame (`Q`).
    pub(crate) queued: Option<(bool, FrameId)>,
    /// The value of the frame flipped last (`A`): the one the screen runs at. `None` until
    /// a frame of the presenter flipped. The clock, presentation and the cursor's throttle
    /// read only it.
    pub(crate) applied: Option<bool>,
}

/// What an output's VRR runs as (`outputs.toml`'s `vrr`, m5a-tables 4.1). An output that
/// cannot run at a variable refresh runs without it whatever its mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum VrrMode {
    /// Never.
    Off,
    /// While its content asks for it (the on-demand policy, `app::vrr`).
    #[default]
    OnDemand,
    /// Always, but while something forbids it (the output stopped, the lock, a color switch,
    /// an overview).
    Always,
}

impl VrrMode {
    /// Every mode, by its name in `outputs.toml` and kokectl.
    pub(crate) const NAMED: [(&'static str, Self); 3] = [
        ("off", Self::Off),
        ("on-demand", Self::OnDemand),
        ("always", Self::Always),
    ];

    /// Its name in `outputs.toml` and kokectl.
    pub(crate) fn name(self) -> &'static str {
        Self::NAMED
            .iter()
            .find(|(_, mode)| *mode == self)
            .map_or("on-demand", |(name, _)| name)
    }

    /// The mode named `name`.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::NAMED
            .iter()
            .find(|(known, _)| *known == name)
            .map(|&(_, mode)| mode)
    }
}

/// What an output's content asks of its VRR at one time (m5a-tables 4.2's kinds).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VrrAsk {
    /// VRR is wanted: it is entered at once, or once the cooldown of the last exit ends.
    Enter,
    /// VRR is not wanted: it is left once this has held for [`VrrDebounce::LEAVE_AFTER`].
    Leave,
    /// Something forbids VRR: it is left at once.
    Forbidden,
}

/// What a step of [`VrrDebounce`] did.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DebounceStep {
    /// VRR is wanted from now on.
    Entered,
    /// VRR is not wanted from now on: the ask was [`VrrAsk::Leave`] long enough.
    Left,
    /// VRR is not wanted from now on: something forbade it.
    LeftAtOnce,
    /// VRR is asked for within the cooldown of the last exit: it is entered at `until` if
    /// it is still asked for then (told once per cooldown).
    Waits { until: MonoTime },
    /// Nothing that matters changed.
    Held,
}

/// The debounce and cooldown of an output's VRR (m5a-tables 4.3; ADR-028 decision 16): the
/// value wanted of it follows what its content asks, entering at once and leaving only after
/// the ask to leave held for [`Self::LEAVE_AFTER`], or at once when something forbids it;
/// after an exit it is not entered again before [`Self::COOLDOWN`] passed. Pure: the caller
/// steps it at the times it gives ([`Self::deadline`]) and whenever the ask may have changed.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VrrDebounce {
    phase: Phase,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
enum Phase {
    /// Not wanted.
    #[default]
    Out,
    /// Wanted.
    In,
    /// Wanted, but asked to leave since `since`.
    Leaving { since: MonoTime },
    /// Not wanted, and not wanted again before `until`; `asked`: the ask to enter came
    /// within it (and was told).
    Cooldown { until: MonoTime, asked: bool },
}

impl VrrDebounce {
    /// How long an ask to leave holds before VRR is left.
    pub(crate) const LEAVE_AFTER: Duration = Duration::from_millis(500);
    /// How long after an exit VRR is not entered again.
    pub(crate) const COOLDOWN: Duration = Duration::from_secs(1);

    /// Whether VRR is wanted now.
    pub(crate) fn wanted(&self) -> bool {
        matches!(self.phase, Phase::In | Phase::Leaving { .. })
    }

    /// When the next step is due without a change of the ask: the end of an ask to leave,
    /// or of the cooldown.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        match self.phase {
            Phase::Out | Phase::In => None,
            Phase::Leaving { since } => Some(after(since, Self::LEAVE_AFTER)),
            Phase::Cooldown { until, .. } => Some(until),
        }
    }

    /// Follows the content's `ask` at `now`, after what is due by then.
    pub(crate) fn follow(&mut self, ask: VrrAsk, now: MonoTime) -> DebounceStep {
        // An exit that came due is the step: the ask is followed from its cooldown at the
        // next step.
        if let Phase::Leaving { since } = self.phase
            && now >= after(since, Self::LEAVE_AFTER)
        {
            self.phase = cooled(now);
            return DebounceStep::Left;
        }
        if let Phase::Cooldown { until, .. } = self.phase
            && now >= until
        {
            self.phase = Phase::Out;
        }
        let (phase, step) = match (self.phase, ask) {
            (Phase::Out, VrrAsk::Enter) => (Phase::In, DebounceStep::Entered),
            (Phase::In, VrrAsk::Leave) => (Phase::Leaving { since: now }, DebounceStep::Held),
            (Phase::Leaving { .. }, VrrAsk::Enter) => (Phase::In, DebounceStep::Held),
            (Phase::In | Phase::Leaving { .. }, VrrAsk::Forbidden) => {
                (cooled(now), DebounceStep::LeftAtOnce)
            }
            (
                Phase::Cooldown {
                    until,
                    asked: false,
                },
                VrrAsk::Enter,
            ) => (
                Phase::Cooldown { until, asked: true },
                DebounceStep::Waits { until },
            ),
            (Phase::Cooldown { until, .. }, VrrAsk::Leave | VrrAsk::Forbidden) => (
                Phase::Cooldown {
                    until,
                    asked: false,
                },
                DebounceStep::Held,
            ),
            (phase, _) => (phase, DebounceStep::Held),
        };
        self.phase = phase;
        step
    }
}

/// The cooldown of an exit at `now`.
fn cooled(now: MonoTime) -> Phase {
    Phase::Cooldown {
        until: after(now, VrrDebounce::COOLDOWN),
        asked: false,
    }
}

/// `t` + `d`, or `t` where that is past the clock's end.
fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).unwrap_or(t)
}

#[cfg(test)]
mod debounce_tests;
#[cfg(test)]
mod tests;
