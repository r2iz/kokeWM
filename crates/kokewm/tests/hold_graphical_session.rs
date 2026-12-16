// SPDX-License-Identifier: GPL-3.0-or-later
//! The process of the unit that holds the user's graphical session (fix 4; CX4-1) as the
//! product runs it: the built `kokewm --hold-graphical-session PID START` lives while the
//! process of that number and start time lives and ends with it; it ends at once when the
//! number is another process's (the process it named ended and the number was used again).
//! A sleeping child stands in for kokeWM; nothing here reaches a service manager.

use std::process::{Child, Command, ExitStatus};
use std::thread::sleep;
use std::time::Duration;

const KOKEWM: &str = env!("CARGO_BIN_EXE_kokewm");
const FLAG: &str = "--hold-graphical-session";
/// How often, and how many times, a test looks for a change it waits for (about 10 s, on a
/// machine busy with a gate).
const LOOK_EVERY: Duration = Duration::from_millis(50);
const LOOKS: u32 = 200;

/// A child process, killed and reaped at its drop at the latest.
struct Running(Child);

impl Running {
    fn sleeper() -> Self {
        Self(Command::new("sleep").arg("60").spawn().expect("sleep"))
    }

    fn holder(pid: u32, start: u64) -> Self {
        let child = Command::new(KOKEWM)
            .args([FLAG, &pid.to_string(), &start.to_string()])
            .spawn()
            .expect("kokewm");
        Self(child)
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }

    fn still_runs(&mut self) -> bool {
        self.0.try_wait().expect("its status").is_none()
    }

    /// How it ended, if it ends within [`LOOKS`] looks.
    fn ended(&mut self) -> Option<ExitStatus> {
        for _ in 0..LOOKS {
            if let Some(status) = self.0.try_wait().expect("its status") {
                return Some(status);
            }
            sleep(LOOK_EVERY);
        }
        None
    }

    /// Kills and reaps it.
    fn end(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end();
    }
}

/// The start time of the process `pid`: field 22 of its `/proc/<pid>/stat`, counted past the
/// name in parentheses.
fn start_of(pid: u32) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("its stat");
    let after_name = &stat[stat.rfind(')').expect("the name's end") + 1..];
    let start = after_name.split_whitespace().nth(22 - 3).expect("field 22");
    start.parse().expect("a number")
}

/// The name (`comm`) of the process `pid` once it is `name`, or the last one seen.
fn named(pid: u32, name: &str) -> String {
    let mut seen = String::new();
    for _ in 0..LOOKS {
        seen = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if seen.trim_end() == name {
            break;
        }
        sleep(LOOK_EVERY);
    }
    seen.trim_end().to_owned()
}

/// While the process lives, so does the holder, under a name of its own that
/// `pgrep -x kokewm` does not match; once the process ends, the holder ends, successfully.
#[test]
fn the_holder_lives_while_the_process_lives_and_ends_with_it() {
    let mut watched = Running::sleeper();
    let mut holder = Running::holder(watched.pid(), start_of(watched.pid()));

    assert_eq!(named(holder.pid(), "kokewm-hold"), "kokewm-hold");
    sleep(Duration::from_millis(300));
    assert!(holder.still_runs(), "it holds while the process lives");
    watched.end();

    let status = holder.ended().expect("it ends with the process");
    assert!(status.success(), "{status}");
}

/// CX4R-1: the holder ends when the process ends, before anyone reaps it. The number is still
/// taken then (by the zombie), as it would be by a process that took the number again: a
/// holder that watched the number alone would not end.
#[test]
fn the_holder_ends_before_the_process_is_reaped() {
    let mut watched = Running::sleeper();
    let start = start_of(watched.pid());
    let mut holder = Running::holder(watched.pid(), start);
    assert_eq!(named(holder.pid(), "kokewm-hold"), "kokewm-hold");
    sleep(Duration::from_millis(300));
    assert!(holder.still_runs(), "it holds while the process lives");

    watched.0.kill().expect("the sleeper killed");

    let status = holder
        .ended()
        .expect("it ends before the process is reaped");
    assert!(status.success(), "{status}");
    assert_eq!(
        start_of(watched.pid()),
        start,
        "the unreaped sleeper still holds the number"
    );
}

/// CX4-1: the number is another process's now, one that started later than the process the
/// holder was given: the holder ends at once, while the process of that number lives on.
#[test]
fn the_holder_of_a_number_another_process_took_ends_at_once() {
    let mut taker = Running::sleeper();
    let earlier = start_of(taker.pid()) - 1;

    let mut holder = Running::holder(taker.pid(), earlier);

    let status = holder.ended().expect("it ends at once");
    assert!(status.success(), "{status}");
    assert!(taker.still_runs(), "the taker lives on");
}

#[test]
fn the_holder_refuses_arguments_it_cannot_read() {
    for args in [
        &[FLAG][..],
        &[FLAG, "4242"],
        &[FLAG, "x", "1"],
        &[FLAG, "4242", "1", "more"],
    ] {
        let status = Command::new(KOKEWM).args(args).status().expect("kokewm");
        assert_eq!(status.code(), Some(2), "{args:?}");
    }
}
