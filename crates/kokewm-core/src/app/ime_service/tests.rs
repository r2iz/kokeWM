// SPDX-License-Identifier: GPL-3.0-or-later
//! The input method as a supervised service (m2-plan I5). L0: its spec from `[ime]`, the
//! check of fcitx5's bus name, busctl's answers. L1: busctl on a sandbox's own bus. L2: the
//! test child acting as fcitx5 on the fixture, restarted as kokectl and the binding ask.

use std::ffi::OsStr;
use std::fs;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::Duration;

use calloop::EventLoop;
use koke_time::Clock as _;
use nix::errno::Errno;
use nix::sys::wait::{WaitPidFlag, waitpid};
use nix::unistd::Pid;
use tempfile::TempDir;

use super::{BUS_NAME, Busctl, NameOwners, OwnerError, has_owner, owner_pid, service};
use crate::app::InsertClientError;
use crate::app::client::ClientCaps;
use crate::app::clock::MonotonicClock;
use crate::app::launch::ClientEnv;
use crate::app::launch::test_child::{self, Mode};
use crate::app::services::{
    ChannelError, ChannelId, ChannelReady, ServiceHost, ServiceLink, ServiceLoop, Services,
};
use crate::app::supervisor::{RestartMode, ServiceId};
use crate::config::ImeConfig;
use crate::testkit::client::{
    ClientSurface, ClientTextInput, ClientToplevel, TestClient, TextInputEvent, TextInputRequest,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT};
use crate::testkit::sandbox::{Sandbox, SandboxDir};

const IM: ServiceId = ServiceId::InputMethod;
/// evdev's R.
const KEY_R: u32 = 19;
/// How long any wait of these tests may take.
const PATIENCE: Duration = Duration::from_secs(20);

/// Who owns fcitx5's bus name, as the check is told.
#[derive(Debug)]
enum Owner {
    Nobody,
    Process(Pid),
    Unknown,
}

impl NameOwners for Owner {
    fn owner(&self, name: &str, _env: &ClientEnv) -> Result<Option<Pid>, OwnerError> {
        assert_eq!(name, "org.fcitx.Fcitx5");
        match self {
            Self::Nobody => Ok(None),
            Self::Process(pid) => Ok(Some(*pid)),
            Self::Unknown => Err(OwnerError::Answer("?".into())),
        }
    }
}

fn ime(command: &[&str]) -> ImeConfig {
    ImeConfig {
        enabled: true,
        command: command.iter().map(|&arg| arg.to_owned()).collect(),
    }
}

fn env() -> ClientEnv {
    ClientEnv::from_host([], OsStr::new("kokewm-test-absent"))
}

#[test]
fn the_input_method_is_fcitx5_with_its_privileges_on_a_connection_of_its_own() {
    let spec = service(&ImeConfig::default(), Box::new(Owner::Nobody)).expect("[ime] is on");
    assert_eq!(
        spec.argv,
        ["fcitx5"],
        "no -r: kokeWM never replaces an fcitx5"
    );
    assert_eq!(spec.restart, RestartMode::Eager);
    assert_eq!(
        spec.link,
        ServiceLink::Socket(
            ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD
        )
    );
    assert!(spec.sockets.is_empty());
    assert!(spec.check.is_some(), "the bus name is checked first");
}

#[test]
fn the_command_runs_as_configured() {
    let command = ["env", "LIBSKK_DATA_PATH=/x", "fcitx5", "--verbose=*=4"];
    let spec = service(&ime(&command), Box::new(Owner::Nobody)).expect("[ime] is on");
    assert_eq!(spec.argv, command);
}

#[test]
fn there_is_no_input_method_service_with_ime_off() {
    let config = ImeConfig {
        enabled: false,
        ..ImeConfig::default()
    };
    assert!(service(&config, Box::new(Owner::Nobody)).is_none());
}

/// A pid that no process has: a child's, once it was reaped.
fn dead_pid() -> Pid {
    let mut child = std::process::Command::new("true").spawn().expect("true");
    child.wait().expect("true ends");
    Pid::from_raw(i32::try_from(child.id()).expect("a pid fits"))
}

/// The input method starts unless another live process owns fcitx5's bus name: then it
/// says which. A name a dead process still seems to own (the bus has not seen it go: the
/// previous instance, just ended) and a bus that cannot be asked do not stop it (fcitx5
/// itself never takes the name from another without -r).
#[test]
fn the_input_method_starts_unless_another_live_process_owns_its_bus_name() {
    let check = |owner| {
        let spec = service(&ImeConfig::default(), Box::new(owner)).expect("[ime] is on");
        spec.check.expect("a check").check(&env())
    };
    assert_eq!(check(Owner::Nobody), Ok(()));
    let live = Pid::this();
    let refused = check(Owner::Process(live)).expect_err("owned by a live process");
    assert!(refused.contains("org.fcitx.Fcitx5"), "{refused}");
    assert!(refused.contains(&format!("pid {live}")), "{refused}");
    assert_eq!(check(Owner::Process(dead_pid())), Ok(()));
    assert_eq!(check(Owner::Unknown), Ok(()));
}

#[test]
fn busctl_answers_are_read_strictly() {
    assert_eq!(has_owner("b true\n").ok(), Some(true));
    assert_eq!(has_owner("b false\n").ok(), Some(false));
    assert_eq!(owner_pid("u 4242\n").ok(), Some(Pid::from_raw(4242)));
    for garbage in ["", "b maybe", "s true", "true"] {
        assert!(has_owner(garbage).is_err(), "{garbage:?}");
    }
    for garbage in ["", "u", "u -1", "u 0", "u x", "i 42", "u 4294967295"] {
        assert!(owner_pid(garbage).is_err(), "{garbage:?}");
    }
}

/// The session bus's policy with no service directories (nothing is activated on it),
/// listening at `ADDRESS`.
const BUS_CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>ADDRESS</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

/// A sandbox under `target/` (testkit), with its own session bus once started; its
/// processes end with it.
struct SandboxBus {
    sandbox: Sandbox,
    processes: Vec<Child>,
}

impl SandboxBus {
    /// The sandbox of `test`, without a bus.
    fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ime-service-bus");
        fs::create_dir_all(&base).expect("the sandboxes' directory");
        let root = base.join(format!("{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        Self {
            sandbox: Sandbox::create(root).expect("a sandbox"),
            processes: Vec::new(),
        }
    }

    /// Starts `program` with `args` in the sandbox (and nowhere else).
    fn spawn(&mut self, program: &str, args: &[&str]) -> Pid {
        let mut command = self.sandbox.command(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        self.sandbox
            .check(&command)
            .expect("it runs in the sandbox");
        let child = command.spawn().unwrap_or_else(|e| panic!("{program}: {e}"));
        let pid = Pid::from_raw(i32::try_from(child.id()).expect("a pid fits"));
        self.processes.push(child);
        pid
    }

    /// Starts the sandbox's session bus, and waits for its socket.
    fn start_bus(&mut self) {
        let config = self.sandbox.dir(SandboxDir::Runtime).join("bus.conf");
        let address = self.sandbox.bus_address();
        let address = address.to_str().expect("a UTF-8 path");
        fs::write(&config, BUS_CONFIG.replace("ADDRESS", address)).expect("the bus config");
        let config = format!("--config-file={}", config.display());
        self.spawn("dbus-daemon", &[&config, "--nofork", "--nopidfile"]);
        let socket = self.sandbox.dir(SandboxDir::Runtime).join("bus");
        wait("the bus did not listen", || socket.exists());
    }

    /// The services' environment in the sandbox.
    fn env(&self) -> ClientEnv {
        let env = ClientEnv::from_host(self.sandbox.env(), OsStr::new("kokewm-test-absent"));
        let bus = env
            .vars()
            .find(|(key, _)| *key == "DBUS_SESSION_BUS_ADDRESS")
            .map(|(_, value)| value.to_owned());
        assert_eq!(
            bus,
            Some(self.sandbox.bus_address()),
            "the sandbox's bus only"
        );
        env
    }
}

impl Drop for SandboxBus {
    fn drop(&mut self) {
        for child in &mut self.processes {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Waits until `done` holds.
fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let start = MonotonicClock.now();
    while !done() {
        assert!(
            MonotonicClock.now().saturating_duration_since(start) < PATIENCE,
            "{what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// L1, on a sandbox's own bus: nobody owns fcitx5's name, then a process that claims it
/// does, and busctl names its pid.
#[test]
fn busctl_names_the_owner_of_fcitx5s_bus_name() {
    let mut bus = SandboxBus::new("owner");
    bus.start_bus();
    let env = bus.env();
    assert_eq!(Busctl.owner(BUS_NAME, &env).expect("an answer"), None);

    let claim = format!("--name={BUS_NAME}");
    let owner = bus.spawn("dbus-test-tool", &["echo", &claim]);

    wait("the name was not owned", || {
        Busctl.owner(BUS_NAME, &env).ok() == Some(Some(owner))
    });
}

/// L1: without a bus at the address, busctl cannot answer.
#[test]
fn busctl_without_a_bus_is_an_error() {
    let bus = SandboxBus::new("no-bus");
    assert!(Busctl.owner(BUS_NAME, &bus.env()).is_err());
}

/// L1: a bus that takes the connection and never answers (hung) stalls the start check, which
/// runs in the event loop, for a short while only: busctl is given up on with a timeout.
#[test]
fn a_hung_bus_is_given_up_on_quickly() {
    let bus = SandboxBus::new("hung-bus");
    let socket = bus.sandbox.dir(SandboxDir::Runtime).join("bus");
    let _hung = std::os::unix::net::UnixListener::bind(&socket).expect("a listening socket");
    let start = MonotonicClock.now();

    let answer = Busctl.owner(BUS_NAME, &bus.env());

    let took = MonotonicClock.now().saturating_duration_since(start);
    assert!(matches!(answer, Err(OwnerError::Timeout(_))), "{answer:?}");
    assert!(took < Duration::from_millis(600), "the check took {took:?}");
}

/// The loop data of the services' sources: the fixture, whose state the input method's
/// connection joins, and the services.
struct Host {
    fixture: Fixture,
    services: Option<Services>,
}

impl ServiceHost for Host {
    fn services(&mut self) -> Option<&mut Services> {
        self.services.as_mut()
    }

    fn add_service_client(
        &mut self,
        stream: UnixStream,
        caps: ClientCaps,
    ) -> Result<OwnedFd, InsertClientError> {
        Ok(self
            .fixture
            .state_mut()
            .insert_client_with(stream, caps)?
            .departure)
    }

    fn add_service_channel(
        &mut self,
        svc: ServiceId,
        _stream: UnixStream,
    ) -> Result<ChannelId, ChannelError> {
        Err(ChannelError::NoChannel(svc))
    }

    fn service_channel_ready(&mut self, _: ServiceId, _: ChannelId, _: ChannelReady) -> bool {
        false
    }

    fn close_service_channel(&mut self, _: ServiceId, _: ChannelId) {}
}

/// A window with the keyboard and an enabled text input on the fixture, and the input
/// method service run as the test child acting as fcitx5 on its connection.
struct Session {
    event_loop: EventLoop<'static, Host>,
    host: Host,
    client: TestClient,
    toplevel: ClientToplevel,
    text_input: ClientTextInput,
    out: TempDir,
}

impl Session {
    fn start(mode: Mode) -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture.map_toplevel(&mut client).expect("a window");
        let text_input = client.text_input().expect("a text input");
        client
            .text_input_requests(
                text_input,
                &[TextInputRequest::Enable, TextInputRequest::Commit],
            )
            .expect("requests");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let out = tempfile::tempdir().expect("a directory");
        let mut env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
        for (key, value) in test_child::vars(mode, out.path()) {
            env.set(key, value);
        }
        let config = ImeConfig {
            enabled: true,
            command: test_child::argv(),
        };
        let spec = service(&config, Box::new(Owner::Nobody)).expect("[ime] is on");
        let event_loop = EventLoop::try_new().expect("a loop");
        let mut host = Host {
            fixture,
            services: Some(Services::new(env)),
        };
        ServiceLoop::new(event_loop.handle(), |host| host)
            .add(&mut host, IM, spec)
            .expect("the input method is added");
        Self {
            event_loop,
            host,
            client,
            toplevel,
            text_input,
            out,
        }
    }

    fn services(&self) -> ServiceLoop<Host, Host> {
        ServiceLoop::new(self.event_loop.handle(), |host| host)
    }

    fn pid(&self) -> Option<Pid> {
        self.host.services.as_ref().and_then(|s| s.pid(IM))
    }

    /// What the instance `pid` wrote, one line per event of its input method.
    fn report(&self, pid: Pid) -> String {
        test_child::report(self.out.path(), pid.as_raw()).unwrap_or_default()
    }

    /// Whether the instance `pid` is ready (its connection held, when it lingers) and has
    /// been activated for the text input.
    fn activated(&self, pid: Pid) -> bool {
        let report = self.report(pid);
        report.lines().any(|line| line == "im") && report.lines().any(|line| line == "activate")
    }

    fn text_input_events(&mut self) -> Vec<TextInputEvent> {
        self.client.take_text_input_events(self.text_input)
    }

    fn entered(&self) -> TextInputEvent {
        TextInputEvent::Enter(Some(ClientSurface::Toplevel(self.toplevel)))
    }

    fn left(&self) -> TextInputEvent {
        TextInputEvent::Leave(Some(ClientSurface::Toplevel(self.toplevel)))
    }

    /// Pumps the fixture, its client and the services until `done` holds.
    fn pump_until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = MonotonicClock.now();
        while !done(self) {
            assert!(
                MonotonicClock.now().saturating_duration_since(start) < PATIENCE,
                "{what}"
            );
            self.host
                .fixture
                .settle(&mut [&mut self.client])
                .expect("the fixture settles");
            self.event_loop
                .dispatch(Some(Duration::from_millis(2)), &mut self.host)
                .expect("the services' loop");
        }
    }

    /// The first instance, once it is activated for the text input.
    fn first_activated(&mut self) -> Pid {
        let first = self.pid().expect("started at once");
        self.pump_until("the first instance was not activated", |s| {
            s.activated(first)
        });
        first
    }

    /// Waits until an instance other than `old` is activated for the text input.
    fn next_activated(&mut self, old: Pid) -> Pid {
        self.pump_until("no next instance was activated", |s| {
            s.pid().is_some_and(|pid| pid != old && s.activated(pid))
        });
        self.pid().expect("the next instance")
    }
}

impl Drop for Session {
    /// Ends the instances that still run, and reaps them.
    fn drop(&mut self) {
        let handle = self.event_loop.handle();
        if let Some(services) = self.host.services.as_mut() {
            services.shut_down(&handle).settle();
        }
    }
}

fn reaped(pid: Pid) -> bool {
    waitpid(pid, Some(WaitPidFlag::WNOHANG)) == Err(Errno::ECHILD)
}

/// I5: a restart (kokectl, the binding) ends the running input method and starts the next;
/// the focused text input leaves with the old one and enters again for the new, which is
/// activated for it.
#[test]
fn a_restart_brings_the_text_input_back_to_the_new_input_method() {
    let mut s = Session::start(Mode::InputMethod { linger: false });
    let first = s.first_activated();
    assert_eq!(s.text_input_events(), [s.entered()]);

    s.services()
        .restart(&mut s.host, IM)
        .expect("the input method restarts");

    let second = s.next_activated(first);
    assert_eq!(s.text_input_events(), [s.left(), s.entered()]);
    assert!(
        !s.report(second).contains("unavailable"),
        "{}",
        s.report(second)
    );
    assert!(reaped(first), "the old instance was ended and reaped");
}

/// I5 with a fast reconnect (3.36): the old instance's connection outlives its process (a
/// process of its own holds it for 1 s) while the new one creates its input method as soon
/// as it runs. The new instance starts only once the old connection departed, so it is
/// never told the seat's input method is unavailable, and the text input enters it once.
#[test]
fn a_fast_reconnect_waits_for_the_old_connection_to_depart() {
    let mut s = Session::start(Mode::InputMethod { linger: true });
    let first = s.first_activated();
    assert_eq!(s.text_input_events(), [s.entered()]);

    s.services()
        .restart(&mut s.host, IM)
        .expect("the input method restarts");
    s.pump_until("the first instance did not exit", |_| reaped(first));
    assert!(
        s.text_input_events().is_empty(),
        "the premise: the old connection outlives its process"
    );
    assert_eq!(s.pid(), Some(first), "no new instance before the departure");

    let second = s.next_activated(first);
    assert_eq!(s.text_input_events(), [s.left(), s.entered()]);
    assert!(
        !s.report(second).contains("unavailable"),
        "{}",
        s.report(second)
    );
}

/// Appendix A: Mod+Ctrl+Shift+R asks the loop to restart the input method, whatever has
/// the keyboard.
#[test]
fn mod_ctrl_shift_r_restarts_the_input_method() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a window");

    fixture.key_combo(&[KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_R]);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(fixture.backend().restarts, [IM]);
    assert!(
        client.keys().iter().all(|&(key, _)| key != KEY_R),
        "R never reaches the client"
    );
}
