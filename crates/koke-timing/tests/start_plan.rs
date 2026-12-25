// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 tests of `StartPlan` (m5a-plan 5 章 T1, 4.7; ADR-006's M5a addendum, 1 and 5–8): the
//! reasons to start at once, the planned start, the choice of the target and the overload,
//! the generations and the replanning, and (proptest) that the targets never decrease.

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::{
    Early, GenerationChange, Grid, HEADROOM, MAX_SIM_ADVANCE, NoEstimate, NowReason, PlanEvent,
    Planned, Replan, Start, StartFacts, StartPlan, draw_order,
};
use proptest::prelude::*;

const REFRESH: Duration = Duration::from_millis(10);

fn ms(v: f64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_nanos((v * 1e6).round() as u64))
}

fn d(v: f64) -> Duration {
    Duration::from_nanos((v * 1e6).round() as u64)
}

/// The fixed grid of a 100 Hz output whose last frame was seen at 1000 ms.
fn fixed() -> Grid {
    fixed_since(1000.0)
}

fn fixed_since(last: f64) -> Grid {
    Grid::Fixed {
        shown: Some(ms(last)),
        refresh: REFRESH,
    }
}

/// VRR up to 144 Hz, the last frame seen at 1000 ms.
fn variable() -> Grid {
    Grid::Variable {
        shown: Some(ms(1000.0)),
        shortest: Duration::from_nanos(6_944_444),
    }
}

const ON: StartFacts = StartFacts {
    predictive: true,
    new_path_kind: false,
};

/// The plan of a fresh output at `now`, the clock's target the next vblank (1010 ms).
fn plan(now: f64, estimate: Result<Duration, NoEstimate>, facts: StartFacts) -> Planned {
    StartPlan::default().decide(ms(1010.0), ms(now), fixed(), estimate, facts)
}

/// A row of the reasons' table: what it is, the grid, now (ms), the estimate, the facts,
/// whether the frame before missed, and the start expected.
type Row = (
    &'static str,
    Grid,
    f64,
    Result<Duration, NoEstimate>,
    StartFacts,
    bool,
    Start,
);

/// The reasons to start at once (m5a-plan 4.7), each row the one reason it gives and the
/// first reason winning over those after it: off, VRR, untrusted, cold, after a miss, a new
/// heavy path, no headroom, a start not after now. Below them a planned start.
#[test]
fn the_table_of_the_reasons_to_start_at_once() {
    let off = StartFacts {
        predictive: false,
        ..ON
    };
    let new_kind = StartFacts {
        new_path_kind: true,
        ..ON
    };
    let ok = |v: f64| Ok(d(v));
    let rows: [Row; 13] = [
        (
            "off",
            fixed(),
            1000.1,
            ok(4.0),
            off,
            false,
            Start::Now(NowReason::Disabled),
        ),
        (
            "off, under VRR, untrusted",
            variable(),
            1000.1,
            Err(NoEstimate::Untrusted),
            off,
            true,
            Start::Now(NowReason::Disabled),
        ),
        (
            "VRR",
            variable(),
            1000.1,
            ok(4.0),
            ON,
            false,
            Start::Now(NowReason::Vrr),
        ),
        (
            "VRR, cold",
            variable(),
            1000.1,
            Err(NoEstimate::Cold),
            ON,
            true,
            Start::Now(NowReason::Vrr),
        ),
        (
            "untrusted after a miss",
            fixed(),
            1000.1,
            Err(NoEstimate::Untrusted),
            new_kind,
            true,
            Start::Now(NowReason::Untrusted),
        ),
        (
            "cold",
            fixed(),
            1000.1,
            Err(NoEstimate::Cold),
            ON,
            false,
            Start::Now(NowReason::Cold),
        ),
        (
            "after a miss, a new kind",
            fixed(),
            1000.1,
            ok(4.0),
            new_kind,
            true,
            Start::Now(NowReason::AfterMiss),
        ),
        (
            "a new kind, no headroom",
            fixed(),
            1000.1,
            ok(9.5),
            new_kind,
            false,
            Start::Now(NowReason::NewPathKind),
        ),
        (
            "the refresh less the headroom",
            fixed(),
            1000.1,
            ok(9.5),
            ON,
            false,
            Start::Now(NowReason::NoHeadroom),
        ),
        (
            "beyond the refresh",
            fixed(),
            1000.1,
            ok(12.0),
            ON,
            false,
            Start::Now(NowReason::NoHeadroom),
        ),
        (
            "late: the start would be 1006 ms",
            fixed(),
            1007.0,
            ok(4.0),
            ON,
            false,
            Start::Now(NowReason::NotLater),
        ),
        (
            "an estimate of zero",
            fixed(),
            1000.1,
            ok(0.0),
            ON,
            false,
            Start::Now(NowReason::NotLater),
        ),
        (
            "planned",
            fixed(),
            1000.1,
            ok(4.0),
            ON,
            false,
            Start::At(ms(1006.0)),
        ),
    ];
    assert_eq!(HEADROOM, Duration::from_micros(500));
    for (what, grid, now, estimate, facts, after_miss, expected) in rows {
        let mut p = StartPlan::default();
        if after_miss {
            p.decide(ms(990.0), ms(985.0), fixed(), Err(NoEstimate::Cold), ON);
            p.shown(ms(1000.0));
        }
        let planned = p.decide(ms(1010.0), ms(now), grid, estimate, facts);
        assert_eq!(planned.start, expected, "{what}");
    }
    assert_eq!(
        plan(1000.1, Ok(d(9.4)), ON).start,
        Start::At(ms(1000.6)),
        "just within the headroom"
    );
}

/// A planned start is after now and before the target: the target less the estimate.
#[test]
fn a_planned_start_is_after_now_and_before_the_target() {
    for (now, estimate) in [(1000.0, 4.0), (1001.0, 8.9), (1005.9, 4.0), (1009.0, 0.5)] {
        let planned = plan(now, Ok(d(estimate)), ON);
        assert_eq!(
            planned.target,
            ms(1010.0),
            "below a refresh: the clock's target"
        );
        assert!(!planned.overload);
        let Start::At(t) = planned.start else {
            panic!("{now} {estimate}: {planned:?}");
        };
        assert_eq!(t, ms(1010.0 - estimate));
        assert!(ms(now) < t && t < planned.target);
    }
}

/// An estimate of a refresh or more targets the first time of the grid after `now +
/// estimate` (ADR-006 decision 9: the next vblank cannot be made): 1 refresh from 1001 ms
/// is ready at 1011 ms, seen at 1020 ms; 3 refreshes are ready at 1031 ms, seen at 1040 ms;
/// ready on a vblank is seen at the next. Without the phase, the grid starts at `now`.
#[test]
fn an_estimate_of_a_refresh_or_more_targets_the_grid_after_it() {
    for (estimate, target) in [
        (10.0, 1020.0),
        (30.0, 1040.0),
        (19.0, 1030.0),
        (25.5, 1030.0),
    ] {
        let planned = plan(1001.0, Ok(d(estimate)), ON);
        assert_eq!(planned.target, ms(target), "{estimate}");
        assert_eq!(planned.start, Start::Now(NowReason::NoHeadroom));
        assert!(!planned.overload);
    }
    let unphased = Grid::Fixed {
        shown: None,
        refresh: REFRESH,
    };
    let planned = StartPlan::default().decide(ms(1011.0), ms(1001.0), unphased, Ok(d(10.0)), ON);
    assert_eq!(planned.target, ms(1021.0));
    // T13's review (m5a-plan 5 章 T): without a frame seen the clock's target gives the
    // grid's phase, not the time of the plan: planned later than the clock decided, the
    // target stays on the clock's grid.
    let planned = StartPlan::default().decide(ms(1011.0), ms(1003.5), unphased, Ok(d(10.0)), ON);
    assert_eq!(planned.target, ms(1021.0), "on the clock's phase");
    let planned = StartPlan::default().decide(ms(1011.0), ms(1003.5), unphased, Ok(d(19.0)), ON);
    assert_eq!(planned.target, ms(1031.0), "on the clock's phase");
    let off = StartFacts {
        predictive: false,
        ..ON
    };
    assert_eq!(
        plan(1001.0, Ok(d(30.0)), off).target,
        ms(1010.0),
        "off: the clock's target, as before M5a"
    );
}

/// An estimate that takes the target beyond `MAX_SIM_ADVANCE` overloads: the target is the
/// last time of the grid within it, and the frame starts at once.
#[test]
fn an_estimate_beyond_max_sim_advance_overloads() {
    assert_eq!(MAX_SIM_ADVANCE, Duration::from_millis(250));
    let within = plan(1001.0, Ok(d(238.0)), ON);
    assert_eq!((within.target, within.overload), (ms(1240.0), false));
    let planned = plan(1001.0, Ok(d(300.0)), ON);
    assert_eq!(planned.target, ms(1250.0), "the last vblank before 1251 ms");
    assert!(planned.overload);
    assert_eq!(planned.start, Start::Now(NowReason::NoHeadroom));
    let vrr = StartPlan::default().decide(ms(1010.0), ms(1001.0), variable(), Ok(d(300.0)), ON);
    assert_eq!((vrr.target, vrr.overload), (ms(1251.0), true));
}

/// The targets of an output never decrease: a target moved past the clock's holds for the
/// frames after it until the clock's passes it.
#[test]
fn the_targets_never_decrease() {
    let mut p = StartPlan::default();
    let first = p.decide(ms(1010.0), ms(1001.0), fixed(), Ok(d(30.0)), ON);
    assert_eq!(first.target, ms(1040.0));
    let next = p.decide(ms(1010.0), ms(1002.0), fixed(), Err(NoEstimate::Cold), ON);
    assert_eq!(next.target, ms(1040.0));
    let later = p.decide(ms(1050.0), ms(1041.0), fixed(), Err(NoEstimate::Cold), ON);
    assert_eq!(later.target, ms(1050.0));
}

/// Under applied VRR the target is when the frame is ready, no sooner than the shortest
/// interval after the last frame seen (ADR-006's M5a addendum, 8); without an estimate, the
/// shortest interval after the later of now and that frame. The fixed grid is not used.
#[test]
fn under_vrr_the_target_is_when_the_frame_is_ready() {
    let shortest = 6.944444;
    let rows = [
        (1001.0, Ok(d(3.0)), 1000.0 + shortest),
        (1001.0, Ok(d(10.0)), 1011.0),
        (1001.0, Err(NoEstimate::Cold), 1001.0 + shortest),
        (1003.0, Err(NoEstimate::Untrusted), 1003.0 + shortest),
    ];
    for (now, estimate, target) in rows {
        let planned = StartPlan::default().decide(ms(1010.0), ms(now), variable(), estimate, ON);
        assert_eq!(planned.target, ms(target), "{now} {estimate:?}");
        assert_eq!(planned.start, Start::Now(NowReason::Vrr));
    }
    let first = Grid::Variable {
        shown: None,
        shortest: d(shortest),
    };
    let planned = StartPlan::default().decide(ms(1010.0), ms(1001.0), first, Ok(d(3.0)), ON);
    assert_eq!(planned.target, ms(1004.0));
}

#[test]
fn repeated_delayed_misses_advance_the_timer_until_the_window_recovers() {
    let mut p = StartPlan::default();
    let mut last = 1000.0;
    for i in 0..22 {
        let plan = p.decide(ms(last + 10.0), ms(last), fixed_since(last), Ok(d(4.0)), ON);
        assert_eq!(plan.target, ms(last + 10.0));
        let expected = match i {
            1 | 3 => Start::Now(NowReason::AfterMiss),
            4..=16 => Start::At(ms(last + 5.5)),
            _ => Start::At(ms(last + 6.0)),
        };
        assert_eq!(plan.start, expected, "frame {i}");
        last += if i == 0 || i == 2 { 20.0 } else { 10.0 };
        p.shown(ms(last));
    }
}

#[test]
fn sparse_updates_skip_the_timer_without_shifting_the_next_frame() {
    let mut p = StartPlan::default();
    let estimate = Ok(d(4.0));
    let sparse = p.decide(ms(1040.0), ms(1030.0), fixed(), estimate, ON);
    assert_eq!(sparse.start, Start::Now(NowReason::Sparse));
    assert_eq!(sparse.target, ms(1040.0));
    p.shown(sparse.target);
    let next = p.decide(ms(1050.0), ms(1040.1), fixed_since(1040.0), estimate, ON);
    assert_eq!(next.start, Start::At(ms(1046.0)));
    let regular = StartPlan::default().decide(ms(1030.0), ms(1020.1), fixed(), estimate, ON);
    assert_eq!(regular.start, Start::At(ms(1026.0)));
}

/// A frame seen later than its target allows (half a refresh on a fixed grid, the shortest
/// interval under VRR; m5a-plan 3 の 20) makes the next frame start at once, that one only.
#[test]
fn a_miss_starts_the_next_frame_at_once_once() {
    let estimate = Ok(d(4.0));
    let mut p = StartPlan::default();
    p.decide(ms(1010.0), ms(1000.1), fixed(), estimate, ON);
    p.shown(ms(1015.0));
    let on_time = p.decide(ms(1025.0), ms(1015.1), fixed(), estimate, ON);
    assert_eq!(
        on_time.start,
        Start::At(ms(1021.0)),
        "within half a refresh"
    );
    p.shown(ms(1035.0));
    let after = p.decide(ms(1045.0), ms(1035.1), fixed(), estimate, ON);
    assert_eq!(after.start, Start::Now(NowReason::AfterMiss));
    let again = p.decide(ms(1055.0), ms(1045.1), fixed_since(1035.0), estimate, ON);
    assert_eq!(again.start, Start::At(ms(1051.0)), "once");

    let shortest = 6.944444;
    let limit = 1000.0 + 2.0 * shortest;
    for (seen, missed) in [(limit, false), (limit + 0.001, true)] {
        let mut p = StartPlan::default();
        let vrr = p.decide(ms(1010.0), ms(1001.0), variable(), Ok(d(3.0)), ON);
        assert_eq!(vrr.target, ms(1000.0 + shortest));
        p.shown(ms(seen));
        let next = p.decide(ms(1020.0), ms(1010.1), fixed(), estimate, ON);
        assert_eq!(
            next.start == Start::Now(NowReason::AfterMiss),
            missed,
            "{seen}"
        );
    }
    assert_eq!(fixed().miss_after(ms(1010.0)), ms(1015.0));
    assert_eq!(variable().miss_after(ms(1010.0)), ms(1010.0 + shortest));
}

/// The replanning of a waiting frame (m5a-plan 4.7): the timer before the start waits, at it
/// draws, after it draws late by how much; an effect, a new heavy path or a capture draws at
/// once; a frame of an older generation (the mode, VRR, a pause or resume, a rebuild, a
/// configuration) is cancelled, whatever happens.
#[test]
fn the_replanning_table() {
    let mut p = StartPlan::default();
    let planned = p.decide(ms(1010.0), ms(1000.1), fixed(), Ok(d(4.0)), ON);
    assert_eq!(planned.start, Start::At(ms(1006.0)));
    let rows = [
        (PlanEvent::Timer, 1005.9, Replan::Wait),
        (PlanEvent::Timer, 1006.0, Replan::Draw),
        (PlanEvent::Timer, 1006.3, Replan::DrawLate(d(0.3))),
        (
            PlanEvent::Early(Early::EffectStarted),
            1002.0,
            Replan::DrawEarly(Early::EffectStarted),
        ),
        (
            PlanEvent::Early(Early::NewPathKind),
            1002.0,
            Replan::DrawEarly(Early::NewPathKind),
        ),
        (
            PlanEvent::Early(Early::CaptureStarted),
            1002.0,
            Replan::DrawEarly(Early::CaptureStarted),
        ),
    ];
    for (event, now, expected) in rows {
        assert_eq!(p.replan(&planned, event, ms(now)), expected, "{event:?}");
    }
    let at_once = p.decide(ms(1020.0), ms(1010.1), fixed(), Err(NoEstimate::Cold), ON);
    assert_eq!(
        p.replan(&at_once, PlanEvent::Timer, ms(1010.1)),
        Replan::Draw
    );
    for why in [
        GenerationChange::Mode,
        GenerationChange::Vrr,
        GenerationChange::Pause,
        GenerationChange::Resume,
        GenerationChange::Rebuild,
        GenerationChange::Configuration,
    ] {
        let mut p = StartPlan::default();
        let planned = p.decide(ms(1010.0), ms(1000.1), fixed(), Ok(d(4.0)), ON);
        let before = p.generation();
        p.change(why);
        assert_ne!(p.generation(), before);
        assert_eq!(p.last_change(), Some(why));
        for event in [PlanEvent::Timer, PlanEvent::Early(Early::EffectStarted)] {
            assert_eq!(
                p.replan(&planned, event, ms(1006.0)),
                Replan::Cancel,
                "{why:?}"
            );
        }
        let anew = p.decide(ms(1010.0), ms(1000.2), fixed(), Ok(d(4.0)), ON);
        assert_eq!(p.replan(&anew, PlanEvent::Timer, ms(1006.0)), Replan::Draw);
    }
}

/// A generation change forgets the frame awaited and a miss seen before it.
#[test]
fn a_generation_change_forgets_the_miss() {
    let mut p = StartPlan::default();
    p.decide(ms(1010.0), ms(1000.1), fixed(), Ok(d(4.0)), ON);
    p.shown(ms(1030.0));
    p.change(GenerationChange::Mode);
    let next = p.decide(ms(1040.0), ms(1030.1), fixed_since(1030.0), Ok(d(4.0)), ON);
    assert_eq!(next.start, Start::At(ms(1036.0)));
}

/// Outputs whose starts are due at once render the earliest target first; equal targets in
/// the order given.
#[test]
fn due_outputs_render_the_earliest_target_first() {
    let at = |target: f64| {
        let mut p = StartPlan::default();
        p.decide(ms(target), ms(1000.1), fixed(), Ok(d(4.0)), ON)
    };
    let due = [
        ("DP-2", at(1020.0)),
        ("DP-4", at(1010.0)),
        ("HDMI-A-2", at(1010.0)),
    ];
    assert_eq!(draw_order(due), ["DP-4", "HDMI-A-2", "DP-2"]);
}

/// One step of an output's life for the proptest.
#[derive(Clone, Debug)]
enum Step {
    /// Time passes by this many µs, then the clock decides a render.
    Decide {
        after_us: u64,
        estimate_us: Option<u64>,
        untrusted: bool,
        predictive: bool,
        new_path_kind: bool,
        vrr: bool,
    },
    /// The frame planned last is seen this many µs after the time now.
    Shown { after_us: u64 },
    /// The phase is forgotten (a resume) and the generation moves.
    Resume,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (
            0u64..30_000,
            proptest::option::of(0u64..400_000),
            any::<bool>(),
            proptest::bool::weighted(0.8),
            proptest::bool::weighted(0.1),
            proptest::bool::weighted(0.2),
        )
            .prop_map(
                |(after_us, estimate_us, untrusted, predictive, new_path_kind, vrr)| {
                    Step::Decide {
                        after_us,
                        estimate_us,
                        untrusted,
                        predictive,
                        new_path_kind,
                        vrr,
                    }
                }
            ),
        2 => (0u64..40_000).prop_map(|after_us| Step::Shown { after_us }),
        1 => Just(Step::Resume),
    ]
}

proptest! {
    /// Whatever the estimates, facts, frames seen and generations: the targets never
    /// decrease, are after now, at or after the clock's on a fixed grid, at most
    /// `MAX_SIM_ADVANCE` (or the clock's target) after now; a planned start is after now and
    /// before the target; an overload starts at once.
    #[test]
    fn the_targets_never_decrease_and_a_start_is_between_now_and_the_target(
        refresh_us in 4_000u64..45_000,
        steps in proptest::collection::vec(step(), 1..80),
    ) {
        let refresh = Duration::from_micros(refresh_us);
        let mut p = StartPlan::default();
        let mut now = ms(1000.0);
        let mut shown: Option<MonoTime> = None;
        let mut clock_last: Option<MonoTime> = None;
        let mut last_target: Option<MonoTime> = None;
        for step in steps {
            match step {
                Step::Shown { after_us } => {
                    let at = now.checked_add(Duration::from_micros(after_us)).unwrap();
                    now = at;
                    shown = Some(at);
                    p.shown(at);
                }
                Step::Resume => {
                    shown = None;
                    p.change(GenerationChange::Resume);
                }
                Step::Decide { after_us, estimate_us, untrusted, predictive, new_path_kind, vrr } => {
                    now = now.checked_add(Duration::from_micros(after_us)).unwrap();
                    // The vblank clock's target: the first vblank after now, never decreasing.
                    let base = shown.unwrap_or(now);
                    let k = now.saturating_duration_since(base).as_nanos() / refresh.as_nanos() + 1;
                    let next = base.checked_add(Duration::from_nanos((refresh.as_nanos() * k) as u64)).unwrap();
                    let clock_target = next.max(clock_last.unwrap_or(next));
                    clock_last = Some(clock_target);
                    let grid = if vrr {
                        Grid::Variable { shown, shortest: refresh }
                    } else {
                        Grid::Fixed { shown, refresh }
                    };
                    let estimate = match (estimate_us, untrusted) {
                        (_, true) => Err(NoEstimate::Untrusted),
                        (None, false) => Err(NoEstimate::Cold),
                        (Some(us), false) => Ok(Duration::from_micros(us)),
                    };
                    let facts = StartFacts { predictive, new_path_kind };
                    let planned = p.decide(clock_target, now, grid, estimate, facts);
                    prop_assert!(planned.target > now, "{planned:?} at {now:?}");
                    if let Some(last) = last_target {
                        prop_assert!(planned.target >= last, "{planned:?} after {last:?}");
                    }
                    last_target = Some(planned.target);
                    if !vrr {
                        prop_assert!(planned.target >= clock_target);
                    }
                    let bound = (now.checked_add(MAX_SIM_ADVANCE).unwrap()).max(clock_target);
                    prop_assert!(planned.target <= bound, "{planned:?}: beyond {bound:?}");
                    if let Start::At(t) = planned.start {
                        prop_assert!(now < t && t < planned.target, "{planned:?} at {now:?}");
                    }
                    if planned.overload {
                        prop_assert!(matches!(planned.start, Start::Now(_)));
                    }
                }
            }
        }
    }
}
