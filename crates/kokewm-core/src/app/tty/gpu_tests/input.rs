// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 B5: the TTY mode's input, as libinput's events reach it once translated (the tests
//! hand it kokeWM's own events: no real device is opened). The keys and buttons held at a
//! pause are released while the session is paused, and none is held after the activation;
//! the exit binding takes two presses; a held binding repeats on the input timer.

use std::time::Duration;

use koke_geom::Point;
use koke_gpu::testing::GpuSlot;
use smithay::input::keyboard::Keycode;

use super::Session;
use crate::app::cli::ValidationMode;
use crate::app::selfcheck::ExitStatus;
use crate::app::stop::Stop;
use crate::input::{InputEvent, KeySource};
use crate::testkit::client::{ClientSurface, SeatEvent, TestClient};
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_A, KEY_E, KEY_F2, KEY_F5, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
};
use crate::testkit::tty_journal::TtyEntry;

impl Session {
    /// Presses or releases the key of evdev code `key`, as a translated libinput event.
    fn key(&mut self, key: u32, pressed: bool) {
        self.app.on_input(InputEvent::Key {
            code: Keycode::new(key + 8),
            pressed,
            time_us: 1_000,
            source: KeySource::Physical,
        });
    }

    /// Presses `keys` in order, then releases them the other way round.
    fn key_combo(&mut self, keys: &[u32]) {
        for &key in keys {
            self.key(key, true);
        }
        for &key in keys.iter().rev() {
            self.key(key, false);
        }
    }

    /// The VTs the seat was asked for since the journal was last taken.
    fn vt_switches(&self) -> Vec<u32> {
        self.journal
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                TtyEntry::SwitchVt(vt) => Some(*vt),
                _ => None,
            })
            .collect()
    }

    /// A client with a mapped window that has the keyboard, its events taken.
    fn focused_client(&mut self) -> TestClient {
        let mut client = self.connect();
        let window = self.map_window(&mut client);
        self.until(&mut client, "the window has the keyboard", |_, c| {
            c.keyboard_focus() == Some(ClientSurface::Toplevel(window))
        });
        client.take_seat_events();
        client
    }
}

/// Ctrl+Alt+F2 switches the VT: Ctrl and Alt reached the client, and libinput's releases
/// never come while the session is paused. The pause releases them (the client sees it
/// while the session is paused); the releases libinput sends later are nothing; after the
/// activation no key is held and a key is a plain key.
#[test]
fn keys_held_at_a_pause_are_released_and_none_is_held_after_the_activation() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.focused_client();
    s.journal.take();

    s.key(KEY_LEFTCTRL, true);
    s.key(KEY_LEFTALT, true);
    s.key(KEY_F2, true);
    s.iterate(Some(&mut client));
    assert_eq!(s.vt_switches(), [2], "the seat is asked for VT 2");

    s.pause();
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(
        client.keys(),
        [
            (KEY_LEFTCTRL, true),
            (KEY_LEFTALT, true),
            (KEY_LEFTCTRL, false),
            (KEY_LEFTALT, false),
        ],
        "released during the pause; F2 never reaches the client"
    );
    for key in [KEY_F2, KEY_LEFTALT, KEY_LEFTCTRL] {
        s.key(key, false);
    }

    s.activate();
    assert!(
        s.app
            .runtime
            .state()
            .seat
            .keyboard
            .pressed_keys()
            .is_empty(),
        "nothing is held after the activation"
    );
    s.key_combo(&[KEY_A]);
    s.until(&mut client, "the client has A", |_, c| c.keys().len() == 6);
    assert_eq!(client.keys()[4..], [(KEY_A, true), (KEY_A, false)]);
    let modifiers = s.app.runtime.state().seat.keyboard.modifier_state();
    assert!(!(modifiers.ctrl || modifiers.alt || modifiers.shift || modifiers.logo));
    assert_eq!(s.vt_switches(), [2], "F2's late release does nothing");
    s.end();
}

/// The pointer's buttons as the keys: a button held at the pause goes up while the session
/// is paused (the client sees the release then), libinput's own release later is nothing,
/// and a click after the activation is a click.
#[test]
fn buttons_held_at_a_pause_are_released_and_none_is_held_after_the_activation() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.focused_client();
    let button = |button: u32, pressed: bool| InputEvent::PointerButton {
        button,
        pressed,
        time_us: 1_000,
    };
    s.app.on_input(InputEvent::PointerMotion {
        delta: Point::new(10.0, 10.0),
        unaccel: Point::new(10.0, 10.0),
        time_us: 1_000,
    });
    s.app.on_input(button(BTN_LEFT, true));
    s.until(&mut client, "the client has the press", |_, c| {
        buttons(c) == [(BTN_LEFT, true)]
    });

    s.pause();
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(
        buttons(&client),
        [(BTN_LEFT, true), (BTN_LEFT, false)],
        "released during the pause"
    );
    s.app.on_input(button(BTN_LEFT, false));
    s.activate();
    s.app.on_input(button(BTN_LEFT, true));
    s.app.on_input(button(BTN_LEFT, false));
    s.until(&mut client, "the client has the click", |_, c| {
        buttons(c).len() == 4
    });
    assert_eq!(
        buttons(&client)[2..],
        [(BTN_LEFT, true), (BTN_LEFT, false)],
        "the late release was nothing"
    );
    s.end();
}

/// The buttons `client` got pressed and released, in order.
fn buttons(client: &TestClient) -> Vec<(u32, bool)> {
    client
        .seat_events()
        .iter()
        .filter_map(|event| match *event {
            SeatEvent::Button { button, pressed } => Some((button, pressed)),
            _ => None,
        })
        .collect()
}

/// Appendix A: Mod+Shift+E once arms the exit, and again within 2 s ends the session.
#[test]
fn the_exit_binding_ends_the_tty_session_on_its_second_press() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();

    s.key_combo(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_E]);
    s.iterate(None);
    assert!(!s.app.stop.is_stopping(), "one press does not exit");

    s.key_combo(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_E]);
    s.iterate(None);
    assert!(matches!(s.app.stop.reason(), Some(Stop::Requested)));
    let status = s.exit(false, ValidationMode::Fatal);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
}

/// A binding flagged to repeat repeats while its key is held, on the TTY mode's input
/// timer, at the configuration's rate; its release stops it.
#[test]
fn a_held_binding_repeats_on_the_input_timer() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a configuration directory");
    std::fs::write(
        dir.path().join("config.toml"),
        "[input.keyboard]\nrepeat = { delay_ms = 50, rate_hz = 50 }\n\
         [bindings]\n\"Mod+F5\" = { vt = 5, repeat = true }\n",
    )
    .expect("the configuration");
    let dir_arg = dir.path().to_str().expect("a UTF-8 path").to_owned();
    let mut s = Session::start(&["--config-dir", &dir_arg]);
    s.first_frame();

    s.key(KEY_LEFTMETA, true);
    s.key(KEY_F5, true);
    s.iterate(None);
    assert_eq!(s.vt_switches(), [5], "the press");
    s.until_app("the binding repeats", |s| s.vt_switches().len() >= 4);

    s.key(KEY_F5, false);
    s.key(KEY_LEFTMETA, false);
    let repeated = s.vt_switches().len();
    s.run_for(Duration::from_millis(150));
    assert_eq!(s.vt_switches().len(), repeated, "the release stops it");
    s.end();
}
