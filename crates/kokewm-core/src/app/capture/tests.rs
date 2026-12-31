// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m3-plan 5 章 C1–C4): the capture sessions of outputs, toplevels and the cursor, the
//! buffers they are told to take (the format answers), and their frames as the capture
//! engine draws them (on a fake drawer: the scene changes, the GPU completes and the device
//! is lost when a test says): an output's on its frames, a toplevel's and the cursor's on
//! offscreens of their own; what paces a captured window that no output shows; the INFO
//! lines of their starts and ends; a shared window's Captured look (`shared`); what a
//! locked session keeps from them (`locked`), and the rules that hide windows and panels
//! (`hidden`).

use std::time::Duration;

use koke_geom::{Framebuffer, Rect, Scale120, Size};
use koke_render::EncodeDamage;
use koke_time::{Clock as _, MonoTime};
use smithay::output::Mode;
use wayland_client::protocol::wl_shm::Format;

use super::{SESSIONS_PER_CLIENT, SessionCaps};
use crate::app::census_keys::{CAPTURE_FRAMES, CAPTURE_SESSIONS, CAPTURE_WAITS};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge::Effect;
use crate::app::redraw::{DamageCause, DamageCauses};
use crate::assert_census_eq;
use crate::elements::scene::{CaptureContent, SceneCursor};
use crate::testkit::client::{
    CaptureConstraints, CaptureFrameState, ClientCapture, ClientCaptureFrame, ClientSurface,
    CursorEvent, CursorShape, ShmContents, TestClient,
};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

mod hidden;
mod locked;
mod names_cost;
mod screencopy;
mod shared;
mod tone;

/// The shm formats every session is told, in this order (ADR-010 decision 8).
const SHM: [Format; 4] = [
    Format::Argb8888,
    Format::Xrgb8888,
    Format::Abgr8888,
    Format::Xbgr8888,
];
/// `failure_reason.unknown`.
const UNKNOWN: u32 = 0;
/// `failure_reason.buffer_constraints`.
const BUFFER_CONSTRAINTS: u32 = 1;
/// `failure_reason.stopped`.
const STOPPED: u32 = 2;

fn constraints(size: (u32, u32)) -> CaptureConstraints {
    CaptureConstraints {
        size: Some(size),
        shm_formats: SHM.to_vec(),
        dmabuf_device: None,
        dmabuf_formats: Vec::new(),
        dones: 1,
        stopped: false,
    }
}

fn settle(fixture: &mut Fixture, clients: &mut [&mut TestClient]) {
    fixture.settle(clients).unwrap();
}

/// A client with a window mapped, and a client that bound the toplevel list and saw it.
fn window_and_lister(
    fixture: &mut Fixture,
) -> (
    TestClient,
    crate::testkit::client::ClientToplevel,
    TestClient,
) {
    let mut app = fixture.connect().unwrap();
    let toplevel = fixture.map_toplevel(&mut app).unwrap();
    let mut lister = fixture.connect().unwrap();
    lister.bind_toplevel_list().unwrap();
    settle(fixture, &mut [&mut app, &mut lister]);
    assert_eq!(lister.foreign_toplevels().len(), 1);
    (app, toplevel, lister)
}

/// An output's session takes buffers of the output's mode (its framebuffer's size, before
/// the transform) in the four 8-bit formats; no dmabuf until the engine writes them (C2).
#[test]
fn an_output_session_is_told_the_mode_size_and_the_shm_formats() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut grim = fixture.connect().unwrap();
    let first = grim.capture_output("fixture-1", false).unwrap();
    let second = grim.capture_output("fixture-2", true).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_constraints(first),
        Some(&constraints((1920, 1200)))
    );
    assert_eq!(
        grim.capture_constraints(second),
        Some(&constraints((1280, 800)))
    );
}

/// A toplevel's session takes buffers of the window's geometry at its output's scale.
#[test]
fn a_toplevel_session_is_told_the_geometry_at_its_outputs_scale() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    // 64x48 at 1.5 (the first output's).
    assert_eq!(
        lister.capture_constraints(capture),
        Some(&constraints((96, 72)))
    );
}

/// The cursor's session takes buffers of the cursor's size at the source's scale.
#[test]
fn a_cursor_session_is_told_the_cursor_size() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut client = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut client]);
    let capture = client.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut client]);
    // The default size, 24, at 1.5.
    assert_eq!(
        client.capture_constraints(capture),
        Some(&constraints((36, 36)))
    );
}

/// A session holds one frame at a time: a second `create_frame` is a protocol error
/// (`duplicate_frame`, which Smithay sends since cf43a02; ADR-010 decision 9).
#[test]
fn a_second_frame_of_a_session_is_a_protocol_error() {
    let mut fixture = Fixture::new().unwrap();
    let mut grim = fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    grim.create_capture_frame(capture).unwrap();
    grim.create_capture_frame(capture).unwrap();
    assert!(fixture.roundtrip(&mut grim).is_err());
}

/// A cursor session gives one capture session: a second `get_capture_session` is a
/// protocol error (`duplicate_session`) that ends the client, not kokeWM.
#[test]
fn a_second_capture_session_of_a_cursor_session_is_a_protocol_error() {
    let mut fixture = Fixture::new().unwrap();
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    grim.get_cursor_capture_session_again(capture).unwrap();
    assert!(fixture.roundtrip(&mut grim).is_err());

    let mut other = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut other]);
    let capture = other.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut other]);
    assert_eq!(
        other.capture_constraints(capture),
        Some(&constraints((24, 24)))
    );
}

/// When the window goes, its session stops; when it changes size, the session is told.
#[test]
fn a_toplevel_session_follows_its_window() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_constraints(capture).unwrap().size,
        Some((64, 48))
    );

    app.attach_shm(
        toplevel,
        ShmContents::SizedPattern {
            width: 100,
            height: 60,
        },
    )
    .unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let now = lister.capture_constraints(capture).unwrap();
    assert_eq!((now.size, now.dones), (Some((100, 60)), 2));

    app.unmap(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(lister.capture_stopped(capture));
}

/// When the output goes, its sessions stop; a source of an output kokeWM does not show
/// windows on, or of a toplevel that is gone, is a stopped session.
#[test]
fn an_output_session_stops_with_its_output() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut grim = fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-2", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert!(!grim.capture_stopped(capture));
    let second = fixture.output_ids()[1];
    fixture.remove_output(second);
    settle(&mut fixture, &mut [&mut grim]);
    assert!(grim.capture_stopped(capture));
}

#[test]
fn a_source_of_a_toplevel_that_is_gone_is_a_stopped_session() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    app.unmap(toplevel).unwrap();
    // The list's handle is closed, but the client may still name it.
    fixture.roundtrip(&mut app).unwrap();
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(lister.capture_stopped(capture));
    assert_eq!(lister.capture_constraints(capture).unwrap().size, None);
}

/// The census with the cursor's image at the fixture's scale (1) cached, as a cursor
/// session caches it in the cursor's cache (the outputs', which keeps it after the session).
fn census_with_the_cursor_cached(fixture: &mut Fixture) -> koke_resource::census::CensusSnapshot {
    fixture.state_mut().cursor_capture(Scale120::ONE);
    fixture.census()
}

/// Every session is counted while it lives (`capture.sessions`), and none is left once
/// their clients destroyed them or went.
#[test]
fn sessions_are_counted_until_they_or_their_clients_go() {
    let mut fixture = Fixture::new().unwrap();
    let base = census_with_the_cursor_cached(&mut fixture);
    let mut grim = fixture.connect().unwrap();
    let first = grim.capture_output("fixture-1", false).unwrap();
    let _second = grim.capture_output("fixture-1", true).unwrap();
    let _cursor = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(fixture.census().count(CAPTURE_SESSIONS), 3);
    grim.destroy_capture(first);
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(fixture.census().count(CAPTURE_SESSIONS), 2);
    fixture.disconnect(grim).unwrap();
    assert_census_eq!(base, fixture.census());
}

/// The line that tells a client's session was stopped past a cap.
const PAST_THE_CAP: &str = "a capture session is stopped: past the capture sessions' cap";

/// G1c-rt-a-1: kokeWM holds at most [`SESSIONS_PER_CLIENT`] image-copy sessions of one
/// client: the next ones are stopped at once (Smithay stops a session kokeWM does not
/// hold), the log tells it once for the client's connection, and a session its client
/// destroys frees a slot.
#[test]
fn a_clients_session_past_its_cap_is_stopped() {
    let mut fixture = Fixture::new().unwrap();
    let mut grim = fixture.connect().unwrap();
    let held: Vec<ClientCapture> = (0..SESSIONS_PER_CLIENT)
        .map(|_| grim.capture_output("fixture-1", false).unwrap())
        .collect();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        fixture.state_mut().capture_sessions().len(),
        SESSIONS_PER_CLIENT
    );
    assert!(held.iter().all(|&c| !grim.capture_stopped(c)));

    let (past, log) = capture(|| {
        let past = [
            grim.capture_output("fixture-1", false).unwrap(),
            grim.capture_output("fixture-1", true).unwrap(),
        ];
        settle(&mut fixture, &mut [&mut grim]);
        past
    });
    assert!(past.iter().all(|&c| grim.capture_stopped(c)));
    assert_eq!(
        fixture.state_mut().capture_sessions().len(),
        SESSIONS_PER_CLIENT
    );
    let told = log.lines(PAST_THE_CAP);
    assert_eq!(told.len(), 1, "{log:?}");
    assert_eq!(told[0].level, tracing::Level::WARN);

    grim.destroy_capture(held[0]);
    settle(&mut fixture, &mut [&mut grim]);
    let again = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert!(!grim.capture_stopped(again), "a slot was freed");
    assert_eq!(
        fixture.state_mut().capture_sessions().len(),
        SESSIONS_PER_CLIENT
    );
}

/// G1c-rt-a-1: a cursor session counts against its client's cap as a session does.
#[test]
fn a_clients_cursor_session_past_its_cap_is_stopped() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut client]);
    let held: Vec<ClientCapture> = (0..SESSIONS_PER_CLIENT)
        .map(|_| client.capture_cursor("fixture-1").unwrap())
        .collect();
    settle(&mut fixture, &mut [&mut client]);
    assert!(held.iter().all(|&c| !client.capture_stopped(c)));

    let past = client.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut client]);
    assert!(client.capture_stopped(past));
    assert_eq!(
        fixture.state_mut().capture_sessions().len(),
        SESSIONS_PER_CLIENT
    );

    client.destroy_cursor_session(held[0]);
    settle(&mut fixture, &mut [&mut client]);
    let again = client.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut client]);
    assert!(!client.capture_stopped(again), "a slot was freed");
    assert_eq!(
        fixture.state_mut().capture_sessions().len(),
        SESSIONS_PER_CLIENT
    );
}

/// G1c-rt-a-1: past the cap of all clients' sessions, a client under its own cap has its
/// new session stopped too.
#[test]
fn a_session_past_the_cap_of_all_clients_is_stopped() {
    let mut fixture = Fixture::new().unwrap();
    fixture.state_mut().set_capture_session_caps(SessionCaps {
        per_client: 2,
        total: 3,
    });
    let (mut a, mut b) = (fixture.connect().unwrap(), fixture.connect().unwrap());
    let of_a: Vec<ClientCapture> = (0..3)
        .map(|_| a.capture_output("fixture-1", false).unwrap())
        .collect();
    settle(&mut fixture, &mut [&mut a, &mut b]);
    let of_b: Vec<ClientCapture> = (0..2)
        .map(|_| b.capture_output("fixture-1", false).unwrap())
        .collect();
    settle(&mut fixture, &mut [&mut a, &mut b]);

    let stopped = |client: &TestClient, of: &[ClientCapture]| {
        of.iter()
            .map(|&c| client.capture_stopped(c))
            .collect::<Vec<_>>()
    };
    assert_eq!(stopped(&a, &of_a), [false, false, true], "a's own cap");
    assert_eq!(stopped(&b, &of_b), [false, true], "the cap of all");
    assert_eq!(fixture.state_mut().capture_sessions().len(), 3);
}

/// G1c-rt-a-1: a pass over the offscreen captures asks the scheduler for the due sinks
/// once, not once a session: 100 sessions of one window look at 100 sinks, not 100².
#[test]
fn an_offscreen_pass_looks_at_each_sink_once() {
    let mut fixture = Fixture::new().unwrap();
    fixture.state_mut().set_capture_session_caps(SessionCaps {
        per_client: 100,
        total: 100,
    });
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    for _ in 0..100 {
        lister.capture_foreign_toplevel(0).unwrap();
    }
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(fixture.state_mut().capture_sessions().len(), 100);

    fixture.state().take_capture_sink_visits();
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);

    assert!(jobs.is_empty(), "no session asked for a frame");
    assert_eq!(fixture.state().take_capture_sink_visits(), 100);
}

/// G1c-rt-a-1 (3)(4): kokeWM counts which windows the sessions and casts capture as they come
/// and go. With a hundred sessions of one window, a commit of another window looks up no
/// session's source to know whether that window is captured, and the shares of windows' frames
/// look the one window's share up once, not once a session; the window is captured until its
/// last session ends.
#[test]
fn a_hundred_sessions_of_one_window_are_not_walked_for_another_window_or_the_shares() {
    let mut fixture = Fixture::two_outputs().unwrap();
    fixture.state_mut().set_capture_session_caps(SessionCaps {
        per_client: 128,
        total: 128,
    });
    let (mut app, mut lister, _) = decorated_window_and_lister(&mut fixture);
    let captured = only_window(&fixture);
    let held: Vec<ClientCapture> = (0..100)
        .map(|_| lister.capture_foreign_toplevel(0).unwrap())
        .collect();
    fixture.map_toplevel(&mut app).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(fixture.state_mut().capture_sessions().len(), 100);
    let other = (fixture.state().windows().iter())
        .map(|(id, _)| id)
        .find(|&id| id != captured)
        .expect("the other window");
    let surface = fixture.state().windows().get(other).unwrap().window();
    let surface = surface.toplevel().unwrap().wl_surface().clone();

    fixture.state().take_capture_source_lookups();
    let _ = fixture
        .state()
        .commit_route(&surface, fixture.state().paced_output(&surface));
    let routed = fixture.state().take_capture_source_lookups();
    let shares = fixture.state().frame_shares();
    let shared = fixture.state().take_capture_source_lookups();
    assert_eq!(
        (routed, shared),
        (0, 1),
        "a commit of the other window walks no session; the one share is looked up once"
    );
    assert_eq!(shares, [(captured, scale(180))]);
    assert_eq!(fixture.state().capture_interval(other), None);
    assert!(fixture.state().capture_interval(captured).is_some());
    assert_eq!(fixture.state().frame_shared_windows(), [captured]);

    for capture in held {
        lister.destroy_capture(capture);
    }
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(fixture.state_mut().capture_sessions().len(), 0);
    assert_eq!(
        fixture.state().capture_interval(captured),
        None,
        "its last session ended"
    );
    assert_eq!(fixture.state().frame_shares(), []);
}

/// How a client lets go of a cursor session and the capture session it gave.
#[derive(Clone, Copy, Debug)]
enum LetGo {
    CaptureSessionFirst,
    CursorSessionFirst,
    Disconnect,
}

/// A cursor session and its capture session, with a frame whose buffer and damage are
/// attached if `with_frame`, let go of as `how`: Smithay frees them (CP-M3-1a D2-1: they
/// held each other strongly, so neither was ever freed).
fn cursor_session_is_freed(how: LetGo, with_frame: bool) {
    let mut fixture = Fixture::new().unwrap();
    let base = census_with_the_cursor_cached(&mut fixture);
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(fixture.census().count(CAPTURE_SESSIONS), 1);
    if with_frame {
        let frame = grim.create_capture_frame(capture).unwrap();
        grim.attach_capture_buffer(frame, 24, 24).unwrap();
        settle(&mut fixture, &mut [&mut grim]);
    }

    match how {
        LetGo::CaptureSessionFirst => {
            grim.destroy_capture(capture);
            settle(&mut fixture, &mut [&mut grim]);
            grim.destroy_cursor_session(capture);
            settle(&mut fixture, &mut [&mut grim]);
        }
        LetGo::CursorSessionFirst => {
            grim.destroy_cursor_session(capture);
            settle(&mut fixture, &mut [&mut grim]);
            grim.destroy_capture(capture);
            settle(&mut fixture, &mut [&mut grim]);
        }
        LetGo::Disconnect => {}
    }
    fixture.disconnect(grim).unwrap();
    assert_census_eq!(base, fixture.census());
}

#[test]
fn a_cursor_session_is_freed_when_its_capture_session_goes_first() {
    cursor_session_is_freed(LetGo::CaptureSessionFirst, false);
}

#[test]
fn a_cursor_session_is_freed_when_it_goes_before_its_capture_session() {
    cursor_session_is_freed(LetGo::CursorSessionFirst, false);
}

#[test]
fn a_cursor_session_is_freed_when_its_client_goes() {
    cursor_session_is_freed(LetGo::Disconnect, false);
}

/// The frame of the capture session is kept, with its buffer and damage, while the cursor
/// session goes first.
#[test]
fn a_cursor_session_with_a_frame_is_freed_when_it_goes_first() {
    cursor_session_is_freed(LetGo::CursorSessionFirst, true);
}

/// A capture session whose cursor session went (it stops) still lets a frame made since go
/// when the frame is destroyed: the next `create_frame` is no `duplicate_frame` (CP-M3-1a
/// D2-1's triage: Smithay looked for the frame only in the cursor sessions it still listed).
#[test]
fn a_capture_session_whose_cursor_session_went_makes_a_new_frame() {
    let mut fixture = Fixture::new().unwrap();
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    grim.destroy_cursor_session(capture);
    settle(&mut fixture, &mut [&mut grim]);
    assert!(grim.capture_stopped(capture));
    let frame = grim.create_capture_frame(capture).unwrap();
    settle(&mut fixture, &mut [&mut grim]);

    grim.destroy_capture_frame(frame);
    grim.create_capture_frame(capture).unwrap();
    assert!(fixture.roundtrip(&mut grim).is_ok(), "no duplicate_frame");
}

/// A frame made before its source went and captured after fails, as `stopped`, exactly
/// once (CP-M3-1a D2-2: Smithay recorded the failure but never sent it); a frame made on
/// the stopped session fails as `stopped` too.
fn a_frame_captured_after_its_source_went_fails_as_stopped(
    fixture: &mut Fixture,
    clients: &mut [&mut TestClient],
    capture: ClientCapture,
    size: (i32, i32),
    take_the_source: impl FnOnce(&mut Fixture, &mut [&mut TestClient]),
) {
    let lister = clients.len() - 1;
    let frame = clients[lister].create_capture_frame(capture).unwrap();
    settle(fixture, clients);
    take_the_source(fixture, clients);
    settle(fixture, clients);
    assert!(clients[lister].capture_stopped(capture));

    clients[lister]
        .attach_capture_buffer(frame, size.0, size.1)
        .unwrap();
    clients[lister].capture_created_frame(frame).unwrap();
    settle(fixture, clients);
    assert_eq!(
        clients[lister].capture_frame_state(frame),
        Some(CaptureFrameState::Failed(STOPPED))
    );
    assert_eq!(clients[lister].capture_frame_outcomes(frame), 1);

    clients[lister].destroy_capture_frame(frame);
    let again = clients[lister]
        .capture_frame(capture, size.0, size.1)
        .unwrap();
    settle(fixture, clients);
    assert_eq!(
        clients[lister].capture_frame_state(again),
        Some(CaptureFrameState::Failed(STOPPED))
    );
    assert_eq!(clients[lister].capture_frame_outcomes(again), 1);
}

#[test]
fn a_toplevel_frame_captured_after_its_window_went_fails_as_stopped() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    a_frame_captured_after_its_source_went_fails_as_stopped(
        &mut fixture,
        &mut [&mut app, &mut lister],
        capture,
        (64, 48),
        |_, clients| clients[0].unmap(toplevel).unwrap(),
    );
}

#[test]
fn a_cursor_frame_captured_after_its_output_went_fails_as_stopped() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    let capture = grim.capture_cursor("fixture-2").unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert!(grim.capture_constraints(capture).is_some());
    a_frame_captured_after_its_source_went_fails_as_stopped(
        &mut fixture,
        &mut [&mut grim],
        capture,
        (24, 24),
        |fixture, _| {
            let second = fixture.output_ids()[1];
            fixture.remove_output(second);
        },
    );
}

/// The captures the output of `fixture` carries in its next frame (or an encode of its
/// scene), answered by `drawer`: how many were drawn.
fn draw(fixture: &mut Fixture, drawer: &mut FakeCaptureDrawer) -> usize {
    let id = fixture.output_id();
    let captures = fixture.state_mut().scene_for(id).captures;
    drawer.draw(captures)
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
    Rect::from_edges(l, t, r, b).expect("a valid rectangle")
}

/// A client with an output's capture session (no cursor) and a frame of it captured: the
/// client, the session and the frame.
fn capturing(fixture: &mut Fixture) -> (TestClient, ClientCapture, ClientCaptureFrame) {
    let mut grim = fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-1", false).unwrap();
    settle(fixture, &mut [&mut grim]);
    let frame = grim.capture_frame(capture, 1280, 800).unwrap();
    settle(fixture, &mut [&mut grim]);
    (grim, capture, frame)
}

/// ADR-010 decisions 2, 4 and 9: a session's first frame asks the outputs to draw, rides
/// the output's next frame forced, and is delivered once its GPU work completes, told the
/// whole buffer as damage, the output's transform and a presentation time; it is counted
/// until then (`capture.frames`), and waits until a frame carries it (`waiting`).
#[test]
fn an_output_frame_is_delivered_once_its_gpu_work_completes() {
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let mut drawer = FakeCaptureDrawer::new();
    let mut grim = fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    fixture.state_mut().take_redraw();
    let frame = grim.capture_frame(capture, 1280, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "the frame asks the outputs to draw"
    );
    assert_eq!(fixture.census().count(CAPTURE_FRAMES), 1);
    assert_eq!(fixture.state_mut().capture_sessions()[0].waiting, 1);

    assert_eq!(draw(&mut fixture, &mut drawer), 1);
    assert_eq!(
        fixture.state_mut().capture_sessions()[0].waiting,
        0,
        "a frame carries it"
    );
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Pending),
        "the GPU works"
    );
    assert_eq!(draw(&mut fixture, &mut drawer), 0, "it is drawn once");
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
    let told = grim.capture_frame_told(frame).unwrap();
    assert_eq!(
        told.damage,
        [(0, 0, 1280, 800)],
        "a first frame is all damage"
    );
    assert_eq!(told.transform, Some(0), "normal");
    assert!(told.presented.is_some());
    assert_eq!(fixture.census().count(CAPTURE_FRAMES), 0);

    grim.destroy_capture_frame(frame);
    fixture.disconnect(grim).unwrap();
    assert_census_eq!(base, fixture.census());
}

/// Judgment-log 146.4 (CC-08): a capture's frame asks the outputs to draw as something drawn
/// that moved without a commit (`DamageCause::Moved`, `kokectl debug frames`' `moved`), and
/// as nothing else.
#[test]
fn a_capture_frame_asks_the_outputs_as_something_moved() {
    let mut fixture = Fixture::new().unwrap();
    let mut grim = fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    fixture.state_mut().take_redraw();
    let frame = grim.capture_frame(capture, 1280, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        fixture.state_mut().take_redraw().causes(),
        DamageCauses::from([DamageCause::Moved])
    );
    grim.destroy_capture_frame(frame);
    fixture.disconnect(grim).unwrap();
}

/// Judgment-log 146.5 (J-11878): a capture's frame still asks every output, the outputs not
/// captured too (the damage is kept per output; a cause of its own routed to the captured
/// output is appendix A).
#[test]
fn a_capture_frame_still_asks_every_output() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut grim = fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    fixture.state_mut().take_redraw();
    let frame = grim.capture_frame(capture, 1920, 1200).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    let redraw = fixture.state_mut().take_redraw();
    for output in fixture.output_ids() {
        assert_eq!(
            redraw.damage_of(output).map(|damage| damage.causes()),
            Some(DamageCauses::from([DamageCause::Moved])),
            "{output:?}"
        );
    }
    grim.destroy_capture_frame(frame);
    fixture.disconnect(grim).unwrap();
}

/// ADR-010 decision 4: a later frame is drawn only once the scene changed since the
/// session's previous frame, and is told what changed.
#[test]
fn a_later_frame_waits_for_the_scene_to_change() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut grim, capture, first) = capturing(&mut fixture);
    draw(&mut fixture, &mut drawer);
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    grim.destroy_capture_frame(first);

    let second = grim.capture_frame(capture, 1280, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(draw(&mut fixture, &mut drawer), 0, "nothing changed");
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(second),
        Some(CaptureFrameState::Pending)
    );
    drawer.frame(EncodeDamage::Partial(vec![rect(10, 20, 30, 50)]));
    assert_eq!(draw(&mut fixture, &mut drawer), 1, "the scene changed");
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(second),
        Some(CaptureFrameState::Ready)
    );
    assert_eq!(
        grim.capture_frame_told(second).unwrap().damage,
        [(10, 20, 20, 30)]
    );
}

/// A frame that no frame drew (its ticket dropped: the frame failed, or the scene was
/// unknown) asks the outputs to draw again and rides their next frame.
#[test]
fn a_frame_no_frame_drew_rides_again() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut grim, _capture, frame) = capturing(&mut fixture);
    let id = fixture.output_id();
    drop(fixture.state_mut().scene_for(id).captures);
    fixture.state_mut().take_redraw();
    settle(&mut fixture, &mut [&mut grim]);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some()
    );
    assert_eq!(draw(&mut fixture, &mut drawer), 1);
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
}

/// W8-R3#13 (H1-1's E5 through a client's session): one copy request whose first ride was
/// let go unanswered (the frame it rode failed before it was drawn: `abandon_rest` drops the
/// tickets) is not answered then, waits again, asks the outputs to draw, rides their next
/// frame of its own (the sink's, not one the test makes), and is answered once.
#[test]
fn one_copy_request_completes_once_after_a_dropped_frame() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut grim, _capture, frame) = capturing(&mut fixture);
    let id = fixture.output_id();
    let rode = fixture.state_mut().scene_for(id).captures;
    assert_eq!(rode.len(), 1, "the request rides the frame");
    fixture.state_mut().take_redraw();

    drop(rode);
    settle(&mut fixture, &mut [&mut grim]);

    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Pending),
        "the failed frame answers nothing"
    );
    assert_eq!(grim.capture_frame_outcomes(frame), 0);
    assert_eq!(
        fixture.state_mut().capture_sessions()[0].waiting,
        1,
        "it waits for a frame again"
    );
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "it asks the outputs to draw"
    );
    assert_eq!(
        draw(&mut fixture, &mut drawer),
        1,
        "the sink rides the next frame"
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
    assert_eq!(grim.capture_frame_outcomes(frame), 1, "answered once");
    assert_eq!(fixture.census().count(CAPTURE_FRAMES), 0);
    assert_eq!(draw(&mut fixture, &mut drawer), 0, "nothing rides again");
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(grim.capture_frame_outcomes(frame), 1);
}

/// ADR-010 decision 10: a buffer that is not the source's size fails the frame
/// (`buffer_constraints`), even a larger one Smithay lets through; the session lives on.
#[test]
fn a_buffer_of_another_size_fails_its_frame() {
    let mut fixture = Fixture::new().unwrap();
    let mut grim = fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    let larger = grim.capture_frame(capture, 1300, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(larger),
        Some(CaptureFrameState::Failed(BUFFER_CONSTRAINTS))
    );
    assert!(!grim.capture_stopped(capture));
    assert_eq!(fixture.census().count(CAPTURE_FRAMES), 0);
}

/// ADR-035 decision 1: a single-pixel buffer holds no pixels to write: its frame fails
/// (`buffer_constraints`), and the session lives on.
#[test]
fn a_single_pixel_buffer_fails_its_frame() {
    let mut fixture = Fixture::new().unwrap();
    let mut grim = fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    let pixel = grim.capture_frame_into_pixel(capture).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(pixel),
        Some(CaptureFrameState::Failed(BUFFER_CONSTRAINTS))
    );
    assert!(!grim.capture_stopped(capture));
    assert_eq!(fixture.census().count(CAPTURE_FRAMES), 0);
}

/// ADR-010 decision 14: the device's loss fails the frame drawn on it (`unknown`; the
/// client may capture again), while one that waits to be drawn rides the new device's
/// frame.
#[test]
fn a_device_loss_fails_the_frames_drawn_on_it() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut grim, capture, drawn) = capturing(&mut fixture);
    draw(&mut fixture, &mut drawer);
    settle(&mut fixture, &mut [&mut grim]);
    drawer.lose();
    fixture.state_mut().capture_device_lost();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(drawn),
        Some(CaptureFrameState::Failed(UNKNOWN))
    );

    grim.destroy_capture_frame(drawn);
    let waiting = grim.capture_frame(capture, 1280, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    drawer.lose();
    fixture.state_mut().capture_device_lost();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(waiting),
        Some(CaptureFrameState::Pending)
    );
    assert_eq!(
        draw(&mut fixture, &mut drawer),
        1,
        "forced: the session's first frame"
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(waiting),
        Some(CaptureFrameState::Ready)
    );
}

/// CP-M3-1b's E1-01 (ADR-010 decision 11 as amended): a frame whose buffer is still in use
/// (a dmabuf's pending readers and writers; here a pipe stands in for its fences) waits in
/// the loop (`capture.waits`): no frame of the output carries it, while another session's
/// frame is drawn; once the buffer is idle it rides the output's next frame. A frame
/// destroyed while it waits ends its wait.
#[test]
fn a_frame_whose_buffer_is_busy_waits_without_holding_the_others() {
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let mut drawer = FakeCaptureDrawer::new();
    let mut grim = fixture.connect().unwrap();
    let busy = grim.capture_output("fixture-1", false).unwrap();
    let other = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);

    let (fence, signal) = rustix::pipe::pipe().unwrap();
    fixture.state_mut().hold_capture_frames_on(Some(fence));
    let waiting = grim.capture_frame(busy, 1280, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    fixture.state_mut().hold_capture_frames_on(None);
    assert_eq!(fixture.state().capture_frames_waiting_for_buffers(), 1);
    assert_eq!(fixture.census().count(CAPTURE_WAITS), 1);
    let drawn = grim.capture_frame(other, 1280, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        draw(&mut fixture, &mut drawer),
        1,
        "the other session's alone"
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(drawn),
        Some(CaptureFrameState::Ready)
    );
    assert_eq!(
        grim.capture_frame_state(waiting),
        Some(CaptureFrameState::Pending)
    );
    assert_eq!(draw(&mut fixture, &mut drawer), 0, "its buffer is busy");

    fixture.state_mut().take_redraw();
    rustix::io::write(&signal, b"x").unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(fixture.state().capture_frames_waiting_for_buffers(), 0);
    assert_eq!(fixture.census().count(CAPTURE_WAITS), 0);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "the idle buffer asks the outputs to draw"
    );
    assert_eq!(draw(&mut fixture, &mut drawer), 1, "it rides now");
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(waiting),
        Some(CaptureFrameState::Ready)
    );

    grim.destroy_capture_frame(waiting);
    let (fence, _signal) = rustix::pipe::pipe().unwrap();
    fixture.state_mut().hold_capture_frames_on(Some(fence));
    let gone = grim.capture_frame(busy, 1280, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    fixture.state_mut().hold_capture_frames_on(None);
    assert_eq!(fixture.census().count(CAPTURE_WAITS), 1);
    grim.destroy_capture_frame(gone);
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(fixture.census().count(CAPTURE_WAITS), 0, "its wait ended");
    assert_eq!(draw(&mut fixture, &mut drawer), 0);

    grim.destroy_capture_frame(drawn);
    fixture.disconnect(grim).unwrap();
    assert_census_eq!(base, fixture.census());
}

/// CP-M3-1b's E1-04: a frame is told the transform its output had when it was drawn, even
/// if the output turns before its GPU work completes; the next frame is told the new one.
#[test]
fn a_frame_is_told_the_transform_it_was_drawn_with() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut grim, capture, first) = capturing(&mut fixture);
    assert_eq!(draw(&mut fixture, &mut drawer), 1);
    settle(&mut fixture, &mut [&mut grim]);
    let turned = |transform| {
        koke_geom::OutputFrame::new(
            koke_geom::Point::new(0, 0),
            Size::new(1280, 800).unwrap(),
            Scale120::from_wire(120).unwrap(),
            transform,
        )
        .unwrap()
    };
    fixture.change_output(turned(koke_geom::Transform::_180));
    settle(&mut fixture, &mut [&mut grim]);
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(first),
        Some(CaptureFrameState::Ready)
    );
    assert_eq!(
        grim.capture_frame_told(first).unwrap().transform,
        Some(0),
        "drawn while the output was not turned"
    );

    grim.destroy_capture_frame(first);
    let second = grim.capture_frame(capture, 1280, 800).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    drawer.frame(EncodeDamage::Full);
    assert_eq!(draw(&mut fixture, &mut drawer), 1);
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_told(second).unwrap().transform,
        Some(2),
        "drawn on the turned output (180°)"
    );
}

/// m3-plan 6.1 (L2): a thousand captures, some sessions let go of with a frame drawn and
/// not completed, some frames destroyed before their GPU work completed, leave the census
/// as it was once their client is gone.
#[test]
fn a_thousand_captures_leave_the_census_as_it_was() {
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let mut drawer = FakeCaptureDrawer::new();
    let mut grim = fixture.connect().unwrap();
    for i in 0..1000 {
        let capture = grim.capture_output("fixture-1", i % 2 == 0).unwrap();
        settle(&mut fixture, &mut [&mut grim]);
        let frame = grim.capture_frame(capture, 1280, 800).unwrap();
        settle(&mut fixture, &mut [&mut grim]);
        assert_eq!(draw(&mut fixture, &mut drawer), 1, "capture {i}");
        match i % 3 {
            0 => {
                drawer.complete();
                settle(&mut fixture, &mut [&mut grim]);
                assert_eq!(
                    grim.capture_frame_state(frame),
                    Some(CaptureFrameState::Ready),
                    "capture {i}"
                );
                grim.destroy_capture_frame(frame);
            }
            1 => grim.destroy_capture_frame(frame),
            _ => {}
        }
        grim.destroy_capture(capture);
        settle(&mut fixture, &mut [&mut grim]);
        drawer.complete();
    }
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(fixture.census().count(CAPTURE_FRAMES), 0);
    assert_eq!(fixture.census().count(CAPTURE_SESSIONS), 0);
    fixture.disconnect(grim).unwrap();
    assert_census_eq!(base, fixture.census());
}

/// m3-plan 6.1 (L2): a hundred device losses during a capture each fail the frame drawn on
/// the lost device, and the session's next frame is drawn on the new one; the census is as
/// it was once the client is gone.
#[test]
fn a_hundred_losses_during_a_capture_leave_the_census_as_it_was() {
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut grim, capture, mut frame) = capturing(&mut fixture);
    for loss in 0..100 {
        assert_eq!(draw(&mut fixture, &mut drawer), 1, "loss {loss}");
        drawer.lose();
        fixture.state_mut().capture_device_lost();
        settle(&mut fixture, &mut [&mut grim]);
        assert_eq!(
            grim.capture_frame_state(frame),
            Some(CaptureFrameState::Failed(UNKNOWN)),
            "loss {loss}"
        );
        grim.destroy_capture_frame(frame);
        frame = grim.capture_frame(capture, 1280, 800).unwrap();
        settle(&mut fixture, &mut [&mut grim]);
        drawer.frame(EncodeDamage::Full);
        assert_eq!(draw(&mut fixture, &mut drawer), 1, "after loss {loss}");
        drawer.complete();
        settle(&mut fixture, &mut [&mut grim]);
        assert_eq!(
            grim.capture_frame_state(frame),
            Some(CaptureFrameState::Ready),
            "after loss {loss}"
        );
        grim.destroy_capture_frame(frame);
        frame = grim.capture_frame(capture, 1280, 800).unwrap();
        settle(&mut fixture, &mut [&mut grim]);
        drawer.frame(EncodeDamage::Full);
    }
    fixture.disconnect(grim).unwrap();
    assert_census_eq!(base, fixture.census());
}

/// The offscreen captures of the next iteration (toplevels' and cursors'), each answered
/// by `drawer` as a redraw of its offscreen (all of it changed if `changed`): the jobs.
fn draw_offscreens(
    fixture: &mut Fixture,
    drawer: &mut FakeCaptureDrawer,
    changed: bool,
) -> Vec<(Size<i32, Framebuffer>, Scale120, &'static str)> {
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    jobs.into_iter()
        .map(|job| {
            if changed {
                drawer.frame(EncodeDamage::Full);
            }
            drawer.draw(job.captures);
            let content = match job.content {
                CaptureContent::Window(_) => "window",
                CaptureContent::Withheld => "withheld",
                CaptureContent::Cursor(SceneCursor::Image(_)) => "cursor image",
                CaptureContent::Cursor(SceneCursor::Surface(_)) => "cursor surface",
                CaptureContent::PolicyCursor { .. } => "policy cursor",
            };
            (job.size, job.scale, content)
        })
        .collect()
}

fn size(w: i32, h: i32) -> Size<i32, Framebuffer> {
    Size::new(w, h).expect("a valid size")
}

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a valid scale")
}

/// The fixture's only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    windows.iter().map(|(id, _)| id).next().expect("one window")
}

/// ADR-010 decisions 4, 5 and 10 (m3-plan C3): a toplevel's frame is drawn on an offscreen
/// of its own (the window at the session's scale), forced at once for the session's first,
/// and delivered once its GPU work completes, told the whole buffer as damage and the
/// normal transform; nothing is drawn while no frame waits.
#[test]
fn a_toplevel_frame_is_drawn_on_its_offscreen_and_delivered() {
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(draw_offscreens(&mut fixture, &mut drawer, true), []);

    let frame = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, false),
        [(size(64, 48), scale(120), "window")],
        "forced: the session's first frame"
    );
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, true),
        [],
        "drawn once"
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
    let told = lister.capture_frame_told(frame).unwrap();
    assert_eq!(told.damage, [(0, 0, 64, 48)]);
    assert_eq!(told.transform, Some(0), "normal");
    assert!(told.presented.is_some());

    lister.destroy_capture_frame(frame);
    fixture.disconnect(lister).unwrap();
    fixture.disconnect(app).unwrap();
    assert_census_eq!(base, fixture.census());
}

/// ADR-010 decision 4: a toplevel's later frame is drawn once something changed since its
/// previous one (the drawer then finds what changed in the window), not before.
#[test]
fn a_later_toplevel_frame_waits_for_a_change() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let first = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    draw_offscreens(&mut fixture, &mut drawer, true);
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    lister.destroy_capture_frame(first);

    let second = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, true),
        [],
        "nothing changed"
    );
    app.rewrite(toplevel, [0, 0, 8, 8]).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, true),
        [(size(64, 48), scale(120), "window")]
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_frame_state(second),
        Some(CaptureFrameState::Ready)
    );
}

/// m3-plan 3 の 12 and ADR-010 decision 5: a window on another workspace (hidden by the
/// policy) and a minimized one are captured all the same, from their offscreens.
#[test]
fn hidden_and_minimized_windows_are_captured() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    for op in [
        WmOp::SetHidden(window, true),
        WmOp::SetMinimized(window, true),
    ] {
        fixture.state_mut().apply_effect(Effect::Wm(op));
        app.rewrite(toplevel, [0, 0, 8, 8]).unwrap();
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert_eq!(fixture.state().windows().shown_at(window), None, "{op:?}");
        let frame = lister.capture_frame(capture, 64, 48).unwrap();
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert_eq!(
            draw_offscreens(&mut fixture, &mut drawer, true),
            [(size(64, 48), scale(120), "window")],
            "{op:?}"
        );
        drawer.complete();
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert_eq!(
            lister.capture_frame_state(frame),
            Some(CaptureFrameState::Ready),
            "{op:?}"
        );
        lister.destroy_capture_frame(frame);
    }
}

/// ADR-010 decision 5 (m3-plan 2.2 の 2): a toplevel's offscreen keeps the scale its
/// session started at when the window goes to an output of another scale: the buffers keep
/// their size.
#[test]
fn a_toplevel_capture_keeps_its_scale_on_another_output() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let rect = koke_geom::Rect::new(
        koke_geom::Point::new(1300.0, 100.0),
        koke_geom::Size::new(64.0, 48.0).unwrap(),
    )
    .unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(window, rect)));
    app.rewrite(toplevel, [0, 0, 8, 8]).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_constraints(capture),
        Some(&constraints((96, 72))),
        "told once, at the first output's 1.5"
    );
    let frame = lister.capture_frame(capture, 96, 72).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, true),
        [(size(96, 72), scale(180), "window")]
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
}

/// ADR-010 decision 14: a device loss fails the toplevel frame drawn on it (`unknown`);
/// the next frame is drawn whole on the new device.
#[test]
fn a_device_loss_fails_the_toplevel_frame_drawn_on_it() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let frame = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    draw_offscreens(&mut fixture, &mut drawer, true);
    drawer.lose();
    fixture.state_mut().capture_device_lost();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_frame_state(frame),
        Some(CaptureFrameState::Failed(UNKNOWN))
    );
    lister.destroy_capture_frame(frame);
    let again = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, true).len(),
        1,
        "the device's loss is a change"
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_frame_state(again),
        Some(CaptureFrameState::Ready)
    );
}

/// A test cursor theme of `size`: `default` alone (FakeCursorTheme: a square image of the
/// size in pixels, its hotspot at (size / 4, size / 3)).
fn fake_cursor(fixture: &mut Fixture, size: u32) {
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), size);
}

/// ADR-010 decisions 7 and 10 (m3-plan C2's rest): a cursor session takes buffers of the
/// cursor image now (the theme's at the source's scale) and is told its hotspot in that
/// image, and the hotspot's position in the source's buffer while the pointer is on the
/// source; its frame draws the cursor's own image (nothing of the scene), forced at once.
#[test]
fn a_cursor_session_shows_the_cursor_image_its_hotspot_and_position() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    fake_cursor(&mut fixture, 24);
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    fixture.pointer_at(100.0, 50.0);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    // The first output's scale is 1.5: a 36-pixel image, its hotspot at (9, 12).
    assert_eq!(
        grim.capture_constraints(capture),
        Some(&constraints((36, 36)))
    );
    let told = grim.cursor_capture_told(capture).unwrap();
    assert!(told.on);
    assert_eq!(told.hotspot, Some((9, 12)));
    assert_eq!(told.position, Some((150, 75)));

    let frame = grim.capture_frame(capture, 36, 36).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, false),
        [(size(36, 36), scale(180), "cursor image")]
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );

    // The pointer goes to the other output: it leaves this source.
    fixture.pointer_at(1400.0, 50.0);
    settle(&mut fixture, &mut [&mut grim]);
    let told = grim.cursor_capture_told(capture).unwrap();
    assert!(!told.on);
    assert_eq!(told.position, None);
}

/// Judgment-log 140 (S4): under `[capture] policy_cursor = "image"`, a cursor session's
/// buffers are of the picture of the cursor of the policy's at the source's scale (a 16 px
/// picture is 24 pixels at 1.5), it is told the picture's hotspot scaled with it, and its
/// frame draws the picture; once the policy's cursor gives way, the plain cursor's size and
/// hotspot again.
#[test]
fn a_cursor_session_under_image_takes_the_policys_picture() {
    use koke_policy::contract::{DeclareImage, Point as PolicyPoint};

    use crate::app::cursor::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
    use crate::app::cursor::look::Look;
    use crate::app::policy::images::ImageKey;
    use crate::config::PolicyCursorCapture;

    let mut fixture = Fixture::two_outputs().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    fake_cursor(&mut fixture, 24);
    let mut config = fixture.state().config().clone();
    config.capture.policy_cursor = PolicyCursorCapture::Image;
    fixture.state_mut().use_config(config);
    let rgba = [0, 0, 255, 255].repeat(16 * 16);
    let image = DeclareImage {
        key: ImageKey::of(16, 16, 120, &rgba).as_bytes().to_vec(),
        width: 16,
        height: 16,
        scale120: 120,
        rgba,
    };
    let key = ImageKey::from_wire(&image.key).expect("a key");
    fixture.state_mut().restore_policy_images([image]);
    fixture
        .state_mut()
        .declare_policy_cursor(CursorDeclaration {
            id: CursorId(1),
            look: Look::Image(key),
            hotspot: PolicyPoint { x: 8.0, y: 8.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Replace,
            brightness: 1.0,
            live: None,
        })
        .expect("declared");
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    fixture.pointer_at(100.0, 50.0);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_constraints(capture),
        Some(&constraints((24, 24)))
    );
    let told = grim.cursor_capture_told(capture).unwrap();
    assert_eq!(told.hotspot, Some((12, 12)));
    assert_eq!(told.position, Some((150, 75)));

    let frame = grim.capture_frame(capture, 24, 24).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, false),
        [(size(24, 24), scale(180), "policy cursor")]
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );

    // The plain cursor again: the fake theme's 24 px image is 36 pixels at 1.5.
    fixture.state_mut().forget_policy_cursor(CursorId(1));
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_constraints(capture).map(|c| (c.size, c.dones)),
        Some((Some((36, 36)), 2)),
        "told the new size"
    );
    let told = grim.cursor_capture_told(capture).unwrap();
    assert_eq!(told.hotspot, Some((9, 12)));
}

/// ADR-010 decision 7: the cursor's position is in the capture buffer's pixels after the
/// output's transform (the protocol's "transformed buffer pixel coordinates"), where the
/// hotspot shows on the output (not where it lies in the framebuffer).
#[test]
fn a_cursor_sessions_position_on_a_rotated_output_is_after_the_transform() {
    let mut fixture = Fixture::new().unwrap();
    fixture.change_output(
        koke_geom::OutputFrame::new(
            koke_geom::Point::new(0, 0),
            Size::new(800, 1280).unwrap(),
            Scale120::from_wire(120).unwrap(),
            koke_geom::Transform::_90,
        )
        .unwrap(),
    );
    fake_cursor(&mut fixture, 24);
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    fixture.pointer_at(100.0, 50.0);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut grim]);

    let told = grim.cursor_capture_told(capture).unwrap();
    assert!(told.on);
    assert_eq!(told.position, Some((100, 50)));
    assert_eq!(told.hotspot, Some((6, 8)));
}

/// A window kokeWM decorates (the emergency frame: 28 above, 3 on the other sides of its 64 ×
/// 48), mapped on the first output (1.5), a client that bound the toplevel list and saw it,
/// and where the window's geometry's corner shows.
fn decorated_window_and_lister(
    fixture: &mut Fixture,
) -> (
    TestClient,
    TestClient,
    koke_geom::Point<f64, koke_geom::GlobalLogical>,
) {
    use crate::app::window_layers::bent::testing::{INSETS, ssd};

    let mut app = fixture.connect().unwrap();
    let (_toplevel, id) = ssd(fixture, &mut app, (64, 48));
    let mut lister = fixture.connect().unwrap();
    lister.bind_toplevel_list().unwrap();
    settle(fixture, &mut [&mut app, &mut lister]);
    assert_eq!(lister.foreign_toplevels().len(), 1);
    let frame = fixture.state().windows.shown_at(id).expect("shown");
    let corner = koke_geom::Point::new(
        frame.x() + f64::from(INSETS.left),
        frame.y() + f64::from(INSETS.top),
    );
    (app, lister, corner)
}

/// Shares show the windows' geometry alone (`[capture] window_decoration = "none"`).
fn shares_of_the_geometry(fixture: &mut Fixture) {
    use crate::config::WindowDecorationCapture;

    let mut config = fixture.state().config().clone();
    config.capture.window_decoration = WindowDecorationCapture::None;
    fixture.state_mut().use_config(config);
}

/// Judgment-log 144.2 (ADR-010 C3 addendum 6): a toplevel's cursor session is told the
/// hotspot's place from the corner of what the capture shows (under `[capture]
/// window_decoration = "none"`, the window's geometry), not from the frame's corner, for a
/// window kokeWM decorates too.
#[test]
fn a_toplevel_cursor_session_is_told_the_pointer_from_the_geometry_corner() {
    let mut fixture = Fixture::two_outputs().unwrap();
    shares_of_the_geometry(&mut fixture);
    fake_cursor(&mut fixture, 24);
    let (mut app, mut lister, corner) = decorated_window_and_lister(&mut fixture);
    fixture.pointer_at(corner.x() + 10.0, corner.y() + 20.0);
    let capture = lister.capture_foreign_toplevel_cursor(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.cursor_capture_told(capture).unwrap();
    assert!(told.on);
    // (10, 20) logical pixels from the geometry's corner at 1.5.
    assert_eq!(told.position, Some((15, 30)));
}

/// Judgment-log 144.2: over the title bar the pointer is not on what a toplevel's capture
/// shows under `[capture] window_decoration = "none"` (the geometry alone): its cursor
/// session, told the pointer on the window first (a session told nothing at all would pass
/// the title bar alone: Codex's review of S1), is told that it left.
#[test]
fn a_toplevel_cursor_session_is_told_nothing_over_the_title_bar() {
    let mut fixture = Fixture::two_outputs().unwrap();
    shares_of_the_geometry(&mut fixture);
    fake_cursor(&mut fixture, 24);
    let (mut app, mut lister, corner) = decorated_window_and_lister(&mut fixture);
    fixture.pointer_at(corner.x() + 10.0, corner.y() + 20.0);
    let capture = lister.capture_foreign_toplevel_cursor(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(
        lister.cursor_capture_told(capture).unwrap().on,
        "on the window first"
    );

    fixture.pointer_at(corner.x() + 10.0, corner.y() - 10.0);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.cursor_capture_told(capture).unwrap();
    assert!(!told.on, "over the title bar");
    assert_eq!(told.position, None);
    assert_eq!(told.events.last(), Some(&CursorEvent::Leave));
}

/// Judgment-log 144.3 (`[capture] window_decoration = "frame"`, the default): a toplevel's
/// session of a window kokeWM decorates takes buffers of its frame (the geometry and the
/// band of its insets, rounded out) at its output's scale: the emergency frame's 28/3/3/3
/// around 64 × 48 at 1.5 is 5 + 96 + 5 by 42 + 72 + 5.
#[test]
fn a_decorated_windows_session_is_told_its_frame_at_its_outputs_scale() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let (mut app, mut lister, _) = decorated_window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_constraints(capture),
        Some(&constraints((106, 119)))
    );
}

/// Judgment-log 149.7 (plan D10 [R7]: what a window shot leaves room for in the offscreen
/// pool): the window streams are the live image-copy sessions of toplevels, each window at
/// its session's scale with the size of its buffers, once for two sessions, whether they take
/// the frame's band or the geometry alone (which `frame_shares` leaves out); an output's
/// session and a toplevel's cursor session are none; none once the sessions end.
#[test]
fn the_window_streams_are_the_live_toplevel_sessions_at_their_scale_and_size() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let (mut app, mut lister, _) = decorated_window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    let _output = lister.capture_output("fixture-1", false).unwrap();
    let _cursor = lister.capture_foreign_toplevel_cursor(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        fixture.state().window_streams(),
        [],
        "an output's session and a cursor session"
    );

    let first = lister.capture_foreign_toplevel(0).unwrap();
    let second = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        fixture.state().window_streams(),
        [(window, scale(180), size(106, 119))],
        "its frame at its output's scale, once for two sessions"
    );

    shares_of_the_geometry(&mut fixture);
    assert_eq!(fixture.state().frame_shares(), [], "no band");
    assert_eq!(
        fixture.state().window_streams(),
        [(window, scale(180), size(96, 72))],
        "its geometry at its output's scale"
    );

    lister.destroy_capture(first);
    lister.destroy_capture(second);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(fixture.state().window_streams(), []);
}

/// Judgment-log 144.3 (verify-feasibility's frame size changes without a size of the
/// window's): a window whose client takes its decoration back (client-side) keeps its
/// geometry, and its session is told the geometry's buffers.
#[test]
fn a_decorated_windows_session_is_told_its_geometry_once_its_client_decorates_it() {
    use crate::testkit::client::DecorationMode;

    let mut fixture = Fixture::two_outputs().unwrap();
    let mut app = fixture.connect().unwrap();
    let (toplevel, _id) =
        crate::app::window_layers::bent::testing::ssd(&mut fixture, &mut app, (64, 48));
    let mut lister = fixture.connect().unwrap();
    lister.bind_toplevel_list().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.capture_constraints(capture).unwrap();
    assert_eq!((told.size, told.dones), (Some((106, 119)), 1), "its frame");

    app.set_decoration_wish(toplevel, Some(DecorationMode::Client))
        .unwrap();
    fixture.roundtrip(&mut app).unwrap();
    app.ack_configure_and_attach_shm(
        toplevel,
        ShmContents::White {
            width: 64,
            height: 48,
        },
    )
    .unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.capture_constraints(capture).unwrap();
    assert_eq!(
        (told.size, told.dones),
        (Some((96, 72)), 2),
        "its geometry, told again"
    );
}

/// Judgment-log 144.3: a window kokeWM does not decorate now (client-side; fullscreen) is
/// shared at its geometry alone, as before.
#[test]
fn a_client_side_and_a_fullscreen_windows_session_is_told_its_geometry() {
    use crate::testkit::client::DecorationMode;

    let mut fixture = Fixture::two_outputs().unwrap();
    let mut app = fixture.connect().unwrap();
    let csd = app.create_toplevel_without_commit().unwrap();
    app.decorate(csd, Some(DecorationMode::Client)).unwrap();
    app.commit(csd).unwrap();
    fixture.roundtrip(&mut app).unwrap();
    app.ack_configure_and_attach_shm(
        csd,
        ShmContents::White {
            width: 64,
            height: 48,
        },
    )
    .unwrap();
    let mut lister = fixture.connect().unwrap();
    lister.bind_toplevel_list().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_constraints(capture),
        Some(&constraints((96, 72))),
        "client-side"
    );

    let (full, id) =
        crate::app::window_layers::bent::testing::ssd(&mut fixture, &mut app, (64, 48));
    app.set_fullscreen(full).unwrap();
    fixture.roundtrip(&mut app).unwrap();
    app.ack_configure_and_attach(full).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let geometry = (fixture.state().windows().get(id))
        .expect("the window")
        .window()
        .geometry()
        .size;
    assert_eq!(
        fixture.state().windows.mode(id),
        Some(crate::wm::ops::WindowMode::Fullscreen)
    );
    let capture = lister.capture_foreign_toplevel(1).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let at = |v: i32| (f64::from(v) * 1.5).round() as u32;
    assert_eq!(
        lister.capture_constraints(capture).unwrap().size,
        Some((at(geometry.w), at(geometry.h))),
        "fullscreen"
    );
}

/// Judgment-log 144.3: under `[capture] window_decoration = "none"` a session of a decorated
/// window takes the geometry's buffers, as before; a reload to `"frame"` tells it the frame's
/// at the next loop.
#[test]
fn a_session_under_window_decoration_none_is_told_the_geometry() {
    use crate::config::WindowDecorationCapture;

    let mut fixture = Fixture::two_outputs().unwrap();
    shares_of_the_geometry(&mut fixture);
    let (mut app, mut lister, _) = decorated_window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_constraints(capture),
        Some(&constraints((96, 72)))
    );

    let mut config = fixture.state().config().clone();
    config.capture.window_decoration = WindowDecorationCapture::Frame;
    fixture.state_mut().use_config(config);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.capture_constraints(capture).unwrap();
    assert_eq!((told.size, told.dones), (Some((106, 119)), 2));
}

/// Codex's review of S4 (6): a reload of `[capture] window_decoration` is a change of what
/// the captures show: a session's frame that waited at the old size rides a job of the new
/// size at once (the renderer refuses its old buffer, `buffer_constraints`, as after a resize;
/// the fake drawer here does not), where it waited for the window to change before.
#[test]
fn a_reload_of_the_window_decoration_redraws_a_waiting_session() {
    use crate::config::WindowDecorationCapture;

    let mut fixture = Fixture::two_outputs().unwrap();
    shares_of_the_geometry(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, mut lister, _) = decorated_window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let first = lister.capture_frame(capture, 96, 72).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    draw_offscreens(&mut fixture, &mut drawer, true);
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    lister.destroy_capture_frame(first);
    let _waiting = lister.capture_frame(capture, 96, 72).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, true),
        [],
        "nothing changed"
    );

    let mut config = fixture.state().config().clone();
    config.capture.window_decoration = WindowDecorationCapture::Frame;
    fixture.state_mut().use_config(config);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_constraints(capture).unwrap().size,
        Some((106, 119))
    );
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, true),
        [(size(106, 119), scale(180), "window")],
        "the waiting frame rides at the new size"
    );
}

/// Codex's review of the step (2; J-11572's rest): the frame that waited at the old size rides
/// the new size's job, and the renderer refuses its buffer: it fails (`buffer_constraints`),
/// and the client's next frame, of the new size, is drawn at once, where it waited for the
/// window to change before (so did a frame after a resize the renderer refused).
#[test]
fn a_frame_after_one_the_renderer_refused_is_drawn_at_once() {
    use crate::config::WindowDecorationCapture;
    use crate::output::capture::CaptureOutcome;

    let mut fixture = Fixture::two_outputs().unwrap();
    shares_of_the_geometry(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, mut lister, _) = decorated_window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let first = lister.capture_frame(capture, 96, 72).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    draw_offscreens(&mut fixture, &mut drawer, true);
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    lister.destroy_capture_frame(first);
    let waiting = lister.capture_frame(capture, 96, 72).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);

    let mut config = fixture.state().config().clone();
    config.capture.window_decoration = WindowDecorationCapture::Frame;
    fixture.state_mut().use_config(config);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    let [job] = &jobs[..] else {
        panic!("the waiting frame's job: {jobs:?}");
    };
    assert_eq!(job.size, size(106, 119));
    for job in jobs {
        for encode in job.captures {
            encode.ticket.fulfil(CaptureOutcome::Refused);
        }
    }
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_frame_state(waiting),
        Some(CaptureFrameState::Failed(BUFFER_CONSTRAINTS)),
        "refused"
    );
    lister.destroy_capture_frame(waiting);
    let _next = lister.capture_frame(capture, 106, 119).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, false),
        [(size(106, 119), scale(180), "window")],
        "the new size's first frame, nothing else changed"
    );
}

/// Codex's review of the fixup (F12): a later frame refused at the source's own size (no
/// resize: a buffer the renderer cannot write into) fails, and the session's next frame waits
/// for a change, as before: a client that hands such a buffer again is not drawn at every
/// request.
#[test]
fn a_frame_refused_at_the_sources_size_leaves_the_next_waiting_for_a_change() {
    use crate::output::capture::CaptureOutcome;

    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let first = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    draw_offscreens(&mut fixture, &mut drawer, true);
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    lister.destroy_capture_frame(first);

    let second = lister.capture_frame(capture, 64, 48).unwrap();
    app.rewrite(toplevel, [0, 0, 8, 8]).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    let [job] = &jobs[..] else {
        panic!("the changed window's job: {jobs:?}");
    };
    assert_eq!(job.size, size(64, 48), "the source's size");
    for job in jobs {
        for encode in job.captures {
            encode.ticket.fulfil(CaptureOutcome::Refused);
        }
    }
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_frame_state(second),
        Some(CaptureFrameState::Failed(BUFFER_CONSTRAINTS)),
        "refused"
    );
    lister.destroy_capture_frame(second);
    let _third = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, false),
        [],
        "it waits for a change"
    );
}

/// Judgment-log 144.3: a frame's session asks its offscreen for the frame: the job's size is
/// the frame's pixels (from the same area) and it names the window and where the buffer lies
/// from the geometry's corner; a window it does not decorate asks for no frame.
#[test]
fn a_frame_sessions_job_asks_for_the_frame() {
    use crate::app::capture::CaptureFrame;

    let mut fixture = Fixture::two_outputs().unwrap();
    let (mut app, mut lister, _) = decorated_window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    lister.capture_frame(capture, 106, 119).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let window = only_window(&fixture);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    let [job] = &jobs[..] else {
        panic!("one job: {jobs:?}");
    };
    assert_eq!((job.size, job.scale), (size(106, 119), scale(180)));
    assert_eq!(
        job.frame,
        Some(CaptureFrame {
            window,
            pixels: Rect::new(koke_geom::Point::new(-5, -42), size(106, 119)).unwrap(),
        })
    );
}

/// Judgment-log 144.3: a client-side window's session asks for no frame (its job is today's:
/// the geometry from the raw layer).
#[test]
fn a_client_side_windows_job_asks_for_no_frame() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    lister.capture_frame(capture, 96, 72).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    let [job] = &jobs[..] else {
        panic!("one job: {jobs:?}");
    };
    assert_eq!(job.size, size(96, 72));
    assert_eq!(job.frame, None);
}

/// Judgment-log 144.3: under `"frame"` the pointer over the title bar is on what a toplevel's
/// capture shows: its cursor session is told the hotspot from the frame's corner; off the
/// frame it is told nothing.
#[test]
fn a_frame_sessions_cursor_is_told_from_the_frame_corner() {
    let mut fixture = Fixture::two_outputs().unwrap();
    fake_cursor(&mut fixture, 24);
    let (mut app, mut lister, corner) = decorated_window_and_lister(&mut fixture);
    fixture.pointer_at(corner.x() + 10.0, corner.y() - 10.0);
    let capture = lister.capture_foreign_toplevel_cursor(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.cursor_capture_told(capture).unwrap();
    assert!(told.on, "over the title bar");
    // (10, -10) from the geometry's corner at 1.5, from the band's corner (5, 42) out.
    assert_eq!(told.position, Some((15 + 5, -15 + 42)));

    // Below the frame's bottom border (48 + 3).
    fixture.pointer_at(corner.x() + 10.0, corner.y() + 60.0);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let told = lister.cursor_capture_told(capture).unwrap();
    assert!(!told.on, "off the frame");
    assert_eq!(told.position, None);
}

/// The cursor of a client's surface: its session takes the surface's size at the source's
/// scale and is told the surface's hotspot.
#[test]
fn a_cursor_session_of_a_cursor_surface_takes_its_size() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let mut app = fixture.connect().unwrap();
    fixture.map_toplevel(&mut app).unwrap();
    let window = only_window(&fixture);
    let rect = koke_geom::Rect::new(
        koke_geom::Point::new(0.0, 0.0),
        koke_geom::Size::new(64.0, 48.0).unwrap(),
    )
    .unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(window, rect)));
    fixture.pointer_at(10.0, 10.0);
    settle(&mut fixture, &mut [&mut app]);
    app.set_cursor_surface((16, 16), (3, 5)).unwrap();
    settle(&mut fixture, &mut [&mut app]);
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    assert_eq!(
        grim.capture_constraints(capture).unwrap().size,
        Some((16, 16))
    );
    let told = grim.cursor_capture_told(capture).unwrap();
    assert_eq!(told.hotspot, Some((3, 5)));
    assert_eq!(told.position, Some((10, 10)));
    let frame = grim.capture_frame(capture, 16, 16).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut drawer, false),
        [(size(16, 16), scale(120), "cursor surface")]
    );
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
}

/// A client with a 64×48 window at the desktop's corner, the pointer on it at (10, 10).
fn pointed_window(fixture: &mut Fixture) -> TestClient {
    let mut app = fixture.connect().unwrap();
    fixture.map_toplevel(&mut app).unwrap();
    let window = only_window(fixture);
    let rect = koke_geom::Rect::new(
        koke_geom::Point::new(0.0, 0.0),
        koke_geom::Size::new(64.0, 48.0).unwrap(),
    )
    .unwrap();
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(window, rect)));
    fixture.pointer_at(10.0, 10.0);
    settle(fixture, &mut [&mut app]);
    app
}

/// A cursor surface whose hotspot lies farther from its tree's bounds than an `i32` reaches
/// (`hotspot` against a subsurface at `subsurface`, left of or above the surface): no
/// panic; its session lives on, takes the theme's size as while the cursor is hidden, and
/// is told the cursor left.
fn a_cursor_surface_with_an_unreachable_hotspot(hotspot: (i32, i32), subsurface: (i32, i32)) {
    let mut fixture = Fixture::new().unwrap();
    fake_cursor(&mut fixture, 24);
    let mut app = pointed_window(&mut fixture);
    app.set_cursor_surface((16, 16), (3, 5)).unwrap();
    settle(&mut fixture, &mut [&mut app]);
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    assert_eq!(
        grim.capture_constraints(capture).unwrap().size,
        Some((16, 16))
    );
    assert!(grim.cursor_capture_told(capture).unwrap().on);

    app.set_cursor_surface((16, 16), hotspot).unwrap();
    let sub = app
        .create_subsurface(ClientSurface::Cursor, subsurface)
        .unwrap();
    app.attach_subsurface_shm(
        sub,
        ShmContents::White {
            width: 4,
            height: 4,
        },
    )
    .unwrap();
    app.commit_cursor_surface().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);

    let constraints = grim.capture_constraints(capture).unwrap();
    assert!(!constraints.stopped);
    assert_eq!(constraints.size, Some((24, 24)), "the theme's size");
    let told = grim.cursor_capture_told(capture).unwrap();
    assert!(!told.on);
    assert_eq!(told.position, None);
}

/// CP-M3-2 F1-01: a hotspot at `x = i32::MAX` and a subsurface left of the cursor surface.
#[test]
fn a_cursor_surface_whose_hotspot_x_is_past_i32_from_its_bounds_shows_no_cursor() {
    a_cursor_surface_with_an_unreachable_hotspot((i32::MAX, 0), (-1, 0));
}

/// CP-M3-2 F1-01: a hotspot at `y = i32::MAX` and a subsurface above the cursor surface.
#[test]
fn a_cursor_surface_whose_hotspot_y_is_past_i32_from_its_bounds_shows_no_cursor() {
    a_cursor_surface_with_an_unreachable_hotspot((0, i32::MAX), (0, -1));
}

/// ADR-010 decision 10, addendum C3 6: a cursor session is told the cursor left while the
/// cursor is hidden or its surface has no pixel (its image meets nothing of the source),
/// though the pointer stays on the source; once it shows again, it enters, with its hotspot,
/// then its position.
#[test]
fn a_cursor_session_leaves_while_the_cursor_shows_nothing() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    fake_cursor(&mut fixture, 24);
    let mut app = pointed_window(&mut fixture);
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    let capture = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    let frame = grim.capture_frame(capture, 24, 24).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    assert_eq!(draw_offscreens(&mut fixture, &mut drawer, false).len(), 1);
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
    let told = grim.cursor_capture_told(capture).unwrap();
    assert!(told.on);
    assert_eq!(told.position, Some((10, 10)));

    let shown_again = |grim: &TestClient, from: usize| {
        let told = grim.cursor_capture_told(capture).unwrap();
        assert!(told.on);
        assert_eq!(told.position, Some((10, 10)));
        assert_eq!(
            told.events[from..],
            [
                CursorEvent::Enter,
                CursorEvent::Hotspot,
                CursorEvent::Position
            ]
        );
    };
    let left = |grim: &TestClient| {
        let told = grim.cursor_capture_told(capture).unwrap();
        assert!(!told.on);
        assert_eq!(told.position, None);
        assert_eq!(told.events.last(), Some(&CursorEvent::Leave));
        told.events.len()
    };

    app.hide_cursor().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    let from = left(&grim);
    app.set_cursor_shape(CursorShape::Default).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    shown_again(&grim, from);

    app.set_cursor_surface((16, 16), (3, 5)).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    assert!(grim.cursor_capture_told(capture).unwrap().on);
    app.unmap_cursor_surface().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    let from = left(&grim);
    app.remap_cursor_surface().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut grim]);
    shown_again(&grim, from);
}

/// A frame of 60 Hz.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);

/// m3-plan 3 の 12 and ADR-010 decision 6 (L2): while a window that no output shows is
/// captured, its frame callbacks are answered at the capture's interval (its output's
/// refresh, 60 Hz), not about once a second; once its capture stops, about once a second
/// again.
#[test]
fn a_captured_hidden_window_is_answered_at_the_captures_interval() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetHidden(window, true)));
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);

    app.request_frame(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let start = MonotonicClock.now();
    let mut done = app.frames_done(toplevel);
    let mut last = start;
    let mut answered = 0;
    while last.saturating_duration_since(start) < Duration::from_secs(1) {
        app.request_frame(toplevel).unwrap();
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        let deadline = fixture
            .state()
            .frame_callbacks_deadline()
            .expect("the capture's clock waits");
        assert!(
            deadline.saturating_duration_since(last) <= FRAME_60 + Duration::from_millis(1),
            "an interval after the last answer"
        );
        fixture.state_mut().frame_callbacks_due(deadline);
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert!(app.frames_done(toplevel) > done, "answered at the deadline");
        done = app.frames_done(toplevel);
        last = deadline;
        answered += 1;
        assert!(answered < 100, "runaway");
    }
    assert!(answered >= 59, "{answered} answers in a second");

    // Once the capture stops, the fallback answers it, about once a second.
    lister.destroy_capture(capture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    app.request_frame(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let end = last.checked_add(Duration::from_secs(1)).expect("a time");
    let mut answered = 0;
    for _ in 0..100 {
        let Some(deadline) = fixture.state().frame_callbacks_deadline() else {
            break;
        };
        if deadline > end {
            break;
        }
        fixture.state_mut().frame_callbacks_due(deadline);
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        if app.frames_done(toplevel) > done {
            done = app.frames_done(toplevel);
            answered += 1;
            app.request_frame(toplevel).unwrap();
            settle(&mut fixture, &mut [&mut app, &mut lister]);
        }
    }
    assert!(answered <= 1, "{answered} answers in the next second");
}

/// A captured window that an output shows is paced by that output, as before.
#[test]
fn a_captured_shown_window_is_paced_by_its_output() {
    let mut fixture = Fixture::new().unwrap();
    let id = fixture.output_id();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let _capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    fixture.state_mut().take_redraw();
    app.request_frame(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .contains(&id),
        "the output's clock is woken"
    );
    assert_eq!(fixture.state().frame_callbacks_deadline(), None);
}

/// A hidden window captured at `t0` (the clock pinned there while the [`Pin`] lives) whose
/// client asked for two frame callbacks: the capture's clock answered the first at once,
/// and the second waits for its next tick.
fn a_wait_for_the_captures_clock() -> (
    Fixture,
    TestClient,
    crate::testkit::client::ClientToplevel,
    TestClient,
    ClientCapture,
    MonoTime,
    Pin,
) {
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetHidden(window, true)));
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let before = app.frames_done(toplevel);
    app.request_frame(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    app.request_frame(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let interval = fixture.state().capture_interval(window);
    assert_eq!(
        (
            app.frames_done(toplevel) - before,
            fixture.state().frame_callbacks_deadline()
        ),
        (1, interval.and_then(|interval| t0.checked_add(interval))),
        "the premise: the first answered at once, the second waits for the clock's next tick"
    );
    (fixture, app, toplevel, lister, capture, t0, pin)
}

/// G1c-fc-c-2 (L2): a frame callback that waits for a hidden window's capture clock is handed
/// to the fallback when the capture stops (the clock goes): the fallback's deadline is armed,
/// about a second after the last answer, and its tick answers it, though the client asks
/// nothing more.
#[test]
fn a_wait_for_a_stopped_captures_clock_goes_to_the_fallback() {
    let (mut fixture, mut app, toplevel, mut lister, capture, t0, _pin) =
        a_wait_for_the_captures_clock();
    let done = app.frames_done(toplevel);

    lister.destroy_capture(capture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let deadline = fixture.state().frame_callbacks_deadline();
    if let Some(deadline) = deadline {
        fixture.state_mut().frame_callbacks_due(deadline);
        settle(&mut fixture, &mut [&mut app, &mut lister]);
    }
    assert_eq!(
        (deadline, app.frames_done(toplevel) - done),
        (t0.checked_add(Duration::from_secs(1)), 1),
        "the fallback's deadline, and the callbacks its tick answered"
    );
}

/// G1c-fc-c-2 (L2): a frame callback that waits for a hidden window's capture clock is not
/// lost when the clock is made anew at another interval (its output's refresh is 144 Hz now,
/// seen as the outputs change): the new clock's deadline is armed, a refresh of 144 Hz after
/// the last answer, and its tick answers it, though the client asks nothing more.
#[test]
fn a_wait_for_a_captures_clock_made_anew_is_answered_at_its_new_interval() {
    let (mut fixture, mut app, toplevel, mut lister, _capture, t0, _pin) =
        a_wait_for_the_captures_clock();
    let done = app.frames_done(toplevel);

    let id = fixture.output_id();
    let entry = fixture.state().outputs.get(id).expect("the output");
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
    let frame = fixture.state().output_frame(id).expect("its frame");
    let moved = koke_geom::OutputFrame::new(
        koke_geom::Point::new(100, 0),
        frame.mode_size(),
        frame.scale(),
        frame.transform(),
    )
    .expect("a frame");
    fixture.change_output(moved);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let deadline = fixture.state().frame_callbacks_deadline();
    if let Some(deadline) = deadline {
        fixture.state_mut().frame_callbacks_due(deadline);
        settle(&mut fixture, &mut [&mut app, &mut lister]);
    }
    let refresh_144 = Duration::from_nanos(1_000_000_000_000 / 144_000);
    assert_eq!(
        (deadline, app.frames_done(toplevel) - done),
        (t0.checked_add(refresh_144), 1),
        "the new clock's deadline, and the callbacks its tick answered"
    );
}

/// m3-plan C4 and 3 の 51: a capture session's start and end are each one INFO line with
/// its client's pid and executable, the kind of its source and its sink, never a title.
#[test]
fn a_capture_session_logs_its_start_and_end_without_titles() {
    let mut fixture = Fixture::new().unwrap();
    let mut app = fixture.connect().unwrap();
    fixture
        .map_toplevel_with(&mut app, ShmContents::Zero, |client, toplevel| {
            client.set_title(toplevel, "a secret title")
        })
        .unwrap();
    let mut lister = fixture.connect().unwrap();
    lister.bind_toplevel_list().unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let ((), log) = capture(|| {
        let capture = lister.capture_foreign_toplevel(0).unwrap();
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        lister.destroy_capture(capture);
        settle(&mut fixture, &mut [&mut app, &mut lister]);
    });
    let pid = std::process::id().to_string();
    let exe = std::env::current_exe().unwrap().display().to_string();
    for message in ["capture session started", "capture session ended"] {
        let lines = log.lines(message);
        assert_eq!(lines.len(), 1, "{message}: {log:?}");
        let line = lines[0];
        assert_eq!(line.level, tracing::Level::INFO);
        assert_eq!(line.field("pid"), Some(pid.as_str()), "{line:?}");
        assert_eq!(line.field("exe"), Some(exe.as_str()), "{line:?}");
        assert_eq!(line.field("source"), Some("toplevel"), "{line:?}");
        assert_eq!(line.field("sink"), Some("image-copy"), "{line:?}");
    }
    assert!(
        !format!("{log:?}").contains("secret"),
        "no title is logged: {log:?}"
    );
}

/// ADR-028 decision 9 (m5a-plan D3, 3 の 10): an image-copy session of an output stops that
/// output's planes while it lives, by how it shows the cursor (painted: its encode reads the
/// cursor tile), and no other output's; a window's session rides no output; once the
/// session goes, the planes are free again.
#[test]
fn an_output_session_stops_the_planes_of_its_output_only() {
    use crate::output::planes::Capture as PlaneCapture;
    let mut fixture = Fixture::two_outputs().unwrap();
    let [first, second] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let mut grim = fixture.connect().unwrap();
    let (mut app, _, mut lister) = window_and_lister(&mut fixture);
    let window = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut grim, &mut app, &mut lister]);
    assert_eq!(fixture.state().capture_on_output(first), PlaneCapture::None);

    let hidden = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        fixture.state().capture_on_output(first),
        PlaneCapture::NoCursor
    );
    assert_eq!(
        fixture.state().capture_on_output(second),
        PlaneCapture::None
    );

    let painted = grim.capture_output("fixture-1", true).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        fixture.state().capture_on_output(first),
        PlaneCapture::Embedded
    );

    grim.destroy_capture(painted);
    grim.destroy_capture(hidden);
    lister.destroy_capture(window);
    settle(&mut fixture, &mut [&mut grim, &mut lister]);
    assert_eq!(fixture.state().capture_on_output(first), PlaneCapture::None);
}

/// Whether `redraw` asks each of `fixture`'s outputs, in order, for the badge's frame (its
/// `Scanout`): a take that follows a change of the badge asks every output (RB-03,
/// judgment-log 146.7; other causes may come with it).
fn asked_for_the_badge(
    fixture: &Fixture,
    redraw: &crate::app::redraw::RedrawRequests,
) -> Vec<bool> {
    fixture
        .output_ids()
        .into_iter()
        .map(|o| {
            redraw
                .damage_of(o)
                .is_some_and(|damage| damage.causes().contains(DamageCause::Scanout))
        })
        .collect()
}

/// The capture indicator's badges of `fixture`'s outputs' scenes now.
fn badges(fixture: &mut Fixture) -> Vec<Option<crate::elements::scene::SceneIndicator>> {
    fixture
        .output_ids()
        .into_iter()
        .map(|id| fixture.state_mut().scene_for(id).indicator)
        .collect()
}

/// m6-plan 4.6 and 3 の 41 (X5): while anything captures (an output's session, a window's,
/// the cursor's), every output's scene carries the capture indicator's badge at its
/// top-right corner (24 logical px), whichever output is captured; it goes with the end of
/// the last capture. The badge follows the captures when the loop owner takes the redraw
/// requests, before it draws: each change asks the outputs for a frame in that take (whose
/// damage the badge's element brings) and is an INFO line; `kokectl events` counts the same
/// captures.
#[test]
fn the_indicator_shows_on_every_output_while_anything_captures() {
    use crate::app::capture::indicator::badge_circle;

    let mut fixture = Fixture::two_outputs().unwrap();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let mut grim = fixture.connect().unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    drop(fixture.state_mut().take_redraw());
    assert!(badges(&mut fixture).iter().all(Option::is_none));

    let ((output, redraw), log) = capture(|| {
        let output = grim.capture_output("fixture-2", false).unwrap();
        settle(&mut fixture, &mut [&mut grim]);
        let before = badges(&mut fixture);
        assert!(before.iter().all(Option::is_none), "not followed yet");
        (output, fixture.state_mut().take_redraw())
    });
    let lines = log.lines("capture indicator");
    assert_eq!(lines.len(), 1, "{log:?}");
    assert_eq!(lines[0].level, tracing::Level::INFO);
    assert_eq!(lines[0].field("shown"), Some("true"), "{log:?}");
    assert_eq!(
        asked_for_the_badge(&fixture, &redraw),
        [true, true],
        "the take that follows the captures asks every output for a frame: {redraw:?}"
    );
    let shown = badges(&mut fixture);
    for (id, badge) in fixture.output_ids().into_iter().zip(&shown) {
        let badge = badge.as_ref().expect("a badge on every output");
        let area = fixture
            .state()
            .output_frame(id)
            .unwrap()
            .logical_rect()
            .to_f64();
        assert_eq!((badge.center, badge.radius), badge_circle(&area));
        assert_eq!(badge.radius, 12.0);
        assert!(badge.center.x() + badge.radius < area.right());
        assert!(badge.center.y() - badge.radius > area.top());
    }
    assert_eq!(fixture.state().captures_running(), 1);

    // More captures (a window's, the cursor's), and the end of all but the cursor's, change
    // nothing shown.
    let window = lister.capture_foreign_toplevel(0).unwrap();
    let cursor = grim.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister, &mut grim]);
    assert!(fixture.state().captures_running() >= 3);
    grim.destroy_capture(output);
    lister.destroy_capture(window);
    settle(&mut fixture, &mut [&mut grim, &mut lister]);
    assert!(fixture.state().captures_running() >= 1);
    let redraw = fixture.state_mut().take_redraw();
    assert!(
        redraw.iteration_damage().is_none(),
        "no change shown: {redraw:?}"
    );
    let still = badges(&mut fixture);
    assert!(still.iter().all(Option::is_some), "the cursor's");

    let (redraw, log) = capture(|| {
        grim.destroy_capture(cursor);
        grim.destroy_cursor_session(cursor);
        settle(&mut fixture, &mut [&mut grim]);
        fixture.state_mut().take_redraw()
    });
    let lines = log.lines("capture indicator");
    assert_eq!(lines.len(), 1, "{log:?}");
    assert_eq!(lines[0].field("shown"), Some("false"), "{log:?}");
    assert_eq!(
        asked_for_the_badge(&fixture, &redraw),
        [true, true],
        "every output is asked for the frame that takes the badge away: {redraw:?}"
    );
    assert!(badges(&mut fixture).iter().all(Option::is_none));
    assert_eq!(fixture.state().captures_running(), 0);
}

/// 3 の 41: `[capture] indicator = "none"` shows no badge, whatever captures; a reload that
/// sets it back shows the badge from the next take of the redraw requests.
#[test]
fn the_indicator_can_be_turned_off() {
    use crate::config::{CaptureConfig, Config, IndicatorStyle};

    let mut fixture = Fixture::new().unwrap();
    fixture.state_mut().use_config(Config {
        capture: CaptureConfig {
            indicator: IndicatorStyle::None,
            ..CaptureConfig::default()
        },
        ..Config::default()
    });
    let mut grim = fixture.connect().unwrap();
    let _capture = grim.capture_output("fixture-1", false).unwrap();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(fixture.state().captures_running(), 1);
    drop(fixture.state_mut().take_redraw());
    assert!(badges(&mut fixture).iter().all(Option::is_none));

    fixture.state_mut().use_config(Config::default());
    let redraw = fixture.state_mut().take_redraw();
    assert_eq!(asked_for_the_badge(&fixture, &redraw), [true], "{redraw:?}");
    assert!(badges(&mut fixture).iter().all(Option::is_some));
}

/// 4.6 (X5's verifier): a capture can end in the flush that ends a loop iteration, after the
/// iteration took its redraw requests (a session whose source went stops in
/// `follow_capture_sources`, a cast whose source went ends there too), and its client may
/// keep the stopped session without sending anything. The badge, which follows the captures
/// only when the requests are taken, is then behind them: the state says so, so that the
/// loop owner iterates again (each backend looks after its flush) and the next take takes
/// the badge away. Without that, the badge stayed until something else woke the loop.
#[test]
fn a_capture_that_stops_in_the_flush_leaves_the_indicator_behind_until_the_next_take() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel, mut lister) = window_and_lister(&mut fixture);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    drop(fixture.state_mut().take_redraw());
    assert!(badges(&mut fixture).iter().all(Option::is_some));
    assert!(!fixture.state().capture_indicator_behind());

    app.unmap(toplevel).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(
        lister.capture_stopped(capture),
        "the lister keeps its stopped session"
    );
    assert_eq!(fixture.state().captures_running(), 0);
    assert!(
        fixture.state().capture_indicator_behind(),
        "the loop owner is told that the badge must follow the captures"
    );

    let redraw = fixture.state_mut().take_redraw();
    assert_eq!(asked_for_the_badge(&fixture, &redraw), [true], "{redraw:?}");
    assert!(!fixture.state().capture_indicator_behind());
    assert!(badges(&mut fixture).iter().all(Option::is_none));
}
