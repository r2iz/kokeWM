// SPDX-License-Identifier: GPL-3.0-or-later
//! When an output's frame starts to render, and the target it is drawn for (ADR-006
//! decision 9 and its M5a addendum, 1 and 5–9; m5a-plan 4.7).
//!
//! The frame clock decides as ever: render now, for its target. The app then asks the
//! output's [`StartPlan`], with the clock's target and the [`RenderEstimate`]'s estimate,
//! whether the render can wait: a frame that takes at most the estimate is ready for the
//! target if it starts at the target less the estimate, and a later start lets more of the
//! clients' commits make the frame. Anything that makes the estimate doubtful starts it at
//! once ([`NowReason`]), as before.
//!
//! [`RenderEstimate`]: crate::RenderEstimate

use std::time::Duration;

use koke_time::MonoTime;

use crate::MAX_SIM_ADVANCE;
use crate::estimate::NoEstimate;
use crate::target::when_ready;

/// An estimate this close to the refresh, or closer, leaves no room to wait: the frame
/// starts at once.
pub const HEADROOM: Duration = Duration::from_micros(500);

/// When an output's frames can be seen.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Grid {
    /// At a fixed refresh: `shown + k × refresh`.
    Fixed {
        /// When the output's last frame was seen, if its phase is known.
        shown: Option<MonoTime>,
        /// The refresh of its mode (not zero).
        refresh: Duration,
    },
    /// Whenever a frame is ready, but at most once per `shortest`: VRR, applied (ADR-028
    /// decision 15).
    Variable {
        /// When the output's last frame was seen, if it was.
        shown: Option<MonoTime>,
        /// The shortest interval between frames (the range's highest rate, not zero).
        shortest: Duration,
    },
}

impl Grid {
    /// The latest time a frame targeted at `target` can be seen without having missed it:
    /// half a refresh after it on a fixed grid (any later is the next vblank's), the shortest
    /// interval after it under VRR (m5a-plan 3 の 20).
    pub fn miss_after(&self, target: MonoTime) -> MonoTime {
        let slack = match *self {
            Self::Fixed { refresh, .. } => refresh / 2,
            Self::Variable { shortest, .. } => shortest,
        };
        target.checked_add(slack).unwrap_or(target)
    }
}

/// What the app knows of the frame before it starts, beyond its estimate.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StartFacts {
    /// Whether predictive starts are on (`[scheduler] predictive`, and `kokectl debug
    /// scheduler predictive`).
    pub predictive: bool,
    /// The frame uses a heavy path that no frame of its estimate's window used
    /// ([`RenderEstimate::covers`](crate::RenderEstimate::covers)).
    pub new_path_kind: bool,
}

/// When the render starts.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// At this time: after the decision, before the target.
    At(MonoTime),
    /// At once, for this reason.
    Now(NowReason),
}

/// Why a render starts at once.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NowReason {
    /// Predictive starts are off.
    Disabled,
    /// VRR is applied: the frame is seen when it is ready, so waiting only delays it.
    Vrr,
    /// The last frames had no GPU time ([`NoEstimate::Untrusted`]).
    Untrusted,
    /// The estimate's window is cold ([`NoEstimate::Cold`]).
    Cold,
    /// The frame planned before missed its target: once, the next starts at once.
    AfterMiss,
    /// The frame uses a heavy path its estimate does not cover.
    NewPathKind,
    /// The estimate is within [`HEADROOM`] of the refresh, or beyond it.
    NoHeadroom,
    /// The start the estimate allows is not after now: the frame is late already.
    NotLater,
    /// Three refresh periods passed without a flip. Start the sparse update immediately.
    Sparse,
}

/// A plan's generation: what the output's frames are seen by (its mode, whether VRR is
/// applied, its session and its device) as it was when the plan was made.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Generation(u64);

/// What moves an output's generation: a plan made before it is cancelled.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GenerationChange {
    /// The mode changed.
    Mode,
    /// Whether VRR is applied changed.
    Vrr,
    /// The session paused, or the output powered off.
    Pause,
    /// The session resumed, or the output powered on.
    Resume,
    /// The GPU device was rebuilt.
    Rebuild,
    /// The outputs' configuration was applied.
    Configuration,
}

/// The plan of one frame's render.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    /// The frame's target presentation time, which it samples.
    pub target: MonoTime,
    /// When its render starts.
    pub start: Start,
    /// The estimate is longer than [`MAX_SIM_ADVANCE`]: the target is the last time of the
    /// grid within it, and the frame starts at once.
    pub overload: bool,
    /// The generation it was made in.
    pub generation: Generation,
}

/// Something that happened while a frame waits for its start.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PlanEvent {
    /// The timer of the planned start fired.
    Timer,
    /// Something makes the frame start at once.
    Early(Early),
}

/// What makes a waiting frame start at once.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Early {
    /// An effect started (fx's `needs_frame` began).
    EffectStarted,
    /// The frame will use a heavy path its estimate does not cover.
    NewPathKind,
    /// A capture of the output started.
    CaptureStarted,
}

/// What to do with a waiting frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Replan {
    /// Keep waiting: the timer fired before the start.
    Wait,
    /// Render now, as planned.
    Draw,
    /// Render now: the timer fired this long after the start.
    DrawLate(Duration),
    /// Render now, ahead of the plan.
    DrawEarly(Early),
    /// The plan is of an older generation: drop it and plan anew, from the next frame seen
    /// or from the facts as they are now.
    Cancel,
}

/// The starts of one output's renders: the targets it gave, which never decrease, its
/// generation, and whether the frame planned last missed.
#[derive(Clone, Debug, Default)]
pub struct StartPlan {
    generation: Generation,
    last_change: Option<GenerationChange>,
    last_target: Option<MonoTime>,
    /// When the frame planned last has missed its target, if it is not seen yet.
    awaiting: Option<MonoTime>,
    after_miss: bool,
    /// One bit per completed frame. Only a missed delayed start sets a bit.
    delayed_misses: u16,
    delayed: bool,
}

impl StartPlan {
    /// The plan of a frame the clock decided at `now` to render for `clock_target`, on an
    /// output whose frames are seen on `grid`, with the estimate of its class.
    ///
    /// On a fixed grid the target is the clock's, or, for an estimate of a refresh or more
    /// (no frame started after a flip can make the next vblank), the first time of the grid
    /// after `now + estimate`, at most [`MAX_SIM_ADVANCE`] after `now` (else
    /// [`Planned::overload`]). Under VRR it is `max(now + estimate, shown + shortest)`, at
    /// most [`MAX_SIM_ADVANCE`] after `now`. Never earlier than a target given before.
    pub fn decide(
        &mut self,
        clock_target: MonoTime,
        now: MonoTime,
        grid: Grid,
        estimate: Result<Duration, NoEstimate>,
        facts: StartFacts,
    ) -> Planned {
        let (target, overload) = match grid {
            Grid::Fixed { shown, refresh } => match estimate {
                Ok(estimate) if facts.predictive && estimate >= refresh => {
                    fixed_target(now, shown, refresh, estimate, clock_target)
                }
                _ => (clock_target, false),
            },
            Grid::Variable { shown, shortest } => {
                variable_target(now, shown, shortest, estimate.ok())
            }
        };
        let target = target.max(self.last_target.unwrap_or(target));
        self.last_target = Some(target);
        let start = match (grid, estimate) {
            _ if !facts.predictive => Start::Now(NowReason::Disabled),
            (Grid::Variable { .. }, _) => Start::Now(NowReason::Vrr),
            (_, Err(NoEstimate::Untrusted)) => Start::Now(NowReason::Untrusted),
            (_, Err(NoEstimate::Cold)) => Start::Now(NowReason::Cold),
            _ if self.after_miss => Start::Now(NowReason::AfterMiss),
            _ if facts.new_path_kind => Start::Now(NowReason::NewPathKind),
            (Grid::Fixed { shown, refresh }, Ok(estimate)) => {
                if estimate + HEADROOM >= refresh {
                    Start::Now(NowReason::NoHeadroom)
                } else {
                    match target.checked_duration_since(now) {
                        Some(ahead) if ahead > estimate && !estimate.is_zero() => {
                            // After a gap there is little evidence of a stream of commits
                            // to batch. Keep the presentation target, but skip the timer.
                            // A flip restores normal prediction for the next refresh.
                            if shown.is_some_and(|last| {
                                now.saturating_duration_since(last) >= refresh.saturating_mul(3)
                            }) {
                                Start::Now(NowReason::Sparse)
                            } else {
                                // Repeated misses suggest the estimate misses some
                                // presentation jitter. Bring the timer forward by at
                                // most one headroom interval, keeping half the
                                // batching window even on a high-refresh output.
                                let wait = ahead - estimate;
                                let advance = if self.delayed_misses.count_ones() >= 2 {
                                    HEADROOM.min(wait / 2)
                                } else {
                                    Duration::ZERO
                                };
                                Start::At(now.checked_add(wait - advance).unwrap_or(now))
                            }
                        }
                        _ => Start::Now(NowReason::NotLater),
                    }
                }
            }
        };
        self.after_miss = false;
        if !facts.predictive
            || matches!(grid, Grid::Variable { .. })
            || matches!(start, Start::Now(NowReason::Cold | NowReason::Sparse))
        {
            self.delayed_misses = 0;
        }
        self.delayed = matches!(start, Start::At(_));
        self.awaiting = Some(grid.miss_after(target));
        Planned {
            target,
            start,
            overload,
            generation: self.generation,
        }
    }

    /// The frame planned last was seen at `at`. If that is after its target allows
    /// ([`Grid::miss_after`]), the next frame starts at once.
    pub fn shown(&mut self, at: MonoTime) {
        if let Some(limit) = self.awaiting.take() {
            self.after_miss = at > limit;
            self.delayed_misses =
                (self.delayed_misses << 1) | u16::from(self.delayed && self.after_miss);
        }
    }

    /// The output's frames are seen by something new (`why`): the plans made before are
    /// cancelled.
    pub fn change(&mut self, why: GenerationChange) {
        self.generation.0 += 1;
        self.last_change = Some(why);
        self.awaiting = None;
        self.after_miss = false;
        self.delayed_misses = 0;
    }

    /// The output's generation now.
    pub fn generation(&self) -> Generation {
        self.generation
    }

    /// What moved the generation last, if anything did.
    pub fn last_change(&self) -> Option<GenerationChange> {
        self.last_change
    }

    /// What to do with the waiting frame `planned` when `event` happens at `now`.
    pub fn replan(&self, planned: &Planned, event: PlanEvent, now: MonoTime) -> Replan {
        if planned.generation != self.generation {
            return Replan::Cancel;
        }
        let Start::At(start) = planned.start else {
            return Replan::Draw;
        };
        match event {
            PlanEvent::Early(early) => Replan::DrawEarly(early),
            PlanEvent::Timer => match now.checked_duration_since(start) {
                None => Replan::Wait,
                Some(late) if late.is_zero() => Replan::Draw,
                Some(late) => Replan::DrawLate(late),
            },
        }
    }
}

/// The order in which outputs whose planned starts are all due render: the earliest target
/// first, outputs with the same target in the order given.
pub fn draw_order<K>(due: impl IntoIterator<Item = (K, Planned)>) -> Vec<K> {
    let mut due: Vec<(K, Planned)> = due.into_iter().collect();
    due.sort_by_key(|(_, planned)| planned.target);
    due.into_iter().map(|(key, _)| key).collect()
}

/// The target on a fixed grid of a frame that takes `estimate` (a refresh or more) from
/// `now`: the first time of the grid after `now + estimate`, or, beyond
/// [`MAX_SIM_ADVANCE`], the last within it (an overload). Never before `clock_target`. The
/// grid's phase is the last frame seen, or, before one is, the clock's target (the clock may
/// have decided before `now`).
fn fixed_target(
    now: MonoTime,
    shown: Option<MonoTime>,
    refresh: Duration,
    estimate: Duration,
    clock_target: MonoTime,
) -> (MonoTime, bool) {
    let origin = shown.filter(|&shown| shown <= now).unwrap_or(clock_target);
    let ready = now.checked_add(estimate).unwrap_or(now);
    if ready < origin {
        return (origin, false);
    }
    let limit = now.checked_add(MAX_SIM_ADVANCE).unwrap_or(now);
    let refresh_ns = refresh.as_nanos().max(1);
    let point = |k: u128| -> Option<MonoTime> {
        let offset = refresh_ns.checked_mul(k)?;
        let offset = Duration::from_nanos(u64::try_from(offset).ok()?);
        origin.checked_add(offset)
    };
    let since = ready.saturating_duration_since(origin).as_nanos();
    let after_ready = point(since / refresh_ns + 1);
    match after_ready {
        Some(target) if target <= limit => (target.max(clock_target), false),
        _ => {
            let within = limit.saturating_duration_since(origin).as_nanos() / refresh_ns;
            let target = point(within)
                .filter(|&t| t > now)
                .unwrap_or(limit)
                .max(clock_target);
            (target, true)
        }
    }
}

/// The target under VRR of a frame starting at `now` ([`when_ready`]), at most
/// [`MAX_SIM_ADVANCE`] after `now` (else an overload).
fn variable_target(
    now: MonoTime,
    shown: Option<MonoTime>,
    shortest: Duration,
    estimate: Option<Duration>,
) -> (MonoTime, bool) {
    let target = when_ready(now, shown, shortest, estimate).unwrap_or(now);
    let limit = now.checked_add(MAX_SIM_ADVANCE).unwrap_or(now);
    if target > limit {
        (limit, true)
    } else {
        (target, false)
    }
}
