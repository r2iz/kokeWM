// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 tests of the start of the renders (m5a-plan 5 章 T2, 4.7): an output's vblank clock and
//! its `RenderStarts` run as a backend runs them, on a `ManualClock`, against a display whose
//! vblanks come at its refresh, a client that commits a while after each flip (its frame
//! callback), and frames that take a cost from their start to being ready.

use std::time::Duration;

use koke_render::{FrameTimes, PassTimes};
use koke_time::{Clock, ManualClock, MonoTime};
use koke_timing::{
    ClockActions, ClockEvent, CostClass, Early, FlipLimits, FrameClock, GenerationChange,
    NowReason, PresentOutcome, Start, VblankClock, draw_order,
};

use super::{RenderStarts, Replanned, Started, Watch, class_of};

const LIMITS: FlipLimits = FlipLimits {
    late: Duration::from_secs(1),
    lost: Duration::from_secs(12),
};
const HZ_144: Duration = Duration::from_nanos(6_944_444);
const HZ_60: Duration = Duration::from_nanos(16_666_667);

fn ms(v: f64) -> Duration {
    Duration::from_nanos((v * 1e6).round() as u64)
}

fn at(v: f64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(10) + ms(v))
}

/// The GPU times of a frame whose passes took `cost`.
fn measured(cost: Duration) -> FrameTimes {
    FrameTimes::Measured(PassTimes {
        scene: cost,
        ..PassTimes::default()
    })
}

/// A frame seen: when, the client commits it showed first, and how it started.
#[derive(Clone, Debug)]
struct Seen {
    at: MonoTime,
    commits: Vec<MonoTime>,
    started: Started,
}

/// A frame queued: when it is ready to flip, and the commits it shows.
#[derive(Clone, Debug)]
struct Flight {
    ready: MonoTime,
    commits: Vec<MonoTime>,
    started: Started,
}

/// One output paced as a backend paces it (`app::tty`, `app::headless`): the clock decides,
/// the output's starts plan, a frame is drawn when its start comes and is ready its cost
/// later, and it flips at the first vblank after that.
struct Sim {
    clock: ManualClock,
    vblank: VblankClock,
    starts: RenderStarts,
    refresh: Duration,
    first_vblank: MonoTime,
    /// From a frame's start to its submission and its passes on the GPU: the frame's time
    /// as its GPU's timestamps tell it.
    cost: Duration,
    /// How long its submission waits for the GPU on top of `cost` (other work on the queue):
    /// the frame is ready to flip, and seen complete, `cost + queue` after its start.
    queue: Duration,
    predictive: bool,
    /// The client commits this long after each flip (its frame callback); none if `None`.
    client_delay: Option<Duration>,
    /// A load commits at each flip as well (another surface of the output, at its callback).
    load: bool,
    /// The client's commits (the load's are not).
    client_commits: Vec<MonoTime>,
    /// The client's commits still to come.
    to_commit: Vec<MonoTime>,
    /// The commits applied and not drawn yet.
    commits: Vec<MonoTime>,
    render_target: Option<MonoTime>,
    flight: Option<Flight>,
    seen: Vec<Seen>,
    /// The targets each answer of the frame callbacks told as the next flip.
    next_flips: Vec<MonoTime>,
}

impl Sim {
    fn new(refresh: Duration, cost: Duration, client_delay: Option<Duration>) -> Self {
        let start = at(0.0);
        let mut sim = Self {
            clock: ManualClock::new(start),
            vblank: VblankClock::new(refresh, LIMITS),
            starts: RenderStarts::default(),
            refresh,
            first_vblank: start.checked_add(refresh).expect("a time"),
            cost,
            queue: Duration::ZERO,
            predictive: true,
            client_delay,
            load: false,
            client_commits: Vec::new(),
            to_commit: Vec::new(),
            commits: Vec::new(),
            render_target: None,
            flight: None,
            seen: Vec::new(),
            next_flips: Vec::new(),
        };
        if let Some(delay) = client_delay {
            let commit = start.checked_add(delay).expect("a time");
            sim.to_commit.push(commit);
            sim.client_commits.push(commit);
        }
        let decision = sim.vblank.handle(ClockEvent::Poll, start);
        sim.apply(decision);
        sim.draw_due();
        sim
    }

    fn now(&self) -> MonoTime {
        self.clock.now()
    }

    /// The first vblank after `t`.
    fn vblank_after(&self, t: MonoTime) -> MonoTime {
        let since = t.saturating_duration_since(self.first_vblank).as_nanos();
        let n = if t < self.first_vblank {
            0
        } else {
            since / self.refresh.as_nanos() + 1
        };
        self.first_vblank
            .checked_add(Duration::from_nanos(
                u64::try_from(self.refresh.as_nanos() * n).expect("a time"),
            ))
            .expect("a time")
    }

    /// Carries out the clock's decision, as `apply` does: the target of the render it asks
    /// for is planned, and the frame callbacks it answers are told it as the next flip.
    fn apply(&mut self, d: ClockActions) {
        let now = self.now();
        let next_flip = match d.render {
            Some(target) => self
                .starts
                .ask(target, now, self.vblank.grid(), self.predictive),
            None => {
                self.starts.withdrawn();
                self.vblank.next_target(now)
            }
        };
        if d.send_client_frames {
            self.next_flips.push(next_flip);
        }
        self.render_target = d.render;
    }

    /// Draws the frame whose start came, as the end of a loop iteration does.
    fn draw_due(&mut self) {
        let now = self.now();
        let Some(target) = self.render_target else {
            return;
        };
        self.starts
            .ask(target, now, self.vblank.grid(), self.predictive);
        let Some(started) = self.starts.start(now) else {
            return;
        };
        self.render_target = None;
        let ready = now.checked_add(self.cost + self.queue).expect("a time");
        self.flight = Some(Flight {
            ready,
            commits: std::mem::take(&mut self.commits),
            started,
        });
        self.starts.queued(CostClass::Composite, now, now, true);
        let decision = self
            .vblank
            .handle(ClockEvent::Presented(PresentOutcome::Queued), now);
        self.apply(decision);
    }

    /// The next event's time: a vblank that flips the frame in flight, a commit of the
    /// client, the planned start, or the clock's timer.
    fn next_event(&self) -> Option<MonoTime> {
        let flip = self.flight.as_ref().map(|f| self.vblank_after(f.ready));
        let commit = self.to_commit.iter().min().copied();
        let start = self.starts.waits_until(self.now());
        [flip, commit, start].into_iter().flatten().min()
    }

    /// Runs the loop until `end`.
    fn run_until(&mut self, end: MonoTime) {
        while let Some(t) = self.next_event().filter(|&t| t <= end) {
            self.clock.set(t.max(self.now()));
            self.step(t);
        }
        self.clock.set(end.max(self.now()));
    }

    /// Runs `n` flips more.
    fn run_flips(&mut self, n: usize) {
        let want = self.seen.len() + n;
        while self.seen.len() < want {
            let t = self.next_event().expect("something comes");
            self.clock.set(t.max(self.now()));
            self.step(t);
        }
    }

    fn step(&mut self, t: MonoTime) {
        let now = self.now();
        if let Some(flight) = &self.flight
            && self.vblank_after(flight.ready) == t
        {
            let flight = self.flight.take().expect("a frame in flight");
            self.starts
                .flipped(t, Some(measured(self.cost)), Some(flight.ready));
            self.seen.push(Seen {
                at: t,
                commits: flight.commits,
                started: flight.started,
            });
            let seen = self.vblank.handle(
                ClockEvent::Shown {
                    at: t,
                    refresh: None,
                },
                now,
            );
            self.apply(seen);
            let decision = self.vblank.handle(ClockEvent::FrameDone, now);
            self.apply(decision);
            if let Some(delay) = self.client_delay {
                let commit = t.checked_add(delay).expect("a time");
                self.to_commit.push(commit);
                self.client_commits.push(commit);
            }
            if self.load {
                self.to_commit.push(t);
            }
        }
        let due: Vec<MonoTime> = self.to_commit.iter().copied().filter(|&c| c <= t).collect();
        if !due.is_empty() {
            self.to_commit.retain(|&c| c > t);
            self.commits.extend(due);
            self.starts.damaged(false);
            let decision = self.vblank.handle(ClockEvent::Damage, now);
            self.apply(decision);
        }
        self.draw_due();
    }

    /// The frames seen after the first `skip`.
    fn after(&self, skip: usize) -> &[Seen] {
        &self.seen[skip..]
    }
}

/// How a frame's start was told.
fn reason(seen: &Seen) -> Start {
    seen.started.start.record.planned.start
}

/// m5a-plan T2's L2: at 144 Hz, with a warm estimate, a commit 1 ms after the frame
/// callback is seen at the next vblank: its frame starts as planned, the estimate before the
/// target, after the commit.
#[test]
fn at_144_hz_a_commit_a_millisecond_after_the_callback_is_seen_at_the_next_vblank() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    let warm = sim.seen.len();
    sim.run_flips(40);
    for seen in sim.after(warm) {
        assert!(matches!(reason(seen), Start::At(_)), "{seen:?}");
        for &commit in &seen.commits {
            assert!(
                seen.at.saturating_duration_since(commit) < HZ_144,
                "seen at the vblank after the commit: {seen:?}"
            );
        }
        assert_eq!(seen.started.target, seen.at);
    }
}

/// J-2201: frames whose GPU work waits in the queue (0.14 ms of passes, seen complete 1.5 ms
/// after the submission, as the headless A/B's frames on a GPU busy with other work) make
/// their vblanks once the estimate is warm: it counts the wait the CPU saw, not the passes
/// alone, so that each frame starts that much sooner and none misses.
#[test]
fn frames_whose_gpu_work_waits_in_the_queue_make_their_vblanks() {
    let mut sim = Sim::new(HZ_144, ms(0.14), Some(ms(1.0)));
    sim.queue = ms(1.36);
    sim.run_flips(60);
    let warm = sim.seen.len();
    sim.run_flips(40);
    for seen in sim.after(warm) {
        assert!(matches!(reason(seen), Start::At(_)), "{seen:?}");
        assert_eq!(seen.started.target, seen.at, "missed: {seen:?}");
    }
}

/// m5a-plan T2's L2: at 60 Hz a commit 8 ms after the callback makes the next vblank; and a
/// commit that comes while the frame waits for its start is in it: with the prediction off,
/// the frame started at the first commit and the second waits a refresh more.
#[test]
fn at_60_hz_a_commit_8_ms_after_the_callback_makes_the_next_vblank() {
    let mut sim = Sim::new(HZ_60, ms(2.0), Some(ms(8.0)));
    sim.run_flips(50);
    let warm = sim.seen.len();
    sim.run_flips(20);
    for seen in sim.after(warm) {
        assert!(matches!(reason(seen), Start::At(_)), "{seen:?}");
        for &commit in &seen.commits {
            assert!(
                seen.at.saturating_duration_since(commit) < HZ_60,
                "{seen:?}"
            );
        }
    }

    for predictive in [true, false] {
        let mut sim = Sim::new(HZ_60, ms(2.0), None);
        sim.predictive = predictive;
        sim.to_commit.push(at(0.5));
        sim.run_until(at(0.5));
        // 40 frames, each a commit a millisecond after a vblank, its frame flipped before
        // the next commit.
        for _ in 0..40 {
            let v = sim.vblank_after(sim.now());
            sim.to_commit.push(v.checked_add(ms(1.0)).expect("a time"));
            sim.run_until(v.checked_add(HZ_60 + ms(2.0)).expect("a time"));
        }
        let v = sim.vblank_after(sim.now());
        let (first, second) = (
            v.checked_add(ms(1.0)).expect("a time"),
            v.checked_add(ms(8.0)).expect("a time"),
        );
        sim.to_commit.extend([first, second]);
        sim.run_until(v.checked_add(HZ_60 * 3).expect("a time"));
        let shown = |commit: MonoTime| {
            sim.seen
                .iter()
                .find(|s| s.commits.contains(&commit))
                .map(|s| s.at)
                .expect("the commit was seen")
        };
        let next = v.checked_add(HZ_60).expect("a time");
        assert_eq!(shown(first), next, "predictive {predictive}");
        let second_at = if predictive {
            next
        } else {
            next.checked_add(HZ_60).expect("a time")
        };
        assert_eq!(shown(second), second_at, "predictive {predictive}");
    }
}

/// The headless A/B's shape (m5a-plan 6.3; J-2188, J-2193): at 60 Hz a client that commits
/// a millisecond after its frame callback (answered at the flip) is seen at the next vblank
/// with the prediction. Without it, alone on its output, the client keeps the phase it fell
/// into: here its first commit came while the first frame flipped, so each of its commits
/// waits for the flip that answers it and goes into the frame that flip starts, a refresh
/// late, for good (one whose first commit found no flip pending would stay at the next
/// vblank: the A/B could not tell which). Behind a load that commits at its own callback
/// (another surface of the output), the frame without the prediction always starts at the
/// load's commit and the client's waits a refresh more, while the planned frame waits for
/// its start and takes it: a refresh sooner, whatever came before.
#[test]
fn behind_a_load_the_prediction_shows_a_commit_after_the_callback_a_refresh_sooner() {
    let latencies = |load: bool, predictive: bool| -> Vec<Duration> {
        let mut sim = Sim::new(HZ_60, ms(2.0), Some(ms(1.0)));
        sim.predictive = predictive;
        sim.load = load;
        sim.run_flips(50);
        let warm = sim.seen.len();
        sim.run_flips(20);
        sim.after(warm)
            .iter()
            .flat_map(|seen| {
                seen.commits
                    .iter()
                    .filter(|c| sim.client_commits.contains(c))
                    .map(|&c| seen.at.saturating_duration_since(c))
            })
            .collect()
    };
    let next = HZ_60 - ms(1.0);
    let alone_on = latencies(false, true);
    let alone_off = latencies(false, false);
    assert!(
        alone_on.len() >= 19 && alone_off.len() >= 19,
        "{alone_on:?} {alone_off:?}"
    );
    assert!(
        alone_on.iter().all(|&l| l == next),
        "alone, on: {alone_on:?}"
    );
    assert!(
        alone_off.iter().all(|&l| l == next + HZ_60),
        "alone, off, in the late phase: {alone_off:?}"
    );
    let on = latencies(true, true);
    let off = latencies(true, false);
    assert!(on.len() >= 19 && off.len() >= 19, "{on:?} {off:?}");
    assert!(on.iter().all(|&l| l == next), "behind the load, on: {on:?}");
    assert!(
        off.iter().all(|&l| l == next + HZ_60),
        "behind the load, off: {off:?}"
    );
}

/// m5a-plan T2's L2: a cold window starts at once; so does every frame with the prediction
/// off (`disabled`), whose target is the clock's.
#[test]
fn a_cold_window_starts_at_once_and_off_is_disabled() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(20);
    for seen in &sim.seen {
        assert_eq!(reason(seen), Start::Now(NowReason::Cold), "{seen:?}");
    }
    sim.run_flips(40);
    sim.predictive = false;
    let n = sim.seen.len();
    sim.run_flips(10);
    // The frame queued when the switch came was planned before it.
    for seen in &sim.after(n)[1..] {
        assert_eq!(reason(seen), Start::Now(NowReason::Disabled), "{seen:?}");
    }
}

/// m5a-plan T2's L2: after a rebuild the window is cut: the frames start at once (`cold`)
/// until it is warm again, then as planned.
#[test]
fn after_a_rebuild_the_frames_start_at_once_and_then_as_planned_again() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    assert!(matches!(reason(sim.seen.last().unwrap()), Start::At(_)));
    sim.starts.change(GenerationChange::Rebuild);
    let n = sim.seen.len();
    sim.run_flips(70);
    let after = sim.after(n);
    // The frame in flight was planned before.
    for seen in &after[1..25] {
        assert_eq!(reason(seen), Start::Now(NowReason::Cold), "{seen:?}");
    }
    assert!(matches!(reason(after.last().unwrap()), Start::At(_)));
}

/// m5a-plan T2's L2 and 4.7: an effect that starts while a frame waits for its start, or a
/// capture of the output, draws it at once; the frame tells why.
#[test]
fn an_effect_or_a_capture_starting_while_a_frame_waits_draws_it_at_once() {
    for (watch, why) in [
        (
            Watch {
                animating: true,
                captured: false,
            },
            Early::EffectStarted,
        ),
        (
            Watch {
                animating: false,
                captured: true,
            },
            Early::CaptureStarted,
        ),
    ] {
        let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
        sim.run_flips(60);
        let v = sim.seen.last().unwrap().at;
        sim.run_until(v.checked_add(ms(1.5)).expect("a time"));
        let start = sim.starts.waits_until(sim.now()).expect("the frame waits");
        assert!(start > sim.now());
        sim.starts.watch(watch);
        let started = sim.starts.start(sim.now()).expect("drawn at once");
        assert_eq!(started.start.replan, Some(Replanned::Early(why)));
        assert!(sim.starts.waits_until(sim.now()).is_none());
        // What went on stays on: only a start is early.
        sim.starts.watch(watch);
        assert!(sim.starts.start(sim.now()).is_none());
    }
}

/// m5a-plan T2's L2 and 4.7: a timer that fires late draws the frame all the same and tells
/// it (`debug frames` counts them); one within the loop's slack is on time.
#[test]
fn a_late_timer_draws_and_is_counted() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    let v = sim.seen.last().unwrap().at;
    sim.run_until(v.checked_add(ms(1.5)).expect("a time"));
    let start = sim.starts.waits_until(sim.now()).expect("the frame waits");
    sim.clock.set(start.checked_add(ms(0.1)).expect("a time"));
    let started = sim.starts.start(sim.now()).expect("drawn");
    assert_eq!(started.start.replan, None, "within the slack");

    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    let v = sim.seen.last().unwrap().at;
    sim.run_until(v.checked_add(ms(1.5)).expect("a time"));
    let start = sim.starts.waits_until(sim.now()).expect("the frame waits");
    sim.clock.set(start.checked_add(ms(2.0)).expect("a time"));
    let started = sim.starts.start(sim.now()).expect("drawn");
    assert_eq!(started.start.replan, Some(Replanned::Late(ms(2.0))));
}

/// A start that came while the frame could not be drawn (a present the device's order
/// keeps, a recovery) is waited for no more: its timer, armed again at a time passed, would
/// wake the loop at once again and again. What holds the frame wakes the loop to draw it.
#[test]
fn a_start_that_came_undrawn_arms_no_timer() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    let v = sim.seen.last().unwrap().at;
    sim.run_until(v.checked_add(ms(1.5)).expect("a time"));
    let start = sim.starts.waits_until(sim.now()).expect("the frame waits");
    sim.clock.set(start.checked_add(ms(0.5)).expect("a time"));
    let now = sim.now();
    assert!(sim.starts.due(now).is_some(), "due, held by the backend");
    assert_eq!(
        sim.starts.waits_until(now),
        None,
        "no timer at a time passed"
    );
    assert!(sim.starts.start(now).is_some(), "drawn once let");
}

/// m5a-plan T2's L2: two outputs whose starts are due at the same time draw the earlier
/// target first.
#[test]
fn two_outputs_due_together_draw_the_earlier_target_first() {
    let mut a = Sim::new(HZ_60, ms(2.0), Some(ms(1.0)));
    let mut b = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    a.run_flips(50);
    b.run_until(a.now());
    let now = a.now().max(b.now()).checked_add(ms(1.0)).expect("a time");
    let fixed = |refresh| koke_timing::Grid::Fixed {
        shown: None,
        refresh,
    };
    let ta = a.starts.ask(
        now.checked_add(HZ_60).expect("a time"),
        now,
        fixed(HZ_60),
        true,
    );
    let tb = b.starts.ask(
        now.checked_add(HZ_144).expect("a time"),
        now,
        fixed(HZ_144),
        true,
    );
    assert!(tb < ta);
    assert!(a.starts.waits_until(a.now()).is_some() && b.starts.waits_until(b.now()).is_some());
    let due: Vec<_> = [("a", &a.starts), ("b", &b.starts)]
        .into_iter()
        .filter_map(|(name, s)| s.due(ta).map(|p| (name, p)))
        .collect();
    assert_eq!(due.len(), 2, "both due");
    assert_eq!(draw_order(due), ["b", "a"]);
}

/// m5a-plan T2's L2 and 4.7: a pause cancels the plan that waits (nothing starts, nothing
/// waits), and after the resume the clock's next ask plans anew in the new generation.
#[test]
fn a_pause_cancels_the_waiting_plan_and_the_resume_plans_anew() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    let v = sim.seen.last().unwrap().at;
    sim.run_until(v.checked_add(ms(1.5)).expect("a time"));
    let waiting = sim.starts.waits_until(sim.now()).expect("the frame waits");
    sim.starts.change(GenerationChange::Pause);
    assert_eq!(sim.starts.waits_until(sim.now()), None);
    assert!(sim.starts.start(waiting).is_none());
    sim.starts.change(GenerationChange::Resume);
    let now = sim.now();
    let target = now.checked_add(HZ_144).expect("a time");
    sim.starts.ask(target, now, sim.vblank.grid(), true);
    let due = sim.starts.due(target).expect("a plan");
    assert_eq!(due.generation, sim.starts.generation());
}

/// m5a-plan T2 and ADR-006's M5a addendum, 9: the frame callbacks are answered at the flip
/// and tell the plan's target as the next flip: with an estimate of a refresh or more it is
/// the grid's vblank after the estimate, later than the clock's (the commit timer's commits
/// go by it).
#[test]
fn the_callbacks_tell_the_plans_target_as_the_next_flip() {
    let mut sim = Sim::new(HZ_144, ms(10.0), None);
    // Two commits a frame: the second comes while the first's frame is in flight, so its
    // flip leaves damage and the clock asks for the next render at once.
    for _ in 0..60 {
        let v = sim.vblank_after(sim.now());
        sim.to_commit.extend([
            v.checked_add(ms(1.0)).expect("a time"),
            v.checked_add(ms(5.0)).expect("a time"),
        ]);
        sim.run_until(v.checked_add(HZ_144 * 3).expect("a time"));
    }
    // The frames the clock asked for at a flip (damage left by the second commit): the
    // callbacks that flip answered were told their targets.
    let flips: Vec<MonoTime> = sim.seen.iter().map(|s| s.at).collect();
    let warm: Vec<&Seen> = sim
        .seen
        .iter()
        .rev()
        .take(20)
        .filter(|s| s.started.start.record.estimate.is_some())
        .filter(|s| flips.contains(&s.started.start.record.decided))
        .collect();
    assert!(!warm.is_empty(), "the estimate is warm");
    for seen in warm {
        assert_eq!(
            seen.started.start.record.planned.start,
            Start::Now(NowReason::NoHeadroom)
        );
        let decided = seen.started.start.record.decided;
        assert!(
            seen.started.target.saturating_duration_since(decided) > HZ_144,
            "beyond the clock's next vblank: {seen:?}"
        );
        assert!(
            sim.next_flips.contains(&seen.started.target),
            "the callbacks were told {:?}: {:?}",
            seen.started.target,
            sim.next_flips
        );
    }
}

/// m5a-plan 4.7: a frame planned that missed its target makes the next frame start at once
/// (`after-miss`), once.
#[test]
fn a_miss_starts_the_next_frame_at_once_once() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    sim.cost = ms(6.0);
    let n = sim.seen.len();
    sim.run_flips(1);
    let missed = &sim.seen[n];
    assert!(missed.at > missed.started.target, "{missed:?}");
    sim.cost = ms(2.0);
    sim.run_flips(2);
    assert_eq!(reason(&sim.seen[n + 1]), Start::Now(NowReason::AfterMiss));
    assert_ne!(
        reason(&sim.seen[n + 2]),
        Start::Now(NowReason::AfterMiss),
        "once"
    );
}

/// m5a-plan 4.7: a frame whose flip tells a heavy path its estimate's window never saw makes
/// the next frame start at once (`new-path-kind`).
#[test]
fn a_heavy_path_new_to_the_window_starts_the_next_frame_at_once() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    let mut starts = sim.starts;
    let now = sim.clock.now();
    starts.queued(CostClass::Composite, now, now, true);
    starts.flipped(
        now,
        Some(FrameTimes::Measured(PassTimes {
            scene: ms(2.0),
            post: Some(ms(1.0)),
            ..PassTimes::default()
        })),
        None,
    );
    let target = now.checked_add(HZ_144).expect("a time");
    starts.ask(target, now, sim.vblank.grid(), true);
    let due = starts.due(target).expect("planned");
    assert_eq!(due.start, Start::Now(NowReason::NewPathKind));
}

/// m5b-plan E3 (6.4): the color paths are heavy paths too. A frame whose flip tells that it
/// decoded a surface, sampled a YCbCr one, adapted a window or tone-mapped a capture, and
/// whose estimate's window saw no frame do so, makes the next frame start at once; once the
/// window holds such a frame, another like it is covered.
#[test]
fn a_color_path_new_to_the_window_starts_the_next_frame_at_once() {
    use koke_render::ops::ColorPaths;

    let colored = |decode, yuv, adapt| PassTimes {
        scene: ms(2.0),
        color: ColorPaths { decode, yuv, adapt },
        ..PassTimes::default()
    };
    let tone_mapped = PassTimes {
        scene: ms(2.0),
        tone_map: Some(ms(0.2)),
        ..PassTimes::default()
    };
    for (name, times) in [
        ("decode", colored(true, false, false)),
        ("yuv", colored(false, true, false)),
        ("adapt", colored(false, false, true)),
        ("tone map", tone_mapped),
    ] {
        let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
        sim.run_flips(60);
        let mut starts = sim.starts;
        let mut now = sim.clock.now();
        for new in [true, false] {
            starts.queued(CostClass::Composite, now, now, true);
            starts.flipped(now, Some(FrameTimes::Measured(times)), None);
            let target = now.checked_add(HZ_144).expect("a time");
            starts.ask(target, now, sim.vblank.grid(), true);
            let due = starts.due(target).expect("planned");
            assert_eq!(
                due.start == Start::Now(NowReason::NewPathKind),
                new,
                "{name}, new to the window: {new}: {due:?}"
            );
            starts.withdrawn();
            now = target;
        }
    }
}

/// m5a-plan 4.7: a change of the VRR applied cuts the window: the frames after it start at
/// once (`cold`).
#[test]
fn a_change_of_the_vrr_applied_cuts_the_window() {
    let mut sim = Sim::new(HZ_144, ms(2.0), Some(ms(1.0)));
    sim.run_flips(60);
    sim.starts.change(GenerationChange::Vrr);
    let now = sim.now();
    let target = now.checked_add(HZ_144).expect("a time");
    sim.starts.ask(target, now, sim.vblank.grid(), true);
    assert_eq!(
        sim.starts.due(target).expect("planned").start,
        Start::Now(NowReason::Cold)
    );
}

/// The class of a frame's cost: a client's buffer on the primary plane is a scanout, a frame
/// without GPU work otherwise changed the cursor alone, else it composited; the class a
/// frame is planned for is the cursor's alone after damage of the cursor alone, else the
/// class of the frame queued before (a scanout stays one).
#[test]
fn the_class_of_a_frame() {
    assert_eq!(class_of(true, true), CostClass::Scanout);
    assert_eq!(class_of(true, false), CostClass::Scanout);
    assert_eq!(class_of(false, false), CostClass::CursorOnly);
    assert_eq!(class_of(false, true), CostClass::Composite);

    let mut starts = RenderStarts::default();
    let now = at(0.0);
    let grid = koke_timing::Grid::Fixed {
        shown: None,
        refresh: HZ_144,
    };
    let plan = |starts: &mut RenderStarts, target: f64| {
        starts.ask(at(target), now, grid, true);
        let started = starts.start(at(target)).expect("drawn");
        let class = started.start.record.class;
        starts.queued(class, now, now, true);
        class
    };
    starts.damaged(true);
    assert_eq!(plan(&mut starts, 7.0), CostClass::CursorOnly);
    starts.damaged(true);
    starts.damaged(false);
    assert_eq!(plan(&mut starts, 14.0), CostClass::Composite);
    starts.queued(CostClass::Scanout, now, now, false);
    starts.damaged(false);
    assert_eq!(plan(&mut starts, 21.0), CostClass::Scanout);
}

/// cp-m5a-4-review G1-3: a client's commit that comes while a frame planned for the cursor
/// alone waits for its start makes it a composite: the frame is planned again for the same
/// target, from the composite's estimate, and starts sooner (or at once).
#[test]
fn content_damage_while_a_cursor_frame_waits_plans_it_again_as_a_composite() {
    let later = |t: MonoTime, d: Duration| t.checked_add(d).expect("a time");
    let mut starts = RenderStarts::default();
    let grid = koke_timing::Grid::Fixed {
        shown: None,
        refresh: HZ_60,
    };
    // Both windows warm: the cursor's frames cost 0.2 ms, the composites 6 ms.
    for n in 0..40 {
        let t = at(f64::from(n) * 16.0);
        starts.queued(CostClass::CursorOnly, t, later(t, ms(0.2)), false);
        starts.flipped(later(t, ms(1.0)), None, None);
        starts.queued(CostClass::Composite, t, later(t, ms(1.0)), true);
        starts.flipped(later(t, ms(8.0)), Some(measured(ms(5.0))), None);
    }
    let now = at(40.0 * 16.0);
    let target = later(now, HZ_60);

    starts.damaged(true);
    starts.ask(target, now, grid, true);
    let cursor = starts.pending.expect("a plan").record;
    assert_eq!(cursor.class, CostClass::CursorOnly);
    let Some(cursor_start) = starts.waits_until(now) else {
        panic!("the cursor's frame waits: {cursor:?}");
    };

    // The client answers the hover before the cursor's frame starts.
    let commit = later(now, ms(2.0));
    assert!(commit < cursor_start);
    starts.damaged(false);
    starts.ask(target, commit, grid, true);
    let composite = starts.pending.expect("a plan").record;
    assert_eq!(composite.class, CostClass::Composite, "planned again");
    assert_eq!(
        composite.planned.target, cursor.planned.target,
        "for the same target"
    );
    assert!(
        composite.estimate > cursor.estimate,
        "from the composite's estimate: {composite:?}"
    );
    match composite.planned.start {
        Start::At(t) => assert!(t < cursor_start, "sooner: {composite:?}"),
        Start::Now(_) => {}
    }

    // Damage of the cursor alone after it leaves it a composite.
    starts.damaged(true);
    starts.ask(target, later(commit, ms(0.1)), grid, true);
    assert_eq!(starts.pending.expect("a plan").record, composite);
}

/// cp-m5a-4-review G1-3 (review): a frame planned for the cursor alone that an effect
/// starting already made start at once is drawn at once when content damage comes before
/// it is drawn (a present the device's order held): planning it again would lose the early
/// start.
#[test]
fn content_damage_after_an_early_start_keeps_the_frame_drawn_at_once() {
    let later = |t: MonoTime, d: Duration| t.checked_add(d).expect("a time");
    let mut starts = RenderStarts::default();
    let grid = koke_timing::Grid::Fixed {
        shown: None,
        refresh: HZ_60,
    };
    for n in 0..40 {
        let t = at(f64::from(n) * 16.0);
        starts.queued(CostClass::CursorOnly, t, later(t, ms(0.2)), false);
        starts.flipped(later(t, ms(1.0)), None, None);
        starts.queued(CostClass::Composite, t, later(t, ms(1.0)), true);
        starts.flipped(later(t, ms(8.0)), Some(measured(ms(5.0))), None);
    }
    let now = at(40.0 * 16.0);
    let target = later(now, HZ_60);

    starts.damaged(true);
    starts.ask(target, now, grid, true);
    assert!(
        starts.waits_until(now).is_some(),
        "the cursor's frame waits"
    );
    starts.watch(Watch {
        animating: true,
        captured: false,
    });

    let commit = later(now, ms(2.0));
    starts.damaged(false);
    starts.ask(target, commit, grid, true);
    assert!(starts.due(commit).is_some(), "still at once");
    let started = starts.start(commit).expect("drawn at once");
    assert_eq!(
        started.start.replan,
        Some(Replanned::Early(Early::EffectStarted))
    );
}
