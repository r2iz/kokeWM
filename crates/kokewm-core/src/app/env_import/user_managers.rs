// SPDX-License-Identifier: GPL-3.0-or-later
//! The real service managers of the user: the systemd user manager (`systemctl --user`,
//! `systemd-run --user`) and the session bus's activation environment
//! (`dbus-update-activation-environment`), reached from kokeWM's own environment. The bus
//! cannot unset a variable: one that was unset before the import keeps the session's value
//! there (systemd's is unset).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt as _;
use std::path::Path;
use std::time::Duration;

use koke_time::Clock as _;

use super::session_holder::Process;
use super::{ActivationEnv, ImportError};
use crate::app::clock::MonotonicClock;
use crate::app::launch::helper_command::{HelperError, run_helper};

/// How long each command may take before it is killed.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const SYSTEMCTL: &str = "systemctl";
const DBUS_UPDATE: &str = "dbus-update-activation-environment";
const SYSTEMD_RUN: &str = "systemd-run";
/// The user's graphical session: xdg-desktop-portal-gnome's unit requires it (`Requisite=`)
/// and stops with it, and it can only be pulled in by another unit.
const GRAPHICAL_SESSION: &str = "graphical-session.target";
/// What a session sets up before the graphical session (systemd.special(7)); it orders
/// itself before [`GRAPHICAL_SESSION`] and, like it, can only be pulled in by another unit.
const GRAPHICAL_SESSION_PRE: &str = "graphical-session-pre.target";

/// The user's systemd manager and session bus.
#[derive(Debug, Default)]
pub(crate) struct UserManagers;

impl ActivationEnv for UserManagers {
    fn values(&mut self, keys: &[OsString]) -> Result<Vec<Option<OsString>>, ImportError> {
        let listing = run(SYSTEMCTL, &["--user".into(), "show-environment".into()])?;
        let env = parse_environment(&listing)?;
        Ok(keys.iter().map(|key| env.get(key).cloned()).collect())
    }

    fn apply(&mut self, vars: &[(OsString, Option<OsString>)]) -> Result<(), ImportError> {
        for (program, args) in commands(vars) {
            run(program, &args)?;
        }
        Ok(())
    }

    fn stop_units(&mut self, units: &[&str]) -> Result<(), ImportError> {
        let (program, args) = stop_command(units);
        run(program, &args).map(drop)
    }

    fn start_graphical_session(&mut self) -> Result<String, ImportError> {
        hold_graphical_session(run)
    }
}

/// Starts, through `run`, the unit that holds the graphical session for this process
/// ([`session_command`] with this process's executable and this process), and returns the
/// unit's name; a command that fails is the error.
fn hold_graphical_session(
    run: impl FnOnce(&'static str, &[OsString]) -> Result<Vec<u8>, ImportError>,
) -> Result<String, ImportError> {
    let exe = std::env::current_exe().map_err(ImportError::Holder)?;
    let holder = Process::this().map_err(ImportError::Holder)?;
    let (program, args) = session_command(&exe, holder);
    run(program, &args)?;
    Ok(session_unit(holder.pid()))
}

/// The unit that holds the graphical session for the process `holder`: one per kokeWM
/// process.
fn session_unit(holder: u32) -> String {
    format!("kokewm-graphical-session-{holder}.service")
}

/// The command that starts [`session_unit`]: a transient service bound to
/// [`GRAPHICAL_SESSION`] and ordered before it, as a compositor's session unit is, so that
/// the target is up while the service runs and stops once nothing needs it. It also wants
/// [`GRAPHICAL_SESSION_PRE`], unordered: the target waits for the pre target's services,
/// `systemd-run` does not. Its process is kokewm's holder (`exe`, the running kokewm), which
/// ends when `holder` ends, however it ends (`session_holder`); the path is passed as it is,
/// no `$` in it expanded. `systemd-run` waits for the start (`exec`: until the holder runs);
/// `--collect` unloads a unit that failed.
fn session_command(exe: &Path, holder: Process) -> (&'static str, Vec<OsString>) {
    let pid = holder.pid();
    let options = [
        "--user".to_owned(),
        format!("--unit={}", session_unit(pid)),
        format!("--description=Graphical session of kokeWM (pid {pid})"),
        "--collect".to_owned(),
        "--service-type=exec".to_owned(),
        "--expand-environment=no".to_owned(),
        format!("--property=BindsTo={GRAPHICAL_SESSION}"),
        format!("--property=Before={GRAPHICAL_SESSION}"),
        format!("--property=Wants={GRAPHICAL_SESSION_PRE}"),
    ];
    let args = options
        .into_iter()
        .map(OsString::from)
        .chain([exe.as_os_str().to_owned()])
        .chain(holder.holder_args())
        .collect();
    (SYSTEMD_RUN, args)
}

/// The command that stops `units` without waiting for them.
fn stop_command(units: &[&str]) -> (&'static str, Vec<OsString>) {
    let args = ["--user", "--no-block", "stop"]
        .iter()
        .chain(units)
        .map(OsString::from)
        .collect();
    (SYSTEMCTL, args)
}

/// Runs `program` with `args` in kokeWM's environment, as a helper command
/// (`app::launch::helper_command`), and returns its standard output; it is killed after
/// [`COMMAND_TIMEOUT`]. What it says on its standard error is logged (DEBUG), and is the
/// reason of its failure.
fn run(program: &'static str, args: &[OsString]) -> Result<Vec<u8>, ImportError> {
    let deadline = MonotonicClock
        .now()
        .checked_add(COMMAND_TIMEOUT)
        .expect("a deadline within the monotonic clock's range");
    let argv: Vec<OsString> = std::iter::once(OsString::from(program))
        .chain(args.iter().cloned())
        .collect();
    let ran = match run_helper(&argv, std::env::vars_os(), deadline) {
        Ok(ran) => ran,
        Err(HelperError::Timeout) => {
            return Err(ImportError::Timeout {
                program,
                timeout: COMMAND_TIMEOUT,
            });
        }
        Err(source) => return Err(ImportError::Spawn { program, source }),
    };
    let message = String::from_utf8_lossy(&ran.stderr);
    let message = message.trim();
    if !message.is_empty() {
        tracing::debug!(program, message, "a service manager's command said");
    }
    if !ran.status.success() {
        return Err(ImportError::Failed {
            program,
            status: if message.is_empty() {
                ran.status.to_string()
            } else {
                format!("{}: {message}", ran.status)
            },
        });
    }
    Ok(ran.stdout)
}

/// The environment `systemctl --user show-environment` lists: a `KEY=value` line each. A
/// value that holds a character the shell would take is quoted as `$'…'` (`KEY=$'value'`;
/// older systemd quoted the whole line, `$'KEY=value'`, which is read too). The key is a
/// name, which needs no quote; an unquoted value never starts with `$'`, which systemd
/// would quote.
fn parse_environment(listing: &[u8]) -> Result<BTreeMap<OsString, OsString>, ImportError> {
    let unreadable = |line: &[u8]| ImportError::Unreadable(String::from_utf8_lossy(line).into());
    let mut env = BTreeMap::new();
    for line in listing.split(|&b| b == b'\n').filter(|l| !l.is_empty()) {
        let text = match line.strip_prefix(b"$'") {
            Some(quoted) => unquote(quoted).ok_or_else(|| unreadable(line))?,
            None => line.to_vec(),
        };
        let equals = text
            .iter()
            .position(|&b| b == b'=')
            .ok_or_else(|| unreadable(line))?;
        let (key, value) = (&text[..equals], &text[equals + 1..]);
        let value = match value.strip_prefix(b"$'") {
            Some(quoted) if !line.starts_with(b"$'") => {
                unquote(quoted).ok_or_else(|| unreadable(line))?
            }
            _ => value.to_vec(),
        };
        env.insert(OsString::from_vec(key.to_vec()), OsString::from_vec(value));
    }
    Ok(env)
}

/// The text of a `$'…'` quote after its `$'`, which must end with the quote: the backslash
/// escapes systemd writes, or `None` for another.
fn unquote(quoted: &[u8]) -> Option<Vec<u8>> {
    let quoted = quoted.strip_suffix(b"'")?;
    let mut text = Vec::with_capacity(quoted.len());
    let mut bytes = quoted.iter().copied().peekable();
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            text.push(b);
            continue;
        }
        let escaped = match bytes.next()? {
            b'a' => 0x07,
            b'b' => 0x08,
            b'e' => 0x1b,
            b'f' => 0x0c,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 0x0b,
            b @ (b'\\' | b'\'' | b'"') => b,
            b'x' => {
                let mut value = 0_u8;
                for _ in 0..2 {
                    let digit = char::from(*bytes.peek()?).to_digit(16)?;
                    bytes.next();
                    value = value * 16 + u8::try_from(digit).ok()?;
                }
                value
            }
            first @ b'0'..=b'7' => {
                let mut value = u32::from(first - b'0');
                for _ in 0..2 {
                    match bytes.peek() {
                        Some(&digit @ b'0'..=b'7') => {
                            bytes.next();
                            value = value * 8 + u32::from(digit - b'0');
                        }
                        _ => break,
                    }
                }
                u8::try_from(value).ok()?
            }
            _ => return None,
        };
        text.push(escaped);
    }
    Some(text)
}

/// The commands that apply `vars`: systemd's sets, systemd's unsets, then the bus's sets.
fn commands(vars: &[(OsString, Option<OsString>)]) -> Vec<(&'static str, Vec<OsString>)> {
    let assignments: Vec<OsString> = vars
        .iter()
        .filter_map(|(key, value)| {
            let mut assignment = key.clone();
            assignment.push("=");
            assignment.push(value.as_ref()?);
            Some(assignment)
        })
        .collect();
    let unset: Vec<OsString> = vars
        .iter()
        .filter(|(_, value)| value.is_none())
        .map(|(key, _)| key.clone())
        .collect();
    let systemd = |verb: &str, args: &[OsString]| {
        let head = ["--user".into(), verb.into()];
        (
            SYSTEMCTL,
            head.into_iter().chain(args.iter().cloned()).collect(),
        )
    };
    let mut commands = Vec::new();
    if !assignments.is_empty() {
        commands.push(systemd("set-environment", &assignments));
    }
    if !unset.is_empty() {
        commands.push(systemd("unset-environment", &unset));
    }
    if !assignments.is_empty() {
        commands.push((DBUS_UPDATE, assignments));
    }
    commands
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::Path;

    use nix::sys::signal::{SigSet, SigmaskHow, Signal, pthread_sigmask};

    use super::{
        DBUS_UPDATE, SYSTEMCTL, SYSTEMD_RUN, commands, hold_graphical_session, parse_environment,
        run, session_command, session_unit, stop_command,
    };
    use crate::app::env_import::ImportError;
    use crate::app::env_import::session_holder::Process;

    fn os(s: &str) -> OsString {
        s.into()
    }

    /// Z19 (ADR-014, ADR-020 decision 3): the commands run with an empty signal mask,
    /// whatever the thread that runs them blocks (kokeWM's loop blocks SIGINT, SIGTERM,
    /// SIGHUP and SIGCHLD); `run` hands back the standard output of one that copies its
    /// mask.
    #[test]
    fn a_command_runs_with_an_empty_signal_mask() {
        let blocked = SigSet::from_iter([
            Signal::SIGINT,
            Signal::SIGTERM,
            Signal::SIGHUP,
            Signal::SIGCHLD,
        ]);
        let mut previous = SigSet::empty();
        pthread_sigmask(SigmaskHow::SIG_BLOCK, Some(&blocked), Some(&mut previous)).unwrap();

        let ran = run(
            "/bin/sh",
            &[os("-c"), os("grep '^SigBlk:' /proc/self/status")],
        );
        pthread_sigmask(SigmaskHow::SIG_SETMASK, Some(&previous), None).unwrap();

        let line = String::from_utf8(ran.unwrap()).unwrap();
        let mask = line
            .trim()
            .strip_prefix("SigBlk:")
            .expect("the SigBlk line");
        assert_eq!(u64::from_str_radix(mask.trim(), 16), Ok(0), "{line}");
    }

    /// A command that fails is the import's error, with how it ended.
    #[test]
    fn a_failing_command_is_an_error_with_its_status() {
        let ran = run("/bin/sh", &[os("-c"), os("exit 3")]);

        match ran {
            Err(ImportError::Failed { program, status }) => {
                assert_eq!(program, "/bin/sh");
                assert!(status.contains('3'), "{status}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reads_plain_and_quoted_lines() {
        let listing = b"HOME=/home/u\n\
            $'QT_IM_MODULES=wayland;fcitx'\n\
            XMODIFIERS=@im=fcitx\n\
            $'QUOTED=it\\'s a \\\\ and\\na\\033[m \\x41'\n\
            EMPTY=\n";

        let env = parse_environment(listing).expect("readable");

        let expected = [
            ("EMPTY", ""),
            ("HOME", "/home/u"),
            ("QT_IM_MODULES", "wayland;fcitx"),
            ("QUOTED", "it's a \\ and\na\u{1b}[m A"),
            ("XMODIFIERS", "@im=fcitx"),
        ];
        let expected = expected.iter().map(|&(k, v)| (os(k), os(v))).collect();
        assert_eq!(env, expected);
    }

    /// B10-X1: systemd quotes only the value (`KEY=$'value'`, its `print_variable`); the
    /// value is read unquoted, so that the restore never writes a literal `$'…'` into the
    /// manager. A line quoted whole (older systemd) is still read.
    #[test]
    fn reads_lines_whose_value_systemd_quoted() {
        let listing = b"QT_IM_MODULES=$'wayland;fcitx'\n\
            XMODIFIERS=@im=fcitx\n\
            $'OLD=a b'\n\
            ESCAPED=$'it\\'s $HOME\\n'\n";

        let env = parse_environment(listing).expect("readable");

        let expected = [
            ("ESCAPED", "it's $HOME\n"),
            ("OLD", "a b"),
            ("QT_IM_MODULES", "wayland;fcitx"),
            ("XMODIFIERS", "@im=fcitx"),
        ];
        let expected = expected.iter().map(|&(k, v)| (os(k), os(v))).collect();
        assert_eq!(env, expected);
    }

    /// A line it cannot read is not guessed at: the import would restore a wrong value.
    #[test]
    fn refuses_a_listing_it_cannot_read() {
        for listing in [
            &b"$'A=\\q'\n"[..],
            b"NO_EQUALS\n",
            b"$'A=unterminated\n",
            b"KEY=$'unterminated\n",
            b"KEY=$'\\q'\n",
        ] {
            assert!(
                parse_environment(listing).is_err(),
                "{:?}",
                String::from_utf8_lossy(listing)
            );
        }
    }

    /// The units are stopped without waiting for them (a portal's stop may take long; the
    /// loop does not wait), each started again by the next request for its name.
    #[test]
    fn units_are_stopped_without_waiting() {
        assert_eq!(
            stop_command(&["a.service", "b.service"]),
            (
                SYSTEMCTL,
                ["--user", "--no-block", "stop", "a.service", "b.service"]
                    .map(os)
                    .into()
            )
        );
    }

    /// Fix 4 (J-8301): the graphical session is held by a transient service of the user's
    /// manager, one per kokeWM process (its PID in the name, never the name of a unit the
    /// user may have made by hand), bound to `graphical-session.target` and ordered before
    /// it as a compositor's session unit is. Its process is kokewm's holder, which ends when
    /// kokeWM's process ends, however it ends, named by its number and its start time
    /// (125.5, CX4-1: `tail --pid` watched the number alone); kokewm's own path is passed
    /// as it is (`--expand-environment=no`: a `$` in it stays). `systemd-run` waits for the
    /// unit's start: `exec` makes a holder that cannot start a failure, and `--collect`
    /// leaves no failed unit behind. It wants `graphical-session-pre.target` too (125.4,
    /// J-8336): `Wants=` alone, unordered, so that `systemd-run` does not wait for the
    /// services of the pre target, which is ordered before `graphical-session.target` itself.
    #[test]
    fn the_graphical_session_is_held_by_a_unit_of_the_process() {
        assert_eq!(session_unit(4242), "kokewm-graphical-session-4242.service");
        assert_ne!(session_unit(4242), "kokewm-graphical-session.service");
        assert_eq!(
            session_command(
                Path::new("/opt/k$HOME/bin/kokewm"),
                Process::named(4242, 987_654)
            ),
            (
                SYSTEMD_RUN,
                [
                    "--user",
                    "--unit=kokewm-graphical-session-4242.service",
                    "--description=Graphical session of kokeWM (pid 4242)",
                    "--collect",
                    "--service-type=exec",
                    "--expand-environment=no",
                    "--property=BindsTo=graphical-session.target",
                    "--property=Before=graphical-session.target",
                    "--property=Wants=graphical-session-pre.target",
                    "/opt/k$HOME/bin/kokewm",
                    "--hold-graphical-session",
                    "4242",
                    "987654",
                ]
                .map(os)
                .into()
            )
        );
    }

    /// Fix 4 (125.3, J-8325; 125.5, CX4-1): the unit the real manager is asked for is this
    /// process's own (its PID in the unit's name; this executable as the holder, given this
    /// process's number and start time), and a `systemd-run` that fails is the error: no
    /// unit is said to hold a session that never came up.
    #[test]
    fn the_graphical_session_is_held_for_this_process_and_a_failed_start_is_the_error() {
        let this = Process::this().expect("this process's stat");
        let exe = std::env::current_exe().expect("this executable");
        let mut ran = Vec::new();

        let held = hold_graphical_session(|program, args| {
            ran.push((program, args.to_vec()));
            Ok(Vec::new())
        });

        assert_eq!(held.ok(), Some(session_unit(std::process::id())));
        assert_eq!(ran, [session_command(&exe, this)]);
        let (_, args) = &ran[0];
        assert_eq!(Path::new(&args[args.len() - 4]), exe.as_path());
        assert_eq!(&args[args.len() - 3..], this.holder_args());

        let failed = hold_graphical_session(|program, _| {
            Err(ImportError::Failed {
                program,
                status: "exit status: 1".into(),
            })
        });
        assert!(
            matches!(
                failed,
                Err(ImportError::Failed {
                    program: SYSTEMD_RUN,
                    ..
                })
            ),
            "{failed:?}"
        );
    }

    #[test]
    fn applies_through_systemd_then_the_bus() {
        let vars = [
            (os("A"), Some(os("1"))),
            (os("B"), None),
            (os("C"), Some(os("x y"))),
        ];

        assert_eq!(
            commands(&vars),
            [
                (
                    SYSTEMCTL,
                    ["--user", "set-environment", "A=1", "C=x y"].map(os).into()
                ),
                (
                    SYSTEMCTL,
                    ["--user", "unset-environment", "B"].map(os).into()
                ),
                (DBUS_UPDATE, ["A=1", "C=x y"].map(os).into()),
            ]
        );
        assert_eq!(
            commands(&[(os("B"), None)]),
            [(
                SYSTEMCTL,
                ["--user", "unset-environment", "B"].map(os).into()
            )]
        );
    }
}
