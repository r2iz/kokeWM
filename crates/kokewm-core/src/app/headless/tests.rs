// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the pacing of an offscreen output at the slowest refresh `--outputs` allows (Codex's
//! D3-04): its flip limits count from the submit, so a frame that waits a whole refresh for
//! its vblank must flip there before it is late.

use std::time::Duration;

use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;
use koke_timing::{ClockEvent, FrameClock as _, PresentOutcome, VblankClock};

use super::{FLIP_LIMITS, MIN_REFRESH_MHZ};
use crate::backend::headless::SyntheticVblanks;

/// The session's start, the origin of the vblanks.
const ORIGIN: MonoTime = MonoTime::from_since_origin(Duration::from_secs(100));
/// How late the loop may look at a vblank (it wakes after its timer, and an iteration in
/// progress delays it) without a frame the GPU finished counting as late.
const LOOK_LATENCY: Duration = Duration::from_millis(100);

fn refresh(mhz: u32) -> Duration {
    Duration::from_nanos(1_000_000_000_000 / u64::from(mhz))
}

/// A frame queued exactly on a vblank waits the longest, a whole refresh, for the next one.
/// At the slowest refresh, the GPU finished, and the loop looking somewhat late, the frame
/// flips without an alarm: the clock's limits are not due before the look.
#[test]
fn a_finished_frame_at_the_slowest_refresh_flips_before_it_is_late() {
    let refresh = refresh(MIN_REFRESH_MHZ);
    let mut clock = VblankClock::new(refresh, FLIP_LIMITS);
    let mut vblanks = SyntheticVblanks::new(ORIGIN, refresh);
    let queued = ORIGIN.checked_add(refresh * 3).expect("a time");
    let point = GpuPoint::new(1);

    let render = clock.handle(ClockEvent::Poll, queued);
    assert!(render.render.is_some(), "the first frame is drawn");
    vblanks.queued(point, queued);
    let actions = clock.handle(ClockEvent::Presented(PresentOutcome::Queued), queued);
    let due = vblanks.due().expect("the frame waits for a vblank");
    let look = due.checked_add(LOOK_LATENCY).expect("a time");

    assert_eq!(due, queued.checked_add(refresh).expect("a time"));
    let timer = actions.timer.expect("the pending flip's limit");
    assert!(
        timer > look,
        "the flip is late at {timer:?}, before the loop looks at {look:?}"
    );
    let flip = vblanks.look(look, point).expect("the frame flips");
    assert_eq!(flip.vblank.at, due);
    let seen = clock.handle(
        ClockEvent::Shown {
            at: flip.vblank.at,
            refresh: None,
        },
        look,
    );
    assert_eq!(seen.alarm, None);
    let done = clock.handle(ClockEvent::FrameDone, look);
    assert_eq!(done.alarm, None);
    assert_eq!(done.timer, None, "no flip is watched any more");
}
