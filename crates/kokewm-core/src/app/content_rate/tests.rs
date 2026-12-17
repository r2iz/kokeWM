// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of a surface's content rate (m5a-plan 3 の 6 (b)): the new buffers of the last second,
//! and the video rate's threshold.

use std::time::Duration;

use koke_time::MonoTime;

use super::{ContentRate, VIDEO_RATE};

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(10_000 + ms))
}

/// A rate of `hz` buffers a second for `seconds` from 0 ms.
fn steady(hz: u64, seconds: u64) -> ContentRate {
    let mut rate = ContentRate::default();
    for i in 0..hz * seconds {
        rate.committed(at(i * 1000 / hz));
    }
    rate
}

/// The commits counted are those of the second up to `now` (later than one second before
/// it); older ones no longer count.
#[test]
fn the_rate_counts_the_buffers_of_the_last_second() {
    let rate = steady(30, 2);
    let last = at(1966);
    assert_eq!(rate.per_second(last), 30);
    assert_eq!(
        rate.per_second(at(2965)),
        1,
        "only the last one within a second"
    );
    assert_eq!(rate.per_second(at(3000)), 0, "a second after the last");
    assert_eq!(ContentRate::default().per_second(last), 0);
}

/// 20 Hz or more is video: 24 and 20 frames a second are, 15 and a burst that stopped are
/// not.
#[test]
fn twenty_buffers_a_second_or_more_look_like_video() {
    assert_eq!(VIDEO_RATE, 20);
    assert!(steady(24, 2).looks_like_video(at(1990)));
    assert!(steady(20, 2).looks_like_video(at(1960)));
    assert!(!steady(15, 2).looks_like_video(at(1990)));
    assert!(
        !steady(60, 1).looks_like_video(at(2500)),
        "stopped half a second ago"
    );
}

/// The rate keeps no more than a second of commits however fast they come.
#[test]
fn a_fast_surface_keeps_one_second_of_commits() {
    let rate = steady(1000, 3);
    assert_eq!(rate.per_second(at(2999)), 1000);
    assert!(rate.commits.len() <= 1001, "{}", rate.commits.len());
}

#[test]
fn buffer_generation_increments_on_each_committed_buffer() {
    let mut rate = ContentRate::default();
    assert_eq!(rate.generation(), 0);
    rate.committed(at(10));
    assert_eq!(rate.generation(), 1);
    rate.committed(at(20));
    assert_eq!(rate.generation(), 2);
}

#[test]
fn producer_interval_tracks_recent_cadence_and_ignores_single_spike_or_idle() {
    let mut rate = ContentRate::default();
    assert_eq!(rate.producer_interval(at(0)), None);
    for step in 0..3 {
        rate.committed(at(step * 4));
    }
    // Only 2 intervals so far: not enough samples yet.
    assert_eq!(rate.producer_interval(at(8)), None);

    // 4th commit gives 3 intervals of 4 ms (250 Hz).
    rate.committed(at(12));
    assert_eq!(
        rate.producer_interval(at(12)),
        Some(Duration::from_millis(4))
    );

    // A single 20 ms jitter spike does not perturb this four-interval sample.
    rate.committed(at(32));
    assert_eq!(
        rate.producer_interval(at(32)),
        Some(Duration::from_millis(4))
    );

    // Sustained drop to 10 ms (100 Hz) transitions the median within a few frames.
    for i in 1..=4 {
        rate.committed(at(32 + i * 10));
    }
    assert_eq!(
        rate.producer_interval(at(72)),
        Some(Duration::from_millis(10))
    );

    // Stalled / idle producer returns None once stale.
    assert_eq!(rate.producer_interval(at(500)), None);
}
