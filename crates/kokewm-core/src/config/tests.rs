// SPDX-License-Identifier: GPL-3.0-or-later
//! `parse`: the defaults, the values read, and the tables of invalid configurations.

use std::collections::BTreeSet;
use std::time::Duration;

use super::bindings::{BindingAction, ModSetting};
use super::{Config, ConfigError, DecorationMode, PolicySource, StartupRestart, parse};
use crate::input::accel::{AccelCurve, AccelCurves, AccelProfile};
use crate::input::binding::BindingFlags;
use crate::input::device::{
    ButtonMap, ClickMethod, DeviceSettings, DragLock, FingerDrag, ScrollMethod, SendEvents,
};
use crate::input::repeat::RepeatInfo;
use crate::input::{DeviceId, DeviceInfo};

/// The key paths of the problems `parse` finds in `text`.
fn problem_paths(text: &str) -> BTreeSet<String> {
    match parse(text) {
        Err(ConfigError::Invalid(problems)) => problems.into_iter().map(|p| p.path).collect(),
        other => panic!("{text:?} gave {other:?}"),
    }
}

fn strings(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|s| (*s).to_owned()).collect()
}

/// The template of `config.toml` an installed kokeWM copies (`data/skel`, m3-plan K2).
const SKEL_CONFIG: &str = include_str!("../../../../data/skel/config.toml");

/// m3-plan 3 の 37: every line of the template is a comment, so that the package's later
/// defaults reach each key the user leaves alone; its commented settings (`#key = value`,
/// `#[section]`) are the defaults.
#[test]
fn the_skel_template_is_comments_whose_settings_are_the_defaults() {
    let uncommented: Vec<&str> = SKEL_CONFIG
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert!(uncommented.is_empty(), "{uncommented:?}");
    assert_eq!(parse(SKEL_CONFIG).expect("the template"), Config::default());
    let settings: String = SKEL_CONFIG
        .strip_prefix("#:schema ./schemas/config.schema.json\n\n")
        .expect("the local schema directive")
        .lines()
        .filter_map(|l| l.strip_prefix('#'))
        .filter(|l| !l.is_empty() && !l.starts_with(['#', ' ']))
        .map(|l| format!("{l}\n"))
        .collect();
    for section in [
        "[input.keyboard]",
        "[input.pointer]",
        "[bindings]",
        "[power]",
    ] {
        assert!(settings.contains(section), "{section} in {settings}");
    }
    assert_eq!(parse(&settings).expect("its settings"), Config::default());
    super::schema_tests::check_example(&settings);
}

/// The template's examples (blocks of `##   ` lines) are read as they are; the block of
/// bare bindings lists the default bindings of appendix A.
#[test]
fn the_skel_template_examples_are_read() {
    let mut blocks: Vec<String> = Vec::new();
    let mut in_block = false;
    for line in SKEL_CONFIG.lines() {
        match line.strip_prefix("##   ") {
            Some(example) if in_block => {
                let block = blocks.last_mut().expect("a block");
                block.push_str(example);
                block.push('\n');
            }
            Some(example) => blocks.push(format!("{example}\n")),
            None => {}
        }
        in_block = line.starts_with("##   ");
    }
    assert!(blocks.len() >= 4, "{blocks:#?}");
    let mut bindings = 0;
    for block in blocks {
        if block.starts_with('[') {
            parse(&block).unwrap_or_else(|e| panic!("{block}: {e}"));
            super::schema_tests::check_example(&block);
            continue;
        }
        bindings += 1;
        super::schema_tests::check_example(&format!("[bindings]\n{block}"));
        let config = parse(&format!("[bindings]\n{block}")).unwrap_or_else(|e| panic!("{e}"));
        let mut listed = config.bindings.entries;
        let mut defaults = super::bindings::defaults();
        defaults.extend(super::bindings::yielding_defaults());
        listed.sort_by(|a, b| a.keys.cmp(&b.keys));
        defaults.sort_by(|a, b| a.keys.cmp(&b.keys));
        assert_eq!(listed, defaults);
    }
    assert_eq!(bindings, 1, "one block of the default bindings");
}

#[test]
fn an_empty_file_is_the_defaults() {
    assert_eq!(parse("").expect("an empty file"), Config::default());
    assert_eq!(
        parse("# only a comment\n\n").expect("a comment"),
        Config::default()
    );
}

#[test]
fn icons_theme_is_optional_and_independent_of_the_cursor_theme() {
    assert_eq!(parse("").unwrap().icons.theme, None);
    assert_eq!(parse("[icons]").unwrap().icons.theme, None);
    let config = parse("[icons]\ntheme = 'Adwaita'\n[cursor]\ntheme = 'Breeze'").unwrap();
    assert_eq!(config.icons.theme.as_deref(), Some("Adwaita"));
    assert_eq!(config.cursor.theme.as_deref(), Some("Breeze"));
}

#[test]
fn icons_rejects_invalid_theme_names_and_unknown_keys() {
    for value in [
        "''",
        "'.'",
        "'a..b'",
        "'a/b'",
        "'a\\b'",
        "\"a\\u0000b\"",
        "42",
    ] {
        assert_eq!(
            problem_paths(&format!("[icons]\ntheme = {value}")),
            BTreeSet::from(["icons.theme".to_owned()])
        );
    }
    let long = "a".repeat(256);
    assert_eq!(
        problem_paths(&format!("[icons]\ntheme = '{long}'\nsize = 32")),
        BTreeSet::from(["icons.theme".to_owned(), "icons.size".to_owned()])
    );
}

/// Appendix B where it states a default (appendix A's bindings are `bindings::defaults`):
/// the keyboard and pointer are xkb's and libinput's own, `mod` is auto.
#[test]
fn the_defaults_are_those_of_appendix_b() {
    let c = Config::default();
    let keyboard = &c.input.keyboard;
    for name in [
        &keyboard.rules,
        &keyboard.model,
        &keyboard.layout,
        &keyboard.variant,
        &keyboard.options,
    ] {
        assert!(name.is_empty(), "xkb's own default: {name:?}");
    }
    assert_eq!(keyboard.repeat, RepeatInfo::default());
    let mouse = DeviceInfo {
        pointer: true,
        ..DeviceInfo::new(DeviceId(1), "a mouse")
    };
    let touchpad = DeviceInfo {
        touchpad: true,
        ..mouse.clone()
    };
    for device in [mouse, touchpad] {
        assert_eq!(
            c.input.device_settings(&device),
            DeviceSettings {
                accel_profile: Some(AccelProfile::Adaptive),
                accel_speed: Some(0.0),
                natural_scroll: Some(false),
                ..DeviceSettings::default()
            },
            "{}: the others as it has them",
            device.name
        );
    }
    assert_eq!(c.bindings.mod_setting, ModSetting::Auto);
    assert!(
        c.bindings.entries.is_empty(),
        "appendix A's are added when declared"
    );
    assert!(c.startup.is_empty());
    assert_eq!(c.cursor.theme, None, "kokeWM's XCURSOR_THEME, else default");
    assert_eq!(c.cursor.size, None, "kokeWM's XCURSOR_SIZE, else 24");
    assert_eq!(c.decoration.preferred, DecorationMode::Client);
    assert!(!c.decoration.force);
    assert!(c.xwayland.enabled);
    assert_eq!(c.xwayland.command, strings(&["xwayland-satellite"]));
    assert!(c.ime.enabled);
    assert_eq!(c.ime.command, strings(&["fcitx5"]));
    assert_eq!(c.policy.host, None);
    assert_eq!(c.policy.path, None);
    assert_eq!(
        c.policy.source, None,
        "the build's: an installed kokeWM's policy/"
    );
    assert!(c.policy.watch, "a saved source is built again");
    assert!(!c.policy.notify, "decision 9: no notification");
    assert!(!c.selection.primary);
    assert_eq!(c.power.dpms_timeout, Some(Duration::from_secs(2700)));
    assert!(c.power.disable_on_fullscreen);
    assert!(c.power.wake_on_input);
    assert_eq!(c.power.logind, None, "the session's default");
    assert_eq!(c.session.import_environment, None, "the session's default");
    assert_eq!(c.portal.mutter, None, "the session's default");
}

/// m5a-plan 3 の 4 (J-1335, J-1742): `[scanout] direct` and `overlay`, and `[cursor]
/// plane`, each on unless the file switches it off, and each read alone.
#[test]
fn the_plane_switches_are_read_from_scanout_and_cursor() {
    let d = Config::default();
    assert!(d.scanout.direct, "client buffers may be scanned out");
    assert!(
        d.scanout.overlay,
        "m5a-plan 12 の 8 (a): overlays on until S9-1 says otherwise"
    );
    assert!(d.cursor.plane, "the cursor may take its plane");
    let off = parse("[scanout]\ndirect = false\noverlay = false\n[cursor]\nplane = false\n")
        .expect("a configuration");
    assert_eq!(
        (off.scanout.direct, off.scanout.overlay, off.cursor.plane),
        (false, false, false)
    );
    let overlay_off = parse("[scanout]\noverlay = false\n").expect("a configuration");
    assert_eq!(
        (
            overlay_off.scanout.direct,
            overlay_off.scanout.overlay,
            overlay_off.cursor.plane
        ),
        (true, false, true)
    );
    let plane_off = parse("[cursor]\nsize = 32\nplane = false\n").expect("a configuration");
    assert_eq!(plane_off.cursor.size, Some(32));
    assert!(!plane_off.cursor.plane);
    assert_eq!(plane_off.scanout, d.scanout);
}

/// m3-plan R3: whether logind's delay inhibitor is held is the app's configuration; without
/// the key each session has its default (on in a TTY session, off nested: `app::portal`).
#[test]
fn logind_is_switched_on_or_off_by_the_power_section() {
    let on = parse("[power]\nlogind = true").expect("a valid configuration");
    assert_eq!(on.power.logind, Some(true));
    let off = parse("[power]\nlogind = false").expect("a valid configuration");
    assert_eq!(off.power.logind, Some(false));
}

/// m3-plan 3 の 17: whether the Mutter-compatible D-Bus faces are published is the app's
/// configuration; without the key each session has its default (on in a TTY session, off
/// nested: `app::portal`).
#[test]
fn the_mutter_faces_are_switched_on_or_off_by_the_portal_section() {
    let on = parse("[portal]\nmutter = true").expect("a valid configuration");
    assert_eq!(on.portal.mutter, Some(true));
    let off = parse("[portal]\nmutter = false").expect("a valid configuration");
    assert_eq!(off.portal.mutter, Some(false));
    assert_eq!(
        problem_paths("[portal]\nmutter = \"yes\""),
        BTreeSet::from(["portal.mutter".to_owned()])
    );
    assert_eq!(
        problem_paths("[portal]\nscreencast = true"),
        BTreeSet::from(["portal.screencast".to_owned()])
    );
}

/// The example of appendix B, as the plan writes it.
const APPENDIX_B: &str = r#"
# config.toml
[input.keyboard]
layout = "jp"
model = "pc105"
repeat = { delay_ms = 400, rate_hz = 40 }

[input.pointer]
accel_profile = "flat"
natural_scroll = false

[bindings]
mod = "auto"                       # TTY は Super、ネストは inhibitor があれば Super、なければ Alt
"Mod+Return" = { spawn = ["alacritty"] }
"Mod+R" = { spawn = ["wofi", "--show", "drun"] }

[[startup]]
command = ["waybar"]

[[startup]]
command = ["swayidle", "-w", "before-sleep", "swaylock -f"]   # 任意(WF では切)

[power]
dpms_timeout = 2700
disable_on_fullscreen = true

[session]
import_environment = false         # U4 の (a) だけ true

[cursor]
theme = "default"
size = 24

[ime]
command = ["fcitx5"]

[policy]
host = ["dotnet", "target/tty-subject/policy/Koke.Policy.Host.dll"]

[selection]
primary = false
"#;

#[test]
fn the_example_of_appendix_b_is_read() {
    let c = parse(APPENDIX_B).expect("appendix B");
    assert_eq!(c.input.keyboard.layout, "jp");
    assert_eq!(c.input.keyboard.model, "pc105");
    assert_eq!(
        c.input.keyboard.repeat,
        RepeatInfo {
            delay: Duration::from_millis(400),
            rate_hz: 40
        }
    );
    assert_eq!(c.input.pointer.accel_profile, Some(AccelProfile::Flat));
    assert_eq!(c.bindings.mod_setting, ModSetting::Auto);
    let entries: Vec<(&str, Option<&BindingAction>)> = c
        .bindings
        .entries
        .iter()
        .map(|e| (e.keys.as_str(), e.action.as_ref()))
        .collect();
    assert_eq!(
        entries,
        [
            (
                "Mod+R",
                Some(&BindingAction::Spawn(strings(&["wofi", "--show", "drun"])))
            ),
            (
                "Mod+Return",
                Some(&BindingAction::Spawn(strings(&["alacritty"])))
            ),
        ]
    );
    let startup: Vec<&[String]> = c.startup.iter().map(|s| &s.command[..]).collect();
    assert_eq!(
        startup,
        [
            &strings(&["waybar"])[..],
            &strings(&["swayidle", "-w", "before-sleep", "swaylock -f"])[..]
        ]
    );
    assert!(c.startup.iter().all(|s| s.restart == StartupRestart::Never));
    assert_eq!(
        c.policy.host,
        Some(strings(&[
            "dotnet",
            "target/tty-subject/policy/Koke.Policy.Host.dll"
        ]))
    );
}

#[test]
fn every_section_is_read() {
    let c = parse(
        r#"
        [input.keyboard]
        rules = "base"
        layout = "us,jp"
        variant = ","
        options = "ctrl:nocaps"
        repeat = { delay_ms = 250, rate_hz = 0 }
        [input.pointer]
        accel_profile = "adaptive"
        accel_speed = -0.5
        natural_scroll = true
        [input.touchpad]
        accel_profile = "flat"
        accel_speed = 0.25
        natural_scroll = false
        tap = true
        [bindings]
        mod = "alt"
        "Mod+Shift+E" = "exit"
        "Mod+Shift+C" = { action = "reload-config", when_locked = true }
        "Mod+F2" = { vt = 2, when_inhibited = true }
        "XF86AudioRaiseVolume" = { spawn = ["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", "5%+"], repeat = true }
        "Mod+Henkan" = { spawn = ["fcitx5-remote", "-t"], ime_key = true }
        "Mod+F" = "none"
        [[startup]]
        command = ["mako"]
        restart = "on-failure"
        [cursor]
        theme = "Adwaita"
        size = 48
        [decoration]
        preferred = "server"
        force = true
        [xwayland]
        enabled = false
        command = ["/opt/satellite", "--verbose"]
        [ime]
        enabled = false
        command = ["fcitx5", "-d"]
        [policy]
        host = ["koke-policy"]
        source = "builtin"
        watch = false
        notify = true
        [selection]
        primary = true
        [power]
        dpms_timeout = 0
        disable_on_fullscreen = false
        wake_on_input = false
        [session]
        import_environment = true
        "#,
    )
    .expect("a valid configuration");

    let keyboard = &c.input.keyboard;
    assert_eq!(
        (
            &keyboard.rules[..],
            &keyboard.model[..],
            &keyboard.layout[..],
            &keyboard.variant[..],
            &keyboard.options[..]
        ),
        ("base", "", "us,jp", ",", "ctrl:nocaps")
    );
    assert_eq!(
        keyboard.repeat,
        RepeatInfo {
            delay: Duration::from_millis(250),
            rate_hz: 0
        }
    );
    let pointer = &c.input.pointer;
    assert_eq!(pointer.accel_profile, Some(AccelProfile::Adaptive));
    assert_eq!(pointer.accel_speed, Some(-0.5));
    assert_eq!(pointer.natural_scroll, Some(true));
    let touchpad = &c.input.touchpad;
    assert_eq!(touchpad.accel_profile, Some(AccelProfile::Flat));
    assert_eq!(touchpad.accel_speed, Some(0.25));
    assert_eq!(touchpad.natural_scroll, Some(false));
    assert_eq!(touchpad.tap, Some(true));

    assert_eq!(c.bindings.mod_setting, ModSetting::Alt);
    let entry = |keys: &str| {
        c.bindings
            .entries
            .iter()
            .find(|e| e.keys == keys)
            .unwrap_or_else(|| panic!("{keys} is read"))
    };
    assert_eq!(entry("Mod+Shift+E").action, Some(BindingAction::Exit));
    assert_eq!(entry("Mod+Shift+E").flags, BindingFlags::default());
    assert_eq!(
        entry("Mod+Shift+C").action,
        Some(BindingAction::ReloadConfig)
    );
    assert!(entry("Mod+Shift+C").flags.when_locked);
    assert_eq!(entry("Mod+F2").action, Some(BindingAction::SwitchVt(2)));
    assert!(entry("Mod+F2").flags.when_inhibited);
    assert!(entry("XF86AudioRaiseVolume").flags.repeat);
    assert!(entry("Mod+Henkan").flags.ime_key);
    assert_eq!(entry("Mod+F").action, None, "unbinds the default");
    assert_eq!(c.bindings.entries.len(), 6);

    assert_eq!(c.startup.len(), 1);
    assert_eq!(c.startup[0].command, strings(&["mako"]));
    assert_eq!(c.startup[0].restart, StartupRestart::OnFailure);
    assert_eq!(
        (c.cursor.theme.as_deref(), c.cursor.size),
        (Some("Adwaita"), Some(48))
    );
    assert_eq!(c.decoration.preferred, DecorationMode::Server);
    assert!(c.decoration.force);
    assert!(!c.xwayland.enabled);
    assert_eq!(
        c.xwayland.command,
        strings(&["/opt/satellite", "--verbose"])
    );
    assert!(!c.ime.enabled);
    assert_eq!(c.ime.command, strings(&["fcitx5", "-d"]));
    assert_eq!(c.policy.host, Some(strings(&["koke-policy"])));
    assert_eq!(c.policy.source, Some(PolicySource::Builtin));
    assert!(!c.policy.watch);
    assert!(c.policy.notify);
    assert!(c.selection.primary);
    assert_eq!(c.power.dpms_timeout, None, "0 never powers off");
    assert!(!c.power.disable_on_fullscreen);
    assert!(!c.power.wake_on_input);
    assert_eq!(c.session.import_environment, Some(true));
}

#[test]
fn import_environment_is_switched_on_or_off_by_the_session_section() {
    let on = parse("[session]\nimport_environment = true").expect("a valid configuration");
    assert_eq!(on.session.import_environment, Some(true));
    let off = parse("[session]\nimport_environment = false").expect("a valid configuration");
    assert_eq!(off.session.import_environment, Some(false));
}

/// m2-plan 3.24 and O8: `[outputs] hdr_max_refresh_hz`, the fastest refresh the rules let
/// HDR be driven at (60 Hz unless given), a whole or a decimal number of hertz from 1 to
/// 1000; anything else is refused at its key path.
#[test]
fn the_hdr_refresh_limit_is_read_from_outputs() {
    assert_eq!(Config::default().outputs.hdr_max_refresh_hz, 60.0);
    for (text, hz) in [
        ("[outputs]\nhdr_max_refresh_hz = 144", 144.0),
        ("[outputs]\nhdr_max_refresh_hz = 143.998", 143.998),
        ("[outputs]\nhdr_max_refresh_hz = 1", 1.0),
        ("[outputs]\nhdr_max_refresh_hz = 1000", 1000.0),
        ("[outputs]\n", 60.0),
    ] {
        let c = parse(text).unwrap_or_else(|e| panic!("{text:?}: {e}"));
        assert_eq!(c.outputs.hdr_max_refresh_hz, hz, "{text:?}");
    }
    for value in ["0", "0.5", "1000.5", "-60", "nan", "inf", "\"60\"", "true"] {
        let text = format!("[outputs]\nhdr_max_refresh_hz = {value}");
        assert_eq!(
            problem_paths(&text),
            BTreeSet::from(["outputs.hdr_max_refresh_hz".to_owned()]),
            "{text:?}"
        );
    }
}

#[test]
fn a_closed_lid_leaves_the_panel_on_unless_asked() {
    let lid = |text| parse(text).map(|c| c.outputs.panel_off_when_lid_closed);
    assert_eq!(lid(""), Ok(false));
    assert_eq!(lid("[outputs]\npanel_off_when_lid_closed = true"), Ok(true));
    assert_eq!(
        problem_paths("[outputs]\npanel_off_when_lid_closed = \"yes\""),
        BTreeSet::from(["outputs.panel_off_when_lid_closed".to_owned()])
    );
}

#[test]
fn integers_may_be_given_for_the_pointer_speed() {
    let c = parse("[input.pointer]\naccel_speed = 1").expect("an integer speed");
    assert_eq!(c.input.pointer.accel_speed, Some(1.0));
    let c = parse("[input.touchpad]\naccel_speed = -1").expect("an integer speed");
    assert_eq!(c.input.touchpad.accel_speed, Some(-1.0));
}

/// The devices' settings are `[input.pointer]` and `[input.touchpad]` as they are.
#[test]
fn the_device_settings_are_the_pointer_and_touchpad_sections() {
    let c = parse(
        "[input.pointer]\naccel_profile = \"flat\"\naccel_speed = 0.5\nnatural_scroll = true\n\
         [input.touchpad]\ntap = true\nnatural_scroll = false\n\
         tap_drag = false\ndrag_lock = true\ntap_button_map = 'lmr'\n\
         click_method = 'clickfinger'\nscroll_method = 'two-finger'\n\
         disable_while_typing = false\nsend_events = 'disabled-on-external-mouse'\n\
         left_handed = true\nmiddle_emulation = true\nfinger_drag = 'three-finger'\n\
         clickfinger_button_map = 'lmr'\ndisable_while_trackpointing = false\n",
    )
    .expect("a valid configuration");
    let touchpad = DeviceInfo {
        pointer: true,
        touchpad: true,
        ..DeviceInfo::new(DeviceId(1), "a touchpad")
    };
    assert_eq!(
        c.input.device_settings(&touchpad),
        DeviceSettings {
            accel_profile: Some(AccelProfile::Flat),
            accel_speed: Some(0.5),
            natural_scroll: Some(false),
            tap: Some(true),
            tap_drag: Some(false),
            left_handed: Some(true),
            middle_emulation: Some(true),
            drag_lock: Some(DragLock::Brief(true)),
            tap_button_map: Some(ButtonMap::Lmr),
            finger_drag: Some(FingerDrag::ThreeFinger),
            clickfinger_button_map: Some(ButtonMap::Lmr),
            disable_while_trackpointing: Some(false),
            click_method: Some(ClickMethod::Clickfinger),
            scroll_method: Some(ScrollMethod::TwoFinger),
            disable_while_typing: Some(false),
            send_events: Some(SendEvents::DisabledOnExternalMouse),
            ..DeviceSettings::default()
        }
    );
    assert_eq!(
        Config::default().input.device_settings(&touchpad),
        DeviceSettings {
            accel_profile: Some(AccelProfile::Adaptive),
            accel_speed: Some(0.0),
            natural_scroll: Some(false),
            ..DeviceSettings::default()
        }
    );
}

#[test]
fn touchpad_options_accept_only_the_documented_values() {
    for (key, values) in [
        ("tap_button_map", &["lrm", "lmr"][..]),
        ("click_method", &["button-areas", "clickfinger"]),
        (
            "scroll_method",
            &["two-finger", "edge", "no-scroll", "on-button-down"],
        ),
        (
            "send_events",
            &["enabled", "disabled", "disabled-on-external-mouse"],
        ),
        ("drag_lock", &["sticky"]),
        ("finger_drag", &["disabled", "three-finger", "four-finger"]),
        ("clickfinger_button_map", &["lrm", "lmr"]),
    ] {
        for value in values {
            let text = format!("[input.touchpad]\n{key} = '{value}'");
            parse(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        }
    }
    for key in [
        "tap_drag",
        "drag_lock",
        "tap_button_map",
        "click_method",
        "scroll_method",
        "disable_while_typing",
        "send_events",
        "left_handed",
        "middle_emulation",
        "finger_drag",
        "clickfinger_button_map",
        "disable_while_trackpointing",
    ] {
        let text = format!("[input.touchpad]\n{key} = 'invalid'");
        assert_eq!(
            problem_paths(&text),
            BTreeSet::from([format!("input.touchpad.{key}")])
        );
    }
}

#[test]
fn a_pointing_device_scrolls_and_turns_as_configured() {
    let c = parse(
        "[input.pointer]\nleft_handed = true\nmiddle_emulation = true\n\
         scroll_method = 'on-button-down'\nscroll_button = 0x113\nscroll_button_lock = true\n\
         rotation = 90\n\
         accel_profile = { custom = { motion = { step = 0.5, points = [0, 1.5] } } }",
    )
    .expect("a valid configuration");
    let mouse = DeviceInfo {
        pointer: true,
        ..DeviceInfo::new(DeviceId(1), "a mouse")
    };
    let motion = AccelCurve {
        step: 0.5,
        points: vec![0.0, 1.5],
    };
    assert_eq!(
        c.input.device_settings(&mouse),
        DeviceSettings {
            accel_profile: Some(AccelProfile::Custom(AccelCurves {
                motion,
                scroll: None,
            })),
            accel_speed: Some(0.0),
            natural_scroll: Some(false),
            left_handed: Some(true),
            middle_emulation: Some(true),
            scroll_method: Some(ScrollMethod::OnButtonDown),
            scroll_button: Some(0x113),
            scroll_button_lock: Some(true),
            rotation: Some(90),
            ..DeviceSettings::default()
        }
    );
}

#[test]
fn a_pointing_devices_mistakes_are_reported_at_their_keys() {
    for (value, path) in [
        ("scroll_method = 'edge'", "scroll_method"),
        ("scroll_button = 0x10f", "scroll_button"),
        ("scroll_button = 'middle'", "scroll_button"),
        ("rotation = 360", "rotation"),
        ("rotation = -90", "rotation"),
        ("finger_drag = 'disabled'", "finger_drag"),
        ("accel_profile = { custom = {} }", "accel_profile.custom"),
        (
            "accel_profile = { custom = { motion = { step = 0, points = [0, 1] } } }",
            "accel_profile",
        ),
        (
            "accel_profile = { custom = { motion = { step = 1, points = [0] } } }",
            "accel_profile",
        ),
        (
            "accel_profile = { custom = { motion = { step = 1, points = [0, nan] } } }",
            "accel_profile",
        ),
    ] {
        let found = problem_paths(&format!("[input.pointer]\n{value}"));
        assert!(
            found
                .iter()
                .all(|found| found.starts_with(&format!("input.pointer.{path}")))
                && !found.is_empty(),
            "{value}: {found:?}"
        );
    }
}

/// One invalid value per configuration, and the key path it is reported at.
#[test]
fn each_problem_is_reported_at_its_key_path() {
    let cases: &[(&str, &str)] = &[
        // Unknown keys and sections, and values of the wrong type.
        ("unknown = 1", "unknown"),
        ("[outputs]\nscale = 1.5", "outputs.scale"),
        ("outputs = 60", "outputs"),
        ("power = 3", "power"),
        ("[power]\nsleep = true", "power.sleep"),
        ("[input.mouse]\nspeed = 1", "input.mouse"),
        ("[input]\nkeyboard = \"jp\"", "input.keyboard"),
        // input.keyboard
        ("[input.keyboard]\nlayout = 3", "input.keyboard.layout"),
        (
            "[input.keyboard]\nlayout = \"j\\u0000p\"",
            "input.keyboard.layout",
        ),
        (
            "[input.keyboard]\nlayout = \"no-such-layout\"",
            "input.keyboard",
        ),
        ("[input.keyboard]\nrepeat = 400", "input.keyboard.repeat"),
        (
            "[input.keyboard]\nrepeat = { delay_ms = 0, rate_hz = 40 }",
            "input.keyboard.repeat.delay_ms",
        ),
        (
            "[input.keyboard]\nrepeat = { delay_ms = 10001, rate_hz = 40 }",
            "input.keyboard.repeat.delay_ms",
        ),
        (
            "[input.keyboard]\nrepeat = { delay_ms = 400, rate_hz = 1001 }",
            "input.keyboard.repeat.rate_hz",
        ),
        (
            "[input.keyboard]\nrepeat = { delay_ms = 400, rate_hz = -1 }",
            "input.keyboard.repeat.rate_hz",
        ),
        (
            "[input.keyboard]\nrepeat = { delay = 400 }",
            "input.keyboard.repeat.delay",
        ),
        // input.pointer
        (
            "[input.pointer]\naccel_profile = \"fast\"",
            "input.pointer.accel_profile",
        ),
        (
            "[input.pointer]\naccel_speed = 1.5",
            "input.pointer.accel_speed",
        ),
        (
            "[input.pointer]\naccel_speed = nan",
            "input.pointer.accel_speed",
        ),
        (
            "[input.pointer]\nnatural_scroll = \"yes\"",
            "input.pointer.natural_scroll",
        ),
        ("[input.pointer]\ntap = true", "input.pointer.tap"),
        // input.touchpad
        (
            "[input.touchpad]\naccel_profile = \"fast\"",
            "input.touchpad.accel_profile",
        ),
        (
            "[input.touchpad]\naccel_speed = -1.5",
            "input.touchpad.accel_speed",
        ),
        (
            "[input.touchpad]\nnatural_scroll = 1",
            "input.touchpad.natural_scroll",
        ),
        ("[input.touchpad]\ntap = \"on\"", "input.touchpad.tap"),
        ("[input.touchpad]\ndrag = true", "input.touchpad.drag"),
        // bindings
        ("[bindings]\nmod = \"hyper\"", "bindings.mod"),
        (
            "[bindings]\n\"Mod+Nope\" = \"exit\"",
            "bindings.\"Mod+Nope\"",
        ),
        ("[bindings]\n\"Hyper+Q\" = \"exit\"", "bindings.\"Hyper+Q\""),
        (
            "[bindings]\n\"Mod+Shift\" = \"exit\"",
            "bindings.\"Mod+Shift\"",
        ),
        (
            "[bindings]\n\"Mod+code:3\" = \"exit\"",
            "bindings.\"Mod+code:3\"",
        ),
        (
            "[bindings]\n\"Mod+Return\" = \"explode\"",
            "bindings.\"Mod+Return\"",
        ),
        ("[bindings]\n\"Mod+Return\" = 1", "bindings.\"Mod+Return\""),
        (
            "[bindings]\n\"Mod+Return\" = { spawn = [] }",
            "bindings.\"Mod+Return\".spawn",
        ),
        (
            "[bindings]\n\"Mod+Return\" = { spawn = [\"\"] }",
            "bindings.\"Mod+Return\".spawn",
        ),
        (
            "[bindings]\n\"Mod+Return\" = { spawn = \"foot\" }",
            "bindings.\"Mod+Return\".spawn",
        ),
        (
            "[bindings]\n\"Mod+Return\" = { spawn = [\"foot\", 1] }",
            "bindings.\"Mod+Return\".spawn",
        ),
        (
            "[bindings]\n\"Mod+Return\" = { spawn = [\"foot\"], vt = 2 }",
            "bindings.\"Mod+Return\"",
        ),
        (
            "[bindings]\n\"Mod+Return\" = { repeat = true }",
            "bindings.\"Mod+Return\"",
        ),
        (
            "[bindings]\n\"Mod+Return\" = { spawn = [\"foot\"], sticky = true }",
            "bindings.\"Mod+Return\".sticky",
        ),
        (
            "[bindings]\n\"Mod+Return\" = { spawn = [\"foot\"], repeat = 1 }",
            "bindings.\"Mod+Return\".repeat",
        ),
        (
            "[bindings]\n\"Mod+F2\" = { vt = 0 }",
            "bindings.\"Mod+F2\".vt",
        ),
        (
            "[bindings]\n\"Mod+F2\" = { vt = 64 }",
            "bindings.\"Mod+F2\".vt",
        ),
        (
            "[bindings]\n\"Mod+F2\" = { action = \"lock\" }",
            "bindings.\"Mod+F2\".action",
        ),
        (
            "[bindings]\n\"Mod+Shift+E\" = { action = \"exit\", when_locked = true }",
            "bindings.\"Mod+Shift+E\".when_locked",
        ),
        (
            "[bindings]\n\"Mod+Shift+E\" = { action = \"exit\", repeat = true }",
            "bindings.\"Mod+Shift+E\".repeat",
        ),
        // Refused by the binding table: the emergency combinations, the input method's
        // keys unless flagged.
        (
            "[bindings]\n\"Mod+Ctrl+Shift+P\" = \"exit\"",
            "bindings.\"Mod+Ctrl+Shift+P\"",
        ),
        (
            "[bindings]\n\"Ctrl+Alt+F3\" = { spawn = [\"foot\"] }",
            "bindings.\"Ctrl+Alt+F3\"",
        ),
        (
            "[bindings]\nHenkan = { spawn = [\"foot\"] }",
            "bindings.Henkan",
        ),
        // startup
        ("startup = 1", "startup"),
        ("startup = [1]", "startup[0]"),
        ("[[startup]]\nrestart = \"never\"", "startup[0].command"),
        (
            "[[startup]]\ncommand = [\"waybar\"]\nrestart = \"always\"",
            "startup[0].restart",
        ),
        (
            "[[startup]]\ncommand = [\"waybar\"]\n[[startup]]\ncommand = []",
            "startup[1].command",
        ),
        (
            "[[startup]]\ncommand = [\"waybar\"]\ndelay = 1",
            "startup[0].delay",
        ),
        // cursor, decoration, xwayland, ime, policy, selection, power, session
        ("[cursor]\nsize = 0", "cursor.size"),
        ("[cursor]\nsize = 257", "cursor.size"),
        ("[cursor]\ntheme = \"\"", "cursor.theme"),
        ("[cursor]\ntheme = \"../themes/x\"", "cursor.theme"),
        ("[cursor]\nplane = 1", "cursor.plane"),
        ("scanout = true", "scanout"),
        ("[scanout]\ndirect = \"no\"", "scanout.direct"),
        ("[scanout]\noverlay = 0", "scanout.overlay"),
        ("[scanout]\nprimary = false", "scanout.primary"),
        ("[decoration]\npreferred = \"none\"", "decoration.preferred"),
        ("[decoration]\nforce = \"server\"", "decoration.force"),
        (
            "[xwayland]\ncommand = \"xwayland-satellite\"",
            "xwayland.command",
        ),
        ("[xwayland]\nenabled = 1", "xwayland.enabled"),
        ("[ime]\nenabled = \"yes\"", "ime.enabled"),
        ("[ime]\ncommand = [\"fcitx5\", \"a\\u0000\"]", "ime.command"),
        ("[policy]\nhost = []", "policy.host"),
        ("[policy]\nsource = \"elsewhere\"", "policy.source"),
        ("[policy]\nsource = \"/home/u/policy\"", "policy.source"),
        ("[policy]\npath = ''", "policy.path"),
        ("[policy]\npath = \" \\t\\u3000\"", "policy.path"),
        ("[policy]\npath = \"a\\u0000b\"", "policy.path"),
        ("[policy]\npath = 123", "policy.path"),
        ("[policy]\nwatch = 1", "policy.watch"),
        ("[policy]\nnotify = \"yes\"", "policy.notify"),
        ("[selection]\nclipboard = true", "selection.clipboard"),
        ("[power]\ndpms_timeout = 86401", "power.dpms_timeout"),
        ("[power]\ndpms_timeout = -1", "power.dpms_timeout"),
        ("[power]\ndpms_timeout = 2.5", "power.dpms_timeout"),
        ("[power]\nwake_on_input = 0", "power.wake_on_input"),
        ("[power]\nlogind = 1", "power.logind"),
        (
            "[session]\nimport_environment = 1",
            "session.import_environment",
        ),
    ];
    for &(text, path) in cases {
        let paths = problem_paths(text);
        assert_eq!(
            paths,
            BTreeSet::from([path.to_owned()]),
            "the problems of {text:?}"
        );
    }
}

/// H5: `[policy] source` is one of the three words, each its own kind of policy.
#[test]
fn the_policy_source_is_one_of_three() {
    for (word, source) in [
        ("policy", PolicySource::Directory),
        ("builtin", PolicySource::Builtin),
        ("none", PolicySource::Off),
    ] {
        let c = parse(&format!("[policy]\nsource = \"{word}\"")).expect(word);
        assert_eq!(c.policy.source, Some(source), "{word}");
    }
}

#[test]
fn policy_path_preserves_literal_directory_names() {
    for path in ["policy", "../my policy", "/srv/policy", " ~/$HOME "] {
        let text = format!("[policy]\npath = '{path}'");
        let config = parse(&text).expect("valid policy path");
        assert_eq!(config.policy.path.as_deref(), Some(path));
        assert_eq!(config.policy.source, None);
    }
}

#[test]
fn the_same_keys_bound_twice_are_reported_once() {
    let paths = problem_paths("[bindings]\n\"Mod+Q\" = \"exit\"\n\"Super+q\" = \"reload-config\"");
    assert_eq!(paths.len(), 1, "{paths:?}");
    let path = paths.first().expect("one problem");
    assert!(
        path == "bindings.\"Mod+Q\"" || path == "bindings.\"Super+q\"",
        "{path}"
    );

    let paths = problem_paths("[bindings]\n\"Mod+Q\" = \"none\"\n\"Super+q\" = \"exit\"");
    assert_eq!(paths.len(), 1, "an unbinding holds its keys too: {paths:?}");
}

#[test]
fn every_problem_of_a_file_is_reported() {
    let paths = problem_paths(
        r#"
        typo = true
        [input.keyboard]
        layout = 1
        repeat = { delay_ms = 0, rate_hz = 5000 }
        [bindings]
        mod = "meta"
        "Mod+Nope" = "exit"
        "Mod+Return" = { spawn = [] }
        [[startup]]
        restart = "sometimes"
        [cursor]
        size = 9999
        theme = 3
        [power]
        dpms_timeout = -5
        extra = 1
        "#,
    );
    let expected: BTreeSet<String> = [
        "typo",
        "input.keyboard.layout",
        "input.keyboard.repeat.delay_ms",
        "input.keyboard.repeat.rate_hz",
        "bindings.mod",
        "bindings.\"Mod+Nope\"",
        "bindings.\"Mod+Return\".spawn",
        "startup[0].command",
        "startup[0].restart",
        "cursor.size",
        "cursor.theme",
        "power.dpms_timeout",
        "power.extra",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(paths, expected);
}

#[test]
fn a_problem_says_what_is_wrong() {
    let Err(error) = parse("[power]\ndpms_timeout = 90000\n[cursor]\ntheme = 3") else {
        panic!("an invalid configuration");
    };
    let lines = error.lines();
    assert_eq!(
        lines,
        [
            "cursor.theme: expected a string, found an integer",
            "power.dpms_timeout: 90000 is out of range (0 to 86400)",
        ]
    );
    assert_eq!(
        error.to_string(),
        "2 problems: cursor.theme: expected a string, found an integer; \
         power.dpms_timeout: 90000 is out of range (0 to 86400)"
    );
}

#[test]
fn a_syntax_error_has_its_line_and_column() {
    let Err(error) = parse("[power]\ndpms_timeout = = 3\n") else {
        panic!("not TOML");
    };
    let ConfigError::Syntax { line, column, .. } = error else {
        panic!("{error:?}");
    };
    assert_eq!((line, column), (2, 16));
    assert_eq!(error.lines().len(), 1);
    assert!(
        error.to_string().starts_with("line 2, column 16: "),
        "{error}"
    );

    for text in [
        "[power",
        "a = \"open",
        "a = 1\na = 2",
        "[[startup]]\n[startup]",
    ] {
        assert!(
            matches!(parse(text), Err(ConfigError::Syntax { .. })),
            "{text:?}"
        );
    }
}

/// m4-plan 4.6 and E1–E4: `[animations]` is Wayfire's values in the user's configuration by
/// default; each key takes "none" (at once) or a table.
#[test]
fn the_animations_are_wayfires_by_default_and_each_may_be_none_or_another() {
    use super::{AnimationEffect, AnimationsConfig, Easing, Timing, WindowAnimation};
    let timing = |ms, curve| Timing {
        duration: Duration::from_millis(ms),
        curve,
    };
    let defaults = Config::default().animations;
    assert_eq!(
        defaults.open,
        Some(WindowAnimation {
            effect: AnimationEffect::Zoom,
            timing: timing(400, Easing::Circle)
        })
    );
    assert_eq!(
        defaults.close.map(|a| (a.effect, a.timing)),
        Some((AnimationEffect::Zap, timing(250, Easing::Linear)))
    );
    assert_eq!(
        defaults.minimize.map(|a| (a.effect, a.timing)),
        Some((AnimationEffect::Squeezimize, timing(500, Easing::Sigmoid)))
    );
    assert_eq!(
        defaults.group_switch.map(|a| (a.effect, a.timing)),
        Some((AnimationEffect::Slide, timing(300, Easing::Circle)))
    );
    assert_eq!(defaults.layer_fade, Some(timing(250, Easing::Circle)));
    assert_eq!(defaults.startup, Some(timing(600, Easing::Linear)));

    let read = parse(
        "[animations]\n\
         open = \"none\"\n\
         close = { effect = \"fade\", duration_ms = 150, curve = \"sigmoid\" }\n\
         startup = \"none\"\n\
         layer_fade = { duration_ms = 0, curve = \"linear\" }\n",
    )
    .expect("a configuration")
    .animations;
    assert_eq!(
        read,
        AnimationsConfig {
            open: None,
            close: Some(WindowAnimation {
                effect: AnimationEffect::Fade,
                timing: timing(150, Easing::Sigmoid)
            }),
            startup: None,
            layer_fade: Some(timing(0, Easing::Linear)),
            ..AnimationsConfig::default()
        }
    );
}

/// Each problem of `[animations]` at its key path.
#[test]
fn the_animations_problems_are_reported_at_their_keys() {
    let text = "[animations]\n\
        open = { effect = \"zap\", duration_ms = 400, curve = \"circle\" }\n\
        close = { effect = \"zap\", duration_ms = 10001, curve = \"circle\" }\n\
        minimize = { effect = \"zoom\", curve = \"bounce\" }\n\
        group_switch = \"slide\"\n\
        startup = { duration_ms = 600, curve = \"linear\", effect = \"fade\" }\n";
    assert_eq!(
        problem_paths(text),
        BTreeSet::from(
            [
                "animations.open.effect",
                "animations.close.duration_ms",
                "animations.minimize.duration_ms",
                "animations.minimize.curve",
                "animations.group_switch",
                "animations.startup.effect",
            ]
            .map(str::to_owned)
        )
    );
}

/// `[vrr]` (m5a-plan V3): the rules in the file's order, each for the windows all of whose
/// patterns match, and the cursor's longest wait.
#[test]
fn the_vrr_rules_are_read_in_order() {
    use super::{NamePattern, RuleVrr, VrrRule};
    let config = parse(
        r#"
[vrr]
cursor_max_interval_ms = 20

[[vrr.rule]]
app_id = "mpv"
vrr = "off"

[[vrr.rule]]
title = "*Steam*"
app_id = "steam_app_*"
vrr = "on"
"#,
    )
    .expect("a configuration");
    assert_eq!(
        config.vrr.rules,
        [
            VrrRule {
                app_id: Some(NamePattern::new("mpv")),
                title: None,
                vrr: RuleVrr::Off,
            },
            VrrRule {
                app_id: Some(NamePattern::new("steam_app_*")),
                title: Some(NamePattern::new("*Steam*")),
                vrr: RuleVrr::On,
            },
        ]
    );
    assert_eq!(
        config.vrr.cursor_max_interval,
        Some(Duration::from_millis(20))
    );
    assert_eq!(config.vrr.rule_for("mpv", "a film"), Some(RuleVrr::Off));
    assert_eq!(
        config.vrr.rule_for("steam_app_42", "Steam game"),
        Some(RuleVrr::On)
    );
    assert_eq!(config.vrr.rule_for("steam_app_42", "a launcher"), None);
    assert_eq!(config.vrr.rule_for("foot", "mpv"), None);
    assert!(Config::default().vrr.rules.is_empty());
    assert_eq!(Config::default().vrr.cursor_max_interval, None);
    assert_eq!(
        Config::default().vrr.immediate,
        super::VrrImmediatePolicy::AboveCeiling
    );
}

#[test]
fn vrr_immediate_policy_reads_all_modes_and_rejects_unknown() {
    use super::VrrImmediatePolicy;

    assert_eq!(
        Config::default().vrr.immediate,
        VrrImmediatePolicy::AboveCeiling
    );
    for (name, expected) in [
        ("above-ceiling", VrrImmediatePolicy::AboveCeiling),
        ("always", VrrImmediatePolicy::Always),
        ("never", VrrImmediatePolicy::Never),
    ] {
        let config = parse(&format!("[vrr]\nimmediate = \"{name}\"\n")).expect("valid policy");
        assert_eq!(config.vrr.immediate, expected, "{name}");
    }
    assert_eq!(
        problem_paths("[vrr]\nimmediate = \"sometimes\"\n"),
        BTreeSet::from(["vrr.immediate".to_owned()])
    );
}

#[test]
fn tearing_overrides_are_disabled_by_default_and_for_an_empty_list() {
    for text in ["", "[vrr]", "[vrr]\nforce_tearing_for = []"] {
        let vrr = parse(text).unwrap().vrr;
        assert!(!vrr.has_tearing_overrides());
        assert!(!vrr.forces_tearing("osu!"));
    }
}

#[test]
fn tearing_overrides_match_any_whole_case_sensitive_app_id_pattern() {
    let vrr = parse("[vrr]\nforce_tearing_for = [\"osu!\", \"steam_app_*\"]")
        .unwrap()
        .vrr;
    assert!(vrr.has_tearing_overrides());
    assert!(vrr.forces_tearing("osu!"));
    assert!(vrr.forces_tearing("steam_app_42"));
    assert!(!vrr.forces_tearing("OSU!"));
    assert!(!vrr.forces_tearing("osu!lazer"));
    assert!(!vrr.forces_tearing("other_steam_app_42"));
}

#[test]
fn a_tearing_wildcard_requires_a_nonempty_app_id() {
    let vrr = parse("[vrr]\nforce_tearing_for = [\"*\"]").unwrap().vrr;
    assert!(vrr.forces_tearing("osu!"));
    assert!(!vrr.forces_tearing(""));
}

#[test]
fn invalid_tearing_patterns_are_reported_at_their_indices() {
    assert_eq!(
        problem_paths("[vrr]\nforce_tearing_for = [\"osu!\", \"\", \"a\\u0000b\"]"),
        BTreeSet::from([
            "vrr.force_tearing_for[1]".to_owned(),
            "vrr.force_tearing_for[2]".to_owned(),
        ])
    );
}

#[test]
fn the_vrr_problems_are_reported_at_their_keys() {
    let cases: [(&str, &[&str]); 6] = [
        ("[[vrr.rule]]\napp_id = \"mpv\"\n", &["vrr.rule[0].vrr"]),
        (
            "[[vrr.rule]]\napp_id = \"mpv\"\nvrr = \"sometimes\"\n",
            &["vrr.rule[0].vrr"],
        ),
        ("[[vrr.rule]]\nvrr = \"on\"\n", &["vrr.rule[0]"]),
        (
            "[[vrr.rule]]\napp_id = \"\"\nvrr = \"on\"\n",
            &["vrr.rule[0].app_id"],
        ),
        (
            "[[vrr.rule]]\ntitle = \"x\"\nvrr = \"on\"\nclass = \"y\"\n",
            &["vrr.rule[0].class"],
        ),
        (
            "[vrr]\ncursor_max_interval_ms = 0\n",
            &["vrr.cursor_max_interval_ms"],
        ),
    ];
    for (text, paths) in cases {
        let expected: BTreeSet<String> = paths.iter().map(|p| (*p).to_owned()).collect();
        assert_eq!(problem_paths(text), expected, "{text}");
    }
}

/// `[scheduler]` (m5a-plan T2; ADR-006's M5a addendum, 5): `predictive` turns the predictive
/// start of the renders on or off; on without the key.
#[test]
fn the_scheduler_is_predictive_unless_turned_off() {
    assert!(Config::default().scheduler.predictive);
    let config = parse("[scheduler]\npredictive = false\n").expect("a configuration");
    assert!(!config.scheduler.predictive);
    let config = parse("[scheduler]\npredictive = true\n").expect("a configuration");
    assert!(config.scheduler.predictive);
    assert_eq!(
        problem_paths("[scheduler]\npredictive = \"yes\"\n"),
        BTreeSet::from(["scheduler.predictive".to_owned()])
    );
    assert_eq!(
        problem_paths("[scheduler]\nmargin_ms = 1\n"),
        BTreeSet::from(["scheduler.margin_ms".to_owned()])
    );
}

/// `[bell]` (ADR-035): a ring flashes and starts nothing unless the user says so; the command
/// is checked as the other commands are.
#[test]
fn a_bell_flashes_and_starts_nothing_unless_told_to() {
    let bell = Config::default().bell;
    assert!(bell.visual);
    assert_eq!(bell.command, None);
    let config = parse("[bell]\nvisual = false\ncommand = [\"pw-play\", \"bell.oga\"]\n")
        .expect("a configuration");
    assert!(!config.bell.visual);
    assert_eq!(
        config.bell.command,
        Some(vec!["pw-play".to_owned(), "bell.oga".to_owned()])
    );
    assert!(
        parse("[bell]\ncommand = [\"true\"]\n")
            .expect("a configuration")
            .bell
            .visual
    );
    for (text, path) in [
        ("[bell]\nvisual = \"yes\"\n", "bell.visual"),
        ("[bell]\ncommand = []\n", "bell.command"),
        ("[bell]\ncommand = [\"\"]\n", "bell.command"),
        ("[bell]\ncommand = \"pw-play\"\n", "bell.command"),
        ("[bell]\nsound = true\n", "bell.sound"),
    ] {
        assert_eq!(
            problem_paths(text),
            BTreeSet::from([path.to_owned()]),
            "{text}"
        );
    }
}

/// `[capture]` (m6-plan 3 の 41, X5): `indicator` is `"badge"` (the default) or `"none"`;
/// another value or key is a problem at its path.
#[test]
fn the_capture_indicator_is_a_badge_unless_turned_off() {
    use super::IndicatorStyle;

    assert_eq!(Config::default().capture.indicator, IndicatorStyle::Badge);
    let config = parse("[capture]\nindicator = \"none\"\n").expect("a configuration");
    assert_eq!(config.capture.indicator, IndicatorStyle::None);
    let config = parse("[capture]\nindicator = \"badge\"\n").expect("a configuration");
    assert_eq!(config.capture.indicator, IndicatorStyle::Badge);
    for text in [
        "[capture]\nindicator = \"dot\"\n",
        "[capture]\nindicator = false\n",
    ] {
        assert_eq!(
            problem_paths(text),
            BTreeSet::from(["capture.indicator".to_owned()]),
            "{text}"
        );
    }
    assert_eq!(
        problem_paths("[capture]\nbadge = true\n"),
        BTreeSet::from(["capture.badge".to_owned()])
    );
}

/// `[capture] switchable_share` (ADR-051): on unless turned off, beside the other keys.
#[test]
fn the_switchable_share_is_offered_unless_turned_off() {
    assert!(Config::default().capture.switchable_share);
    assert!(parse("").expect("a configuration").capture.switchable_share);
    let config = parse("[capture]\nindicator = \"none\"\n").expect("a configuration");
    assert!(config.capture.switchable_share);
    let config = parse("[capture]\nswitchable_share = false\n").expect("a configuration");
    assert!(!config.capture.switchable_share);
    assert_eq!(
        problem_paths("[capture]\nswitchable_share = \"no\"\n"),
        BTreeSet::from(["capture.switchable_share".to_owned()])
    );
}

/// `[capture] virtual_monitor` (ADR-051): off unless turned on, beside the other keys.
#[test]
fn a_virtual_monitor_is_shared_only_if_turned_on() {
    assert!(!Config::default().capture.virtual_monitor);
    assert!(!parse("").expect("a configuration").capture.virtual_monitor);
    let config = parse("[capture]\nswitchable_share = true\n").expect("a configuration");
    assert!(!config.capture.virtual_monitor);
    let config = parse("[capture]\nvirtual_monitor = true\n").expect("a configuration");
    assert!(config.capture.virtual_monitor);
    assert_eq!(
        problem_paths("[capture]\nvirtual_monitor = \"yes\"\n"),
        BTreeSet::from(["capture.virtual_monitor".to_owned()])
    );
}

/// `[capture] window_decoration` (judgment-log 144.3): `"frame"` (the default) or `"none"`,
/// beside the other keys of the section; another value is a problem at its path, and a word
/// that is not one names the words.
#[test]
fn the_window_decoration_of_shares_is_the_frame_unless_set() {
    use super::{IndicatorStyle, PolicyCursorCapture, WindowDecorationCapture};

    assert_eq!(
        Config::default().capture.window_decoration,
        WindowDecorationCapture::Frame
    );
    for (word, value) in [
        ("frame", WindowDecorationCapture::Frame),
        ("none", WindowDecorationCapture::None),
    ] {
        let text = format!("[capture]\nwindow_decoration = \"{word}\"\n");
        let config = parse(&text).expect("a configuration");
        assert_eq!(config.capture.window_decoration, value, "{word}");
        assert_eq!(config.capture.indicator, IndicatorStyle::Badge, "{word}");
        assert_eq!(
            config.capture.policy_cursor,
            PolicyCursorCapture::Theme,
            "{word}"
        );
    }
    let config = parse(
        "[capture]\nindicator = \"none\"\npolicy_cursor = \"embed\"\nwindow_decoration = \"none\"\n",
    )
    .expect("the three keys");
    assert_eq!(config.capture.indicator, IndicatorStyle::None);
    assert_eq!(config.capture.policy_cursor, PolicyCursorCapture::Embed);
    assert_eq!(
        config.capture.window_decoration,
        WindowDecorationCapture::None
    );
    for (text, message) in [
        (
            "[capture]\nwindow_decoration = \"border\"\n",
            "\"border\" is not one of \"frame\", \"none\"",
        ),
        (
            "[capture]\nwindow_decoration = false\n",
            "expected a string, found a boolean",
        ),
        (
            "[capture]\nwindow_decoration = 1\n",
            "expected a string, found an integer",
        ),
    ] {
        match parse(text) {
            Err(ConfigError::Invalid(problems)) => {
                let [problem] = &problems[..] else {
                    panic!("{text:?}: {problems:?}");
                };
                assert_eq!(problem.path, "capture.window_decoration", "{text:?}");
                assert_eq!(problem.message, message, "{text:?}");
            }
            other => panic!("{text:?} gave {other:?}"),
        }
    }
}

/// `[capture] policy_cursor` (judgment-log 140): `"theme"` (the default), `"embed"` or
/// `"image"`; another value is a problem at its path, and a word that is not one names the
/// words.
#[test]
fn the_policy_cursor_of_captures_is_the_theme_unless_set() {
    use super::{IndicatorStyle, PolicyCursorCapture};

    assert_eq!(
        Config::default().capture.policy_cursor,
        PolicyCursorCapture::Theme
    );
    for (word, value) in [
        ("theme", PolicyCursorCapture::Theme),
        ("embed", PolicyCursorCapture::Embed),
        ("image", PolicyCursorCapture::Image),
    ] {
        let text = format!("[capture]\npolicy_cursor = \"{word}\"\n");
        let config = parse(&text).expect("a configuration");
        assert_eq!(config.capture.policy_cursor, value, "{word}");
        assert_eq!(config.capture.indicator, IndicatorStyle::Badge, "{word}");
    }
    let config =
        parse("[capture]\nindicator = \"none\"\npolicy_cursor = \"embed\"\n").expect("both keys");
    assert_eq!(config.capture.indicator, IndicatorStyle::None);
    assert_eq!(config.capture.policy_cursor, PolicyCursorCapture::Embed);
    for (text, message) in [
        (
            "[capture]\npolicy_cursor = \"picture\"\n",
            "\"picture\" is not one of \"theme\", \"embed\", \"image\"",
        ),
        (
            "[capture]\npolicy_cursor = \"dot\"\n",
            "\"dot\" is not one of \"theme\", \"embed\", \"image\"",
        ),
        (
            "[capture]\npolicy_cursor = false\n",
            "expected a string, found a boolean",
        ),
        (
            "[capture]\npolicy_cursor = 1\n",
            "expected a string, found an integer",
        ),
    ] {
        match parse(text) {
            Err(ConfigError::Invalid(problems)) => {
                let [problem] = &problems[..] else {
                    panic!("{text:?}: {problems:?}");
                };
                assert_eq!(problem.path, "capture.policy_cursor", "{text:?}");
                assert_eq!(problem.message, message, "{text:?}");
            }
            other => panic!("{text:?} gave {other:?}"),
        }
    }
}

/// `[ui]` (m6-plan 3 の 37): `font_sans`, `font_serif` and `font_mono` name the families the
/// generic names map to (none by default: fontconfig's choice); an empty name, one past 64 bytes, a NUL or
/// another key is a problem at its path.
#[test]
fn the_ui_fonts_name_the_generic_families() {
    let defaults = Config::default().ui.families();
    assert_eq!(defaults, koke_text::Families::default());
    let config = parse(
        "[ui]\nfont_sans = \"Inter\"\nfont_serif = \"Source Serif 4\"\nfont_mono = \"Iosevka\"\n",
    )
    .expect("a configuration");
    assert_eq!(
        config.ui.families(),
        koke_text::Families {
            sans_serif: Some("Inter".into()),
            serif: Some("Source Serif 4".into()),
            monospace: Some("Iosevka".into()),
        }
    );
    let config = parse("[ui]\nfont_sans = \"Inter\"\n").expect("a configuration");
    assert_eq!(config.ui.font_serif, None, "the others stay");
    let long = "x".repeat(65);
    for (text, path) in [
        ("[ui]\nfont_sans = \"\"\n".to_owned(), "ui.font_sans"),
        (format!("[ui]\nfont_serif = \"{long}\"\n"), "ui.font_serif"),
        (
            "[ui]\nfont_mono = \"a\\u0000b\"\n".to_owned(),
            "ui.font_mono",
        ),
        ("[ui]\nfont_mono = 3\n".to_owned(), "ui.font_mono"),
        ("[ui]\nfont = \"Inter\"\n".to_owned(), "ui.font"),
    ] {
        assert_eq!(
            problem_paths(&text),
            BTreeSet::from([path.to_owned()]),
            "{text}"
        );
    }
    assert!(parse(&format!("[ui]\nfont_sans = \"{}\"\n", "x".repeat(64))).is_ok());
}

#[test]
fn vrr_tuning_has_units_and_bounded_values() {
    let config=parse("[vrr]\nimmediate=\"never\"\nlimiter_headroom_hz=2.5\nlimiter_hysteresis_us=130\nlfc_max_repeats=4\nstability_min_dwell_ms=300").unwrap();
    assert_eq!(config.vrr.immediate, super::VrrImmediatePolicy::Never);
    let p = config.vrr.pacing;
    assert_eq!(p.limiter_headroom_mhz, 2500);
    assert_eq!(p.limiter_hysteresis.as_micros(), 130);
    assert_eq!(p.lfc_max_repeats, 4);
    assert_eq!(p.stability_min_dwell.as_millis(), 300);
    for (key, value) in [
        ("lfc_max_repeats", "5"),
        ("lfc_enter_frames", "0"),
        ("limiter_headroom_hz", "nan"),
        ("stability_min_dwell_ms", "0"),
    ] {
        assert_eq!(
            problem_paths(&format!("[vrr]\n{key}={value}")),
            BTreeSet::from([format!("vrr.{key}")])
        );
    }
}

#[test]
fn gesture_bindings_are_opt_in_and_unambiguous() {
    let key =
        "[[input.gestures.bindings]]\nfingers = 3\ngesture = 'swipe-left'\naction = 'next-group'\n";
    assert!(parse(key).is_ok());
    assert!(parse(&key.repeat(2)).is_err());
    assert!(parse(&key.replace("3", "2")).is_err());
    assert!(parse(&key.replace("swipe-left", "diagonal")).is_err());
    assert!(parse(&key.replace("swipe-left", "pinch-out")).is_ok());
    assert!(parse(&key.replace("swipe-left", "hold").replace("3", "2")).is_err());
    assert!(parse("[input.gestures]\nscroll_factor = nan").is_err());
    assert!(parse("[input.gestures]\ndistance = 0").is_err());
    assert!(parse("[input.gestures]\ninertia_ms = 1000").is_err());
}

#[test]
fn the_lease_section_lists_connectors() {
    assert!(Config::default().lease.connectors.is_empty());
    let config = parse("[lease]\nconnectors = [\"DP-3\", \"DP-4\"]").expect("a list");
    assert_eq!(config.lease.connectors, ["DP-3", "DP-4"]);
    assert!(parse("[lease]\nconnectors = \"DP-3\"").is_err());
    assert!(parse("[lease]\nconnector = [\"DP-3\"]").is_err());
}
