// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use koke_color::Nits;
use koke_geom::{Framebuffer, Point, Scale120, Size};

use super::OutputWishes;
use crate::app::power::PowerAsk;
use crate::app::profiles::file::{ProfilesError, load};
use crate::app::profiles::{ModeSpec, OutputSettings, Overrides, Profiles, Sight};
use crate::output::configure::{
    ColorOverrides, DesiredColor, DesiredOutput, DesiredOutputs, Head, HeadId, HeadIdentity, Mode,
    Power, Shows,
};
use crate::output::vrr::VrrMode;

const DP2: HeadId = HeadId(1);
const DP4: HeadId = HeadId(2);
const DP5: HeadId = HeadId(3);
const EDP1: HeadId = HeadId(4);

/// A directory under the workspace's `target/` (never the user's configuration).
fn scratch() -> tempfile::TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-profiles");
    fs::create_dir_all(&base).expect("the scratch base");
    tempfile::Builder::new()
        .prefix("wishes-")
        .tempdir_in(base)
        .expect("a scratch directory")
}

fn scale(value: f64) -> Scale120 {
    Scale120::from_f64_rounded(value).expect("a scale")
}

fn identity(model: &str, serial: &str, connector: &str) -> HeadIdentity {
    HeadIdentity {
        make: "IOC".into(),
        model: model.into(),
        serial: serial.into(),
        connector: connector.into(),
    }
}

/// The head `id` showing the monitor of `identity` in one mode of `w`×`h` at 60 Hz.
fn head(id: HeadId, identity: HeadIdentity, w: i32, h: i32) -> Head {
    Head {
        id,
        identity,
        modes: vec![Mode {
            size: Size::<i32, Framebuffer>::new(w, h).expect("a size"),
            refresh_mhz: 60_000,
        }],
    }
}

/// Two monitors: DP-2 (4K) and DP-4 (1080p), each with a serial.
fn heads() -> Vec<Head> {
    vec![
        head(DP2, identity("27M2V", "S2", "DP-2"), 3840, 2160),
        head(DP4, identity("GW2480", "S4", "DP-4"), 1920, 1080),
    ]
}

/// DP-2's monitor (the 27M2V) on DP-5.
fn on_dp5() -> Head {
    head(DP5, identity("27M2V", "S2", "DP-5"), 3840, 2160)
}

/// [`heads`] with DP-2's monitor moved to DP-5.
fn moved() -> Vec<Head> {
    vec![on_dp5(), heads()[1].clone()]
}

/// What `wishes` want of the head `id` of `heads`.
fn wanted(wishes: &OutputWishes, heads: &[Head], id: HeadId) -> DesiredOutput {
    *wishes.desired(heads).get(id).expect("the head")
}

fn scaled(value: f64) -> OutputSettings {
    OutputSettings {
        scale: Some(scale(value)),
        ..OutputSettings::default()
    }
}

/// The `outputs.toml` of a test: DP-2 at the origin at 1.5 with an SDR white, and a comment.
const OUTPUTS_TOML: &str = r#"# mine
[[output]]
match = { make = "IOC", model = "27M2V", serial = "S2" }
scale = 1.5
position = [0, 0]
hdr = false
sdr_white = 250

[[output]]
match = { connector = "HDMI-A-2" }
enabled = false
"#;

/// The wishes of a session started on [`OUTPUTS_TOML`] in `dir`, without a command line.
fn started(dir: &Path) -> OutputWishes {
    fs::write(dir.join("outputs.toml"), OUTPUTS_TOML).expect("written");
    let saved = load(dir).expect("readable").expect("a file");
    OutputWishes::new(Some(dir.to_owned()), saved, Overrides::default())
}

fn scale_of(wishes: &OutputWishes, head: HeadId) -> Scale120 {
    wishes.desired(&heads()).get(head).expect("the head").scale
}

/// m2-plan 3.23: a runtime change wins over the command line, which wins over the profile;
/// a change makes new wishes and leaves the old ones as they were.
#[test]
fn a_runtime_change_wins_over_the_command_line_and_the_profiles() {
    let dir = scratch();
    let saved = started(dir.path()).saved;
    let mut session = Overrides::default();
    session.set(heads()[0].identity.clone(), scaled(1.25));
    let wishes = OutputWishes::new(Some(dir.path().to_owned()), saved, session);
    assert_eq!(scale_of(&wishes, DP2), scale(1.25), "the command line");

    let changed = wishes.changed(&heads()[0].identity, scaled(2.0));

    assert_eq!(scale_of(&changed, DP2), scale(2.0), "the runtime change");
    assert_eq!(scale_of(&wishes, DP2), scale(1.25), "the old wishes stay");
    let dp4 = changed.desired(&heads());
    let dp4 = dp4.get(DP4).expect("DP-4");
    assert_eq!(
        dp4.position,
        Point::new(1920, 0),
        "DP-4 packs right of DP-2 at 2.0"
    );
}

/// m2-plan 3.23 and O2b: a reload takes what `outputs.toml` asks now, but a runtime change
/// still wins over it; without the file the wishes stay, and a file that cannot be read is
/// an error.
#[test]
fn a_reload_takes_the_files_profiles_and_keeps_the_runtime_changes() {
    let dir = scratch();
    let wishes = started(dir.path()).changed(&heads()[0].identity, scaled(2.0));
    fs::write(
        dir.path().join("outputs.toml"),
        "[[output]]\nmatch = { connector = \"DP-2\" }\nscale = 1.0\n\n\
         [[output]]\nmatch = { connector = \"DP-4\" }\nscale = 1.25\n",
    )
    .expect("edited");

    let reloaded = wishes
        .reloaded()
        .expect("readable")
        .expect("the file is there");

    assert_eq!(scale_of(&reloaded, DP2), scale(2.0), "the runtime change");
    assert_eq!(scale_of(&reloaded, DP4), scale(1.25), "the file's");

    fs::remove_file(dir.path().join("outputs.toml")).expect("removed");
    assert!(matches!(wishes.reloaded(), Ok(None)), "no file: no reload");
    fs::write(dir.path().join("outputs.toml"), "[[output]]\nmatch = {}\n").expect("written");
    assert!(matches!(
        wishes.reloaded(),
        Err(ProfilesError::Entry { .. })
    ));
    let without = OutputWishes::new(None, Profiles::default(), Overrides::default());
    assert!(matches!(without.reloaded(), Ok(None)), "no directory");
}

/// m2-plan O2b (`--save`): a save writes the monitor's runtime changes into its profile of
/// the file as it is now (its other fields, the SDR white of a monitor in SDR included, and
/// the other profiles kept), or a new profile for a monitor without one; the command line is
/// not written, and what is wanted does not change.
#[test]
fn a_save_writes_the_monitors_runtime_changes_into_the_file() {
    let dir = scratch();
    let [dp2, dp4] = [heads()[0].identity.clone(), heads()[1].identity.clone()];
    let mut session = Overrides::default();
    session.set(
        dp2.clone(),
        OutputSettings {
            transform: Some(koke_geom::Transform::_90),
            ..OutputSettings::default()
        },
    );
    let started = started(dir.path());
    let wishes = OutputWishes::new(Some(dir.path().to_owned()), started.saved.clone(), session)
        .changed(
            &dp2,
            OutputSettings {
                hdr: Some(true),
                ..OutputSettings::default()
            },
        )
        .changed(&dp2, scaled(1.75))
        .changed(
            &dp2,
            OutputSettings {
                hdr: Some(false),
                ..OutputSettings::default()
            },
        )
        .changed(&dp4, scaled(1.25));
    let desired = wishes.desired(&heads());

    wishes.save(&dp2, &heads()).expect("saved");
    wishes.save(&dp4, &heads()).expect("saved");

    let written = load(dir.path()).expect("readable").expect("a file");
    assert_eq!(written.outputs.len(), 3, "{written:?}");
    let dp2_profile = &written.outputs[0].settings;
    assert_eq!(dp2_profile.scale, Some(scale(1.75)));
    assert_eq!(dp2_profile.hdr, Some(false));
    assert_eq!(
        dp2_profile.sdr_white,
        Some(Nits::new(250.0).expect("a luminance"))
    );
    assert_eq!(dp2_profile.position, Some(Point::new(0, 0)), "kept");
    assert_eq!(
        dp2_profile.transform, None,
        "the command line is not written"
    );
    assert_eq!(written.outputs[1].settings.enabled, Some(false), "kept");
    assert_eq!(
        written.outputs[2].settings,
        scaled(1.25),
        "DP-4's new profile"
    );
    assert_eq!(wishes.desired(&heads()), desired, "nothing else changes");
    let reloaded = wishes.reloaded().expect("readable").expect("a file");
    assert_eq!(reloaded.desired(&heads()), desired);
}

/// A save merges into the file as it is now: a profile added since the start is kept.
#[test]
fn a_save_keeps_what_was_added_to_the_file_since() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let wishes = started(dir.path()).changed(&dp2, scaled(2.0));
    let path = dir.path().join("outputs.toml");
    let mut text = fs::read_to_string(&path).expect("the file");
    text.push_str("\n[[output]]\nmatch = { connector = \"DP-4\" }\nscale = 1.25\n");
    fs::write(&path, text).expect("edited");

    wishes.save(&dp2, &heads()).expect("saved");

    let written = load(dir.path()).expect("readable").expect("a file");
    assert_eq!(written.outputs.len(), 3, "{written:?}");
    assert_eq!(written.outputs[0].settings.scale, Some(scale(2.0)));
    assert_eq!(written.outputs[2].settings, scaled(1.25));
}

/// A save refuses without a configuration directory, and leaves a file it cannot read as
/// it is.
#[test]
fn a_save_needs_a_directory_and_a_file_it_can_read() {
    let dp2 = heads()[0].identity.clone();
    let without = OutputWishes::new(None, Profiles::default(), Overrides::default())
        .changed(&dp2, scaled(2.0));
    assert!(matches!(
        without.save(&dp2, &heads()),
        Err(ProfilesError::NoDirectory)
    ));

    let dir = scratch();
    let wishes = started(dir.path()).changed(&dp2, scaled(2.0));
    let path = dir.path().join("outputs.toml");
    fs::write(&path, "[[output]]\nmatch = {}\n").expect("broken");

    assert!(matches!(
        wishes.save(&dp2, &heads()),
        Err(ProfilesError::Entry { .. })
    ));
    assert_eq!(
        fs::read_to_string(&path).expect("the file"),
        "[[output]]\nmatch = {}\n"
    );
}

/// The session's own change of a monitor (the start drives HDR above the rules' refresh in
/// SDR) stays under the runtime changes.
#[test]
fn a_session_change_stays_under_the_runtime_changes() {
    let dp2 = heads()[0].identity.clone();
    let mut wishes = OutputWishes::new(None, Profiles::default(), Overrides::default()).changed(
        &dp2,
        OutputSettings {
            hdr: Some(true),
            ..OutputSettings::default()
        },
    );
    wishes.change_session(
        &dp2,
        OutputSettings {
            hdr: Some(false),
            ..OutputSettings::default()
        },
    );
    let color = |wishes: &OutputWishes| wishes.desired(&heads()).get(DP2).expect("DP-2").color;
    assert_eq!(color(&wishes), DesiredColor::Hdr(ColorOverrides::default()));

    let mut session_only = OutputWishes::new(None, Profiles::default(), Overrides::default());
    session_only.change_session(
        &dp2,
        OutputSettings {
            hdr: Some(false),
            ..OutputSettings::default()
        },
    );
    assert_eq!(color(&session_only), DesiredColor::Sdr);
}

fn power_of(wishes: &OutputWishes, head: HeadId) -> Power {
    wishes.desired(&heads()).get(head).expect("the head").power
}

/// m2-plan 3.26 and O3: a monitor powered off is wanted off, with the rest of what is
/// wanted of it, until it is powered on again; the other monitors stay on, and the old
/// wishes stay as they were.
#[test]
fn a_monitor_powered_off_is_wanted_off_until_powered_on() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let wishes = started(dir.path());

    let off = wishes.powered(&dp2, PowerAsk::ExternalOff);

    assert_eq!(power_of(&off, DP2), Power::Off);
    assert_eq!(power_of(&off, DP4), Power::On, "the other monitor");
    assert_eq!(power_of(&wishes, DP2), Power::On, "the old wishes stay");
    let mut lit = off.desired(&heads());
    let mut dp2_off = *lit.get(DP2).expect("DP-2");
    dp2_off.power = Power::On;
    lit.set(DP2, dp2_off);
    assert_eq!(lit, wishes.desired(&heads()), "only the power changes");

    let on = off.powered(&dp2, PowerAsk::ExplicitOn);
    assert_eq!(on.desired(&heads()), wishes.desired(&heads()));
}

/// The power outlives the other changes and a reload, and is never saved.
#[test]
fn the_power_is_kept_by_changes_and_reloads_and_never_saved() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let off = started(dir.path()).powered(&dp2, PowerAsk::ExternalOff);

    let changed = off.changed(&dp2, scaled(2.0));
    assert_eq!(power_of(&changed, DP2), Power::Off);
    assert_eq!(scale_of(&changed, DP2), scale(2.0));
    let reloaded = changed.reloaded().expect("readable").expect("a file");
    assert_eq!(power_of(&reloaded, DP2), Power::Off);

    changed.save(&dp2, &heads()).expect("saved");
    let written = fs::read_to_string(dir.path().join("outputs.toml")).expect("the file");
    assert!(!written.contains("power"), "{written}");
    let saved = load(dir.path()).expect("readable").expect("a file");
    let restarted = OutputWishes::new(Some(dir.path().to_owned()), saved, Overrides::default());
    assert_eq!(power_of(&restarted, DP2), Power::On);
    assert_eq!(scale_of(&restarted, DP2), scale(2.0));
}

fn hdr(on: bool) -> OutputSettings {
    OutputSettings {
        hdr: Some(on),
        ..OutputSettings::default()
    }
}

fn color_of(wishes: &OutputWishes, head: HeadId) -> DesiredColor {
    wishes.desired(&heads()).get(head).expect("the head").color
}

/// m2-plan O8: the color a monitor keeps because the backend could not change it (KMS
/// refused HDR, or a switch to it rolled back) is wanted for the rest of the session, over
/// its profile and over the runtime change that asked for the other color, and survives a
/// reload; a save writes the monitor's other runtime changes but neither color; asking for
/// a color again wins over it.
#[test]
fn a_kept_color_is_wanted_until_asked_again_and_never_saved() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    fs::write(
        dir.path().join("outputs.toml"),
        "[[output]]\nmatch = { connector = \"DP-2\" }\nscale = 1.5\n",
    )
    .expect("written");
    let saved = load(dir.path()).expect("readable").expect("a file");
    let asked = OutputWishes::new(Some(dir.path().to_owned()), saved, Overrides::default())
        .changed(&dp2, hdr(true))
        .changed(&dp2, scaled(2.0));
    let hdr10 = DesiredColor::Hdr(ColorOverrides::default());
    assert_eq!(color_of(&asked, DP2), hdr10);

    let kept = asked.kept_color(&dp2, DesiredColor::Sdr);

    assert_eq!(color_of(&kept, DP2), DesiredColor::Sdr);
    assert_eq!(color_of(&asked, DP2), hdr10, "the old wishes stay");
    assert_eq!(scale_of(&kept, DP2), scale(2.0), "the other changes stay");
    let reloaded = kept.reloaded().expect("readable").expect("a file");
    assert_eq!(color_of(&reloaded, DP2), DesiredColor::Sdr, "over a reload");
    kept.save(&dp2, &heads()).expect("saved");
    let written = load(dir.path()).expect("readable").expect("a file");
    assert_eq!(written.outputs[0].settings.scale, Some(scale(2.0)));
    assert_eq!(written.outputs[0].settings.hdr, None, "no color is written");
    assert_eq!(
        color_of(&kept.changed(&dp2, hdr(true)), DP2),
        hdr10,
        "asked again"
    );

    let mut profiles = Profiles::default();
    profiles.merge(&dp2, hdr(true), &heads());
    let from_the_file = OutputWishes::new(None, profiles, Overrides::default());
    assert_eq!(color_of(&from_the_file, DP2), hdr10);
    assert_eq!(
        color_of(&from_the_file.kept_color(&dp2, DesiredColor::Sdr), DP2),
        DesiredColor::Sdr,
        "over the profile"
    );
}

/// m2-plan 3.23 (a monitor is told apart by its serial) and ADR-019 decision 4: a monitor
/// with a serial moved to another connector while kokeWM runs keeps its runtime changes and
/// its power there once its old head went (the hotplug follows it), and a save writes the
/// changes into its profile; moved back, it keeps them again.
#[test]
fn a_monitor_moved_to_another_connector_keeps_its_runtime_changes_and_power() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let wishes = started(dir.path())
        .changed(&dp2, scaled(2.0))
        .powered(&dp2, PowerAsk::ExternalOff);
    let moved = moved();
    assert_eq!(
        wanted(&wishes, &moved, DP5).scale,
        scale(1.5),
        "known by its connector until followed"
    );

    let followed = wishes.followed(&moved);

    let there = wanted(&followed, &moved, DP5);
    assert_eq!(there.scale, scale(2.0), "the runtime change");
    assert_eq!(there.power, Power::Off, "the power");
    assert_eq!(scale_of(&wishes, DP2), scale(2.0), "the old wishes stay");
    followed.save(&on_dp5().identity, &moved).expect("saved");
    let saved = load(dir.path()).expect("readable").expect("a file");
    let restarted = OutputWishes::new(Some(dir.path().to_owned()), saved, Overrides::default());
    assert_eq!(wanted(&restarted, &moved, DP5).scale, scale(2.0), "saved");

    let back = followed.followed(&heads());
    assert_eq!(scale_of(&back, DP2), scale(2.0), "back on DP-2");
    assert_eq!(power_of(&back, DP2), Power::Off);
}

/// The heads that come settle before those that go (2.5 s and 5 s), and a head powered off
/// holds its disconnect: while the monitor's old head is still connected, two heads show
/// it, and nothing is followed; once the old one went, the new one is.
#[test]
fn a_monitor_is_followed_only_once_its_old_connector_went() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let both = vec![heads()[0].clone(), on_dp5()];
    let wishes = started(dir.path())
        .changed(&dp2, scaled(2.0))
        .powered(&dp2, PowerAsk::ExternalOff);

    let held = wishes.followed(&both);

    assert_eq!(wanted(&held, &both, DP5).scale, scale(1.5));
    assert_eq!(wanted(&held, &both, DP5).power, Power::On);
    let went = [on_dp5()];
    let followed = held.followed(&went);
    assert_eq!(wanted(&followed, &went, DP5).scale, scale(2.0));
    assert_eq!(wanted(&followed, &went, DP5).power, Power::Off);
}

/// Two monitors with one make, model and serial are told apart by their connectors: what
/// was asked of one is not given to the other.
#[test]
fn twins_with_one_serial_keep_their_changes_apart() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let twins = vec![heads()[0].clone(), on_dp5()];

    let wishes = started(dir.path())
        .changed(&dp2, scaled(2.0))
        .powered(&dp2, PowerAsk::ExternalOff)
        .followed(&twins);

    assert_eq!(wanted(&wishes, &twins, DP2).scale, scale(2.0));
    assert_eq!(wanted(&wishes, &twins, DP2).power, Power::Off);
    assert_eq!(
        wanted(&wishes, &twins, DP5).scale,
        scale(1.5),
        "the profile"
    );
    assert_eq!(wanted(&wishes, &twins, DP5).power, Power::On);
}

/// A monitor moved while another took its old connector: its changes go with it, and the
/// other monitor gets none of them.
#[test]
fn a_monitor_is_followed_when_another_took_its_old_connector() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let swapped = vec![
        on_dp5(),
        head(DP2, identity("GW2480", "S4", "DP-2"), 1920, 1080),
    ];

    let wishes = started(dir.path())
        .changed(&dp2, scaled(2.0))
        .powered(&dp2, PowerAsk::ExternalOff)
        .followed(&swapped);

    assert_eq!(wanted(&wishes, &swapped, DP5).scale, scale(2.0));
    assert_eq!(wanted(&wishes, &swapped, DP5).power, Power::Off);
    assert_eq!(wanted(&wishes, &swapped, DP2).scale, Scale120::ONE);
    assert_eq!(wanted(&wishes, &swapped, DP2).power, Power::On);
}

/// What is tied to a connector stays with it: a monitor without a serial is known by its
/// connector, and so are the session's changes (the command line's `--connector`, a color
/// KMS could not change there).
#[test]
fn a_monitor_without_a_serial_and_the_sessions_changes_stay_with_their_connector() {
    let plain = identity("27M2V", "", "DP-2");
    let moved_plain = vec![head(DP5, identity("27M2V", "", "DP-5"), 3840, 2160)];
    let wishes = OutputWishes::new(None, Profiles::default(), Overrides::default())
        .changed(&plain, scaled(2.0))
        .powered(&plain, PowerAsk::ExternalOff)
        .followed(&moved_plain);
    assert_eq!(wanted(&wishes, &moved_plain, DP5).scale, Scale120::ONE);
    assert_eq!(wanted(&wishes, &moved_plain, DP5).power, Power::On);

    let dp2 = heads()[0].identity.clone();
    let mut session = Overrides::default();
    session.set(dp2.clone(), scaled(1.25));
    let wishes = OutputWishes::new(None, Profiles::default(), session)
        .kept_color(&dp2, DesiredColor::Hdr(ColorOverrides::default()))
        .followed(&moved());
    assert_eq!(wanted(&wishes, &moved(), DP5).scale, Scale120::ONE);
    assert_eq!(wanted(&wishes, &moved(), DP5).color, DesiredColor::Sdr);
}

fn vrr(mode: VrrMode) -> OutputSettings {
    OutputSettings {
        vrr: Some(mode),
        ..OutputSettings::default()
    }
}

/// m5a-tables 4.1 (J-1339): a monitor's VRR mode is its profile's, under the session's and
/// the runtime changes (kokectl's `output NAME vrr`), on demand where none sets it; it
/// follows the monitor, asks nothing of the heads' configuration, and a save writes it.
#[test]
fn the_vrr_mode_is_the_profiles_under_the_changes_and_on_demand_by_default() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let dp4 = heads()[1].identity.clone();
    fs::write(
        dir.path().join("outputs.toml"),
        format!("{OUTPUTS_TOML}\n[[output]]\nmatch = {{ connector = \"DP-4\" }}\nvrr = \"off\"\n"),
    )
    .expect("written");
    let saved = load(dir.path()).expect("readable").expect("a file");
    let wishes = OutputWishes::new(Some(dir.path().to_owned()), saved, Overrides::default());
    assert_eq!(wishes.vrr_mode(&dp2), VrrMode::OnDemand, "the default");
    assert_eq!(wishes.vrr_mode(&dp4), VrrMode::Off, "the profile's");

    let changed = wishes.changed(&dp2, vrr(VrrMode::Always));
    assert_eq!(
        changed.vrr_mode(&dp2),
        VrrMode::Always,
        "the runtime change"
    );
    assert_eq!(
        changed.desired(&heads()),
        wishes.desired(&heads()),
        "nothing of the configuration"
    );
    let changed = changed.changed(&dp2, scaled(2.0));
    assert_eq!(
        changed.vrr_mode(&dp2),
        VrrMode::Always,
        "kept by another change"
    );

    let mut session = Overrides::default();
    session.set(dp4.clone(), vrr(VrrMode::Always));
    let saved = load(dir.path()).expect("readable").expect("a file");
    let wishes = OutputWishes::new(Some(dir.path().to_owned()), saved, session);
    assert_eq!(wishes.vrr_mode(&dp4), VrrMode::Always, "the session's");
    assert_eq!(
        wishes.changed(&dp4, vrr(VrrMode::OnDemand)).vrr_mode(&dp4),
        VrrMode::OnDemand
    );

    let moved_dp2 = &moved()[0].identity;
    let followed = changed.followed(&moved());
    assert_eq!(followed.vrr_mode(moved_dp2), VrrMode::Always, "on DP-5");

    changed.save(&dp2, &heads()).expect("saved");
    let text = fs::read_to_string(dir.path().join("outputs.toml")).expect("the file");
    assert!(text.contains("vrr = \"always\""), "{text}");
}

/// m6-plan W6 (3.18, 4.13): one candidate over several heads is each change in turn, a later
/// change of a monitor over an earlier one field by field; the wishes it was made from stay
/// as they were, so a candidate that is not taken changes nothing.
#[test]
fn a_change_of_several_heads_is_each_change_in_turn() {
    let dir = scratch();
    let [dp2, dp4] = [heads()[0].identity.clone(), heads()[1].identity.clone()];
    let wishes = started(dir.path());
    let changes = [
        (dp2.clone(), scaled(2.0)),
        (dp4.clone(), scaled(1.25)),
        (dp2.clone(), hdr(true)),
    ];

    let candidate = wishes.changed_many(&changes);

    let in_turn = changes
        .iter()
        .fold(wishes.clone(), |w, (monitor, settings)| {
            w.changed(monitor, *settings)
        });
    assert_eq!(candidate.desired(&heads()), in_turn.desired(&heads()));
    assert_eq!(scale_of(&candidate, DP2), scale(2.0), "kept by the color");
    assert!(matches!(color_of(&candidate, DP2), DesiredColor::Hdr(_)));
    assert_eq!(scale_of(&candidate, DP4), scale(1.25));
    assert_eq!(scale_of(&wishes, DP2), scale(1.5), "the old wishes stay");
    assert_eq!(scale_of(&wishes, DP4), Scale120::ONE);
    assert_eq!(
        wishes.changed_many(&[]).desired(&heads()),
        wishes.desired(&heads()),
        "no change"
    );
}

/// m2-plan 3.23 for a change of several heads: what runs wins over `outputs.toml`, which
/// wins over the automatic (the preferred mode, scale 1, packed to the right); a reload
/// takes the file's new profiles under it.
#[test]
fn a_change_of_several_heads_wins_over_the_file_which_wins_over_the_automatic() {
    let dir = scratch();
    let [dp2, dp4] = [heads()[0].identity.clone(), heads()[1].identity.clone()];
    let wishes = started(dir.path());
    let automatic = wanted(&wishes, &heads(), DP4);
    assert_eq!(automatic.scale, Scale120::ONE, "no profile: automatic");
    assert_eq!(
        automatic.position,
        Point::new(2560, 0),
        "right of DP-2 at 1.5"
    );

    let candidate = wishes.changed_many(&[(dp4.clone(), scaled(1.25))]);
    assert_eq!(scale_of(&candidate, DP2), scale(1.5), "the file's");
    assert_eq!(scale_of(&candidate, DP4), scale(1.25), "what runs");
    let candidate = candidate.changed_many(&[(dp2.clone(), scaled(2.0))]);
    assert_eq!(scale_of(&candidate, DP2), scale(2.0), "over the file");
    assert_eq!(
        wanted(&candidate, &heads(), DP4).position,
        Point::new(1920, 0)
    );

    fs::write(
        dir.path().join("outputs.toml"),
        "[[output]]\nmatch = { connector = \"DP-2\" }\nscale = 1.0\n\n\
         [[output]]\nmatch = { connector = \"DP-4\" }\nscale = 1.0\ntransform = \"90\"\n",
    )
    .expect("edited");
    let reloaded = candidate
        .reloaded()
        .expect("readable")
        .expect("the file is there");
    assert_eq!(scale_of(&reloaded, DP2), scale(2.0), "what runs, still");
    let dp4_wanted = wanted(&reloaded, &heads(), DP4);
    assert_eq!(dp4_wanted.scale, scale(1.25), "what runs, still");
    assert_eq!(
        dp4_wanted.transform,
        koke_geom::Transform::_90,
        "the file's, under it"
    );
}

/// m6-plan W6: after a hotplug the changes of several heads apply again as the heads come
/// back (`followed`): a monitor unplugged and plugged again gets them on its connector, and
/// a monitor that moved to another connector takes them, and its power, along.
#[test]
fn a_change_of_several_heads_applies_again_after_a_hotplug() {
    let dir = scratch();
    let [dp2, dp4] = [heads()[0].identity.clone(), heads()[1].identity.clone()];
    let wishes = started(dir.path())
        .changed_many(&[(dp2.clone(), scaled(2.0)), (dp4.clone(), scaled(1.25))])
        .powered(&dp2, PowerAsk::ExternalOff);

    let only_dp2 = [heads()[0].clone()];
    let unplugged = wishes.followed(&only_dp2);
    assert!(unplugged.desired(&only_dp2).get(DP4).is_none());
    let plugged = unplugged.followed(&heads());
    assert_eq!(scale_of(&plugged, DP4), scale(1.25), "back on DP-4");
    assert_eq!(power_of(&plugged, DP2), Power::Off);

    let moved = moved();
    let followed = plugged.followed(&moved);
    let there = wanted(&followed, &moved, DP5);
    assert_eq!(there.scale, scale(2.0), "DP-2's monitor on DP-5");
    assert_eq!(there.power, Power::Off, "held off from outside");
    let woken = followed.powered(&moved[0].identity, PowerAsk::Wake);
    assert_eq!(
        wanted(&woken, &moved, DP5).power,
        Power::Off,
        "the reason went along: the input does not wake it"
    );
    assert_eq!(wanted(&followed, &moved, DP4).scale, scale(1.25));
}

/// m6-plan W6 (3.18): a change of several heads and the power are never saved: the file is
/// left as it was, and a save of a monitor writes its runtime changes but no power.
#[test]
fn a_change_of_several_heads_and_the_power_are_never_saved() {
    let dir = scratch();
    let [dp2, dp4] = [heads()[0].identity.clone(), heads()[1].identity.clone()];
    let path = dir.path().join("outputs.toml");
    let wishes = started(dir.path());
    let before = fs::read(&path).expect("the file");

    let candidate = wishes
        .changed_many(&[(dp2.clone(), scaled(2.0)), (dp4.clone(), scaled(1.25))])
        .powered(&dp2, PowerAsk::ExternalOff)
        .powered(&dp4, PowerAsk::IdleOff);
    let _ = candidate.followed(&moved());
    let _ = candidate.reloaded().expect("readable");

    assert_eq!(fs::read(&path).expect("the file"), before, "untouched");
    candidate.save(&dp2, &heads()).expect("saved");
    let written = fs::read_to_string(&path).expect("the file");
    assert!(!written.contains("power"), "{written}");
    let saved = load(dir.path()).expect("readable").expect("a file");
    let restarted = OutputWishes::new(Some(dir.path().to_owned()), saved, Overrides::default());
    assert_eq!(scale_of(&restarted, DP2), scale(2.0), "the asked save");
    assert_eq!(power_of(&restarted, DP2), Power::On);
    assert_eq!(scale_of(&restarted, DP4), Scale120::ONE, "not saved");
}

/// m6-plan 12.10 (a), ADR-030 decision 24: the wishes keep each monitor's reasons to be
/// off. The input's wake lets on what the timeout put off but not what was asked off from
/// outside; the explicit on lets that on, but not what the sleep holds, which logind's wake
/// lets on; the other monitors and the rest of what is wanted stay.
#[test]
fn the_wishes_keep_why_each_monitor_is_off() {
    let dir = scratch();
    let [dp2, dp4] = [heads()[0].identity.clone(), heads()[1].identity.clone()];
    let wishes = started(dir.path());

    let off = wishes
        .powered(&dp2, PowerAsk::ExternalOff)
        .powered(&dp4, PowerAsk::IdleOff);
    let woken = off
        .powered(&dp2, PowerAsk::Wake)
        .powered(&dp4, PowerAsk::Wake);
    assert_eq!(power_of(&woken, DP2), Power::Off, "asked off from outside");
    assert_eq!(power_of(&woken, DP4), Power::On, "put off by the timeout");
    assert_eq!(power_of(&off, DP4), Power::Off, "the old wishes stay");

    let on = woken.powered(&dp2, PowerAsk::ExplicitOn);
    assert_eq!(on.desired(&heads()), wishes.desired(&heads()), "as before");

    let asleep = wishes
        .powered(&dp2, PowerAsk::SleepOff)
        .powered(&dp2, PowerAsk::ExplicitOn);
    assert_eq!(power_of(&asleep, DP2), Power::Off, "the sleep holds it");
    assert_eq!(
        asleep.powered(&dp2, PowerAsk::Resume).desired(&heads()),
        wishes.desired(&heads())
    );
}

/// The power the backend refused is no longer wanted (`unwish_refused`, `unwish_power_off`):
/// a monitor whose off was refused is wanted on with no reason left, one whose on was
/// refused stays wanted off, held as if asked off from outside (the input does not ask for
/// it again; the explicit on does), and one already held keeps its reasons.
#[test]
fn a_refused_power_keeps_what_the_head_shows() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let wishes = started(dir.path());

    let refused_off = wishes
        .powered(&dp2, PowerAsk::IdleOff)
        .powered(&dp2, PowerAsk::ExternalOff)
        .kept_power(&dp2, Power::On, None);
    assert_eq!(refused_off.desired(&heads()), wishes.desired(&heads()));

    let refused_on = wishes.kept_power(&dp2, Power::Off, None);
    assert_eq!(power_of(&refused_on, DP2), Power::Off);
    assert_eq!(
        power_of(&refused_on.powered(&dp2, PowerAsk::Wake), DP2),
        Power::Off
    );
    assert_eq!(
        power_of(&refused_on.powered(&dp2, PowerAsk::ExplicitOn), DP2),
        Power::On
    );

    let idle = wishes
        .powered(&dp2, PowerAsk::IdleOff)
        .kept_power(&dp2, Power::Off, None);
    assert_eq!(
        power_of(&idle.powered(&dp2, PowerAsk::Wake), DP2),
        Power::On,
        "its reason kept"
    );
}

/// CP-M6-3 G1-1 (J-4017 (a)): the input's wake has taken the timeout's reason away when the
/// backend refuses its on; the monitor is held off for the idleness again (the reasons before
/// the wake), so that the next input asks it again, not as if asked off from outside. An
/// explicit on refused is held as the outside's (J-3613 (a)).
#[test]
fn a_refused_wake_is_the_timeouts_again() {
    let dir = scratch();
    let dp2 = heads()[0].identity.clone();
    let idle = started(dir.path()).powered(&dp2, PowerAsk::IdleOff);

    let woken = idle.powered(&dp2, PowerAsk::Wake);
    let refused = woken.kept_power(&dp2, Power::Off, Some((PowerAsk::Wake, &idle)));
    assert_eq!(power_of(&refused, DP2), Power::Off);
    assert_eq!(
        power_of(&refused.powered(&dp2, PowerAsk::Wake), DP2),
        Power::On,
        "the next input asks it again"
    );

    let explicit = idle.powered(&dp2, PowerAsk::ExplicitOn);
    let refused = explicit.kept_power(&dp2, Power::Off, Some((PowerAsk::ExplicitOn, &idle)));
    assert_eq!(
        power_of(&refused.powered(&dp2, PowerAsk::Wake), DP2),
        Power::Off,
        "only the explicit on asks it again"
    );
    assert_eq!(
        power_of(&refused.powered(&dp2, PowerAsk::ExplicitOn), DP2),
        Power::On
    );
}

#[test]
fn auto_hdr_is_transient_per_monitor_and_yields_to_manual_requests() {
    let dir = scratch();
    let mut heads = heads();
    let mode = Mode {
        refresh_mhz: 120_000,
        ..heads[0].modes[0]
    };
    heads[0].modes.insert(0, mode);
    let id = &heads[0].identity;
    let wishes = started(dir.path());
    assert!(!wishes.allows_auto_hdr(id));
    fs::write(
        dir.path().join("outputs.toml"),
        OUTPUTS_TOML.replace(
            "hdr = false",
            "hdr = false\nauto_hdr = true\nhdr_mode = \"3840x2160@60\"",
        ),
    )
    .unwrap();
    let wishes = wishes.reloaded().unwrap().unwrap();
    assert!(wishes.allows_auto_hdr(id));
    assert!(!wishes.allows_auto_hdr(&heads[1].identity));
    assert!(!wishes.changed(id, hdr(false)).allows_auto_hdr(id));
    let active = wishes.request_auto_hdr(id);
    assert!(active.owns_hdr(id));
    let DesiredColor::Hdr(overrides) = wanted(&active, &heads, DP2).color else {
        panic!("automatic HDR was asked");
    };
    assert_eq!(wanted(&active, &heads, DP2).mode.refresh_mhz, 60_000);
    assert_eq!(wanted(&active, &heads, DP4).color, DesiredColor::Sdr);
    let exiting = active.restore_sdr(id, overrides);
    assert_eq!(wanted(&exiting, &heads, DP2).mode, mode);
    for on in [true, false] {
        let manual = active.changed(id, hdr(on));
        assert!(!manual.owns_hdr(id));
        assert!(!manual.allows_auto_hdr(id));
        assert_eq!(
            matches!(wanted(&manual, &heads, DP2).color, DesiredColor::Hdr(_)),
            on
        );
    }
    assert!(!active.kept_color(id, DesiredColor::Sdr).owns_hdr(id));
    assert_eq!(exiting.restoring_from(id), Some(overrides));
    let rolled_back = exiting.kept_color(id, DesiredColor::Hdr(ColorOverrides::default()));
    assert!(rolled_back.owns_hdr(id));
    assert_eq!(
        wanted(&rolled_back, &heads, DP2),
        wanted(&active, &heads, DP2)
    );
    assert_eq!(exiting.changed(id, hdr(true)).restoring_from(id), None);
    assert_eq!(
        exiting.kept_color(id, DesiredColor::Sdr).restoring_from(id),
        None
    );
    assert!(!active.followed(&heads[1..]).owns_hdr(id));
    active.save(id, &heads).unwrap();
    let saved = load(dir.path()).unwrap().unwrap().for_head(id).unwrap();
    assert_eq!(saved.hdr, Some(false));
    assert_eq!(saved.auto_hdr, Some(true));
}

#[test]
fn blue_noise_only_applies_to_opted_in_outputs() {
    let dir = scratch();
    let heads = heads();
    let id = &heads[0].identity;
    let wishes = started(dir.path());
    assert!(!wishes.blue_noise(id));
    fs::write(
        dir.path().join("outputs.toml"),
        OUTPUTS_TOML.replace("hdr = false", "hdr = false\nblue_noise = true"),
    )
    .unwrap();
    let wishes = wishes.reloaded().unwrap().unwrap();
    assert!(wishes.blue_noise(id));
    assert!(!wishes.blue_noise(&heads[1].identity));
    wishes.save(id, &heads).unwrap();
    assert!(wishes.reloaded().unwrap().unwrap().blue_noise(id));
}

#[test]
fn tearing_is_opt_in_per_output_and_survives_reload_and_save() {
    let dir = scratch();
    let heads = heads();
    let id = &heads[0].identity;
    let wishes = started(dir.path());
    assert!(!wishes.allows_tearing(id));
    assert!(!wishes.allows_tearing(&heads[1].identity));
    fs::write(
        dir.path().join("outputs.toml"),
        OUTPUTS_TOML.replace("hdr = false", "hdr = false\ntearing = true"),
    )
    .unwrap();
    let wishes = wishes.reloaded().unwrap().unwrap();
    assert!(wishes.allows_tearing(id));
    assert!(!wishes.allows_tearing(&heads[1].identity));

    let disabled = wishes.changed(
        id,
        OutputSettings {
            tearing: Some(false),
            ..OutputSettings::default()
        },
    );
    assert!(!disabled.allows_tearing(id));
    wishes.save(id, &heads).unwrap();
    assert!(wishes.reloaded().unwrap().unwrap().allows_tearing(id));
}

#[test]
fn deep_scanout_tearing_and_sdr10_survive_a_saved_hdr_round_trip() {
    let dir = scratch();
    let heads = heads();
    let id = &heads[0].identity;
    let wishes = started(dir.path()).changed(
        id,
        OutputSettings {
            tearing: Some(true),
            sdr_10bit: Some(true),
            hdr: Some(true),
            ..Default::default()
        },
    );
    wishes.save(id, &heads).unwrap();
    let reload = || {
        OutputWishes::new(
            None,
            load(dir.path()).unwrap().unwrap(),
            Overrides::default(),
        )
    };
    let saved = reload();
    assert!(saved.allows_tearing(id));
    assert!(!saved.allows_tearing(&heads[1].identity));
    assert!(matches!(color_of(&saved, DP2), DesiredColor::Hdr(_)));
    let off = wishes.changed(id, hdr(false));
    off.save(id, &heads).unwrap();
    let saved = reload();
    assert_eq!(color_of(&saved, DP2), DesiredColor::Sdr10);
    assert!(saved.allows_tearing(id));
}

#[test]
fn deep_scanout_profile_restores_sdr_depth_after_hdr() {
    let id = &heads()[0].identity;
    let wishes = OutputWishes::default().changed(
        id,
        OutputSettings {
            sdr_10bit: Some(true),
            ..Default::default()
        },
    );
    assert_eq!(color_of(&wishes, DP2), DesiredColor::Sdr10);
    let on = wishes.changed(id, hdr(true));
    assert!(matches!(color_of(&on, DP2), DesiredColor::Hdr(_)));
    assert_eq!(
        color_of(&on.changed(id, hdr(false)), DP2),
        DesiredColor::Sdr10
    );
    assert_eq!(
        color_of(&on.kept_color(id, DesiredColor::Sdr10), DP2),
        DesiredColor::Sdr10
    );
    assert_eq!(
        color_of(&wishes.kept_color(id, DesiredColor::Sdr), DP2),
        DesiredColor::Sdr
    );
}

#[test]
fn deep_scanout_refusing_sdr10_depth_preserves_auto_hdr_and_manual_overrides() {
    let id = &heads()[0].identity;
    let mut profiles = Profiles::default();
    profiles.merge(
        id,
        OutputSettings {
            auto_hdr: Some(true),
            sdr_10bit: Some(true),
            ..Default::default()
        },
        &heads(),
    );
    let wishes = OutputWishes::new(None, profiles, Overrides::default());
    let fallback = wishes.without_sdr10(id);
    assert_eq!(color_of(&fallback, DP2), DesiredColor::Sdr);
    assert!(fallback.allows_auto_hdr(id));
    assert!(fallback.request_auto_hdr(id).owns_hdr(id));
    let refused_step = wishes.kept_color(id, DesiredColor::Sdr);
    assert_eq!(color_of(&refused_step, DP2), DesiredColor::Sdr);
    assert!(refused_step.allows_auto_hdr(id));
    let old = ColorOverrides {
        reference_white: Some(Nits::new(280.).unwrap()),
        ..Default::default()
    };
    let manual = wishes
        .changed(id, hdr(false))
        .kept_color(id, DesiredColor::Hdr(old));
    assert_eq!(color_of(&manual, DP2), DesiredColor::Hdr(old));
    assert_eq!(
        color_of(&manual.changed(id, hdr(false)), DP2),
        DesiredColor::Sdr10
    );
}

#[test]
fn vrr_pacing_is_opt_in_per_monitor_and_preserves_other_settings() {
    let dir = scratch();
    let heads = heads();
    let a = &heads[0].identity;
    let b = &heads[1].identity;
    fs::write(
        dir.path().join("outputs.toml"),
        r#"[[output]]
match = { make = "IOC", model = "27M2V", serial = "S2" }
tearing = true
sdr_10bit = true
vrr_limiter = true
vrr_headroom_hz = 2.75
vrr_max_fps = 118.75
vrr_flicker = "clamp"
"#,
    )
    .unwrap();
    let reload = || {
        OutputWishes::new(
            Some(dir.path().to_owned()),
            load(dir.path()).unwrap().unwrap(),
            Overrides::default(),
        )
    };
    let wishes = reload().changed(
        a,
        OutputSettings {
            vrr_lfc_compensation: Some(true),
            ..Default::default()
        },
    );
    assert_eq!(wishes.vrr_pacing(b), Default::default());
    assert!(wishes.allows_tearing(a));
    assert!(!wishes.allows_tearing(b));
    assert_eq!(color_of(&wishes, DP2), DesiredColor::Sdr10);
    let pacing = wishes.followed(&moved()).vrr_pacing(&on_dp5().identity);
    wishes.changed(a, hdr(true)).save(a, &heads).unwrap();
    let on = reload();
    assert!(matches!(color_of(&on, DP2), DesiredColor::Hdr(_)));
    assert!(on.allows_tearing(a));
    assert_eq!(on.vrr_pacing(a), pacing);
    on.changed(a, hdr(false)).save(a, &heads).unwrap();
    let saved = reload();
    assert_eq!(color_of(&saved, DP2), DesiredColor::Sdr10);
    assert_eq!(saved.vrr_pacing(a), pacing);
    assert!(saved.allows_tearing(a));
    assert_eq!(saved.vrr_pacing(b), Default::default());
    assert!(!saved.allows_tearing(b));
    assert_eq!(color_of(&saved, DP4), DesiredColor::Sdr);
    let sync = saved.changed(
        a,
        OutputSettings {
            tearing: Some(false),
            ..Default::default()
        },
    );
    assert!(!sync.allows_tearing(a));
    assert_eq!(sync.vrr_pacing(a), pacing);
    assert!(pacing.limiter && pacing.lfc_compensation);
    assert_eq!(pacing.max_fps_mhz, Some(118_750));
    assert_eq!(pacing.headroom_mhz, Some(2750));
    assert_eq!(pacing.flicker, koke_timing::FlickerPolicyMode::Clamp);
}

/// The wake lets every monitor the sleep holds off on, so it has to find them wherever they
/// are by then: one that went, one on another connector, one asked off otherwise too.
#[test]
fn the_monitors_asleep_are_found_wherever_they_are() {
    let dir = scratch();
    let [dp2, dp4] = [heads()[0].identity.clone(), heads()[1].identity.clone()];
    let asleep = started(dir.path())
        .powered(&dp2, PowerAsk::SleepOff)
        .powered(&dp4, PowerAsk::IdleOff)
        .powered(&dp4, PowerAsk::SleepOff);
    let found = |wishes: &OutputWishes| {
        wishes
            .waiting_for(PowerAsk::Resume)
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(found(&asleep), [dp2.clone(), dp4.clone()]);

    let gone = asleep.followed(&heads()[1..]);
    assert_eq!(found(&gone), [dp2.clone(), dp4.clone()], "DP-2 went");
    let followed = asleep.followed(&moved());
    let on_its_new_connector = moved()[0].identity.clone();
    assert!(found(&followed).contains(&on_its_new_connector));
    assert!(!found(&followed).contains(&dp2));

    let resumed = found(&gone).iter().fold(gone, |wishes, monitor| {
        wishes.powered(monitor, PowerAsk::Resume)
    });
    assert_eq!(found(&resumed), []);
    assert_eq!(power_of(&resumed, DP2), Power::On);
    assert_eq!(power_of(&resumed, DP4), Power::Off, "the timeout's");
}

/// A laptop's panel and [`heads`].
fn laptop() -> Vec<Head> {
    let panel = head(EDP1, identity("", "", "eDP-1"), 1920, 1200);
    std::iter::once(panel).chain(heads()).collect()
}

/// The heads of `heads` that `wishes` want on.
fn on(wishes: &OutputWishes, heads: &[Head]) -> Vec<HeadId> {
    let desired = wishes.desired(heads);
    (heads.iter().map(|head| head.id))
        .filter(|&id| desired.get(id).is_some_and(|output| output.enabled))
        .collect()
}

fn disabled() -> OutputSettings {
    OutputSettings {
        enabled: Some(false),
        ..OutputSettings::default()
    }
}

#[test]
fn a_closed_lid_turns_the_panel_off_while_another_monitor_shows_the_desktop() {
    let mut wishes = OutputWishes::default();
    let heads = laptop();
    assert_eq!(on(&wishes, &heads), [EDP1, DP2, DP4]);
    assert!(wishes.covered(&heads).is_empty());

    assert!(wishes.cover_panels(true));
    assert!(!wishes.cover_panels(true), "it was");
    assert_eq!(on(&wishes, &heads), [DP2, DP4]);
    assert_eq!(wishes.covered(&heads), BTreeSet::from([EDP1]));
    assert_eq!(
        wanted(&wishes, &heads, DP2).position,
        Point::new(0, 0),
        "the others are laid out without it"
    );

    assert_eq!(on(&wishes, &heads[..1]), [EDP1], "both monitors went");
    assert!(wishes.covered(&heads[..1]).is_empty());
    assert_eq!(on(&wishes, &heads[..2]), [DP2], "one came back");

    assert!(wishes.cover_panels(false));
    assert_eq!(on(&wishes, &heads), [EDP1, DP2, DP4]);
}

#[test]
fn a_closed_lid_leaves_the_panel_on_if_no_other_monitor_would_show_the_desktop() {
    let heads = &laptop()[..2];
    let dp2 = &heads[1].identity;
    let mut wishes = OutputWishes::default();
    wishes.cover_panels(true);

    let off = wishes.changed(dp2, disabled());
    assert_eq!(on(&off, heads), [EDP1], "the other is disabled");

    let mut unlit = wishes.clone();
    unlit.cannot_light(BTreeSet::from([DP2]));
    assert_eq!(on(&unlit, heads), [EDP1, DP2], "it cannot be lit");

    for ask in [PowerAsk::IdleOff, PowerAsk::SleepOff] {
        let away = wishes.powered(dp2, ask);
        assert_eq!(on(&away, heads), [DP2], "off for a while only: {ask:?}");
    }
    for (ask, way_back) in [
        (PowerAsk::IdleOff, PowerAsk::Wake),
        (PowerAsk::SleepOff, PowerAsk::Resume),
    ] {
        let away = wishes.powered(dp2, ask);
        let asked = away.powered(dp2, way_back);
        let refused = asked.kept_power(dp2, Power::Off, Some((way_back, &away)));
        assert_eq!(on(&refused, heads), [EDP1, DP2], "it stays off: {ask:?}");
    }
}

/// A monitor put off by the user, or by a program, shows no desktop until it is asked on again.
#[test]
fn a_monitor_put_off_from_outside_does_not_stand_in_for_the_panel() {
    let heads = laptop();
    let dp2 = &heads[1].identity;
    let mut wishes = OutputWishes::default().powered(dp2, PowerAsk::ExternalOff);
    wishes.cover_panels(true);
    assert_eq!(on(&wishes, &heads[..2]), [EDP1, DP2]);
    assert!(wishes.covered(&heads[..2]).is_empty());
    assert_eq!(on(&wishes, &heads), [DP2, DP4], "DP-4 shows it");

    let idle_too = wishes.powered(dp2, PowerAsk::IdleOff);
    assert_eq!(on(&idle_too, &heads[..2]), [EDP1, DP2]);
    let woken = idle_too.powered(dp2, PowerAsk::Wake);
    assert_eq!(on(&woken, &heads[..2]), [EDP1, DP2], "still off");
    let back = idle_too.powered(dp2, PowerAsk::ExplicitOn);
    assert_eq!(on(&back, &heads[..2]), [DP2]);
}

/// What a monitor shows counts, not what is wanted of it. One that is off for the idleness or a
/// sleep shows the desktop again once that ends, unless it was put off from outside too, or the
/// backend refused to let it on.
#[test]
fn a_monitor_that_is_off_for_a_while_shows_the_desktop_again() {
    let heads = laptop();
    let wishes = OutputWishes::default();
    let sight = |wishes: &OutputWishes| wishes.sight(&heads, &wishes.desired(&heads[..1]));
    let monitor = &heads[0].identity;
    assert_eq!(sight(&wishes), Sight::Shown);
    let cannot_be_lit = wishes.sight(&heads, &DesiredOutputs::default());
    assert_eq!(cannot_be_lit, Sight::Dark);
    let ways = [
        (PowerAsk::IdleOff, PowerAsk::Wake),
        (PowerAsk::SleepOff, PowerAsk::Resume),
    ];
    for (ask, way_back) in ways {
        let off = wishes.powered(monitor, ask);
        assert_eq!(sight(&off), Sight::Returns, "{ask:?}");
        let put_off = off.powered(monitor, PowerAsk::ExternalOff);
        assert_eq!(sight(&put_off), Sight::Dark, "{ask:?}");
        let refused = off.powered(monitor, way_back);
        let refused = refused.kept_power(monitor, Power::Off, Some((way_back, &off)));
        assert_eq!(sight(&refused), Sight::Dark, "{ask:?}");
        let on = refused.powered(monitor, way_back);
        assert_eq!(sight(&on), Sight::Shown, "{ask:?}");
    }
}

/// Every output was put off at once: that is to show nothing, not to show the desktop on a panel
/// nobody sees. It stands until one of them is asked something, or goes, or the lid opens.
#[test]
fn outputs_put_off_all_at_once_leave_a_covered_panel_off() {
    let heads = laptop();
    let [dp2, dp4] = [1, 2].map(|i: usize| heads[i].identity.clone());
    let mut lid = OutputWishes::default();
    lid.cover_panels(true);
    let shown = lid.desired(&heads);
    let off = |monitors: &[&HeadIdentity], at_once| {
        let asks: Vec<_> = (monitors.iter())
            .map(|&monitor| (monitor.clone(), PowerAsk::ExternalOff))
            .collect();
        lid.asked(&asks, &heads, &shown, at_once)
    };
    let by_name = off(&[&dp2, &dp4], false);
    assert_eq!(on(&by_name, &heads), [EDP1, DP2, DP4]);
    let all = off(&[&dp2, &dp4], true);
    assert_eq!(on(&all, &heads), [DP2, DP4]);
    assert_eq!(on(&all, &heads[..2]), [EDP1, DP2], "DP-4 went");
    let one = off(&[&dp2], true);
    assert_eq!(on(&one, &heads[..2]), [EDP1, DP2], "DP-4 was on then");

    let again = |of: &OutputWishes, ask| of.asked(&[(dp2.clone(), ask)], &heads, &shown, false);
    let later = again(&all, PowerAsk::IdleOff);
    assert_eq!(
        on(&later, &heads),
        [DP2, DP4],
        "the timeout says nothing new"
    );
    let later = again(&all, PowerAsk::ExplicitOn);
    assert_eq!(on(&later, &heads), [DP2, DP4], "DP-2 is on");
    let later = again(&later, PowerAsk::ExternalOff);
    assert_eq!(on(&later, &heads), [EDP1, DP2, DP4], "that one alone");

    let mut opened = all.clone();
    opened.forget_put_off();
    assert_eq!(on(&opened, &heads), [EDP1, DP2, DP4], "it was opened since");
}

/// A head that could not be lit as all were put off stays off with them, should it be lit later:
/// whoever put them off could not name it.
#[test]
fn a_head_that_is_lit_later_stays_off_with_all_the_others() {
    let heads = laptop();
    let [edp1, dp2] = [0, 1].map(|i: usize| heads[i].identity.clone());
    let mut wishes = OutputWishes::default();
    wishes.cannot_light(BTreeSet::from([EDP1]));
    let shown = wishes.desired(&heads[1..]);
    let off = |monitors: &[&HeadIdentity], at_once| {
        let asks: Vec<_> = (monitors.iter())
            .map(|&monitor| (monitor.clone(), PowerAsk::ExternalOff))
            .collect();
        wishes.asked(&asks, &heads[..2], &shown, at_once)
    };
    let power = |wishes: &OutputWishes| wanted(wishes, &heads[..2], EDP1).power;
    let unlit = || BTreeSet::from([EDP1]);

    let mut all = off(&[&dp2], true);
    assert_eq!(power(&all), Power::Off);
    assert!(!all.may_be_lit_otherwise(&heads[..2], unlit(), &edp1));
    all.cannot_light(BTreeSet::new());
    assert_eq!(power(&all), Power::Off, "it is lit now");
    let shown = all.desired(&heads[..2]);
    assert!(all.may_be_let_on(&heads[..2], &shown).is_empty());
    let on = |monitor: &HeadIdentity| [(monitor.clone(), PowerAsk::ExplicitOn)];
    let one = all.asked(&on(&dp2), &heads[..2], &shown, false);
    assert_eq!(power(&one), Power::Off, "it is put off by itself now");
    let unlit_still = wishes.desired(&heads[1..]);
    let one = all.asked(&on(&dp2), &heads[..2], &unlit_still, false);
    assert_eq!(power(&one), Power::On, "nobody saw it go off");

    let by_name = off(&[&dp2], false);
    assert_eq!(power(&by_name), Power::On, "it was not named");
    assert!(by_name.may_be_lit_otherwise(&heads[..2], unlit(), &edp1));

    let mut came = off(&[&dp2], true);
    assert!(
        came.may_be_lit_otherwise(&heads, unlit(), &edp1),
        "DP-4 is lit"
    );
    let neither = BTreeSet::from([EDP1, DP4]);
    assert!(!came.may_be_lit_otherwise(&heads, neither, &edp1));
    came.follow_put_off(&heads, &DesiredOutputs::default());
    let shown = came.desired(&heads[..2]);
    let off = came.may_be_let_on(&heads[..2], &shown);
    assert_eq!(off, [dp2], "DP-4 came and went");
}

/// Each head was put off by its name: they stay off, until one of them goes or another comes that
/// can be lit.
#[test]
fn heads_put_off_one_by_one_stay_off_until_others_are_there() {
    let heads = laptop();
    let [edp1, dp2] = [0, 1].map(|i: usize| heads[i].identity.clone());
    let wishes = OutputWishes::default();
    let shown = wishes.desired(&heads[..2]);
    let off = |wishes: &OutputWishes, monitor: &HeadIdentity| {
        let asks = [(monitor.clone(), PowerAsk::ExternalOff)];
        wishes.asked(&asks, &heads[..2], &shown, false)
    };
    let let_on =
        |wishes: &OutputWishes, heads: &[Head]| wishes.may_be_let_on(heads, &wishes.desired(heads));
    let one = off(&wishes, &dp2);
    assert_eq!(
        let_on(&one, &heads[..2]),
        vec![dp2.clone()],
        "the panel is not"
    );
    let both = off(&one, &edp1);
    assert!(let_on(&both, &heads[..2]).is_empty());
    assert_eq!(let_on(&both, &heads[..1]), vec![edp1.clone()], "DP-2 went");
    assert_eq!(let_on(&both, &heads), [edp1, dp2], "DP-4 came");
}

/// A head that could not be lit as wanted is wanted as it was lit: over the profile until the
/// session ends, never saved, and only until it is asked otherwise.
#[test]
fn a_kept_mode_is_wanted_until_asked_again_and_never_saved() {
    let dir = scratch();
    let slow = Mode {
        size: Size::new(1920, 1200).expect("a size"),
        refresh_mhz: 60_000,
    };
    let fast = Mode {
        refresh_mhz: 120_000,
        ..slow
    };
    let mut panel = laptop().remove(0);
    panel.modes = vec![fast, slow];
    let id = panel.identity.clone();
    let heads = [panel];
    let in_mode = |mode: Mode| OutputSettings {
        mode: Some(ModeSpec::of(mode)),
        ..OutputSettings::default()
    };
    let asked = OutputWishes::new(
        Some(dir.path().into()),
        Profiles::default(),
        Overrides::default(),
    )
    .changed(
        &id,
        OutputSettings {
            hdr: Some(true),
            ..in_mode(fast)
        },
    );

    let kept = asked.kept_lit(&id, slow, DesiredColor::Sdr);
    let want = wanted(&kept, &heads, EDP1);
    assert_eq!((want.mode, want.color), (slow, DesiredColor::Sdr));
    kept.save(&id, &heads).expect("saved");
    let saved = load(dir.path()).expect("readable").expect("a file");
    let profile = saved.for_head(&id).unwrap_or_default();
    assert_eq!((profile.mode, profile.hdr), (None, None));

    let again = kept.changed(&id, in_mode(fast));
    assert_eq!(wanted(&again, &heads, EDP1).mode, fast);
}

/// SDR and HDR may have modes of their own: the one a head could be lit in for one says nothing
/// of the other.
#[test]
fn a_kept_mode_is_of_the_color_the_head_was_lit_in() {
    let at = |refresh_mhz| Mode {
        size: Size::new(1920, 1200).expect("a size"),
        refresh_mhz,
    };
    let (fast, slow, own) = (at(120_000), at(60_000), at(50_000));
    let mut panel = laptop().remove(0);
    panel.modes = vec![fast, slow, own];
    let id = panel.identity.clone();
    let heads = [panel];
    let asked = OutputWishes::default().changed(
        &id,
        OutputSettings {
            mode: Some(ModeSpec::of(fast)),
            hdr_mode: Some(ModeSpec::of(own)),
            ..OutputSettings::default()
        },
    );
    let in_color = |wishes: &OutputWishes, hdr| {
        let settings = OutputSettings {
            hdr: Some(hdr),
            ..OutputSettings::default()
        };
        wanted(&wishes.changed(&id, settings), &heads, EDP1).mode
    };

    let kept = asked.kept_lit(&id, slow, DesiredColor::Sdr);
    assert_eq!(wanted(&kept, &heads, EDP1).mode, slow);
    assert_eq!([in_color(&kept, true), in_color(&kept, false)], [own, slow]);

    let hdr = DesiredColor::Hdr(ColorOverrides::default());
    let kept = asked.kept_lit(&id, slow, hdr);
    assert_eq!(wanted(&kept, &heads, EDP1).mode, slow);
    assert_eq!(
        [in_color(&kept, true), in_color(&kept, false)],
        [slow, fast]
    );
}

#[test]
fn a_panel_turned_off_otherwise_stays_off_once_the_lid_opens() {
    let heads = laptop();
    let mut wishes = OutputWishes::default().changed(&heads[0].identity, disabled());
    wishes.cover_panels(true);
    assert_eq!(on(&wishes, &heads), [DP2, DP4]);
    assert!(wishes.covered(&heads).is_empty(), "not for the lid");
    wishes.cover_panels(false);
    assert_eq!(on(&wishes, &heads), [DP2, DP4]);
}

#[test]
fn a_mirror_of_the_panel_shows_the_desktop_under_a_closed_lid() {
    let heads = &laptop()[..2];
    let mut wishes =
        OutputWishes::default().mirrored(&heads[1].identity, Some(&heads[0].identity), heads);
    assert_eq!(wanted(&wishes, heads, DP2).shows, Shows::Mirror(EDP1));
    wishes.cover_panels(true);
    assert_eq!(on(&wishes, heads), [DP2]);
    assert_eq!(wanted(&wishes, heads, DP2).shows, Shows::Desktop);
}

#[test]
fn a_closed_lid_is_never_saved() {
    let dir = scratch();
    let mut wishes = started(dir.path());
    let heads = laptop();
    wishes.cover_panels(true);
    wishes
        .save(&heads[0].identity, &heads)
        .expect("the panel's profile is saved");
    let saved = load(dir.path()).expect("readable").expect("a file");
    let again = OutputWishes::new(None, saved, Overrides::default());
    assert_eq!(on(&again, &heads), [EDP1, DP2, DP4]);
}
