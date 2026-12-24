// SPDX-License-Identifier: GPL-3.0-or-later
//! The machine's sleep, as logind announces it (m3-plan R3, 3 の 41; ADR-024, the logind
//! part): before the machine sleeps, the outputs that are on are powered off, and the
//! machine waits (logind's delay inhibitor, a [`SleepDelay`]) until the backend reports that
//! every one is off and no flip is pending ([`State::settle_sleep`]), or until
//! [`SETTLE_LIMIT`] has passed (the loop's timer: [`State::expire_sleep_delay`]). After the
//! wake the same outputs are let on again: the asks say why (`PowerAsk::SleepOff` and
//! `Resume`), so that the wake undoes only the sleep's off (m6-plan 3.24). No flip is then pending across the suspend,
//! and each output comes back by its power-on (a full frame in a modeset), as from DPMS.
//! Between the announcement and the wake the user's input does not power them on
//! ([`State::sleep_holds_input`]; at most [`INPUT_HOLD`]).
//!
//! The backend's own look-out for a wake (`app::wake`, the time slept) stays the way back
//! when logind says nothing (no logind, `[power] logind = false`); it leaves an output that
//! is off to its power-on.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::time::Duration;

use koke_dbus::logind::SleepDelay;
use koke_time::{Clock, MonoTime};

use super::State;
use super::input_capture::CaptureEnd;
use super::power::PowerAsk;
use crate::input::OutputId;

/// How long the machine waits for the outputs at most: well under logind's default
/// `InhibitDelayMaxSec` (5 s), well over a flip and a CRTC's power-off (a few refreshes).
pub(crate) const SETTLE_LIMIT: Duration = Duration::from_secs(2);

/// How long after logind's announcement the user's input leaves the outputs off, unless
/// logind tells of the wake first: the release of the key that asked for the sleep, or a
/// palm on the touchpad as the lid closes, comes while the machine goes down. The monotonic
/// clock stands still while the machine sleeps, so this bounds only the time awake: it
/// matters when logind never tells of the wake.
pub(crate) const INPUT_HOLD: Duration = Duration::from_secs(10);

/// The sleep the outputs are got ready for.
#[derive(Debug, Default)]
pub(crate) struct SleepState {
    /// The delay held until the outputs are ready, and the announcement it came with.
    held: Option<(SleepDelay, Announcement)>,
    /// The latest announcement.
    announced: Announcement,
    /// The outputs powered off for the sleep, to power on after it.
    powered_off: Vec<OutputId>,
    /// When the latest sleep was announced, until logind tells of the wake.
    announced_at: Option<MonoTime>,
}

/// Numbers logind's announcements of sleep, so that the limit of one releases only its own
/// delay.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Announcement(u64);

impl State {
    /// logind announced a sleep: the outputs that are on are asked off for it (the loop
    /// carries it out), and `delay` is held until the backend reports them settled, or the loop's timer
    /// of [`SETTLE_LIMIT`] expires it. Returns the announcement the timer names.
    pub(crate) fn prepare_for_sleep(&mut self, delay: SleepDelay) -> Announcement {
        self.end_capture(CaptureEnd::Interrupted);
        let sleep = &mut self.sleep;
        sleep.announced = Announcement(sleep.announced.0.wrapping_add(1));
        let announced = sleep.announced;
        sleep.announced_at = Some(self.clock.now());
        if delay.holds() || sleep.held.is_none() {
            sleep.held = Some((delay, announced));
        }
        let asked = self.ask_every_output(PowerAsk::SleepOff);
        for id in asked {
            if !self.sleep.powered_off.contains(&id) {
                self.sleep.powered_off.push(id);
            }
        }
        tracing::info!(
            outputs = self.sleep.powered_off.len(),
            "the outputs are powered off before the machine sleeps"
        );
        announced
    }

    /// Whether the user's input at `now` is to leave the outputs off (`app::power`): logind
    /// announced a sleep less than [`INPUT_HOLD`] ago and has not told of the wake.
    pub(crate) fn sleep_holds_input(&self, now: MonoTime) -> bool {
        self.sleep
            .announced_at
            .is_some_and(|at| now.saturating_duration_since(at) < INPUT_HOLD)
    }

    /// Whether a delay of the machine's sleep waits for the backend.
    pub(crate) fn sleep_waits(&self) -> bool {
        self.sleep.held.is_some()
    }

    /// The backend's report, after it carried out the outputs' power: `settled` when no
    /// output is still turning off and no flip is pending. The machine may sleep then.
    pub(crate) fn settle_sleep(&mut self, settled: bool) {
        if settled && let Some((delay, _)) = self.sleep.held.take() {
            tracing::info!("the outputs are ready: the machine may sleep");
            delay.release();
        }
    }

    /// The limit of `announced`'s delay passed: the machine may sleep, ready or not (a
    /// WARN). A later announcement's delay is not released.
    pub(crate) fn expire_sleep_delay(&mut self, announced: Announcement) {
        if self
            .sleep
            .held
            .as_ref()
            .is_some_and(|(_, held)| *held == announced)
            && let Some((delay, _)) = self.sleep.held.take()
        {
            tracing::warn!(
                limit = ?SETTLE_LIMIT,
                "the outputs were not ready in time: the machine sleeps anyway"
            );
            delay.release();
        }
    }

    /// logind told of the wake: a delay still held is released, the user's input wakes the
    /// outputs again, and the outputs powered off for the sleep (and still there) are let on
    /// again (`PowerAsk::Resume`: one also held off for another reason stays off).
    pub(crate) fn resumed_from_sleep(&mut self) {
        self.sleep.held = None;
        self.sleep.announced_at = None;
        let powered_off = std::mem::take(&mut self.sleep.powered_off);
        tracing::info!(
            outputs = powered_off.len(),
            "the machine woke: the outputs are powered on again"
        );
        for id in powered_off {
            self.request_output_power(id, PowerAsk::Resume);
        }
    }
}
