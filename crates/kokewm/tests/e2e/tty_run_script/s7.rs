// SPDX-License-Identifier: GPL-3.0-or-later
//! The device-loss runs of `scripts/tty-run.sh` (m3-plan 7.1, 7.2; Z2): s7a-lost, whose
//! kokewm takes `--debug-allow-gpu-lost` and gets five injected losses 40 s apart through its
//! IPC (`kokectl debug gpu-lost`), and the S7 acceptance run's GPU hang, whose kokewm takes
//! `--debug-rebuild-real-loss` and which starts only after the user typed `HANG`. Nothing here
//! runs the GPU hang tool: its stand-ins, as the stand-in kokectl, note how they were called.

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Stdio;

use super::sessions::{clients, config_dir, kokewm_check_config, section, session_dir, shown_file};
use super::{
    SCRIPT, ScriptRepo, command, commands, holds, kokewm_args, sourced, stdout, workspace,
};
use crate::artifacts::Artifacts;

/// The run of the GPU hang, as `tty-run.sh` names it (assembled, so that no test of this file
/// is taken for one named like it).
fn hang_run() -> String {
    ["s7", "hang"].join("-")
}

/// The GPU hang tool, as `tty-run.sh` names it.
const HANG_TOOL: &str = "target/tty-subject/session/examples/s7_hang";

/// kokewm's log of a run that listens on its IPC socket at `/run/x/kokewm.sock`.
const LISTENING: &str = "2026-10-09T01:15:00.000000Z  INFO kokewm_core::app::runtime: IPC listening path=/run/x/kokewm.sock\n";

fn executable(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// s7a-lost's losses (m3-plan 7.1): once kokewm listens and after a first look, each loss is
/// `kokectl debug gpu-lost` on kokewm's socket, through the run's kokectl (so that kokectl.log
/// keeps it); each waits for kokewm's `gpu recovered n=<n>`, and the next comes 40 s after
/// it, five in all. The driver writes its exit status to lost-driver-exit when it ends by
/// itself (Codex's C4-06). Here the clock is the stand-in `sleep`'s, and the stand-in kokectl
/// logs the recovery as kokewm would.
#[test]
fn s7a_lost_injects_five_times_forty_seconds_apart() {
    let artifacts = Artifacts::new("tty_run_s7a_lost_injects");
    let drive = |dir: &Path, recovers: bool| {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("kokewm.log"), LISTENING).unwrap();
        fs::write(dir.join("clock"), "0\n").unwrap();
        let recovered = if recovers {
            r#"n=$(grep -c 'kokectl debug gpu-lost' "$dir/calls")
echo "2026-10-09T01:16:00.000000Z  INFO kokewm_core::app::recovery: gpu recovered n=$n epoch=$n timeline_from=100 outcome=idle devices=1" >>"$dir/kokewm.log""#
        } else {
            r#"echo "2026-10-09T01:16:00.000000Z ERROR kokewm_core::app::recovery: gpu lost too often" >>"$dir/kokewm.log""#
        };
        executable(
            &dir.join("bin/kokectl"),
            &format!(
                "#!/bin/sh\ndir=$(dirname \"$0\")/..\necho \"$(cat \"$dir/clock\") socket=$KOKEWM_SOCKET kokectl $*\" >>\"$dir/calls\"\n{recovered}\n"
            ),
        );
        sourced(
            &workspace().join(SCRIPT),
            r#"dir=$1
sleep() { echo $(($(cat "$dir/clock") + ${1%.*})) >"$dir/clock"; }
start_losses "$dir" 5
wait "$losses_pid"
echo "driver $(cat "$dir/lost-driver-exit")""#,
            &[dir.to_str().unwrap()],
        )
    };

    let dir = artifacts.path("ok");
    let said = drive(&dir, true);
    assert!(said.ends_with("driver 0\n"), "{said}");
    let calls = fs::read_to_string(dir.join("calls")).unwrap();
    let expected: Vec<String> = [30, 70, 110, 150, 190]
        .iter()
        .map(|t| format!("{t} socket=/run/x/kokewm.sock kokectl debug gpu-lost"))
        .collect();
    assert_eq!(calls.lines().collect::<Vec<_>>(), expected);
    let log = fs::read_to_string(dir.join("lost.log")).unwrap();
    for note in [
        "loss 1 of 5",
        "recovered (1 of 5)",
        "loss 5 of 5",
        "recovered (5 of 5)",
        "done",
    ] {
        assert!(log.contains(note), "{note} in {log}");
    }

    let dir = artifacts.path("too-often");
    let said = drive(&dir, false);
    assert!(said.ends_with("driver 1\n"), "{said}");
    assert_eq!(
        fs::read_to_string(dir.join("calls"))
            .unwrap()
            .lines()
            .count(),
        1,
        "no loss after kokewm gave up"
    );
    assert!(
        fs::read_to_string(dir.join("lost.log"))
            .unwrap()
            .contains("gave up"),
    );
}

/// The dry run of s7a-lost (m3-plan 7.1): its kokewm takes `--debug-allow-gpu-lost`, with
/// foot, firefox (a throwaway profile), mpv's test pattern and gtk4-demo open; its own
/// kokectl is written in its directory; the dry run says how the losses come; kokewm's parser
/// takes the command line.
#[test]
fn s7a_lost_launches_kokewm_with_the_injection_flag() {
    let artifacts = Artifacts::new("tty_run_s7a_lost_launches_kokewm");
    let repo = ScriptRepo::new(&artifacts);
    let out = repo.run(&["--dry-run", "s7a-lost"]);
    let text = stdout(&out);
    artifacts.write("s7a-lost.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");

    let all = commands(&text);
    assert_eq!(all.len(), 1, "{text}");
    let (run, argv) = &all[0];
    assert_eq!(run, "s7a-lost");
    let args = kokewm_args(argv).expect("the subject");
    assert!(holds(args, &["--debug-allow-gpu-lost"]), "{args:?}");
    let started = clients(args);
    assert!(
        started
            .iter()
            .any(|c| c.starts_with("firefox --no-remote --profile ")),
        "{started:?}"
    );
    for client in ["foot ", "mpv ", "GTK_A11Y=none gtk4-demo"] {
        assert!(
            started.iter().any(|c| c.starts_with(client)),
            "{client} in {started:?}"
        );
    }
    let argv = std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
    if let Err(e) = kokewm_core::app::LaunchConfig::parse(argv) {
        panic!("s7a-lost: kokewm refuses {args:?}: {e}");
    }
    for said in [
        "injects a GPU loss 5 times while kokewm runs: the first 30 s after",
        "/bin/kokectl:",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
}

/// s7a-lost's start.txt holds the clock line the report's black times read: CLOCK_REALTIME
/// and CLOCK_MONOTONIC, in nanoseconds, read together.
#[test]
fn the_start_file_holds_the_clock_line() {
    let said = sourced(&workspace().join(SCRIPT), "clock_line", &[]);
    let line = said.trim_end();
    let fields: Vec<(&str, u128)> = line
        .strip_prefix("clock: ")
        .unwrap_or_else(|| panic!("{line}"))
        .split(' ')
        .map(|f| {
            let (key, value) = f.split_once('=').unwrap_or_else(|| panic!("{line}"));
            (key, value.parse().unwrap_or_else(|_| panic!("{line}")))
        })
        .collect();
    let keys: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["realtime_ns", "monotonic_ns"], "{line}");
    assert!(fields[0].1 > 1_700_000_000_000_000_000, "{line}");
    assert!(fields[1].1 > 0, "{line}");
}

/// The dry run of the GPU hang (m3-plan 7.2): its kokewm takes `--debug-rebuild-real-loss`
/// (a loss the driver reports is rebuilt, not injected ones) and not `--debug-allow-gpu-lost`,
/// with foot, gtk4-demo and mpv only (OBS and the browsers closed); the dry run says it asks
/// for the typed `HANG`, how the tool runs, that Wayfire must be logged out and that the tool
/// must be built; the hang runs alone in an invocation, as S7's last run.
#[test]
fn the_hang_run_launches_kokewm_with_the_real_loss_rebuild() {
    let artifacts = Artifacts::new("tty_run_hang_run_launches_kokewm");
    let repo = ScriptRepo::new(&artifacts);
    let hang = hang_run();
    let out = repo.run(&["--dry-run", &hang]);
    let text = stdout(&out);
    artifacts.write("hang.txt", &text);
    assert_eq!(out.status.code(), Some(1), "no VT, no subject: {text}");

    let all = commands(&text);
    assert_eq!(all.len(), 1, "{text}");
    let (run, argv) = &all[0];
    assert_eq!(*run, hang);
    let args = kokewm_args(argv).expect("the subject");
    assert!(holds(args, &["--debug-rebuild-real-loss"]), "{args:?}");
    assert!(
        !args.iter().any(|a| a == "--debug-allow-gpu-lost"),
        "{args:?}"
    );
    let started = clients(args);
    for client in &started {
        assert!(
            ["foot ", "mpv ", "GTK_A11Y=none gtk4-demo"]
                .iter()
                .any(|c| client.starts_with(c)),
            "only foot, gtk4-demo and mpv: {client}"
        );
    }
    for client in ["foot ", "mpv ", "GTK_A11Y=none gtk4-demo"] {
        assert!(
            started.iter().any(|c| c.starts_with(client)),
            "{client} in {started:?}"
        );
    }
    let argv = std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
    if let Err(e) = kokewm_core::app::LaunchConfig::parse(argv) {
        panic!("{hang}: kokewm refuses {args:?}: {e}");
    }
    for said in [
        format!("== before {hang}: asks the user to type HANG"),
        "runs the GPU hang tool once, 60 s after kokewm listens".to_owned(),
        "(run) Wayfire is logged out: no Wayland session of yours is live".to_owned(),
        "(run) no Wayfire or OBS process of yours runs".to_owned(),
    ] {
        assert!(text.contains(&said), "{said} in {text}");
    }
    // The dry run describes the tool's start; it prints no command line that would run it.
    assert!(!text.contains("--confirm HANG"), "{text}");
    assert!(
        text.lines().any(
            |l| l.starts_with("  FAIL  the GPU hang tool target/tty-subject/session/examples/")
        ),
        "{text}"
    );
    assert!(
        !text.contains("the desktop's VT is known"),
        "Wayfire is logged out: no desktop VT is asked for: {text}"
    );

    let out = repo.run(&["--dry-run", "s7a-lost", &hang]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("runs alone"),
        "{out:?}"
    );
}

/// m3-plan 7.2: the hang run starts only once the user typed `HANG` at the prompt (an agent
/// cannot answer for the user): anything else stops before the run; the tool's driver does not
/// start without the run's directory.
#[test]
fn tty_run_hang_run_needs_the_typed_hang() {
    let hang = hang_run();
    let ask = |typed: &str| {
        let mut child = command("bash")
            .arg("-c")
            .arg(format!(
                r#"source "$1" || exit 99
flush_input() {{ :; }}
run_one() {{ echo "run_one $1"; started=true passed=true rc=0; }}
run_all {hang}
echo "run_all $?""#
            ))
            .arg("bash")
            .arg(workspace().join(SCRIPT))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("bash runs");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(typed.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_ne!(out.status.code(), Some(99), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    for typed in ["", "hang\n", "yes\n", "HANG HANG\n"] {
        let said = ask(typed);
        assert!(!said.contains("run_one"), "{typed:?}: {said}");
        assert!(said.contains("run_all 1"), "{typed:?}: {said}");
    }
    let said = ask("HANG\n");
    assert!(said.contains(&format!("run_one {hang}")), "{said}");
    assert!(said.contains("run_all 0"), "{said}");
    for warned in ["unsaved work", "reboot", "other programs on the GPU"] {
        assert!(said.contains(warned), "{warned} in {said}");
    }
}

/// The tool's driver starts only for the run the user typed `HANG` for (`confirm_hang` notes
/// it), in the run's directory, with a tool that is there: else nothing starts.
#[test]
fn the_hang_starts_only_for_the_run_the_user_confirmed() {
    let hang = hang_run();
    let artifacts = Artifacts::new("tty_run_hang_start");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("kokewm.log"), "").unwrap();
    let tool = artifacts.path("tool");
    executable(
        &tool,
        &format!(
            "#!/bin/sh\necho called >>'{}'\n",
            artifacts.path("calls").display()
        ),
    );
    let start = |confirmed: &str, dir: &str| {
        sourced(
            &workspace().join(SCRIPT),
            &format!(
                "hang_confirmed={confirmed}\nhang_driver() {{ :; }}\nstart_hang \"$1\" \"$2\" \"$3\"; echo \"start_hang $? pid=${{hang_pid:-none}}\""
            ),
            &[&hang, dir, tool.to_str().unwrap()],
        )
    };
    let here = dir.to_str().unwrap();
    for (confirmed, dir) in [
        ("''", here),
        ("s7a-lost", here),
        (hang.as_str(), "/nonexistent"),
    ] {
        let said = start(confirmed, dir);
        assert!(
            said.contains("start_hang 1 pid=none"),
            "{confirmed} {dir}: {said}"
        );
    }
    let said = start(&hang, here);
    assert!(said.contains("start_hang 0 pid="), "{said}");
    assert!(!said.contains("pid=none"), "{said}");
    assert!(
        !artifacts.path("calls").exists(),
        "the stand-in driver ran no tool"
    );
}

/// s7-hang's pre-checks (m3-plan 7.2): none of the user's Wayland sessions is live, and no
/// Wayfire or OBS process of the user's runs (a session closing, or one started from a text
/// login, leaves no live Wayland session).
#[test]
fn the_hang_needs_wayfire_logged_out() {
    let check = |sessions: &str, running: &str| {
        sourced(
            &workspace().join(SCRIPT),
            &format!(
                "id() {{ echo 1000; }}\nlive_sessions() {{ printf '%b' '{sessions}'; }}\n\
                 pgrep() {{ printf '%b' '{running}'; [ -n '{running}' ]; }}\n\
                 precheck_logged_out; echo \"failed $failed_checks\""
            ),
            &[],
        )
    };
    let said = check(
        "4 1000 user tty 3 active\\n9 1001 user wayland 2 active\\n",
        "",
    );
    assert!(said.contains("  ok    Wayfire is logged out"), "{said}");
    assert!(
        said.contains("  ok    no Wayfire or OBS process of yours runs"),
        "{said}"
    );
    assert!(said.contains("failed 0"), "{said}");

    let said = check("2 1000 user wayland 2 active\\n", "1234 wayfire\\n");
    assert!(
        said.contains("  FAIL  Wayfire is logged out: no Wayland session of yours is live (running: session 2)"),
        "{said}"
    );
    assert!(
        said.contains("  FAIL  no Wayfire or OBS process of yours runs (running: wayfire (1234))"),
        "{said}"
    );
    assert!(said.contains("failed 2"), "{said}");
}

/// The summary of the GPU hang: how the tool ended (or that it did not run), the kernel's
/// lines that tell its reset paths apart (r0-i915.md: the hang and the reset of its context;
/// a reset of the whole chip; a failed one, which wedges the GPU; bans), and kokewm's losses.
#[test]
fn the_hang_summary_counts_the_kernels_resets() {
    let artifacts = Artifacts::new("tty_run_hang_summary");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("kernel.log"),
        "[ 100.1] i915 0000:03:00.0: [drm] GPU HANG: ecode 12:1:85dffffb, in s7_hang [4242]\n\
         [ 100.2] i915 0000:03:00.0: [drm] s7_hang[4242] context reset due to GPU hang\n\
         [ 100.3] i915 0000:03:00.0: [drm] GT0: Resetting chip for stopped heartbeat on rcs0\n",
    )
    .unwrap();
    fs::write(
        dir.join("kokewm.log"),
        "2026-10-09T01:16:00.000000Z  WARN kokewm_core::app::recovery: gpu lost cause=Driver\n\
         2026-10-09T01:16:00.500000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 epoch=1 \
         timeline_from=9 outcome=lost-retired devices=1\n",
    )
    .unwrap();
    let summary = |hang_log: &str| {
        fs::write(dir.join("hang.log"), hang_log).unwrap();
        sourced(
            &workspace().join(SCRIPT),
            "hang_summary \"$1\" \"$1/kokewm.log\"",
            &[dir.to_str().unwrap()],
        )
    };
    let said = summary("01:16:30 the tool ended with 0\n");
    assert_eq!(
        said.trim_end(),
        "GPU hang: the tool ended with 0; kernel: GPU HANG 1, context resets 1, chip resets 1, \
         failed chip resets 0, bans 0; losses kokewm logged: 1, rebuilt: 1 (hang.log; the \
         report gives S7's verdict on RealLoss::Rebuild)"
    );
    let said = summary("01:15:40 the GPU hang in 60 s\n");
    assert!(
        said.starts_with("GPU hang: the tool did not run;"),
        "{said}"
    );
}

/// A stand-in `process_start` that widens the window between starting a process and reading
/// its start time to the most a busy machine can give: asked about any process but its own
/// caller's (a process recording itself, which cannot have ended), it first waits, up to 10 s,
/// until that process has ended and is reaped, as a tool that fails at once can be.
const WIDEST_RECORD_WINDOW: &str = r#"eval "real_$(declare -f process_start)"
process_start() {
  local stat i
  read -r stat </proc/$BASHPID/stat
  read -r -a stat <<<"${stat##*) }"
  if [[ ${stat[1]} != "$1" ]]; then
    for ((i = 0; i < 1000; i++)); do
      [[ -e /proc/$1 ]] || break
      command sleep 0.01
    done
  fi
  real_process_start "$1"
}"#;

/// The tool's driver: once kokewm listens and after a first look, it runs the tool once with
/// `--confirm HANG` and `KOKEWM_S7_HANG_RUN` (only this script sets it), keeps its report in
/// hang.log, and notes what kokewm logged about the loss after it: here, a real loss rebuilt.
/// It records the tool's PID with its start time (hang-tool.pid, for stop_hang) and the
/// tool's exit status (hang-tool-exit), and, ending by itself, its own (hang-driver-exit;
/// Codex's C4-03 and C4-06): a tool that fails is recorded so.
#[test]
fn the_hang_driver_runs_the_tool_once_with_its_confirmations() {
    let hang = hang_run();
    let artifacts = Artifacts::new("tty_run_hang_driver");
    let drive = |name: &str, exit: u8| {
        let dir = artifacts.path(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("kokewm.log"), LISTENING).unwrap();
        let tool = artifacts.path(&format!("{name}-tool"));
        executable(
            &tool,
            &format!(
                "#!/bin/sh\necho \"tool $* run=$KOKEWM_S7_HANG_RUN layers=$VK_LOADER_LAYERS_DISABLE\" >>'{calls}'\necho 'fence: signaled'\n\
                 echo '2026-10-09T01:16:00.000000Z  WARN kokewm_core::app::recovery: gpu lost cause=Driver' >>'{log}'\n\
                 echo '2026-10-09T01:16:00.500000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 epoch=1 timeline_from=9 outcome=lost-retired devices=1' >>'{log}'\n\
                 exit {exit}\n",
                calls = dir.join("calls").display(),
                log = dir.join("kokewm.log").display()
            ),
        );
        let said = sourced(
            &workspace().join(SCRIPT),
            &format!(
                "sleep() {{ :; }}\n{WIDEST_RECORD_WINDOW}\nhang_confirmed=$3\n\
                 start_hang \"$3\" \"$1\" \"$2\"\nwait \"$hang_pid\"\n\
                 echo \"driver $(cat \"$1/hang-driver-exit\") tool $(cat \"$1/hang-tool-exit\")\""
            ),
            &[dir.to_str().unwrap(), tool.to_str().unwrap(), &hang],
        );
        (dir, said)
    };

    let (dir, said) = drive("run", 0);
    assert!(said.ends_with("driver 0 tool 0\n"), "{said}");
    assert_eq!(
        fs::read_to_string(dir.join("calls")).unwrap(),
        "tool --confirm HANG run=1 layers=~implicit~\n"
    );
    let log = fs::read_to_string(dir.join("hang.log")).unwrap();
    for note in [
        "the GPU hang in 60 s",
        "fence: signaled",
        "the tool ended with 0",
        "gpu lost cause=Driver",
        "gpu recovered n=1",
        "lost-retired",
        "done",
    ] {
        assert!(log.contains(note), "{note} in {log}");
    }
    let recorded = fs::read_to_string(dir.join("hang-tool.pid")).unwrap();
    let fields: Vec<&str> = recorded.split_whitespace().collect();
    assert_eq!(fields.len(), 2, "the PID and its start time: {recorded:?}");
    assert!(
        fields.iter().all(|f| f.parse::<u64>().is_ok()),
        "{recorded:?}"
    );

    let (dir, said) = drive("failed", 3);
    assert!(said.ends_with("driver 0 tool 3\n"), "{said}");
    assert!(
        fs::read_to_string(dir.join("hang.log"))
            .unwrap()
            .contains("the tool ended with 3")
    );
}

/// The tool runs only once its driver recorded it (Codex's D4-03): when the start time cannot
/// be read or hang-tool.pid cannot be written, the driver runs no tool (stop_hang could not
/// end it by its record) and records the tool's exit as failed.
#[test]
fn the_hang_driver_runs_no_tool_it_cannot_record() {
    let hang = hang_run();
    let artifacts = Artifacts::new("tty_run_hang_driver_unrecorded");
    let drive = |name: &str, prepare: &str| {
        let dir = artifacts.path(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("kokewm.log"), LISTENING).unwrap();
        let tool = artifacts.path(&format!("{name}-tool"));
        executable(
            &tool,
            &format!(
                "#!/bin/sh\necho \"tool $*\" >>'{calls}'\n",
                calls = dir.join("calls").display()
            ),
        );
        let said = sourced(
            &workspace().join(SCRIPT),
            &format!(
                "sleep() {{ :; }}\n{prepare}\nhang_confirmed=$3\n\
                 start_hang \"$3\" \"$1\" \"$2\"\nwait \"$hang_pid\"\n\
                 echo \"driver $(cat \"$1/hang-driver-exit\") tool $(cat \"$1/hang-tool-exit\")\""
            ),
            &[dir.to_str().unwrap(), tool.to_str().unwrap(), &hang],
        );
        (dir, said)
    };

    let (dir, said) = drive("unwritable", "mkdir \"$1/hang-tool.pid\"");
    assert!(!dir.join("calls").exists(), "the tool ran: {said}");
    assert!(said.ends_with("driver 0 tool 1\n"), "{said}");

    let (dir, said) = drive("no-start-time", "process_start() { return 1; }");
    assert!(!dir.join("calls").exists(), "the tool ran: {said}");
    assert!(said.ends_with("driver 0 tool 1\n"), "{said}");
    assert!(
        !dir.join("hang-tool.pid").exists(),
        "no record without a start time"
    );
}

/// A run passes only when its drivers did their part (Codex's C4-06; drivers_completed):
/// s7a-lost's loss driver ended by itself with 0 (each loss injected and rebuilt), s7-hang's
/// driver ended by itself with 0 and the tool it ran with 0. A driver the run's end cut short
/// wrote no file; a run without drivers needs none.
#[test]
fn a_run_passes_only_when_its_drivers_did_their_part() {
    let artifacts = Artifacts::new("tty_run_drivers_completed");
    // The run's losses, whether it hangs the GPU, the files its drivers left, and whether it
    // passes.
    type Case = (u32, bool, &'static [(&'static str, &'static str)], bool);
    let cases: [Case; 9] = [
        (5, false, &[("lost-driver-exit", "0\n")], true),
        (5, false, &[("lost-driver-exit", "1\n")], false),
        (5, false, &[], false),
        (
            0,
            true,
            &[("hang-driver-exit", "0\n"), ("hang-tool-exit", "0\n")],
            true,
        ),
        (
            0,
            true,
            &[("hang-driver-exit", "0\n"), ("hang-tool-exit", "124\n")],
            false,
        ),
        (0, true, &[("hang-driver-exit", "0\n")], false),
        (0, true, &[("hang-tool-exit", "0\n")], false),
        (
            0,
            true,
            &[("hang-driver-exit", "1\n"), ("hang-tool-exit", "0\n")],
            false,
        ),
        (0, false, &[], true),
    ];
    for (i, (losses, hang, files, passes)) in cases.into_iter().enumerate() {
        let dir = artifacts.path(&format!("case-{i}"));
        fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            fs::write(dir.join(name), text).unwrap();
        }
        let said = sourced(
            &workspace().join(SCRIPT),
            "losses=$2 hang=$3\nif drivers_completed \"$1\"; then echo completed; else echo \
             'not completed'; fi\ndriver_ends \"$1\"",
            &[
                dir.to_str().unwrap(),
                &losses.to_string(),
                &hang.to_string(),
            ],
        );
        assert_eq!(
            said.starts_with("completed\n"),
            passes,
            "{losses} {hang} {files:?}: {said}"
        );
        for (name, text) in files {
            assert!(
                said.contains(&format!("{name}: {}", text.trim())),
                "{name} in {said}"
            );
        }
    }
}

/// Stopping the hang ends the tool its driver started, and only it (Codex's C4-03): through
/// the driver, or, when the driver is gone, by the PID it recorded while that PID is still
/// the process it recorded (its start time). Never by name: no `pkill -x`, and a process of
/// the user's whose PID the file names with another start time is left alone.
#[test]
fn stopping_the_hang_ends_only_the_tool_its_driver_started() {
    use std::os::unix::process::ExitStatusExt as _;

    let hang = hang_run();
    let artifacts = Artifacts::new("tty_run_stop_hang");
    let tool = artifacts.path("tool");
    executable(&tool, "#!/bin/sh\necho $$ >\"$TOOL_PID\"\nexec sleep 600\n");
    let stop = |name: &str, between: &str| {
        let dir = artifacts.path(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("kokewm.log"), LISTENING).unwrap();
        sourced(
            &workspace().join(SCRIPT),
            &format!(
                r#"dir=$1 tool=$2
export TOOL_PID=$dir/tool-pid
pkill() {{ echo "pkill $*" >>"$dir/pkill"; [[ " $* " != *" -x "* ]] || return 1; command pkill "$@"; }}
alive() {{ local s; s=$(ps -o stat= -p "$1") && [[ $s != Z* ]]; }}
sleep() {{ :; }}
hang_confirmed=$3
start_hang "$3" "$dir" "$tool" >/dev/null 2>&1
for ((i = 0; i < 50; i++)); do
  [[ -s $dir/tool-pid && -s $dir/hang-tool.pid ]] && break
  command sleep 0.1
done
tool_pid=$(cat "$dir/tool-pid")
[[ -n $tool_pid ]] || {{ echo "no tool"; exit 1; }}
{between}
stop_hang "$dir"
for ((i = 0; i < 50; i++)); do
  alive "$tool_pid" || break
  command sleep 0.1
done
if alive "$tool_pid"; then echo "tool left"; kill "$tool_pid"; else echo "tool ended"; fi"#
            ),
            &[dir.to_str().unwrap(), tool.to_str().unwrap(), &hang],
        )
    };

    let said = stop("through-the-driver", "");
    artifacts.write("through-the-driver.txt", &said);
    assert!(said.ends_with("tool ended\n"), "{said}");
    let said = stop("driver-gone", "kill -KILL \"$hang_pid\"; command sleep 0.2");
    artifacts.write("driver-gone.txt", &said);
    assert!(said.ends_with("tool ended\n"), "{said}");
    for name in ["through-the-driver", "driver-gone"] {
        let calls = fs::read_to_string(artifacts.path(name).join("pkill")).unwrap_or_default();
        assert!(!calls.contains("-x"), "{name}: {calls}");
    }

    let mut stranger = std::process::Command::new("sleep")
        .arg("60")
        .stdin(Stdio::null())
        .spawn()
        .expect("sleep runs");
    let dir = artifacts.path("stranger");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("hang-tool.pid"), format!("{} 1\n", stranger.id())).unwrap();
    let said = sourced(
        &workspace().join(SCRIPT),
        "(command sleep 30) &\nhang_pid=$!\nstop_hang \"$1\"\necho stopped",
        &[dir.to_str().unwrap()],
    );
    let left = stranger.try_wait().unwrap();
    let _ = stranger.kill();
    let ended = stranger.wait().unwrap();
    assert!(said.contains("stopped"), "{said}");
    assert!(left.is_none(), "{left:?}");
    assert_eq!(ended.signal(), Some(9), "only the test's kill ended it");
}

/// What a test puts between `stop_hang`'s steps, in its python3 (`sitecustomize` on
/// `PYTHONPATH`, as `HOOK` says): `ends-between` ends the target (`HOOK_TARGET`) after its
/// start time was compared and before the signal goes, and waits until it is reaped; the
/// others take the pidfd away (`no-pidfd`: none can be opened, `no-send`: none can carry a
/// signal). Each notes in `HOOK_NOTES` what it did.
const STOP_HOOK: &str = r#"import os, signal, time

def _note(text):
    with open(os.environ["HOOK_NOTES"], "a") as f:
        f.write(text + "\n")

def _unavailable(*args):
    _note("refused")
    raise OSError(38, "Function not implemented")

_send = signal.pidfd_send_signal
_hook = os.environ.get("HOOK")
if _hook == "ends-between":
    def _ending(fd, sig, *args):
        pid = int(os.environ["HOOK_TARGET"])
        os.kill(pid, signal.SIGKILL)
        for _ in range(100):
            if not os.path.exists(f"/proc/{pid}"):
                break
            time.sleep(0.05)
        _note("ended before the signal")
        return _send(fd, sig, *args)
    signal.pidfd_send_signal = _ending
elif _hook == "no-pidfd":
    os.pidfd_open = _unavailable
elif _hook == "no-send":
    signal.pidfd_send_signal = _unavailable
"#;

/// Codex's R2-01: `stop_hang` TERMs the tool its driver recorded through a pidfd opened
/// before the start time is compared, never by the number: a tool that ends between the
/// comparison and the signal cannot be reached through that pidfd (so neither can a process
/// that took its PID after it), and nothing is sent by number. Without a pidfd (none can be
/// opened, or none can carry the signal) it does not fall back to the number: it says that it
/// could not stop the tool, in hang.log and on standard error, and the tool is left running.
#[test]
fn stopping_the_hang_signals_only_through_a_pidfd() {
    let artifacts = Artifacts::new("tty_run_stop_hang_pidfd");
    let hook = artifacts.path("hook");
    fs::create_dir_all(&hook).unwrap();
    fs::write(hook.join("sitecustomize.py"), STOP_HOOK).unwrap();
    let stop = |name: &str| {
        let dir = artifacts.path(name);
        fs::create_dir_all(&dir).unwrap();
        let said = sourced(
            &workspace().join(SCRIPT),
            r#"dir=$1
kill() { echo "kill $*" >>"$dir/kills"; builtin kill "$@"; }
( command sleep 600 </dev/null >/dev/null 2>&1 & echo $! >"$dir/target" )
target=$(cat "$dir/target")
echo "$target $(process_start "$target")" >"$dir/hang-tool.pid"
export PYTHONPATH=$2 HOOK=$3 HOOK_TARGET=$target HOOK_NOTES=$dir/notes
(command sleep 30) &
hang_pid=$!
stop_hang "$dir" 2>"$dir/stderr"
echo "stop_hang $?"
for ((i = 0; i < 20; i++)); do
  [[ -e /proc/$target ]] || break
  command sleep 0.1
done
if [[ -e /proc/$target ]]; then echo "target left"; builtin kill -KILL "$target"; else echo "target ended"; fi
echo "pid $target""#,
            &[dir.to_str().unwrap(), hook.to_str().unwrap(), name],
        );
        artifacts.write(&format!("{name}.txt"), &said);
        let target = said
            .lines()
            .find_map(|l| l.strip_prefix("pid "))
            .unwrap_or_else(|| panic!("{name}: no target: {said}"))
            .to_owned();
        let read = |file: &str| fs::read_to_string(dir.join(file)).unwrap_or_default();
        let kills = read("kills");
        assert!(
            !kills
                .lines()
                .any(|l| l.split_whitespace().any(|w| w == target)),
            "{name}: by the number: {kills}"
        );
        assert!(said.contains("stop_hang 0\n"), "{name}: {said}");
        (said, read("notes"), read("hang.log"), read("stderr"))
    };

    let (said, notes, log, stderr) = stop("ends-between");
    assert_eq!(notes, "ended before the signal\n", "{said}");
    assert!(said.contains("target ended\n"), "{said}");
    assert!(
        !log.contains("could not stop") && stderr.is_empty(),
        "{log}{stderr}"
    );

    for name in ["no-pidfd", "no-send"] {
        let (said, notes, log, stderr) = stop(name);
        assert_eq!(notes, "refused\n", "{name}: {said}");
        assert!(said.contains("target left\n"), "{name}: {said}");
        assert!(log.contains("could not stop the tool"), "{name}: {log}");
        assert!(
            stderr.contains("could not stop the GPU hang tool"),
            "{name}: {stderr}"
        );
    }
}

/// Each run's end.txt holds a clock line read as start.txt's at its end (Codex's C4-08): the
/// report places the log's times only when the two agree.
#[test]
fn the_end_file_holds_the_clock_line() {
    let artifacts = Artifacts::new("tty_run_end_file");
    let dir = artifacts.path("run");
    fs::create_dir_all(&dir).unwrap();
    let said = sourced(
        &workspace().join(SCRIPT),
        "end_record \"$1\"; echo \"end_record $?\"",
        &[dir.to_str().unwrap()],
    );
    assert!(said.contains("end_record 0"), "{said}");
    let end = fs::read_to_string(dir.join("end.txt")).unwrap_or_default();
    let clock = end
        .lines()
        .find(|l| l.starts_with("clock: "))
        .unwrap_or_else(|| panic!("no clock line in {end:?}: {said}"));
    let start = sourced(&workspace().join(SCRIPT), "clock_line", &[]);
    let keys = |line: &str| -> Vec<String> {
        line.trim()
            .split(' ')
            .skip(1)
            .map(|f| f.split_once('=').map_or(f, |(k, _)| k).to_owned())
            .collect()
    };
    assert_eq!(keys(clock), keys(&start), "{clock}");
}

/// S7a's runs (m3-plan 7.1), in order: the check first (gate B: a round trip of a later run
/// needs a kokewm log of this invocation with the kernel's CRTCs), then s7a-baseline, s7a-lost
/// and s7a-ime.
const S7A: [&str; 4] = ["s7a-check", "s7a-baseline", "s7a-lost", "s7a-ime"];

/// The dry run of S7a (m3-plan 7.1): the scenario lists its runs in order, the check first
/// (gate B); each run takes the session's configuration directory (never the user's) and the
/// three heads with DP-2 at 144 Hz; s7a-baseline ends by itself after ten minutes with foot,
/// the flood window, firefox (a throwaway profile on the local page) and mpv's test pattern,
/// and shows the flood's script; s7a-ime alone reads the input method from the session's
/// copies; the dry run copies nothing and writes nothing; kokewm takes every command line and
/// every configuration.
#[test]
fn the_dry_run_of_s7a_starts_with_its_check_and_gives_each_run_its_row() {
    let artifacts = Artifacts::new("tty_run_dry_run_of_s7a");
    let repo = ScriptRepo::new(&artifacts);
    let listed = stdout(&repo.run(&["--list"]));
    assert!(
        listed
            .lines()
            .any(|l| l == format!("s7a: {}", S7A.join(" "))),
        "{listed}"
    );
    let home = super::s6::fake_home(&artifacts);
    let out = repo.run_with(&["--dry-run", "s7a"], &[("HOME", home.as_os_str())]);
    let text = stdout(&out);
    artifacts.write("s7a.txt", &text);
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
    assert_eq!(headings, S7A, "{text}");

    let root = repo.root.canonicalize().unwrap();
    let runs = commands(&text);
    assert_eq!(runs.len(), S7A.len(), "{text}");
    for (i, (run, argv)) in runs.iter().enumerate() {
        assert_eq!(run, S7A[i]);
        let args = kokewm_args(argv).unwrap_or_else(|| panic!("{run}: no subject in {argv:?}"));
        let parsed =
            std::iter::once(OsString::from("kokewm")).chain(args.iter().map(OsString::from));
        if let Err(e) = kokewm_core::app::LaunchConfig::parse(parsed) {
            panic!("{run}: kokewm refuses {args:?}: {e}");
        }
        // Gate B: the first run is a check, which reads the kernel's CRTCs.
        assert_eq!(args.iter().any(|a| a == "--tty-check"), i == 0, "{run}");
        let config = format!("{}/{}", root.display(), session_dir("s7a", "config"));
        assert!(holds(args, &["--config-dir", &config]), "{run}: {args:?}");
        assert!(!args.iter().any(|a| a == "--connector"), "{run}: {args:?}");
        assert_eq!(
            args.iter().any(|a| a == "--debug-allow-gpu-lost"),
            *run == "s7a-lost",
            "{run}: {args:?}"
        );
    }

    let (_, argv) = &runs[1];
    let args = kokewm_args(argv).unwrap();
    assert!(holds(args, &["--exit-after", "600s"]), "{args:?}");
    let timeout = &argv[..argv.len() - args.len()];
    assert!(holds(timeout, &["--kill-after=15s", "630s"]), "{timeout:?}");
    let dir = format!(
        "{}/target/tty-runs/YYYYmmdd-HHMMSS-s7a-baseline",
        root.display()
    );
    let started = clients(args);
    for (client, words) in [
        ("foot ", vec!["--title flood", "flood.sh"]),
        (
            "firefox ",
            vec!["--no-remote", "--profile", &format!("{dir}/ff")],
        ),
        ("mpv ", vec!["testsrc2=size=1920x1080:rate=60"]),
    ] {
        assert!(
            started
                .iter()
                .any(|c| c.starts_with(client) && words.iter().all(|w| c.contains(w))),
            "{client} {words:?} in {started:#?}"
        );
    }
    let baseline = section(&text, "s7a-baseline");
    let flood = shown_file(
        baseline,
        "target/tty-runs/YYYYmmdd-HHMMSS-s7a-baseline/flood.sh",
    );
    assert!(
        flood.contains("sleep 530") && flood.contains("seq"),
        "{flood}"
    );
    let what = baseline.lines().next().unwrap();
    for asked in [
        "Alt+Mod+F",
        "kokectl debug frames",
        "Mod+drag",
        "ends by itself",
    ] {
        assert!(what.contains(asked), "{asked} in {what}");
    }

    // Each run's configuration: the input method in s7a-ime alone, on the session's copies;
    // kokewm takes each with the run's outputs.toml (DP-2 at 144 Hz).
    for (n, run) in S7A.iter().enumerate() {
        let shown = section(&text, run);
        let config_path = format!("{}/config.toml", config_dir("s7a"));
        let config = if n == 0 || !shown.contains("as the session's first run wrote it") {
            shown_file(shown, &config_path)
        } else {
            shown_file(section(&text, S7A[0]), &config_path)
        };
        let ime = config.split("[ime]").nth(1).unwrap_or_default();
        assert!(
            ime.trim_start()
                .starts_with(&format!("enabled = {}", *run == "s7a-ime")),
            "{run}: {config}"
        );
        let command = config.lines().find(|l| l.starts_with("command = "));
        if *run == "s7a-ime" {
            let copies = format!(
                "{}/target/tty-sessions/YYYYmmdd-HHMMSS-s7a/xdg",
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
            assert!(
                shown
                    .lines()
                    .next()
                    .unwrap()
                    .contains("kokectl ime restart"),
                "{shown}"
            );
        } else {
            assert_eq!(command, None, "{run}: {config}");
        }
        let outputs = shown_file(shown, &format!("{}/outputs.toml", config_dir("s7a")));
        assert!(
            outputs.contains("mode = \"3840x2160@144\""),
            "{run}: {outputs}"
        );
        let dir = artifacts.path(&format!("check-{run}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("config.toml"), &config).unwrap();
        fs::write(dir.join("outputs.toml"), &outputs).unwrap();
        let (code, said) = kokewm_check_config(&dir);
        assert_eq!(code, 0, "{run}: kokewm refuses the run's files: {said}");
    }
}

/// s7a-baseline's flood window (m3-plan 7.1): it asks for DP-2's fullscreen, waits until the
/// run's last minute and a little more (530 s of the ten), then floods itself with `seq` until
/// the run ends.
#[test]
fn the_flood_waits_for_the_last_minute_then_runs_seq() {
    let artifacts = Artifacts::new("tty_run_s7a_flood");
    let script = sourced(&workspace().join(SCRIPT), "flood_script", &[]);
    artifacts.write("flood.sh", &script);
    let bin = artifacts.path("bin");
    for program in ["sleep", "seq"] {
        executable(
            &bin.join(program),
            &format!("#!/bin/sh\necho \"{program} $*\"\n"),
        );
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = command("sh")
        .arg(artifacts.path("flood.sh"))
        .env("PATH", path)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let steps: Vec<&str> = said
        .lines()
        .filter(|l| l.starts_with("sleep ") || l.starts_with("seq "))
        .collect();
    assert_eq!(steps.len(), 2, "{said}");
    assert_eq!(steps[0], "sleep 530", "{said}");
    assert!(steps[1].starts_with("seq "), "{said}");
    let before = &said[..said.find("sleep 530").unwrap()];
    assert!(
        before.contains("DP-2") && before.contains("Alt+Mod+F"),
        "{said}"
    );
}

/// m3-plan 7.2: the GPU hang tool is built from the same tree as the subject, with its build
/// ID (`KOKEWM_BUILD_ID`): the pre-check finds the tree's ID in the tool, as in the subject,
/// without running it, so that an older build (another loop bound or calibration) does not
/// run S7's one acceptance gate.
#[test]
fn the_hang_needs_the_trees_build_of_the_tool() {
    let artifacts = Artifacts::new("tty_run_hang_tool_build");
    let repo = ScriptRepo::new(&artifacts);
    let id = repo.build_id();
    let hang = hang_run();
    let calls = artifacts.path("calls");
    let dry_run = |embedded: &str| {
        repo.write(
            HANG_TOOL,
            &format!(
                "#!/bin/sh\n# s7-hang build={embedded}\necho called >>'{}'\n",
                calls.display()
            ),
            0o755,
        );
        let text = stdout(&repo.run(&["--dry-run", &hang]));
        artifacts.write(&format!("{embedded}.txt"), &text);
        text
    };
    let built = format!("  ok    the GPU hang tool {HANG_TOOL} is built (KOKEWM_BUILD_ID=");
    let check = "the GPU hang tool is the source tree's build";

    let text = dry_run("older");
    assert!(text.lines().any(|l| l.starts_with(&built)), "{text}");
    assert!(
        text.lines()
            .any(|l| l.starts_with(&format!("  FAIL  {check} (it embeds {id})"))),
        "{text}"
    );

    let text = dry_run(&id);
    assert!(
        text.lines()
            .any(|l| l.starts_with(&format!("  ok    {check} (it embeds {id})"))),
        "{text}"
    );
    assert!(!calls.exists(), "the pre-check ran no tool");
}
