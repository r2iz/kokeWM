// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan W2, 3 の 3; ADR-030 decision 3): which connections are listed the shell
//! protocols' globals, gated on the four caps: a client of the listening socket (here a
//! sandbox's launcher) and fcitx5's own connection are, a client of a security context's
//! listener and the portal dialogs' connection are not. Each cap is run on the test-only
//! gated global through the real connections; the protocols' own globals (m6-plan 2b) are
//! checked by their interfaces too, so a global that joins is held to the same rule.

use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use koke_dbus::Reply;
use nix::unistd::Pid;

use super::ClientCaps;
use super::gated::{GATED_INTERFACE, GatedGlobal};
use crate::app::ime_service::{NameOwners, OwnerError, service};
use crate::app::launch::ClientEnv;
use crate::app::portal::PortalQuery;
use crate::app::services::ServiceLink;
use crate::config::ImeConfig;
use crate::testkit::client::{SandboxSpec, TestClient};
use crate::testkit::fixture::Fixture;

/// The shell protocols' globals and the cap each is gated on.
const SHELL_GLOBALS: [(&str, ClientCaps); 4] = [
    (
        "zwlr_foreign_toplevel_manager_v1",
        ClientCaps::TOPLEVEL_MANAGEMENT,
    ),
    ("ext_workspace_manager_v1", ClientCaps::WORKSPACE),
    ("zwlr_output_manager_v1", ClientCaps::OUTPUT_MANAGEMENT),
    ("zwlr_output_power_manager_v1", ClientCaps::OUTPUT_POWER),
];

static NAMES: AtomicU32 = AtomicU32::new(0);

/// A check of fcitx5's bus name that finds it free.
#[derive(Debug)]
struct Free;

impl NameOwners for Free {
    fn owner(&self, _name: &str, _env: &ClientEnv) -> Result<Option<Pid>, OwnerError> {
        Ok(None)
    }
}

/// The connections whose globals are compared.
struct Connections {
    /// An ordinary client that made a security context.
    launcher: TestClient,
    /// A client of that context's listener.
    sandboxed: TestClient,
    /// A connection with the caps of `[ime]`'s service (fcitx5's).
    input_method: TestClient,
    /// A connection the portal's dialogs asked for (ServiceChannel).
    portal_dialog: TestClient,
    _listener: UnixListener,
    _close: UnixStream,
}

impl Connections {
    /// Each kind of connection, connected through the path kokeWM gives it.
    fn open(fixture: &mut Fixture) -> Self {
        let mut launcher = fixture.connect().expect("a launcher");
        let name = format!(
            "kokewm-test-caps-{}-{}",
            std::process::id(),
            NAMES.fetch_add(1, Ordering::Relaxed)
        );
        let address = SocketAddr::from_abstract_name(name).expect("an abstract name");
        let listener = UnixListener::bind_addr(&address).expect("a listening socket");
        let (close, given) = UnixStream::pair().expect("a close socket");
        launcher
            .create_security_context(
                &listener,
                &given,
                SandboxSpec {
                    engine: "flatpak",
                    app_id: "org.example.App",
                    instance_id: "1",
                },
            )
            .expect("a security context");
        fixture.roundtrip(&mut launcher).expect("a roundtrip");
        let stream = UnixStream::connect_addr(&address).expect("a connection");
        let sandboxed = settled(fixture, stream);

        let spec = service(&ImeConfig::default(), Box::new(Free)).expect("[ime] is on");
        let ServiceLink::Socket(caps) = spec.link else {
            panic!(
                "the input method has a connection of its own: {:?}",
                spec.link
            );
        };
        let (served, stream) = UnixStream::pair().expect("a pair");
        fixture
            .state_mut()
            .insert_client_with(served, caps)
            .expect("the input method's connection");
        let input_method = settled(fixture, stream);

        let (answer, reply) = Reply::channel();
        fixture
            .state_mut()
            .answer_portal(PortalQuery::ServiceConnection(answer));
        let fd = reply
            .wait_blocking(Duration::ZERO)
            .expect("a portal dialogs' connection");
        let portal_dialog = settled(fixture, UnixStream::from(fd));

        Self {
            launcher,
            sandboxed,
            input_method,
            portal_dialog,
            _listener: listener,
            _close: close,
        }
    }

    /// Whether each lists `interface`: the launcher, fcitx5's, the sandboxed client, the
    /// portal dialogs'.
    fn listing(&self, interface: &str) -> [bool; 4] {
        [
            &self.launcher,
            &self.input_method,
            &self.sandboxed,
            &self.portal_dialog,
        ]
        .map(|client| client.global_version(interface).is_some())
    }
}

/// A client on `stream`, once it has the globals.
fn settled(fixture: &mut Fixture, stream: UnixStream) -> TestClient {
    let mut client = TestClient::new(stream).expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// A global gated on any of the four caps is listed to the launcher and to fcitx5's
/// connection, and to neither a sandboxed client nor the portal dialogs' connection.
#[test]
fn the_shell_caps_are_held_by_ordinary_clients_and_the_input_method_alone() {
    for (_, cap) in SHELL_GLOBALS {
        let mut fixture = Fixture::new().expect("a fixture");
        let display = fixture.state().display.clone();
        let gated = GatedGlobal::create(&display, cap);
        let connections = Connections::open(&mut fixture);
        assert_eq!(
            connections.listing(GATED_INTERFACE),
            [true, true, false, false],
            "{cap:?}: [launcher, input method, sandboxed, portal dialog]"
        );
        assert!(
            connections.listing("wl_compositor").iter().all(|&l| l),
            "{cap:?}: the ordinary globals are listed to every connection"
        );
        assert!(gated.binds().is_empty());
    }
}

/// The shell protocols' own globals: never listed to a sandboxed client nor the portal
/// dialogs' connection, and listed to fcitx5's connection whenever to an ordinary client
/// (fcitx5's per-window input state binds the toplevel manager).
#[test]
fn the_shell_globals_are_listed_as_their_caps_say() {
    let mut fixture = Fixture::new().expect("a fixture");
    let connections = Connections::open(&mut fixture);
    for (interface, _) in SHELL_GLOBALS {
        let [launcher, input_method, sandboxed, portal_dialog] = connections.listing(interface);
        assert_eq!(input_method, launcher, "{interface} to fcitx5's connection");
        assert!(!sandboxed, "{interface} is listed to a sandboxed client");
        assert!(
            !portal_dialog,
            "{interface} is listed to the portal dialogs' connection"
        );
    }
}

/// wlr-output-management's own global (m6-plan W7): listed to the launcher and fcitx5's
/// connection, not to a sandboxed client nor the portal dialogs' connection.
#[test]
fn the_output_manager_is_listed_to_ordinary_clients_only() {
    let mut fixture = Fixture::new().expect("a fixture");
    let connections = Connections::open(&mut fixture);
    assert_eq!(
        connections.listing("zwlr_output_manager_v1"),
        [true, true, false, false],
        "[launcher, input method, sandboxed, portal dialog]"
    );
}

/// wlr-gamma-control's global (ADR-046): to the launcher and fcitx5's connection, not to a
/// sandboxed client nor the portal dialogs' connection.
#[test]
fn the_gamma_control_manager_is_listed_to_ordinary_clients_only() {
    let mut fixture = Fixture::new().expect("a fixture");
    let connections = Connections::open(&mut fixture);
    assert_eq!(
        connections.listing("zwlr_gamma_control_manager_v1"),
        [true, true, false, false],
        "[launcher, input method, sandboxed, portal dialog]"
    );
}

/// drm-lease-v1's global (ADR-044), once the TTY mode lists it: to the launcher and fcitx5's
/// connection, not to a sandboxed client nor the portal dialogs' connection.
#[test]
fn the_lease_device_is_listed_to_ordinary_clients_only() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().list_lease_device(true);
    let connections = Connections::open(&mut fixture);
    assert_eq!(
        connections.listing("wp_drm_lease_device_v1"),
        [true, true, false, false],
        "[launcher, input method, sandboxed, portal dialog]"
    );
}
