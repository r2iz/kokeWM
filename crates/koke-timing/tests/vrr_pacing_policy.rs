// SPDX-License-Identifier: GPL-3.0-or-later
//! VRR-aware FPS limiter, LFC diagnostics/software compensation, flicker stability policy,
//! and `VblankClock` deadline/repeat integration tests.

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::ClockEvent::{self, *};
use koke_timing::{
    FlickerPolicyMode, FlipLimits, FrameClock, Grid, LfcCancelReason, LfcConfig, LfcController,
    LfcEvidence, LfcReason, LimiterDecision, LimiterInactiveReason, PresentOutcome,
    StabilityConfig, StabilityController, StabilityReason, VariableRefresh, VblankClock,
    VrrLimiter, VrrLimiterConfig, VrrRangeHz,
};

const QUEUED: ClockEvent = Presented(PresentOutcome::Queued);
const FAILED: ClockEvent = Presented(PresentOutcome::Failed);
const VARIABLE: Grid = Grid::Variable {
    shown: None,
    shortest: Duration::from_nanos(6_944_444),
};

const LIMITS: FlipLimits = FlipLimits {
    late: Duration::from_secs(1),
    lost: Duration::from_secs(12),
};

/// 48–144 Hz VRR panel (mode at 144 Hz).
const RANGE_48_144: VrrRangeHz = VrrRangeHz {
    min_hz: 48,
    max_mhz: 144_000,
};

fn ms(n: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(n))
}

fn us(n: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_micros(n))
}

fn shown(at: MonoTime) -> ClockEvent {
    Shown { at, refresh: None }
}

fn vrr_144() -> VariableRefresh {
    VariableRefresh {
        shortest: RANGE_48_144.shortest_interval().unwrap(),
        cursor_wait: None,
    }
}

#[test]
fn limiter_is_off_by_default_and_respects_headroom_and_boundaries() {
    let default_cfg = VrrLimiterConfig::default();
    assert!(!default_cfg.enabled);

    let mut limiter = VrrLimiter::new(default_cfg);
    assert_eq!(
        limiter.min_interval(Some(RANGE_48_144), true, false),
        Err(LimiterInactiveReason::Disabled)
    );
    assert_eq!(
        limiter.evaluate(ms(105), Some(ms(100)), Some(RANGE_48_144), true, false),
        LimiterDecision::Allow
    );

    // Enabled with default 3 Hz headroom on 144 Hz -> 141 Hz cap.
    limiter.set_config(VrrLimiterConfig {
        enabled: true,
        max_fps_mhz: None,
        headroom_mhz: 3_000,
        hysteresis: Duration::from_micros(500),
    });
    assert_eq!(limiter.effective_cap_mhz(Some(RANGE_48_144)), Some(141_000));

    // Explicit cap above max - headroom is clamped to max - headroom.
    limiter.set_config(VrrLimiterConfig {
        enabled: true,
        max_fps_mhz: Some(200_000),
        headroom_mhz: 4_000,
        hysteresis: Duration::from_micros(500),
    });
    assert_eq!(limiter.effective_cap_mhz(Some(RANGE_48_144)), Some(140_000));

    // Explicit cap near and below max - headroom is respected.
    limiter.set_config(VrrLimiterConfig {
        enabled: true,
        max_fps_mhz: Some(120_000),
        headroom_mhz: 3_000,
        hysteresis: Duration::from_micros(500),
    });
    assert_eq!(limiter.effective_cap_mhz(Some(RANGE_48_144)), Some(120_000));
    let expected_interval = Duration::from_nanos(8_333_334);
    assert_eq!(
        limiter.min_interval(Some(RANGE_48_144), true, false),
        Ok(expected_interval)
    );

    // Explicit cap below min_hz (e.g. 30 Hz on 48-144 Hz) is allowed and produces 33.33 ms interval.
    limiter.set_config(VrrLimiterConfig {
        enabled: true,
        max_fps_mhz: Some(30_000),
        headroom_mhz: 3_000,
        hysteresis: Duration::from_micros(500),
    });
    assert_eq!(limiter.effective_cap_mhz(Some(RANGE_48_144)), Some(30_000));

    // VRR off -> limiter inactive.
    assert_eq!(
        limiter.min_interval(Some(RANGE_48_144), false, false),
        Err(LimiterInactiveReason::VrrNotApplied)
    );
    assert_eq!(
        limiter.evaluate(ms(101), Some(ms(100)), Some(RANGE_48_144), false, false),
        LimiterDecision::Allow
    );

    // Async/tearing active -> limiter does not interfere with async path.
    assert_eq!(
        limiter.min_interval(Some(RANGE_48_144), true, true),
        Err(LimiterInactiveReason::AsyncBypass)
    );
    assert_eq!(
        limiter.evaluate(ms(101), Some(ms(100)), Some(RANGE_48_144), true, true),
        LimiterDecision::Allow
    );
}

#[test]
fn limiter_holds_to_deadline_applies_hysteresis_and_measures_deadline_error() {
    let mut limiter = VrrLimiter::new(VrrLimiterConfig {
        enabled: true,
        max_fps_mhz: Some(100_000), // 10 ms interval
        headroom_mhz: 3_000,
        hysteresis: Duration::from_micros(500),
    });

    // Anchor at 100 ms -> next allowed at 110 ms.
    assert_eq!(
        limiter.evaluate(ms(104), Some(ms(100)), Some(RANGE_48_144), true, false),
        LimiterDecision::HoldUntil(ms(110))
    );
    assert!(limiter.is_active());
    assert_eq!(limiter.holds(), 1);

    // At 109.6 ms (within 500 us hysteresis while active), still holds to 110 ms.
    assert_eq!(
        limiter.evaluate(us(109_600), Some(ms(100)), Some(RANGE_48_144), true, false),
        LimiterDecision::HoldUntil(ms(110))
    );

    // At 110 ms, allows immediately.
    assert_eq!(
        limiter.evaluate(ms(110), Some(ms(100)), Some(RANGE_48_144), true, false),
        LimiterDecision::Allow
    );

    // Slow content (150 ms > 110 ms + hysteresis) releases active state cleanly.
    assert_eq!(
        limiter.evaluate(ms(150), Some(ms(100)), Some(RANGE_48_144), true, false),
        LimiterDecision::Allow
    );
    assert!(!limiter.is_active());

    // Measure deadline error (late, on-time, early).
    limiter.record_deadline_error(ms(110), us(110_250));
    limiter.record_deadline_error(ms(120), ms(120));
    limiter.record_deadline_error(ms(130), us(129_900));
    let summary = limiter.deadline_error();
    assert_eq!(summary.samples, 3);
    assert_eq!(summary.last_ns, Some(-100_000));
    assert_eq!(summary.min_ns, Some(-100_000));
    assert_eq!(summary.max_ns, Some(250_000));
    assert_eq!(summary.late_samples, 1);
    assert_eq!(summary.early_samples, 1);
    assert_eq!(summary.p95_abs_ns, Some(250_000));
}

#[test]
fn lfc_labels_inferred_vs_observed_and_tracks_direct_scanout_separately() {
    let cfg = LfcConfig::default();
    assert!(!cfg.compensation_enabled);
    assert!(cfg.driver_duplication_guard);

    let mut lfc = LfcController::new(cfg);

    // In-range 90 Hz direct scanout (~11.1 ms intervals): no LFC.
    for i in 0..4u64 {
        let t = us(1_000_000 + i * 11_111);
        lfc.record_fresh_scene(t, true, Some(RANGE_48_144), true);
        lfc.record_flip_completion(
            us(1_000_000 + i * 11_111 + 500),
            Some(i as u32 + 1),
            false,
            Some(RANGE_48_144),
            true,
        );
    }
    let diag = lfc.diagnostic(us(1_040_000), Some(RANGE_48_144), true, false);
    assert!(!diag.active);
    assert_eq!(diag.evidence, LfcEvidence::None);
    assert_eq!(diag.reason, LfcReason::InRange);
    assert_eq!(lfc.counters().fresh_frames, 4);
    assert_eq!(lfc.counters().direct_scanout_fresh_frames, 4);

    // Drop to 30 Hz (~33.3 ms intervals, below 48 Hz min_hz) with compensation OFF.
    // Enter hysteresis requires 2 low-cadence intervals.
    lfc.record_fresh_scene(ms(1075), true, Some(RANGE_48_144), true);
    lfc.record_fresh_scene(ms(1108), true, Some(RANGE_48_144), true);
    let diag = lfc.diagnostic(ms(1110), Some(RANGE_48_144), true, false);
    assert!(diag.active);
    assert_eq!(
        diag.evidence,
        LfcEvidence::Inferred,
        "must never claim observed without direct repetition evidence"
    );
    assert_eq!(diag.reason, LfcReason::BelowMinHzInferred);
    assert!(diag.multiplier >= 2);
    assert_eq!(
        lfc.next_repeat_deadline(ms(1110), Some(RANGE_48_144), true, false, false),
        None,
        "compensation is off by default"
    );

    // Near boundary (49 Hz, within exit margin of 2 Hz above 48 Hz) stays in LFC (hysteresis).
    lfc.record_fresh_scene(us(1_128_408), false, Some(RANGE_48_144), true); // ~20.4 ms (~49 Hz)
    assert!(
        lfc.diagnostic(us(1_130_000), Some(RANGE_48_144), true, false)
            .active
    );

    // Clearly above min_hz + exit_margin (60 Hz = 16.6 ms) exits LFC.
    lfc.record_fresh_scene(us(1_145_000), false, Some(RANGE_48_144), true);
    let diag = lfc.diagnostic(us(1_146_000), Some(RANGE_48_144), true, false);
    assert!(!diag.active);
    assert_eq!(diag.evidence, LfcEvidence::None);
}

#[test]
fn lfc_software_compensation_bounds_repeats_guards_idle_and_does_not_inflate_fresh_count() {
    let mut lfc = LfcController::new(LfcConfig {
        compensation_enabled: true,
        max_repeats_per_frame: 2,
        active_window: Duration::from_millis(120),
        enter_hysteresis_frames: 2,
        exit_margin_mhz: 2_000,
        driver_duplication_guard: true,
    });

    // Establish 20 Hz active low-cadence content (50 ms intervals).
    lfc.record_fresh_scene(ms(100), false, Some(RANGE_48_144), true);
    lfc.record_flip_completion(ms(101), Some(1), false, Some(RANGE_48_144), true);
    lfc.record_fresh_scene(ms(150), false, Some(RANGE_48_144), true);
    lfc.record_flip_completion(ms(151), Some(2), false, Some(RANGE_48_144), true);
    lfc.record_fresh_scene(ms(200), false, Some(RANGE_48_144), true);
    lfc.record_flip_completion(ms(201), Some(3), false, Some(RANGE_48_144), true);

    assert_eq!(lfc.counters().fresh_frames, 3);

    // First repeat scheduled within safe VRR window (< 20.8 ms after last flip at 201 ms).
    let r1 = lfc
        .next_repeat_deadline(ms(202), Some(RANGE_48_144), true, false, false)
        .expect("repeat 1 scheduled");
    assert!(r1 > ms(201));
    assert!(
        r1 < ms(201 + 21),
        "repeat keeps refresh above 48 Hz: {r1:?}"
    );
    lfc.mark_repeat_scheduled();
    lfc.record_flip_completion(r1, Some(4), true, Some(RANGE_48_144), true);

    // Repeat completion marks LFC as Observed and does NOT increment fresh_frames.
    assert_eq!(lfc.counters().fresh_frames, 3);
    assert_eq!(lfc.counters().repeat_flips_completed, 1);
    let diag = lfc.diagnostic(r1, Some(RANGE_48_144), true, false);
    assert_eq!(diag.evidence, LfcEvidence::Observed);
    assert_eq!(diag.reason, LfcReason::SoftwareRepeatObserved);

    // Second repeat allowed (up to max_repeats_per_frame = 2).
    let r2 = lfc
        .next_repeat_deadline(r1, Some(RANGE_48_144), true, false, false)
        .expect("repeat 2 scheduled");
    lfc.mark_repeat_scheduled();
    lfc.record_flip_completion(r2, Some(5), true, Some(RANGE_48_144), true);
    assert_eq!(lfc.counters().fresh_frames, 3);
    assert_eq!(lfc.counters().repeat_flips_completed, 2);

    // Third repeat for the same fresh frame is blocked by max_repeats_per_frame.
    assert_eq!(
        lfc.next_repeat_deadline(r2, Some(RANGE_48_144), true, false, false),
        None
    );

    // Idle guard: even with a fresh frame, once now > last_fresh + active_window (120 ms), no repeats.
    lfc.record_fresh_scene(ms(250), false, Some(RANGE_48_144), true);
    lfc.record_flip_completion(ms(251), Some(6), false, Some(RANGE_48_144), true);
    assert_eq!(
        lfc.next_repeat_deadline(ms(380), Some(RANGE_48_144), true, false, false),
        None,
        "idle content must not schedule software repeats"
    );
    let idle_diag = lfc.diagnostic(ms(380), Some(RANGE_48_144), true, false);
    assert!(!idle_diag.active);
    assert_eq!(idle_diag.reason, LfcReason::Idle);
}

#[test]
fn lfc_driver_duplication_guard_and_async_suppress_software_repeats() {
    let mut lfc = LfcController::new(LfcConfig {
        compensation_enabled: true,
        max_repeats_per_frame: 2,
        active_window: Duration::from_millis(250),
        enter_hysteresis_frames: 2,
        exit_margin_mhz: 2_000,
        driver_duplication_guard: true,
    });

    // Establish low cadence, but vblank_seq steps by 3 on a single non-repeat flip -> driver LFC is possible.
    lfc.record_fresh_scene(ms(100), false, Some(RANGE_48_144), true);
    lfc.record_flip_completion(ms(101), Some(10), false, Some(RANGE_48_144), true);
    lfc.record_fresh_scene(ms(135), false, Some(RANGE_48_144), true);
    lfc.record_flip_completion(ms(136), Some(13), false, Some(RANGE_48_144), true);
    lfc.record_fresh_scene(ms(170), false, Some(RANGE_48_144), true);
    lfc.record_flip_completion(ms(171), Some(16), false, Some(RANGE_48_144), true);

    assert_eq!(
        lfc.next_repeat_deadline(ms(172), Some(RANGE_48_144), true, false, false),
        None,
        "driver duplication guard must suppress software repeats when vblank_seq jumps"
    );
    let diag = lfc.diagnostic(ms(172), Some(RANGE_48_144), true, false);
    assert!(diag.driver_guarded);
    assert_eq!(diag.evidence, LfcEvidence::Inferred);
    assert_eq!(diag.reason, LfcReason::DriverDuplicationGuarded);
    for now in 173..190 {
        assert_eq!(
            lfc.next_repeat_deadline(ms(now), Some(RANGE_48_144), true, false, false),
            None
        );
    }
    assert_eq!(lfc.counters().driver_guard_suppressions, 1);

    // Async/tearing suppresses software repeats even without driver guard.
    let mut async_lfc = LfcController::new(LfcConfig {
        compensation_enabled: true,
        driver_duplication_guard: false,
        ..LfcConfig::default()
    });
    async_lfc.record_fresh_scene(ms(100), false, Some(RANGE_48_144), true);
    async_lfc.record_fresh_scene(ms(135), false, Some(RANGE_48_144), true);
    async_lfc.record_fresh_scene(ms(170), false, Some(RANGE_48_144), true);
    assert_eq!(
        async_lfc.next_repeat_deadline(ms(171), Some(RANGE_48_144), true, false, true),
        None
    );
    assert_eq!(
        async_lfc
            .diagnostic(ms(171), Some(RANGE_48_144), true, true)
            .reason,
        LfcReason::AsyncSuppressed
    );

    // Explicit cancellation records cancelled repeat count cleanly.
    async_lfc.mark_repeat_scheduled();
    async_lfc.cancel_repeats(LfcCancelReason::VrrTransition);
    assert_eq!(async_lfc.counters().repeat_flips_cancelled, 1);
}

#[test]
fn flicker_stability_policy_applies_hysteresis_dwell_clamp_and_no_modeset_guard() {
    // Off by default.
    let mut off = StabilityController::new(StabilityConfig::default());
    off.record_fresh_interval(
        Duration::from_millis(8),
        ms(100),
        Some(RANGE_48_144),
        VARIABLE,
        true,
    );
    off.record_fresh_interval(
        Duration::from_millis(20),
        ms(120),
        Some(RANGE_48_144),
        VARIABLE,
        true,
    );
    assert!(!off.status(true).active);
    assert_eq!(off.clamped_min_interval(Some(RANGE_48_144), true), None);
    assert!(!off.suppress_vrr(true));

    // Clamp mode enters after 3 consecutive swings > 4 ms, holds for min_dwell (500 ms),
    // and exits after exit_stable_frames (4) stable frames past dwell.
    let mut clamp = StabilityController::new(StabilityConfig {
        mode: FlickerPolicyMode::Clamp,
        swing_threshold: Duration::from_millis(4),
        enter_unstable_frames: 3,
        exit_stable_frames: 4,
        min_dwell: Duration::from_millis(500),
        max_slew: Duration::from_millis(2),
        boundary_band_mhz: 3_000,
    });
    let swings = [
        (8, 100),
        (16, 116), // delta 8ms (#1)
        (8, 124),  // delta 8ms (#2)
        (18, 142), // delta 10ms (#3 -> enters!)
    ];
    for (iv, t) in swings {
        clamp.record_fresh_interval(
            Duration::from_millis(iv),
            ms(t),
            Some(RANGE_48_144),
            VARIABLE,
            true,
        );
    }
    let st = clamp.status(true);
    assert!(st.active);
    assert_eq!(st.reason, StabilityReason::IntervalSwing);
    assert_eq!(st.activations, 1);
    assert!(!clamp.suppress_vrr(true));
    // Previous interval 18 ms with max_slew 2 ms -> clamped minimum interval is 16 ms.
    assert_eq!(
        clamp.clamped_min_interval(Some(RANGE_48_144), true),
        Some(Duration::from_millis(16))
    );

    // Stable frames before min_dwell (142 + 500 = 642 ms) do NOT exit early.
    for i in 0..6u64 {
        clamp.record_fresh_interval(
            Duration::from_millis(12),
            ms(200 + i * 12),
            Some(RANGE_48_144),
            VARIABLE,
            true,
        );
    }
    assert!(clamp.status(true).active, "min_dwell prevents early exit");

    // Past min_dwell, 4 consecutive stable frames exit mitigation.
    for i in 0..4u64 {
        clamp.record_fresh_interval(
            Duration::from_millis(12),
            ms(700 + i * 12),
            Some(RANGE_48_144),
            VARIABLE,
            true,
        );
    }
    assert!(!clamp.status(true).active);
    assert_eq!(clamp.clamped_min_interval(Some(RANGE_48_144), true), None);

    // HoldFixed mode suppresses VRR when toggle without modeset is supported,
    // and refuses to suppress VRR on a NeedsModeset monitor!
    let mut hold = StabilityController::new(StabilityConfig {
        mode: FlickerPolicyMode::HoldFixed,
        enter_unstable_frames: 2,
        boundary_band_mhz: 5_000,
        ..StabilityConfig::default()
    });
    hold.record_fresh_interval(
        Duration::from_millis(19),
        ms(100),
        Some(RANGE_48_144),
        VARIABLE,
        true,
    );
    hold.record_fresh_interval(
        Duration::from_millis(23),
        ms(123),
        Some(RANGE_48_144),
        VARIABLE,
        true,
    );
    hold.record_fresh_interval(
        Duration::from_millis(19),
        ms(142),
        Some(RANGE_48_144),
        VARIABLE,
        true,
    );
    assert!(hold.suppress_vrr(true));
    assert!(!hold.suppress_vrr(false), "must never force a modeset");
    assert_eq!(hold.status(false).reason, StabilityReason::ModesetBlocked);
}

#[test]
fn boundary_oscillation_requires_a_sample_in_the_configured_band() {
    for (band, expected) in [(0, false), (3_000, false), (4_600, true), (5_000, true)] {
        let mut policy = StabilityController::new(StabilityConfig {
            mode: FlickerPolicyMode::HoldFixed,
            enter_unstable_frames: 2,
            swing_threshold: Duration::from_millis(4),
            boundary_band_mhz: band,
            ..Default::default()
        });
        for (iv, t) in [(19, 100), (23, 123), (19, 142)] {
            policy.record_fresh_interval(
                Duration::from_millis(iv),
                ms(t),
                Some(RANGE_48_144),
                VARIABLE,
                true,
            );
        }
        assert_eq!(policy.suppress_vrr(true), expected, "band {band} mHz");
        if expected {
            assert_eq!(
                policy.status(true).reason,
                StabilityReason::BoundaryOscillation
            );
        }
    }
}

#[test]
fn cursor_only_frames_respect_cursor_deadlines_but_cannot_release_pending_content() {
    for wait in [None, Some(Duration::from_millis(25))] {
        for scene in [false, true] {
            let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
            c.set_variable(Some(VariableRefresh {
                cursor_wait: wait,
                ..vrr_144()
            }));
            c.set_min_frame_interval(Some(Duration::from_secs(1)));
            c.handle(QUEUED, ms(100));
            c.handle(shown(ms(100)), ms(100));
            c.handle(FrameDone, ms(100));
            if scene {
                assert_eq!(c.handle(Damage, ms(101)).timer, Some(ms(1100)));
            }
            let mut d = c.handle(CursorMoved, ms(102));
            if wait.is_some() {
                assert_eq!(d.timer, Some(ms(125)));
                d = c.handle(Timer, ms(125));
            }
            if scene {
                assert!(d.render.is_none());
                assert_eq!(d.timer, Some(ms(1100)));
                assert!(c.handle(Timer, ms(1100)).render.is_some());
            } else {
                assert!(d.render.is_some(), "cursor wait {wait:?}");
                assert_eq!(d.timer, None);
                c.handle_presentation(PresentOutcome::Queued, None, ms(125));
                c.handle(FrameDone, ms(126));
                assert_eq!(c.last_fresh_anchor(), Some(ms(100)));
                assert_eq!(c.handle(Damage, ms(127)).timer, Some(ms(1100)));
            }
        }
    }
}

/// Between the frames of a slow program, another flip (a gamma ramp's) has its own vblank:
/// the sequence steps by two from frame to frame, and no driver repeated anything.
#[test]
fn a_vblank_of_another_flip_is_no_driver_duplication() {
    let repeats = |tell: bool| {
        let mut lfc = LfcController::new(LfcConfig {
            compensation_enabled: true,
            max_repeats_per_frame: 2,
            active_window: Duration::from_millis(250),
            enter_hysteresis_frames: 2,
            exit_margin_mhz: 2_000,
            driver_duplication_guard: true,
        });
        for (at, seq) in [(100, 10), (135, 12), (170, 14)] {
            if tell {
                lfc.skip_vblank(Some(seq - 1));
            }
            lfc.record_fresh_scene(ms(at), false, Some(RANGE_48_144), true);
            lfc.record_flip_completion(ms(at + 1), Some(seq), false, Some(RANGE_48_144), true);
        }
        lfc.next_repeat_deadline(ms(172), Some(RANGE_48_144), true, false, false)
    };

    assert_eq!(repeats(false), None, "taken for the driver's");
    assert!(repeats(true).is_some());
}

/// A flip that shows no new frame (a gamma ramp's) may come while the limiter holds one: the
/// hold's end asks for nothing while that flip is pending, and the vblank draws the frame.
#[test]
fn a_limiter_hold_that_ends_under_another_flip_does_not_wake_the_loop() {
    let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
    c.set_variable(Some(vrr_144()));
    c.set_min_frame_interval(Some(Duration::from_millis(11)));
    assert!(c.handle(Damage, ms(100)).render.is_some());
    c.handle(QUEUED, ms(100));
    c.handle(shown(ms(101)), ms(101));
    c.handle(FrameDone, ms(101));
    assert_eq!(c.handle(Damage, ms(103)).timer, Some(ms(111)));

    let pending = c.handle_repeat_presented(PresentOutcome::Queued, ms(110));

    let watch = ms(1110);
    assert_eq!(pending.timer, Some(watch), "the flip's own watch alone");
    let after = c.handle(Timer, ms(111));
    assert_eq!((after.render, after.timer), (None, Some(watch)));
    assert!(c.complete_flip(ms(115), ms(115)).render.is_some());
}

#[test]
fn vblank_clock_limiter_deadline_preserves_callbacks_and_reports_deadline_error() {
    let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
    c.set_variable(Some(vrr_144()));
    c.set_min_frame_interval(Some(Duration::from_millis(11)));

    // First frame at 100 ms queues and finishes at 101 ms.
    assert!(c.handle(Damage, ms(100)).render.is_some());
    c.handle(QUEUED, ms(100));
    c.handle(shown(ms(101)), ms(101));
    c.handle(FrameDone, ms(101));

    // Fresh damage at 103 ms is held until 100 + 11 = 111 ms (per-output deadline, no busy-loop).
    let d = c.handle(Damage, ms(103));
    assert_eq!(d.render, None);
    assert_eq!(d.timer, Some(ms(111)));
    assert!(c.is_limiter_holding());

    // Client requests frame callback while limiter holds render -> callback still scheduled!
    let d = c.handle(FrameRequested, ms(103));
    assert_eq!(d.render, None);
    // Callback due at 103 + 7 = 110 ms, earlier than limiter release at 111 ms.
    assert_eq!(d.timer, Some(ms(110)));

    // At 110 ms, callback is answered while render remains held until 111 ms!
    let d = c.handle(Timer, ms(110));
    assert!(d.send_client_frames, "frame-callback progress preserved");
    assert_eq!(d.render, None);
    assert_eq!(d.timer, Some(ms(111)));

    // Timer fires 250 us late at 111.250 ms -> render releases and deadline error is +250_000 ns.
    let d = c.handle(Timer, us(111_250));
    assert!(d.render.is_some());
    assert!(!c.is_limiter_holding());
    assert_eq!(c.take_limiter_deadline_error(), Some(250_000));
    assert_eq!(c.take_limiter_deadline_error(), None);
}

#[test]
fn vblank_clock_repeat_flip_never_duplicates_callbacks_and_cancels_on_fresh_damage_or_failure() {
    let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
    c.set_variable(Some(vrr_144()));

    // Initial fresh frame completes at 100 ms.
    assert!(c.handle(Damage, ms(99)).render.is_some());
    c.handle(QUEUED, ms(99));
    c.handle(shown(ms(100)), ms(100));
    c.handle(FrameDone, ms(100));
    assert_eq!(c.last_fresh_anchor(), Some(ms(99)));

    // Arm repeat deadline at 115 ms; no fresh damage pending.
    assert!(c.set_repeat_deadline(Some(ms(115))));
    let d = c.handle(Poll, ms(101));
    assert_eq!(d.render, None);
    assert_eq!(d.timer, Some(ms(115)));

    // Timer fires at 115 ms -> repeat due, no fresh render, no spurious client callbacks.
    let d = c.handle(Timer, ms(115));
    assert_eq!(d.render, None);
    assert!(!d.send_client_frames);
    assert!(c.take_repeat_due());
    assert!(!c.take_repeat_due());

    // Queue repeat flip and complete it -> MUST NOT send client frames or overwrite fresh anchor.
    let _ = c.handle_repeat_presented(PresentOutcome::Queued, ms(115));
    let d = c.handle(shown(ms(116)), ms(116));
    assert!(!d.send_client_frames);
    let d = c.handle_repeat_frame_done(ms(116));
    assert!(
        !d.send_client_frames,
        "repeat flip must never duplicate callbacks"
    );
    assert_eq!(
        c.last_fresh_anchor(),
        Some(ms(99)),
        "repeat flip must not overwrite fresh scene anchor"
    );

    // Fresh damage arriving before a scheduled repeat cancels the repeat immediately.
    c.set_repeat_deadline(Some(ms(130)));
    let d = c.handle(Damage, ms(120));
    assert!(d.render.is_some());
    assert!(!c.take_repeat_due());

    // A refused optional repeat must leave the next real frame alone.
    c.handle(QUEUED, ms(120));
    c.handle(shown(ms(121)), ms(121));
    c.handle(FrameDone, ms(121));
    c.set_repeat_deadline(Some(ms(135)));
    let _ = c.handle(Timer, ms(135));
    assert!(c.take_repeat_due());
    let d = c.handle_repeat_presented(PresentOutcome::Failed, ms(135));
    assert!(!c.retrying());
    assert_eq!(c.consecutive_failures(), 0);
    assert_eq!(d.timer, None);
    assert!(c.handle(Damage, ms(135)).render.is_some());

    // Failed fresh present + Pause/VRR off leave zero stale repeat timer (no idle wakeups).
    let _ = c.handle(FAILED, ms(160));
    c.set_variable(None);
    let d = c.handle(Pause, ms(165));
    assert_eq!(d.timer, None, "paused idle clock has zero wakeups");
}

#[test]
fn refused_repeat_polls_due_callbacks_without_charging_failure_or_waking_idle() {
    for outcome in [PresentOutcome::Failed, PresentOutcome::Exhausted] {
        let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
        c.set_variable(Some(vrr_144()));
        c.handle(QUEUED, ms(100));
        c.handle(FrameDone, ms(101));
        c.handle(FrameRequested, ms(102));
        c.set_repeat_deadline(Some(ms(108)));
        c.handle(Timer, ms(108));
        assert!(c.take_repeat_due());
        let d = c.handle_repeat_presented(outcome, ms(109));
        assert!(d.send_client_frames);
        assert_eq!(d.timer, None);
        assert!(!c.retrying());
        assert_eq!(c.consecutive_failures(), 0);
        assert!(c.handle(Damage, ms(109)).render.is_some());
        c.handle(FAILED, ms(110));
        assert_eq!(c.consecutive_failures(), 1);
        assert!(c.retrying());
    }
}

#[test]
fn idle_gaps_and_transitions_require_new_consecutive_low_samples() {
    let mut lfc = LfcController::new(LfcConfig {
        compensation_enabled: true,
        ..Default::default()
    });
    for t in [10, 45, 65, 98, 400, 800] {
        lfc.record_fresh_scene(ms(t), true, Some(RANGE_48_144), true);
        assert_eq!(
            lfc.next_repeat_deadline(ms(t), Some(RANGE_48_144), true, false, false),
            None
        );
    }
    assert_eq!(lfc.fresh_cadence_fps_mhz(ms(800)), None);
    for t in [833, 866] {
        lfc.record_fresh_scene(ms(t), true, Some(RANGE_48_144), true);
    }
    assert!(
        lfc.next_repeat_deadline(ms(867), Some(RANGE_48_144), true, false, false)
            .is_some()
    );
    lfc.mark_repeat_scheduled();
    lfc.reset(LfcCancelReason::FocusOrModeTransition);
    lfc.record_fresh_scene(ms(899), false, Some(RANGE_48_144), true);
    assert_eq!(lfc.fresh_cadence_fps_mhz(ms(899)), None);
    assert_eq!(lfc.counters().repeat_flips_cancelled, 1);
}

#[test]
fn no_duplicate_arming_or_starvation_during_repeat() {
    let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
    c.set_variable(Some(vrr_144()));
    c.handle(QUEUED, ms(100));
    c.handle(FrameDone, ms(101));
    c.set_repeat_deadline(Some(ms(115)));
    c.handle(FrameRequested, ms(112));
    c.handle(Timer, ms(115));
    assert!(!c.set_repeat_deadline(Some(ms(116))));
    assert!(c.take_repeat_due());
    let d = c.handle_repeat_presented(PresentOutcome::Queued, ms(116));
    assert_eq!(d.timer, Some(ms(119)));
    assert!(c.handle(Timer, ms(119)).send_client_frames);
    assert!(!c.handle_repeat_frame_done(ms(120)).send_client_frames);
}

#[test]
fn limiter_uses_submission_cadence_and_releases_on_async_bypass() {
    let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
    c.set_variable(Some(vrr_144()));
    c.set_min_frame_interval(Some(Duration::from_millis(10)));
    c.handle(QUEUED, ms(100));
    c.handle(shown(ms(107)), ms(107));
    c.handle(FrameDone, ms(107));
    assert_eq!(c.handle(Damage, ms(108)).timer, Some(ms(110)));
    assert!(c.set_min_frame_interval(None));
    assert!(c.handle(Poll, ms(108)).render.is_some());
    assert_eq!(c.take_limiter_deadline_error(), None);
}

#[test]
fn vrr_repeat_skips_a_late_wakeup_and_respects_the_expected_next_frame() {
    let mut lfc = LfcController::new(LfcConfig {
        compensation_enabled: true,
        ..Default::default()
    });
    for at in [100, 133, 166] {
        lfc.record_fresh_scene(ms(at), false, Some(RANGE_48_144), true);
        lfc.record_flip_completion(ms(at + 1), None, false, Some(RANGE_48_144), true);
    }
    assert_eq!(
        lfc.next_repeat_deadline(ms(198), Some(RANGE_48_144), true, false, false),
        None
    );
    lfc.record_fresh_scene(ms(199), false, Some(RANGE_48_144), true);
    lfc.record_flip_completion(ms(200), None, false, Some(RANGE_48_144), true);
    let repeat = lfc
        .next_repeat_deadline(ms(201), Some(RANGE_48_144), true, false, false)
        .unwrap();
    lfc.mark_repeat_scheduled();
    lfc.repeat_queued();
    lfc.cancel_repeats(LfcCancelReason::FreshContent);
    lfc.record_flip_completion(repeat, None, true, Some(RANGE_48_144), true);
    assert_eq!(
        lfc.next_repeat_deadline(repeat, Some(RANGE_48_144), true, false, false),
        None
    );
    assert_eq!(lfc.counters().repeat_flips_cancelled, 0);
}

#[test]
fn vrr_only_fresh_submissions_advance_the_limiter_anchor() {
    let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
    c.set_variable(Some(vrr_144()));
    c.handle_presentation(PresentOutcome::Queued, Some(ms(100)), ms(101));
    c.handle(FrameDone, ms(107));
    c.handle(CursorMoved, ms(109));
    c.handle_presentation(PresentOutcome::Queued, None, ms(110));
    c.handle(FrameDone, ms(117));
    assert_eq!(c.last_fresh_anchor(), Some(ms(100)));
    c.set_min_frame_interval(Some(Duration::from_millis(25)));
    assert_eq!(c.handle(Damage, ms(118)).timer, Some(ms(125)));
    assert!(c.reset_scene());
    assert!(c.handle(Poll, ms(119)).render.is_some());
}

#[test]
fn vrr_deadline_trace_has_one_release_per_frame_and_no_idle_timer() {
    let mut c = VblankClock::new(Duration::from_millis(7), LIMITS);
    c.set_variable(Some(vrr_144()));
    c.set_min_frame_interval(Some(Duration::from_millis(10)));
    let mut limiter = VrrLimiter::default();
    let mut anchor = 0;
    for i in 0..240 {
        c.handle(QUEUED, us(anchor));
        c.handle(Damage, us(anchor + 500));
        c.handle(shown(us(anchor + 7000)), us(anchor + 7000));
        let d = c.handle(FrameDone, us(anchor + 7000));
        assert!(c.take_limiter_hold_entered());
        let deadline = us(anchor + 10_000);
        assert_eq!(d.timer, Some(deadline));
        assert_eq!(c.handle(Poll, us(anchor + 9000)).timer, d.timer);
        assert!(!c.take_limiter_hold_entered());
        anchor += 10_000 + i % 10;
        assert!(c.handle(Timer, us(anchor)).render.is_some());
        limiter.record_deadline_error_ns(c.take_limiter_deadline_error().unwrap());
    }
    c.handle(QUEUED, us(anchor));
    assert_eq!(c.handle(FrameDone, us(anchor + 7000)).timer, None);
    assert_eq!(limiter.deadline_error().samples, 240);
    assert_eq!(limiter.deadline_error().p95_abs_ns, Some(9000));
    for t in 0..1000 {
        let d = c.handle(Poll, ms(3000 + t));
        assert!(d.timer.is_none() && d.render.is_none() && !d.send_client_frames);
    }
}

#[test]
fn extreme_headroom_cannot_hold_the_desktop_for_minutes() {
    let limiter = VrrLimiter::new(VrrLimiterConfig {
        enabled: true,
        headroom_mhz: 59_939,
        ..Default::default()
    });
    let range = VrrRangeHz {
        min_hz: 48,
        max_mhz: 59_940,
    };
    assert_eq!(
        limiter.min_interval(Some(range), true, false),
        Err(LimiterInactiveReason::InvalidCap)
    );
}

#[test]
fn an_explicit_limit_still_holds_when_a_composited_frame_is_followed_by_direct_scanout() {
    let limiter = VrrLimiter::new(VrrLimiterConfig {
        enabled: true,
        max_fps_mhz: Some(120_000),
        ..Default::default()
    });
    let interval = limiter
        .min_interval(Some(RANGE_48_144), true, false)
        .unwrap();
    let mut c = VblankClock::new(vrr_144().shortest, LIMITS);
    c.set_variable(Some(vrr_144()));
    c.set_min_frame_interval(Some(interval));
    let mut submit = ms(102);
    for cost in [
        Duration::from_millis(2),
        Duration::from_millis(2),
        Duration::ZERO,
    ] {
        c.handle(QUEUED, submit);
        let shown = submit.checked_add(vrr_144().shortest).unwrap();
        c.complete_flip(shown, shown);
        let deadline = c.handle(Damage, shown).timer.unwrap();
        assert!(c.handle(Timer, deadline).render.is_some());
        let next = deadline.checked_add(cost).unwrap();
        let elapsed = next.saturating_duration_since(submit);
        assert!(elapsed.as_nanos() * 120 >= 1_000_000_000, "{elapsed:?}");
        assert_eq!(elapsed, interval + cost);
        submit = next;
    }
}

#[test]
fn rapid_fixed_hold_reentry_backs_off_but_still_recovers() {
    let mut policy = StabilityController::new(StabilityConfig {
        mode: FlickerPolicyMode::HoldFixed,
        ..Default::default()
    });
    let fixed = Grid::Fixed {
        shown: None,
        refresh: Duration::from_nanos(6_944_444),
    };
    let mut now = 0;
    let mut holds = Vec::new();
    let mut since = 0;
    let mut frame = 0;
    while now < 10_000_000 {
        let holding = policy.suppress_vrr(true);
        let iv = if holding {
            [13_889, 20_833, 20_833][frame % 3]
        } else {
            [16_000, 21_000][frame % 2]
        };
        now += iv;
        frame += 1;
        policy.record_fresh_interval(
            Duration::from_micros(iv),
            us(now),
            Some(RANGE_48_144),
            if holding { fixed } else { VARIABLE },
            true,
        );
        if holding != policy.suppress_vrr(true) {
            policy.refresh_changed();
            if holding {
                holds.push(now - since);
            } else {
                since = now;
            }
        }
    }
    assert!((3..=5).contains(&holds.len()), "{holds:?}");
    assert!(holds[0] < 1_000_000 && holds[1] >= 1_000_000 && holds[2] >= 2_000_000);
    for _ in 0..320 {
        now += 16_667;
        policy.record_fresh_interval(
            Duration::from_micros(16_667),
            us(now),
            Some(RANGE_48_144),
            fixed,
            true,
        );
    }
    assert!(!policy.suppress_vrr(true));
}

#[test]
fn ordinary_scene_callback_waits_for_the_limited_flip_but_other_requests_can_preempt() {
    for independent in [false, true] {
        let mut c = VblankClock::new(Duration::from_nanos(6_944_444), LIMITS);
        c.set_variable(Some(vrr_144()));
        c.set_min_frame_interval(Some(Duration::from_nanos(16_666_667)));
        c.handle(QUEUED, ms(100));
        c.complete_flip(ms(101), ms(101));
        let release = c.handle(Damage, ms(101)).timer.unwrap();
        let requested = c.request_scene_callback(ms(101));
        assert_eq!(requested.timer, Some(release));
        if independent {
            let earlier = c.request_frame_by(ms(102), ms(106));
            assert_eq!(earlier.timer, Some(ms(106)));
            assert!(c.handle(Timer, ms(106)).send_client_frames);
        }
        let due = c.handle(Timer, release);
        assert!(due.render.is_some() && !due.send_client_frames);
        c.handle(QUEUED, ms(117));
        assert!(c.complete_flip(ms(118), ms(118)).send_client_frames);
        assert_eq!(c.handle(Poll, ms(119)).timer, None);
        assert!(c.handle(FrameRequested, ms(120)).timer.unwrap() < ms(127));
    }
}

#[test]
fn a_pending_repeat_does_not_replace_an_async_timed_retry_with_a_refresh_tick() {
    let mut clock = VblankClock::new(Duration::from_millis(8), LIMITS);
    clock.set_variable(Some(vrr_144()));
    clock.handle(QUEUED, ms(100));
    clock.complete_flip(ms(101), ms(101));
    clock.handle_repeat_presented(PresentOutcome::Queued, ms(118));
    let requested = clock.request_frame_by(ms(119), ms(158));
    assert_eq!(requested.timer, Some(ms(158)));
    let done = clock.complete_flip(ms(120), ms(120));
    assert!(!done.send_client_frames);
    assert_eq!(done.timer, Some(ms(158)));
    assert!(clock.handle(Timer, ms(158)).send_client_frames);
    assert_eq!(clock.handle(Poll, ms(158)).timer, None);
}

#[test]
fn fixed_recovery_discounts_one_mode_period_and_still_detects_larger_swings() {
    for (refresh_us, should_hold) in [(6_944, false), (2_000, true)] {
        let mut policy = StabilityController::new(StabilityConfig {
            mode: FlickerPolicyMode::HoldFixed,
            enter_unstable_frames: 1,
            exit_stable_frames: 3,
            min_dwell: Duration::ZERO,
            ..Default::default()
        });
        for (iv, t) in [(8, 100), (16, 116)] {
            policy.record_fresh_interval(
                Duration::from_millis(iv),
                ms(t),
                Some(RANGE_48_144),
                VARIABLE,
                true,
            );
        }
        assert!(policy.suppress_vrr(true));
        let mut now = 116_000;
        for iv in [13_890, 20_840, 13_890, 20_840, 13_890, 20_840] {
            now += iv;
            policy.record_fresh_interval(
                Duration::from_micros(iv),
                us(now),
                Some(RANGE_48_144),
                Grid::Fixed {
                    shown: None,
                    refresh: Duration::from_micros(refresh_us),
                },
                true,
            );
        }
        assert_eq!(
            policy.suppress_vrr(true),
            should_hold,
            "refresh {refresh_us} us"
        );
    }
}

#[test]
fn unconfirmed_modeset_free_switch_does_not_latch_a_stale_hold() {
    let mut policy = StabilityController::new(StabilityConfig {
        mode: FlickerPolicyMode::HoldFixed,
        enter_unstable_frames: 1,
        ..Default::default()
    });
    for t in [8, 20, 8, 20] {
        policy.record_fresh_interval(
            Duration::from_millis(t),
            ms(100),
            Some(RANGE_48_144),
            VARIABLE,
            false,
        );
    }
    assert_eq!(policy.status(false).reason, StabilityReason::ModesetBlocked);
    assert_eq!(policy.status(false).activations, 0);
    assert!(!policy.suppress_vrr(true));
}
