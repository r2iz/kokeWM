// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m3-plan R4): what a client of a sandbox's listening socket sees, and what it may
//! ask, against the headless fixture.

use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use calloop::generic::Generic;
use calloop::{EventLoop, EventSource, Interest, Mode, Poll, PostAction, Readiness, Token};
use calloop::{TokenFactory, timer::Timer};
use koke_resource::census::Census;
use rustix::net::{AddressFamily, Shutdown, SocketType};
use wayland_client::backend::WaylandError;

use super::SandboxListener;
use crate::app::census_keys::{CLIENTS, SANDBOX_LISTENERS};
use crate::testkit::client::{ClientError, SandboxSpec, TestClient};
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::input_codes::{KEY_ESC, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_Q};

/// The privileged globals (`ClientCaps`), and the security-context manager.
const PRIVILEGED: [&str; 12] = [
    "zwlr_screencopy_manager_v1",
    "ext_image_copy_capture_manager_v1",
    "ext_output_image_capture_source_manager_v1",
    "ext_foreign_toplevel_image_capture_source_manager_v1",
    "ext_foreign_toplevel_list_v1",
    "ext_session_lock_manager_v1",
    "ext_data_control_manager_v1",
    "zwlr_data_control_manager_v1",
    "zwp_virtual_keyboard_manager_v1",
    "zwlr_virtual_pointer_manager_v1",
    "zwp_input_method_manager_v2",
    "wp_security_context_manager_v1",
];

static NAMES: AtomicU32 = AtomicU32::new(0);

/// A sandbox's launcher: its listening socket (in the abstract namespace) and the end of
/// the context's close socket it keeps.
struct Launcher {
    client: TestClient,
    address: SocketAddr,
    listener: UnixListener,
    close: UnixStream,
}

/// A client that makes a security context for `org.example.App` in flatpak.
fn launcher(fixture: &mut Fixture) -> Launcher {
    let mut client = fixture.connect().expect("a launcher");
    let address = unique_address();
    let listener = UnixListener::bind_addr(&address).expect("a listening socket");
    let (close, given) = UnixStream::pair().expect("a close socket");
    client
        .create_security_context(&listener, &given, FLATPAK_APP)
        .expect("a security context");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    Launcher {
        client,
        address,
        listener,
        close,
    }
}

const FLATPAK_APP: SandboxSpec<'static> = SandboxSpec {
    engine: "flatpak",
    app_id: "org.example.App",
    instance_id: "1",
};

/// An abstract socket address no other test uses.
fn unique_address() -> SocketAddr {
    let name = format!(
        "kokewm-test-sc-{}-{}",
        std::process::id(),
        NAMES.fetch_add(1, Ordering::Relaxed)
    );
    SocketAddr::from_abstract_name(name).expect("an abstract name")
}

/// A client of `launcher`'s listening socket, with its globals.
fn sandboxed(fixture: &mut Fixture, launcher: &Launcher) -> TestClient {
    let stream = UnixStream::connect_addr(&launcher.address).expect("a connection");
    let mut client = TestClient::new(stream).expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// m3-plan R4 (2.2 の 7): a sandboxed client sees neither the capture globals, the toplevel
/// list, the other privileged globals, nor the security-context manager; it sees the
/// ordinary ones. Its launcher, an ordinary client, still sees them all.
#[test]
fn a_sandboxed_client_sees_no_privileged_global() {
    let mut fixture = Fixture::new().expect("a fixture");
    let launcher = launcher(&mut fixture);
    let client = sandboxed(&mut fixture, &launcher);

    for interface in PRIVILEGED {
        assert_eq!(
            client.global_version(interface),
            None,
            "{interface} is listed to a sandboxed client"
        );
    }
    for interface in [
        "wl_compositor",
        "xdg_wm_base",
        "wl_shm",
        "wl_seat",
        "ext_background_effect_manager_v1",
        "org_kde_kwin_blur_manager",
    ] {
        assert!(client.global_version(interface).is_some(), "{interface}");
    }
    for interface in [
        "zwlr_screencopy_manager_v1",
        "ext_image_copy_capture_manager_v1",
        "ext_foreign_toplevel_list_v1",
        "wp_security_context_manager_v1",
    ] {
        assert!(
            launcher.client.global_version(interface).is_some(),
            "{interface} is listed to the launcher"
        );
    }
}

/// W4's review (C6-2): kokeWM serves a bounded number of sandbox listeners (lowered to 2
/// here), since each holds two fds of kokeWM's and outlives its launcher's connection until
/// the launcher closes it: a context past the cap is not served (a WARN), and its fds go.
#[test]
fn a_context_past_the_listeners_cap_is_not_served() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().set_sandbox_listeners_cap(2);
    let mut client = fixture.connect().expect("a launcher");
    let mut kept = Vec::new();
    let ((), log) = crate::testkit::log_capture::capture(|| {
        for _ in 0..3 {
            let listener = UnixListener::bind_addr(&unique_address()).expect("a listening socket");
            let (close, given) = UnixStream::pair().expect("a close socket");
            client
                .create_security_context(&listener, &given, FLATPAK_APP)
                .expect("a security context");
            kept.push((listener, close));
        }
        fixture.settle(&mut [&mut client]).expect("settled");
    });

    assert_eq!(fixture.census().count(SANDBOX_LISTENERS), 2);
    let refused =
        log.lines("a sandbox's listening socket is not served: kokeWM serves as many as it may");
    assert_eq!(refused.len(), 1, "{log:?}");
    assert_eq!(refused[0].level, tracing::Level::WARN);
    fixture.roundtrip(&mut client).expect("the launcher stays");
}

/// W4's check (m2): the refusals at the cap are told once (a WARN) until a context is
/// served again, the others at DEBUG, so a client that keeps making contexts at the cap does
/// not flood the log; once a listener went and another was served, the next refusal is told
/// again.
#[test]
fn the_refusals_at_the_listeners_cap_are_told_once_per_rise() {
    fn make(
        fixture: &mut Fixture,
        client: &mut TestClient,
        kept: &mut Vec<(UnixListener, UnixStream)>,
        n: usize,
    ) {
        for _ in 0..n {
            let listener = UnixListener::bind_addr(&unique_address()).expect("a listening socket");
            let (close, given) = UnixStream::pair().expect("a close socket");
            client
                .create_security_context(&listener, &given, FLATPAK_APP)
                .expect("a security context");
            kept.push((listener, close));
        }
        fixture.settle(&mut [client]).expect("settled");
    }
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().set_sandbox_listeners_cap(2);
    let mut client = fixture.connect().expect("a launcher");
    let mut kept = Vec::new();
    let ((), log) = crate::testkit::log_capture::capture(|| {
        make(&mut fixture, &mut client, &mut kept, 4);
        assert_eq!(fixture.census().count(SANDBOX_LISTENERS), 2);
    });
    let refused =
        log.lines("a sandbox's listening socket is not served: kokeWM serves as many as it may");
    let levels: Vec<_> = refused.iter().map(|line| line.level).collect();
    assert_eq!(
        levels,
        [tracing::Level::WARN, tracing::Level::DEBUG],
        "{log:?}"
    );

    drop(std::mem::replace(
        &mut kept[0].1,
        UnixStream::pair().expect("a pair").0,
    ));
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(fixture.census().count(SANDBOX_LISTENERS), 1);
    let ((), log) = crate::testkit::log_capture::capture(|| {
        make(&mut fixture, &mut client, &mut kept, 2);
        assert_eq!(fixture.census().count(SANDBOX_LISTENERS), 2);
    });
    let refused =
        log.lines("a sandbox's listening socket is not served: kokeWM serves as many as it may");
    let levels: Vec<_> = refused.iter().map(|line| line.level).collect();
    assert_eq!(levels, [tracing::Level::WARN], "{log:?}");
    fixture.roundtrip(&mut client).expect("the launcher stays");
}

/// The launcher closing the context ends its listening socket: a client that connects
/// after is not served, and the clients connected before stay.
#[test]
fn a_closed_context_serves_no_new_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut launcher = launcher(&mut fixture);
    let mut before = sandboxed(&mut fixture, &launcher);
    let connected = fixture.census().count(CLIENTS);
    assert_eq!(fixture.census().count(SANDBOX_LISTENERS), 1);

    drop(std::mem::replace(
        &mut launcher.close,
        UnixStream::pair().expect("a pair").0,
    ));
    fixture
        .settle(&mut [&mut launcher.client])
        .expect("settled");
    assert_eq!(fixture.census().count(SANDBOX_LISTENERS), 0);
    let stream = UnixStream::connect_addr(&launcher.address).expect("queued by the kernel");
    let mut after = TestClient::new(stream).expect("a client");
    fixture
        .settle(&mut [&mut after, &mut before])
        .expect("settled");

    assert_eq!(fixture.census().count(CLIENTS), connected);
    fixture
        .roundtrip(&mut before)
        .expect("the client before stays");
}

/// m3-plan R4 (ADR-017's carry-over to M3): a sandboxed client's shortcuts inhibitor is
/// never made active, nor by the emergency combination; kokeWM keeps its shortcuts.
#[test]
fn a_sandboxed_clients_shortcuts_inhibitor_is_never_active() {
    let mut fixture = Fixture::new().expect("a fixture");
    let launcher = launcher(&mut fixture);
    let mut client = sandboxed(&mut fixture, &launcher);
    let window = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let inhibitor = client.inhibit_shortcuts(window).expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.shortcuts_inhibitor_events(inhibitor),
        [] as [bool; 0]
    );

    fixture.key_combo(&[KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_ESC]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.shortcuts_inhibitor_events(inhibitor),
        [] as [bool; 0]
    );

    fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.close_requested(window), "Mod+Q is kokeWM's");
}

/// m3-plan P4: the D-Bus faces show a sandboxed client's window with the application id its
/// sandbox gave, and an ordinary client's without one.
#[test]
fn a_sandboxed_clients_window_shows_its_sandboxs_application() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut launcher = launcher(&mut fixture);
    let mut client = sandboxed(&mut fixture, &launcher);
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture
        .map_toplevel(&mut launcher.client)
        .expect("a mapped toplevel");

    let shown: Vec<String> = fixture
        .state()
        .portal_windows()
        .into_iter()
        .map(|w| w.sandboxed_app_id)
        .collect();
    assert_eq!(shown, ["org.example.App", ""]);
}

/// `wp_security_context_manager_v1.error.invalid_listen_fd`.
const INVALID_LISTEN_FD: u32 = 1;

/// An fd an ordinary client names as a context's listening socket, with what keeps it ready
/// to read (the other end of a pipe or socket, written to).
struct NotListening {
    what: &'static str,
    fd: OwnedFd,
    _keep: Option<OwnedFd>,
}

/// The fds that are not a listening Unix stream socket, each ready to read or hung up.
fn not_listening() -> Vec<NotListening> {
    let unix =
        |kind: SocketType| rustix::net::socket(AddressFamily::UNIX, kind, None).expect("a socket");
    let bound = |kind: SocketType| {
        let socket = unix(kind);
        rustix::net::bind(&socket, &unique_address_any()).expect("bound");
        socket
    };
    let (read, write) = rustix::pipe::pipe().expect("a pipe");
    rustix::io::write(&write, b"x").expect("written");
    let (connected, mut peer) = UnixStream::pair().expect("a pair");
    peer.write_all(b"x").expect("written");
    let seqpacket = bound(SocketType::SEQPACKET);
    rustix::net::listen(&seqpacket, 1).expect("listening");
    vec![
        NotListening {
            what: "a pipe's read end",
            fd: read,
            _keep: Some(write),
        },
        NotListening {
            what: "a connected socket",
            fd: connected.into(),
            _keep: Some(peer.into()),
        },
        NotListening {
            what: "a socket bound but never listened on",
            fd: bound(SocketType::STREAM),
            _keep: None,
        },
        NotListening {
            what: "a socket never bound",
            fd: unix(SocketType::STREAM),
            _keep: None,
        },
        NotListening {
            what: "a listening seqpacket socket",
            fd: seqpacket,
            _keep: None,
        },
    ]
}

/// [`unique_address`] as rustix takes it.
fn unique_address_any() -> rustix::net::SocketAddrUnix {
    let address = unique_address();
    let name = address.as_abstract_name().expect("abstract");
    rustix::net::SocketAddrUnix::new_abstract_name(name).expect("an abstract name")
}

/// E2-1 (CP-M3-1b): any ordinary client may make a context, naming any fd as its listening
/// socket. One that is not a listening Unix stream socket is the protocol's
/// `invalid_listen_fd`: its launcher is disconnected, nothing is served, and the compositor
/// goes on serving the others (it used to fail its loop, ending the session, once the fd
/// was ready to read).
#[test]
fn a_listen_fd_that_is_not_a_listening_socket_is_refused() {
    let mut fixture = Fixture::new().expect("a fixture");
    for case in not_listening() {
        let what = case.what;
        let mut launcher = fixture.connect().expect("a launcher");
        let (_close, given) = UnixStream::pair().expect("a close socket");
        launcher
            .create_security_context(&case.fd, &given, FLATPAK_APP)
            .expect("sent");
        let refused = fixture.roundtrip(&mut launcher);
        assert!(
            matches!(
                &refused,
                Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e))))
                    if e.code == INVALID_LISTEN_FD
                        && e.object_interface == "wp_security_context_manager_v1"
            ),
            "{what}: {refused:?}"
        );
        assert_eq!(fixture.census().count(SANDBOX_LISTENERS), 0, "{what}");
        let mut other = fixture.connect().expect(what);
        fixture.roundtrip(&mut other).expect(what);
    }
}

/// E2-1: a launcher that shuts its listening socket down leaves it ready to read with
/// nothing to accept (Linux). The loop stops serving it rather than wake for it forever,
/// and goes on serving the others.
#[test]
fn a_listening_socket_its_launcher_shut_down_is_no_longer_served() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut launcher = launcher(&mut fixture);
    assert_eq!(fixture.census().count(SANDBOX_LISTENERS), 1);

    rustix::net::shutdown(&launcher.listener, Shutdown::Read).expect("shut down");
    fixture
        .pump_until(&mut [&mut launcher.client], |fixture, _| {
            fixture.census().count(SANDBOX_LISTENERS) == 0
        })
        .expect("no longer served");
    let mut other = fixture.connect().expect("another client");
    fixture.roundtrip(&mut other).expect("a roundtrip");
    fixture
        .roundtrip(&mut launcher.client)
        .expect("its launcher stays");
}

/// A sandbox's listener whose first readiness is an error, as a listener's accept fails
/// once the compositor is out of fds.
struct FailingListener(Generic<OwnedFd>);

impl EventSource for FailingListener {
    type Event = UnixStream;
    type Metadata = ();
    type Ret = ();
    type Error = io::Error;

    fn process_events<F: FnMut(UnixStream, &mut ())>(
        &mut self,
        readiness: Readiness,
        token: Token,
        _callback: F,
    ) -> io::Result<PostAction> {
        self.0.process_events(readiness, token, |_, _| {
            Err(io::Error::from_raw_os_error(
                rustix::io::Errno::MFILE.raw_os_error(),
            ))
        })
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.0.register(poll, factory)
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.0.reregister(poll, factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.0.unregister(poll)
    }
}

/// E2-1: a listener that fails ends its own context (no longer served, a WARN), never the
/// loop that serves it and the other sources.
#[test]
fn a_listener_that_fails_ends_its_context_and_not_the_loop() {
    let census = Census::default();
    let mut event_loop: EventLoop<'static, u32> = EventLoop::try_new().expect("a loop");
    let (read, write) = rustix::pipe::pipe().expect("a pipe");
    rustix::io::write(&write, b"x").expect("written");
    let failing = FailingListener(Generic::new(read, Interest::READ, Mode::Level));
    event_loop
        .handle()
        .insert_source(
            SandboxListener::new(failing, census.track(SANDBOX_LISTENERS)),
            |_, (), _| {},
        )
        .expect("served");
    event_loop
        .handle()
        .insert_source(Timer::immediate(), |_, (), ticks: &mut u32| {
            *ticks += 1;
            calloop::timer::TimeoutAction::ToDuration(Duration::ZERO)
        })
        .expect("another source");
    assert_eq!(census.snapshot().count(SANDBOX_LISTENERS), 1);

    let mut ticks = 0;
    for _ in 0..3 {
        event_loop
            .dispatch(Some(Duration::ZERO), &mut ticks)
            .expect("the loop goes on");
    }
    assert_eq!(census.snapshot().count(SANDBOX_LISTENERS), 0);
    assert!(ticks >= 2, "the other source is served: {ticks}");
}
