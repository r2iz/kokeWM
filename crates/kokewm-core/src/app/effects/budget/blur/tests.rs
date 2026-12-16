// SPDX-License-Identifier: GPL-3.0-or-later
//! The blur's watch (m6-plan 5 U8's L2 rows: the drop and the return with a slow blur
//! injected, Probe's return, and the CP-M6-1 note's case (6)).

use std::time::Duration;

use koke_render::{FrameTimes, PassTimes};
use koke_time::MonoTime;

use super::{
    BlurChange, BlurGuard, BlurState, COOLING, FallbackReason, MAX_COOLING, MIN_OVERRUNS,
    OVERRUN_FOR, PROBE_FOR, PROBE_SUBMISSIONS,
};
use crate::app::effects::budget::PassKind;
use crate::input::OutputId;

const ONE: OutputId = OutputId(1);
const TWO: OutputId = OutputId(2);
/// A 60 Hz output's frame interval, rounded.
const FRAME: Duration = Duration::from_millis(16);

/// Times whose blur passes took `us` microseconds.
fn blur(us: u64) -> FrameTimes {
    FrameTimes::Measured(PassTimes {
        blur: Some(Duration::from_micros(us)),
        ..PassTimes::default()
    })
}

/// Times of a frame that ran no blur pass (its glasses drew kept blurs).
fn kept() -> FrameTimes {
    FrameTimes::Measured(PassTimes::default())
}

const SLOW: u64 = 1_400;
const FAST: u64 = 600;

/// Draws frames of an output one interval apart, asking the guard first.
struct Feed {
    guard: BlurGuard,
    now: MonoTime,
    changes: Vec<BlurChange>,
}

impl Feed {
    fn new() -> Self {
        Self {
            guard: BlurGuard::default(),
            now: MonoTime::from_since_origin(Duration::from_secs(100)),
            changes: Vec::new(),
        }
    }

    /// One frame of `output` at the current time: whether it blurred; it then settles with
    /// `times` if it blurred, and with `kept()` (no blur pass) if not.
    fn frame(&mut self, output: OutputId, times: FrameTimes) -> bool {
        let blurs = self.guard.blurs(output, self.now);
        let times = if blurs { times } else { kept() };
        self.changes
            .extend(self.guard.settled(output, self.now, times));
        self.now = self.now.checked_add(FRAME).unwrap();
        blurs
    }

    fn frames(&mut self, n: usize, times: FrameTimes) -> usize {
        (0..n).filter(|_| self.frame(ONE, times)).count()
    }

    fn wait(&mut self, d: Duration) {
        self.now = self.now.checked_add(d).unwrap();
    }

    /// Frames of `times` until the blur falls back; how many.
    fn until_fallback(&mut self, times: FrameTimes) -> usize {
        for n in 1..1000 {
            self.frame(ONE, times);
            if matches!(self.guard.state(ONE), BlurState::Fallback { .. }) {
                return n;
            }
        }
        panic!("no fallback: {:?}", self.changes);
    }
}

fn frames_for(d: Duration) -> usize {
    (d.as_millis() / FRAME.as_millis()) as usize
}

/// The blur's kind: watched per output against 1 ms, named for kokectl, and not one whose
/// overruns send effects back (the guard watches it).
#[test]
fn the_blur_kind_is_watched_per_output_against_a_millisecond() {
    assert_eq!(PassKind::Blur.budget(), Duration::from_millis(1));
    assert!(PassKind::Blur.per_output());
    assert_eq!(PassKind::Blur.name(), "blur");
    assert!(!PassKind::ALL.contains(&PassKind::Blur));
    let times = PassTimes {
        blur: Some(Duration::from_micros(5)),
        ..PassTimes::default()
    };
    assert_eq!(PassKind::Blur.time(&times), Some(Duration::from_micros(5)));
}

/// L2, the drop: a slow blur injected falls back once every measured frame overran for two
/// seconds; its glasses then draw their tint alone; within the budget it stays enabled.
#[test]
fn a_slow_blur_falls_back_after_two_seconds_of_overruns() {
    let mut f = Feed::new();
    assert_eq!(
        f.frames(frames_for(Duration::from_secs(5)), blur(FAST)),
        312
    );
    assert_eq!(f.guard.state(ONE), BlurState::Enabled);
    let n = f.until_fallback(blur(SLOW));
    assert_eq!(n, frames_for(OVERRUN_FOR) + 1, "two seconds of overruns");
    let [
        BlurChange::FellBack {
            output,
            reason,
            cooling,
            frames,
            over,
        },
    ] = &f.changes[..]
    else {
        panic!("{:?}", f.changes);
    };
    assert_eq!(
        (*output, *reason, *cooling),
        (ONE, FallbackReason::Overrun, COOLING)
    );
    assert!(*frames >= MIN_OVERRUNS && frames == over, "{frames} {over}");
    assert_eq!(f.frames(10, blur(SLOW)), 0, "the tint alone");
    assert_eq!(f.guard.state(TWO), BlurState::Enabled, "per output");
    assert!(f.frame(TWO, blur(FAST)));
}

/// One frame within the budget breaks the run; so does a gap between measured frames; a
/// frame without a blur pass neither breaks nor extends it (it is no measurement).
#[test]
fn a_run_is_broken_by_a_frame_within_budget_or_a_gap() {
    let mut f = Feed::new();
    let half = frames_for(OVERRUN_FOR) / 2 + 5;
    f.frames(half, blur(SLOW));
    f.frame(ONE, blur(FAST));
    f.frames(half, blur(SLOW));
    assert_eq!(
        f.guard.state(ONE),
        BlurState::Enabled,
        "the run started again"
    );
    f.wait(Duration::from_millis(400));
    f.frames(half, blur(SLOW));
    assert_eq!(f.guard.state(ONE), BlurState::Enabled, "the gap cut it");
    let mut g = Feed::new();
    for _ in 0..frames_for(OVERRUN_FOR) {
        g.frame(ONE, blur(SLOW));
        g.frame(ONE, kept());
    }
    assert!(
        matches!(g.guard.state(ONE), BlurState::Fallback { .. }),
        "kept frames do not break it"
    );
    let mut h = Feed::new();
    for _ in 0..(frames_for(OVERRUN_FOR) * 2) {
        h.frame(ONE, kept());
    }
    assert_eq!(
        h.guard.state(ONE),
        BlurState::Enabled,
        "no measurement is no overrun"
    );
}

/// Times still pending or unknown are no measurement either.
#[test]
fn pending_and_unknown_times_are_no_measurement() {
    let mut f = Feed::new();
    for _ in 0..(frames_for(OVERRUN_FOR) * 2) {
        f.frame(ONE, FrameTimes::Pending);
        f.frame(ONE, FrameTimes::Unknown);
    }
    assert_eq!(f.guard.state(ONE), BlurState::Enabled);
}

/// L2, the return and Probe's: after the cooling, the first frame drawn probes (the guard
/// asks for no frame of its own: a quiet output probes when it next draws); a probe within
/// the budget restores the blur, one that overruns falls back with the cooling doubled, up
/// to 80 seconds; a restored blur cools from 10 seconds again.
#[test]
fn a_probe_restores_or_doubles_the_cooling() {
    let mut f = Feed::new();
    f.until_fallback(blur(SLOW));
    let BlurState::Fallback { until, .. } = f.guard.state(ONE) else {
        panic!("fell back");
    };
    f.wait(until.saturating_duration_since(f.now) + Duration::from_secs(30));
    assert!(
        matches!(f.guard.state(ONE), BlurState::Fallback { .. }),
        "no frame, no probe"
    );
    let mut coolings = Vec::new();
    for _ in 0..5 {
        assert!(
            f.frame(ONE, blur(SLOW)),
            "the first frame after the cooling probes"
        );
        assert!(matches!(f.guard.state(ONE), BlurState::Probe { .. }));
        f.frames(PROBE_SUBMISSIONS - 1, blur(SLOW));
        let BlurState::Fallback { until, reason } = f.guard.state(ONE) else {
            panic!("{:?}", f.guard.state(ONE));
        };
        assert_eq!(reason, FallbackReason::Probe);
        coolings.push(until.saturating_duration_since(f.now) + FRAME);
        f.wait(until.saturating_duration_since(f.now));
    }
    let secs: Vec<u64> = coolings.iter().map(|d| d.as_secs()).collect();
    assert_eq!(secs, [20, 40, 80, 80, 80], "{coolings:?}");
    assert_eq!(f.guard.cooling(ONE), MAX_COOLING);
    f.changes.clear();
    assert!(f.frame(ONE, blur(FAST)));
    f.frames(PROBE_SUBMISSIONS - 1, blur(FAST));
    assert_eq!(f.guard.state(ONE), BlurState::Enabled);
    assert!(
        matches!(
            f.changes[..],
            [BlurChange::Restored {
                output: ONE,
                frames: 24,
                over: 0
            }]
        ),
        "{:?}",
        f.changes
    );
    assert_eq!(f.guard.cooling(ONE), COOLING);
}

/// Case (6): a probe's frames that drew kept blurs (no blur pass) are no measurement, not a
/// time of 0: they neither end the probe nor count within the budget. A probe ends after
/// two seconds once it measured a frame, by half of what it measured.
#[test]
fn a_probe_counts_no_frame_without_a_blur_pass() {
    let mut f = Feed::new();
    f.until_fallback(blur(SLOW));
    let BlurState::Fallback { until, .. } = f.guard.state(ONE) else {
        panic!("fell back");
    };
    f.wait(until.saturating_duration_since(f.now));
    f.frame(ONE, kept());
    for _ in 0..(frames_for(PROBE_FOR) * 2) {
        f.frame(ONE, kept());
    }
    assert!(
        matches!(f.guard.state(ONE), BlurState::Probe { .. }),
        "nothing measured yet"
    );
    f.frame(ONE, blur(SLOW));
    f.frame(ONE, blur(FAST));
    f.frame(ONE, blur(SLOW));
    assert!(
        matches!(
            f.guard.state(ONE),
            BlurState::Fallback {
                reason: FallbackReason::Probe,
                ..
            }
        ),
        "{:?}",
        f.guard.state(ONE)
    );
}

/// A failed allocation of the blur's images falls back at once, with the cooling as it is.
#[test]
fn a_failed_allocation_falls_back() {
    let mut f = Feed::new();
    let change = f.guard.allocation_failed(TWO, f.now);
    assert!(
        matches!(
            change,
            BlurChange::FellBack {
                output: TWO,
                reason: FallbackReason::Allocation,
                cooling: COOLING,
                ..
            }
        ),
        "{change:?}"
    );
    assert!(!f.frame(TWO, blur(FAST)));
    assert!(f.frame(ONE, blur(FAST)));
}

/// A device rebuild and an output's new mode start the run again; a gone output is
/// forgotten.
#[test]
fn a_rebuild_or_a_new_mode_starts_the_run_again() {
    let mut f = Feed::new();
    let most = frames_for(OVERRUN_FOR) - 10;
    f.frames(most, blur(SLOW));
    f.guard.generation_changed();
    f.frames(most, blur(SLOW));
    assert_eq!(f.guard.state(ONE), BlurState::Enabled, "the rebuild cut it");
    f.guard.output_changed(ONE);
    f.frames(most, blur(SLOW));
    assert_eq!(
        f.guard.state(ONE),
        BlurState::Enabled,
        "the new mode cut it"
    );
    f.frames(20, blur(SLOW));
    assert!(matches!(f.guard.state(ONE), BlurState::Fallback { .. }));
    f.guard.output_gone(ONE);
    assert_eq!(f.guard.state(ONE), BlurState::Enabled);
}
