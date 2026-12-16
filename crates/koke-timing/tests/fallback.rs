// SPDX-License-Identifier: GPL-3.0-or-later
//! `FallbackTimer` and `callback_due`: the frame callbacks and barriers that no output's
//! frames answer (M2 plan 4.5).

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::ClockEvent::{self, *};
use koke_timing::{
    BufferlessCommit, ClockActions, FALLBACK_INTERVAL, FallbackTimer, FrameClock, PresentOutcome,
    callback_due,
};
use proptest::prelude::*;

const NOTHING: ClockActions = ClockActions {
    render: None,
    send_client_frames: false,
    bufferless_commit: BufferlessCommit::None,
    timer: None,
    alarm: None,
    diagnostics: Vec::new(),
};

fn ms(n: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(n))
}

fn wait_until(t: MonoTime) -> ClockActions {
    ClockActions {
        timer: Some(t),
        ..NOTHING
    }
}

fn client_frames() -> ClockActions {
    ClockActions {
        send_client_frames: true,
        ..NOTHING
    }
}

/// Every event but a wait.
fn other_events() -> [ClockEvent; 13] {
    [
        Damage,
        Presented(PresentOutcome::Queued),
        Presented(PresentOutcome::Unchanged { ack: Some(3) }),
        Presented(PresentOutcome::Exhausted),
        Presented(PresentOutcome::Failed),
        FrameDone,
        Timer,
        Poll,
        Configure,
        Visibility(false),
        Pause,
        Resume { flip_pending: true },
        Shown {
            at: ms(7),
            refresh: Some(Duration::from_millis(16)),
        },
    ]
}

#[test]
fn the_fallback_ticks_about_once_per_second() {
    assert_eq!(FALLBACK_INTERVAL, Duration::from_secs(1));
    assert_eq!(
        FallbackTimer::default().handle(FrameRequested, ms(0)),
        client_frames()
    );
}

#[test]
fn an_idle_fallback_does_nothing() {
    let mut f = FallbackTimer::new(Duration::from_secs(1));
    for (i, ev) in other_events().into_iter().enumerate() {
        assert_eq!(f.handle(ev, ms(10 * i as u64)), NOTHING, "{ev:?}");
    }
    assert!(!f.has_work());
}

#[test]
fn the_first_wait_is_answered_at_once_and_the_next_one_interval_after_it() {
    let mut f = FallbackTimer::new(Duration::from_secs(1));
    assert_eq!(f.handle(FrameRequested, ms(100)), client_frames());
    assert!(!f.has_work());
    assert_eq!(f.handle(FrameRequested, ms(150)), wait_until(ms(1100)));
    assert!(f.has_work());
    assert_eq!(
        f.handle(FrameRequested, ms(600)),
        wait_until(ms(1100)),
        "later waits do not push the tick back"
    );
    assert_eq!(f.handle(Timer, ms(1099)), wait_until(ms(1100)));
    assert_eq!(f.handle(Timer, ms(1100)), client_frames());
    assert_eq!(f.handle(Timer, ms(2100)), NOTHING, "nothing waits");
    assert_eq!(
        f.handle(FrameRequested, ms(5000)),
        client_frames(),
        "a wait after a quiet interval is answered at once"
    );
}

#[test]
fn a_wait_is_answered_at_any_event_once_the_tick_is_due() {
    for ev in other_events() {
        let mut f = FallbackTimer::new(Duration::from_secs(1));
        assert_eq!(f.handle(FrameRequested, ms(0)), client_frames());
        assert_eq!(f.handle(FrameRequested, ms(10)), wait_until(ms(1000)));
        assert_eq!(f.handle(ev, ms(500)), wait_until(ms(1000)), "{ev:?}");
        assert_eq!(f.handle(ev, ms(1200)), client_frames(), "{ev:?}");
    }
}

#[test]
fn a_late_tick_counts_the_next_interval_from_itself() {
    let mut f = FallbackTimer::new(Duration::from_secs(1));
    assert_eq!(f.handle(FrameRequested, ms(0)), client_frames());
    assert_eq!(f.handle(FrameRequested, ms(10)), wait_until(ms(1000)));
    // The loop was busy: the timer fires at 1500 ms.
    assert_eq!(f.handle(Timer, ms(1500)), client_frames());
    assert_eq!(f.handle(FrameRequested, ms(1510)), wait_until(ms(2500)));
}

#[test]
fn a_zero_interval_answers_every_wait_at_once() {
    let mut f = FallbackTimer::new(Duration::ZERO);
    for t in [0, 0, 1, 1, 5] {
        assert_eq!(f.handle(FrameRequested, ms(t)), client_frames());
    }
}

/// A hidden client that asks for the next frame callback as soon as it gets one.
#[test]
fn an_invisible_surface_is_answered_about_once_per_second() {
    let mut f = FallbackTimer::default();
    let mut answered = Vec::new();
    let mut now = ms(0);
    let mut actions = f.handle(FrameRequested, now);
    while now <= ms(10_000) {
        if actions.send_client_frames {
            answered.push(now);
            actions = f.handle(FrameRequested, now);
            assert!(!actions.send_client_frames, "two answers at {now:?}");
            continue;
        }
        now = actions.timer.expect("a wait sets a timer");
        actions = f.handle(Timer, now);
    }
    assert_eq!(answered.len(), 11, "{answered:?}");
    for pair in answered.windows(2) {
        assert_eq!(
            pair[1].saturating_duration_since(pair[0]),
            FALLBACK_INTERVAL
        );
    }
}

#[test]
fn an_invisible_surface_is_due_a_little_under_the_interval_after_its_last_callback() {
    let refresh = Duration::from_millis(16);
    assert_eq!(
        callback_due(ms(100), false, refresh, ms(500)),
        Some(ms(1095))
    );
    assert_eq!(
        callback_due(ms(100), false, refresh, ms(5000)),
        Some(ms(5000)),
        "due already: now"
    );
}

/// The beat of two 1 s rules: a surface answered just after a tick (by an output it then
/// left) is due again at the next tick, not the one after.
#[test]
fn a_surface_answered_just_after_a_tick_is_due_at_the_next() {
    let refresh = Duration::from_millis(16);
    let mut f = FallbackTimer::default();
    assert_eq!(f.handle(FrameRequested, ms(1000)), client_frames());
    let last = ms(1004);
    assert_eq!(f.handle(FrameRequested, ms(1004)), wait_until(ms(2000)));
    assert_eq!(f.handle(Timer, ms(2000)), client_frames());
    let due = callback_due(last, false, refresh, ms(2000)).unwrap();
    assert!(due <= ms(2000), "{due:?}");
}

/// 60 Hz frames, each up to 3 ms early or late, answer a visible surface every time, and
/// a second answer within the same refresh is not due.
#[test]
fn a_visible_surface_is_due_once_per_refresh_of_its_primary_output() {
    let refresh = Duration::from_micros(16_667);
    let mut last = ms(0);
    for (n, jitter) in (1..=60).zip([-3i64, 2, 0, 3, -1].into_iter().cycle()) {
        let frame =
            MonoTime::from_since_origin(Duration::from_micros((n * 16_667 + jitter * 1000) as u64));
        let due = callback_due(last, true, refresh, frame).unwrap();
        assert_eq!(due, frame, "frame {n}");
        last = frame;
    }
    let again = last.checked_add(Duration::from_millis(2)).unwrap();
    assert_eq!(
        callback_due(last, true, refresh, again),
        last.checked_add(refresh / 2)
    );
}

#[test]
fn a_callback_past_the_end_of_time_is_never_due() {
    let end = MonoTime::from_since_origin(Duration::MAX);
    assert_eq!(callback_due(end, false, Duration::ZERO, end), None);
    assert_eq!(
        callback_due(end, true, Duration::from_millis(16), end),
        None
    );
}

/// The fallback renders nothing, so it has no frame to target (ADR-006 decision 3): not at
/// a tick, nor at any other event.
#[test]
fn the_fallback_never_targets() {
    let mut f = FallbackTimer::new(Duration::from_secs(1));
    let mut now = 0;
    for ev in [FrameRequested, FrameRequested]
        .into_iter()
        .chain(other_events())
        .chain([FrameRequested, Timer])
    {
        now += 400;
        assert_eq!(f.handle(ev, ms(now)).render, None, "{ev:?}");
    }
}

#[test]
fn shown_is_a_poll_to_the_fallback() {
    let shown = Shown {
        at: ms(990),
        refresh: None,
    };
    for at in [500, 1000] {
        let mut told = FallbackTimer::new(Duration::from_secs(1));
        let mut polled = FallbackTimer::new(Duration::from_secs(1));
        for f in [&mut told, &mut polled] {
            f.handle(FrameRequested, ms(0));
            f.handle(FrameRequested, ms(10));
        }
        assert_eq!(told.handle(shown, ms(at)), polled.handle(Poll, ms(at)));
    }
}

#[derive(Clone, Debug)]
enum Op {
    Wait,
    Other(usize),
    /// Time passes; the timer fires at its deadline.
    Advance(u64),
    /// Time passes while the loop is busy: a timer that falls due fires late.
    Stall(u64),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => Just(Op::Wait),
        1 => (0..13usize).prop_map(Op::Other),
        3 => (1u64..1500).prop_map(Op::Advance),
        1 => (1u64..1500).prop_map(Op::Stall),
    ]
}

/// The fallback inside an app that obeys every decision.
struct World {
    fallback: FallbackTimer,
    interval: Duration,
    now: MonoTime,
    timer: Option<MonoTime>,
    waiting: bool,
    /// When a wait started that is not answered yet.
    waiting_since: Option<MonoTime>,
    last_answer: Option<MonoTime>,
}

impl World {
    fn apply(&mut self, op: &Op) -> Result<(), TestCaseError> {
        match *op {
            Op::Wait => {
                self.waiting = true;
                self.waiting_since.get_or_insert(self.now);
                let a = self.fallback.handle(FrameRequested, self.now);
                self.act(a)?;
            }
            Op::Other(i) => {
                let a = self.fallback.handle(other_events()[i], self.now);
                self.act(a)?;
            }
            Op::Advance(by) => self.advance(Duration::from_millis(by))?,
            Op::Stall(by) => self.now = self.now.checked_add(Duration::from_millis(by)).unwrap(),
        }
        Ok(())
    }

    fn advance(&mut self, by: Duration) -> Result<(), TestCaseError> {
        let until = self.now.checked_add(by).unwrap();
        while let Some(t) = self.timer.filter(|&t| t <= until) {
            self.now = self.now.max(t);
            self.timer = None;
            let a = self.fallback.handle(Timer, self.now);
            self.act(a)?;
        }
        self.now = until;
        Ok(())
    }

    fn act(&mut self, a: ClockActions) -> Result<(), TestCaseError> {
        prop_assert!(
            a.render.is_none()
                && a.bufferless_commit == BufferlessCommit::None
                && a.alarm.is_none()
                && a.diagnostics.is_empty(),
            "the fallback only answers: {:?}",
            a
        );
        prop_assert!(
            a.timer.is_none_or(|t| t > self.now),
            "a decision at {:?} arms an already due timer: {:?}",
            self.now,
            a
        );
        if a.send_client_frames {
            prop_assert!(self.waiting, "answers while nothing waits");
            if let Some(last) = self.last_answer {
                prop_assert!(
                    self.now.saturating_duration_since(last) >= self.interval,
                    "answers at {:?} and {:?}",
                    last,
                    self.now
                );
            }
            self.last_answer = Some(self.now);
            self.waiting = false;
            self.waiting_since = None;
        }
        prop_assert_eq!(
            self.waiting,
            a.timer.is_some(),
            "a timer while waiting only"
        );
        prop_assert_eq!(self.waiting, self.fallback.has_work());
        if let (Some(since), Some(t)) = (self.waiting_since, a.timer) {
            let latest = since
                .max(self.last_answer.unwrap())
                .checked_add(self.interval);
            prop_assert!(
                Some(t) <= latest,
                "a wait since {:?} is answered at {:?}",
                since,
                t
            );
        }
        self.timer = a.timer;
        Ok(())
    }
}

proptest! {
    #[test]
    fn fallback_invariants_hold(
        interval in prop_oneof![Just(FALLBACK_INTERVAL), (0u64..2000).prop_map(Duration::from_millis)],
        ops in prop::collection::vec(op(), 1..80),
    ) {
        let mut world = World {
            fallback: FallbackTimer::new(interval),
            interval,
            now: MonoTime::ORIGIN,
            timer: None,
            waiting: false,
            waiting_since: None,
            last_answer: None,
        };
        for op in &ops {
            world.apply(op)?;
        }
        world.advance(interval.saturating_add(Duration::from_millis(1)))?;
        prop_assert!(!world.waiting, "a wait is never answered");
        prop_assert!(world.timer.is_none(), "a timer is left when idle");
    }
}
