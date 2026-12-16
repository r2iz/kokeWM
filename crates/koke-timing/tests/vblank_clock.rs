// SPDX-License-Identifier: GPL-3.0-or-later
//! `VblankClock`: frame pacing on the vblanks of one CRTC (moved from kokewm-core's TTY
//! backend with the clock).

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::ClockEvent::{self, *};
use koke_timing::{
    BufferlessCommit, ClockActions, FlipAlarm, FlipLimits, FrameClock, PresentOutcome, VblankClock,
};

const QUEUED: ClockEvent = Presented(PresentOutcome::Queued);
const UNCHANGED: ClockEvent = Presented(PresentOutcome::Unchanged { ack: None });
const FAILED: ClockEvent = Presented(PresentOutcome::Failed);

const REFRESH: Duration = Duration::from_millis(16);
const LIMITS: FlipLimits = FlipLimits {
    late: Duration::from_secs(1),
    lost: Duration::from_secs(12),
};

fn ms(n: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(n))
}

const NOTHING: ClockActions = ClockActions {
    render: None,
    send_client_frames: false,
    bufferless_commit: BufferlessCommit::None,
    timer: None,
    alarm: None,
    diagnostics: Vec::new(),
};

/// A render whose frame is expected to be seen at `target`.
fn render(target: MonoTime) -> ClockActions {
    ClockActions {
        render: Some(target),
        ..NOTHING
    }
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

fn render_and_client_frames(target: MonoTime) -> ClockActions {
    ClockActions {
        render: Some(target),
        send_client_frames: true,
        ..NOTHING
    }
}

/// The first frame queued at 0 ms and flipped at 16 ms: idle.
fn ready() -> VblankClock {
    let mut c = VblankClock::new(REFRESH, LIMITS);
    assert_eq!(
        c.handle(Damage, ms(0)),
        render(ms(16)),
        "it starts with a frame to draw"
    );
    assert_eq!(c.handle(QUEUED, ms(0)), wait_until(ms(1000)));
    assert_eq!(c.handle(FrameDone, ms(16)), client_frames());
    assert!(!c.has_work());
    c
}

#[test]
fn a_new_clock_has_a_full_frame_to_draw() {
    let mut c = VblankClock::new(REFRESH, LIMITS);
    assert!(c.has_work());
    assert_eq!(c.handle(Timer, ms(0)), render(ms(16)));
}

#[test]
fn renders_on_damage_when_idle() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert!(c.has_work());
    assert_eq!(c.handle(QUEUED, ms(21)), wait_until(ms(1021)));
    assert!(!c.has_work(), "the queued frame drew the damage");
}

#[test]
fn never_renders_while_a_flip_is_pending() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(21)), wait_until(ms(1021)));
    assert_eq!(c.handle(Damage, ms(22)), wait_until(ms(1021)));
    assert_eq!(c.handle(FrameRequested, ms(23)), wait_until(ms(1021)));
    assert_eq!(
        c.handle(Timer, ms(40)),
        wait_until(ms(1021)),
        "a wakeup is no vblank"
    );
    assert!(c.has_work());
}

#[test]
fn vblank_answers_frame_callbacks_and_renders_pending_damage() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(21)), wait_until(ms(1021)));
    assert_eq!(c.handle(FrameRequested, ms(25)), wait_until(ms(1021)));
    assert_eq!(c.handle(Damage, ms(26)), wait_until(ms(1021)));

    assert_eq!(
        c.handle(FrameDone, ms(37)),
        render_and_client_frames(ms(53))
    );
    assert_eq!(c.handle(QUEUED, ms(38)), wait_until(ms(1038)));
    assert_eq!(c.handle(FrameRequested, ms(40)), wait_until(ms(1038)));
    assert_eq!(
        c.handle(FrameDone, ms(53)),
        client_frames(),
        "callbacks only"
    );
    assert!(!c.has_work());
}

#[test]
fn callbacks_without_damage_are_answered_after_one_refresh() {
    let mut c = ready();
    assert_eq!(c.handle(FrameRequested, ms(20)), wait_until(ms(36)));
    assert!(c.has_work());
    assert_eq!(
        c.handle(FrameRequested, ms(25)),
        wait_until(ms(36)),
        "later requests do not push the answer back"
    );
    assert_eq!(c.handle(Timer, ms(30)), wait_until(ms(36)));
    assert_eq!(c.handle(Timer, ms(36)), client_frames());
    assert!(!c.has_work());
    assert_eq!(c.handle(Timer, ms(52)), NOTHING);
}

#[test]
fn callbacks_due_at_another_event_are_answered_there() {
    let mut c = ready();
    assert_eq!(c.handle(FrameRequested, ms(20)), wait_until(ms(36)));
    assert_eq!(c.handle(Damage, ms(40)), render_and_client_frames(ms(56)));
}

#[test]
fn a_request_when_callbacks_are_due_is_answered_with_them() {
    let mut c = ready();
    assert_eq!(c.handle(FrameRequested, ms(20)), wait_until(ms(36)));
    // The loop was busy at 36 ms: the request comes before the timer.
    assert_eq!(
        c.handle(FrameRequested, ms(40)),
        client_frames(),
        "the app answers every callback it holds, the new one too"
    );
    assert!(!c.has_work());
}

#[test]
fn an_unchanged_frame_answers_callbacks_after_one_refresh() {
    let mut c = ready();
    assert_eq!(c.handle(FrameRequested, ms(20)), wait_until(ms(36)));
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)).with_timer(ms(36)));
    assert_eq!(c.handle(UNCHANGED, ms(21)), wait_until(ms(36)));
    assert!(c.has_work(), "the callbacks still wait");
    assert_eq!(c.handle(Timer, ms(36)), client_frames());

    assert_eq!(c.handle(Damage, ms(40)), render(ms(56)));
    assert_eq!(c.handle(UNCHANGED, ms(41)), NOTHING, "nothing waits");
}

#[test]
fn a_queued_frame_answers_the_callbacks_at_its_vblank() {
    let mut c = ready();
    assert_eq!(c.handle(FrameRequested, ms(20)), wait_until(ms(36)));
    assert_eq!(c.handle(Damage, ms(21)), render(ms(37)).with_timer(ms(36)));
    assert_eq!(
        c.handle(QUEUED, ms(22)),
        wait_until(ms(1022)),
        "no callback timer: the vblank answers them"
    );
    assert_eq!(c.handle(FrameDone, ms(40)), client_frames());
}

#[test]
fn failures_back_off_from_16ms_doubling_to_1s() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    let mut now = 20;
    for delay in [16, 32, 64, 128, 256, 512, 1000, 1000] {
        let decision = c.handle(FAILED, ms(now));
        assert_eq!(decision, wait_until(ms(now + delay)), "after {now} ms");
        assert_eq!(
            c.handle(Damage, ms(now + 1)),
            wait_until(ms(now + delay)),
            "damage waits for the retry"
        );
        now += delay;
        assert_eq!(c.handle(Timer, ms(now)), render(ms(now + 16)));
    }
    assert_eq!(c.consecutive_failures(), 8);
    assert_eq!(c.handle(QUEUED, ms(now)), wait_until(ms(now + 1000)));
    assert_eq!(c.consecutive_failures(), 0);

    assert_eq!(c.handle(FrameDone, ms(now + 16)), client_frames());
    assert_eq!(c.handle(Damage, ms(now + 20)), render(ms(now + 20 + 16)));
    assert_eq!(
        c.handle(FAILED, ms(now + 20)),
        wait_until(ms(now + 36)),
        "the backoff starts over"
    );
    assert_eq!(c.handle(Timer, ms(now + 36)), render(ms(now + 36 + 16)));
    assert_eq!(c.handle(UNCHANGED, ms(now + 36)), NOTHING);
    assert_eq!(
        c.consecutive_failures(),
        0,
        "an unchanged frame is no failure"
    );
}

#[test]
fn a_retry_timer_is_set_only_while_damage_is_left() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(FAILED, ms(20)), wait_until(ms(36)));
    assert_eq!(c.handle(Timer, ms(36)), render(ms(52)));
    assert_eq!(c.handle(UNCHANGED, ms(37)), NOTHING);
    assert_eq!(c.handle(Timer, ms(100)), NOTHING);
}

#[test]
fn callbacks_are_answered_after_one_refresh_while_presents_fail() {
    let mut c = ready();
    assert_eq!(c.handle(FrameRequested, ms(20)), wait_until(ms(36)));
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)).with_timer(ms(36)));
    assert_eq!(c.handle(FAILED, ms(21)), wait_until(ms(36)));
    assert_eq!(c.handle(Timer, ms(36)), client_frames().with_timer(ms(37)));
    assert_eq!(c.handle(Timer, ms(37)), render(ms(53)));
    assert_eq!(c.handle(FAILED, ms(37)), wait_until(ms(69)));
    assert_eq!(c.handle(FrameRequested, ms(40)), wait_until(ms(56)));
    assert_eq!(c.handle(Timer, ms(56)), client_frames().with_timer(ms(69)));
}

#[test]
fn pause_and_resume_reset_the_failures() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(FAILED, ms(20)), wait_until(ms(36)));
    assert_eq!(c.handle(Timer, ms(36)), render(ms(52)));
    assert_eq!(c.handle(FAILED, ms(36)), wait_until(ms(68)));
    assert_eq!(c.consecutive_failures(), 2);

    assert_eq!(c.handle(Pause, ms(38)), NOTHING, "no retry while paused");
    assert_eq!(c.consecutive_failures(), 0);
    assert_eq!(
        c.handle(
            Resume {
                flip_pending: false
            },
            ms(40)
        ),
        render(ms(56)),
        "no backoff left"
    );
    assert_eq!(
        c.handle(FAILED, ms(40)),
        wait_until(ms(56)),
        "the first delay again"
    );
}

#[test]
fn pause_stops_everything_and_resume_renders_in_full() {
    let mut c = ready();
    assert_eq!(c.handle(FrameRequested, ms(20)), wait_until(ms(36)));
    assert_eq!(c.handle(Pause, ms(20)), NOTHING);
    assert_eq!(c.handle(Damage, ms(21)), NOTHING);
    assert_eq!(c.handle(FrameRequested, ms(22)), NOTHING);
    assert_eq!(
        c.handle(Timer, ms(36)),
        NOTHING,
        "callbacks wait for the resume"
    );
    assert_eq!(c.handle(Timer, ms(5000)), NOTHING);

    assert_eq!(
        c.handle(
            Resume {
                flip_pending: false
            },
            ms(6000)
        ),
        render(ms(6016)).with_timer(ms(6016))
    );
    assert_eq!(c.handle(QUEUED, ms(6001)), wait_until(ms(7001)));
    assert_eq!(c.handle(FrameDone, ms(6017)), client_frames());
    assert!(!c.has_work());

    assert_eq!(c.handle(Pause, ms(6500)), NOTHING);
    assert_eq!(
        c.handle(
            Resume {
                flip_pending: false
            },
            ms(7000)
        ),
        render(ms(7016)),
        "a resume without damage still redraws"
    );
}

#[test]
fn resume_with_a_pending_flip_waits_for_it() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(21)), wait_until(ms(1021)));
    assert_eq!(
        c.handle(Pause, ms(30)),
        wait_until(ms(1021)),
        "the flip is still watched"
    );
    assert_eq!(
        c.handle(Resume { flip_pending: true }, ms(500)),
        wait_until(ms(1021))
    );
    assert_eq!(
        c.handle(FrameDone, ms(510)),
        render_and_client_frames(ms(526))
    );
}

#[test]
fn a_flip_completed_while_paused_leaves_nothing_to_wait_for() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(21)), wait_until(ms(1021)));
    assert_eq!(c.handle(FrameRequested, ms(22)), wait_until(ms(1021)));
    assert_eq!(c.handle(Pause, ms(25)), wait_until(ms(1021)));
    assert_eq!(
        c.handle(FrameDone, ms(30)),
        NOTHING,
        "no callbacks while paused"
    );
    assert_eq!(c.handle(Timer, ms(1021)), NOTHING, "no watchdog left");
    assert_eq!(
        c.handle(
            Resume {
                flip_pending: false
            },
            ms(2000)
        ),
        render(ms(2016)).with_timer(ms(2016))
    );
}

#[test]
fn a_resume_trusts_the_presenter_about_the_pending_flip() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(21)), wait_until(ms(1021)));
    assert_eq!(c.handle(Pause, ms(30)), wait_until(ms(1021)));
    assert_eq!(
        c.handle(
            Resume {
                flip_pending: false
            },
            ms(40)
        ),
        render(ms(56)),
        "its flip is gone"
    );
}

#[test]
fn a_flip_only_the_presenter_knows_is_watched_from_the_resume() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(20)), wait_until(ms(1020)));
    assert_eq!(c.handle(Timer, ms(1020)).alarm, Some(FlipAlarm::Late));
    assert_eq!(c.handle(FrameDone, ms(1030)), client_frames());
    assert_eq!(c.handle(Pause, ms(1500)), NOTHING);

    assert_eq!(
        c.handle(Resume { flip_pending: true }, ms(2000)),
        wait_until(ms(3000)),
        "the earlier flip's late report does not carry over"
    );
    assert_eq!(
        c.handle(Timer, ms(3000)),
        ClockActions {
            alarm: Some(FlipAlarm::Late),
            timer: Some(ms(14_000)),
            ..NOTHING
        }
    );
    assert_eq!(
        c.handle(FrameDone, ms(3010)),
        render_and_client_frames(ms(3026))
    );
}

#[test]
fn a_pending_flip_is_late_after_1s_and_lost_after_12s() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(20)), wait_until(ms(1020)));
    assert_eq!(
        c.handle(Timer, ms(1020)),
        ClockActions {
            alarm: Some(FlipAlarm::Late),
            timer: Some(ms(12_020)),
            ..NOTHING
        }
    );
    assert_eq!(
        c.handle(Damage, ms(1030)),
        wait_until(ms(12_020)),
        "late once"
    );
    assert_eq!(c.handle(Timer, ms(5000)), wait_until(ms(12_020)));
    assert_eq!(
        c.handle(Timer, ms(12_020)),
        ClockActions {
            alarm: Some(FlipAlarm::Lost),
            ..NOTHING
        }
    );
    assert_eq!(c.handle(Timer, ms(13_000)), NOTHING, "lost once");

    assert_eq!(
        c.handle(FrameDone, ms(13_010)),
        render_and_client_frames(ms(13_010 + 16))
    );
    assert_eq!(
        c.handle(QUEUED, ms(13_011)),
        wait_until(ms(14_011)),
        "the next flip is watched from its queue"
    );
    assert_eq!(
        c.handle(Timer, ms(14_011)),
        ClockActions {
            alarm: Some(FlipAlarm::Late),
            timer: Some(ms(25_011)),
            ..NOTHING
        },
        "up to its own lost limit"
    );
}

#[test]
fn a_vblank_past_a_limit_still_reports_it() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(20)), wait_until(ms(1020)));
    assert_eq!(
        c.handle(FrameDone, ms(1220)),
        ClockActions {
            alarm: Some(FlipAlarm::Late),
            ..client_frames()
        },
        "the loop dispatched the vblank before the timer"
    );

    assert_eq!(c.handle(Damage, ms(1230)), render(ms(1246)));
    assert_eq!(c.handle(QUEUED, ms(1230)), wait_until(ms(2230)));
    assert_eq!(
        c.handle(FrameDone, ms(13_300)),
        ClockActions {
            alarm: Some(FlipAlarm::Lost),
            ..client_frames()
        }
    );
}

#[test]
fn a_pause_hands_back_a_flip_deadline_that_may_have_passed() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(20)), wait_until(ms(1020)));
    // The pause is dispatched at 1100 ms, before the timer due at 1020 ms.
    assert_eq!(c.handle(Pause, ms(1100)), wait_until(ms(1020)));
    assert_eq!(
        c.handle(Timer, ms(1100)),
        ClockActions {
            alarm: Some(FlipAlarm::Late),
            timer: Some(ms(12_020)),
            ..NOTHING
        }
    );
}

#[test]
fn a_late_limit_past_the_lost_one_is_never_reported() {
    let limits = FlipLimits {
        late: Duration::from_secs(12),
        lost: Duration::from_secs(1),
    };
    let mut c = VblankClock::new(REFRESH, limits);
    assert_eq!(c.handle(Damage, ms(0)), render(ms(16)));
    assert_eq!(
        c.handle(QUEUED, ms(0)),
        wait_until(ms(1000)),
        "watched up to the lost limit"
    );
    assert_eq!(
        c.handle(Timer, ms(1000)),
        ClockActions {
            alarm: Some(FlipAlarm::Lost),
            ..NOTHING
        }
    );
}

#[test]
fn a_zero_refresh_never_arms_a_timer_due_at_once() {
    let mut c = VblankClock::new(Duration::ZERO, LIMITS);
    assert_eq!(c.handle(Damage, ms(0)), render(ms(1)));
    assert_eq!(c.handle(QUEUED, ms(0)), wait_until(ms(1000)));
    assert_eq!(c.handle(FrameDone, ms(16)), client_frames());
    let d = c.handle(FrameRequested, ms(20));
    assert!(d.timer.is_some_and(|t| t > ms(20)), "{d:?}");
}

#[test]
fn a_late_wakeup_past_both_limits_is_lost() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(20)), wait_until(ms(1020)));
    assert_eq!(
        c.handle(Timer, ms(20_000)),
        ClockActions {
            alarm: Some(FlipAlarm::Lost),
            ..NOTHING
        }
    );
}

/// A color switch holds the output: nothing is rendered, while frame callbacks are
/// still answered and the switch's own flips watched, until the release, which renders
/// the damage left.
#[test]
fn nothing_is_rendered_while_held() {
    let mut c = ready();
    assert!(!c.is_held());
    assert_eq!(c.handle(Hold, ms(20)), NOTHING);
    assert!(c.is_held());
    assert_eq!(
        c.handle(Damage, ms(21)),
        NOTHING,
        "damage waits for the release"
    );
    assert_eq!(c.handle(FrameRequested, ms(22)), wait_until(ms(38)));
    assert_eq!(
        c.handle(Timer, ms(38)),
        client_frames(),
        "callbacks are answered"
    );
    assert_eq!(
        c.handle(QUEUED, ms(40)),
        wait_until(ms(1040)),
        "the switch's own frame is watched"
    );
    assert_eq!(
        c.handle(FrameDone, ms(56)),
        client_frames(),
        "its vblank answers as usual"
    );
    assert_eq!(c.handle(Damage, ms(60)), NOTHING);
    assert!(c.has_work());

    assert_eq!(
        c.handle(Release, ms(70)),
        render(ms(86)),
        "the damage left is drawn"
    );
    assert!(!c.is_held());
}

/// H1-5: a held output's switch frame that failed backs off as any failed present: the
/// clock says it is retrying until the delay passed (the timer it waits for), and renders
/// nothing itself; the switch's driver presents the frame again then.
#[test]
fn a_held_outputs_failed_frame_is_retried_once_its_delay_passed() {
    let mut c = ready();
    assert_eq!(c.handle(Hold, ms(20)), NOTHING);
    assert!(!c.retrying());

    assert_eq!(c.handle(FAILED, ms(21)), wait_until(ms(37)));
    assert!(c.retrying(), "the delay runs");
    assert_eq!(c.handle(Timer, ms(30)), wait_until(ms(37)));
    assert!(c.retrying(), "not yet");
    assert_eq!(c.handle(Timer, ms(37)), NOTHING, "held: no render");
    assert!(!c.retrying(), "the delay passed");

    assert_eq!(c.handle(FAILED, ms(38)), wait_until(ms(70)), "doubled");
    assert!(c.retrying());
    assert_eq!(c.handle(QUEUED, ms(70)), wait_until(ms(1070)));
    assert!(!c.retrying(), "a queued frame ends the failures");
}

/// W8-R3#1: a held output's retry delay that passed is kept through events other than the
/// timer (a damage or a cursor update of a loop iteration that ended past the delay): the
/// clock still says it is retrying and keeps the delay as its timer, so that the pacing timer
/// fires and the switch's driver presents the frame again then; the timer takes it.
#[test]
fn a_held_clocks_retry_survives_damage() {
    let mut c = ready();
    assert_eq!(c.handle(Hold, ms(20)), NOTHING);
    assert_eq!(c.handle(FAILED, ms(21)), wait_until(ms(37)));

    assert_eq!(
        c.handle(Damage, ms(40)),
        wait_until(ms(37)),
        "held: no render, the passed delay is the timer"
    );
    assert!(c.retrying(), "a damage does not take the delay");
    assert_eq!(c.handle(CursorMoved, ms(41)), wait_until(ms(37)));
    assert!(c.retrying(), "nor a cursor update");
    assert_eq!(c.handle(Timer, ms(42)), NOTHING, "held: no render");
    assert!(!c.retrying(), "the timer takes it");
}

/// W8-R3#1: the release of a held output whose retry delay passed renders its damage at once
/// (the hold's frames were the driver's, and the switch ended), and a pause forgets the delay
/// as before.
#[test]
fn a_held_clocks_passed_retry_goes_at_its_release_or_a_pause() {
    let mut c = ready();
    assert_eq!(c.handle(Hold, ms(20)), NOTHING);
    assert_eq!(c.handle(FAILED, ms(21)), wait_until(ms(37)));
    assert_eq!(c.handle(Damage, ms(40)), wait_until(ms(37)));
    assert_eq!(c.handle(Release, ms(41)), render(ms(57)));
    assert!(!c.retrying());

    let mut c = ready();
    assert_eq!(c.handle(Hold, ms(20)), NOTHING);
    assert_eq!(c.handle(FAILED, ms(21)), wait_until(ms(37)));
    assert_eq!(c.handle(Damage, ms(40)), wait_until(ms(37)));
    assert_eq!(c.handle(Pause, ms(41)), NOTHING);
    assert!(!c.retrying(), "a pause forgets the failures");
}

#[test]
fn a_release_without_damage_renders_nothing() {
    let mut c = ready();
    assert_eq!(c.handle(Hold, ms(20)), NOTHING);
    assert_eq!(c.handle(Release, ms(30)), NOTHING);
    assert_eq!(c.handle(Damage, ms(31)), render(ms(47)));
}

/// A hold outlasts a pause and its resume: the resume's full redraw waits for the
/// release (M1b 4.5: a hold or a pause each keeps the output from being drawn).
#[test]
fn a_hold_across_a_pause_draws_nothing_until_released() {
    let mut c = ready();
    assert_eq!(c.handle(Hold, ms(20)), NOTHING);
    assert_eq!(c.handle(Pause, ms(30)), NOTHING);
    assert_eq!(
        c.handle(
            Resume {
                flip_pending: false
            },
            ms(500)
        ),
        NOTHING,
        "still held"
    );
    assert_eq!(c.handle(Timer, ms(600)), NOTHING);
    assert_eq!(
        c.handle(Release, ms(700)),
        render(ms(716)),
        "the resume's full redraw"
    );

    assert_eq!(c.handle(QUEUED, ms(701)), wait_until(ms(1701)));
    assert_eq!(c.handle(Hold, ms(702)), wait_until(ms(1701)));
    assert_eq!(c.handle(Pause, ms(702)), wait_until(ms(1701)));
    assert_eq!(
        c.handle(Release, ms(703)),
        wait_until(ms(1701)),
        "still paused"
    );
    assert_eq!(
        c.handle(Resume { flip_pending: true }, ms(704)),
        wait_until(ms(1701))
    );
    assert_eq!(
        c.handle(FrameDone, ms(720)),
        render_and_client_frames(ms(736)),
        "the resume's frame after the flip"
    );
}

#[test]
fn a_flip_is_watched_while_paused() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(c.handle(QUEUED, ms(20)), wait_until(ms(1020)));
    assert_eq!(c.handle(Pause, ms(30)), wait_until(ms(1020)));
    assert_eq!(
        c.handle(Timer, ms(1020)),
        ClockActions {
            alarm: Some(FlipAlarm::Late),
            timer: Some(ms(12_020)),
            ..NOTHING
        }
    );
    assert_eq!(
        c.handle(Resume { flip_pending: true }, ms(1500)),
        wait_until(ms(12_020))
    );
}

#[test]
fn host_window_events_are_polls_to_a_vblank_clock() {
    for ev in [
        Poll,
        Configure,
        Visibility(false),
        Visibility(true),
        BufferReleased,
    ] {
        let mut c = ready();
        assert_eq!(c.handle(FrameRequested, ms(20)), wait_until(ms(36)));
        assert_eq!(c.handle(ev, ms(30)), wait_until(ms(36)), "{ev:?}");
        assert_eq!(
            c.handle(ev, ms(36)),
            client_frames(),
            "{ev:?} answers the callbacks due"
        );
        assert_eq!(c.handle(ev, ms(40)), NOTHING, "{ev:?} changed nothing");
    }
}

#[test]
fn an_exhausted_present_is_a_failure_to_a_vblank_clock() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(
        c.handle(Presented(PresentOutcome::Exhausted), ms(20)),
        wait_until(ms(36))
    );
    assert_eq!(c.consecutive_failures(), 1);
    assert_eq!(c.handle(Timer, ms(36)), render(ms(52)));
}

#[test]
fn an_unchanged_frame_ignores_the_ack() {
    let mut c = ready();
    assert_eq!(c.handle(Damage, ms(20)), render(ms(36)));
    assert_eq!(
        c.handle(
            Presented(PresentOutcome::Unchanged { ack: Some(4) }),
            ms(21)
        ),
        NOTHING
    );
}

/// The target presentation times of the renders (ADR-006 decisions 2 and 3): on the grid of
/// the last vblank seen and the refresh, the first one after `now`.
mod targets {
    use super::*;

    fn shown(at: MonoTime) -> ClockEvent {
        Shown { at, refresh: None }
    }

    /// The first frame queued at 0 ms and seen at 16 ms, and the clock idle at 17 ms.
    fn phased() -> VblankClock {
        let mut c = VblankClock::new(REFRESH, LIMITS);
        assert_eq!(c.handle(Damage, ms(0)), render(ms(16)));
        assert_eq!(c.handle(QUEUED, ms(0)), wait_until(ms(1000)));
        assert_eq!(c.handle(shown(ms(16)), ms(17)), wait_until(ms(1000)));
        assert_eq!(c.handle(FrameDone, ms(17)), client_frames());
        c
    }

    #[test]
    fn a_render_carries_a_target_and_nothing_else_does() {
        let mut c = phased();
        assert_eq!(c.handle(Damage, ms(20)).render, Some(ms(32)));
        c.handle(QUEUED, ms(20));
        assert_eq!(c.handle(Damage, ms(21)).render, None, "a flip is pending");
        assert_eq!(c.handle(Pause, ms(22)).render, None);
        assert_eq!(
            c.handle(Resume { flip_pending: true }, ms(23)).render,
            None,
            "the flip is still pending"
        );
        c.handle(shown(ms(32)), ms(33));
        assert_eq!(c.handle(FrameDone, ms(33)).render, Some(ms(48)));
        c.handle(QUEUED, ms(33));
        assert_eq!(c.handle(Hold, ms(34)).render, None);
        c.handle(shown(ms(48)), ms(49));
        assert_eq!(c.handle(FrameDone, ms(49)).render, None, "held");
        assert_eq!(c.handle(Damage, ms(50)).render, None, "held");
        assert_eq!(c.handle(Release, ms(51)).render, Some(ms(64)));
    }

    #[test]
    fn the_first_frame_targets_one_refresh_after_now() {
        let mut c = VblankClock::new(REFRESH, LIMITS);
        assert_eq!(c.handle(Timer, ms(5)), render(ms(21)));
    }

    #[test]
    fn a_frame_after_a_vblank_targets_the_next_vblank() {
        let mut c = phased();
        assert_eq!(c.handle(Damage, ms(18)), render(ms(32)));
        c.handle(QUEUED, ms(18));
        c.handle(Damage, ms(20));
        assert_eq!(c.handle(shown(ms(32)), ms(32)), wait_until(ms(1018)));
        assert_eq!(
            c.handle(FrameDone, ms(33)),
            render_and_client_frames(ms(48))
        );
    }

    #[test]
    fn damage_while_idle_targets_the_first_vblank_after_now() {
        let mut c = phased();
        assert_eq!(
            c.handle(Damage, ms(56)),
            render(ms(64)),
            "2.5 refreshes after the vblank"
        );
    }

    #[test]
    fn a_target_is_never_now_or_the_last_vblank() {
        let mut c = phased();
        assert_eq!(
            c.handle(Damage, ms(48)),
            render(ms(64)),
            "now is a vblank of the grid: the next one"
        );
        c.handle(QUEUED, ms(48));
        assert_eq!(c.handle(shown(ms(70)), ms(66)), wait_until(ms(1048)));
        c.handle(Damage, ms(66));
        assert_eq!(
            c.handle(FrameDone, ms(66)),
            render_and_client_frames(ms(86)),
            "a vblank seen at or after now: one refresh after it"
        );
    }

    #[test]
    fn a_late_vblank_moves_the_phase() {
        let mut c = phased();
        assert_eq!(c.handle(Damage, ms(18)), render(ms(32)));
        c.handle(QUEUED, ms(18));
        c.handle(Damage, ms(19));
        c.handle(shown(ms(48)), ms(49));
        assert_eq!(
            c.handle(FrameDone, ms(49)),
            render_and_client_frames(ms(64)),
            "missed one: seen at 48 ms, so the next is 64 ms"
        );
    }

    #[test]
    fn targets_never_go_back() {
        let mut c = phased();
        assert_eq!(c.handle(Damage, ms(17)), render(ms(32)));
        c.handle(QUEUED, ms(17));
        c.handle(Damage, ms(18));
        c.handle(shown(ms(15)), ms(21));
        assert_eq!(
            c.handle(FrameDone, ms(21)),
            render_and_client_frames(ms(32)),
            "a vblank stamped early would target 31 ms"
        );
    }

    #[test]
    fn a_resume_forgets_the_phase() {
        let mut c = phased();
        assert_eq!(c.handle(Pause, ms(20)), NOTHING);
        assert_eq!(
            c.handle(
                Resume {
                    flip_pending: false
                },
                ms(1005)
            ),
            render(ms(1021)),
            "not the old grid's 1008 ms"
        );
        c.handle(QUEUED, ms(1005));
        c.handle(Damage, ms(1006));
        c.handle(shown(ms(1020)), ms(1021));
        assert_eq!(
            c.handle(FrameDone, ms(1021)),
            render_and_client_frames(ms(1036))
        );
    }

    #[test]
    fn a_zero_refresh_targets_a_millisecond_ahead() {
        let mut c = VblankClock::new(Duration::ZERO, LIMITS);
        assert_eq!(c.handle(Damage, ms(3)), render(ms(4)));
    }

    #[test]
    fn a_retry_targets_the_vblank_after_it() {
        let mut c = phased();
        assert_eq!(c.handle(Damage, ms(20)), render(ms(32)));
        assert_eq!(c.handle(FAILED, ms(20)), wait_until(ms(36)));
        assert_eq!(c.handle(Timer, ms(36)), render(ms(48)));
    }

    #[test]
    fn a_target_at_the_end_of_time_is_now() {
        let end = MonoTime::from_since_origin(Duration::MAX);
        let mut c = VblankClock::new(REFRESH, LIMITS);
        assert_eq!(c.handle(Damage, end).render, Some(end));
    }

    /// The decisions of two clocks with the same past, one told `Shown`, the other `Poll`.
    fn shown_and_poll(past: impl Fn(&mut VblankClock), at: MonoTime, now: MonoTime) {
        let mut told = VblankClock::new(REFRESH, LIMITS);
        let mut polled = VblankClock::new(REFRESH, LIMITS);
        past(&mut told);
        past(&mut polled);
        let a = told.handle(shown(at), now);
        let b = polled.handle(Poll, now);
        assert_eq!(a.render.is_some(), b.render.is_some(), "{a:?} {b:?}");
        assert_eq!(
            ClockActions { render: None, ..a },
            ClockActions { render: None, ..b }
        );
    }

    #[test]
    fn shown_is_a_poll() {
        // Idle, a flip pending, callbacks due, a flip late, damage left after a failure.
        shown_and_poll(|c| drop(c.handle(Timer, ms(0))), ms(0), ms(0));
        shown_and_poll(
            |c| {
                c.handle(Damage, ms(0));
                c.handle(QUEUED, ms(0));
                c.handle(FrameRequested, ms(1));
            },
            ms(16),
            ms(16),
        );
        shown_and_poll(
            |c| {
                c.handle(Damage, ms(0));
                c.handle(UNCHANGED, ms(0));
                c.handle(FrameRequested, ms(1));
            },
            ms(16),
            ms(17),
        );
        shown_and_poll(
            |c| {
                c.handle(Damage, ms(0));
                c.handle(QUEUED, ms(0));
            },
            ms(16),
            ms(1000),
        );
        shown_and_poll(
            |c| {
                c.handle(Damage, ms(0));
                c.handle(FAILED, ms(0));
            },
            ms(16),
            ms(16),
        );
    }
}

mod invariants {
    use proptest::prelude::*;

    use super::*;

    #[derive(Clone, Debug)]
    enum Op {
        Damage,
        ClientFrameRequest,
        /// The pending flip completes (a vblank without one never reaches the clock), seen
        /// this many microseconds before now, or not seen (a flip abandoned after a wake).
        Vblank(Option<u64>),
        /// Time passes; the timer fires at its deadline.
        Advance(u64),
        /// Time passes while the loop is busy: a timer that falls due fires only after
        /// the next event.
        Stall(u64),
        /// The next this many presents fail.
        Fail(u32),
        /// The next present finds nothing changed.
        Unchanged,
        Pause,
        Resume,
        /// A color switch holds the output, or releases it.
        Hold,
        Release,
    }

    fn millis() -> impl Strategy<Value = u64> {
        prop_oneof![1u64..40, 900u64..1100, 11_000u64..13_000]
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            3 => Just(Op::Damage),
            2 => Just(Op::ClientFrameRequest),
            3 => prop_oneof![
                4 => (0u64..20_000).prop_map(Some),
                1 => Just(None),
            ]
            .prop_map(Op::Vblank),
            3 => millis().prop_map(Op::Advance),
            1 => millis().prop_map(Op::Stall),
            1 => (1u32..=4).prop_map(Op::Fail),
            1 => Just(Op::Unchanged),
            1 => Just(Op::Pause),
            1 => Just(Op::Resume),
            1 => Just(Op::Hold),
            1 => Just(Op::Release),
        ]
    }

    /// The production refresh and limits, or others: a zero refresh, a late limit at or
    /// past the lost one.
    fn clock() -> impl Strategy<Value = (Duration, FlipLimits)> {
        let refresh = prop_oneof![
            2 => Just(REFRESH),
            1 => Just(Duration::ZERO),
            1 => (1u64..40_000).prop_map(Duration::from_micros),
        ];
        let limits = prop_oneof![
            2 => Just(LIMITS),
            1 => (1u64..3000, 1u64..15_000).prop_map(|(late, lost)| FlipLimits {
                late: Duration::from_millis(late),
                lost: Duration::from_millis(lost),
            }),
        ];
        (refresh, limits)
    }

    /// The clock inside an app that obeys every decision and a display that flips only
    /// when the model says so.
    struct World {
        clock: VblankClock,
        limits: FlipLimits,
        /// The refresh the clock paces with.
        refresh: Duration,
        /// The last vblank seen, and the last target.
        shown: Option<MonoTime>,
        target: Option<MonoTime>,
        now: MonoTime,
        timer: Option<MonoTime>,
        paused: bool,
        held: bool,
        /// When the pending flip was queued.
        flip: Option<MonoTime>,
        queues_since_vblank: u32,
        damage: bool,
        callbacks: bool,
        fail_next: u32,
        unchanged_next: bool,
        late_reported: bool,
        /// The session ended (a lost flip).
        lost: bool,
        depth: u32,
    }

    impl World {
        fn new(refresh: Duration, limits: FlipLimits) -> Self {
            Self {
                clock: VblankClock::new(refresh, limits),
                limits,
                refresh: refresh.max(Duration::from_millis(1)),
                shown: None,
                target: None,
                now: MonoTime::ORIGIN,
                timer: None,
                paused: false,
                held: false,
                flip: None,
                queues_since_vblank: 0,
                damage: true,
                callbacks: false,
                fail_next: 0,
                unchanged_next: false,
                late_reported: false,
                lost: false,
                depth: 0,
            }
        }

        fn apply(&mut self, op: &Op) -> Result<(), TestCaseError> {
            if self.lost {
                return Ok(());
            }
            match *op {
                Op::Damage => {
                    self.damage = true;
                    let d = self.clock.handle(Damage, self.now);
                    self.act(d)?;
                }
                Op::ClientFrameRequest => {
                    self.callbacks = true;
                    let d = self.clock.handle(FrameRequested, self.now);
                    self.act(d)?;
                }
                Op::Vblank(seen) => {
                    if self.flip.is_some() {
                        if let Some(before) = seen {
                            let at = MonoTime::from_since_origin(
                                self.now
                                    .since_origin()
                                    .saturating_sub(Duration::from_micros(before)),
                            );
                            let d = self.clock.handle(Shown { at, refresh: None }, self.now);
                            self.shown = Some(at);
                            self.check_alarm(d.alarm)?;
                            if self.lost {
                                return Ok(());
                            }
                            prop_assert!(
                                d.render.is_none() && !d.send_client_frames,
                                "a vblank seen while its flip is pending: {:?}",
                                d
                            );
                            self.act(ClockActions { alarm: None, ..d })?;
                        }
                        let d = self.clock.handle(FrameDone, self.now);
                        prop_assert_eq!(
                            d.send_client_frames,
                            !self.paused,
                            "a vblank answers the callbacks unless paused"
                        );
                        // The alarm is the completed flip's.
                        self.check_alarm(d.alarm)?;
                        if self.lost {
                            return Ok(());
                        }
                        self.flip = None;
                        self.queues_since_vblank = 0;
                        self.late_reported = false;
                        self.act(ClockActions { alarm: None, ..d })?;
                    }
                }
                Op::Advance(ms) => self.advance(Duration::from_millis(ms))?,
                Op::Stall(ms) => {
                    self.now = self.now.checked_add(Duration::from_millis(ms)).unwrap();
                }
                Op::Fail(n) => self.fail_next = n,
                Op::Unchanged => self.unchanged_next = true,
                Op::Pause => {
                    if !self.paused {
                        self.paused = true;
                        let d = self.clock.handle(Pause, self.now);
                        self.paused_by(d)?;
                    }
                }
                Op::Resume => {
                    if self.paused {
                        self.paused = false;
                        self.damage = true;
                        let d = self.clock.handle(
                            Resume {
                                flip_pending: self.flip.is_some(),
                            },
                            self.now,
                        );
                        self.act(d)?;
                    }
                }
                Op::Hold => {
                    if !self.held {
                        self.held = true;
                        let d = self.clock.handle(Hold, self.now);
                        prop_assert!(d.render.is_none(), "a hold renders: {:?}", d);
                        self.act(d)?;
                    }
                }
                Op::Release => {
                    if self.held {
                        self.held = false;
                        let d = self.clock.handle(Release, self.now);
                        self.act(d)?;
                    }
                }
            }
            Ok(())
        }

        /// Lets `by` pass, firing the timer at its deadline as an event loop does, or at
        /// once if it passed while the loop was busy.
        fn advance(&mut self, by: Duration) -> Result<(), TestCaseError> {
            let until = self.now.checked_add(by).unwrap();
            while let Some(t) = self.timer.filter(|&t| t <= until) {
                if self.lost {
                    return Ok(());
                }
                self.now = self.now.max(t);
                self.timer = None;
                let d = self.clock.handle(Timer, self.now);
                prop_assert!(
                    d.timer.is_none_or(|t| t > self.now),
                    "the timer at {:?} leaves an already due timer: {:?}",
                    self.now,
                    d
                );
                self.act(d)?;
            }
            self.now = until;
            if let Some(queued) = self.flip.filter(|_| !self.lost) {
                prop_assert!(
                    self.now < queued.checked_add(self.limits.lost).unwrap(),
                    "a flip pending past the lost limit is not reported"
                );
                prop_assert!(
                    self.late_reported || self.now < queued.checked_add(self.limits.late).unwrap(),
                    "a flip pending past the late limit is not reported"
                );
            }
            Ok(())
        }

        /// A pause does not look at the time: its timer may be due already.
        fn paused_by(&mut self, d: ClockActions) -> Result<(), TestCaseError> {
            prop_assert!(
                d.render.is_none() && !d.send_client_frames && d.alarm.is_none(),
                "a pause asks for {:?}",
                d
            );
            match self.flip {
                Some(queued) => {
                    let lost_at = queued.checked_add(self.limits.lost).unwrap();
                    prop_assert!(
                        d.timer.is_some_and(|t| t <= lost_at),
                        "a pause stops watching the pending flip: {:?}",
                        d
                    );
                }
                None => prop_assert!(d.timer.is_none(), "a pause keeps {:?}", d),
            }
            self.timer = d.timer;
            Ok(())
        }

        fn act(&mut self, d: ClockActions) -> Result<(), TestCaseError> {
            self.depth += 1;
            prop_assert!(self.depth < 8, "the decisions loop without an event");
            let result = self.act_once(d);
            self.depth -= 1;
            result
        }

        fn act_once(&mut self, d: ClockActions) -> Result<(), TestCaseError> {
            prop_assert!(
                d.bufferless_commit == BufferlessCommit::None && d.diagnostics.is_empty(),
                "a vblank clock asks for {:?}",
                d
            );
            // A held clock keeps a passed retry delay as its timer until the timer takes it
            // (W8-R3#1): the loop fires it at once (`advance` holds the timer's own decision
            // to a timer not yet due).
            prop_assert!(
                d.timer.is_none_or(|t| t > self.now) || (self.held && self.clock.retrying()),
                "a decision at {:?} arms an already due timer: {:?}",
                self.now,
                d
            );
            prop_assert!(
                !(d.render.is_some() && (self.paused || self.held || self.flip.is_some())),
                "renders while paused, held or while a flip is pending: {:?}",
                d
            );
            if !self.damage && !self.callbacks && self.flip.is_none() {
                prop_assert!(
                    d.render.is_none() && d.timer.is_none(),
                    "an idle clock asks for {:?}",
                    d
                );
            }
            self.check_alarm(d.alarm)?;
            if self.lost {
                return Ok(());
            }
            if let Some(queued) = self.flip {
                let lost_at = queued.checked_add(self.limits.lost).unwrap();
                prop_assert!(
                    d.timer.is_some_and(|t| t <= lost_at),
                    "a pending flip has no deadline: {:?}",
                    d
                );
            }
            if d.send_client_frames {
                prop_assert!(!self.paused, "callbacks are answered while paused");
                self.callbacks = false;
            }
            self.timer = d.timer;
            if let Some(target) = d.render {
                prop_assert!(self.damage, "renders without damage");
                self.check_target(target)?;
                self.present()?;
            }
            Ok(())
        }

        /// An event at `now` reports the pending flip's first unreported limit that has
        /// passed: lost, else late (once).
        fn check_alarm(&mut self, alarm: Option<FlipAlarm>) -> Result<(), TestCaseError> {
            let passed = |queued: MonoTime, limit| self.now >= queued.checked_add(limit).unwrap();
            let expected = self.flip.and_then(|queued| {
                if passed(queued, self.limits.lost) {
                    Some(FlipAlarm::Lost)
                } else if passed(queued, self.limits.late) && !self.late_reported {
                    Some(FlipAlarm::Late)
                } else {
                    None
                }
            });
            prop_assert_eq!(
                alarm,
                expected,
                "at {:?} for the flip queued at {:?}",
                self.now,
                self.flip
            );
            match alarm {
                None => {}
                Some(FlipAlarm::Late) => self.late_reported = true,
                Some(FlipAlarm::Lost) => self.lost = true,
            }
            Ok(())
        }

        /// A target is after now, never before the last one, and at most one refresh after
        /// the later of now and the last vblank seen (or the last target).
        fn check_target(&mut self, target: MonoTime) -> Result<(), TestCaseError> {
            prop_assert!(target > self.now, "targets {:?} at {:?}", target, self.now);
            if let Some(last) = self.target {
                prop_assert!(target >= last, "targets {:?} after {:?}", target, last);
            }
            let ahead = self
                .now
                .max(self.shown.unwrap_or(MonoTime::ORIGIN))
                .checked_add(self.refresh)
                .unwrap();
            prop_assert!(
                target <= ahead.max(self.target.unwrap_or(MonoTime::ORIGIN)),
                "targets {:?} at {:?}, the last seen {:?}",
                target,
                self.now,
                self.shown
            );
            self.target = Some(target);
            Ok(())
        }

        fn present(&mut self) -> Result<(), TestCaseError> {
            let kind = if self.fail_next > 0 {
                self.fail_next -= 1;
                PresentOutcome::Failed
            } else if self.unchanged_next {
                self.unchanged_next = false;
                self.damage = false;
                PresentOutcome::Unchanged { ack: None }
            } else {
                self.damage = false;
                self.flip = Some(self.now);
                self.late_reported = false;
                self.queues_since_vblank += 1;
                prop_assert!(self.queues_since_vblank <= 1, "two queues in one vblank");
                PresentOutcome::Queued
            };
            let d = self.clock.handle(Presented(kind), self.now);
            self.act(d)
        }

        /// Delivers the flips and lets time pass until nothing is left to do.
        fn settle(&mut self) -> Result<(), TestCaseError> {
            self.fail_next = 0;
            self.unchanged_next = false;
            self.apply(&Op::Resume)?;
            self.apply(&Op::Release)?;
            for _ in 0..20 {
                self.apply(&Op::Vblank(Some(0)))?;
                self.apply(&Op::Advance(1100))?;
            }
            if self.lost {
                return Ok(());
            }
            prop_assert!(!self.damage, "damage never rendered");
            prop_assert!(!self.callbacks, "frame callbacks never answered");
            prop_assert!(self.timer.is_none(), "a timer is left when idle");
            Ok(())
        }
    }

    proptest! {
        #[test]
        fn vblank_pacing_invariants_hold(
            (refresh, limits) in clock(),
            ops in prop::collection::vec(op(), 1..80),
        ) {
            let mut world = World::new(refresh, limits);
            // The app's first iteration draws the first frame.
            world.apply(&Op::Damage)?;
            for op in &ops {
                world.apply(op)?;
            }
            world.settle()?;
        }
    }
}

trait WithTimer {
    fn with_timer(self, t: MonoTime) -> Self;
}

impl WithTimer for ClockActions {
    fn with_timer(self, t: MonoTime) -> Self {
        Self {
            timer: Some(t),
            ..self
        }
    }
}
