// SPDX-License-Identifier: GPL-3.0-or-later
//! The keyboard shortcuts inhibitor against the headless fixture (M2 D5; m2-plan 3.2 stage
//! 3, appendix A): the window with the keyboard that inhibits the shortcuts gets their keys,
//! except the emergency combinations and the bindings flagged `when_inhibited`, and
//! Mod+Ctrl+Shift+Escape turns its inhibitor off and on again.

use std::fs;

use crate::config::{CONFIG_FILE, ModContext};
use crate::testkit::client::ClientToplevel;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    KEY_B, KEY_ENTER, KEY_ESC, KEY_F1, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
    KEY_Q,
};

/// Mod+Ctrl+Shift+Escape, Mod being Super.
const TOGGLE: [u32; 4] = [KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_ESC];

/// A fixture with one client and its window, which has the keyboard.
fn one_window() -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let window = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    (fixture, client, window)
}

#[test]
fn the_inhibitor_of_the_window_with_the_keyboard_gets_it_the_shortcuts() {
    let (mut fixture, mut client, window) = one_window();
    let inhibitor = client.inhibit_shortcuts(window).expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.shortcuts_inhibitor_events(inhibitor),
        [true],
        "active at once"
    );
    client.take_seat_events();

    fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!client.close_requested(window), "Mod+Q is the client's");
    assert_eq!(
        client.keys(),
        [
            (KEY_LEFTMETA, true),
            (KEY_Q, true),
            (KEY_Q, false),
            (KEY_LEFTMETA, false),
        ]
    );

    client.destroy_shortcuts_inhibitor(inhibitor);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.close_requested(window), "the shortcuts are back");
}

#[test]
fn the_emergency_combination_turns_the_inhibitor_off_and_on() {
    let (mut fixture, mut client, window) = one_window();
    let inhibitor = client.inhibit_shortcuts(window).expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();

    fixture.key_combo(&TOGGLE);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.shortcuts_inhibitor_events(inhibitor), [true, false]);
    assert!(
        !client.keys().iter().any(|&(key, _)| key == KEY_ESC),
        "Escape is the combination's: {:?}",
        client.keys()
    );
    fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.close_requested(window), "Mod+Q is kokeWM's again");

    fixture.key_combo(&TOGGLE);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.shortcuts_inhibitor_events(inhibitor),
        [true, false, true]
    );
    client.take_seat_events();
    fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.keys(),
        [
            (KEY_LEFTMETA, true),
            (KEY_Q, true),
            (KEY_Q, false),
            (KEY_LEFTMETA, false),
        ],
        "inhibited again"
    );
}

#[test]
fn a_binding_flagged_when_inhibited_and_the_emergency_combinations_still_apply() {
    let (mut fixture, mut client, window) = one_window();
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(
        dir.path().join(CONFIG_FILE),
        "[bindings]\n\"Mod+B\" = { spawn = [\"sh\", \"-c\", \"exit 0\"], when_inhibited = true }\n",
    )
    .expect("written");
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    client.inhibit_shortcuts(window).expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();

    // Mod+Return (the terminal) is not flagged: the client's.
    fixture.key_combo(&[KEY_LEFTMETA, KEY_ENTER]);
    fixture.key_combo(&[KEY_LEFTMETA, KEY_B]);
    fixture.key_combo(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F1]);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let argv = |args: &[&str]| args.iter().map(|&a| a.to_owned()).collect::<Vec<_>>();
    assert_eq!(fixture.backend().programs, [argv(&["sh", "-c", "exit 0"])]);
    assert_eq!(fixture.backend().vt_switches, [1]);
    let keys: Vec<u32> = client
        .keys()
        .iter()
        .filter(|&&(_, pressed)| pressed)
        .map(|&(key, _)| key)
        .collect();
    assert_eq!(
        keys,
        [
            KEY_LEFTMETA,
            KEY_ENTER,
            KEY_LEFTMETA,
            KEY_LEFTCTRL,
            KEY_LEFTALT
        ],
        "B and F1 never reach the client"
    );
}

#[test]
fn an_inhibitor_holds_only_while_its_surface_has_the_keyboard() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let back = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let front = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client.inhibit_shortcuts(back).expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        client.close_requested(front),
        "the front window is not inhibiting"
    );

    // Only the back window is at (10, 10).
    fixture.click(10.0, 10.0);
    fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!client.close_requested(back), "the back window inhibits");
}
