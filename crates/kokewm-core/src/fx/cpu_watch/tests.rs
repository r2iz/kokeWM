// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the CPU watch (m7-plan 4.11's test row): the window, its half, its least count, one
//! evaluation over the line, the stop given once, and the ways back.

use std::time::Duration;

use koke_time::MonoTime;

use super::*;

const EFFECT: Declaration = Declaration {
    kind: WatchKind::Effect,
    id: 3,
    revision: 1,
};

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(10) + Duration::from_millis(ms))
}

fn cost(declaration: Declaration, us: u64) -> FrameCost {
    FrameCost {
        declaration,
        sum: Duration::from_micros(us),
        longest: Duration::from_micros(us),
        evaluations: 1,
    }
}

/// Feeds `frames` frames 7 ms apart from `from` ms, each costing `us`; the stops given.
fn feed(watch: &mut CpuWatch, from: u64, frames: u64, d: Declaration, us: u64) -> Vec<Stop> {
    (0..frames)
        .flat_map(|i| watch.frame(at(from + i * 7), [cost(d, us)]))
        .collect()
}

#[test]
fn the_shares_are_the_plans() {
    assert_eq!(WatchKind::Effect.share(), Duration::from_micros(50));
    assert_eq!(WatchKind::Simulation.share(), Duration::from_micros(150));
    assert_eq!(WatchKind::Overview.share(), Duration::from_micros(150));
}

#[test]
fn twenty_four_frames_over_and_half_of_the_window_stop_it() {
    let mut watch = CpuWatch::default();
    assert!(feed(&mut watch, 0, 23, EFFECT, 51).is_empty());
    assert!(!watch.stopped(EFFECT));
    let stops = feed(&mut watch, 23 * 7, 1, EFFECT, 51);
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert_eq!(stops[0].declaration, EFFECT);
    assert_eq!(stops[0].reason, StopReason::Window);
    assert_eq!(stops[0].median, Duration::from_micros(51));
    assert_eq!(stops[0].longest, Duration::from_micros(51));
    assert!(watch.stopped(EFFECT));
}

#[test]
fn at_the_share_is_not_over_it() {
    let mut watch = CpuWatch::default();
    assert!(feed(&mut watch, 0, 100, EFFECT, 50).is_empty());
    assert!(!watch.stopped(EFFECT));
}

#[test]
fn fewer_than_half_over_does_not_stop_it() {
    let mut watch = CpuWatch::default();
    assert!(feed(&mut watch, 0, 26, EFFECT, 10).is_empty());
    assert!(feed(&mut watch, 26 * 7, 25, EFFECT, 80).is_empty());
    // 25 of 51 over: not half.
    assert!(!watch.stopped(EFFECT));
    assert_eq!(feed(&mut watch, 51 * 7, 1, EFFECT, 80).len(), 1);
}

#[test]
fn frames_older_than_the_window_leave_it() {
    let mut watch = CpuWatch::default();
    assert!(feed(&mut watch, 0, 20, EFFECT, 80).is_empty());
    // 2.5 s later: the 20 are out of the window.
    assert!(feed(&mut watch, 2_500, 23, EFFECT, 80).is_empty());
    assert!(!watch.stopped(EFFECT));
    let status = watch.windows();
    assert_eq!(status.len(), 1);
    assert_eq!((status[0].frames, status[0].over), (23, 23));
}

#[test]
fn one_evaluation_over_the_line_stops_it_at_once() {
    let mut watch = CpuWatch::default();
    let stops = watch.frame(
        at(0),
        [FrameCost {
            declaration: EFFECT,
            sum: Duration::from_micros(900),
            longest: Duration::from_micros(869),
            evaluations: 2,
        }],
    );
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].reason, StopReason::Once);
    let short = Declaration { id: 4, ..EFFECT };
    let many = watch.frame(
        at(7),
        [FrameCost {
            declaration: short,
            sum: Duration::from_micros(2000),
            longest: Duration::from_micros(868),
            evaluations: 3,
        }],
    );
    assert!(many.is_empty(), "the line itself is not over it");
}

#[test]
fn a_stop_is_given_once() {
    let mut watch = CpuWatch::default();
    assert_eq!(feed(&mut watch, 0, 200, EFFECT, 90).len(), 1);
    assert_eq!(watch.stops().len(), 1);
}

#[test]
fn the_reset_brings_every_declaration_back_and_starts_the_windows_again() {
    let mut watch = CpuWatch::default();
    let sim = Declaration {
        kind: WatchKind::Simulation,
        id: 3,
        revision: 1,
    };
    assert_eq!(feed(&mut watch, 0, 24, EFFECT, 90).len(), 1);
    assert_eq!(feed(&mut watch, 0, 24, sim, 151).len(), 1);
    watch.reset();
    assert!(!watch.stopped(EFFECT) && !watch.stopped(sim));
    assert!(watch.stops().is_empty() && watch.windows().is_empty());
    assert!(feed(&mut watch, 200, 23, EFFECT, 90).is_empty());
    assert_eq!(
        feed(&mut watch, 200 + 23 * 7, 1, EFFECT, 90).len(),
        1,
        "stops again"
    );
}

#[test]
fn a_new_revision_of_the_same_id_comes_back() {
    let mut watch = CpuWatch::default();
    assert_eq!(feed(&mut watch, 0, 24, EFFECT, 90).len(), 1);
    let next = Declaration {
        revision: 2,
        ..EFFECT
    };
    assert!(!watch.stopped(next));
    assert!(watch.stopped(EFFECT));
    assert!(
        feed(&mut watch, 200, 23, next, 90).is_empty(),
        "its window starts again"
    );
    assert!(!watch.stopped(next));
    assert!(watch.stops().is_empty(), "the old revision's stop goes");
    assert_eq!(feed(&mut watch, 200 + 23 * 7, 1, next, 90).len(), 1);
}

#[test]
fn kinds_and_ids_are_watched_apart() {
    let mut watch = CpuWatch::default();
    let overview = Declaration {
        kind: WatchKind::Overview,
        ..EFFECT
    };
    // 90 µs is over the effects' share, not over the overview's.
    assert!(feed(&mut watch, 0, 30, overview, 90).is_empty());
    assert_eq!(feed(&mut watch, 0, 30, EFFECT, 90).len(), 1);
    assert!(!watch.stopped(overview));
    assert!(!watch.stopped(Declaration { id: 9, ..EFFECT }));
}

#[test]
fn the_median_is_of_the_window() {
    let mut watch = CpuWatch::default();
    for (i, us) in [60, 70, 80].iter().cycle().take(24).enumerate() {
        watch.frame(at(i as u64 * 7), [cost(EFFECT, *us)]);
    }
    let stop = watch.stops()[0];
    assert_eq!(stop.median, Duration::from_micros(70));
    assert_eq!(stop.longest, Duration::from_micros(80));
}

/// m7-plan 4.9 and 4.11 (E2-watch): the runs of a revision go on with it after a new one
/// is declared. The two revisions are watched apart: the old one's frames neither keep the
/// new one's window from filling nor bring the new one back once it is stopped.
#[test]
fn an_old_revision_still_running_does_not_hide_or_free_the_new_one() {
    let mut watch = CpuWatch::default();
    let next = Declaration {
        revision: 2,
        ..EFFECT
    };
    let stops: Vec<Stop> = (0..24)
        .flat_map(|i| watch.frame(at(i * 7), [cost(EFFECT, 5), cost(next, 90)]))
        .collect();
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert_eq!(stops[0].declaration, next);
    watch.frame(at(24 * 7), [cost(EFFECT, 5)]);
    assert!(
        watch.stopped(next),
        "the old revision's frame brought it back"
    );
    assert!(!watch.stopped(EFFECT));
    let mut once = CpuWatch::default();
    let line = FrameCost {
        declaration: next,
        sum: Duration::from_micros(900),
        longest: Duration::from_micros(900),
        evaluations: 1,
    };
    assert_eq!(once.frame(at(0), [line]).len(), 1);
    once.frame(at(7), [cost(EFFECT, 5)]);
    assert!(
        once.stopped(next),
        "the old revision's frame brought it back"
    );
}

/// m7-plan 4.11 (E2-watch): `kokectl effects status` shows the latest 2 s of each window; a
/// declaration that has not run for longer shows none.
#[test]
fn a_window_whose_frames_are_all_older_than_the_window_is_not_shown() {
    let mut watch = CpuWatch::default();
    assert!(feed(&mut watch, 0, 10, EFFECT, 10).is_empty());
    let other = Declaration { id: 4, ..EFFECT };
    assert!(feed(&mut watch, 3_000, 1, other, 10).is_empty());
    let shown: Vec<Declaration> = watch.windows().iter().map(|w| w.declaration).collect();
    assert_eq!(shown, [other]);
}

/// J-6180, J-6255: a frame over the share counts over only when its evaluations took more
/// than the unit's line each on average, or one of them more than the share: many cheap
/// windows do not stop a cheap effect, and many windows of one over the line stop it as a few
/// of them do.
#[test]
fn a_frame_over_the_share_counts_by_its_evaluations_average_or_one_over_the_share() {
    assert_eq!(WatchKind::Effect.unit_line(), Duration::from_nanos(6_250));
    let frame = |us_sum: u64, us_longest: u64, evaluations: u32| FrameCost {
        declaration: EFFECT,
        sum: Duration::from_micros(us_sum),
        longest: Duration::from_micros(us_longest),
        evaluations,
    };
    let over_in = |cost: FrameCost| {
        let mut watch = CpuWatch::default();
        (0..24).for_each(|i| {
            watch.frame(at(i * 7), [cost]);
        });
        watch.stopped(EFFECT)
    };
    assert!(!over_in(frame(60, 1, 60)), "sixty windows of 1 µs");
    assert!(!over_in(frame(60, 6, 10)), "ten of 6 µs, at the line");
    assert!(over_in(frame(63, 7, 9)), "nine of 7 µs, over it");
    assert!(over_in(frame(400, 40, 10)), "ten of 40 µs");
    assert!(over_in(frame(80, 40, 2)), "two of 40 µs");
    assert!(over_in(frame(110, 60, 51)), "one of 60 µs among cheap ones");
    assert!(!over_in(frame(50, 50, 1)), "at the share is not over it");
    let mut watch = CpuWatch::default();
    for i in 0..300 {
        assert!(watch.frame(at(i * 7), [frame(60, 1, 60)]).is_empty(), "{i}");
    }
    assert_eq!(watch.windows()[0].over, 0, "none of them over");
}
