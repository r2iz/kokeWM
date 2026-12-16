// SPDX-License-Identifier: GPL-3.0-or-later
//! Mouselook through the host (M2 D5; m2-plan 2.1 item 5): a client of the nested kokewm
//! locks the pointer on its window, and the mouse's motions, made by sway's virtual pointer,
//! reach it as relative motions (sway's relative pointer, then kokewm's) while its pointer
//! stays where it was locked.
//!
//! The setting is `nested_input`'s: sway's layout is kokeWM's output, and the first window
//! goes to (0, 0).

use kokewm_core::testkit::client::{ConstraintEvent, ConstraintLifetime, RelativeMotion};

use crate::artifacts::Artifacts;
use crate::input_client::InputClient;
use crate::nested_input::session_with_input;

const WINDOW: (i32, i32) = (200, 150);

fn rel(dx: f64, dy: f64) -> RelativeMotion {
    RelativeMotion {
        dx,
        dy,
        dx_unaccel: dx,
        dy_unaccel: dy,
    }
}

/// The lock holds from the first motion on the window, and every motion after it reaches
/// the client whole, without moving its pointer.
#[test]
fn nested_mouselook_locks_the_pointer_and_hears_the_mouse() {
    let mut s = session_with_input(
        Artifacts::new("nested_mouselook_locks_the_pointer_and_hears_the_mouse"),
        &[],
    );
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);
    c.client()
        .create_relative_pointer()
        .expect("kokewm offers relative pointers");
    s.sway.input().pointer_at(50.0, 50.0).expect("a motion");
    c.until("the pointer is on the window at (50, 50)", |c| {
        c.pointer_position() == Some((Some(window), (50.0, 50.0)))
    });
    let lock = c
        .client()
        .lock_pointer(window, None, ConstraintLifetime::Persistent)
        .expect("kokewm offers pointer constraints");
    c.until("kokewm took the lock request", |c| {
        c.constraint_events(lock).is_empty()
    });

    let input = s.sway.input();
    for (dx, dy) in [(10.0, 5.0), (-30.0, 20.0), (7.0, -3.0)] {
        input.pointer_by(dx, dy).expect("a mouse motion");
    }

    let heard = [rel(10.0, 5.0), rel(-30.0, 20.0), rel(7.0, -3.0)];
    c.until("the client hears the three motions", |c| {
        c.relative_motions() == heard
    });
    assert_eq!(
        c.client().constraint_events(lock),
        [ConstraintEvent::Locked]
    );
    assert_eq!(
        c.client().pointer_position(),
        Some((Some(window), (50.0, 50.0))),
        "the locked pointer stays"
    );
}
