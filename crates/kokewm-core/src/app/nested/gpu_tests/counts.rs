// SPDX-License-Identifier: GPL-3.0-or-later
//! The output's counts of what the loop asked it (judgment-log 146.4, CC-05a) in the nested
//! loop: every iteration counts once, and a window's commit once, as an iteration with damage
//! by a commit; a hidden window's commit asks nothing (146.5). That a commit without a buffer is no attempt is
//! `stats_lines_name_the_host_commit_of_their_frame`'s.

use koke_gpu::testing::GpuSlot;
use koke_time::Clock as _;

use super::{MAX_ITERATIONS, Session};
use crate::app::clock::MonotonicClock;
use crate::app::frame_counts::FrameCounts;
use crate::app::policy::bridge::Effect;
use crate::app::redraw::DamageCause;
use crate::testkit::client::ShmContents;
use crate::testkit::fake_wl_host::HostScript;
use crate::wm::ops::WmOp;

/// The iterations with nothing to do before the commit.
const IDLE_ITERATIONS: u64 = 3;

/// The commits of the window that damage counts.
fn commits(c: &FrameCounts) -> u64 {
    c.damaged_by(DamageCause::Commit)
}

/// From the output at rest (the window drawn), a few iterations with nothing to do, then the
/// window's commit, iterated until the output counts it: the output counts each iteration
/// once, and one with damage, by the commit (whether the host lets a frame be drawn or not).
#[test]
fn each_iteration_counts_once_on_the_output() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    s.host.script(HostScript::FrameDone);
    s.until(&mut client, "the window is drawn", |s, _| {
        s.buffer_commits().len() == 2
    });
    s.until(&mut client, "nothing is left to draw", |s, _| {
        !s.app.runtime.state().redraw_pending()
    });
    let before = s.app.counts.clone();

    for _ in 0..IDLE_ITERATIONS {
        s.iterate(Some(&mut client));
    }
    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    let mut iterations = IDLE_ITERATIONS;
    while commits(&s.app.counts) == commits(&before) {
        assert!(
            iterations < IDLE_ITERATIONS + MAX_ITERATIONS as u64,
            "the commit is handed out"
        );
        s.iterate(Some(&mut client));
        iterations += 1;
    }

    let after = s.app.counts.clone();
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

/// Judgment-log 146.5 (J-11879): a hidden window's commit asks the output for nothing: its
/// commit counts no damage by a commit and the output presents nothing for it; the fallback
/// answers its frame callback. The measure starts once the hide's own frame callback was
/// answered (146.6, PC-06b), so that the answer waited for is the measured commit's, and once
/// the host told that the hide's frame showed: the fake host offers wp_presentation, so the
/// output knows what its screen shows only from the host's presentation feedback, and until
/// then any window's commit asks it (`app::drawn_roots`). That answer is due at the
/// fallback's next tick, a second after the hide's: the test hands the fallback its deadline
/// rather than waiting for it (RC-03).
#[test]
fn a_hidden_windows_commit_draws_nothing() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    s.host.script(HostScript::FrameDone);
    s.until(&mut client, "the window is drawn", |s, _| {
        s.buffer_commits().len() == 2
    });
    let state = s.app.runtime.state_mut();
    let id = state
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("the window");
    state.apply_effect(Effect::Wm(WmOp::SetHidden(id, true)));
    let shown_done = client.frames_done(toplevel);
    client
        .request_frame(toplevel)
        .expect("the commit the hide applies with");
    s.host.script(HostScript::FrameDone);
    s.until(
        &mut client,
        "the hide's callback is answered and nothing is left to draw",
        |s, c| {
            c.frames_done(toplevel) > shown_done
                && !s.app.runtime.state().redraw_pending()
                && s.app.render_target.is_none()
        },
    );
    let output = s.app.output_id;
    let time = MonotonicClock.now().since_origin();
    s.until(
        &mut client,
        "the host told of the frames up to the hide's: none holds the window",
        |s, _| {
            // Each step tells the oldest commit's, as the fake host pops them (a real host may
            // tell them in another order; the product takes any).
            s.host.script(HostScript::PresentFeedback {
                time,
                refresh_ns: 16_666_667,
                seq: 1,
                flags: 0,
            });
            let state = s.app.runtime.state();
            state.drawn_roots.outputs_showing(id, [output]).is_empty()
                && !state.redraw_pending()
                && s.app.render_target.is_none()
        },
    );
    let before = s.app.counts.clone();
    let presents = s.buffer_commits().len();
    let done = client.frames_done(toplevel);

    client
        .request_frame(toplevel)
        .expect("a hidden window's commit");
    let token = client.sync();
    s.until(
        &mut client,
        "the commit is taken, nothing is left to draw and the fallback holds its callback",
        |s, c| {
            c.is_synced(token)
                && !s.app.runtime.state().redraw_pending()
                && s.app.render_target.is_none()
                && s.app.runtime.state().frame_callbacks_deadline().is_some()
        },
    );

    let after = s.app.counts.clone();
    assert_eq!(
        commits(&after) - commits(&before),
        0,
        "{before:?} {after:?}"
    );
    assert_eq!(s.buffer_commits().len(), presents, "nothing is presented");
    assert_eq!(
        client.frames_done(toplevel),
        done,
        "neither the output nor the host answers it"
    );
    let state = s.app.runtime.state_mut();
    let due = state
        .frame_callbacks_deadline()
        .expect("the fallback's deadline");
    state.frame_callbacks_due(due);
    s.iterate(Some(&mut client));
    assert_eq!(
        client.frames_done(toplevel),
        done + 1,
        "the fallback answers it at its deadline"
    );
    s.end();
}
