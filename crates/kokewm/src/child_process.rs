// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests whose subject is how the process ends (a panic's output and its exit code): each
//! runs its body in a child process, this test binary run again for that one test
//! (`--exact NAME --test-threads=1`, exactly those arguments, with a variable naming it; both
//! must name it, so a variable left in a shared run's environment runs nothing as a child).
//! The child runs without libtest's capture, so the default panic hook writes to fd 2 as in
//! the product. The parent waits about two minutes at most, as kokewm-core's
//! `testkit::own_process` does, and kills a child that has not ended by then.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// The variable that names the test a child process runs for.
const CHILD: &str = "KOKEWM_TEST_CHILD";
/// How often the parent looks whether the child ended, and how many times.
const LOOK_EVERY: Duration = Duration::from_millis(10);
const LOOKS: u32 = 12_000;

/// How a child process ended, and what it wrote.
pub(crate) struct Ended {
    /// Its exit code; `None` when a signal ended it.
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "exit code {:?}\nstdout:\n{}\nstderr:\n{}",
            self.code, self.stdout, self.stderr
        )
    }
}

/// Whether this process is the child run for the test `test` of `module` (the test's
/// `module_path!()`).
pub(crate) fn is_child(module: &str, test: &str) -> bool {
    let name = test_name(module, test);
    std::env::var_os(CHILD).is_some_and(|child| child == name.as_str())
        && std::env::args_os().skip(1).eq(child_args(&name))
}

/// Runs the test `test` of `module` in a child process, after `configure` has set up its
/// command (its environment, say), and returns how it ended.
///
/// # Panics
/// If the child does not end in about two minutes (it is killed then), with what it wrote.
pub(crate) fn run_child(module: &str, test: &str, configure: impl FnOnce(&mut Command)) -> Ended {
    let name = test_name(module, test);
    let dir = tempfile::tempdir().expect("a directory for the child's output");
    let out = dir.path().join("out");
    let err = dir.path().join("err");
    let mut command = Command::new(std::env::current_exe().expect("the test binary's path"));
    command
        .args(child_args(&name))
        .env(CHILD, &name)
        .env("RUST_TEST_NOCAPTURE", "1")
        .stdin(Stdio::null())
        .stdout(File::create(&out).expect("the child's output"))
        .stderr(File::create(&err).expect("the child's errors"));
    configure(&mut command);
    let mut child = command.spawn().expect("the test binary runs again");
    let mut status = None;
    for _ in 0..LOOKS {
        status = child.try_wait().expect("the child's status");
        if status.is_some() {
            break;
        }
        std::thread::sleep(LOOK_EVERY);
    }
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let read =
        |path: &Path| String::from_utf8_lossy(&fs::read(path).unwrap_or_default()).into_owned();
    let ended = Ended {
        code: status.and_then(|status| status.code()),
        stdout: read(&out),
        stderr: read(&err),
    };
    assert!(
        status.is_some(),
        "{name} did not end in {LOOKS} looks and was killed: {ended}"
    );
    ended
}

/// The arguments, after the program's name, of the test binary run for the test `name`.
fn child_args(name: &str) -> [OsString; 3] {
    ["--exact".into(), name.into(), "--test-threads=1".into()]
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
