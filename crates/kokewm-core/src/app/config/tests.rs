// SPDX-License-Identifier: GPL-3.0-or-later
//! The configuration of the running app: start, reloads (by hand and through the watcher),
//! the bindings for the backend's Mod, and `--check-config`.

use std::fs;
use std::path::Path;
use std::time::Duration;

use calloop::EventLoop;
use koke_resource::census::Census;
use koke_time::Clock as _;
use smithay::reexports::wayland_server::Display;
use tracing::Level;

use super::{ConfigChanged, ConfigCheck, ConfigSource, ReloadError};
use crate::app::State;
use crate::app::clock::MonotonicClock;
use crate::app::supervisor::{RestartMode, StartupEntry};
use crate::config::{CONFIG_FILE, Config, ModContext};
use crate::input::binding::ModKey;
use crate::testkit::log_capture::capture;

/// A state on a display of its own (kept alive with it).
struct Running {
    _display: Display<State>,
    state: State,
    reloads: usize,
}

fn running() -> Running {
    let display = Display::<State>::new().expect("a display");
    let state = State::new(&display.handle(), Census::default());
    Running {
        _display: display,
        state,
        reloads: 0,
    }
}

/// Saves `text` as editors do: a new file renamed over the old one.
fn save(dir: &Path, text: &str) {
    let temp = dir.join(".config.toml.swp");
    fs::write(&temp, text).expect("written");
    fs::rename(&temp, dir.join(CONFIG_FILE)).expect("renamed");
}

fn cursor_size(size: u32) -> String {
    format!("[cursor]\nsize = {size}\n")
}

#[test]
fn without_a_configuration_the_defaults_apply_quietly() {
    let dir = tempfile::tempdir().expect("a directory");
    for given in [
        None,
        Some(dir.path().to_owned()),
        Some(dir.path().join("absent")),
    ] {
        let mut app = running();
        let ((), log) = capture(|| app.state.start_config(given.clone(), ModContext::Tty));
        assert_eq!(app.state.config(), &Config::default(), "{given:?}");
        assert!(
            log.at_or_above(Level::WARN).is_empty(),
            "{given:?}: {log:?}"
        );
    }
}

#[test]
fn a_good_configuration_at_start_is_applied() {
    let dir = tempfile::tempdir().expect("a directory");
    save(dir.path(), &cursor_size(48));
    let mut app = running();
    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert_eq!(app.state.config().cursor.size, Some(48));
}

#[test]
fn a_bad_configuration_at_start_gives_the_defaults_and_a_warning_with_every_problem() {
    let dir = tempfile::tempdir().expect("a directory");
    save(
        dir.path(),
        "[cursor]\nsize = 0\n[power]\ndpms_timeout = -1\n",
    );
    let mut app = running();
    let ((), log) = capture(|| {
        app.state
            .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    });
    assert_eq!(app.state.config(), &Config::default());
    let warnings = log.at_or_above(Level::WARN);
    assert_eq!(warnings.len(), 1, "{log:?}");
    let error = warnings[0].field("error").expect("the problems");
    assert!(
        error.contains("cursor.size") && error.contains("power.dpms_timeout"),
        "{error}"
    );
}

#[test]
fn a_bad_reload_keeps_the_current_configuration() {
    let dir = tempfile::tempdir().expect("a directory");
    save(dir.path(), &cursor_size(32));
    let mut app = running();
    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    for bad in [
        "[cursor]\nsize = 1000\n",
        "[cursor\n",
        "[cursor]\nsize = 16\nunknown = true\n",
    ] {
        save(dir.path(), bad);
        let (result, log) = capture(|| app.state.reload_config());
        assert!(
            matches!(result, Err(ReloadError::Load(_))),
            "{bad:?}: {result:?}"
        );
        assert_eq!(app.state.config().cursor.size, Some(32), "{bad:?}");
        assert_eq!(log.at_or_above(Level::WARN).len(), 1, "{bad:?}: {log:?}");
    }

    fs::remove_file(dir.path().join(CONFIG_FILE)).expect("removed");
    let (result, log) = capture(|| app.state.reload_config());
    assert!(matches!(result, Err(ReloadError::Missing(_))), "{result:?}");
    assert_eq!(app.state.config().cursor.size, Some(32), "a missing file");
    assert_eq!(log.at_or_above(Level::WARN).len(), 1, "{log:?}");

    save(dir.path(), &cursor_size(64));
    app.state.reload_config().expect("a good configuration");
    assert_eq!(app.state.config().cursor.size, Some(64));
}

/// Judgment-log 140 (E9, a guard): a reload whose `[capture] policy_cursor` is no word of
/// it keeps the current one (a running share does not switch), with the warning that names
/// the key.
#[test]
fn a_bad_policy_cursor_on_a_reload_keeps_the_current_one() {
    use crate::config::PolicyCursorCapture;

    let dir = tempfile::tempdir().expect("a directory");
    save(dir.path(), "[capture]\npolicy_cursor = \"embed\"\n");
    let mut app = running();
    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert_eq!(
        app.state.config().capture.policy_cursor,
        PolicyCursorCapture::Embed
    );
    save(dir.path(), "[capture]\npolicy_cursor = \"foo\"\n");
    let (result, log) = capture(|| app.state.reload_config());
    assert!(matches!(result, Err(ReloadError::Load(_))), "{result:?}");
    assert_eq!(
        app.state.config().capture.policy_cursor,
        PolicyCursorCapture::Embed,
        "the current one stays"
    );
    let warnings = log.at_or_above(Level::WARN);
    assert_eq!(warnings.len(), 1, "{log:?}");
    let error = warnings[0].field("error").expect("the problem");
    assert!(error.contains("capture.policy_cursor"), "{error}");
}

/// Judgment-log 144.3: a reload takes `[capture] window_decoration` (an INFO line names the
/// new value; a running share follows at its next size change), and one whose value is no
/// word of it keeps the current one, with the warning that names the key.
#[test]
fn a_reload_takes_the_window_decoration_of_shares_and_keeps_it_on_a_bad_word() {
    use crate::config::WindowDecorationCapture;

    let dir = tempfile::tempdir().expect("a directory");
    let mut app = running();
    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert_eq!(
        app.state.config().capture.window_decoration,
        WindowDecorationCapture::Frame
    );
    save(dir.path(), "[capture]\nwindow_decoration = \"none\"\n");
    let (result, log) = capture(|| app.state.reload_config());
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        app.state.config().capture.window_decoration,
        WindowDecorationCapture::None
    );
    let told = log.lines("the window decoration in shares");
    assert_eq!(told.len(), 1, "{log:?}");
    assert_eq!(told[0].level, Level::INFO);
    assert_eq!(told[0].field("window_decoration"), Some("None"));
    assert_eq!(told[0].field("by"), Some("configuration"));

    save(dir.path(), "[capture]\nwindow_decoration = \"border\"\n");
    let (result, log) = capture(|| app.state.reload_config());
    assert!(matches!(result, Err(ReloadError::Load(_))), "{result:?}");
    assert_eq!(
        app.state.config().capture.window_decoration,
        WindowDecorationCapture::None,
        "the current one stays"
    );
    let warnings = log.at_or_above(Level::WARN);
    assert_eq!(warnings.len(), 1, "{log:?}");
    let error = warnings[0].field("error").expect("the problem");
    assert!(error.contains("capture.window_decoration"), "{error}");
}

#[test]
fn a_reload_without_a_directory_changes_nothing() {
    let mut app = running();
    app.state.start_config(None, ModContext::Tty);
    assert!(matches!(
        app.state.reload_config(),
        Err(ReloadError::NoDirectory)
    ));
    assert_eq!(app.state.config(), &Config::default());
}

/// m2-plan O2b: every reload of a configuration directory asks for its `outputs.toml` once
/// (whether `config.toml` is usable, missing or bad); the start and a session without a
/// directory do not.
#[test]
fn a_reload_asks_for_the_outputs_once() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut app = running();
    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert!(!app.state.take_outputs_reload(), "not at the start");

    let _ = app.state.reload_config();
    assert!(app.state.take_outputs_reload(), "without config.toml");
    assert!(!app.state.take_outputs_reload(), "once");
    save(dir.path(), "[cursor\n");
    let _ = app.state.reload_config();
    assert!(app.state.take_outputs_reload(), "with a bad config.toml");
    save(dir.path(), &cursor_size(32));
    app.state.reload_config().expect("a good configuration");
    assert!(app.state.take_outputs_reload(), "with a good one");

    let mut without = running();
    without.state.start_config(None, ModContext::Tty);
    let _ = without.state.reload_config();
    assert!(!without.state.take_outputs_reload());
}

#[test]
fn the_bindings_are_declared_with_the_backends_mod_and_follow_reloads() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut app = running();
    assert_eq!(
        app.state.config_bindings().table.mod_key(),
        ModKey::Super,
        "before the start: the defaults on the TTY"
    );

    save(dir.path(), "[bindings]\n\"Alt+Tab\" = \"exit\"\n");
    let ((), log) = capture(|| {
        app.state.start_config(
            Some(dir.path().to_owned()),
            ModContext::Nested {
                host_mod: ModKey::Alt,
            },
        );
    });
    let bindings = app.state.config_bindings();
    assert_eq!(bindings.table.mod_key(), ModKey::Alt);
    assert_eq!(bindings.refused.len(), 1, "the host keeps Alt+Tab");
    // The policy's Alt+Mod+F cannot be bound with Alt as Mod: its own warning.
    let warnings: Vec<_> = log
        .at_or_above(Level::WARN)
        .into_iter()
        .filter(|w| w.message == "a configured binding is not declared")
        .collect();
    assert_eq!(warnings.len(), 1, "{log:?}");
    assert_eq!(warnings[0].field("keys"), Some("Alt+Tab"));

    save(dir.path(), "[bindings]\nmod = \"super\"\n");
    app.state.reload_config().expect("a good configuration");
    let bindings = app.state.config_bindings();
    assert_eq!(bindings.table.mod_key(), ModKey::Super);
    assert!(bindings.refused.is_empty());
}

#[test]
fn the_startup_commands_are_the_supervisors_entries() {
    let dir = tempfile::tempdir().expect("a directory");
    save(
        dir.path(),
        "[[startup]]\ncommand = [\"mako\"]\n\
         [[startup]]\ncommand = [\"waybar\", \"-c\", \"bar\"]\nrestart = \"on-failure\"\n",
    );
    let mut app = running();
    assert_eq!(
        app.state.startup_entries(),
        [],
        "the defaults start nothing"
    );

    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);

    assert_eq!(
        app.state.startup_entries(),
        [
            StartupEntry {
                argv: vec!["mako".into()],
                restart: RestartMode::Never,
            },
            StartupEntry {
                argv: vec!["waybar".into(), "-c".into(), "bar".into()],
                restart: RestartMode::Eager,
            },
        ]
    );
}

/// Runs the loop until `data` saw `reloads` reloads, for at most `limit`.
fn dispatch_until(
    event_loop: &mut EventLoop<'static, Running>,
    data: &mut Running,
    reloads: usize,
    limit: Duration,
) {
    let end = MonotonicClock
        .now()
        .checked_add(limit)
        .expect("no overflow");
    while data.reloads < reloads {
        let left = end.saturating_duration_since(MonotonicClock.now());
        assert!(!left.is_zero(), "{} reloads of {reloads}", data.reloads);
        event_loop.dispatch(Some(left), data).expect("a dispatch");
    }
}

fn watch(dir: &Path, quiet: Duration) -> (EventLoop<'static, Running>, Running) {
    let event_loop: EventLoop<'static, Running> = EventLoop::try_new().expect("a loop");
    let mut data = running();
    data.state
        .start_config(Some(dir.to_owned()), ModContext::Tty);
    let source = ConfigSource::new(dir, quiet).expect("a watch");
    event_loop
        .handle()
        .insert_source(source, |ConfigChanged, (), data: &mut Running| {
            data.reloads += 1;
            let _ = data.state.reload_config();
        })
        .expect("inserted");
    (event_loop, data)
}

#[test]
fn a_hundred_saves_are_a_hundred_reloads_and_a_bad_one_keeps_the_last_good() {
    let dir = tempfile::tempdir().expect("a directory");
    save(dir.path(), &cursor_size(8));
    let (mut event_loop, mut data) = watch(dir.path(), Duration::from_millis(2));
    let mut good = 8;
    for i in 1..=100 {
        if i % 3 == 0 {
            save(dir.path(), "[cursor]\nsize = \"large\"\n");
        } else {
            good = 8 + i;
            save(dir.path(), &cursor_size(good));
        }
        dispatch_until(
            &mut event_loop,
            &mut data,
            i as usize,
            Duration::from_secs(5),
        );
        assert_eq!(data.state.config().cursor.size, Some(good), "save {i}");
    }
    assert_eq!(data.reloads, 100);
}

#[test]
fn a_burst_of_writes_is_one_reload_after_the_quiet_time() {
    let dir = tempfile::tempdir().expect("a directory");
    let (mut event_loop, mut data) = watch(dir.path(), Duration::from_millis(50));
    let start = MonotonicClock.now();
    for size in 10..20 {
        fs::write(dir.path().join(CONFIG_FILE), cursor_size(size)).expect("written");
    }
    dispatch_until(&mut event_loop, &mut data, 1, Duration::from_secs(5));
    assert!(
        MonotonicClock.now().saturating_duration_since(start) >= Duration::from_millis(50),
        "after the quiet time"
    );
    assert_eq!(data.state.config().cursor.size, Some(19));
    event_loop
        .dispatch(Some(Duration::from_millis(150)), &mut data)
        .expect("a dispatch");
    assert_eq!(data.reloads, 1, "one reload for the burst");
}

#[test]
fn a_new_link_target_is_reloaded() {
    let root = tempfile::tempdir().expect("a directory");
    let (config, dotfiles) = (root.path().join("config"), root.path().join("dotfiles"));
    fs::create_dir(&config).expect("a directory");
    fs::create_dir(&dotfiles).expect("a directory");
    let (first, second) = (dotfiles.join("a.toml"), dotfiles.join("b.toml"));
    fs::write(&first, cursor_size(16)).expect("written");
    fs::write(&second, cursor_size(32)).expect("written");
    std::os::unix::fs::symlink(&first, config.join(CONFIG_FILE)).expect("a link");
    let (mut event_loop, mut data) = watch(&config, Duration::from_millis(2));
    assert_eq!(data.state.config().cursor.size, Some(16));

    let temp = config.join("config.toml.new");
    std::os::unix::fs::symlink(&second, &temp).expect("a link");
    fs::rename(&temp, config.join(CONFIG_FILE)).expect("renamed");
    dispatch_until(&mut event_loop, &mut data, 1, Duration::from_secs(5));
    assert_eq!(data.state.config().cursor.size, Some(32));

    fs::write(&second, cursor_size(48)).expect("written");
    dispatch_until(&mut event_loop, &mut data, 2, Duration::from_secs(5));
    assert_eq!(
        data.state.config().cursor.size,
        Some(48),
        "the new target is watched"
    );
}

/// B5-09: the configuration directory renamed away and made again at its path (a dotfile
/// manager's switch) is read there, and its saves are reloaded from then on.
#[test]
fn a_configuration_directory_made_again_is_reloaded() {
    let root = tempfile::tempdir().expect("a directory");
    let config = root.path().join("config");
    fs::create_dir(&config).expect("a directory");
    save(&config, &cursor_size(8));
    let (mut event_loop, mut data) = watch(&config, Duration::from_millis(2));
    assert_eq!(data.state.config().cursor.size, Some(8));

    fs::rename(&config, root.path().join("config.old")).expect("renamed");
    fs::create_dir(&config).expect("a directory");
    save(&config, &cursor_size(12));
    dispatch_until(&mut event_loop, &mut data, 1, Duration::from_secs(5));
    let end = MonotonicClock
        .now()
        .checked_add(Duration::from_secs(5))
        .expect("no overflow");
    while data.state.config().cursor.size != Some(12) && MonotonicClock.now() < end {
        event_loop
            .dispatch(Some(Duration::from_millis(10)), &mut data)
            .expect("a dispatch");
    }
    assert_eq!(data.state.config().cursor.size, Some(12));

    let reloads = data.reloads;
    save(&config, &cursor_size(16));
    dispatch_until(
        &mut event_loop,
        &mut data,
        reloads + 1,
        Duration::from_secs(5),
    );
    assert_eq!(
        data.state.config().cursor.size,
        Some(16),
        "the new directory is watched"
    );
}

/// `--check-config` on `dir`: the exit code and what it wrote to stdout and stderr.
fn check(dir: &Path) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = ConfigCheck::new(Some(dir.to_owned())).run(&mut out, &mut err);
    let text = |bytes| String::from_utf8(bytes).expect("UTF-8");
    (code, text(out), text(err))
}

#[test]
fn check_config_exits_0_for_a_usable_configuration_and_1_with_every_problem() {
    let dir = tempfile::tempdir().expect("a directory");
    let (code, out, err) = check(dir.path());
    assert_eq!(code, 0, "no file: the defaults");
    assert!(
        out.contains("defaults") && err.is_empty(),
        "{out:?} {err:?}"
    );

    save(dir.path(), &cursor_size(32));
    let (code, out, err) = check(dir.path());
    assert_eq!(code, 0);
    assert!(out.contains("ok") && err.is_empty(), "{out:?} {err:?}");

    save(
        dir.path(),
        "[cursor]\nsize = 0\n[bindings]\n\"Mod+Nope\" = \"exit\"\n",
    );
    let (code, out, err) = check(dir.path());
    assert_eq!(code, 1);
    assert!(out.is_empty(), "{out:?}");
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 2, "{err}");
    assert!(
        lines[0].ends_with("bindings.\"Mod+Nope\": unknown key \"Nope\""),
        "{err}"
    );
    assert!(
        lines[1].ends_with("cursor.size: 0 is out of range (8 to 256)"),
        "{err}"
    );

    save(dir.path(), "[cursor\n");
    let (code, _, err) = check(dir.path());
    assert_eq!(code, 1);
    assert_eq!(err.lines().count(), 1, "{err}");

    fs::remove_file(dir.path().join(CONFIG_FILE)).expect("removed");
    fs::create_dir(dir.path().join(CONFIG_FILE)).expect("a directory in its place");
    let (code, _, err) = check(dir.path());
    assert_eq!(code, 1, "unreadable");
    assert!(err.contains("cannot read"), "{err}");
}

/// `[capture] policy_cursor` (judgment-log 140): a word it does not take is one line that
/// names the key and its words, so that a typo shows before the next start would leave the
/// whole file for the built-in defaults; a word it takes is ok.
#[test]
fn check_config_names_the_words_the_policy_cursor_takes() {
    let dir = tempfile::tempdir().expect("a directory");
    save(dir.path(), "[capture]\npolicy_cursor = \"foo\"\n");
    let (code, out, err) = check(dir.path());
    assert_eq!(code, 1);
    assert!(out.is_empty(), "{out:?}");
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "{err}");
    assert!(
        lines[0].ends_with(
            "capture.policy_cursor: \"foo\" is not one of \"theme\", \"embed\", \"image\""
        ),
        "{err}"
    );

    for word in ["embed", "image"] {
        save(
            dir.path(),
            &format!("[capture]\npolicy_cursor = \"{word}\"\n"),
        );
        let (code, out, err) = check(dir.path());
        assert_eq!(code, 0, "{word}");
        assert!(
            out.contains("ok") && err.is_empty(),
            "{word}: {out:?} {err:?}"
        );
    }
}

/// `--check-config` also reads the directory's `outputs.toml`, which the TTY mode would
/// otherwise leave for its defaults (a WARN): one there is checked as the session reads it,
/// none is no problem.
#[test]
fn check_config_also_checks_the_outputs_toml_beside_it() {
    let dir = tempfile::tempdir().expect("a directory");
    save(dir.path(), &cursor_size(32));
    let outputs = dir.path().join("outputs.toml");
    fs::write(
        &outputs,
        "[[output]]\nmatch = { connector = \"DP-2\" }\nmode = \"3840x2160@144\"\nscale = 1.5\n",
    )
    .expect("written");
    let (code, out, err) = check(dir.path());
    assert_eq!(code, 0, "{out:?} {err:?}");
    assert!(err.is_empty(), "{err:?}");
    assert!(
        out.lines()
            .any(|l| l == format!("kokewm: {}: ok", outputs.display())),
        "{out:?}"
    );

    fs::write(&outputs, "[[output]]\nmatch = {}\nscale = 0.1\n").expect("written");
    let (code, out, err) = check(dir.path());
    assert_eq!(code, 1, "{out:?} {err:?}");
    assert!(
        err.lines().any(|l| l.contains("outputs.toml")),
        "the problem names the file: {err:?}"
    );
    assert!(
        out.lines()
            .any(|l| l.ends_with(&format!("{CONFIG_FILE}: ok"))),
        "config.toml is still usable: {out:?}"
    );

    fs::remove_file(&outputs).expect("removed");
    save(dir.path(), "[cursor]\nsize = 0\n");
    fs::write(&outputs, "[[output]]\nmatch = { connector = \"DP-2\" }\n").expect("written");
    let (code, _, err) = check(dir.path());
    assert_eq!(code, 1, "config.toml's problem: {err:?}");
}

#[test]
fn reload_errors_say_what_stays() {
    let dir = tempfile::tempdir().expect("a directory");
    let missing = ReloadError::Missing(dir.path().join(CONFIG_FILE));
    assert!(missing.to_string().contains(CONFIG_FILE), "{missing}");
    assert!(ReloadError::NoDirectory.to_string().contains("directory"));
}

/// ADR-027 decision 12's table (J-1266): while the GPU time budget has sent the switcher back,
/// Alt+Tab is the policy's; a reload of the configuration brings the switcher back with its
/// keys.
#[test]
fn a_reload_gives_the_switcher_back_its_keys() {
    use koke_render::{FrameTimes, PassTimes};

    use crate::app::effects::{Effect, PassEffects, PassKind};
    use crate::config::SwitcherKeys;
    use crate::input::OutputId;

    let dir = tempfile::tempdir().expect("a directory");
    save(dir.path(), &cursor_size(32));
    let mut app = running();
    app.state.bypass_trial_markers();
    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert_eq!(app.state.config.switcher_keys, SwitcherKeys::Switcher);

    let over = FrameTimes::Measured(PassTimes {
        mip_gen: Some(Duration::from_millis(5)),
        ..PassTimes::default()
    });
    let by = PassEffects::default().with(PassKind::MipGen, Effect::Switcher);
    let start = MonotonicClock.now();
    for i in 0..24 {
        let at = start
            .checked_add(Duration::from_millis(16 * i))
            .expect("a time");
        app.state.effects_mut().settled(OutputId(1), at, over, &by);
    }
    app.state.follow_switcher_keys();
    assert_eq!(app.state.config.switcher_keys, SwitcherKeys::Policy);

    app.state.reload_config().expect("a good configuration");
    assert_eq!(app.state.config.switcher_keys, SwitcherKeys::Switcher);
}

/// m7-plan 4.8 (J-6312): on the emergency path (kokeWM's built-in effects retired, and no
/// source of effects: nothing copied yet, no declared set) no overview mode opens, so Alt+Tab
/// is the policy's order; once the policy declares its effects (the default package), the
/// switcher has its keys again.
#[test]
fn on_the_emergency_path_alt_tab_is_the_policy_s() {
    use crate::app::declared_copy::source::BuiltIns;
    use crate::config::SwitcherKeys;

    let dir = tempfile::tempdir().expect("a directory");
    let state = tempfile::tempdir().expect("a state directory");
    save(dir.path(), &cursor_size(32));
    let mut app = running();
    app.state.bypass_trial_markers();
    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert_eq!(app.state.config.switcher_keys, SwitcherKeys::Switcher);

    app.state.set_built_ins(BuiltIns::Retired);
    app.state.start_declared_copy(state.path());
    assert_eq!(app.state.effect_source().name(), "emergency");
    assert_eq!(app.state.config.switcher_keys, SwitcherKeys::Policy);

    app.state.hold_the_default_package();
    assert_eq!(app.state.config.switcher_keys, SwitcherKeys::Switcher);
}

/// m5a-plan T2 and ADR-006's M5a addendum S2, 3: the predictive start follows `[scheduler]
/// predictive` at the start and when a reload changes it (the headless A/B switches it so),
/// and `kokectl debug scheduler predictive on|off` while running; a reload that leaves the
/// key as it was keeps what kokectl set.
#[test]
fn the_predictive_start_follows_the_configuration_and_kokectl() {
    let dir = tempfile::tempdir().expect("a directory");
    let mut app = running();
    save(dir.path(), "[scheduler]\npredictive = false\n");
    app.state
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    assert!(!app.state.predictive(), "the start reads it");

    save(dir.path(), "[scheduler]\npredictive = true\n");
    app.state.reload_config().expect("a good configuration");
    assert!(app.state.predictive(), "a reload that changes it");

    app.state.set_predictive(false);
    assert!(!app.state.predictive(), "kokectl");
    save(
        dir.path(),
        "[scheduler]\npredictive = true\n[cursor]\nsize = 32\n",
    );
    app.state.reload_config().expect("a good configuration");
    assert!(
        !app.state.predictive(),
        "a reload that leaves it keeps kokectl's"
    );
    app.state.set_predictive(true);
    save(
        dir.path(),
        "[cursor]\nsize = 32\n[scheduler]\npredictive = false\n",
    );
    app.state.reload_config().expect("a good configuration");
    assert!(!app.state.predictive(), "a reload that changes it again");

    let mut defaults = running();
    defaults.state.start_config(None, ModContext::Tty);
    assert!(defaults.state.predictive());
}

/// m6-plan 3 の 37: the decorations' fonts follow `[ui]`'s families and `--font-dir` (the
/// worker, not started yet, is to start with them; one that runs loads them at a new epoch:
/// koke-text's `loading_another_library_loads_its_fonts_at_a_new_epoch`).
#[test]
fn the_decorations_fonts_follow_ui_and_the_font_dir() {
    let mut r = running();
    let families = |r: &Running| {
        r.state
            .ui_paint
            .service()
            .fonts_to_start()
            .expect("not started")
            .families()
            .clone()
    };
    assert_eq!(families(&r), koke_text::Families::default());
    let config = crate::config::parse("[ui]\nfont_sans = \"Noto Sans CJK JP\"\n").expect("ok");
    r.state.use_config(config);
    assert_eq!(families(&r).sans_serif.as_deref(), Some("Noto Sans CJK JP"));
    r.state.set_font_dir(Some("/fonts/test".into()));
    assert_eq!(
        families(&r).sans_serif.as_deref(),
        Some("Noto Sans CJK JP"),
        "the families stay with another directory"
    );
    r.state.use_config(Config::default());
    assert_eq!(families(&r), koke_text::Families::default());
}

/// `--check-config` tells why the cube's sky will not show, though kokeWM runs with the
/// configuration (over the plain background).
#[test]
fn check_config_reads_the_sky_it_names() {
    let dir = tempfile::tempdir().expect("a directory");
    let image = dir.path().join("sky.png");
    let text = format!("[effects.cube]\nskydome_texture = {image:?}\n");
    std::fs::write(dir.path().join(CONFIG_FILE), text).expect("a configuration");
    let check = || {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = ConfigCheck::new(Some(dir.path().into())).run(&mut out, &mut err);
        let text = |bytes| String::from_utf8(bytes).expect("text");
        (code, text(out), text(err))
    };
    let (code, out, err) = check();
    assert_eq!(code, 0);
    assert!(out.contains("config.toml: ok"), "{out}");
    assert!(
        err.contains("effects.cube.skydome_texture") && err.contains("sky.png"),
        "{err}"
    );
    let mut encoder = png::Encoder::new(std::fs::File::create(&image).expect("a file"), 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().expect("a header");
    writer.write_image_data(&[1, 2, 3]).expect("pixels");
    writer.finish().expect("a PNG");
    assert_eq!(check().2, "");
}
