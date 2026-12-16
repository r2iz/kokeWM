// SPDX-License-Identifier: GPL-3.0-or-later
//! Who answers the frame callbacks, against the headless fixture (m2-plan 5, stage 2, B1):
//! a surface's primary output alone, at most once per half its refresh; the fallback timer,
//! about once a second, what no output paces.

use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

use koke_geom::{Point, Rect};
use koke_time::{Clock, MonoTime};
use koke_timing::FALLBACK_INTERVAL;
use smithay::output::Mode;
use smithay::reexports::wayland_server::backend::ObjectId;

use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge::Effect;
use crate::app::presentation::{FrameId, Redraw, Shown};
use crate::app::redraw::DamageCause;
use crate::input::OutputId;
use crate::testkit::client::{
    ClientSubsurface, ClientToplevel, FeedbackEvent, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// A frame of a 60 Hz output.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);
/// A frame of a 144 Hz output.
const FRAME_144: Duration = Duration::from_nanos(6_944_444);

/// A buffer wider than the left output of `Fixture::two_outputs` (1280 logical wide):
/// mapped at the origin, it reaches 120 px into the right one, and is mostly on the left.
const WIDE: ShmContents = ShmContents::SizedPattern {
    width: 1400,
    height: 48,
};

fn now() -> MonoTime {
    MonotonicClock.now()
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// The two-output fixture (left 1.5, right 1) with its outputs' ids, the right one at
/// 144 Hz.
fn two_outputs() -> (Fixture, OutputId, OutputId) {
    let fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let entry = fixture
        .state()
        .outputs
        .get(right)
        .expect("the right output");
    let mode = entry.output.current_mode().expect("a mode");
    entry.output.change_current_state(
        Some(Mode {
            refresh: 144_000,
            ..mode
        }),
        None,
        None,
        None,
    );
    (fixture, left, right)
}

/// The fixture's only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    windows.iter().map(|(id, _)| id).next().expect("one window")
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

/// Asks for a frame callback of `toplevel` and lets the compositor see it.
fn request(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) {
    client.request_frame(toplevel).expect("a frame request");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Output `id`'s frame at `t` (of `refresh`), and the client sees what it answered.
fn frame(
    fixture: &mut Fixture,
    client: &mut TestClient,
    id: OutputId,
    t: MonoTime,
    refresh: Duration,
) -> bool {
    let waiting = fixture
        .state_mut()
        .send_frame_callbacks(id, t, Some(refresh));
    fixture.roundtrip(client).expect("a roundtrip");
    waiting
}

/// Both outputs of [`two_outputs`] run for a second from `start` (the left one at 60 Hz,
/// the right one at 144 Hz) while the client of `toplevel`, which asked for a frame callback
/// before, asks for its next one as each comes: how many came.
fn callbacks_in_a_second(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    [left, right]: [OutputId; 2],
    start: MonoTime,
) -> usize {
    let mut frames: Vec<(MonoTime, OutputId, Duration)> = (1..=60)
        .map(|k| (after(start, FRAME_60 * k), left, FRAME_60))
        .chain((1..=144).map(|k| (after(start, FRAME_144 * k), right, FRAME_144)))
        .collect();
    frames.sort_by_key(|&(t, _, _)| t);
    let before = client.frames_done(toplevel);
    for (t, id, refresh) in frames {
        let done = client.frames_done(toplevel);
        frame(fixture, client, id, t, refresh);
        if client.frames_done(toplevel) > done {
            request(fixture, client, toplevel);
        }
    }
    client.frames_done(toplevel) - before
}

/// A window on the border of two outputs is on both, but only its primary output's frames
/// (the one it is mostly on) answer its frame callbacks.
#[test]
fn only_the_primary_outputs_frames_answer_a_surface() {
    let (mut fixture, left, right) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, WIDE, |_, _| Ok(()))
        .expect("a mapped toplevel");
    assert_eq!(
        client.entered_output_names(toplevel),
        ["fixture-1", "fixture-2"]
    );
    request(&mut fixture, &mut client, toplevel);

    let t = now();
    frame(&mut fixture, &mut client, right, t, FRAME_144);
    assert_eq!(client.frames_done(toplevel), 0, "not by the right output");

    frame(&mut fixture, &mut client, left, t, FRAME_60);
    assert_eq!(client.frames_done(toplevel), 1, "by the left one");
}

/// The callbacks of a surface on two outputs come at its primary output's rate, not at the
/// sum of both outputs' (m1a-plan 4455): 60 a second on the 60 Hz output it is mostly on,
/// and 144 once it is moved onto the 144 Hz one.
#[test]
fn a_surfaces_callbacks_come_at_its_primary_outputs_rate_only() {
    let (mut fixture, left, right) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, WIDE, |_, _| Ok(()))
        .expect("a mapped toplevel");
    let start = now();
    request(&mut fixture, &mut client, toplevel);

    let on_left = callbacks_in_a_second(&mut fixture, &mut client, toplevel, [left, right], start);
    assert_eq!(on_left, 60, "the left output's rate");

    place(&mut fixture, &mut client, (1300.0, 100.0));
    let on_right = callbacks_in_a_second(
        &mut fixture,
        &mut client,
        toplevel,
        [left, right],
        after(start, Duration::from_secs(2)),
    );
    assert_eq!(on_right, 144, "the right output's rate");
}

/// A commit that asks for a frame callback wakes its primary output's clock alone.
#[test]
fn a_frame_request_wakes_its_primary_outputs_clock_alone() {
    let (mut fixture, left, right) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, WIDE, |_, _| Ok(()))
        .expect("a mapped toplevel");
    fixture.state_mut().take_redraw();

    request(&mut fixture, &mut client, toplevel);
    assert_eq!(
        fixture.state_mut().take_redraw().frame_callbacks,
        BTreeSet::from([left])
    );

    place(&mut fixture, &mut client, (1300.0, 100.0));
    fixture.state_mut().take_redraw();
    request(&mut fixture, &mut client, toplevel);
    assert_eq!(
        fixture.state_mut().take_redraw().frame_callbacks,
        BTreeSet::from([right])
    );
}

/// m2-plan 3.17: a window the user moves onto another output is paced by that output as
/// soon as it wins, the button still down; a frame callback asked for before the move is
/// answered there.
#[test]
fn a_moving_window_is_paced_by_the_output_that_wins_as_it_moves() {
    let (mut fixture, left, right) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    request(&mut fixture, &mut client, toplevel);
    fixture.state_mut().take_redraw();

    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(1330.0, 10.0);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&right),
        "the right output's clock takes what waits"
    );

    let t = now();
    frame(&mut fixture, &mut client, left, t, FRAME_60);
    assert_eq!(client.frames_done(toplevel), 0, "not by the left output");
    frame(&mut fixture, &mut client, right, t, FRAME_144);
    assert_eq!(client.frames_done(toplevel), 1, "by the right one");
    fixture.button(BTN_LEFT, false);
}

/// A surface answered less than half a refresh ago waits for a later frame of its output,
/// which is told so (to ask its clock again); frames of a rate kokeWM does not know (the
/// nested host's) answer each time.
#[test]
fn a_surface_answered_half_a_refresh_ago_waits_for_a_later_frame() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let t = now();
    request(&mut fixture, &mut client, toplevel);
    assert!(!frame(&mut fixture, &mut client, id, t, FRAME_60));
    assert_eq!(client.frames_done(toplevel), 1);

    request(&mut fixture, &mut client, toplevel);
    let soon = after(t, Duration::from_millis(1));
    assert!(
        frame(&mut fixture, &mut client, id, soon, FRAME_60),
        "it waits"
    );
    assert_eq!(client.frames_done(toplevel), 1);

    assert!(!frame(
        &mut fixture,
        &mut client,
        id,
        after(t, FRAME_60),
        FRAME_60
    ));
    assert_eq!(client.frames_done(toplevel), 2);

    request(&mut fixture, &mut client, toplevel);
    let unknown = after(t, FRAME_60 + Duration::from_millis(1));
    assert!(!fixture.state_mut().send_frame_callbacks(id, unknown, None));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.frames_done(toplevel), 3, "a frame of no known rate");
}

/// What no output shows (a minimized window) is answered by the fallback timer, about once
/// a second, and by no output's frames; the loop is asked to wake for it.
#[test]
fn what_no_output_shows_is_answered_about_once_a_second() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let window = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(window, true)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().take_redraw();

    request(&mut fixture, &mut client, toplevel);
    assert!(
        fixture.state_mut().take_redraw().frame_callbacks.is_empty(),
        "no output's clock is woken"
    );
    assert_eq!(client.frames_done(toplevel), 1, "the first tick is at once");

    request(&mut fixture, &mut client, toplevel);
    let t = now();
    frame(&mut fixture, &mut client, id, t, FRAME_60);
    assert_eq!(client.frames_done(toplevel), 1, "not by the output");
    let deadline = fixture
        .state()
        .frame_callbacks_deadline()
        .expect("the fallback waits");
    assert!(
        deadline >= after(t, Duration::from_millis(900)),
        "a second after the first tick"
    );

    let early = MonoTime::from_since_origin(deadline.since_origin() - Duration::from_millis(1));
    fixture.state_mut().frame_callbacks_due(early);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.frames_done(toplevel), 1, "not before its tick");

    fixture.state_mut().frame_callbacks_due(deadline);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.frames_done(toplevel), 2);
    assert_eq!(
        fixture.state().frame_callbacks_deadline(),
        None,
        "nothing waits"
    );
}

/// While an output's frames stop (the session paused, the output off), the fallback answers
/// the surfaces it paces; when they come again, the output does.
#[test]
fn the_surfaces_of_a_stopped_output_go_to_the_fallback_and_back() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.state_mut().set_output_paced(id, false);
    fixture.state_mut().take_redraw();

    request(&mut fixture, &mut client, toplevel);
    assert!(fixture.state_mut().take_redraw().frame_callbacks.is_empty());
    frame(
        &mut fixture,
        &mut client,
        id,
        after(now(), FRAME_60),
        FRAME_60,
    );
    assert_eq!(client.frames_done(toplevel), 0, "not by the stopped output");
    let deadline = fixture
        .state()
        .frame_callbacks_deadline()
        .expect("the fallback waits");
    fixture.state_mut().frame_callbacks_due(deadline);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.frames_done(toplevel), 1, "by the fallback");

    request(&mut fixture, &mut client, toplevel);
    fixture.state_mut().set_output_paced(id, true);
    assert_eq!(
        fixture.state_mut().take_redraw().frame_callbacks,
        BTreeSet::from([id]),
        "the output's clock takes what waits"
    );
    frame(
        &mut fixture,
        &mut client,
        id,
        after(deadline, Duration::from_secs(2)),
        FRAME_60,
    );
    assert_eq!(client.frames_done(toplevel), 2);
}

/// judgment-log 135 (F6): an orphaned subsurface (its wl_subsurface destroyed, its wl_surface
/// kept) shows nowhere, whatever output its window is on: the fallback answers its frame
/// callbacks, about once a second, and no output's frames do.
#[test]
fn an_orphaned_subsurface_is_answered_by_the_fallback() {
    let mut fixture = Fixture::new().expect("a fixture");
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its buffer");
    client.commit(toplevel).expect("the subsurface shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .request_subsurface_frame(subsurface)
        .expect("a frame request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    frame(&mut fixture, &mut client, id, now(), FRAME_60);
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        1,
        "the premise: its output answers it"
    );

    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    client
        .request_subsurface_frame(subsurface)
        .expect("a frame request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    // At once, or about a second after the output answered it.
    if let Some(deadline) = fixture.state().frame_callbacks_deadline() {
        fixture.state_mut().frame_callbacks_due(deadline);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        2,
        "by the fallback"
    );

    client
        .request_subsurface_frame(subsurface)
        .expect("a frame request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    frame(
        &mut fixture,
        &mut client,
        id,
        after(now(), 2 * FRAME_60),
        FRAME_60,
    );
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        2,
        "not by the output"
    );
    let deadline = fixture
        .state()
        .frame_callbacks_deadline()
        .expect("the fallback waits");
    fixture.state_mut().frame_callbacks_due(deadline);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.subsurface_frames_done(subsurface), 3);
}

/// judgment-log 135 (J-10133): the presentation feedback an orphan's commit asked for is
/// discarded by the fallback, as any surface's that shows nowhere.
#[test]
fn an_orphans_presentation_feedback_is_discarded() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its buffer");
    client.commit(toplevel).expect("the subsurface shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    let feedback = client
        .request_presentation_feedback(subsurface)
        .expect("a feedback");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a commit that asks for it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for _ in 0..2 {
        if let Some(deadline) = fixture.state().frame_callbacks_deadline() {
            fixture.state_mut().frame_callbacks_due(deadline);
            fixture.roundtrip(&mut client).expect("a roundtrip");
        }
    }

    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Discarded)
    );
}

/// A client's mapped toplevel with a desynchronized subsurface that shows a buffer.
fn shown_subsurface() -> (Fixture, TestClient, ClientToplevel, ClientSubsurface) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its buffer");
    client.commit(toplevel).expect("the subsurface shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client, toplevel, subsurface)
}

/// The fallback's ticks, up to `n`, while it waits.
fn fallback_ticks(fixture: &mut Fixture, client: &mut TestClient, n: usize) {
    for _ in 0..n {
        let Some(deadline) = fixture.state().frame_callbacks_deadline() else {
            return;
        };
        fixture.state_mut().frame_callbacks_due(deadline);
        fixture.roundtrip(client).expect("a roundtrip");
    }
}

/// judgment-log 135 (J-10166), its other half: an orphan the fallback paced, made a
/// subsurface of its window again, is paced by its window's output from the window's next
/// commit: that output's clock is woken, and its frame answers the subsurface.
#[test]
fn an_orphan_made_a_subsurface_again_is_paced_by_its_windows_output() {
    let (mut fixture, mut client, toplevel, subsurface) = shown_subsurface();
    let id = fixture.output_id();
    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    client
        .request_subsurface_frame(subsurface)
        .expect("a frame request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fallback_ticks(&mut fixture, &mut client, 1);
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        1,
        "the premise: the fallback answers the orphan"
    );

    client
        .make_subsurface_again(subsurface, toplevel)
        .expect("a subsurface again");
    client
        .request_subsurface_frame(subsurface)
        .expect("a frame request, applied with its parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().take_redraw();
    request(&mut fixture, &mut client, toplevel);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&id),
        "its window's output's clock is woken"
    );
    assert_eq!(client.subsurface_frames_done(subsurface), 1);
    frame(
        &mut fixture,
        &mut client,
        id,
        after(now(), Duration::from_secs(2)),
        FRAME_60,
    );
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        2,
        "by its window's output"
    );
}

/// W7C-R2-2: an orphan the fallback paced, made a (synchronized) subsurface of its shown window
/// again, waits for its window's output from its first commit, though that commit applies
/// before its window's (whose commit gives the window's tree its pacer) while the fallback's
/// tick is due: no tick answers its frame callback early or discards its presentation
/// feedback; its output's frame answers the callback, and the feedback is presented.
#[test]
fn an_orphan_made_a_synchronized_subsurface_again_waits_for_its_windows_output() {
    let t0 = now();
    let pin = Pin::at(t0);
    let (mut fixture, mut client, toplevel, subsurface) = shown_subsurface();
    let id = fixture.output_id();
    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    client
        .request_subsurface_frame(subsurface)
        .expect("a frame request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fallback_ticks(&mut fixture, &mut client, 1);
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        1,
        "the premise: the fallback answers the orphan"
    );

    let t1 = after(t0, FALLBACK_INTERVAL * 2);
    pin.set(t1);
    client
        .make_subsurface_again(subsurface, toplevel)
        .expect("a subsurface again");
    let feedback = client
        .request_presentation_feedback(subsurface)
        .expect("a feedback");
    client
        .request_subsurface_frame(subsurface)
        .expect("a framed commit, applied with its parent's");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    request(&mut fixture, &mut client, toplevel);
    fallback_ticks(&mut fixture, &mut client, 2);
    assert_eq!(
        (
            client.subsurface_frames_done(subsurface),
            client.feedback_event(feedback)
        ),
        (1, None),
        "nothing answered before its output's frame"
    );

    frame(&mut fixture, &mut client, id, after(t1, FRAME_60), FRAME_60);
    let state = fixture.state_mut();
    state.output_redrawn(id, Redraw::Submitted(FrameId(1)));
    state.frame_shown(
        id,
        FrameId(1),
        Shown::vblank(after(t1, FRAME_60 * 2), FRAME_60, 1, true),
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        (
            client.subsurface_frames_done(subsurface),
            matches!(
                client.feedback_event(feedback),
                Some(FeedbackEvent::Presented(_))
            )
        ),
        (2, true),
        "by its window's output"
    );
}

/// W7C-R2-2's guard: an orphan made a synchronized subsurface again of a window no output
/// shows (hidden) is answered by the fallback, as the window's other surfaces are, though
/// its window's commit that applies it asks nothing (its pacer before and after is the
/// fallback).
#[test]
fn an_orphan_made_a_synchronized_subsurface_of_a_hidden_window_is_answered_by_the_fallback() {
    let (mut fixture, mut client, toplevel, subsurface) = shown_subsurface();
    let window = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetHidden(window, true)));
    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client
        .make_subsurface_again(subsurface, toplevel)
        .expect("a subsurface again");
    client
        .request_subsurface_frame(subsurface)
        .expect("a framed commit, applied with its parent's");
    client
        .commit(toplevel)
        .expect("its window's commit, which asks nothing");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fallback_ticks(&mut fixture, &mut client, 2);
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        1,
        "by the fallback"
    );
}

/// G1c-fc-c-1: a frame callback a subsurface's commit asked for, applied while it was a
/// subsurface, is answered by the fallback once its wl_subsurface went with nothing pending
/// (no commit handler runs then): the idle maintenance hands every orphan to the fallback,
/// not only those whose commits wait.
#[test]
fn an_orphans_frame_callback_applied_before_it_was_an_orphan_is_answered_by_the_fallback() {
    let (mut fixture, mut client, _, subsurface) = shown_subsurface();
    let id = fixture.output_id();
    client
        .request_subsurface_frame(subsurface)
        .expect("a frame request, applied at once");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().take_redraw();
    frame(&mut fixture, &mut client, id, now(), FRAME_60);
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        0,
        "its output walks it no more"
    );

    fixture.state_mut().pace_waiting_orphans();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fallback_ticks(&mut fixture, &mut client, 2);
    assert_eq!(
        client.subsurface_frames_done(subsurface),
        1,
        "by the fallback"
    );
}

/// G1c-fc-c-1, the presentation feedback: that of a subsurface's commit applied while it was a
/// subsurface is discarded by the fallback once its wl_subsurface went with nothing pending.
#[test]
fn an_orphans_feedback_applied_before_it_was_an_orphan_is_discarded() {
    let (mut fixture, mut client, _, subsurface) = shown_subsurface();
    let feedback = client
        .request_presentation_feedback(subsurface)
        .expect("a feedback");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a commit that asks for it, applied at once");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.state_mut().pace_waiting_orphans();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fallback_ticks(&mut fixture, &mut client, 2);
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Discarded)
    );
}

/// How many followed subsurfaces the looks for lost parents read so far.
fn subsurface_reads(fixture: &Fixture) -> usize {
    fixture
        .state()
        .frame_callbacks
        .counts
        .subsurface_reads
        .get()
}

/// A take of the redraw requests: how many of the fixture's outputs it asks to redraw for a
/// surface gone ([`DamageCause::Destroyed`]).
fn outputs_asked_for_a_loss(fixture: &mut Fixture) -> usize {
    let outputs = fixture.output_ids();
    let redraw = fixture.state_mut().take_redraw();
    outputs
        .iter()
        .filter(|&&o| {
            redraw
                .damage_of(o)
                .is_some_and(|d| d.causes().contains(DamageCause::Destroyed))
        })
        .count()
}

/// G1c-fc-adv-1: the look for subsurfaces that lost their parent without a commit reads at
/// most 256 of them per take of the redraw requests, however many a client made (here 1000
/// under a parent in no window's tree: an orphan, as the test client has no surface without a
/// role); one made after them that loses its parent before any look read it (W7C-R2-8) is
/// still found within as many takes as it takes to read them all, which ask every output
/// once.
#[test]
fn the_look_for_lost_parents_reads_at_most_256_subsurfaces_a_take() {
    const BUDGET: usize = 256;
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let parent = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a parent");
    client
        .destroy_subsurface_role(parent)
        .expect("the parent in no window's tree");
    for _ in 0..1000 {
        client
            .create_subsurface(parent, (0, 0))
            .expect("a subsurface");
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let takes = 1002_usize.div_ceil(BUDGET);
    let mut reads = Vec::new();
    for _ in 0..takes {
        let before = subsurface_reads(&fixture);
        outputs_asked_for_a_loss(&mut fixture);
        reads.push(subsurface_reads(&fixture) - before);
    }

    let later = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a later subsurface");
    client
        .attach_subsurface_shm(later, ShmContents::Zero)
        .expect("its buffer");
    client.commit(toplevel).expect("it shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .destroy_subsurface_role(later)
        .expect("it loses its parent before any look read it");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let mut asked = 0;
    for _ in 0..=takes {
        let before = subsurface_reads(&fixture);
        asked += outputs_asked_for_a_loss(&mut fixture);
        reads.push(subsurface_reads(&fixture) - before);
    }
    assert_eq!(
        (reads.iter().max(), asked),
        (Some(&BUDGET), fixture.output_ids().len()),
        "the most subsurfaces a take read; the outputs the takes asked for the later one"
    );
}

/// G1c-fc-adv-1: the subsurfaces gone are forgotten at the idle maintenance, so that the look
/// for lost parents spends no reads on them (each look forgot them before it had a budget),
/// in the look's order and in the table of the subsurfaces alike (W7C-R2-8).
#[test]
fn the_maintenance_forgets_the_subsurfaces_gone() {
    let (mut fixture, mut client, toplevel, _) = shown_subsurface();
    let gone: Vec<ClientSubsurface> = (0..1000)
        .map(|_| {
            client
                .create_subsurface(toplevel, (0, 0))
                .expect("a subsurface")
        })
        .collect();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for &subsurface in &gone {
        client
            .destroy_subsurface_role(subsurface)
            .expect("its role goes");
        client
            .destroy_subsurface_surface(subsurface)
            .expect("its surface goes");
    }
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.state_mut().pace_waiting_orphans();
    let callbacks = &fixture.state().frame_callbacks;
    let in_order: HashSet<ObjectId> = callbacks.look_order.iter().cloned().collect();
    let followed: HashSet<ObjectId> = callbacks.subsurfaces.keys().cloned().collect();
    let kept = (in_order.len(), followed == in_order);
    let before = subsurface_reads(&fixture);
    fixture.state_mut().take_redraw();
    assert_eq!(
        (kept, subsurface_reads(&fixture) - before),
        ((1, true), 1),
        "the shown subsurface alone, in the look's order and the table alike; the reads of a \
         take"
    );
}

/// W7C-R2-6: a subsurface past the 256 a take's look reads whose wl_subsurface went with
/// nothing pending is found by the next idle maintenance, which reads every subsurface: after
/// one take and one maintenance every output is asked to redraw for it, not only once the
/// takes reached it (about a second apart on a quiet desk).
#[test]
fn the_maintenance_finds_a_lost_parent_past_the_takes_budget() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    for _ in 0..2 * 256 {
        client
            .create_subsurface(toplevel, (0, 0))
            .expect("another subsurface");
    }
    let later = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a later subsurface");
    client
        .attach_subsurface_shm(later, ShmContents::Zero)
        .expect("its buffer");
    client.commit(toplevel).expect("it shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .destroy_subsurface_role(later)
        .expect("it loses its parent");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let first = outputs_asked_for_a_loss(&mut fixture);
    fixture.state_mut().pace_waiting_orphans();
    let after_maintenance = outputs_asked_for_a_loss(&mut fixture);
    assert_eq!(
        (first, after_maintenance),
        (0, fixture.output_ids().len()),
        "the outputs asked for it by the first take, and by the take after the maintenance"
    );
}

/// W7C-R2-7: a subsurface whose parent's wl_surface is destroyed loses its parent with it, and
/// that destruction asks every output once: the look that reads the subsurface later (past
/// the 256 a take reads) does not ask them again.
#[test]
fn a_destroyed_parents_subsurfaces_are_not_counted_lost_again() {
    const OTHERS: usize = 256;
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    for _ in 0..OTHERS {
        client
            .create_subsurface(toplevel, (0, 0))
            .expect("another subsurface");
    }
    let parent = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a parent");
    client
        .create_subsurface(parent, (0, 0))
        .expect("its subsurface");
    client.commit(toplevel).expect("they join the window");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .destroy_subsurface_role(parent)
        .expect("the parent's role goes");
    client
        .destroy_subsurface_surface(parent)
        .expect("the parent's surface goes");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let outputs = fixture.output_ids().len();
    let asked: Vec<usize> = (0..=(OTHERS + 2).div_ceil(256))
        .map(|_| outputs_asked_for_a_loss(&mut fixture))
        .collect();
    assert_eq!(
        asked,
        [outputs, 0, 0],
        "the outputs each take asked to redraw for a surface gone: for the parent's destruction \
         alone"
    );
}

/// How many surfaces a framed commit of a leaf gives their pacer, in a window's former
/// subsurface (an orphan now) with `leaves` desynchronized subsurfaces, once a commit of
/// another leaf made the orphan's tree known to the fallback.
fn repaces_of_a_leafs_commit(leaves: usize) -> usize {
    let (mut fixture, mut client, toplevel, _) = shown_subsurface();
    let root = client
        .create_subsurface(toplevel, (0, 0))
        .expect("the orphan to be");
    let leaves: Vec<ClientSubsurface> = (0..leaves)
        .map(|_| client.create_subsurface(root, (0, 0)).expect("a leaf"))
        .collect();
    client
        .commit(toplevel)
        .expect("the subsurfaces join the window");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.destroy_subsurface_role(root).expect("an orphan");
    client
        .request_subsurface_frame(leaves[0])
        .expect("a framed commit: the orphan's tree is known");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let repaces = |fixture: &Fixture| fixture.state().frame_callbacks.counts.repaces.get();

    let before = repaces(&fixture);
    client
        .request_subsurface_frame(leaves[leaves.len() - 1])
        .expect("a framed commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    repaces(&fixture) - before
}

/// W7C-R2-3 (G1-own-1 in one wide tree): a commit in a known orphan's tree gives its own
/// surface its pacer, not every surface of the tree, so that the leaves of one orphan each
/// committing once cost as many repaces as leaves, not their square: a leaf's commit costs
/// the same under an orphan of 10 leaves as under one of 100.
#[test]
fn a_commit_in_a_wide_orphans_tree_repaces_its_own_surface() {
    assert_eq!(
        repaces_of_a_leafs_commit(10),
        repaces_of_a_leafs_commit(100),
        "the surfaces a leaf's commit repaced, of 10 leaves and of 100"
    );
}

/// W7C-R2-1: a frame callback and presentation feedback that a subsurface asked of the
/// fallback (its output off), applied before its wl_subsurface went with nothing pending, are
/// answered once the idle maintenance finds the orphan, though the fallback's tick that was due
/// for them came without them (no window's tree held the orphan any more, and no commit made
/// it known) and its pacer did not change (the fallback before and after).
#[test]
fn an_orphans_callback_the_fallbacks_tick_missed_is_answered_after_the_maintenance() {
    let (mut fixture, mut client, _, subsurface) = shown_subsurface();
    let id = fixture.output_id();
    fixture.state_mut().set_output_paced(id, false);
    let feedback = client
        .request_presentation_feedback(subsurface)
        .expect("a feedback");
    client
        .request_subsurface_frame(subsurface)
        .expect("a framed commit that asks for the feedback too, applied at once");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .destroy_subsurface_role(subsurface)
        .expect("an orphan");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fallback_ticks(&mut fixture, &mut client, 3);
    assert_eq!(
        (
            client.subsurface_frames_done(subsurface),
            fixture.state().frame_callbacks_deadline()
        ),
        (0, None),
        "the premise: the fallback's tick missed the orphan, and nothing waits for another"
    );

    fixture.state_mut().pace_waiting_orphans();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fallback_ticks(&mut fixture, &mut client, 2);
    assert_eq!(
        (
            client.subsurface_frames_done(subsurface),
            client.feedback_event(feedback)
        ),
        (1, Some(&FeedbackEvent::Discarded)),
        "answered by the fallback"
    );
}

/// The cursor surface is paced by the output the pointer is on.
#[test]
fn the_cursor_surface_is_paced_by_the_pointers_output() {
    let (mut fixture, left, right) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    place(&mut fixture, &mut client, (1300.0, 100.0));
    fixture.pointer_at(1310.0, 110.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    client.request_cursor_frame().expect("a frame request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&right)
    );

    let t = now();
    fixture
        .state_mut()
        .send_frame_callbacks(left, t, Some(FRAME_60));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.cursor_frames_done(), 0, "not by the left output");

    fixture
        .state_mut()
        .send_frame_callbacks(right, t, Some(FRAME_144));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.cursor_frames_done(), 1);
}
