// SPDX-License-Identifier: GPL-3.0-or-later
//! Wall-clock deadlines for waiting on other processes (kokewm, sway, clients).

use std::io::{self, Read};
use std::process::{Command, Output, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A point in wall-clock time by which something must have happened.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Deadline {
    end: Instant,
    timeout: Duration,
}

impl Deadline {
    /// The deadline `timeout` from now.
    #[expect(
        clippy::disallowed_methods,
        reason = "e2e tests wait for real processes; nothing is injected into them"
    )]
    pub(crate) fn after(timeout: Duration) -> Self {
        Self {
            end: Instant::now() + timeout,
            timeout,
        }
    }

    /// True once the deadline has passed.
    #[expect(
        clippy::disallowed_methods,
        reason = "e2e tests wait for real processes; nothing is injected into them"
    )]
    pub(crate) fn passed(&self) -> bool {
        Instant::now() >= self.end
    }

    /// The time left until the deadline; zero once it has passed. A command run as part of
    /// a wait gets this as its own timeout, so that the wait keeps its bound.
    #[expect(
        clippy::disallowed_methods,
        reason = "e2e tests wait for real processes; nothing is injected into them"
    )]
    pub(crate) fn remaining(&self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }

    /// The timeout the deadline was made with, for failure messages.
    pub(crate) fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Calls `ready` every `interval` until it gives a value, or `None` once the deadline
    /// has passed (`ready` is called at least once, and once more at the deadline).
    pub(crate) fn poll<T>(
        &self,
        interval: Duration,
        mut ready: impl FnMut() -> Option<T>,
    ) -> Option<T> {
        loop {
            let expired = self.passed();
            if let Some(value) = ready() {
                return Some(value);
            }
            if expired {
                return None;
            }
            std::thread::sleep(interval);
        }
    }
}

/// Calls `ready` every `interval` until it gives a value, or `None` once `timeout` has
/// passed (see [`Deadline::poll`]).
pub(crate) fn poll<T>(
    timeout: Duration,
    interval: Duration,
    ready: impl FnMut() -> Option<T>,
) -> Option<T> {
    Deadline::after(timeout).poll(interval, ready)
}

/// Like [`Command::output`], but gives up after `timeout`: the command is then killed and
/// the error is `TimedOut`, so that a wedged process fails a test instead of hanging it.
pub(crate) fn output_within(command: &mut Command, timeout: Duration) -> io::Result<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().map(read_to_end);
    let stderr = child.stderr.take().map(read_to_end);
    let status = poll(timeout, Duration::from_millis(5), || {
        child.try_wait().transpose()
    });
    let Some(status) = status else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("did not end within {timeout:?}"),
        ));
    };
    let collect = |reader: Option<JoinHandle<io::Result<Vec<u8>>>>| match reader {
        Some(reader) => reader.join().expect("the pipe reader does not panic"),
        None => Ok(Vec::new()),
    };
    Ok(Output {
        status: status?,
        stdout: collect(stdout)?,
        stderr: collect(stderr)?,
    })
}

/// Reads `pipe` to its end on a thread of its own.
fn read_to_end(mut pipe: impl Read + Send + 'static) -> JoinHandle<io::Result<Vec<u8>>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).map(|_| bytes)
    })
}

#[test]
fn poll_gives_up_after_the_timeout_and_returns_early_otherwise() {
    let mut calls = 0;
    let never: Option<()> = poll(Duration::from_millis(50), Duration::from_millis(10), || {
        calls += 1;
        None
    });
    assert_eq!(never, None);
    assert!(calls >= 2, "{calls}");

    let mut n = 0;
    let third = poll(Duration::from_secs(5), Duration::from_millis(1), || {
        n += 1;
        (n == 3).then_some(n)
    });
    assert_eq!(third, Some(3));
}

#[test]
fn remaining_runs_down_to_zero() {
    let deadline = Deadline::after(Duration::from_millis(50));
    let left = deadline.remaining();
    assert!(
        left > Duration::ZERO && left <= Duration::from_millis(50),
        "{left:?}"
    );
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(deadline.remaining(), Duration::ZERO);
}

/// A wait whose attempts run commands bounded by the deadline's remaining time ends at the
/// deadline, however long the commands would take.
#[test]
fn a_poll_with_commands_bounded_by_the_remaining_time_ends_at_the_deadline() {
    let bound = Deadline::after(Duration::from_secs(5));
    let deadline = Deadline::after(Duration::from_millis(300));
    let answered = deadline.poll(Duration::from_millis(10), || {
        output_within(Command::new("sleep").arg("30"), deadline.remaining()).ok()
    });
    assert!(answered.is_none());
    assert!(!bound.passed(), "the poll ended at its deadline");
}

#[test]
fn output_within_collects_the_output_or_kills_the_command_at_the_timeout() {
    let done = output_within(
        Command::new("sh").args(["-c", "echo out; echo err >&2; exit 3"]),
        Duration::from_secs(10),
    )
    .expect("sh runs");
    assert_eq!(done.status.code(), Some(3));
    assert_eq!(
        (&done.stdout[..], &done.stderr[..]),
        (&b"out\n"[..], &b"err\n"[..])
    );

    let bound = Deadline::after(Duration::from_secs(5));
    let late = output_within(Command::new("sleep").arg("30"), Duration::from_millis(100));
    assert_eq!(
        late.map_err(|e| e.kind()).err(),
        Some(io::ErrorKind::TimedOut)
    );
    assert!(!bound.passed(), "it gave up at the timeout");
}
