// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m3-plan P5): screen casts on fake PipeWire streams (the testkit's) and the fake
//! capture drawer: the start and its answer, the frames queued in sequence, a frame without
//! a free buffer, the renegotiation, the stop, the device loss and the census, the end of a
//! source and of the connection; the cursor told as metadata; a window's cast (drawn on an
//! offscreen of its own) and what paces a cast window no output shows; the policy's cursor
//! drawn into a metadata cast's frames (`embed`), and its picture as their cursor's image
//! (`image`); a window cast's share of its window's Captured look (`captured`); what a locked
//! session keeps from the casts (`locked`); a share the user switches (`switchable`); a virtual
//! monitor made for its cast (`virtual_monitor`); how many run and what they take (`limits`).

mod captured;
mod embed;
mod hdr;
mod hidden;
mod image;
mod limits;
mod locked;
mod refused;
mod switchable;
mod unnegotiated;
mod virtual_monitor;

use std::collections::HashMap;
use std::thread;
use std::time::Duration;

use koke_dbus::mutter::{CastId, CastRequest, CastSource, CastStarted, CursorMode, MutterHandle};
use koke_dbus::{Reply, ReplyError};
use koke_geom::{Framebuffer, OutputFrame, Point, Scale120, Size, Transform};
use koke_pipewire::{CursorMeta, Memory, VideoFormat, XRGB8888};
use koke_render::EncodeDamage;
use koke_time::Clock as _;

use crate::app::census_keys::{SCREENCAST_BUFFERS, SCREENCAST_CASTS};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge::Effect;
use crate::assert_census_eq;
use crate::elements::scene::{CaptureContent, SceneCursor};
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream, QueuedFrame};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::Fixture;
use crate::wm::ops::WmOp;

const LONG: Duration = Duration::from_secs(5);
/// The fixture's first output's mode.
const FORMAT: VideoFormat = VideoFormat {
    fourcc: XRGB8888,
    width: 1280,
    height: 800,
    // A frame a millisecond: the tests' deadlines pass within a short sleep.
    max_fps: (1000, 1),
    memory: Memory::Memfd,
};

/// A window's format: the fixture's windows are 64 × 48 at scale 1.
const WINDOW_FORMAT: VideoFormat = VideoFormat {
    width: 64,
    height: 48,
    ..FORMAT
};

fn request(id: u64, source: CastSource) -> CastRequest {
    request_with(id, source, CursorMode::Embedded)
}

fn request_with(id: u64, source: CastSource, cursor: CursorMode) -> CastRequest {
    CastRequest {
        id: CastId::from_raw(id),
        source,
        cursor,
    }
}

/// The monitor `connector` as the face records it: the fixture's are numbered as they come.
fn monitor(connector: &str) -> CastSource {
    let number = connector.strip_prefix("fixture-");
    let nth: Option<u64> = number.and_then(|n| n.parse().ok());
    CastSource::Monitor {
        connector: connector.into(),
        instance: nth.map_or(u64::MAX, |nth| nth - 1),
    }
}

/// A cast of the fixture's first output on fake streams: the streams, the cast's stream
/// and the face's reply to `Start`.
fn start(fixture: &mut Fixture) -> (FakeCastStreams, FakeStream, Reply<CastStarted>) {
    start_of(fixture, monitor("fixture-1"), CursorMode::Embedded)
}

/// The cast 7 of `source`, the cursor as `cursor`, on fake streams: the streams, the
/// cast's stream and the face's reply to `Start`.
fn start_of(
    fixture: &mut Fixture,
    source: CastSource,
    cursor: CursorMode,
) -> (FakeCastStreams, FakeStream, Reply<CastStarted>) {
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let (answer, reply) = Reply::channel();
    fixture
        .state_mut()
        .start_cast(request_with(7, source, cursor), answer);
    let opened = streams.opened();
    assert_eq!(opened.len(), 1, "a stream");
    let stream = opened[0].clone();
    (streams, stream, reply)
}

/// A cast whose stream is placed and negotiated with `buffers` memfds.
fn streaming(fixture: &mut Fixture, buffers: usize) -> (FakeCastStreams, FakeStream) {
    let (streams, stream, reply) = start(fixture);
    placed(fixture, &stream, reply, FORMAT, buffers);
    (streams, stream)
}

/// The cast's stream is placed (node 42) and negotiated as `format` with `buffers` memfds;
/// the face's `Start` is answered.
fn placed(
    fixture: &mut Fixture,
    stream: &FakeStream,
    reply: Reply<CastStarted>,
    format: VideoFormat,
    buffers: usize,
) {
    stream.ready(42);
    stream.negotiate(format, buffers);
    fixture.state_mut().dispatch_casts();
    assert_eq!(reply.wait_blocking(LONG), Ok(CastStarted { node: 42 }));
}

/// One output frame, in a backend's order: the captures its scene carries drawn by `drawer`
/// with the frame (which changed the scene if `changed`, and was then submitted), their GPU
/// work completed if `complete`, then the iteration's end. Returns how many captures were
/// drawn.
fn frame(
    fixture: &mut Fixture,
    drawer: &mut FakeCaptureDrawer,
    changed: bool,
    complete: bool,
) -> usize {
    let id = fixture.output_id();
    if changed {
        drawer.frame(EncodeDamage::Full);
    }
    let captures = fixture.state_mut().scene_for(id).captures;
    let drawn = drawer.draw(captures);
    if complete {
        drawer.complete();
    }
    fixture.state_mut().refresh_published();
    drawn
}

/// The consumer gives its buffers back, and the cast hears of it.
fn consume(fixture: &mut Fixture, stream: &FakeStream) {
    stream.consume();
    assert!(fixture.state_mut().dispatch_casts());
}

/// The first look for a buffer that came back, of a cast whose consumer has them all, is due.
fn look_for_buffers(fixture: &mut Fixture) {
    thread::sleep(Duration::from_millis(17));
    fixture.state_mut().capture_deadline_passed();
}

/// The next deadline of a paced frame passes (a millisecond at the tests' rate).
fn next_deadline() {
    thread::sleep(Duration::from_millis(2));
}

/// m3-plan P5: a cast of a monitor opens a stream of its output's mode, offering memfds
/// (no dmabuf without the renderer's formats) of the 8-bit formats without alpha first,
/// up to its refresh; the face's Start is answered once the node is there.
#[test]
fn a_cast_answers_start_once_its_node_is_there() {
    let mut fixture = Fixture::new().unwrap();
    let (_streams, stream, reply) = start(&mut fixture);
    assert_eq!(stream.name(), "kokewm-screencast-7");
    let offer = &stream.offers()[0];
    assert_eq!((offer.width, offer.height, offer.max_fps), (1280, 800, 60));
    assert_eq!(offer.formats[0].fourcc, XRGB8888);
    assert!(offer.formats.iter().all(|f| f.modifiers.is_empty()));
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 1);

    fixture.state_mut().dispatch_casts();
    stream.ready(42);
    fixture.state_mut().dispatch_casts();
    assert_eq!(reply.wait_blocking(LONG), Ok(CastStarted { node: 42 }));
}

/// ADR-010 decision 4: the first frame is drawn at once (forced), each later one at a
/// deadline once the output showed something new; each is queued once its GPU work
/// completed, in sequence, none lost, each telling what changed.
#[test]
fn a_cast_queues_its_frames_in_sequence() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 4);
    let mut queued = Vec::new();
    for i in 0..20 {
        let drawn = frame(&mut fixture, &mut drawer, i > 0, true);
        assert_eq!(drawn, 1, "frame {i}");
        queued.extend(stream.take_queued());
        consume(&mut fixture, &stream);
        next_deadline();
    }
    let seqs: Vec<u64> = queued.iter().map(|f| f.seq).collect();
    assert_eq!(seqs, (0..20).collect::<Vec<_>>());
    assert!(
        queued.iter().all(|f| f.meta.damage == [(0, 0, 1280, 800)]),
        "{queued:?}"
    );
    assert!(
        !stream.offers()[0].cursor,
        "the cursor is embedded: no metadata"
    );
    assert!(queued.iter().all(|f| f.meta.cursor.is_none()));
    assert!(
        queued
            .windows(2)
            .all(|w| w[0].meta.pts_ns <= w[1].meta.pts_ns)
    );
    assert_eq!(fixture.census().count(SCREENCAST_BUFFERS), 4);
}

/// A paced sink is not drawn again while its output shows nothing new.
#[test]
fn an_unchanged_output_draws_no_frame_until_the_resend() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 4);
    assert_eq!(
        frame(&mut fixture, &mut drawer, false, true),
        1,
        "the first"
    );
    for _ in 0..5 {
        next_deadline();
        assert_eq!(frame(&mut fixture, &mut drawer, false, true), 0);
    }
    assert_eq!(stream.take_queued().len(), 1);
    let deadline = fixture.state().capture_deadline().expect("the resend's");
    let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
    assert!(deadline > now, "not in the past: {deadline:?} {now:?}");
}

/// A due frame that finds every buffer with the consumer is missed: the stream is asked for
/// a cycle (the consumer's buffers come back in it), and the frame is drawn once a buffer
/// is free.
#[test]
fn a_frame_without_a_free_buffer_is_missed_and_drawn_once_one_is_freed() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 2);
    for i in 0..2 {
        assert_eq!(frame(&mut fixture, &mut drawer, i > 0, true), 1);
        next_deadline();
    }
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 0, "no buffer");
    look_for_buffers(&mut fixture);
    assert_eq!(stream.recycles(), 1);
    consume(&mut fixture, &stream);
    assert_eq!(frame(&mut fixture, &mut drawer, false, true), 1);
    let seqs: Vec<u64> = stream.take_queued().iter().map(|f| f.seq).collect();
    assert_eq!(seqs, [0, 1, 2]);
}

/// A buffer the consumer began to read after it was free again is passed over until it is done;
/// one with no other free is missed.
#[test]
fn a_buffer_the_consumer_reads_is_not_drawn_into() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 2);
    let mut turn = |fixture: &mut Fixture| {
        next_deadline();
        let drawn = frame(fixture, &mut drawer, true, true);
        let queued = stream.take_queued();
        consume(fixture, &stream);
        assert_eq!(drawn, queued.len());
        queued.first().map(|f| f.buffer)
    };
    let first = turn(&mut fixture).expect("a frame");
    let second = turn(&mut fixture).expect("a frame");
    assert_ne!(first, second);
    stream.read_late(first);
    assert_eq!(turn(&mut fixture), Some(second));
    assert_eq!(turn(&mut fixture), Some(second));
    stream.read_late(second);
    assert_eq!(turn(&mut fixture), None);
    look_for_buffers(&mut fixture);
    assert_eq!(stream.recycles(), 1, "they are looked for");
    stream.done_reading();
    consume(&mut fixture, &stream);
    let drawn = [turn(&mut fixture), turn(&mut fixture)];
    assert_eq!(drawn, [Some(first), Some(second)]);
}

/// One it begins to read while the GPU draws the frame that is to be written into it is left as it
/// is: that frame goes into another.
#[test]
fn a_buffer_read_since_its_frame_was_drawn_is_not_written() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 2);
    let pixels: HashMap<_, _> = (0..2)
        .map(|_| {
            next_deadline();
            assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
            let buffer = stream.take_queued()[0].buffer;
            consume(&mut fixture, &stream);
            (buffer, stream.pixels(buffer).expect("a memfd"))
        })
        .collect();
    next_deadline();
    assert_eq!(frame(&mut fixture, &mut drawer, true, false), 1);
    let read = stream.claimed().expect("it is drawn");
    stream.read_late(read);
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.take_queued(), []);
    assert!(
        stream.pixels(read).as_ref() == Some(&pixels[&read]),
        "written"
    );
    next_deadline();
    assert_eq!(frame(&mut fixture, &mut drawer, false, true), 1, "again");
    let queued = stream.take_queued();
    assert!(queued.len() == 1 && queued[0].buffer != read, "{queued:?}");
}

/// L2 (m3-plan P5): a renegotiation removes the buffers and adds new ones: the frames go
/// on in the new ones, and the census counts the new ones only. A source whose size
/// changed is offered again once it kept its size for a while.
#[test]
fn a_renegotiation_makes_the_buffers_again() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 4);
    assert_eq!(frame(&mut fixture, &mut drawer, false, true), 1);
    let old: Vec<_> = stream.take_queued().iter().map(|f| f.buffer).collect();

    stream.remove_buffers();
    let new = stream.negotiate(FORMAT, 4);
    fixture.state_mut().dispatch_casts();
    assert_eq!(fixture.census().count(SCREENCAST_BUFFERS), 4);
    next_deadline();
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    let queued = stream.take_queued();
    assert_eq!(queued.len(), 1);
    assert!(new.contains(&queued[0].buffer) && !old.contains(&queued[0].buffer));
    assert_eq!(queued[0].seq, 1);

    let bigger = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1920, 1200).unwrap(),
        Scale120::ONE,
        Transform::Normal,
    )
    .unwrap();
    fixture.change_output(bigger);
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().len(), 1, "not at once");
    let deadline = fixture.state().capture_deadline().expect("the offer's");
    thread::sleep(koke_pipewire::QUIET + Duration::from_millis(5));
    let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
    assert!(deadline <= now);
    fixture.state_mut().capture_deadline_passed();
    let offers = stream.offers();
    assert_eq!(offers.len(), 2);
    assert_eq!((offers[1].width, offers[1].height), (1920, 1200));
}

/// G2-3: a source whose new size its stream refuses to offer (PipeWire fails to update the
/// stream's parameters) ends the cast once the size stopped changing: the face closes its
/// session, and the stream, its buffers and its pacing go. Kept, the cast would wait for a
/// format of the new size that never comes.
#[test]
fn a_cast_whose_new_size_cannot_be_offered_ends() {
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);
    let (_streams, stream) = streaming(&mut fixture, 4);
    stream.refuse_offers();
    let bigger = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1920, 1200).unwrap(),
        Scale120::ONE,
        Transform::Normal,
    )
    .unwrap();
    fixture.change_output(bigger);
    fixture.state_mut().refresh_published();
    assert!(!stream.dropped(), "not at once");
    pin.set(
        t0.checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
            .unwrap(),
    );
    fixture.state_mut().capture_deadline_passed();
    assert_eq!(stream.offers().len(), 1, "the new size was refused");
    assert!(stream.dropped(), "the cast ended");
    assert_eq!(notices.casts_closed(), [CastId::from_raw(7)]);
    assert_eq!(fixture.state().capture_deadline(), None, "its pacing went");
    assert_census_eq!(base, fixture.census());
}

/// G2-2: a frame is told the transform its output had when the frame was drawn: one drawn
/// before the output turned (180 degrees) and completed after is told the old transform, the
/// next frame the new one.
#[test]
fn a_frame_drawn_before_its_output_turned_is_told_the_transform_it_was_drawn_with() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 4);
    assert_eq!(
        frame(&mut fixture, &mut drawer, false, false),
        1,
        "drawn, not complete"
    );
    let turned = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1280, 800).unwrap(),
        Scale120::ONE,
        Transform::_180,
    )
    .unwrap();
    fixture.change_output(turned);
    fixture.state_mut().refresh_published();
    assert!(stream.take_queued().is_empty(), "not complete yet");
    drawer.complete();
    fixture.state_mut().refresh_published();
    consume(&mut fixture, &stream);
    next_deadline();
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    let told: Vec<u32> = (stream.take_queued().iter())
        .map(|f| f.meta.transform)
        .collect();
    assert_eq!(told, [0, 2], "normal, then 180 degrees");
}

/// W8-R1#1: the first frame after an output turned (180 degrees, the same size, so nothing
/// waits for a renegotiation), drawn in the iteration that turned it, before the iteration's
/// end refreshed what is published, is told the new transform: a frame rides with its source's
/// transform as it rides, not as the last refresh left it.
#[test]
fn a_cast_frame_after_an_output_turn_carries_the_new_transform() {
    let mut fixture = Fixture::new().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 4);
    assert_eq!(frame(&mut fixture, &mut drawer, false, true), 1);
    consume(&mut fixture, &stream);
    next_deadline();
    let turned = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1280, 800).unwrap(),
        Scale120::ONE,
        Transform::_180,
    )
    .unwrap();

    fixture.change_output(turned);
    assert_eq!(
        frame(&mut fixture, &mut drawer, true, true),
        1,
        "the turned output's first frame carries the cast"
    );

    let told: Vec<u32> = (stream.take_queued().iter())
        .map(|f| f.meta.transform)
        .collect();
    assert_eq!(told, [0, 2], "normal, then 180 degrees from the turn on");
}

/// The face's Stop lets go of the stream, its buffers and its pacing: the census is as it
/// was.
#[test]
fn stopping_a_cast_lets_go_of_its_stream_and_buffers() {
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 4);
    assert_eq!(
        frame(&mut fixture, &mut drawer, false, false),
        1,
        "drawn, not complete"
    );
    fixture.state_mut().stop_cast(CastId::from_raw(7));
    assert!(stream.dropped());
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 0);
    assert_eq!(fixture.census().count(SCREENCAST_BUFFERS), 0);
    assert_eq!(fixture.state().capture_deadline(), None);
    assert_census_eq!(base, fixture.census());
}

/// L2 (m3-plan P5, ADR-021): a hundred device losses during a cast each abandon the frame
/// drawn on the lost device (never queued) and offer the formats again; the next frame is
/// drawn whole on the new device and queued in sequence; the census is as it was once the
/// cast stops.
#[test]
fn a_hundred_losses_during_a_cast_leave_the_census_as_it_was() {
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let mut drawer = FakeCaptureDrawer::new();
    let (_streams, stream) = streaming(&mut fixture, 4);
    for loss in 0..100 {
        assert_eq!(
            frame(&mut fixture, &mut drawer, loss > 0, false),
            1,
            "loss {loss}"
        );
        drawer.lose();
        fixture.state_mut().capture_device_lost();
        fixture.state_mut().refresh_published();
        assert_eq!(stream.renegotiations(), loss + 1);
        assert!(stream.take_queued().is_empty(), "loss {loss}");
        next_deadline();
        assert_eq!(
            frame(&mut fixture, &mut drawer, true, true),
            1,
            "drawn whole after loss {loss}"
        );
        let queued = stream.take_queued();
        assert_eq!(
            queued.iter().map(|f| f.seq).collect::<Vec<_>>(),
            [loss as u64],
            "after loss {loss}"
        );
        consume(&mut fixture, &stream);
        next_deadline();
    }
    assert_eq!(fixture.census().count(SCREENCAST_BUFFERS), 4);
    fixture.state_mut().stop_cast(CastId::from_raw(7));
    fixture.state_mut().refresh_published();
    assert_census_eq!(base, fixture.census());
}

/// A cast whose output goes ends, and the face hears of it (its session closes).
#[test]
fn a_cast_ends_when_its_output_goes() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);
    let (_streams, stream) = streaming(&mut fixture, 4);
    let first = fixture.output_ids()[0];
    fixture.remove_output(first);
    fixture.state_mut().refresh_published();
    assert!(stream.dropped());
    assert_eq!(notices.casts_closed(), [CastId::from_raw(7)]);
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 0);
}

/// A stream that ends, or a connection that breaks, ends the casts.
#[test]
fn a_stream_that_ends_or_a_broken_connection_ends_the_casts() {
    let mut fixture = Fixture::new().unwrap();
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);
    let (streams, stream) = streaming(&mut fixture, 4);
    stream.end("the consumer left");
    fixture.state_mut().dispatch_casts();
    assert!(stream.dropped());
    assert_eq!(notices.casts_closed(), [CastId::from_raw(7)]);

    let (answer, _reply) = Reply::channel();
    fixture
        .state_mut()
        .start_cast(request(8, monitor("fixture-1")), answer);
    streams.break_connection();
    assert!(!fixture.state_mut().dispatch_casts());
    assert!(streams.opened()[1].dropped());
    assert_eq!(notices.casts_closed(), [CastId::from_raw(8)]);
}

/// A cast of no output, or of a window `GetWindows` did not publish, is refused: the face's
/// Start fails at once.
#[test]
fn casts_of_no_output_and_of_no_window_are_refused() {
    let mut fixture = Fixture::new().unwrap();
    let mut app = fixture.connect().unwrap();
    fixture.map_toplevel(&mut app).unwrap();
    let published = published_window(&fixture);
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    for source in [
        monitor("DP-9"),
        CastSource::Window {
            id: published + 1000,
        },
    ] {
        let (answer, reply) = Reply::channel();
        fixture.state_mut().start_cast(request(9, source), answer);
        assert_eq!(reply.wait_blocking(LONG), Err(ReplyError::Dropped));
    }
    assert!(streams.opened().is_empty());
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 0);
}

/// A test cursor theme of `size`: `default` alone (FakeCursorTheme: a square image of the
/// size in pixels, its hotspot at (size / 4, size / 3)).
fn fake_cursor(fixture: &mut Fixture, size: u32) {
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), size);
}

fn size(w: i32, h: i32) -> Size<i32, Framebuffer> {
    Size::new(w, h).expect("a valid size")
}

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a valid scale")
}

/// The offscreen captures of this iteration (windows', cursors'), each answered by
/// `drawer` (its offscreen changed if `changed`): the jobs' sizes, scales and contents.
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
            drawer.paint_blank(job.size);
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

/// One iteration of a metadata cast of the first output: the output's frame (whose
/// captures show no cursor) drawn by `drawer`, the offscreens (the cursor's image) by
/// `images` (the image changed if `image_changed`), both completed; the frames queued.
fn metadata_iteration(
    fixture: &mut Fixture,
    stream: &FakeStream,
    (drawer, images): (&mut FakeCaptureDrawer, &mut FakeCaptureDrawer),
    image_changed: bool,
) -> Vec<QueuedFrame> {
    let id = fixture.output_ids()[0];
    drawer.frame(EncodeDamage::Full);
    let captures = fixture.state_mut().scene_for(id).captures;
    assert!(
        captures.iter().all(|c| !c.cursor),
        "a frame shows no cursor"
    );
    drawer.draw(captures);
    draw_offscreens(fixture, images, image_changed);
    drawer.complete();
    images.complete();
    fixture.state_mut().refresh_published();
    let queued = stream.take_queued();
    consume(fixture, stream);
    next_deadline();
    queued
}

/// A cursor told on the frame: its position, its hotspot, and its image's width, height
/// and bytes when it carries one.
type Told = ((i32, i32), (i32, i32), Option<(u32, u32, usize)>);

/// The cursor a queued frame tells (`None`: off the frame).
fn told(frame: &QueuedFrame) -> Option<Told> {
    match frame.meta.cursor.as_ref().expect("a cursor's metadata") {
        CursorMeta::Off => None,
        CursorMeta::On {
            position,
            hotspot,
            bitmap,
        } => Some((
            *position,
            *hotspot,
            bitmap.as_ref().map(|b| (b.width, b.height, b.pixels.len())),
        )),
    }
}

/// m3-plan P5, ADR-024 decision 13 (CP-M3-2 F2-5): a cast whose consumer draws the cursor
/// itself (cursor-mode 2, "metadata") offers the cursor's metadata, and its frames are
/// encoded without the cursor. Each frame tells where the cursor's hotspot is (after the
/// output's scale, as a cursor session's position) and the hotspot in its image; the image
/// (the cursor session's: the theme's image at the source's scale, told from its own pixels,
/// drawn on no offscreen) rides the next frame, and no later frame until it changes.
/// The cursor off the output is told off.
#[test]
fn a_metadata_cast_tells_the_cursor_beside_frames_without_it() {
    let mut fixture = Fixture::two_outputs().unwrap();
    fake_cursor(&mut fixture, 24);
    fixture.pointer_at(100.0, 50.0);
    let (mut drawer, mut images) = (FakeCaptureDrawer::new(), FakeCaptureDrawer::new());
    let (_streams, stream, reply) =
        start_of(&mut fixture, monitor("fixture-1"), CursorMode::Metadata);
    assert!(
        stream.offers()[0].cursor,
        "the cursor's metadata is offered"
    );
    let format = VideoFormat {
        width: 1920,
        height: 1200,
        ..FORMAT
    };
    placed(&mut fixture, &stream, reply, format, 4);

    // The first frame: the first output is at 1.5, the cursor's image 36 pixels, its
    // hotspot at (9, 12).
    let id = fixture.output_ids()[0];
    let captures = fixture.state_mut().scene_for(id).captures;
    assert!(!captures.is_empty());
    assert!(
        captures.iter().all(|c| !c.cursor),
        "no cursor in the frames"
    );
    drawer.draw(captures);
    assert_eq!(
        draw_offscreens(&mut fixture, &mut images, false),
        [],
        "the theme's pixels are the cursor's image at the output's scale"
    );
    drawer.complete();
    images.complete();
    fixture.state_mut().refresh_published();
    let queued = stream.take_queued();
    assert_eq!(queued.len(), 1);
    assert_eq!(
        told(&queued[0]),
        Some(((150, 75), (9, 12), Some((36, 36, 36 * 36 * 4))))
    );
    consume(&mut fixture, &stream);
    next_deadline();

    // The pointer moves: the next frames tell where, without the image (it did not change).
    for x in [200.0, 300.0] {
        fixture.pointer_at(x, 60.0);
        let queued = metadata_iteration(&mut fixture, &stream, (&mut drawer, &mut images), false);
        assert_eq!(queued.len(), 1);
        let position = (x as i32 * 3 / 2, 90);
        assert_eq!(told(&queued[0]), Some((position, (9, 12), None)), "{x}");
    }

    // The image changes: the next frame carries it.
    fake_cursor(&mut fixture, 48);
    fixture.pointer_at(310.0, 60.0);
    let queued = metadata_iteration(&mut fixture, &stream, (&mut drawer, &mut images), false);
    assert_eq!(
        told(&queued[0]),
        Some(((465, 90), (18, 24), Some((72, 72, 72 * 72 * 4))))
    );

    // The pointer goes to the other output: the cursor is off this cast's frames.
    fixture.pointer_at(1400.0, 50.0);
    let queued = metadata_iteration(&mut fixture, &stream, (&mut drawer, &mut images), false);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].meta.cursor, Some(CursorMeta::Off));
}

/// The id `Introspect.GetWindows` publishes the fixture's only window by.
fn published_window(fixture: &Fixture) -> u64 {
    let mut windows = fixture.state().portal_windows();
    windows.retain(|w| w.id != crate::app::screencast::switchable::SWITCHABLE);
    assert_eq!(windows.len(), 1, "one window");
    windows[0].id
}

/// A client with a window mapped (64 × 48).
fn mapped(fixture: &mut Fixture) -> (TestClient, ClientToplevel) {
    let mut app = fixture.connect().unwrap();
    let toplevel = fixture.map_toplevel(&mut app).unwrap();
    (app, toplevel)
}

/// One iteration's offscreens drawn by `drawer` (each changed if `changed`) and completed,
/// then the iteration's end: how many window frames were drawn.
fn offscreen_frame(fixture: &mut Fixture, drawer: &mut FakeCaptureDrawer, changed: bool) -> usize {
    let drawn = draw_offscreens(fixture, drawer, changed)
        .iter()
        .filter(|(_, _, content)| *content == "window")
        .count();
    drawer.complete();
    fixture.state_mut().refresh_published();
    drawn
}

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

/// The cast 7 of the window `id`, placed and negotiated as `WINDOW_FORMAT`.
fn window_cast(fixture: &mut Fixture, id: u64) -> (FakeCastStreams, FakeStream) {
    let (streams, stream, reply) = start_of(fixture, CastSource::Window { id }, CursorMode::Hidden);
    placed(fixture, &stream, reply, WINDOW_FORMAT, 4);
    (streams, stream)
}

/// m3-plan P5, ADR-024 decision 13 (CP-M3-2 F2-6): a cast of a window `GetWindows`
/// published (`RecordWindow`) opens a stream of the window's size up to its output's
/// refresh, answers Start once its node is there, and queues the window's frames, drawn on
/// an offscreen of the cast's (C3's), in sequence: the first at once, a later one once the
/// window changed. The output's frames carry none of them.
#[test]
fn a_window_cast_streams_the_windows_frames() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel) = mapped(&mut fixture);
    let id = published_window(&fixture);
    let (_streams, stream, reply) =
        start_of(&mut fixture, CastSource::Window { id }, CursorMode::Hidden);
    let offer = &stream.offers()[0];
    assert_eq!((offer.width, offer.height, offer.max_fps), (64, 48, 60));
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 1);
    placed(&mut fixture, &stream, reply, WINDOW_FORMAT, 4);

    let mut drawer = FakeCaptureDrawer::new();
    let output = fixture.output_id();
    for i in 0..5 {
        if i > 0 {
            app.rewrite(toplevel, [0, 0, 8, 8]).unwrap();
            fixture.settle(&mut [&mut app]).unwrap();
        }
        assert!(
            fixture.state_mut().scene_for(output).captures.is_empty(),
            "no output's frame carries a window's"
        );
        assert_eq!(
            offscreen_frame(&mut fixture, &mut drawer, i > 0),
            1,
            "frame {i}"
        );
        consume(&mut fixture, &stream);
        next_deadline();
    }
    assert_eq!(
        offscreen_frame(&mut fixture, &mut drawer, false),
        0,
        "nothing changed"
    );
    let queued = stream.take_queued();
    assert_eq!(
        queued.iter().map(|f| f.seq).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4]
    );
    assert_eq!(queued[0].meta.damage, [(0, 0, 64, 48)]);
    assert!(queued.iter().all(|f| f.meta.transform == 0));
}

/// Shares show the windows' geometry alone (`[capture] window_decoration = "none"`).
fn shares_of_the_geometry(fixture: &mut Fixture) {
    use crate::config::WindowDecorationCapture;

    let mut config = fixture.state().config().clone();
    config.capture.window_decoration = WindowDecorationCapture::None;
    fixture.state_mut().use_config(config);
}

/// Judgment-log 144.2 (ADR-010 F2 addendum 2): a window cast's cursor metadata tells the
/// hotspot's place from the corner of what the cast streams (under `[capture]
/// window_decoration = "none"`, the window's geometry), for a window kokeWM decorates too (the
/// emergency frame: 28 above, 3 on the other sides); over the title bar the cursor is off the
/// cast's frames.
#[test]
fn a_window_casts_metadata_cursor_is_placed_from_the_geometry_corner() {
    use crate::app::window_layers::bent::testing::{INSETS, ssd};

    let mut fixture = Fixture::two_outputs().unwrap();
    shares_of_the_geometry(&mut fixture);
    fake_cursor(&mut fixture, 24);
    let mut app = fixture.connect().unwrap();
    let (toplevel, window) = ssd(&mut fixture, &mut app, (64, 48));
    let frame = fixture.state().windows.shown_at(window).expect("shown");
    let corner: Point<f64, koke_geom::GlobalLogical> = Point::new(
        frame.x() + f64::from(INSETS.left),
        frame.y() + f64::from(INSETS.top),
    );
    fixture.pointer_at(corner.x() + 10.0, corner.y() + 20.0);
    let id = published_window(&fixture);
    let (_streams, stream, reply) = start_of(
        &mut fixture,
        CastSource::Window { id },
        CursorMode::Metadata,
    );
    let offer = &stream.offers()[0];
    assert_eq!(
        (offer.width, offer.height),
        (96, 72),
        "64 × 48 at the first output's 1.5"
    );
    assert!(offer.cursor, "the cursor's metadata is offered");
    let format = VideoFormat {
        width: 96,
        height: 72,
        ..FORMAT
    };
    placed(&mut fixture, &stream, reply, format, 4);

    let mut drawer = FakeCaptureDrawer::new();
    assert_eq!(offscreen_frame(&mut fixture, &mut drawer, false), 1);
    let queued = stream.take_queued();
    assert_eq!(queued.len(), 1);
    // (10, 20) logical pixels from the geometry's corner at 1.5.
    assert_eq!(told(&queued[0]).map(|(at, _, _)| at), Some((15, 30)));
    consume(&mut fixture, &stream);
    next_deadline();

    // Over the title bar, which the cast does not stream: the cursor is off its frames.
    fixture.pointer_at(corner.x() + 10.0, corner.y() - 10.0);
    app.rewrite(toplevel, [0, 0, 8, 8]).unwrap();
    fixture.settle(&mut [&mut app]).unwrap();
    assert_eq!(offscreen_frame(&mut fixture, &mut drawer, true), 1);
    let queued = stream.take_queued();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].meta.cursor, Some(CursorMeta::Off));
}

/// Judgment-log 144.3 (the default `"frame"`): a window cast of a window kokeWM decorates
/// offers its frame at the cast's scale (the emergency frame's 28/3/3/3 around 64 × 48 at 1.5:
/// 106 × 119), its job asks for the frame, and its metadata cursor is told over the title bar
/// from the frame's corner.
#[test]
fn a_decorated_windows_cast_offers_its_frame() {
    use crate::app::window_layers::bent::testing::{INSETS, ssd};

    let mut fixture = Fixture::two_outputs().unwrap();
    fake_cursor(&mut fixture, 24);
    let mut app = fixture.connect().unwrap();
    let (_toplevel, window) = ssd(&mut fixture, &mut app, (64, 48));
    let frame = fixture.state().windows.shown_at(window).expect("shown");
    let corner: Point<f64, koke_geom::GlobalLogical> = Point::new(
        frame.x() + f64::from(INSETS.left),
        frame.y() + f64::from(INSETS.top),
    );
    fixture.pointer_at(corner.x() + 10.0, corner.y() - 10.0);
    let id = published_window(&fixture);
    let (_streams, stream, reply) = start_of(
        &mut fixture,
        CastSource::Window { id },
        CursorMode::Metadata,
    );
    let offer = &stream.offers()[0];
    assert_eq!((offer.width, offer.height), (106, 119), "the frame at 1.5");
    let format = VideoFormat {
        width: 106,
        height: 119,
        ..FORMAT
    };
    placed(&mut fixture, &stream, reply, format, 4);

    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    let windows: Vec<_> = jobs.iter().filter(|job| job.frame.is_some()).collect();
    let [job] = &windows[..] else {
        panic!("one window's job: {jobs:?}");
    };
    assert_eq!(job.size, Size::new(106, 119).unwrap());
    let pixels = job.frame.expect("the frame").pixels;
    assert_eq!((pixels.left(), pixels.top()), (-5, -42));
    assert_eq!(job.frame.expect("the frame").window, window);
    let mut drawer = FakeCaptureDrawer::new();
    for job in jobs {
        drawer.frame(EncodeDamage::Full);
        drawer.draw(job.captures);
    }
    drawer.complete();
    fixture.state_mut().refresh_published();
    let queued = stream.take_queued();
    assert_eq!(queued.len(), 1);
    // (10, -10) from the geometry's corner at 1.5, from the band's corner (5, 42) out.
    assert_eq!(told(&queued[0]).map(|(at, _, _)| at), Some((20, 27)));
}

/// Judgment-log 144.3 (verify-feasibility's frame size changes without a size of the
/// window's): a window cast's frame changes when the client takes the window's decoration
/// back (client-side: its geometry alone), and the cast is offered the new size once it kept
/// it for a while, as for a resize.
#[test]
fn a_window_cast_is_offered_its_new_frame_after_it_changed() {
    use crate::app::window_layers::bent::testing::ssd;
    use crate::testkit::client::DecorationMode;

    let mut fixture = Fixture::two_outputs().unwrap();
    let mut app = fixture.connect().unwrap();
    let (toplevel, _window) = ssd(&mut fixture, &mut app, (64, 48));
    let id = published_window(&fixture);
    let (_streams, stream, reply) =
        start_of(&mut fixture, CastSource::Window { id }, CursorMode::Hidden);
    let format = VideoFormat {
        width: 106,
        height: 119,
        ..FORMAT
    };
    placed(&mut fixture, &stream, reply, format, 4);
    let mut drawer = FakeCaptureDrawer::new();
    assert_eq!(offscreen_frame(&mut fixture, &mut drawer, true), 1);
    consume(&mut fixture, &stream);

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
    fixture.settle(&mut [&mut app]).unwrap();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().len(), 1, "not at once");
    thread::sleep(koke_pipewire::QUIET + Duration::from_millis(5));
    fixture.state_mut().capture_deadline_passed();
    let offers = stream.offers();
    assert_eq!(offers.len(), 2);
    assert_eq!(
        (offers[1].width, offers[1].height),
        (96, 72),
        "its geometry at 1.5"
    );
}

/// Judgment-log 144.3: under `[capture] window_decoration = "none"` a window cast of a
/// decorated window offers its geometry and its job asks for no frame, as before.
#[test]
fn a_window_cast_under_none_offers_the_geometry() {
    use crate::app::window_layers::bent::testing::ssd;

    let mut fixture = Fixture::two_outputs().unwrap();
    shares_of_the_geometry(&mut fixture);
    let mut app = fixture.connect().unwrap();
    ssd(&mut fixture, &mut app, (64, 48));
    let id = published_window(&fixture);
    let (_streams, stream, reply) =
        start_of(&mut fixture, CastSource::Window { id }, CursorMode::Hidden);
    let offer = &stream.offers()[0];
    assert_eq!((offer.width, offer.height), (96, 72));
    let format = VideoFormat {
        width: 96,
        height: 72,
        ..FORMAT
    };
    placed(&mut fixture, &stream, reply, format, 4);
    let jobs = fixture.state_mut().offscreen_captures(&mut |_, _, _| false);
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].size, Size::new(96, 72).unwrap());
    assert_eq!(jobs[0].frame, None);
}

/// m3-plan 3 の 12, ADR-010 decisions 5 and 6 (CP-M3-2 F2-6): a window hidden by the policy
/// or minimized is cast all the same, from its offscreen; while no output shows it, its
/// frame callbacks come at the cast's interval (its output's refresh), and about once a
/// second again once the cast stops.
#[test]
fn a_hidden_or_minimized_window_is_cast_and_paced_by_its_cast() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel) = mapped(&mut fixture);
    let window = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .unwrap();
    let id = published_window(&fixture);
    let (_streams, stream) = window_cast(&mut fixture, id);
    let mut drawer = FakeCaptureDrawer::new();
    assert_eq!(offscreen_frame(&mut fixture, &mut drawer, true), 1);
    consume(&mut fixture, &stream);
    for op in [
        WmOp::SetHidden(window, true),
        WmOp::SetMinimized(window, true),
    ] {
        fixture.state_mut().apply_effect(Effect::Wm(op));
        app.rewrite(toplevel, [0, 0, 8, 8]).unwrap();
        fixture.settle(&mut [&mut app]).unwrap();
        assert_eq!(fixture.state().windows().shown_at(window), None, "{op:?}");
        next_deadline();
        assert_eq!(
            offscreen_frame(&mut fixture, &mut drawer, true),
            1,
            "{op:?}"
        );
        consume(&mut fixture, &stream);

        // The cast's clock answers a first request at once, the next at its interval.
        for _ in 0..2 {
            app.request_frame(toplevel).unwrap();
            fixture.settle(&mut [&mut app]).unwrap();
        }
        let now = MonotonicClock.now();
        let deadline = fixture
            .state()
            .frame_callbacks_deadline()
            .expect("the cast's clock answers the window");
        assert!(
            deadline.saturating_duration_since(now) <= Duration::from_millis(17),
            "{op:?}: at the cast's interval"
        );
    }
    assert_eq!(stream.take_queued().len(), 3);

    fixture.state_mut().stop_cast(CastId::from_raw(7));
    fixture.state_mut().refresh_published();
    let deadline = fixture.state().frame_callbacks_deadline();
    let now = MonotonicClock.now();
    assert!(
        deadline.is_none_or(|d| d.saturating_duration_since(now) > Duration::from_millis(500)),
        "the fallback's pace once the cast stopped: {deadline:?}"
    );
}

/// G1c-rt-a-1 (L2): a cast counts its window as captured until the cast is dropped, and the
/// window is paced again only after that: a frame callback that waited for a hidden window's
/// cast clock goes to the fallback when the cast stops (armed a second after the start, its
/// tick answering it), though the client asks nothing more.
#[test]
fn a_wait_for_a_stopped_casts_clock_goes_to_the_fallback() {
    let t0 = MonotonicClock.now();
    let _pin = Pin::at(t0);
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel) = mapped(&mut fixture);
    let window = (fixture.state().windows().iter())
        .map(|(id, _)| id)
        .next()
        .unwrap();
    let id = published_window(&fixture);
    let (_streams, _stream) = window_cast(&mut fixture, id);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetHidden(window, true)));
    fixture.settle(&mut [&mut app]).unwrap();
    let before = app.frames_done(toplevel);
    for _ in 0..2 {
        app.request_frame(toplevel).unwrap();
        fixture.settle(&mut [&mut app]).unwrap();
    }
    assert_eq!(
        app.frames_done(toplevel) - before,
        1,
        "the cast's clock answered the first at once; the second waits"
    );
    let done = app.frames_done(toplevel);

    fixture.state_mut().stop_cast(CastId::from_raw(7));
    fixture.settle(&mut [&mut app]).unwrap();
    let deadline = fixture.state().frame_callbacks_deadline();
    if let Some(deadline) = deadline {
        fixture.state_mut().frame_callbacks_due(deadline);
        fixture.settle(&mut [&mut app]).unwrap();
    }
    assert_eq!(
        (deadline, app.frames_done(toplevel) - done),
        (t0.checked_add(Duration::from_secs(1)), 1),
        "the fallback's deadline, and the callbacks its tick answered"
    );
}

/// CP-M3-2 F2-6: a window that goes ends its cast, and the face hears of it (its session
/// closes).
#[test]
fn a_window_cast_ends_when_its_window_goes() {
    let mut fixture = Fixture::new().unwrap();
    let (handle, notices) = MutterHandle::recording();
    fixture.state_mut().link_portal(handle);
    let (mut app, toplevel) = mapped(&mut fixture);
    let id = published_window(&fixture);
    let (_streams, stream) = window_cast(&mut fixture, id);
    app.unmap(toplevel).unwrap();
    fixture.settle(&mut [&mut app]).unwrap();
    fixture.state_mut().refresh_published();
    assert!(stream.dropped());
    assert_eq!(notices.casts_closed(), [CastId::from_raw(7)]);
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 0);
}

/// CP-M3-2 F2-6: a window that changes size is offered at its new size once it kept it for
/// a while; the frames go on at the new size once the consumer took it.
#[test]
fn a_window_cast_follows_the_windows_size() {
    let mut fixture = Fixture::new().unwrap();
    let (mut app, toplevel) = mapped(&mut fixture);
    let id = published_window(&fixture);
    let (_streams, stream) = window_cast(&mut fixture, id);
    let mut drawer = FakeCaptureDrawer::new();
    assert_eq!(offscreen_frame(&mut fixture, &mut drawer, true), 1);
    consume(&mut fixture, &stream);

    app.attach_shm(
        toplevel,
        ShmContents::SizedPattern {
            width: 100,
            height: 60,
        },
    )
    .unwrap();
    fixture.settle(&mut [&mut app]).unwrap();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().len(), 1, "not at once");
    thread::sleep(koke_pipewire::QUIET + Duration::from_millis(5));
    fixture.state_mut().capture_deadline_passed();
    let offers = stream.offers();
    assert_eq!(offers.len(), 2);
    assert_eq!((offers[1].width, offers[1].height), (100, 60));

    stream.remove_buffers();
    stream.negotiate(
        VideoFormat {
            width: 100,
            height: 60,
            ..FORMAT
        },
        4,
    );
    fixture.state_mut().dispatch_casts();
    next_deadline();
    assert_eq!(offscreen_frame(&mut fixture, &mut drawer, true), 1);
    let queued = stream.take_queued();
    assert_eq!(
        queued.last().map(|f| f.meta.damage.clone()),
        Some(vec![(0, 0, 100, 60)])
    );
}

/// CP-M3-2 F2-6: a session that records a monitor and a window starts both casts (one that
/// failed would close the whole session).
#[test]
fn a_monitor_and_a_window_cast_both_start() {
    let mut fixture = Fixture::new().unwrap();
    let (_app, _toplevel) = mapped(&mut fixture);
    let id = published_window(&fixture);
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let mut replies = Vec::new();
    for (n, source) in [(7, monitor("fixture-1")), (8, CastSource::Window { id })] {
        let (answer, reply) = Reply::channel();
        fixture.state_mut().start_cast(request(n, source), answer);
        replies.push(reply);
    }
    let opened = streams.opened();
    assert_eq!(opened.len(), 2, "two streams");
    for (stream, node) in opened.iter().zip([42, 43]) {
        stream.ready(node);
    }
    fixture.state_mut().dispatch_casts();
    for (reply, node) in replies.into_iter().zip([42, 43]) {
        assert_eq!(reply.wait_blocking(LONG), Ok(CastStarted { node }));
    }
    assert_eq!(fixture.census().count(SCREENCAST_CASTS), 2);
}

/// S10's s10-portal (m5b-plan 7.4; J-3190): a cast's stop line counts the frames it queued
/// and those its pacing missed or delivered late (`frames`, `missed`, `late`). As kokewm's log
/// format writes it, a cast of three frames, one of them missed for want of a free buffer,
/// logs the line of the shared fixture `tests/fixtures/s10-log.txt` (its time and its late
/// frames only by their shape), which the e2e's `tty_report::names` reads as S10's report reads kokewm.log.
#[test]
fn a_casts_stop_counts_its_frames_as_the_pinned_line() {
    use crate::testkit::log_capture::written;

    const PINNED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/s10-log.txt"
    ));
    // The fixture is made inside: spans of another subscriber are not this one's.
    let ((), text) = written(|| {
        let mut fixture = Fixture::new().unwrap();
        let mut drawer = FakeCaptureDrawer::new();
        let (_streams, stream) = streaming(&mut fixture, 2);
        for i in 0..2 {
            assert_eq!(frame(&mut fixture, &mut drawer, i > 0, true), 1);
            next_deadline();
        }
        assert_eq!(frame(&mut fixture, &mut drawer, true, true), 0, "no buffer");
        consume(&mut fixture, &stream);
        assert_eq!(frame(&mut fixture, &mut drawer, false, true), 1);
        fixture.state_mut().stop_cast(CastId::from_raw(7));
    });

    // A line's time and its late frames (a millisecond's pacing makes some) by their shape.
    let shape = |line: &str| {
        let (time, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest: Vec<&str> = rest
            .split(' ')
            .map(|word| {
                if word.starts_with("late=") {
                    "late=N"
                } else {
                    word
                }
            })
            .collect();
        (
            time.replace(|c: char| c.is_ascii_digit(), "0"),
            rest.join(" "),
        )
    };
    let here = |line: &&str| line.contains(" a screen cast stopped");
    assert_eq!(
        text.lines().filter(here).map(shape).collect::<Vec<_>>(),
        PINNED.lines().filter(here).map(shape).collect::<Vec<_>>(),
        "written:\n{text}"
    );
}

/// S10's s10-portal (m5b-plan 7.4, "道の切り替えの数"): a cast of an HDR output counts the
/// switches of its frames' path between M3's clip and the tone map (`tone_switches` on its
/// stop line): an SDR frame, then two while an HDR window shows, is one switch.
#[test]
fn a_casts_stop_counts_its_switches_between_the_clip_and_the_tone_map() {
    use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
        Primaries, TransferFunction,
    };

    use crate::testkit::client::ParamsRequest;
    use crate::testkit::log_capture::written;

    let ((), text) = written(|| {
        let mut fixture = Fixture::new().unwrap();
        let mut drawer = FakeCaptureDrawer::new();
        drawer.set_hdr(true);
        let (_streams, stream) = streaming(&mut fixture, 2);
        assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1, "clipped");
        consume(&mut fixture, &stream);

        let mut client = fixture.connect().unwrap();
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Zero, |_, _| Ok(()))
            .unwrap();
        let manager = client.bind_color_manager(2).unwrap();
        fixture.roundtrip(&mut client).unwrap();
        let surface = client.get_color_surface(manager, toplevel).unwrap();
        let creator = client.create_params(manager).unwrap();
        for request in [
            ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
            ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
        ] {
            client.params(creator, request).unwrap();
        }
        let description = client.create_from_params(creator).unwrap();
        fixture.roundtrip(&mut client).unwrap();
        client
            .set_surface_description(surface, description, 0)
            .unwrap();
        client.commit(toplevel).unwrap();
        fixture.roundtrip(&mut client).unwrap();

        for _ in 0..2 {
            next_deadline();
            assert_eq!(
                frame(&mut fixture, &mut drawer, true, true),
                1,
                "tone mapped"
            );
            consume(&mut fixture, &stream);
        }
        fixture.state_mut().stop_cast(CastId::from_raw(7));
    });

    let stopped: Vec<&str> = text
        .lines()
        .filter(|line| line.contains(" a screen cast stopped"))
        .collect();
    assert_eq!(stopped.len(), 1, "{text}");
    assert!(
        stopped[0].contains(" frames=3 ") && stopped[0].contains(" tone_switches=1 "),
        "{text}"
    );
}
