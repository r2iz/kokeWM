// SPDX-License-Identifier: GPL-3.0-or-later
//! What the pointer and the keyboard do to windows and menus in the nested kokewm, through
//! the host's virtual devices: moving a window with Mod+drag (M2 A4) and by its server-side
//! title bar (A7), and a menu that takes the keyboard and closes on a click outside (A5).
//!
//! The setting is `nested_input`'s: sway's layout is kokeWM's output, and the first window
//! goes to (0, 0).

use kokewm_core::testkit::client::{
    ClientSurface, ClientToplevel, DecorationMode, PopupParent, PopupSpec, SeatEvent, ShmContents,
    TestClient,
};
use kokewm_core::testkit::input_codes::{BTN_LEFT, KEY_DOWN, KEY_ESC, KEY_LEFTMETA};

use crate::artifacts::Artifacts;
use crate::input_client::InputClient;
use crate::nested_input::session_with_input;
use crate::nested_session::NestedSession;

const WINDOW: (i32, i32) = (200, 150);
/// The size of the menu.
const MENU: (i32, i32) = (120, 90);
/// How far above a decorated window's surface the drag on its title bar starts: about the
/// middle of kokeWM's 25 px title bar (Wayfire's), which is right above the surface (under a
/// 3 px border).
const BAR_PROBE: f64 = 12.0;

/// Where `toplevel`'s surface is on the screen: the pointer is moved to `probe`, which must
/// be on it, and the surface position the client is told there is subtracted.
fn surface_origin(
    s: &mut NestedSession,
    c: &mut InputClient,
    toplevel: ClientToplevel,
    probe: (f64, f64),
) -> (f64, f64) {
    s.sway
        .input()
        .pointer_at(probe.0, probe.1)
        .expect("a motion");
    c.until("the pointer is on the window", |c| {
        c.pointer_position()
            .is_some_and(|(on, _)| on == Some(toplevel))
    });
    let (_, (x, y)) = c
        .client()
        .pointer_position()
        .expect("the pointer is on the window");
    (probe.0 - x, probe.1 - y)
}

fn presses(client: &TestClient) -> usize {
    client
        .seat_events()
        .iter()
        .filter(|e| matches!(e, SeatEvent::Button { pressed: true, .. }))
        .count()
}

/// Mod+left drag moves the window under the pointer by the drag, at once, and the window
/// never sees the press (appendix A; m2-plan 3.9, 3.17).
#[test]
fn nested_input_mod_drag_moves_the_window() {
    let mut s = session_with_input(
        Artifacts::new("nested_input_mod_drag_moves_the_window"),
        &[],
    );
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);
    let before = surface_origin(&mut s, &mut c, window, (50.0, 50.0));

    let input = s.sway.input();
    input.key(KEY_LEFTMETA, true).expect("Super down");
    input
        .drag(BTN_LEFT, (50.0, 50.0), (350.0, 250.0))
        .expect("the drag");
    input.key(KEY_LEFTMETA, false).expect("Super up");

    let after = surface_origin(&mut s, &mut c, window, (360.0, 260.0));
    assert_eq!(after, (before.0 + 300.0, before.1 + 200.0));
    assert_eq!(
        presses(c.client()),
        0,
        "the window saw the press of Mod+drag"
    );
}

/// A window that asks for server-side decorations gets them, and a drag on its title bar
/// moves it by the drag (m2-plan 3.31).
#[test]
fn nested_input_ssd_title_bar_moves_the_window() {
    let mut s = session_with_input(
        Artifacts::new("nested_input_ssd_title_bar_moves_the_window"),
        &[],
    );
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map_with(WINDOW, |client, toplevel| {
        client
            .decorate(toplevel, Some(DecorationMode::Server))
            .expect("kokewm offers xdg-decoration");
    });
    c.until("kokewm decorates the window", |c| {
        c.decoration_modes(window).last() == Some(&DecorationMode::Server)
    });
    let before = surface_origin(&mut s, &mut c, window, (100.0, 100.0));
    assert!(
        before.1 >= BAR_PROBE,
        "the title bar is on the screen: the surface is at {before:?}"
    );

    let from = (before.0 + 100.0, before.1 - BAR_PROBE);
    let to = (from.0 + 200.0, from.1 + 100.0);
    s.sway.input().drag(BTN_LEFT, from, to).expect("the drag");

    let after = surface_origin(&mut s, &mut c, window, (before.0 + 300.0, before.1 + 150.0));
    assert_eq!(after, (before.0 + 200.0, before.1 + 100.0));
    assert_eq!(presses(c.client()), 0, "the bar's press is kokewm's");
}

/// A menu opened on a click takes the keyboard while it is open (keys go to it), and a
/// click outside it closes it and gives the keyboard back to its window; Escape is the
/// client's to handle (m2-plan 3.3, 3.18).
#[test]
fn nested_input_menu_takes_the_keyboard_and_closes_outside() {
    let mut s = session_with_input(
        Artifacts::new("nested_input_menu_takes_the_keyboard_and_closes_outside"),
        &[],
    );
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);
    s.sway
        .input()
        .click(20.0, 20.0)
        .expect("the click that opens the menu");
    c.until("the window gets the click", |c| presses(c) == 1);

    // Below the click, with the grab of its press.
    let menu = c
        .client()
        .create_popup(PopupParent::Toplevel(window), PopupSpec::at((20, 21), MENU))
        .expect("the menu");
    c.client().grab_popup(menu).expect("the menu's grab");
    c.client().commit_popup(menu).expect("the menu's commit");
    c.until("the menu is configured", |c| c.is_popup_configured(menu));
    c.client()
        .ack_popup_and_attach(
            menu,
            ShmContents::White {
                width: MENU.0,
                height: MENU.1,
            },
        )
        .expect("the menu's buffer");
    c.until("the menu has the keyboard", |c| {
        c.keyboard_focus() == Some(ClientSurface::Popup(menu))
    });
    let keys_before = c.client().keys().len();
    s.sway.input().key_combo(&[KEY_DOWN]).expect("Down");
    c.until("the menu gets Down", |c| c.keys().len() == keys_before + 2);
    assert!(!c.client().popups_done().contains(&menu));

    s.sway
        .input()
        .click(1000.0, 700.0)
        .expect("a click outside");
    c.until("the click outside closes the menu", |c| {
        c.popups_done().contains(&menu)
    });
    c.until("the window has the keyboard again", |c| {
        c.keyboard_focus() == Some(ClientSurface::Toplevel(window))
    });
    let keys_after = c.client().keys().len();
    s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    c.until("the window gets Escape", |c| {
        c.keys().len() == keys_after + 2
    });
}
