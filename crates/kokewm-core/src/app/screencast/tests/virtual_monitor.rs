// SPDX-License-Identifier: GPL-3.0-or-later
//! The cast of a virtual monitor (`RecordVirtual`, ADR-051): the output made for it has the
//! size and the rate its consumer took, the cast shows that output and only while it has the
//! size of the buffers, and each ends with the other.

use koke_geom::GlobalLogical;
use koke_pipewire::SizeRange;

use super::*;
use crate::app::census_keys::SCREENCAST_CASTS;
use crate::app::portal::{PortalQuery, recorded};
use crate::app::screencast::switchable::SWITCHABLE;
use crate::app::virtual_outputs::{MOST, mode};
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::testkit::log_capture::capture;

/// What the consumers here take.
const TAKEN: VideoFormat = VideoFormat {
    width: 800,
    height: 600,
    ..FORMAT
};

/// What the log tells of each refusal.
const REFUSED: &str = "a virtual monitor is refused: [capture] virtual_monitor is off";

/// The cast 7 of a virtual monitor on fake streams, its node placed: no format is taken yet.
fn virtual_cast(fixture: &mut Fixture) -> (FakeCastStreams, FakeStream) {
    fixture.state_mut().allow_virtual_monitors(true);
    let (streams, stream, reply) = start_of(fixture, CastSource::Virtual, CursorMode::Embedded);
    stream.ready(42);
    fixture.state_mut().dispatch_casts();
    assert_eq!(reply.wait_blocking(LONG), Ok(CastStarted { node: 42 }));
    (streams, stream)
}

/// The consumer takes `format`, in new buffers.
fn take(fixture: &mut Fixture, stream: &FakeStream, format: VideoFormat) {
    stream.lose_format();
    stream.remove_buffers();
    stream.negotiate(format, 4);
    assert!(fixture.state_mut().dispatch_casts());
}

/// The modes of the virtual outputs that are wanted: size and refresh.
fn wanted(fixture: &Fixture) -> Vec<(i32, i32, u32)> {
    let wanted = fixture.state().virtual_outputs().iter();
    wanted
        .map(|(_, w)| (w.mode.size.w(), w.mode.size.h(), w.mode.refresh_mhz))
        .collect()
}

/// How many captures output `id`'s next frame would carry.
fn riding(fixture: &mut Fixture, id: OutputId) -> usize {
    fixture.state_mut().scene_for(id).captures.len()
}

fn origin(fixture: &Fixture, id: OutputId) -> Point<i32, GlobalLogical> {
    let frame = fixture.state().output_frame(id).expect("an output");
    frame.origin()
}

/// Its stream offers any size; the output comes once a size is taken, in that size and at the
/// rate taken, within what a virtual output shows.
#[test]
fn a_virtual_monitor_is_made_as_its_consumer_takes_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let before = fixture.census();
    let (_streams, stream) = virtual_cast(&mut fixture);
    let offer = &stream.offers()[0];
    assert_eq!((offer.width, offer.height, offer.max_fps), (1920, 1080, 60));
    let sizes = SizeRange {
        least: (640, 480),
        most: (4096, 4096),
    };
    assert_eq!(offer.sizes, Some(sizes));
    fixture.state_mut().refresh_published();
    assert_eq!(wanted(&fixture), [], "nobody took a size");

    take(&mut fixture, &stream, TAKEN);
    assert_eq!(wanted(&fixture), [(800, 600, 60_000)]);
    let made = fixture.follow_virtual_outputs();
    for (max_fps, refresh) in [((0, 1), 60_000), ((24, 1), 30_000), ((45, 1), 45_000)] {
        let format = VideoFormat { max_fps, ..TAKEN };
        take(&mut fixture, &stream, format);
        assert_eq!(wanted(&fixture), [(800, 600, refresh)], "{max_fps:?}");
        assert_eq!(fixture.follow_virtual_outputs(), made, "the same output");
    }

    fixture.state_mut().stop_cast(CastId::from_raw(7));
    assert_eq!(wanted(&fixture), []);
    assert_eq!(fixture.follow_virtual_outputs(), []);
    fixture.state_mut().refresh_published();
    fixture.settle(&mut []).expect("settled");
    assert_census_eq!(before, fixture.census());
}

/// The cast is black until its output is there, shows it alone while it has the size of the
/// buffers, and is black again until the output has another size its consumer took.
#[test]
fn the_cast_shows_its_output_only_in_the_size_taken() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut drawer = FakeCaptureDrawer::new();
    let monitor = fixture.output_id();
    let (_streams, stream) = virtual_cast(&mut fixture);
    take(&mut fixture, &stream, TAKEN);
    let (contents, queued) = iteration(&mut fixture, &stream, &mut drawer);
    assert_eq!((contents, queued.len()), (vec![WITHHELD], 1));

    let [made] = fixture.follow_virtual_outputs()[..] else {
        panic!("one output");
    };
    let mut shows_it = |fixture: &mut Fixture| {
        fixture.state_mut().refresh_published();
        next_deadline();
        assert_eq!(riding(fixture, monitor), 0, "nothing of the monitor");
        drawer.frame(EncodeDamage::Full);
        let captures = fixture.state_mut().scene_for(made).captures;
        assert_eq!(captures.len(), 1);
        assert_eq!(captures[0].since, None, "drawn whole");
        drawer.draw(captures);
        drawer.complete();
        fixture.state_mut().refresh_published();
        assert_eq!(stream.take_queued().len(), 1);
        consume(fixture, &stream);
    };
    shows_it(&mut fixture);
    let there = origin(&fixture, made);

    let wider = VideoFormat {
        width: 1024,
        ..TAKEN
    };
    take(&mut fixture, &stream, wider);
    fixture.state_mut().refresh_published();
    next_deadline();
    assert_eq!(riding(&mut fixture, made), 0, "the output has another size");
    assert_eq!(fixture.follow_virtual_outputs(), [made]);
    shows_it(&mut fixture);
    assert_eq!(origin(&fixture, made), there, "it stays where it is");
    assert_eq!(stream.offers().len(), 1, "the consumer decides the size");
}

/// Its output cannot be made (or fails later): the cast ends, and the face hears of it. A cast
/// of one more virtual monitor than may run does not start.
#[test]
fn a_cast_ends_with_its_virtual_output() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);
    let (streams, stream) = virtual_cast(&mut fixture);
    take(&mut fixture, &stream, TAKEN);
    let (of, _) = (fixture.state().virtual_outputs().iter().next()).expect("one wanted");
    fixture.follow_virtual_outputs();
    let state = fixture.state_mut();
    state.virtual_output_failed(of, "a test");
    assert_eq!(notices.casts_closed(), [CastId::from_raw(7)]);
    assert!(stream.dropped());
    assert_eq!(fixture.follow_virtual_outputs(), []);

    let starts = |fixture: &mut Fixture, id| {
        let (answer, reply) = Reply::channel();
        let state = fixture.state_mut();
        let before = streams.opened().len();
        state.start_cast(request(id, CastSource::Virtual), answer);
        let opened = streams.opened().len() > before;
        assert!(opened || reply.wait_blocking(LONG) == Err(ReplyError::Dropped));
        opened
    };
    for n in 0..MOST as u64 {
        assert!(starts(&mut fixture, 10 + n), "{n}");
    }
    assert!(!starts(&mut fixture, 20));
    fixture.state_mut().stop_cast(CastId::from_raw(10));
    assert!(starts(&mut fixture, 21), "room again");
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), MOST as u64);
}

/// Unless `[capture] virtual_monitor` is on, a cast of one is refused, once it is recorded and
/// at its start, and nothing is left of it; the other casts start.
#[test]
fn a_virtual_monitor_is_refused_unless_turned_on() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, _toplevel) = mapped(&mut fixture);
    let window = fixture.state().portal_windows()[0].id;
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let before = fixture.census();

    let (answer, recorded) = Reply::channel();
    let (start, started) = Reply::channel();
    let ((), log) = capture(|| {
        let state = fixture.state_mut();
        state.answer_portal(PortalQuery::RecordVirtual(answer));
        state.start_cast(request(7, CastSource::Virtual), start);
    });
    assert_eq!(recorded.wait_blocking(LONG), Err(ReplyError::Dropped));
    assert_eq!(started.wait_blocking(LONG), Err(ReplyError::Dropped));
    let told = log.lines(REFUSED);
    assert_eq!(told.len(), 2, "{log:?}");
    assert!(told.iter().all(|line| line.level == tracing::Level::WARN));
    assert!(streams.opened().is_empty());
    assert_eq!(wanted(&fixture), []);
    fixture.state_mut().refresh_published();
    assert_census_eq!(before, fixture.census());

    let others = [
        monitor("fixture-1"),
        CastSource::Window { id: window },
        CastSource::Window { id: SWITCHABLE },
    ];
    for (n, source) in others.into_iter().enumerate() {
        let (answer, _reply) = Reply::channel();
        let state = fixture.state_mut();
        state.start_cast(request(8 + n as u64, source.clone()), answer);
        assert_eq!(streams.opened().len(), n + 1, "{source:?}");
    }
}

/// A reload that turns the virtual monitors off refuses the next one alone: the one that runs
/// goes on, in another size its consumer takes too. One that turns them on lets the next start.
#[test]
fn a_reload_decides_on_the_next_virtual_monitor_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (streams, stream) = virtual_cast(&mut fixture);
    let recorded = |fixture: &mut Fixture| {
        let (answer, reply) = Reply::channel();
        let query = PortalQuery::RecordVirtual(answer);
        fixture.state_mut().answer_portal(query);
        reply.wait_blocking(LONG).is_ok()
    };
    assert!(recorded(&mut fixture));

    let ((), log) = capture(|| fixture.state_mut().allow_virtual_monitors(false));
    let told = log.lines("the virtual monitors of shares");
    assert_eq!(told.len(), 1, "{log:?}");
    assert_eq!(told[0].field("virtual_monitor"), Some("false"));
    assert!(!recorded(&mut fixture));
    let (answer, reply) = Reply::channel();
    let state = fixture.state_mut();
    state.start_cast(request(8, CastSource::Virtual), answer);
    assert_eq!(reply.wait_blocking(LONG), Err(ReplyError::Dropped));

    take(&mut fixture, &stream, TAKEN);
    let made = fixture.follow_virtual_outputs();
    assert_eq!(made.len(), 1, "of the one that runs");
    let wider = VideoFormat {
        width: 1024,
        ..TAKEN
    };
    take(&mut fixture, &stream, wider);
    assert_eq!(wanted(&fixture), [(1024, 600, 60_000)]);
    assert_eq!(fixture.follow_virtual_outputs(), made);
    assert!(!stream.dropped());

    fixture.state_mut().allow_virtual_monitors(true);
    assert!(recorded(&mut fixture));
    let (answer, _reply) = Reply::channel();
    let state = fixture.state_mut();
    state.start_cast(request(9, CastSource::Virtual), answer);
    assert_eq!(streams.opened().len(), 2);
}

/// The source the face records of output `id`.
fn chosen(fixture: &Fixture, id: OutputId) -> CastSource {
    let outputs = &fixture.state().outputs;
    let entry = outputs.get(id).expect("an output");
    recorded(outputs, &entry.output.name())
}

/// A choice is of the output there was then: a monitor put on its connector, or a virtual
/// output made, before the cast starts is another, and is not shown in its place.
#[test]
fn a_cast_shows_no_other_output_than_was_chosen() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let mut ids = 1..;
    let mut starts = |fixture: &mut Fixture, source: &CastSource| {
        let before = streams.opened().len();
        let (answer, reply) = Reply::channel();
        let id = ids.next().expect("a number");
        let state = fixture.state_mut();
        state.start_cast(request(id, source.clone()), answer);
        let opened = streams.opened().len() > before;
        assert!(opened || reply.wait_blocking(LONG) == Err(ReplyError::Dropped));
        opened
    };
    let second = fixture.output_ids()[1];
    let frame = fixture.state().output_frame(second).expect("a frame");
    let monitor = chosen(&fixture, second);
    assert!(starts(&mut fixture, &monitor), "it is there");
    fixture.remove_output(second);
    assert!(!starts(&mut fixture, &monitor), "it went");
    let next = fixture.plug_output("fixture-2", frame, HeadId(7));
    assert!(!starts(&mut fixture, &monitor), "another on its connector");
    let monitor = chosen(&fixture, next);
    assert!(starts(&mut fixture, &monitor), "that one, chosen");

    let come = |fixture: &mut Fixture| {
        let mode = mode(1280, 720, 60).expect("a mode");
        let of = fixture.state_mut().want_virtual_output(mode).expect("room");
        let ids = fixture.follow_virtual_outputs();
        (of, *ids.last().expect("an output"))
    };
    let (first, made) = come(&mut fixture);
    let shared = chosen(&fixture, made);
    fixture.state_mut().drop_virtual_output(first);
    fixture.follow_virtual_outputs();
    let (_, other) = come(&mut fixture);
    assert_ne!(chosen(&fixture, other), shared, "another is another source");
    assert!(!starts(&mut fixture, &shared), "another virtual output");
}
