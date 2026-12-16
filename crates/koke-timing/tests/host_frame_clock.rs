// SPDX-License-Identifier: GPL-3.0-or-later
//! `HostFrameClock`: frame pacing on the frame callbacks of the nested backend's host
//! window (moved from kokewm-core's nested backend with the clock).

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::ClockEvent::{self, *};
use koke_timing::{
    BufferlessCommit, ClockActions, Diagnostic, FrameClock, HostFrameClock, PresentOutcome,
};

const QUEUED: ClockEvent = Presented(PresentOutcome::Queued);
const EXHAUSTED: ClockEvent = Presented(PresentOutcome::Exhausted);
const FAILED: ClockEvent = Presented(PresentOutcome::Failed);

/// A render that found nothing to draw, with the state-only ack to send without a buffer.
fn skipped(ack: Option<u32>) -> ClockEvent {
    Presented(PresentOutcome::Unchanged { ack })
}

/// The tests check the diagnostics on their own (at the end); the others look at the
/// actions only.
trait Act {
    fn act(&mut self, ev: ClockEvent, now: MonoTime) -> ClockActions;
}

impl Act for HostFrameClock {
    fn act(&mut self, ev: ClockEvent, now: MonoTime) -> ClockActions {
        ClockActions {
            diagnostics: Vec::new(),
            ..self.handle(ev, now)
        }
    }
}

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

/// The refresh a host frame is expected after while the host has told none.
const UNKNOWN_HOST_REFRESH: Duration = Duration::from_nanos(16_666_667);

/// One refresh of an unknown host after `now`.
fn ahead(now: MonoTime) -> MonoTime {
    now.checked_add(UNKNOWN_HOST_REFRESH).unwrap()
}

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

/// Configured, first frame committed at 0 ms and done at 10 ms, visible, idle.
fn ready() -> HostFrameClock {
    let mut c = HostFrameClock::new(Duration::from_secs(1), Duration::from_secs(1));
    assert_eq!(c.act(Configure, ms(0)), render(ahead(ms(0))));
    c.act(QUEUED, ms(0));
    assert_eq!(c.act(FrameDone, ms(10)), client_frames());
    assert_eq!(c.act(Visibility(true), ms(10)), NOTHING);
    c
}

#[test]
fn idle_damage_renders() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
}

#[test]
fn work_waits_until_a_frame_draws_it_or_a_frame_done_answers_the_clients() {
    let mut c = ready();
    assert!(!c.has_work());
    c.act(Damage, ms(20));
    c.act(QUEUED, ms(20));
    assert!(!c.has_work(), "the commit drew the damage");
    c.act(FrameRequested, ms(22));
    assert!(c.has_work(), "a client waits for a frame callback");
    c.act(FrameDone, ms(36));
    assert!(!c.has_work(), "the frame done answers it");
    c.act(Damage, ms(40));
    c.act(QUEUED, ms(40));
    c.act(Damage, ms(45));
    assert!(c.has_work(), "damage while the frame done is outstanding");
    c.act(FrameDone, ms(56));
    assert!(c.has_work(), "the frame done does not draw it");
    c.act(skipped(None), ms(56));
    assert!(!c.has_work(), "a render found nothing to draw");
}

#[test]
fn nothing_renders_before_the_first_configure() {
    let mut c = HostFrameClock::new(Duration::from_secs(1), Duration::from_secs(1));
    assert_eq!(c.act(Damage, ms(0)), NOTHING);
    assert_eq!(c.act(FrameRequested, ms(1)), NOTHING);
    assert_eq!(c.act(Timer, ms(5000)), NOTHING);
    assert_eq!(c.act(Configure, ms(6000)), render(ahead(ms(6000))));
}

#[test]
fn damage_while_awaiting_waits_for_frame_done() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    c.act(QUEUED, ms(21));
    assert_eq!(c.act(Poll, ms(21)), wait_until(ms(1021)));
    assert_eq!(c.act(Damage, ms(22)), wait_until(ms(1021)));
    assert_eq!(c.act(Damage, ms(23)), wait_until(ms(1021)));
    assert_eq!(
        c.act(FrameDone, ms(37)),
        ClockActions {
            render: Some(ahead(ms(37))),
            send_client_frames: true,
            ..NOTHING
        }
    );
    c.act(QUEUED, ms(38));
    assert_eq!(c.act(Poll, ms(38)), wait_until(ms(1038)));
    assert_eq!(c.act(FrameDone, ms(54)), client_frames());
}

#[test]
fn frame_done_while_idle_only_sends_client_frames() {
    let mut c = ready();
    assert_eq!(c.act(FrameDone, ms(30)), client_frames());
    assert_eq!(c.act(Timer, ms(5000)), NOTHING);
}

#[test]
fn configure_forces_render() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    c.act(QUEUED, ms(21));
    assert_eq!(
        c.act(Configure, ms(22)),
        ClockActions {
            render: Some(ahead(ms(22))),
            timer: Some(ms(1021)),
            ..NOTHING
        }
    );
    c.act(QUEUED, ms(23));
    assert_eq!(c.act(Poll, ms(23)), wait_until(ms(1023)));
}

#[test]
fn configure_is_answered_while_hidden_without_throttling() {
    let mut c = ready();
    c.act(Visibility(false), ms(20));
    assert!(c.act(Configure, ms(30)).render.is_some());
}

#[test]
fn skipped_render_with_requests_arms_host_frame() {
    let mut c = ready();
    assert_eq!(c.act(FrameRequested, ms(20)), render(ahead(ms(20))));
    assert_eq!(
        c.act(skipped(None), ms(21)),
        ClockActions {
            bufferless_commit: BufferlessCommit::FrameOnly,
            timer: Some(ms(1021)),
            ..NOTHING
        }
    );
    assert_eq!(c.act(FrameRequested, ms(22)), wait_until(ms(1021)));
    assert_eq!(c.act(FrameDone, ms(30)), client_frames());
}

#[test]
fn skipped_render_without_requests_commits_nothing() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(skipped(None), ms(21)), NOTHING);
    assert_eq!(c.act(Timer, ms(5000)), NOTHING);
}

#[test]
fn skipped_render_with_state_only_configure_sends_bufferless_ack() {
    let mut c = ready();
    assert_eq!(c.act(Configure, ms(20)), render(ahead(ms(20))));
    assert_eq!(
        c.act(skipped(Some(7)), ms(21)),
        ClockActions {
            bufferless_commit: BufferlessCommit::Ack(7),
            timer: Some(ms(1021)),
            ..NOTHING
        }
    );
}

#[test]
fn exhausted_waits_for_release() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(EXHAUSTED, ms(20)), NOTHING);
    assert_eq!(c.act(Poll, ms(20)), NOTHING);
    assert_eq!(c.act(Damage, ms(25)), NOTHING);
    assert_eq!(c.act(FrameDone, ms(26)), client_frames());
    assert_eq!(c.act(Configure, ms(27)), NOTHING);
    assert_eq!(c.act(BufferReleased, ms(30)), render(ahead(ms(30))));
}

#[test]
fn hidden_throttles_to_1hz() {
    let mut c = ready();
    assert_eq!(c.act(Visibility(false), ms(20)), NOTHING);
    assert_eq!(c.act(Damage, ms(30)), wait_until(ms(1000)));
    assert_eq!(c.act(Timer, ms(999)), wait_until(ms(1000)));
    assert_eq!(c.act(Timer, ms(1000)), render(ahead(ms(1000))));
    c.act(QUEUED, ms(1000));
    // Hosts answer the frame callbacks of hidden surfaces at once.
    assert_eq!(c.act(FrameDone, ms(1001)), client_frames());
    assert_eq!(c.act(Damage, ms(1002)), wait_until(ms(2000)));
    assert_eq!(c.act(FrameRequested, ms(1003)), wait_until(ms(2000)));
}

#[test]
fn hidden_frame_only_commits_are_throttled_too() {
    let mut c = ready();
    c.act(Visibility(false), ms(2000));
    assert_eq!(c.act(FrameRequested, ms(2000)), render(ahead(ms(2000))));
    c.act(skipped(None), ms(2001));
    assert_eq!(c.act(FrameDone, ms(2002)), client_frames());
    assert_eq!(c.act(FrameRequested, ms(2003)), wait_until(ms(3001)));
}

#[test]
fn visible_after_enter_leaves_hidden_throttle() {
    let mut c = ready();
    c.act(Visibility(false), ms(20));
    assert_eq!(c.act(Damage, ms(30)), wait_until(ms(1000)));
    assert_eq!(c.act(Visibility(true), ms(40)), render(ahead(ms(40))));
}

#[test]
fn failed_present_retries_from_the_timer_as_a_frame_done() {
    let mut c = ready();
    assert_eq!(c.act(FrameRequested, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    assert_eq!(
        c.act(FAILED, ms(21)),
        wait_until(ms(37)),
        "no render at once"
    );
    assert_eq!(c.consecutive_failures(), 1);
    assert_eq!(c.act(Damage, ms(22)), wait_until(ms(37)));
    assert_eq!(c.act(Configure, ms(23)), wait_until(ms(37)));
    assert_eq!(c.act(Timer, ms(30)), wait_until(ms(37)));
    assert_eq!(
        c.act(Timer, ms(37)),
        ClockActions {
            render: Some(ahead(ms(37))),
            send_client_frames: true,
            ..NOTHING
        }
    );
}

#[test]
fn retry_delay_doubles_up_to_starvation_and_resets_on_success() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    let mut now = 20;
    for delay in [16, 32, 64, 128, 256, 512, 1000, 1000] {
        let decision = c.act(FAILED, ms(now));
        assert_eq!(decision, wait_until(ms(now + delay)), "after {now} ms");
        now += delay;
        assert!(c.act(Timer, ms(now)).render.is_some());
    }
    assert_eq!(c.consecutive_failures(), 8);
    c.act(QUEUED, ms(now));
    assert_eq!(c.consecutive_failures(), 0);
    assert_eq!(c.act(FrameDone, ms(now + 10)), client_frames());
    assert_eq!(c.act(Damage, ms(now + 20)), render(ahead(ms(now + 20))));
    assert_eq!(c.act(FAILED, ms(now + 20)), wait_until(ms(now + 36)));
    assert_eq!(c.act(skipped(None), ms(now + 36)), NOTHING);
    assert_eq!(c.consecutive_failures(), 0);
}

#[test]
fn retry_timer_is_dropped_once_nothing_is_left_to_retry() {
    let mut c = ready();
    assert_eq!(c.act(FrameRequested, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(FAILED, ms(21)), wait_until(ms(37)));
    assert_eq!(
        c.act(FrameDone, ms(30)),
        client_frames(),
        "no wakeup at 37 ms"
    );
    assert_eq!(
        c.act(Damage, ms(32)),
        wait_until(ms(37)),
        "the backoff still holds"
    );
    assert!(c.act(Timer, ms(37)).render.is_some());
}

#[test]
fn a_passed_retry_delay_is_forgotten() {
    let mut c = ready();
    assert_eq!(c.act(FrameRequested, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(FAILED, ms(21)), wait_until(ms(37)));
    assert_eq!(c.act(FrameDone, ms(30)), client_frames());
    assert_eq!(
        c.act(Timer, ms(40)),
        NOTHING,
        "a wakeup with nothing to retry"
    );
    assert_eq!(c.act(Damage, ms(5000)), render(ahead(ms(5000))));
    assert_eq!(c.act(EXHAUSTED, ms(5000)), NOTHING);
    assert_eq!(
        c.act(Poll, ms(5000)),
        NOTHING,
        "no frame done without a present"
    );
}

#[test]
fn a_passed_retry_delay_leaves_no_wakeup_before_any_event() {
    let mut c = ready();
    assert_eq!(c.act(FrameRequested, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(FAILED, ms(21)), wait_until(ms(37)));
    assert_eq!(c.act(FrameDone, ms(30)), client_frames());
    assert_eq!(c.act(Damage, ms(5000)), render(ahead(ms(5000))));
    assert_eq!(c.act(EXHAUSTED, ms(5000)), NOTHING);
    assert_eq!(c.act(Poll, ms(5000)), NOTHING);
}

#[test]
fn a_passed_retry_delay_does_not_turn_the_throttle_into_a_frame_done() {
    let mut c = ready();
    assert_eq!(c.act(FrameRequested, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(FAILED, ms(21)), wait_until(ms(37)));
    assert_eq!(c.act(FrameDone, ms(30)), client_frames());
    assert_eq!(c.act(Visibility(false), ms(40)), NOTHING);
    assert_eq!(c.act(Damage, ms(500)), wait_until(ms(1000)));
    assert_eq!(c.act(Timer, ms(1000)), render(ahead(ms(1000))));
}

#[test]
fn starvation_during_a_retry_delay_keeps_the_backoff() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    c.act(QUEUED, ms(20));
    assert_eq!(
        c.act(Configure, ms(1010)),
        ClockActions {
            render: Some(ahead(ms(1010))),
            timer: Some(ms(1020)),
            ..NOTHING
        }
    );
    assert_eq!(c.act(FAILED, ms(1010)), wait_until(ms(1020)));
    assert_eq!(
        c.act(Timer, ms(1020)),
        ClockActions {
            send_client_frames: true,
            timer: Some(ms(1026)),
            ..NOTHING
        },
        "starved, but the retry is not due"
    );
    assert_eq!(
        c.act(Timer, ms(1026)),
        ClockActions {
            render: Some(ahead(ms(1026))),
            send_client_frames: true,
            ..NOTHING
        }
    );
}

#[test]
fn exhausted_after_a_failure_waits_for_release_not_the_retry() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(FAILED, ms(20)), wait_until(ms(36)));
    assert!(c.act(Timer, ms(36)).render.is_some());
    assert_eq!(c.act(EXHAUSTED, ms(36)), NOTHING);
    assert_eq!(c.act(Poll, ms(36)), NOTHING);
    assert_eq!(c.consecutive_failures(), 1, "exhaustion is not a failure");
    assert_eq!(c.act(BufferReleased, ms(40)), render(ahead(ms(40))));
}

#[test]
fn starvation_after_1s_sends_client_frames() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    c.act(QUEUED, ms(20));
    assert_eq!(c.act(Damage, ms(30)), wait_until(ms(1020)));
    assert_eq!(c.act(Timer, ms(500)), wait_until(ms(1020)));
    assert_eq!(
        c.act(Timer, ms(1020)),
        ClockActions {
            render: Some(ahead(ms(1020))),
            send_client_frames: true,
            ..NOTHING
        }
    );
}

#[test]
fn starvation_is_reported_as_a_pseudo_frame_done() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    c.act(QUEUED, ms(20));

    let actions = c.handle(Timer, ms(1020));

    assert!(actions.send_client_frames);
    assert_eq!(
        actions.diagnostics,
        [Diagnostic::Starved {
            waited: Duration::from_millis(1000)
        }]
    );
}

#[test]
fn a_retry_is_reported_as_a_pseudo_frame_done() {
    let mut c = ready();
    assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
    assert_eq!(c.act(FAILED, ms(20)), wait_until(ms(36)));

    let actions = c.handle(Timer, ms(36));

    assert!(actions.render.is_some() && actions.send_client_frames);
    assert_eq!(
        actions.diagnostics,
        [Diagnostic::RetriedAsFrameDone { failures: 1 }]
    );
}

#[test]
fn visibility_changes_are_reported_once_each() {
    let mut c = ready();

    let reported: Vec<Diagnostic> = [(true, 20), (false, 21), (false, 22), (true, 23)]
        .into_iter()
        .flat_map(|(visible, t)| c.handle(Visibility(visible), ms(t)).diagnostics)
        .collect();

    assert_eq!(
        reported,
        [
            Diagnostic::VisibilityChanged { visible: false },
            Diagnostic::VisibilityChanged { visible: true }
        ]
    );
}

#[test]
fn hidden_throttle_reports_each_deferral_once_and_its_end() {
    let mut c = ready();
    c.act(Visibility(false), ms(20));

    let mut reported = Vec::new();
    let mut on = |ev, t| {
        let actions = c.handle(ev, ms(t));
        reported.extend(actions.diagnostics.iter().copied());
        ClockActions {
            diagnostics: Vec::new(),
            ..actions
        }
    };
    assert_eq!(on(Damage, 30), wait_until(ms(1000)));
    assert_eq!(on(Damage, 40), wait_until(ms(1000)));
    assert_eq!(on(FrameRequested, 50), wait_until(ms(1000)));
    assert_eq!(on(Timer, 1000), render(ahead(ms(1000))));
    on(QUEUED, 1000);
    assert_eq!(on(FrameDone, 1001), client_frames());
    assert_eq!(on(Damage, 1002), wait_until(ms(2000)));

    assert_eq!(
        reported,
        [
            Diagnostic::ThrottleWait {
                wait: Duration::from_millis(970)
            },
            Diagnostic::ThrottlePassed,
            Diagnostic::ThrottleWait {
                wait: Duration::from_millis(998)
            },
        ],
        "once per interval, when the work arrives"
    );
}

#[test]
fn a_visible_clock_reports_nothing_else() {
    let mut c = ready();
    for (ev, t) in [
        (Damage, 20),
        (QUEUED, 20),
        (FrameRequested, 21),
        (FrameDone, 30),
        (Damage, 40),
        (skipped(None), 41),
        (Poll, 42),
        (FrameRequested, 43),
        (EXHAUSTED, 43),
        (BufferReleased, 44),
        (QUEUED, 44),
        (Configure, 50),
        (FAILED, 50),
        (Timer, 60),
    ] {
        assert_eq!(c.handle(ev, ms(t)).diagnostics, [], "{ev:?} at {t} ms");
    }
}

#[test]
fn session_and_hold_events_are_polls_to_a_host_clock() {
    for ev in [Pause, Resume { flip_pending: true }, Hold, Release] {
        let mut c = ready();
        assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
        c.act(QUEUED, ms(20));
        assert_eq!(c.act(ev, ms(30)), wait_until(ms(1020)), "{ev:?}");
        assert_eq!(
            c.act(FrameDone, ms(36)),
            client_frames(),
            "{ev:?} changed nothing"
        );
    }
}

/// The target presentation times of the host window's renders (ADR-006 decision 3): on the
/// grid of the host's last presentation and its refresh, 1/60 s while the host told none.
mod targets {
    use super::*;

    fn shown(at: MonoTime, refresh: Option<Duration>) -> ClockEvent {
        Shown { at, refresh }
    }

    const HOST_REFRESH: Duration = Duration::from_millis(8);

    #[test]
    fn a_host_frame_targets_the_hosts_next_refresh() {
        let mut c = ready();
        assert_eq!(c.act(shown(ms(10), Some(HOST_REFRESH)), ms(11)), NOTHING);
        assert_eq!(c.act(Damage, ms(12)), render(ms(18)));
        c.act(QUEUED, ms(12));
        c.act(shown(ms(18), Some(HOST_REFRESH)), ms(19));
        assert_eq!(c.act(FrameDone, ms(20)), client_frames());
        assert_eq!(
            c.act(Damage, ms(27)),
            render(ms(34)),
            "the first refresh of the host after now"
        );
    }

    #[test]
    fn without_the_hosts_presentation_a_frame_targets_a_60hz_refresh_ahead() {
        let mut c = ready();
        assert_eq!(
            c.act(Damage, ms(20)),
            render(
                ms(20)
                    .checked_add(Duration::from_nanos(16_666_667))
                    .unwrap()
            )
        );
    }

    #[test]
    fn a_zero_host_refresh_counts_as_unknown() {
        let mut c = ready();
        c.act(shown(ms(10), Some(Duration::ZERO)), ms(11));
        assert_eq!(c.act(Damage, ms(12)), render(ahead(ms(10))));
    }

    #[test]
    fn a_presentation_without_a_refresh_forgets_the_one_told_before() {
        let mut c = ready();
        c.act(shown(ms(10), Some(HOST_REFRESH)), ms(11));
        c.act(shown(ms(10), None), ms(11));
        assert_eq!(c.act(Damage, ms(12)), render(ahead(ms(10))));
    }

    #[test]
    fn a_configure_render_has_a_target() {
        let mut c = ready();
        c.act(shown(ms(10), Some(HOST_REFRESH)), ms(11));
        assert_eq!(c.act(Damage, ms(20)), render(ms(26)));
        c.act(QUEUED, ms(20));
        assert_eq!(
            c.act(Configure, ms(27)),
            ClockActions {
                render: Some(ms(34)),
                timer: Some(ms(1020)),
                ..NOTHING
            },
            "rendered while the frame callback is outstanding"
        );
    }

    #[test]
    fn host_targets_never_go_back() {
        let mut c = ready();
        assert_eq!(c.act(Damage, ms(20)), render(ahead(ms(20))));
        c.act(QUEUED, ms(20));
        c.act(Damage, ms(21));
        c.act(shown(ms(21), Some(HOST_REFRESH)), ms(22));
        assert_eq!(
            c.act(FrameDone, ms(22)),
            ClockActions {
                render: Some(ahead(ms(20))),
                send_client_frames: true,
                ..NOTHING
            },
            "the host's 8 ms would target 29 ms, before the 1/60 s guess"
        );
    }

    #[test]
    fn a_target_at_the_end_of_time_is_now() {
        let end = MonoTime::from_since_origin(Duration::MAX);
        let mut c = HostFrameClock::new(Duration::from_secs(1), Duration::from_secs(1));
        assert_eq!(c.act(Configure, end).render, Some(end));
    }

    /// The decisions of two clocks with the same past, one told `Shown`, the other `Poll`.
    fn shown_and_poll(past: impl Fn(&mut HostFrameClock), now: MonoTime) {
        let mut told = HostFrameClock::new(Duration::from_secs(1), Duration::from_secs(1));
        let mut polled = HostFrameClock::new(Duration::from_secs(1), Duration::from_secs(1));
        past(&mut told);
        past(&mut polled);
        let a = told.handle(shown(ms(15), Some(HOST_REFRESH)), now);
        let b = polled.handle(Poll, now);
        assert_eq!(a.render.is_some(), b.render.is_some(), "{a:?} {b:?}");
        assert_eq!(
            ClockActions { render: None, ..a },
            ClockActions { render: None, ..b }
        );
        assert_eq!(told.has_work(), polled.has_work());
        let a = told.handle(FrameDone, now);
        let b = polled.handle(FrameDone, now);
        assert_eq!(
            ClockActions { render: None, ..a },
            ClockActions { render: None, ..b },
            "the frame done still waited for"
        );
    }

    #[test]
    fn the_hosts_presentation_does_not_pace() {
        // A commit awaiting its frame done with damage and a client waiting; a hidden
        // window's throttle; a failed present's retry.
        shown_and_poll(
            |c| {
                c.handle(Configure, ms(0));
                c.handle(QUEUED, ms(0));
                c.handle(Visibility(true), ms(1));
                c.handle(Damage, ms(2));
                c.handle(FrameRequested, ms(3));
            },
            ms(16),
        );
        shown_and_poll(
            |c| {
                c.handle(Configure, ms(0));
                c.handle(QUEUED, ms(0));
                c.handle(FrameDone, ms(5));
                c.handle(Damage, ms(6));
            },
            ms(16),
        );
        shown_and_poll(
            |c| {
                c.handle(Configure, ms(0));
                c.handle(FAILED, ms(0));
            },
            ms(16),
        );
    }
}
