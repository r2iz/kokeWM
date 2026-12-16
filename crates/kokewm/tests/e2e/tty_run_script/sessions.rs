// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY sessions of M2 in `scripts/tty-run.sh` (m2-plan 7.0, 7.2 S5a, 7.3 S5): their
//! dry run, the configuration directory of each session, the pre-checks of 7.0, the end by
//! the exit binding, the summary of several heads, and the input flushed.

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use super::{
    SCRIPT, ScriptRepo, commands, holds, kokewm_args, kokewm_log, prechecks, sourced, stdout,
    workspace,
};
use crate::artifacts::Artifacts;

/// The runs of S5a and S5, in order, with the seconds after which the outer `timeout` sends
/// TERM (a run ended by the exit binding passes kokewm no `--exit-after`).
const RUNS: [(&str, u32); 6] = [
    ("s5a-check", 40),
    ("s5a-60hz", 600),
    ("s5a-144hz", 600),
    ("s5-desk", 3600),
    ("s5-x", 900),
    ("s5-game", 1200),
];

/// Where a dry run shows the configuration directory of `session`, from the repository.
pub(super) fn config_dir(session: &str) -> String {
    session_dir(session, "config")
}

/// Where a dry run shows the directory `name` (`config`, `state`, `cache`) of `session`'s
/// directory, from the repository.
pub(super) fn session_dir(session: &str, name: &str) -> String {
    format!("target/tty-sessions/YYYYmmdd-HHMMSS-{session}/{name}")
}

/// The output of a dry run between the heading of run `run` and the next heading.
pub(super) fn section<'a>(text: &'a str, run: &str) -> &'a str {
    let heading = format!("\n== {run}: ");
    let start = text
        .find(&heading)
        .unwrap_or_else(|| panic!("no {run} in {text}"));
    let rest = &text[start + 1..];
    let end = rest[1..].find("\n== ").map_or(rest.len(), |end| end + 2);
    &rest[..end]
}

/// The file the output shows as `   {path}:` followed by its lines, each after `   | `.
pub(super) fn shown_file(text: &str, path: &str) -> String {
    let heading = format!("   {path}:");
    let mut lines = text.lines().skip_while(|l| *l != heading);
    assert!(lines.next().is_some(), "no {heading} in {text}");
    let mut file: String = lines
        .map_while(|l| l.strip_prefix("   | "))
        .collect::<Vec<_>>()
        .join("\n");
    file.push('\n');
    file
}

/// What `kokewm --check-config --config-dir dir` says: its exit code and output.
pub(super) fn kokewm_check_config(dir: &Path) -> (i32, String) {
    let argv = ["kokewm", "--check-config", "--config-dir"]
        .map(OsString::from)
        .into_iter()
        .chain([dir.as_os_str().to_owned()]);
    let layout = kokewm_core::app::InstallLayout::default();
    let Ok(kokewm_core::app::Command::CheckConfig(check)) =
        kokewm_core::app::Command::parse(argv, layout)
    else {
        panic!("--check-config is not a check");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = check.run(&mut out, &mut err);
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&err)
    );
    (code, said)
}

/// The `--run` clients of `args`, kokewm's arguments.
pub(super) fn clients(args: &[String]) -> Vec<&str> {
    args.windows(2)
        .filter(|w| w[0] == "--run")
        .map(|w| w[1].as_str())
        .collect()
}

/// The dry run of S5a and S5 lists their runs in the order of plan 7.2 and 7.3, gives each
/// run of a session the session's configuration directory (never the user's) and its row's
/// clients, ends every run but the check by the exit binding under the outer `timeout`
/// (no `--exit-after`), shows the files it would write, which kokewm takes, and writes
/// nothing; kokewm's parser takes every command line.
#[test]
fn the_dry_run_of_s5a_and_s5_gives_each_run_its_session_and_its_clients() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s5");
    let repo = ScriptRepo::new(&artifacts);
    let out = repo.run(&["--dry-run", "s5a", "s5"]);
    let text = stdout(&out);
    artifacts.write("s5.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");
    assert!(
        !repo.root.join("target/tty-sessions").exists()
            && !repo.root.join("target/tty-runs").exists(),
        "the dry run wrote nothing: {text}"
    );
    let headings: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("== "))
        .map(|l| l.split_once(':').map_or(l, |(name, _)| name))
        .collect();
    assert_eq!(headings, RUNS.map(|(run, _)| run), "{text}");
    let checks = prechecks(&text);
    for check in [
        "no firefox, thunderbird, chromium or Electron app runs with the user's real profile",
        "no VR runtime runs (WiVRn, wayvr, Monado)",
        "the programs of the runs are installed",
    ] {
        assert!(
            checks.iter().any(|l| l[8..].starts_with(check)),
            "{check} in {checks:#?}"
        );
    }

    let root = repo.root.canonicalize().unwrap();
    let runs = commands(&text);
    assert_eq!(runs.len(), RUNS.len(), "{text}");
    for ((run, argv), (expected, limit)) in runs.iter().zip(RUNS) {
        assert_eq!(run, expected);
        let args = kokewm_args(argv).unwrap_or_else(|| panic!("{run}: no subject in {argv:?}"));
        let parsed =
            std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
        if let Err(e) = kokewm_core::app::LaunchConfig::parse(parsed) {
            panic!("{run}: kokewm refuses {args:?}: {e}");
        }
        let session = run.split('-').next().unwrap();
        let dir = format!("{}/target/tty-runs/YYYYmmdd-HHMMSS-{run}", root.display());
        for flags in [
            &["--backend", "tty"][..],
            &[
                "--config-dir",
                &format!("{}/{}", root.display(), config_dir(session)),
            ],
            &[
                "--state-dir",
                &format!("{}/{}", root.display(), session_dir(session, "state")),
            ],
            &[
                "--cache-dir",
                &format!("{}/{}", root.display(), session_dir(session, "cache")),
            ],
            &["--census-check"],
            &["--stats", &format!("{dir}/stats.log")],
        ] {
            assert!(holds(args, flags), "{run}: {flags:?} in {args:?}");
        }
        assert!(
            !args.iter().any(|a| a == "--connector"),
            "{run} drives every head: {args:?}"
        );
        let timeout = &argv[..argv.len() - args.len()];
        assert!(
            holds(
                timeout,
                &["--signal=TERM", "--kill-after=15s", &format!("{limit}s")]
            ),
            "{run}: {timeout:?}"
        );
        if run == "s5a-check" {
            assert!(holds(args, &["--tty-check"]), "{args:?}");
            assert!(clients(args).is_empty(), "{args:?}");
            continue;
        }
        assert!(
            !args.iter().any(|a| a == "--exit-after"),
            "{run} ends by the exit binding: {args:?}"
        );
        let started = clients(args);
        let has = |program: &str, words: &[&str]| {
            started.iter().any(|c| {
                c.split(' ').next() == Some(program) && words.iter().all(|w| c.contains(w))
            })
        };
        match run.as_str() {
            "s5a-60hz" | "s5a-144hz" => {
                assert_eq!(started, ["foot --config=/dev/null sh"], "{run}");
            }
            "s5-desk" => {
                for (program, words) in [
                    ("waybar", &[][..]),
                    ("mako", &[]),
                    ("foot", &["--config=/dev/null"]),
                    (
                        "firefox",
                        &["--no-remote", "--profile", &format!("{dir}/ff")],
                    ),
                    ("chromium", &[&format!("--user-data-dir={dir}/chromium")]),
                    ("thunar", &[]),
                    ("dolphin", &[]),
                    (
                        "wl-paste",
                        &["cliphist", &format!("-db-path {dir}/cliphist.db")],
                    ),
                ] {
                    assert!(
                        has(program, words),
                        "{run}: {program} {words:?} in {started:#?}"
                    );
                }
            }
            "s5-x" => {
                assert!(has("xterm", &[]) && has("xeyes", &[]), "{started:#?}");
            }
            "s5-game" => {
                assert!(has("foot", &[]) && has("xterm", &[]), "{started:#?}");
            }
            _ => unreachable!(),
        }
    }

    // The files each session's runs read: its config.toml, and the outputs.toml each run
    // writes before it starts (S5a's first run asks for DP-2 at 60 Hz).
    for (run, session, dp2_mode, x) in [
        ("s5a-check", "s5a", "3840x2160@60", false),
        ("s5a-60hz", "s5a", "3840x2160@60", false),
        ("s5a-144hz", "s5a", "3840x2160@144", false),
        ("s5-desk", "s5", "3840x2160@144", true),
        ("s5-x", "s5", "3840x2160@144", true),
        ("s5-game", "s5", "3840x2160@144", true),
    ] {
        let shown = section(&text, run);
        let config = shown_file(&text, &format!("{}/config.toml", config_dir(session)));
        let outputs = shown_file(shown, &format!("{}/outputs.toml", config_dir(session)));
        // The lock binding works while the screen is locked: a locker that died leaves the
        // session locked under the cover (m2-plan 3.7), and only a new one takes it over.
        for line in [
            "layout = \"jp\"",
            "mod = \"auto\"",
            "\"Mod+Shift+E\" = \"exit\"",
            "\"Mod+Shift+Escape\" = { spawn = [\"swaylock\"], when_locked = true }",
            "dpms_timeout = 0",
        ] {
            assert!(config.lines().any(|l| l == line), "{line} in {config}");
        }
        let ime = config.split("[ime]").nth(1).unwrap_or_default();
        assert!(ime.trim_start().starts_with("enabled = false"), "{config}");
        let xwayland = config.split("[xwayland]").nth(1).unwrap_or_default();
        assert!(
            xwayland.trim_start().starts_with(&format!("enabled = {x}")),
            "{session}: {config}"
        );
        for (connector, mode, position) in [
            ("HDMI-A-2", "1920x1080@60", "[0, 360]"),
            ("DP-2", dp2_mode, "[1920, 0]"),
            ("DP-4", "1920x1080@60", "[4480, 360]"),
        ] {
            let entry = format!(
                "match = {{ connector = \"{connector}\" }}\nmode = \"{mode}\"\nposition = \
                 {position}\n"
            );
            assert!(outputs.contains(&entry), "{run}: {entry} in {outputs}");
        }
        let dir = artifacts.path(&format!("check-{run}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), &config).unwrap();
        fs::write(dir.join("outputs.toml"), &outputs).unwrap();
        let (code, said) = kokewm_check_config(&dir);
        assert_eq!(code, 0, "{run}: kokewm refuses the session's files: {said}");
        assert!(
            said.contains("config.toml: ok") && said.contains("outputs.toml: ok"),
            "{said}"
        );
    }
    let desk = section(&text, "s5-desk");
    let dir = "target/tty-runs/YYYYmmdd-HHMMSS-s5-desk";
    assert!(
        shown_file(desk, &format!("{dir}/ff/user.js"))
            .contains("user_pref(\"browser.shell.checkDefaultBrowser\", false);"),
        "{desk}"
    );
    assert!(
        shown_file(desk, &format!("{dir}/page.html")).contains("<textarea"),
        "{desk}"
    );
    assert!(
        shown_file(desk, &format!("{dir}/notes.sh")).contains("notes.log"),
        "{desk}"
    );
}

/// s5-desk's notes window keeps each line typed in it with the time, beside its script.
#[test]
fn the_notes_window_keeps_each_line_with_the_time() {
    let artifacts = Artifacts::new("tty_run_notes");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    let script = sourced(&workspace().join(SCRIPT), "notes_script", &[]);
    fs::write(dir.join("notes.sh"), &script).unwrap();
    let said = sourced(
        &workspace().join(SCRIPT),
        "printf 'the border of DP-2 flickers\\nmenus ok\\n' | sh \"$1/notes.sh\"",
        &[dir.to_str().unwrap()],
    );
    assert!(said.starts_with("Notes: type a line"), "{said}");
    let notes = fs::read_to_string(dir.join("notes.log")).unwrap();
    let lines: Vec<(&str, &str)> = notes.lines().map(|l| l.split_once(' ').unwrap()).collect();
    assert_eq!(
        lines.iter().map(|(_, note)| *note).collect::<Vec<_>>(),
        ["the border of DP-2 flickers", "menus ok"]
    );
    for (time, _) in lines {
        assert!(
            time.len() == "2026-10-05T01:15:00.000000Z".len() && time.ends_with('Z'),
            "{time}"
        );
    }
}

/// A real run writes the session's configuration once and its run's `outputs.toml` and
/// files before it starts: the very files its dry run shows. Its kokewm reads the
/// configuration written there (`--config-dir`), which imports nothing into the user's
/// service managers.
#[test]
fn a_session_run_writes_the_files_its_dry_run_shows() {
    let artifacts = Artifacts::new("tty_run_session_files");
    let script = workspace().join(SCRIPT);
    let session = artifacts.path("session");
    let run = artifacts.path("run");
    let shown = sourced(
        &script,
        "spec s5-desk \"$2\" && prepare_run \"$1\" \"$2\" && show_run_files \"$1\" \"$2\" true",
        &[session.to_str().unwrap(), run.to_str().unwrap()],
    );
    artifacts.write("shown.txt", &shown);
    let relative = |path: &Path| {
        path.strip_prefix(workspace().canonicalize().unwrap())
            .unwrap()
            .display()
            .to_string()
    };
    for (dir, file) in [
        (&session, "config/config.toml"),
        (&session, "config/outputs.toml"),
        (&run, "ff/user.js"),
        (&run, "page.html"),
        (&run, "notes.sh"),
    ] {
        let written = fs::read_to_string(dir.join(file))
            .unwrap_or_else(|e| panic!("{file} is not written: {e}: {shown}"));
        assert_eq!(
            shown_file(&shown, &format!("{}/{file}", relative(dir))),
            written,
            "{file}"
        );
    }
    let config = session.join("config");
    let argv = sourced(
        &script,
        "test_session_dir=$1\nsession_dir() { echo \"$test_session_dir\"; }\n\
         spec s5-desk \"$2\" && command_of \"$2\" && printf '%s\\n' \"${cmd[@]}\"",
        &[session.to_str().unwrap(), run.to_str().unwrap()],
    );
    let argv: Vec<&str> = argv.lines().collect();
    assert!(
        argv.windows(2)
            .any(|w| w[0] == "--config-dir" && w[1] == config.to_str().unwrap()),
        "kokewm does not read {}: {argv:?}",
        config.display()
    );
    let written = fs::read_to_string(config.join("config.toml")).unwrap();
    let imports: Vec<&str> = written
        .lines()
        .skip_while(|l| *l != "[session]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert_eq!(imports, ["import_environment = false"], "{written}");
    // A run of the session after it writes its own outputs.toml and leaves config.toml.
    fs::write(session.join("config/config.toml"), "# kept\n").unwrap();
    sourced(
        &script,
        "spec s5a-60hz \"$2\" && prepare_run \"$1\" \"$2\"",
        &[session.to_str().unwrap(), run.to_str().unwrap()],
    );
    assert_eq!(
        fs::read_to_string(session.join("config/config.toml")).unwrap(),
        "# kept\n"
    );
    assert!(
        fs::read_to_string(session.join("config/outputs.toml"))
            .unwrap()
            .contains("mode = \"3840x2160@60\""),
        "s5a-60hz's DP-2"
    );
}

/// A run that writes its session's config.toml (all but S8-2's, S10-2's and S11-2's, which
/// copy the user's) runs kokewm on a runtime directory and session bus of its own, where an
/// import of the session's environment into the user's service managers could only fail, with
/// a WARN outside the allowlists: the config.toml of S5's, S6a's, S8-1's and S11's runs turns
/// the import off, and kokewm takes it.
#[test]
fn a_sessions_config_imports_nothing_into_the_users_managers() {
    let artifacts = Artifacts::new("tty_run_session_no_import");
    let script = workspace().join(SCRIPT);
    for run in ["s5-desk", "s6-dpms", "s8-check", "s11-check"] {
        let dir = artifacts.path(run);
        let config = sourced(
            &script,
            "spec \"$1\" \"$2\" && session_config \"$session\" \"$2\"",
            &[run, dir.to_str().unwrap()],
        );
        let session: Vec<&str> = config
            .lines()
            .skip_while(|l| *l != "[session]")
            .skip(1)
            .take_while(|l| !l.starts_with('['))
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        assert_eq!(session, ["import_environment = false"], "{run}: {config}");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), &config).unwrap();
        let (code, said) = kokewm_check_config(&dir);
        assert_eq!(code, 0, "{run}: kokewm refuses its config.toml: {said}");
        assert!(said.contains("config.toml: ok"), "{run}: {said}");
    }
}

/// The pre-checks of plan 7.0 refuse to start while a single-instance program runs (with the
/// user's real profile: no run's client is left before the runs), each named once with its
/// processes, or while a VR runtime runs; only a session's runs check them and the programs
/// the runs start.
#[test]
fn the_pre_checks_refuse_real_profiles_and_vr() {
    let script = workspace().join(SCRIPT);
    let checked = |apps: &str, vr: &str| {
        sourced(
            &script,
            r#"pgrep() {
  case "$*" in
    "-u $(id -u) -l -x $SINGLE_INSTANCE") [[ -z $APPS ]] || printf '%s\n' "$APPS" ;;
    "-u $(id -u) -l -x $VR_RUNTIMES") [[ -z $VR ]] || printf '%s\n' "$VR" ;;
    *) return 1 ;;
  esac
}
loginctl() { :; }
APPS=$1 VR=$2
tree_id=t desktop_vt=2
precheck s5-desk | grep -E 'real profile|VR runtime'"#,
            &[apps, vr],
        )
    };
    let clean = checked("", "");
    assert_eq!(
        clean.lines().collect::<Vec<_>>(),
        [
            "  ok    no firefox, thunderbird, chromium or Electron app runs with the user's real \
             profile",
            "  ok    no VR runtime runs (WiVRn, wayvr, Monado)",
        ],
        "{clean}"
    );
    let refused = checked(
        "4242 firefox\n1593 electron\n77 thunderbird\n1649 electron",
        "6161 wivrn-server",
    );
    assert_eq!(
        refused.lines().collect::<Vec<_>>(),
        [
            "  FAIL  no firefox, thunderbird, chromium or Electron app runs with the user's \
             real profile (running: firefox (4242), electron (2 processes), thunderbird (77))",
            "  FAIL  no VR runtime runs (WiVRn, wayvr, Monado) (running: wivrn-server (6161))",
        ],
        "{refused}"
    );
    let m1 = sourced(
        &script,
        "loginctl() { :; }\ntree_id=t desktop_vt=2\nprecheck split",
        &[],
    );
    assert!(
        !m1.contains("real profile") && !m1.contains("VR runtime") && !m1.contains("programs"),
        "M1's runs start no session: {m1}"
    );
}

/// kokewm's log of an M2 run's start on this machine's three heads, a VT round trip by the
/// binding, and its end by `ending` (the app's message at INFO).
pub(super) fn session_log(ending: &str) -> Vec<String> {
    let mut lines =
        vec!["2026-10-05T01:15:00.000001Z  INFO kokewm: kokewm starting build=t".to_owned()];
    for (name, id, mhz) in [
        ("HDMI-A-2", 548, 60_000),
        ("DP-2", 521, 143_998),
        ("DP-4", 535, 60_000),
    ] {
        lines.extend([
            format!(
                "2026-10-05T01:15:00.200100Z  INFO kokewm_core::app::tty: fencing connector={id} \
                 crtc=151 supported=true"
            ),
            "2026-10-05T01:15:00.250000Z  INFO kokewm_core::output::drm::kms: scanout buffer \
             fourcc=XR24 modifier=0x10000000000000c"
                .to_owned(),
            format!(
                "2026-10-05T01:15:00.300100Z  INFO kokewm_core::app::tty::outputs: head driven \
                 connector=\"{name}\" crtc=151 width=1920 height=1080 refresh_mhz={mhz} \
                 modifiers=Explicit"
            ),
        ]);
    }
    lines.extend([
        "2026-10-05T01:16:20.000000Z  INFO kokewm_core::app::actions: switching the VT vt=2"
            .to_owned(),
        "2026-10-05T01:16:20.002000Z  INFO kokewm_core::app::tty: session paused n=1".to_owned(),
        "2026-10-05T01:16:25.000000Z  INFO kokewm_core::app::tty: session activated n=1".to_owned(),
        "2026-10-05T01:16:27.100000Z  INFO kokewm_core::app::tty: census after resume n=1 \
         changes=[] color_changed=false"
            .to_owned(),
        format!("2026-10-05T01:20:00.000000Z  INFO {ending}"),
        "2026-10-05T01:20:00.500000Z  INFO kokewm_core::app::stop: exit status=0 gpu=idle \
         census=ok validation_errors=0 clients_terminated=1"
            .to_owned(),
    ]);
    lines
}

const BY_BINDING: &str = "kokewm_core::app::actions: exiting on a binding";
const BY_SIGNAL: &str = "kokewm_core::app::stop: exiting on a signal signal=SIGTERM";
const BY_TIME: &str = "kokewm_core::app::stop: exiting after the requested time";

/// A run of a session ends as planned only with exit code 0 and by the exit binding: not by
/// the outer timeout's TERM, nor a way out.
#[test]
fn a_session_run_ends_as_planned_only_by_the_exit_binding() {
    let artifacts = Artifacts::new("tty_run_session_ended_as_planned");
    let script = workspace().join(SCRIPT);
    for (run, rc, ending, expected) in [
        ("s5a-60hz", "0", BY_BINDING, "yes"),
        ("s5-desk", "0", BY_BINDING, "yes"),
        ("s5a-60hz", "0", BY_SIGNAL, "no"),
        ("s5a-60hz", "0", BY_TIME, "no"),
        ("s5a-60hz", "1", BY_BINDING, "no"),
        ("s5a-60hz", "124", BY_BINDING, "no"),
        ("s5a-check", "0", "kokewm_core::app::stop: exit", "yes"),
    ] {
        let lines = session_log(ending);
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let log = kokewm_log(&artifacts, &lines);
        let answer = sourced(
            &script,
            "spec \"$1\" '' && if ended_as_planned \"$2\" \"$1\" \"$3\"; then echo yes; else \
             echo no; fi",
            &[run, rc, log.to_str().unwrap()],
        );
        assert_eq!(answer.trim(), expected, "{run} {rc} {ending}");
    }
}

/// The summary of a session's run tells how it ended, the heads kokewm drove, the round
/// trips and the census after each, and each head's frames and missed vblanks on its own
/// (their lines interleave in one stats file).
#[test]
fn the_summary_of_a_session_run_tells_each_head_on_its_own() {
    let artifacts = Artifacts::new("tty_run_summary_of_a_session_run");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("kokewm.log"),
        session_log(BY_BINDING).join("\n") + "\n",
    )
    .unwrap();
    let mut stats = String::new();
    for seq in 1..=10_u64 {
        for output in ["HDMI-A-2", "DP-2", "DP-4"] {
            let late = if output == "DP-2" && seq >= 5 { 3 } else { 0 };
            let vblank = 100 + seq + late;
            stats += &format!(
                "output={output} seq={seq} t_render=1 t_commit=2 t_frame_done=3 \
                 outcome=submitted work_at_done=1 in_flight=1 vblank_seq={vblank} \
                 in_fence=pending{} gpu_done=1 wakeups=1\n",
                if seq == 1 { " modeset=1" } else { "" }
            );
        }
    }
    fs::write(dir.join("stats.log"), stats).unwrap();
    let summary = sourced(
        &workspace().join(SCRIPT),
        "spec s5a-144hz '' && rc=0 ended_by_signal=false tree_id=t && summarize_kokewm \"$1\" \
         s5a-144hz 2>&1",
        &[dir.to_str().unwrap()],
    );
    artifacts.write("summary.txt", &summary);
    for line in [
        "how it ended: exiting on a binding",
        "heads driven: HDMI-A-2 1920x1080@60.000 (Explicit), DP-2 1920x1080@143.998 \
         (Explicit), DP-4 1920x1080@60.000 (Explicit)",
        "heads refused: 0; asked again with implicit modifiers: none",
        "VT switches 1, pauses 1, resumes 1; census after resume: changes=[]",
        "HDMI-A-2: submitted 10; in_fence pending 10, signaled 0, implicit 0; gpu_done=0 0; \
         modeset 1",
        "HDMI-A-2: missed vblanks: 0 of 8 due flips (largest step of a due flip: 1)",
        "DP-2: missed vblanks: 1 of 8 due flips (largest step of a due flip: 4)",
        "WARN and ERROR lines outside the allowlist: 0",
    ] {
        assert!(summary.lines().any(|l| l == line), "{line:?} in\n{summary}");
    }
    assert!(!summary.contains("WARNING"), "{summary}");
    assert!(!summary.contains("no line with"), "{summary}");
}

/// The summary tells a head's missed vblanks by cause as tty_report does (m3-plan 3 の 52):
/// a frame whose damage (here, its render's start) came after its due vblank less the GPU's
/// window and 1 ms is a late-commit; one that came in time is kokeWM's, its CPU's when its
/// commit came at or after the due vblank. No frame has a GPU time, so neither miss has a
/// window. The tty_report test `the_scripts_summary_splits_the_misses_as_the_report_does`
/// compares both on the same stats.
#[test]
fn the_summary_tells_misses_by_cause() {
    let artifacts = Artifacts::new("tty_run_summary_misses_by_cause_of_a_head");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("kokewm.log"),
        session_log(BY_BINDING).join("\n") + "\n",
    )
    .unwrap();
    // DP-2 at a 10 ms refresh, in ms: (seq, render, commit, flip, vblank). The flip after
    // the modeset is not due (the summary, unlike the report, does not count it).
    let frames = [
        (2, 11, 12, 20, 101),
        // Begun 25 ms after the flip before, after its due vblank at 30 ms: a late-commit.
        (3, 45, 46, 50, 104),
        // Begun at once, committed 2 ms after its due vblank at 60 ms: kokeWM's CPU.
        (4, 51, 62, 70, 106),
        (5, 71, 72, 80, 107),
    ];
    let ms = 1_000_000_u64;
    let mut stats = format!(
        "output=DP-2 seq=1 t_render=0 t_commit={ms} t_frame_done={} outcome=submitted \
         work_at_done=1 in_flight=1 vblank_seq=100 in_fence=pending modeset=1 gpu_done=1 \
         wakeups=1\n",
        10 * ms
    );
    for (seq, render, commit, flip, vblank) in frames {
        stats += &format!(
            "output=DP-2 seq={seq} t_render={} t_commit={} t_frame_done={} \
             outcome=submitted work_at_done=1 in_flight=1 vblank_seq={vblank} \
             in_fence=pending gpu_done=1 wakeups=1\n",
            render * ms,
            commit * ms,
            flip * ms
        );
    }
    fs::write(dir.join("stats.log"), stats).unwrap();
    let summary = sourced(
        &workspace().join(SCRIPT),
        "spec s5a-144hz '' && rc=0 ended_by_signal=false tree_id=t && summarize_kokewm \"$1\" \
         s5a-144hz 2>&1",
        &[dir.to_str().unwrap()],
    );
    artifacts.write("summary.txt", &summary);
    for line in [
        "DP-2: missed vblanks: 2 of 3 due flips (largest step of a due flip: 3)",
        "DP-2: missed vblanks by cause (m3-plan 3 の 52): late-commit 1, kokeWM's CPU 1, \
         kokeWM's GPU 0; unclassified 0; no GPU time in the window 2",
        "all heads: missed vblanks by cause: late-commit 1, kokeWM's CPU 1, kokeWM's GPU 0; \
         unclassified 0; no GPU time in the window 2; kokeWM's 1 (s7a-baseline needs 0: m3-plan \
         2.1 の 9)",
    ] {
        assert!(summary.lines().any(|l| l == line), "{line:?} in\n{summary}");
    }
}

/// What was typed while kokewm ran (or left after a SysRq+R) never reaches the next prompt
/// or the shell: the script drops it after each run's command, before each prompt, and when
/// its runs end.
#[test]
fn the_input_is_flushed_after_each_run_and_at_the_end() {
    let script = workspace().join(SCRIPT);
    let flushed = sourced(
        &script,
        "{ printf 'rm -rf typed\\n'; sleep 1; printf 'later\\n'; } | \
         { flush_input; cat; }",
        &[],
    );
    assert_eq!(flushed, "later\n", "only what came after the flush");
    let at_the_end = sourced(
        &script,
        r#"build_id() { echo tree; }
precheck() { :; }
sleep() { :; }
run_one() { started=true rc=0 passed=true; }
{ printf 'typed while kokewm ran\n'; } | { main s5a-60hz >/dev/null; cat; echo "the shell reads: end"; }"#,
        &[],
    );
    assert_eq!(at_the_end, "the shell reads: end\n");
}

/// The summary of S5a's check names each monitor as `--tty-check` logs it, with the
/// `[[output]]` that applies to it.
#[test]
fn the_summary_of_the_check_names_the_monitors() {
    let artifacts = Artifacts::new("tty_run_summary_of_the_s5a_check");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    let identity = "2026-10-05T01:15:00.150000Z  INFO kokewm_core::app::tty::start: output \
                    identity connector=DP-2 make=\"IOC\" model=\"27M2V\" serial=\"S\" profile=2";
    fs::write(
        dir.join("kokewm.log"),
        format!("2026-10-05T01:15:00.000001Z  INFO kokewm: kokewm starting build=t\n{identity}\n"),
    )
    .unwrap();
    let summary = sourced(
        &workspace().join(SCRIPT),
        "spec s5a-check '' && rc=0 ended_by_signal=false tree_id=t && summarize_kokewm \"$1\" \
         s5a-check 2>&1",
        &[dir.to_str().unwrap()],
    );
    assert!(
        summary.contains(
            "monitors (connector, EDID identity, the [[output]] of outputs.toml that applies):\n  \
             connector=DP-2 make=\"IOC\" model=\"27M2V\" serial=\"S\" profile=2\n"
        ),
        "{summary}"
    );
    assert!(!summary.contains("how it ended"), "{summary}");
}

/// A run ended by the exit binding names it first among the ways out, then the desktop's
/// VT, and SysRq+R followed at once by Ctrl+C for a kokewm that hangs.
#[test]
fn a_session_run_tells_its_ways_out() {
    let text = sourced(
        &workspace().join(SCRIPT),
        "desktop_vt=2 && spec s5-desk '' && ways_out",
        &[],
    );
    assert!(
        text.starts_with("   Ways out, in order: Mod+Shift+E twice (the run's end); Ctrl+Alt+F2")
            && text.contains("Alt+SysRq+R then Ctrl+C at once")
            && text.contains("pkill -TERM -x kokewm"),
        "{text}"
    );
}
