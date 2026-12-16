// SPDX-License-Identifier: GPL-3.0-or-later
//! The budget monitor's window (m4-plan G7's L0): what counts, what cuts it, when it trips
//! and what it sends back.

use std::time::Duration;

use koke_render::{FrameTimes, PassTimes};
use koke_time::MonoTime;

use super::{
    BudgetMonitor, GAP, MIN_SUBMISSIONS, PassEffects, PassKind, Scope, Submission, Trip,
    WindowReport,
};
use crate::input::OutputId;

/// Effects as the monitor knows them: anything ordered.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fx {
    Zap,
    Expo,
    Cube,
}

const ONE: OutputId = OutputId(1);
const TWO: OutputId = OutputId(2);
/// A 60 Hz output's frame interval, rounded.
const FRAME: Duration = Duration::from_millis(16);

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// Times with `kind` recorded at `us` microseconds.
fn timed(kind: PassKind, us: u64) -> FrameTimes {
    let t = Some(Duration::from_micros(us));
    let mut times = PassTimes::default();
    match kind {
        PassKind::Snapshot => times.snapshot = t,
        PassKind::Layer => times.layer = t,
        PassKind::MipGen => times.mip_gen = t,
        PassKind::Post => times.post = t,
        PassKind::Blur => times.blur = t,
        PassKind::User => times.user = t,
    }
    FrameTimes::Measured(times)
}

/// Twice the layer budget and a little: an overrun.
const LAYER_OVER: u64 = 4_100;
/// Well within the layer budget.
const LAYER_UNDER: u64 = 900;

/// Feeds submissions to a monitor, one frame interval apart unless told otherwise.
struct Feed {
    monitor: BudgetMonitor<Fx>,
    now: MonoTime,
    trips: Vec<Trip<Fx>>,
}

impl Feed {
    fn new() -> Self {
        Self {
            monitor: BudgetMonitor::default(),
            now: MonoTime::from_since_origin(Duration::from_secs(10)),
            trips: Vec::new(),
        }
    }

    /// One submission of `output` at the next frame, with `times` and `effects`; returns
    /// whether it tripped a window.
    fn submit(&mut self, output: OutputId, times: FrameTimes, effects: &PassEffects<Fx>) -> bool {
        self.now = self.now.checked_add(FRAME).unwrap();
        let trips = self.monitor.submitted(Submission {
            output,
            at: self.now,
            times,
            effects,
        });
        let tripped = !trips.is_empty();
        self.trips.extend(trips);
        tripped
    }

    /// `n` submissions of `output` with `times` and `effects`; returns how many tripped.
    fn many(
        &mut self,
        n: usize,
        output: OutputId,
        times: FrameTimes,
        effects: &PassEffects<Fx>,
    ) -> usize {
        (0..n)
            .filter(|_| self.submit(output, times, effects))
            .count()
    }

    fn pause(&mut self, d: Duration) {
        self.now = self.now.checked_add(d).unwrap();
    }
}

fn layer_by(effect: Fx) -> PassEffects<Fx> {
    PassEffects::default().with(PassKind::Layer, effect)
}

/// The budgets are ADR-027 decision 12's table, and only Post is watched per output.
#[test]
fn the_budgets_are_the_adrs() {
    let table: Vec<(PassKind, Duration, bool)> = PassKind::ALL
        .into_iter()
        .map(|kind| (kind, kind.budget(), kind.per_output()))
        .collect();
    assert_eq!(
        table,
        [
            (PassKind::Snapshot, Duration::from_micros(600), false),
            (PassKind::Layer, ms(2), false),
            (PassKind::MipGen, ms(1), false),
            (PassKind::Post, ms(1), true),
        ]
    );
}

/// 23 overrunning submissions are too few; the 24th trips, and the effect goes back to
/// its default with the kind that tripped.
#[test]
fn twenty_three_overruns_revert_nothing_the_twenty_fourth_does() {
    let mut feed = Feed::new();
    let zap = layer_by(Fx::Zap);
    let over = timed(PassKind::Layer, LAYER_OVER);
    assert_eq!(feed.many(MIN_SUBMISSIONS - 1, ONE, over, &zap), 0);
    assert_eq!(feed.monitor.reverted(Fx::Zap), None);
    assert!(feed.submit(ONE, over, &zap));
    assert_eq!(
        feed.trips,
        [Trip {
            scope: Scope::Device(PassKind::Layer),
            submissions: 24,
            over: 24,
            reverted: vec![Fx::Zap],
        }]
    );
    assert_eq!(feed.monitor.reverted(Fx::Zap), Some(PassKind::Layer));
    assert_eq!(
        feed.monitor.reverted_effects().collect::<Vec<_>>(),
        [(Fx::Zap, PassKind::Layer)]
    );
}

/// Half the window over its budget is enough, less than half is not; exactly twice the
/// budget is no overrun.
#[test]
fn half_the_window_overrunning_trips() {
    let zap = layer_by(Fx::Zap);
    let over = timed(PassKind::Layer, LAYER_OVER);
    let under = timed(PassKind::Layer, LAYER_UNDER);
    let twice = timed(PassKind::Layer, 4_000);

    let mut half = Feed::new();
    half.many(12, ONE, under, &zap);
    assert_eq!(half.many(12, ONE, over, &zap), 1);

    let mut less = Feed::new();
    less.many(13, ONE, under, &zap);
    assert_eq!(less.many(11, ONE, over, &zap), 0);

    let mut exact = Feed::new();
    assert_eq!(exact.many(30, ONE, twice, &zap), 0);
    assert_eq!(exact.monitor.reverted(Fx::Zap), None);
}

/// A time still pending or unknown is no measurement (not a zero), and a submission that
/// recorded no pass of the kind is not counted for it.
#[test]
fn pending_unknown_and_unrecorded_submissions_are_not_counted() {
    let mut feed = Feed::new();
    let zap = layer_by(Fx::Zap);
    let over = timed(PassKind::Layer, LAYER_OVER);
    let none = PassEffects::default();
    for _ in 0..23 {
        feed.submit(ONE, over, &zap);
        feed.submit(ONE, FrameTimes::Unknown, &zap);
        feed.submit(ONE, FrameTimes::Pending, &zap);
        feed.submit(ONE, FrameTimes::Measured(PassTimes::default()), &none);
        feed.submit(ONE, timed(PassKind::MipGen, 10_000), &none);
    }
    assert!(feed.trips.iter().all(|t| t.scope.kind() != PassKind::Layer));
    assert!(feed.submit(ONE, over, &zap));
    assert_eq!(feed.monitor.reverted(Fx::Zap), Some(PassKind::Layer));
}

/// A device rebuild cuts every window.
#[test]
fn a_rebuild_cuts_the_windows() {
    let mut feed = Feed::new();
    let zap = layer_by(Fx::Zap);
    let over = timed(PassKind::Layer, LAYER_OVER);
    feed.many(20, ONE, over, &zap);
    feed.monitor.generation_changed();
    assert_eq!(feed.many(20, ONE, over, &zap), 0);
    assert_eq!(feed.many(4, ONE, over, &zap), 1);
}

/// More than 250 ms without any submission cuts the window; 250 ms does not.
#[test]
fn a_gap_of_more_than_250ms_cuts_the_window() {
    let zap = layer_by(Fx::Zap);
    let over = timed(PassKind::Layer, LAYER_OVER);

    let mut cut = Feed::new();
    cut.many(20, ONE, over, &zap);
    cut.pause(GAP - FRAME + Duration::from_millis(1));
    assert_eq!(cut.many(20, ONE, over, &zap), 0);

    let mut kept = Feed::new();
    kept.many(20, ONE, over, &zap);
    kept.pause(GAP - FRAME);
    assert_eq!(kept.many(4, ONE, over, &zap), 1);
}

/// The window holds the last two seconds: overruns older than that are forgotten.
#[test]
fn the_window_is_the_latest_two_seconds() {
    let mut feed = Feed::new();
    let zap = layer_by(Fx::Zap);
    let over = timed(PassKind::Layer, LAYER_OVER);
    let under = timed(PassKind::Layer, LAYER_UNDER);
    feed.many(23, ONE, over, &zap);
    for _ in 0..11 {
        feed.pause(ms(184));
        feed.submit(ONE, under, &zap);
    }
    assert!(!feed.submit(ONE, over, &zap));
    let report = feed.monitor.windows(feed.now);
    let layer = report
        .iter()
        .find(|w| w.scope == Scope::Device(PassKind::Layer))
        .expect("the layer window");
    assert!(layer.submissions < 24, "{report:?}");
}

/// A 250 ms transition at 60 Hz is 15 frames, fewer than a window needs; repeated with
/// short pauses, the transitions add up and trip.
#[test]
fn a_short_transition_repeated_trips() {
    let mut feed = Feed::new();
    let zap = layer_by(Fx::Zap);
    let over = timed(PassKind::Layer, LAYER_OVER);
    let transition = 15;
    assert_eq!(feed.many(transition, ONE, over, &zap), 0);
    let mut tripped = 0;
    for _ in 0..2 {
        feed.pause(ms(200));
        tripped += feed.many(transition, ONE, over, &zap);
    }
    assert_eq!(tripped, 1);
    assert_eq!(feed.monitor.reverted(Fx::Zap), Some(PassKind::Layer));
}

/// Every effect the overrunning submissions used the kind for goes back, not those of the
/// submissions within the budget; `restore` brings one back, or all.
#[test]
fn the_overrunning_effects_go_back_until_restored() {
    let mut feed = Feed::new();
    let over = timed(PassKind::Layer, LAYER_OVER);
    let under = timed(PassKind::Layer, LAYER_UNDER);
    for i in 0..12 {
        let effect = if i % 2 == 0 { Fx::Zap } else { Fx::Expo };
        feed.submit(ONE, over, &layer_by(effect));
        feed.submit(ONE, under, &layer_by(Fx::Cube));
    }
    assert_eq!(feed.trips.len(), 1);
    assert_eq!(feed.trips[0].reverted, [Fx::Zap, Fx::Expo]);
    assert_eq!(feed.monitor.reverted(Fx::Cube), None);

    feed.monitor.restore(Some(Fx::Zap));
    assert_eq!(feed.monitor.reverted(Fx::Zap), None);
    assert_eq!(feed.monitor.reverted(Fx::Expo), Some(PassKind::Layer));
    feed.monitor.restore(None);
    assert_eq!(feed.monitor.reverted_effects().count(), 0);
}

/// The device-wide kinds add up across the outputs' submissions; Post is per output.
#[test]
fn device_kinds_add_up_across_outputs_and_post_is_per_output() {
    let mut feed = Feed::new();
    let zap = layer_by(Fx::Zap);
    let over = timed(PassKind::Layer, LAYER_OVER);
    for _ in 0..12 {
        feed.submit(ONE, over, &zap);
        feed.submit(TWO, over, &zap);
    }
    assert_eq!(feed.monitor.reverted(Fx::Zap), Some(PassKind::Layer));

    let mut post = Feed::new();
    let cube = PassEffects::default().with(PassKind::Post, Fx::Cube);
    let post_over = timed(PassKind::Post, 2_100);
    for _ in 0..12 {
        post.submit(ONE, post_over, &cube);
        post.submit(TWO, post_over, &cube);
    }
    assert_eq!(post.monitor.reverted(Fx::Cube), None);
    for _ in 0..12 {
        post.submit(ONE, post_over, &cube);
    }
    assert_eq!(
        post.trips.iter().map(|t| t.scope).collect::<Vec<_>>(),
        [Scope::Output(PassKind::Post, ONE)]
    );
}

/// An output's change of mode or size cuts its Post window, not the device's windows.
#[test]
fn an_outputs_change_cuts_its_post_window_only() {
    let mut feed = Feed::new();
    let both = PassEffects::default()
        .with(PassKind::Layer, Fx::Zap)
        .with(PassKind::Post, Fx::Cube);
    let times = FrameTimes::Measured(PassTimes {
        layer: Some(Duration::from_micros(LAYER_OVER)),
        post: Some(Duration::from_micros(2_100)),
        ..PassTimes::default()
    });
    feed.many(20, ONE, times, &both);
    feed.monitor.output_changed(ONE);
    feed.many(4, ONE, times, &both);
    assert_eq!(feed.monitor.reverted(Fx::Zap), Some(PassKind::Layer));
    assert_eq!(feed.monitor.reverted(Fx::Cube), None);
}

/// An output that stops drawing for more than 250 ms cuts its Post window, even while
/// another output keeps the device busy.
#[test]
fn an_output_that_stops_drawing_cuts_its_post_window() {
    let mut feed = Feed::new();
    let cube = PassEffects::default().with(PassKind::Post, Fx::Cube);
    let over = timed(PassKind::Post, 2_100);
    let quiet = FrameTimes::Measured(PassTimes::default());
    let none = PassEffects::default();
    feed.many(20, ONE, over, &cube);
    feed.many(20, TWO, quiet, &none);
    feed.many(4, ONE, over, &cube);
    assert_eq!(feed.monitor.reverted(Fx::Cube), None);
    assert_eq!(feed.many(20, ONE, over, &cube), 1);
}

/// A trip whose overruns were no effect's is told once, until the effects are restored.
#[test]
fn a_trip_without_effects_is_told_once_until_restored() {
    let mut feed = Feed::new();
    let none = PassEffects::default();
    let over = timed(PassKind::Layer, LAYER_OVER);
    assert_eq!(feed.many(24, ONE, over, &none), 1);
    assert_eq!(
        feed.trips,
        [Trip {
            scope: Scope::Device(PassKind::Layer),
            submissions: 24,
            over: 24,
            reverted: vec![],
        }]
    );
    assert_eq!(feed.many(48, ONE, over, &none), 0);
    feed.monitor.restore(None);
    assert_eq!(feed.many(24, ONE, over, &none), 1);
}

/// An output that went takes its Post window with it, and the report shows what each
/// window holds.
#[test]
fn the_report_shows_each_window_and_a_gone_output_has_none() {
    let mut feed = Feed::new();
    let none = PassEffects::default();
    feed.many(3, ONE, timed(PassKind::Post, 2_100), &none);
    feed.many(2, TWO, timed(PassKind::Layer, LAYER_UNDER), &none);
    assert_eq!(
        feed.monitor.windows(feed.now),
        [
            WindowReport {
                scope: Scope::Device(PassKind::Layer),
                submissions: 2,
                over: 0,
            },
            WindowReport {
                scope: Scope::Output(PassKind::Post, ONE),
                submissions: 3,
                over: 3,
            },
        ]
    );
    feed.monitor.output_gone(ONE);
    assert_eq!(feed.monitor.windows(feed.now).len(), 1);
}

/// A window is cut at a gap for what came after it: a submission from before the gap that
/// settles after the cut stays out of the new window (CP-M4-2 K3-04).
#[test]
fn a_late_submission_from_before_a_gap_stays_out_of_the_window_after_it() {
    let mut feed = Feed::new();
    let none = PassEffects::default();
    let under = timed(PassKind::Layer, LAYER_UNDER);
    feed.many(5, ONE, under, &none);
    let before_the_gap = feed.now;
    feed.pause(GAP + FRAME);
    feed.submit(ONE, under, &none);
    feed.monitor.submitted(Submission {
        output: TWO,
        at: before_the_gap,
        times: under,
        effects: &none,
    });
    assert_eq!(
        feed.monitor.windows(feed.now),
        [WindowReport {
            scope: Scope::Device(PassKind::Layer),
            submissions: 1,
            over: 0,
        }]
    );
}

/// The report holds the last two seconds: a kind no frame recorded for longer, or a monitor
/// nothing was submitted to for longer, shows no window (CP-M4-2 K3-05).
#[test]
fn the_report_holds_the_last_two_seconds() {
    let none = PassEffects::default();
    let layer = timed(PassKind::Layer, LAYER_OVER);
    let without = FrameTimes::Measured(PassTimes::default());

    let mut drawing = Feed::new();
    drawing.many(5, ONE, layer, &none);
    drawing.many(3000 / 16, ONE, without, &none);
    assert_eq!(drawing.monitor.windows(drawing.now), []);

    let mut idle = Feed::new();
    idle.many(5, ONE, layer, &none);
    idle.pause(ms(3000));
    assert_eq!(idle.monitor.windows(idle.now), []);
}
