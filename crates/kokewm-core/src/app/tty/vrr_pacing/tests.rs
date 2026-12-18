// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the variable refresh a head's clock paces with, and its cursor's throttle
//! (m5a-tables 4.5).

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::{
    ClockEvent, FlipAlarm, FlipLimits, FrameClock as _, Grid, PresentOutcome, VariableRefresh,
    VblankClock,
};

use super::{HeadPacing, VrrDrive};
use crate::app::tty::vrr::VrrCapability;
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeError, VrrRangeSource};

/// DP-2's range at 144 Hz: 48-160 Hz, VRR's fastest the mode's 143.998 Hz.
const DP2: VrrCapability = VrrCapability::Capable {
    range: VrrRange {
        min_hz: 48,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    },
    max_mhz: 143_998,
};
/// 1 / 143.998 Hz, in whole nanoseconds.
const SHORTEST: Duration = Duration::from_nanos(6_944_540);
/// 1 / 48 Hz.
const LONGEST: Duration = Duration::from_nanos(20_833_333);
const VARIABLE: Grid = Grid::Variable {
    shown: None,
    shortest: SHORTEST,
};
const FIXED: Grid = Grid::Fixed {
    shown: None,
    refresh: SHORTEST,
};

fn s(secs: f64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs_f64(secs))
}

fn throttled(wait: Duration) -> Option<VariableRefresh> {
    Some(VariableRefresh {
        shortest: SHORTEST,
        cursor_wait: Some(wait),
    })
}

const FREE: Option<VariableRefresh> = Some(VariableRefresh {
    shortest: SHORTEST,
    cursor_wait: None,
});

fn active_head() -> (HeadPacing, VblankClock) {
    let mut pacing = HeadPacing::default();
    pacing.controller_mut().configure(
        crate::app::profiles::OutputPacingSettings {
            limiter: true,
            lfc_compensation: true,
            ..Default::default()
        },
        Default::default(),
    );
    let mut clock = VblankClock::new(
        SHORTEST,
        FlipLimits {
            late: Duration::from_millis(100),
            lost: Duration::from_secs(1),
        },
    );
    clock.set_variable(FREE);
    for i in 0..3 {
        let t = s(1.0 + f64::from(i) * 0.033);
        pacing
            .controller_mut()
            .on_fresh_submitted(t, true, DP2, VARIABLE, true, false);
        pacing
            .controller_mut()
            .on_flip_completed(t, Some(i), false, DP2, true);
        clock.handle(ClockEvent::Damage, t);
        clock.handle(ClockEvent::Presented(PresentOutcome::Queued), t);
        clock.handle(ClockEvent::FrameDone, t);
    }
    let deadline = pacing
        .controller_mut()
        .next_repeat_deadline(s(1.067), DP2, true, false);
    assert!(deadline.is_some());
    assert!(clock.set_repeat_deadline(deadline));
    pacing.controller_mut().mark_repeat_scheduled();
    (pacing, clock)
}

#[test]
#[cfg(feature = "testkit")]
fn only_a_new_eligible_buffer_bypasses_the_vrr_limiter() {
    use crate::app::clock::pinned::Pin;
    use crate::app::immediate::Immediate;
    use crate::config::VrrImmediatePolicy::{AboveCeiling, Always, Never};
    use crate::testkit::{client::ShmContents, fixture::Fixture};
    for (enabled, policy, interval_ms, bypass) in [
        (false, Always, 5, false),
        (true, Never, 5, false),
        (true, AboveCeiling, 10, false),
        (true, AboveCeiling, 5, true),
        (true, Always, 10, true),
    ] {
        let pin = Pin::at(s(1.0));
        let mut fixture = Fixture::new().unwrap();
        let mut client = fixture.connect().unwrap();
        let top = fixture.map_toplevel(&mut client).unwrap();
        let surface = fixture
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
        let _control = client.request_async(top);
        let (mut pacing, mut clock) = active_head();
        let mut source = enabled.then(Immediate::default);
        for i in 1..=8 {
            let at = s(1.067 - f64::from((8 - i) * interval_ms) / 1000.0);
            pin.set(at);
            client.attach_shm(top, ShmContents::Zero).unwrap();
            fixture.roundtrip(&mut client).unwrap();
            if i < 8
                && let Some(source) = &mut source
            {
                let _ = source.observe(Ok(&surface), clock.grid(), policy, at, |_| false);
            }
        }
        let now = s(1.067);
        let due = source
            .as_ref()
            .is_some_and(|p| p.due(clock.grid(), policy, now, |_| false));
        assert_eq!(due, bypass, "{enabled} {policy:?} {interval_ms}");
        pacing.controller_mut().set_async_active(due);
        clock.set_min_frame_interval(pacing.controller().min_frame_interval(DP2, true));
        let decision = super::redraw(&mut clock, ClockEvent::Damage, true, now);
        assert_eq!(decision.render.is_some(), bypass);
        assert_eq!(clock.is_limiter_holding(), !bypass);
        if let Some(source) = &mut source {
            assert_eq!(
                source
                    .observe(Ok(&surface), clock.grid(), policy, now, |_| false)
                    .is_ok(),
                bypass
            );
            assert!(!source.due(clock.grid(), policy, now, |_| false));
        }
    }
}

#[test]
fn mixed_damage_remembers_each_head_during_a_flip_before_the_cap_takes_effect() {
    for initially_variable in [false, true] {
        for also_scene in [false, true] {
            let (_, mut a) = active_head();
            let (_, mut b) = active_head();
            for clock in [&mut a, &mut b] {
                if !initially_variable {
                    clock.set_variable(None);
                }
                clock.handle(ClockEvent::Damage, s(1.100));
                clock.handle(ClockEvent::Presented(PresentOutcome::Queued), s(1.100));
            }
            if also_scene {
                a.handle(ClockEvent::Damage, s(1.101));
            }
            let iteration = ClockEvent::Damage;
            for (clock, scene_changed) in [(&mut a, false), (&mut b, true)] {
                assert!(
                    super::redraw(clock, iteration, scene_changed, s(1.102))
                        .render
                        .is_none()
                );
                clock.set_variable(FREE);
                clock.set_min_frame_interval(Some(Duration::from_secs(1)));
            }
            for (clock, has_scene) in [(&mut a, also_scene), (&mut b, true)] {
                let d = clock.complete_flip(s(1.107), s(1.107));
                assert_eq!(
                    d.render.is_some(),
                    !has_scene,
                    "VRR initially {initially_variable}"
                );
                assert_eq!(d.timer, has_scene.then_some(s(2.100)));
                assert_eq!(clock.take_limiter_hold_entered(), has_scene);
                if !has_scene {
                    assert_eq!(
                        clock.handle(ClockEvent::Damage, s(1.108)).timer,
                        Some(s(2.100))
                    );
                }
            }
        }
    }
}

#[test]
fn an_uncapped_head_keeps_its_normal_cursor_throttle_and_mixed_redraw_urgency() {
    for (iteration, immediate) in [(ClockEvent::CursorMoved, false), (ClockEvent::Damage, true)] {
        let (_, mut clock) = active_head();
        clock.set_variable(throttled(LONGEST));
        let d = super::redraw(&mut clock, iteration, false, s(1.067));
        assert_eq!(d.render.is_some(), immediate);
        assert_eq!(clock.holds_cursor(), !immediate);
    }
}

#[test]
fn mixed_damage_keeps_only_the_scene_head_capped() {
    let (_, mut cursor) = active_head();
    let (_, mut scene) = active_head();
    for clock in [&mut cursor, &mut scene] {
        clock.set_repeat_deadline(None);
        clock.set_min_frame_interval(Some(Duration::from_secs(1)));
    }
    let now = s(1.067);
    let iteration = ClockEvent::Damage;
    let scene_result = super::redraw(&mut scene, iteration, true, now);
    assert_eq!(scene_result.timer, Some(s(2.066)));
    assert!(scene.take_limiter_hold_entered());
    let cursor_result = super::redraw(&mut cursor, iteration, false, now);
    assert!(cursor_result.render.is_some());
    assert_eq!(cursor_result.timer, None);
    assert!(!cursor.take_limiter_hold_entered());
}

fn pending_fixed_hold(tuning: crate::config::VrrPacingTuning) -> super::HeadVrrPacing {
    use koke_timing::FlickerPolicyMode;
    let mut controller = super::HeadVrrPacing::default();
    controller.configure(
        crate::app::profiles::OutputPacingSettings {
            flicker: FlickerPolicyMode::HoldFixed,
            ..Default::default()
        },
        tuning,
    );
    for at in [1.0, 1.008, 1.024, 1.032, 1.048] {
        controller.on_fresh_submitted(s(at), true, DP2, VARIABLE, true, false);
    }
    assert!(controller.suppress_vrr(VARIABLE, true));
    controller.set_async_active(true);
    assert!(!controller.suppress_vrr(VARIABLE, true));
    let diag = controller.diagnostics("A".into(), s(1.048), DP2, true, Some(true), 0);
    assert!(!diag.stability.active);
    assert!(!diag.stability.suppress_vrr);
    controller.set_async_active(false);
    assert!(controller.suppress_vrr(VARIABLE, true));
    controller
}

fn held_fixed(tuning: crate::config::VrrPacingTuning) -> super::HeadVrrPacing {
    let mut controller = pending_fixed_hold(tuning);
    controller.on_transition(koke_timing::LfcCancelReason::VrrTransition);
    controller
}

#[test]
fn a_hitch_before_the_first_fixed_flip_preserves_the_pending_hold() {
    let mut controller = pending_fixed_hold(Default::default());
    controller.on_fresh_submitted(s(1.308), true, DP2, VARIABLE, true, false);
    assert!(controller.suppress_vrr(VARIABLE, true));
    controller.on_transition(koke_timing::LfcCancelReason::VrrTransition);
    assert!(controller.suppress_vrr(FIXED, true));
}

#[test]
fn a_hitch_after_vrr_returns_preserves_only_recent_hold_backoff() {
    use koke_timing::LfcCancelReason;
    let ms = |t| MonoTime::from_since_origin(Duration::from_millis(t));
    for (gap, expected_dwell) in [(260, 1000), (510, 500)] {
        let mut controller = held_fixed(crate::config::VrrPacingTuning {
            stability_exit_frames: 1,
            ..Default::default()
        });
        for at in (1068..=1548).step_by(20) {
            controller.on_fresh_submitted(ms(at), true, DP2, FIXED, true, false);
        }
        assert!(!controller.suppress_vrr(FIXED, true));
        controller.on_transition(LfcCancelReason::VrrTransition);
        controller.on_fresh_submitted(ms(1564), true, DP2, VARIABLE, true, false);
        let resumed = 1564 + gap;
        for offset in [0, 8, 24, 32, 48] {
            controller.on_fresh_submitted(ms(resumed + offset), true, DP2, VARIABLE, true, false);
        }
        assert!(controller.suppress_vrr(VARIABLE, true));
        controller.on_transition(LfcCancelReason::VrrTransition);
        for elapsed in (20..=expected_dwell).step_by(20) {
            let now = ms(resumed + 48 + elapsed);
            controller.on_fresh_submitted(now, true, DP2, FIXED, true, false);
            assert_eq!(
                controller.suppress_vrr(FIXED, true),
                elapsed < expected_dwell,
                "gap {gap} ms, elapsed {elapsed} ms"
            );
        }
    }
}

#[test]
fn fixed_hold_survives_a_hitch_but_restarts_the_stable_streak() {
    let mut controller = held_fixed(crate::config::VrrPacingTuning {
        stability_exit_frames: 3,
        ..Default::default()
    });
    controller.on_fresh_submitted(s(1.064), true, DP2, FIXED, true, false);
    // A 260 ms gap before the 500 ms dwell ends, then two stable intervals after it.
    for i in 0..=15 {
        let now = s(1.324 + f64::from(i) * 0.016);
        controller.on_fresh_submitted(now, true, DP2, FIXED, true, false);
        assert!(controller.suppress_vrr(FIXED, true), "frame {i}");
    }
    // A second hitch breaks that streak. The first submission is only a new baseline.
    for i in 0..=3 {
        let now = s(1.824 + f64::from(i) * 0.016);
        controller.on_fresh_submitted(now, true, DP2, FIXED, true, false);
        assert_eq!(controller.suppress_vrr(FIXED, true), i < 3);
    }
}

#[test]
fn scene_transitions_clear_a_fixed_hold_and_idle_clears_clamp() {
    use koke_timing::{FlickerPolicyMode, LfcCancelReason};
    for reason in [
        LfcCancelReason::FocusOrModeTransition,
        LfcCancelReason::PausedOrHeld,
    ] {
        let mut controller = held_fixed(Default::default());
        controller.on_transition(reason);
        assert!(!controller.suppress_vrr(FIXED, true));
    }
    let mut controller = super::HeadVrrPacing::default();
    controller.configure(
        crate::app::profiles::OutputPacingSettings {
            flicker: FlickerPolicyMode::Clamp,
            lfc_compensation: true,
            ..Default::default()
        },
        Default::default(),
    );
    for at in [1.0, 1.008, 1.024, 1.032, 1.048] {
        controller.on_fresh_submitted(s(at), true, DP2, VARIABLE, true, false);
    }
    assert!(controller.min_frame_interval(DP2, true).is_some());
    let now = s(1.308);
    controller.on_fresh_submitted(now, true, DP2, VARIABLE, true, false);
    assert_eq!(controller.min_frame_interval(DP2, true), None);
    assert_eq!(controller.next_repeat_deadline(now, DP2, true, false), None);
}

#[test]
fn fixed_refresh_recovers_from_a_quantized_sixty_fps_stream_after_dwell() {
    let mut controller = held_fixed(Default::default());
    let mut now = s(1.048);
    for i in 0..48 {
        let us = [13_890, 13_890, 20_830, 13_890, 13_890, 20_840][i % 6];
        now = now.checked_add(Duration::from_micros(us)).unwrap();
        controller.on_fresh_submitted(now, true, DP2, FIXED, true, false);
        if i < 32 {
            assert!(
                controller.suppress_vrr(FIXED, true),
                "dwell and stable streak at {i}"
            );
        }
    }
    assert!(!controller.suppress_vrr(FIXED, true));
}

#[test]
fn fixed_async_buffers_preserve_the_hold_across_cooldowns_and_count_toward_release() {
    use crate::output::vrr::{VrrAsk, VrrDebounce};
    let dwell = VrrDebounce::COOLDOWN * 2;
    let mut controller = held_fixed(crate::config::VrrPacingTuning {
        stability_min_dwell: dwell,
        stability_exit_frames: 8,
        ..Default::default()
    });
    let mut policy = VrrDebounce::default();
    policy.follow(VrrAsk::Enter, s(1.0));
    let mut now = s(1.048);
    policy.follow(VrrAsk::Forbidden, now);
    let release_after = now.checked_add(dwell).unwrap();
    let mut stable = 0;
    for i in 0..140 {
        now = now.checked_add(Duration::from_micros(16_667)).unwrap();
        for fresh in [true, false] {
            controller.set_async_active(fresh);
            let ask = if controller.suppress_vrr(FIXED, true) {
                VrrAsk::Forbidden
            } else {
                VrrAsk::Enter
            };
            policy.follow(ask, now);
            assert_eq!(policy.wanted(), stable >= 8, "frame {i}, fresh {fresh}");
            let diag = controller.diagnostics("A".into(), now, DP2, false, Some(true), 0);
            assert_eq!(diag.async_active, fresh);
            assert_eq!(diag.stability.active, stable < 8);
            assert_eq!(diag.stability.suppress_vrr, stable < 8);
            if policy.wanted() {
                assert!(!fresh);
                return;
            }
            if fresh {
                controller.on_fresh_submitted(now, true, DP2, FIXED, true, true);
                if now >= release_after {
                    stable += 1;
                }
            } else {
                controller.on_flip_completed(now, Some(i), false, DP2, false);
            }
        }
    }
    panic!("stable fixed-grid submissions never released the hold");
}

#[test]
fn an_accepted_capped_async_probe_cannot_schedule_a_repeat() {
    let (mut pacing, _) = active_head();
    let c = pacing.controller_mut();
    let t = s(1.099);
    assert!(c.min_frame_interval(DP2, true).is_some());
    c.on_fresh_damage();
    c.on_fresh_submitted(t, true, DP2, VARIABLE, true, true);
    c.set_async_active(false);
    c.on_flip_completed(t, Some(3), false, DP2, true);
    assert_eq!(c.next_repeat_deadline(t, DP2, true, false), None);
    let t = s(1.132);
    c.on_fresh_submitted(t, true, DP2, VARIABLE, true, false);
    c.on_flip_completed(t, Some(4), false, DP2, true);
    assert!(c.next_repeat_deadline(t, DP2, true, false).is_some());
}

#[test]
fn a_per_frame_async_gate_cancels_only_the_current_scene_and_keeps_cadence() {
    let (mut pacing, _) = active_head();
    let c = pacing.controller_mut();
    c.set_async_active(true);
    assert_eq!(c.min_frame_interval(DP2, true), None);
    assert_eq!(c.next_repeat_deadline(s(1.068), DP2, true, false), None);
    c.set_async_active(false);
    assert!(c.min_frame_interval(DP2, true).is_some());
    assert_eq!(c.next_repeat_deadline(s(1.069), DP2, true, false), None);
    let diag = c.diagnostics("A".into(), s(1.069), DP2, true, Some(true), 0);
    assert_eq!(diag.counters.repeat_flips_cancelled, 1);
    assert!(diag.estimated_cadence.fresh_scene_fps_mhz.is_some());
    for i in 3..7 {
        let t = s(1.0 + f64::from(i) * 0.033);
        c.set_async_active(i % 2 == 1);
        c.on_fresh_submitted(t, true, DP2, VARIABLE, true, i % 2 == 1);
        c.set_async_active(false);
        c.on_flip_completed(t, Some(i), false, DP2, true);
        assert_eq!(
            c.next_repeat_deadline(t, DP2, true, false).is_some(),
            i % 2 == 0
        );
    }
}

#[test]
fn lfc_sequence_gaps_are_inferred_and_an_explicit_override_can_repeat() {
    for guard in [true, false] {
        let mut c = super::HeadVrrPacing::default();
        let mut tuning = crate::config::VrrPacingTuning::default();
        assert!(tuning.lfc_driver_guard);
        tuning.lfc_driver_guard = guard;
        c.configure(
            crate::app::profiles::OutputPacingSettings {
                lfc_compensation: true,
                ..Default::default()
            },
            tuning,
        );
        for i in 0..3 {
            let t = s(1.0 + f64::from(i) * 0.050);
            c.on_fresh_submitted(t, true, DP2, VARIABLE, true, false);
            c.on_flip_completed(t, Some(10 + i * 3), false, DP2, true);
        }
        let now = s(1.101);
        let deadline = c.next_repeat_deadline(now, DP2, true, false);
        assert_eq!(deadline.is_some(), !guard);
        let diag = c.diagnostics("A".into(), now, DP2, true, Some(true), 0);
        assert_eq!(diag.lfc.driver_guarded, guard);
        assert_eq!(diag.lfc.evidence, "inferred");
        assert_eq!(diag.estimated_cadence.fresh_scene_fps_mhz, Some(20_000));
        assert_eq!(diag.counters.driver_guard_suppressions, u64::from(guard));
        if let Some(due) = deadline {
            c.mark_repeat_scheduled();
            c.repeat_queued();
            assert_eq!(
                c.diagnostics("A".into(), due, DP2, true, Some(true), 0)
                    .lfc
                    .evidence,
                "inferred"
            );
            c.on_flip_completed(due, Some(17), true, DP2, true);
            let diag = c.diagnostics("A".into(), due, DP2, true, Some(true), 0);
            assert_eq!(diag.lfc.evidence, "observed");
            assert_eq!(diag.counters.fresh_frames, 3);
            assert_eq!(diag.counters.repeat_flips_completed, 1);
        }
    }
}

#[test]
fn refused_repeat_drops_the_scene_budget_and_preserves_callback_and_damage_progress() {
    let (mut pacing, mut clock) = active_head();
    let due = clock.handle(ClockEvent::Poll, s(1.067)).timer.unwrap();
    clock.handle(ClockEvent::Timer, due);
    assert!(clock.take_repeat_due());
    let callback = clock.handle(ClockEvent::FrameRequested, due).timer.unwrap();
    let decision = pacing.repeat_presented(&mut clock, false, callback);
    assert!(decision.send_client_frames);
    assert_eq!(decision.timer, None);
    assert_eq!(clock.consecutive_failures(), 0);
    assert!(!clock.retrying());
    assert_eq!(
        pacing
            .controller_mut()
            .next_repeat_deadline(callback, DP2, true, false),
        None
    );
    let diag = pacing
        .controller()
        .diagnostics("DP-2".into(), callback, DP2, true, None, 0);
    assert_eq!(diag.counters.fresh_frames, 3);
    assert_eq!(diag.counters.repeat_flips_cancelled, 1);
    assert_eq!(diag.counters.repeat_flips_completed, 0);
    assert!(clock.handle(ClockEvent::Damage, callback).render.is_some());
}

#[test]
fn waking_without_a_pause_clears_cadence_repeats_and_scene_holds() {
    for held in [false, true] {
        let (mut pacing, mut clock) = active_head();
        clock.set_min_frame_interval(Some(Duration::from_secs(1)));
        if held {
            assert_eq!(
                clock.handle(ClockEvent::Damage, s(1.067)).timer,
                Some(s(2.066))
            );
        }
        let now = s(1.068);
        let decision = pacing.woke(&mut clock, now);
        assert_eq!(decision.timer, None);
        assert_eq!(clock.last_fresh_anchor(), None);
        assert_eq!(
            pacing
                .controller_mut()
                .next_repeat_deadline(now, DP2, true, false),
            None
        );
        let diag = pacing
            .controller()
            .diagnostics("DP-2".into(), now, DP2, true, None, 0);
        assert_eq!(diag.estimated_cadence.fresh_scene_fps_mhz, None);
        assert_eq!(diag.counters.fresh_frames, 3);
        assert!(clock.handle(ClockEvent::Damage, now).render.is_some());
    }
}

#[test]
fn waking_with_a_queued_repeat_preserves_the_original_flip_watchdog() {
    let (mut pacing, mut clock) = active_head();
    let due = clock.handle(ClockEvent::Poll, s(1.067)).timer.unwrap();
    clock.handle(ClockEvent::Timer, due);
    assert!(clock.take_repeat_due());
    pacing.controller_mut().repeat_queued();
    let watchdog = clock
        .handle_repeat_presented(PresentOutcome::Queued, due)
        .timer
        .unwrap();
    let decision = pacing.woke(&mut clock, s(1.090));
    assert_eq!(decision.timer, Some(watchdog));
    assert_eq!(
        clock.handle(ClockEvent::Timer, watchdog).alarm,
        Some(FlipAlarm::Late)
    );
    let done = clock.complete_flip(watchdog, watchdog);
    assert!(!done.send_client_frames);
    assert_eq!(done.timer, None);
}

#[test]
fn the_last_repeat_delivers_a_due_callback_and_the_watchdog_alarm_together() {
    let (_, mut clock) = active_head();
    let due = clock.handle(ClockEvent::Poll, s(1.067)).timer.unwrap();
    clock.handle(ClockEvent::Timer, due);
    assert!(clock.take_repeat_due());
    let watchdog = clock
        .handle_repeat_presented(PresentOutcome::Queued, due)
        .timer
        .unwrap();
    clock.handle(ClockEvent::FrameRequested, due);
    let d = clock.complete_flip(watchdog, watchdog);
    assert_eq!(d.alarm, Some(FlipAlarm::Late));
    assert!(d.send_client_frames);
    assert_eq!(d.timer, None);
    assert!(!clock.handle(ClockEvent::Poll, watchdog).send_client_frames);
}

/// m5a-tables 4.5's rows, and m5a-plan 3 の 19: only VRR applied paces at a variable refresh
/// (the shortest interval of the range in the mode), and the cursor waits only while the
/// content runs at the rate VRR gives it.
#[test]
fn the_table_of_the_cursors_throttle() {
    let requests = VrrDrive {
        content_requests: true,
        always: false,
    };
    let always = VrrDrive {
        content_requests: false,
        always: true,
    };
    let neither = VrrDrive {
        content_requests: false,
        always: false,
    };
    // (what, applied, drive, content last changed, now, the variable refresh)
    let rows = [
        ("not applied", Some(false), requests, None, s(10.0), None),
        ("no flip yet", None, requests, None, s(10.0), None),
        (
            "the content requests VRR",
            Some(true),
            requests,
            None,
            s(10.0),
            throttled(LONGEST),
        ),
        (
            "always, content in the last second",
            Some(true),
            always,
            Some(s(9.5)),
            s(10.0),
            throttled(LONGEST),
        ),
        (
            "always, the content still for a second",
            Some(true),
            always,
            Some(s(9.0)),
            s(10.0),
            FREE,
        ),
        (
            "always, no content ever",
            Some(true),
            always,
            None,
            s(10.0),
            FREE,
        ),
        (
            "neither (VRR leaving)",
            Some(true),
            neither,
            Some(s(9.9)),
            s(10.0),
            FREE,
        ),
    ];
    for (what, applied, drive, content_at, now, expected) in rows {
        let mut pacing = HeadPacing::default();
        pacing.set_drive(drive);
        if let Some(at) = content_at {
            pacing.content_changed(at);
        }
        assert_eq!(pacing.variable(applied, DP2, None, now), expected, "{what}");
    }
}

/// `[vrr] cursor_max_interval_ms` shortens the cursor's wait, never lengthens it past the
/// longest interval of the range.
#[test]
fn the_cursors_longest_wait_can_be_shortened() {
    let pacing = HeadPacing::default();
    let now = s(1.0);
    let short = Duration::from_millis(10);
    assert_eq!(
        pacing.variable(Some(true), DP2, Some(short), now),
        throttled(short)
    );
    assert_eq!(
        pacing.variable(Some(true), DP2, Some(Duration::from_millis(50)), now),
        throttled(LONGEST)
    );
}

/// A head that cannot run at a variable refresh paces at its fixed refresh, whatever its last
/// flip says (a presenter of another monitor's).
#[test]
fn a_head_that_cannot_vary_paces_at_its_fixed_refresh() {
    let pacing = HeadPacing::default();
    for capability in [
        VrrCapability::NotCapable,
        VrrCapability::NoRange(None),
        VrrCapability::NoRange(Some(VrrRangeError::NoBaseBlock)),
    ] {
        assert_eq!(
            pacing.variable(Some(true), capability, None, s(1.0)),
            None,
            "{capability:?}"
        );
    }
}

#[test]
fn pacing_cancels_on_focus_failure_and_async_without_crossing_heads() {
    use super::HeadVrrPacing;
    use crate::app::profiles::OutputPacingSettings;
    use crate::wm::WindowId;
    let mut a = HeadVrrPacing::default();
    let b = HeadVrrPacing::default();
    let settings = OutputPacingSettings {
        limiter: true,
        lfc_compensation: true,
        ..Default::default()
    };
    a.configure(settings, Default::default());
    let focus = Some(WindowId::from_parts(1, 1));
    assert!(a.follow_focus(focus));
    assert!(!a.follow_focus(focus));
    assert!(a.min_frame_interval(DP2, true).is_some());
    assert_eq!(b.min_frame_interval(DP2, true), None);
    for i in 0..3 {
        let t = s(1.0 + f64::from(i) * 0.033);
        a.on_fresh_submitted(t, true, DP2, VARIABLE, true, false);
        a.on_flip_completed(t, Some(i), false, DP2, true);
    }
    let now = s(1.067);
    assert!(a.next_repeat_deadline(now, DP2, true, false).is_some());
    a.mark_repeat_scheduled();
    a.on_present_failed();
    assert_eq!(a.next_repeat_deadline(now, DP2, true, false), None);
    a.set_async_active(true);
    assert!(a.min_frame_interval(DP2, true).is_none());
    a.set_async_active(false);
    assert!(a.follow_focus(None));
    let diag = a.diagnostics("DP-2".into(), now, DP2, true, None, 0);
    assert_eq!(diag.counters.fresh_frames, 3);
    assert_eq!(diag.counters.direct_scanout_fresh_frames, 3);
    assert_eq!(diag.counters.repeat_flips_cancelled, 1);
    assert_eq!(diag.estimated_cadence.fresh_scene_fps_mhz, None);
    assert!(!diag.stability.suppress_vrr);
}
