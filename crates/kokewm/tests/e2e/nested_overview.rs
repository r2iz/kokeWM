// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview modes on the groups the C# default policy declares in a nested session
//! (m4-plan E9's `nested_expo_pick`, E12's cube): Super+E lays the output's 4×3 groups out on
//! Wayfire's expo, a digit or a click picks one and the policy shows it; Alt+Ctrl and the left
//! button turn the cube to the group beside the one shown, and the policy shows that one.
//!
//! The modes are the default package's declared ones (O4's stage 3: the default host declares
//! them, the nested backend retired today's Rust modes): each test asks `kokectl effects
//! status` which mode is open (the default package's expo, id 1, and cube, id 2). A digit only
//! moves the declared expo's choice; Return picks it (E4).
//!
//! The nested kokewm has one output (sway's 1920x1080 at scale 1) and the default host
//! declares a 4×3 grid of groups on it: the expo's tiles are 467.5 × 262.97 logical pixels,
//! 10 apart, the grid's top left at (10, 135.55) (`offset` 10 around them); the cube has the
//! four groups of the grid's first row on its faces. The tests read the screen through grim
//! and where the windows are through the test client.
//!
//! `nested_default_switchers` (J-7656) drives the default package's switcher (Alt+Tab, mode 3)
//! and fast switcher (Alt+Escape, mode 4) through the host's keys, with config.toml's switcher
//! keys left to kokewm as in an installed session (the other C# e2e give Alt+Tab to the
//! policy's cycle).
//!
//! `nested_expo_drag_send` (M8, m8-plan 3.3; W-O's O3, J-8677) drags a window in the
//! default package's expo into another group: the expo's drop, which the default host declares
//! at the contract's fifth stage.

use std::time::Duration;

use kokewm_core::testkit::client::{ClientSurface, ClientToplevel};
use kokewm_core::testkit::input_codes::{
    BTN_LEFT, KEY_2, KEY_E, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_RIGHT, KEY_TAB,
};

use crate::artifacts::Artifacts;
use crate::image::{Rect, RgbImage};
use crate::nested_policy::{CsPolicy, CsSetup, SwitcherKeys, WINDOW, shown};
use crate::pattern_window::BACKGROUND;
use crate::screen;
use crate::shell_ipc::Ipc;

/// Wayfire's expo and cube background (`#1A1A1AFF`).
pub(crate) const OVERVIEW_BACKGROUND: [u8; 3] = [26, 26, 26];
const WHITE: [u8; 3] = [255; 3];
const SCREEN_TIMEOUT: Duration = Duration::from_secs(10);
/// The whole output.
const WHOLE: Rect = Rect {
    x: 0,
    y: 0,
    w: 1920,
    h: 1080,
};
/// Where the windows of the tests could show: all but the bottom 80 pixels, where the pointer
/// waits (kokewm draws its cursor in the nested mode).
const WINDOWS_AREA: Rect = Rect {
    x: 0,
    y: 0,
    w: 1920,
    h: 1000,
};
/// Where the pointer waits while the screen is checked: off the expo's tiles.
pub(crate) const POINTER_ASIDE: (f64, f64) = (1900.0, 1060.0);
/// A pixel of the expo's margin, off every tile: its background while the expo is open.
pub(crate) const MARGIN: (u32, u32) = (1915, 5);

/// The expo's layout of the 4×3 grid on 1920x1080 (m4-plan E9, `app::overview::expo`):
/// each tile is the output shrunk by this much,
const SHRINK: f64 = (1920.0 - 5.0 * 10.0) / (4.0 * 1920.0);
/// and the grid's top left is here (the grid in the middle of the output).
const GRID_ORIGIN: (f64, f64) = (10.0, (1080.0 - (3.0 * 1080.0 * SHRINK + 20.0)) / 2.0);

/// Where the point `at` of the desktop shows in the expo's tile `cell` (column, row).
pub(crate) fn in_tile(cell: (u32, u32), at: (f64, f64)) -> (f64, f64) {
    let tile = (1920.0 * SHRINK + 10.0, 1080.0 * SHRINK + 10.0);
    (
        GRID_ORIGIN.0 + f64::from(cell.0) * tile.0 + at.0 * SHRINK,
        GRID_ORIGIN.1 + f64::from(cell.1) * tile.1 + at.1 * SHRINK,
    )
}

/// The middle of a test window at the top left of its group.
pub(crate) const WINDOW_MIDDLE: (f64, f64) = (WINDOW.0 as f64 / 2.0, WINDOW.1 as f64 / 2.0);

/// The pixel at `at` of `screen`.
pub(crate) fn pixel_at(screen: &RgbImage, at: (f64, f64)) -> [u8; 3] {
    screen.pixel(at.0 as u32, at.1 as u32)
}

/// Waits until the screen `shows` what `what` says, keeping the last capture as
/// `<name>.ppm` if it does not.
pub(crate) fn expect_screen(
    p: &CsPolicy,
    what: &str,
    name: &str,
    shows: impl FnMut(&RgbImage) -> bool,
) {
    let result = screen::wait_until(&p.s.sway, SCREEN_TIMEOUT, shows);
    if let Err(last) = &result {
        p.s.artifacts.write(&format!("{name}.ppm"), last.to_ppm());
    }
    assert!(
        result.is_ok(),
        "{what}: see {}",
        p.s.artifacts.dir().display()
    );
}

/// The declared overview modes `kokectl effects status` tells open now: (id, of the default
/// package's), and where they come from.
fn open_modes(p: &CsPolicy) -> (String, Vec<(u32, bool)>) {
    let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
    let open = (effects.overviews.iter())
        .filter(|m| m.open.is_some())
        .map(|m| (m.id, m.default_package))
        .collect();
    (effects.overview_source, open)
}

/// Waits until `kokectl effects status` tells the default package's mode `id` open.
fn expect_open(p: &CsPolicy, id: u32, what: &str) {
    expect_open_from(p, "declared", id, what);
}

/// As [`expect_open`], the modes coming `from` where `kokectl effects status` says
/// (`declared`, or `default`: the declared copy's default tier).
pub(crate) fn expect_open_from(p: &CsPolicy, from: &str, id: u32, what: &str) {
    const POLL: Duration = Duration::from_millis(20);
    let mut told = open_modes(p);
    for _ in 0..SCREEN_TIMEOUT.as_millis() / POLL.as_millis() {
        if told == (from.to_owned(), vec![(id, true)]) {
            return;
        }
        std::thread::sleep(POLL);
        told = open_modes(p);
    }
    panic!("{what}: the default package's mode {id} is not open: {told:?}");
}

/// Waits until `kokectl effects status` tells the default package's mode `id` done opening
/// (`active`): the frame drawn last, which a press is hit against, is the one at rest.
pub(crate) fn expect_active(p: &CsPolicy, id: u32, what: &str) {
    let active = crate::deadline::poll(SCREEN_TIMEOUT, Duration::from_millis(20), || {
        let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
        (effects.overviews.iter())
            .any(|m| {
                m.id == id
                    && m.default_package
                    && m.open.as_ref().is_some_and(|open| open.phase == "active")
            })
            .then_some(())
    });
    assert!(
        active.is_some(),
        "{what}: the default package's mode {id} is not done opening"
    );
}

/// Whether `screen` shows the window of the group shown at its top left, alone and as it is.
fn shows_the_window_alone(screen: &RgbImage) -> bool {
    let window = Rect {
        x: 0,
        y: 0,
        w: WINDOW.0 as u32,
        h: WINDOW.1 as u32,
    };
    screen.count_not(WHITE, window) == 0
        && screen.count_not(BACKGROUND, WINDOWS_AREA) == (window.w * window.h) as usize
}

/// A C# default host's session with window `a` on the first group and `b` on the second,
/// the first shown, the pointer aside; `args` added to kokewm's.
fn two_groups(name: &str, args: &[&str]) -> (CsPolicy, [ClientToplevel; 2]) {
    let setup = CsSetup {
        args,
        ..CsSetup::default_host()
    };
    let mut p = CsPolicy::start_set_up(Artifacts::new(name), &setup, |_| {});
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second group shows", |c| !shown(c, a));
    let b = p.c.map(WINDOW);
    p.expect_corner(b, (0.0, 0.0));
    p.switch_workspace(KEY_LEFT);
    p.c.until("the first group shows again", |c| {
        shown(c, a) && !shown(c, b)
    });
    p.s.sway
        .input()
        .pointer_at(POINTER_ASIDE.0, POINTER_ASIDE.1)
        .expect("a motion");
    (p, [a, b])
}

/// E9: Super+E opens the expo: its background around the tiles, the first group's window in
/// its tile at full brightness, the second group's (hidden on the output) in its tile at
/// Wayfire's `inactive_brightness`; it is the default package's declared expo. The digit 2
/// moves the choice to the second group and Return picks it (E4): the policy shows it and the
/// expo closes onto it. Opened again, a click on the first group's window in its tile
/// activates it through the policy (from the overview): its group shows, it has the focus.
/// Opened once more, Escape closes it with the group shown unchanged. Every request of the
/// policy's was answered in time. The expo is a heavy effect behind the gate (ADR-027
/// decision 12): the session runs without trial markers.
#[test]
fn nested_expo_pick() {
    let (mut p, [a, b]) = two_groups("nested_expo_pick", &["--debug-no-trial-markers"]);
    let a_tile = in_tile((0, 0), WINDOW_MIDDLE);
    let b_tile = in_tile((1, 0), WINDOW_MIDDLE);

    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_E])
        .expect("Super+E");
    expect_screen(&p, "the expo opens on the grid", "opened", |screen| {
        let dim = pixel_at(screen, b_tile);
        screen.pixel(MARGIN.0, MARGIN.1) == OVERVIEW_BACKGROUND
            && pixel_at(screen, a_tile) == WHITE
            && dim[0] == dim[1]
            && dim[1] == dim[2]
            && (100..250).contains(&dim[0])
    });
    expect_open(&p, 1, "the expo");

    p.s.sway.input().key_combo(&[KEY_2]).expect("2");
    p.s.sway.input().key_combo(&[KEY_ENTER]).expect("Return");
    p.c.until("the second group shows", |c| shown(c, b) && !shown(c, a));
    expect_screen(
        &p,
        "the expo closes onto it",
        "picked",
        shows_the_window_alone,
    );

    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_E])
        .expect("Super+E");
    expect_screen(&p, "the expo opens again", "again", |screen| {
        screen.pixel(MARGIN.0, MARGIN.1) == OVERVIEW_BACKGROUND
            && pixel_at(screen, a_tile) != WHITE
            && pixel_at(screen, b_tile) == WHITE
    });
    p.s.sway
        .input()
        .click(a_tile.0, a_tile.1)
        .expect("a click on the first group's window");
    p.c.until("the window clicked shows in its group, focused", |c| {
        shown(c, a) && !shown(c, b) && c.keyboard_focus() == Some(ClientSurface::Toplevel(a))
    });
    p.s.sway
        .input()
        .pointer_at(POINTER_ASIDE.0, POINTER_ASIDE.1)
        .expect("a motion");
    expect_screen(
        &p,
        "the expo closes onto the click",
        "clicked",
        shows_the_window_alone,
    );

    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_E])
        .expect("Super+E");
    expect_screen(&p, "the expo opens a third time", "third", |screen| {
        screen.pixel(MARGIN.0, MARGIN.1) == OVERVIEW_BACKGROUND
    });
    p.s.sway.input().key_combo(&[KEY_RIGHT]).expect("Right");
    p.s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    expect_screen(&p, "Escape closes it", "escaped", shows_the_window_alone);
    p.c.until("the first group still shows", |c| {
        shown(c, a) && !shown(c, b)
    });
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}

/// How far left the drag goes: 60 logical pixels turn the cube 1.2 radians (Wayfire's
/// `speed_spin_horiz` 0.02), past half of the quarter turn to the group right of the shown.
const TURN: f64 = 60.0;
/// Where the drag starts.
const GRIP: (f64, f64) = (960.0, 540.0);
/// The pointer's steps on the way.
const STEPS: u32 = 6;
/// How many pixels of the cube's background show at least once it opened (it moves back by
/// Wayfire's `zoom` 0.1, uncovering the output's edges).
const MIN_CUBE_BACKGROUND: usize = 10_000;

/// E12: Alt, Ctrl and the left button open the cube (its trial bypassed), the default
/// package's declared one: it moves back over its background. Dragged 60 pixels left and let go, it turns to the face of the second
/// group, comes forward, and the policy, asked with the cause CUBE, shows that group: the
/// screen shows its window alone, the cube gone. Every request was answered in time.
#[test]
fn nested_cube_turn() {
    let (mut p, [a, b]) = two_groups("nested_cube_turn", &["--debug-no-trial-markers"]);
    let input = p.s.sway.input();
    input.pointer_at(GRIP.0, GRIP.1).expect("a motion");
    input.key(KEY_LEFTALT, true).expect("Alt down");
    input.key(KEY_LEFTCTRL, true).expect("Ctrl down");
    input.button(BTN_LEFT, true).expect("the press");
    expect_screen(&p, "the cube opens and moves back", "opened", |screen| {
        screen.count_where(WHOLE, |px| px == OVERVIEW_BACKGROUND) >= MIN_CUBE_BACKGROUND
    });
    expect_open(&p, 2, "the cube");
    for step in 1..=STEPS {
        let along = f64::from(step) / f64::from(STEPS);
        p.s.sway
            .input()
            .pointer_at(GRIP.0 - TURN * along, GRIP.1)
            .expect("a motion");
    }
    let input = p.s.sway.input();
    input.button(BTN_LEFT, false).expect("the release");
    input.key(KEY_LEFTCTRL, false).expect("Ctrl up");
    input.key(KEY_LEFTALT, false).expect("Alt up");
    p.c.until("the second group shows", |c| shown(c, b) && !shown(c, a));
    p.s.sway
        .input()
        .pointer_at(POINTER_ASIDE.0, POINTER_ASIDE.1)
        .expect("a motion");
    expect_screen(
        &p,
        "the cube closes onto the second group",
        "turned",
        shows_the_window_alone,
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}

/// What kokewm logs as the switcher's default keys go to the declared switcher (`Switcher`)
/// or to the policy (`Policy`).
const KEYS_CHANGE_HANDS: &str = "the switcher's default keys change hands";
/// The middle of the output, where the switcher's row has its chosen window's card.
const ROW_MIDDLE: (f64, f64) = (960.0, 540.0);
/// A point of the first test window that the second (cascaded 32 pixels from it) does not
/// cover.
const FIRST_ALONE: (f64, f64) = (10.0, 10.0);

/// Whether `pixel` is a white window at the fast switcher's `inactive_alpha` (0.7) over the
/// black desktop: a grey, neither white nor black.
fn faded(pixel: [u8; 3]) -> bool {
    pixel[0] == pixel[1] && pixel[1] == pixel[2] && (100..240).contains(&pixel[0])
}

/// J-7656 (O4's default package through the host's keys; m4-plan E13, E14): with config.toml's
/// switcher keys left to kokewm (an installed session's: once the default package's switcher is
/// declared, kokewm's default bindings take the keys of the policy's Alt+Tab cycle, logged
/// without a warning), Alt+Tab while Alt is held opens the
/// default package's declared switcher (mode 3): the window next to the focused one, chosen, is
/// drawn as a card in the middle of the output; letting Alt go activates it (SWITCHER) and the
/// mode closes. Alt+Escape then opens its fast switcher (mode 4): the windows stay where they
/// are, the chosen one (the next) whole and the other at 0.7; letting Alt go activates the
/// chosen one and the mode closes. The modes are heavy effects behind the gate (ADR-027
/// decision 12): the session runs without trial markers.
#[test]
fn nested_default_switchers() {
    let setup = CsSetup {
        args: &["--debug-no-trial-markers"],
        switcher_keys: SwitcherKeys::Kokewm,
        ..CsSetup::default_host()
    };
    let mut p = CsPolicy::start_set_up(Artifacts::new("nested_default_switchers"), &setup, |_| {});
    let handed = |p: &CsPolicy| -> Vec<String> {
        (p.s.kokewm.log().lines())
            .filter(|l| l.contains(KEYS_CHANGE_HANDS))
            .map(str::to_owned)
            .collect()
    };
    let mut seen = Vec::new();
    let switcher = crate::deadline::poll(SCREEN_TIMEOUT, Duration::from_millis(20), || {
        seen = handed(&p);
        seen.last()
            .is_some_and(|l| l.ends_with(" keys=Switcher"))
            .then_some(())
    });
    assert!(
        switcher.is_some(),
        "the default package's switcher takes its keys: {seen:#?}"
    );
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    let b = p.c.map(WINDOW);
    p.c.until("the second window has the keyboard", |c| {
        c.keyboard_focus() == Some(ClientSurface::Toplevel(b))
    });
    p.s.sway
        .input()
        .pointer_at(POINTER_ASIDE.0, POINTER_ASIDE.1)
        .expect("a motion");
    expect_screen(&p, "the windows as they are", "before", |screen| {
        pixel_at(screen, ROW_MIDDLE) == BACKGROUND && pixel_at(screen, FIRST_ALONE) == WHITE
    });

    p.s.sway.input().key(KEY_LEFTALT, true).expect("Alt down");
    p.s.sway.input().key_combo(&[KEY_TAB]).expect("Tab");
    expect_open(&p, 3, "the switcher");
    expect_screen(
        &p,
        "the chosen window's card in the middle",
        "switcher",
        |screen| pixel_at(screen, ROW_MIDDLE) == WHITE,
    );
    assert_eq!(
        p.c.client().keyboard_focus(),
        Some(ClientSurface::Toplevel(b)),
        "nothing is activated while Alt is held"
    );
    p.s.sway.input().key(KEY_LEFTALT, false).expect("Alt up");
    p.c.until("letting Alt go activates the chosen window", |c| {
        c.keyboard_focus() == Some(ClientSurface::Toplevel(a))
    });
    expect_screen(&p, "the switcher closes", "switcher-closed", |screen| {
        pixel_at(screen, ROW_MIDDLE) == BACKGROUND && pixel_at(screen, FIRST_ALONE) == WHITE
    });
    assert_eq!(open_modes(&p).1, Vec::new(), "no mode open");

    p.s.sway.input().key(KEY_LEFTALT, true).expect("Alt down");
    p.s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    expect_open(&p, 4, "the fast switcher");
    expect_screen(
        &p,
        "the window not chosen at 0.7",
        "fast-switcher",
        |screen| faded(pixel_at(screen, FIRST_ALONE)),
    );
    p.s.sway.input().key(KEY_LEFTALT, false).expect("Alt up");
    p.c.until("letting Alt go activates the chosen window", |c| {
        c.keyboard_focus() == Some(ClientSurface::Toplevel(b))
    });
    expect_screen(&p, "the fast switcher closes", "fast-closed", |screen| {
        pixel_at(screen, FIRST_ALONE) == WHITE
    });
    assert_eq!(open_modes(&p).1, Vec::new(), "no mode open");
    assert_eq!(
        p.count(|l| l.contains("refusing a key binding of the policy")),
        0,
        "the default bindings take the policy's keys without a warning"
    );
    assert!(
        handed(&p)
            .last()
            .is_some_and(|l| l.ends_with(" keys=Switcher")),
        "the keys stay the switcher's: {:#?}",
        handed(&p)
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}

/// Where the drag lets the window go, from where it was held: 300 desktop pixels right and 200
/// down, in the third group's tile.
pub(crate) const SENT_BY: (f64, f64) = (300.0, 200.0);

/// How far a window dropped in the expo may be from where the drag put it, logical px: the host
/// tells its pointer in `wl_fixed` (1/256 px), which the drop maps back through the tile's scale
/// (`SHRINK`, about a quarter) at the press and at the release, each up to about 1/128 px off.
const DROP_PRECISION: f64 = 1.0 / 32.0;

/// Checks that `toplevel`'s corner is at `corner` within [`DROP_PRECISION`]: the host's pointer
/// 10 px inside it lands on it there.
pub(crate) fn expect_dropped_corner(
    p: &mut CsPolicy,
    toplevel: ClientToplevel,
    corner: (f64, f64),
) {
    let at = (corner.0 + 10.0, corner.1 + 10.0);
    p.s.sway.input().pointer_at(at.0, at.1).expect("a motion");
    p.c.until(
        &format!("the pointer at {at:?} is on {toplevel:?} near (10, 10)"),
        |c| {
            c.pointer_position().is_some_and(|(on, (x, y))| {
                on == Some(toplevel)
                    && (x - 10.0).abs() <= DROP_PRECISION
                    && (y - 10.0).abs() <= DROP_PRECISION
            })
        },
    );
}

/// Whether `pixel` is the white test window in an expo's tile, chosen (white) or dimmed to
/// Wayfire's `inactive_brightness` (0.7): a light grey or white.
pub(crate) fn window_in_tile(pixel: [u8; 3]) -> bool {
    pixel[0] == pixel[1] && pixel[1] == pixel[2] && pixel[0] >= 150
}

/// Drags with the host's pointer: pressed at `held`, carried to `to` in [`STEPS`] steps (past a
/// lift's 8 pixels in the expo), let go there, and moved aside.
pub(crate) fn drag(p: &mut CsPolicy, held: (f64, f64), to: (f64, f64)) {
    let input = p.s.sway.input();
    input.pointer_at(held.0, held.1).expect("a motion");
    input.button(BTN_LEFT, true).expect("the press");
    for step in 1..=STEPS {
        let along = f64::from(step) / f64::from(STEPS);
        input
            .pointer_at(
                held.0 + (to.0 - held.0) * along,
                held.1 + (to.1 - held.1) * along,
            )
            .expect("a motion");
    }
    input.button(BTN_LEFT, false).expect("the release");
    input
        .pointer_at(POINTER_ASIDE.0, POINTER_ASIDE.1)
        .expect("a motion");
}

/// m8-plan 3.3's e2e (the user's Q7, Q8 and Q9, recommendations (a); W-O's O3): in the default
/// package's expo, done opening (a press hits the tiles as the frame drawn last has them), the
/// first group's window pressed in its tile, carried in steps past the lift's 8 pixels and let
/// go on the third group's tile goes into that group, the point it was held by under the
/// release: the expo stays open, `kokectl effects status` counts the send, the third tile
/// shows the window where it was let go and the first tile shows it no more (the expo's
/// background there: a tile draws its windows, not the desktop's black).
/// Escape closes the expo onto the first group, now without the window; the policy's
/// Ctrl+Super+Right twice shows the third group with the window in it, its corner moved by
/// what the drag moved it (within [`DROP_PRECISION`]). The send asked the policy nothing it did
/// not answer in time. The expo is a heavy effect behind the gate (ADR-027 decision 12): the
/// session runs without trial markers.
#[test]
fn nested_expo_drag_send() {
    let (mut p, [a, b]) = two_groups("nested_expo_drag_send", &["--debug-no-trial-markers"]);
    let held = in_tile((0, 0), WINDOW_MIDDLE);
    let dropped_at = (WINDOW_MIDDLE.0 + SENT_BY.0, WINDOW_MIDDLE.1 + SENT_BY.1);
    let to = in_tile((2, 0), dropped_at);

    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_E])
        .expect("Super+E");
    expect_screen(&p, "the expo opens on the grid", "opened", |screen| {
        screen.pixel(MARGIN.0, MARGIN.1) == OVERVIEW_BACKGROUND
            && window_in_tile(pixel_at(screen, held))
    });
    expect_open(&p, 1, "the expo");
    expect_active(&p, 1, "the expo at rest");

    drag(&mut p, held, to);

    let sent = crate::deadline::poll(SCREEN_TIMEOUT, Duration::from_millis(20), || {
        let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
        (effects.overview_sends == 1).then_some(effects.overview_sends_not_sent)
    });
    assert_eq!(sent, Some(0), "kokectl counts one send, none stopped");
    expect_open(&p, 1, "the expo stays open");
    expect_screen(&p, "the window in the third tile", "sent", |screen| {
        screen.pixel(MARGIN.0, MARGIN.1) == OVERVIEW_BACKGROUND
            && window_in_tile(pixel_at(screen, to))
            && pixel_at(screen, held) == OVERVIEW_BACKGROUND
    });
    p.c.until("the window hidden in the third group", |c| {
        !shown(c, a) && !shown(c, b)
    });

    p.s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    expect_screen(
        &p,
        "Escape closes it onto the first group",
        "closed",
        |screen| screen.count_not(BACKGROUND, WINDOWS_AREA) == 0,
    );
    assert_eq!(open_modes(&p).1, Vec::new(), "no mode open");
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second group shows", |c| shown(c, b));
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the third group shows the window", |c| {
        shown(c, a) && !shown(c, b)
    });
    expect_dropped_corner(&mut p, a, SENT_BY);
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}
