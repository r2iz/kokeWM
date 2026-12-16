// SPDX-License-Identifier: GPL-3.0-or-later
//! Wayfire's grid as the C# default policy declares it from the contract's second stage
//! (m4-plan E11; the e2e `nested_grid_keys`): Super and the arrows or the keypad's digits put
//! the focused window into a slot of its output (Up maximizes, Down gives the place back,
//! keypad 0 too), each move cross-fading over 300 ms from a snapshot of the window's old
//! contents into its new ones, which kokewm draws frame after frame without a commit of the
//! client (the heavy effects' trial markers bypassed).
//!
//! The nested kokewm has one output (sway's 1920x1080 at scale 1), whose usable area is the
//! whole of it: its halves are 960 wide, its quarters 960x540.

use std::time::Duration;

use kokewm_core::testkit::client::{ClientToplevel, ShmContents};
use kokewm_core::testkit::input_codes::{
    KEY_DOWN, KEY_KP0, KEY_KP7, KEY_LEFTMETA, KEY_RIGHT, KEY_UP,
};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::census;
use crate::nested_policy::{CsPolicy, CsSetup, WINDOW};
use crate::stats_log::Outcome;

/// Longer than the crossfade (300 ms).
const SETTLE: Duration = Duration::from_millis(800);
/// The frames a 300 ms crossfade draws at 60 Hz are 18; a move at once draws one or two.
const MIN_CROSSFADE_FRAMES: usize = 9;
/// How long the first move's snapshot is looked for after the client drew the new size: the
/// crossfade that draws from it lasts 300 ms.
const SNAPSHOT_WAIT: Duration = Duration::from_millis(250);

/// A slot the grid's keys put the window in.
struct Slot {
    keys: &'static [u32],
    name: &'static str,
    /// The window's place and size there.
    rect: (i32, i32, i32, i32),
    maximized: bool,
}

/// E11: from its first place (0, 0) the window goes to the right half (Super+Right), the top
/// left quarter (Super+keypad 7), the whole output maximized (Super+Up), back out of the
/// maximize where it was (Super+Down), and back to its first place (Super+keypad 0); the
/// client takes each configure with a buffer of its size, and each move cross-fades over many
/// frames. The first move's crossfade draws from a snapshot of the window. Every request of
/// the policy's was answered in time.
#[test]
fn nested_grid_keys() {
    let setup = CsSetup {
        args: &["--debug-no-trial-markers"],
        ..CsSetup::default_host()
    };
    let mut p = CsPolicy::start_set_up(Artifacts::new("nested_grid_keys"), &setup, |_| {});
    let w = p.c.map(WINDOW);
    p.expect_corner(w, (0.0, 0.0));

    let slots = [
        Slot {
            keys: &[KEY_LEFTMETA, KEY_RIGHT],
            name: "the right half",
            rect: (960, 0, 960, 1080),
            maximized: false,
        },
        Slot {
            keys: &[KEY_LEFTMETA, KEY_KP7],
            name: "the top left quarter",
            rect: (0, 0, 960, 540),
            maximized: false,
        },
        Slot {
            keys: &[KEY_LEFTMETA, KEY_UP],
            name: "the whole output, maximized",
            rect: (0, 0, 1920, 1080),
            maximized: true,
        },
        Slot {
            keys: &[KEY_LEFTMETA, KEY_DOWN],
            name: "out of the maximize, where it was",
            rect: (0, 0, 960, 540),
            maximized: false,
        },
        Slot {
            keys: &[KEY_LEFTMETA, KEY_KP0],
            name: "its first place",
            rect: (0, 0, WINDOW.0, WINDOW.1),
            maximized: false,
        },
    ];
    let mut frames = Vec::new();
    for (n, slot) in slots.iter().enumerate() {
        p.s.sway
            .input()
            .key_combo(slot.keys)
            .expect("the grid's keys");
        let (x, y, width, height) = slot.rect;
        p.c.until(&format!("{}: its configure", slot.name), |c| {
            c.last_configure(w)
                .is_some_and(|cfg| cfg.size == (width, height) && cfg.maximized == slot.maximized)
        });
        let before = p.s.stats().len();
        take_size(&mut p, w, (width, height));
        if n == 0 {
            let snapshot = poll(SNAPSHOT_WAIT, Duration::from_millis(5), || {
                (census(&p.s.sway, &p.s.kokewm).get("gpu.image.snapshot") > Some(&0)).then_some(())
            });
            assert!(
                snapshot.is_some(),
                "{}: no snapshot while the window cross-fades: see {}",
                slot.name,
                p.s.artifacts.dir().display()
            );
        }
        std::thread::sleep(SETTLE);
        let lines = p.s.stats();
        let drawn = lines[before.min(lines.len())..]
            .iter()
            .filter(|line| line.outcome == Outcome::Submitted)
            .count();
        frames.push(format!("{}: {drawn} frames", slot.name));
        p.expect_corner(w, (f64::from(x), f64::from(y)));
        assert!(
            drawn >= MIN_CROSSFADE_FRAMES,
            "{}: the move drew {drawn} frames, fewer than {MIN_CROSSFADE_FRAMES}: see {}",
            slot.name,
            p.s.artifacts.dir().display()
        );
    }
    p.s.artifacts
        .write("crossfade-frames.txt", frames.join("\n") + "\n");
    assert!(
        !p.s.kokewm
            .log()
            .contains("cannot copy a window's or panel's last contents"),
        "every snapshot was copied: see {}",
        p.s.artifacts.dir().display()
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}

/// The client takes `toplevel`'s latest configure with a white buffer of `size`.
fn take_size(p: &mut CsPolicy, toplevel: ClientToplevel, (width, height): (i32, i32)) {
    let client = p.c.client();
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the window takes its slot's size");
    client.roundtrip_blocking().expect("a round trip");
}
