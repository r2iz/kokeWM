// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-042 on a private session bus: the InputCapture face, the app's sessions and a program
//! that receives the input, called as xdg-desktop-portal-gnome calls them.

use reis::event::DeviceCapability;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedFd, OwnedObjectPath, Value};

use super::remote::{ACCESS_DENIED, Desk};
use super::*;
use crate::app::census_keys::{EI_CONNECTIONS, INPUT_CAPTURES};
use crate::app::ei_connections::EiConnectionId;
use crate::testkit::ei_client::{EiClient, Received};
use crate::testkit::input_codes::{KEY_A, KEY_B};

const INPUT_CAPTURE: &str = "org.gnome.Mutter.InputCapture";
const INPUT_CAPTURE_PATH: &str = "/org/gnome/Mutter/InputCapture";
const CAPTURE_SESSION: &str = "org.gnome.Mutter.InputCapture.Session";

/// A zone as the face tells it: width, height, x, y.
type Zone = (u32, u32, i32, i32);

fn call<B>(
    conn: &Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<zbus::Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    conn.call_method(Some(INPUT_CAPTURE), path, Some(interface), method, body)
}

fn create(conn: &Connection, capabilities: u32) -> zbus::Result<String> {
    let made = call(
        conn,
        INPUT_CAPTURE_PATH,
        INPUT_CAPTURE,
        "CreateSession",
        &(capabilities,),
    )?;
    let path: OwnedObjectPath = made.body().deserialize()?;
    Ok(path.as_str().to_owned())
}

impl Desk {
    /// A call of the capture session at `path` by the portal backend.
    fn capture<B>(&mut self, path: &str, method: &str, body: &B) -> zbus::Result<zbus::Message>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Sync,
    {
        let portal = self.portal.clone();
        self.during(move || call(&portal, path, CAPTURE_SESSION, method, body))
    }

    /// The program's end of the socket of the capture session at `path`, its devices offered,
    /// and what the loop knows the socket by.
    fn receive(&mut self, path: &str) -> (EiConnectionId, EiClient) {
        let answer = self.capture(path, "ConnectToEIS", &());
        let socket: OwnedFd = answer.expect("a socket").body().deserialize().unwrap();
        let (id, _) = self.fixture.state_mut().take_ei_watches().remove(0);
        let mut client = EiClient::receiver(socket.into());
        assert!(self.pump(id, &mut client));
        (id, client)
    }
}

/// From `CreateSession` to `Closed`: the zones, a barrier on the outer edge, the crossing told
/// with its barrier and number, the input at the program's socket, and `Release` with the
/// point where the pointer comes back.
#[test]
fn a_program_captures_the_input_through_the_face() {
    let mut desk = Desk::new("ic");
    let other = Client::connect(&address(&desk.bus)).unwrap().conn;
    assert_eq!(error_name(create(&other, 3)), ACCESS_DENIED);
    let invalid = create(&desk.portal, 4);
    assert_eq!(
        error_name(invalid),
        "org.freedesktop.DBus.Error.InvalidArgs",
        "a touchscreen alone"
    );
    let session = create(&desk.portal, 3).expect("a session");
    let stranger = call(&other, &session, CAPTURE_SESSION, "GetZones", &());
    assert_eq!(error_name(stranger), ACCESS_DENIED);

    let zones = desk.capture(&session, "GetZones", &()).expect("the zones");
    let (serial, zones): (u32, Vec<Zone>) = zones.body().deserialize().unwrap();
    assert_eq!(zones.len(), 2);
    let right = |z: &Zone| z.2 + i32::try_from(z.0).unwrap();
    let last = *zones.iter().max_by_key(|z| right(z)).unwrap();
    let (x, y1, y2) = (right(&last), last.3, last.3 + 99);
    let inside = desk.capture(&session, "AddBarrier", &(serial, (x - 1, y1, x - 1, y2)));
    assert_eq!(error_name(inside), "org.freedesktop.DBus.Error.InvalidArgs");
    let line = (x, y1, x, y2);
    let old = desk.capture(&session, "AddBarrier", &(serial + 1, line));
    assert_eq!(error_name(old), "org.freedesktop.DBus.Error.Failed");
    let added = desk.capture(&session, "AddBarrier", &(serial, line));
    let barrier: u32 = added.expect("a barrier").body().deserialize().unwrap();
    assert_ne!(barrier, 0);

    let (id, mut client) = desk.receive(&session);
    assert!(client.device(DeviceCapability::Keyboard).is_some());
    let activations = desk.signals(&session, CAPTURE_SESSION, "Activated");
    desk.capture(&session, "Enable", &()).expect("enabled");
    let edge = f64::from(x);
    desk.fixture.pointer_at(edge - 5.0, f64::from(y1) + 50.0);
    desk.fixture.pointer_by(8.0, 0.0);
    let told = desk.next(&activations);
    let (by, activation, at): (u32, u32, (f64, f64)) = told.body().deserialize().unwrap();
    assert_eq!((by, at), (barrier, (edge + 3.0, f64::from(y1) + 50.0)));
    desk.fixture.key(KEY_A, true);
    assert!(desk.pump(id, &mut client));
    let received = client.take_received();
    assert!(
        received.contains(&Received::Start(activation)),
        "{received:?}"
    );
    assert_eq!(received.last(), Some(&Received::Key(KEY_A, true)));
    assert_eq!(desk.keys(), []);

    let home = OwnedValue::try_from(Value::from((40.0, 30.0))).unwrap();
    let options: Props = [("cursor_position".to_owned(), home)].into();
    desk.capture(&session, "Release", &(options,))
        .expect("released");
    assert!(!desk.fixture.state().captures_input());
    let pointer = desk.fixture.state().pointer_location();
    assert_eq!((pointer.x(), pointer.y()), (40.0, 30.0));
    desk.fixture.key(KEY_A, false);
    desk.fixture.key_combo(&[KEY_B]);
    assert_eq!(desk.keys(), [(KEY_B, true), (KEY_B, false)]);

    let closed = desk.signals(&session, CAPTURE_SESSION, "Closed");
    desk.capture(&session, "Close", &()).expect("closed");
    desk.next(&closed);
    desk.until(|f| f.census().count(INPUT_CAPTURES) == 0);
    assert_eq!(desk.fixture.census().count(EI_CONNECTIONS), 0);
    assert!(!desk.pump(id, &mut client), "the socket is closed");
}

/// The VT leaving tells the program `Deactivated`; the portal backend leaving the bus ends the
/// session, and the input is the desktop's again.
#[test]
fn a_capture_ends_with_the_vt_and_the_session_with_its_caller() {
    let mut desk = Desk::new("ic2");
    let session = create(&desk.portal, 3).expect("a session");
    let zones = desk.capture(&session, "GetZones", &()).expect("the zones");
    let (serial, zones): (u32, Vec<Zone>) = zones.body().deserialize().unwrap();
    let left = zones.iter().min_by_key(|z| z.2).unwrap();
    let (x, y) = (left.2, left.3);
    desk.capture(&session, "AddBarrier", &(serial, (x, y, x, y + 99)))
        .expect("a barrier");
    let _program = desk.receive(&session);
    desk.capture(&session, "Enable", &()).expect("enabled");
    let cross = |desk: &mut Desk| {
        desk.fixture
            .pointer_at(f64::from(x) + 5.0, f64::from(y) + 50.0);
        desk.fixture.pointer_by(-8.0, 0.0);
        assert!(desk.fixture.state().captures_input());
    };
    cross(&mut desk);
    let ends = desk.signals(&session, CAPTURE_SESSION, "Deactivated");
    desk.fixture.state_mut().session_pausing();
    let told: (u32,) = desk.next(&ends).body().deserialize().unwrap();
    assert_eq!(told, (1,));
    cross(&mut desk);
    let portal = Client::connect(&address(&desk.bus)).unwrap().conn;
    // Closed, not dropped: what listens to the signals has it too.
    let left = std::mem::replace(&mut desk.portal, portal);
    left.close().unwrap();
    desk.until(|f| f.census().count(INPUT_CAPTURES) == 0);
    assert!(!desk.fixture.state().captures_input());
    desk.fixture.key_combo(&[KEY_B]);
    assert_eq!(desk.keys(), [(KEY_B, true), (KEY_B, false)]);
}

/// The program going, whose socket is the only one it can have, closes the session.
#[test]
fn a_session_closes_with_its_program() {
    let mut desk = Desk::new("icg");
    let session = create(&desk.portal, 3).expect("a session");
    let closed = desk.signals(&session, CAPTURE_SESSION, "Closed");
    let (id, client) = desk.receive(&session);
    drop(client);
    assert!(!desk.fixture.state_mut().dispatch_ei(id));
    desk.next(&closed);
    assert_eq!(desk.fixture.census().count(INPUT_CAPTURES), 0);
    let gone = desk.capture(&session, "Enable", &());
    assert_eq!(error_name(gone), "org.freedesktop.DBus.Error.UnknownObject");
}

/// The clipboard of a capture session, as of a remote desktop session, whether it captures or
/// not: xdg-desktop-portal lets its program have it.
#[test]
fn a_capture_sessions_clipboard_goes_both_ways_through_the_face() {
    let mut desk = Desk::new("icb");
    let session = create(&desk.portal, 3).expect("a session");
    desk.clipboard_goes_both_ways(INPUT_CAPTURE, &session);
}

/// The session bus going ends the capture with its session, and the input is the desktop's
/// again: nobody could end it any more.
#[test]
fn a_capture_ends_with_the_session_bus() {
    let mut desk = Desk::new("icd");
    let session = create(&desk.portal, 3).expect("a session");
    let zones = desk.capture(&session, "GetZones", &()).expect("the zones");
    let (serial, zones): (u32, Vec<Zone>) = zones.body().deserialize().unwrap();
    let left = zones.iter().min_by_key(|z| z.2).unwrap();
    let (x, y) = (left.2, left.3);
    desk.capture(&session, "AddBarrier", &(serial, (x, y, x, y + 99)))
        .expect("a barrier");
    let (id, mut client) = desk.receive(&session);
    desk.capture(&session, "Enable", &()).expect("enabled");
    desk.fixture
        .pointer_at(f64::from(x) + 5.0, f64::from(y) + 50.0);
    desk.fixture.pointer_by(-8.0, 0.0);
    assert!(desk.fixture.state().captures_input());

    desk.kill_bus();
    desk.until(|f| f.census().count(INPUT_CAPTURES) == 0);
    assert!(!desk.fixture.state().captures_input());
    assert!(!desk.pump(id, &mut client), "the socket is closed");
    desk.fixture.key_combo(&[KEY_B]);
    assert_eq!(desk.keys(), [(KEY_B, true), (KEY_B, false)]);
}
