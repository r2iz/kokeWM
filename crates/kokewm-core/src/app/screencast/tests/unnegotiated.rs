// SPDX-License-Identifier: GPL-3.0-or-later
//! A cast whose consumer has taken no format, or lost it, or paused with every buffer full:
//! nothing can be drawn for it, and it wakes nothing until something can.

use koke_time::MonoTime;

use super::*;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::screencast::switchable::SWITCHABLE;

/// How often the outputs are woken for the casts within a second from `start` on.
fn wakes_within_a_second(fixture: &mut Fixture, clock: &Pin, start: MonoTime) -> usize {
    let end = start.checked_add(Duration::from_secs(1)).expect("a time");
    let mut wakes = 0;
    loop {
        fixture.state_mut().refresh_published();
        let due = fixture.state().capture_deadline();
        let Some(due) = due.filter(|due| *due <= end) else {
            clock.set(end);
            return wakes;
        };
        clock.set(due.max(MonotonicClock.now()));
        fixture.state_mut().capture_deadline_passed();
        let redraw = fixture.state_mut().take_redraw();
        wakes += usize::from(redraw.iteration_damage().is_some());
        assert!(wakes < 100, "the wakes have no end");
    }
}

#[test]
fn a_cast_without_a_format_wakes_no_output() {
    let sources = [
        CastSource::Virtual,
        CastSource::Window { id: SWITCHABLE },
        monitor("fixture-1"),
    ];
    for source in sources {
        let start = MonotonicClock.now();
        let clock = Pin::at(start);
        let mut fixture = Fixture::new().expect("a fixture");
        let what = format!("{source:?}");
        let (_streams, stream, _reply) = start_of(&mut fixture, source, CursorMode::Hidden);
        stream.ready(42);
        fixture.state_mut().dispatch_casts();
        fixture.state_mut().take_redraw();
        let woken = wakes_within_a_second(&mut fixture, &clock, start);
        assert_eq!(woken, 0, "{what}: none taken yet");

        stream.negotiate(FORMAT, 4);
        fixture.state_mut().dispatch_casts();
        let now = MonotonicClock.now();
        let due = fixture.state().capture_deadline();
        assert!(due.is_some_and(|due| due <= now), "{what}: {due:?}");

        stream.lose_format();
        fixture.state_mut().dispatch_casts();
        fixture.state_mut().take_redraw();
        let woken = wakes_within_a_second(&mut fixture, &clock, now);
        assert_eq!(woken, 0, "{what}: lost");
    }
}

/// The deadline of another cast stays its own.
#[test]
fn a_cast_without_a_format_puts_off_no_other() {
    let _clock = Pin::at(MonotonicClock.now());
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, _stream) = streaming(&mut fixture, 4);
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    let own = fixture.state().capture_deadline();
    assert!(own > Some(MonotonicClock.now()), "{own:?}");

    let (answer, _reply) = Reply::channel();
    let request = request_with(8, CastSource::Virtual, CursorMode::Hidden);
    fixture.state_mut().start_cast(request, answer);
    fixture.state_mut().refresh_published();
    assert_eq!(fixture.state().capture_deadline(), own);
}

/// The frames of a paused consumer fill the buffers, which come back only once it goes on.
#[test]
fn a_paused_cast_without_a_free_buffer_wakes_no_output() {
    let start = MonotonicClock.now();
    let clock = Pin::at(start);
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let source = CastSource::Window { id: SWITCHABLE };
    let (_streams, stream, reply) = start_of(&mut fixture, source, CursorMode::Hidden);
    placed(&mut fixture, &stream, reply, FORMAT, 4);
    stream.pause();
    assert!(fixture.state_mut().dispatch_casts());
    let mut draws = |fixture: &mut Fixture| {
        let due = fixture.state().capture_deadline().expect("a deadline");
        clock.set(due.max(MonotonicClock.now()));
        let drawn = draw_offscreens(fixture, &mut drawer, true).len();
        drawer.complete();
        fixture.state_mut().refresh_published();
        drawn
    };
    let drawn: Vec<usize> = (0..4).map(|_| draws(&mut fixture)).collect();
    assert_eq!(drawn, [1; 4]);
    assert_eq!(
        fixture.state().capture_deadline(),
        None,
        "no buffer is free"
    );

    fixture.state_mut().take_redraw();
    let now = MonotonicClock.now();
    let woken = wakes_within_a_second(&mut fixture, &clock, now);
    assert_eq!(woken, 0);

    stream.resume();
    consume(&mut fixture, &stream);
    assert_eq!(draws(&mut fixture), 1, "it goes on");
}
