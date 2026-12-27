// SPDX-License-Identifier: GPL-3.0-or-later
use crate::output::vrr::VrrMode;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;

use koke_color::Nits;
use koke_geom::{Framebuffer, Point, Scale120, ScaleError, Size, Transform};

use super::{Document, EntryProblem, ProfilesError, load, save, write_first};
use crate::app::corrections::CorrectionFiles;
use crate::app::profiles::{
    HeadMatch, MirrorFallback, MirrorProblem, MirrorWish, Mirroring, ModeSpec, OutputSettings,
    Overrides, Profile, Profiles, resolve,
};
use crate::output::configure::{
    ColorOverrides, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity, Mode,
    Power, Shows,
};

/// The `outputs.toml` of the M2 plan's appendix B.
const APPENDIX_B: &str = r#"
# outputs.toml(モニタごと。kokectl --save が書く)
[[output]]
match = { make = "…", model = "27M2V", serial = "…" }
mode = "3840x2160@143.998"
scale = 1.5
position = [1920, 0]
hdr = false
sdr_white = 203

[[output]]
match = { connector = "HDMI-A-2" }
mode = "1920x1080@60"
scale = 1.0
position = [0, 360]
"#;

fn parse(text: &str) -> Result<Profiles, ProfilesError> {
    Profiles::parse(text)
}

fn scale(value: f64) -> Scale120 {
    Scale120::from_f64_rounded(value).expect("a scale")
}

#[test]
fn the_example_of_the_plan_reads() {
    let profiles = parse(APPENDIX_B).expect("the example reads");

    assert_eq!(
        profiles,
        Profiles {
            outputs: vec![
                Profile {
                    matcher: HeadMatch {
                        make: Some("…".into()),
                        model: Some("27M2V".into()),
                        serial: Some("…".into()),
                        connector: None,
                    },
                    settings: OutputSettings {
                        auto_hdr: None,
                        blue_noise: None,
                        tearing: None,
                        enabled: None,
                        mode: Some(ModeSpec {
                            width: 3840,
                            height: 2160,
                            refresh_mhz: Some(143_998),
                        }),
                        hdr_mode: None,
                        position: Some(Point::new(1920, 0)),
                        scale: Some(scale(1.5)),
                        transform: None,
                        hdr: Some(false),
                        sdr_10bit: None,
                        sdr_white: Some(Nits::new(203.0).expect("a luminance")),
                        peak: None,
                        min: None,
                        vrr: None,
                        ..Default::default()
                    },
                    correction: CorrectionFiles::default(),
                    mirror: Mirroring::default(),
                },
                Profile {
                    matcher: HeadMatch {
                        connector: Some("HDMI-A-2".into()),
                        ..HeadMatch::default()
                    },
                    settings: OutputSettings {
                        mode: Some(ModeSpec {
                            width: 1920,
                            height: 1080,
                            refresh_mhz: Some(60_000),
                        }),
                        position: Some(Point::new(0, 360)),
                        scale: Some(Scale120::ONE),
                        ..OutputSettings::default()
                    },
                    correction: CorrectionFiles::default(),
                    mirror: Mirroring::default(),
                },
            ],
        }
    );
}

#[test]
fn an_empty_file_has_no_profiles() {
    assert_eq!(parse("").ok(), Some(Profiles::default()));
    assert_eq!(parse("# nothing yet\n").ok(), Some(Profiles::default()));
}

#[test]
fn every_field_reads() {
    let profiles = parse(
        r#"
        [[output]]
        match = { make = "BNQ", model = "BenQ GW2480", serial = "S", connector = "DP-4" }
        enabled = false
        mode = "1920x1080"
        hdr_mode = "1920x1080@59.94"
        scale = 2
        position = [-1920, 0]
        transform = "flipped-90"
        hdr = true
        tearing = true
        sdr_10bit = true
        icc_profile = "ioc.icc"
        lut = "/luts/warm.cube"
        peak = 600
        min = 0
        vrr = "always"
        "#,
    )
    .expect("reads");

    let profile = &profiles.outputs[0];
    assert_eq!(profile.matcher.connector.as_deref(), Some("DP-4"));
    assert_eq!(
        profile.correction,
        CorrectionFiles {
            lut: Some("/luts/warm.cube".into()),
            icc_profile: Some("ioc.icc".into()),
        }
    );
    assert_eq!(
        profile.settings,
        OutputSettings {
            auto_hdr: None,
            blue_noise: None,
            tearing: Some(true),
            enabled: Some(false),
            mode: Some(ModeSpec {
                width: 1920,
                height: 1080,
                refresh_mhz: None,
            }),
            hdr_mode: Some(ModeSpec {
                width: 1920,
                height: 1080,
                refresh_mhz: Some(59_940),
            }),
            position: Some(Point::new(-1920, 0)),
            scale: Some(scale(2.0)),
            transform: Some(Transform::Flipped90),
            hdr: Some(true),
            sdr_10bit: Some(true),
            sdr_white: None,
            peak: Some(Nits::new(600.0).expect("a luminance")),
            min: Some(Nits::new(0.0).expect("a luminance")),
            vrr: Some(VrrMode::Always),
            ..Default::default()
        }
    );
}

#[test]
fn every_transform_has_a_name() {
    let names = [
        ("normal", Transform::Normal),
        ("90", Transform::_90),
        ("180", Transform::_180),
        ("270", Transform::_270),
        ("flipped", Transform::Flipped),
        ("flipped-90", Transform::Flipped90),
        ("flipped-180", Transform::Flipped180),
        ("flipped-270", Transform::Flipped270),
    ];
    for (name, transform) in names {
        let text =
            format!("[[output]]\nmatch = {{ connector = \"DP-1\" }}\ntransform = \"{name}\"\n");
        let profiles = parse(&text).expect("reads");
        assert_eq!(profiles.outputs[0].settings.transform, Some(transform));
    }
}

/// Unknown keys are refused wherever they are, so a misspelt key is not silently ignored.
#[test]
fn unknown_keys_are_refused() {
    let texts = [
        ("outputs = []\n", "outputs"),
        (
            "[[output]]\nmatch = { connector = \"DP-1\" }\nscael = 1.5\n",
            "scael",
        ),
        ("[[output]]\nmatch = { vendor = \"IOC\" }\n", "vendor"),
    ];
    for (text, key) in texts {
        let refused = parse(text).expect_err("an unknown key");
        assert!(
            matches!(refused, ProfilesError::Syntax(_)) && refused.to_string().contains(key),
            "{key}: {refused}"
        );
    }
}

/// TOML's nan and inf are no luminance.
#[test]
fn a_peak_or_minimum_that_is_no_number_is_refused() {
    for (line, peak) in [
        ("peak = nan", true),
        ("peak = inf", true),
        ("min = nan", false),
    ] {
        let text = format!("[[output]]\nmatch = {{ connector = \"DP-1\" }}\n{line}\n");
        match parse(&text) {
            Err(ProfilesError::Entry {
                index: 0,
                problem: EntryProblem::Peak(value),
            }) if peak => assert!(!value.is_finite(), "{line}"),
            Err(ProfilesError::Entry {
                index: 0,
                problem: EntryProblem::Min(value),
            }) if !peak => assert!(value.is_nan(), "{line}"),
            other => panic!("{line}: {other:?}"),
        }
    }
}

#[test]
fn an_output_without_a_match_is_refused() {
    let refused = parse("[[output]]\nscale = 1.5\n").expect_err("no match");
    assert!(
        matches!(refused, ProfilesError::Syntax(_)) && refused.to_string().contains("match"),
        "{refused}"
    );
}

#[test]
fn malformed_toml_keeps_the_original_parser_error() {
    let text = "[[output]\n";
    let error = parse(text).expect_err("unfinished table");
    assert!(matches!(error, ProfilesError::Syntax(_)));
    let original = toml::from_str::<Document>(text)
        .err()
        .expect("invalid TOML");
    assert_eq!(error.to_string(), format!("outputs.toml: {original}"));
}

#[test]
fn wrong_types_report_all_bad_fields_alongside_the_parser_error() {
    let text = "[[output]]\nmatch = { connector = 'DP-1' }\nenabled = 'yes'\nhdr = 1\n";
    let error = parse(text).expect_err("two type errors").to_string();
    let original = toml::from_str::<Document>(text).err().expect("wrong types");
    let details = error
        .strip_prefix(&format!("outputs.toml: {original}"))
        .expect("original parser error first");
    let paths: Vec<_> = details
        .trim()
        .lines()
        .map(|line| line.split_once(": ").expect("path and explanation").0)
        .collect();
    assert_eq!(paths, ["output[0].enabled", "output[0].hdr"], "{error}");
}

#[test]
fn invalid_values_are_reported_together_across_outputs() {
    let text = r#"
        [[output]]
        match = {}
        position = [1000001, 0]
        transform = "inverted"
        [[output]]
        match = { connector = "DP-2" }
        peak = 1
        min = nan
        vrr_max_fps = 1001
        vrr_headroom_hz = inf
        vrr_flicker = "unknown"
    "#;
    let error = parse(text).expect_err("bad output settings");
    assert!(matches!(error, ProfilesError::Validation(_)));
    let message = error.to_string();
    let lines: Vec<_> = message.lines().collect();
    let problems = [
        (0, EntryProblem::EmptyMatch),
        (0, EntryProblem::Position([1_000_001, 0])),
        (0, EntryProblem::Transform("inverted".into())),
        (1, EntryProblem::Peak(1.0)),
        (1, EntryProblem::Min(f64::NAN)),
        (1, EntryProblem::VrrMaxFps(1001.0)),
        (1, EntryProblem::VrrHeadroom(f64::INFINITY)),
        (1, EntryProblem::VrrFlicker("unknown".into())),
    ];
    assert_eq!(lines.len(), problems.len(), "{message}");
    for (index, problem) in problems {
        let expected = ProfilesError::Entry { index, problem }.to_string();
        assert!(
            lines.contains(&expected.as_str()),
            "{expected} in {message}"
        );
    }
}

#[test]
fn errors_in_separate_outputs_keep_their_file_order() {
    let text = r#"
        [[output]]
        match = { connector = "DP-1" }
        vrr = "no"
        [[output]]
        match = { connector = "DP-2" }
        [[output]]
        match = { connector = "DP-3" }
        sdr_white = nan
    "#;
    let message = parse(text).expect_err("two invalid outputs").to_string();
    assert_eq!(
        message,
        format!(
            "outputs.toml, [[output]] 1: {}\noutputs.toml, [[output]] 3: {}",
            EntryProblem::Vrr("no".into()),
            EntryProblem::SdrWhite(f64::NAN)
        )
    );
}

#[test]
fn invalid_sdr_and_hdr_modes_can_be_told_apart() {
    let text = "[[output]]\nmatch = { connector = 'DP-1' }\nmode = 'big'\nhdr_mode = 'big'\n";
    let message = parse(text).expect_err("two invalid modes").to_string();
    assert!(message.contains("[[output]] 1: mode \"big\""), "{message}");
    assert!(
        message.contains("[[output]] 1: hdr_mode \"big\""),
        "{message}"
    );
}

fn bundled_schema() -> jsonschema::Validator {
    let schema = serde_json::from_str(include_str!(
        "../../../../../../data/schemas/outputs.schema.json"
    ))
    .expect("bundled outputs schema");
    jsonschema::validator_for(&schema).expect("valid schema")
}

fn assert_editor_accepts_generated_file(text: &str) {
    assert!(
        text.starts_with("#:schema ./schemas/outputs.schema.json\n\n# kokeWM's outputs"),
        "{text}"
    );
    let data = toml::from_str::<serde_json::Value>(text).expect("generated TOML");
    bundled_schema()
        .validate(&data)
        .expect("generated file matches bundled schema");
}

#[test]
fn the_editor_checks_mode_syntax_and_the_runtime_checks_numeric_limits() {
    let validator = bundled_schema();
    for mode in ["70000x1080", "1920x1080@0", "1920x1080@1001"] {
        let text = format!("[[output]]\nmatch = {{ connector = 'DP-1' }}\nmode = '{mode}'");
        let data = toml::from_str::<serde_json::Value>(&text).expect("TOML");
        assert!(validator.is_valid(&data), "{mode}");
        assert!(
            matches!(
                parse(&text),
                Err(ProfilesError::Entry {
                    problem: EntryProblem::Mode(_),
                    ..
                })
            ),
            "{mode}"
        );
    }
}

#[test]
fn bundled_schema_checks_profile_names_ranges_and_matching() {
    let validator = bundled_schema();
    for (line, valid) in [
        ("match = {}", false),
        ("match = { serial = '' }", true),
        ("transform = 'flipped-270'", true),
        ("transform = 'mirror'", false),
        ("vrr = 'on-demand'", true),
        ("vrr = 'on'", false),
        ("vrr_flicker = 'hold-fixed'", true),
        ("vrr_flicker = 'always'", false),
        ("mode = '1920x1080@59.94'", true),
        ("hdr_mode = 'bad'", false),
        ("position = [-1000000, 1000000]", true),
        ("position = [0, -1000001]", false),
        ("scale = 16.001", true),
        ("scale = 0", false),
        ("scale = 16.01", false),
        ("sdr_white = 481", false),
        ("peak = 10001", false),
        ("min = -0.01", false),
        ("vrr_headroom_hz = 61", false),
        ("vrr_max_fps = 0", false),
        ("mirror = 'DP-2'", true),
        ("mirror = 'off'", true),
        ("mirror = { make = 'IOC', serial = 'S1' }", true),
        ("mirror = ''", false),
        ("mirror = {}", false),
        ("mirror = { name = 'DP-2' }", false),
        ("mirror = 2", false),
        ("mirror_fallback = 'black'", true),
        ("mirror_fallback = 'off'", false),
    ] {
        let matcher = if line.starts_with("match") {
            ""
        } else {
            "match = { connector = 'DP-1' }"
        };
        let text = format!("[[output]]\n{matcher}\n{line}\n");
        let data = toml::from_str::<serde_json::Value>(&text).expect("TOML");
        assert_eq!(validator.is_valid(&data), valid, "schema: {line}");
        assert_eq!(parse(&text).is_ok(), valid, "runtime: {line}");
    }
}

#[test]
fn values_out_of_their_range_are_refused_with_their_output() {
    let entry = |line: &str| format!("[[output]]\nmatch = {{ connector = \"DP-1\" }}\n{line}\n");
    let cases = [
        (
            "[[output]]\nmatch = {}\n".to_owned(),
            EntryProblem::EmptyMatch,
        ),
        (
            entry("mode = \"1920*1080\""),
            EntryProblem::Mode("1920*1080".into()),
        ),
        (
            entry("mode = \"0x1080@60\""),
            EntryProblem::Mode("0x1080@60".into()),
        ),
        (
            entry("mode = \"1920x1080@0\""),
            EntryProblem::Mode("1920x1080@0".into()),
        ),
        (
            entry("mode = \"1920x1080@fast\""),
            EntryProblem::Mode("1920x1080@fast".into()),
        ),
        (
            entry("hdr_mode = \"1920x1080@fast\""),
            EntryProblem::Mode("1920x1080@fast".into()),
        ),
        (
            entry("scale = 0"),
            EntryProblem::Scale(ScaleError::NotRepresentable { value: 0.0 }),
        ),
        (
            entry("scale = 17.5"),
            EntryProblem::Scale(ScaleError::NotRepresentable { value: 17.5 }),
        ),
        (
            entry("position = [0, 2000000]"),
            EntryProblem::Position([0, 2_000_000]),
        ),
        (
            entry("transform = \"upside-down\""),
            EntryProblem::Transform("upside-down".into()),
        ),
        (entry("sdr_white = 50"), EntryProblem::SdrWhite(50.0)),
        (entry("sdr_white = 1000.5"), EntryProblem::SdrWhite(1000.5)),
        (entry("peak = 50"), EntryProblem::Peak(50.0)),
        (entry("peak = 10000.5"), EntryProblem::Peak(10000.5)),
        (entry("min = -0.01"), EntryProblem::Min(-0.01)),
        (entry("min = 5.5"), EntryProblem::Min(5.5)),
        (entry("vrr = \"on\""), EntryProblem::Vrr("on".into())),
        (entry("vrr_max_fps = 0"), EntryProblem::VrrMaxFps(0.0)),
        (
            entry("vrr_headroom_hz = 61"),
            EntryProblem::VrrHeadroom(61.0),
        ),
        (
            entry("vrr_flicker = \"on\""),
            EntryProblem::VrrFlicker("on".into()),
        ),
    ];
    for (body, problem) in cases {
        let text = format!("[[output]]\nmatch = {{ connector = \"DP-9\" }}\n{body}");
        match parse(&text) {
            Err(ProfilesError::Entry {
                index: 1,
                problem: got,
            }) => {
                assert_eq!(got, problem, "{body}");
            }
            other => panic!("{body}: {other:?}"),
        }
    }
}

#[test]
fn an_error_names_the_output_by_its_place_in_the_file() {
    let refused = parse("[[output]]\nmatch = { connector = \"DP-1\" }\nmode = \"big\"\n")
        .expect_err("a bad mode");
    assert_eq!(
        refused.to_string(),
        "outputs.toml, [[output]] 1: mode \"big\" is not WIDTHxHEIGHT or WIDTHxHEIGHT@HZ"
    );
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("listed")
        .map(|entry| {
            let name = entry.expect("an entry").file_name();
            name.into_string().expect("a UTF-8 name")
        })
        .collect();
    names.sort();
    names
}

/// Whether `path` is a symlink (not followed).
fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// A directory under the workspace's `target/` (never the user's configuration).
fn scratch() -> tempfile::TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-profiles");
    fs::create_dir_all(&base).expect("the scratch base");
    tempfile::Builder::new()
        .prefix("outputs-")
        .tempdir_in(base)
        .expect("a scratch directory")
}

fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
    Mode {
        size: Size::<i32, Framebuffer>::new(w, h).expect("a size"),
        refresh_mhz,
    }
}

fn identity(make: &str, model: &str, serial: &str, connector: &str) -> HeadIdentity {
    HeadIdentity {
        make: make.into(),
        model: model.into(),
        serial: serial.into(),
        connector: connector.into(),
    }
}

/// Heads of every kind of identity: a serial, two panels without one, and no EDID.
fn heads() -> Vec<Head> {
    let head = |id, identity, modes| Head {
        id: HeadId(id),
        identity,
        modes,
    };
    vec![
        head(
            1,
            identity("IOC", "27M2V", "SN \"1\"", "DP-2"),
            vec![mode(3840, 2160, 60_000), mode(3840, 2160, 143_998)],
        ),
        head(
            2,
            identity("ONK", "HTX-22HDX", "", "HDMI-A-1"),
            vec![mode(1920, 1080, 59_940)],
        ),
        head(
            3,
            identity("ONK", "HTX-22HDX", "", "HDMI-A-2"),
            vec![mode(1920, 1080, 60_000)],
        ),
        head(
            4,
            identity("", "", "", "DP-4"),
            vec![mode(1280, 1024, 60_020)],
        ),
    ]
}

/// What the first file records: every field `resolve` can give, so it reads back the same.
fn running() -> DesiredOutputs {
    let output = |mode, x, scale, transform, color, enabled| DesiredOutput {
        enabled,
        mode,
        position: Point::new(x, 0),
        scale,
        transform,
        color,
        power: Power::On,
        shows: Shows::Desktop,
    };
    let mut desired = DesiredOutputs::default();
    desired.set(
        HeadId(1),
        output(
            mode(3840, 2160, 143_998),
            0,
            Scale120::from_wire(160).expect("4/3"),
            Transform::Normal,
            DesiredColor::Hdr(ColorOverrides {
                reference_white: Some(Nits::new(203.0).expect("a luminance")),
                peak: Some(Nits::new(800.0).expect("a luminance")),
                min: None,
            }),
            true,
        ),
    );
    desired.set(
        HeadId(2),
        output(
            mode(1920, 1080, 59_940),
            2880,
            Scale120::ONE,
            Transform::_90,
            DesiredColor::Sdr,
            true,
        ),
    );
    desired.set(
        HeadId(3),
        output(
            mode(1920, 1080, 60_000),
            0,
            Scale120::ONE,
            Transform::Normal,
            DesiredColor::Sdr,
            false,
        ),
    );
    desired.set(
        HeadId(4),
        output(
            mode(1280, 1024, 60_020),
            3960,
            scale(1.25),
            Transform::Flipped180,
            DesiredColor::Hdr(ColorOverrides::default()),
            true,
        ),
    );
    desired
}

#[test]
fn the_first_file_reads_back_as_what_was_running() {
    let dir = scratch();

    assert!(write_first(dir.path(), &heads(), &running()).expect("written"));
    let text = fs::read_to_string(dir.path().join("outputs.toml")).expect("the file");
    assert_editor_accepts_generated_file(&text);

    let profiles = load(dir.path()).expect("reads").expect("a file");
    let desired = resolve(&heads(), &profiles, &Overrides::default());
    let expected = running();
    for id in 1..=4 {
        assert_eq!(
            desired.get(HeadId(id)),
            expected.get(HeadId(id)),
            "head {id}"
        );
    }
}

/// Monitors with a serial are matched by it (whatever connector they move to), panels
/// without one also by their connector, and heads without an EDID by their connector only.
#[test]
fn the_first_file_matches_each_monitor_as_its_identity_allows() {
    let dir = scratch();
    write_first(dir.path(), &heads(), &running()).expect("written");

    let profiles = load(dir.path()).expect("reads").expect("a file");
    let matchers: Vec<&HeadMatch> = profiles.outputs.iter().map(|p| &p.matcher).collect();

    let matcher = |make: Option<&str>,
                   model: Option<&str>,
                   serial: Option<&str>,
                   connector: Option<&str>| HeadMatch {
        make: make.map(Into::into),
        model: model.map(Into::into),
        serial: serial.map(Into::into),
        connector: connector.map(Into::into),
    };
    assert_eq!(
        matchers,
        [
            &matcher(Some("IOC"), Some("27M2V"), Some("SN \"1\""), None),
            &matcher(Some("ONK"), Some("HTX-22HDX"), None, Some("HDMI-A-1")),
            &matcher(Some("ONK"), Some("HTX-22HDX"), None, Some("HDMI-A-2")),
            &matcher(None, None, None, Some("DP-4")),
        ]
    );
}

#[test]
fn the_first_file_is_written_only_where_none_is() {
    let dir = scratch();
    let path = dir.path().join("outputs.toml");
    fs::write(&path, "# mine\n").expect("the user's file");

    assert!(!write_first(dir.path(), &heads(), &running()).expect("nothing to do"));

    assert_eq!(fs::read_to_string(&path).expect("the file"), "# mine\n");
    assert_eq!(
        names(dir.path()),
        ["outputs.toml"],
        "nothing is left beside it"
    );
}

/// ADR-020 decision 8: the first file is written whole beside its place and only then put
/// there, so that a write that fails (a full disk, a power cut) leaves nothing in its place:
/// an empty or partial file there would never be written again.
#[test]
fn the_first_file_appears_only_whole() {
    let dir = scratch();
    let beside = dir.path().join("outputs.toml.kokewm-first");
    fs::create_dir(&beside).expect("a directory in the way");

    let refused = write_first(dir.path(), &heads(), &running()).expect_err("not written");

    assert!(
        matches!(&refused, ProfilesError::Io { path, .. }
            if path.ends_with("outputs.toml.kokewm-first")),
        "{refused}"
    );
    let place = fs::symlink_metadata(dir.path().join("outputs.toml"));
    assert_eq!(
        place.map_err(|e| e.kind()).err(),
        Some(io::ErrorKind::NotFound),
        "nothing in its place"
    );
    fs::remove_dir(&beside).expect("cleared");
    assert!(write_first(dir.path(), &heads(), &running()).expect("written"));
    let profiles = load(dir.path()).expect("reads").expect("a file");
    let desired = resolve(&heads(), &profiles, &Overrides::default());
    for id in 1..=4 {
        assert_eq!(
            desired.get(HeadId(id)),
            running().get(HeadId(id)),
            "head {id}"
        );
    }
    assert_eq!(names(dir.path()), ["outputs.toml"]);
}

/// A symlink in the file's place is something there, even when it names nothing yet: the
/// first file is not written through it.
#[test]
fn the_first_file_is_not_written_over_a_dangling_symlink() {
    let dir = scratch();
    fs::create_dir(dir.path().join("dotfiles")).expect("a directory");
    let config = dir.path().join("kokewm");
    fs::create_dir(&config).expect("a directory");
    symlink(
        "../dotfiles/kokewm-outputs.toml",
        config.join("outputs.toml"),
    )
    .expect("a link");

    assert!(!write_first(&config, &heads(), &running()).expect("nothing to do"));

    assert!(is_link(&config.join("outputs.toml")));
    assert!(names(&dir.path().join("dotfiles")).is_empty());
    assert_eq!(names(&config), ["outputs.toml"]);
}

#[test]
fn the_first_file_makes_its_directory() {
    let dir = scratch();
    let config = dir.path().join("kokewm");

    assert!(write_first(&config, &heads(), &running()).expect("written"));

    assert!(config.join("outputs.toml").is_file());
}

#[test]
fn a_directory_without_the_file_has_no_profiles() {
    let dir = scratch();
    assert!(matches!(load(dir.path()), Ok(None)));
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_naming_it() {
    let dir = scratch();
    fs::create_dir(dir.path().join("outputs.toml")).expect("a directory in its place");

    let refused = load(dir.path()).expect_err("not a file");

    assert!(
        matches!(&refused, ProfilesError::Io { path, .. } if path.ends_with("outputs.toml")),
        "{refused}"
    );
}

/// Profiles of every kind: every field set (a mode without a refresh, the normal transform
/// named), and a profile that sets nothing but its match.
fn every_kind() -> Profiles {
    Profiles {
        outputs: vec![
            Profile {
                matcher: HeadMatch {
                    make: Some("IOC".into()),
                    model: Some("27M2V".into()),
                    serial: Some("SN \"1\"".into()),
                    connector: None,
                },
                settings: OutputSettings {
                    auto_hdr: None,
                    blue_noise: None,
                    tearing: Some(true),
                    enabled: Some(true),
                    mode: Some(ModeSpec {
                        width: 3840,
                        height: 2160,
                        refresh_mhz: Some(143_998),
                    }),
                    hdr_mode: Some(ModeSpec {
                        width: 3840,
                        height: 2160,
                        refresh_mhz: Some(60_000),
                    }),
                    position: Some(Point::new(-1920, 360)),
                    scale: Some(Scale120::from_wire(160).expect("4/3")),
                    transform: Some(Transform::Normal),
                    hdr: Some(false),
                    sdr_10bit: Some(true),
                    sdr_white: Some(Nits::new(250.5).expect("a luminance")),
                    peak: Some(Nits::new(1200.5).expect("a luminance")),
                    min: Some(Nits::new(0.0005).expect("a luminance")),
                    vrr: Some(VrrMode::OnDemand),
                    ..Default::default()
                },
                correction: CorrectionFiles {
                    lut: Some("暖色.cube".into()),
                    icc_profile: Some("profiles/my \"27\" 画面.icc".into()),
                },
                mirror: Mirroring::default(),
            },
            Profile {
                matcher: HeadMatch {
                    connector: Some("HDMI-A-2".into()),
                    ..HeadMatch::default()
                },
                settings: OutputSettings {
                    enabled: Some(false),
                    mode: Some(ModeSpec {
                        width: 1920,
                        height: 1080,
                        refresh_mhz: None,
                    }),
                    transform: Some(Transform::Flipped270),
                    hdr: Some(true),
                    vrr: Some(VrrMode::Off),
                    ..OutputSettings::default()
                },
                correction: CorrectionFiles::default(),
                mirror: Mirroring::default(),
            },
            Profile {
                matcher: HeadMatch {
                    make: Some("BNQ".into()),
                    model: Some("BenQ GW2480".into()),
                    serial: None,
                    connector: Some("DP-4".into()),
                },
                settings: OutputSettings::default(),
                correction: CorrectionFiles::default(),
                mirror: Mirroring {
                    wish: Some(MirrorWish::Of(HeadMatch {
                        make: Some("IOC".into()),
                        serial: Some("SN \"1\"".into()),
                        ..HeadMatch::default()
                    })),
                    fallback: Some(MirrorFallback::Black),
                },
            },
        ],
    }
}

/// m2-plan O2b (`--save`): the saved file holds every profile, in order, with every field
/// each sets and nothing else, and reads back as the same profiles; its directory is made.
#[test]
fn a_saved_file_reads_back_as_its_profiles() {
    let dir = scratch();
    let config = dir.path().join("kokewm");

    save(&config, &every_kind()).expect("saved");

    assert_eq!(load(&config).expect("reads"), Some(every_kind()));
    let text = fs::read_to_string(config.join("outputs.toml")).expect("the file");
    assert_editor_accepts_generated_file(&text);
    save(&config, &Profiles::default()).expect("saved again");
    assert_eq!(load(&config).expect("reads"), Some(Profiles::default()));
}

/// A save replaces the file whole, and through a symlink replaces its target: the link
/// stays, and nothing else is left beside the target.
#[test]
fn a_save_replaces_the_file_through_its_symlink() {
    let dir = scratch();
    let elsewhere = dir.path().join("dotfiles");
    fs::create_dir(&elsewhere).expect("a directory");
    let target = elsewhere.join("kokewm-outputs.toml");
    fs::write(&target, "# old\n").expect("the target");
    let config = dir.path().join("kokewm");
    fs::create_dir(&config).expect("a directory");
    symlink(&target, config.join("outputs.toml")).expect("a link");

    save(&config, &every_kind()).expect("saved");

    let link = fs::symlink_metadata(config.join("outputs.toml")).expect("the link");
    assert!(link.file_type().is_symlink(), "the link stays");
    assert_eq!(load(&config).expect("reads"), Some(every_kind()));
    let names: Vec<_> = fs::read_dir(&elsewhere)
        .expect("listed")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert_eq!(names, ["kokewm-outputs.toml"]);
}

/// ADR-020 decision 8: a save through a symlink whose target is not there yet writes that
/// target (a dotfiles link made before its file): the link stays, and nothing else is left
/// on either side.
#[test]
fn a_save_through_a_dangling_symlink_writes_its_target() {
    let dir = scratch();
    let dotfiles = dir.path().join("dotfiles");
    fs::create_dir(&dotfiles).expect("a directory");
    let config = dir.path().join("kokewm");
    fs::create_dir(&config).expect("a directory");
    symlink(
        "../dotfiles/kokewm-outputs.toml",
        config.join("outputs.toml"),
    )
    .expect("a link");

    save(&config, &every_kind()).expect("saved");

    assert!(is_link(&config.join("outputs.toml")), "the link stays");
    assert!(dotfiles.join("kokewm-outputs.toml").is_file());
    assert_eq!(load(&config).expect("reads"), Some(every_kind()));
    assert_eq!(names(&dotfiles), ["kokewm-outputs.toml"]);
    assert_eq!(names(&config), ["outputs.toml"]);
}

/// A chain of symlinks is followed to its end, each relative target from the directory of
/// the link that names it, also when the last one names nothing yet.
#[test]
fn a_save_through_two_dangling_links_writes_the_last_target() {
    let dir = scratch();
    let dotfiles = dir.path().join("dotfiles");
    let links = dir.path().join("links");
    let config = dir.path().join("kokewm");
    for made in [&dotfiles, &links, &config] {
        fs::create_dir(made).expect("a directory");
    }
    symlink("../links/outputs.toml", config.join("outputs.toml")).expect("a link");
    symlink(
        dotfiles.join("kokewm-outputs.toml"),
        links.join("outputs.toml"),
    )
    .expect("an absolute link");

    save(&config, &every_kind()).expect("saved");

    assert!(is_link(&config.join("outputs.toml")));
    assert!(is_link(&links.join("outputs.toml")));
    assert_eq!(load(&config).expect("reads"), Some(every_kind()));
    assert_eq!(names(&dotfiles), ["kokewm-outputs.toml"]);
}

/// A symlink into a directory that is not there is refused: no directory is made, and the
/// link stays as it is.
#[test]
fn a_save_through_a_link_into_a_missing_directory_is_refused() {
    let dir = scratch();
    let config = dir.path().join("kokewm");
    fs::create_dir(&config).expect("a directory");
    symlink(
        "../missing/kokewm-outputs.toml",
        config.join("outputs.toml"),
    )
    .expect("a link");

    let refused = save(&config, &every_kind()).expect_err("refused");

    assert!(matches!(refused, ProfilesError::Io { .. }), "{refused}");
    assert!(is_link(&config.join("outputs.toml")), "the link stays");
    assert_eq!(names(&config), ["outputs.toml"]);
    assert!(!dir.path().join("missing").exists());
}

/// A loop of symlinks is refused, and left as it is.
#[test]
fn a_save_through_a_symlink_loop_is_refused() {
    let dir = scratch();
    let config = dir.path().join("kokewm");
    fs::create_dir(&config).expect("a directory");
    symlink("other.toml", config.join("outputs.toml")).expect("a link");
    symlink("outputs.toml", config.join("other.toml")).expect("a link back");

    let refused = save(&config, &every_kind()).expect_err("refused");

    assert!(
        matches!(&refused, ProfilesError::Io { path, .. } if path.ends_with("outputs.toml")),
        "{refused}"
    );
    assert!(is_link(&config.join("outputs.toml")));
    assert!(is_link(&config.join("other.toml")));
    assert_eq!(names(&config), ["other.toml", "outputs.toml"]);
}

/// A chain is followed through as many symlinks as the kernel follows (40), and one longer
/// is refused as a loop.
#[test]
fn a_save_follows_a_chain_of_forty_symlinks() {
    let dir = scratch();
    let chain = |config: &Path, links: usize| {
        fs::create_dir(config).expect("a directory");
        for i in 0..links {
            let name = if i == 0 {
                "outputs.toml".to_owned()
            } else {
                format!("link-{i}")
            };
            symlink(format!("link-{}", i + 1), config.join(name)).expect("a link");
        }
    };
    let forty = dir.path().join("forty");
    chain(&forty, 40);
    let forty_one = dir.path().join("forty-one");
    chain(&forty_one, 41);

    save(&forty, &every_kind()).expect("saved");
    let refused = save(&forty_one, &every_kind()).expect_err("a loop");

    assert!(forty.join("link-40").is_file());
    assert_eq!(load(&forty).expect("reads"), Some(every_kind()));
    assert!(matches!(refused, ProfilesError::Io { .. }), "{refused}");
    assert!(!forty_one.join("link-41").exists());
}

/// ADR-041: `mirror` names an output by its connector or as `match` does, and the outputs a
/// file makes mirror themselves or one that mirrors another are refused, each by its place.
#[test]
fn a_mirror_reads_and_a_chain_is_refused() {
    let output = |connector: &str, mirror: &str| {
        format!("[[output]]\nmatch = {{ connector = \"{connector}\" }}\nmirror = {mirror}\n")
    };
    let by_name = parse(&output("DP-4", "\"DP-2\"")).expect("reads");
    assert_eq!(
        by_name.outputs[0].mirror.wish,
        Some(MirrorWish::Of(HeadMatch {
            connector: Some("DP-2".into()),
            ..HeadMatch::default()
        }))
    );
    let off = parse(&output("DP-4", "\"off\"")).expect("reads");
    assert_eq!(off.outputs[0].mirror.wish, Some(MirrorWish::Off));

    let itself = parse(&output("DP-4", "\"DP-4\"")).expect_err("itself");
    assert!(matches!(
        itself,
        ProfilesError::Entry {
            index: 0,
            problem: EntryProblem::Mirror(MirrorProblem::Itself),
        }
    ));
    let chain = [output("DP-4", "\"DP-2\""), output("DP-2", "\"DP-1\"")].concat();
    assert_eq!(
        parse(&chain).expect_err("a chain").to_string(),
        "outputs.toml, [[output]] 1: mirror: [[output]] 2 mirrors another output itself, so it \
         cannot be mirrored"
    );
    let cycle = [output("DP-4", "\"DP-2\""), output("DP-2", "\"DP-4\"")].concat();
    let cycle = parse(&cycle).expect_err("a cycle").to_string();
    assert_eq!(cycle.lines().count(), 2, "{cycle}");
    assert!(cycle.contains("cannot mirror each other"), "{cycle}");
}
