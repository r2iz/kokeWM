// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY sessions S6a and S6b in `scripts/tty-run.sh` (m2-plan 7.0, 7.5, 7.6): their dry
//! run, each run's configuration (written before each run), the pre-checks a dry run leaves
//! to the real run (sudo, logind), the suspends the script makes, the kokectl the runs' text
//! has the user type (and its log), the copies of the user's fcitx5 configuration, and the
//! summary of what the runs log.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use super::sessions::{clients, config_dir, kokewm_check_config, section, session_dir, shown_file};
use super::{
    SCRIPT, ScriptRepo, commands, holds, kokewm_args, prechecks, sourced, stdout, workspace,
};
use crate::artifacts::Artifacts;

/// The runs of S6a and S6b, in order, with the seconds after which the outer `timeout` sends
/// TERM: a run ended by the exit binding at its limit, one that ends by itself 30 s after.
const RUNS: [(&str, u32); 12] = [
    ("s6-vt-auto", 630),
    ("s6-vt-bind", 600),
    ("s6-suspend", 1200),
    ("s6-dpms", 1200),
    ("s6-hotplug", 1800),
    ("s6-scale", 900),
    ("s6-hdr-144", 600),
    ("s6-hdr-on", 600),
    ("s6-hdr-restart", 600),
    ("s6-media", 630),
    ("s6-ime", 3600),
    ("s6-policy", 2400),
];

/// The C# default policy as W7 publishes it for the sessions, and the build it was
/// published from.
const POLICY_HOST: &str = "target/tty-subject/policy/Koke.Policy.Default.dll";
const POLICY_BUILD: &str = "target/tty-subject/policy/BUILD";

/// A home of the test's own with a fcitx5 configuration and dictionary of its own: the dry
/// run and the copies must never reach the user's.
pub(super) fn fake_home(artifacts: &Artifacts) -> std::path::PathBuf {
    let home = artifacts.path("home");
    for (file, text) in [
        (".config/fcitx5/profile", "[Groups/0]\nName=Default\n"),
        (".config/fcitx5/conf/skk.conf", "Rule=default\n"),
        (
            ".local/share/fcitx5/skk/user.dict",
            ";; okuri-ari entries.\n",
        ),
    ] {
        let path = home.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
    }
    home
}

/// A directory of programs that note each call in `calls` (with their arguments) and fail,
/// for the names given: what a dry run must not run.
fn recording_programs(artifacts: &Artifacts, names: &[&str]) -> std::path::PathBuf {
    let bin = artifacts.path("bin");
    fs::create_dir_all(&bin).unwrap();
    let calls = artifacts.path("calls");
    for name in names {
        let path = bin.join(name);
        fs::write(
            &path,
            format!(
                "#!/bin/sh\necho \"{name} $*\" >>'{}'\nexit 1\n",
                calls.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    bin
}

/// The dry run of S6a and S6b lists their runs in the order of plan 7.5 and 7.6 (the HDR
/// question before s6-dpms, the first run with DP-2 in HDR), gives each run its session's
/// configuration directory, its row's flags and clients, the configuration it asks for (the
/// input method in s6-ime alone, the C# policy in s6-policy once it is published, the
/// built-in DPMS) and the files it would write, which kokewm takes; it lists the kokectl
/// commands the user types; it asks sudo and logind nothing, copies nothing and writes
/// nothing; and kokewm's parser takes every command line.
#[test]
fn the_dry_run_of_s6a_and_s6b_gives_each_run_its_row_and_kokewm_takes_every_file() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s6");
    let repo = ScriptRepo::new(&artifacts);
    repo.write(POLICY_HOST, "not a dll\n", 0o644);
    repo.write(POLICY_BUILD, &format!("{}\n", repo.build_id()), 0o644);
    let home = fake_home(&artifacts);
    let bin = recording_programs(
        &artifacts,
        &["sudo", "systemd-inhibit", "systemctl", "rtcwake"],
    );
    let path = std::env::join_paths(
        std::iter::once(bin.clone())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let out = repo.run_with(
        &["--dry-run", "s6a", "s6b"],
        &[("HOME", home.as_os_str()), ("PATH", &path)],
    );
    let text = stdout(&out);
    artifacts.write("s6.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");
    assert!(
        !artifacts.path("calls").exists(),
        "the dry run asked sudo or logind: {}",
        fs::read_to_string(artifacts.path("calls")).unwrap_or_default()
    );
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
    let mut expected: Vec<&str> = RUNS.iter().map(|(run, _)| *run).collect();
    expected.insert(3, "before s6-dpms");
    assert_eq!(headings, expected, "{text}");

    let checks = prechecks(&text);
    for check in [
        "the subject's kokectl target/tty-subject/session/kokectl is built",
        "the C# default policy is published for this tree \
         (target/tty-subject/policy/Koke.Policy.Default.dll;",
        "the user's fcitx5 configuration and dictionary are there to copy",
    ] {
        assert!(
            checks.iter().any(|l| l[8..].starts_with(check)),
            "{check} in {checks:#?}"
        );
    }
    for later in [
        "  (run) no sleep inhibitor blocks a suspend",
        "  (run) sudo's credentials are cached on this VT",
    ] {
        assert!(text.contains(later), "{later} in {text}");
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
        let session = if ["s6-ime", "s6-policy"].contains(&run.as_str()) {
            "s6b"
        } else {
            "s6a"
        };
        let dir = format!("{}/target/tty-runs/YYYYmmdd-HHMMSS-{run}", root.display());
        for (flag, name) in [
            ("--config-dir", "config"),
            ("--state-dir", "state"),
            ("--cache-dir", "cache"),
        ] {
            let dir = format!("{}/{}", root.display(), session_dir(session, name));
            assert!(holds(args, &[flag, &dir]), "{run}: {flag} in {args:?}");
        }
        assert!(!args.iter().any(|a| a == "--connector"), "{run}: {args:?}");
        let timeout = &argv[..argv.len() - args.len()];
        assert!(
            holds(timeout, &["--kill-after=15s", &format!("{limit}s")]),
            "{run}: {timeout:?}"
        );
        // The runs' kokectl is the wrapper in their directory, before the user's PATH.
        assert!(
            argv.iter()
                .any(|a| a.starts_with(&format!("PATH={dir}/bin:"))),
            "{run}: {argv:?}"
        );
        let ends_by_itself = ["s6-vt-auto", "s6-media"].contains(&run.as_str());
        assert_eq!(
            args.iter().any(|a| a == "--exit-after"),
            ends_by_itself,
            "{run}: {args:?}"
        );
        let started = clients(args);
        let has = |program: &str, words: &[&str]| {
            started.iter().any(|c| {
                c.split(' ').next() == Some(program) && words.iter().all(|w| c.contains(w))
            })
        };
        match run.as_str() {
            "s6-vt-auto" => {
                assert!(holds(args, &["--tty-vt-roundtrip", "2:20s:10"]), "{args:?}");
                assert!(holds(args, &["--exit-after", "600s"]), "{args:?}");
            }
            "s6-suspend" => assert!(has("foot", &["suspend.log"]), "{started:#?}"),
            "s6-hotplug" => assert!(has("foot", &["hotplug-watch.sh"]), "{started:#?}"),
            "s6-media" => {
                assert!(has("mpv", &["rate=60"]), "{started:#?}");
                assert!(holds(args, &["--exit-after", "600s"]), "{args:?}");
            }
            "s6-ime" => {
                assert!(started.contains(&"GTK_A11Y=none gtk4-demo"), "{started:#?}");
                for (program, words) in [
                    ("foot", &[][..]),
                    (
                        "thunderbird",
                        &["--no-remote", "--profile", &format!("{dir}/tb")],
                    ),
                    ("dolphin", &[]),
                    ("firefox", &["--no-remote", &format!("{dir}/ff")]),
                    (
                        "chromium",
                        &[
                            &format!("--user-data-dir={dir}/chromium"),
                            "--enable-wayland-ime",
                        ],
                    ),
                    ("electron", &[&format!("{dir}/electron-app")]),
                ] {
                    assert!(has(program, words), "{program} {words:?} in {started:#?}");
                }
            }
            _ => {}
        }
    }

    // Each run's configuration: the input method in s6-ime alone; the built-in DPMS; the
    // policy host in s6-policy, writing its pid beside the run. kokewm takes each with the
    // outputs.toml of the run (s6-hdr-restart reads the one s6-hdr-on saved).
    let mut last_outputs = String::new();
    for (run, _) in RUNS {
        let shown = section(&text, run);
        let session = if run.starts_with("s6-ime") || run == "s6-policy" {
            "s6b"
        } else {
            "s6a"
        };
        let config = shown_file(shown, &format!("{}/config.toml", config_dir(session)));
        let ime = config.split("[ime]").nth(1).unwrap_or_default();
        assert!(
            ime.trim_start()
                .starts_with(&format!("enabled = {}", run == "s6-ime")),
            "{run}: {config}"
        );
        // fcitx5 alone reads the session's copies, through its XDG directories.
        let command = config.lines().find(|l| l.starts_with("command = "));
        if run == "s6-ime" {
            let copies = format!(
                "{}/target/tty-sessions/YYYYmmdd-HHMMSS-s6b/xdg",
                root.display()
            );
            assert_eq!(
                command,
                Some(
                    format!(
                        "command = [\"env\", \"XDG_CONFIG_HOME={copies}/config\", \
                         \"XDG_DATA_HOME={copies}/data\", \"fcitx5\"]"
                    )
                    .as_str()
                ),
                "{config}"
            );
        } else {
            assert_eq!(command, None, "{run}: {config}");
        }
        for line in [
            "dpms_timeout = 2700",
            "\"Mod+Shift+E\" = \"exit\"",
            "mod = \"auto\"",
        ] {
            assert!(
                config.lines().any(|l| l == line),
                "{run}: {line} in {config}"
            );
        }
        let policy = config.lines().find(|l| l.starts_with("host = "));
        if run == "s6-policy" {
            let policy = policy.unwrap_or_else(|| panic!("no policy host in {config}"));
            assert!(
                policy.contains("policy.pid")
                    && policy.contains(POLICY_HOST)
                    && policy.contains("\"DOTNET_EnableDiagnostics=0\", \"dotnet\""),
                "{policy}"
            );
        } else {
            assert_eq!(policy, None, "{run}: {config}");
        }
        let outputs = if run == "s6-hdr-restart" {
            assert!(
                shown.contains("outputs.toml as s6-hdr-on saved it)"),
                "{shown}"
            );
            last_outputs.replace(
                "mode = \"3840x2160@60\"",
                "mode = \"3840x2160@60\"\nhdr = true",
            )
        } else {
            shown_file(shown, &format!("{}/outputs.toml", config_dir(session)))
        };
        let dp2 = match run {
            "s6-dpms" | "s6-hdr-on" | "s6-hdr-restart" => "3840x2160@60",
            _ => "3840x2160@144",
        };
        assert!(
            outputs.contains(&format!("mode = \"{dp2}\"")),
            "{run}: {outputs}"
        );
        assert_eq!(
            outputs.contains("hdr = true"),
            ["s6-dpms", "s6-hdr-restart"].contains(&run),
            "{run}: {outputs}"
        );
        last_outputs = outputs.clone();
        let dir = artifacts.path(&format!("check-{run}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), &config).unwrap();
        fs::write(dir.join("outputs.toml"), &outputs).unwrap();
        let (code, said) = kokewm_check_config(&dir);
        assert_eq!(code, 0, "{run}: kokewm refuses the run's files: {said}");
    }

    // What the user types: each command in the run's text, and the helper scripts it runs.
    for (run, typed) in [
        (
            "s6-dpms",
            &[
                "sh dpms.sh",
                "kokectl output '*' power off",
                "kokectl output DP-2 power off",
            ][..],
        ),
        (
            "s6-scale",
            &[
                "sh scale.sh",
                "kokectl output DP-2 scale",
                "kokectl debug census",
            ],
        ),
        ("s6-hdr-144", &["kokectl output DP-2 hdr on"]),
        ("s6-hdr-on", &["kokectl output DP-2 hdr on --save"]),
        ("s6-hdr-restart", &["kokectl output DP-2 hdr off --save"]),
        ("s6-ime", &["kokectl ime restart"]),
        (
            "s6-policy",
            &["kill -KILL $(cat policy.pid)", "kokectl policy restart"],
        ),
    ] {
        let what = section(&text, run).lines().next().unwrap();
        for words in typed {
            assert!(what.contains(words), "{run}: {words:?} in {what}");
        }
    }
    let dpms = section(&text, "s6-dpms");
    let dpms_sh = shown_file(dpms, "target/tty-runs/YYYYmmdd-HHMMSS-s6-dpms/dpms.sh");
    assert_eq!(
        dpms_sh.matches("kokectl output '*' power off").count(),
        1,
        "{dpms_sh}"
    );
    assert!(
        dpms_sh.contains("kokectl output DP-2 power off"),
        "{dpms_sh}"
    );
    let scale_sh = shown_file(
        section(&text, "s6-scale"),
        "target/tty-runs/YYYYmmdd-HHMMSS-s6-scale/scale.sh",
    );
    assert!(
        scale_sh.contains("census-before.txt") && scale_sh.contains("census-after.txt"),
        "{scale_sh}"
    );
    // s6-hotplug asks one cable unplug at most (the connector's wear; the user, 2026-10-07):
    // DP-4's power button and the AV amplifier's power cycles make the flaps, which move no
    // window, and its window says so.
    let hotplug = section(&text, "s6-hotplug");
    let watch = shown_file(
        hotplug,
        "target/tty-runs/YYYYmmdd-HHMMSS-s6-hotplug/hotplug-watch.sh",
    );
    for asked in [hotplug.lines().next().unwrap(), &watch] {
        assert!(
            asked.contains("power button") && asked.contains("unplug DP-4's cable once"),
            "{asked}"
        );
        assert!(!asked.contains("ten times"), "{asked}");
    }
    for file in [
        "page.html",
        "electron-app/main.js",
        "electron-app/package.json",
        "tb/user.js",
        "ff/user.js",
    ] {
        shown_file(
            section(&text, "s6-ime"),
            &format!("target/tty-runs/YYYYmmdd-HHMMSS-s6-ime/{file}"),
        );
    }
}

/// Without the C# policy published for this tree (none, or one of another tree),
/// s6-policy's configuration names no policy host (kokeWM runs FloatingPolicy alone) and its
/// pre-check fails: a real run would not start it.
#[test]
fn s6_policy_needs_the_policy_published_for_this_tree() {
    let artifacts = Artifacts::new("tty_run_s6_policy_unpublished");
    let repo = ScriptRepo::new(&artifacts);
    let home = fake_home(&artifacts);
    for published in [None, Some("0123456789ab-000000000000-000000000000")] {
        if let Some(build) = published {
            repo.write(POLICY_HOST, "not a dll\n", 0o644);
            repo.write(POLICY_BUILD, &format!("{build}\n"), 0o644);
        }
        let out = repo.run_with(&["--dry-run", "s6-policy"], &[("HOME", home.as_os_str())]);
        let text = stdout(&out);
        let config = shown_file(
            section(&text, "s6-policy"),
            &format!("{}/config.toml", config_dir("s6b")),
        );
        assert!(!config.contains("host = "), "{published:?}: {config}");
        assert!(
            config.contains("# No [policy] host: "),
            "{published:?}: {config}"
        );
        assert!(
            prechecks(&text).iter().any(|l| l.starts_with(
                "  FAIL  the C# default policy is published for this tree \
                 (target/tty-subject/policy/"
            )),
            "{published:?}: {text}"
        );
    }
}

/// The runs' kokectl runs the subject's and keeps each command, its exit code and its answer
/// in the run's kokectl.log, as tty_report reads it.
#[test]
fn the_runs_kokectl_keeps_each_command_with_its_answer() {
    let artifacts = Artifacts::new("tty_run_kokectl_wrapper");
    let run = artifacts.path("run");
    let subject = artifacts.path("subject-kokectl");
    fs::write(
        &subject,
        "#!/bin/sh\necho \"asked: $*\"\n[ \"$3\" = hdr ] && { echo refused >&2; exit 1; }\nexit 0\n",
    )
    .unwrap();
    fs::set_permissions(&subject, fs::Permissions::from_mode(0o755)).unwrap();
    let wrapper = sourced(
        &workspace().join(SCRIPT),
        "kokectl_wrapper \"$1\" \"$2\"",
        &[run.to_str().unwrap(), subject.to_str().unwrap()],
    );
    fs::create_dir_all(run.join("bin")).unwrap();
    fs::write(run.join("bin/kokectl"), &wrapper).unwrap();
    fs::set_permissions(run.join("bin/kokectl"), fs::Permissions::from_mode(0o755)).unwrap();
    for (args, code) in [
        (&["output", "*", "power", "off"][..], 0),
        (&["output", "DP-2", "hdr", "on"], 1),
    ] {
        let out = std::process::Command::new(run.join("bin/kokectl"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{args:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(&format!("asked: {}", args.join(" "))),
            "{out:?}"
        );
    }
    let log = fs::read_to_string(run.join("kokectl.log")).unwrap();
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines.len(), 5, "{log}");
    assert!(
        lines[0].ends_with(" exit=0 kokectl output * power off")
            && lines[0].len()
                == "2026-10-05T01:15:00.000000Z".len() + " exit=0 kokectl output * power off".len(),
        "{log}"
    );
    assert_eq!(lines[1], "  | asked: output * power off");
    assert!(
        lines[2].ends_with(" exit=1 kokectl output DP-2 hdr on"),
        "{log}"
    );
    assert_eq!(
        &lines[3..],
        ["  | asked: output DP-2 hdr on", "  | refused"]
    );
}

/// The suspends of s6-suspend: once kokewm listens and after a first look, each suspend asks
/// sudo for the RTC alarm alone (`sudo -n rtcwake -m no -s 20`: never a password prompt) and
/// logind for the suspend, then waits for kokewm's wake before the next; it stops at the
/// first that fails.
#[test]
fn the_suspends_wait_for_kokewms_wake_and_stop_at_a_failure() {
    let artifacts = Artifacts::new("tty_run_suspends");
    let script = workspace().join(SCRIPT);
    let drive = |dir: &Path, sudo_status: u8| {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("kokewm.log"),
            "2026-10-05T01:15:00.000000Z  INFO kokewm_core::app::runtime: IPC listening \
             path=/run/x\n",
        )
        .unwrap();
        sourced(
            &script,
            r#"dir=$1 calls=$1/calls sudo_status=$2
sudo() { echo "sudo $*" >>"$calls"; return "$sudo_status"; }
systemctl() {
  echo "systemctl $*" >>"$calls"
  echo "2026-10-05T01:16:00.000000Z  INFO kokewm_core::app::tty::wake: woke from a suspend slept_ms=20100" >>"$dir/kokewm.log"
}
sleep() { :; }
suspend_driver "$1" 2
echo "driver $?""#,
            &[dir.to_str().unwrap(), &sudo_status.to_string()],
        )
    };
    let dir = artifacts.path("ok");
    let said = drive(&dir, 0);
    assert!(said.ends_with("driver 0\n"), "{said}");
    let calls = fs::read_to_string(dir.join("calls")).unwrap();
    assert_eq!(
        calls,
        "sudo -n rtcwake -m no -s 20\nsystemctl suspend\nsudo -n rtcwake -m no -s 20\n\
         systemctl suspend\n"
    );
    let log = fs::read_to_string(dir.join("suspend.log")).unwrap();
    for expected in [
        "suspend 1 of 2",
        "woke (1 of 2)",
        "suspend 2 of 2",
        "woke (2 of 2)",
        "done",
    ] {
        assert!(log.contains(expected), "{expected} in {log}");
    }

    let dir = artifacts.path("no-sudo");
    let said = drive(&dir, 1);
    assert!(said.ends_with("driver 1\n"), "{said}");
    assert_eq!(
        fs::read_to_string(dir.join("calls")).unwrap(),
        "sudo -n rtcwake -m no -s 20\n",
        "no suspend without the alarm"
    );
    assert!(
        fs::read_to_string(dir.join("suspend.log"))
            .unwrap()
            .contains("sudo -n rtcwake -m no -s 20 failed"),
    );
}

/// Runs, in the directory `dir`, `before`, then starts a background helper of the script
/// with `start` (the script keeps its PID in `pid_var`), waits for the real `sleep` the
/// helper waits on, stops the helper with `stop`, and tells what is left: `helper left`
/// when the helper is still there, then `sleep left` or `sleep ended`. The helper writes
/// nowhere, so that a step it leaves holds no pipe of the test.
fn what_a_stop_leaves(dir: &Path, before: &str, start: &str, pid_var: &str, stop: &str) -> String {
    sourced(
        &workspace().join(SCRIPT),
        &format!(
            r#"dir=$1 calls=$1/calls
{before}
alive() {{ local s; s=$(ps -o stat= -p "$1") && [[ $s != Z* ]]; }}
{start} >/dev/null 2>&1
helper=${pid_var} child=
for ((i = 0; i < 50; i++)); do
  child=$(pgrep -P "$helper" -x sleep) && break
  command sleep 0.1
done
[[ -n $child ]] || {{ echo "no sleep"; kill "$helper"; exit 1; }}
{stop}
for ((i = 0; i < 20; i++)); do
  alive "$child" || break
  command sleep 0.1
done
if alive "$helper"; then echo "helper left"; kill "$helper"; fi
if alive "$child"; then echo "sleep left"; kill "$child"; else echo "sleep ended"; fi"#
        ),
        &[dir.to_str().unwrap()],
    )
}

/// Stopping s6-suspend's suspends (the run ended before they were done) also ends the step
/// the driver waits on (bash's TERM ends the subshell alone), and the driver takes no next
/// step: neither the RTC's alarm nor a suspend.
#[test]
fn stopping_the_suspends_ends_the_step_the_driver_waits_on() {
    let artifacts = Artifacts::new("tty_run_stop_suspends");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("kokewm.log"),
        "2026-10-05T01:15:00.000000Z  INFO kokewm_core::app::runtime: IPC listening \
         path=/run/x\n",
    )
    .unwrap();

    let said = what_a_stop_leaves(
        &dir,
        r#"sudo() { echo "sudo $*" >>"$calls"; }
systemctl() { echo "systemctl $*" >>"$calls"; }"#,
        "start_suspends \"$dir\" 1",
        "suspends_pid",
        "stop_suspends",
    );

    artifacts.write("said.txt", &said);
    assert!(said.contains("sleep ended"), "{said}");
    assert!(!said.contains("helper left"), "{said}");
    assert!(!dir.join("calls").exists(), "{said}");
}

/// Stopping the keeper of sudo's credentials also ends the sleep it waits on.
#[test]
fn stopping_the_sudo_keepalive_ends_its_sleep() {
    let artifacts = Artifacts::new("tty_run_stop_sudo_keepalive");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();

    let said = what_a_stop_leaves(
        &dir,
        r#"sudo() { echo "sudo $*" >>"$calls"; }"#,
        "start_sudo_keepalive",
        "sudo_keepalive_pid",
        "stop_sudo_keepalive",
    );

    artifacts.write("said.txt", &said);
    assert!(said.contains("sleep ended"), "{said}");
    assert!(!said.contains("helper left"), "{said}");
    assert!(!dir.join("calls").exists(), "{said}");
}

/// Suspends that already ended leave nothing to stop: bash has reaped their driver, and a
/// process that took its PID since (one that is no child of the script) is left alone.
#[test]
fn stopping_ended_suspends_leaves_a_process_that_took_their_pid_alone() {
    use std::os::unix::process::ExitStatusExt as _;

    let artifacts = Artifacts::new("tty_run_stop_ended_suspends");
    let mut stranger = std::process::Command::new("sleep")
        .arg("60")
        .stdin(std::process::Stdio::null())
        .spawn()
        .expect("sleep runs");
    let pid = stranger.id().to_string();

    let said = sourced(
        &workspace().join(SCRIPT),
        "suspends_pid=$1\nstop_suspends\necho \"stopped, suspends_pid=$suspends_pid\"",
        &[&pid],
    );

    artifacts.write("said.txt", &said);
    let state = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let left = stranger.try_wait().unwrap();
    let _ = stranger.kill();
    let ended = stranger.wait().unwrap();
    assert!(said.contains("stopped, suspends_pid=\n"), "{said}");
    assert!(left.is_none(), "{left:?} {ended:?}");
    assert_eq!(ended.signal(), Some(9), "only the test's kill ended it");
    let state = state.rsplit_once(") ").map(|(_, rest)| &rest[..1]);
    assert_ne!(state, Some("T"), "the stranger is not stopped");
}

/// A suspend run's real pre-checks: no sleep inhibitor in block mode (WiVRn, wayvr), and
/// sudo's credentials cached on this VT (`sudo -n true`).
#[test]
fn a_suspend_run_refuses_a_blocking_inhibitor_and_uncached_sudo() {
    let script = workspace().join(SCRIPT);
    let checked = |inhibitors: &str, sudo: &str| {
        sourced(
            &script,
            r#"inhibitors=$1 sudo_status=$2
systemd-inhibit() { [ "$*" = "--list --json=short" ] && printf '%s\n' "$inhibitors"; }
sudo() { [ "$*" = "-n true" ] && return "$sudo_status"; return 9; }
failed_checks=0
precheck_suspend
echo "failed $failed_checks""#,
            &[inhibitors, sudo],
        )
    };
    let none = checked("[]", "0");
    assert!(
        none.contains("  ok    no sleep inhibitor blocks a suspend\n")
            && none.contains("  ok    sudo's credentials are cached on this VT")
            && none.ends_with("failed 0\n"),
        "{none}"
    );
    let wivrn = r#"[{"who":"WiVRn","uid":1000,"user":"user","pid":6161,"comm":"wivrn-server","what":"sleep:idle","why":"VR session","mode":"block"},{"who":"ModemManager","uid":0,"user":"root","pid":900,"comm":"ModemManager","what":"sleep","why":"reset","mode":"delay"}]"#;
    let refused = checked(wivrn, "1");
    assert!(
        refused.contains(
            "  FAIL  no sleep inhibitor blocks a suspend (blocking: wivrn-server (6161): WiVRn)"
        ) && refused.contains("  FAIL  sudo's credentials are cached on this VT")
            && refused.ends_with("failed 2\n"),
        "{refused}"
    );
}

/// s6-ime's fcitx5 reads copies of the user's configuration and dictionary, made into the
/// session's XDG directories when the run starts and only once a session; a copy that names
/// the user's own directories (where fcitx5 would write) is refused.
#[test]
fn the_input_method_reads_copies_made_once_a_session() {
    let artifacts = Artifacts::new("tty_run_fcitx5_copies");
    let home = fake_home(&artifacts);
    // A dictionary kept elsewhere behind a link: its copy is the file, no link back.
    let elsewhere = artifacts.path("elsewhere.dict");
    fs::write(&elsewhere, ";; synced\n").unwrap();
    std::os::unix::fs::symlink(&elsewhere, home.join(".local/share/fcitx5/skk/synced.dict"))
        .unwrap();
    let session = artifacts.path("session");
    let copy = |home: &Path| copy_input_method_config(home, &session);
    let said = copy(&home);
    assert!(said.ends_with("copied 0\n"), "{said}");
    let copied = |file: &str| fs::read_to_string(session.join("xdg").join(file)).unwrap();
    assert_eq!(
        copied("config/fcitx5/profile"),
        "[Groups/0]\nName=Default\n"
    );
    assert_eq!(
        copied("data/fcitx5/skk/user.dict"),
        ";; okuri-ari entries.\n"
    );
    assert!(
        !fs::symlink_metadata(session.join("xdg/data/fcitx5/skk/synced.dict"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "a link is copied as its file"
    );
    assert_eq!(copied("data/fcitx5/skk/synced.dict"), ";; synced\n");
    // The session's copy is kept: what fcitx5 learned in it stays for the session.
    fs::write(session.join("xdg/data/fcitx5/skk/user.dict"), "learned\n").unwrap();
    assert!(copy(&home).ends_with("copied 0\n"));
    assert_eq!(copied("data/fcitx5/skk/user.dict"), "learned\n");
    assert_eq!(
        fs::read_to_string(home.join(".local/share/fcitx5/skk/user.dict")).unwrap(),
        ";; okuri-ari entries.\n",
        "the user's own is untouched"
    );

    fs::remove_dir_all(&session).unwrap();
    let real_data = home.join(".local/share/fcitx5");
    fs::write(
        home.join(".config/fcitx5/conf/skk.conf"),
        format!("UserDictionary={}/skk/user.dict\n", real_data.display()),
    )
    .unwrap();
    let said = copy(&home);
    assert!(
        said.contains("names the user's own") && said.contains("copied 1\n"),
        "{said}"
    );
}

/// fcitx5-skk writes each dictionary its list marks `mode=readwrite`: one outside fcitx5's
/// own data directory (`$FCITX_CONFIG_DIR`, the copy's), such as a dictionary the user
/// shares with another SKK, would be written by s6-ime's fcitx5 whatever the copies, so the
/// copy is refused, telling why. Read-only dictionaries anywhere are fine.
#[test]
fn a_writable_dictionary_outside_the_copies_is_refused() {
    let artifacts = Artifacts::new("tty_run_fcitx5_writable_dictionary");
    let home = fake_home(&artifacts);
    let shared = home.join(".skk-jisyo");
    fs::write(&shared, ";; shared with another SKK\n").unwrap();
    let list = home.join(".local/share/fcitx5/skk/dictionary_list");
    let session = artifacts.path("session");
    let dictionaries = |entries: &[String]| fs::write(&list, entries.join("\n") + "\n").unwrap();
    let own = "type=file,file=$FCITX_CONFIG_DIR/skk/user.dict,mode=readwrite".to_owned();
    let system = "type=file,file=/usr/share/skk/SKK-JISYO.L,mode=readonly".to_owned();

    dictionaries(&[
        own.clone(),
        format!("type=file,mode=readonly,file={}", shared.display()),
        system.clone(),
    ]);
    let said = copy_input_method_config(&home, &session);
    assert!(said.ends_with("copied 0\n"), "{said}");

    fs::remove_dir_all(&session).unwrap();
    dictionaries(&[
        own,
        format!("mode=readwrite,file={},type=file", shared.display()),
        system,
    ]);
    let said = copy_input_method_config(&home, &session);
    assert!(
        said.contains(&shared.display().to_string()) && said.contains("copied 1\n"),
        "{said}"
    );
    assert_eq!(
        fs::read_to_string(&shared).unwrap(),
        ";; shared with another SKK\n",
        "the user's own is untouched"
    );
}

/// After s6-ime the copies of the user's fcitx5 files (their dictionary and what fcitx5
/// learned) are removed from the session (the user's decision of 2026-10-06); the run keeps
/// only a list of what they were, by path and size, never their contents.
#[test]
fn the_input_method_copies_go_after_the_run() {
    let artifacts = Artifacts::new("tty_run_fcitx5_copies_go");
    let home = fake_home(&artifacts);
    let session = artifacts.path("session");
    let run = artifacts.path("run");
    fs::create_dir_all(&run).unwrap();
    assert!(copy_input_method_config(&home, &session).ends_with("copied 0\n"));
    fs::write(session.join("xdg/data/fcitx5/skk/user.dict"), "learned\n").unwrap();

    let out = super::output(
        super::command("bash")
            .arg("-c")
            .arg("source \"$1\" || exit 99\ndrop_input_method_copies \"$2\" \"$3\"; echo \"dropped $?\"")
            .arg("bash")
            .arg(workspace().join(SCRIPT))
            .arg(&session)
            .arg(&run),
    );
    let said =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(said.ends_with("dropped 0\n"), "{said}");
    assert!(!session.join("xdg").exists(), "the copies are gone");
    let listed = fs::read_to_string(run.join("im-copies.txt")).unwrap();
    assert!(
        listed
            .lines()
            .any(|line| line == "data/fcitx5/skk/user.dict 8"),
        "{listed}"
    );
    assert!(!listed.contains("learned"), "no contents: {listed}");
    assert_eq!(
        fs::read_to_string(home.join(".local/share/fcitx5/skk/user.dict")).unwrap(),
        ";; okuri-ari entries.\n",
        "the user's own is untouched"
    );
}

/// Runs tty-run.sh's `copy_input_method_config` for the session directory `session` with
/// `home` as the user's home (no XDG overrides): `copied <status>`, then what it said on its
/// error output.
fn copy_input_method_config(home: &Path, session: &Path) -> String {
    let out = super::output(
        super::command("bash")
            .env("HOME", home)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .arg("-c")
            .arg("source \"$1\" || exit 99\ncopy_input_method_config \"$2\"; echo \"copied $?\"")
            .arg("bash")
            .arg(workspace().join(SCRIPT))
            .arg(session),
    );
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

/// The summary of an S6 run counts what its exercise logged: the wakes, the heads back and
/// the flips the watchdog found late across a suspend (INFO), the power changes, the
/// monitors gone and come, the outputs kokectl changed, the services' starts and exits, the
/// policy's requests FloatingPolicy answered in the host's stead (W7), the census curve's
/// exit line (U4's) and the kokectl commands; the wake's designed WARNs are allowed.
#[test]
fn the_summary_of_an_s6_run_counts_what_it_exercised() {
    let artifacts = Artifacts::new("tty_run_summary_of_an_s6_run");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    let mut lines = super::sessions::session_log("kokewm_core::app::actions: exiting on a binding");
    lines.extend(
        [
            "2026-10-05T01:17:00.000000Z  INFO drm_atomic: kokewm_core::app::tty: flip pending \
             across a suspend for 1s head=521",
            "2026-10-05T01:17:00.000000Z  INFO kokewm_core::app::tty::wake: woke from a suspend \
             slept_ms=20100",
            "2026-10-05T01:17:00.100000Z  WARN kokewm_core::app::tty::wake: the head is not back \
             from the suspend; driving it again connector=DP-2 retry=1 in_ms=250",
            "2026-10-05T01:17:00.400000Z  INFO kokewm_core::app::tty::wake: the head is back \
             from the suspend connector=DP-2 retries=1",
            "2026-10-05T01:17:00.400000Z  INFO kokewm_core::app::tty::wake: the head is back \
             from the suspend connector=DP-4 retries=0",
            "2026-10-05T01:18:00.000000Z  INFO kokewm_core::app::tty::power: the head is powered \
             off connector=DP-2",
            "2026-10-05T01:18:05.000000Z  INFO kokewm_core::app::tty::power: the head is powered \
             on connector=DP-2",
            "2026-10-05T01:19:00.000000Z  INFO kokewm_core::app::tty::hotplug: head disconnected \
             connector=535",
            "2026-10-05T01:19:10.000000Z  INFO kokewm_core::app::tty::hotplug: head connected \
             connector=DP-4 make=GSM model=X",
            "2026-10-05T01:19:15.000000Z  INFO kokewm_core::app::tty::hotplug: head connected \
             with another monitor connector=DP-2 make=IOC model=27M2V",
            "2026-10-05T01:19:20.000000Z  INFO kokewm_core::app::tty::changes: the output changed \
             output=DP-2 save=false",
            "2026-10-05T01:19:30.000000Z  INFO kokewm_core::app::services: started client \
             pid=4100 service=InputMethod",
            "2026-10-05T01:19:40.000000Z  INFO kokewm_core::app::services: service exited \
             pid=4100 service=InputMethod status=Exited(Pid(4100), 1)",
            "2026-10-05T01:19:50.000000Z  INFO kokewm_core::app::policy::failover: the policy \
             did not answer a request in time request=12",
            "2026-10-05T01:20:00.000000Z  INFO kokewm_core::app::census_curve: census at=exit \
             n=1 uptime_s=300 rss_kib=183400 fds=212 kinds=clients:3,surfaces:9",
        ]
        .map(str::to_owned),
    );
    let line_refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    fs::write(dir.join("kokewm.log"), line_refs.join("\n") + "\n").unwrap();
    fs::write(
        dir.join("kokectl.log"),
        "2026-10-05T01:18:00.000001Z exit=0 kokectl output DP-2 power off\n\
         2026-10-05T01:18:30.000001Z exit=2 kokectl outptus\n  | kokectl: no command outptus\n",
    )
    .unwrap();
    let summary = sourced(
        &workspace().join(SCRIPT),
        "spec s6-suspend '' && rc=0 ended_by_signal=false tree_id=t && summarize_kokewm \"$1\" \
         s6-suspend 2>&1",
        &[dir.to_str().unwrap()],
    );
    artifacts.write("summary.txt", &summary);
    for line in [
        "WARN and ERROR lines outside the allowlist: 0",
        "wakes from a suspend: 1; heads back: 2 (driven again 1 times); flips abandoned: 0; \
         flips late across a suspend: 1",
        "heads powered off: 1, on: 1",
        "monitors gone: 2, come: 2",
        "outputs changed by kokectl: 1 (saved 0)",
        "services started: InputMethod 1; exited: InputMethod 1; restarts asked: none",
        "policy requests FloatingPolicy answered in the host's stead: 1",
        "census at the exit: n=1 uptime_s=300 rss_kib=183400 fds=212 kinds=clients:3,surfaces:9",
        "kokectl commands (kokectl.log): 2; exit 0: 1, refused: 0, typing errors: 1, unanswered: 0",
    ] {
        assert!(summary.lines().any(|l| l == line), "{line:?} in\n{summary}");
    }
}

/// s6-hdr-restart reads the outputs.toml s6-hdr-on saved in the same session: alone, with
/// none saved, it does not start.
#[test]
fn s6_hdr_restart_needs_what_s6_hdr_on_saved() {
    let artifacts = Artifacts::new("tty_run_s6_hdr_restart_alone");
    let script = workspace().join(SCRIPT);
    let session = artifacts.path("session");
    let run = artifacts.path("run");
    let prepared = |what: &str| {
        sourced(
            &script,
            &format!(
                "spec s6-hdr-restart \"$2\" && {what}; if prepare_run \"$1\" \"$2\"; then echo \
                 prepared; else echo refused; fi"
            ),
            &[session.to_str().unwrap(), run.to_str().unwrap()],
        )
    };
    assert_eq!(prepared(":").trim_end().lines().last(), Some("refused"));
    fs::create_dir_all(session.join("config")).unwrap();
    fs::write(session.join("config/outputs.toml"), "# saved\n").unwrap();
    assert_eq!(prepared(":").trim_end().lines().last(), Some("prepared"));
    assert_eq!(
        fs::read_to_string(session.join("config/outputs.toml")).unwrap(),
        "# saved\n",
        "kept as s6-hdr-on saved it"
    );
    assert!(
        fs::read_to_string(session.join("config/config.toml"))
            .unwrap()
            .contains("[power]"),
        "each S6 run writes its config.toml"
    );
}
