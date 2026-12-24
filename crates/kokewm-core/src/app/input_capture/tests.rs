// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-042: the input capture sessions on the test compositor, asked as the D-Bus face asks
//! (`CaptureRequest`), with the testkit's EI client as the program: the pointer that leaves
//! over a barrier takes the input with it, and whatever ends the capture gives it back.

mod pens;

use koke_dbus::Reply;
use koke_dbus::logind::SleepDelay;
use koke_dbus::mutter::{
    BarrierRefusal, CaptureId, CaptureNotice, CaptureRequest, DeviceKinds, Line, MutterHandle,
    NoticeLog, Zone, Zones,
};
use koke_geom::Point;
use smithay::backend::input::AxisRelativeDirection;

use super::{PATIENCE, State};
use crate::app::agent::{Decision, Scope};
use crate::app::census_keys::{EI_CONNECTIONS, INPUT_CAPTURES};
use crate::app::ei_connections::EiConnectionId;
use crate::app::input::remote::SenderInput;
use crate::app::overview::Mode;
use crate::config::KeyboardConfig;
use crate::input::{AxisFrame, AxisSource, GestureEvent, InputEvent};
use crate::output::FrameId;
use crate::testkit::client::{
    ClientToplevel, ConstraintLifetime, PopupParent, PopupSpec, SeatEvent, TestClient,
};
use crate::testkit::ei_client::{EiClient, Received};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_A, KEY_B, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_Q,
};
use reis::event::{DeviceCapability, EiEvent};

const LONG: std::time::Duration = std::time::Duration::from_secs(5);
const KEY_F3: u32 = 61;
const KEY_F12: u32 = 88;
const ID: CaptureId = CaptureId::from_raw(1);

/// A window with the keyboard under the pointer, and session 1 with a barrier on the right
/// edge of the only output, enabled, its client listening.
struct Desk {
    fixture: Fixture,
    app: TestClient,
    window: ClientToplevel,
    notices: NoticeLog,
    client: Option<EiClient>,
    connection: EiConnectionId,
    /// The desktop's size.
    size: (i32, i32),
}

impl Desk {
    fn new() -> Self {
        Self::on(Fixture::new().expect("a fixture"), |(width, height)| {
            vec![(width, 0, width, height - 1)]
        })
    }

    /// On the outputs of `fixture`, with the barriers `lines` gives for the first one's size.
    fn on(mut fixture: Fixture, lines: impl FnOnce((i32, i32)) -> Vec<Line>) -> Self {
        let (handle, notices) = MutterHandle::recording();
        fixture.state_mut().link_portal(handle);
        let mut app = fixture.connect().expect("a client");
        let window = fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        fixture.pointer_at(10.0, 10.0);
        let frame = fixture.state().output_frame(fixture.output_id()).unwrap();
        let area = frame.logical_rect();
        let state = fixture.state_mut();
        state.input_capture(CaptureRequest::Open(ID, DeviceKinds::ALL));
        let (client, connection) = connect(&mut fixture);
        let mut desk = Self {
            fixture,
            app,
            window,
            notices,
            client: Some(client),
            connection,
            size: (area.width(), area.height()),
        };
        desk.pump();
        for (line, id) in lines(desk.size).into_iter().zip(1..) {
            assert_eq!(desk.barrier(line), Ok(id));
        }
        desk.ask(CaptureRequest::Enable(ID));
        desk.received();
        desk.window();
        assert_eq!(desk.told(), []);
        desk
    }

    fn ask(&mut self, request: CaptureRequest) {
        self.fixture.state_mut().input_capture(request);
    }

    fn zones(&mut self) -> Zones {
        let (answer, reply) = Reply::channel();
        self.ask(CaptureRequest::Zones(ID, answer));
        reply.wait_blocking(LONG).expect("the zones")
    }

    fn barrier(&mut self, line: Line) -> Result<u32, BarrierRefusal> {
        let serial = self.zones().serial;
        self.barrier_of(serial, line)
    }

    fn barrier_of(&mut self, serial: u32, line: Line) -> Result<u32, BarrierRefusal> {
        let (answer, reply) = Reply::channel();
        self.ask(CaptureRequest::AddBarrier {
            id: ID,
            serial,
            line,
            answer,
        });
        reply.wait_blocking(LONG).expect("an answer")
    }

    /// Lets both ends of the socket take in all there is.
    fn pump(&mut self) {
        for _ in 0..8 {
            if let Some(client) = &mut self.client {
                client.pump();
            }
            self.fixture.state_mut().dispatch_ei(self.connection);
            self.fixture.state_mut().refresh_published();
        }
    }

    /// What the program was sent since the last call, without the devices' own news.
    fn received(&mut self) -> Vec<Received> {
        self.pump();
        self.client.as_mut().expect("the client").take_received()
    }

    /// The keys and buttons the window got since the last call.
    fn window(&mut self) -> Vec<(u32, bool)> {
        self.fixture.roundtrip(&mut self.app).expect("settled");
        let key = |event| match event {
            SeatEvent::Key { key, pressed } => Some((key, pressed)),
            SeatEvent::Button { button, pressed } => Some((button, pressed)),
            _ => None,
        };
        let events = self.app.take_seat_events();
        events.into_iter().filter_map(key).collect()
    }

    fn told(&mut self) -> Vec<CaptureNotice> {
        self.notices.captures()
    }

    /// The pointer goes to the right edge at row 100, and `by` over it.
    fn cross(&mut self, by: f64) {
        self.fixture.pointer_at(f64::from(self.size.0) - 5.0, 100.0);
        self.fixture.pointer_by(5.0 + by, 0.0);
    }

    fn captured(&self) -> bool {
        self.fixture.state().captures_input()
    }

    fn activated(&self, activation: u32, by: f64) -> CaptureNotice {
        CaptureNotice::Activated {
            id: ID,
            barrier: 1,
            activation,
            cursor: (f64::from(self.size.0) + by, 100.0),
        }
    }
}

/// Session 1's program connects.
fn connect(fixture: &mut Fixture) -> (EiClient, EiConnectionId) {
    let (answer, reply) = Reply::channel();
    let connect = CaptureRequest::ConnectToEis(ID, answer);
    fixture.state_mut().input_capture(connect);
    let client = EiClient::receiver(reply.wait_blocking(LONG).expect("a socket"));
    (client, fixture.state_mut().take_ei_watches().remove(0).0)
}

fn deactivated(activation: u32) -> CaptureNotice {
    let id = ID;
    CaptureNotice::Deactivated { id, activation }
}

/// What a program is told of a capture whose client went.
fn closed(activation: u32) -> [CaptureNotice; 2] {
    [deactivated(activation), CaptureNotice::Closed(ID)]
}

/// What a program is told of a capture that ended and is off.
fn ended(activation: u32) -> [CaptureNotice; 2] {
    [deactivated(activation), CaptureNotice::Disabled(ID)]
}

/// What the user does after the crossing is the program's alone, and what was down on the
/// desktop goes up there.
#[test]
fn a_crossing_takes_the_input_with_it() {
    let mut desk = Desk::new();
    desk.fixture.key(KEY_A, true);
    assert_eq!(desk.window(), [(KEY_A, true)]);
    desk.cross(3.0);
    assert!(desk.captured());
    let activated = desk.activated(1, 3.0);
    assert_eq!(desk.told(), [activated]);
    assert_eq!(desk.window(), [(KEY_A, false)]);
    let at = desk.fixture.state().pointer_location();
    assert!(at.x() < f64::from(desk.size.0) && at.x() > f64::from(desk.size.0) - 1.0);

    desk.fixture.key(KEY_A, false);
    desk.fixture.pointer_by(-2.0, 7.0);
    desk.fixture.key(KEY_B, true);
    desk.fixture.key(KEY_B, false);
    desk.fixture.button(BTN_LEFT, true);
    desk.fixture.button(BTN_LEFT, false);
    // The pointer and the keyboard start each on its own.
    let received = desk.received();
    assert_eq!(received[..2], [Received::Start(1), Received::Start(1)]);
    assert_eq!(
        received[2..],
        [
            Received::Motion(-2.0, 7.0),
            Received::Key(KEY_B, true),
            Received::Key(KEY_B, false),
            Received::Button(BTN_LEFT, true),
            Received::Button(BTN_LEFT, false),
        ]
    );
    assert_eq!(desk.window(), []);
    assert_eq!(desk.fixture.state().pointer_location(), at, "it stays");
    // Nor does a binding take any of it.
    desk.fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    let received = desk.received();
    assert!(received.contains(&Received::Key(KEY_Q, true)));
    assert_eq!(desk.window(), []);
    assert!(!desk.app.close_requested(desk.window));
}

/// The program gives the input back, and says where the pointer comes back: it is not told
/// again, what is down goes up on its side, and the next crossing captures anew.
#[test]
fn a_released_capture_gives_the_input_back() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.fixture.key(KEY_B, true);
    desk.received();
    desk.told();
    desk.ask(CaptureRequest::Release(ID, Some((300.0, 200.0))));
    assert!(!desk.captured());
    let received = desk.received();
    assert_eq!(
        received,
        [Received::Key(KEY_B, false), Received::Stop, Received::Stop]
    );
    assert_eq!(desk.told(), []);
    let at = desk.fixture.state().pointer_location();
    assert_eq!(at, Point::new(300.0, 200.0));
    // It is the user's pointer that came back: nothing drags behind it.
    desk.fixture.pointer_by(1.0, 1.0);
    let at = desk.fixture.state().pointer_location();
    assert_eq!(at, Point::new(301.0, 201.0));

    desk.fixture.key(KEY_B, false);
    desk.fixture.key_combo(&[KEY_A]);
    assert_eq!(desk.window(), [(KEY_A, true), (KEY_A, false)]);
    desk.cross(2.0);
    let activated = desk.activated(2, 2.0);
    assert_eq!(desk.told(), [activated]);
    desk.ask(CaptureRequest::Disable(ID));
    assert!(!desk.captured());
    assert_eq!(desk.told(), []);
    desk.cross(2.0);
    assert!(!desk.captured(), "it is disabled");
}

/// Mod+Shift+F12 always gives the input back, and no capture starts until the program
/// enables it again. The program sees no F12, and the window none of it.
#[test]
fn the_user_takes_the_input_back() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.told();
    desk.fixture
        .key_combo(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_F12]);
    assert!(!desk.captured());
    assert_eq!(desk.told(), ended(1));
    let received = desk.received();
    assert!(!received.contains(&Received::Key(KEY_F12, true)));
    let left = |key| received.contains(&Received::Key(key, false));
    assert!(left(KEY_LEFTMETA) && left(KEY_LEFTSHIFT), "{received:?}");
    assert_eq!(desk.window(), []);
    desk.cross(1.0);
    assert!(!desk.captured());
    desk.ask(CaptureRequest::Enable(ID));
    desk.cross(1.0);
    assert!(desk.captured());
}

/// The modifiers of the way back count from wherever they went down: before the capture, or
/// in one that its program ended and began again.
#[test]
fn the_way_back_counts_keys_held_from_before() {
    let mut desk = Desk::new();
    desk.fixture.key(KEY_LEFTMETA, true);
    desk.cross(1.0);
    assert!(desk.captured());
    desk.fixture.key(KEY_LEFTSHIFT, true);
    desk.ask(CaptureRequest::Release(ID, None));
    assert!(!desk.captured());
    desk.fixture.pointer_by(5.0, 0.0);
    assert!(desk.captured(), "the pointer is at the edge still");
    desk.fixture.key(KEY_F12, true);
    assert!(!desk.captured());
    for key in [KEY_F12, KEY_LEFTSHIFT, KEY_LEFTMETA] {
        desk.fixture.key(key, false);
    }
    desk.window();
    desk.fixture.key_combo(&[KEY_A]);
    assert_eq!(desk.window(), [(KEY_A, true), (KEY_A, false)]);

    let mut desk = Desk::new();
    desk.fixture.key(KEY_LEFTCTRL, true);
    desk.fixture.key(KEY_LEFTALT, true);
    desk.cross(1.0);
    desk.fixture.key(KEY_F3, true);
    assert_eq!(desk.fixture.backend().vt_switches, [3]);
}

/// They count after the end as well, when no client sees them: Ctrl+Alt+F3 switches the VT,
/// and one more F12 of the way back is no window's.
#[test]
fn the_ways_out_count_keys_held_over_the_end() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.fixture.key(KEY_LEFTCTRL, true);
    desk.fixture.key(KEY_LEFTALT, true);
    desk.client = None;
    desk.pump();
    assert!(!desk.captured());
    desk.fixture.key(KEY_F3, true);
    assert_eq!(desk.fixture.backend().vt_switches, [3]);

    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.fixture.key(KEY_LEFTMETA, true);
    desk.fixture.key(KEY_LEFTSHIFT, true);
    for _ in 0..2 {
        desk.fixture.key(KEY_F12, true);
        desk.fixture.key(KEY_F12, false);
        assert!(!desk.captured());
    }
    desk.fixture.key(KEY_LEFTSHIFT, false);
    desk.fixture.key(KEY_LEFTMETA, false);
    assert_eq!(desk.window(), []);
    desk.fixture.key_combo(&[KEY_A]);
    assert_eq!(desk.window(), [(KEY_A, true), (KEY_A, false)]);
}

/// Ctrl+Alt+F3 switches the VT out of a capture; the other emergency combinations are the
/// program's.
#[test]
fn a_vt_switch_ends_the_capture() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.told();
    desk.fixture.key_combo(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F3]);
    assert_eq!(desk.fixture.backend().vt_switches, [3]);
    assert_eq!(desk.told(), [deactivated(1)]);
    assert!(!desk.captured());
    assert_eq!(desk.window(), []);
}

/// The lock, the VT's leave and the machine's sleep end the capture at once, and the next
/// crossing after them captures again.
#[test]
fn what_needs_the_desktop_ends_the_capture() {
    type Interrupts = fn(&mut Fixture);
    let interrupts: [Interrupts; 2] = [
        |f| f.state_mut().session_pausing(),
        |f| f.inject(InputEvent::KeyboardReset { held: Vec::new() }),
    ];
    let mut desk = Desk::new();
    for (n, interrupt) in (1..).zip(interrupts) {
        desk.cross(1.0);
        assert!(desk.captured(), "{n}");
        desk.told();
        interrupt(&mut desk.fixture);
        assert_eq!(desk.told(), [deactivated(n)]);
    }
    desk.cross(1.0);
    desk.told();
    let delay = SleepDelay::empty();
    desk.fixture.state_mut().prepare_for_sleep(delay);
    assert_eq!(desk.told(), [deactivated(3)]);
    desk.cross(1.0);
    assert!(!desk.captured(), "the machine goes down");
    desk.fixture.state_mut().resumed_from_sleep();
    desk.cross(1.0);
    desk.told();
    let mut locker = desk.fixture.connect().unwrap();
    locker.lock_session().unwrap();
    desk.fixture.roundtrip(&mut locker).unwrap();
    assert_eq!(desk.told(), [deactivated(4)]);
    desk.cross(1.0);
    assert!(!desk.captured(), "nothing leaves the lock");
}

/// A change of the outputs drops the barriers with the capture; the old zones' number is no
/// good any more.
#[test]
fn a_change_of_the_outputs_drops_the_barriers() {
    let mut desk = Desk::new();
    let old = desk.zones();
    let (width, height) = desk.size;
    let zone = Zone {
        x: 0,
        y: 0,
        width: width.unsigned_abs(),
        height: height.unsigned_abs(),
    };
    assert_eq!(old.zones, [zone]);
    desk.cross(1.0);
    desk.told();
    let id = desk.fixture.output_id();
    let frame = desk.fixture.state().output_frame(id).unwrap();
    let turned = koke_geom::OutputFrame::new(
        frame.origin(),
        frame.mode_size(),
        frame.scale(),
        koke_geom::Transform::_90,
    )
    .unwrap();
    desk.fixture.change_output(turned);
    desk.pump();
    assert!(!desk.captured());
    assert_eq!(
        desk.told(),
        [
            deactivated(1),
            CaptureNotice::Disabled(ID),
            CaptureNotice::ZonesChanged(ID)
        ]
    );
    let new = desk.zones();
    assert!(new.serial > old.serial);
    let edge = (0, 0, 0, 9);
    assert_eq!(
        desk.barrier_of(old.serial, edge),
        Err(BarrierRefusal::OldZones)
    );
    assert_eq!(desk.barrier_of(new.serial, edge), Ok(2));
    let inside = (5, 0, 5, 9);
    assert_eq!(
        desk.barrier_of(new.serial, inside),
        Err(BarrierRefusal::Misplaced)
    );
}

/// The program's end closes its session and gives the input back, and so does one that takes
/// nothing in: it can make no other connection through the portal.
#[test]
fn a_program_that_goes_or_stalls_loses_the_input() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.told();
    desk.client = None;
    desk.pump();
    assert!(!desk.captured());
    assert_eq!(desk.told(), closed(1));
    let census = desk.fixture.census();
    assert_eq!(census.count(EI_CONNECTIONS), 0);
    assert_eq!(census.count(INPUT_CAPTURES), 0);

    // Between captures as well, and one the loop cannot watch is as one that went.
    let mut desk = Desk::new();
    desk.client = None;
    desk.pump();
    assert_eq!(desk.told(), [CaptureNotice::Closed(ID)]);
    let mut desk = Desk::new();
    desk.fixture.state_mut().lose_ei(desk.connection);
    assert_eq!(desk.told(), [CaptureNotice::Closed(ID)]);

    // One that gives its devices back receives nothing any more.
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.told();
    let client = desk.client.as_mut().unwrap();
    client.close(DeviceCapability::Pointer);
    client.close(DeviceCapability::Keyboard);
    desk.pump();
    assert!(!desk.captured());
    assert_eq!(desk.told(), ended(1));
    // It can ask for them again.
    let client = desk.client.as_ref().unwrap();
    client.request_device(DeviceCapability::Pointer.into());
    desk.pump();
    desk.ask(CaptureRequest::Enable(ID));
    desk.cross(1.0);
    assert!(desk.captured());

    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.told();
    assert_eq!(desk.fixture.state().input_deadline(), None);
    for _ in 0..100_000 {
        desk.fixture.pointer_by(1.0, 0.0);
        if desk.fixture.state().capture_client_deadline().is_some() {
            break;
        }
    }
    let state: &mut State = desk.fixture.state_mut();
    assert!(state.input_deadline().is_some(), "its socket is full");
    let now = koke_time::Clock::now(&state.clock);
    state.follow_input_captures(now);
    assert!(desk.captured(), "for a moment");
    let state = desk.fixture.state_mut();
    state.follow_input_captures(now.checked_add(PATIENCE * 2).unwrap());
    assert!(!desk.captured());
    assert_eq!(desk.told(), closed(1));
    assert!(desk.fixture.state().capture_client_deadline().is_none());
}

/// A barrier whose caller waits for its number no more does not stand: nobody could take it
/// away.
#[test]
fn a_barrier_nobody_hears_of_does_not_stand() {
    let mut desk = Desk::on(Fixture::new().unwrap(), |_| Vec::new());
    let serial = desk.zones().serial;
    let (width, height) = desk.size;
    let line = (width, 0, width, height - 1);
    let (answer, reply) = Reply::channel();
    drop(reply);
    desk.ask(CaptureRequest::AddBarrier {
        id: ID,
        serial,
        line,
        answer,
    });
    desk.cross(1.0);
    assert!(!desk.captured());
    desk.barrier(line).expect("a barrier");
    desk.cross(1.0);
    assert!(desk.captured());
}

/// A connection whose caller waited no more is none: the session goes on, and may have
/// another.
#[test]
fn a_connection_nobody_waits_for_is_none() {
    let mut fixture = Fixture::new().unwrap();
    let open = CaptureRequest::Open(ID, DeviceKinds::ALL);
    fixture.state_mut().input_capture(open);
    let (answer, reply) = Reply::channel();
    drop(reply);
    let connect_it = CaptureRequest::ConnectToEis(ID, answer);
    fixture.state_mut().input_capture(connect_it);
    assert_eq!(fixture.census().count(EI_CONNECTIONS), 0);
    for (id, _) in fixture.state_mut().take_ei_watches() {
        assert!(!fixture.state_mut().dispatch_ei(id));
    }
    connect(&mut fixture);
    assert_eq!(fixture.census().count(INPUT_CAPTURES), 1);
}

/// However a capture ends but by the loss of its client, what the user held in it goes up
/// there.
#[test]
fn every_end_lets_go_at_the_client() {
    type End = fn(&mut Desk);
    let ends: [(&str, End); 11] = [
        ("released", |d| d.ask(CaptureRequest::Release(ID, None))),
        ("disabled", |d| d.ask(CaptureRequest::Disable(ID))),
        ("cleared", |d| d.ask(CaptureRequest::ClearBarriers(ID))),
        ("closed", |d| d.ask(CaptureRequest::Close(ID))),
        ("nobody asks", |d| {
            d.fixture.state_mut().end_portal_sessions()
        }),
        ("taken back", |d| {
            d.fixture.key_combo(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_F12]);
        }),
        ("the VT", |d| d.fixture.state_mut().session_pausing()),
        ("the lock", |d| {
            let mut locker = d.fixture.connect().unwrap();
            locker.lock_session().unwrap();
            d.fixture.roundtrip(&mut locker).unwrap();
        }),
        ("the sleep", |d| {
            let state = d.fixture.state_mut();
            let _ = state.prepare_for_sleep(SleepDelay::empty());
        }),
        ("the outputs", |d| {
            let id = d.fixture.output_id();
            let frame = d.fixture.state().output_frame(id).unwrap();
            let turned = koke_geom::OutputFrame::new(
                frame.origin(),
                frame.mode_size(),
                frame.scale(),
                koke_geom::Transform::_90,
            );
            d.fixture.change_output(turned.unwrap());
        }),
        ("the keymap", |d| {
            let keyboard = KeyboardConfig {
                layout: "jp".into(),
                ..KeyboardConfig::default()
            };
            d.fixture.state_mut().set_xkb(&keyboard).unwrap();
        }),
    ];
    for (name, end) in ends {
        let mut desk = Desk::new();
        desk.cross(1.0);
        desk.fixture.key(KEY_B, true);
        desk.fixture.button(BTN_LEFT, true);
        let received = desk.received();
        assert!(received.contains(&Received::Key(KEY_B, true)), "{name}");
        end(&mut desk);
        let received = desk.received();
        assert!(!desk.captured(), "{name}");
        for up in [
            Received::Key(KEY_B, false),
            Received::Button(BTN_LEFT, false),
        ] {
            assert!(received.contains(&up), "{name}: {received:?}");
        }
        assert_eq!(received.last(), Some(&Received::Stop), "{name}");
        desk.fixture.key(KEY_B, false);
        desk.fixture.button(BTN_LEFT, false);
        assert_eq!(desk.window(), [], "{name}");
    }
}

/// What is somebody's holds a capture back: an agent's window, an answer of the policy that
/// is awaited, the overview, a gesture, a menu, a pointer constraint, a window that is moved.
#[test]
fn a_pointer_that_is_taken_starts_no_capture() {
    type Take = fn(&mut Desk);
    let takes: [(&str, Take); 7] = [
        ("an agent", |d| {
            let output = d.fixture.output_id();
            let state = d.fixture.state_mut();
            let peer = state.agent_connect(80).unwrap();
            let window = state.windows().focus().unwrap();
            state.agent_propose(peer, Scope::Window(window)).unwrap();
            assert!(!state.agent_panels(output).is_empty());
            state.agent_submitted(output, FrameId(1));
            state.agent_shown(output, FrameId(1));
            state.agent_decide(state.agent_revision(), Decision::Allow);
            assert!(state.agent_blocked(window));
        }),
        ("the policy", |d| {
            d.fixture.state_mut().policy.pretend_awaiting();
        }),
        ("the overview", |d| {
            let output = d.fixture.output_id();
            let state = d.fixture.state_mut();
            state.open_overview(Mode::Expo, output, None);
        }),
        ("a gesture", |d| {
            let (fingers, time_us) = (3, 1);
            let begin = GestureEvent::SwipeBegin { fingers, time_us };
            d.fixture.inject(InputEvent::Gesture(begin));
        }),
        ("a menu", |d| {
            d.fixture.click(10.0, 10.0);
            d.window();
            let parent = PopupParent::Toplevel(d.window);
            let spec = PopupSpec::at((8, 8), (20, 20));
            let menu = d.app.create_popup(parent, spec).unwrap();
            d.app.grab_popup(menu).unwrap();
            d.app.commit_popup(menu).unwrap();
            d.window();
        }),
        ("a constraint", |d| {
            let lifetime = ConstraintLifetime::Persistent;
            d.app.lock_pointer(d.window, None, lifetime).unwrap();
            d.window();
        }),
        ("a move", |d| {
            d.fixture.key(KEY_LEFTMETA, true);
            d.fixture.button(BTN_LEFT, true);
            assert!(d.fixture.state().interactive.is_active());
        }),
    ];
    for (name, take) in takes {
        let mut desk = Desk::new();
        take(&mut desk);
        desk.cross(1.0);
        assert!(!desk.captured(), "{name}");
    }
}

/// A key another program holds down goes up at the start, as the user's own do.
#[test]
fn a_programs_key_goes_up_at_the_start() {
    let mut desk = Desk::new();
    let state = desk.fixture.state_mut();
    let sender = state.open_sender();
    let key = |pressed| SenderInput::Key {
        code: KEY_B,
        pressed,
    };
    state.sender_acts(sender, key(true));
    assert_eq!(desk.window(), [(KEY_B, true)]);
    desk.cross(1.0);
    assert!(desk.captured());
    assert_eq!(desk.window(), [(KEY_B, false)]);
    desk.ask(CaptureRequest::Release(ID, None));
    let state = desk.fixture.state_mut();
    state.sender_acts(sender, key(false));
    assert_eq!(desk.window(), []);
    let state = desk.fixture.state_mut();
    state.sender_acts(sender, key(true));
    assert_eq!(desk.window(), [(KEY_B, true)], "it types again");
}

/// A button that was down when the input came back is no free pointer yet.
#[test]
fn a_button_held_over_the_end_holds_the_next_capture_back() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.fixture.button(BTN_LEFT, true);
    desk.ask(CaptureRequest::Release(ID, None));
    desk.cross(1.0);
    assert!(!desk.captured());
    desk.fixture.button(BTN_LEFT, false);
    assert_eq!(desk.window(), []);
    desk.cross(1.0);
    assert!(desk.captured());
}

/// A program that asks for the buttons after the pointer gets them.
#[test]
fn devices_bound_one_after_the_other_have_it_all() {
    let mut desk = Desk::new();
    let client = desk.client.as_ref().unwrap();
    client.bind(DeviceCapability::Pointer.into());
    desk.pump();
    let client = desk.client.as_ref().unwrap();
    client.bind(DeviceCapability::Pointer | DeviceCapability::Button);
    desk.cross(1.0);
    desk.pump();
    desk.received();
    desk.fixture.button(BTN_LEFT, true);
    assert_eq!(desk.received(), [Received::Button(BTN_LEFT, true)]);
    // The device that goes lets go of what it holds.
    let client = desk.client.as_ref().unwrap();
    client.bind(DeviceCapability::Pointer | DeviceCapability::Button | DeviceCapability::Scroll);
    assert_eq!(
        desk.received(),
        [Received::Button(BTN_LEFT, false), Received::Start(1)]
    );
}

/// A scroll that goes on when the input comes back stops for the program.
#[test]
fn a_scroll_stops_with_the_capture() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.received();
    let frame = AxisFrame {
        source: AxisSource::Finger,
        value: [0.0, 4.0],
        v120: [0, 0],
        stop: [false, false],
        relative_direction: [AxisRelativeDirection::Identical; 2],
        time_us: 1,
    };
    desk.fixture.inject(InputEvent::PointerAxis(frame));
    assert_eq!(desk.received(), [Received::Scroll(0.0, 4.0)]);
    desk.ask(CaptureRequest::Release(ID, None));
    let received = desk.received();
    assert_eq!(received[0], Received::ScrollStop(false, true));
}

/// A barrier is crossed where the pointer ends beside it: not along another output's edge,
/// and not on a way that ends on another output.
#[test]
fn a_barrier_of_one_output_is_no_other_ones() {
    let output = |width, height| OutputSpec {
        mode: (width, height),
        scale: 120,
    };
    let outputs = Fixture::with_outputs(&[output(800, 600), output(1200, 800)]).unwrap();
    // The second one's bottom, and its left edge below the first one.
    let mut desk = Desk::on(outputs, |_| {
        vec![(800, 800, 1999, 800), (800, 600, 800, 799)]
    });
    let mut push = |from: (f64, f64), by: (f64, f64)| {
        desk.fixture.pointer_at(from.0, from.1);
        desk.fixture.pointer_by(by.0, by.1);
        let captured = desk.captured();
        desk.ask(CaptureRequest::Release(ID, None));
        captured
    };
    assert!(!push((400.0, 599.0), (0.0, 300.0)));
    assert!(!push((805.0, 610.0), (-15.0, -8.0)));
    assert!(push((805.0, 700.0), (-20.0, 0.0)));
    assert!(push((900.0, 799.0), (0.0, 5.0)));
}

/// A change of the keymap ends the capture, whose keys would be other ones; the next has the
/// new one.
#[test]
fn a_new_keymap_ends_the_capture() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.told();
    let keyboard = KeyboardConfig {
        layout: "jp".into(),
        ..KeyboardConfig::default()
    };
    desk.fixture.state_mut().set_xkb(&keyboard).unwrap();
    desk.pump();
    assert_eq!(desk.told(), [deactivated(1)]);
    desk.cross(1.0);
    assert!(desk.captured());
}

/// No capture starts without a client that listens, before it is enabled, over the edge
/// beside the barrier, with a button down, by a program's pointer, or once it is closed.
#[test]
fn a_capture_starts_by_the_users_own_free_pointer_alone() {
    let mut desk = Desk::new();
    let (width, height) = desk.size;
    desk.fixture.pointer_at(5.0, 100.0);
    desk.fixture.pointer_by(-20.0, 0.0);
    assert!(!desk.captured(), "no barrier there");

    desk.fixture.pointer_at(f64::from(width) - 5.0, 100.0);
    desk.fixture.button(BTN_LEFT, true);
    desk.fixture.pointer_by(20.0, 0.0);
    assert!(!desk.captured(), "a button is down");
    desk.fixture.button(BTN_LEFT, false);

    let state = desk.fixture.state_mut();
    let sender = state.open_sender();
    let (dx, dy) = (500.0, 0.0);
    state.sender_acts(sender, SenderInput::Motion { dx, dy });
    assert!(!desk.captured(), "it is a program's");

    // While captured, what a program injects reaches neither side.
    desk.window();
    desk.cross(1.0);
    desk.received();
    let state = desk.fixture.state_mut();
    let (code, pressed) = (KEY_B, true);
    let keysym = 0x0100_3042;
    for input in [
        SenderInput::Key { code, pressed },
        SenderInput::Keysym { keysym, pressed },
        SenderInput::Motion { dx: 1.0, dy },
        SenderInput::Button {
            code: BTN_LEFT,
            pressed,
        },
    ] {
        state.sender_acts(sender, input);
    }
    assert_eq!(desk.received(), []);
    assert_eq!(desk.window(), []);

    desk.ask(CaptureRequest::ClearBarriers(ID));
    assert!(!desk.captured());
    desk.ask(CaptureRequest::Enable(ID));
    desk.cross(1.0);
    assert!(!desk.captured(), "it has no barrier");
    assert_eq!(desk.barrier((width, 0, width, height - 1)), Ok(2));
    desk.cross(1.0);
    assert!(desk.captured());
    desk.ask(CaptureRequest::Close(ID));
    assert!(!desk.captured());
    let census = desk.fixture.census();
    assert_eq!(census.count(INPUT_CAPTURES), 0);
    assert_eq!(census.count(EI_CONNECTIONS), 0);

    let mut desk = Desk::new();
    desk.client.as_ref().unwrap().bind(Default::default());
    desk.pump();
    desk.cross(1.0);
    assert!(!desk.captured(), "nobody listens");
}

/// The program hears of the modifiers its keys make; the desktop's stay as they were.
#[test]
fn the_captured_keys_have_modifiers_of_their_own() {
    let mut desk = Desk::new();
    desk.cross(1.0);
    desk.received();
    desk.fixture.key(KEY_LEFTSHIFT, true);
    desk.pump();
    let events = desk.client.as_mut().unwrap().take_events();
    let modifiers = events.iter().find_map(|event| match event {
        EiEvent::KeyboardModifiers(m) => Some(m.depressed),
        _ => None,
    });
    assert_eq!(modifiers, Some(1), "{events:?}");
    let seat = desk.fixture.state().seat.keyboard.modifier_state();
    assert!(!seat.shift);
}
