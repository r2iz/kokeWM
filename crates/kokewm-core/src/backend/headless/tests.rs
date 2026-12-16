// SPDX-License-Identifier: GPL-3.0-or-later
//! The synthetic vblanks of an offscreen output and the flip they show.

use std::time::Duration;

use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

use super::{Flip, SyntheticVblanks, Vblank};

/// 60 Hz.
const REFRESH: Duration = Duration::from_nanos(16_666_667);
/// The grid's origin: the session's start.
const ORIGIN: MonoTime = MonoTime::from_since_origin(Duration::from_secs(100));

fn at(after_origin: Duration) -> MonoTime {
    ORIGIN.checked_add(after_origin).expect("a time")
}

/// The `seq`th vblank of the 60 Hz grid.
fn vblank(seq: u32) -> Vblank {
    Vblank {
        at: at(REFRESH * seq),
        seq: u64::from(seq),
    }
}

fn point(n: u64) -> GpuPoint {
    GpuPoint::new(n)
}

fn queued_at(t: Duration, p: u64) -> SyntheticVblanks {
    let mut vblanks = SyntheticVblanks::new(ORIGIN, REFRESH);
    vblanks.queued(point(p), at(t));
    vblanks
}

#[test]
fn a_queued_frame_waits_for_the_first_vblank_of_the_grid_after_its_queue() {
    let vblanks = queued_at(Duration::from_millis(20), 1);

    assert!(vblanks.is_pending());
    assert_eq!(vblanks.due(), Some(vblank(2).at));
}

#[test]
fn a_frame_queued_at_a_vblank_waits_for_the_next_one() {
    let vblanks = queued_at(REFRESH * 3, 1);

    assert_eq!(vblanks.due(), Some(vblank(4).at));
}

#[test]
fn a_frame_the_gpu_has_finished_flips_at_its_vblank() {
    let mut vblanks = queued_at(Duration::from_millis(20), 7);

    let flip = vblanks.look(vblank(2).at, point(7));

    assert_eq!(
        flip,
        Some(Flip {
            vblank: vblank(2),
            point: point(7)
        })
    );
    assert!(!vblanks.is_pending());
    assert_eq!(vblanks.due(), None);
}

#[test]
fn a_frame_the_gpu_has_not_finished_misses_its_vblank_for_the_next() {
    let mut vblanks = queued_at(Duration::from_millis(20), 7);

    assert_eq!(vblanks.look(vblank(2).at, point(6)), None);
    assert!(vblanks.is_pending());
    assert_eq!(vblanks.due(), Some(vblank(3).at));

    let flip = vblanks.look(vblank(3).at, point(7));
    assert_eq!(flip.map(|f| f.vblank), Some(vblank(3)));
}

#[test]
fn a_look_before_the_vblank_changes_nothing() {
    let mut vblanks = queued_at(Duration::from_millis(20), 7);
    let before = vblank(2).at.since_origin() - Duration::from_nanos(1);

    assert_eq!(
        vblanks.look(MonoTime::from_since_origin(before), point(7)),
        None
    );
    assert_eq!(vblanks.due(), Some(vblank(2).at));
}

/// A loop that looks late, the GPU done, shows the frame at the vblank it waited for (the
/// grid's time, not the look's): an undelayed frame's shown time is its vblank's.
#[test]
fn a_late_look_stamps_the_vblank_the_flip_waited_for() {
    let mut vblanks = queued_at(Duration::from_millis(20), 7);
    let late = at(REFRESH * 4 + Duration::from_millis(3));

    let flip = vblanks.look(late, point(9));

    assert_eq!(flip.map(|f| f.vblank), Some(vblank(2)));
}

/// A frame missed late waits for the first vblank after the look, not for the one after the
/// vblank it missed.
#[test]
fn a_late_miss_waits_for_the_first_vblank_after_the_look() {
    let mut vblanks = queued_at(Duration::from_millis(20), 7);
    let late = at(REFRESH * 4 + Duration::from_millis(3));

    assert_eq!(vblanks.look(late, point(6)), None);

    assert_eq!(vblanks.due(), Some(vblank(5).at));
}

#[test]
fn nothing_flips_without_a_queued_frame() {
    let mut vblanks = SyntheticVblanks::new(ORIGIN, REFRESH);

    assert!(!vblanks.is_pending());
    assert_eq!(vblanks.due(), None);
    assert_eq!(vblanks.look(at(REFRESH * 10), point(100)), None);
}

/// The flips that follow each other are each stamped at a later vblank.
#[test]
fn consecutive_flips_are_stamped_at_increasing_vblanks() {
    let mut vblanks = SyntheticVblanks::new(ORIGIN, REFRESH);
    let mut last = None;
    let mut now = at(Duration::from_millis(1));
    for p in 1..=5 {
        vblanks.queued(point(p), now);
        let due = vblanks.due().expect("a pending flip");
        let flip = vblanks.look(due, point(p)).expect("the flip");
        assert!(last.is_none_or(|last: Vblank| flip.vblank.seq > last.seq));
        assert!(last.is_none_or(|last: Vblank| flip.vblank.at > last.at));
        last = Some(flip.vblank);
        now = due;
    }
    assert_eq!(last, Some(vblank(5)));
}

/// A refresh below a millisecond paces at a millisecond, so that the timer is never due at
/// once.
#[test]
fn the_refresh_is_at_least_a_millisecond() {
    let vblanks = SyntheticVblanks::new(ORIGIN, Duration::from_micros(10));

    assert_eq!(vblanks.refresh(), Duration::from_millis(1));
}

/// The vblank grid follows the refresh exactly, without drift over a long session.
#[test]
fn the_grid_does_not_drift() {
    let hour = 216_000_u32;
    let vblanks = queued_at(REFRESH * hour - Duration::from_nanos(1), 1);

    assert_eq!(vblanks.due(), Some(vblank(hour).at));
}

/// CP-M3-1a's D3-03: an abandoned flip waits for no vblank and never flips, and a frame
/// queued after it waits for its own vblank.
#[test]
fn an_abandoned_flip_never_flips() {
    let mut vblanks = queued_at(Duration::from_millis(20), 1);
    assert_eq!(vblanks.abandon(), Some(point(1)));
    assert_eq!(vblanks.due(), None);
    assert_eq!(vblanks.look(at(REFRESH * 5), point(9)), None);
    assert_eq!(vblanks.abandon(), None, "nothing left");
    vblanks.queued(point(2), at(REFRESH * 5));
    assert_eq!(vblanks.due(), Some(vblank(6).at));
}
