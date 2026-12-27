// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: supervised services as real processes (the test child of `app::launch`) on a display
//! with the gated global, pumped on this thread.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::{ErrorKind, Read as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use calloop::EventLoop;
use koke_policy::contract::{FromPolicy, Hello};
use koke_policy::session::PROTOCOL_VERSION;
use koke_policy::wire::Encoder;
use koke_resource::census::Census;
use koke_time::{Clock, ManualClock, MonoTime};
use nix::errno::Errno;
use nix::sys::signal::Signal;
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;
use smithay::reexports::wayland_server::Display;
use smithay::reexports::wayland_server::backend::DisconnectReason;
use tempfile::TempDir;

use super::{
    ChannelError, ChannelId, ChannelReady, RestartError, ServiceHost, ServiceLink, ServiceLoop,
    ServiceSpec, Services, StartCheck, plain_exit,
};
use crate::app::State;
use crate::app::client::gated::GatedGlobal;
use crate::app::client::{AddedClient, ClientCaps};
use crate::app::clock::MonotonicClock;
use crate::app::launch::ClientEnv;
use crate::app::launch::test_child::{self, Mode};
use crate::app::policy::remote::{ConnectionId, POLICY_FD_ENV, host_exit};
use crate::app::supervisor::{RestartMode, ServiceId};

mod csharp;

const IM: ServiceId = ServiceId::InputMethod;
const POLICY: ServiceId = ServiceId::PolicyHost;
const STARTUP: ServiceId = ServiceId::Startup(0);
const SATELLITE: ServiceId = ServiceId::Satellite;
/// How long any wait of these tests may take.
const PATIENCE: Duration = Duration::from_secs(20);

/// The loop data: the state, and the services.
struct Host {
    state: State,
    services: Option<Services>,
}

impl ServiceHost for Host {
    fn services(&mut self) -> Option<&mut Services> {
        self.services.as_mut()
    }

    fn add_service_client(
        &mut self,
        stream: std::os::unix::net::UnixStream,
        caps: ClientCaps,
    ) -> Result<std::os::fd::OwnedFd, crate::app::InsertClientError> {
        let AddedClient { departure, .. } = self.state.insert_client_with(stream, caps)?;
        Ok(departure)
    }

    /// As the runtime: the policy host's channel is the policy's connection.
    fn add_service_channel(
        &mut self,
        svc: ServiceId,
        stream: std::os::unix::net::UnixStream,
    ) -> Result<ChannelId, ChannelError> {
        assert_eq!(svc, POLICY);
        let ConnectionId(id) = self
            .state
            .connect_policy(stream)
            .map_err(|e| ChannelError::Refused(Box::new(e)))?;
        Ok(ChannelId(id))
    }

    fn service_channel_ready(
        &mut self,
        svc: ServiceId,
        ChannelId(id): ChannelId,
        ready: ChannelReady,
    ) -> bool {
        assert_eq!(svc, POLICY);
        match ready {
            ChannelReady::Read => self.state.policy_readable(ConnectionId(id)),
            ChannelReady::Write => self.state.policy_writable(ConnectionId(id)),
        }
    }

    fn close_service_channel(&mut self, svc: ServiceId, ChannelId(id): ChannelId) {
        assert_eq!(svc, POLICY);
        self.state.close_policy(ConnectionId(id));
    }
}

/// A display with the gated global and the test children as its services.
struct Harness {
    event_loop: EventLoop<'static, Host>,
    display: Display<State>,
    host: Host,
    gated: GatedGlobal,
    out: TempDir,
}

impl Harness {
    /// Services that run the test child as `mode`, on a display whose gated global needs
    /// `required`.
    fn new(mode: Mode, required: ClientCaps) -> Self {
        Self::with_vars(mode, required, [])
    }

    /// As [`Self::new`], with `vars` in the services' environment besides.
    fn with_vars(
        mode: Mode,
        required: ClientCaps,
        vars: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Self {
        let event_loop = EventLoop::try_new().unwrap();
        let display = Display::new().unwrap();
        let state = State::new(&display.handle(), Census::default());
        let gated = GatedGlobal::create(&display.handle(), required);
        let out = tempfile::tempdir().unwrap();
        let mut env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
        for (key, value) in test_child::vars(mode, out.path()).into_iter().chain(vars) {
            env.set(key, value);
        }
        Self {
            event_loop,
            display,
            host: Host {
                state,
                services: Some(Services::new(env)),
            },
            gated,
            out,
        }
    }

    fn services(&self) -> ServiceLoop<Host, Host> {
        ServiceLoop::new(self.event_loop.handle(), |host| host)
    }

    fn add(&mut self, svc: ServiceId, restart: RestartMode, link: ServiceLink) {
        self.add_program(svc, restart, link, test_child::argv());
    }

    fn add_program(
        &mut self,
        svc: ServiceId,
        restart: RestartMode,
        link: ServiceLink,
        argv: Vec<String>,
    ) {
        let spec = ServiceSpec {
            argv,
            restart,
            link,
            sockets: Vec::new(),
            check: None,
            // As the runtime's.
            vars: Vec::new(),
            restart_vars: Vec::new(),
            exit: if svc == POLICY { host_exit } else { plain_exit },
        };
        self.services().add(&mut self.host, svc, spec).unwrap();
    }

    /// Adds `svc` as the test child, started at once and after each failure, when `check`
    /// allows.
    fn add_checked(&mut self, svc: ServiceId, link: ServiceLink, check: Gate) {
        let spec = ServiceSpec {
            argv: test_child::argv(),
            restart: RestartMode::Eager,
            link,
            sockets: Vec::new(),
            check: Some(Box::new(check)),
            vars: Vec::new(),
            restart_vars: Vec::new(),
            exit: plain_exit,
        };
        self.services().add(&mut self.host, svc, spec).unwrap();
    }

    /// Adds the satellite as `argv`, started on demand by a connection to its listening
    /// socket, which it inherits; returns the socket's path, in `dir`.
    fn add_activated(&mut self, argv: Vec<String>, dir: &Path) -> PathBuf {
        let path = dir.join("x");
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let spec = ServiceSpec {
            argv,
            restart: RestartMode::OnDemand,
            link: ServiceLink::Display,
            sockets: vec![OwnedFd::from(listener)],
            check: None,
            vars: Vec::new(),
            restart_vars: Vec::new(),
            exit: plain_exit,
        };
        self.services()
            .add(&mut self.host, SATELLITE, spec)
            .unwrap();
        path
    }

    /// Pumps until `client` is answered: `x` when the satellite served it, nothing when its
    /// connection was closed.
    fn answer(&mut self, client: &mut UnixStream, what: &str) -> Vec<u8> {
        client.set_nonblocking(true).unwrap();
        let mut answer = None;
        self.pump_until(what, |_| {
            let mut buf = [0; 8];
            answer = match client.read(&mut buf) {
                Ok(n) => Some(buf[..n].to_vec()),
                Err(e) if e.kind() == ErrorKind::WouldBlock => None,
                Err(e) if e.kind() == ErrorKind::ConnectionReset => Some(Vec::new()),
                Err(e) => panic!("{what}: {e}"),
            };
            answer.is_some()
        });
        answer.unwrap()
    }

    /// Adds the policy host as `script`, a shell script that finds its channel at the fd
    /// `$KOKE_POLICY_FD` and the test's directory at `$KOKEWM_TEST_CHILD_OUT`.
    fn add_policy_host(&mut self, script: &str) {
        let argv = ["/bin/sh", "-c", script].map(String::from).into();
        let link = ServiceLink::Channel { env: POLICY_FD_ENV };
        self.add_program(POLICY, RestartMode::Eager, link, argv);
    }

    fn pid(&mut self, svc: ServiceId) -> Option<Pid> {
        self.host.services().and_then(|s| s.pid(svc))
    }

    /// Whether the process `pid` is one of the services' (kokeWM's helpers).
    fn serves(&mut self, pid: Pid) -> bool {
        self.host.services().is_some_and(|s| s.serves(pid))
    }

    /// Starts the test child once, as a binding's program.
    fn start_program(&mut self) -> Option<Pid> {
        self.services()
            .start_program(&mut self.host, &test_child::argv())
    }

    /// The programs that have not exited.
    fn programs(&mut self) -> Vec<Pid> {
        self.host
            .services()
            .map(|s| s.program_pids())
            .unwrap_or_default()
    }

    /// What the child of `pid` reported.
    fn report(&self, pid: Pid) -> Option<String> {
        test_child::report(self.out.path(), pid.as_raw())
    }

    /// How many children have reported.
    fn reports(&self) -> usize {
        std::fs::read_dir(self.out.path()).unwrap().count()
    }

    /// Pumps the display and the loop until `done` holds.
    fn pump_until(&mut self, what: &str, done: impl FnMut(&mut Self) -> bool) {
        self.pump_within(PATIENCE, what, done);
    }

    /// Pumps the display and the loop until `done` holds, `patience` at most.
    fn pump_within(
        &mut self,
        patience: Duration,
        what: &str,
        mut done: impl FnMut(&mut Self) -> bool,
    ) {
        let clock = MonotonicClock;
        let start = clock.now();
        while !done(self) {
            assert!(
                clock.now().saturating_duration_since(start) < patience,
                "{what}"
            );
            self.display.dispatch_clients(&mut self.host.state).unwrap();
            self.display.flush_clients().unwrap();
            self.event_loop
                .dispatch(Some(Duration::from_millis(5)), &mut self.host)
                .unwrap();
            // As the runtime does on SIGCHLD.
            if let Some(services) = self.host.services() {
                services.reap_unwatched();
            }
        }
    }

    /// Pumps for `d`.
    fn pump_for(&mut self, d: Duration) {
        let until = MonotonicClock.now().checked_add(d).unwrap();
        self.pump_until("", |_| MonotonicClock.now() >= until);
    }
}

impl Drop for Harness {
    /// Ends the children that still run (killing those that ignore the shutdown's SIGTERM),
    /// and reaps them.
    fn drop(&mut self) {
        let handle = self.event_loop.handle();
        if let Some(services) = self.host.services() {
            let pids = services.program_pids();
            services.shut_down(&handle).settle();
            for pid in pids {
                let deadline = now().checked_add(Duration::from_secs(1)).unwrap();
                while waitpid(pid, Some(WaitPidFlag::WNOHANG)) == Ok(WaitStatus::StillAlive) {
                    if now() >= deadline {
                        let _ = nix::sys::signal::killpg(pid, Signal::SIGKILL);
                        let _ = waitpid(pid, None);
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}

fn now() -> MonoTime {
    MonotonicClock.now()
}

/// Where this thread's children that have not been reaped (zombies too) are listed.
const CHILDREN: &str = "/proc/thread-self/children";

/// The children this thread started that have not been reaped (zombies too).
fn children() -> BTreeSet<Pid> {
    std::fs::read_to_string(CHILDREN)
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|pid| pid.parse().ok().map(Pid::from_raw))
        .collect()
}

/// A test's own clean-up of the children this thread started since it was made, which the
/// services may have let go: when dropped, it kills and reaps those not reaped yet.
struct Reaper(BTreeSet<Pid>);

impl Reaper {
    fn new() -> Self {
        assert!(Path::new(CHILDREN).exists(), "the premise: {CHILDREN}");
        Self(children())
    }

    /// The children started since, not reaped yet.
    fn left(&self) -> Vec<Pid> {
        children().difference(&self.0).copied().collect()
    }
}

impl Drop for Reaper {
    fn drop(&mut self) {
        for pid in self.left() {
            if waitpid(pid, Some(WaitPidFlag::WNOHANG)) == Ok(WaitStatus::StillAlive) {
                let _ = nix::sys::signal::killpg(pid, Signal::SIGKILL);
                let _ = nix::sys::signal::kill(pid, Signal::SIGKILL);
                let _ = waitpid(pid, None);
            }
        }
    }
}

/// A start check that allows a start while `open`, and refuses it as `"taken"` otherwise;
/// it records the `WAYLAND_DISPLAY` of the environment each check saw.
#[derive(Debug, Clone, Default)]
struct Gate {
    open: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl StartCheck for Gate {
    fn check(&self, env: &ClientEnv) -> Result<(), String> {
        let display = env
            .vars()
            .find(|(key, _)| *key == "WAYLAND_DISPLAY")
            .map(|(_, value)| value.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(display);
        if self.open.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err("taken".into())
        }
    }
}

/// A `[[startup]]` entry runs once, and its exit is reaped.
#[test]
fn a_startup_entry_runs_once_and_is_reaped() {
    let mut harness = Harness::new(Mode::Exit(0), ClientCaps::NONE);
    harness.add(STARTUP, RestartMode::Never, ServiceLink::Display);
    let pid = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the entry did not exit", |h| h.pid(STARTUP).is_none());
    assert_eq!(
        waitpid(pid, Some(WaitPidFlag::WNOHANG)),
        Err(Errno::ECHILD),
        "reaped"
    );
    harness.pump_for(Duration::from_millis(700));
    assert_eq!(harness.pid(STARTUP), None, "not started again");
    assert_eq!(harness.reports(), 1);
}

/// An eager service that fails starts again, after the backoff.
#[test]
fn a_failing_service_starts_again_after_the_backoff() {
    let mut harness = Harness::new(Mode::Exit(3), ClientCaps::NONE);
    let start = now();
    harness.add(STARTUP, RestartMode::Eager, ServiceLink::Display);
    harness.pump_until("not started again", |h| h.reports() >= 2);
    assert!(
        now().saturating_duration_since(start) >= Duration::from_millis(500),
        "started again before the backoff"
    );
}

/// A service with a connection of its own is a client that holds the service's caps; it
/// sees the global gated on them, and another service without them does not.
#[test]
fn a_service_connection_holds_the_service_caps() {
    let mut harness = Harness::new(Mode::Connect, ClientCaps::INPUT_METHOD);
    harness.add(
        IM,
        RestartMode::Eager,
        ServiceLink::Socket(ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD),
    );
    harness.add(
        POLICY,
        RestartMode::Eager,
        ServiceLink::Socket(ClientCaps::ORDINARY),
    );
    let im = harness.pid(IM).unwrap();
    let policy = harness.pid(POLICY).unwrap();
    harness.pump_until("the services did not connect", |h| {
        h.report(im).is_some() && h.report(policy).is_some()
    });
    assert_eq!(harness.report(im).as_deref(), Some("bound"));
    assert_eq!(harness.report(policy).as_deref(), Some("absent"));
    assert_eq!(harness.gated.binds().len(), 1);
}

/// 3.36 with a fast reconnect: the old instance's connection outlives its process (a
/// process of its own holds it for 1 s), and the new instance binds the exclusive global as
/// soon as it runs. It must not meet the old connection.
#[test]
fn a_restart_waits_for_the_old_connection_to_depart() {
    let mut harness = Harness::new(Mode::Linger, ClientCaps::INPUT_METHOD);
    harness.add(
        IM,
        RestartMode::Eager,
        ServiceLink::Socket(ClientCaps::INPUT_METHOD),
    );
    let first = harness.pid(IM).unwrap();
    harness.pump_until("the first instance did not bind", |h| {
        h.report(first).is_some()
    });
    assert_eq!(harness.gated.binds().len(), 1);
    harness.services().restart(&mut harness.host, IM).unwrap();
    harness.pump_until("the first instance did not exit", |_| {
        matches!(
            waitpid(first, Some(WaitPidFlag::WNOHANG)),
            Err(Errno::ECHILD)
        )
    });
    assert_eq!(
        harness.gated.alive(),
        1,
        "the premise: the old connection outlives its process"
    );
    harness.pump_until("the second instance did not bind", |h| {
        h.gated.binds().len() == 2
    });
    let binds = harness.gated.binds();
    assert_ne!(binds[0].client, binds[1].client);
    assert_eq!(
        binds[1].others_alive, 0,
        "the new instance met the old connection"
    );
    assert_ne!(harness.pid(IM), Some(first));
}

/// A service whose connection departs while it runs (here the compositor ends the
/// connection) is ended, and started again after the backoff.
#[test]
fn a_service_that_loses_its_connection_is_ended_and_restarted() {
    let mut harness = Harness::new(Mode::Connect, ClientCaps::INPUT_METHOD);
    harness.add(
        IM,
        RestartMode::Eager,
        ServiceLink::Socket(ClientCaps::INPUT_METHOD),
    );
    harness.pump_until("the service did not bind", |h| h.gated.binds().len() == 1);
    let first = harness.pid(IM).unwrap();
    let client = harness.gated.binds()[0].client.clone();
    harness
        .display
        .handle()
        .backend_handle()
        .kill_client(client, DisconnectReason::ConnectionClosed);
    harness.pump_until("the service was not started again", |h| {
        h.gated.binds().len() == 2
    });
    assert_eq!(
        waitpid(first, Some(WaitPidFlag::WNOHANG)),
        Err(Errno::ECHILD),
        "the old process was ended and reaped"
    );
}

/// kokeWM's exit sends SIGTERM to the running services, and starts nothing after.
#[test]
fn the_shutdown_ends_the_running_services() {
    let mut harness = Harness::new(Mode::Connect, ClientCaps::NONE);
    harness.add(
        IM,
        RestartMode::Eager,
        ServiceLink::Socket(ClientCaps::NONE),
    );
    harness.add(
        POLICY,
        RestartMode::Never,
        ServiceLink::Socket(ClientCaps::NONE),
    );
    let pids = [harness.pid(IM).unwrap(), harness.pid(POLICY).unwrap()];
    harness.pump_until("the services did not connect", |h| h.reports() == 2);
    let handle = harness.event_loop.handle();
    let services = harness.host.services().unwrap();
    assert_eq!(services.shut_down(&handle).sent(), 2);
    for pid in pids {
        assert_eq!(
            waitpid(pid, None).unwrap(),
            WaitStatus::Signaled(pid, Signal::SIGTERM, false)
        );
    }
    harness.pump_for(Duration::from_millis(700));
    assert_eq!(harness.pid(IM), None);
    assert_eq!(harness.reports(), 2, "nothing started again");
}

/// H5 (m3-plan 3.32): a service is told its own variables over the services' environment (the
/// policy host its places); another service, and a binding's program, are not.
#[test]
fn a_service_is_told_its_own_variables() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    // Written whole: the report appears only once it says what the child saw.
    let script = r#"printf '%s' "${KOKE_TEST_OWN-unset}" > "$KOKEWM_TEST_CHILD_OUT/.$$" && mv "$KOKEWM_TEST_CHILD_OUT/.$$" "$KOKEWM_TEST_CHILD_OUT/$$""#;
    let argv: Vec<String> = ["/bin/sh", "-c", script].map(String::from).into();
    let spec = ServiceSpec {
        argv: argv.clone(),
        restart: RestartMode::Never,
        link: ServiceLink::Display,
        sockets: Vec::new(),
        check: None,
        vars: vec![("KOKE_TEST_OWN".into(), "mine".into())],
        restart_vars: vec![("KOKE_TEST_OWN".into(), "restarted".into())],
        exit: plain_exit,
    };
    harness
        .services()
        .add(&mut harness.host, STARTUP, spec)
        .unwrap();
    harness.add_program(
        ServiceId::Startup(1),
        RestartMode::Never,
        ServiceLink::Display,
        argv.clone(),
    );
    let own = harness.pid(STARTUP).expect("started at once");
    let other = harness.pid(ServiceId::Startup(1)).expect("started at once");
    let program = harness
        .services()
        .start_program(&mut harness.host, &argv)
        .expect("started");
    harness.pump_until("the children did not report", |h| {
        [own, other, program]
            .iter()
            .all(|&pid| h.report(pid).is_some())
    });
    assert_eq!(harness.report(own).as_deref(), Some("mine"));
    assert_eq!(harness.report(other).as_deref(), Some("unset"));
    assert_eq!(harness.report(program).as_deref(), Some("unset"));
}

/// Issue #65: only the instance that a restart someone asked for starts is told so. The first,
/// and the ones started again after a failure, or as the process asked for it (75), are not.
#[test]
fn only_an_asked_for_restart_tells_its_instance_so() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    // Exits with the status in `end` once it is there.
    let script = r#"
        cd "$KOKEWM_TEST_CHILD_OUT"
        printf '%s' "${KOKE_TEST_ASKED-unset}" > ".$$" && mv ".$$" "$$"
        while ! [ -e end ]; do sleep 0.02; done
        status=$(cat end)
        rm end
        exit "$status"
    "#;
    let spec = ServiceSpec {
        argv: ["/bin/sh", "-c", script].map(String::from).into(),
        restart: RestartMode::Eager,
        link: ServiceLink::Display,
        sockets: Vec::new(),
        check: None,
        vars: Vec::new(),
        restart_vars: vec![("KOKE_TEST_ASKED".into(), "yes".into())],
        exit: host_exit,
    };
    harness
        .services()
        .add(&mut harness.host, STARTUP, spec)
        .unwrap();
    let next_report = |harness: &mut Harness, before: Option<Pid>| {
        let mut told = None;
        harness.pump_until("the next instance did not report", |h| {
            told = h
                .pid(STARTUP)
                .filter(|&pid| Some(pid) != before)
                .and_then(|pid| Some((pid, h.report(pid)?)));
            told.is_some()
        });
        told.unwrap()
    };
    let (mut before, told) = next_report(&mut harness, None);
    assert_eq!(told, "unset");
    for status in ["1", "75"] {
        harness
            .services()
            .restart(&mut harness.host, STARTUP)
            .unwrap();
        let (asked, told) = next_report(&mut harness, Some(before));
        assert_eq!(told, "yes");

        let end = harness.out.path().join("end");
        std::fs::write(end.with_extension("new"), status).unwrap();
        std::fs::rename(end.with_extension("new"), &end).unwrap();
        let (again, told) = next_report(&mut harness, Some(asked));
        assert_eq!(told, "unset", "nobody asked for the restart after {status}");
        before = again;
    }
}

/// A binding's program runs once with the services' environment (the test child acts only
/// with it), and its exit is reaped; nothing starts it again.
#[test]
fn a_program_runs_once_and_is_reaped() {
    let mut harness = Harness::new(Mode::Exit(3), ClientCaps::NONE);

    let pid = harness.start_program().expect("started at once");

    assert_eq!(harness.programs(), [pid]);
    harness.pump_until("the program did not exit", |h| h.programs().is_empty());
    assert_eq!(
        waitpid(pid, Some(WaitPidFlag::WNOHANG)),
        Err(Errno::ECHILD),
        "reaped"
    );
    assert_eq!(harness.report(pid).as_deref(), Some("exit"));
    harness.pump_for(Duration::from_millis(700));
    assert_eq!(
        harness.reports(),
        1,
        "a failed program is not started again"
    );
}

/// The bell's command does not start beside itself (one that hangs would pile up), and starts
/// again once it ended; a binding's program does not hold it.
#[test]
fn the_bells_command_runs_one_at_a_time() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let ring = |harness: &mut Harness| {
        harness
            .services()
            .start_bell_command(&mut harness.host, &test_child::argv())
    };
    let program = harness.start_program().expect("started at once");
    let first = ring(&mut harness).expect("started at once");
    assert_eq!(ring(&mut harness), None, "it still runs");
    assert_eq!(harness.programs().len(), 2);

    harness.pump_until("the command did not run", |h| h.report(first).is_some());
    nix::sys::signal::killpg(first, Signal::SIGTERM).unwrap();
    harness.pump_until("the command did not end", |h| h.programs() == [program]);
    let second = ring(&mut harness).expect("the last one ended");
    harness.pump_until("the command did not run again", |h| {
        h.report(second).is_some()
    });
}

/// kokeWM's exit sends SIGTERM to the programs that still run, as to the services, and
/// starts none after.
#[test]
fn the_shutdown_ends_the_running_programs() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let pid = harness.start_program().expect("started at once");
    harness.pump_until("the program did not run", |h| h.report(pid).is_some());

    let handle = harness.event_loop.handle();
    let services = harness.host.services().unwrap();
    assert_eq!(services.shut_down(&handle).sent(), 1);

    assert_eq!(
        waitpid(pid, None).unwrap(),
        WaitStatus::Signaled(pid, Signal::SIGTERM, false)
    );
    assert!(harness.programs().is_empty());
    assert_eq!(
        harness.start_program(),
        None,
        "nothing starts after the exit"
    );
}

/// The shell's `printf` format that writes the frame of a policy host's `Hello`.
fn hello_printf() -> String {
    let hello = FromPolicy::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        host_name: "script".into(),
        min_version: 0,
    });
    let frame = Encoder::default().encode(hello).unwrap();
    frame.iter().map(|byte| format!("\\{byte:03o}")).collect()
}

/// The policy host's process gets its channel at `KOKE_POLICY_FD`; over it, the host that
/// says `Hello` is the policy. (The host reports before it says `Hello`: the other way
/// round, the report might not be written yet when kokeWM has read the `Hello`.)
#[test]
fn a_policy_host_says_hello_over_its_channel() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    harness.add_policy_host(&format!(
        r#"echo hello > "$KOKEWM_TEST_CHILD_OUT/$$"; printf '{}' >&"$KOKE_POLICY_FD"; exec cat <&"$KOKE_POLICY_FD" > /dev/null"#,
        hello_printf()
    ));
    let pid = harness.pid(POLICY).expect("started at once");
    harness.pump_until("the host did not say hello", |h| {
        h.host.state.policy_answering()
    });
    assert_eq!(harness.report(pid).as_deref(), Some("hello\n"));
}

/// kokeWM cuts a host (here one that does not say `Hello` in time): its process is ended
/// and started again after the backoff.
#[test]
fn a_policy_host_that_kokewm_cuts_is_ended_and_restarted() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let clock = Arc::new(ManualClock::new(now()));
    harness.host.state.policy.use_clock(clock.clone());
    harness.add_policy_host(
        r#"echo silent > "$KOKEWM_TEST_CHILD_OUT/$$"; exec cat <&"$KOKE_POLICY_FD" > /dev/null"#,
    );
    let first = harness.pid(POLICY).expect("started at once");
    harness.pump_until("the host did not run", |h| h.report(first).is_some());

    clock.advance(Duration::from_secs(5));
    harness.host.state.policy_due();

    harness.pump_until("the host was not started again", |h| {
        h.pid(POLICY)
            .is_some_and(|pid| pid != first && h.report(pid).is_some())
    });
    assert_eq!(
        waitpid(first, Some(WaitPidFlag::WNOHANG)),
        Err(Errno::ECHILD),
        "the cut host was ended and reaped"
    );
}

/// The host's process exits while a process it started holds the other end of its channel:
/// the exit closes the channel at once, while the holder still runs; the holder, a member
/// of the failed host's process group, is ended before the next host starts (B5-04).
#[test]
fn the_exit_of_a_policy_host_closes_its_channel() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    harness
        .host
        .services()
        .unwrap()
        .kill_after(Duration::from_secs(2));
    let link = ServiceLink::Channel { env: POLICY_FD_ENV };
    harness.add_program(
        POLICY,
        RestartMode::Eager,
        link,
        with_a_stubborn_member("exit 3"),
    );
    let first = harness.pid(POLICY).expect("started at once");
    harness.pump_until("the host did not run", |h| h.report(first).is_some());
    let holder = holder_of(&harness, first).expect("the holder's pid");

    harness.pump_until("the host's exit did not close its channel", |h| {
        h.host
            .services()
            .is_some_and(|s| s.channel(POLICY, first).is_none())
    });
    let held_on = running(holder);
    harness.pump_until("the host was not started again", |h| {
        h.pid(POLICY).is_some_and(|pid| pid != first)
    });
    let holder_ran_on = running(holder);
    kill_holders(&harness);

    assert!(
        held_on,
        "the channel closed with the holder, not with the exit"
    );
    assert!(!holder_ran_on, "the next host started beside the holder");
}

/// A policy host that exits 0 although kokeWM did not end it (the policy's own
/// `Environment.Exit(0)`, m3-plan 3.29) failed: it is started again after the backoff.
#[test]
fn a_policy_host_that_exits_0_unasked_failed_and_starts_again() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    harness.add_policy_host(&format!(
        r#"echo exit > "$KOKEWM_TEST_CHILD_OUT/$$"; printf '{}' >&"$KOKE_POLICY_FD"; exit 0"#,
        hello_printf()
    ));
    let first = harness.pid(POLICY).expect("started at once");
    let start = now();
    harness.pump_until("the host was not started again", |h| {
        h.pid(POLICY).is_some_and(|pid| pid != first)
    });
    assert!(
        now().saturating_duration_since(start) >= Duration::from_millis(500),
        "started again before the backoff"
    );
    assert_eq!(harness.host.services().unwrap().failures(POLICY), 1);
}

/// A policy host that exits 75 asks to be started again (m3-plan 4.5): it is, at once, and
/// that is no failure.
#[test]
fn a_policy_host_that_asks_for_a_restart_starts_again_without_a_failure() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    harness.add_policy_host(&format!(
        r#"echo exit > "$KOKEWM_TEST_CHILD_OUT/$$"; printf '{}' >&"$KOKE_POLICY_FD"; exit 75"#,
        hello_printf()
    ));
    let first = harness.pid(POLICY).expect("started at once");
    harness.pump_until("the host was not started again", |h| {
        h.pid(POLICY).is_some_and(|pid| pid != first)
    });
    assert_eq!(harness.host.services().unwrap().failures(POLICY), 0);
}

/// Any other service's 75 says nothing more: a failure.
#[test]
fn another_service_that_exits_75_failed() {
    let mut harness = Harness::new(Mode::Exit(75), ClientCaps::NONE);
    harness.add(STARTUP, RestartMode::Eager, ServiceLink::Display);
    harness.pump_until("not started again", |h| h.reports() >= 2);
    assert!(harness.host.services().unwrap().failures(STARTUP) >= 1);
}

/// D8, the fake satellite: an on-demand service does not start until a connection waits on
/// its socket; then it starts, inherits the socket and serves the connection.
#[test]
fn an_on_demand_service_starts_on_the_first_connection_and_serves_it() {
    let mut harness = Harness::new(Mode::Serve(0), ClientCaps::NONE);
    let dir = tempfile::tempdir().unwrap();
    let path = harness.add_activated(test_child::serve_argv(), dir.path());
    harness.pump_for(Duration::from_millis(300));
    assert_eq!(harness.pid(SATELLITE), None, "started before a connection");

    let mut client = UnixStream::connect(&path).unwrap();

    assert_eq!(harness.answer(&mut client, "not served"), b"x");
    assert_eq!(harness.reports(), 1);
}

/// D7: the processes of the services' running instances, and of their process groups (the
/// clients a `[[startup]]` shell starts), are kokeWM's helpers, which `--exit-when-clients-exit`
/// does not wait for: the socket-activated satellite's, a startup entry's and its children's.
/// A binding's program is not, nor kokeWM, nor an instance that ended.
#[test]
fn the_services_serve_their_instances_and_their_process_groups() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let dir = tempfile::tempdir().unwrap();
    let path = harness.add_activated(test_child::serve_argv(), dir.path());
    let child_file = harness.out.path().join("child");
    let script = format!(
        "sleep 30 & echo $! > '{}'; wait",
        child_file.to_str().expect("a UTF-8 path")
    );
    let argv = ["/bin/sh", "-c", &script].map(String::from).into();
    harness.add_program(STARTUP, RestartMode::Never, ServiceLink::Display, argv);
    let startup = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the startup shell did not start its child", |_| {
        std::fs::read_to_string(&child_file).is_ok_and(|s| s.ends_with('\n'))
    });
    let child: i32 = std::fs::read_to_string(&child_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let child = Pid::from_raw(child);
    assert!(harness.serves(startup));
    assert!(
        harness.serves(child),
        "a child in the entry's process group"
    );

    let _client = UnixStream::connect(&path).unwrap();
    harness.pump_until("not started on the connection", |h| {
        h.pid(SATELLITE).is_some_and(|pid| h.report(pid).is_some())
    });
    let satellite = harness.pid(SATELLITE).unwrap();
    assert!(harness.serves(satellite));

    let program = harness.start_program().expect("the program started");
    assert!(!harness.serves(program), "a binding's program is a client");
    assert!(!harness.serves(Pid::this()));

    harness
        .services()
        .restart(&mut harness.host, STARTUP)
        .unwrap();
    harness.pump_until("the startup entry did not start again", |h| {
        h.pid(STARTUP).is_some_and(|pid| pid != startup)
    });
    assert!(!harness.serves(startup), "an instance that ended");
}

/// D7: a service that ignores SIGTERM is killed (SIGKILL to its process group) once its
/// grace is over, so that a restart is not stuck: the next instance starts then.
#[test]
fn a_service_that_ignores_sigterm_is_killed_after_its_grace() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let grace = Duration::from_millis(300);
    if let Some(services) = harness.host.services() {
        services.kill_after(grace);
    }
    harness.add_program(
        STARTUP,
        RestartMode::Eager,
        ServiceLink::Display,
        test_child::stubborn_argv(),
    );
    let first = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the first instance did not report", |h| {
        h.report(first).is_some()
    });

    let asked = now();
    harness
        .services()
        .restart(&mut harness.host, STARTUP)
        .unwrap();
    harness.pump_for(Duration::from_millis(100));
    assert_eq!(harness.pid(STARTUP), Some(first), "SIGTERM is ignored");
    harness.pump_until("the first instance was not killed", |h| {
        h.pid(STARTUP).is_some_and(|pid| pid != first)
    });

    assert!(
        now().saturating_duration_since(asked) >= grace,
        "killed before its grace"
    );
    assert_eq!(
        waitpid(first, Some(WaitPidFlag::WNOHANG)),
        Err(Errno::ECHILD),
        "reaped"
    );
}

/// B5-08: an instance reaped after its SIGTERM takes the timer of its SIGKILL with it, so
/// that the timer cannot fire at a later instance that got the same pid.
#[test]
fn a_reaped_instance_disarms_its_kill() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    if let Some(services) = harness.host.services() {
        services.kill_after(Duration::from_secs(60));
    }
    harness.add(STARTUP, RestartMode::Eager, ServiceLink::Display);
    let first = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the first instance did not report", |h| {
        h.report(first).is_some()
    });

    harness
        .services()
        .restart(&mut harness.host, STARTUP)
        .unwrap();
    harness.pump_until("the next instance did not start", |h| {
        h.pid(STARTUP).is_some_and(|pid| pid != first)
    });

    let services = harness.host.services().unwrap();
    assert!(
        !services.kills.contains_key(&STARTUP),
        "the kill of the reaped instance is still armed"
    );
}

/// Whether the process `pid` runs (it is there, and no zombie).
fn running(pid: Pid) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .is_some_and(|state| state != "Z")
    })
}

/// The pid an instance `pid` wrote to its `holder-<pid>` file: a process it started in its
/// process group.
fn holder_of(harness: &Harness, pid: Pid) -> Option<Pid> {
    std::fs::read_to_string(harness.out.path().join(format!("holder-{pid}")))
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .map(Pid::from_raw)
}

/// A shell script that starts, in its process group, a process that ignores SIGTERM and
/// writes its pid to `holder-$$`, then reports and does `then`. It reports only once the
/// member ignores SIGTERM: a group SIGTERM sent right after `then` must not find the member
/// still before its `trap` (it did under load).
fn with_a_stubborn_member(then: &str) -> Vec<String> {
    let script = format!(
        r#"(trap "" TERM; : > "$KOKEWM_TEST_CHILD_OUT/ready-$$"; exec sleep 30) & while [ ! -e "$KOKEWM_TEST_CHILD_OUT/ready-$$" ]; do sleep 0.01; done; echo $! > "$KOKEWM_TEST_CHILD_OUT/holder-$$"; echo run > "$KOKEWM_TEST_CHILD_OUT/$$"; {then}"#
    );
    ["/bin/sh", "-c", &script].map(String::from).into()
}

/// Kills the holders the instances wrote down (the test's own clean-up).
fn kill_holders(harness: &Harness) {
    for entry in std::fs::read_dir(harness.out.path()).unwrap() {
        let name = entry.unwrap().file_name();
        if let Some(pid) = name.to_str().and_then(|n| n.strip_prefix("holder-"))
            && let Some(holder) = holder_of(harness, Pid::from_raw(pid.parse().unwrap()))
        {
            let _ = nix::sys::signal::kill(holder, Signal::SIGKILL);
        }
    }
}

/// B5-03: kokeWM's exit sends SIGTERM, waits out the grace, kills a service that did not
/// take it (SIGKILL to its process group) and reaps it: nothing of it outlives kokeWM.
#[test]
fn the_exit_kills_a_service_that_ignores_sigterm_and_reaps_it() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let grace = Duration::from_millis(300);
    harness.host.services().unwrap().kill_after(grace);
    let _reaper = Reaper::new();
    harness.add_program(
        STARTUP,
        RestartMode::Eager,
        ServiceLink::Display,
        test_child::stubborn_argv(),
    );
    let pid = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the instance did not report", |h| h.report(pid).is_some());

    let handle = harness.event_loop.handle();
    let ending = harness.host.services().unwrap().shut_down(&handle);
    assert_eq!(ending.sent(), 1);
    let start = now();
    ending.settle();

    assert!(
        now().saturating_duration_since(start) >= grace,
        "killed before its grace"
    );
    assert_eq!(
        nix::sys::signal::killpg(pid, None),
        Err(Errno::ESRCH),
        "its process group is gone"
    );
    assert_eq!(
        waitpid(pid, Some(WaitPidFlag::WNOHANG)),
        Err(Errno::ECHILD),
        "reaped"
    );
}

/// B5-03: an instance that was being ended when kokeWM exits (a restart sent it SIGTERM and
/// armed its kill) is still killed and reaped: the exit does not drop its kill.
#[test]
fn the_exit_keeps_the_kill_of_an_instance_being_ended() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    harness
        .host
        .services()
        .unwrap()
        .kill_after(Duration::from_millis(300));
    let _reaper = Reaper::new();
    harness.add_program(
        STARTUP,
        RestartMode::Eager,
        ServiceLink::Display,
        test_child::stubborn_argv(),
    );
    let pid = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the instance did not report", |h| h.report(pid).is_some());
    harness
        .services()
        .restart(&mut harness.host, STARTUP)
        .unwrap();

    let handle = harness.event_loop.handle();
    harness.host.services().unwrap().shut_down(&handle).settle();

    assert_eq!(nix::sys::signal::killpg(pid, None), Err(Errno::ESRCH));
    assert_eq!(waitpid(pid, Some(WaitPidFlag::WNOHANG)), Err(Errno::ECHILD));
}

/// B5-04: an instance that failed is over only once its process group is: a process it
/// left in its group (one that ignores SIGTERM, here) is ended before the next instance
/// starts, which never runs beside it.
#[test]
fn a_failed_instance_s_process_group_is_gone_before_the_next_starts() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    harness
        .host
        .services()
        .unwrap()
        .kill_after(Duration::from_millis(300));
    harness.add_program(
        STARTUP,
        RestartMode::Eager,
        ServiceLink::Display,
        with_a_stubborn_member("exit 3"),
    );
    let first = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the first instance did not report", |h| {
        h.report(first).is_some()
    });
    let holder = holder_of(&harness, first).expect("the member's pid");

    harness.pump_until("the next instance did not start", |h| {
        h.pid(STARTUP).is_some_and(|pid| pid != first)
    });
    let member_ran_on = running(holder);
    kill_holders(&harness);

    assert!(
        !member_ran_on,
        "the next instance started beside the failed one's process group"
    );
    assert_eq!(harness.host.services().unwrap().failures(STARTUP), 1);
}

/// B5-04: a restart ends the instance's whole process group: a member that ignores SIGTERM
/// is killed once the grace is over, although the instance's own process took the SIGTERM;
/// the next instance starts after that.
#[test]
fn a_restart_kills_a_group_member_that_ignores_sigterm() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let grace = Duration::from_millis(300);
    harness.host.services().unwrap().kill_after(grace);
    harness.add_program(
        STARTUP,
        RestartMode::Eager,
        ServiceLink::Display,
        with_a_stubborn_member("wait"),
    );
    let first = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the first instance did not report", |h| {
        h.report(first).is_some()
    });
    let holder = holder_of(&harness, first).expect("the member's pid");

    harness
        .services()
        .restart(&mut harness.host, STARTUP)
        .unwrap();
    let mut member_ran_on = false;
    harness.pump_within(
        grace * 4,
        "the member outlived its grace, or nothing started again",
        |h| {
            let started = h.pid(STARTUP).is_some_and(|pid| pid != first);
            member_ran_on |= started && running(holder);
            started && !running(holder)
        },
    );
    kill_holders(&harness);

    assert!(
        !member_ran_on,
        "the next instance started beside the member"
    );
}

/// B5-04's bound (ADR-020's addendum 12, the user's decision): a `[[startup]]` entry that
/// runs once and exits cleanly keeps what it started (`sh -c 'waybar &'`): kokeWM does not
/// touch its process group.
#[test]
fn a_startup_entry_that_exits_cleanly_keeps_its_children() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let grace = Duration::from_millis(300);
    harness.host.services().unwrap().kill_after(grace);
    let script = r#"sleep 30 & echo $! > "$KOKEWM_TEST_CHILD_OUT/holder-$$"; echo run > "$KOKEWM_TEST_CHILD_OUT/$$"; exit 0"#;
    let argv = ["/bin/sh", "-c", script].map(String::from).into();
    harness.add_program(STARTUP, RestartMode::Never, ServiceLink::Display, argv);
    let first = harness.pid(STARTUP).expect("started at once");
    harness.pump_until("the entry did not exit", |h| {
        h.report(first).is_some() && h.pid(STARTUP).is_none()
    });
    let holder = holder_of(&harness, first).expect("the child's pid");

    harness.pump_for(grace * 2);
    let child_runs = running(holder);
    let services = harness.host.services().unwrap();
    let (serves, has_started) = (services.serves(holder), services.has_started(holder));
    kill_holders(&harness);

    assert!(child_runs, "the entry's child was ended");
    assert!(!serves, "the entry is over");
    assert!(has_started, "it is of the session's start all the same");
}

/// B5-05: an instance whose exit cannot be watched (kokeWM out of fds) is killed at once
/// (SIGKILL to its process group: one that ignores SIGTERM would run beside the next) and
/// reaped, before the next instance starts after the backoff, as after any failure.
#[test]
fn a_service_whose_exit_cannot_be_watched_is_killed_and_reaped_before_it_starts_again() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    if let Some(services) = harness.host.services() {
        services.fail_exit_watches(1);
    }
    let reaper = Reaper::new();
    harness.add_program(
        STARTUP,
        RestartMode::Eager,
        ServiceLink::Display,
        test_child::stubborn_argv(),
    );
    let services = harness.host.services().unwrap();
    assert_eq!(services.exit_watches_to_fail, 0, "the premise: it started");
    assert_eq!(services.pid(STARTUP), None, "the premise: not watched");

    harness.pump_until("the service was not started again", |h| {
        h.pid(STARTUP).is_some()
    });

    let second = harness.pid(STARTUP).unwrap();
    assert_eq!(
        reaper.left(),
        [second],
        "the first instance runs on, or is a zombie"
    );
}

/// B5-05: a binding's program whose exit cannot be watched is killed at once and reaped.
#[test]
fn a_program_whose_exit_cannot_be_watched_is_killed_and_reaped() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    if let Some(services) = harness.host.services() {
        services.fail_exit_watches(1);
    }
    let reaper = Reaper::new();
    let started = harness
        .services()
        .start_program(&mut harness.host, &test_child::stubborn_argv());
    assert_eq!(started, None, "the premise: the program is not watched");
    let services = harness.host.services().unwrap();
    assert_eq!(services.exit_watches_to_fail, 0, "the premise: it started");

    harness.pump_until("the program was not killed and reaped", |_| {
        reaper.left().is_empty()
    });
}

/// D8, the fake satellite: once an instance has ended, the next one waits for the next
/// connection.
#[test]
fn an_on_demand_service_waits_again_once_it_ended() {
    let mut harness = Harness::new(Mode::Serve(0), ClientCaps::NONE);
    let dir = tempfile::tempdir().unwrap();
    let path = harness.add_activated(test_child::serve_argv(), dir.path());
    let mut first = UnixStream::connect(&path).unwrap();
    assert_eq!(harness.answer(&mut first, "the first not served"), b"x");
    harness.pump_until("the first instance did not end", |h| {
        h.pid(SATELLITE).is_none()
    });

    harness.pump_for(Duration::from_millis(300));
    assert_eq!(harness.reports(), 1, "started again without a connection");

    let mut second = UnixStream::connect(&path).unwrap();
    assert_eq!(harness.answer(&mut second, "the second not served"), b"x");
    assert_eq!(harness.reports(), 2);
}

/// D8, the fake satellite: an instance that fails is started for the next connection after
/// the backoff (0.5, 1, 2, then 4 s), and the fifth failure within 20 s gives up: a
/// connection then is closed at once, and nothing starts.
#[test]
fn a_failing_on_demand_service_gives_up_and_closes_the_connections() {
    let mut harness = Harness::new(Mode::Serve(3), ClientCaps::NONE);
    let dir = tempfile::tempdir().unwrap();
    let path = harness.add_activated(test_child::serve_argv(), dir.path());
    for n in 1..=5 {
        let mut client = UnixStream::connect(&path).unwrap();
        assert_eq!(
            harness.answer(&mut client, "not served"),
            b"x",
            "instance {n}"
        );
        harness.pump_until("the instance did not end", |h| h.pid(SATELLITE).is_none());
    }

    let mut client = UnixStream::connect(&path).unwrap();
    let start = now();
    assert_eq!(harness.answer(&mut client, "not closed"), b"");
    assert!(
        now().saturating_duration_since(start) < Duration::from_secs(1),
        "closed only after a wait"
    );
    harness.pump_for(Duration::from_millis(300));
    assert_eq!(harness.reports(), 5, "started after it gave up");
    assert_eq!(harness.pid(SATELLITE), None);
}

/// A connection that the service cannot be started for (its program is missing) is closed
/// at once, rather than left waiting (fcitx5 waits for its X connection while it starts,
/// m2-plan 14.4).
#[test]
fn a_connection_an_on_demand_service_cannot_serve_is_closed() {
    let mut harness = Harness::new(Mode::Serve(0), ClientCaps::NONE);
    let dir = tempfile::tempdir().unwrap();
    let missing = vec!["kokewm-test-no-such-program".to_owned()];
    let path = harness.add_activated(missing, dir.path());

    let mut client = UnixStream::connect(&path).unwrap();

    assert_eq!(harness.answer(&mut client, "not closed"), b"");
    assert_eq!(harness.pid(SATELLITE), None);
}

/// I5: a service whose start check refuses (another fcitx5 owns its bus name) is not
/// started, which is no failure: nothing starts it after a backoff. A restart checks again,
/// in the services' environment: refused, it says why; allowed, the service starts.
#[test]
fn a_refused_start_waits_for_a_restart_that_is_allowed() {
    let mut harness = Harness::new(Mode::Connect, ClientCaps::INPUT_METHOD);
    let gate = Gate::default();
    harness.add_checked(
        IM,
        ServiceLink::Socket(ClientCaps::INPUT_METHOD),
        gate.clone(),
    );
    assert_eq!(harness.pid(IM), None, "refused");
    harness.pump_for(Duration::from_millis(700));
    assert_eq!(harness.reports(), 0, "started again after a backoff");

    let refused = harness.services().restart(&mut harness.host, IM);
    assert!(
        matches!(&refused, Err(RestartError::Refused(reason)) if reason == "taken"),
        "{refused:?}"
    );
    assert_eq!(harness.pid(IM), None);

    gate.open.store(true, Ordering::Relaxed);
    harness
        .services()
        .restart(&mut harness.host, IM)
        .expect("a restart that is allowed");
    let pid = harness.pid(IM).expect("started at once");
    harness.pump_until("the service did not connect", |h| h.report(pid).is_some());
    assert_eq!(harness.report(pid).as_deref(), Some("bound"));
    assert_eq!(
        *gate.seen.lock().unwrap_or_else(PoisonError::into_inner),
        ["kokewm-test-absent"; 3],
        "each start was checked, in the services' environment"
    );
}

/// A restart of a service the session does not have (the input method with `[ime]` off)
/// says so.
#[test]
fn restarting_a_missing_service_says_so() {
    let mut harness = Harness::new(Mode::Wait, ClientCaps::NONE);
    let missing = harness.services().restart(&mut harness.host, IM);
    assert!(
        matches!(missing, Err(RestartError::Supervisor(_))),
        "{missing:?}"
    );
}
