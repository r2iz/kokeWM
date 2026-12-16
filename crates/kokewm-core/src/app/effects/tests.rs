// SPDX-License-Identifier: GPL-3.0-or-later
//! The gate of the heavy effects: the trial markers and the budget together.

use std::time::Duration;

use koke_render::{FrameTimes, PassTimes};
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

use super::{Effect, EffectStatus, Effects, PassEffects, PassKind};
use crate::app::trial::{
    BuildId, BuiltinEffect, Markers, PROVEN_AFTER, TrialPlace, TrialState, Trials,
};
use crate::input::OutputId;

const BUILD: &str = "a1b2c3d4e5f6-000000000000-111111111111";

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn gate(state: &std::path::Path) -> Effects {
    Effects::new(Trials::open(TrialPlace {
        state: Some(state),
        bypass: false,
        build: BuildId::of(BUILD, || Err(std::io::ErrorKind::NotFound.into())),
    }))
}

/// Overruns its layer budget at every frame for 24 frames, for `effect`.
fn overrun(effects: &mut Effects, effect: Effect, from_ms: u64) {
    let times = FrameTimes::Measured(PassTimes {
        layer: Some(Duration::from_millis(5)),
        ..PassTimes::default()
    });
    let by = PassEffects::default().with(PassKind::Layer, effect);
    for i in 0..24 {
        effects.settled(OutputId(1), at(from_ms + i * 16), times, &by);
    }
}

/// The names are the trial directory's file names and kokectl's: each its own, and none a
/// record file's.
#[test]
fn every_effect_has_a_file_name_of_its_own() {
    let names: Vec<&str> = Effect::ALL.iter().map(|e| e.name()).collect();
    for (i, name) in names.iter().enumerate() {
        assert!(!names[..i].contains(name), "{name}");
        assert!(!["proven", "quarantined"].contains(name));
        assert!(
            name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
            "{name}"
        );
        assert_eq!(Effect::from_name(name), Some(Effect::ALL[i]));
    }
    assert_eq!(Effect::from_name("zoom"), None);
}

/// An effect runs when its markers let it and its budget did not send it back; the
/// configuration's reload brings the budget's reverts back, not the quarantines; `kokectl
/// effects reset` brings both back.
#[test]
fn the_gate_asks_the_markers_and_the_budget() {
    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    assert!(effects.admit(Effect::Expo, at(0)));
    overrun(&mut effects, Effect::Expo, 100);
    assert!(!effects.admit(Effect::Expo, at(0)));
    assert!(effects.admit(Effect::Cube, at(0)));

    effects.config_reloaded();
    assert!(effects.admit(Effect::Expo, at(0)));

    effects.device_lost();
    assert!(!effects.admit(Effect::Cube, at(0)));
    assert!(!effects.admit(Effect::Expo, at(0)));
    effects.config_reloaded();
    assert!(!effects.admit(Effect::Cube, at(0)));

    overrun(&mut effects, Effect::Zap, 4_000);
    effects.reset(Some(Effect::Cube));
    assert!(effects.admit(Effect::Cube, at(0)));
    assert!(!effects.admit(Effect::Zap, at(0)));
    effects.reset(None);
    assert!(effects.admit(Effect::Zap, at(0)));
    assert!(effects.admit(Effect::Expo, at(0)));
}

/// A device loss also starts the budget's windows again.
#[test]
fn a_loss_cuts_the_budgets_windows() {
    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    let times = FrameTimes::Measured(PassTimes {
        layer: Some(Duration::from_millis(5)),
        ..PassTimes::default()
    });
    let by = PassEffects::default().with(PassKind::Layer, Effect::Expo);
    for i in 0..20 {
        effects.settled(OutputId(1), at(i * 16), times, &by);
    }
    effects.device_lost();
    effects.reset(None);
    for i in 20..30 {
        effects.settled(OutputId(1), at(i * 16), times, &by);
    }
    assert!(effects.admit(Effect::Expo, at(0)));
}

/// The status shows every effect with what its markers and its budget say; a proven use
/// goes through the gate's reports.
#[test]
fn the_status_shows_every_effect() {
    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    assert_eq!(effects.markers(), (Markers::On, Some(BUILD)));
    assert!(effects.admit(Effect::Zap, at(0)));
    effects.used(Effect::Zap, GpuPoint::new(3));
    effects.presented(GpuPoint::new(3), at(10));
    effects.completed(GpuPoint::new(3), at(20));
    assert_eq!(
        effects.deadline(),
        Some(at(20).checked_add(PROVEN_AFTER).unwrap())
    );
    effects.completed(GpuPoint::new(3), at(20).checked_add(PROVEN_AFTER).unwrap());
    assert!(effects.admit(Effect::Expo, at(0)));
    overrun(&mut effects, Effect::Cube, 20_100);

    let status = effects.status();
    assert_eq!(status.len(), Effect::ALL.len());
    let of = |effect| *status.iter().find(|s| s.effect == effect).unwrap();
    assert_eq!(
        of(Effect::Zap),
        EffectStatus {
            effect: Effect::Zap,
            trial: TrialState::Proven,
            reverted: None,
        }
    );
    assert_eq!(of(Effect::Expo).trial, TrialState::Trying);
    assert_eq!(of(Effect::Cube).reverted, Some(PassKind::Layer));
    assert_eq!(of(Effect::Wobbly).trial, TrialState::Untried);
}

/// Without a state directory the gate keeps every heavy effect off.
#[test]
fn the_default_gate_keeps_the_heavy_effects_off() {
    let mut effects = Effects::default();
    assert!(matches!(effects.markers().0, Markers::Off(_)));
    for &effect in Effect::ALL {
        assert!(!effects.admit(effect, at(0)), "{effect}");
    }
}

/// Whether an effect may run is known without its first use (the switcher's keys follow it,
/// ADR-027 decision 12): not once its budget sent it back or it is quarantined, nor while the
/// markers are off; yes again once reset.
#[test]
fn whether_an_effect_may_run_is_known_before_its_first_use() {
    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    assert!(effects.may_run(Effect::Switcher));
    assert!(!dir.path().join("trial").join("switcher").exists());
    overrun(&mut effects, Effect::Switcher, 0);
    assert!(!effects.may_run(Effect::Switcher));
    assert!(effects.may_run(Effect::Expo));
    effects.reset(Some(Effect::Switcher));
    assert!(effects.may_run(Effect::Switcher));
    assert!(effects.admit(Effect::Switcher, at(0)));
    effects.device_lost();
    assert!(!effects.may_run(Effect::Switcher), "quarantined");

    assert!(
        !Effects::default().may_run(Effect::Switcher),
        "the markers are off"
    );
}

/// S3-5: a device loss logs what was under way at it (`effects at the loss`; the e2e reads
/// it to know that its loss came in the middle of an effect): here a window that wobbles,
/// in no overview mode.
#[test]
fn a_loss_logs_the_effects_under_way() {
    use koke_anim::WobblyParams;
    use koke_geom::{Point, Scale120};
    use koke_time::Clock as _;

    use crate::app::clock::MonotonicClock;
    use crate::testkit::fixture::Fixture;
    use crate::testkit::log_capture::written;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let (id, _) = fixture.state().windows().iter().next().expect("the window");
    let rect = fixture.state().windows().rect(id).expect("placed");
    let fx = fixture.state_mut().fx_mut();
    let grip = Point::new(rect.left() + 5.0, rect.top() + 5.0);
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(WobblyParams::WAYFIRE),
        rect,
        Scale120::ONE,
        grip,
        MonotonicClock.now(),
    );

    let ((), text) = written(|| fixture.state_mut().effects_device_lost());
    assert!(
        text.contains("effects at the loss ghosts=0 crossfades=0 wobbling=1 overview=None"),
        "{text}"
    );
}

// ---- the decorations' backdrop blur (m6-plan U8; C-46) ----

mod blur {
    use koke_render::GlassStats;

    use super::*;
    use crate::app::effects::budget::blur::{COOLING, MAX_COOLING};
    use crate::app::effects::{BlurState, FallbackReason};

    fn blur_frame(ms: f64) -> FrameTimes {
        FrameTimes::Measured(PassTimes {
            blur: Some(Duration::from_secs_f64(ms / 1000.0)),
            ..PassTimes::default()
        })
    }

    /// Frames of `output` every 16 ms from `from_ms` to `to_ms`, each that blurs (as the
    /// watch says) in `ms`; the others run no blur pass.
    fn frames(effects: &mut Effects, output: OutputId, from_ms: u64, to_ms: u64, ms: f64) {
        let mut t = from_ms;
        while t < to_ms {
            let times = if effects.glass_blurs(output, at(t)) {
                blur_frame(ms)
            } else {
                FrameTimes::Measured(PassTimes::default())
            };
            effects.settled(output, at(t), times, &PassEffects::default());
            t += 16;
        }
    }

    /// A slow blur for two seconds drops the output's glasses to their tint; after the
    /// cooling the first frame probes, and a probe within the budget brings the blur back
    /// (C-46 `blur_budget_{falls_back_to_the_tint, comes_back, probes_after_the_cooldown}`).
    #[test]
    fn blur_budget_falls_back_to_the_tint_and_comes_back() {
        let mut effects = Effects::default();
        let out = OutputId(3);
        assert!(effects.glass_blurs(out, at(0)));
        frames(&mut effects, out, 0, 2_100, 2.0);
        let fell = effects.blur_status();
        assert_eq!(fell.len(), 1);
        let BlurState::Fallback { until, reason } = fell[0].state else {
            panic!("{fell:?}")
        };
        assert_eq!(reason, FallbackReason::Overrun);
        assert!(
            !effects.glass_blurs(out, at(5_000)),
            "the tint alone while it cools"
        );
        assert!(
            effects.glass_blurs(out, until),
            "the first frame after the cooling probes"
        );
        assert!(matches!(
            effects.blur_status()[0].state,
            BlurState::Probe { .. }
        ));
        let t0 = until.saturating_duration_since(at(0)).as_millis() as u64;
        frames(&mut effects, out, t0 + 16, t0 + 16 + 24 * 16, 0.4);
        assert_eq!(effects.blur_status()[0].state, BlurState::Enabled);
        assert_eq!(effects.blur_status()[0].cooling, COOLING);
    }

    /// A probe that overruns falls back again with the cooling doubled, up to its cap; no
    /// frame is asked for to probe (the next frame drawn does: C-46
    /// `blur_budget_{doubles_the_cooldown, asks_no_frame_to_probe}`).
    #[test]
    fn blur_budget_doubles_the_cooldown_and_asks_no_frame() {
        let mut effects = Effects::default();
        let out = OutputId(1);
        frames(&mut effects, out, 0, 2_100, 2.0);
        let mut cooling = COOLING;
        for _ in 0..5 {
            let BlurState::Fallback { until, .. } = effects.blur_status()[0].state else {
                panic!("fallen back")
            };
            // Nothing happens until a frame asks.
            assert!(matches!(
                effects.blur_status()[0].state,
                BlurState::Fallback { .. }
            ));
            assert!(effects.glass_blurs(out, until));
            let t0 = until.saturating_duration_since(at(0)).as_millis() as u64;
            frames(&mut effects, out, t0 + 16, t0 + 16 + 24 * 16, 2.0);
            cooling = (cooling * 2).min(MAX_COOLING);
            let s = effects.blur_status()[0];
            assert!(
                matches!(
                    s.state,
                    BlurState::Fallback {
                        reason: FallbackReason::Probe,
                        ..
                    }
                ),
                "{s:?}"
            );
            assert_eq!(s.cooling, cooling);
        }
        assert_eq!(cooling, MAX_COOLING);
    }

    /// m6-plan F1's glass combination "a loss while the blur's guard falls back" (no e2e
    /// reaches the fallback: the budget is fixed and no allocation failure can be injected):
    /// a device loss while the output's glasses draw their tint alone keeps the tint for the
    /// rest of the cooling, then the first frame probes on the new device, and a probe within
    /// the budget brings the blur back.
    #[test]
    fn a_loss_while_the_blur_falls_back_keeps_the_tint_to_the_end_of_its_cooling() {
        let mut effects = Effects::default();
        let out = OutputId(4);
        frames(&mut effects, out, 0, 2_100, 2.0);
        let BlurState::Fallback { until, .. } = effects.blur_status()[0].state else {
            panic!("fallen back: {:?}", effects.blur_status())
        };
        effects.device_lost();
        assert!(
            matches!(effects.blur_status()[0].state, BlurState::Fallback { until: u, .. } if u == until),
            "the loss keeps the fallback and its cooling: {:?}",
            effects.blur_status()
        );
        assert!(!effects.glass_blurs(out, at(5_000)), "the tint alone");
        assert!(effects.glass_blurs(out, until), "the new device's probe");
        let t0 = until.saturating_duration_since(at(0)).as_millis() as u64;
        frames(&mut effects, out, t0 + 16, t0 + 16 + 24 * 16, 0.4);
        assert_eq!(effects.blur_status()[0].state, BlurState::Enabled);
    }

    /// A failed allocation of the blur's images falls back at once (C-46
    /// `blur_budget_falls_back_on_an_allocation_failure`); a loss starts a probe again.
    #[test]
    fn blur_budget_falls_back_on_an_allocation_failure() {
        let mut effects = Effects::default();
        let out = OutputId(2);
        assert!(effects.glass_blurs(out, at(0)));
        effects.blur_allocation_failed(out, at(10));
        assert!(!effects.glass_blurs(out, at(20)));
        assert!(matches!(
            effects.blur_status()[0].state,
            BlurState::Fallback {
                reason: FallbackReason::Allocation,
                ..
            }
        ));
        effects.output_gone(out);
        assert!(effects.blur_status().is_empty());
    }

    /// The status lists each output whose blur was asked of or that drew a glass, with its
    /// glasses' counts (what `kokectl effects status` shows: I3).
    #[test]
    fn the_blur_status_lists_the_outputs_with_their_glasses() {
        let mut effects = Effects::default();
        assert!(effects.blur_status().is_empty());
        effects.glass_blurs(OutputId(2), at(0));
        let stats = GlassStats {
            runs: 3,
            reuses: 40,
            batches: 2,
            kept: 0,
        };
        effects.glass_drawn(OutputId(1), stats);
        let status = effects.blur_status();
        assert_eq!(
            status.iter().map(|s| s.output).collect::<Vec<_>>(),
            [OutputId(1), OutputId(2)]
        );
        assert_eq!(status[0].glass, Some(stats));
        assert_eq!(status[1].glass, None);
        assert!(status.iter().all(|s| s.state == BlurState::Enabled));
    }

    /// The tint alone through the frame of the app: the frame asks the watch.
    #[test]
    fn the_frame_follows_the_watch() {
        use crate::elements::ui::aero::{Admission, AeroFrame};
        let mut effects = Effects::default();
        let out = OutputId(4);
        frames(&mut effects, out, 0, 2_100, 2.0);
        let mut frame = AeroFrame::new((100, 100).into(), effects.glass_blurs(out, at(2_200)));
        assert_eq!(
            frame.admit(crate::wm::WindowId::from_parts(1, 1), 1, None),
            Admission::Refused
        );
        let mut frame = AeroFrame::new((100, 100).into(), effects.glass_blurs(out, at(60_000)));
        assert_eq!(
            frame.admit(crate::wm::WindowId::from_parts(1, 1), 1, None),
            Admission::Blurs
        );
    }
}

/// Overruns the user draws' budget at every frame for 24 frames of `output`, drawing `shader`;
/// returns the shaders sent back.
fn overrun_user(
    effects: &mut Effects,
    output: OutputId,
    shader: [u8; 32],
    from_ms: u64,
) -> Vec<[u8; 32]> {
    let times = FrameTimes::Measured(PassTimes {
        user: Some(Duration::from_micros(4_100)),
        ..PassTimes::default()
    });
    let drew = std::collections::BTreeSet::from([shader]);
    let mut sent = Vec::new();
    for i in 0..24 {
        sent.extend(effects.shaders_settled(output, at(from_ms + i * 16), times, &drew));
    }
    sent
}

/// G5 (m7-plan 4.7): a user's shader is admitted as a heavy effect is: its first use with this
/// build writes its marker `user-<hex>` first; a device loss during its trial quarantines it
/// (every user key on trial), and only `kokectl effects reset` (no name) brings it back.
#[test]
fn a_users_shader_is_on_trial_and_a_loss_quarantines_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    let (a, b) = ([0xaa; 32], [0xbb; 32]);
    let marker = |key: [u8; 32]| {
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        dir.path().join("trial").join(format!("user-{hex}"))
    };
    assert!(effects.admit_shader(a, at(0)));
    assert!(
        marker(a).exists(),
        "the marker is written before the first use"
    );
    assert!(effects.admit_shader(b, at(0)));
    assert_eq!(effects.shader_trial(a), TrialState::Trying);
    effects.shader_used(a, GpuPoint::new(3));
    effects.device_lost();
    assert_eq!(
        effects.quarantined_shaders(),
        vec![a, b],
        "every user key on trial"
    );
    assert!(!effects.admit_shader(a, at(0)));
    assert!(!marker(a).exists());
    effects.config_reloaded();
    assert!(
        !effects.admit_shader(b, at(0)),
        "a reload does not bring it back"
    );
    effects.reset(Some(Effect::Zap));
    assert!(!effects.admit_shader(b, at(0)), "nor a built-in's reset");
    effects.reset(None);
    assert!(effects.quarantined_shaders().is_empty());
    assert!(effects.admit_shader(a, at(0)) && effects.admit_shader(b, at(0)));
}

/// A trial of a user's shader is proven as a heavy effect's: its use completed and showed and
/// PROVEN_AFTER passed without a loss.
#[test]
fn a_users_shader_is_proven_after_its_use_showed() {
    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    let a = [0xaa; 32];
    assert!(effects.admit_shader(a, at(0)));
    effects.shader_used(a, GpuPoint::new(1));
    effects.presented(GpuPoint::new(1), at(10));
    effects.completed(GpuPoint::new(1), at(10));
    let after = at(10).checked_add(PROVEN_AFTER).unwrap();
    effects.completed(GpuPoint::new(2), after);
    assert_eq!(effects.shader_trial(a), TrialState::Proven);
    effects.device_lost();
    assert!(
        effects.admit_shader(a, at(0)),
        "proven: a loss does not quarantine it"
    );
}

/// Without the trial directory the users' shaders stay off for the session, as the heavy
/// effects do (no marker can be written before their first use).
#[test]
fn without_markers_the_users_shaders_stay_off() {
    let mut effects = Effects::default();
    assert!(!effects.admit_shader([1; 32], at(0)));
    let mut bypassed = Effects::new(Trials::open(TrialPlace {
        state: None,
        bypass: true,
        build: None,
    }));
    assert!(bypassed.admit_shader([1; 32], at(0)));
}

/// The user watch (PassKind::User, 2 ms): frames that overran twice it in at least half of
/// the latest 24 send the shaders they drew back to their fallbacks for the session, per
/// output; a reload or `kokectl effects reset` (no name) brings them back; the watch's windows
/// are told with the others'.
#[test]
fn the_user_watch_sends_overrunning_shaders_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    let a = [0xaa; 32];
    assert!(effects.admit_shader(a, at(0)));
    let under = FrameTimes::Measured(PassTimes {
        user: Some(Duration::from_micros(100)),
        ..PassTimes::default()
    });
    let drew = std::collections::BTreeSet::from([a]);
    assert!(
        effects
            .shaders_settled(OutputId(1), at(50), under, &drew)
            .is_empty()
    );
    assert!(
        effects
            .windows(at(60))
            .iter()
            .any(|w| w.scope.kind() == PassKind::User && w.submissions == 1)
    );
    assert_eq!(overrun_user(&mut effects, OutputId(1), a, 100), vec![a]);
    assert!(effects.shader_sent_back(a));
    assert!(!effects.admit_shader(a, at(0)));
    effects.config_reloaded();
    assert!(effects.admit_shader(a, at(0)));
    overrun_user(&mut effects, OutputId(2), a, 2_000);
    assert!(!effects.admit_shader(a, at(0)));
    effects.reset(Some(Effect::Zap));
    assert!(effects.shader_sent_back(a), "a built-in's reset leaves it");
    effects.reset(None);
    assert!(effects.admit_shader(a, at(0)));
}

/// G5 × G6 (integration 2's seam): a UI fill's shader is a user's shader as an effect's is:
/// the user watch that sent it back keeps the fills that name it from drawing too, until a
/// reload brings it back.
#[test]
fn the_user_watch_sends_a_fills_shader_back_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    let a = [0xaa; 32];
    assert!(effects.admit_shader(a, at(0)));
    assert!(effects.may_draw_fill_shader(a));
    assert_eq!(overrun_user(&mut effects, OutputId(1), a, 100), vec![a]);
    assert!(
        !effects.may_draw_fill_shader(a),
        "the watch sent it back: its fills draw their fallback"
    );
    effects.config_reloaded();
    assert!(effects.may_draw_fill_shader(a));
}

/// Judgment-log 131 (J-9073; J-9090, the review's I3), 134: an output's counts of its glasses
/// past its blur area are kept where its frame admits them: a loss of the device does not
/// forget them (it forgets the glasses' blurs and reuses), they keep the output in `kokectl
/// effects status` on their own, and they go with the output. Those that draw their tint
/// alone (their kept blur stale for too long) and those that draw the blur it kept are
/// counted apart (J-10057).
#[test]
fn the_glasses_past_the_area_outlive_a_loss_and_go_with_their_output() {
    use super::PastAreaCounts;
    use crate::elements::ui::aero::{Admission, AeroFrame, Wait};
    use crate::wm::WindowId;

    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    let mut frame = AeroFrame::new((100, 100).into(), true);
    assert_eq!(
        frame.admit(WindowId::from_parts(1, 1), 30_000, None),
        Admission::KeptOnly,
        "past the area"
    );
    let expired = Wait {
        since: 1,
        due: false,
        expired: true,
        eligible: true,
    };
    assert_eq!(
        frame.admit(WindowId::from_parts(2, 1), 30_000, Some(expired)),
        Admission::KeptOnly,
        "past the area and KEPT_FOR: its tint alone"
    );
    effects.glasses_made(OutputId(1), frame);
    effects.glass_drawn(OutputId(1), koke_render::GlassStats::default());
    effects.device_lost();
    let told = effects.blur_status();
    assert_eq!(told.len(), 1, "the counts alone keep it: {told:?}");
    assert_eq!(told[0].output, OutputId(1));
    assert_eq!(told[0].glass, None, "the loss forgot the glasses' counts");
    assert_eq!(
        told[0].past_area,
        PastAreaCounts {
            latest: 1,
            session: 1,
            kept: 1,
        },
        "the loss kept these"
    );
    effects.output_gone(OutputId(1));
    let told = effects.blur_status();
    assert!(told.is_empty(), "gone with the output: {told:?}");
}

/// Judgment-log 136 (J-10237): an output's glasses that blurred mapped with their windows are
/// counted where its frame admits them, in its latest frame and in the session (each glass once
/// a frame); a loss of the device does not forget them, they keep the output in `kokectl
/// effects status` on their own, and they go with the output.
#[test]
fn the_glasses_that_blur_mapped_are_counted_and_outlive_a_loss() {
    use super::MappedCounts;
    use crate::elements::ui::aero::AeroFrame;

    let dir = tempfile::tempdir().unwrap();
    let mut effects = gate(dir.path());
    let frame_of = |mapped: u64| {
        let mut frame = AeroFrame::new((100, 100).into(), true);
        for _ in 0..mapped {
            frame.blurs_mapped();
        }
        frame
    };
    effects.glasses_made(OutputId(1), frame_of(2));
    effects.glasses_made(OutputId(1), frame_of(1));
    effects.device_lost();
    let told = effects.blur_status();
    assert_eq!(told.len(), 1, "the counts alone keep it: {told:?}");
    assert_eq!(told[0].output, OutputId(1));
    assert_eq!(
        told[0].mapped,
        MappedCounts {
            latest: 1,
            session: 3,
        },
        "the latest frame's, and the session's"
    );
    effects.glasses_made(OutputId(1), frame_of(0));
    assert_eq!(
        effects.blur_status()[0].mapped,
        MappedCounts {
            latest: 0,
            session: 3,
        },
        "none now"
    );
    effects.output_gone(OutputId(1));
    let told = effects.blur_status();
    assert!(told.is_empty(), "gone with the output: {told:?}");
}
