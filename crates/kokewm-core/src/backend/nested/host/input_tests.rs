// SPDX-License-Identifier: GPL-3.0-or-later
//! The host seat's input against the fake host (m2-plan A9): what reaches kokeWM as
//! `InputEvent`s, and the shortcuts inhibitor that decides the Mod key.

use koke_geom::{OutputLogical, Point, Scale120, Size};
use smithay::input::keyboard::Keycode;

use super::{HostConnection, WaylandHostWindow};
use crate::backend::nested::NestedWindowConfig;
use crate::backend::nested::geometry::HostGeometry;
use crate::backend::nested::host_input::PointerSpace;
use crate::input::binding::ModKey;
use crate::input::{AxisFrame, AxisSource, InputEvent, KeySource, OutputId};
use crate::testkit::fake_wl_host::{
    FakeHostConfig, FakeWaylandHost, HostCursorRequest, HostScript,
};

const KEY_LEFTCTRL: u32 = 29;
const KEY_A: u32 = 30;
const BTN_LEFT: u32 = 272;
const OUTPUT: OutputId = OutputId(7);

/// kokeWM's window on the fake host, with the pointer space the app would set: the host
/// window is 1280x720 at 1.5 (a 1920x1080 buffer) and kokeWM's output is at 1.0, so a
/// window position is 1.5 times as far on the output.
struct Seat {
    host: FakeWaylandHost,
    conn: HostConnection,
    window: Option<WaylandHostWindow>,
}

impl Seat {
    fn start() -> Self {
        Self::start_with(FakeHostConfig::default())
    }

    fn start_with(config: FakeHostConfig) -> Self {
        let (host, stream) = FakeWaylandHost::spawn_with(config);
        let mut conn = HostConnection::from_stream(stream).expect("the fake host");
        let window = conn
            .open_window(&NestedWindowConfig {
                title: "kokeWM nested".into(),
                app_id: "kokewm-nested".into(),
                initial: Size::new(1280, 720).expect("a valid size"),
                request_ssd: true,
            })
            .expect("the window opens");
        conn.roundtrip().expect("roundtrip");
        let geometry = HostGeometry::derive(
            Size::<i32, OutputLogical>::new(1280, 720).expect("a valid size"),
            Scale120::from_wire(180).expect("a valid scale"),
            8192,
        )
        .expect("a geometry");
        conn.state
            .set_pointer_space(PointerSpace::new(OUTPUT, &geometry, Scale120::ONE));
        Self {
            host,
            conn,
            window: Some(window),
        }
    }

    /// Plays `steps` on the host and returns the input they made.
    fn play(&mut self, steps: impl IntoIterator<Item = HostScript>) -> Vec<InputEvent> {
        for step in steps {
            self.host.script(step);
        }
        self.conn.roundtrip().expect("roundtrip");
        self.conn.state.drain_input().collect()
    }

    /// How often the client sent `request` so far.
    fn count(&self, request: &str) -> usize {
        self.host
            .requests()
            .iter()
            .filter(|r| *r == request)
            .count()
    }
}

/// The xkb keycode of the evdev code `key`.
fn code(key: u32) -> Keycode {
    Keycode::new(key + 8)
}

fn at(x: f64, y: f64) -> Point<f64, OutputLogical> {
    Point::new(x, y)
}

#[test]
fn enter_delivers_the_held_keys_and_leave_releases_them() {
    let mut s = Seat::start();

    assert_eq!(
        s.play([HostScript::KeyboardEnter(vec![KEY_LEFTCTRL, KEY_A])]),
        [InputEvent::KeyboardReset {
            held: vec![code(KEY_LEFTCTRL), code(KEY_A)]
        }]
    );
    assert_eq!(
        s.play([HostScript::KeyboardLeave]),
        [InputEvent::KeyboardReset { held: vec![] }]
    );
}

#[test]
fn keys_keep_their_evdev_codes_and_the_host_keymap_is_not_used() {
    let mut s = Seat::start();
    s.play([HostScript::KeyboardEnter(vec![])]);

    let events = s.play([
        HostScript::Key {
            time: 1234,
            key: KEY_A,
            pressed: true,
        },
        HostScript::Key {
            time: 1240,
            key: KEY_A,
            pressed: false,
        },
    ]);

    let key = |pressed, time_us| InputEvent::Key {
        code: code(KEY_A),
        pressed,
        time_us,
        source: KeySource::Physical,
    };
    assert_eq!(events, [key(true, 1_234_000), key(false, 1_240_000)]);
}

/// sway sends `leave` twice for the same surface when a device goes, then lowers the
/// capability (m2-x1 finding 4).
#[test]
fn the_double_leave_of_a_removed_device_is_harmless() {
    let mut s = Seat::start();
    s.play([
        HostScript::KeyboardEnter(vec![KEY_A]),
        HostScript::PointerEnter { x: 1.0, y: 2.0 },
    ]);

    let keyboard_gone = s.play([
        HostScript::KeyboardLeave,
        HostScript::KeyboardLeave,
        HostScript::SeatCapabilities {
            pointer: true,
            keyboard: false,
        },
    ]);
    let pointer_gone = s.play([
        HostScript::PointerLeave,
        HostScript::PointerLeave,
        HostScript::SeatCapabilities {
            pointer: false,
            keyboard: false,
        },
    ]);

    assert_eq!(keyboard_gone, [InputEvent::KeyboardReset { held: vec![] }]);
    assert_eq!(pointer_gone, [InputEvent::PointerLeft]);
    assert_eq!(s.count("wl_keyboard.release"), 1);
    assert_eq!(s.count("wl_pointer.release"), 1);
}

#[test]
fn a_removed_device_leaves_even_without_a_leave_from_the_host() {
    let mut s = Seat::start();
    s.play([
        HostScript::KeyboardEnter(vec![KEY_A]),
        HostScript::PointerEnter { x: 1.0, y: 2.0 },
    ]);

    let events = s.play([HostScript::SeatCapabilities {
        pointer: false,
        keyboard: false,
    }]);

    assert_eq!(
        events,
        [
            InputEvent::PointerLeft,
            InputEvent::KeyboardReset { held: vec![] }
        ]
    );
    assert_eq!(s.count("wl_keyboard.release"), 1);
    assert_eq!(s.count("wl_pointer.release"), 1);
}

/// A host that removes its seat without a leave first (wlroots sends one; the protocol
/// does not ask for it): the window is left as when a device goes, and the devices and the
/// seat are released (B10-13). No other seat is bound.
#[test]
fn removing_the_host_seat_leaves_the_window_and_releases_it() {
    let mut s = Seat::start_with(FakeHostConfig {
        seat_version: Some(8),
        ..FakeHostConfig::default()
    });
    s.play([
        HostScript::KeyboardEnter(vec![]),
        HostScript::Key {
            time: 1,
            key: KEY_A,
            pressed: true,
        },
    ]);

    let events = s.play([HostScript::RemoveSeat]);
    let later = s.play([
        HostScript::Key {
            time: 2,
            key: KEY_A,
            pressed: false,
        },
        HostScript::SeatCapabilities {
            pointer: true,
            keyboard: true,
        },
    ]);

    assert_eq!(events, [InputEvent::KeyboardReset { held: vec![] }]);
    assert_eq!(later, [], "nothing comes from a removed seat");
    assert_eq!(s.count("wl_keyboard.release"), 1);
    assert_eq!(s.count("wl_pointer.release"), 1);
    assert_eq!(s.count("wl_seat.release"), 1);
    assert_eq!(s.count("wl_seat.get_keyboard"), 1);
}

/// A device that appears while kokeWM's window has the focus (m2-x1 finding 3): sway
/// sends `enter` as soon as kokeWM asks for the device.
#[test]
fn a_keyboard_that_comes_late_works() {
    let mut s = Seat::start_with(FakeHostConfig {
        seat_keyboard: false,
        ..FakeHostConfig::default()
    });
    assert_eq!(s.count("wl_seat.get_keyboard"), 0);
    assert_eq!(
        s.play([HostScript::KeyboardEnter(vec![KEY_LEFTCTRL])]),
        [],
        "no keyboard yet"
    );

    let arrived = s.play([HostScript::SeatCapabilities {
        pointer: true,
        keyboard: true,
    }]);
    let typed = s.play([HostScript::Key {
        time: 5,
        key: KEY_A,
        pressed: true,
    }]);

    assert_eq!(s.count("wl_seat.get_keyboard"), 1);
    assert_eq!(
        arrived,
        [InputEvent::KeyboardReset {
            held: vec![code(KEY_LEFTCTRL)]
        }]
    );
    assert_eq!(
        typed,
        [InputEvent::Key {
            code: code(KEY_A),
            pressed: true,
            time_us: 5_000,
            source: KeySource::Physical,
        }]
    );
}

#[test]
fn motion_and_buttons_reach_the_outputs_logical_space() {
    let mut s = Seat::start();

    let events = s.play([
        HostScript::PointerEnter { x: 10.0, y: 20.0 },
        HostScript::Motion {
            time: 5,
            x: 100.5,
            y: 200.25,
        },
        HostScript::Button {
            time: 6,
            button: BTN_LEFT,
            pressed: true,
        },
        HostScript::Button {
            time: 7,
            button: BTN_LEFT,
            pressed: false,
        },
        HostScript::PointerLeave,
    ]);

    assert_eq!(
        events,
        [
            InputEvent::PointerMotionAbsolute {
                output: OUTPUT,
                at: at(15.0, 30.0),
                time_us: 0,
            },
            InputEvent::PointerMotionAbsolute {
                output: OUTPUT,
                at: at(150.75, 300.375),
                time_us: 5_000,
            },
            InputEvent::PointerButton {
                button: BTN_LEFT,
                pressed: true,
                time_us: 6_000,
            },
            InputEvent::PointerButton {
                button: BTN_LEFT,
                pressed: false,
                time_us: 7_000,
            },
            InputEvent::PointerLeft,
        ]
    );
}

/// The wheel of sway's virtual pointer (m2-x1 finding 5): 15 per detent, and 120 per
/// detent from `axis_value120` (v8) or `axis_discrete` (v5 to v7).
fn wheel(seat_version: u32) -> Vec<InputEvent> {
    let mut s = Seat::start_with(FakeHostConfig {
        seat_version: Some(seat_version),
        ..FakeHostConfig::default()
    });
    s.play([HostScript::PointerEnter { x: 0.0, y: 0.0 }]);
    s.play([HostScript::Wheel {
        time: 9,
        horizontal: -1,
        vertical: 2,
    }])
}

const WHEEL_FRAME: AxisFrame = AxisFrame {
    source: AxisSource::Wheel,
    value: [-15.0, 30.0],
    v120: [-120, 240],
    stop: [false, false],
    time_us: 9_000,
};

#[test]
fn the_seat_is_bound_at_v8_and_a_wheel_comes_with_value120() {
    let s = Seat::start();
    assert_eq!(s.host.seat_version(), Some(8), "the fake seat offers v9");

    assert_eq!(wheel(9), [InputEvent::PointerAxis(WHEEL_FRAME)]);
}

#[test]
fn before_v8_a_wheel_comes_with_discrete_steps() {
    assert_eq!(wheel(7), [InputEvent::PointerAxis(WHEEL_FRAME)]);
}

/// Before v5 there are no frames, sources or steps: each axis is a scroll of its own.
#[test]
fn before_v5_each_axis_is_a_continuous_scroll() {
    let continuous = |value: [f64; 2]| AxisFrame {
        source: AxisSource::Continuous,
        value,
        v120: [0, 0],
        stop: [false, false],
        time_us: 9_000,
    };
    assert_eq!(
        wheel(4),
        [
            InputEvent::PointerAxis(continuous([-15.0, 0.0])),
            InputEvent::PointerAxis(continuous([0.0, 30.0])),
        ]
    );
}

#[test]
fn mod_is_super_when_the_host_can_inhibit_its_shortcuts() {
    let mut s = Seat::start();

    assert_eq!(s.conn.caps().mod_key, ModKey::Super);
    assert_eq!(
        s.count("zwp_keyboard_shortcuts_inhibit_manager_v1.inhibit_shortcuts"),
        1
    );

    drop(s.window.take());
    s.conn.roundtrip().expect("roundtrip");
    assert_eq!(
        s.count("zwp_keyboard_shortcuts_inhibitor_v1.destroy"),
        1,
        "closing the window drops the inhibitor"
    );
}

#[test]
fn mod_is_alt_when_the_host_cannot_inhibit_its_shortcuts() {
    for config in [
        FakeHostConfig {
            shortcuts_inhibit: false,
            ..FakeHostConfig::default()
        },
        FakeHostConfig {
            seat_version: None,
            ..FakeHostConfig::default()
        },
    ] {
        let s = Seat::start_with(config.clone());

        assert_eq!(s.conn.caps().mod_key, ModKey::Alt, "{config:?}");
        assert_eq!(
            s.count("zwp_keyboard_shortcuts_inhibit_manager_v1.inhibit_shortcuts"),
            0,
            "{config:?}"
        );
    }
}

/// kokeWM draws its own cursor (m2-plan 4.10): at every `enter`, the host's cursor is hidden
/// over the window, with that enter's serial (the host ignores any other).
#[test]
fn the_hosts_cursor_is_hidden_at_every_enter() {
    let mut s = Seat::start();
    s.play([HostScript::PointerEnter { x: 1.0, y: 2.0 }]);
    let hidden = HostCursorRequest {
        at_enter: true,
        hidden: true,
    };
    assert_eq!(s.host.cursor_requests(), [hidden]);

    s.play([
        HostScript::PointerLeave,
        HostScript::PointerEnter { x: 3.0, y: 4.0 },
    ]);

    assert_eq!(s.host.cursor_requests(), [hidden, hidden]);
}

/// The host's relative motions (sway sends them before the motion) reach kokeWM, spread
/// like positions (1.5 times as far), while the pointer is on the window; the relative
/// pointer goes with the host's pointer.
#[test]
fn the_hosts_relative_motions_reach_kokewm_with_its_pointer() {
    let mut s = Seat::start();
    s.play([HostScript::PointerEnter { x: 10.0, y: 10.0 }]);
    assert_eq!(
        s.count("zwp_relative_pointer_manager_v1.get_relative_pointer"),
        1
    );

    let events = s.play([HostScript::RelativeMotion {
        time_us: 7_000_001,
        dx: 2.0,
        dy: -4.0,
        dx_unaccel: 1.0,
        dy_unaccel: -2.0,
    }]);
    assert_eq!(
        events,
        [InputEvent::PointerRelative {
            delta: Point::new(3.0, -6.0),
            unaccel: Point::new(1.5, -3.0),
            time_us: 7_000_001,
        }]
    );

    s.play([HostScript::SeatCapabilities {
        pointer: false,
        keyboard: true,
    }]);
    assert_eq!(s.count("zwp_relative_pointer_v1.destroy"), 1);
}

#[test]
fn a_host_without_relative_pointers_still_moves_the_pointer() {
    let mut s = Seat::start_with(FakeHostConfig {
        relative_pointer: false,
        ..FakeHostConfig::default()
    });
    let events = s.play([
        HostScript::PointerEnter { x: 0.0, y: 0.0 },
        HostScript::Motion {
            time: 3,
            x: 10.0,
            y: 20.0,
        },
    ]);
    assert_eq!(
        events.last(),
        Some(&InputEvent::PointerMotionAbsolute {
            output: OUTPUT,
            at: at(15.0, 30.0),
            time_us: 3_000,
        })
    );
    assert_eq!(
        s.count("zwp_relative_pointer_manager_v1.get_relative_pointer"),
        0
    );
}
