// SPDX-License-Identifier: GPL-3.0-or-later
//! The watch of each output's backdrop blur (m6-plan 4.3a "ぼかしの落とし", 4.11's blur
//! row; ADR-031 decision 40): Enabled → Fallback → Probe, by the GPU time of the frame's
//! blur passes (koke-render's `PassTimes::blur`, [`PassKind::Blur`]'s budget).
//!
//! - **Enabled**: the output's glasses blur. Once its measured frames have all overrun the
//!   budget for [`OVERRUN_FOR`] (at least [`MIN_OVERRUNS`] of them, none within the budget,
//!   no gap of more than [`GAP`] between two), it falls back.
//! - **Fallback**: its glasses draw their tint alone, for the cooling ([`COOLING`] first);
//!   the declarations do not change. A failed allocation of the blur's images falls back
//!   too.
//! - **Probe**: the first frame the output draws after the cooling ([`BlurGuard::blurs`];
//!   the watch asks for no frame of its own) blurs again and is measured, with the frames
//!   after it, until [`PROBE_SUBMISSIONS`] measured frames or [`PROBE_FOR`] with at least
//!   one. Fewer than half overran: Enabled, and the cooling starts again from [`COOLING`];
//!   else Fallback, its cooling doubled up to [`MAX_COOLING`].
//!
//! A frame that ran no blur pass (its glasses drew blurs kept from earlier frames, or it has
//! no glass) is no measurement, not a blur of no cost (m6-plan 5 U8's note (6)); a time still
//! pending or unknown is none either. A device rebuild starts every run and probe again (the
//! new device's times are another story), and so does an output's new mode or size.
//!
//! Pure: the caller asks before each frame whether to blur, hands each settled submission's
//! times, and tells of failed allocations, rebuilds and outputs that change or go.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::Duration;

use koke_render::FrameTimes;
use koke_time::MonoTime;

use super::{GAP, PassKind};
use crate::input::OutputId;

/// How long every measured frame must overrun before the blur falls back.
pub(crate) const OVERRUN_FOR: Duration = Duration::from_secs(2);
/// The fewest overrunning frames of a run that falls back.
pub(crate) const MIN_OVERRUNS: usize = 24;
/// The first cooling of a Fallback.
pub(crate) const COOLING: Duration = Duration::from_secs(10);
/// The longest cooling.
pub(crate) const MAX_COOLING: Duration = Duration::from_secs(80);
/// A probe ends after this many measured frames…
pub(crate) const PROBE_SUBMISSIONS: usize = 24;
/// …or this long after it began, once it measured one.
pub(crate) const PROBE_FOR: Duration = Duration::from_secs(2);

/// What an output's blur does now ([`BlurGuard::state`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum BlurState {
    /// Its glasses blur.
    Enabled,
    /// Its glasses draw their tint alone until `until`.
    Fallback {
        /// When the cooling ends.
        until: MonoTime,
        /// Why it fell back.
        reason: FallbackReason,
    },
    /// Its glasses blur and are measured, since `since`.
    Probe {
        /// The first frame of the probe.
        since: MonoTime,
    },
}

/// Why an output's blur fell back.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FallbackReason {
    /// Its frames overran the budget for [`OVERRUN_FOR`].
    Overrun,
    /// A probe's frames overran.
    Probe,
    /// The blur's images could not be allocated.
    Allocation,
}

/// A change of an output's blur that the caller tells of (a WARN or INFO line).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BlurChange {
    /// It fell back for `cooling`.
    FellBack {
        output: OutputId,
        reason: FallbackReason,
        cooling: Duration,
        /// The measured frames that decided it, and how many of them overran.
        frames: usize,
        over: usize,
    },
    /// A probe found it within the budget again.
    Restored {
        output: OutputId,
        frames: usize,
        over: usize,
    },
}

/// One output's watch.
#[derive(Clone, Debug)]
struct Watch {
    state: BlurState,
    /// The cooling of the next Fallback.
    cooling: Duration,
    /// The current run of overrunning frames: its first and latest frame and their count.
    run: Option<Run>,
    /// A probe's measured frames: whether each overran.
    probe: Vec<bool>,
}

#[derive(Copy, Clone, Debug)]
struct Run {
    first: MonoTime,
    latest: MonoTime,
    frames: usize,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            state: BlurState::Enabled,
            cooling: COOLING,
            run: None,
            probe: Vec::new(),
        }
    }
}

impl Watch {
    /// Falls back at `at` for the cooling, for `reason`.
    fn fall_back(
        &mut self,
        output: OutputId,
        at: MonoTime,
        reason: FallbackReason,
        frames: usize,
        over: usize,
    ) -> BlurChange {
        let until = at.checked_add(self.cooling).unwrap_or(at);
        self.state = BlurState::Fallback { until, reason };
        BlurChange::FellBack {
            output,
            reason,
            cooling: self.cooling,
            frames,
            over,
        }
    }

    /// Starts the run and a probe's measurements again (a probe begins anew at once).
    fn restart(&mut self) {
        self.run = None;
        self.probe.clear();
        if let BlurState::Probe { .. } = self.state {
            self.state = BlurState::Fallback {
                until: MonoTime::from_since_origin(std::time::Duration::ZERO),
                reason: FallbackReason::Probe,
            };
        }
    }
}

/// The watch of every output's blur: see the module documentation.
#[derive(Debug, Default)]
pub(crate) struct BlurGuard {
    outputs: BTreeMap<OutputId, Watch>,
}

impl BlurGuard {
    /// Whether `output`'s frame that begins at `now` blurs its glasses (else it draws their
    /// tint alone). A Fallback whose cooling ended turns into a Probe here.
    pub(crate) fn blurs(&mut self, output: OutputId, now: MonoTime) -> bool {
        let watch = self.outputs.entry(output).or_default();
        if let BlurState::Fallback { until, .. } = watch.state {
            if now < until {
                return false;
            }
            watch.state = BlurState::Probe { since: now };
            watch.probe.clear();
        }
        true
    }

    /// Takes the settled submission of `output`'s frame that began rendering at `at` with
    /// `times`; returns the change it made, if any.
    pub(crate) fn settled(
        &mut self,
        output: OutputId,
        at: MonoTime,
        times: FrameTimes,
    ) -> Option<BlurChange> {
        let FrameTimes::Measured(times) = times else {
            return None;
        };
        let time = PassKind::Blur.time(&times)?;
        let over = time > PassKind::Blur.budget();
        let watch = self.outputs.entry(output).or_default();
        match watch.state {
            BlurState::Enabled => {
                let run = match watch.run {
                    Some(run) if at.saturating_duration_since(run.latest) <= GAP => run,
                    _ => Run {
                        first: at,
                        latest: at,
                        frames: 0,
                    },
                };
                if !over {
                    watch.run = None;
                    return None;
                }
                let run = Run {
                    latest: at.max(run.latest),
                    frames: run.frames + 1,
                    ..run
                };
                watch.run = Some(run);
                let long = run.latest.saturating_duration_since(run.first) >= OVERRUN_FOR;
                (long && run.frames >= MIN_OVERRUNS).then(|| {
                    watch.run = None;
                    watch.fall_back(output, at, FallbackReason::Overrun, run.frames, run.frames)
                })
            }
            BlurState::Fallback { .. } => None,
            BlurState::Probe { since } => {
                if at < since {
                    return None;
                }
                watch.probe.push(over);
                let frames = watch.probe.len();
                let done =
                    frames >= PROBE_SUBMISSIONS || at.saturating_duration_since(since) >= PROBE_FOR;
                if !done {
                    return None;
                }
                let overran = watch.probe.iter().filter(|&&o| o).count();
                watch.probe.clear();
                if overran * 2 >= frames {
                    watch.cooling = (watch.cooling * 2).min(MAX_COOLING);
                    Some(watch.fall_back(output, at, FallbackReason::Probe, frames, overran))
                } else {
                    watch.state = BlurState::Enabled;
                    watch.cooling = COOLING;
                    Some(BlurChange::Restored {
                        output,
                        frames,
                        over: overran,
                    })
                }
            }
        }
    }

    /// The images of `output`'s blur could not be allocated at `now`: it falls back (with
    /// its cooling as it is).
    pub(crate) fn allocation_failed(&mut self, output: OutputId, now: MonoTime) -> BlurChange {
        let watch = self.outputs.entry(output).or_default();
        watch.run = None;
        watch.probe.clear();
        watch.fall_back(output, now, FallbackReason::Allocation, 0, 0)
    }

    /// The device was rebuilt: every run and probe starts again.
    pub(crate) fn generation_changed(&mut self) {
        for watch in self.outputs.values_mut() {
            watch.restart();
        }
    }

    /// `output`'s mode or size changed: its run and probe start again.
    pub(crate) fn output_changed(&mut self, output: OutputId) {
        if let Some(watch) = self.outputs.get_mut(&output) {
            watch.restart();
        }
    }

    /// `output` went.
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.outputs.remove(&output);
    }

    /// What `output`'s blur does now (Enabled for an output never seen).
    pub(crate) fn state(&self, output: OutputId) -> BlurState {
        self.outputs
            .get(&output)
            .map_or(BlurState::Enabled, |w| w.state)
    }

    /// The outputs it watches, in their order.
    pub(crate) fn watched(&self) -> impl Iterator<Item = OutputId> + '_ {
        self.outputs.keys().copied()
    }

    /// The cooling `output`'s next Fallback would have.
    pub(crate) fn cooling(&self, output: OutputId) -> Duration {
        self.outputs.get(&output).map_or(COOLING, |w| w.cooling)
    }
}
