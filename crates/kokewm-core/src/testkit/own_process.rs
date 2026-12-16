// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests whose subject is the whole process (its resource limits, a record the process keeps
//! once, a quiet fd table): each runs alone in a process of its own, this test binary run
//! again for that one test (`--exact NAME --test-threads=1`, exactly those arguments, with a
//! variable naming it; both must name it, so a variable left in a shared run's environment, or
//! in a run of more tests than NAME, runs nothing alone). The test's body runs only there, so
//! nothing it changes reaches the shared test process; the shared process waits for it, about
//! two minutes at most, and fails with its output if it failed.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::process::{Command, Stdio};
use std::time::Duration;

/// The variable that names the test a process runs alone for.
const ALONE: &str = "KOKEWM_TEST_ALONE";
/// How often the shared process looks whether it ended, and how many times: a test run
/// alone may take about two minutes on a machine busy with a gate.
const LOOK_EVERY: Duration = Duration::from_millis(10);
const LOOKS: u32 = 12_000;

/// Runs `body` alone in a process of its own. `module` is the test's `module_path!()` and
/// `test` its function's name: in the process run for that test, `body` runs; anywhere else
/// the test binary runs again for it alone, and this asserts that it passed.
///
/// # Panics
/// If the test failed or did not end in about two minutes (it is killed then), or did not
/// run.
pub(crate) fn run_alone(module: &str, test: &str, body: impl FnOnce()) {
    run_alone_with(module, test, &[], body);
}

/// [`run_alone`], with the variables `vars` set in the process of its own: its environment
/// (its `PATH`, say) cannot change once it runs.
///
/// # Panics
/// As [`run_alone`].
pub(crate) fn run_alone_with(
    module: &str,
    test: &str,
    vars: &[(&str, &OsStr)],
    body: impl FnOnce(),
) {
    let name = test_name(module, test);
    if alone_test().is_some_and(|alone| alone == name.as_str()) {
        body();
        return;
    }
    let dir = tempfile::tempdir().expect("a directory for the test's output");
    let out = dir.path().join("out");
    let err = dir.path().join("err");
    let exe = std::env::current_exe().expect("the test binary's path");
    let mut child = Command::new(exe)
        .args(alone_args(OsString::from(&name)))
        .envs(vars.iter().copied())
        .env(ALONE, &name)
        .stdin(Stdio::null())
        .stdout(File::create(&out).expect("the test's output"))
        .stderr(File::create(&err).expect("the test's errors"))
        .spawn()
        .expect("the test binary runs again");
    let mut status = None;
    for _ in 0..LOOKS {
        status = child.try_wait().expect("the test's status");
        if status.is_some() {
            break;
        }
        std::thread::sleep(LOOK_EVERY);
    }
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let read = |path| std::fs::read_to_string(path).unwrap_or_default();
    let (out, err) = (read(&out), read(&err));
    match status {
        Some(status) if status.success() && out.contains(" 1 passed;") => {}
        Some(status) => panic!("{name} run alone failed ({status}):\n{out}\n{err}"),
        None => panic!("{name} run alone did not end in {LOOKS} looks:\n{out}\n{err}"),
    }
}

/// The variables that give a test run alone ([`run_alone_with`]) directories of its own: its
/// `HOME`, `XDG_RUNTIME_DIR` and XDG base directories, created in a fresh directory under the
/// workspace's `target/` (short, for `sun_path`), which lives as long as the `TempDir`.
pub(crate) fn own_dirs() -> (tempfile::TempDir, Vec<(&'static str, OsString)>) {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/alone-tests");
    std::fs::create_dir_all(&base).expect("the base directory");
    let base = base.canonicalize().expect("an absolute base directory");
    let dir = tempfile::Builder::new()
        .prefix("d-")
        .tempdir_in(base)
        .expect("a directory of the test's own");
    let vars = [
        ("HOME", "home"),
        ("XDG_RUNTIME_DIR", "run"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_DATA_HOME", "data"),
    ]
    .map(|(name, sub)| {
        let path = dir.path().join(sub);
        std::fs::create_dir(&path).expect("a directory of the test's own");
        (name, path.into_os_string())
    });
    (dir, vars.to_vec())
}

/// Whether this process runs a test alone (`run_alone`): what only such a test may do to
/// the process asserts it.
pub(crate) fn alone_now() -> bool {
    alone_test().is_some()
}

/// The test this process runs alone ([`alone_for`] of this process).
fn alone_test() -> Option<OsString> {
    alone_for(std::env::var_os(ALONE), std::env::args_os())
}

/// The arguments, after the program's name, of a test binary run for the test `name` alone.
fn alone_args(name: OsString) -> [OsString; 3] {
    ["--exact".into(), name, "--test-threads=1".into()]
}

/// The test a process with the variable `var` and the arguments `args` runs alone: the one
/// the variable names when the process was run for it alone ([`alone_args`], exactly: no
/// other test, no other argument), not a value that only leaked into the environment of a
/// shared run.
fn alone_for(var: Option<OsString>, args: impl IntoIterator<Item = OsString>) -> Option<OsString> {
    let var = var?;
    let run_for_it = args.into_iter().skip(1).eq(alone_args(var.clone()));
    run_for_it.then_some(var)
}

/// The test's name as the test binary takes it: its path in the crate, without the crate's.
fn test_name(module: &str, test: &str) -> String {
    let path = module.split_once("::").map_or("", |(_, path)| path);
    if path.is_empty() {
        test.to_owned()
    } else {
        format!("{path}::{test}")
    }
}

#[cfg(test)]
mod tests {
    use super::test_name;

    /// judgment-log 135.7: a process runs a test alone only when it was run for that test
    /// (`--exact NAME`) and the variable names it; a value that leaked into a shared run's
    /// environment does not make it run alone.
    #[test]
    fn a_process_runs_alone_only_the_test_it_was_run_for() {
        use std::ffi::OsString;

        let alone = |var: Option<&str>, args: &[&str]| {
            super::alone_for(var.map(OsString::from), args.iter().map(OsString::from))
        };
        let name = "app::fd_limit::tests::raise";
        let run_for_it = ["kokewm_core-1", "--exact", name, "--test-threads=1"];

        assert_eq!(alone(Some(name), &run_for_it), Some(OsString::from(name)));
        assert_eq!(
            alone(Some(name), &["kokewm_core-1"]),
            None,
            "a leaked value"
        );
        assert_eq!(
            alone(Some(name), &["kokewm_core-1", "--exact", "app::other"]),
            None,
            "run for another test"
        );
        assert_eq!(
            alone(Some(name), &["kokewm_core-1", name]),
            None,
            "a filter, not --exact"
        );
        assert_eq!(alone(None, &run_for_it), None, "no variable");
        assert_eq!(
            alone(
                Some(name),
                &[
                    "kokewm_core-1",
                    "--exact",
                    name,
                    "app::other",
                    "--test-threads=1"
                ]
            ),
            None,
            "a shared run of another test too"
        );
        assert_eq!(
            alone(
                Some(name),
                &[
                    "kokewm_core-1",
                    "--exact",
                    name,
                    "--test-threads=1",
                    "--ignored"
                ]
            ),
            None,
            "a run of other arguments"
        );
    }

    #[test]
    fn a_tests_name_is_its_path_in_the_crate() {
        assert_eq!(
            test_name("kokewm_core::app::fd_limit::tests", "raise"),
            "app::fd_limit::tests::raise"
        );
        assert_eq!(test_name("kokewm_core", "top"), "top");
    }

    /// The body runs in the process of its own only (the shared process sees it pass).
    #[test]
    fn a_body_runs_only_in_its_own_process() {
        let mut ran = false;
        super::run_alone(
            module_path!(),
            "a_body_runs_only_in_its_own_process",
            || ran = true,
        );
        assert_eq!(ran, super::alone_now());
    }
}
