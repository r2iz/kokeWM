// SPDX-License-Identifier: GPL-3.0-or-later
//! The head's counts of what the loop asked it (judgment-log 146.4, CC-05a) in the TTY loop:
//! every iteration counts once, and a window's commit once, as an iteration with damage by a
//! commit.

use koke_gpu::testing::GpuSlot;

use super::{MAX_ITERATIONS, Session};
use crate::app::frame_counts::FrameCounts;
use crate::app::redraw::DamageCause;
use crate::testkit::client::ShmContents;

/// The iterations with nothing to do before the commit.
const IDLE_ITERATIONS: u64 = 3;

/// The commits of the window that damage counts.
fn commits(c: &FrameCounts) -> u64 {
    c.damaged_by(DamageCause::Commit)
}

/// From the head at rest, a few iterations with nothing to do, then the window's commit,
/// iterated (each frame flipped once the GPU finished it) until the head counts it: the head
/// counts each iteration once, and one with damage, by the commit.
#[test]
fn each_iteration_counts_once_on_the_head() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.until(&mut client, "nothing is left to draw", |s, _| {
        !s.flip_pending() && !s.head().clock.has_work() && !s.app.runtime.state().redraw_pending()
    });
    let before = s.head().counts.clone();

    for _ in 0..IDLE_ITERATIONS {
        s.iterate(Some(&mut client));
    }
    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    let mut iterations = IDLE_ITERATIONS;
    while commits(&s.head().counts) == commits(&before) {
        assert!(
            iterations < IDLE_ITERATIONS + MAX_ITERATIONS as u64,
            "the commit is handed out"
        );
        s.iterate(Some(&mut client));
        iterations += 1;
    }

    let after = s.head().counts.clone();
    assert_eq!(
        (
            after.iterations() - before.iterations(),
            after.damaged() - before.damaged(),
            commits(&after) - commits(&before)
        ),
        (iterations, 1, 1),
        "(iterations, damaged, by a commit): {before:?} {after:?}"
    );
    s.end();
}
