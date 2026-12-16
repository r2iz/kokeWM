// SPDX-License-Identifier: GPL-3.0-or-later
//! The trampoline the processes kokeWM starts go through once it raised its open-file limit
//! (judgment-log 135, F1), as the product runs it: the built `kokewm --exec-with-open-files
//! SOFT STATUS N PATH... ARGV0 ARGS...` sets the soft limit and execs the first of the `N`
//! paths it can (past one that is not there, as `posix_spawnp` tries the candidates of `PATH`:
//! M8 R's C6-7) as `ARGV0 ARGS...` with its environment, an empty signal mask and the default
//! SIGINT, SIGTERM and SIGPIPE (Rust's runtime ignores SIGPIPE in the trampoline). What
//! stopped it it writes (the errno, 4 bytes) to the fd `STATUS`, which the program does not
//! get; without such an fd it tells nothing, and writes the error to its standard error
//! instead. 127 when no path can run, 126 when the limit cannot be set, 2 on a usage error,
//! whatever became of the standard error's reader. Each run is its own process: nothing here
//! changes this test's limits.

use std::path::Path;
use std::process::{Command, Output};

const KOKEWM: &str = env!("CARGO_BIN_EXE_kokewm");
const FLAG: &str = "--exec-with-open-files";
/// A status fd no run here opens (the trampoline then tells nothing), and its argument.
const NO_STATUS: &str = "9";

fn trampoline(args: &[&str]) -> Command {
    let mut command = Command::new(KOKEWM);
    command.arg(FLAG).args(args);
    command
}

fn run(args: &[&str]) -> Output {
    trampoline(args).output().expect("kokewm runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A `/proc/<pid>/status` signal mask line, `name` including its colon.
fn status_mask(status: &str, name: &str) -> u64 {
    let line = status
        .lines()
        .find_map(|l| l.strip_prefix(name))
        .unwrap_or_else(|| panic!("no {name} in {status:?}"));
    u64::from_str_radix(line.trim(), 16).expect("a hex mask")
}

/// Runs the trampoline with `args` after its limit and status (SOFT 1000, STATUS 9), from a
/// shell that opens fd 9 on the file `status` (not close-on-exec).
fn run_telling(status: &Path, args: &[&str]) -> Output {
    telling(status, "1000", args)
        .output()
        .expect("the shell runs")
}

/// The shell that runs the trampoline with `args` after its limit `soft` and status 9, opened
/// on the file `status` (not close-on-exec).
fn telling(status: &Path, soft: &str, args: &[&str]) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .args([
            "-c",
            r#"exec 9>>"$1"; shift; exec "$@""#,
            "sh",
            &status.display().to_string(),
            KOKEWM,
            FLAG,
            soft,
            "9",
        ])
        .args(args);
    command
}

/// `command`'s output, with a standard error whose reader is gone.
fn output_without_a_stderr_reader(command: &mut Command) -> Output {
    let (reader, writer) = std::io::pipe().expect("a pipe");
    drop(reader);
    command.stderr(writer).output().expect("it runs")
}

#[test]
fn the_program_runs_with_the_soft_limit_and_its_own_name() {
    let output = run(&[
        "1000",
        NO_STATUS,
        "1",
        "/bin/sh",
        "sh",
        "-c",
        r#"ulimit -Sn; echo "$0""#,
    ]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(stdout(&output), "1000\nsh\n");
}

#[test]
fn the_program_gets_the_default_signals_and_the_environment() {
    let output = trampoline(&[
        "1000",
        NO_STATUS,
        "1",
        "/bin/sh",
        "sh",
        "-c",
        r#"grep -E '^(SigBlk|SigIgn)' /proc/self/status; echo "kept=$KOKEWM_TEST_KEPT""#,
    ])
    .env("KOKEWM_TEST_KEPT", "yes")
    .output()
    .expect("kokewm runs");

    assert!(output.status.success(), "{output:?}");
    let status = stdout(&output);
    // SIGINT 2, SIGPIPE 13, SIGTERM 15: signal n is bit n - 1.
    let signals = (1 << 1) | (1 << 12) | (1 << 14);
    assert_eq!(status_mask(&status, "SigBlk:") & signals, 0, "{status}");
    assert_eq!(status_mask(&status, "SigIgn:") & signals, 0, "{status}");
    assert!(status.lines().any(|l| l == "kept=yes"), "{status}");
}

#[test]
fn a_program_that_cannot_run_exits_127() {
    let output = run(&[
        "1000",
        NO_STATUS,
        "1",
        "/nonexistent/kokewm-test",
        "kokewm-test",
    ]);

    assert_eq!(output.status.code(), Some(127), "{output:?}");
}

#[test]
fn a_limit_that_cannot_be_set_exits_126() {
    let output = run(&["1099511627776", NO_STATUS, "1", "/bin/true", "true"]);

    assert_eq!(output.status.code(), Some(126), "{output:?}");
}

#[test]
fn a_malformed_call_exits_2() {
    let calls: [&[&str]; 9] = [
        &[],
        &["1000"],
        &["1000", NO_STATUS, "1"],
        &["1000", NO_STATUS, "1", "/bin/true"],
        &["many", NO_STATUS, "1", "/bin/true", "true"],
        &["1000", NO_STATUS, "1", "true", "true"],
        &["1000", "2", "1", "/bin/true", "true"],
        &["1000", NO_STATUS, "0", "true"],
        &["1000", NO_STATUS, "2", "/bin/true", "true"],
    ];
    for args in calls {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        // G1c-fd-7 (W8): its usage line cannot be written, and it still exits 2.
        let output = output_without_a_stderr_reader(&mut trampoline(args));
        assert_eq!(
            output.status.code(),
            Some(2),
            "{args:?}, no reader: {output:?}"
        );
    }
}

/// M8 R's C6-7: past a path that is not there the next one runs, and the program does not
/// get the status fd (nothing is told); when none can run, the status gets the errno of the
/// last (ENOENT).
#[test]
fn the_trampoline_tries_its_paths_and_tells_what_stopped_it() {
    let dir = tempfile::tempdir().expect("a directory");
    let ran = dir.path().join("ran");
    std::fs::write(&ran, "").expect("an empty status");

    let output = run_telling(
        &ran,
        &[
            "2",
            "/nonexistent/kokewm-test",
            "/bin/sh",
            "sh",
            "-c",
            "ls -l /proc/self/fd",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let fds = stdout(&output);
    assert!(fds.contains(" 0 -> "), "the premise: the listing: {fds}");
    assert!(!fds.contains(" 9 -> "), "the program has fd 9: {fds}");
    // G1c-fd-6 (W8): nor at another number (the trampoline holds it close-on-exec).
    assert!(
        !fds.contains(&ran.display().to_string()),
        "the program has the status: {fds}"
    );
    assert_eq!(
        std::fs::read(&ran).expect("the status"),
        b"",
        "nothing told"
    );

    let failed = dir.path().join("failed");
    std::fs::write(&failed, "").expect("an empty status");
    let output = run_telling(&failed, &["1", "/nonexistent/kokewm-test", "kokewm-test"]);
    assert_eq!(output.status.code(), Some(127), "{output:?}");
    assert_eq!(
        std::fs::read(&failed).expect("the status"),
        2_i32.to_ne_bytes(),
        "ENOENT"
    );
}

/// W4's review (Codex W4C-6): what stopped the start reaches the status though standard error
/// here is a pipe nobody reads, and an exec that was tried left SIGPIPE at its default (a
/// limit that cannot be set fails the write too). kokeWM is told the errno all the same (since
/// W8 nothing is written once it was told: G1-own-2).
#[test]
fn the_errno_is_told_before_the_error_is_written() {
    let dir = tempfile::tempdir().expect("a directory");
    for (soft, path, errno) in [
        ("1000", "/nonexistent/kokewm-test", 2_i32),
        ("1099511627776", "/bin/true", 22),
    ] {
        let status = dir.path().join(format!("status-{soft}"));
        std::fs::write(&status, "").expect("an empty status");
        let (reader, writer) = std::io::pipe().expect("a pipe");
        drop(reader);
        let output = Command::new("/bin/sh")
            .args([
                "-c",
                r#"exec 9>>"$1"; shift; exec "$@""#,
                "sh",
                &status.display().to_string(),
                KOKEWM,
                FLAG,
                soft,
                "9",
                "1",
                path,
                "kokewm-test",
            ])
            .stderr(writer)
            .output()
            .expect("the shell runs");

        assert_eq!(
            std::fs::read(&status).expect("the status"),
            errno.to_ne_bytes(),
            "{soft}: {output:?}"
        );
    }
}

/// G1-own-2 = G1c-launch-1 (W8): what stopped a start that the trampoline told kokeWM goes
/// nowhere else (kokeWM logs it): nothing on standard error, whether no path ran (127) or the
/// limit could not be set (126). Without a status to tell, it writes the line.
#[test]
fn a_failure_told_to_kokewm_writes_nothing_to_standard_error() {
    let dir = tempfile::tempdir().expect("a directory");
    for (soft, path, errno, code) in [
        ("1000", "/nonexistent/kokewm-test", 2_i32, 127),
        ("1099511627776", "/bin/true", 22, 126),
    ] {
        let status = dir.path().join(format!("status-{soft}"));
        std::fs::write(&status, "").expect("an empty status");

        let output = telling(&status, soft, &["1", path, "kokewm-test"])
            .output()
            .expect("the shell runs");

        assert_eq!(
            (
                output.status.code(),
                std::fs::read(&status).expect("the status")
            ),
            (Some(code), errno.to_ne_bytes().to_vec()),
            "{soft}: {output:?}"
        );
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{soft}");
    }
    let untold = run(&[
        "1000",
        NO_STATUS,
        "1",
        "/nonexistent/kokewm-test",
        "kokewm-test",
    ]);
    assert!(
        String::from_utf8_lossy(&untold.stderr).contains("cannot run kokewm-test"),
        "{untold:?}"
    );
}

/// G1c-launch-4 (W8): a failed start ends with its exit code (127, 126), not by SIGPIPE,
/// though its standard error has no reader, whether it told kokeWM or not (a tried exec left
/// SIGPIPE at its default).
#[test]
fn a_failed_start_ends_with_its_code_though_standard_error_has_no_reader() {
    let dir = tempfile::tempdir().expect("a directory");
    for (soft, path, code) in [
        ("1000", "/nonexistent/kokewm-test", 127),
        ("1099511627776", "/bin/true", 126),
    ] {
        let status = dir.path().join(format!("status-{soft}"));
        std::fs::write(&status, "").expect("an empty status");

        let told = output_without_a_stderr_reader(&mut telling(
            &status,
            soft,
            &["1", path, "kokewm-test"],
        ));
        let untold = output_without_a_stderr_reader(&mut trampoline(&[
            soft,
            NO_STATUS,
            "1",
            path,
            "kokewm-test",
        ]));

        assert_eq!(
            (told.status.code(), untold.status.code()),
            (Some(code), Some(code)),
            "{soft}: told {told:?}, untold {untold:?}"
        );
    }
}

/// judgment-log 135.7: the fds the program is passed (not close-on-exec: a client's
/// `WAYLAND_SOCKET` at 3, a service's socket at 4) reach it through the trampoline, at the
/// same numbers. A shell opens them before it becomes kokewm.
#[test]
fn the_program_keeps_the_fds_it_was_passed() {
    let script = r#"exec 3<"$1" 4<"$2"; exec "$3" --exec-with-open-files 1000 9 1 /bin/sh sh -c 'readlink /proc/self/fd/3 /proc/self/fd/4'"#;
    let output = Command::new("/bin/sh")
        .args(["-c", script, "sh", KOKEWM, "/dev/null", KOKEWM])
        .output()
        .expect("the shell runs");

    assert!(output.status.success(), "{output:?}");
    let kokewm = std::fs::canonicalize(KOKEWM).expect("kokewm's path");
    assert_eq!(
        stdout(&output),
        format!("{}\n/dev/null\n", kokewm.display())
    );
}
