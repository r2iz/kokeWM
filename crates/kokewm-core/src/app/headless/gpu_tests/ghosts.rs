// SPDX-License-Identifier: GPL-3.0-or-later
//! Closed windows' ghosts in the headless mode on the real GPU (M4 N4; m4-plan 3 の 34, 37,
//! 4.4, 4.7): a window that closes is drawn on from a snapshot of its last contents to the
//! end of its transition, without a commit of its client; the snapshot reads the client's
//! buffer, which is held until the submission that copies it completes; and the ghost ends
//! early, letting its image go, when the session locks or the device is lost. A window
//! kokeWM decorates keeps its decoration in its ghost (judgment-log 139).

use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_gpu::census_keys::{DEVICES, IMAGE_LAYER, IMAGE_SNAPSHOT};
use koke_gpu::testing::GpuTestEnv;
use koke_render::reference::Image8;

use super::counts::each_output_showed;
use super::losses::{Untimed, window_ids};
use super::{Session, WINDOW};
use crate::app::frame_counts::Attempt;
use crate::app::ipc::IpcTarget as _;
use crate::app::policy::bridge::Effect;
use crate::fx::{EffectKind, EffectParams, TransitionDefaults, TransitionSpec, Trigger};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::wm::ops::WmOp;

/// Windows close fading out for `ms`.
pub(super) fn closing_fade(s: &mut Session, ms: u64) {
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::Close,
        Some(TransitionSpec {
            effect: EffectKind::Fade,
            duration: Duration::from_millis(ms),
            curve: koke_anim::Curve::wf_linear(),
            params: None,
        }),
    );
    s.app.runtime.state_mut().set_transition_defaults(defaults);
}

/// Maps a white window whose frame's corner is at `at`.
fn map_at(s: &mut Session, client: &mut TestClient, at: (f64, f64)) -> ClientToplevel {
    let toplevel = s.map_white_window(client);
    let id = *window_ids(s).last().expect("the window");
    let state = s.app.runtime.state_mut();
    let size = state.windows().rect(id).expect("placed").size();
    let to = Rect::new(Point::new(at.0, at.1), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, to)));
    settles_after_a_frame(s, client);
    toplevel
}

/// Waits for what was asked of the outputs to be drawn, and for them to have nothing left to draw.
fn settles_after_a_frame(s: &mut Session, client: &mut TestClient) {
    let before = s.app.stop.frames();
    s.until(client, "a frame", |s, _| s.app.stop.frames() > before);
    s.until(client, "the outputs settle", |s, _| s.settled());
}

/// Minimizes the last window into a taskbar's `target`, or restores it, in `ms`.
pub(super) fn minimize(s: &mut Session, on: bool, target: Rect<f64, GlobalLogical>, ms: u64) {
    let id = *window_ids(s).last().expect("the window");
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::Minimize,
        Some(TransitionSpec {
            effect: EffectKind::Squeezimize,
            duration: Duration::from_millis(ms),
            curve: koke_anim::Curve::wf_linear(),
            params: Some(EffectParams::Squeezimize {
                target: Some(target),
            }),
        }),
    );
    let state = s.app.runtime.state_mut();
    state.set_transition_defaults(defaults);
    state.apply_effect(Effect::Wm(WmOp::SetMinimized(id, on)));
    state.redraw_moved();
}

/// How many pixels of `image` are not black.
fn lit(image: &Image8) -> usize {
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (y * image.stride + x * 4) as usize))
        .filter(|&at| image.bytes[at..at + 3].iter().any(|&b| b > 0))
        .count()
}

/// How often each output came to a frame, whether it drew one or not.
fn attempts(s: &Session) -> Vec<u64> {
    let counts = s.app.frame_counts().into_iter();
    counts
        .map(|(_, c)| Attempt::ALL.into_iter().map(|a| c.attempts(a)).sum())
        .collect()
}

/// The pixels of the window's place on output 0 (its corner at the origin) that are not
/// black: what shows of the window or of its ghost.
fn lit_pixels(image: &Image8) -> usize {
    let (w, h) = (WINDOW.0 as u32, WINDOW.1 as u32);
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let at = (y * image.stride + x * 4) as usize;
            image.bytes[at..at + 3].iter().any(|&b| b > 0)
        })
        .count()
}

/// The snapshot images leased (the ghosts' images alive), after the idle maintenance gave
/// back what it could.
fn snapshots(s: &mut Session) -> u64 {
    s.app.runtime.maintain_for_test().expect("maintain");
    s.app
        .runtime
        .state()
        .census()
        .snapshot()
        .count(IMAGE_SNAPSHOT)
}

/// The layer images leased (a decorated ghost's image among them: judgment-log 139), after
/// the idle maintenance gave back what it could.
fn layers(s: &mut Session) -> u64 {
    s.app.runtime.maintain_for_test().expect("maintain");
    s.app.runtime.state().census().snapshot().count(IMAGE_LAYER)
}

/// Iterates `n` times.
fn iterate_n(s: &mut Session, client: &mut TestClient, n: usize) {
    for _ in 0..n {
        s.iterate(Some(client));
    }
}

/// A window that closes (its client unmaps it, or destroys its toplevel) is drawn on as a
/// ghost that fades out, frame after frame without a commit of its client, from a snapshot
/// of its last contents; then the outputs draw nothing more, nothing of it shows, and the
/// snapshot's image goes back to the pool. Closed at once, nothing of it is drawn after the
/// close (the red side: no ghost).
#[test]
fn a_closed_window_is_drawn_as_a_fading_ghost_then_nothing() {
    let env = GpuTestEnv::new("a_closed_window_is_drawn_as_a_fading_ghost_then_nothing");
    let second = env.second_device();
    for (destroy, fade) in [(false, true), (true, true), (false, false)] {
        let mut s = Session::start(&env, &[]);
        if fade {
            closing_fade(&mut s, 300);
        }
        let mut client = s.connect();
        s.until(&mut client, "the outputs settle", |s, _| s.settled());
        let toplevel = s.map_white_window(&mut client);
        assert_eq!(snapshots(&mut s), 0);
        let before = s.app.stop.frames();

        if destroy {
            client
                .destroy_toplevel(toplevel)
                .expect("the toplevel goes");
        } else {
            client.unmap(toplevel).expect("the window unmaps");
        }
        s.until(&mut client, "a frame after the close", |s, _| {
            s.app.stop.frames() > before && s.settled() || s.app.stop.frames() > before + 1
        });
        let shown = lit_pixels(&s.screen(0, &second));
        if fade {
            assert!(shown > 0, "destroy {destroy}: the ghost shows");
            assert_eq!(snapshots(&mut s), 1, "its image");
        } else {
            assert_eq!(shown, 0, "red: closed at once, nothing shows");
            assert_eq!(snapshots(&mut s), 0);
        }
        s.until(&mut client, "the outputs settle", |s, _| s.settled());
        let drawn = s.app.stop.frames() - before;
        if fade {
            // 300 ms at 60 Hz is 18 frames.
            assert!(drawn >= 12, "destroy {destroy}: {drawn} frames");
        }
        let quiet = s.app.stop.frames();
        iterate_n(&mut s, &mut client, 20);
        assert_eq!(s.app.stop.frames(), quiet, "a quiet desktop draws nothing");
        assert_eq!(lit_pixels(&s.screen(0, &second)), 0, "nothing of it shows");
        assert_eq!(snapshots(&mut s), 0, "the image went back to the pool");
        drop(client);
        s.end();
    }
    drop(second);
    env.finish();
}

/// A window that rests on the second output closes on its way back there out of a taskbar on the
/// first: its ghost goes on from there, and the second output, which shows nothing of it yet,
/// draws it when it comes. It closes another when the simulation jumped, which ends a ghost (a loop
/// slower than `MAX_SIM_ADVANCE`).
#[test]
fn a_ghost_is_drawn_on_the_output_it_comes_to() {
    let env = GpuTestEnv::new("a_ghost_is_drawn_on_the_output_it_comes_to");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let ghosts = |s: &Session| s.app.runtime.state().fx_under_way().ghosts;
    let jumps = |s: &mut Session| s.app.runtime.state_mut().fx_mut().sim_jumps();
    let fx = s.app.runtime.state_mut().fx_mut();
    fx.set_cpu_meter(std::rc::Rc::new(Untimed));
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let mut came = false;
    for _ in 0..10 {
        // The second output's 80 x 60 logical px are right of the first's 320.
        let toplevel = map_at(&mut s, &mut client, (328.0, 6.0));
        assert!(lit(&s.screen(1, &second)) > 0, "it rests there");
        let at = Size::new(24.0, 8.0).expect("a size");
        let taskbar = Rect::new(Point::new(20.0, 220.0), at).expect("a target");
        minimize(&mut s, true, taskbar, 100);
        settles_after_a_frame(&mut s, &mut client);
        assert_eq!(lit(&s.screen(1, &second)), 0, "in the taskbar");
        // Past the time of every frame drawn: one for a time before the restore does not see it.
        iterate_n(&mut s, &mut client, 20);

        let jumped = jumps(&mut s);
        let before = s.app.stop.frames();
        minimize(&mut s, false, taskbar, 20_000);
        s.until(&mut client, "a frame of the restore", |s, _| {
            s.app.stop.frames() > before + 2
        });
        closing_fade(&mut s, 1_000);
        client.unmap(toplevel).expect("the window unmaps");
        let (mut iterations, mut first, mut then) = (0, None, 0);
        s.until(&mut client, "its image", |s, _| ghosts(s) == 1);
        while ghosts(&s) == 1 {
            s.iterate(Some(&mut client));
            iterations += 1;
            let shown = lit(&s.screen(1, &second));
            first.get_or_insert(shown);
            then = then.max(shown);
            assert!(iterations < super::MAX_ITERATIONS, "it ends");
        }
        s.until(&mut client, "the outputs settle", |s, _| s.settled());
        assert_eq!(lit(&s.screen(1, &second)), 0, "and erases it");
        came = first == Some(0) && then > 100;
        if came {
            break;
        }
        let what = format!("{first:?}, then {then} pixels in {iterations} iterations");
        let jumped = jumps(&mut s) - jumped;
        assert!(jumped > 0, "the second output draws it: {what}");
        eprintln!("the simulation jumped {jumped} times: {what}");
    }
    assert!(came, "the simulation jumped in every ghost");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A window that fades out where it rests on the first output: the second comes to no frame for
/// its ghost.
#[test]
fn a_ghost_that_stays_draws_nothing_on_the_next_output() {
    let env = GpuTestEnv::new("a_ghost_that_stays_draws_nothing_on_the_next_output");
    let mut s = Session::start(&env, &[]);
    let fx = s.app.runtime.state_mut().fx_mut();
    fx.set_cpu_meter(std::rc::Rc::new(Untimed));
    closing_fade(&mut s, 600);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let toplevel = map_at(&mut s, &mut client, (40.0, 40.0));
    let before = attempts(&s);
    client.unmap(toplevel).expect("the window unmaps");
    s.until(&mut client, "its ghost", |s, _| {
        s.app.runtime.state().fx_under_way().ghosts == 1
    });
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    assert_eq!(s.app.runtime.state().fx_under_way().ghosts, 0);
    let after = attempts(&s).into_iter().zip(before);
    let after: Vec<_> = after.map(|(after, before)| after - before).collect();
    // 600 ms are 36 frames of the first and 18 of the second; the close asks both once.
    assert!(after[0] >= 24, "{after:?}");
    assert!(after[1] <= 3, "{after:?}");
    drop(client);
    s.end();
    env.finish();
}

/// m4-plan 3 の 34: the buffer a closing window last showed is read by its snapshot, so it
/// is held until the submission that copies it completes, though Smithay lets go of it at
/// the unmap. Closed at once (no snapshot), the buffer is released at the unmap (the red
/// side). The GPU is slowed down (30 ms a frame) so that the submission runs a while.
#[test]
fn a_closing_windows_buffer_is_held_until_its_snapshot_is_copied() {
    let env = GpuTestEnv::new("a_closing_windows_buffer_is_held_until_its_snapshot_is_copied");
    for fade in [true, false] {
        let mut s = Session::start(&env, &["--debug-gpu-delay", "30"]);
        if fade {
            closing_fade(&mut s, 300);
        }
        let mut client = s.connect();
        s.until(&mut client, "the outputs settle", |s, _| s.settled());
        let toplevel = s.map_white_window(&mut client);
        let buffer = client.shm_buffer(toplevel).expect("its buffer");
        assert!(!client.is_released(buffer));

        client.unmap(toplevel).expect("the window unmaps");
        s.iterate(Some(&mut client));
        s.iterate(Some(&mut client));
        if !fade {
            assert!(client.is_released(buffer), "red: nothing reads it");
            drop(client);
            s.end();
            continue;
        }
        assert!(!client.is_released(buffer), "the snapshot reads it");
        let mut held_until = None;
        s.until(&mut client, "the buffer is released", |s, c| {
            if held_until.is_none()
                && s.app
                    .runtime
                    .state()
                    .census()
                    .snapshot()
                    .count(crate::vk_smithay::renderer::generation::OFFSCREEN_PENDING)
                    == 0
            {
                held_until = Some(s.app.runtime.last_submitted());
            }
            c.is_released(buffer)
        });
        let held_until = held_until.expect("a submission copied it");
        assert!(
            s.app.runtime.completed().expect("the timeline") >= held_until,
            "released once the copy completed"
        );
        drop(client);
        s.end();
    }
    env.finish();
}

/// The bounds (left, top, right, bottom) of the pixels of `image` that are white or nearly:
/// a window's white surfaces, or their ghost at the start of a long fade. kokeWM's
/// decoration has none.
fn white_bounds(image: &Image8) -> Option<(u32, u32, u32, u32)> {
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for y in 0..image.height {
        for x in 0..image.width {
            let at = (y * image.stride + x * 4) as usize;
            if image.bytes[at..at + 3].iter().all(|&b| b >= 0xe0) {
                bounds = Some(bounds.map_or((x, y, x + 1, y + 1), |(l, t, r, b)| {
                    (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1))
                }));
            }
        }
    }
    bounds
}

/// A window that kokeWM decorates leaves the ghost of its surfaces where they were, inside
/// its decoration, which its ghost keeps (judgment-log 139: before, the decoration went with
/// the window): its frame's corner is not its surfaces', and the ghost's image is the layer
/// composed of its snapshot and its decoration (the snapshot went back once composed).
#[test]
fn a_decorated_windows_ghost_is_where_its_surfaces_were() {
    let env = GpuTestEnv::new("a_decorated_windows_ghost_is_where_its_surfaces_were");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    closing_fade(&mut s, 5_000);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let (width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    client.request_frame(toplevel).expect("a frame request");
    s.until(
        &mut client,
        "the window's frame callback is done",
        |_, c| c.frames_done(toplevel) >= 1,
    );
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let shown = s.screen(0, &second);
    let surfaces = white_bounds(&shown).expect("the window shows");
    // The decoration's pixel at the top-left of the surfaces.
    let corner = ((surfaces.1 - 1) * shown.stride + (surfaces.0 - 1) * 4) as usize;
    let decoration = |image: &Image8| image.bytes[corner..corner + 3].iter().any(|&b| b > 0);
    assert!(decoration(&shown), "its frame is around its surfaces");

    let before = s.app.stop.frames();
    client.unmap(toplevel).expect("the window unmaps");
    s.until(&mut client, "frames after the close", |s, _| {
        s.app.stop.frames() > before + 2
    });
    assert_eq!(s.app.runtime.state().fx_under_way().ghosts, 1, "its ghost");
    assert_eq!(
        (layers(&mut s), snapshots(&mut s)),
        (1, 0),
        "its image, a layer (layers, snapshots)"
    );
    let shown = s.screen(0, &second);
    assert_eq!(
        white_bounds(&shown),
        Some(surfaces),
        "the ghost is where the surfaces were"
    );
    assert!(decoration(&shown), "the ghost keeps the decoration");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// m4-plan 3 の 37: while every output is dark, a window closes at once: nothing would show
/// its ghost, and no frame would copy its seed, which would hold its client's buffer until
/// an output lights again. (The headless mode draws on regardless; only the ghost is
/// looked for.)
#[test]
fn a_window_closing_while_every_output_is_dark_leaves_no_ghost() {
    let env = GpuTestEnv::new("a_window_closing_while_every_output_is_dark_leaves_no_ghost");
    let mut s = Session::start(&env, &[]);
    closing_fade(&mut s, 5_000);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let toplevel = s.map_white_window(&mut client);
    let heads: Vec<_> = s.app.heads.iter().map(|h| h.id).collect();
    for id in heads {
        s.app.runtime.state_mut().set_output_lit(id, false);
    }

    client.unmap(toplevel).expect("the window unmaps");
    iterate_n(&mut s, &mut client, 5);
    assert_eq!(snapshots(&mut s), 0, "no ghost");
    drop(client);
    s.end();
    env.finish();
}

/// m4-plan 4.8: the session locking ends every ghost at once (no snapshot pass runs under
/// the lock), and a window that closes while it is locked leaves none.
#[test]
fn the_lock_ends_the_ghosts() {
    let env = GpuTestEnv::new("the_lock_ends_the_ghosts");
    let mut s = Session::start(&env, &[]);
    closing_fade(&mut s, 5_000);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let first = s.map_white_window(&mut client);
    let second_window = s.map_white_window(&mut client);
    client.unmap(first).expect("the first window unmaps");
    iterate_n(&mut s, &mut client, 5);
    assert_eq!(snapshots(&mut s), 1, "its ghost");

    client.lock_session().expect("a lock");
    s.until(&mut client, "the session locks", |_, c| c.is_locked());
    iterate_n(&mut s, &mut client, 5);
    assert_eq!(snapshots(&mut s), 0, "the lock ended the ghost");
    client
        .unmap(second_window)
        .expect("the second window unmaps");
    iterate_n(&mut s, &mut client, 5);
    assert_eq!(snapshots(&mut s), 0, "no ghost under the lock");
    drop(client);
    s.end();
    env.finish();
}

/// m4-plan 4.7: a ghost's snapshot is its renderer's: a device loss while it runs ends the
/// ghost, the rebuild keeps no old device, and nothing of the ghost shows after.
#[test]
fn a_device_loss_ends_the_ghosts() {
    let env = GpuTestEnv::new("a_device_loss_ends_the_ghosts");
    let second = env.second_device();
    let mut s = Session::start(&env, &["--debug-allow-gpu-lost"]);
    closing_fade(&mut s, 5_000);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let toplevel = s.map_white_window(&mut client);
    client.unmap(toplevel).expect("the window unmaps");
    iterate_n(&mut s, &mut client, 5);
    assert_eq!(snapshots(&mut s), 1, "its ghost");
    assert!(lit_pixels(&s.screen(0, &second)) > 0);

    s.app.inject_gpu_lost();
    s.until(&mut client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() == 1 || s.app.stop.is_stopping()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.until(&mut client, "a frame of the new device flips", |s, _| {
        s.app.recovery.deadline().is_none()
    });
    iterate_n(&mut s, &mut client, 5);
    let census = s.app.runtime.state().census().snapshot();
    assert_eq!(census.count(DEVICES), 1);
    assert_eq!(snapshots(&mut s), 0);
    assert_eq!(lit_pixels(&s.screen(0, &second)), 0, "the ghost is gone");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// J-1037: koke-render dropped the draw that copies a ghost's snapshot (a submission could
/// not record it): the ghost ends at once, though its fade would run on for seconds, its
/// image goes back to the pool and nothing of it shows (the red side: the ghost goes on).
#[test]
fn a_ghost_whose_copy_was_dropped_ends() {
    let env = GpuTestEnv::new("a_ghost_whose_copy_was_dropped_ends");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    closing_fade(&mut s, 5_000);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let toplevel = s.map_white_window(&mut client);
    client.unmap(toplevel).expect("the window unmaps");
    iterate_n(&mut s, &mut client, 5);
    assert_eq!(snapshots(&mut s), 1, "its ghost");
    assert!(lit_pixels(&s.screen(0, &second)) > 0, "the ghost shows");
    let draws = s.app.runtime.state().ghost_draws();
    assert_eq!(draws.len(), 1, "the ghost's copy");

    let before = s.app.stop.frames();
    s.app.runtime.state_mut().offscreen_dropped(&draws);
    s.until(&mut client, "the frame that erases it", |s, _| {
        s.app.stop.frames() > before && s.settled()
    });
    assert_eq!(snapshots(&mut s), 0, "the ghost ended with its image");
    assert_eq!(lit_pixels(&s.screen(0, &second)), 0, "nothing of it shows");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A window still open when the session ends closes as the exit ends its client: its
/// closing would seed a ghost whose seed reads the client's buffer, but no frame follows the
/// exit to copy it. The seed goes before the exit's census, which is clean (the red side:
/// the seed held the window's shm texture, and the census check failed).
#[test]
fn a_window_the_exit_closes_leaves_the_census_clean() {
    let env = GpuTestEnv::new("a_window_the_exit_closes_leaves_the_census_clean");
    let mut s = Session::start(&env, &[]);
    closing_fade(&mut s, 5_000);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    s.map_white_window(&mut client);
    s.end();
    drop(client);
    env.finish();
}

/// Judgment-log 146.5 (CL-02): a window closing with a ghost does not rest, so a commit of
/// its toplevel while the ghost is drawn asks every output (no CPU test reaches a ghost: it
/// needs the snapshot). Its client unmaps it and keeps its toplevel; the toplevel's next
/// commit (a frame request, no buffer) counts as a commit on both outputs. 146.6: HEADLESS-2
/// is the control: before the close each output showed a frame of its own, and HEADLESS-2
/// attempted after the unmap, so its screen is known and does not hold the window (PC-06a:
/// were the closing window taken for a resting one, HEADLESS-2 would not be asked). The fade
/// is far longer than the test (CL-02: the test is pinned by counts, not by the fade's
/// time); the exit ends the session with the ghost alive.
#[test]
fn a_closing_windows_commit_asks_every_output() {
    let env = GpuTestEnv::new("a_closing_windows_commit_asks_every_output");
    let mut s = Session::start(&env, &[]);
    closing_fade(&mut s, 600_000);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let toplevel = s.map_white_window(&mut client);
    each_output_showed(&mut s, &mut client);
    let attempts = |s: &Session| -> Vec<u64> {
        s.app
            .frame_counts()
            .into_iter()
            .map(|(_, c)| Attempt::ALL.into_iter().map(|a| c.attempts(a)).sum())
            .collect()
    };
    let submitted = |s: &Session| -> Vec<u64> {
        s.app
            .frame_counts()
            .into_iter()
            .map(|(_, c)| c.attempts(Attempt::Submitted))
            .collect()
    };
    let (attempted, drawn) = (attempts(&s), submitted(&s));

    client.unmap(toplevel).expect("the window unmaps");
    s.until(
        &mut client,
        "the ghost is drawn and HEADLESS-2 attempted",
        |s, _| {
            let head = &s.app.heads[1];
            s.app.runtime.state().closing_windows().next().is_some()
                && submitted(s)[0] > drawn[0]
                && attempts(s)[1] > attempted[1]
                && !head.vblanks.is_pending()
                && head.render_target.is_none()
                && !head.clock.has_work()
        },
    );
    let commits = |s: &Session| -> Vec<u64> {
        s.app
            .frame_counts()
            .into_iter()
            .map(|(_, c)| c.damaged_by(crate::app::redraw::DamageCause::Commit))
            .collect()
    };
    let before = commits(&s);

    client
        .request_frame(toplevel)
        .expect("a commit while closing");
    s.until(&mut client, "the commit is handed out", |s, _| {
        commits(s).iter().zip(&before).any(|(a, b)| a > b)
    });
    assert!(
        s.app.runtime.state().closing_windows().next().is_some(),
        "still closing"
    );
    let after = commits(&s);
    assert_eq!(
        after
            .iter()
            .zip(&before)
            .map(|(a, b)| a - b)
            .collect::<Vec<_>>(),
        [1, 1],
        "both outputs are asked"
    );
    drop(client);
    s.end();
    env.finish();
}
