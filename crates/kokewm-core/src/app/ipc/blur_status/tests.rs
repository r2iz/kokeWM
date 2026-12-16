// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: `effects status`'s blur (m6-plan 4.3a "ぼかしの落とし", I3): each state of U8's watch
//! as the IPC names it, a fallback's cooling left, and the glasses' counts.

use std::time::Duration;

use koke_ipc::reply::OutputBlur;
use koke_render::GlassStats;
use koke_time::MonoTime;

use super::{BlurStatus, output_blur};
use crate::app::effects::{BlurState, FallbackReason, MappedCounts, PastAreaCounts};

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn status(state: BlurState) -> BlurStatus {
    BlurStatus {
        state,
        cooling: Duration::from_secs(20),
        glass: GlassStats {
            runs: 120,
            reuses: 3400,
            batches: 30,
            kept: 0,
        },
        past_area: PastAreaCounts::default(),
        mapped: MappedCounts::default(),
    }
}

fn told(state: &str, reason: Option<&str>, left: Option<u64>) -> OutputBlur {
    OutputBlur {
        output: "DP-2".into(),
        state: state.into(),
        reason: reason.map(Into::into),
        cooling_left_ms: left,
        next_cooling_ms: 20_000,
        blurs: 120,
        reuses: 3400,
        batches: 30,
        past_area: 0,
        past_area_total: 0,
        past_area_kept: 0,
        mapped: 0,
        mapped_total: 0,
    }
}

#[test]
fn each_state_of_the_watch_is_told_by_its_name() {
    let now = at(10_000);
    let table = [
        (BlurState::Enabled, told("enabled", None, None)),
        (
            BlurState::Probe { since: at(9_000) },
            told("probe", None, None),
        ),
        (
            BlurState::Fallback {
                until: at(17_250),
                reason: FallbackReason::Overrun,
            },
            told("fallback", Some("overrun"), Some(7_250)),
        ),
        (
            BlurState::Fallback {
                until: at(10_500),
                reason: FallbackReason::Probe,
            },
            told("fallback", Some("probe"), Some(500)),
        ),
        (
            BlurState::Fallback {
                until: at(4_000),
                reason: FallbackReason::Allocation,
            },
            told("fallback", Some("allocation"), Some(0)),
        ),
    ];
    for (state, expected) in table {
        assert_eq!(
            output_blur("DP-2".into(), &status(state), now),
            expected,
            "{state:?}"
        );
    }
}

/// Judgment-log 131, 134: the glasses past the output's blur area, those that drew their tint
/// alone in its latest frame and in the session and those that drew the blur it kept in its
/// latest frame, are told as the IPC names them.
#[test]
fn the_glasses_past_the_area_are_told() {
    let status = BlurStatus {
        past_area: PastAreaCounts {
            latest: 2,
            session: 840,
            kept: 5,
        },
        ..status(BlurState::Enabled)
    };
    let told = output_blur("DP-2".into(), &status, at(0));
    assert_eq!(
        (told.past_area, told.past_area_total, told.past_area_kept),
        (2, 840, 5),
        "{told:?}"
    );
}

/// Judgment-log 136 (J-10237): the glasses that blurred mapped with their windows, in the
/// output's latest frame and in the session, are told as the IPC names them.
#[test]
fn the_glasses_that_blur_mapped_are_told() {
    let status = BlurStatus {
        mapped: MappedCounts {
            latest: 3,
            session: 412,
        },
        ..status(BlurState::Enabled)
    };
    let told = output_blur("DP-2".into(), &status, at(0));
    assert_eq!((told.mapped, told.mapped_total), (3, 412), "{told:?}");
}

/// The loop data's blur (wave 3b's integration): each output the effects watch or that drew
/// a glass, with what its watch says and its glasses' counts (none drawn: zero).
#[test]
fn the_state_tells_each_output_s_blur_from_its_effects() {
    let mut fixture = crate::testkit::fixture::Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let stats = GlassStats {
        runs: 4,
        reuses: 9,
        batches: 2,
        kept: 0,
    };
    fixture.state_mut().effects.glass_drawn(output, stats);
    let told = fixture.state().blur_status();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, output);
    assert_eq!(told[0].1.glass, stats);
    assert_eq!(told[0].1.state, BlurState::Enabled);
}

/// The wave 4b audit: the glasses' counts are of the device that drew them ("the blurs
/// computed since the GPU device was made"): a loss forgets them, and only the new device's
/// own blur tells counts again.
#[test]
fn a_loss_forgets_the_glasses_counts_until_the_new_device_blurs() {
    let mut fixture = crate::testkit::fixture::Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let before = GlassStats {
        runs: 4,
        reuses: 9,
        batches: 2,
        kept: 0,
    };
    fixture.state_mut().effects.glass_drawn(output, before);
    fixture.state_mut().effects_device_lost();
    let told = fixture.state().blur_status();
    assert!(
        told.iter().all(|(_, s)| s.glass == GlassStats::default()),
        "no counts of the lost device: {told:?}"
    );
    let after = GlassStats {
        runs: 1,
        reuses: 0,
        batches: 1,
        kept: 0,
    };
    fixture.state_mut().effects.glass_drawn(output, after);
    let told = fixture.state().blur_status();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].1.glass, after, "the new device's counts");
}
