// SPDX-License-Identifier: GPL-3.0-or-later
//! One event-loop timer kept at the latest requested deadline.

use calloop::timer::{TimeoutAction, Timer};
use calloop::{LoopHandle, RegistrationToken};
use koke_time::MonoTime;

/// One event-loop timer kept at the latest requested deadline (none or one).
pub(crate) struct DeadlineTimer<D> {
    handle: LoopHandle<'static, D>,
    armed: Option<(RegistrationToken, MonoTime)>,
    fire: fn(&mut D),
}

impl<D: 'static> DeadlineTimer<D> {
    /// A disarmed timer that calls `fire` when a deadline passes.
    pub(crate) fn new(handle: LoopHandle<'static, D>, fire: fn(&mut D)) -> Self {
        Self {
            handle,
            armed: None,
            fire,
        }
    }

    /// Arms the timer at `deadline` (replacing an armed one), or disarms it for `None`. The
    /// same deadline keeps the armed timer; one at or before `now` fires on the next
    /// dispatch. On an error the timer is disarmed.
    pub(crate) fn set(
        &mut self,
        deadline: Option<MonoTime>,
        now: MonoTime,
    ) -> Result<(), calloop::Error> {
        if self.armed.map(|(_, at)| at) == deadline {
            return Ok(());
        }
        if let Some((token, _)) = self.armed.take() {
            self.handle.remove(token);
        }
        let Some(deadline) = deadline else {
            return Ok(());
        };
        let fire = self.fire;
        let delay = deadline.saturating_duration_since(now);
        let token = self
            .handle
            .insert_source(Timer::from_duration(delay), move |_, _, data| {
                fire(data);
                TimeoutAction::Drop
            })
            .map_err(|e| e.error)?;
        self.armed = Some((token, deadline));
        Ok(())
    }

    /// The armed deadline passed and its timer source is gone: `fire` calls this first,
    /// since the timer's callback only gets `&mut D`.
    pub(crate) fn fired(&mut self) {
        self.armed = None;
    }

    /// Whether a deadline is armed.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn is_armed(&self) -> bool {
        self.armed.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use calloop::EventLoop;
    use koke_time::{Clock, MonoTime};

    use super::DeadlineTimer;
    use crate::app::clock::MonotonicClock;

    /// Loop data with a timer that counts its firings.
    struct Timed {
        timer: DeadlineTimer<Timed>,
        fired: u32,
    }

    fn timed() -> (EventLoop<'static, Timed>, Timed) {
        let event_loop = EventLoop::try_new().expect("an event loop");
        let timer = DeadlineTimer::new(event_loop.handle(), |data: &mut Timed| {
            data.timer.fired();
            data.fired += 1;
        });
        (event_loop, Timed { timer, fired: 0 })
    }

    fn later(now: MonoTime, d: Duration) -> MonoTime {
        now.checked_add(d).expect("no overflow")
    }

    fn deadline(data: &Timed) -> Option<MonoTime> {
        data.timer.armed.map(|(_, at)| at)
    }

    #[test]
    fn setting_a_deadline_replaces_the_timer() {
        let (mut event_loop, mut data) = timed();
        let now = MonotonicClock.now();
        data.timer
            .set(Some(later(now, Duration::from_millis(1))), now)
            .expect("armed");
        let far = later(now, Duration::from_secs(60));
        data.timer.set(Some(far), now).expect("armed");
        event_loop
            .dispatch(Some(Duration::from_millis(50)), &mut data)
            .expect("a dispatch");
        assert_eq!(data.fired, 0, "the first deadline was replaced");
        assert_eq!(deadline(&data), Some(far));

        let token = data.timer.armed.map(|(token, _)| token);
        data.timer.set(Some(far), now).expect("armed");
        assert_eq!(
            data.timer.armed.map(|(token, _)| token),
            token,
            "the same deadline keeps its timer"
        );

        let now = MonotonicClock.now();
        let soon = later(now, Duration::from_millis(2));
        data.timer.set(Some(soon), now).expect("armed");
        for _ in 0..100 {
            if data.fired > 0 {
                break;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(20)), &mut data)
                .expect("a dispatch");
        }
        assert_eq!(data.fired, 1, "the latest deadline fires");
        assert!(MonotonicClock.now() >= soon);
        assert_eq!(deadline(&data), None, "a fired timer is disarmed");
        event_loop
            .dispatch(Some(Duration::from_millis(20)), &mut data)
            .expect("a dispatch");
        assert_eq!(data.fired, 1, "once");
    }

    #[test]
    fn none_removes_the_timer() {
        let (mut event_loop, mut data) = timed();
        let now = MonotonicClock.now();
        data.timer
            .set(Some(later(now, Duration::from_millis(1))), now)
            .expect("armed");
        data.timer.set(None, now).expect("disarmed");
        assert_eq!(deadline(&data), None);
        event_loop
            .dispatch(Some(Duration::from_millis(50)), &mut data)
            .expect("a dispatch");
        assert_eq!(data.fired, 0);
    }

    /// A deadline that has already passed (the pacing's flip deadline after a pause that
    /// waited to be dispatched) fires on the next dispatch, without waiting for anything.
    #[test]
    fn a_passed_deadline_fires_at_once() {
        let (mut event_loop, mut data) = timed();
        let now = MonotonicClock.now();
        let passed = MonoTime::from_since_origin(
            now.since_origin()
                .checked_sub(Duration::from_secs(1))
                .expect("the clock runs for more than 1 s"),
        );

        data.timer.set(Some(passed), now).expect("armed");
        let before = MonotonicClock.now();
        event_loop
            .dispatch(Some(Duration::from_secs(5)), &mut data)
            .expect("a dispatch");

        assert_eq!(data.fired, 1);
        assert!(
            MonotonicClock.now().saturating_duration_since(before) < Duration::from_secs(1),
            "it did not wait"
        );
        assert_eq!(deadline(&data), None);
    }
}
