// SPDX-License-Identifier: GPL-3.0-or-later
//! The CPU watch (m7-plan 4.11; J-5554): one pure model of the main thread's CPU time each
//! declaration of the policy takes a frame, which stops a declaration that keeps taking more
//! than its kind's share of the main loop. fx watches the declared effects and the declared
//! simulations (S3: `fx::meshes`) with it; the declared overview modes with their own
//! (O1: `app::overview::declared::watch`), which the app tells with fx's (`app::overview::modes`).
//!
//! | Rule | |
//! |---|---|
//! | measured | the main thread's CPU time (`CLOCK_THREAD_CPUTIME_ID`, as C-16 measures it): a declaration's evaluations of one frame, summed ([`FrameCost`]; an effect's `start` and `frame` over all its windows, a simulation's catch-up steps and event entries, a mode's `frame` and its values) |
//! | share | a kind's share of the loop's 868 µs ([`WatchKind::share`]: effects 50 µs, simulations 150 µs, overview 150 µs) |
//! | over | a frame whose sum is over the share, and whose evaluations took more than [`WatchKind::unit_line`] each on average, or one of them more than the share: many cheap windows do not stop a cheap declaration (J-6180), and a declaration stopped at some number of windows is stopped at every larger one (J-6255) |
//! | stop | a window of the declaration's frames of the last [`WINDOW`] with at least [`MIN_FRAMES`] frames over its share, and at least half of them over; or one evaluation alone over [`ONCE`] |
//! | action | the caller's: a running effect jumps to its end look and new starts take its fallback (a default package's effect with none: the built-in it stands for, AU-1), a simulation rests to its rectangle, an overview mode ends for budget reasons |
//! | WARN | once a stop ([`CpuWatch::frame`] gives each stop once); no cooling, no probe |
//! | back | the configuration's reload and `kokectl effects reset` ([`CpuWatch::reset`]), or a new revision of the same ID |
//! | kept | nothing on disk: no marker file, no copy; the next start measures again |
//!
//! The values are E2's (2026-11-09, J-6148): the shares are m7-plan 4.11's proposal, the
//! window, its minimum and its half `BudgetMonitor`'s. The unit's line is CP-M7-2's (J-6371):
//! an eighth of the share, about six times what a window of the default package's effects
//! takes (J-6160).

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use koke_time::MonoTime;

/// How far back a declaration's window reaches.
pub(crate) const WINDOW: Duration = Duration::from_secs(2);
/// A window of fewer frames over the share does not stop a declaration.
pub(crate) const MIN_FRAMES: usize = 24;
/// One evaluation that alone takes longer stops its declaration at once: the whole loop's
/// line (ADR-031 decision 18).
pub(crate) const ONCE: Duration = Duration::from_micros(868);
/// How many units' evaluations a kind's share holds at its unit's line.
const UNITS_IN_SHARE: u32 = 8;

/// What a watched declaration is.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum WatchKind {
    /// A declared effect (wave E).
    Effect,
    /// A declared simulation (wave S).
    Simulation,
    /// A declared overview mode (wave O).
    Overview,
}

impl WatchKind {
    /// The kind's share of the main loop a frame (m7-plan 4.11's proposal).
    pub(crate) fn share(self) -> Duration {
        match self {
            Self::Effect => Duration::from_micros(50),
            Self::Simulation | Self::Overview => Duration::from_micros(150),
        }
    }

    /// The line of one evaluation (an effect's window, a simulation's, an overview mode's
    /// item): a frame over the share counts over only when its evaluations took more than
    /// this on average (or one of them more than the share).
    pub(crate) fn unit_line(self) -> Duration {
        self.share() / UNITS_IN_SHARE
    }

    /// The kind's name, as `kokectl` and the log show it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Effect => "effect",
            Self::Simulation => "simulation",
            Self::Overview => "overview",
        }
    }
}

/// One declaration of the policy: its kind, its ID and its revision (kokeWM's own count of
/// the declarations of the ID).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Declaration {
    pub(crate) kind: WatchKind,
    pub(crate) id: u32,
    pub(crate) revision: u64,
}

/// What one declaration took of one frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameCost {
    pub(crate) declaration: Declaration,
    /// Its evaluations of the frame, summed.
    pub(crate) sum: Duration,
    /// The longest of them.
    pub(crate) longest: Duration,
    /// How many there were.
    pub(crate) evaluations: u32,
}

/// Why a declaration was stopped.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum StopReason {
    /// Its window ran over its share.
    Window,
    /// One evaluation alone took longer than [`ONCE`].
    Once,
}

/// A declaration the watch stopped, as `kokectl effects status` shows it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stop {
    pub(crate) declaration: Declaration,
    pub(crate) reason: StopReason,
    /// The median of its window's frames.
    pub(crate) median: Duration,
    /// The longest of its window's frames.
    pub(crate) longest: Duration,
}

/// A declaration's window as `kokectl effects status` shows it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowStatus {
    pub(crate) declaration: Declaration,
    pub(crate) frames: usize,
    pub(crate) over: usize,
}

/// The watch (the table of [`self`](crate::fx::cpu_watch)). Each revision of an ID has its
/// own window and stop: a revision's runs go on after a new one is declared (m7-plan 4.9).
#[derive(Debug, Default)]
pub(crate) struct CpuWatch {
    windows: BTreeMap<Declaration, Window>,
    stops: BTreeMap<Declaration, Stop>,
}

/// One declaration's frames of the last [`WINDOW`]: when, what each took, and whether it was
/// over the share.
#[derive(Debug, Default)]
struct Window {
    frames: VecDeque<(MonoTime, Duration, bool)>,
}

impl CpuWatch {
    /// The costs of a frame at `at`: the declarations it stops, each once (the caller acts
    /// and warns). A cost of a newer revision of a stopped declaration's ID drops the older
    /// stop: the new revision is watched afresh.
    pub(crate) fn frame(
        &mut self,
        at: MonoTime,
        costs: impl IntoIterator<Item = FrameCost>,
    ) -> Vec<Stop> {
        for window in self.windows.values_mut() {
            window.leave_before(at);
        }
        self.windows.retain(|_, window| !window.frames.is_empty());
        let mut stops = Vec::new();
        for cost in costs {
            let declaration = cost.declaration;
            self.stops
                .retain(|stopped, _| !declaration.supersedes(stopped));
            if self.stopped(declaration) {
                continue;
            }
            let window = self.windows.entry(declaration).or_default();
            window.frames.push_back((at, cost.sum, cost.is_over()));
            let over = window.over();
            let reason = if cost.longest > ONCE {
                Some(StopReason::Once)
            } else if over >= MIN_FRAMES && 2 * over >= window.frames.len() {
                Some(StopReason::Window)
            } else {
                None
            };
            if let Some(reason) = reason {
                let (median, longest) = window.summary();
                let stop = Stop {
                    declaration,
                    reason,
                    median,
                    longest,
                };
                self.windows.remove(&declaration);
                self.stops.insert(declaration, stop);
                stops.push(stop);
            }
        }
        stops
    }

    /// Whether `declaration` (its revision) is stopped.
    pub(crate) fn stopped(&self, declaration: Declaration) -> bool {
        self.stops.contains_key(&declaration)
    }

    /// The configuration was read again, or `kokectl effects reset`: every declaration comes
    /// back, and every window starts again.
    pub(crate) fn reset(&mut self) {
        self.windows.clear();
        self.stops.clear();
    }

    /// The declarations stopped now.
    pub(crate) fn stops(&self) -> Vec<Stop> {
        self.stops.values().copied().collect()
    }

    /// The windows that hold frames of the last [`WINDOW`] (as of the latest frame).
    pub(crate) fn windows(&self) -> Vec<WindowStatus> {
        self.windows
            .iter()
            .map(|(&declaration, window)| WindowStatus {
                declaration,
                frames: window.frames.len(),
                over: window.over(),
            })
            .collect()
    }
}

impl FrameCost {
    /// Whether the frame is over its declaration's share (the module's table: J-6180,
    /// J-6255).
    fn is_over(&self) -> bool {
        let kind = self.declaration.kind;
        let average = self.sum / self.evaluations.max(1);
        self.sum > kind.share() && (average > kind.unit_line() || self.longest > kind.share())
    }
}

impl Declaration {
    /// Whether it is a newer revision of `other`'s ID.
    fn supersedes(&self, other: &Declaration) -> bool {
        self.kind == other.kind && self.id == other.id && self.revision > other.revision
    }
}

impl Window {
    /// Its frames `WINDOW` or more before `at` leave it.
    fn leave_before(&mut self, at: MonoTime) {
        while self
            .frames
            .front()
            .is_some_and(|(t, ..)| at.saturating_duration_since(*t) >= WINDOW)
        {
            self.frames.pop_front();
        }
    }

    /// Its frames over the share.
    fn over(&self) -> usize {
        self.frames.iter().filter(|(.., over)| *over).count()
    }

    /// The median and the longest of its frames.
    fn summary(&self) -> (Duration, Duration) {
        let mut sums: Vec<Duration> = self.frames.iter().map(|(_, sum, _)| *sum).collect();
        sums.sort_unstable();
        let median = sums.get(sums.len() / 2).copied().unwrap_or_default();
        (median, sums.last().copied().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests;
