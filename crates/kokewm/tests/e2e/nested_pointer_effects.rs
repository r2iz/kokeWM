// SPDX-License-Identifier: GPL-3.0-or-later
//! The effects the pointer drives with modifiers held, in a nested session of the built-in
//! policy (m4-plan E16's wrot, E19's annotate; e2e coverage of the 2026-10-14 record): Ctrl,
//! Super and the right button turn a window about its middle until Ctrl+Super+R straightens
//! it; Alt, Super and the left button draw Wayfire's red line until Alt+Super+C clears it.
//! Neither reaches the client.
//!
//! The host is sway's 1920x1080 output at scale 1, which kokeWM's window fills at (0, 0);
//! the first window of the cascade is at (0, 0). kokewm draws its cursor where the pointer
//! is: the checks leave out the pixels about it.

use kokewm_core::testkit::client::SeatEvent;
use kokewm_core::testkit::input_codes::{
    BTN_LEFT, BTN_RIGHT, KEY_C, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_R,
};
use std::time::Duration;

use crate::artifacts::Artifacts;
use crate::image::{Rect, RgbImage};
use crate::input_client::InputClient;
use crate::nested_input::session_with_input;
use crate::nested_session::NestedSession;
use crate::pattern_window::BACKGROUND;
use crate::screen;

const WHITE: [u8; 3] = [255; 3];
const SCREEN_TIMEOUT: Duration = Duration::from_secs(10);
/// The whole output.
const WHOLE: Rect = Rect {
    x: 0,
    y: 0,
    w: 1920,
    h: 1080,
};
/// The window of the tests, at the top left.
const WINDOW: (i32, i32) = (400, 300);
const WINDOW_RECT: Rect = Rect {
    x: 0,
    y: 0,
    w: WINDOW.0 as u32,
    h: WINDOW.1 as u32,
};
/// Where kokeWM's cursor may lie around the pointer (a theme's cursor at scale 1 and its
/// hotspot): left out of the window's pixels.
const CURSOR_REACH: u32 = 64;

/// The pixels of the window about the pointer at `at` (on the window) where kokewm's cursor
/// may be.
fn cursor_about(at: (f64, f64)) -> Rect {
    let x = (at.0 as u32).saturating_sub(CURSOR_REACH / 2);
    let y = (at.1 as u32).saturating_sub(CURSOR_REACH / 2);
    Rect {
        x,
        y,
        w: (CURSOR_REACH * 3 / 2).min(WINDOW_RECT.w - x),
        h: (CURSOR_REACH * 3 / 2).min(WINDOW_RECT.h - y),
    }
}

/// Whether `screen` shows the window as it is at the top left and nothing else, but for the
/// cursor at `pointer` (over the window).
fn shows_the_window_as_it_is(screen: &RgbImage, pointer: (f64, f64)) -> bool {
    let cursor = cursor_about(pointer);
    screen.count_not(WHITE, WINDOW_RECT) == screen.count_not(WHITE, cursor)
        && screen.count_not(BACKGROUND, WHOLE) == screen.count_not(BACKGROUND, WINDOW_RECT)
}

/// Waits until the screen `shows` what `what` says, keeping the last capture as
/// `<name>.ppm` if it does not.
fn expect_screen(s: &NestedSession, what: &str, name: &str, shows: impl FnMut(&RgbImage) -> bool) {
    let result = screen::wait_until(&s.sway, SCREEN_TIMEOUT, shows);
    if let Err(last) = &result {
        s.artifacts.write(&format!("{name}.ppm"), last.to_ppm());
    }
    assert!(
        result.is_ok(),
        "{what}: see {}",
        s.artifacts.dir().display()
    );
}

/// Whether the client received a button event.
fn got_a_button(c: &mut InputClient) -> bool {
    c.client().roundtrip_blocking().expect("a round trip");
    c.client()
        .seat_events()
        .iter()
        .any(|e| matches!(e, SeatEvent::Button { .. }))
}

/// The window's middle.
const MIDDLE: (f64, f64) = (WINDOW.0 as f64 / 2.0, WINDOW.1 as f64 / 2.0);
/// How far from the middle the pointer goes round (beyond Wayfire's `reset_radius`, 25).
const REACH: f64 = 150.0;
/// The angle the pointer sweeps clockwise about the middle: an eighth of a turn.
const SWEEP: f64 = std::f64::consts::FRAC_PI_4;
/// The pointer's steps on the way.
const STEPS: u32 = 8;
/// White pixels that show outside the window's rest once it is turned by an eighth (its
/// corners reach 47 pixels past its right edge), and black ones within it.
const MIN_TURNED: usize = 1_000;

/// E16: Ctrl+Super and the right button pressed on the window right of its middle, the
/// pointer swept an eighth of a turn clockwise about it and let go: the window shows turned
/// (white beyond its rest, black within it), and its client got no button. Ctrl+Super+R
/// straightens it: it shows as it is again.
#[test]
fn nested_wrot_drag() {
    let mut s = session_with_input(Artifacts::new("nested_wrot_drag"), &[]);
    let mut c = InputClient::connect(&s.kokewm);
    c.map(WINDOW);
    let at = |angle: f64| {
        (
            MIDDLE.0 + REACH * angle.cos(),
            MIDDLE.1 + REACH * angle.sin(),
        )
    };
    let start = at(0.0);
    s.sway
        .input()
        .pointer_at(start.0, start.1)
        .expect("a motion");
    expect_screen(&s, "the window shows as it is", "mapped", |screen| {
        shows_the_window_as_it_is(screen, start)
    });

    let input = s.sway.input();
    input.key(KEY_LEFTCTRL, true).expect("Ctrl down");
    input.key(KEY_LEFTMETA, true).expect("Super down");
    input.button(BTN_RIGHT, true).expect("the press");
    for step in 1..=STEPS {
        let (x, y) = at(SWEEP * f64::from(step) / f64::from(STEPS));
        s.sway.input().pointer_at(x, y).expect("a motion");
    }
    let end = at(SWEEP);
    let input = s.sway.input();
    input.button(BTN_RIGHT, false).expect("the release");
    input.key(KEY_LEFTMETA, false).expect("Super up");
    input.key(KEY_LEFTCTRL, false).expect("Ctrl up");
    expect_screen(&s, "the window shows turned", "turned", |screen| {
        let outside = screen.count_where(WHOLE, |p| p == WHITE)
            - screen.count_where(WINDOW_RECT, |p| p == WHITE);
        let inside = screen
            .count_not(WHITE, WINDOW_RECT)
            .saturating_sub(screen.count_not(WHITE, cursor_about(end)));
        outside >= MIN_TURNED && inside >= MIN_TURNED
    });
    assert!(!got_a_button(&mut c), "the client got a button of the drag");

    s.sway
        .input()
        .key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_R])
        .expect("Ctrl+Super+R");
    expect_screen(&s, "the window is straight again", "straight", |screen| {
        shows_the_window_as_it_is(screen, end)
    });
    s.close_from_host();
}

/// Where the line starts (on the window) and ends (off it).
const LINE: [(f64, f64); 2] = [(100.0, 100.0), (900.0, 600.0)];
/// The red pixels a line of 3 pixels along [`LINE`] (943 long) shows at least.
const MIN_RED: usize = 1_500;

/// Wayfire's annotate red: its anti-aliased edges are lighter or darker.
fn red(p: [u8; 3]) -> bool {
    p[0] >= 200 && p[1] <= 60 && p[2] <= 60
}

/// E19: Alt+Super and the left button drag from the window to beyond it: a red line shows
/// along the way, over the window too, and stays after the button; the window's client got no
/// button. Alt+Super+C clears it.
#[test]
fn nested_annotate_draw() {
    let mut s = session_with_input(Artifacts::new("nested_annotate_draw"), &[]);
    let mut c = InputClient::connect(&s.kokewm);
    c.map(WINDOW);
    let [from, to] = LINE;
    let input = s.sway.input();
    input.pointer_at(from.0, from.1).expect("a motion");
    input.key(KEY_LEFTALT, true).expect("Alt down");
    input.key(KEY_LEFTMETA, true).expect("Super down");
    input.button(BTN_LEFT, true).expect("the press");
    for step in 1..=STEPS {
        let along = f64::from(step) / f64::from(STEPS);
        s.sway
            .input()
            .pointer_at(
                from.0 + (to.0 - from.0) * along,
                from.1 + (to.1 - from.1) * along,
            )
            .expect("a motion");
    }
    let input = s.sway.input();
    input.button(BTN_LEFT, false).expect("the release");
    input.key(KEY_LEFTMETA, false).expect("Super up");
    input.key(KEY_LEFTALT, false).expect("Alt up");
    expect_screen(&s, "the line shows", "drawn", |screen| {
        screen.count_where(WHOLE, red) >= MIN_RED && screen.count_where(WINDOW_RECT, red) > 0
    });
    assert!(!got_a_button(&mut c), "the client got a button of the drag");

    s.sway
        .input()
        .key_combo(&[KEY_LEFTALT, KEY_LEFTMETA, KEY_C])
        .expect("Alt+Super+C");
    expect_screen(&s, "the line is cleared", "cleared", |screen| {
        screen.count_where(WHOLE, red) == 0
    });
    s.close_from_host();
}
