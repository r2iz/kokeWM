// SPDX-License-Identifier: GPL-3.0-or-later
//! What a locked session keeps from the casts (ADR-010 decision 20): a window's cast streams
//! black from the request to lock until the unlock, without ending, and no frame drawn before
//! the lock is queued after it, a monitor's neither.

use koke_pipewire::CursorMeta;

use super::*;
use crate::testkit::locker::Locker;

const WINDOW: &str = "window";
const WITHHELD: &str = "withheld";

/// The contents of the next iteration's offscreens, drawn anew by `drawer` and completed; the
/// frames queued at its end, which the consumer gives back.
fn iteration(
    fixture: &mut Fixture,
    stream: &FakeStream,
    drawer: &mut FakeCaptureDrawer,
) -> (Vec<&'static str>, Vec<QueuedFrame>) {
    next_deadline();
    let drawn = draw_offscreens(fixture, drawer, true);
    drawer.complete();
    fixture.state_mut().refresh_published();
    let queued = stream.take_queued();
    if !queued.is_empty() {
        consume(fixture, stream);
    }
    let contents = drawn.into_iter().map(|(_, _, content)| content).collect();
    (contents, queued)
}

/// The stream goes on under the lock with black, its node and its format as they were, and
/// shows the window again once unlocked though its client did nothing.
#[test]
fn a_window_cast_streams_black_while_the_session_is_locked() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let (mut app, toplevel) = mapped(&mut fixture);
    let id = published_window(&fixture);
    let (_streams, stream) = window_cast(&mut fixture, id);
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WINDOW], 1));
    let offers = stream.offers().len();

    locker.lock(&mut fixture);
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));
    locker.hold(&mut fixture);
    for _ in 0..3 {
        app.rewrite(toplevel, [0, 0, 8, 8]).expect("a commit");
        fixture.settle(&mut [&mut app]).expect("settled");
        let (contents, _) = iteration(&mut fixture, &stream, &mut drawer);
        assert!(contents.iter().all(|c| *c == WITHHELD), "{contents:?}");
    }

    locker.unlock(&mut fixture);
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WINDOW], 1));
    assert_eq!(stream.offers().len(), offers, "nothing is negotiated again");
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 1);
}

/// The race: a window's frame drawn before the lock that completes after it is not queued, and
/// its buffer is free again.
#[test]
fn a_window_casts_frame_drawn_before_the_lock_is_not_queued_after_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let (_app, _toplevel) = mapped(&mut fixture);
    let id = published_window(&fixture);
    let (_streams, stream) = window_cast(&mut fixture, id);
    assert_eq!(draw_offscreens(&mut fixture, &mut drawer, true).len(), 1);

    locker.lock(&mut fixture);
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.take_queued(), [], "the window's pixels");
    assert_eq!(drawer.held(), 0, "nothing holds what was drawn");
    let mut queued = 0;
    for _ in 0..8 {
        fixture.state_mut().capture_changed();
        let (contents, frames) = iteration(&mut fixture, &stream, &mut drawer);
        assert_eq!(contents, [WITHHELD]);
        queued += frames.len();
    }
    assert_eq!(queued, 8, "every buffer comes around");
}

/// A monitor's frame drawn before the lock shows the desktop: it is not queued after it, and
/// the next one shows the lock.
#[test]
fn a_monitor_casts_frame_drawn_before_the_lock_is_not_queued_after_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    let (_streams, stream) = streaming(&mut fixture, 4);
    assert_eq!(frame(&mut fixture, &mut drawer, false, false), 1);

    locker.lock(&mut fixture);
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.take_queued(), [], "the desktop's pixels");
    next_deadline();
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    assert_eq!(stream.take_queued().len(), 1, "the lock's");
}

/// A cast that tells the cursor tells none over a window under the lock.
#[test]
fn a_window_cast_tells_no_cursor_while_the_session_is_locked() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let mut locker = Locker::connect(&mut fixture);
    fake_cursor(&mut fixture, 24);
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = (fixture.state().windows().iter())
        .map(|(id, _)| id)
        .next()
        .expect("a window");
    let at = fixture.state().windows().shown_at(window).expect("shown");
    fixture.pointer_at(at.x() + 10.0, at.y() + 10.0);
    let id = published_window(&fixture);
    let source = CastSource::Window { id };
    let (_streams, stream, reply) = start_of(&mut fixture, source, CursorMode::Metadata);
    placed(&mut fixture, &stream, reply, WINDOW_FORMAT, 4);
    let (_, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert!(queued.first().and_then(told).is_some(), "over the window");

    locker.lock(&mut fixture);
    let (_, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].meta.cursor, Some(CursorMeta::Off));
}
