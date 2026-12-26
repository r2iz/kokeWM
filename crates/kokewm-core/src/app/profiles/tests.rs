// SPDX-License-Identifier: GPL-3.0-or-later
use koke_color::Nits;
use koke_geom::{Framebuffer, GlobalLogical, Point, Scale120, Size, Transform};

use super::{
    HeadMatch, MirrorWish, Mirroring, ModeSpec, OutputSettings, Overrides, Profile, Profiles,
    resolve,
};
use crate::app::corrections::CorrectionFiles;
use crate::backend::tty::edid::head_identity;
use crate::output::configure::{
    ColorOverrides, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity, Mode,
    Power, Shows,
};

fn fixture(connector: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/edid/{connector}.bin",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
    Mode {
        size: Size::<i32, Framebuffer>::new(w, h).expect("a size"),
        refresh_mhz,
    }
}

fn scale(value: f64) -> Scale120 {
    Scale120::from_f64_rounded(value).expect("a scale")
}

const HDMI: HeadId = HeadId(1);
const DP2: HeadId = HeadId(2);
const DP4: HeadId = HeadId(3);

/// This machine's heads (m2-plan 1.3), identified from the masked EDID fixtures; their
/// preferred modes first, as KMS lists them.
fn desk() -> Vec<Head> {
    vec![
        Head {
            id: HDMI,
            identity: head_identity("HDMI-A-2", &fixture("HDMI-A-2")),
            modes: vec![mode(1920, 1080, 60_000), mode(1280, 720, 60_000)],
        },
        Head {
            id: DP2,
            identity: head_identity("DP-2", &fixture("DP-2")),
            modes: vec![
                mode(3840, 2160, 60_000),
                mode(3840, 2160, 143_998),
                mode(3840, 2160, 120_000),
                mode(2560, 1440, 59_951),
            ],
        },
        Head {
            id: DP4,
            identity: head_identity("DP-4", &fixture("DP-4")),
            modes: vec![mode(1920, 1080, 60_000), mode(1920, 1080, 74_973)],
        },
    ]
}

/// What `resolve` gives a head of no profile in `mode` at `(x, y)`.
fn default_output(mode: Mode, x: i32, y: i32) -> DesiredOutput {
    DesiredOutput {
        enabled: true,
        mode,
        position: Point::new(x, y),
        scale: Scale120::ONE,
        transform: Transform::Normal,
        color: DesiredColor::Sdr,
        power: Power::On,
        shows: Shows::Desktop,
    }
}

fn by_connector(connector: &str, settings: OutputSettings) -> Profile {
    Profile {
        matcher: HeadMatch {
            connector: Some(connector.into()),
            ..HeadMatch::default()
        },
        settings,
        correction: CorrectionFiles::default(),
        mirror: Mirroring::default(),
    }
}

fn by_monitor(identity: &HeadIdentity, settings: OutputSettings) -> Profile {
    Profile {
        matcher: HeadMatch {
            make: Some(identity.make.clone()),
            model: Some(identity.model.clone()),
            serial: Some(identity.serial.clone()),
            connector: None,
        },
        settings,
        correction: CorrectionFiles::default(),
        mirror: Mirroring::default(),
    }
}

fn at(x: i32, y: i32) -> OutputSettings {
    OutputSettings {
        position: Some(Point::new(x, y)),
        ..OutputSettings::default()
    }
}

/// The profile of appendix B for this machine: DP-2 and DP-4 by their EDIDs, the AV
/// amplifier (which has no serial) by its connector.
fn desk_profiles() -> Profiles {
    let heads = desk();
    Profiles {
        outputs: vec![
            by_monitor(
                &heads[1].identity,
                OutputSettings {
                    mode: Some(ModeSpec {
                        width: 3840,
                        height: 2160,
                        refresh_mhz: Some(143_998),
                    }),
                    scale: Some(scale(1.5)),
                    hdr: Some(false),
                    sdr_white: Some(Nits::new(203.0).expect("a luminance")),
                    ..at(1920, 0)
                },
            ),
            by_connector(
                "HDMI-A-2",
                OutputSettings {
                    mode: Some(ModeSpec {
                        width: 1920,
                        height: 1080,
                        refresh_mhz: Some(60_000),
                    }),
                    scale: Some(Scale120::ONE),
                    ..at(0, 360)
                },
            ),
            by_monitor(&heads[2].identity, at(4480, 360)),
        ],
    }
}

fn position(desired: &DesiredOutputs, head: HeadId) -> Point<i32, GlobalLogical> {
    desired.get(head).expect("the head is listed").position
}

#[test]
fn without_profiles_every_head_is_driven_in_its_preferred_mode_side_by_side() {
    let desired = resolve(&desk(), &Profiles::default(), &Overrides::default());

    let mut expected = DesiredOutputs::default();
    expected.set(HDMI, default_output(mode(1920, 1080, 60_000), 0, 0));
    expected.set(DP2, default_output(mode(3840, 2160, 60_000), 1920, 0));
    expected.set(DP4, default_output(mode(1920, 1080, 60_000), 5760, 0));
    assert_eq!(desired, expected);
}

#[test]
fn the_profile_of_this_machine_drives_it_as_kanshi_and_wayfire_did() {
    let desired = resolve(&desk(), &desk_profiles(), &Overrides::default());

    let mut expected = DesiredOutputs::default();
    expected.set(HDMI, default_output(mode(1920, 1080, 60_000), 0, 360));
    expected.set(
        DP2,
        DesiredOutput {
            scale: scale(1.5),
            ..default_output(mode(3840, 2160, 143_998), 1920, 0)
        },
    );
    expected.set(DP4, default_output(mode(1920, 1080, 60_000), 4480, 360));
    assert_eq!(desired, expected);
}

/// A runtime change wins over the profile, the profile over the defaults, field by field.
#[test]
fn a_runtime_change_wins_over_the_profile_field_by_field() {
    let heads = desk();
    let mut runtime = Overrides::default();
    runtime.set(
        heads[1].identity.clone(),
        OutputSettings {
            scale: Some(scale(2.0)),
            transform: Some(Transform::Flipped),
            ..OutputSettings::default()
        },
    );

    let desired = resolve(&heads, &desk_profiles(), &runtime);

    let dp2 = desired.get(DP2).expect("DP-2");
    assert_eq!(dp2.scale, scale(2.0), "the runtime change");
    assert_eq!(dp2.transform, Transform::Flipped, "the runtime change");
    assert_eq!(dp2.mode, mode(3840, 2160, 143_998), "the profile");
    assert_eq!(dp2.position, Point::new(1920, 0), "the profile");
    assert_eq!(dp2.color, DesiredColor::Sdr, "the profile");
    assert_eq!(
        position(&desired, DP4),
        Point::new(3840, 360),
        "DP-4 moves up to the smaller DP-2"
    );
    assert_eq!(
        desired.get(HDMI).map(|o| o.scale),
        Some(Scale120::ONE),
        "the default"
    );
}

/// Two panels of one model without a serial: each keeps its own profile and its own runtime
/// change, by connector.
#[test]
fn two_panels_without_a_serial_stay_distinct() {
    let edid = fixture("HDMI-A-2");
    let left = head_identity("HDMI-A-1", &edid);
    let right = head_identity("HDMI-A-2", &edid);
    assert_eq!(left.serial, "");
    let heads = [
        Head {
            id: HeadId(10),
            identity: left.clone(),
            modes: vec![mode(1920, 1080, 60_000)],
        },
        Head {
            id: HeadId(11),
            identity: right.clone(),
            modes: vec![mode(1920, 1080, 60_000)],
        },
    ];
    let panel = |identity: &HeadIdentity, settings: OutputSettings| Profile {
        matcher: HeadMatch {
            connector: Some(identity.connector.clone()),
            ..by_monitor(identity, OutputSettings::default()).matcher
        },
        settings,
        correction: CorrectionFiles::default(),
        mirror: Mirroring::default(),
    };
    let saved = Profiles {
        outputs: vec![
            panel(
                &right,
                OutputSettings {
                    scale: Some(scale(1.25)),
                    ..at(0, 0)
                },
            ),
            panel(&left, at(1536, 0)),
        ],
    };
    let mut runtime = Overrides::default();
    runtime.set(
        left.clone(),
        OutputSettings {
            scale: Some(scale(2.0)),
            ..OutputSettings::default()
        },
    );

    let desired = resolve(&heads, &saved, &runtime);

    let left_out = desired.get(HeadId(10)).expect("the left panel");
    let right_out = desired.get(HeadId(11)).expect("the right panel");
    assert_eq!(
        (left_out.scale, left_out.position),
        (scale(2.0), Point::new(1536, 0))
    );
    assert_eq!(
        (right_out.scale, right_out.position),
        (scale(1.25), Point::new(0, 0))
    );
}

#[test]
fn the_most_specific_profile_wins_then_the_first() {
    let heads = desk();
    let scaled = |value: f64| OutputSettings {
        scale: Some(scale(value)),
        ..OutputSettings::default()
    };
    let saved = Profiles {
        outputs: vec![
            by_connector("DP-2", scaled(2.0)),
            by_monitor(&heads[1].identity, scaled(1.5)),
            by_monitor(&heads[1].identity, scaled(1.75)),
            by_connector("DP-4", scaled(1.25)),
            by_connector("DP-4", scaled(1.75)),
        ],
    };

    let desired = resolve(&heads, &saved, &Overrides::default());

    assert_eq!(desired.get(DP2).map(|o| o.scale), Some(scale(1.5)));
    assert_eq!(desired.get(DP4).map(|o| o.scale), Some(scale(1.25)));
}

#[test]
fn a_profile_of_another_monitor_does_not_apply() {
    let heads = desk();
    let mut other = heads[1].identity.clone();
    other.serial = "ANOTHER".into();
    let saved = Profiles {
        outputs: vec![by_monitor(
            &other,
            OutputSettings {
                scale: Some(scale(2.0)),
                ..OutputSettings::default()
            },
        )],
    };

    let desired = resolve(&heads, &saved, &Overrides::default());

    assert_eq!(desired.get(DP2).map(|o| o.scale), Some(Scale120::ONE));
}

fn with_mode(spec: ModeSpec) -> Profiles {
    Profiles {
        outputs: vec![by_connector(
            "DP-2",
            OutputSettings {
                mode: Some(spec),
                ..OutputSettings::default()
            },
        )],
    }
}

fn dp2_mode(spec: ModeSpec) -> Mode {
    let desired = resolve(&desk(), &with_mode(spec), &Overrides::default());
    desired.get(DP2).expect("DP-2").mode
}

#[test]
fn a_mode_is_the_heads_mode_of_that_size_and_the_nearest_refresh() {
    let spec = |width, height, refresh_mhz| ModeSpec {
        width,
        height,
        refresh_mhz,
    };
    assert_eq!(
        dp2_mode(spec(3840, 2160, Some(144_000))),
        mode(3840, 2160, 143_998),
        "144 Hz is 143.998"
    );
    assert_eq!(
        dp2_mode(spec(2560, 1440, Some(60_000))),
        mode(2560, 1440, 59_951)
    );
    assert_eq!(
        dp2_mode(spec(3840, 2160, None)),
        mode(3840, 2160, 143_998),
        "the fastest of the size"
    );
    assert_eq!(
        dp2_mode(spec(3840, 2160, Some(100_000))),
        mode(3840, 2160, 60_000),
        "no 100 Hz: the preferred mode"
    );
    assert_eq!(
        dp2_mode(spec(1024, 768, None)),
        mode(3840, 2160, 60_000),
        "no such size: the preferred mode"
    );
}

#[test]
fn a_disabled_head_is_listed_off_and_left_out_of_the_layout() {
    let mut saved = desk_profiles();
    saved.outputs[1].settings.enabled = Some(false);

    let desired = resolve(&desk(), &saved, &Overrides::default());

    assert_eq!(desired.get(HDMI).map(|o| o.enabled), Some(false));
    assert_eq!(position(&desired, DP2), Point::new(1920, 0));
    assert_eq!(position(&desired, DP4), Point::new(4480, 360));
}

#[test]
fn heads_without_a_position_go_right_of_the_positioned_ones() {
    let saved = Profiles {
        outputs: vec![by_connector("DP-4", at(-1920, 500))],
    };

    let desired = resolve(&desk(), &saved, &Overrides::default());

    assert_eq!(position(&desired, DP4), Point::new(-1920, 500));
    assert_eq!(position(&desired, HDMI), Point::new(0, 500));
    assert_eq!(position(&desired, DP2), Point::new(1920, 500));
}

/// Profiles whose outputs overlap or leave gaps are packed into a layout without either.
#[test]
fn overlapping_or_distant_positions_are_repacked() {
    let saved = Profiles {
        outputs: vec![
            by_connector("HDMI-A-2", at(0, 0)),
            by_connector("DP-2", at(0, 0)),
            by_connector("DP-4", at(20_000, 0)),
        ],
    };

    let desired = resolve(&desk(), &saved, &Overrides::default());

    assert_eq!(position(&desired, HDMI), Point::new(0, 0));
    assert_eq!(position(&desired, DP2), Point::new(1920, 0));
    assert_eq!(position(&desired, DP4), Point::new(5760, 0));
}

#[test]
fn hdr_is_driven_at_the_profiles_white() {
    let hdr = |white: Option<f64>| {
        let saved = Profiles {
            outputs: vec![by_connector(
                "DP-2",
                OutputSettings {
                    hdr: Some(true),
                    sdr_white: white.map(|w| Nits::new(w).expect("a luminance")),
                    ..OutputSettings::default()
                },
            )],
        };
        let desired = resolve(&desk(), &saved, &Overrides::default());
        desired.get(DP2).expect("DP-2").color
    };
    assert_eq!(
        hdr(Some(203.0)),
        DesiredColor::Hdr(ColorOverrides {
            reference_white: Some(Nits::new(203.0).expect("a luminance")),
            ..ColorOverrides::default()
        })
    );
    assert_eq!(hdr(None), DesiredColor::Hdr(ColorOverrides::default()));
}

/// m5b-plan W6: a profile's peak and minimum come with its HDR, and a runtime change of
/// one keeps the profile's other.
#[test]
fn hdr_is_driven_at_the_profiles_peak_and_minimum() {
    let nits = |cd| Nits::new(cd).expect("a luminance");
    let saved = Profiles {
        outputs: vec![by_connector(
            "DP-2",
            OutputSettings {
                hdr: Some(true),
                peak: Some(nits(600.0)),
                min: Some(nits(0.05)),
                ..OutputSettings::default()
            },
        )],
    };
    let mut runtime = Overrides::default();
    let color = |runtime: &Overrides| {
        resolve(&desk(), &saved, runtime)
            .get(DP2)
            .expect("DP-2")
            .color
    };

    assert_eq!(
        color(&runtime),
        DesiredColor::Hdr(ColorOverrides {
            reference_white: None,
            peak: Some(nits(600.0)),
            min: Some(nits(0.05)),
        })
    );
    let dp2 = desk()
        .into_iter()
        .find(|head| head.id == DP2)
        .expect("DP-2")
        .identity;
    runtime.change(
        &dp2,
        OutputSettings {
            min: Some(nits(0.0)),
            ..OutputSettings::default()
        },
    );
    assert_eq!(
        color(&runtime),
        DesiredColor::Hdr(ColorOverrides {
            reference_white: None,
            peak: Some(nits(600.0)),
            min: Some(nits(0.0)),
        })
    );
}

#[test]
fn a_head_without_modes_is_not_listed() {
    let mut heads = desk();
    heads[0].modes.clear();

    let desired = resolve(&heads, &Profiles::default(), &Overrides::default());

    assert_eq!(desired.get(HDMI), None);
    assert_eq!(position(&desired, DP2), Point::new(0, 0));
}

/// m2-plan O2b: a runtime change sets only what it names: an HDR change keeps the scale an
/// earlier change set, and the profile's SDR white comes with the HDR.
#[test]
fn a_runtime_change_keeps_what_an_earlier_one_set() {
    let heads = desk();
    let dp2 = &heads[1].identity;
    let mut runtime = Overrides::default();
    runtime.change(
        dp2,
        OutputSettings {
            scale: Some(scale(2.0)),
            ..OutputSettings::default()
        },
    );
    runtime.change(
        dp2,
        OutputSettings {
            hdr: Some(true),
            ..OutputSettings::default()
        },
    );

    let desired = resolve(&heads, &desk_profiles(), &runtime);

    let out = desired.get(DP2).expect("DP-2");
    assert_eq!(out.scale, scale(2.0), "the earlier change");
    assert_eq!(
        out.color,
        DesiredColor::Hdr(ColorOverrides {
            reference_white: Some(Nits::new(203.0).expect("a luminance")),
            ..ColorOverrides::default()
        }),
        "the later change, at the profile's white"
    );
}

/// m2-plan O2b (`--save`): a monitor's settings go into the profile that applies to it,
/// over what it set (its match and the rest kept: the SDR white of a monitor turned to SDR
/// too); a monitor without one gets a new profile at the end; the others stay as they are.
#[test]
fn settings_merge_into_the_monitors_profile_or_a_new_one() {
    let heads = desk();
    let mut profiles = desk_profiles();
    let before = profiles.clone();

    profiles.merge(
        &heads[1].identity,
        OutputSettings {
            scale: Some(scale(1.25)),
            hdr: Some(false),
            ..OutputSettings::default()
        },
        &heads,
    );
    let mut dp4 = heads[2].identity.clone();
    dp4.serial = "ANOTHER".into();
    profiles.merge(
        &dp4,
        OutputSettings {
            scale: Some(scale(2.0)),
            ..OutputSettings::default()
        },
        &heads,
    );

    let mut expected = before.clone();
    expected.outputs[0].settings.scale = Some(scale(1.25));
    expected.outputs.push(Profile {
        matcher: HeadMatch::of(&dp4),
        settings: OutputSettings {
            scale: Some(scale(2.0)),
            ..OutputSettings::default()
        },
        correction: CorrectionFiles::default(),
        mirror: Mirroring::default(),
    });
    assert_eq!(profiles, expected);
    assert_eq!(
        profiles.outputs[0].settings.sdr_white,
        Some(Nits::new(203.0).expect("a luminance")),
        "the SDR white is kept"
    );
}

/// Two identical monitors side by side, each with a serial (`serial`, or the same one), the
/// right one on DP-3.
fn twins(right_serial: &str) -> Vec<Head> {
    let twin = |id, serial: &str, connector: &str| Head {
        id: HeadId(id),
        identity: HeadIdentity {
            make: "DEL".into(),
            model: "U2720Q".into(),
            serial: serial.into(),
            connector: connector.into(),
        },
        modes: vec![mode(3840, 2160, 60_000)],
    };
    vec![twin(11, "A1", "DP-1"), twin(13, right_serial, "DP-3")]
}

/// m2-plan O2b (`--save`): a profile that applies to another connected monitor as well (one
/// `model` match for two identical monitors) is not written into: the saved monitor gets a
/// profile of its own, with what the shared one set under what is saved, which wins for it;
/// the other monitor keeps what the shared profile sets. When the fields that tell a monitor
/// apart do not (two identical monitors with the same serial), its profile names its
/// connector too.
#[test]
fn a_save_into_a_profile_another_connected_monitor_shares_makes_one_of_its_own() {
    for right_serial in ["B2", "A1"] {
        let heads = twins(right_serial);
        let (left, right) = (&heads[0], &heads[1]);
        let correction = CorrectionFiles {
            lut: Some("warm.cube".into()),
            icc_profile: Some("u2720q.icc".into()),
        };
        let shared = Profile {
            matcher: HeadMatch {
                model: Some("U2720Q".into()),
                ..HeadMatch::default()
            },
            settings: OutputSettings {
                scale: Some(scale(1.5)),
                transform: Some(Transform::Flipped),
                ..OutputSettings::default()
            },
            correction: correction.clone(),
            mirror: Mirroring::default(),
        };
        let mut profiles = Profiles {
            outputs: vec![shared.clone()],
        };

        profiles.merge(
            &left.identity,
            OutputSettings {
                scale: Some(scale(2.0)),
                ..OutputSettings::default()
            },
            &heads,
        );

        assert_eq!(profiles.outputs.len(), 2, "{profiles:?}");
        assert_eq!(profiles.outputs[0], shared, "the shared profile is kept");
        let own = &profiles.outputs[1];
        assert!(own.matcher.matches(&left.identity), "{own:?}");
        assert!(!own.matcher.matches(&right.identity), "{own:?}");
        assert_eq!(
            own.settings,
            OutputSettings {
                scale: Some(scale(2.0)),
                transform: Some(Transform::Flipped),
                ..OutputSettings::default()
            }
        );
        assert_eq!(own.correction, correction);
        let desired = resolve(&heads, &profiles, &Overrides::default());
        let scale_of = |head: &Head| desired.get(head.id).expect("driven").scale;
        assert_eq!(scale_of(left), scale(2.0), "the saved monitor");
        assert_eq!(
            scale_of(right),
            scale(1.5),
            "the other keeps the shared one"
        );
    }
}

/// A monitor without a profile gets a new one that matches it alone among the connected
/// monitors, also when its make, model and serial match another's.
#[test]
fn a_new_profile_matches_its_monitor_alone() {
    let heads = twins("A1");
    let mut profiles = Profiles::default();

    profiles.merge(
        &heads[1].identity,
        OutputSettings {
            scale: Some(scale(2.0)),
            ..OutputSettings::default()
        },
        &heads,
    );

    let desired = resolve(&heads, &profiles, &Overrides::default());
    assert_eq!(desired.get(heads[1].id).expect("driven").scale, scale(2.0));
    assert_eq!(
        desired.get(heads[0].id).expect("driven").scale,
        Scale120::ONE,
        "the twin is not saved"
    );
}

/// m5b-plan H1a (4.9): a profile's `hdr_mode` is the mode its monitor is driven in while it
/// shows HDR, and its `mode` the one it is driven in otherwise, so that `hdr off` goes back to
/// the mode `hdr on` left (the runtime change of HDR changes neither).
#[test]
fn hdr_mode_is_the_mode_while_hdr_and_mode_otherwise() {
    let spec = |refresh_mhz| ModeSpec {
        width: 3840,
        height: 2160,
        refresh_mhz: Some(refresh_mhz),
    };
    let saved = Profiles {
        outputs: vec![by_connector(
            "DP-2",
            OutputSettings {
                mode: Some(spec(143_998)),
                hdr_mode: Some(spec(60_000)),
                ..OutputSettings::default()
            },
        )],
    };
    let identity = desk()[1].identity.clone();
    let with_hdr = |hdr| {
        let mut runtime = Overrides::default();
        runtime.change(
            &identity,
            OutputSettings {
                hdr: Some(hdr),
                ..OutputSettings::default()
            },
        );
        let desired = resolve(&desk(), &saved, &runtime);
        let dp2 = *desired.get(DP2).expect("DP-2");
        (dp2.mode, matches!(dp2.color, DesiredColor::Hdr(_)))
    };

    assert_eq!(with_hdr(true), (mode(3840, 2160, 60_000), true));
    assert_eq!(with_hdr(false), (mode(3840, 2160, 143_998), false));
    let unset = resolve(&desk(), &saved, &Overrides::default());
    assert_eq!(
        unset.get(DP2).expect("DP-2").mode,
        mode(3840, 2160, 143_998)
    );
}

/// ADR-044: only a profile that names the monitor itself and says `enabled = true` makes a VR
/// headset the desktop's; the one that applies decides.
#[test]
fn a_monitor_is_claimed_by_a_profile_that_names_it_and_turns_it_on() {
    let enabled = |enabled| OutputSettings {
        enabled,
        ..OutputSettings::default()
    };
    let profile = |make: Option<&str>, connector: Option<&str>, on| Profile {
        matcher: HeadMatch {
            make: make.map(str::to_owned),
            connector: connector.map(str::to_owned),
            ..HeadMatch::default()
        },
        settings: enabled(on),
        correction: CorrectionFiles::default(),
        mirror: Mirroring::default(),
    };
    let headset = HeadIdentity {
        make: "VRC".into(),
        model: "Headset".into(),
        serial: String::new(),
        connector: "DP-3".into(),
    };
    let claims = |outputs: Vec<Profile>| Profiles { outputs }.claims(&headset);
    assert!(!claims(vec![]));
    assert!(claims(vec![profile(Some("VRC"), None, Some(true))]));
    assert!(!claims(vec![profile(Some("VRC"), None, None)]), "not said");
    assert!(!claims(vec![profile(Some("VRC"), None, Some(false))]));
    assert!(!claims(vec![profile(None, Some("DP-3"), Some(true))]));
    assert!(!claims(vec![profile(Some("IOC"), None, Some(true))]));
    assert!(!claims(vec![
        profile(Some("VRC"), None, Some(true)),
        profile(Some("VRC"), Some("DP-3"), Some(false)),
    ]));
}

/// ADR-041: a head that mirrors another one has no place in the layout: the others are packed
/// as if it were not there, and it keeps the place asked for it for later.
#[test]
fn a_mirroring_head_is_left_out_of_the_layout() {
    let mut profiles = Profiles {
        outputs: vec![
            by_connector("HDMI-A-2", at(0, 0)),
            by_connector("DP-2", at(1920, 0)),
            by_connector("DP-4", at(5760, 0)),
        ],
    };
    let normal = resolve(&desk(), &profiles, &Overrides::default());
    assert_eq!(position(&normal, DP4), Point::new(5760, 0));

    profiles.outputs[1].mirror.wish = Some(MirrorWish::Of(HeadMatch {
        connector: Some("DP-4".into()),
        ..HeadMatch::default()
    }));
    let mirrored = resolve(&desk(), &profiles, &Overrides::default());

    let dp2 = mirrored.get(DP2).expect("DP-2");
    assert!(dp2.enabled, "it is driven");
    assert_eq!(dp2.shows, Shows::Mirror(DP4));
    assert!(!dp2.is_laid_out());
    assert_eq!(dp2.position, Point::new(1920, 0), "as asked");
    assert_eq!(position(&mirrored, HDMI), Point::new(0, 0));
    assert_eq!(position(&mirrored, DP4), Point::new(1920, 0), "next to it");
}
