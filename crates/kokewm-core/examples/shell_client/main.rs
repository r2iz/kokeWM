// SPDX-License-Identifier: GPL-3.0-or-later
//! S11's test client of the shell protocols (m6-plan 3.48, `docs/design/m6-s11.md` 3): the
//! entry that runs testkit's wire procedures (`testkit::shell_client`) on the TTY. It
//! connects to the kokewm socket it is given (`--display NAME`, or `WAYLAND_DISPLAY`: a name
//! in `XDG_RUNTIME_DIR`, or a path), and refuses one whose server is not kokewm; the IPC
//! subscriber connects to that kokewm's IPC socket (`KOKEWM_SOCKET`, or the display's); the
//! portal's calls (S11-2) go to the session bus `DBUS_SESSION_BUS_ADDRESS` names, once the
//! display's server is found to be kokewm.
//!
//! ```text
//! shell_client [--display NAME] output-power on|off|watch NAME [--for SECONDS]
//! shell_client [--display NAME] foreign-toplevel watch [--for SECONDS]
//! shell_client [--display NAME] workspace watch [--for SECONDS]
//! shell_client [--display NAME] output-management watch [--for SECONDS]
//! shell_client [--display NAME] workspace activate --output NAME --group N
//!                                [--output NAME --group N]... [--after SECONDS] [--for SECONDS]
//! shell_client [--display NAME] ipc-subscriber [--no-read-until FILE] [--for SECONDS]
//! shell_client [--display NAME] toplevel-churn --count N
//! shell_client [--display NAME] cursor-capture NAME [--for SECONDS]
//! shell_client [--display NAME] portal screenshot|pick-color [--for SECONDS]
//! shell_client --build-id
//! ```
//!
//! It writes its records on its standard output, a JSON line each, after a first line
//! `{"build":"…"}`; a watch without `--for` records until its standard input ends. SIGTERM
//! (kokeWM's exit sends it to the clients it started) ends a watch as asked, also when its
//! connection goes once the signal came; a connection that went before any SIGTERM came is a
//! failure, whatever comes after it (the reaper's SIGTERM, once kokeWM died). A watch's and the
//! IPC subscriber's last record says how it ended (`{"event":"ended","how":…}`). It exits
//! with 0 when it did what it was asked, 2 when the control was told `failed`, 3 when what it
//! waited for was not told in time, 1 on any other failure (its reason on standard error).
//!
//! For S11 it is built with the subject's build ID, as `wsi_client` is (J-3187):
//!   KOKEWM_BUILD_ID=$(scripts/tty-run.sh --build-id) CARGO_TARGET_DIR=target/tty-subject \
//!     cargo build --offline --locked --profile session -p kokewm-core --features shell-client \
//!     --example shell_client

use std::ffi::OsStr;
use std::io::{BufRead as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

mod portal;

use kokewm_core::testkit::shell_client::{
    Command, Ended, ShellClientError, Stop, connect_ipc_to_kokewm, connect_to_kokewm,
    parse_command, run_cursor_capture, run_ipc_subscriber, run_output_power, run_toplevel_churn,
    run_watch, run_workspace_activate,
};
use nix::sys::signal::{SigSet, Signal};
use nix::sys::signalfd::{SfdFlags, SignalFd};

/// Which build this is: `KOKEWM_BUILD_ID` when it was built, as kokewm's.
const BUILD_ID: &str = match option_env!("KOKEWM_BUILD_ID") {
    Some(id) => id,
    None => "unknown",
};

/// The socket of `display`: a path, or a name in `XDG_RUNTIME_DIR`.
fn socket_of(display: &str) -> Result<PathBuf, ShellClientError> {
    if display.starts_with('/') {
        return Ok(PathBuf::from(display));
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| ShellClientError::Usage("no XDG_RUNTIME_DIR for the display".into()))?;
    Ok(PathBuf::from(runtime).join(display))
}

/// The milliseconds of CLOCK_MONOTONIC now.
fn now_ms() -> u64 {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(now.tv_sec).unwrap_or(0) * 1000
        + u64::try_from(now.tv_nsec).unwrap_or(0) / 1_000_000
}

/// Ends when the standard input does.
fn watch_input() -> Arc<AtomicBool> {
    let ended = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ended);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            if line.is_err() {
                break;
            }
        }
        flag.store(true, Ordering::Relaxed);
    });
    ended
}

/// SIGTERM, blocked in every thread (before any is started), so that no thread is cut short
/// by it, and read where the procedure asks: it stays pending from the moment it was sent, so
/// a SIGTERM sent before the connection went is seen when its failure is, and one sent after
/// it is not.
struct Term {
    pending: SignalFd,
    came: bool,
}

impl Term {
    fn watch() -> Result<Self, ShellClientError> {
        let mut term = SigSet::empty();
        term.add(Signal::SIGTERM);
        let cannot = |e| ShellClientError::Usage(format!("SIGTERM cannot be blocked: {e}"));
        term.thread_block().map_err(cannot)?;
        let pending = SignalFd::with_flags(&term, SfdFlags::SFD_NONBLOCK | SfdFlags::SFD_CLOEXEC)
            .map_err(cannot)?;
        Ok(Self {
            pending,
            came: false,
        })
    }

    /// Whether SIGTERM came, now or before.
    fn came(&mut self) -> bool {
        self.came = self.came || matches!(self.pending.read_signal(), Ok(Some(_)));
        self.came
    }
}

fn run(args: &[String]) -> Result<u8, ShellClientError> {
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, r#"{{"build":"{BUILD_ID}"}}"#)?;
    if args == ["--build-id"] {
        return Ok(0);
    }
    let (display, rest) = match args {
        [flag, display, rest @ ..] if flag == "--display" => (display.clone(), rest),
        rest => (
            std::env::var("WAYLAND_DISPLAY")
                .map_err(|_| ShellClientError::Usage("no --display or WAYLAND_DISPLAY".into()))?,
            rest,
        ),
    };
    if let [first, args @ ..] = rest
        && first == "portal"
    {
        let args = portal::parse_portal_args(args)?;
        drop(connect_to_kokewm(&socket_of(&display)?)?);
        let bus = portal::session_bus()?;
        let ended = portal::run_portal(&bus, &args, now_ms, &mut stdout)?;
        return Ok(exit_code(ended));
    }
    let command = parse_command(rest)?;
    let ended = match command {
        Command::IpcSubscriber(subscriber) => {
            let socket = koke_ipc_socket(&display)?;
            let stream = connect_ipc_to_kokewm(&socket)?;
            run_ipc_subscriber(stream, &subscriber, now_ms, &mut stdout)?
        }
        command => {
            // The recording procedures end as asked on SIGTERM; the others are ended by it.
            let records = matches!(command, Command::OutputPower(_) | Command::Watch { .. });
            let mut term = records.then(Term::watch).transpose()?;
            let mut client = connect_to_kokewm(&socket_of(&display)?)?;
            let input = watch_input();
            let go_on = || !input.load(Ordering::Relaxed);
            let stop = || {
                if term.as_mut().is_some_and(Term::came) {
                    Stop::Terminated
                } else if input.load(Ordering::Relaxed) {
                    Stop::InputEnded
                } else {
                    Stop::No
                }
            };
            match command {
                Command::OutputPower(power) => {
                    run_output_power(&mut client, &power, now_ms, stop, &mut stdout)?
                }
                Command::Watch { watched, wait } => {
                    run_watch(&mut client, watched, wait, now_ms, stop, &mut stdout)?
                }
                Command::WorkspaceActivate(activate) => {
                    run_workspace_activate(&mut client, &activate, now_ms, &mut stdout)?
                }
                Command::ToplevelChurn { count } => {
                    run_toplevel_churn(&mut client, count, now_ms, &mut stdout)?
                }
                Command::CursorCapture(capture) => {
                    run_cursor_capture(&mut client, &capture, now_ms, go_on, &mut stdout)?
                }
                Command::IpcSubscriber(_) => unreachable!("handled above"),
            }
        }
    };
    Ok(exit_code(ended))
}

/// The exit code of a procedure that ended as `ended`.
fn exit_code(ended: Ended) -> u8 {
    match ended {
        Ended::Done => 0,
        Ended::Failed => 2,
        Ended::TimedOut => 3,
    }
}

/// kokewm's IPC socket for the display `display`: `KOKEWM_SOCKET`, else the display's in
/// `XDG_RUNTIME_DIR` (`koke_ipc::address`).
fn koke_ipc_socket(display: &str) -> Result<PathBuf, ShellClientError> {
    let socket = std::env::var_os("KOKEWM_SOCKET");
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    koke_ipc::address::client_socket_path(
        socket.as_deref(),
        runtime.as_deref(),
        Some(OsStr::new(display)),
    )
    .map_err(|e| ShellClientError::Usage(format!("kokewm's IPC socket: {e}")))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("shell_client: {e}");
            ExitCode::from(1)
        }
    }
}
