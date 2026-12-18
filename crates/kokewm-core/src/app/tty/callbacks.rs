// SPDX-License-Identifier: GPL-3.0-or-later
//! Frame callback pacing after a TTY flip.

use super::{ClockActions, ClockEvent, FramePace, MonoTime, State};
use crate::input::OutputId;
use koke_timing::{FrameClock, VblankClock};

/// The last accepted flip remains the pacing reference across timer dispatches.
#[derive(Default)]
pub(super) struct Pacing {
    last_async: bool,
}

impl Pacing {
    pub(super) fn completed(
        &mut self,
        clock: &mut VblankClock,
        async_flip: bool,
        shown: MonoTime,
        now: MonoTime,
    ) -> ClockActions {
        self.last_async = async_flip;
        match crate::app::immediate::completion(clock.grid(), async_flip, shown) {
            ClockEvent::Shown { at, .. } => clock.complete_flip(at, now),
            _ => clock.handle(ClockEvent::FrameDone, now),
        }
    }

    pub(super) fn answer(
        &self,
        state: &mut State,
        clock: &mut VblankClock,
        id: OutputId,
        now: MonoTime,
        mut pace: FramePace,
    ) -> Option<ClockActions> {
        if self.last_async && matches!(clock.grid(), koke_timing::Grid::Variable { .. }) {
            // Receipt of an async flip is not a physical refresh. A synchronized
            // flip could still scan out before the estimated render target.
            pace.next_flip = Some(now);
        }
        let wait = state.answer_output_frame(id, now, pace)?;
        Some(
            if self.last_async
                && let Some(at) = wait.retry_at
            {
                clock.request_frame_by(now, at)
            } else {
                clock.handle(ClockEvent::FrameRequested, now)
            },
        )
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use super::*;
    use crate::app::clock::MonotonicClock;
    use crate::testkit::{client::ShmContents, fixture::Fixture};
    use koke_time::Clock;
    use koke_timing::PresentOutcome;
    use std::time::Duration;

    const REFRESH: Duration = Duration::from_millis(16);

    fn pace(now: MonoTime) -> FramePace {
        FramePace {
            refresh: Some(REFRESH),
            next_flip: now.checked_add(REFRESH),
        }
    }

    #[test]
    fn prediction_and_submission_require_the_same_applied_buffer_permission() {
        use crate::app::immediate::Immediate;
        use crate::config::VrrImmediatePolicy::Never;
        use wayland_protocols::wp::tearing_control::v1::client::wp_tearing_control_v1::PresentationHint;
        let mut f = Fixture::new().unwrap();
        let mut c = f.connect().unwrap();
        let top = f.map_toplevel(&mut c).unwrap();
        let source = f
            .state()
            .windows()
            .iter()
            .next()
            .unwrap()
            .1
            .window()
            .toplevel()
            .unwrap()
            .wl_surface()
            .clone();
        let mut immediate = Immediate::default();
        let grid = VblankClock::new(REFRESH, super::super::FLIP_LIMITS).grid();
        let now = MonotonicClock.now();
        let mut check = |expected| {
            assert_eq!(immediate.due(grid, Never, now, |_| false), expected);
            assert_eq!(
                immediate
                    .observe(Some(&source), grid, Never, now, |_| false)
                    .is_some(),
                expected
            );
        };
        check(false);
        c.attach_shm(top, ShmContents::Zero).unwrap();
        let control = c.request_async(top);
        c.commit(top).unwrap();
        f.roundtrip(&mut c).unwrap();
        check(false);
        c.attach_shm(top, ShmContents::Zero).unwrap();
        control.set_presentation_hint(PresentationHint::Vsync);
        c.commit(top).unwrap();
        f.roundtrip(&mut c).unwrap();
        check(false);
        control.set_presentation_hint(PresentationHint::Async);
        c.attach_shm(top, ShmContents::Zero).unwrap();
        f.roundtrip(&mut c).unwrap();
        check(true);
        check(false);
    }

    #[test]
    fn vrr_async_target_cannot_release_a_commit_before_an_earlier_ordinary_scan() {
        for (deadline, sync_at_eight) in [
            (12, false),
            (12, true),
            (7, false),
            (29, false),
            (120, false),
        ] {
            let mut f = Fixture::new().unwrap();
            let id = f.output_id();
            let mut c = f.connect().unwrap();
            let top = f.map_toplevel(&mut c).unwrap();
            c.create_commit_timer(top).unwrap();
            let old = c.shm_buffer(top).unwrap();
            let t = MonotonicClock
                .now()
                .checked_add(Duration::from_secs(1))
                .unwrap();
            let at = |ms| t.checked_add(Duration::from_millis(ms)).unwrap();
            let shortest = Duration::from_millis(8);
            let mut clock = VblankClock::new(shortest, super::super::FLIP_LIMITS);
            clock.set_variable(Some(koke_timing::VariableRefresh {
                shortest,
                cursor_wait: None,
            }));
            let mut pacing = Pacing::default();
            let complete = |pacing: &mut Pacing, clock: &mut VblankClock, now, asynchronous| {
                clock.handle(ClockEvent::Presented(PresentOutcome::Queued), now);
                assert!(
                    pacing
                        .completed(clock, asynchronous, now, now)
                        .send_client_frames
                );
            };
            complete(&mut pacing, &mut clock, t, false);
            c.set_commit_timestamp(top, at(deadline).since_origin())
                .unwrap();
            c.attach_shm(top, ShmContents::Zero).unwrap();
            f.roundtrip(&mut c).unwrap();
            complete(&mut pacing, &mut clock, at(5), true);
            assert_eq!(clock.next_target(at(5)), at(13));
            let answer_at = |pacing: &Pacing, f: &mut Fixture, clock: &mut VblankClock, now| {
                let pace = FramePace {
                    refresh: Some(shortest),
                    next_flip: Some(clock.next_target(now)),
                };
                pacing.answer(f.state_mut(), clock, id, now, pace)
            };
            let retry = answer_at(&pacing, &mut f, &mut clock, at(5));
            f.roundtrip(&mut c).unwrap();
            assert!(
                !c.is_released(old),
                "the next physical scan could still be at 8 ms"
            );
            assert_eq!(
                retry.unwrap().timer,
                Some(at(deadline)),
                "idle until the actual deadline"
            );
            if deadline == 29 {
                let anchor = clock.last_fresh_anchor();
                clock.handle_repeat_presented(PresentOutcome::Queued, at(15));
                assert_eq!(
                    clock.handle(ClockEvent::FrameRequested, at(16)).timer,
                    Some(at(24))
                );
                let done = clock.complete_flip(at(24), at(24));
                assert!(done.send_client_frames);
                assert_eq!(clock.last_fresh_anchor(), anchor);
                let retry = answer_at(&pacing, &mut f, &mut clock, at(24)).unwrap();
                assert_eq!(retry.timer, Some(at(29)));
                f.roundtrip(&mut c).unwrap();
                assert!(
                    !c.is_released(old),
                    "a repeat must not clear the async timed guard"
                );
            }
            let release = if sync_at_eight {
                complete(&mut pacing, &mut clock, at(8), false);
                at(8)
            } else {
                assert!(
                    clock
                        .handle(ClockEvent::Timer, at(deadline))
                        .send_client_frames
                );
                at(deadline)
            };
            assert!(answer_at(&pacing, &mut f, &mut clock, release).is_none());
            f.roundtrip(&mut c).unwrap();
            assert!(
                c.is_released(old),
                "synchronized lookahead resumes on ordinary completion"
            );
            assert_eq!(f.state().immediate_blocked(id, release), sync_at_eight);
            assert!(clock.handle(ClockEvent::Poll, release).timer.is_none());
        }
    }

    #[test]
    fn callback_retry_after_async_vrr_keeps_the_timed_buffer_blocked() {
        let mut f = Fixture::new().unwrap();
        let id = f.output_id();
        let mut c = f.connect().unwrap();
        let top = f.map_toplevel(&mut c).unwrap();
        let old = c.shm_buffer(top).unwrap();
        c.create_commit_timer(top).unwrap();
        let t = MonotonicClock
            .now()
            .checked_add(Duration::from_secs(1))
            .unwrap();
        let at = |ms| t.checked_add(Duration::from_millis(ms)).unwrap();
        let shortest = Duration::from_millis(8);
        let mut clock = VblankClock::new(shortest, super::super::FLIP_LIMITS);
        clock.set_variable(Some(koke_timing::VariableRefresh {
            shortest,
            cursor_wait: None,
        }));
        let mut pacing = Pacing::default();
        let mut tick = |f: &mut Fixture, ms, flip| {
            let now = at(ms);
            let actions = if let Some(asynchronous) = flip {
                clock.handle(ClockEvent::Presented(PresentOutcome::Queued), now);
                pacing.completed(&mut clock, asynchronous, now, now)
            } else {
                clock.handle(ClockEvent::Timer, now)
            };
            assert!(actions.send_client_frames);
            let pace = FramePace {
                refresh: Some(shortest),
                next_flip: Some(clock.next_target(now)),
            };
            pacing
                .answer(f.state_mut(), &mut clock, id, now, pace)
                .and_then(|actions| actions.timer)
        };
        c.request_frame(top).unwrap();
        f.roundtrip(&mut c).unwrap();
        assert_eq!(tick(&mut f, 3, Some(false)), None);
        c.request_frame(top).unwrap();
        c.set_commit_timestamp(top, at(9).since_origin()).unwrap();
        c.attach_shm(top, ShmContents::Zero).unwrap();
        f.roundtrip(&mut c).unwrap();
        assert_eq!(tick(&mut f, 5, Some(true)), Some(at(7)));
        f.roundtrip(&mut c).unwrap();
        assert_eq!(c.frames_done(top), 1);
        assert_eq!(tick(&mut f, 7, None), Some(at(9)));
        f.roundtrip(&mut c).unwrap();
        assert_eq!(c.frames_done(top), 2);
        assert!(!c.is_released(old));
        assert_eq!(tick(&mut f, 9, None), None);
        f.roundtrip(&mut c).unwrap();
        assert!(
            c.is_released(old),
            "timer is independent of the half-refresh callback limit"
        );
        assert_eq!(c.frames_done(top), 2);
    }

    #[test]
    fn only_plain_frame_requests_can_wait_for_a_limited_scene() {
        let mut f = Fixture::new().unwrap();
        let id = f.output_id();
        let mut c = f.connect().unwrap();
        let top = f.map_toplevel(&mut c).unwrap();
        c.create_commit_timer(top).unwrap();
        f.roundtrip(&mut c).unwrap();
        f.state_mut().take_redraw();
        c.request_frame(top).unwrap();
        f.roundtrip(&mut c).unwrap();
        let plain = f.state_mut().take_redraw();
        assert!(plain.frame_callbacks.contains(&id));
        assert!(!plain.independent_callbacks.contains(&id));
        let deadline = MonotonicClock
            .now()
            .checked_add(Duration::from_secs(1))
            .unwrap();
        c.set_commit_timestamp(top, deadline.since_origin())
            .unwrap();
        c.attach_shm(top, ShmContents::Zero).unwrap();
        f.roundtrip(&mut c).unwrap();
        let timed = f.state_mut().take_redraw();
        assert!(timed.frame_callbacks.contains(&id));
        assert!(timed.independent_callbacks.contains(&id));
    }

    #[test]
    fn new_callbacks_preempt_a_distant_timed_commit() {
        let mut clock = VblankClock::new(REFRESH, super::super::FLIP_LIMITS);
        let t = MonotonicClock.now();
        let distant = t.checked_add(REFRESH * 10).unwrap();
        assert_eq!(clock.request_frame_by(t, distant).timer, Some(distant));
        let next = t.checked_add(REFRESH / 2).unwrap();
        assert_eq!(
            clock.handle(ClockEvent::FrameRequested, next).timer,
            next.checked_add(REFRESH)
        );
    }

    #[test]
    fn early_release_protects_the_whole_output_until_the_latest_deadline() {
        let mut f = Fixture::two_outputs().unwrap();
        let [left, right] = f.output_ids()[..] else {
            unreachable!()
        };
        let mut c = f.connect().unwrap();
        let top = f.map_toplevel(&mut c).unwrap();
        c.create_commit_timer(top).unwrap();
        let old = c.shm_buffer(top).unwrap();
        let t = MonotonicClock
            .now()
            .checked_add(Duration::from_secs(1))
            .unwrap();
        let first = t.checked_add(REFRESH / 2).unwrap();
        let last = t.checked_add(REFRESH * 3 / 4).unwrap();
        for deadline in [first, last] {
            c.set_commit_timestamp(top, deadline.since_origin())
                .unwrap();
            c.attach_shm(top, ShmContents::Zero).unwrap();
        }
        f.roundtrip(&mut c).unwrap();
        assert!(!c.is_released(old));
        let mut clock = VblankClock::new(REFRESH, super::super::FLIP_LIMITS);
        assert!(
            Pacing::default()
                .answer(f.state_mut(), &mut clock, left, t, pace(t))
                .is_none()
        );
        f.roundtrip(&mut c).unwrap();
        assert!(
            c.is_released(old),
            "normal pacing still releases content in advance"
        );
        assert!(f.state().immediate_blocked(left, first));
        assert!(!f.state().immediate_blocked(right, t));
        assert!(!f.state().immediate_blocked(left, last));
    }

    #[test]
    fn a_pending_flip_takes_over_an_early_retry_without_a_second_answer() {
        let mut clock = VblankClock::new(REFRESH, super::super::FLIP_LIMITS);
        let t = MonotonicClock.now();
        let due = t.checked_add(REFRESH / 2).unwrap();
        assert_eq!(clock.request_frame_by(t, due).timer, Some(due));
        let queued = clock.handle(ClockEvent::Presented(PresentOutcome::Queued), t);
        assert!(queued.timer.is_some_and(|at| at > due));
        assert!(!clock.request_frame_by(t, due).send_client_frames);
        assert!(!clock.handle(ClockEvent::Timer, due).send_client_frames);
        assert!(clock.handle(ClockEvent::FrameDone, due).send_client_frames);
        let idle = clock.handle(ClockEvent::Timer, due);
        assert!(idle.timer.is_none());
        assert!(!idle.send_client_frames);
    }

    #[test]
    fn early_async_completions_retry_once_at_half_refresh() {
        for asynchronous in [true, false] {
            let mut f = Fixture::new().unwrap();
            let id = f.output_id();
            let mut c = f.connect().unwrap();
            let top = f.map_toplevel(&mut c).unwrap();
            let mut clock = VblankClock::new(REFRESH, super::super::FLIP_LIMITS);
            let t = MonotonicClock.now();
            let mut pacing = Pacing::default();
            let mut complete = |f: &mut Fixture, clock: &mut VblankClock, now| {
                clock.handle(ClockEvent::Presented(PresentOutcome::Queued), now);
                assert!(
                    pacing
                        .completed(clock, asynchronous, now, now)
                        .send_client_frames
                );
                pacing.answer(f.state_mut(), clock, id, now, pace(now))
            };
            c.request_frame(top).unwrap();
            f.roundtrip(&mut c).unwrap();
            assert!(complete(&mut f, &mut clock, t).is_none());
            f.roundtrip(&mut c).unwrap();
            assert_eq!(c.frames_done(top), 1);
            c.request_frame(top).unwrap();
            f.roundtrip(&mut c).unwrap();
            let early = t.checked_add(Duration::from_millis(1)).unwrap();
            let retry = complete(&mut f, &mut clock, early).unwrap();
            let due = if asynchronous {
                t.checked_add(REFRESH / 2)
            } else {
                early.checked_add(REFRESH)
            }
            .unwrap();
            assert_eq!(retry.timer, Some(due));
            assert!(!retry.send_client_frames);
            assert!(!clock.handle(ClockEvent::Poll, early).send_client_frames);
            f.roundtrip(&mut c).unwrap();
            assert_eq!(c.frames_done(top), 1);
            assert!(clock.handle(ClockEvent::Timer, due).send_client_frames);
            assert!(
                pacing
                    .answer(f.state_mut(), &mut clock, id, due, pace(due))
                    .is_none()
            );
            f.roundtrip(&mut c).unwrap();
            assert_eq!(c.frames_done(top), 2);
            let idle = clock.handle(ClockEvent::Timer, due);
            assert!(!idle.send_client_frames);
            assert!(idle.timer.is_none());
        }
    }
}
