// SPDX-License-Identifier: GPL-3.0-or-later
//! m6-plan 12.9 and 4.13 L0: what an output-management client asks of a head becomes the
//! monitor's runtime wishes by one mapping (the scale rounded, a custom mode refused, the
//! mode of the color shown, the VRR mode from `adaptive_sync`, never a color); a
//! configuration that was not carried out is a refusal, a rollback or a failed rollback; a
//! configuration of another serial is cancelled, after `already_used` and before
//! `unconfigured_head`.

use koke_geom::{Point, Scale120, Size, Transform};

use super::{
    ConfigurationCheck, HeadMode, HeadScale, HeadSettings, HeadWanted, HeadsChangeFailure,
    HeadsChangeOutcome, HeadsChangeRefusal, HeadsSerial, check_configuration,
};
use crate::app::control::ControlError;
use crate::app::output_config::ConfigureOutputsError;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::output::configure::{ConfigureError, Head, HeadId, HeadIdentity, Mode, PlanError};
use crate::output::vrr::VrrMode;

const DP2: HeadId = HeadId(521);

fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
    Mode {
        size: Size::new(w, h).expect("a size"),
        refresh_mhz,
    }
}

/// DP-2 in its three 4K modes.
fn dp2() -> Head {
    Head {
        id: DP2,
        identity: HeadIdentity {
            make: "IOC".into(),
            model: "27M2V".into(),
            serial: String::new(),
            connector: "DP-2".into(),
        },
        modes: vec![
            mode(3840, 2160, 60_000),
            mode(3840, 2160, 143_998),
            mode(3840, 2160, 30_000),
        ],
    }
}

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a scale")
}

#[test]
fn a_scale_is_rounded_to_the_nearest_120th_within_its_range() {
    let rows: [(f64, Option<HeadScale>); 12] = [
        (1.0, Some(HeadScale::Scale(scale(120)))),
        (1.5, Some(HeadScale::Scale(scale(180)))),
        // wdisplays' free values: within 1/240 of what is shown.
        (1.333_333, Some(HeadScale::Scale(scale(160)))),
        (1.004_2, Some(HeadScale::Scale(scale(121)))),
        (1.0 / 120.0, Some(HeadScale::Scale(scale(1)))),
        (16.0, Some(HeadScale::Scale(scale(1920)))),
        (0.001, Some(HeadScale::OutOfRange)),
        (16.01, Some(HeadScale::OutOfRange)),
        (f64::INFINITY, Some(HeadScale::OutOfRange)),
        (0.0, None),
        (-1.0, None),
        (f64::NAN, None),
    ];
    for (value, want) in rows {
        assert_eq!(HeadScale::of(value), want, "{value}");
        if let Some(HeadScale::Scale(s)) = want {
            assert!((s.as_f64() - value).abs() <= 1.0 / 240.0, "{value}");
        }
    }
}

#[test]
fn a_malformed_custom_mode_is_an_error_and_a_well_formed_one_is_refused() {
    assert_eq!(HeadMode::custom(1920, 1080, 60_000), Some(HeadMode::Custom));
    assert_eq!(HeadMode::custom(1920, 1080, 0), Some(HeadMode::Custom));
    for (w, h, r) in [
        (0, 1080, 60_000),
        (1920, 0, 60_000),
        (-1, 1080, 0),
        (1920, 1080, -1),
    ] {
        assert_eq!(HeadMode::custom(w, h, r), None, "{w}x{h}@{r}");
    }
    let custom = HeadWanted::Enabled(HeadSettings {
        mode: Some(HeadMode::Custom),
        ..HeadSettings::default()
    });
    assert!(matches!(
        custom.output_settings(&dp2(), false, VrrMode::OnDemand),
        Err(HeadsChangeRefusal::Mode { head: DP2 })
    ));
}

#[test]
fn a_disabled_head_is_wanted_off_and_nothing_else() {
    let off = HeadWanted::Disabled
        .output_settings(&dp2(), true, VrrMode::Always)
        .expect("taken");
    assert_eq!(
        off,
        OutputSettings {
            enabled: Some(false),
            ..OutputSettings::default()
        }
    );
}

#[test]
fn an_enabled_head_sets_what_the_client_set_and_never_a_color() {
    let settings = HeadSettings {
        mode: Some(HeadMode::Listed(mode(3840, 2160, 143_998))),
        position: Some(Point::new(-3840, 120)),
        scale: Some(HeadScale::Scale(scale(240))),
        transform: Some(Transform::_90),
        adaptive_sync: None,
    };
    let sdr = HeadWanted::Enabled(settings)
        .output_settings(&dp2(), false, VrrMode::OnDemand)
        .expect("taken");
    let asked = ModeSpec {
        width: 3840,
        height: 2160,
        refresh_mhz: Some(143_998),
    };
    assert_eq!(
        sdr,
        OutputSettings {
            enabled: Some(true),
            mode: Some(asked),
            position: Some(Point::new(-3840, 120)),
            scale: Some(scale(240)),
            transform: Some(Transform::_90),
            ..OutputSettings::default()
        }
    );
    // While the head shows HDR, the mode is HDR's own: SDR's stays what `hdr off` goes back to.
    let hdr = HeadWanted::Enabled(settings)
        .output_settings(&dp2(), true, VrrMode::OnDemand)
        .expect("taken");
    assert_eq!(
        hdr,
        OutputSettings {
            mode: None,
            hdr_mode: Some(asked),
            ..sdr
        }
    );
    for taken in [sdr, hdr] {
        assert_eq!(
            (taken.hdr, taken.sdr_white, taken.peak, taken.min),
            (None, None, None, None)
        );
    }
    let nothing = HeadWanted::Enabled(HeadSettings::default())
        .output_settings(&dp2(), false, VrrMode::Off)
        .expect("taken");
    assert_eq!(
        nothing,
        OutputSettings {
            enabled: Some(true),
            ..OutputSettings::default()
        }
    );
}

#[test]
fn a_mode_the_head_does_not_offer_and_a_scale_out_of_range_are_refused() {
    let unlisted = HeadWanted::Enabled(HeadSettings {
        mode: Some(HeadMode::Listed(mode(1920, 1080, 60_000))),
        ..HeadSettings::default()
    });
    assert!(matches!(
        unlisted.output_settings(&dp2(), false, VrrMode::OnDemand),
        Err(HeadsChangeRefusal::Mode { head: DP2 })
    ));
    let huge = HeadWanted::Enabled(HeadSettings {
        scale: Some(HeadScale::OutOfRange),
        ..HeadSettings::default()
    });
    assert!(matches!(
        huge.output_settings(&dp2(), false, VrrMode::OnDemand),
        Err(HeadsChangeRefusal::Setting { head: DP2 })
    ));
}

#[test]
fn adaptive_sync_maps_onto_the_vrr_mode() {
    let rows = [
        (Some(true), VrrMode::Off, Some(VrrMode::OnDemand)),
        (Some(true), VrrMode::OnDemand, Some(VrrMode::OnDemand)),
        (Some(true), VrrMode::Always, Some(VrrMode::Always)),
        (Some(false), VrrMode::Off, Some(VrrMode::Off)),
        (Some(false), VrrMode::OnDemand, Some(VrrMode::Off)),
        (Some(false), VrrMode::Always, Some(VrrMode::Off)),
        (None, VrrMode::Always, None),
    ];
    for (adaptive_sync, now, want) in rows {
        let wanted = HeadWanted::Enabled(HeadSettings {
            adaptive_sync,
            ..HeadSettings::default()
        });
        let taken = wanted.output_settings(&dp2(), false, now).expect("taken");
        assert_eq!(taken.vrr, want, "{adaptive_sync:?} {now:?}");
    }
}

fn modes(error: ConfigureError) -> ConfigureOutputsError {
    ConfigureOutputsError::Modes(ControlError::Configure(error))
}

#[test]
fn a_configuration_not_carried_out_is_a_refusal_a_rollback_or_a_failed_rollback() {
    let hdr = PlanError::HdrRefresh {
        head: DP2,
        refresh_mhz: 143_998,
        max_mhz: 60_000,
    };
    let outcome = |e: ConfigureOutputsError| format!("{:?}", HeadsChangeOutcome::from(e));
    let rows: Vec<(ConfigureOutputsError, HeadsChangeOutcome)> = vec![
        (
            ConfigureOutputsError::Rules(hdr),
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Rules(hdr)),
        ),
        (
            modes(ConfigureError::TestRefused {
                reason: "EINVAL".into(),
            }),
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Test("EINVAL".into())),
        ),
        (
            modes(ConfigureError::UnknownHead(DP2)),
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Heads),
        ),
        (
            modes(ConfigureError::UnknownMode {
                head: DP2,
                mode: mode(1, 1, 1),
            }),
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Mode { head: DP2 }),
        ),
        (
            modes(ConfigureError::NoCrtc(DP2)),
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::NoCrtc { head: DP2 }),
        ),
        (
            ConfigureOutputsError::Modes(ControlError::Unsupported),
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Unsupported),
        ),
        (
            ConfigureOutputsError::Modes(ControlError::Refused("busy".into())),
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Test(
                "the backend refused: busy".into(),
            )),
        ),
        (
            modes(ConfigureError::Refused {
                head: DP2,
                reason: "its first frame: EINVAL".into(),
            }),
            HeadsChangeOutcome::RolledBack(HeadsChangeFailure::Head {
                head: DP2,
                reason: "its first frame: EINVAL".into(),
            }),
        ),
        (
            modes(ConfigureError::RollbackFailed {
                head: DP2,
                reason: "making its chain: EINVAL".into(),
                cause: crate::output::configure::FirstFailure::Kms,
                off: vec![DP2, HeadId(535)],
                not_yet: Vec::new(),
            }),
            HeadsChangeOutcome::RollbackFailed {
                cause: HeadsChangeFailure::Head {
                    head: DP2,
                    reason: "making its chain: EINVAL".into(),
                },
                off: vec![DP2, HeadId(535)],
            },
        ),
    ];
    for (error, want) in rows {
        let shown = error.to_string();
        assert_eq!(outcome(error), format!("{want:?}"), "{shown}");
    }
}

/// W10 T2 (judgment-log J-12128 (5)): a head that could not be lit for want of fds rolls the
/// change back, and the failure says so, not that KMS refused it.
#[test]
fn a_head_left_off_for_want_of_fds_is_not_told_as_a_kms_refusal() {
    let reason = "its first frame: kokeWM is out of fds: exporting the render fence: EMFILE";

    let outcome = HeadsChangeOutcome::from(modes(ConfigureError::NotYet {
        head: DP2,
        reason: reason.into(),
    }));

    let cause = match outcome {
        HeadsChangeOutcome::RolledBack(cause) => cause,
        other => panic!("rolled back, not {other:?}"),
    };
    assert_eq!(cause.head(), DP2);
    assert_eq!(
        cause.to_string(),
        format!("head 521 could not be lit: {reason}")
    );
}

#[test]
fn the_serial_wraps_and_is_only_told_equal() {
    assert_eq!(HeadsSerial(0).next(), HeadsSerial(1));
    assert_eq!(HeadsSerial(u32::MAX).next(), HeadsSerial(0));
    assert_ne!(HeadsSerial(u32::MAX).next(), HeadsSerial(u32::MAX));
}

#[test]
fn a_configuration_is_checked_used_then_serial_then_heads() {
    let (old, now) = (HeadsSerial(7), HeadsSerial(8));
    let rows = [
        (true, old, false, ConfigurationCheck::AlreadyUsed),
        (true, now, true, ConfigurationCheck::AlreadyUsed),
        (false, old, false, ConfigurationCheck::Cancelled),
        (false, old, true, ConfigurationCheck::Cancelled),
        (false, now, false, ConfigurationCheck::UnconfiguredHead),
        (false, now, true, ConfigurationCheck::CarryOut),
    ];
    for (used, made_at, named, want) in rows {
        assert_eq!(
            check_configuration(used, made_at, now, named),
            want,
            "{used} {made_at:?} {named}"
        );
    }
    // After a wrap, a serial is not older or newer: only another.
    assert_eq!(
        check_configuration(false, HeadsSerial(u32::MAX), HeadsSerial(0), true),
        ConfigurationCheck::Cancelled
    );
    assert_eq!(
        check_configuration(false, HeadsSerial(0), HeadsSerial(u32::MAX).next(), true),
        ConfigurationCheck::CarryOut
    );
}
