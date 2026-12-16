// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (judgment-log 144.5): an image-copy session of a toplevel turns its window's Captured look
//! on a second after it started and off three seconds after it ended; a one-shot capture, a
//! cursor session of the toplevel and an output's sessions never do; the capture deadline is
//! the look's next turn; the turns are logged by the window's id alone. The app's clock is
//! pinned on the test's thread (no sleep).

use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use koke_ui::StateAtom;

use super::{draw_offscreens, only_window, settle, window_and_lister};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::testkit::client::{CaptureFrameState, ShmContents};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture as logged;
use crate::wm::WindowId;

/// `ms` milliseconds after `t`.
fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// Whether window `id` wears its decoration's Captured look.
fn captured(fixture: &Fixture, id: WindowId) -> bool {
    fixture
        .state()
        .decoration_atoms(id)
        .expect("mapped")
        .contains(StateAtom::Captured)
}

/// Judgment-log 144.5 (Codex F12): with an image-copy session of a toplevel that asks for no
/// frame (no sink's deadline), the capture deadline is exactly the look's turn on, a second
/// after the session started; once the look is on, none while the session lives; once the
/// session went, exactly the turn off, three seconds after.
#[test]
fn the_capture_deadline_is_the_looks_turn() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    assert_eq!(fixture.state().capture_deadline(), None, "nothing captures");
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        fixture.state().capture_deadline(),
        Some(after(t0, 1000)),
        "the look's turn on"
    );

    pin.set(after(t0, 1000));
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(captured(&fixture, window));
    assert_eq!(
        fixture.state().capture_deadline(),
        None,
        "worn while shared"
    );

    pin.set(after(t0, 2000));
    lister.destroy_capture(capture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert!(captured(&fixture, window), "held");
    assert_eq!(
        fixture.state().capture_deadline(),
        Some(after(t0, 5000)),
        "the look's turn off"
    );
}

/// Judgment-log 144.5 (the user's Q3 and Q4): a toplevel's image-copy session (grim -T's, or
/// a continuous one's) turns its window's look on once it lived a second, not before, and off
/// three seconds after it ended.
#[test]
fn a_toplevel_session_turns_its_windows_captured_look_on_after_a_second() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    for (ms, on) in [(0, false), (999, false), (1000, true), (1500, true)] {
        pin.set(after(t0, ms));
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert_eq!(captured(&fixture, window), on, "{ms} ms");
    }
    lister.destroy_capture(capture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    for (ms, on) in [(4499, true), (4500, false), (9000, false)] {
        pin.set(after(t0, ms));
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert_eq!(captured(&fixture, window), on, "{ms} ms");
    }
}

/// Judgment-log 144.5 (the user's Q3: a one-shot never counts of its own): a toplevel's capture
/// that takes one frame and goes within 0.1 s (grim -T's: 0.07–0.12 s in the user's logs) never
/// turns the look on.
#[test]
fn a_one_shot_toplevel_capture_never_turns_the_look_on() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let mut drawer = FakeCaptureDrawer::new();
    let capture = lister.capture_foreign_toplevel(0).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    let frame = lister.capture_frame(capture, 64, 48).unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    pin.set(after(t0, 40));
    assert_eq!(draw_offscreens(&mut fixture, &mut drawer, true).len(), 1);
    drawer.complete();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(
        lister.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
    pin.set(after(t0, 100));
    lister.destroy_capture_frame(frame);
    lister.destroy_capture(capture);
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    for ms in [100, 1000, 1500, 5000] {
        pin.set(after(t0, ms));
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert!(!captured(&fixture, window), "{ms} ms");
    }
    assert_eq!(fixture.state().capture_deadline(), None);
}

/// Judgment-log 144.5 (the user's Q3): a cursor session of the toplevel (the cursor's image
/// alone) and an output's sessions (its frames, its cursor) share no window: none turns the
/// look on, however long they live.
#[test]
fn a_cursor_session_and_an_output_session_leave_the_windows_uncaptured() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, _toplevel, mut lister) = window_and_lister(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _cursor = lister.capture_foreign_toplevel_cursor(0).unwrap();
    let _output = lister.capture_output("fixture-1", true).unwrap();
    let _output_cursor = lister.capture_cursor("fixture-1").unwrap();
    settle(&mut fixture, &mut [&mut app, &mut lister]);
    assert_eq!(fixture.state().captures_running(), 3);
    for ms in [1000, 5000] {
        pin.set(after(t0, ms));
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        assert!(!captured(&fixture, window), "{ms} ms");
    }
}

/// Judgment-log 144.5 (m3-plan 3 の 51): each turn of the look is one INFO line with the
/// window's id and how many windows wear it, never a title.
#[test]
fn a_shared_windows_look_is_logged_by_its_id_alone() {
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
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let ((), log) = logged(|| {
        let capture = lister.capture_foreign_toplevel(0).unwrap();
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        pin.set(after(t0, 1000));
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        pin.set(after(t0, 2000));
        lister.destroy_capture(capture);
        settle(&mut fixture, &mut [&mut app, &mut lister]);
        pin.set(after(t0, 5000));
        settle(&mut fixture, &mut [&mut app, &mut lister]);
    });
    let id = format!("{window}");
    for (message, wearing) in [
        ("a shared window wears its look", "1"),
        ("a window no longer shared puts its look off", "0"),
    ] {
        let lines = log.lines(message);
        assert_eq!(lines.len(), 1, "{message}: {log:?}");
        let line = lines[0];
        assert_eq!(line.level, tracing::Level::INFO);
        assert_eq!(line.field("window"), Some(id.as_str()), "{line:?}");
        assert_eq!(line.field("wearing"), Some(wearing), "{line:?}");
    }
    assert!(
        !format!("{log:?}").contains("secret"),
        "no title is logged: {log:?}"
    );
}
