// SPDX-License-Identifier: GPL-3.0-or-later
//! The post-processings of an output's frames in a nested session (m4-plan E18's zoom, E17's
//! fisheye; e2e coverage of the 2026-10-14 record), their trials bypassed
//! (`--debug-no-trial-markers`): Super and the wheel magnify the output about the pointer,
//! easing there frame after frame; Ctrl+Super+F puts Wayfire's lens on about the pointer.
//! Taken back (the wheel down, Ctrl+Super+F again), the output shows as it is, pixel for
//! pixel.
//!
//! The host is sway's 1920x1080 output at scale 1, which kokeWM's window fills at (0, 0);
//! the test's window is the first of the cascade, at (0, 0), and the pointer rests on its
//! middle (kokewm draws its cursor there, magnified with the rest).

use std::time::Duration;

use kokewm_core::testkit::client::SeatEvent;
use kokewm_core::testkit::input_codes::{KEY_F, KEY_LEFTCTRL, KEY_LEFTMETA};

use crate::artifacts::Artifacts;
use crate::image::{Rect, RgbImage};
use crate::input_client::InputClient;
use crate::nested_input::session_with_input;
use crate::nested_session::NestedSession;
use crate::pattern_window::BACKGROUND;
use crate::screen;
use crate::stats_log::Outcome;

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
/// Where the pointer rests: the window's middle.
const MIDDLE: (f64, f64) = (WINDOW.0 as f64 / 2.0, WINDOW.1 as f64 / 2.0);
/// Where kokeWM's cursor may lie around the pointer, within the window.
const CURSOR: Rect = Rect {
    x: MIDDLE.0 as u32 - 32,
    y: MIDDLE.1 as u32 - 32,
    w: 96,
    h: 96,
};
/// Longer than the zoom's and the lens's smoothing (300 ms).
const SETTLE: Duration = Duration::from_millis(800);
/// The frames a 300 ms smoothing draws at 60 Hz are 18; a change at once draws one or two.
const MIN_EASING_FRAMES: usize = 9;

/// A session with the trials bypassed, the window mapped and the pointer on its middle, the
/// screen showing it as it is.
fn window_under_the_pointer(name: &str) -> (NestedSession, InputClient) {
    let mut s = session_with_input(Artifacts::new(name), &["--debug-no-trial-markers"]);
    let mut c = InputClient::connect(&s.kokewm);
    c.map(WINDOW);
    s.sway
        .input()
        .pointer_at(MIDDLE.0, MIDDLE.1)
        .expect("a motion");
    expect_screen(
        &s,
        "the window shows as it is",
        "mapped",
        shows_the_window_as_it_is,
    );
    (s, c)
}

/// Whether `screen` shows the window as it is at the top left and nothing else, but for the
/// cursor on its middle.
fn shows_the_window_as_it_is(screen: &RgbImage) -> bool {
    screen.count_not(WHITE, WINDOW_RECT) == screen.count_not(WHITE, CURSOR)
        && screen.count_not(BACKGROUND, WHOLE) == screen.count_not(BACKGROUND, WINDOW_RECT)
}

/// The white pixels of `screen` outside the window's rest.
fn white_outside(screen: &RgbImage) -> usize {
    screen.count_where(WHOLE, |p| p == WHITE) - screen.count_where(WINDOW_RECT, |p| p == WHITE)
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

/// The frames submitted after the first `before` stats lines, once `SETTLE` passed.
fn frames_since(s: &NestedSession, before: usize) -> usize {
    std::thread::sleep(SETTLE);
    let lines = s.stats();
    lines[before.min(lines.len())..]
        .iter()
        .filter(|line| line.outcome == Outcome::Submitted)
        .count()
}

/// Wheel clicks up: 7 of 15 logical pixels at Wayfire's `speed` 0.01 magnify by 2.05.
const ZOOM_IN: i32 = -7;
/// Wheel clicks down: back to 1 and past it (the zoom stops at 1).
const ZOOM_OUT: i32 = 10;
/// The white pixels the window shows magnified by 2.05 about its middle at least: its
/// 820x615 (less the magnified cursor), clipped at the output's top left to 610x457.
const MIN_ZOOMED_WHITE: usize = 240_000;

/// E18: Super and the wheel up over the window magnify the output about the pointer by 2.05,
/// easing there over many frames; the client gets none of the scroll. The wheel down takes it
/// back: the window shows as it is.
#[test]
fn nested_zoom_wheel() {
    let (mut s, mut c) = window_under_the_pointer("nested_zoom_wheel");
    let before = s.stats().len();
    let input = s.sway.input();
    input.key(KEY_LEFTMETA, true).expect("Super down");
    input.wheel(ZOOM_IN).expect("the wheel up");
    input.key(KEY_LEFTMETA, false).expect("Super up");
    let drawn = frames_since(&s, before);
    s.artifacts.write(
        "zoom-frames.txt",
        format!("{drawn} frames after the wheel\n"),
    );
    expect_screen(&s, "the output shows magnified", "zoomed", |screen| {
        screen.count_where(WHOLE, |p| p == WHITE) >= MIN_ZOOMED_WHITE
    });
    assert!(
        drawn >= MIN_EASING_FRAMES,
        "the zoom drew {drawn} frames, fewer than {MIN_EASING_FRAMES}: see {}",
        s.artifacts.dir().display()
    );
    c.client().roundtrip_blocking().expect("a round trip");
    assert!(
        !c.client()
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Axis { .. })),
        "the client got the scroll: {:?}",
        c.client().seat_events()
    );

    let input = s.sway.input();
    input.key(KEY_LEFTMETA, true).expect("Super down");
    input.wheel(ZOOM_OUT).expect("the wheel down");
    input.key(KEY_LEFTMETA, false).expect("Super up");
    expect_screen(
        &s,
        "the output shows as it is again",
        "back",
        shows_the_window_as_it_is,
    );
    s.close_from_host();
}

/// The white pixels outside the window's rest that Wayfire's lens (radius 450, zoom 7) on its
/// middle shows at least: it magnifies the window past its edges.
const MIN_LENSED_WHITE: usize = 5_000;

/// E17: Ctrl+Super+F puts the lens on about the pointer, easing on over many frames: the
/// window shows magnified past its edges. Again, the lens comes off: the window shows as it
/// is.
#[test]
fn nested_fisheye_lens() {
    let (mut s, _c) = window_under_the_pointer("nested_fisheye_lens");
    let before = s.stats().len();
    s.sway
        .input()
        .key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_F])
        .expect("Ctrl+Super+F");
    let drawn = frames_since(&s, before);
    s.artifacts
        .write("lens-frames.txt", format!("{drawn} frames after the key\n"));
    expect_screen(&s, "the lens magnifies the window", "lensed", |screen| {
        white_outside(screen) >= MIN_LENSED_WHITE
    });
    assert!(
        drawn >= MIN_EASING_FRAMES,
        "the lens drew {drawn} frames, fewer than {MIN_EASING_FRAMES}: see {}",
        s.artifacts.dir().display()
    );

    s.sway
        .input()
        .key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_F])
        .expect("Ctrl+Super+F");
    expect_screen(&s, "the lens comes off", "off", shows_the_window_as_it_is);
    s.close_from_host();
}
