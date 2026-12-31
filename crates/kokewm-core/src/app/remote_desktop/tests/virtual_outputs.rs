// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a session's absolute motions go among the virtual outputs (ADR-042, ADR-051): to the
//! one it shares itself, which its program sees anyway; nowhere on the others.

use koke_geom::{GlobalLogical, Rect};
use koke_pipewire::{Memory, VideoFormat, XRGB8888};

use super::*;
use crate::app::portal::recorded;
use crate::app::virtual_outputs::mode;
use crate::input::OutputId;
use crate::testkit::fake_cast_stream::FakeStream;
use crate::wm::Desk as Belonging;
use crate::wm::interactive::Interaction;

const FORMAT: VideoFormat = VideoFormat {
    fourcc: XRGB8888,
    width: 800,
    height: 600,
    max_fps: (60, 1),
    memory: Memory::Memfd,
};

fn come(desk: &mut Desk) -> OutputId {
    let mode = mode(1280, 720, 60).expect("a mode");
    let state = desk.fixture.state_mut();
    state.want_virtual_output(mode).expect("room");
    let ids = desk.fixture.follow_virtual_outputs();
    *ids.last().expect("an output")
}

fn area(desk: &Desk, id: OutputId) -> Rect<f64, GlobalLogical> {
    let frame = desk.fixture.state().output_frame(id).expect("an output");
    frame.logical_rect().to_f64()
}

/// The cast `id` of `source` on a fake stream.
fn cast(desk: &mut Desk, id: u64, source: CastSource) -> FakeStream {
    let streams = FakeCastStreams::default();
    let state = desk.fixture.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    let (answer, _reply) = Reply::channel();
    let request = CastRequest {
        id: CastId::from_raw(id),
        source,
        cursor: CursorMode::Hidden,
    };
    state.start_cast(request, answer);
    streams.opened()[0].clone()
}

/// The source the face records of output `id`.
fn chosen(desk: &Desk, id: OutputId) -> CastSource {
    let outputs = &desk.fixture.state().outputs;
    let entry = outputs.get(id).expect("an output");
    recorded(outputs, &entry.output.name())
}

/// The outputs the client of `ei` is offered, by their names.
fn offered(ei: &Ei) -> Vec<String> {
    let device = ei.client.device(DeviceCapability::PointerAbsolute);
    let regions = device.expect("a device").regions().iter();
    let mut names: Vec<_> = regions
        .map(|region| region.mapping_id.clone().expect("its output"))
        .collect();
    names.sort();
    names
}

/// The client of `ei` points at `at` of the desktop; returns where the pointer is.
fn point_at(
    desk: &mut Desk,
    ei: &mut Ei,
    at: Point<f64, GlobalLogical>,
) -> Point<f64, GlobalLogical> {
    ei.client.start(DeviceCapability::PointerAbsolute);
    ei.client.motion_absolute(at.x() as f32, at.y() as f32);
    desk.pump(ei);
    desk.fixture.state().pointer_location()
}

fn inside(area: Rect<f64, GlobalLogical>) -> Point<f64, GlobalLogical> {
    Point::new(area.left() + 20.0, area.top() + 30.0)
}

#[test]
fn a_session_points_at_no_virtual_output_it_does_not_share() {
    let mut desk = Desk::new();
    let made = come(&mut desk);
    desk.start(1);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    assert_eq!(offered(&ei), ["fixture-1"]);
    let there = inside(area(&desk, made));
    let stays = desk.fixture.state().pointer_location();
    assert_eq!(point_at(&mut desk, &mut ei, there), stays);
}

/// The session that shares one points at it, another does not; and nor does the first once
/// its share ended, whatever its client was told of the outputs last.
#[test]
fn a_session_points_at_the_virtual_output_it_shares() {
    let mut desk = Desk::new();
    let made = come(&mut desk);
    let source = chosen(&desk, made);
    let _stream = cast(&mut desk, 7, source);
    desk.start_sharing(1, vec![CastId::from_raw(7)]);
    desk.start(2);
    let mut other = desk.connect(2, DeviceKinds::ALL);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    assert_eq!(offered(&ei), ["VIRTUAL-1", "fixture-1"]);
    assert_eq!(offered(&other), ["fixture-1"]);
    let there = inside(area(&desk, made));
    let stays = desk.fixture.state().pointer_location();
    assert_eq!(point_at(&mut desk, &mut other, there), stays);
    assert_eq!(point_at(&mut desk, &mut ei, there), there);

    let back = Point::new(40.0, 50.0);
    assert_eq!(point_at(&mut desk, &mut ei, back), back);
    ei.client
        .motion_absolute(there.x() as f32, there.y() as f32);
    ei.client.pump();
    let state = desk.fixture.state_mut();
    state.stop_cast(CastId::from_raw(7));
    state.dispatch_ei(ei.id);
    assert_eq!(state.pointer_location(), back, "it shares it no more");
    desk.pump(&mut ei);
    assert_eq!(offered(&ei), ["fixture-1"]);
}

/// An output made for the session's cast is there for its client from when it is, while it
/// changes to another size too.
#[test]
fn a_session_points_at_the_monitor_made_for_it() {
    let mut desk = Desk::new();
    desk.fixture.state_mut().allow_virtual_monitors(true);
    let stream = cast(&mut desk, 7, CastSource::Virtual);
    desk.start_sharing(1, vec![CastId::from_raw(7)]);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    assert_eq!(offered(&ei), ["fixture-1"]);
    stream.ready(42);
    stream.negotiate(FORMAT, 4);
    desk.fixture.state_mut().dispatch_casts();
    let made = desk.fixture.follow_virtual_outputs()[0];
    desk.pump(&mut ei);
    let there = inside(area(&desk, made));
    assert_eq!(point_at(&mut desk, &mut ei, there), there);

    let wider = VideoFormat {
        width: 1024,
        ..FORMAT
    };
    stream.lose_format();
    stream.remove_buffers();
    stream.negotiate(wider, 4);
    desk.fixture.state_mut().dispatch_casts();
    desk.pump(&mut ei);
    assert_eq!(offered(&ei), ["VIRTUAL-1", "fixture-1"], "as it changes");
    desk.fixture.follow_virtual_outputs();
    desk.pump(&mut ei);
    assert_eq!(offered(&ei), ["VIRTUAL-1", "fixture-1"]);
}

/// What is dragged stays among the outputs it is dragged on: a session would else take a
/// window of a monitor to the output it shares, which is the user's to do.
#[test]
fn a_session_drags_no_window_to_the_virtual_output_it_shares() {
    let mut desk = Desk::new();
    let made = come(&mut desk);
    let source = chosen(&desk, made);
    let _stream = cast(&mut desk, 7, source);
    desk.start_sharing(1, vec![CastId::from_raw(7)]);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    let button = |desk: &mut Desk, pressed| {
        let code = BTN_LEFT;
        desk.input(1, RemoteInput::Button { code, pressed });
    };
    button(&mut desk, true);
    let state = desk.fixture.state_mut();
    let window = state.windows().focus().expect("a window");
    assert!(state.begin_interactive(window, Interaction::Move, BTN_LEFT));

    let there = inside(area(&desk, made));
    let monitor = desk.fixture.output_id();
    let at = point_at(&mut desk, &mut ei, there);
    assert!(area(&desk, monitor).contains_point(at), "{at:?}");
    let by_cast = RemoteInput::MotionAbsolute {
        cast: CastId::from_raw(7),
        x: 20.0,
        y: 30.0,
    };
    desk.input(1, by_cast);
    let at = desk.fixture.state().pointer_location();
    assert!(area(&desk, monitor).contains_point(at), "{at:?}");
    button(&mut desk, false);
    let windows = desk.fixture.state().windows();
    assert_eq!(windows.desk(window), Belonging::Monitors);
    assert_eq!(windows.output_of(window), Some(monitor));
    assert_eq!(point_at(&mut desk, &mut ei, there), there, "let go");
}

/// Nor with a button down where nothing is dragged yet: the client of the window under it may
/// ask for that to be moved at any time, and it goes where the pointer is then.
#[test]
fn a_session_does_not_change_sides_with_a_button_down() {
    let mut desk = Desk::new();
    let made = come(&mut desk);
    let source = chosen(&desk, made);
    let _stream = cast(&mut desk, 7, source);
    desk.start_sharing(1, vec![CastId::from_raw(7)]);
    let mut ei = desk.connect(1, DeviceKinds::ALL);
    let button = |desk: &mut Desk, pressed| {
        let code = BTN_LEFT;
        desk.input(1, RemoteInput::Button { code, pressed });
    };
    let monitor = desk.fixture.output_id();
    let there = inside(area(&desk, made));
    button(&mut desk, true);
    let at = point_at(&mut desk, &mut ei, there);
    assert!(area(&desk, monitor).contains_point(at), "{at:?}");
    let state = desk.fixture.state_mut();
    let window = state.windows().focus().expect("a window");
    assert!(state.begin_interactive(window, Interaction::Move, BTN_LEFT));
    point_at(&mut desk, &mut ei, there);
    button(&mut desk, false);
    let windows = desk.fixture.state().windows();
    assert_eq!(windows.desk(window), Belonging::Monitors);

    assert_eq!(point_at(&mut desk, &mut ei, there), there, "let go");
    button(&mut desk, true);
    let at = point_at(&mut desk, &mut ei, Point::new(40.0, 50.0));
    assert!(area(&desk, made).contains_point(at), "nor back: {at:?}");
    button(&mut desk, false);
}

/// A window the session shares takes it to no virtual output that is another's.
#[test]
fn a_session_points_at_no_window_of_its_own_on_anothers_virtual_output() {
    let mut desk = Desk::new();
    let made = come(&mut desk);
    let state = desk.fixture.state_mut();
    let id = state.portal_windows()[0].id;
    let window = state.windows().focus().expect("a window");
    let _stream = cast(&mut desk, 7, CastSource::Window { id });
    desk.start_sharing(1, vec![CastId::from_raw(7)]);
    let point = |desk: &mut Desk| {
        let to = RemoteInput::MotionAbsolute {
            cast: CastId::from_raw(7),
            x: 5.0,
            y: 6.0,
        };
        desk.input(1, to);
        let state = desk.fixture.state();
        let shown = state.share_rect(window).expect("a rect");
        let at = state.pointer_location();
        at == Point::new(shown.left() + 5.0, shown.top() + 6.0)
    };
    assert!(point(&mut desk), "on a monitor");
    let state = desk.fixture.state_mut();
    let sent = state.send_window(window, None, Some("VIRTUAL-1"));
    sent.expect("sent");
    let before = desk.fixture.state().pointer_location();
    assert!(!point(&mut desk), "on the virtual output");
    let at = desk.fixture.state().pointer_location();
    assert_eq!(at, before);
    assert!(!area(&desk, made).contains_point(at));
}

/// A program that had the input says where the user comes back: on a monitor, which they see.
#[test]
fn the_user_comes_back_from_a_capture_on_a_monitor() {
    let mut desk = Desk::new();
    let made = come(&mut desk);
    let there = inside(area(&desk, made));
    desk.fixture.state_mut().warp_after_capture(there);
    let on = desk.fixture.state().pointer_monitor();
    assert_eq!(on, Some(desk.fixture.output_id()));
}
