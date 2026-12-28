// SPDX-License-Identifier: GPL-3.0-or-later
//! What a locked session keeps from the capture sessions (ADR-010 decision 20): a window's
//! capture is black from the request to lock until the unlock, and no frame drawn before the
//! lock is delivered after it, an output's neither.

use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::{
    Event, ZwlrScreencopyFrameV1,
};

use super::*;
use crate::testkit::client::ClientToplevel;
use crate::testkit::locker::Locker;

const WINDOW: &str = "window";
const WITHHELD: &str = "withheld";

/// What the next iteration's offscreens show, each changed since its last frame if `changed`.
fn offscreens(
    fixture: &mut Fixture,
    drawer: &mut FakeCaptureDrawer,
    changed: bool,
) -> Vec<&'static str> {
    let drawn = draw_offscreens(fixture, drawer, changed);
    assert!(drawn.iter().all(|&(at, _, _)| at == size(64, 48)));
    drawn.into_iter().map(|(_, _, content)| content).collect()
}

/// A shared window: its client, the client that captures it, and the session.
struct Shared {
    app: TestClient,
    toplevel: ClientToplevel,
    lister: TestClient,
    capture: ClientCapture,
}

impl Shared {
    fn new(fixture: &mut Fixture) -> Self {
        let (mut app, toplevel, mut lister) = window_and_lister(fixture);
        let capture = lister.capture_foreign_toplevel(0).expect("a session");
        settle(fixture, &mut [&mut app, &mut lister]);
        Self {
            app,
            toplevel,
            lister,
            capture,
        }
    }

    /// The client asks for a frame of the window.
    fn ask(&mut self, fixture: &mut Fixture) -> ClientCaptureFrame {
        let frame = (self.lister.capture_frame(self.capture, 64, 48)).expect("a frame");
        self.settle(fixture);
        frame
    }

    fn settle(&mut self, fixture: &mut Fixture) {
        settle(fixture, &mut [&mut self.app, &mut self.lister]);
    }

    /// The window's client draws something new.
    fn draws(&mut self, fixture: &mut Fixture) {
        (self.app.rewrite(self.toplevel, [0, 0, 8, 8])).expect("a commit");
        self.settle(fixture);
    }

    /// What was drawn completes; the state of `frame`, which is let go once it ended.
    fn completes(
        &mut self,
        fixture: &mut Fixture,
        drawer: &mut FakeCaptureDrawer,
        frame: ClientCaptureFrame,
    ) -> CaptureFrameState {
        drawer.complete();
        self.settle(fixture);
        let state = (self.lister.capture_frame_state(frame)).expect("the frame's state");
        if state != CaptureFrameState::Pending {
            self.lister.destroy_capture_frame(frame);
        }
        state
    }
}

/// While the session is locked a window's frames show nothing of it, whatever its client
/// draws; the unlock alone shows the window again.
#[test]
fn a_locked_session_withholds_a_captured_window_until_the_unlock() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let mut share = Shared::new(&mut fixture);
    let frame = share.ask(&mut fixture);
    assert_eq!(offscreens(&mut fixture, &mut drawer, true), [WINDOW]);
    assert_eq!(
        share.completes(&mut fixture, &mut drawer, frame),
        CaptureFrameState::Ready
    );

    locker.lock(&mut fixture);
    let frame = share.ask(&mut fixture);
    assert_eq!(offscreens(&mut fixture, &mut drawer, true), [WITHHELD]);
    assert_eq!(
        share.completes(&mut fixture, &mut drawer, frame),
        CaptureFrameState::Ready,
        "the client is given the black, not left waiting"
    );
    locker.hold(&mut fixture);
    let frame = share.ask(&mut fixture);
    share.draws(&mut fixture);
    for job in offscreens(&mut fixture, &mut drawer, false) {
        assert_eq!(job, WITHHELD, "the window's client drew under the lock");
    }
    assert_eq!(
        share.completes(&mut fixture, &mut drawer, frame),
        CaptureFrameState::Pending,
        "nothing new to show"
    );

    locker.unlock(&mut fixture);
    assert_eq!(
        offscreens(&mut fixture, &mut drawer, true),
        [WINDOW],
        "though the window's client did nothing since"
    );
    assert_eq!(
        share.completes(&mut fixture, &mut drawer, frame),
        CaptureFrameState::Ready
    );
}

/// A session that starts under the lock, and one whose lock client died, get no window either.
#[test]
fn a_session_of_an_abandoned_lock_is_withheld_too() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    locker.lock(&mut fixture);
    let mut share = Shared::new(&mut fixture);
    let frame = share.ask(&mut fixture);
    assert_eq!(offscreens(&mut fixture, &mut drawer, true), [WITHHELD]);
    share.completes(&mut fixture, &mut drawer, frame);

    locker.die(&mut fixture);
    share.draws(&mut fixture);
    let frame = share.ask(&mut fixture);
    assert_eq!(offscreens(&mut fixture, &mut drawer, true), [WITHHELD]);
    share.completes(&mut fixture, &mut drawer, frame);

    let mut successor = Locker::connect(&mut fixture);
    successor.lock(&mut fixture);
    successor.hold(&mut fixture);
    let frame = share.ask(&mut fixture);
    successor.unlock(&mut fixture);
    assert_eq!(offscreens(&mut fixture, &mut drawer, true), [WINDOW]);
    assert_eq!(
        share.completes(&mut fixture, &mut drawer, frame),
        CaptureFrameState::Ready
    );
}

/// The race: a window's frame drawn before the lock that completes after it is not
/// delivered; the client's frame is drawn again, without the window.
#[test]
fn a_window_frame_drawn_before_the_lock_is_not_delivered_after_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let mut share = Shared::new(&mut fixture);
    let frame = share.ask(&mut fixture);
    assert_eq!(offscreens(&mut fixture, &mut drawer, true), [WINDOW]);

    locker.lock(&mut fixture);
    assert_eq!(
        share.completes(&mut fixture, &mut drawer, frame),
        CaptureFrameState::Pending,
        "the window's pixels are not told ready"
    );
    assert_eq!(drawer.held(), 0, "nothing holds what was drawn");
    assert_eq!(offscreens(&mut fixture, &mut drawer, true), [WITHHELD]);
    assert_eq!(
        share.completes(&mut fixture, &mut drawer, frame),
        CaptureFrameState::Ready
    );
}

/// The race one step earlier: a window's frame asked for before the lock and drawn after it.
#[test]
fn a_window_frame_asked_for_before_the_lock_is_not_delivered_after_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let mut share = Shared::new(&mut fixture);
    let frame = share.ask(&mut fixture);
    let asked = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    assert_eq!(asked.len(), 1);

    locker.lock(&mut fixture);
    for job in asked {
        drawer.draw(job.captures);
    }
    assert_eq!(
        share.completes(&mut fixture, &mut drawer, frame),
        CaptureFrameState::Pending
    );
    assert_eq!(offscreens(&mut fixture, &mut drawer, true), [WITHHELD]);
}

/// A cursor session of a window is told that the cursor left while the session is locked:
/// where the pointer is over a window that is not shown is nobody's to know.
#[test]
fn a_locked_session_tells_no_cursor_over_a_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    fake_cursor(&mut fixture, 24);
    let mut locker = Locker::connect(&mut fixture);
    let mut app = pointed_window(&mut fixture);
    let mut lister = fixture.connect().expect("a client");
    lister.bind_toplevel_list().expect("the list");
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let capture = lister.capture_foreign_toplevel_cursor(0).expect("a cursor");
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let on = |lister: &TestClient| lister.cursor_capture_told(capture).expect("told").on;
    assert!(on(&lister), "over the window");

    locker.lock(&mut fixture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(!on(&lister), "locked");
    locker.hold(&mut fixture);
    locker.unlock(&mut fixture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(on(&lister), "unlocked");
}

/// Nor is its image drawn for one: a frame asked for under the lock waits for the unlock.
#[test]
fn a_locked_session_draws_no_cursor_for_a_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    fake_cursor(&mut fixture, 24);
    let mut locker = Locker::connect(&mut fixture);
    let mut app = pointed_window(&mut fixture);
    let mut lister = fixture.connect().expect("a client");
    lister.bind_toplevel_list().expect("the list");
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let capture = lister.capture_foreign_toplevel_cursor(0).expect("a cursor");
    settle(&mut fixture, &mut [&mut app, &mut lister]);

    locker.lock(&mut fixture);
    locker.hold(&mut fixture);
    let frame = lister.capture_frame(capture, 24, 24).expect("a frame");
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(offscreens(&mut fixture, &mut drawer, true).is_empty());

    locker.unlock(&mut fixture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let drawn = draw_offscreens(&mut fixture, &mut drawer, true);
    assert_eq!(drawn, [(size(24, 24), scale(120), "cursor image")]);
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let state = lister.capture_frame_state(frame);
    assert_eq!(state, Some(CaptureFrameState::Ready));
}

/// An output's frame drawn before the lock shows the desktop: it is not delivered after it.
/// The client's frame rides the lock's.
#[test]
fn an_output_frame_drawn_before_the_lock_is_not_delivered_after_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let (mut grim, _capture, frame) = capturing(&mut fixture);
    assert_eq!(draw(&mut fixture, &mut drawer), 1);

    locker.lock(&mut fixture);
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Pending),
        "the desktop's pixels are not told ready"
    );
    let id = fixture.output_id();
    let scene = fixture.state_mut().scene_for(id);
    assert!(scene.lock.is_some(), "its next frame shows the lock");
    drawer.frame(EncodeDamage::Full);
    assert_eq!(drawer.draw(scene.captures), 1);
    drawer.complete();
    settle(&mut fixture, &mut [&mut grim]);
    assert_eq!(
        grim.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
}

/// The whole output copied by wlr-screencopy before the lock is not handed over after it: the
/// copy is made again, of the lock.
#[test]
fn a_screencopy_drawn_before_the_lock_is_not_delivered_after_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    let manager = client.bind_screencopy(3).expect("the manager");
    let frame: ZwlrScreencopyFrameV1 = client
        .screencopy(&manager, "fixture-1", false, None)
        .expect("a frame");
    settle(&mut fixture, &mut [&mut client]);
    let buffer: WlBuffer = client
        .screencopy_buffer(Format::Xrgb8888, 1280, 800, 1280 * 4)
        .expect("a buffer");
    frame.copy(&buffer);
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(draw(&mut fixture, &mut drawer), 1);
    let ready = |client: &TestClient| {
        let events = client.screencopy_events(&frame);
        assert!(!events.iter().any(|e| matches!(e, Event::Failed)));
        events.iter().any(|e| matches!(e, Event::Ready { .. }))
    };

    locker.lock(&mut fixture);
    drawer.complete();
    settle(&mut fixture, &mut [&mut client]);
    assert!(!ready(&client), "the desktop's pixels are not told ready");
    assert_eq!(draw(&mut fixture, &mut drawer), 1, "copied again");
    drawer.complete();
    settle(&mut fixture, &mut [&mut client]);
    assert!(ready(&client));
}
