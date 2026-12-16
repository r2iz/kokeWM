// SPDX-License-Identifier: GPL-3.0-or-later
//! The kokewm under test: `KOKEWM_E2E_BIN` (built with product features only), started
//! inside a sandboxed session ([`Sandboxed`]): a headless sway, usually with kokewm's
//! protocol traffic to the host logged (`WAYLAND_DEBUG=client`, see `wire_log`), or a session
//! without a display host for the headless backend. Dropping it stops and reaps it; a
//! watchdog kills it if a test hangs on it.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use kokewm_core::testkit::client::TestClient;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;
use tracing::level_filters::LevelFilter;

use crate::artifacts::Artifacts;
use crate::commit_trace;
use crate::deadline::{Deadline, poll};

const BIN_VAR: &str = "KOKEWM_E2E_BIN";
/// The variable that names the compositor of the contract's third stage: M6's kokewm (the
/// user's m3), which `scripts/tier3-subject.sh` builds and check-gpu.sh names.
pub(crate) const TIER3_BIN_VAR: &str = "KOKEWM_E2E_TIER3_BIN";
/// The variable that names the compositor of the contract's fourth stage: M7's kokewm (the
/// user's installed m7), which `scripts/tier4-subject.sh` builds and check-gpu.sh names.
pub(crate) const TIER4_BIN_VAR: &str = "KOKEWM_E2E_TIER4_BIN";
const READY_PREFIX: &str = "KOKEWM_READY socket=";
const POLL: Duration = Duration::from_millis(50);
/// Start-up up to the READY line: the GPU with the validation layer, and the host probe.
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// How long Drop waits after SIGTERM before SIGKILL.
const DROP_TIMEOUT: Duration = Duration::from_secs(10);
/// kokewm's log filter (a level, or `EnvFilter` directives).
const LOG_VAR: &str = "KOKEWM_LOG";
/// Variables passed on from the test's environment: check-gpu.sh's choice of Vulkan driver,
/// and the log filter (see [`Launch::commit_trace`]).
const PASSED_VARS: [&str; 2] = ["VK_DRIVER_FILES", LOG_VAR];
/// Lines of the log shown when a test fails.
const TAIL_LINES: usize = 60;
/// The X display numbers every kokewm under test may take: the tests' own, away from the
/// desktop's (m2-plan 6.5). Its socket file and lock go to the session's runtime directory
/// (`--x-socket-dir`); X clients find its abstract socket.
const X_DISPLAYS: &str = "90-99";

/// A session in a sandbox that kokewm runs in: a headless sway (nested), or one without a
/// display host (`headless::HeadlessSession`).
pub(crate) trait Sandboxed {
    /// A command that runs inside the session, with the session's environment only.
    fn command(&self, program: &OsStr) -> Command;

    /// The session's `XDG_RUNTIME_DIR`, where kokewm's sockets go.
    fn runtime_dir(&self) -> &Path;

    /// Checks that `command` runs in the session's sandbox.
    ///
    /// # Panics
    /// If it does not.
    fn assert_in_sandbox(&self, command: &Command);
}

/// How a kokewm is started.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Launch {
    /// The longest it may run: the watchdog then kills it, so that a test blocked on it (a
    /// client round trip) fails instead of hanging.
    pub(crate) watchdog: Duration,
    /// Logs the host protocol into `kokewm.log`. kokewm writes it on its event loop's
    /// thread, so a latency measurement goes without it.
    pub(crate) wire_log: bool,
    /// Logs the presenter's line for each frame on its way to the host into `kokewm.log`
    /// (`commit_trace`): its target is added at trace level to the test's own `KOKEWM_LOG`.
    /// Like the host protocol, it is written on the event loop's thread: under the wire log
    /// (`WAYLAND_DEBUG`) kokewm writes its log lines on the thread that logs them, not
    /// through its `kokewm-log` thread, so a commit's line stays before its wire lines.
    pub(crate) commit_trace: bool,
    /// kokewm's `--validation`: `fatal` for every test; only a timing measurement, which the
    /// validation layer's CPU time would swamp, turns it `off`.
    pub(crate) validation: &'static str,
    /// kokewm's log filter in place of the test's own `KOKEWM_LOG` (a test that waits on
    /// debug lines, or checks what the most verbose log holds).
    pub(crate) log: Option<&'static str>,
    /// The variable that names the kokewm to run: `KOKEWM_E2E_BIN`, the product under test,
    /// or another build that check-gpu.sh names (a compositor of the contract's first stage).
    pub(crate) bin_var: &'static str,
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            watchdog: Duration::from_secs(300),
            wire_log: true,
            commit_trace: true,
            validation: "fatal",
            log: None,
            bin_var: BIN_VAR,
        }
    }
}

/// The bundled test fonts (koke-text's), which the decorations of every kokewm under test
/// read alone.
pub(crate) fn test_fonts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../koke-text/tests/fonts")
}

/// A running (or ended) kokewm.
#[derive(Debug)]
pub(crate) struct Kokewm {
    child: Child,
    socket: String,
    socket_path: PathBuf,
    log: PathBuf,
    status: Option<ExitStatus>,
    watchdog: Option<Watchdog>,
}

impl Kokewm {
    /// Starts kokewm with `args` in `session` as `launch` says, and waits for its READY
    /// line. Its standard output goes to `kokewm.out` and its standard error (logs and the
    /// host protocol) to `kokewm.log` in `artifacts`; `--run` clients inherit both. Its X
    /// display is one of [`X_DISPLAYS`], its files in the session's runtime directory. It
    /// runs in the session's sandbox, as do the services it starts (fcitx5).
    ///
    /// # Panics
    /// If `KOKEWM_E2E_BIN` (or `launch`'s other variable) is unset, `KOKEWM_LOG` logs below
    /// info, or kokewm exits or stays silent for 30 s before READY.
    pub(crate) fn start(
        session: &impl Sandboxed,
        artifacts: &Artifacts,
        args: &[&str],
        launch: Launch,
    ) -> Self {
        let Some(bin) = std::env::var_os(launch.bin_var) else {
            panic!(
                "{} is not set: run e2e through scripts/check-gpu.sh",
                launch.bin_var
            );
        };
        let out = artifacts.path("kokewm.out");
        let log = artifacts.path("kokewm.log");
        let stdout = File::create(&out).expect("the kokewm.out artifact");
        let stderr = File::options()
            .create(true)
            .append(true)
            .open(&log)
            .expect("the kokewm.log artifact");
        let mut command = session.command(&bin);
        if launch.wire_log {
            command.env("WAYLAND_DEBUG", "client");
        }
        command
            .arg("--x-displays")
            .arg(X_DISPLAYS)
            .arg("--x-socket-dir")
            .arg(session.runtime_dir());
        // The decorations read the bundled test fonts alone (m6-plan 6.5, J-4319): the
        // product's build, M6's and M7's (the older builds have no `--font-dir`).
        if [BIN_VAR, TIER3_BIN_VAR, TIER4_BIN_VAR].contains(&launch.bin_var) {
            command.arg("--font-dir").arg(test_fonts());
        }
        command
            .args(args)
            .env("NO_COLOR", "1")
            .env("VK_LOADER_LAYERS_DISABLE", "~implicit~")
            .envs(
                PASSED_VARS
                    .iter()
                    .filter_map(|&name| Some((name, std::env::var_os(name)?))),
            )
            .stdout(stdout)
            .stderr(stderr)
            .process_group(0);
        let passed_filter = launch
            .log
            .map(str::to_owned)
            .or_else(|| std::env::var(LOG_VAR).ok());
        let filter = log_filter(passed_filter.as_deref(), launch.commit_trace)
            .unwrap_or_else(|e| panic!("{e}"));
        if let Some(filter) = filter.or(passed_filter) {
            command.env(LOG_VAR, filter);
        }
        session.assert_in_sandbox(&command);
        let child = command
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {}: {e}", Path::new(&bin).display()));
        let group = pid_of(&child);
        let mut kokewm = Self {
            child,
            socket: String::new(),
            socket_path: PathBuf::new(),
            log,
            status: None,
            watchdog: Some(Watchdog::start(group, launch.watchdog)),
        };
        kokewm.socket = kokewm.wait_for_ready(&out);
        kokewm.socket_path = session.runtime_dir().join(&kokewm.socket);
        kokewm
    }

    fn wait_for_ready(&mut self, out: &Path) -> String {
        let ready = poll(READY_TIMEOUT, POLL, || {
            let text = fs::read_to_string(out).unwrap_or_default();
            let line = text.lines().find(|l| l.starts_with(READY_PREFIX));
            if let Some(line) = line.filter(|_| text.contains('\n')) {
                return Some(Ok(line[READY_PREFIX.len()..].to_owned()));
            }
            self.poll_exit().map(Err)
        });
        match ready {
            Some(Ok(socket)) => socket,
            Some(Err(status)) => panic!("kokewm exited ({status}) before READY"),
            None => panic!("kokewm printed no READY line within {READY_TIMEOUT:?}"),
        }
    }

    /// kokewm's pid (the parent of the services it starts).
    pub(crate) fn pid(&self) -> Pid {
        pid_of(&self.child)
    }

    /// The name of kokewm's Wayland socket (in the session's runtime directory).
    pub(crate) fn socket(&self) -> &str {
        &self.socket
    }

    /// The path of kokewm's Wayland socket.
    pub(crate) fn socket_path(&self) -> &std::path::Path {
        &self.socket_path
    }

    /// Connects a test client to kokewm.
    ///
    /// # Panics
    /// If the connection fails.
    pub(crate) fn connect(&self) -> TestClient {
        TestClient::connect_socket(&self.socket_path).unwrap_or_else(|e| {
            panic!(
                "cannot connect to kokewm at {}: {e:?}",
                self.socket_path.display()
            )
        })
    }

    /// Sends `signal` to kokewm.
    pub(crate) fn signal(&self, signal: Signal) {
        if self.status.is_none() {
            let _ = kill(pid_of(&self.child), signal);
        }
    }

    /// The exit status, if kokewm has exited (it is then reaped).
    pub(crate) fn poll_exit(&mut self) -> Option<ExitStatus> {
        if self.status.is_none() {
            self.status = self.child.try_wait().expect("kokewm can be waited for");
            if self.status.is_some()
                && let Some(watchdog) = self.watchdog.take()
            {
                watchdog.disarm();
            }
        }
        self.status
    }

    /// Waits up to `timeout` for kokewm to exit and checks its exit code.
    ///
    /// # Panics
    /// If it does not exit in time, is killed by a signal, or exits with another code.
    pub(crate) fn expect_exit(&mut self, code: i32, timeout: Duration) {
        let Some(status) = poll(timeout, POLL, || self.poll_exit()) else {
            panic!("kokewm did not exit within {timeout:?}");
        };
        assert_eq!(
            status.code(),
            Some(code),
            "kokewm exited with {status} (signal {:?}), expected code {code}",
            status.signal()
        );
    }

    /// kokewm's resident memory now (`VmRSS`), if it runs.
    pub(crate) fn rss_kib(&self) -> Option<u64> {
        let status = fs::read_to_string(format!("/proc/{}/status", pid_of(&self.child))).ok()?;
        status
            .lines()
            .find_map(|l| l.strip_prefix("VmRSS:"))?
            .trim()
            .strip_suffix("kB")?
            .trim()
            .parse()
            .ok()
    }

    /// kokewm's log (standard error) so far.
    pub(crate) fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The failed exit checks kokewm has logged (see [`exit_check_failures`]).
    pub(crate) fn exit_check_failures(&self) -> Vec<String> {
        exit_check_failures(&self.log())
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// The last lines of the log without the host protocol, and where the whole log is.
    fn log_tail(&self) -> String {
        let log = self.log();
        let lines: Vec<&str> = log
            .lines()
            .filter(|l| !crate::wire_log::is_wire_line(l))
            .collect();
        let tail = &lines[lines.len().saturating_sub(TAIL_LINES)..];
        format!(
            "--- kokewm log without the host protocol, last {} lines ({}):\n{}",
            tail.len(),
            self.log.display(),
            tail.join("\n")
        )
    }
}

impl Drop for Kokewm {
    fn drop(&mut self) {
        if self.poll_exit().is_none() {
            self.signal(Signal::SIGTERM);
            // A test may have stopped it.
            self.signal(Signal::SIGCONT);
            if poll(DROP_TIMEOUT, POLL, || self.poll_exit()).is_none() {
                let _ = killpg(pid_of(&self.child), Signal::SIGKILL);
                self.status = self.child.wait().ok();
            }
        }
        if let Some(watchdog) = self.watchdog.take() {
            watchdog.disarm();
        }
        if std::thread::panicking() {
            eprintln!("{}", self.log_tail());
        }
    }
}

/// The lines of kokewm's `log` that report a failed exit check: the messages of the
/// validation layer (`koke_gpu::validation`), their count that kokewm logs at exit, a
/// failed census check, and a GPU device that outlived the exit. kokewm logs them whatever
/// its exit code, which reports them (2, 3) only where it would otherwise be 0: a lost host
/// (5) hides them.
pub(crate) fn exit_check_failures(log: &str) -> Vec<&str> {
    log.lines()
        .filter(|l| {
            l.contains(" ERROR koke_gpu::validation: ")
                || l.contains("the GPU reported validation errors")
                || l.contains("census check failed")
                || l.contains("the GPU device outlived the exit")
        })
        .collect()
}

/// kokewm's `KOKEWM_LOG` with the test's own filter `passed` (`info` if unset or empty) and
/// the presenter's commit trace at trace level, if `commit_trace`; `None` passes the test's
/// own on unchanged. An error if `passed` sets a level below `info` (its last plain level
/// wins): the e2e reads kokewm's info and error lines, and without the error lines a
/// failed exit check behind exit code 5 would pass unseen.
fn log_filter(passed: Option<&str>, commit_trace: bool) -> Result<Option<String>, String> {
    let own = passed.filter(|v| !v.is_empty()).unwrap_or("info");
    let level = own
        .split(',')
        .filter_map(|d| d.trim().parse::<LevelFilter>().ok())
        .next_back();
    if level.is_some_and(|level| level < LevelFilter::INFO) {
        return Err(format!(
            "{LOG_VAR}={own:?} logs below info, which hides lines the e2e reads"
        ));
    }
    Ok(commit_trace.then(|| format!("{own},{}=trace", commit_trace::TARGET)))
}

fn pid_of(child: &Child) -> Pid {
    Pid::from_raw(i32::try_from(child.id()).expect("a pid fits in i32"))
}

/// Kills a process group if it is not disarmed in time.
#[derive(Debug)]
struct Watchdog {
    disarmed: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Watchdog {
    fn start(group: Pid, timeout: Duration) -> Self {
        let disarmed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&disarmed);
        let thread = std::thread::spawn(move || {
            let deadline = Deadline::after(timeout);
            while !flag.load(Ordering::Acquire) {
                if deadline.passed() {
                    eprintln!(
                        "watchdog: kokewm ran longer than {:?}; killing it",
                        deadline.timeout()
                    );
                    let _ = killpg(group, Signal::SIGKILL);
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Self { disarmed, thread }
    }

    fn disarm(self) {
        self.disarmed.store(true, Ordering::Release);
        let _ = self.thread.join();
    }
}

#[test]
fn the_commit_trace_joins_the_tests_own_log_filter() {
    let trace = "kokewm_core::output::nested::presenter=trace";
    assert_eq!(log_filter(None, true), Ok(Some(format!("info,{trace}"))));
    assert_eq!(
        log_filter(Some(""), true),
        Ok(Some(format!("info,{trace}")))
    );
    assert_eq!(
        log_filter(Some("debug,kokewm_core::app=trace"), true),
        Ok(Some(format!("debug,kokewm_core::app=trace,{trace}")))
    );
    assert_eq!(
        log_filter(Some("debug"), false),
        Ok(None),
        "the passed value is kokewm's as it is"
    );
}

#[test]
fn a_passed_filter_may_not_lower_kokewms_level_below_info() {
    for passed in ["warn", "ERROR", "off", "info,off", "debug, warn"] {
        for commit_trace in [true, false] {
            let refused = log_filter(Some(passed), commit_trace);
            assert!(
                refused.as_ref().is_err_and(|e| e.contains(passed)),
                "{passed:?}: {refused:?}"
            );
        }
    }
    for passed in [
        "info",
        "trace",
        "kokewm_core::app=debug",
        "info,koke_gpu=off",
    ] {
        assert!(log_filter(Some(passed), true).is_ok(), "{passed:?}");
    }
}

#[test]
fn exit_check_failures_are_validation_messages_and_census_failures() {
    let log = "\
2026-09-29T15:39:38.441666Z  INFO kokewm_core::app::nested: listening socket=\"kokewm-0\"
2026-09-29T15:39:39.100000Z ERROR koke_gpu::validation: VUID-vkCmdDraw-None-08600: a message
[4253656.090][rs] <- xdg_surface@19.configure, (3)
2026-09-29T15:39:40.000000Z ERROR kokewm_core::app::nested: lost the host
2026-09-29T15:39:40.100000Z ERROR kokewm_core::app::nested: census check failed
client buffers in flight: count 0 -> 2, bytes 0 -> 0
2026-09-29T15:39:40.200000Z ERROR kokewm_core::app::nested: the GPU reported validation errors validation_errors=1
2026-09-29T15:39:40.300000Z ERROR kokewm_core::app::stop: the GPU device outlived the exit: something still holds it
";
    let lines = exit_check_failures(log);
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert!(lines[0].contains("VUID-vkCmdDraw-None-08600"));
    assert!(lines[1].ends_with("census check failed"));
    assert!(lines[2].contains("validation_errors=1"));
    assert!(lines[3].contains("the GPU device outlived the exit"));
    assert!(
        exit_check_failures(
            "2026-09-29T15:39:40.000000Z ERROR kokewm_core::app::nested: lost the host\n"
        )
        .is_empty()
    );
}
