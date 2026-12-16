// SPDX-License-Identifier: GPL-3.0-or-later
//! The wire procedures of S11's test client (`examples/shell_client`, feature
//! `shell-client`; m6-plan 3.48, `docs/design/m6-s11.md` 3): the example parses its
//! arguments and writes the records, and the e2e runs the same procedures against a nested
//! kokewm. The client talks only to kokewm: [`connect_to_kokewm`] refuses a socket whose
//! server is another program (the user's desktop, say).
//!
//! `output-power on|off|watch NAME`: the power control of the output named `NAME`
//! (wlr-output-power-management), its `set_mode`, and each event it receives, as a record
//! of one JSON line: `{"t":…,"output":"DP-4","event":"mode","mode":"off"}` or
//! `{"t":…,"output":"DP-4","event":"failed"}` (`t` in milliseconds of `CLOCK_MONOTONIC`).
//! The watches' and the IPC subscriber's last record says how they ended ([`ended_record`]:
//! `{"t":…,"event":"ended","how":"term"}`), so that a record cut short is told from one that
//! ran to the run's end.
//!
//! The other commands ([`Command`], [`parse_command`]): the watches of the toplevels, the
//! workspaces and the outputs ([`run_watch`]), `workspace activate` ([`run_workspace_activate`]),
//! the IPC subscriber that does not read ([`run_ipc_subscriber`]), `toplevel-churn`
//! ([`run_toplevel_churn`]) and `cursor-capture` ([`run_cursor_capture`]); their records
//! ([`toplevel_record`], [`workspace_record`], [`output_record`]) hold ids, output
//! names, states, sizes and counts, never a title.

mod activate;
mod churn;
mod cursor;
mod ending;
mod records;
mod subscriber;
mod watch;

use std::fs;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub use activate::{ActivateArgs, ActivateTarget, run_workspace_activate};
pub use churn::{CHURN_TITLE, run_toplevel_churn};
pub use cursor::{CursorCaptureArgs, run_cursor_capture};
pub use ending::{How, Stop, ended_record};
pub use records::{output_record, record, toplevel_record, workspace_record};
pub use subscriber::{SubscriberArgs, run_ipc_subscriber};
pub use watch::{Watched, run_watch};

use super::client::{
    ClientError, ClientOutputPower, OutputPowerEvent, POWER_OFF, POWER_ON, TestClient,
};

/// How often a waiting procedure reads what came.
const POLL: Duration = Duration::from_millis(50);
/// How long `on` and `off` wait for the mode they asked, unless told otherwise.
const DEFAULT_WAIT: Duration = Duration::from_secs(5);

/// Why a procedure did not do what it was asked.
#[derive(Debug, thiserror::Error)]
pub enum ShellClientError {
    /// The arguments say nothing the client does.
    #[error("{0}")]
    Usage(String),
    /// The socket cannot be reached, or its server is not kokewm.
    #[error("{0}")]
    Connect(String),
    #[error(transparent)]
    Client(#[from] ClientError),
    /// The session bus or the screenshot portal on it failed (the example's `portal`).
    #[error("{0}")]
    Bus(String),
    #[error("cannot write a record: {0}")]
    Record(#[from] io::Error),
}

/// What `output-power` does.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PowerCommand {
    /// Asks the output off, and waits for `mode(off)` (or `failed`).
    Off,
    /// Asks the output on, and waits for `mode(on)` (or `failed`).
    On,
    /// Records what the control is told, asking nothing.
    Watch,
}

/// The arguments of `output-power`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PowerArgs {
    pub command: PowerCommand,
    /// The output's `wl_output.name` (its connector, on the TTY).
    pub output: String,
    /// How long `on` and `off` wait for their mode, and `watch` records (`--for`; `watch`
    /// records until its standard input ends without it).
    pub wait: Option<Duration>,
}

/// How a procedure ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// As asked: the mode asked was told, or the watch ended.
    Done,
    /// The control was told `failed`.
    Failed,
    /// The mode asked was not told in time.
    TimedOut,
}

/// What the client is asked to do: its arguments after `--display NAME`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `output-power on|off|watch NAME [--for SECONDS]`.
    OutputPower(PowerArgs),
    /// `foreign-toplevel watch`, `workspace watch` or `output-management watch`, each
    /// `[--for SECONDS]`.
    Watch {
        watched: Watched,
        wait: Option<Duration>,
    },
    /// `workspace activate --output NAME --group N [--output NAME --group N]...
    /// [--after SECONDS] [--for SECONDS]`.
    WorkspaceActivate(ActivateArgs),
    /// `ipc-subscriber [--no-read-until FILE] [--for SECONDS]`.
    IpcSubscriber(SubscriberArgs),
    /// `toplevel-churn --count N`.
    ToplevelChurn { count: usize },
    /// `cursor-capture NAME [--for SECONDS]`.
    CursorCapture(CursorCaptureArgs),
}

/// The usage of the client's commands.
const USAGE: &str = "output-power on|off|watch NAME [--for SECONDS] | foreign-toplevel watch \
                     [--for SECONDS] | workspace watch [--for SECONDS] | output-management watch \
                     [--for SECONDS] | workspace activate --output NAME --group N... [--after \
                     SECONDS] [--for SECONDS] | ipc-subscriber [--no-read-until FILE] [--for \
                     SECONDS] | toplevel-churn --count N | cursor-capture NAME [--for SECONDS]";

/// Parses the client's command (its arguments after `--display NAME`).
pub fn parse_command(args: &[String]) -> Result<Command, ShellClientError> {
    let usage = || ShellClientError::Usage(USAGE.into());
    let watch = |watched, rest: &[String]| -> Result<Command, ShellClientError> {
        let wait = match rest {
            [] => None,
            [flag, value] if flag == "--for" => Some(seconds(flag, value)?),
            _ => return Err(usage()),
        };
        Ok(Command::Watch { watched, wait })
    };
    let words: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
    match words[..] {
        ["output-power", ..] => Ok(Command::OutputPower(parse_power_args(&args[1..])?)),
        ["foreign-toplevel", "watch"] => watch(Watched::Toplevels, &args[2..]),
        ["workspace", "watch"] => watch(Watched::Workspaces, &args[2..]),
        ["output-management", "watch"] => watch(Watched::Outputs, &args[2..]),
        ["workspace", "activate"] => parse_activate(&args[2..]).map(Command::WorkspaceActivate),
        ["ipc-subscriber", ..] => parse_subscriber(&args[1..]).map(Command::IpcSubscriber),
        ["cursor-capture", output] => {
            let wait = match &args[2..] {
                [] => None,
                [flag, value] if flag == "--for" => Some(seconds(flag, value)?),
                _ => return Err(usage()),
            };
            Ok(Command::CursorCapture(CursorCaptureArgs {
                output: output.to_owned(),
                wait,
            }))
        }
        ["toplevel-churn", "--count"] => match &args[2..] {
            [count] => count
                .parse()
                .ok()
                .filter(|&n| n > 0)
                .map(|count| Command::ToplevelChurn { count })
                .ok_or_else(|| ShellClientError::Usage(format!("--count {count}: not a count"))),
            _ => Err(usage()),
        },
        _ => Err(usage()),
    }
}

/// `--flag VALUE` as seconds.
fn seconds(flag: &str, value: &str) -> Result<Duration, ShellClientError> {
    let parsed: f64 = value
        .parse()
        .map_err(|_| ShellClientError::Usage(format!("{flag} {value}: not seconds")))?;
    Duration::try_from_secs_f64(parsed)
        .map_err(|e| ShellClientError::Usage(format!("{flag} {value}: {e}")))
}

fn parse_activate(args: &[String]) -> Result<ActivateArgs, ShellClientError> {
    let usage = || ShellClientError::Usage(USAGE.into());
    let mut targets = Vec::new();
    let mut after = Duration::ZERO;
    let mut wait = None;
    let mut rest = args;
    while let [flag, value, more @ ..] = rest {
        match flag.as_str() {
            "--output" => {
                let [group, number, more @ ..] = more else {
                    return Err(usage());
                };
                if group != "--group" {
                    return Err(usage());
                }
                let number =
                    number.parse().ok().filter(|&n| n > 0).ok_or_else(|| {
                        ShellClientError::Usage(format!("--group {number}: not one"))
                    })?;
                targets.push(ActivateTarget {
                    output: value.clone(),
                    number,
                });
                rest = more;
                continue;
            }
            "--after" => after = seconds(flag, value)?,
            "--for" => wait = Some(seconds(flag, value)?),
            _ => return Err(usage()),
        }
        rest = more;
    }
    if !rest.is_empty() || targets.is_empty() {
        return Err(usage());
    }
    Ok(ActivateArgs {
        targets,
        after,
        wait,
    })
}

fn parse_subscriber(args: &[String]) -> Result<SubscriberArgs, ShellClientError> {
    let mut read_when = None;
    let mut wait = None;
    let mut rest = args;
    while let [flag, value, more @ ..] = rest {
        match flag.as_str() {
            "--no-read-until" => read_when = Some(PathBuf::from(value)),
            "--for" => wait = Some(seconds(flag, value)?),
            _ => return Err(ShellClientError::Usage(USAGE.into())),
        }
        rest = more;
    }
    if !rest.is_empty() {
        return Err(ShellClientError::Usage(USAGE.into()));
    }
    Ok(SubscriberArgs { read_when, wait })
}

/// Parses the arguments after `output-power`: `on|off|watch NAME [--for SECONDS]`.
pub fn parse_power_args(args: &[String]) -> Result<PowerArgs, ShellClientError> {
    let usage = || ShellClientError::Usage("output-power on|off|watch NAME [--for SECONDS]".into());
    let [command, output, rest @ ..] = args else {
        return Err(usage());
    };
    let command = match command.as_str() {
        "on" => PowerCommand::On,
        "off" => PowerCommand::Off,
        "watch" => PowerCommand::Watch,
        _ => return Err(usage()),
    };
    let wait = match rest {
        [] => None,
        [flag, value] if flag == "--for" => Some(seconds(flag, value)?),
        _ => return Err(usage()),
    };
    Ok(PowerArgs {
        command,
        output: output.clone(),
        wait,
    })
}

/// The record of `event` of the control of `output` at `t_ms`: one JSON line.
pub fn power_record(t_ms: u64, output: &str, event: OutputPowerEvent) -> String {
    let output = json_string(output);
    match event {
        OutputPowerEvent::Mode(mode) => {
            let mode = match mode {
                POWER_OFF => "\"off\"".to_owned(),
                POWER_ON => "\"on\"".to_owned(),
                other => other.to_string(),
            };
            format!(r#"{{"t":{t_ms},"output":{output},"event":"mode","mode":{mode}}}"#)
        }
        OutputPowerEvent::Failed => {
            format!(r#"{{"t":{t_ms},"output":{output},"event":"failed"}}"#)
        }
    }
}

pub(crate) fn json_string(s: &str) -> String {
    let mut quoted = String::with_capacity(s.len() + 2);
    quoted.push('"');
    for c in s.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            c if u32::from(c) < 0x20 => quoted.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// Connects to the Wayland socket at `path`, served by kokewm (the peer process's name is
/// `kokewm`), and waits until the globals are bound.
pub fn connect_to_kokewm(path: &Path) -> Result<TestClient, ShellClientError> {
    Ok(TestClient::connect_stream(connect_kokewms(path)?)?)
}

/// Connects to kokewm's IPC socket at `path`, served by kokewm as its Wayland socket is.
pub fn connect_ipc_to_kokewm(path: &Path) -> Result<UnixStream, ShellClientError> {
    connect_kokewms(path)
}

/// The stream of the socket at `path`, if its server is kokewm (m6-plan 6.5: never the
/// user's desktop).
fn connect_kokewms(path: &Path) -> Result<UnixStream, ShellClientError> {
    let connect = |what: String| ShellClientError::Connect(format!("{}: {what}", path.display()));
    let stream = UnixStream::connect(path).map_err(|e| connect(e.to_string()))?;
    let peer = rustix::net::sockopt::socket_peercred(&stream)
        .map_err(|e| connect(format!("whose socket it is: {e}")))?;
    let pid = peer.pid.as_raw_nonzero();
    let comm = fs::read_to_string(format!("/proc/{pid}/comm"))
        .map_err(|e| connect(format!("the name of its server {pid}: {e}")))?;
    let comm = comm.trim_end();
    if comm != "kokewm" {
        return Err(connect(format!("its server is {comm:?}, not kokewm")));
    }
    Ok(stream)
}

/// Runs `output-power` on `client` (connected, its globals bound): records each event of
/// the control to `out` as it comes (`now_ms` the time of each), and stops as the command
/// says, when `stop` says its input ended (`watch` without `--for`), or when it is told to end;
/// its last record says how it ended ([`ended_record`]).
pub fn run_output_power(
    client: &mut TestClient,
    args: &PowerArgs,
    mut now_ms: impl FnMut() -> u64,
    mut stop: impl FnMut() -> Stop,
    out: &mut impl Write,
) -> Result<Ended, ShellClientError> {
    let ran = output_power(client, args, &mut now_ms, &mut stop, out);
    ending::end(ran, &mut now_ms, &mut stop, out)
}

fn output_power(
    client: &mut TestClient,
    args: &PowerArgs,
    now_ms: &mut impl FnMut() -> u64,
    stop: &mut impl FnMut() -> Stop,
    out: &mut impl Write,
) -> Result<(How, Ended), ShellClientError> {
    let control = client.output_power(&args.output)?;
    client.roundtrip_blocking()?;
    let start = now_ms();
    let mut recorded = 0;
    let wanted = match args.command {
        PowerCommand::Off => Some(POWER_OFF),
        PowerCommand::On => Some(POWER_ON),
        PowerCommand::Watch => None,
    };
    let mut asked = false;
    loop {
        let events = client.output_power_events(control);
        for &event in &events[recorded..] {
            writeln!(out, "{}", power_record(now_ms(), &args.output, event))?;
        }
        out.flush()?;
        let new = &events[recorded..];
        recorded = events.len();
        if new.contains(&OutputPowerEvent::Failed) {
            return Ok((How::Failed, Ended::Failed));
        }
        if let Some(mode) = wanted {
            if asked && new.contains(&OutputPowerEvent::Mode(mode)) {
                return Ok((How::Done, Ended::Done));
            }
            if !asked {
                if events.last() == Some(&OutputPowerEvent::Mode(mode)) {
                    // Already so: asked all the same (the reason is the outside's), and done.
                    ask(client, control, mode)?;
                    return Ok((How::Done, Ended::Done));
                }
                ask(client, control, mode)?;
                asked = true;
                continue;
            }
        }
        let told = stop();
        if told == Stop::Terminated {
            return Ok((How::Term, Ended::Done));
        }
        let waited = Duration::from_millis(now_ms().saturating_sub(start));
        let limit = args.wait.or(wanted.map(|_| DEFAULT_WAIT));
        if limit.is_some_and(|limit| waited >= limit) {
            return Ok(if wanted.is_some() {
                (How::Time, Ended::TimedOut)
            } else {
                (How::Time, Ended::Done)
            });
        }
        if limit.is_none() && told == Stop::InputEnded {
            return Ok((How::Done, Ended::Done));
        }
        std::thread::sleep(POLL);
        client.roundtrip_blocking()?;
    }
}

fn ask(
    client: &mut TestClient,
    control: ClientOutputPower,
    mode: u32,
) -> Result<(), ShellClientError> {
    client.set_output_power_mode(control, mode);
    client.roundtrip_blocking()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&a| a.to_owned()).collect()
    }

    #[test]
    fn the_power_arguments_parse() {
        assert_eq!(
            parse_power_args(&strings(&["off", "DP-4"])).expect("parsed"),
            PowerArgs {
                command: PowerCommand::Off,
                output: "DP-4".into(),
                wait: None
            }
        );
        assert_eq!(
            parse_power_args(&strings(&["watch", "HDMI-A-2", "--for", "1.5"]))
                .expect("parsed")
                .wait,
            Some(Duration::from_millis(1500))
        );
        for bad in [
            &["off"][..],
            &["dim", "DP-4"],
            &["on", "DP-4", "--for"],
            &["on", "DP-4", "--for", "-1"],
            &["on", "DP-4", "extra"],
        ] {
            assert!(parse_power_args(&strings(bad)).is_err(), "{bad:?}");
        }
    }

    /// The commands of m6-s11 3 parse; what they do not take is a usage error.
    #[test]
    fn the_commands_parse() {
        let parsed = |args: &[&str]| parse_command(&strings(args));
        assert_eq!(
            parsed(&["foreign-toplevel", "watch", "--for", "60"]).expect("parsed"),
            Command::Watch {
                watched: Watched::Toplevels,
                wait: Some(Duration::from_secs(60))
            }
        );
        assert_eq!(
            parsed(&["output-management", "watch"]).expect("parsed"),
            Command::Watch {
                watched: Watched::Outputs,
                wait: None
            }
        );
        assert_eq!(
            parsed(&[
                "workspace",
                "activate",
                "--output",
                "DP-4",
                "--group",
                "2",
                "--output",
                "DP-2",
                "--group",
                "3",
                "--after",
                "10"
            ])
            .expect("parsed"),
            Command::WorkspaceActivate(ActivateArgs {
                targets: vec![
                    ActivateTarget {
                        output: "DP-4".into(),
                        number: 2
                    },
                    ActivateTarget {
                        output: "DP-2".into(),
                        number: 3
                    },
                ],
                after: Duration::from_secs(10),
                wait: None,
            })
        );
        assert_eq!(
            parsed(&[
                "ipc-subscriber",
                "--no-read-until",
                "/run/x",
                "--for",
                "600"
            ])
            .expect("parsed"),
            Command::IpcSubscriber(SubscriberArgs {
                read_when: Some(PathBuf::from("/run/x")),
                wait: Some(Duration::from_secs(600)),
            })
        );
        assert_eq!(
            parsed(&["toplevel-churn", "--count", "4000"]).expect("parsed"),
            Command::ToplevelChurn { count: 4000 }
        );
        assert!(matches!(
            parsed(&["output-power", "off", "DP-4"]),
            Ok(Command::OutputPower(_))
        ));
        assert_eq!(
            parsed(&["cursor-capture", "DP-2", "--for", "900"]).expect("parsed"),
            Command::CursorCapture(CursorCaptureArgs {
                output: "DP-2".into(),
                wait: Some(Duration::from_secs(900)),
            })
        );
        for bad in [
            &[][..],
            &["workspace"],
            &["workspace", "activate"],
            &["workspace", "activate", "--output", "DP-4"],
            &["workspace", "activate", "--output", "DP-4", "--group", "0"],
            &["workspace", "activate", "--after", "1"],
            &["toplevel-churn", "--count", "0"],
            &["toplevel-churn"],
            &["ipc-subscriber", "--read"],
            &["foreign-toplevel", "watch", "--for"],
            &["seat", "watch"],
            &["cursor-capture"],
            &["cursor-capture", "DP-2", "--for"],
        ] {
            assert!(parsed(bad).is_err(), "{bad:?}");
        }
    }

    /// The records are JSON lines of ids, names and modes only (no title can be in one).
    #[test]
    fn the_records_are_json_lines() {
        assert_eq!(
            power_record(12, "DP-4", OutputPowerEvent::Mode(POWER_OFF)),
            r#"{"t":12,"output":"DP-4","event":"mode","mode":"off"}"#
        );
        assert_eq!(
            power_record(13, "DP-4", OutputPowerEvent::Mode(POWER_ON)),
            r#"{"t":13,"output":"DP-4","event":"mode","mode":"on"}"#
        );
        assert_eq!(
            power_record(14, "a\"b", OutputPowerEvent::Failed),
            r#"{"t":14,"output":"a\"b","event":"failed"}"#
        );
    }

    /// m6-plan 6.5: a socket served by another program than kokewm (here the test itself) is
    /// refused before anything is sent.
    #[test]
    fn a_socket_not_kokewms_is_refused() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("wayland-test");
        let _listener = UnixListener::bind(&path).expect("a socket");

        let refused = connect_to_kokewm(&path);

        assert!(
            matches!(&refused, Err(ShellClientError::Connect(e)) if e.contains("not kokewm")),
            "{:?}",
            refused.err()
        );
    }
}
