// SPDX-License-Identifier: GPL-3.0-or-later
//! The input method as a supervised service (m2-plan 3.35, 3.36, 4.8): kokeWM starts
//! `[ime] command` (fcitx5) itself, with the input method's and the virtual keyboard's
//! privileges on a connection of its own, and starts it again after a failure. Before each
//! instance starts, it asks the session bus who owns fcitx5's name: another live process
//! (an fcitx5 the desktop started) stops the start, with the reason. kokeWM never passes
//! `-r`, so it never replaces another fcitx5.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::ffi::OsString;
use std::fmt;
use std::process::ExitStatus;
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use nix::errno::Errno;
use nix::unistd::Pid;

use super::client::ClientCaps;
use super::clock::MonotonicClock;
use super::launch::ClientEnv;
use super::launch::helper_command::{HelperError, run_helper};
use super::services::{ServiceLink, ServiceSpec, StartCheck, plain_exit};
use super::supervisor::RestartMode;
use crate::config::ImeConfig;

/// fcitx5's name on the session bus.
pub(crate) const BUS_NAME: &str = "org.fcitx.Fcitx5";
/// How long busctl may take to answer both questions of a start check, which runs in the
/// event loop: a hung bus stalls kokeWM that long at most (and the check then lets fcitx5
/// start, as with any bus it cannot ask). A bus that works answers within milliseconds.
const BUSCTL_PATIENCE: Duration = Duration::from_millis(300);

/// The supervised service of `[ime]` (none when it is off): its command, started at once
/// and again after each failure, on a connection of its own that holds the input method's
/// and the virtual keyboard's privileges, once `owners` says no other process owns
/// [`BUS_NAME`].
pub(crate) fn service(config: &ImeConfig, owners: Box<dyn NameOwners>) -> Option<ServiceSpec> {
    config.enabled.then(|| ServiceSpec {
        argv: config.command.clone(),
        restart: RestartMode::Eager,
        link: ServiceLink::Socket(
            ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD,
        ),
        sockets: Vec::new(),
        check: Some(Box::new(FreeBusName { owners })),
        vars: Vec::new(),
        restart_vars: Vec::new(),
        exit: plain_exit,
    })
}

/// Who owns a name on a session bus.
pub(crate) trait NameOwners: fmt::Debug {
    /// The process that owns `name` on the session bus of `env` (the environment the
    /// service would get); `None` when nobody does.
    fn owner(&self, name: &str, env: &ClientEnv) -> Result<Option<Pid>, OwnerError>;
}

/// Asks the bus with `busctl`, run with the service's environment alone.
#[derive(Debug)]
pub(crate) struct Busctl;

impl NameOwners for Busctl {
    fn owner(&self, name: &str, env: &ClientEnv) -> Result<Option<Pid>, OwnerError> {
        let deadline = MonotonicClock
            .now()
            .checked_add(BUSCTL_PATIENCE)
            .expect("a deadline within the monotonic clock's range");
        // Questions to the bus itself, which never activate the name's service (fcitx5
        // installs one).
        if !has_owner(&busctl(env, "NameHasOwner", name, deadline)?)? {
            return Ok(None);
        }
        owner_pid(&busctl(env, "GetConnectionUnixProcessID", name, deadline)?).map(Some)
    }
}

/// Why the owner of a bus name is not known.
#[derive(Debug, thiserror::Error)]
pub(crate) enum OwnerError {
    /// busctl could not be run.
    #[error("cannot run busctl: {0}")]
    Run(#[source] HelperError),
    /// busctl did not answer in time.
    #[error("busctl did not answer within {0:?}")]
    Timeout(Duration),
    /// busctl failed (no bus, say).
    #[error("busctl failed ({status}): {message}")]
    Failed {
        /// How busctl ended.
        status: ExitStatus,
        /// What it said on its standard error.
        message: String,
    },
    /// busctl's answer was not what was asked for.
    #[error("busctl answered {0:?}")]
    Answer(String),
}

/// The start check of the input method: no other live process owns [`BUS_NAME`].
#[derive(Debug)]
struct FreeBusName {
    owners: Box<dyn NameOwners>,
}

impl StartCheck for FreeBusName {
    fn check(&self, env: &ClientEnv) -> Result<(), String> {
        match self.owners.owner(BUS_NAME, env) {
            Ok(None) => Ok(()),
            Ok(Some(pid)) if alive(pid) => Err(format!(
                "{BUS_NAME} is owned by pid {pid} on the session bus: another fcitx5 runs, \
                 and kokeWM never replaces it"
            )),
            Ok(Some(pid)) => {
                // The bus has not seen it go yet: the previous instance, just ended.
                tracing::debug!(
                    pid = pid.as_raw(),
                    "fcitx5's bus name is held by a process that is gone"
                );
                Ok(())
            }
            // fcitx5 itself never takes the name from another (no -r).
            Err(e) => {
                tracing::warn!(%e, "cannot ask the session bus who owns fcitx5's name; starting it");
                Ok(())
            }
        }
    }
}

/// Whether the process `pid` exists.
fn alive(pid: Pid) -> bool {
    nix::sys::signal::kill(pid, None) != Err(Errno::ESRCH)
}

/// Calls `method` of the bus (`org.freedesktop.DBus`) with `name`, on the session bus of
/// `env`, and returns busctl's answer. busctl runs as a helper command
/// (`app::launch::helper_command`) with that environment alone, and is killed if it has
/// not answered by `deadline`.
fn busctl(
    env: &ClientEnv,
    method: &str,
    name: &str,
    deadline: MonoTime,
) -> Result<String, OwnerError> {
    let argv: Vec<OsString> = [
        "busctl",
        "--user",
        "--no-pager",
        "--timeout=1",
        "call",
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        method,
        "s",
        name,
    ]
    .map(OsString::from)
    .into();
    let ran = match run_helper(&argv, env.vars(), deadline) {
        Ok(ran) => ran,
        Err(HelperError::Timeout) => return Err(OwnerError::Timeout(BUSCTL_PATIENCE)),
        Err(e) => return Err(OwnerError::Run(e)),
    };
    if !ran.status.success() {
        return Err(OwnerError::Failed {
            status: ran.status,
            message: String::from_utf8_lossy(&ran.stderr).trim().to_owned(),
        });
    }
    String::from_utf8(ran.stdout)
        .map_err(|e| OwnerError::Answer(String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

/// busctl's answer to `NameHasOwner`: `b true` or `b false`.
fn has_owner(answer: &str) -> Result<bool, OwnerError> {
    match answer.trim() {
        "b true" => Ok(true),
        "b false" => Ok(false),
        _ => Err(OwnerError::Answer(answer.into())),
    }
}

/// busctl's answer to `GetConnectionUnixProcessID`: `u` and the pid.
fn owner_pid(answer: &str) -> Result<Pid, OwnerError> {
    answer
        .trim()
        .strip_prefix("u ")
        .and_then(|pid| pid.parse::<i32>().ok())
        .filter(|&pid| pid > 0)
        .map(Pid::from_raw)
        .ok_or_else(|| OwnerError::Answer(answer.into()))
}
