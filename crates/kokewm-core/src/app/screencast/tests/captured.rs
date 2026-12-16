// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (judgment-log 144.5): a window cast (the portal's `RecordWindow`) turns its window's
//! Captured look on a second after its stream's node came and off three seconds after the
//! last cast of it ended; the picker's preview and the real cast after it (the user's Vesktop
//! logs) turn it on once; an output's cast shares no window; a window that maps again counts
//! its share afresh; the look's turn never waits again after a wake that drew nothing. The
//! app's clock is pinned on the test's thread (no sleep).

use std::time::Duration;

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastSource, CastStarted, CursorMode};
use koke_time::{Clock as _, MonoTime};
use koke_ui::StateAtom;

use super::{FORMAT, WINDOW_FORMAT, mapped, monitor, placed, published_window, request_with};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::wm::WindowId;

/// `ms` milliseconds after `t`.
fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// The fixture's only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    let [id] = ids[..] else {
        panic!("one window: {ids:?}");
    };
    id
}

/// Whether window `id` wears its decoration's Captured look.
fn captured(fixture: &Fixture, id: WindowId) -> bool {
    fixture
        .state()
        .decoration_atoms(id)
        .expect("mapped")
        .contains(StateAtom::Captured)
}

/// The cast `id` of `source` on fake streams, not placed yet: its stream and the face's reply.
fn cast_of(fixture: &mut Fixture, id: u64, source: CastSource) -> (FakeStream, Reply<CastStarted>) {
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let (answer, reply) = Reply::channel();
    fixture
        .state_mut()
        .start_cast(request_with(id, source, CursorMode::Hidden), answer);
    let opened = streams.opened();
    assert_eq!(opened.len(), 1, "a stream");
    (opened[0].clone(), reply)
}

/// The cast `id` of the fixture's only window, its node there now.
fn window_cast(fixture: &mut Fixture, id: u64) -> FakeStream {
    let window = published_window(fixture);
    let (stream, reply) = cast_of(fixture, id, CastSource::Window { id: window });
    placed(fixture, &stream, reply, WINDOW_FORMAT, 4);
    stream
}

/// The loop's flush at `ms` after `t0` (where the casts and sessions are followed): whether the
/// window wears the look then.
fn flush_at(fixture: &mut Fixture, pin: &Pin, t0: MonoTime, ms: u64, id: WindowId) -> bool {
    pin.set(after(t0, ms));
    fixture.state_mut().refresh_published();
    captured(fixture, id)
}

#[test]
fn a_window_cast_turns_its_windows_captured_look_on_after_a_second_and_not_before() {
    let mut fixture = Fixture::new().unwrap();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _stream = window_cast(&mut fixture, 7);
    for (ms, on) in [(0, false), (999, false), (1000, true), (4000, true)] {
        assert_eq!(flush_at(&mut fixture, &pin, t0, ms, window), on, "{ms} ms");
    }
}

/// The user's Vesktop pattern (verify-feasibility A-1, from the user's logs of 2026-11-23): a
/// preview cast of the window from the share picker (0.697 s; 0.472 s), then the real cast
/// 2.0 s (2.379 s) after it ended: the look turns on once, a second into the real cast, and
/// never off and on.
#[test]
fn a_preview_cast_then_the_real_cast_two_seconds_later_never_turns_the_look_off_and_on() {
    for (preview, gap) in [(697_u64, 2000), (472, 2379)] {
        let mut fixture = Fixture::new().unwrap();
        let (_app, _toplevel) = mapped(&mut fixture);
        let window = only_window(&fixture);
        let t0 = MonotonicClock.now();
        let pin = Pin::at(t0);
        let _preview = window_cast(&mut fixture, 7);
        let real = preview + gap;
        let mut times: Vec<u64> = (0..real + 6000)
            .step_by(50)
            .chain([preview, real])
            .collect();
        times.sort_unstable();
        times.dedup();
        let mut turns = Vec::new();
        let mut was = false;
        for ms in times {
            if ms == preview {
                pin.set(after(t0, ms));
                fixture.state_mut().stop_cast(CastId::from_raw(7));
            }
            if ms == real {
                pin.set(after(t0, ms));
                let _real = window_cast(&mut fixture, 8);
            }
            let on = flush_at(&mut fixture, &pin, t0, ms, window);
            if on != was {
                turns.push((ms, on));
                was = on;
            }
        }
        // The steps are 50 ms: the turn is at the first one at or past a second into the real
        // cast.
        let step = (real + 1000).div_ceil(50) * 50;
        assert_eq!(
            turns,
            [(step, true)],
            "a {preview} ms preview, the real cast {gap} ms after it"
        );
    }
}

#[test]
fn an_output_cast_leaves_every_window_uncaptured() {
    let mut fixture = Fixture::new().unwrap();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let (stream, reply) = cast_of(&mut fixture, 7, monitor("fixture-1"));
    placed(&mut fixture, &stream, reply, FORMAT, 4);
    for ms in [1000, 5000] {
        assert!(!flush_at(&mut fixture, &pin, t0, ms, window), "{ms} ms");
    }
}

#[test]
fn the_captured_look_stays_three_seconds_after_the_last_cast() {
    let mut fixture = Fixture::new().unwrap();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _stream = window_cast(&mut fixture, 7);
    assert!(flush_at(&mut fixture, &pin, t0, 1000, window));
    pin.set(after(t0, 2000));
    fixture.state_mut().stop_cast(CastId::from_raw(7));
    for (ms, on) in [(2000, true), (4999, true), (5000, false), (9000, false)] {
        assert_eq!(flush_at(&mut fixture, &pin, t0, ms, window), on, "{ms} ms");
    }
}

/// Judgment-log 144.5 (Codex F14): a cast counts from its stream's first node (the face's
/// `Start` answered), not from its start: one whose node takes 2.5 s turns the look on a second
/// after the node, and none before it.
#[test]
fn a_cast_counts_from_its_node_not_its_start() {
    let mut fixture = Fixture::new().unwrap();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let id = published_window(&fixture);
    let (stream, reply) = cast_of(&mut fixture, 7, CastSource::Window { id });
    for ms in [1000, 2000] {
        assert!(
            !flush_at(&mut fixture, &pin, t0, ms, window),
            "no node: {ms} ms"
        );
    }
    pin.set(after(t0, 2500));
    placed(&mut fixture, &stream, reply, WINDOW_FORMAT, 4);
    for (ms, on) in [(2500, false), (3499, false), (3500, true)] {
        assert_eq!(flush_at(&mut fixture, &pin, t0, ms, window), on, "{ms} ms");
    }
}

/// Judgment-log 144.5 (Codex F13): a window that unmaps and maps again within the old
/// mapping's hold is a new mapping (its decoration's atoms start afresh): a cast of it turns
/// the look on a second after its node came, never at once and never not at all.
#[test]
fn a_remapped_window_counts_its_share_afresh() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel) = mapped(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _first = window_cast(&mut fixture, 7);
    assert!(flush_at(&mut fixture, &pin, t0, 1000, window));
    pin.set(after(t0, 2000));
    fixture.state_mut().stop_cast(CastId::from_raw(7));
    assert!(flush_at(&mut fixture, &pin, t0, 2000, window), "held");

    pin.set(after(t0, 2500));
    app.unmap(toplevel).unwrap();
    fixture.settle(&mut [&mut app]).unwrap();
    app.ack_configure_and_attach(toplevel).unwrap();
    fixture.settle(&mut [&mut app]).unwrap();
    assert_eq!(only_window(&fixture), window, "the same window");
    assert!(!captured(&fixture, window), "a new mapping's atoms");

    pin.set(after(t0, 3000));
    let _second = window_cast(&mut fixture, 8);
    for (ms, on) in [(3000, false), (3999, false), (4000, true), (6000, true)] {
        assert_eq!(flush_at(&mut fixture, &pin, t0, ms, window), on, "{ms} ms");
    }
}

/// Judgment-log 144.5 (Codex F12): a wake that drew nothing (here the cast's first frame,
/// which no output's frame draws in the fixture, stays due) puts the paced deadlines
/// `WAKE_AGAIN` after it; the look's turn on, which falls before that, is the deadline still.
#[test]
fn the_looks_turn_never_waits_again_after_a_wake_that_drew_nothing() {
    let mut fixture = Fixture::new().unwrap();
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _stream = window_cast(&mut fixture, 7);
    assert!(
        fixture.state().capture_deadline().is_some_and(|d| d <= t0),
        "the cast's first frame is due"
    );
    pin.set(after(t0, 950));
    fixture.state_mut().capture_deadline_passed();
    assert!(!flush_at(&mut fixture, &pin, t0, 950, window));
    assert_eq!(
        fixture.state().capture_deadline(),
        Some(after(t0, 1000)),
        "the look's turn, before the wake's 100 ms again"
    );

    // Codex's review of S3, 4: the look's turn wakes the loop; that wake is not one of the
    // captures' own, so the cast's frame still waits from the wake that drew nothing.
    pin.set(after(t0, 1000));
    fixture.state_mut().capture_deadline_passed();
    assert!(flush_at(&mut fixture, &pin, t0, 1000, window), "on");
    assert_eq!(
        fixture.state().capture_deadline(),
        Some(after(t0, 1050)),
        "the frame's again from 950 ms, not from the look's wake"
    );
}

/// Codex's review of S3, 1: a cast whose source goes in the loop's flush (here a geometry of
/// one logical pixel, which shows no pixel at 0.25, while the window stays mapped) ends there;
/// the look's hold counts from that flush, so the capture deadline holds the turn off, with no
/// other wake.
#[test]
fn a_cast_that_ends_in_the_flush_holds_the_look_from_that_flush() {
    let mut fixture = Fixture::with_outputs(&[OutputSpec {
        mode: (1280, 800),
        scale: 30,
    }])
    .unwrap();
    let (mut app, toplevel) = mapped(&mut fixture);
    let window = only_window(&fixture);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _stream = window_cast(&mut fixture, 7);
    assert!(flush_at(&mut fixture, &pin, t0, 1000, window));

    pin.set(after(t0, 2000));
    app.set_window_geometry(toplevel, [0, 0, 1, 1]).unwrap();
    app.commit(toplevel).unwrap();
    fixture.dispatch_requests(&app).unwrap();
    assert!(flush_at(&mut fixture, &pin, t0, 2000, window), "held");
    assert_eq!(fixture.state().captures_running(), 0, "the cast ended");
    assert_eq!(
        fixture.state().capture_deadline(),
        Some(after(t0, 5000)),
        "the turn off, three seconds after the flush that ended the cast"
    );
    assert!(!flush_at(&mut fixture, &pin, t0, 5000, window));
}
