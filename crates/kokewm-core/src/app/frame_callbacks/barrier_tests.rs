// SPDX-License-Identifier: GPL-3.0-or-later
//! What holds back commits until their surface's pacer lets them go, against the headless
//! fixture (m2-plan F3): a fifo barrier clears at its primary output's first frame after
//! the redraw that latched it, or at the fallback's tick for what no output paces (also
//! once its output went); a commit timer's commit applies at the first output frame whose
//! next flip is not before its time; every blocker that clears applies what no other holds.

use std::collections::VecDeque;
use std::os::fd::OwnedFd;
use std::time::Duration;

use koke_geom::{Point, Rect};
use koke_time::{Clock, MonoTime};
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::output::Mode;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::get_children;

use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::frame_callbacks::FramePace;
use crate::app::policy::bridge::Effect;
use crate::app::presentation::{FrameId, Redraw, Shown};
use crate::assert_census_eq;
use crate::input::OutputId;
use crate::testkit::client::{
    ClientFeedback, ClientToplevel, DmabufCreate, FeedbackEvent, PresentedFeedback, ShmBufferId,
    ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// A frame of a 60 Hz output.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);

fn now() -> MonoTime {
    MonotonicClock.now()
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

fn before(t: MonoTime, d: Duration) -> MonoTime {
    MonoTime::from_since_origin(t.since_origin() - d)
}

/// The fixture's only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    windows.iter().map(|(id, _)| id).next().expect("one window")
}

/// A fixture (two outputs if `two`) with a client's mapped toplevel that has a fifo object
/// and a commit timer.
fn timed_toplevel(two: bool) -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = if two {
        Fixture::two_outputs()
    } else {
        Fixture::new()
    }
    .expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client.create_fifo(toplevel).expect("a fifo");
    client
        .create_commit_timer(toplevel)
        .expect("a commit timer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client, toplevel)
}

/// Commits a new buffer on `toplevel` with the fifo requests `set` and `wait`: the buffer
/// it replaces, released once this commit applies.
fn commit(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    set: bool,
    wait: bool,
) -> ShmBufferId {
    let replaced = client.shm_buffer(toplevel).expect("a buffer");
    client.fifo(toplevel, set, wait).expect("fifo requests");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    fixture.roundtrip(client).expect("a roundtrip");
    replaced
}

/// True if the commit that replaced `replaced` applied.
fn applied(fixture: &mut Fixture, client: &mut TestClient, replaced: ShmBufferId) -> bool {
    fixture.roundtrip(client).expect("a roundtrip");
    client.is_released(replaced)
}

/// Output `id` redraws; true if a fifo barrier waits for its next frame.
fn redraw(fixture: &mut Fixture, client: &mut TestClient, id: OutputId) -> bool {
    let latched = fixture
        .state_mut()
        .output_redrawn(id, Redraw::Submitted(FrameId(1)));
    fixture.roundtrip(client).expect("a roundtrip");
    latched
}

/// A frame of 60 Hz output `id` at `t`, and the client sees what it did.
fn frame(fixture: &mut Fixture, client: &mut TestClient, id: OutputId, t: MonoTime) {
    fixture
        .state_mut()
        .send_frame_callbacks(id, t, Some(FRAME_60));
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Moves the fixture's only window to `loc` at its size, as a policy's place command does.
fn place(fixture: &mut Fixture, client: &mut TestClient, loc: (f64, f64)) {
    let id = only_window(fixture);
    let size = fixture.state().windows().world().windows[0].rect.size();
    let rect = Rect::new(Point::new(loc.0, loc.1), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    fixture.roundtrip(client).expect("a roundtrip");
}

/// A commit that waits for the fifo barrier its surface set applies at the surface's
/// primary output's first frame after the redraw that latched the content that set it: not
/// at the redraw itself (it would change the scene being drawn), not at a frame before it,
/// nor at another output's redraw and frame.
#[test]
fn a_fifo_barrier_clears_at_the_primary_outputs_frame_after_its_redraw() {
    let (mut fixture, mut client, toplevel) = timed_toplevel(true);
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let t = now();
    let first = commit(&mut fixture, &mut client, toplevel, true, false);
    assert!(applied(&mut fixture, &mut client, first));
    let second = commit(&mut fixture, &mut client, toplevel, true, true);
    assert!(
        !applied(&mut fixture, &mut client, second),
        "held by the barrier"
    );

    frame(&mut fixture, &mut client, left, t);
    assert!(!redraw(&mut fixture, &mut client, right));
    frame(&mut fixture, &mut client, right, after(t, FRAME_60));
    assert!(!applied(&mut fixture, &mut client, second), "still held");

    assert!(
        redraw(&mut fixture, &mut client, left),
        "the barrier waits for the left output's next frame"
    );
    assert!(
        !applied(&mut fixture, &mut client, second),
        "not at the redraw"
    );
    frame(&mut fixture, &mut client, left, after(t, FRAME_60));
    assert!(
        applied(&mut fixture, &mut client, second),
        "the left output's frame after its redraw"
    );

    let third = commit(&mut fixture, &mut client, toplevel, true, true);
    assert!(
        !applied(&mut fixture, &mut client, third),
        "the applied commit set a barrier of its own"
    );
    assert!(
        fixture.state_mut().output_redrawn(left, Redraw::Unchanged),
        "a redraw that changed nothing latched it too"
    );
    frame(&mut fixture, &mut client, left, after(t, FRAME_60 * 2));
    assert!(applied(&mut fixture, &mut client, third));
}

/// A frame of a 144 Hz output.
const FRAME_144: Duration = Duration::from_nanos(6_944_444);

/// Gives output `id` of the fixture the refresh `millihertz`.
fn set_refresh(fixture: &Fixture, id: OutputId, millihertz: i32) {
    let entry = fixture.state().outputs.get(id).expect("the output");
    let mode = entry.output.current_mode().expect("a mode");
    entry.output.change_current_state(
        Some(Mode {
            refresh: millihertz,
            ..mode
        }),
        None,
        None,
        None,
    );
}

/// What a client queueing ahead got from [`run_fifo`].
struct FifoRun {
    /// Its content updates that applied.
    applied: usize,
    /// The presentation feedback of each that showed, in order.
    presented: Vec<PresentedFeedback>,
    /// When the frames ran up to.
    end: MonoTime,
}

/// Both outputs run their frames from `start` for `d`, each frame `(id, refresh)` of
/// `outputs` once per refresh, as the TTY loop does when something always changes (S6a's
/// s6-media, where the 144 Hz head's vkcube damaged every head): the frame shows the
/// output's last redraw (its vblank, numbered per output), answers what the output paces,
/// and the output redraws. The client of `toplevel` keeps two content updates queued
/// behind fifo barriers, each with presentation feedback, as Mesa's FIFO swapchain does.
fn run_fifo(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    outputs: [(OutputId, Duration); 2],
    start: MonoTime,
    d: Duration,
) -> FifoRun {
    let mut frames: Vec<(MonoTime, usize)> = Vec::new();
    for (k, (_, refresh)) in outputs.iter().enumerate() {
        let mut t = after(start, *refresh);
        while t <= after(start, d) {
            frames.push((t, k));
            t = after(t, *refresh);
        }
    }
    frames.sort();
    let mut shown: [Option<u64>; 2] = [None, None];
    let mut seq = [1000_u64, 5000];
    let mut queued: VecDeque<(ShmBufferId, ClientFeedback)> = VecDeque::new();
    let mut feedback = Vec::new();
    let mut applied = 0;
    for (frame, (t, k)) in (1_u64..).zip(frames) {
        let (id, refresh) = outputs[k];
        let state = fixture.state_mut();
        if let Some(last) = shown[k] {
            state.frame_shown(id, FrameId(last), Shown::vblank(t, refresh, seq[k], true));
        }
        state.send_frame_callbacks(id, t, Some(refresh));
        state.output_redrawn(id, Redraw::Submitted(FrameId(frame)));
        shown[k] = Some(frame);
        seq[k] += 1;
        fixture.roundtrip(client).expect("a roundtrip");
        while queued
            .front()
            .is_some_and(|(replaced, _)| client.is_released(*replaced))
        {
            queued.pop_front();
            applied += 1;
        }
        while queued.len() < 2 {
            let asked = client
                .request_presentation_feedback(toplevel)
                .expect("a feedback");
            let replaced = commit(fixture, client, toplevel, true, true);
            queued.push_back((replaced, asked));
            feedback.push(asked);
        }
    }
    let presented = feedback
        .into_iter()
        .filter_map(|f| match client.feedback_event(f) {
            Some(FeedbackEvent::Presented(p)) => Some(p.clone()),
            _ => None,
        })
        .collect();
    FifoRun {
        applied,
        presented,
        end: after(start, d),
    }
}

/// S6a's s6-media, mpv and vkcube (Mesa's FIFO swapchain on wp_fifo_v1, queueing ahead) on
/// the 60 Hz output of a 144 Hz and 60 Hz pair: the window gets one content update a frame
/// of its output, 60 a second, not more or fewer for the other output's frames, and each is
/// presented with its output's refresh, its vblanks one apart, synced to it. Moved onto the
/// 144 Hz output it is paced there from its first or second frame on: 144 a second, with
/// that output's refresh.
#[test]
fn a_fifo_client_gets_one_update_a_frame_of_its_output_and_its_refresh() {
    let (mut fixture, mut client, toplevel) = timed_toplevel(true);
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    set_refresh(&fixture, right, 144_000);
    let outputs = [(left, FRAME_60), (right, FRAME_144)];
    let second = Duration::from_secs(1);

    let on_left = run_fifo(&mut fixture, &mut client, toplevel, outputs, now(), second);
    assert!(
        (59..=60).contains(&on_left.applied),
        "{} updates a second on the 60 Hz output",
        on_left.applied
    );
    assert!(on_left.presented.len() >= 57, "{}", on_left.presented.len());
    for pair in on_left.presented.windows(2) {
        assert_eq!(pair[1].seq, pair[0].seq + 1, "one a vblank: {pair:?}");
    }
    for p in &on_left.presented {
        assert_eq!(p.refresh, FRAME_60, "{p:?}");
        assert_eq!(p.outputs, ["fixture-1"], "{p:?}");
    }

    place(&mut fixture, &mut client, (1300.0, 100.0));
    let on_right = run_fifo(
        &mut fixture,
        &mut client,
        toplevel,
        outputs,
        on_left.end,
        second,
    );
    assert!(
        (142..=144).contains(&on_right.applied),
        "{} updates a second once moved onto the 144 Hz output",
        on_right.applied
    );
    let at_right: Vec<&PresentedFeedback> = on_right
        .presented
        .iter()
        .skip_while(|p| p.outputs == ["fixture-1"])
        .collect();
    assert!(
        on_right.presented.len() - at_right.len() <= 2,
        "shown on the 60 Hz output after the move: {}",
        on_right.presented.len() - at_right.len()
    );
    for p in at_right {
        assert_eq!(p.refresh, FRAME_144, "{p:?}");
        assert_eq!(p.outputs, ["fixture-2"], "{p:?}");
    }
}

/// A commit held by a fifo barrier applies when its output goes: what no output paces any
/// more is let go by the fallback.
#[test]
fn a_fifo_barrier_clears_when_its_output_goes() {
    let (mut fixture, mut client, toplevel) = timed_toplevel(true);
    let [_, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    place(&mut fixture, &mut client, (1300.0, 100.0));
    let first = commit(&mut fixture, &mut client, toplevel, true, false);
    assert!(applied(&mut fixture, &mut client, first));
    let second = commit(&mut fixture, &mut client, toplevel, true, true);
    assert!(!applied(&mut fixture, &mut client, second));

    fixture.remove_output(right);
    if !applied(&mut fixture, &mut client, second) {
        let deadline = fixture
            .state()
            .frame_callbacks_deadline()
            .expect("the fallback waits for the barrier");
        fixture.state_mut().frame_callbacks_due(deadline);
        assert!(
            applied(&mut fixture, &mut client, second),
            "the fallback let it go"
        );
    }
}

/// What no output shows (a minimized window) has its fifo barriers cleared by the fallback,
/// about once a second, not by the outputs' redraws.
#[test]
fn the_fallback_clears_the_barriers_of_what_no_output_shows() {
    let (mut fixture, mut client, toplevel) = timed_toplevel(false);
    let id = fixture.output_id();
    let window = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(window, true)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    // The fallback's first tick may clear this commit's barrier at once.
    let first = commit(&mut fixture, &mut client, toplevel, true, false);
    assert!(applied(&mut fixture, &mut client, first));
    let second = commit(&mut fixture, &mut client, toplevel, true, true);
    assert!(
        applied(&mut fixture, &mut client, second),
        "the fallback's first tick cleared the first barrier at once"
    );
    let third = commit(&mut fixture, &mut client, toplevel, true, true);
    assert!(
        !applied(&mut fixture, &mut client, third),
        "held until the fallback's next tick"
    );

    assert!(!redraw(&mut fixture, &mut client, id), "no output paces it");
    frame(&mut fixture, &mut client, id, now());
    assert!(!applied(&mut fixture, &mut client, third));
    let deadline = fixture
        .state()
        .frame_callbacks_deadline()
        .expect("the fallback waits for the barrier");
    assert!(deadline >= after(now(), Duration::from_millis(500)));
    fixture.state_mut().frame_callbacks_due(deadline);
    assert!(applied(&mut fixture, &mut client, third));
}

/// judgment-log 135.7: an orphaned subsurface's commit held by the fifo barrier of its last
/// content (latched by its window's output before its wl_subsurface went, nothing queued
/// then) applies at the fallback's tick: no output walks the orphan any more, so its commit
/// registers it with the fallback before Smithay holds it back.
#[test]
fn an_orphans_commit_held_by_its_fifo_barrier_applies_at_the_fallback() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client.create_fifo(subsurface).expect("a fifo");
    client.fifo(subsurface, true, false).expect("a barrier");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its content");
    client.commit(toplevel).expect("the subsurface shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        redraw(&mut fixture, &mut client, id),
        "the premise: its output latched the barrier"
    );

    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    client
        .fifo(subsurface, true, true)
        .expect("a commit that waits");
    client
        .request_subsurface_frame(subsurface)
        .expect("its commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        0,
        "held by the barrier"
    );

    // The barrier's tick, then the tick that answers the applied commit's frame callback.
    for _ in 0..3 {
        let Some(deadline) = fixture.state().frame_callbacks_deadline() else {
            break;
        };
        fixture.state_mut().frame_callbacks_due(deadline);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        1,
        "applied, and answered by the fallback"
    );
}

/// M8 R's C6-5b: a desynchronized subsurface's commit held by the fifo barrier of its last
/// content (latched by its window's output), made before its wl_subsurface went, applies at
/// the fallback's tick though its client commits nothing more: no output walks the orphan
/// any more, and its commit came while it was a subsurface, so the idle maintenance hands
/// the orphan's tree, whose commit waits, to the fallback.
#[test]
fn an_orphans_commit_held_from_before_it_was_an_orphan_applies_at_the_fallback() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client.create_fifo(subsurface).expect("a fifo");
    client.fifo(subsurface, true, false).expect("a barrier");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its content");
    client.commit(toplevel).expect("the subsurface shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        redraw(&mut fixture, &mut client, id),
        "the premise: its output latched the barrier"
    );
    client
        .fifo(subsurface, true, true)
        .expect("a commit that waits");
    client
        .request_subsurface_frame(subsurface)
        .expect("its commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        0,
        "held by the barrier"
    );

    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    frame(&mut fixture, &mut client, id, now());
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        0,
        "its output walks it no more"
    );
    fixture.state_mut().pace_waiting_orphans();

    // The barrier's tick, then the tick that answers the applied commit's frame callback.
    for _ in 0..3 {
        let Some(deadline) = fixture.state().frame_callbacks_deadline() else {
            break;
        };
        fixture.state_mut().frame_callbacks_due(deadline);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        1,
        "applied, and answered by the fallback"
    );
}

/// Whether `surface` shows a buffer.
fn has_buffer(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

/// W4C-8, closed by W6's walk of the surfaces without content (GX-02, W6C-2): a subsurface's
/// re-map commit held for its time, made after a commit without a buffer and before its
/// wl_subsurface went, applies at the fallback's tick past its time though its client
/// commits nothing more: the idle maintenance hands the orphan to the fallback, whose walk
/// lets go of the held commits of a surface without content too.
#[test]
fn an_unmapped_orphans_timed_remap_commit_applies_at_the_fallback() {
    let t0 = now();
    let _pin = Pin::at(t0);
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let window = only_window(&fixture);
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .create_commit_timer(subsurface)
        .expect("a commit timer");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its content");
    client.commit(toplevel).expect("the subsurface shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let root = fixture
        .state()
        .windows()
        .get(window)
        .and_then(|record| record.window().toplevel().map(|t| t.wl_surface().clone()))
        .expect("the window's surface");
    let [child] = &get_children(&root)[..] else {
        panic!("one subsurface");
    };
    let child = child.clone();
    client
        .unmap_subsurface(subsurface)
        .expect("a commit without a buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!has_buffer(&child), "the premise: unmapped");

    let at = after(t0, Duration::from_millis(50));
    client
        .set_commit_timestamp(subsurface, at.since_origin())
        .expect("a timestamp");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its re-map commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!has_buffer(&child), "held for its time");
    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.state_mut().pace_waiting_orphans();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for _ in 0..3 {
        let Some(deadline) = fixture.state().frame_callbacks_deadline() else {
            break;
        };
        fixture.state_mut().frame_callbacks_due(deadline);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    assert!(has_buffer(&child), "applied at the fallback's tick");
}

/// G1-own-1: the orphans' trees are walked once each, not once per orphan or per commit: one
/// idle maintenance with 100 orphans whose commits wait for their time (C6-5b's shape: held
/// from before their wl_subsurface went) gives each orphan its pacer once; then neither a
/// framed commit of their window nor a frame of its output walks an orphan's tree (only the
/// fallback's walk does).
#[test]
fn many_waiting_orphans_are_each_walked_once() {
    const ORPHANS: usize = 100;
    let t0 = now();
    let _pin = Pin::at(t0);
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurfaces: Vec<_> = (0..ORPHANS)
        .map(|_| {
            let subsurface = client
                .create_subsurface(toplevel, (0, 0))
                .expect("a subsurface");
            client
                .create_commit_timer(subsurface)
                .expect("a commit timer");
            subsurface
        })
        .collect();
    client
        .commit(toplevel)
        .expect("the subsurfaces join the window");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let far = after(t0, Duration::from_secs(3600));
    for &subsurface in &subsurfaces {
        client
            .set_commit_timestamp(subsurface, far.since_origin())
            .expect("a timestamp");
        client
            .attach_subsurface_shm(subsurface, ShmContents::Zero)
            .expect("its content, held for its time");
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for &subsurface in &subsurfaces {
        client
            .destroy_subsurface_role(subsurface)
            .expect("an orphan");
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let counts = |fixture: &Fixture| {
        let counts = &fixture.state().frame_callbacks.counts;
        (counts.repaces.get(), counts.orphan_walks.get())
    };

    let (repaces, _) = counts(&fixture);
    fixture.state_mut().pace_waiting_orphans();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let maintenance = counts(&fixture).0 - repaces;

    let (_, walks) = counts(&fixture);
    client.request_frame(toplevel).expect("a framed commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let commit = counts(&fixture).1 - walks;

    let (_, walks) = counts(&fixture);
    frame(&mut fixture, &mut client, id, after(t0, FRAME_60));
    let output_frame = counts(&fixture).1 - walks;

    assert_eq!(
        (maintenance, commit, output_frame),
        (ORPHANS, 0, 0),
        "the surfaces the maintenance repaced; the orphans' trees a framed commit and an \
         output's frame walked"
    );
}

/// A commit timer's commit applies at the first frame of its output whose next flip (a
/// refresh later) is not before its time, not earlier; meanwhile the output is asked for its
/// frames again.
#[test]
fn a_timed_commit_applies_at_the_first_frame_that_shows_it_in_time() {
    let (mut fixture, mut client, toplevel) = timed_toplevel(false);
    let id = fixture.output_id();
    let t0 = now();
    let at = after(t0, Duration::from_millis(50));
    fixture.state_mut().take_redraw();
    client
        .set_commit_timestamp(toplevel, at.since_origin())
        .expect("a timestamp");
    let timed = commit(&mut fixture, &mut client, toplevel, false, false);
    assert!(
        !applied(&mut fixture, &mut client, timed),
        "held by its time"
    );
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&id),
        "its output is asked for a frame"
    );

    let waiting = fixture
        .state_mut()
        .send_frame_callbacks(id, t0, Some(FRAME_60));
    assert!(waiting, "the frame tells the loop it still waits");
    let too_early = before(at, FRAME_60 * 2);
    fixture
        .state_mut()
        .send_frame_callbacks(id, too_early, Some(FRAME_60));
    assert!(!applied(&mut fixture, &mut client, timed));

    let in_time = before(at, FRAME_60 - Duration::from_millis(1));
    let waiting = fixture
        .state_mut()
        .send_frame_callbacks(id, in_time, Some(FRAME_60));
    assert!(
        applied(&mut fixture, &mut client, timed),
        "its next flip is in time"
    );
    assert!(!waiting, "nothing waits any more");
}

/// ADR-006's M5a addendum 9: the next flip a frame lets timed commits go for is its clock's
/// target when the clock tells it, not a refresh after the frame: a commit timed after the
/// target waits though it is within a refresh (an output under VRR, whose next frame may
/// show sooner than a refresh), and goes at the frame whose target is not before its time.
#[test]
fn a_timed_commit_waits_for_the_clocks_next_flip() {
    let (mut fixture, mut client, toplevel) = timed_toplevel(false);
    let id = fixture.output_id();
    let t0 = now();
    let at = after(t0, Duration::from_millis(15));
    client
        .set_commit_timestamp(toplevel, at.since_origin())
        .expect("a timestamp");
    let timed = commit(&mut fixture, &mut client, toplevel, false, false);
    let pace = |next_flip| FramePace {
        refresh: Some(FRAME_60),
        next_flip: Some(next_flip),
    };

    let waiting = fixture.state_mut().send_frame_callbacks(
        id,
        t0,
        pace(after(t0, Duration::from_millis(10))),
    );
    assert!(waiting, "held for its time");
    assert!(
        !applied(&mut fixture, &mut client, timed),
        "the next flip is before its time, though a refresh after the frame is not"
    );

    let t1 = after(t0, Duration::from_millis(9));
    fixture
        .state_mut()
        .send_frame_callbacks(id, t1, pace(after(t0, Duration::from_millis(16))));
    assert!(
        applied(&mut fixture, &mut client, timed),
        "its next flip is in time"
    );
}

#[test]
fn last_vrr_repeat_keeps_a_future_commit_ticking_without_more_damage() {
    use koke_timing::{
        ClockEvent, FlipLimits, FrameClock as _, PresentOutcome, VariableRefresh, VblankClock,
    };

    let (mut fixture, mut client, toplevel) = timed_toplevel(false);
    let id = fixture.output_id();
    let start = now();
    let tick = after(start, FRAME_60);
    let future = after(tick, FRAME_60 * 2);
    let mut clock = VblankClock::new(
        FRAME_60,
        FlipLimits {
            late: Duration::from_secs(1),
            lost: Duration::from_secs(10),
        },
    );
    clock.set_variable(Some(VariableRefresh {
        shortest: FRAME_60,
        cursor_wait: None,
    }));
    clock.handle(ClockEvent::Presented(PresentOutcome::Queued), start);
    clock.handle(ClockEvent::FrameDone, start);
    fixture.state_mut().take_redraw();
    client
        .set_commit_timestamp(toplevel, future.since_origin())
        .unwrap();
    let timed = commit(&mut fixture, &mut client, toplevel, false, false);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&id)
    );
    assert_eq!(
        clock.handle(ClockEvent::FrameRequested, start).timer,
        Some(tick)
    );
    clock.handle_repeat_presented(PresentOutcome::Queued, after(start, FRAME_60 / 2));

    let pace = |next_flip| FramePace {
        refresh: Some(FRAME_60),
        next_flip: Some(next_flip),
    };
    let d = clock.complete_flip(tick, tick);
    assert!(d.send_client_frames);
    assert!(
        fixture
            .state_mut()
            .send_frame_callbacks(id, tick, pace(clock.next_target(tick)))
    );
    let timer = clock.handle(ClockEvent::FrameRequested, tick).timer;
    assert!(!applied(&mut fixture, &mut client, timed));
    let next = timer.expect("a timed commit still needs a frame after the last repeat");
    assert_eq!(next, after(tick, FRAME_60));
    let d = clock.handle(ClockEvent::Timer, next);
    assert!(d.send_client_frames);
    assert!(
        !fixture
            .state_mut()
            .send_frame_callbacks(id, next, pace(clock.next_target(next)))
    );
    assert!(applied(&mut fixture, &mut client, timed));
    assert_eq!(d.timer, None);
}

/// What no output shows has its timed commits let go by the fallback once their time came.
#[test]
fn the_fallback_lets_go_of_the_timed_commits_of_what_no_output_shows() {
    let (mut fixture, mut client, toplevel) = timed_toplevel(false);
    let window = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(window, true)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_commit_timestamp(toplevel, now().since_origin())
        .expect("a timestamp");
    let timed = commit(&mut fixture, &mut client, toplevel, false, false);
    if !applied(&mut fixture, &mut client, timed) {
        let deadline = fixture
            .state()
            .frame_callbacks_deadline()
            .expect("the fallback waits for the timed commit");
        fixture.state_mut().frame_callbacks_due(deadline);
        assert!(applied(&mut fixture, &mut client, timed));
    }
}

/// A commit held by a fifo barrier, its time and its buffer's fence applies once all three
/// cleared, in any order: each blocker that clears tries the commits again.
#[test]
fn a_commit_held_by_several_blockers_applies_once_all_cleared() {
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let (mut fixture, mut client, toplevel) = timed_toplevel(false);
        let id = fixture.output_id();
        let first = commit(&mut fixture, &mut client, toplevel, true, false);
        assert!(applied(&mut fixture, &mut client, first));
        let replaced = client.shm_buffer(toplevel).expect("a buffer");
        let t0 = now();
        let at = after(t0, Duration::from_secs(1));
        let (read, write): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");
        let buffer = client
            .create_dmabuf(read, DmabufCreate::Immediate)
            .expect("a dmabuf");
        client.fifo(toplevel, true, true).expect("fifo requests");
        client
            .set_commit_timestamp(toplevel, at.since_origin())
            .expect("a timestamp");
        client.attach_buffer(toplevel, buffer).expect("a commit");
        assert!(!applied(&mut fixture, &mut client, replaced), "held");

        // The frames' times go on: a frame before `at` lets the timed commit wait.
        let mut t = t0;
        for (k, blocker) in order.into_iter().enumerate() {
            match blocker {
                0 => {
                    redraw(&mut fixture, &mut client, id);
                    t = after(t, FRAME_60);
                    frame(&mut fixture, &mut client, id, t);
                }
                1 => {
                    t = t.max(at);
                    frame(&mut fixture, &mut client, id, t);
                }
                _ => {
                    rustix::io::write(&write, b"x").expect("the fence signals");
                }
            }
            fixture.settle(&mut [&mut client]).expect("settled");
            let last = k == order.len() - 1;
            assert_eq!(
                applied(&mut fixture, &mut client, replaced),
                last,
                "order {order:?}, after blocker {blocker}"
            );
        }
    }
}

/// A client that goes while its commits are held (one by a fifo barrier, its time and its
/// buffer's fence, one more behind it) leaves nothing behind, whether its output's frames
/// come or not (the output off, as at the exit): what holds the commits holds nothing of
/// their surface or buffers.
#[test]
fn a_client_with_held_commits_leaves_nothing_behind() {
    for paced in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel(&mut client)
            .expect("a mapped toplevel");
        client.create_fifo(toplevel).expect("a fifo");
        client
            .create_commit_timer(toplevel)
            .expect("a commit timer");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let id = fixture.output_id();
        fixture.state_mut().set_output_paced(id, paced);
        let first = commit(&mut fixture, &mut client, toplevel, true, false);
        assert!(applied(&mut fixture, &mut client, first));
        if paced {
            assert!(
                redraw(&mut fixture, &mut client, id),
                "a barrier is latched"
            );
        }

        let replaced = client.shm_buffer(toplevel).expect("a buffer");
        let (read, _write): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");
        let buffer = client
            .create_dmabuf(read, DmabufCreate::Immediate)
            .expect("a dmabuf");
        client.fifo(toplevel, true, true).expect("fifo requests");
        client
            .set_commit_timestamp(
                toplevel,
                after(now(), Duration::from_secs(1)).since_origin(),
            )
            .expect("a timestamp");
        client.attach_buffer(toplevel, buffer).expect("a commit");
        client.fifo(toplevel, true, true).expect("fifo requests");
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a commit behind it");
        assert!(!applied(&mut fixture, &mut client, replaced), "held");

        fixture.disconnect(client).expect("the client went");
        assert_census_eq!(base, fixture.census());
    }
}
