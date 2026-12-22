// SPDX-License-Identifier: GPL-3.0-or-later
//! The entry point called by the binary.

use std::{env, io};

use calloop::signals::Signals;

use super::cli::{BackendConfig, LaunchConfig};
use super::ipc::IpcSetupError;
use super::runtime::AgentChannel;
use super::selfcheck::ExitStatus;
use super::stop::SessionSignals;
use super::tty::color::ColorChoiceError;
use super::{defaults, fd_limit, headless, nested, stop, tty};
use crate::backend::nested::HostError;
use crate::backend::tty::error::TtyError;
use crate::output::PresentError;
use crate::output::drm::ScanoutError;
use crate::vk_smithay::VkSmithayError;

/// kokewm could not start or run. A host that lacks what kokeWM needs, that is lost
/// (including a protocol error) during start-up, or that does not answer the start-up in
/// time, exits with 5; everything else with 1 (on the TTY, a lost seat or DRM device too).
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct LaunchError(LaunchErrorKind);

#[derive(Debug, thiserror::Error)]
pub(crate) enum LaunchErrorKind {
    #[error("cannot set up signal handling: {0}")]
    Signals(calloop::Error),
    #[error(transparent)]
    Host(HostError),
    #[error("cannot open the GPU: {0}")]
    Gpu(koke_gpu::OpenError),
    #[error("cannot create the renderer: {0}")]
    Renderer(VkSmithayError),
    #[error("cannot start a client: {0}")]
    Spawn(nix::errno::Errno),
    #[error("the GPU device was lost")]
    DeviceLost,
    /// The seat, the GPU node or the KMS device of the TTY mode failed, or was lost.
    #[error(transparent)]
    Tty(TtyError),
    /// The scanout of the TTY mode's output cannot be set up or drawn to.
    #[error("cannot scan out to the output: {0}")]
    Scanout(ScanoutError),
    /// HDR is asked of the TTY mode's output, whose sink cannot show it.
    #[error("cannot drive the output in HDR as asked: {0}")]
    Color(ColorChoiceError),
    /// The TTY mode drives no head (none is connected and enabled, or KMS refused each).
    #[error("no output can be driven: {0}")]
    NoOutput(String),
    /// The TTY mode's output cannot take frames again after the session came back.
    #[error("cannot resume the output: {0}")]
    Resume(PresentError),
    #[error("the event loop failed: {0}")]
    EventLoop(calloop::Error),
    /// The IPC socket cannot be set up (no runtime directory, say).
    #[error(transparent)]
    Ipc(IpcSetupError),
    /// `--agent-session` without the socket of whoever makes such sessions.
    #[error("--agent-session needs its channel as standard input: {0}")]
    AgentChannel(io::Error),
    #[error(transparent)]
    Io(io::Error),
}

impl LaunchError {
    /// The process exit code: 5 if the host lacks what kokeWM needs, was lost or did not
    /// answer during start-up, 1 otherwise.
    pub fn exit_code(&self) -> i32 {
        match &self.0 {
            LaunchErrorKind::Host(
                HostError::MissingGlobal(_)
                | HostError::NoCommonFormat { .. }
                | HostError::Lost(_)
                | HostError::Protocol(_)
                | HostError::Unanswered(_),
            ) => 5,
            _ => 1,
        }
    }
}

impl From<LaunchErrorKind> for LaunchError {
    fn from(kind: LaunchErrorKind) -> Self {
        Self(kind)
    }
}

/// Runs kokewm. The only entry point of the binary; its first action creates the signal
/// source (SIGINT, SIGTERM, SIGHUP, SIGCHLD) before any thread can exist, its second raises
/// the open-file limit (`app::fd_limit`), before any thread or process is started, and then
/// invokes `after_setup` once threads may safely be spawned (e.g. the binary's background
/// log writer). The directories the command line does not give are the environment's
/// (`Dirs::resolve`). SIGINT, SIGTERM and SIGHUP stay blocked on the calling thread from
/// then until the process exits: the drop of the signal source, in the session's loop or in
/// a start that fails before it, logs one still pending then and does not unblock them
/// (`SessionSignals`), so a later one waits for the process to exit, also while the binary
/// writes its queued log lines after `run` returns.
pub fn run(mut cfg: LaunchConfig, after_setup: impl FnOnce()) -> Result<ExitStatus, LaunchError> {
    let signals = prepare_process(after_setup)?;
    // Before any process is started, which would inherit it.
    let agents = cfg
        .agent_session
        .then(AgentChannel::take_stdin)
        .transpose()
        .map_err(LaunchErrorKind::AgentChannel)?;
    cfg.dirs = cfg.dirs.resolve(|name| env::var_os(name));
    let dirs = &cfg.dirs;
    tracing::info!(
        config = ?dirs.config,
        state = ?dirs.state,
        cache = ?dirs.cache,
        data = ?dirs.layout.data,
        lib = ?dirs.layout.lib,
        runtime = ?dirs.runtime,
        "directories"
    );
    // Before the backend reads and watches the configuration (m3-plan 3 の 35).
    defaults::copy_defaults(dirs, defaults::AT_START);
    match cfg.backend {
        BackendConfig::Nested { .. } => nested::run(cfg, signals, agents),
        BackendConfig::Headless { .. } => headless::run(cfg, signals, agents),
        BackendConfig::Tty { .. } => tty::run(cfg, signals),
    }
}

/// The process-wide setup, before any thread exists: the session's signal source, which
/// blocks SIGINT, SIGTERM, SIGHUP and SIGCHLD on this thread (every thread started later
/// inherits the block, so none takes a signal meant for the event loop) and whose drop keeps
/// the stop signals blocked (`SessionSignals`, with its reader of those pending made now),
/// and the open-file limit. Then `after_setup`, which may start threads.
fn prepare_process(after_setup: impl FnOnce()) -> Result<SessionSignals, LaunchError> {
    let signals = Signals::new(&stop::SIGNALS).map_err(LaunchErrorKind::Signals)?;
    let signals = SessionSignals::new(signals);
    fd_limit::raise_for_session();
    after_setup();
    Ok(signals)
}

#[cfg(test)]
mod tests {
    use std::io;

    use koke_ipc::address::AddressError;
    use nix::sys::signal::{SigSet, Signal, raise};
    use tracing::Level;

    use super::{LaunchError, LaunchErrorKind, prepare_process};
    use crate::app::ipc::IpcSetupError;
    use crate::app::stop::SIGNALS;
    use crate::backend::nested::HostError;
    use crate::backend::tty::error::TtyError;
    use crate::output::PresentError;
    use crate::output::drm::ScanoutError;
    use crate::testkit::log_capture::capture;
    use crate::testkit::own_process::run_alone;

    fn code(kind: LaunchErrorKind) -> i32 {
        LaunchError::from(kind).exit_code()
    }

    #[test]
    fn launch_error_exit_codes() {
        assert_eq!(
            code(LaunchErrorKind::Host(HostError::MissingGlobal(
                "wp_viewporter"
            ))),
            5
        );
        let no_common = HostError::NoCommonFormat {
            host: "XR24:LINEAR".into(),
            renderer: "AR24:4_TILED".into(),
        };
        assert_eq!(code(LaunchErrorKind::Host(no_common)), 5);
        let lost =
            wayland_client::backend::WaylandError::Io(io::Error::from(io::ErrorKind::BrokenPipe));
        assert_eq!(code(LaunchErrorKind::Host(HostError::Lost(lost))), 5);
        let broken = wayland_client::DispatchError::BadMessage {
            sender_id: wayland_client::backend::ObjectId::null(),
            interface: "wl_display",
            opcode: 0,
        };
        assert_eq!(code(LaunchErrorKind::Host(HostError::Protocol(broken))), 5);
        let unanswered = HostError::Unanswered(std::time::Duration::from_secs(5));
        assert_eq!(code(LaunchErrorKind::Host(unanswered)), 5);

        assert_eq!(code(LaunchErrorKind::Host(HostError::UnprobedFormat)), 1);
        let no_host = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(code(LaunchErrorKind::Host(HostError::Io(no_host))), 1);
        assert_eq!(code(LaunchErrorKind::Spawn(nix::errno::Errno::ENOENT)), 1);
        assert_eq!(code(LaunchErrorKind::DeviceLost), 1);
        assert_eq!(code(LaunchErrorKind::Tty(TtyError::NoDisplayGpu)), 1);
        assert_eq!(code(LaunchErrorKind::Scanout(ScanoutError::Exhausted)), 1);
        assert_eq!(code(LaunchErrorKind::Scanout(ScanoutError::NotMaster)), 1);
        let refused = PresentError::Kms(Box::new(ScanoutError::Inactive));
        assert_eq!(code(LaunchErrorKind::Resume(refused)), 1);
        assert_eq!(
            code(LaunchErrorKind::Io(io::Error::from(
                io::ErrorKind::AddrInUse
            ))),
            1
        );
        let no_runtime_dir = IpcSetupError::Address(AddressError::NoRuntimeDir);
        assert_eq!(code(LaunchErrorKind::Ipc(no_runtime_dir)), 1);
    }

    /// UB2C-8: `after_setup` runs with the session's signals blocked, and a thread it starts
    /// (the binary's `kokewm-log`) inherits the block. Run alone: it sets its thread's signal
    /// mask and raises its process's open-file limit.
    #[test]
    fn after_setup_runs_with_the_session_signals_blocked() {
        run_alone(
            module_path!(),
            "after_setup_runs_with_the_session_signals_blocked",
            || {
                // `SIGNALS` holds calloop's own signal type; the masks hold nix's.
                let session = SIGNALS.map(|s| Signal::try_from(s as i32).expect("a signal"));
                let blocked = move |mask: SigSet| -> Vec<Signal> {
                    session.into_iter().filter(|s| mask.contains(*s)).collect()
                };
                let mask = || SigSet::thread_get_mask().expect("the thread's signal mask");
                SigSet::from_iter(session)
                    .thread_unblock()
                    .expect("the premise: none is blocked before");

                let mut seen = None;
                let signals = prepare_process(|| {
                    let started = std::thread::spawn(move || blocked(mask()))
                        .join()
                        .expect("the thread ends");
                    seen = Some((blocked(mask()), started));
                })
                .expect("the process is prepared");

                assert_eq!(seen, Some((session.to_vec(), session.to_vec())));
                drop(signals);
            },
        );
    }

    /// A stop signal pending as a start that fails drops the session's signal source, before
    /// the source joined a loop (Ctrl+C or a logout's hangup during a failing start), is read
    /// and logged by the drop, which keeps the stop signals blocked, instead of ending the
    /// process with its default action and losing the start's error line and exit code. Run
    /// alone: it sets its thread's signal mask and raises its process's open-file limit, and
    /// on a failure SIGHUP ends its process.
    #[test]
    fn a_stop_signal_pending_as_a_failed_start_drops_the_signal_source_does_not_end_the_process() {
        run_alone(
            module_path!(),
            "a_stop_signal_pending_as_a_failed_start_drops_the_signal_source_does_not_end_the_process",
            || {
                let stop = [Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP];
                let blocked = || -> Vec<Signal> {
                    let mask = SigSet::thread_get_mask().expect("the thread's signal mask");
                    stop.into_iter().filter(|s| mask.contains(*s)).collect()
                };
                let signals = prepare_process(|| {}).expect("the process is prepared");
                raise(Signal::SIGHUP).expect("SIGHUP is raised on this thread");

                let ((), log) = capture(|| drop(signals));

                assert_eq!(blocked(), stop, "still blocked after the drop");
                let lines = log.lines("a stop signal came as the session ended; the exit goes on");
                let [line] = lines[..] else {
                    panic!("one line for the pending SIGHUP, not {lines:?}");
                };
                assert_eq!(line.level, Level::INFO);
                assert_eq!(line.field("signal"), Some("SIGHUP"));
            },
        );
    }

    /// W11#3 (J-12142 (2)): a nested start that fails at its first step (no host display) goes
    /// through `run`'s backend wiring with the session's signal source: its drop logs the
    /// SIGHUP that came during the start, which stays blocked, and the start fails with the
    /// host's error and code 1. Run alone, with directories of its own (`own_dirs`: `HOME`, the
    /// runtime and XDG base directories, and the command line's) and `WAYLAND_DISPLAY` naming
    /// no socket: it sets its thread's signal mask, raises its process's open-file limit, and
    /// `run` copies the default configuration into its configuration directory.
    #[test]
    fn a_backend_that_fails_early_still_tells_a_pending_sighup() {
        use std::ffi::{OsStr, OsString};
        use std::path::PathBuf;

        use crate::app::cli::LaunchConfig;
        use crate::testkit::own_process::{alone_now, own_dirs, run_alone_with};

        let (dir, vars) = own_dirs();
        let display = dir.path().join("no-host-display").into_os_string();
        let mut vars: Vec<(&str, &OsStr)> = vars.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
        vars.push(("WAYLAND_DISPLAY", &display));
        run_alone_with(
            module_path!(),
            "a_backend_that_fails_early_still_tells_a_pending_sighup",
            &vars,
            || {
                assert!(alone_now());
                let var = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
                let own = var("XDG_RUNTIME_DIR")
                    .parent()
                    .expect("the test's directory")
                    .to_path_buf();
                for name in [
                    "HOME",
                    "XDG_CONFIG_HOME",
                    "XDG_STATE_HOME",
                    "XDG_CACHE_HOME",
                    "XDG_DATA_HOME",
                    "WAYLAND_DISPLAY",
                ] {
                    assert!(var(name).starts_with(&own), "{name} is the test's own");
                }
                assert_eq!(std::env::var_os("WAYLAND_SOCKET"), None, "the premise");
                let dir_arg = |sub: &str| own.join(sub).into_os_string();
                let args: Vec<OsString> = vec![
                    "kokewm".into(),
                    "--backend".into(),
                    "nested".into(),
                    "--config-dir".into(),
                    dir_arg("config"),
                    "--state-dir".into(),
                    dir_arg("state"),
                    "--cache-dir".into(),
                    dir_arg("cache"),
                ];
                let cfg = LaunchConfig::parse(args).expect("a valid command line");

                let (ran, log) = capture(|| {
                    super::run(cfg, || {
                        raise(Signal::SIGHUP).expect("SIGHUP is raised on this thread");
                    })
                });

                let e = ran.expect_err("no host display");
                assert!(
                    matches!(e.0, LaunchErrorKind::Host(HostError::Io(_))),
                    "{e:?}"
                );
                assert_eq!(e.exit_code(), 1);
                let stop = [Signal::SIGINT, Signal::SIGTERM, Signal::SIGHUP];
                let mask = SigSet::thread_get_mask().expect("the thread's signal mask");
                let blocked: Vec<Signal> = stop.into_iter().filter(|s| mask.contains(*s)).collect();
                assert_eq!(blocked, stop, "still blocked after the start failed");
                let lines = log.lines("a stop signal came as the session ended; the exit goes on");
                let [line] = lines[..] else {
                    panic!("one line for the pending SIGHUP, not {lines:?}");
                };
                assert_eq!(line.level, Level::INFO);
                assert_eq!(line.field("signal"), Some("SIGHUP"));
                let dirs = log.lines("directories");
                let [dirs] = dirs[..] else {
                    panic!("one directories line, not {dirs:?}");
                };
                let own = own.display().to_string();
                for field in ["config", "state", "cache", "data", "lib", "runtime"] {
                    let value = dirs.field(field).unwrap_or("None");
                    assert!(
                        value == "None" || value.contains(&own),
                        "{field} is the test's own or none: {value}"
                    );
                }
            },
        );
    }
}
