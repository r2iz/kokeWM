// SPDX-License-Identifier: GPL-3.0-or-later
//! A cast whose consumer has taken no format, or lost it, or has every buffer, paused or not:
//! nothing can be drawn for it, and it wakes no output until something can. One that gives none
//! back has its buffers made again once, and ends then (`screencast::stall`).

use koke_time::MonoTime;

use super::*;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::screencast::limits::MEMORY;
use crate::app::screencast::switchable::SWITCHABLE;

/// How often the outputs are woken for the casts within a second from `start` on.
fn wakes_within_a_second(fixture: &mut Fixture, clock: &Pin, start: MonoTime) -> usize {
    wakes_within(fixture, clock, start, Duration::from_secs(1))
}

/// How often the outputs are woken for the casts for `time` from `start` on.
pub(super) fn wakes_within(
    fixture: &mut Fixture,
    clock: &Pin,
    start: MonoTime,
    time: Duration,
) -> usize {
    let end = start.checked_add(time).expect("a time");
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
        fixture.state_mut().allow_virtual_monitors(true);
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

    fixture.state_mut().allow_virtual_monitors(true);
    let (answer, _reply) = Reply::channel();
    let request = request_with(8, CastSource::Virtual, CursorMode::Hidden);
    fixture.state_mut().start_cast(request, answer);
    assert_eq!(fixture.state().casts_running(), 2);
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
    let woken = wakes_within(&mut fixture, &clock, now, Duration::from_secs(100));
    assert_eq!(woken, 0);
    assert!(stream.recycles() == 0 && !stream.dropped());

    stream.resume();
    consume(&mut fixture, &stream);
    assert_eq!(draws(&mut fixture), 1, "it goes on");
}

/// A cast of a window, which has 4 buffers and draws on its own, and its consumer.
struct Held {
    fixture: Fixture,
    clock: Pin,
    drawer: FakeCaptureDrawer,
    stream: FakeStream,
    _streams: FakeCastStreams,
}

impl Held {
    fn new() -> Self {
        let clock = Pin::at(MonotonicClock.now());
        let mut fixture = Fixture::new().expect("a fixture");
        let source = CastSource::Window { id: SWITCHABLE };
        let (_streams, stream, reply) = start_of(&mut fixture, source, CursorMode::Hidden);
        placed(&mut fixture, &stream, reply, FORMAT, 4);
        Self {
            fixture,
            clock,
            drawer: FakeCaptureDrawer::new(),
            stream,
            _streams,
        }
    }

    /// The consumer gets the frames there are buffers for, and gives none back; returns how many.
    fn fill(&mut self) -> usize {
        self.fixture.state_mut().refresh_published();
        while let Some(due) = self.fixture.state().capture_deadline() {
            self.clock.set(due.max(MonotonicClock.now()));
            if draw_offscreens(&mut self.fixture, &mut self.drawer, true).is_empty() {
                break;
            }
            self.drawer.complete();
            self.fixture.state_mut().refresh_published();
        }
        self.fixture.state_mut().take_redraw();
        self.stream.take_queued().len()
    }

    /// The cast ends about 30 seconds from now, its buffers made again once; no output is woken
    /// until then.
    #[track_caller]
    fn ends(&mut self) {
        assert_eq!(self.wait(Duration::from_secs(29)), 0);
        assert_eq!(self.stream.remakes(), 1);
        assert!(!self.stream.dropped());
        self.wait(Duration::from_secs(2));
        assert!(self.stream.dropped(), "it ends");
    }

    /// `time` passes; returns how often the outputs were woken.
    fn wait(&mut self, time: Duration) -> usize {
        let now = MonotonicClock.now();
        wakes_within(&mut self.fixture, &self.clock, now, time)
    }

    /// The loop comes to its deadline a second from now, and to nothing before.
    fn comes_late(&mut self) {
        let late = MonotonicClock.now().checked_add(Duration::from_secs(1));
        self.clock.set(late.expect("a time"));
        self.fixture.state_mut().capture_deadline_passed();
    }
}

/// A consumer that has every buffer, or one of several, costs no frame of an output: the buffers
/// are looked for alone, and less and less often.
#[test]
fn a_cast_whose_consumer_has_every_buffer_wakes_no_output() {
    let mut held = Held::new();
    assert_eq!(held.fill(), 4);
    assert_eq!(held.wait(Duration::from_secs(1)), 0);
    let looks = held.stream.recycles();
    assert!((5..=20).contains(&looks), "{looks}");

    held.stream.consume();
    assert!(held.fixture.state_mut().dispatch_casts());
    assert_eq!(held.fill(), 4, "it goes on");
}

/// Its buffers are made again, once; it goes on with those, and ends if it gives none of them
/// back either, unless it pauses.
#[test]
fn a_consumer_that_gives_no_buffer_back_gets_new_ones_once() {
    for pauses in [false, true] {
        let mut held = Held::new();
        held.fill();
        assert_eq!(held.wait(Duration::from_millis(1900)), 0);
        assert_eq!(held.stream.remakes(), 0);
        assert_eq!(held.wait(Duration::from_millis(700)), 0);
        assert_eq!(held.stream.remakes(), 1);

        held.stream.remove_buffers();
        held.stream.negotiate(FORMAT, 4);
        assert!(held.fixture.state_mut().dispatch_casts());
        assert_eq!(held.fill(), 4, "new ones");
        if pauses {
            held.stream.pause();
            assert!(held.fixture.state_mut().dispatch_casts());
            assert_eq!(held.wait(Duration::from_secs(100)), 0);
            assert!(!held.stream.dropped());
        } else {
            held.ends();
        }
        assert_eq!(held.fixture.state().capture_deadline(), None);
    }
}

/// So does one whose consumer never takes the new ones.
#[test]
fn a_consumer_that_takes_no_new_buffers_ends_its_cast() {
    let mut held = Held::new();
    held.fill();
    held.ends();
}

/// One that is slow and gives them back one at a time keeps the buffers it has, or has new ones
/// once if it takes more than two seconds each time.
#[test]
fn a_consumer_that_gives_buffers_back_one_at_a_time_goes_on() {
    for (slow, remakes) in [(1500, 0), (5000, 1)] {
        let mut held = Held::new();
        held.fill();
        for n in 0..40 {
            let before = held.stream.remakes();
            assert_eq!(held.wait(Duration::from_millis(slow)), 0);
            if held.stream.remakes() > before {
                held.stream.remove_buffers();
                held.stream.negotiate(FORMAT, 4);
                assert!(held.fixture.state_mut().dispatch_casts());
                assert_eq!(held.fill(), 4, "{slow}, {n}");
                continue;
            }
            held.stream.consume_one();
            assert!(held.fixture.state_mut().dispatch_casts());
            assert_eq!(held.fill(), 1, "{slow}, {n}");
        }
        assert_eq!(held.stream.remakes(), remakes, "{slow}");
        assert!(!held.stream.dropped());
    }
}

/// What a consumer that had every buffer did just before they are made again, or the cast ends,
/// and how much of it the cast heard.
#[derive(Copy, Clone, Debug, PartialEq)]
enum InTime {
    GaveOneBack,
    /// PipeWire tells of it only after a cycle.
    GaveOneBackUnseen,
    Paused,
}

/// When it did it: before the last look for a buffer, or after, and whether the loop took what the
/// stream told before it came to the deadline.
#[derive(Copy, Clone, Debug, PartialEq)]
enum When {
    Told,
    Untold,
    Looked,
}

/// A loop that comes late to its deadline finds out first what the consumer did in time: neither
/// are the buffers made again nor does the cast end.
#[test]
fn a_consumer_that_acts_in_time_keeps_its_buffers_and_its_cast() {
    let acts = [
        InTime::GaveOneBack,
        InTime::GaveOneBackUnseen,
        InTime::Paused,
    ];
    let cases = acts.into_iter().flat_map(|did| {
        let whens = [When::Told, When::Untold, When::Looked].into_iter();
        // The last look is what tells of one that is unseen.
        let whens =
            whens.filter(move |&when| (did, when) != (InTime::GaveOneBackUnseen, When::Looked));
        whens.flat_map(move |when| [(did, when, false), (did, when, true)])
    });
    for (did, when, ends) in cases {
        let case = format!("{did:?}, {when:?}, ends: {ends}");
        let mut held = Held::new();
        assert_eq!(held.fill(), 4);
        if ends {
            held.wait(Duration::from_millis(2600));
            held.stream.remove_buffers();
            held.stream.negotiate(FORMAT, 4);
            assert!(held.fixture.state_mut().dispatch_casts());
            assert_eq!(held.fill(), 4);
        }
        let remade = held.stream.remakes();
        let limit = if ends { 29_900 } else { 1_900 };
        held.wait(Duration::from_millis(limit));
        assert_eq!(held.stream.remakes(), remade, "{case}: not yet");
        if when == When::Looked {
            held.comes_late();
        }
        match did {
            InTime::GaveOneBack => held.stream.consume_one(),
            InTime::GaveOneBackUnseen => held.stream.consume_one_unseen(),
            InTime::Paused => held.stream.pause(),
        }
        if when == When::Told {
            assert!(held.fixture.state_mut().dispatch_casts());
        }
        held.comes_late();

        assert_eq!(held.stream.remakes(), remade, "{case}");
        assert!(!held.stream.dropped(), "{case}");
        if did == InTime::Paused {
            assert_eq!(held.wait(Duration::from_secs(100)), 0, "{case}");
        } else {
            assert_eq!(held.fill(), 1, "{case}: it goes on");
            // The wait starts anew, though that frame took the one buffer at once.
            held.wait(Duration::from_millis(1_900));
        }
        assert_eq!(held.stream.remakes(), remade, "{case}: later");
        assert!(!held.stream.dropped(), "{case}: later");
    }
}

/// Buffers that cannot be drawn into are none: they are made again once, and the cast ends then,
/// which leaves the others what it had set aside.
#[test]
fn a_cast_none_of_whose_buffers_can_be_drawn_into_ends() {
    let mut held = Held::new();
    held.stream.lose_format();
    held.stream.remove_buffers();
    held.stream.negotiate_unusable(FORMAT, 4);
    assert!(held.fixture.state_mut().dispatch_casts());
    assert_eq!(held.fill(), 0);
    held.ends();
    let mut share = held.fixture.state().screencast.budget.share();
    share.take(MEMORY).expect("all of it");
}
