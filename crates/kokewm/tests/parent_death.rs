// SPDX-License-Identifier: GPL-3.0-or-later
//! The checking child (`kokewm --check-spirv`) and the pipeline helper (`kokewm
//! --make-pipeline`) as the built binary runs them, without a GPU: neither outlives the
//! process that started it (CX14-2). Each waits on its standard input here (a pipe the test
//! holds open), so only its parent's death can end it.
#![expect(
    clippy::disallowed_methods,
    reason = "the test waits by the wall clock for processes it does not own; no Clock to inject"
)]

use std::io::{BufRead as _, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const KOKEWM: &str = env!("CARGO_BIN_EXE_kokewm");
const FLAGS: [&str; 2] = ["--check-spirv", "--make-pipeline"];

/// Whether `pid` is gone, or a zombie its new parent has not reaped yet, within `within`.
fn gone_within(pid: i32, within: Duration) -> bool {
    let start = Instant::now();
    loop {
        let state = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| stat.get(stat.rfind(')')? + 2..)?.chars().next());
        if matches!(state, None | Some('Z')) {
            return true;
        }
        if start.elapsed() > within {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A shell (the stand-in for kokeWM) starts the program, waiting on the test's pipe; the
/// shell is killed; the program is gone soon after.
#[test]
fn the_child_and_the_helper_die_with_their_parent() {
    for flag in FLAGS {
        let (reader, writer) = std::io::pipe().expect("a pipe");
        let mut parent = Command::new("/bin/sh")
            .arg("-c")
            .arg(r#"exec 3<&0; KOKEWM_PARENT=$$ "$0" "$1" <&3 3<&- & echo $!; wait"#)
            .arg(KOKEWM)
            .arg(flag)
            .stdin(reader)
            .stdout(Stdio::piped())
            .spawn()
            .expect("the shell");
        let mut line = String::new();
        BufReader::new(parent.stdout.take().expect("its output"))
            .read_line(&mut line)
            .expect("the program's pid");
        let pid: i32 = line.trim().parse().expect("a pid");
        // Started and waiting on its input (or not yet: either way it must not outlive the
        // shell).
        std::thread::sleep(Duration::from_millis(300));
        assert!(!gone_within(pid, Duration::ZERO), "{flag}: it waits");
        parent.kill().expect("the shell killed");
        parent.wait().expect("the shell reaped");
        let gone = gone_within(pid, Duration::from_secs(2));
        drop(writer);
        assert!(gone, "{flag}: the program {pid} outlived its parent");
    }
}

/// The parent died before the program could ask to die with it: the program sees that the
/// parent it was started by (`KOKEWM_PARENT`) is not its parent, and exits at once.
#[test]
fn the_child_and_the_helper_exit_when_their_parent_is_gone_already() {
    for flag in FLAGS {
        let (reader, writer) = std::io::pipe().expect("a pipe");
        let mut program = Command::new(KOKEWM)
            .arg(flag)
            .env("KOKEWM_PARENT", "1")
            .stdin(reader)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the program");
        let start = Instant::now();
        let status = loop {
            if let Some(status) = program.try_wait().expect("its status") {
                break Some(status);
            }
            if start.elapsed() > Duration::from_secs(2) {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if status.is_none() {
            let _ = program.kill();
            let _ = program.wait();
        }
        drop(writer);
        let status = status.unwrap_or_else(|| panic!("{flag}: it still waits"));
        assert!(!status.success(), "{flag}: {status:?}");
    }
}
