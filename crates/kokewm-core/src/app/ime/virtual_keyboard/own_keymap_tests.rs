// SPDX-License-Identifier: GPL-3.0-or-later
//! The virtual keyboards of ordinary clients with a keymap of their own (m3-plan 3 の 41,
//! R5): a typing tool's keymap gives each character it types a key of its own. A key whose
//! keysym the seat's keymap types without modifiers is read as that key of the seat's; one
//! whose keysym it does not reaches the client with the keyboard under a keymap of its own
//! for the moment, after which the client has the seat's again. The input method's virtual
//! keyboard is not read so (its judgement tests (a) and (c) are in `tests`).

use std::os::unix::net::UnixStream;

use super::tests::keymap_of;
use crate::app::client::ClientCaps;
use crate::config::KeyboardConfig;
use crate::testkit::client::{SeatEvent, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_A, KEY_B, KEY_ESC};

/// evdev's Y and Z, which the German layout swaps.
const KEY_Y: u32 = 21;
const KEY_Z: u32 = 44;

/// A keymap of the kind a typing tool makes: key `i` (evdev `i + 1`) types `keysyms[i]` and
/// nothing else.
fn own_keymap(keysyms: &[&str]) -> String {
    let mut codes = String::new();
    let mut symbols = String::new();
    for (i, name) in keysyms.iter().enumerate() {
        let code = i + 9;
        codes.push_str(&format!("<K{code}> = {code};\n"));
        symbols.push_str(&format!("key <K{code}> {{ [ {name} ] }};\n"));
    }
    format!(
        "xkb_keymap {{\nxkb_keycodes \"(unnamed)\" {{\nminimum = 8;\nmaximum = {};\n{codes}}};\n\
         xkb_types \"(unnamed)\" {{ include \"complete\" }};\n\
         xkb_compatibility \"(unnamed)\" {{ include \"complete\" }};\n\
         xkb_symbols \"(unnamed)\" {{\n{symbols}}};\n}};\n",
        keysyms.len() + 9
    )
}

/// The evdev code of key `i` of [`own_keymap`].
fn own(i: u32) -> u32 {
    i + 1
}

/// A window with the keyboard, and an ordinary client with a virtual keyboard.
struct Typing {
    fixture: Fixture,
    app: TestClient,
    typer: TestClient,
}

impl Typing {
    /// The typer's virtual keyboard has `keymap`.
    fn new(keymap: &str) -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut app = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        let mut typer = fixture.connect().expect("a client");
        typer.create_virtual_keyboard().expect("a virtual keyboard");
        typer.virtual_keyboard_keymap(keymap).expect("a keymap");
        let mut typing = Self {
            fixture,
            app,
            typer,
        };
        typing.settle();
        typing.app.take_seat_events();
        typing
    }

    fn tap(&mut self, key: u32) {
        self.press(key, true);
        self.press(key, false);
    }

    fn press(&mut self, key: u32, pressed: bool) {
        self.typer.virtual_key(key, pressed).expect("a virtual key");
        self.settle();
    }

    fn settle(&mut self) {
        self.fixture
            .settle(&mut [&mut self.app, &mut self.typer])
            .expect("settled");
    }

    fn app_keys(&mut self) -> Vec<(u32, bool)> {
        self.app
            .take_seat_events()
            .into_iter()
            .filter_map(|event| match event {
                SeatEvent::Key { key, pressed } => Some((key, pressed)),
                _ => None,
            })
            .collect()
    }

    fn seat_keymap(&self) -> String {
        self.app.keymaps().first().expect("a keymap").clone()
    }
}

/// A typing tool runs as an ordinary client: the virtual keyboard's global is listed to it.
#[test]
fn an_ordinary_client_sees_the_virtual_keyboard_manager() {
    let mut fixture = Fixture::new().expect("a fixture");
    let ordinary = fixture.connect().expect("a client");
    assert_eq!(
        ordinary.global_version("zwp_virtual_keyboard_manager_v1"),
        Some(1)
    );
}

/// The keysyms the seat's keymap types without modifiers are read as the seat's keys: the
/// client gets them as a keyboard's, and no keymap.
#[test]
fn a_keysym_the_seat_types_is_read_as_the_seats_key() {
    let mut t = Typing::new(&own_keymap(&["b", "a"]));
    let keymaps = t.app.keymaps().len();

    t.tap(own(0));
    t.tap(own(1));

    assert_eq!(
        t.app_keys(),
        [(KEY_B, true), (KEY_B, false), (KEY_A, true), (KEY_A, false)]
    );
    assert_eq!(t.app.keymaps().len(), keymaps, "no keymap");
}

/// A keysym the seat's keymap does not type (a kana), or types only with a modifier (a
/// capital), reaches the client under a keymap made for it, and the client has the seat's
/// keymap again after it.
#[test]
fn a_keysym_the_seat_lacks_is_typed_under_a_keymap_of_its_own() {
    let mut t = Typing::new(&own_keymap(&["a", "U3042", "A"]));
    let seat = t.seat_keymap();
    let keymaps = t.app.keymaps().len();

    t.tap(own(1));
    let after = t.app.keymaps()[keymaps..].to_vec();
    assert_eq!(
        after.len(),
        2,
        "one keymap for the key, the seat's after it"
    );
    assert!(after[0].contains("0x1003042"), "the kana: {}", after[0]);
    assert_eq!(after[1], seat);
    let keys = t.app_keys();
    assert_eq!(keys.len(), 2, "a press and a release: {keys:?}");
    assert_eq!(keys[0].0, keys[1].0);
    assert!(keys[0].1 && !keys[1].1);

    t.tap(own(2));
    let after = t.app.keymaps()[keymaps + 2..].to_vec();
    assert_eq!(after.len(), 2, "a capital: {after:?}");
    assert_eq!(after[1], seat);
    assert_eq!(t.app_keys().len(), 2);

    t.tap(own(0));
    assert_eq!(t.app_keys(), [(KEY_A, true), (KEY_A, false)]);
    assert_eq!(
        t.app.keymaps().len(),
        keymaps + 4,
        "no keymap for a seat's key"
    );
}

/// A key's release goes to the seat's key its press was read as, though the seat's keymap
/// changed in between; one held when the virtual keyboard goes is released.
#[test]
fn a_release_goes_where_its_press_was_read() {
    let mut t = Typing::new(&own_keymap(&["z"]));
    t.press(own(0), true);
    let de = KeyboardConfig {
        model: "pc105".into(),
        layout: "de".into(),
        ..KeyboardConfig::default()
    };
    t.fixture.state_mut().set_xkb(&de).expect("de");
    t.settle();
    t.press(own(0), false);
    assert_eq!(t.app_keys(), [(KEY_Z, true), (KEY_Z, false)]);

    t.press(own(0), true);
    assert_eq!(t.app_keys(), [(KEY_Y, true)], "German types z on Y");
    t.typer.destroy_virtual_keyboard();
    t.settle();
    assert_eq!(t.app_keys(), [(KEY_Y, false)]);
}

/// A key's release goes as its press was read, though the virtual keyboard's keymap changed
/// in between (to the seat's, or from it to one of its own): no key stays held.
#[test]
fn a_release_follows_its_press_across_a_keymap_change() {
    let mut t = Typing::new(&own_keymap(&["z"]));
    let seat = t.seat_keymap();
    t.press(own(0), true);
    t.typer.virtual_keyboard_keymap(&seat).expect("a keymap");
    t.settle();
    t.press(own(0), false);
    assert_eq!(t.app_keys(), [(KEY_Z, true), (KEY_Z, false)]);

    t.press(KEY_A, true);
    t.typer
        .virtual_keyboard_keymap(&own_keymap(&["z"]))
        .expect("a keymap");
    t.settle();
    t.press(KEY_A, false);
    assert_eq!(t.app_keys(), [(KEY_A, true), (KEY_A, false)]);
}

/// A virtual keyboard whose keymap is the seat's types the seat's keys as they are.
#[test]
fn a_virtual_keyboard_with_the_seats_keymap_types_its_keys() {
    let mut t = Typing::new(&keymap_of("us"));
    let seat = t.seat_keymap();
    t.typer.virtual_keyboard_keymap(&seat).expect("a keymap");
    t.settle();
    let keymaps = t.app.keymaps().len();
    t.tap(KEY_A);
    t.tap(KEY_ESC);
    assert_eq!(
        t.app_keys(),
        [
            (KEY_A, true),
            (KEY_A, false),
            (KEY_ESC, true),
            (KEY_ESC, false)
        ]
    );
    assert_eq!(t.app.keymaps().len(), keymaps);
}

/// A key the virtual keyboard's keymap gives no keysym types nothing.
#[test]
fn a_key_without_a_keysym_types_nothing() {
    let mut t = Typing::new(&own_keymap(&["a"]));
    let keymaps = t.app.keymaps().len();
    t.tap(own(5));
    assert_eq!(t.app_keys(), []);
    assert_eq!(t.app.keymaps().len(), keymaps);
}

/// The input method's virtual keyboard is read with the seat's keymap, whatever its own
/// says (m2-plan 14.4): its key 1 is the seat's Escape, not the `b` of its keymap.
#[test]
fn the_input_methods_virtual_keyboard_is_not_read_by_its_keymap() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut app = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut app).expect("a mapped toplevel");
    let caps = ClientCaps::ORDINARY | ClientCaps::INPUT_METHOD | ClientCaps::VIRTUAL_KEYBOARD;
    let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
    fixture
        .state_mut()
        .insert_client_with(server_end, caps)
        .expect("a privileged client");
    let mut im = TestClient::new(client_end).expect("a client");
    fixture.roundtrip(&mut im).expect("a roundtrip");
    fixture.roundtrip(&mut im).expect("a roundtrip");
    im.create_virtual_keyboard().expect("a virtual keyboard");
    im.virtual_keyboard_keymap(&own_keymap(&["b"]))
        .expect("a keymap");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    let keymaps = app.keymaps().len();
    app.take_seat_events();

    im.virtual_key(own(0), true).expect("a key");
    im.virtual_key(own(0), false).expect("a key");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");

    assert_eq!(app.keys(), [(KEY_ESC, true), (KEY_ESC, false)]);
    assert_eq!(app.keymaps().len(), keymaps);
}
