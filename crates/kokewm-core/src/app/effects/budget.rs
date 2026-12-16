// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU time budget of the kinds of offscreen pass, and the monitor that sends the
//! effects that overrun it back to their defaults (ADR-027 decision 12, J-651; m4-plan 3 の
//! 17, 18 and G7).
//!
//! - The kinds ([`PassKind`]) are timed apart in each submission (`koke_render::PassTimes`).
//!   Snapshot, Layer and MipGen are the renderer's (device-wide): the submission that
//!   records them is whichever comes next, so they are watched per submission, whatever
//!   output's frame it was. Post is a pass of an output's frame and is watched per output.
//! - Each scope ([`Scope`]) has a window of its latest valid measurements: the submissions
//!   of the last [`WINDOW`] that recorded the kind and whose times were measured (a time
//!   still pending or unknown is no measurement, not a zero). A device rebuild cuts every
//!   window (the new device's times are another story), and so does a gap of more than
//!   [`GAP`] without any submission; a Post window is also cut by its output's change of
//!   mode or size, by a gap of more than [`GAP`] in its output's frames, and by its
//!   output's going. A cut at a gap holds for what began before it: a submission of
//!   another output from before the gap that settles after the cut stays out of the new
//!   window (CP-M4-2 K3-04). The cut sees the submissions settled by then, so an output
//!   whose submissions settle late may seem to have left a gap that it did not: the window
//!   starts again early, which only delays a trip.
//! - A window of at least [`MIN_SUBMISSIONS`] in which at least half took more than twice
//!   their kind's budget trips: every effect that the overrunning submissions used that
//!   kind for goes back to its default for the session ([`BudgetMonitor::reverted`]), and
//!   the window starts again. Short transitions add up: nothing in a window says it was
//!   one effect's run, so a 250 ms transition repeated with short pauses trips too.
//! - The configuration's reload and `kokectl effects reset` bring the effects back
//!   ([`BudgetMonitor::restore`]).
//!
//! - Blur (M6) is watched apart, per output, by [`blur::BlurGuard`]: an overrun drops the
//!   output's blur to its tint for a cooling and probes it again (m6-plan 4.3a), instead of
//!   sending an effect back for the session.
//! - The draws of users' shaders (M7, [`PassKind::User`]) are watched apart, per output, by
//!   [`user::UserWatch`]: a monitor of that kind alone, by the same rule, whose trips send the
//!   shaders back to their fallbacks for the session.
//!
//! Pure: the caller hands each settled submission ([`Submission`]) with the effects each of
//! its kinds drew for ([`PassEffects`]), and the events that cut the windows.

pub(crate) mod blur;
#[cfg(test)]
mod tests;
pub(crate) mod user;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use koke_render::{FrameTimes, PassTimes};
use koke_time::MonoTime;

use crate::input::OutputId;

/// How far back a window reaches.
pub(crate) const WINDOW: Duration = Duration::from_secs(2);
/// A longer time without a submission (a Post window: without its output's frame) cuts the
/// window.
pub(crate) const GAP: Duration = Duration::from_millis(250);
/// A window of fewer submissions does not trip.
pub(crate) const MIN_SUBMISSIONS: usize = 24;
/// A submission overruns when its kind took more than this many times the kind's budget.
const OVERRUN_FACTOR: u32 = 2;

/// The kinds of offscreen pass that are timed and budgeted apart (ADR-027 decision 12).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum PassKind {
    /// The snapshots the submission takes before its uploads (ghosts, grid's old content).
    Snapshot,
    /// The layers (windows drawn offscreen, cube faces, overview thumbnails).
    Layer,
    /// The mip generation of what an overview shows minified.
    MipGen,
    /// The post-processing of an output's frame (fisheye, zoom).
    Post,
    /// The blur passes of an output's glasses (M6; watched by [`blur::BlurGuard`]).
    Blur,
    /// The draws of users' shaders in an output's frame (M7; watched by [`user::UserWatch`]).
    User,
}

impl PassKind {
    /// Every kind whose overruns send built-in effects back (a default [`BudgetMonitor`]);
    /// Blur's are [`blur::BlurGuard`]'s, User's [`user::UserWatch`]'s.
    pub(crate) const ALL: [Self; 4] = [Self::Snapshot, Self::Layer, Self::MipGen, Self::Post];

    /// The kind's name, as `kokectl` shows it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Snapshot => "snapshot",
            Self::Layer => "layer",
            Self::MipGen => "mip-gen",
            Self::Post => "post",
            Self::Blur => "blur",
            Self::User => "user",
        }
    }

    /// The kind's budget per submission (ADR-027 decision 12's table: DP-2 at 3840x2160,
    /// 144 Hz and scale 1.5 on the A770; inferred, to be measured by the acceptance run). The
    /// blur's is m6-plan 4.11's (one frame of an output; 2.3's stop point). The user draws' is
    /// choice (c) of G's round 2 (G0's line, J-7200: its overrun, 4 ms, is the common budget's
    /// weight of 6×10⁹ on the A770).
    pub(crate) fn budget(self) -> Duration {
        match self {
            Self::Snapshot => Duration::from_micros(600),
            Self::Layer | Self::User => Duration::from_millis(2),
            Self::MipGen | Self::Post | Self::Blur => Duration::from_millis(1),
        }
    }

    /// Whether the kind is watched per output (else per submission, device-wide).
    pub(crate) fn per_output(self) -> bool {
        matches!(self, Self::Post | Self::Blur | Self::User)
    }

    /// The kind's time in `times`, if the submission recorded the kind.
    pub(crate) fn time(self, times: &PassTimes) -> Option<Duration> {
        match self {
            Self::Snapshot => times.snapshot,
            Self::Layer => times.layer,
            Self::MipGen => times.mip_gen,
            Self::Post => times.post,
            Self::Blur => times.blur,
            Self::User => times.user,
        }
    }
}

/// What a window watches: a device-wide kind, or Post on one output.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Scope {
    /// Every submission of the device that recorded the kind.
    Device(PassKind),
    /// The frames of the output that recorded the kind.
    Output(PassKind, OutputId),
}

impl Scope {
    /// The kind it watches.
    pub(crate) fn kind(self) -> PassKind {
        match self {
            Self::Device(kind) | Self::Output(kind, _) => kind,
        }
    }
}

/// The effects each kind of pass of one submission drew for (the pending draws' and the
/// frame's own; empty for work that is no effect's, such as a window capture's layer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PassEffects<K>(BTreeMap<PassKind, BTreeSet<K>>);

impl<K> Default for PassEffects<K> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<K: Copy + Ord> PassEffects<K> {
    /// These effects, and `effect` for `kind`.
    pub(crate) fn with(mut self, kind: PassKind, effect: K) -> Self {
        self.0.entry(kind).or_default().insert(effect);
        self
    }

    /// The effects `kind` drew for.
    fn of(&self, kind: PassKind) -> impl Iterator<Item = K> + '_ {
        self.0.get(&kind).into_iter().flatten().copied()
    }
}

/// One submission that settled, as the monitor sees it.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Submission<'a, K> {
    /// The output whose frame it was.
    pub(crate) output: OutputId,
    /// When it began rendering.
    pub(crate) at: MonoTime,
    /// Its passes' times.
    pub(crate) times: FrameTimes,
    /// The effects each kind drew for.
    pub(crate) effects: &'a PassEffects<K>,
}

/// A window tripped: what the caller warns of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Trip<K> {
    pub(crate) scope: Scope,
    /// The submissions in the window, and those that overran.
    pub(crate) submissions: usize,
    pub(crate) over: usize,
    /// The effects that went back to their defaults now (none: the overruns were no
    /// effect's, or their effects had gone back before).
    pub(crate) reverted: Vec<K>,
}

/// What a window holds now, for `kokectl effects status`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowReport {
    pub(crate) scope: Scope,
    pub(crate) submissions: usize,
    pub(crate) over: usize,
}

/// One valid measurement.
#[derive(Clone, Debug)]
struct Sample<K> {
    at: MonoTime,
    over: bool,
    /// The effects the kind drew for, kept for the overrunning ones only.
    effects: BTreeSet<K>,
}

/// The monitor: see the module documentation.
#[derive(Debug)]
pub(crate) struct BudgetMonitor<K> {
    /// The kinds it watches.
    kinds: &'static [PassKind],
    windows: BTreeMap<Scope, VecDeque<Sample<K>>>,
    /// When the latest submission (of any output) began rendering.
    last_submission: Option<MonoTime>,
    /// When each output's latest frame began rendering.
    last_frame: BTreeMap<OutputId, MonoTime>,
    /// Where the latest gap cut the device-wide windows, and each output's Post window: a
    /// submission that began before it is no longer counted.
    device_cut: Option<MonoTime>,
    output_cut: BTreeMap<OutputId, MonoTime>,
    /// The effects sent back to their defaults, by the kind that tripped.
    reverted: BTreeMap<K, PassKind>,
    /// The kinds whose trip with no effect to send back was told already.
    told: BTreeSet<PassKind>,
}

impl<K> Default for BudgetMonitor<K> {
    /// The monitor of the kinds that send built-in effects back ([`PassKind::ALL`]).
    fn default() -> Self {
        Self::watching(&PassKind::ALL)
    }
}

impl<K> BudgetMonitor<K> {
    /// The monitor of `kinds`.
    pub(crate) fn watching(kinds: &'static [PassKind]) -> Self {
        Self {
            kinds,
            windows: BTreeMap::new(),
            last_submission: None,
            last_frame: BTreeMap::new(),
            device_cut: None,
            output_cut: BTreeMap::new(),
            reverted: BTreeMap::new(),
            told: BTreeSet::new(),
        }
    }
}

impl<K: Copy + Ord> BudgetMonitor<K> {
    /// Takes `s` into the windows of the kinds it recorded, and returns the windows that
    /// tripped with something new to tell.
    pub(crate) fn submitted(&mut self, s: Submission<'_, K>) -> Vec<Trip<K>> {
        let after = |last: Option<MonoTime>| {
            last.is_some_and(|last| s.at.saturating_duration_since(last) > GAP)
        };
        if after(self.last_submission) {
            self.windows
                .retain(|scope, _| matches!(scope, Scope::Output(..)));
            self.device_cut = Some(s.at);
        }
        if after(self.last_frame.get(&s.output).copied()) {
            self.windows
                .retain(|scope, _| !matches!(scope, Scope::Output(_, o) if *o == s.output));
            self.output_cut.insert(s.output, s.at);
        }
        self.last_submission = self.last_submission.max(Some(s.at));
        let last_frame = self.last_frame.entry(s.output).or_insert(s.at);
        *last_frame = (*last_frame).max(s.at);
        let FrameTimes::Measured(times) = s.times else {
            return Vec::new();
        };
        let mut trips = Vec::new();
        for &kind in self.kinds {
            let Some(time) = kind.time(&times) else {
                continue;
            };
            let (scope, cut) = if kind.per_output() {
                (
                    Scope::Output(kind, s.output),
                    self.output_cut.get(&s.output).copied(),
                )
            } else {
                (Scope::Device(kind), self.device_cut)
            };
            if cut.is_some_and(|cut| s.at < cut) {
                continue;
            }
            let over = time > kind.budget() * OVERRUN_FACTOR;
            let window = self.windows.entry(scope).or_default();
            window.push_back(Sample {
                at: s.at,
                over,
                effects: if over {
                    s.effects.of(kind).collect()
                } else {
                    BTreeSet::new()
                },
            });
            let newest = window.iter().map(|sample| sample.at).max().unwrap_or(s.at);
            window.retain(|sample| newest.saturating_duration_since(sample.at) < WINDOW);
            trips.extend(self.check(scope));
        }
        trips
    }

    /// Trips `scope`'s window if it holds enough submissions and at least half overran:
    /// their effects go back, and the window starts again. Returns the trip if it has
    /// something new to tell.
    fn check(&mut self, scope: Scope) -> Option<Trip<K>> {
        let window = self.windows.get(&scope)?;
        let submissions = window.len();
        let over = window.iter().filter(|sample| sample.over).count();
        if submissions < MIN_SUBMISSIONS || over * 2 < submissions {
            return None;
        }
        let effects: BTreeSet<K> = window
            .iter()
            .flat_map(|sample| sample.effects.iter().copied())
            .collect();
        self.windows.remove(&scope);
        let kind = scope.kind();
        let reverted: Vec<K> = effects
            .into_iter()
            .filter(|&effect| {
                let new = !self.reverted.contains_key(&effect);
                if new {
                    self.reverted.insert(effect, kind);
                }
                new
            })
            .collect();
        let tell = !reverted.is_empty() || self.told.insert(kind);
        tell.then_some(Trip {
            scope,
            submissions,
            over,
            reverted,
        })
    }

    /// The device was rebuilt: every window starts again.
    pub(crate) fn generation_changed(&mut self) {
        self.windows.clear();
    }

    /// `output`'s mode or size changed: its Post window starts again.
    pub(crate) fn output_changed(&mut self, output: OutputId) {
        self.windows
            .retain(|scope, _| !matches!(scope, Scope::Output(_, o) if *o == output));
    }

    /// `output` went: its Post window goes.
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.output_changed(output);
        self.last_frame.remove(&output);
        self.output_cut.remove(&output);
    }

    /// The kind whose trip sent `effect` back to its default, if one did.
    pub(crate) fn reverted(&self, effect: K) -> Option<PassKind> {
        self.reverted.get(&effect).copied()
    }

    /// The effects sent back to their defaults, with the kinds that tripped.
    pub(crate) fn reverted_effects(&self) -> impl Iterator<Item = (K, PassKind)> + '_ {
        self.reverted.iter().map(|(&effect, &kind)| (effect, kind))
    }

    /// Brings `effect` back (every effect for `None`, which also lets the trips without
    /// effects be told again).
    pub(crate) fn restore(&mut self, effect: Option<K>) {
        match effect {
            Some(effect) => {
                self.reverted.remove(&effect);
            }
            None => {
                self.reverted.clear();
                self.told.clear();
            }
        }
    }

    /// What each window holds at `now`: its submissions of the last [`WINDOW`] (a kind
    /// no submission recorded since shows none; CP-M4-2 K3-05).
    pub(crate) fn windows(&self, now: MonoTime) -> Vec<WindowReport> {
        self.windows
            .iter()
            .filter_map(|(&scope, window)| {
                let recent: Vec<&Sample<K>> = window
                    .iter()
                    .filter(|sample| now.saturating_duration_since(sample.at) < WINDOW)
                    .collect();
                (!recent.is_empty()).then(|| WindowReport {
                    scope,
                    submissions: recent.len(),
                    over: recent.iter().filter(|sample| sample.over).count(),
                })
            })
            .collect()
    }
}
