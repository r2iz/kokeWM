// SPDX-License-Identifier: GPL-3.0-or-later
//! The groups and the snap zones of the contract's second stage, as the C# default policy
//! declares them in a nested session (m4-plan E8's `nested_groups_vswitch`, E10's
//! `nested_snap_zones`): Ctrl+Super+arrows slide to another group at Wayfire's 300 ms (kokewm
//! draws the slide frame after frame without a commit of a client), Ctrl+Shift+Super+arrows
//! take the focused window along where it is; a window dragged with Super to an edge or a
//! corner of the output takes the zone's half, quarter or the whole output.
//!
//! The nested kokewm has one output (sway's 1920x1080 at scale 1): the zones of its edges and
//! corners are here; the edges between outputs (`inner_edges`) are the L2 tests' and S8's
//! (s8-snap-grid).

use std::time::Duration;

use kokewm_core::testkit::client::{ClientSurface, ClientToplevel, ShmContents, TestClient};
use kokewm_core::testkit::input_codes::{
    BTN_LEFT, KEY_LEFT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHT,
};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::image::{Rect, RgbImage};
use crate::nested_policy::{CsPolicy, CsSetup, WINDOW, shown};
use crate::pattern_window::BACKGROUND;
use crate::screen;
use crate::stats_log::Outcome;

/// Every animation off but the group switch's, at its default (Wayfire's slide).
const SLIDE_ONLY: &str = "\n[animations]\nopen = \"none\"\nclose = \"none\"\nminimize = \"none\"\n\
                          layer_fade = \"none\"\nstartup = \"none\"\n";
/// Longer than the slide (300 ms).
const SETTLE: Duration = Duration::from_millis(800);
/// The frames a 300 ms slide draws at 60 Hz are 18, of which the first 14 still show some
/// of [`WIDE`] (Wayfire's circle front-loads the 1940 pixels it travels); a switch at once
/// draws one or two.
const MIN_SLIDE_FRAMES: usize = 9;
/// A window almost as wide as the output, whose slide out stays on the screen for most of
/// the slide (a small one leaves it in a frame or two).
const WIDE: (i32, i32) = (1900, 1000);
const SCREEN_TIMEOUT: Duration = Duration::from_secs(10);
const CONFIGURE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a drag waits for the configure that gives a snapped or maximized window its size
/// back (a window that was neither gets none).
const RESTORE_WAIT: Duration = Duration::from_millis(500);
/// Where the windows of the test could show: all but the bottom 80 pixels, where the
/// pointer is put (kokewm draws its cursor in the nested mode).
const WINDOWS_AREA: Rect = Rect {
    x: 0,
    y: 0,
    w: 1920,
    h: 1000,
};
/// Where the pointer waits while the screen is checked.
const POINTER_ASIDE: (f64, f64) = (1900.0, 1060.0);

/// E8: the first group's wide window slides out as the output switches to the second group,
/// over many frames that no client drew, and the second group shows nothing. A window opened
/// there
/// and taken along to the first group shows there with the first one's window, focused, where
/// it was; switching back to the second shows neither.
#[test]
fn nested_groups_vswitch() {
    let setup = CsSetup {
        animations: SLIDE_ONLY,
        ..CsSetup::default_host()
    };
    let mut p = CsPolicy::start_set_up(Artifacts::new("nested_groups_vswitch"), &setup, |_| {});
    let a = p.c.map(WIDE);
    p.expect_corner(a, (0.0, 0.0));

    let before = p.s.stats().len();
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the first group's window leaves the output", |c| {
        !shown(c, a)
    });
    std::thread::sleep(SETTLE);
    let lines = p.s.stats();
    let drawn = lines[before.min(lines.len())..]
        .iter()
        .filter(|line| line.outcome == Outcome::Submitted)
        .count();
    p.s.artifacts.write(
        "slide-frames.txt",
        format!("{drawn} frames after the switch\n"),
    );
    assert!(
        drawn >= MIN_SLIDE_FRAMES,
        "the switch drew {drawn} frames, fewer than {MIN_SLIDE_FRAMES}: see {}",
        p.s.artifacts.dir().display()
    );
    expect_nothing_shown(&mut p);

    let b = p.c.map(WINDOW);
    p.expect_corner(b, (0.0, 0.0));
    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_LEFTMETA, KEY_LEFT])
        .expect("Ctrl+Shift+Super+Left");
    p.c.until(
        "the first group shows its window and the one taken along, focused",
        |c| shown(c, a) && shown(c, b) && c.keyboard_focus() == Some(ClientSurface::Toplevel(b)),
    );
    p.expect_corner(b, (0.0, 0.0));

    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second group shows neither window", |c| {
        !shown(c, a) && !shown(c, b)
    });
    expect_nothing_shown(&mut p);
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}

/// Waits until the screen shows no window (the pointer moved aside).
fn expect_nothing_shown(p: &mut CsPolicy) {
    p.s.sway
        .input()
        .pointer_at(POINTER_ASIDE.0, POINTER_ASIDE.1)
        .expect("a motion");
    let empty = screen::wait_until(&p.s.sway, SCREEN_TIMEOUT, |screen: &RgbImage| {
        screen.count_not(BACKGROUND, WINDOWS_AREA) == 0
    });
    if let Err(last) = &empty {
        p.s.artifacts.write("not-empty.ppm", last.to_ppm());
    }
    assert!(
        empty.is_ok(),
        "the output shows something: see {}",
        p.s.artifacts.dir().display()
    );
}

/// Where a zone puts a window, and the configure it sends.
struct Zone {
    name: &'static str,
    /// Where the pointer lets the window go.
    drop_at: (f64, f64),
    /// The window's place and size there.
    rect: (i32, i32, i32, i32),
    /// The configure's tiled edges (left, right, top, bottom) and maximized state.
    tiled: [bool; 4],
    maximized: bool,
}

/// E10: Super+drag to the left edge, the top right corner, the top edge and the bottom left
/// corner of the output gives the left half, the top right quarter, the whole output
/// (maximized) and the bottom left quarter (DefaultPolicy's Wayfire zones: depth 10, corners
/// 50); a drop on the bottom edge, where no zone is, leaves the window neither tiled nor
/// maximized.
#[test]
fn nested_snap_zones() {
    let mut p = CsPolicy::start(Artifacts::new("nested_snap_zones"));
    let w = p.c.map(WINDOW);
    p.expect_corner(w, (0.0, 0.0));

    let zones = [
        Zone {
            name: "the left edge",
            drop_at: (3.0, 540.0),
            rect: (0, 0, 960, 1080),
            tiled: [true, false, true, true],
            maximized: false,
        },
        Zone {
            name: "the top right corner",
            drop_at: (1916.0, 3.0),
            rect: (960, 0, 960, 540),
            tiled: [false, true, true, false],
            maximized: false,
        },
        Zone {
            name: "the top edge",
            drop_at: (960.0, 3.0),
            rect: (0, 0, 1920, 1080),
            tiled: [false; 4],
            maximized: true,
        },
        Zone {
            name: "the bottom left corner",
            drop_at: (3.0, 1076.0),
            rect: (0, 540, 960, 540),
            tiled: [true, false, false, true],
            maximized: false,
        },
    ];
    let mut grab = (100.0, 75.0);
    for zone in &zones {
        drag_with_super(&mut p, w, grab, zone.drop_at);
        let (x, y, width, height) = zone.rect;
        wait_configured(&mut p, w, zone.name, |c| {
            configured(c, w, (width, height), zone.tiled, zone.maximized)
        });
        p.c.client()
            .ack_configure_and_attach_shm(w, ShmContents::White { width, height })
            .expect("the window takes the zone's size");
        p.expect_corner(w, (f64::from(x), f64::from(y)));
        grab = (
            f64::from(x) + f64::from(width) / 2.0,
            f64::from(y) + f64::from(height) / 2.0,
        );
    }

    drag_with_super(&mut p, w, grab, (960.0, 1076.0));
    wait_configured(
        &mut p,
        w,
        "off the zones, neither tiled nor maximized",
        |c| c.tiled(w) == [false; 4] && c.last_configure(w).is_some_and(|cfg| !cfg.maximized),
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}

/// Waits (round trips to kokewm) until `done` holds of what the client received; a failure
/// shows the configures `toplevel` got.
fn wait_configured(
    p: &mut CsPolicy,
    toplevel: ClientToplevel,
    what: &str,
    mut done: impl FnMut(&TestClient) -> bool,
) {
    let client = p.c.client();
    let reached = poll(CONFIGURE_TIMEOUT, Duration::from_millis(10), || {
        client.roundtrip_blocking().expect("a round trip");
        done(client).then_some(())
    });
    assert!(
        reached.is_some(),
        "{what}: not within {CONFIGURE_TIMEOUT:?}; the configures: {:?}, tiled {:?}",
        client.configures(toplevel),
        client.tiled(toplevel)
    );
}

/// Drags `toplevel` with Super held from `from` to `to` (kokeWM's move of the window under
/// the pointer), as a client that takes each configure: a snapped or maximized window gets
/// its own size back as the move starts, and the client draws it before the drop.
fn drag_with_super(p: &mut CsPolicy, toplevel: ClientToplevel, from: (f64, f64), to: (f64, f64)) {
    let configures = p.c.client().configures(toplevel).len();
    let input = p.s.sway.input();
    input.key(KEY_LEFTMETA, true).expect("Super down");
    input.pointer_at(from.0, from.1).expect("a motion");
    input.button(BTN_LEFT, true).expect("the press");
    let middle = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    input.pointer_at(middle.0, middle.1).expect("a motion");
    let client = p.c.client();
    let restored = poll(RESTORE_WAIT, Duration::from_millis(10), || {
        client.roundtrip_blocking().expect("a round trip");
        client
            .configures(toplevel)
            .get(configures..)?
            .last()
            .cloned()
    });
    if let Some((_, configure)) = restored {
        let (width, height) = configure.size;
        if width > 0 && height > 0 {
            client
                .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
                .expect("the window takes its size back");
            client.roundtrip_blocking().expect("a round trip");
        }
    }
    let input = p.s.sway.input();
    input.pointer_at(to.0, to.1).expect("a motion");
    input.button(BTN_LEFT, false).expect("the release");
    input.key(KEY_LEFTMETA, false).expect("Super up");
}

/// Whether `toplevel`'s latest configure asks for `size`, tiled at `tiled` and `maximized`.
fn configured(
    client: &TestClient,
    toplevel: ClientToplevel,
    size: (i32, i32),
    tiled: [bool; 4],
    maximized: bool,
) -> bool {
    client
        .last_configure(toplevel)
        .is_some_and(|cfg| cfg.size == size && cfg.maximized == maximized)
        && client.tiled(toplevel) == tiled
}
