// SPDX-License-Identifier: GPL-3.0-or-later
//! `app::portal`: the answers from the outputs table, the notices of the outputs' changes,
//! when the faces are published, and the whole path on a private session bus (m3-plan P2,
//! P3): koke-dbus's thread, the app's backend, the main loop's answers.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use calloop::EventLoop;
use calloop::channel::Event;
use koke_dbus::mutter::{
    DisplayState, FakeAnswers, FakeMutterBackend, Monitor, MonitorId, MutterHandle,
};
use koke_dbus::{BusAddress, DbusConfig, DbusEvent, DbusService, Face, Faces, Reply};
use koke_geom::{OutputFrame, Point, Scale120, Size, Transform as GeomTransform};
use koke_time::Clock as _;
use smithay::output::{Output, PhysicalProperties, Subpixel};
use zbus::zvariant::OwnedValue;

use super::{BusAddresses, PortalBackend, PortalMessage, PortalQuery, dbus_config, display_state};
use crate::app::client::{ClientCaps, ClientState};
use crate::app::clock::MonotonicClock;
use crate::app::env_import::SessionKind;
use crate::config::PortalConfig;
use crate::output::configure::HeadId;
use crate::output::render_state::show_frame;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::daemons::{BusKind, PrivateBus};
use crate::testkit::fake_cast_stream::FakeCastStreams;
use crate::testkit::fixture::Fixture;
use crate::testkit::sandbox::Sandbox;

mod input_capture;
mod remote;

const TIMEOUT: Duration = Duration::from_secs(10);
const DISPLAY_CONFIG: &str = "org.gnome.Mutter.DisplayConfig";
const DISPLAY_CONFIG_PATH: &str = "/org/gnome/Mutter/DisplayConfig";
const INTROSPECT: &str = "org.gnome.Shell.Introspect";
const INTROSPECT_PATH: &str = "/org/gnome/Shell/Introspect";
const SERVICE_CHANNEL: &str = "org.gnome.Mutter.ServiceChannel";
const SERVICE_CHANNEL_PATH: &str = "/org/gnome/Mutter/ServiceChannel";
const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";

/// A monitor of make GSM, model 27GN950 and `serial` on `connector`, at `x`: 1920x1080 at
/// scale 1, turned 270 degrees.
fn monitor_output(connector: &str, serial: &str, x: i32) -> (Output, OutputFrame) {
    let output = Output::new(
        connector.into(),
        PhysicalProperties {
            size: (600, 340).into(),
            subpixel: Subpixel::Unknown,
            make: "GSM".into(),
            model: "27GN950".into(),
            serial_number: serial.into(),
        },
    );
    let frame = OutputFrame::new(
        Point::new(x, 0),
        Size::new(1920, 1080).expect("a valid size"),
        Scale120::ONE,
        GeomTransform::_270,
    )
    .expect("a valid frame");
    show_frame(&output, &frame);
    (output, frame)
}

fn id(connector: &str, vendor: &str, product: &str, serial: &str) -> MonitorId {
    MonitorId {
        connector: connector.into(),
        vendor: vendor.into(),
        product: product.into(),
        serial: serial.into(),
    }
}

fn monitor_ids(state: &DisplayState) -> Vec<MonitorId> {
    state.monitors.iter().map(|m| m.id.clone()).collect()
}

/// m3-plan P3: each output is a monitor named by its connector and its EDID, in its mode,
/// at its place, scale and transform; the first output is the primary one.
#[test]
fn each_output_is_a_monitor_at_its_place() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (output, frame) = monitor_output("DP-2", "S1", 2560);
    fixture.state_mut().add_output(output, frame, HeadId(7));

    let state = display_state(&fixture.state().outputs);

    assert_eq!(
        monitor_ids(&state),
        [
            id("fixture-1", "kokeWM", "fixture", ""),
            id("fixture-2", "kokeWM", "fixture", ""),
            id("DP-2", "GSM", "27GN950", "S1"),
        ]
    );
    let dp2 = &state.monitors[2];
    assert_eq!(dp2.display_name, "GSM 27GN950");
    assert!(!dp2.builtin);
    let [mode] = &dp2.modes[..] else {
        panic!("one mode: {:?}", dp2.modes);
    };
    assert_eq!(
        (mode.width, mode.height, mode.refresh_mhz),
        (1920, 1080, 60_000)
    );
    assert!(mode.current && mode.preferred);
    assert_eq!(mode.supported_scales, [1.0]);

    let places: Vec<_> = state
        .logical_monitors
        .iter()
        .map(|l| {
            (
                l.x,
                l.y,
                l.scale,
                l.transform,
                l.primary,
                l.monitors.clone(),
            )
        })
        .collect();
    use koke_dbus::mutter::Transform;
    assert_eq!(
        places,
        [
            (
                0,
                0,
                1.5,
                Transform::Normal,
                true,
                vec![monitor_ids(&state)[0].clone()]
            ),
            (
                1280,
                0,
                1.0,
                Transform::Normal,
                false,
                vec![monitor_ids(&state)[1].clone()]
            ),
            (
                2560,
                0,
                1.0,
                Transform::Rotate270,
                false,
                vec![monitor_ids(&state)[2].clone()]
            ),
        ]
    );
}

/// Design 6.4: a portal recognizes a monitor again by its EDID's vendor, product and serial
/// (its restore data), so a monitor that is unplugged and comes back, as a new output and
/// on another connector, keeps them.
#[test]
fn a_monitor_keeps_its_id_from_its_edid_when_it_comes_back() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (output, frame) = monitor_output("DP-2", "S1", 1280);
    let first = fixture.state_mut().add_output(output, frame, HeadId(7));
    let before = monitor_ids(&display_state(&fixture.state().outputs))[1].clone();

    assert!(fixture.state_mut().remove_output(first));
    let (output, frame) = monitor_output("DP-3", "S1", 1280);
    let again = fixture.state_mut().add_output(output, frame, HeadId(8));
    let after = monitor_ids(&display_state(&fixture.state().outputs))[1].clone();

    assert_ne!(first, again, "a new output");
    assert_eq!(
        (&after.vendor, &after.product, &after.serial),
        (&before.vendor, &before.product, &before.serial)
    );
    assert_eq!(after.connector, "DP-3");
}

#[test]
fn a_panel_of_the_machine_is_built_in_and_a_monitor_without_names_is_its_connector() {
    let mut fixture = Fixture::new().expect("a fixture");
    let output = Output::new(
        "eDP-1".into(),
        PhysicalProperties {
            size: (300, 200).into(),
            subpixel: Subpixel::Unknown,
            make: String::new(),
            model: String::new(),
            serial_number: String::new(),
        },
    );
    let frame = OutputFrame::new(
        Point::new(1280, 0),
        Size::new(1920, 1200).expect("a valid size"),
        Scale120::ONE,
        GeomTransform::Normal,
    )
    .expect("a valid frame");
    fixture.state_mut().add_output(output, frame, HeadId(3));

    let state = display_state(&fixture.state().outputs);
    let panel: &Monitor = &state.monitors[1];
    assert!(panel.builtin);
    assert_eq!(panel.display_name, "eDP-1");
    assert!(!state.monitors[0].builtin);
}

/// m3-plan P3: `MonitorsChanged` follows each change of the outputs: one added, one
/// removed, one moved (the backend's change of an output's frame; a backend changes the
/// refresh in the same call).
#[test]
fn the_faces_hear_of_each_change_of_the_outputs() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);

    let (output, frame) = monitor_output("DP-2", "S1", 2560);
    let added = fixture.state_mut().add_output(output, frame, HeadId(7));
    assert_eq!(notices.monitors_changed(), 1, "added");

    let moved = OutputFrame::new(
        Point::new(2600, 0),
        Size::new(1920, 1080).expect("a valid size"),
        Scale120::ONE,
        GeomTransform::_270,
    )
    .expect("a valid frame");
    fixture.state_mut().outputs_changed(&[(added, moved)]);
    assert_eq!(notices.monitors_changed(), 1, "moved");

    assert!(fixture.state_mut().remove_output(added));
    assert_eq!(notices.monitors_changed(), 1, "removed");
}

#[test]
fn a_question_is_answered_from_the_outputs_table() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (answer, reply) = Reply::channel();

    fixture
        .state_mut()
        .answer_portal(PortalQuery::DisplayState(answer));

    let state = reply.wait_blocking(Duration::ZERO).expect("an answer");
    assert_eq!(state, display_state(&fixture.state().outputs));
    assert_eq!(state.monitors.len(), 2);
}

/// A client with a window mapped as `app_id` titled `title`.
fn titled(fixture: &mut Fixture, app_id: &str, title: &str) -> (TestClient, ClientToplevel) {
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |client, toplevel| {
            client.set_app_id(toplevel, app_id)?;
            client.set_title(toplevel, title)
        })
        .expect("a mapped toplevel");
    (client, toplevel)
}

/// m3-plan P4: the windows `Introspect.GetWindows` shows are the toplevel list's
/// (`wm::export`: the same ids as ext-foreign-toplevel-list and kokectl), each with its
/// title, application, size and focus.
#[test]
fn the_windows_are_the_toplevel_lists() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_foot, _) = titled(&mut fixture, "foot", "~/src");
    let (_firefox, _) = titled(&mut fixture, "firefox", "kokeWM");

    let windows = fixture.state().portal_windows();
    let listed: Vec<u64> = fixture
        .state()
        .toplevel_list()
        .list()
        .iter()
        .map(|t| t.id.get())
        .collect();
    assert_eq!(windows.iter().map(|w| w.id).collect::<Vec<_>>(), listed);
    let shown: Vec<(&str, &str, bool, bool)> = windows
        .iter()
        .map(|w| (w.app_id.as_str(), w.title.as_str(), w.focused, w.hidden))
        .collect();
    assert_eq!(
        shown,
        [
            ("foot", "~/src", false, false),
            ("firefox", "kokeWM", true, false)
        ]
    );
    for w in &windows {
        assert!(w.width >= 64 && w.height >= 48, "{w:?}");
        assert!(w.sandboxed_app_id.is_empty(), "{w:?}");
    }

    let (answer, reply) = Reply::channel();
    fixture
        .state_mut()
        .answer_portal(PortalQuery::Windows(answer));
    assert_eq!(reply.wait_blocking(Duration::ZERO), Ok(windows));
}

/// Judgment-log 144.2 (ADR-024 decision 13): a window kokeWM decorates is listed at its frame's
/// size (GetWindows' width and height: the decoration around its geometry), and the size a
/// share of it shows (what `RecordWindow`'s parameters tell) is what kokeWM streams of it:
/// under `[capture] window_decoration = "none"`, its geometry.
#[test]
fn a_decorated_windows_share_size_is_what_its_share_shows() {
    use crate::app::window_layers::bent::testing::ssd;
    use crate::config::WindowDecorationCapture;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut config = fixture.state().config().clone();
    config.capture.window_decoration = WindowDecorationCapture::None;
    fixture.state_mut().use_config(config);
    let mut client = fixture.connect().expect("a client");
    ssd(&mut fixture, &mut client, (64, 48));
    let windows = fixture.state().portal_windows();
    let [window] = &windows[..] else {
        panic!("one window: {windows:?}");
    };
    // The emergency frame: 3 on each side and 28 above, 3 below.
    assert_eq!((window.width, window.height), (70, 79), "the frame");
    assert_eq!(
        (window.share_width, window.share_height),
        (64, 48),
        "the geometry"
    );
}

/// Judgment-log 144.3 (Codex's F2 of the plan): under the default `"frame"` the size a share
/// of a decorated window shows is its frame's logical size, and its stream is first offered the
/// same area's pixels at the cast's scale (never one divided into the other: 106 / 1.5 does
/// not round to 70); under `"none"`, the geometry's, both ways.
#[test]
fn a_frame_shares_parameters_are_its_frame() {
    use koke_dbus::mutter::{CastId, CastRequest, CastSource, CursorMode};

    use crate::app::window_layers::bent::testing::ssd;
    use crate::config::WindowDecorationCapture;
    use crate::testkit::fake_cast_stream::FakeCastStreams;

    for (mode, logical, offered) in [
        (WindowDecorationCapture::Frame, (70, 79), (106, 119)),
        (WindowDecorationCapture::None, (64, 48), (96, 72)),
    ] {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut config = fixture.state().config().clone();
        config.capture.window_decoration = mode;
        fixture.state_mut().use_config(config);
        let mut client = fixture.connect().expect("a client");
        ssd(&mut fixture, &mut client, (64, 48));
        let windows = fixture.state().portal_windows();
        let [window] = &windows[..] else {
            panic!("one window: {windows:?}");
        };
        assert_eq!(
            (window.width, window.height),
            (70, 79),
            "{mode:?}: the frame"
        );
        assert_eq!(
            (window.share_width, window.share_height),
            logical,
            "{mode:?}: what the share shows"
        );
        let streams = FakeCastStreams::default();
        fixture.state_mut().serve_casts(Box::new(streams.clone()));
        let (answer, _reply) = koke_dbus::Reply::channel();
        fixture.state_mut().start_cast(
            CastRequest {
                id: CastId::from_raw(7),
                source: CastSource::Window { id: window.id },
                cursor: CursorMode::Hidden,
            },
            answer,
        );
        let opened = streams.opened();
        let [stream] = &opened[..] else {
            panic!("{mode:?}: a stream");
        };
        let offer = &stream.offers()[0];
        assert_eq!((offer.width, offer.height), offered, "{mode:?}: at 1.5");
    }
}

/// m3-plan P4: `WindowsChanged` follows each change of the list: a window mapped, retitled,
/// unmapped.
#[test]
fn the_faces_hear_of_each_change_of_the_windows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);

    let (mut client, window) = titled(&mut fixture, "foot", "~/src");
    assert!(notices.windows_changed() >= 1, "mapped");
    client.set_title(window, "~/doc").expect("a title");
    client.commit(window).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(notices.windows_changed(), 1, "retitled");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(notices.windows_changed(), 0, "nothing changed");
    client.unmap(window).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(notices.windows_changed(), 1, "unmapped");
}

/// m3-plan 3.13, P4: a connection for the portal's dialogs is a client of the compositor
/// that holds the portal dialog's cap. E2-2 (CP-M3-1b): and no other: ServiceChannel answers
/// any caller (ADR-024 decision 10), and the dialogs are plain windows, so the connection
/// lists none of the privileged globals.
#[test]
fn a_service_connection_is_a_client_with_the_portal_dialogs_caps() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (answer, reply) = Reply::channel();
    fixture
        .state_mut()
        .answer_portal(PortalQuery::ServiceConnection(answer));
    let fd = reply.wait_blocking(Duration::ZERO).expect("a connection");

    let mut client = TestClient::new(UnixStream::from(fd)).expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for interface in ["wl_compositor", "xdg_wm_base", "zxdg_importer_v2"] {
        assert!(client.global_version(interface).is_some(), "{interface}");
    }
    for interface in PRIVILEGED {
        assert_eq!(
            client.global_version(interface),
            None,
            "{interface} is listed to the portal's dialogs"
        );
    }
    let backend = fixture.state().display.backend_handle();
    let mut ids = Vec::new();
    backend.with_all_clients(|id| ids.push(id));
    let caps: Vec<ClientCaps> = ids
        .into_iter()
        .filter_map(|id| backend.get_client_data(id).ok())
        .filter_map(|data| data.downcast_ref::<ClientState>().map(ClientState::caps))
        .collect();
    assert_eq!(caps, [ClientCaps::PORTAL_DIALOG]);
}

/// m3-plan P4's remainder (J-421): a window of the portal's dialogs' connection stays in
/// front of the other windows, those that map after it too.
#[test]
fn a_portal_dialog_stays_in_front_of_the_other_windows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, _) = titled(&mut fixture, "app", "the app");
    let (answer, reply) = Reply::channel();
    fixture
        .state_mut()
        .answer_portal(PortalQuery::ServiceConnection(answer));
    let fd = reply.wait_blocking(Duration::ZERO).expect("a connection");
    let mut dialogs = TestClient::new(UnixStream::from(fd)).expect("a client");
    fixture.roundtrip(&mut dialogs).expect("a roundtrip");
    let _dialog = fixture.map_toplevel(&mut dialogs).expect("the dialog");
    let dialog = fixture.state().windows.world().stack[0];
    let (_later, _) = titled(&mut fixture, "later", "a later window");
    let stack = fixture.state().windows.world().stack;
    assert_eq!(stack.len(), 3);
    assert_eq!(stack[0], dialog, "the dialog stays in front: {stack:?}");
}

/// The globals a cap of `ClientCaps` gates.
const PRIVILEGED: [&str; 11] = [
    "zwlr_screencopy_manager_v1",
    "ext_image_copy_capture_manager_v1",
    "ext_output_image_capture_source_manager_v1",
    "ext_foreign_toplevel_image_capture_source_manager_v1",
    "ext_foreign_toplevel_list_v1",
    "ext_session_lock_manager_v1",
    "ext_data_control_manager_v1",
    "zwlr_data_control_manager_v1",
    "zwp_virtual_keyboard_manager_v1",
    "zwp_input_method_manager_v2",
    "wp_security_context_manager_v1",
];

/// m3-plan 3 の 17: the faces are on in kokeWM's own session and off nested unless
/// `[portal] mutter` says otherwise; R3: so is logind's delay inhibitor unless `[power]
/// logind` says otherwise; 3 の 47: only the addresses the app was given, and only unix
/// socket paths.
#[test]
fn the_faces_and_logind_are_on_as_the_session_and_the_configuration_say() {
    let session = OsStr::new("unix:path=/run/user/1000/bus");
    let system = OsStr::new("unix:path=/run/dbus/system_bus_socket");
    let both = BusAddresses {
        session: Some(session),
        system: Some(system),
    };
    let default = PortalConfig::default();
    let on = PortalConfig { mutter: Some(true) };
    let off = PortalConfig {
        mutter: Some(false),
    };
    let session_address = Some(BusAddress::parse("unix:path=/run/user/1000/bus").unwrap());
    let system_address = Some(BusAddress::parse("unix:path=/run/dbus/system_bus_socket").unwrap());
    let all = DbusConfig::new(session_address.clone(), Faces::all());

    assert_eq!(
        dbus_config(&default, None, SessionKind::Own, both, true),
        Some(
            all.clone()
                .with_logind(system_address.clone())
                .with_session_lock()
        )
    );
    assert_eq!(
        dbus_config(&default, None, SessionKind::Nested, both, true),
        None
    );
    assert_eq!(
        dbus_config(&default, None, SessionKind::Headless, both, true),
        None,
        "headless does nothing unless asked"
    );
    assert_eq!(
        dbus_config(&on, None, SessionKind::Nested, both, true),
        Some(all.clone())
    );
    assert_eq!(
        dbus_config(&default, Some(true), SessionKind::Nested, both, true),
        Some(
            DbusConfig::new(session_address.clone(), Faces::none())
                .with_logind(system_address.clone())
        ),
        "logind alone; the login session's lock is the host's"
    );
    assert_eq!(
        dbus_config(&default, Some(true), SessionKind::Headless, both, true),
        Some(
            DbusConfig::new(session_address.clone(), Faces::none())
                .with_logind(system_address.clone())
                .with_session_lock()
        ),
        "headless follows the session where it is told to watch logind"
    );
    assert_eq!(
        dbus_config(&default, Some(false), SessionKind::Own, both, true),
        Some(all)
    );
    assert_eq!(
        dbus_config(&off, Some(false), SessionKind::Own, both, true),
        None
    );
    // m3-plan P5 and 3 の 47: without a PipeWire, no ScreenCast face.
    assert_eq!(
        dbus_config(&default, Some(false), SessionKind::Own, both, false),
        Some(DbusConfig::new(
            session_address.clone(),
            Faces::none()
                .with(Face::DisplayConfig)
                .with(Face::Introspect)
                .with(Face::ServiceChannel)
                .with(Face::Screenshot)
                .with(Face::ScreenSaver)
                .with(Face::PowerManagement)
                .with(Face::RemoteDesktop)
                .with(Face::InputCapture)
                .with(Face::GlobalShortcuts)
        ))
    );

    assert_eq!(
        dbus_config(
            &default,
            None,
            SessionKind::Own,
            BusAddresses::default(),
            true
        ),
        Some(
            DbusConfig::new(None, Faces::all())
                .with_logind(None)
                .with_session_lock()
        ),
        "koke-dbus does nothing then, and WARNs"
    );
    for refused in [
        "unixexec:path=/bin/sh",
        "tcp:host=h,port=1",
        "unix:runtime=yes",
    ] {
        let refused = Some(OsStr::new(refused));
        let addresses = BusAddresses {
            session: refused,
            system: refused,
        };
        assert_eq!(
            dbus_config(&default, None, SessionKind::Own, addresses, true),
            Some(
                DbusConfig::new(None, Faces::all())
                    .with_logind(None)
                    .with_session_lock()
            ),
            "{refused:?}"
        );
    }
}

// The whole path on a private session bus.

/// A fresh sandbox of `test` (short: its bus socket's path must fit a unix address).
fn sandbox(test: &str) -> Sandbox {
    Sandbox::for_test(test).expect("a sandbox")
}

fn address(bus: &PrivateBus) -> BusAddress {
    BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a unix socket path")
}

/// The answers of `GetCurrentState` a test compares: the serial, the monitors' ids, and
/// each logical monitor's place, scale, transform and primary mark.
#[derive(Debug, PartialEq)]
struct Seen {
    serial: u32,
    monitors: Vec<(String, String, String, String)>,
    logical: Vec<(i32, i32, f64, u32, bool)>,
}

type WireId = (String, String, String, String);
type Props = HashMap<String, OwnedValue>;
type WireState = (
    u32,
    Vec<(
        WireId,
        Vec<(String, i32, i32, f64, f64, Vec<f64>, Props)>,
        Props,
    )>,
    Vec<(i32, i32, f64, u32, bool, Vec<WireId>, Props)>,
    Props,
);

type WireApplied = (i32, i32, f64, u32, bool, Vec<(String, String, Props)>);

/// What the test's client did.
#[derive(Debug)]
enum Report {
    State(Seen),
    MonitorsChanged,
    /// The windows `GetWindows` answered: each id and title.
    Windows(Vec<(u64, String)>),
    WindowsChanged,
    /// A connection `OpenWaylandServiceConnection` gave.
    Connection(std::os::fd::OwnedFd),
    Refused(String),
    Failed(String),
}

/// The report of a call that `result` ended: `ok`'s of its value, or `Refused` with the
/// name of the D-Bus error it got.
fn reported<T>(result: zbus::Result<T>, ok: impl FnOnce(T) -> Report) -> Report {
    match result {
        Ok(value) => ok(value),
        Err(zbus::Error::MethodError(name, _, _)) => Report::Refused(name.to_string()),
        Err(e) => Report::Failed(e.to_string()),
    }
}

/// A client of the bus at `address`, on a thread of its own.
struct Client {
    conn: zbus::blocking::Connection,
}

impl Client {
    fn connect(address: &BusAddress) -> zbus::Result<Self> {
        let conn = zbus::blocking::connection::Builder::address(address.as_str())?.build()?;
        Ok(Self { conn })
    }

    /// `Introspect.GetWindows`: each window's id and title, by id.
    fn windows(&self) -> zbus::Result<Vec<(u64, String)>> {
        let reply = self.conn.call_method(
            Some(INTROSPECT),
            INTROSPECT_PATH,
            Some(INTROSPECT),
            "GetWindows",
            &(),
        )?;
        let windows: HashMap<u64, Props> = reply.body().deserialize()?;
        let mut windows: Vec<(u64, String)> = windows
            .into_iter()
            .map(|(id, props)| {
                let title = props
                    .get("title")
                    .and_then(|v| <&str>::try_from(v).ok())
                    .unwrap_or_default()
                    .to_owned();
                (id, title)
            })
            .collect();
        windows.sort();
        Ok(windows)
    }

    /// `ServiceChannel.OpenWaylandServiceConnection(client_type)`.
    fn service_connection(&self, client_type: u32) -> zbus::Result<std::os::fd::OwnedFd> {
        let reply = self.conn.call_method(
            Some(SERVICE_CHANNEL),
            SERVICE_CHANNEL_PATH,
            Some(SERVICE_CHANNEL),
            "OpenWaylandServiceConnection",
            &(client_type,),
        )?;
        let fd: zbus::zvariant::OwnedFd = reply.body().deserialize()?;
        Ok(fd.into())
    }

    fn windows_changed(&self) -> zbus::Result<zbus::blocking::MessageIterator> {
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(INTROSPECT)?
            .member("WindowsChanged")?
            .build();
        zbus::blocking::MessageIterator::for_match_rule(rule, &self.conn, None)
    }

    fn current_state(&self) -> zbus::Result<Seen> {
        let reply = self.conn.call_method(
            Some(DISPLAY_CONFIG),
            DISPLAY_CONFIG_PATH,
            Some(DISPLAY_CONFIG),
            "GetCurrentState",
            &(),
        )?;
        let (serial, monitors, logical, _): WireState = reply.body().deserialize()?;
        Ok(Seen {
            serial,
            monitors: monitors.into_iter().map(|(id, _, _)| id).collect(),
            logical: logical
                .into_iter()
                .map(|(x, y, scale, transform, primary, _, _)| (x, y, scale, transform, primary))
                .collect(),
        })
    }

    fn apply(&self) -> Report {
        let logical: Vec<WireApplied> = Vec::new();
        match self.conn.call_method(
            Some(DISPLAY_CONFIG),
            DISPLAY_CONFIG_PATH,
            Some(DISPLAY_CONFIG),
            "ApplyMonitorsConfig",
            &(1_u32, 1_u32, logical, Props::new()),
        ) {
            Err(zbus::Error::MethodError(name, _, _)) => Report::Refused(name.to_string()),
            other => Report::Failed(format!("{other:?}")),
        }
    }

    fn monitors_changed(&self) -> zbus::Result<zbus::blocking::MessageIterator> {
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(DISPLAY_CONFIG)?
            .member("MonitorsChanged")?
            .build();
        zbus::blocking::MessageIterator::for_match_rule(rule, &self.conn, None)
    }
}

/// Dispatches `event_loop` (the compositor's main loop) until `reports` has one.
fn pump_until_report(
    event_loop: &mut EventLoop<'static, Fixture>,
    fixture: &mut Fixture,
    reports: &mpsc::Receiver<Report>,
) -> Report {
    let start = MonotonicClock.now();
    loop {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), fixture)
            .expect("a dispatch");
        match reports.try_recv() {
            Ok(Report::Failed(why)) => panic!("the client failed: {why}"),
            Ok(report) => return report,
            Err(mpsc::TryRecvError::Empty)
                if MonotonicClock.now().saturating_duration_since(start) < TIMEOUT => {}
            Err(e) => panic!("no report from the client: {e:?}"),
        }
    }
}

/// The compositor's main loop answering the faces' questions, as the runtime's does.
fn main_loop() -> (EventLoop<'static, Fixture>, Arc<PortalBackend>) {
    let event_loop: EventLoop<'static, Fixture> = EventLoop::try_new().expect("a loop");
    let (sender, channel) = calloop::channel::channel();
    event_loop
        .handle()
        .insert_source(channel, |event, _, fixture: &mut Fixture| {
            if let Event::Msg(PortalMessage::Query(query)) = event {
                fixture.state_mut().answer_portal(query);
            }
        })
        .expect("the channel's source");
    (event_loop, Arc::new(PortalBackend::new(sender)))
}

fn start(
    address: BusAddress,
    backend: Arc<dyn koke_dbus::mutter::MutterBackend>,
) -> (DbusService, MutterHandle, mpsc::Receiver<DbusEvent>) {
    let (events_tx, events) = mpsc::channel();
    let (service, handle) = DbusService::start(
        DbusConfig::new(Some(address), Faces::all()),
        backend,
        move |event| {
            let _ = events_tx.send(event);
        },
        |_| {},
    )
    .expect("the D-Bus thread");
    (service, handle, events)
}

/// The faces [`start`] publishes: all but the global shortcuts', which it gives no
/// shortcuts to (`app::global_shortcuts` tests them).
fn started_faces() -> impl Iterator<Item = Face> {
    (Face::ALL.iter().copied()).filter(|face| *face != Face::GlobalShortcuts)
}

/// m3-plan P2 and P3 on a private bus: `GetCurrentState` answers from the compositor's
/// outputs through the main loop, an added output brings `MonitorsChanged` and a new
/// serial, and `ApplyMonitorsConfig` is refused.
#[test]
fn display_config_answers_from_the_outputs_on_a_private_bus() {
    let sandbox = sandbox("dc");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (mut event_loop, backend) = main_loop();
    let (service, handle, events) = start(address(&bus), backend);
    fixture.state_mut().link_portal(handle);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let (reports_tx, reports) = mpsc::channel();
    let (go_tx, go) = mpsc::channel::<()>();
    let client_address = address(&bus);
    let client = thread::spawn(move || {
        let report = |r| reports_tx.send(r).is_ok();
        let run = || -> zbus::Result<()> {
            let client = Client::connect(&client_address)?;
            let mut changes = client.monitors_changed()?;
            report(Report::State(client.current_state()?));
            if go.recv_timeout(TIMEOUT).is_err() {
                return Ok(());
            }
            if changes.next().transpose()?.is_some() {
                report(Report::MonitorsChanged);
            }
            report(Report::State(client.current_state()?));
            report(client.apply());
            Ok(())
        };
        if let Err(e) = run() {
            report(Report::Failed(e.to_string()));
        }
    });

    let fixture_monitor = |n: u32| {
        (
            format!("fixture-{n}"),
            "kokeWM".to_owned(),
            "fixture".to_owned(),
            String::new(),
        )
    };
    match pump_until_report(&mut event_loop, &mut fixture, &reports) {
        Report::State(seen) => assert_eq!(
            seen,
            Seen {
                serial: 1,
                monitors: vec![fixture_monitor(1), fixture_monitor(2)],
                logical: vec![(0, 0, 1.5, 0, true), (1280, 0, 1.0, 0, false)],
            }
        ),
        other => panic!("{other:?}"),
    }

    let (output, frame) = monitor_output("DP-2", "S1", 2560);
    fixture.state_mut().add_output(output, frame, HeadId(7));
    go_tx.send(()).unwrap();
    let report = pump_until_report(&mut event_loop, &mut fixture, &reports);
    assert!(matches!(report, Report::MonitorsChanged), "{report:?}");
    match pump_until_report(&mut event_loop, &mut fixture, &reports) {
        Report::State(seen) => {
            assert_eq!(seen.serial, 2);
            assert_eq!(
                seen.monitors.last(),
                Some(&(
                    "DP-2".to_owned(),
                    "GSM".to_owned(),
                    "27GN950".to_owned(),
                    "S1".to_owned()
                ))
            );
            assert_eq!(seen.logical.last(), Some(&(2560, 0, 1.0, 3, false)));
        }
        other => panic!("{other:?}"),
    }
    match pump_until_report(&mut event_loop, &mut fixture, &reports) {
        Report::Refused(name) => assert_eq!(name, "org.freedesktop.DBus.Error.NotSupported"),
        other => panic!("{other:?}"),
    }
    client.join().expect("the client");
    drop(service);
}

/// m3-plan 3 の 17: a name another process owns is not queued for; that face is not
/// published (the app hears NameLost, then Ready), and calls to the name reach its owner,
/// not kokeWM. Dropping the service gives its names back.
#[test]
fn a_face_whose_name_another_process_owns_is_not_published() {
    let sandbox = sandbox("taken");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let other_state = DisplayState {
        monitors: vec![Monitor {
            id: id("OTHER-1", "OTH", "other", "9"),
            instance: 1,
            display_name: "other".into(),
            builtin: false,
            modes: Vec::new(),
        }],
        logical_monitors: Vec::new(),
    };
    let other = Arc::new(FakeMutterBackend::new(other_state, FakeAnswers::Answer));
    let (owner, _owner_handle, owner_events) = start(address(&bus), other);
    assert_eq!(owner_events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let mut fixture = Fixture::new().expect("a fixture");
    let (mut event_loop, backend) = main_loop();
    let (service, _handle, events) = start(address(&bus), backend);
    for name in [
        SCREEN_CAST,
        DISPLAY_CONFIG,
        INTROSPECT,
        SERVICE_CHANNEL,
        SCREENSHOT,
        SCREEN_SAVER,
        POWER_MANAGEMENT,
        remote::REMOTE_DESKTOP,
        "org.gnome.Mutter.InputCapture",
    ] {
        assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::NameLost(name)));
    }
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let (reports_tx, reports) = mpsc::channel();
    let client_address = address(&bus);
    let client = thread::spawn(move || {
        let seen = Client::connect(&client_address).and_then(|c| c.current_state());
        let _ = reports_tx.send(match seen {
            Ok(seen) => Report::State(seen),
            Err(e) => Report::Failed(e.to_string()),
        });
    });
    match pump_until_report(&mut event_loop, &mut fixture, &reports) {
        Report::State(seen) => assert_eq!(
            seen.monitors,
            [(
                "OTHER-1".to_owned(),
                "OTH".to_owned(),
                "other".to_owned(),
                "9".to_owned()
            )],
            "the owner answers"
        ),
        other => panic!("{other:?}"),
    }
    client.join().expect("the client");
    drop(service);

    drop(owner);
    let (_again, _handle, events) = start(
        address(&bus),
        Arc::new(FakeMutterBackend::new(
            DisplayState::default(),
            FakeAnswers::Answer,
        )),
    );
    assert_eq!(
        events.recv_timeout(TIMEOUT),
        Ok(DbusEvent::Ready),
        "the name is free once its owner's service is dropped"
    );
}

/// m3-plan 3 の 46 and P4 on a private bus: `GetWindows` answers the unique name that owns
/// the portal backend's name, and refuses any other caller with AccessDenied, the former
/// owner too once it let the name go; `WindowsChanged` follows a window mapped; the
/// ServiceChannel gives a connection to the compositor.
#[test]
fn only_the_portal_backend_sees_the_windows_on_a_private_bus() {
    let sandbox = sandbox("p4");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let mut fixture = Fixture::new().expect("a fixture");
    let (_foot, _) = titled(&mut fixture, "foot", "~/src");
    let foot_id = fixture.state().portal_windows()[0].id;
    let (mut event_loop, backend) = main_loop();
    let (service, handle, events) = start(address(&bus), backend);
    fixture.state_mut().link_portal(handle);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let (reports_tx, reports) = mpsc::channel();
    let (go_tx, go) = mpsc::channel::<()>();
    let client_address = address(&bus);
    let client = thread::spawn(move || {
        let report = |r| reports_tx.send(r).is_ok();
        let run = || -> zbus::Result<()> {
            let backend = Client::connect(&client_address)?;
            backend.conn.request_name(PORTAL_BACKEND)?;
            let other = Client::connect(&client_address)?;
            let mut changes = backend.windows_changed()?;
            report(reported(backend.windows(), Report::Windows));
            report(reported(other.windows(), Report::Windows));
            if go.recv_timeout(TIMEOUT).is_err() {
                return Ok(());
            }
            if changes.next().transpose()?.is_some() {
                report(Report::WindowsChanged);
            }
            report(reported(backend.windows(), Report::Windows));
            backend.conn.release_name(PORTAL_BACKEND)?;
            report(reported(backend.windows(), Report::Windows));
            report(reported(other.service_connection(1), Report::Connection));
            report(reported(other.service_connection(2), Report::Connection));
            Ok(())
        };
        if let Err(e) = run() {
            report(Report::Failed(e.to_string()));
        }
    });

    let mut next = || pump_until_report(&mut event_loop, &mut fixture, &reports);
    match next() {
        Report::Windows(windows) => assert_eq!(windows, [(foot_id, "~/src".to_owned())]),
        other => panic!("the portal backend is answered: {other:?}"),
    }
    match next() {
        Report::Refused(name) => assert_eq!(name, "org.freedesktop.DBus.Error.AccessDenied"),
        other => panic!("another caller is refused: {other:?}"),
    }
    let (_firefox, _) = titled(&mut fixture, "firefox", "kokeWM");
    go_tx.send(()).unwrap();
    let mut next = || pump_until_report(&mut event_loop, &mut fixture, &reports);
    assert!(matches!(next(), Report::WindowsChanged));
    match next() {
        Report::Windows(windows) => assert_eq!(windows.len(), 2),
        other => panic!("{other:?}"),
    }
    match next() {
        Report::Refused(name) => assert_eq!(name, "org.freedesktop.DBus.Error.AccessDenied"),
        other => panic!("the former owner is refused: {other:?}"),
    }
    let fd = match next() {
        Report::Connection(fd) => fd,
        other => panic!("any caller gets a connection: {other:?}"),
    };
    match next() {
        Report::Refused(name) => assert_eq!(name, "org.freedesktop.DBus.Error.InvalidArgs"),
        other => panic!("another client type is refused: {other:?}"),
    }
    let mut dialogs = TestClient::new(UnixStream::from(fd)).expect("a client");
    fixture.roundtrip(&mut dialogs).expect("a roundtrip");
    fixture.roundtrip(&mut dialogs).expect("a roundtrip");
    assert!(dialogs.global_version("xdg_wm_base").is_some());
    client.join().expect("the client");
    drop(service);
}

// logind's stand-in on a private system bus (m3-plan R3, 6.2).

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER: &str = "org.freedesktop.login1.Manager";

/// logind as far as kokeWM uses it: `Inhibit` gives one end of a socket pair and keeps the
/// other, which reads end-of-file once the inhibitor is released (what the given end's fds
/// name goes to `given`); `PrepareForSleep` is sent by the test.
struct FakeLogind {
    kept: Arc<std::sync::Mutex<Vec<UnixStream>>>,
    given: Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>,
    asked: mpsc::Sender<String>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl FakeLogind {
    fn inhibit(
        &self,
        what: String,
        _who: String,
        _why: String,
        mode: String,
    ) -> zbus::fdo::Result<zbus::zvariant::OwnedFd> {
        let (kept, given) =
            UnixStream::pair().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        kept.set_nonblocking(true)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.kept.lock().unwrap().push(kept);
        let named = fs::read_link(format!("/proc/self/fd/{}", given.as_raw_fd()))
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.given.lock().unwrap().push(named);
        let _ = self.asked.send(format!("Inhibit({what}, {mode})"));
        Ok(std::os::fd::OwnedFd::from(given).into())
    }
}

/// Whether logind's end `n` of the inhibitors reads end-of-file (the inhibitor is released).
fn released(kept: &std::sync::Mutex<Vec<UnixStream>>, n: usize) -> bool {
    use std::io::Read;
    let kept = kept.lock().unwrap();
    let mut end = &kept[n];
    matches!(end.read(&mut [0]), Ok(0))
}

/// Whether logind's end `n` reads end-of-file within [`TIMEOUT`]. Every process another test
/// starts holds a copy of each of this process's fds, close-on-exec or not, from its fork
/// until its exec: a release is seen once such a copy is gone (J-6846).
fn released_in_time(kept: &std::sync::Mutex<Vec<UnixStream>>, n: usize) -> bool {
    let start = MonotonicClock.now();
    while !released(kept, n) {
        if MonotonicClock.now().saturating_duration_since(start) >= TIMEOUT {
            return false;
        }
        thread::sleep(Duration::from_millis(1));
    }
    true
}

/// Whether each fd of this process that names `target` is close-on-exec (`/proc/self/fdinfo`'s
/// flags; an fd closed or reused meanwhile is left out).
fn copies_close_on_exec(target: &std::path::Path) -> Vec<bool> {
    const O_CLOEXEC: u32 = 0o2_000_000;
    let mut copies = Vec::new();
    for entry in fs::read_dir("/proc/self/fd").expect("this process's fds") {
        let Ok(entry) = entry else { continue };
        if fs::read_link(entry.path()).ok().as_deref() != Some(target) {
            continue;
        }
        let info =
            fs::read_to_string(std::path::Path::new("/proc/self/fdinfo").join(entry.file_name()));
        let flags = info.ok().and_then(|info| {
            let flags = info.lines().find_map(|l| l.strip_prefix("flags:"))?;
            u32::from_str_radix(flags.trim(), 8).ok()
        });
        if let Some(flags) = flags
            && fs::read_link(entry.path()).ok().as_deref() == Some(target)
        {
            copies.push(flags & O_CLOEXEC != 0);
        }
    }
    copies
}

/// Whether process `pid` holds an fd that names `target` (not when it has ended meanwhile).
fn holds(pid: u32, target: &std::path::Path) -> bool {
    fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten()
        .filter_map(|entry| fs::read_link(entry.ok()?.path()).ok())
        .any(|named| named == target)
}

/// Who still holds `target` when it should be released: this process's copies (whether each
/// is close-on-exec) and the processes this one started, at any depth, that hold it.
fn holders(target: &std::path::Path) -> String {
    let mut pending = vec![std::process::id()];
    let mut holding = Vec::new();
    while let Some(pid) = pending.pop() {
        let tasks = fs::read_dir(format!("/proc/{pid}/task"))
            .into_iter()
            .flatten();
        for task in tasks.flatten() {
            let children = fs::read_to_string(task.path().join("children")).unwrap_or_default();
            pending.extend(
                children
                    .split_whitespace()
                    .filter_map(|c| c.parse::<u32>().ok()),
            );
        }
        if pid != std::process::id() && holds(pid, target) {
            let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
            holding.push(format!("{pid} {}", comm.trim()));
        }
    }
    format!(
        "this process's copies (close-on-exec): {:?}; started processes holding it: {holding:?}",
        copies_close_on_exec(target)
    )
}

/// Dispatches `event_loop` until `done` holds of the fixture.
fn pump_until(
    event_loop: &mut EventLoop<'static, Fixture>,
    fixture: &mut Fixture,
    mut done: impl FnMut(&mut Fixture) -> bool,
) {
    let start = MonotonicClock.now();
    while !done(fixture) {
        assert!(
            MonotonicClock.now().saturating_duration_since(start) < TIMEOUT,
            "the main loop did not get there"
        );
        event_loop
            .dispatch(Some(Duration::from_millis(5)), fixture)
            .expect("a dispatch");
    }
}

/// m3-plan R3 on a private system bus with logind's stand-in: the D-Bus thread takes the
/// delay inhibitor at its start; at `PrepareForSleep(true)` the main loop asks the outputs
/// off and the machine waits until they are settled; at `PrepareForSleep(false)` they are
/// asked on and a new inhibitor is taken for the next sleep. Each copy of the inhibitor this
/// process holds is close-on-exec, so that a process started meanwhile does not keep the
/// machine waiting (J-6846).
#[test]
fn logind_waits_for_the_outputs_on_a_private_system_bus() {
    use koke_dbus::logind::SleepEvent;

    use crate::output::configure::Power;

    let sandbox = sandbox("lg");
    let bus = PrivateBus::start(&sandbox, BusKind::System, &[]).expect("a system bus");
    let kept = Arc::new(std::sync::Mutex::new(Vec::new()));
    let given = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (asked_tx, asked) = mpsc::channel();
    let logind = zbus::blocking::connection::Builder::address(address(&bus).as_str())
        .and_then(|b| b.name(LOGIND))
        .and_then(|b| {
            b.serve_at(
                LOGIND_PATH,
                FakeLogind {
                    kept: Arc::clone(&kept),
                    given: Arc::clone(&given),
                    asked: asked_tx,
                },
            )
        })
        .and_then(|b| b.build())
        .expect("logind's stand-in");

    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let event_loop: EventLoop<'static, Fixture> = EventLoop::try_new().expect("a loop");
    let (sender, channel) = calloop::channel::channel();
    event_loop
        .handle()
        .insert_source(channel, |event, _, fixture: &mut Fixture| {
            if let Event::Msg(PortalMessage::Sleep(sleep)) = event {
                match sleep {
                    SleepEvent::Preparing(delay) => {
                        fixture.state_mut().prepare_for_sleep(delay);
                    }
                    SleepEvent::Resumed => fixture.state_mut().resumed_from_sleep(),
                }
            }
        })
        .expect("the channel's source");
    let mut event_loop = event_loop;
    let (service, _handle) = DbusService::start(
        DbusConfig::new(None, Faces::none()).with_logind(Some(address(&bus))),
        Arc::new(PortalBackend::new(sender.clone())),
        |_| {},
        move |sleep| {
            let _ = sender.send(PortalMessage::Sleep(sleep));
        },
    )
    .expect("the D-Bus thread");
    assert_eq!(
        asked.recv_timeout(TIMEOUT).as_deref(),
        Ok("Inhibit(sleep, delay)"),
        "taken at the start"
    );

    let prepare = |start: bool| {
        logind
            .emit_signal(
                None::<()>,
                LOGIND_PATH,
                LOGIND_MANAGER,
                "PrepareForSleep",
                &(start,),
            )
            .expect("a signal");
    };
    prepare(true);
    pump_until(&mut event_loop, &mut fixture, |f| f.state().sleep_waits());
    let asked_off = fixture.state_mut().take_power_requests();
    assert_eq!(asked_off.len(), 2);
    assert!(asked_off.iter().all(|(_, ask)| ask.power() == Power::Off));
    assert!(!released(&kept, 0), "the machine waits for the outputs");
    let inhibitor = given.lock().unwrap()[0].clone();
    let copies = copies_close_on_exec(&inhibitor);
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("a child");
    let inherited = holds(child.id(), &inhibitor);
    fixture.state_mut().settle_sleep(true);
    let settled_released = released_in_time(&kept, 0);
    let still = if settled_released {
        String::new()
    } else {
        holders(&inhibitor)
    };
    child.kill().expect("the child stopped");
    child.wait().expect("the child reaped");
    assert!(
        !copies.is_empty() && copies.iter().all(|&cloexec| cloexec),
        "each copy of the inhibitor is close-on-exec: {copies:?}"
    );
    assert!(!inherited, "a process started meanwhile does not hold it");
    assert!(
        settled_released,
        "the outputs are settled: the machine may sleep ({still})"
    );

    prepare(false);
    let mut asked_on = Vec::new();
    pump_until(&mut event_loop, &mut fixture, |f| {
        asked_on = f.state_mut().take_power_requests();
        !asked_on.is_empty()
    });
    assert_eq!(asked_on.len(), 2);
    assert!(asked_on.iter().all(|(_, ask)| ask.power() == Power::On));
    assert_eq!(
        asked.recv_timeout(TIMEOUT).as_deref(),
        Ok("Inhibit(sleep, delay)"),
        "taken again for the next sleep"
    );

    prepare(true);
    pump_until(&mut event_loop, &mut fixture, |f| f.state().sleep_waits());
    assert!(
        !released(&kept, 1),
        "the next sleep waits on the new inhibitor"
    );
    fixture.state_mut().settle_sleep(true);
    let second = given.lock().unwrap()[1].clone();
    assert!(released_in_time(&kept, 1), "{}", holders(&second));
    drop(service);
}

// The ScreenCast face on a private session bus (m3-plan P5, 3 の 46).

const SCREEN_CAST: &str = "org.gnome.Mutter.ScreenCast";
const SCREEN_CAST_PATH: &str = "/org/gnome/Mutter/ScreenCast";
const CAST_SESSION: &str = "org.gnome.Mutter.ScreenCast.Session";
const CAST_STREAM: &str = "org.gnome.Mutter.ScreenCast.Stream";

/// A compositor with one monitor, DP-2: 1920x1080 at (2560, 0), turned 270 degrees.
fn dp2_state() -> DisplayState {
    use koke_dbus::mutter::{LogicalMonitor, MonitorMode, Transform};
    let dp2 = id("DP-2", "GSM", "27GN950", "S1");
    DisplayState {
        monitors: vec![Monitor {
            id: dp2.clone(),
            instance: 5,
            display_name: "GSM 27GN950".into(),
            builtin: false,
            modes: vec![MonitorMode {
                width: 1920,
                height: 1080,
                refresh_mhz: 60_000,
                preferred_scale: 1.0,
                supported_scales: vec![1.0],
                current: true,
                preferred: true,
            }],
        }],
        logical_monitors: vec![LogicalMonitor {
            x: 2560,
            y: 0,
            scale: 1.0,
            transform: Transform::Rotate270,
            primary: true,
            monitors: vec![dp2],
        }],
    }
}

/// The name of the D-Bus error of `result`, or what else it was.
fn error_name<T: std::fmt::Debug>(result: zbus::Result<T>) -> String {
    match result {
        Err(zbus::Error::MethodError(name, _, _)) => name.to_string(),
        other => format!("not a method error: {other:?}"),
    }
}

fn cast_call<B>(
    conn: &zbus::blocking::Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<zbus::Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    conn.call_method(Some(SCREEN_CAST), path, Some(interface), method, body)
}

/// m3-plan 3 の 46 and P5 on a private bus: only the portal backend makes a ScreenCast
/// session, and a session answers its owner alone; an unknown monitor is refused; the
/// stream's parameters place the monitor in logical pixels; Start asks the compositor for
/// the cast (the cursor's mode with it) and signals its node, once; the owner leaving the
/// bus closes the session and stops the cast.
#[test]
fn only_the_portal_backend_casts_and_a_session_answers_its_owner_on_a_private_bus() {
    use koke_dbus::mutter::{CastSource, CursorMode};
    use zbus::zvariant::OwnedObjectPath;

    let sandbox = sandbox("sc");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let fake = Arc::new(FakeMutterBackend::new(dp2_state(), FakeAnswers::Answer));
    let (service, _handle, events) = start(address(&bus), fake.clone());
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let other = Client::connect(&address(&bus)).unwrap().conn;
    let backend = Client::connect(&address(&bus)).unwrap().conn;
    backend.request_name(PORTAL_BACKEND).unwrap();
    let no_props: Props = Props::new();

    let refused = cast_call(
        &other,
        SCREEN_CAST_PATH,
        SCREEN_CAST,
        "CreateSession",
        &(&no_props,),
    );
    assert_eq!(
        error_name(refused),
        "org.freedesktop.DBus.Error.AccessDenied"
    );
    let reply = cast_call(
        &backend,
        SCREEN_CAST_PATH,
        SCREEN_CAST,
        "CreateSession",
        &(&no_props,),
    )
    .expect("a session");
    let session: OwnedObjectPath = reply.body().deserialize().unwrap();
    let session = session.as_str().to_owned();
    assert!(
        session.starts_with("/org/gnome/Mutter/ScreenCast/Session/u"),
        "{session}"
    );

    let metadata: Props = [("cursor-mode".to_owned(), OwnedValue::from(2_u32))].into();
    let refused = cast_call(
        &other,
        &session,
        CAST_SESSION,
        "RecordMonitor",
        &("DP-2", &metadata),
    );
    assert_eq!(
        error_name(refused),
        "org.freedesktop.DBus.Error.AccessDenied"
    );
    let unknown = cast_call(
        &backend,
        &session,
        CAST_SESSION,
        "RecordMonitor",
        &("DP-9", &metadata),
    );
    assert_eq!(
        error_name(unknown),
        "org.freedesktop.DBus.Error.InvalidArgs"
    );
    let reply = cast_call(
        &backend,
        &session,
        CAST_SESSION,
        "RecordMonitor",
        &("DP-2", &metadata),
    )
    .expect("a stream");
    let stream: OwnedObjectPath = reply.body().deserialize().unwrap();
    let parameters: Props = zbus::blocking::fdo::PropertiesProxy::builder(&backend)
        .destination(SCREEN_CAST)
        .unwrap()
        .path(stream.as_str())
        .unwrap()
        .build()
        .unwrap()
        .get(CAST_STREAM.try_into().unwrap(), "Parameters")
        .unwrap()
        .try_into()
        .unwrap();
    let pair = |key: &str| <(i32, i32)>::try_from(parameters[key].try_clone().unwrap()).unwrap();
    assert_eq!(pair("position"), (2560, 0));
    assert_eq!(pair("size"), (1080, 1920), "turned");
    assert_eq!(
        <&str>::try_from(&parameters["output-name"]).unwrap(),
        "DP-2"
    );

    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(CAST_STREAM)
        .unwrap()
        .member("PipeWireStreamAdded")
        .unwrap()
        .build();
    let mut added = zbus::blocking::MessageIterator::for_match_rule(rule, &backend, None).unwrap();
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(CAST_SESSION)
        .unwrap()
        .member("Closed")
        .unwrap()
        .build();
    let mut closed = zbus::blocking::MessageIterator::for_match_rule(rule, &other, None).unwrap();
    let refused = cast_call(&other, &session, CAST_SESSION, "Start", &());
    assert_eq!(
        error_name(refused),
        "org.freedesktop.DBus.Error.AccessDenied"
    );
    cast_call(&backend, &session, CAST_SESSION, "Start", &()).expect("started");
    let casts = fake.casts();
    let [cast] = &casts[..] else {
        panic!("one cast: {casts:?}");
    };
    assert_eq!(
        cast.source,
        CastSource::Monitor {
            connector: "DP-2".into(),
            instance: 5
        }
    );
    assert_eq!(cast.cursor, CursorMode::Metadata);
    let node: u32 = added.next().unwrap().unwrap().body().deserialize().unwrap();
    assert_eq!(u64::from(node), cast.id.get() + 100);
    let again = cast_call(&backend, &session, CAST_SESSION, "Start", &());
    assert_eq!(error_name(again), "org.freedesktop.DBus.Error.Failed");

    // The owner leaves the bus: its connection closes once nothing holds it.
    drop(added);
    drop(backend);
    let start = MonotonicClock.now();
    while fake.stopped_casts().is_empty()
        && MonotonicClock.now().saturating_duration_since(start) < TIMEOUT
    {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fake.stopped_casts(), [cast.id], "the owner left");
    assert!(fake.casts().is_empty());
    assert!(closed.next().is_some(), "the session closed");
    drop(service);
}

/// Judgment-log 144.2 on a private bus: a window's stream's parameters tell, in logical
/// pixels, the size a share of the window shows (`WindowEntry::share_width` and
/// `share_height`), not `GetWindows`' size (its frame); it is the size when `RecordWindow` was
/// called: a later stream of the window tells the size then, and the first keeps its own (the
/// streams' buffers are negotiated afterwards, and may change; the parameters do not).
#[test]
fn a_window_streams_parameters_tell_the_size_its_share_shows_on_a_private_bus() {
    use koke_dbus::mutter::WindowEntry;
    use zbus::zvariant::OwnedObjectPath;

    let sandbox = sandbox("sw");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let fake = Arc::new(FakeMutterBackend::new(dp2_state(), FakeAnswers::Answer));
    let entry = |share: (u32, u32)| WindowEntry {
        id: 5,
        title: "t".into(),
        app_id: "foot".into(),
        width: 70,
        height: 79,
        share_width: share.0,
        share_height: share.1,
        ..WindowEntry::default()
    };
    fake.set_windows(vec![entry((64, 48))]);
    let (service, _handle, events) = start(address(&bus), fake.clone());
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
    let backend = Client::connect(&address(&bus)).unwrap().conn;
    backend.request_name(PORTAL_BACKEND).unwrap();
    let no_props: Props = Props::new();
    let reply = cast_call(
        &backend,
        SCREEN_CAST_PATH,
        SCREEN_CAST,
        "CreateSession",
        &(&no_props,),
    )
    .expect("a session");
    let session: OwnedObjectPath = reply.body().deserialize().unwrap();
    let window: Props = [("window-id".to_owned(), OwnedValue::from(5_u64))].into();
    let record = || -> OwnedObjectPath {
        let reply = cast_call(
            &backend,
            session.as_str(),
            CAST_SESSION,
            "RecordWindow",
            &(&window,),
        )
        .expect("a stream");
        reply.body().deserialize().unwrap()
    };
    let size = |stream: &OwnedObjectPath| -> (i32, i32) {
        let parameters: Props = zbus::blocking::fdo::PropertiesProxy::builder(&backend)
            .destination(SCREEN_CAST)
            .unwrap()
            .path(stream.as_str())
            .unwrap()
            .build()
            .unwrap()
            .get(CAST_STREAM.try_into().unwrap(), "Parameters")
            .unwrap()
            .try_into()
            .unwrap();
        <(i32, i32)>::try_from(parameters["size"].try_clone().unwrap()).unwrap()
    };

    let first = record();
    assert_eq!(size(&first), (64, 48), "the share's size, not the frame's");
    fake.set_windows(vec![entry((80, 60))]);
    let second = record();
    assert_eq!(size(&second), (80, 60), "a later stream: the size then");
    assert_eq!(size(&first), (64, 48), "the first stream keeps its own");
    drop(service);
}

/// ADR-051 on a private bus: `RecordVirtual` as xdg-desktop-portal-gnome 51 calls it (the
/// record of its order against Mutter 51): the stream's parameters are empty, for its consumer
/// chooses the size, and `Start` starts a cast of a virtual monitor; only the backend may.
#[test]
fn a_virtual_monitor_is_recorded_without_parameters_on_a_private_bus() {
    use koke_dbus::mutter::{CastSource, CursorMode};
    use zbus::zvariant::OwnedObjectPath;

    let sandbox = sandbox("sv");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let fake = Arc::new(FakeMutterBackend::new(dp2_state(), FakeAnswers::Answer));
    let (service, _handle, events) = start(address(&bus), fake.clone());
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
    let other = Client::connect(&address(&bus)).unwrap().conn;
    let backend = Client::connect(&address(&bus)).unwrap().conn;
    backend.request_name(PORTAL_BACKEND).unwrap();
    let no_props: Props = Props::new();
    let reply = cast_call(
        &backend,
        SCREEN_CAST_PATH,
        SCREEN_CAST,
        "CreateSession",
        &(&no_props,),
    )
    .expect("a session");
    let session: OwnedObjectPath = reply.body().deserialize().unwrap();

    let embedded: Props = [("cursor-mode".to_owned(), OwnedValue::from(1_u32))].into();
    let record = |conn| {
        let args = (&embedded,);
        cast_call(conn, session.as_str(), CAST_SESSION, "RecordVirtual", &args)
    };
    assert_eq!(
        error_name(record(&other)),
        "org.freedesktop.DBus.Error.AccessDenied"
    );
    let reply = record(&backend).expect("a stream");
    let stream: OwnedObjectPath = reply.body().deserialize().unwrap();
    let parameters: Props = zbus::blocking::fdo::PropertiesProxy::builder(&backend)
        .destination(SCREEN_CAST)
        .unwrap()
        .path(stream.as_str())
        .unwrap()
        .build()
        .unwrap()
        .get(CAST_STREAM.try_into().unwrap(), "Parameters")
        .unwrap()
        .try_into()
        .unwrap();
    assert!(parameters.is_empty(), "{parameters:?}");

    cast_call(&backend, session.as_str(), CAST_SESSION, "Start", &()).expect("started");
    let casts = fake.casts();
    let [cast] = &casts[..] else {
        panic!("one cast: {casts:?}");
    };
    assert_eq!(cast.source, CastSource::Virtual);
    assert_eq!(cast.cursor, CursorMode::Embedded);
    drop(service);
}

/// ADR-051 on a private bus, answered by the compositor: unless `[capture] virtual_monitor` is
/// on, `RecordVirtual` itself fails, as it does where nobody has the method, and no cast is
/// asked for. The session stays: its owner records another source, starts it and stops it.
#[test]
fn a_refused_virtual_monitor_leaves_its_session_on_a_private_bus() {
    for (name, on) in [("sv-off", false), ("sv-on", true)] {
        let sandbox = sandbox(name);
        let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().allow_virtual_monitors(on);
        let streams = FakeCastStreams::default();
        fixture.state_mut().serve_casts(Box::new(streams.clone()));
        let (mut event_loop, backend) = main_loop();
        let (service, handle, events) = start(address(&bus), backend);
        fixture.state_mut().link_portal(handle);
        assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

        let (done_tx, done) = mpsc::channel();
        let client_address = address(&bus);
        let client = thread::spawn(move || {
            let run = || -> zbus::Result<Vec<String>> {
                let conn = Client::connect(&client_address)?.conn;
                conn.request_name(PORTAL_BACKEND)?;
                let none = Props::new();
                let (path, face) = (SCREEN_CAST_PATH, SCREEN_CAST);
                let made = cast_call(&conn, path, face, "CreateSession", &(&none,))?;
                let session: zbus::zvariant::OwnedObjectPath = made.body().deserialize()?;
                let (path, face) = (session.as_str(), CAST_SESSION);
                let monitor = ("fixture-1", &none);
                let calls = [
                    cast_call(&conn, path, face, "RecordVirtual", &(&none,)),
                    cast_call(&conn, path, face, "RecordMonitor", &monitor),
                    cast_call(&conn, path, face, "Start", &()),
                    cast_call(&conn, path, face, "Stop", &()),
                ];
                let ends = calls.map(|call| match call {
                    Ok(_) => "ok".to_owned(),
                    refused => error_name(refused),
                });
                Ok(ends.into())
            };
            let _ = done_tx.send(run().map_err(|e| e.to_string()));
        });

        let start = MonotonicClock.now();
        let mut ends = None;
        while ends.is_none() || fixture.state().casts_running() > 0 {
            event_loop
                .dispatch(Some(Duration::from_millis(5)), &mut fixture)
                .expect("a dispatch");
            for stream in streams.opened() {
                stream.ready(42);
            }
            fixture.state_mut().dispatch_casts();
            ends = ends.or_else(|| done.try_recv().ok());
            let waited = MonotonicClock.now().saturating_duration_since(start);
            assert!(waited < TIMEOUT, "on: {on}: {ends:?}");
        }
        client.join().expect("the client");
        let recorded = match on {
            true => "ok",
            false => "org.freedesktop.DBus.Error.Failed",
        };
        let ends = ends.expect("the calls").expect("a session");
        assert_eq!(ends, [recorded, "ok", "ok", "ok"], "on: {on}");
        assert_eq!(streams.opened().len(), 1 + usize::from(on));
        drop(service);
    }
}

/// m3-plan P5: a cast the compositor did not start before the face's deadline fails its
/// `Start` and closes the session, and the face stops that cast too: the compositor may
/// still start it later, and nothing else would stop it (its session is gone).
#[test]
fn a_cast_that_does_not_start_in_time_is_stopped_with_its_session() {
    use std::sync::Mutex;

    use koke_dbus::Answer;
    use koke_dbus::mutter::{
        CastId, CastRequest, CastStarted, MutterBackend, PickId, PickRequest, PickResult,
        ShotRequest, ShotResult, WindowEntry,
    };

    /// The fake compositor, but slow to start a cast: it never answers.
    struct SlowCasts {
        inner: FakeMutterBackend,
        asked: Mutex<Vec<(CastId, Answer<CastStarted>)>>,
    }

    impl MutterBackend for SlowCasts {
        fn display_state(&self) -> Reply<DisplayState> {
            self.inner.display_state()
        }
        fn windows(&self) -> Reply<Vec<WindowEntry>> {
            self.inner.windows()
        }
        fn open_service_connection(&self) -> Reply<std::os::fd::OwnedFd> {
            self.inner.open_service_connection()
        }
        fn start_cast(&self, request: CastRequest) -> Reply<CastStarted> {
            let (answer, reply) = Reply::channel();
            self.asked.lock().unwrap().push((request.id, answer));
            reply
        }
        fn stop_cast(&self, id: CastId) {
            self.inner.stop_cast(id);
        }
        fn screenshot(&self, request: ShotRequest) -> Reply<ShotResult> {
            self.inner.screenshot(request)
        }
        fn pick(&self, request: PickRequest) -> Reply<PickResult> {
            self.inner.pick(request)
        }
        fn pick_abandoned(&self, id: PickId) {
            self.inner.pick_abandoned(id);
        }
        fn idle_holds(&self, holds: usize) {
            self.inner.idle_holds(holds);
        }
    }

    let sandbox = sandbox("sc-slow");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let slow = Arc::new(SlowCasts {
        inner: FakeMutterBackend::new(dp2_state(), FakeAnswers::Answer),
        asked: Mutex::new(Vec::new()),
    });
    let (events_tx, events) = mpsc::channel();
    let (service, _handle) = DbusService::start(
        DbusConfig::new(Some(address(&bus)), Faces::all())
            .with_answer_deadline(Duration::from_millis(300)),
        slow.clone(),
        move |event| {
            let _ = events_tx.send(event);
        },
        |_| {},
    )
    .expect("the D-Bus thread");
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let backend = Client::connect(&address(&bus)).unwrap().conn;
    backend.request_name(PORTAL_BACKEND).unwrap();
    let no_props: Props = Props::new();
    let reply = cast_call(
        &backend,
        SCREEN_CAST_PATH,
        SCREEN_CAST,
        "CreateSession",
        &(&no_props,),
    )
    .expect("a session");
    let session: zbus::zvariant::OwnedObjectPath = reply.body().deserialize().unwrap();
    cast_call(
        &backend,
        session.as_str(),
        CAST_SESSION,
        "RecordMonitor",
        &("DP-2", &no_props),
    )
    .expect("a stream");
    let started = cast_call(&backend, session.as_str(), CAST_SESSION, "Start", &());
    assert!(started.is_err(), "the cast did not start in time");
    let asked: Vec<CastId> = slow
        .asked
        .lock()
        .unwrap()
        .iter()
        .map(|(id, _)| *id)
        .collect();
    let [cast] = asked[..] else {
        panic!("one cast asked for: {asked:?}");
    };
    assert_eq!(
        slow.inner.stopped_casts(),
        [cast],
        "the late cast is stopped"
    );
    drop(service);
}

// Shell.Screenshot and ScreenSaver on a private session bus (m3-plan P6a, P6b).

const SCREENSHOT: &str = "org.gnome.Shell.Screenshot";
const SCREENSHOT_PATH: &str = "/org/gnome/Shell/Screenshot";
const SCREEN_SAVER: &str = "org.freedesktop.ScreenSaver";
const POWER_MANAGEMENT: &str = "org.freedesktop.PowerManagement";
const POWER_MANAGEMENT_PATH: &str = "/org/freedesktop/PowerManagement/Inhibit";
const POWER_MANAGEMENT_INHIBIT: &str = "org.freedesktop.PowerManagement.Inhibit";

/// What a call of `SelectArea` ended with: its answer's success, or the name of its error.
fn area_call(conn: &zbus::blocking::Connection) -> Result<(bool, String), String> {
    conn.call_method(
        Some(SCREENSHOT),
        SCREENSHOT_PATH,
        Some(SCREENSHOT),
        "SelectArea",
        &(),
    )
    .map(|_| (true, String::new()))
    .map_err(|e| match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        e => format!("failed: {e}"),
    })
}

/// What a call of `Shell.Screenshot` ended with: its answer, or the name of its error.
fn shot_call(
    conn: &zbus::blocking::Connection,
    method: &str,
    body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
) -> Result<(bool, String), String> {
    let reply = conn
        .call_method(
            Some(SCREENSHOT),
            SCREENSHOT_PATH,
            Some(SCREENSHOT),
            method,
            body,
        )
        .map_err(|e| match e {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            e => format!("failed: {e}"),
        })?;
    if method == "FlashArea" {
        return Ok((true, String::new()));
    }
    reply
        .body()
        .deserialize()
        .map_err(|e| format!("failed: {e}"))
}

/// m3-plan P6a and 3 の 46 on a private bus: the portal backend's `Screenshot` is drawn by
/// the compositor and written to a new file, whose path it answers; another caller is
/// refused, a path is refused, `FlashArea` does nothing and succeeds, and a `SelectArea`
/// the user cancels is GNOME Shell's cancel error (m6-plan X2).
#[test]
fn only_the_portal_backend_takes_screenshots_on_a_private_bus() {
    use crate::output::capture::HostImage;
    use crate::testkit::fake_capture::FakeCaptureDrawer;

    let sandbox = sandbox("shot");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let shots = tempfile::tempdir().expect("a directory");
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .set_screenshot_dir(shots.path().to_owned());
    let (mut event_loop, backend) = main_loop();
    let (service, handle, events) = start(address(&bus), backend);
    fixture.state_mut().link_portal(handle);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let (done_tx, done) = mpsc::channel();
    let client_address = address(&bus);
    let client = thread::spawn(move || {
        let run = || -> zbus::Result<Vec<Result<(bool, String), String>>> {
            let backend = Client::connect(&client_address)?;
            backend.conn.request_name(PORTAL_BACKEND)?;
            let other = Client::connect(&client_address)?;
            Ok(vec![
                shot_call(&other.conn, "Screenshot", &(false, true, "Screenshot")),
                shot_call(&backend.conn, "Screenshot", &(false, true, "/tmp/x.png")),
                shot_call(&backend.conn, "FlashArea", &(0, 0, 10, 10)),
                area_call(&backend.conn),
                shot_call(&backend.conn, "Screenshot", &(false, true, "Screenshot")),
            ])
        };
        let _ = done_tx.send(run().map_err(|e| e.to_string()));
    });

    let mut drawer = FakeCaptureDrawer::new();
    let mut stride_bytes = Vec::new();
    for _ in 0..1280 * 800 {
        stride_bytes.extend_from_slice(&[40, 50, 60, 0]);
    }
    drawer.paint(HostImage {
        size: koke_geom::Size::new(1280, 800).unwrap(),
        stride: 1280 * 4,
        bytes: stride_bytes,
    });
    let start = MonotonicClock.now();
    let answers = loop {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut fixture)
            .expect("a dispatch");
        let id = fixture.output_id();
        let captures = fixture.state_mut().scene_for(id).captures;
        if drawer.draw(captures) > 0 {
            drawer.complete();
        }
        fixture.state_mut().refresh_published();
        // The user cancels the area's pick (m6-plan X2).
        if fixture.state().screenshot_owns_input() {
            fixture.key_combo(&[crate::testkit::input_codes::KEY_ESC]);
        }
        if let Ok(answers) = done.try_recv() {
            break answers.expect("the client's calls");
        }
        assert!(
            MonotonicClock.now().saturating_duration_since(start) < TIMEOUT,
            "the client did not finish"
        );
    };
    client.join().expect("the client");
    let written = shots.path().join("Screenshot.png");
    assert_eq!(
        answers,
        [
            Err("org.freedesktop.DBus.Error.AccessDenied".to_owned()),
            Err("org.freedesktop.DBus.Error.InvalidArgs".to_owned()),
            Ok((true, String::new())),
            Err(koke_dbus::mutter::PICK_CANCELLED.to_owned()),
            Ok((true, written.to_str().unwrap().to_owned())),
        ]
    );
    let decoder = png::Decoder::new(std::io::BufReader::new(
        fs::File::open(&written).expect("the file"),
    ));
    let info = decoder.read_info().expect("a PNG");
    assert_eq!((info.info().width, info.info().height), (1280, 800));
    drop(service);
}

/// m3-plan P6b on a private bus: `Inhibit` at either path holds the idleness back from the
/// first cookie; a cookie is released by its own caller only; a caller that goes releases
/// what it held. The compositor is told the count held on each change (judgment-log 138).
#[test]
fn screen_saver_cookies_hold_the_idleness_back_until_released_or_gone() {
    let sandbox = sandbox("saver");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let fake = Arc::new(FakeMutterBackend::new(
        DisplayState::default(),
        FakeAnswers::Answer,
    ));
    let (service, _handle, events) = start(address(&bus), Arc::clone(&fake) as _);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let player = Client::connect(&address(&bus)).expect("a client");
    let other = Client::connect(&address(&bus)).expect("a client");
    let inhibit = |client: &Client, path: &str| -> u32 {
        client
            .conn
            .call_method(
                Some(SCREEN_SAVER),
                path,
                Some(SCREEN_SAVER),
                "Inhibit",
                &("mpv", "video"),
            )
            .expect("a cookie")
            .body()
            .deserialize()
            .expect("a u32")
    };
    let uninhibit = |client: &Client, cookie: u32| -> Result<(), String> {
        client
            .conn
            .call_method(
                Some(SCREEN_SAVER),
                "/org/freedesktop/ScreenSaver",
                Some(SCREEN_SAVER),
                "UnInhibit",
                &(cookie,),
            )
            .map(|_| ())
            .map_err(|e| match e {
                zbus::Error::MethodError(name, _, _) => name.to_string(),
                e => e.to_string(),
            })
    };
    let first = inhibit(&player, "/org/freedesktop/ScreenSaver");
    let second = inhibit(&player, "/ScreenSaver");
    assert_ne!(first, second);
    assert_eq!(fake.idle_holds_told(), [1, 2]);
    assert_eq!(
        uninhibit(&other, first),
        Err("org.freedesktop.DBus.Error.InvalidArgs".to_owned())
    );
    assert_eq!(uninhibit(&player, first), Ok(()));
    assert_eq!(fake.idle_holds_told(), [1, 2, 1], "the second still holds");
    drop(player);
    let start = MonotonicClock.now();
    while fake.idle_holds_told().len() < 4 {
        assert!(
            MonotonicClock.now().saturating_duration_since(start) < TIMEOUT,
            "the player's going is not seen"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fake.idle_holds_told(), [1, 2, 1, 0]);
    let third = inhibit(&other, "/org/freedesktop/ScreenSaver");
    assert_eq!(uninhibit(&other, third), Ok(()));
    assert_eq!(fake.idle_holds_told(), [1, 2, 1, 0, 1, 0]);
    drop(service);
}

/// The name of the D-Bus error `result` ended with, or `Ok`.
fn call_result<T>(result: zbus::Result<T>) -> Result<T, String> {
    result.map_err(|e| match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        e => format!("failed: {e}"),
    })
}

/// `method` of the hold face `(name, path)` with `body` (ScreenSaver's interface is named as
/// its bus name is, PowerManagement's is its `.Inhibit`): the answer.
fn hold_call(
    client: &Client,
    face: (&str, &str),
    method: &str,
    body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
) -> Result<zbus::message::Message, String> {
    let (name, path) = face;
    let interface = if name == POWER_MANAGEMENT {
        POWER_MANAGEMENT_INHIBIT
    } else {
        name
    };
    call_result(
        client
            .conn
            .call_method(Some(name), path, Some(interface), method, body),
    )
}

/// The answer of `hold_call` as a `T`.
fn hold_answer<T>(answer: Result<zbus::message::Message, String>) -> Result<T, String>
where
    T: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    answer?
        .body()
        .deserialize()
        .map_err(|e| format!("failed: {e}"))
}

/// The values of each `HasInhibitChanged` that `client` hears from now on.
fn has_inhibit_changes(client: &Client) -> mpsc::Receiver<bool> {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(POWER_MANAGEMENT_INHIBIT)
        .and_then(|rule| rule.member("HasInhibitChanged"))
        .expect("a rule")
        .build();
    let signals =
        zbus::blocking::MessageIterator::for_match_rule(rule, &client.conn, None).expect("a match");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for signal in signals {
            let held = signal
                .ok()
                .and_then(|s| s.body().deserialize::<bool>().ok());
            if held.is_none_or(|held| tx.send(held).is_err()) {
                return;
            }
        }
    });
    rx
}

/// judgment-log 138 on a private bus: PowerManagement's `Inhibit` holds the idleness back
/// as ScreenSaver's does, in the same holds (the census counts both faces' cookies through
/// the main loop); `HasInhibit` and `HasInhibitChanged` follow them all; a cookie is
/// released by its own caller through the face that gave it only; a caller that goes
/// releases what it held.
#[test]
fn power_management_holds_the_idleness_back_with_screen_saver_on_a_private_bus() {
    let sandbox = sandbox("power");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut event_loop, backend) = main_loop();
    let (service, _handle, events) = start(address(&bus), backend);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
    let holds = crate::app::census_keys::IDLE_DBUS_HOLDS;
    let power = (POWER_MANAGEMENT, POWER_MANAGEMENT_PATH);
    let saver = (SCREEN_SAVER, "/ScreenSaver");

    let player = Client::connect(&address(&bus)).expect("a client");
    let other = Client::connect(&address(&bus)).expect("a client");
    let changes = has_inhibit_changes(&other);
    let held = |client: &Client| hold_answer::<bool>(hold_call(client, power, "HasInhibit", &()));
    assert_eq!(held(&other), Ok(false));

    let video: u32 = hold_answer(hold_call(
        &player,
        power,
        "Inhibit",
        &("firefox", "Playing video"),
    ))
    .expect("a PowerManagement cookie");
    pump_until(&mut event_loop, &mut fixture, |f| {
        f.census().count(holds) == 1
    });
    let audio: u32 = hold_answer(hold_call(
        &player,
        saver,
        "Inhibit",
        &("firefox", "Playing audio"),
    ))
    .expect("a ScreenSaver cookie");
    assert_ne!(video, audio, "one holds' cookies");
    pump_until(&mut event_loop, &mut fixture, |f| {
        f.census().count(holds) == 2
    });
    assert_eq!(held(&other), Ok(true));

    let invalid = Err("org.freedesktop.DBus.Error.InvalidArgs".to_owned());
    let release = |client: &Client, face, cookie: u32| -> Result<(), String> {
        hold_call(client, face, "UnInhibit", &(cookie,)).map(|_| ())
    };
    assert_eq!(
        release(&player, power, audio),
        invalid,
        "ScreenSaver's cookie"
    );
    assert_eq!(release(&other, power, video), invalid, "another caller's");
    assert_eq!(release(&player, power, video), Ok(()));
    pump_until(&mut event_loop, &mut fixture, |f| {
        f.census().count(holds) == 1
    });
    assert_eq!(held(&other), Ok(true), "ScreenSaver's cookie still holds");

    drop(player);
    pump_until(&mut event_loop, &mut fixture, |f| {
        f.census().count(holds) == 0
    });
    assert_eq!(held(&other), Ok(false));
    assert_eq!(changes.recv_timeout(TIMEOUT), Ok(true));
    assert_eq!(changes.recv_timeout(TIMEOUT), Ok(false));
    assert!(changes.try_recv().is_err(), "told only when it changes");
    drop(service);
}

/// judgment-log 138: a face whose name is lost after it was published (here the bus goes,
/// and every name with its connection) is told, each by its name in the order they were
/// taken.
#[test]
fn the_faces_tell_of_their_names_lost_when_the_bus_goes() {
    let sandbox = sandbox("gone");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let fake = Arc::new(FakeMutterBackend::new(
        DisplayState::default(),
        FakeAnswers::Answer,
    ));
    let (service, _handle, events) = start(address(&bus), fake);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    drop(bus);

    let lost: Vec<_> = started_faces()
        .map(|_| events.recv_timeout(TIMEOUT))
        .collect();
    let names: Vec<_> = started_faces()
        .map(|face| Ok(DbusEvent::NameLost(face.bus_name())))
        .collect();
    assert_eq!(lost, names);
    drop(service);
}

/// judgment-log 145 (C7-1) on a private bus: a caller holds at most 64 idle holds. Its 65th
/// `Inhibit` is refused with `LimitsExceeded` and changes nothing the compositor is told; a
/// release makes room again.
#[test]
fn a_caller_past_64_idle_holds_is_refused_with_limits_exceeded() {
    let sandbox = sandbox("holds64");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let fake = Arc::new(FakeMutterBackend::new(
        DisplayState::default(),
        FakeAnswers::Answer,
    ));
    let (service, _handle, events) = start(address(&bus), Arc::clone(&fake) as _);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let player = Client::connect(&address(&bus)).expect("a client");
    let saver = (SCREEN_SAVER, "/ScreenSaver");
    let inhibit = || hold_answer::<u32>(hold_call(&player, saver, "Inhibit", &("mpv", "video")));
    let cookies: Vec<u32> = (0..64).map(|_| inhibit().expect("a cookie")).collect();
    assert_eq!(
        inhibit(),
        Err("org.freedesktop.DBus.Error.LimitsExceeded".to_owned())
    );
    let told = fake.idle_holds_told();
    assert_eq!(
        (told.len(), told.last()),
        (64, Some(&64)),
        "nothing told of the refusal"
    );
    hold_call(&player, saver, "UnInhibit", &(cookies[0],)).expect("released");
    assert!(inhibit().is_ok(), "room again");
    drop(service);
}

/// judgment-log 145 (C7-2, the user's answer J-11129) on a private bus: when the connection
/// to the session bus closes (here its daemon is killed, which tells nobody of the callers'
/// going), every idle hold is released, since nobody can release one any more. The faces
/// tell of their names lost, and the census counts no D-Bus hold.
#[test]
fn the_idle_holds_are_released_when_the_session_bus_closes() {
    let sandbox = sandbox("closes");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut event_loop, backend) = main_loop();
    let (service, _handle, events) = start(address(&bus), backend);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
    let holds = crate::app::census_keys::IDLE_DBUS_HOLDS;

    let player = Client::connect(&address(&bus)).expect("a client");
    for face in [
        (SCREEN_SAVER, "/ScreenSaver"),
        (POWER_MANAGEMENT, POWER_MANAGEMENT_PATH),
    ] {
        hold_answer::<u32>(hold_call(&player, face, "Inhibit", &("mpv", "video")))
            .expect("a cookie");
    }
    pump_until(&mut event_loop, &mut fixture, |f| {
        f.census().count(holds) == 2
    });

    let daemon = nix::unistd::Pid::from_raw(i32::try_from(bus.pid()).expect("a pid"));
    nix::sys::signal::kill(daemon, nix::sys::signal::Signal::SIGKILL).expect("killed");

    for face in started_faces() {
        assert_eq!(
            events.recv_timeout(TIMEOUT),
            Ok(DbusEvent::NameLost(face.bus_name()))
        );
    }
    pump_until(&mut event_loop, &mut fixture, |f| {
        f.census().count(holds) == 0
    });
    drop(player);
    drop(service);
}

/// judgment-log 145 (C7-2, the user's answer J-11129) on a private bus whose daemon refuses
/// `NameHasOwner`: the watch of a caller's connection cannot be placed, so its `Inhibit` is
/// refused and holds nothing (the compositor is told nothing). A hold kept unwatched would
/// outlive its caller and keep the outputs on.
#[test]
fn an_inhibit_whose_caller_cannot_be_watched_is_refused() {
    let sandbox = sandbox("unwatch");
    let bus = PrivateBus::start_refusing(&sandbox, BusKind::Session, &[], &["NameHasOwner"])
        .expect("a bus");
    let fake = Arc::new(FakeMutterBackend::new(
        DisplayState::default(),
        FakeAnswers::Answer,
    ));
    let (service, _handle, events) = start(address(&bus), Arc::clone(&fake) as _);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));

    let player = Client::connect(&address(&bus)).expect("a client");
    let power = (POWER_MANAGEMENT, POWER_MANAGEMENT_PATH);
    for _ in 0..2 {
        assert_eq!(
            hold_answer::<u32>(hold_call(&player, power, "Inhibit", &("mpv", "video"))),
            Err("org.freedesktop.DBus.Error.Failed".to_owned())
        );
    }
    assert_eq!(
        hold_answer::<bool>(hold_call(&player, power, "HasInhibit", &())),
        Ok(false)
    );
    assert_eq!(fake.idle_holds_told(), Vec::<usize>::new(), "nothing held");
    drop(service);
}

/// logind whose `Inhibit` never answers (a logind or polkit that hangs).
struct SilentLogind {
    asked: mpsc::Sender<()>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl SilentLogind {
    async fn inhibit(
        &self,
        _what: String,
        _who: String,
        _why: String,
        _mode: String,
    ) -> zbus::fdo::Result<zbus::zvariant::OwnedFd> {
        let _ = self.asked.send(());
        std::future::pending().await
    }
}

/// E2-3 (CP-M3-1b): a call on a bus waits at most the call deadline. A logind whose
/// `Inhibit` never answers holds no sleep back past it: the app hears the next sleep, with
/// nothing to release.
#[test]
fn a_logind_that_never_answers_inhibit_still_tells_of_the_next_sleep() {
    use koke_dbus::logind::SleepEvent;

    let sandbox = sandbox("si");
    let bus = PrivateBus::start(&sandbox, BusKind::System, &[]).expect("a system bus");
    let (asked_tx, asked) = mpsc::channel();
    let logind = zbus::blocking::connection::Builder::address(address(&bus).as_str())
        .and_then(|b| b.name(LOGIND))
        .and_then(|b| b.serve_at(LOGIND_PATH, SilentLogind { asked: asked_tx }))
        .and_then(|b| b.build())
        .expect("logind's stand-in");
    let (sleeps_tx, sleeps) = mpsc::channel();
    let (service, _handle) = DbusService::start(
        DbusConfig::new(None, Faces::none())
            .with_logind(Some(address(&bus)))
            .with_call_deadline(Duration::from_millis(300)),
        Arc::new(FakeMutterBackend::new(
            DisplayState::default(),
            FakeAnswers::Answer,
        )),
        |_| {},
        move |sleep| {
            let _ = sleeps_tx.send(sleep);
        },
    )
    .expect("the D-Bus thread");
    asked
        .recv_timeout(TIMEOUT)
        .expect("Inhibit is asked at the start");

    logind
        .emit_signal(
            None::<()>,
            LOGIND_PATH,
            LOGIND_MANAGER,
            "PrepareForSleep",
            &(true,),
        )
        .expect("a signal");
    match sleeps.recv_timeout(TIMEOUT) {
        Ok(SleepEvent::Preparing(delay)) => assert!(!delay.holds(), "nothing was given"),
        other => panic!("the app hears the sleep: {other:?}"),
    }
    drop(service);
}
