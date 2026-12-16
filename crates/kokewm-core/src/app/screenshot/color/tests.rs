// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan X4, 3 の 40, 4.6, 4.9): the color pick against the headless fixture: the
//! magnifier read back around the pointer and following it across outputs of two scales, no
//! dim, the answer of the pixel clicked (its SDR codes over 255, through the capture engine's
//! readback, encoded as the output's captures), and how it ends: Escape and a right click
//! (also while the pixel is read), the device's loss while it is read, a readback the renderer
//! refuses, one it drops (it rides again), one whose output moved off its point (it rides no
//! more); no magnifier over the pixel clicked, wherever the pointer went after the click. And
//! the operation's `fail` (L0).

use std::time::Duration;

use koke_dbus::mutter::{PickError, PickId, PickKind, PickRequest, PickResult, Picked};
use koke_dbus::{Reply, ReplyError};
use koke_geom::{Framebuffer, OutputFrame, Point, Size};

use super::grid::SIDE;
use crate::app::screenshot::op::{Phase, ScreenshotOp};
use crate::elements::scene::ScanoutShape;
use crate::output::capture::{
    CaptureDest, CaptureEncode, CaptureOutcome, CaptureTone, HostFormat, HostImage,
};
use crate::testkit::client::{SeatEvent, TestClient};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, BTN_RIGHT, KEY_ESC};
use crate::testkit::log_capture::capture;

/// The solids of the magnifier: the mark's 8, the 81 cells, the frame's 4.
const MAGNIFIER: usize = 8 + SIDE * SIDE + 4;

/// A fixture of `outputs` (1, or 2: 1920x1200 at 1.5 and 1280x800 at 1 right of it) with a
/// client's window focused.
fn desk(outputs: usize) -> (Fixture, TestClient) {
    let mut fixture = if outputs == 1 {
        Fixture::new()
    } else {
        Fixture::two_outputs()
    }
    .expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();
    (fixture, client)
}

/// Asks for a color pick numbered `n`: its caller's reply.
fn begin(fixture: &mut Fixture, n: u64) -> Reply<PickResult> {
    let (answer, reply) = Reply::channel();
    fixture.state_mut().begin_pick(
        PickRequest {
            id: PickId::from_raw(n),
            kind: PickKind::Color,
        },
        answer,
    );
    reply
}

fn answered(reply: Reply<PickResult>) -> Result<PickResult, ReplyError> {
    reply.wait_blocking(Duration::ZERO)
}

/// The captures output `n` carries in its next frame, and that frame's shapes of the scanout
/// alone (the magnifier's: the scene has no overlay).
fn frame(fixture: &mut Fixture, n: usize) -> (Vec<CaptureEncode>, Vec<ScanoutShape>) {
    let id = fixture.output_ids()[n];
    let scene = fixture.state_mut().scene_for(id);
    assert!(scene.overlays.is_empty(), "the magnifier is in no capture");
    (
        scene.captures,
        scene.scanout_shapes.into_iter().map(|s| s.shape).collect(),
    )
}

/// Output `n`'s framebuffer as the fake reads it back: pixel (x, y) is (x, y, 77) in RGB,
/// each modulo 256.
fn painted(fixture: &Fixture, n: usize) -> HostImage {
    let size = fixture
        .state()
        .output_frame(fixture.output_ids()[n])
        .expect("the output")
        .mode_size();
    let (w, h) = (size.w() as usize, size.h() as usize);
    let mut bytes = vec![0; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let at = (y * w + x) * 4;
            bytes[at..at + 3].copy_from_slice(&[x as u8, y as u8, 77]);
        }
    }
    HostImage {
        size: Size::<i32, Framebuffer>::new(size.w(), size.h()).unwrap(),
        stride: w * 4,
        bytes,
    }
}

/// The color the fake's pixel (x, y) answers.
fn color_of(x: u32, y: u32) -> [f64; 3] {
    [x % 256, y % 256, 77].map(|c| f64::from(c) / 255.0)
}

/// Draws `carried` (output `n`'s one readback) on `drawer`, which shows `painted`, and
/// completes it.
fn read_back(fixture: &mut Fixture, n: usize, carried: Vec<CaptureEncode>) {
    let [capture] = &carried[..] else {
        panic!("one readback of output {n}: {carried:?}");
    };
    assert!(
        matches!(
            capture.dest,
            CaptureDest::Host {
                format: HostFormat::Opaque,
                ..
            }
        ),
        "the pixels under the pointer are read back opaque"
    );
    assert!(capture.force && !capture.cursor);
    let mut drawer = FakeCaptureDrawer::new();
    drawer.paint(painted(fixture, n));
    assert_eq!(drawer.draw(carried), 1);
    drawer.complete();
    fixture.settle(&mut []).unwrap();
}

/// One square of the magnifier.
struct Square {
    rect: koke_geom::Rect<f64, koke_geom::GlobalLogical>,
    color: smithay::backend::renderer::Color32F,
}

fn solids(shapes: &[ScanoutShape]) -> Vec<Square> {
    shapes
        .iter()
        .map(|s| match *s {
            ScanoutShape::Fill {
                rect,
                radius: 0.0,
                color,
            } => Square { rect, color },
            other => panic!("a square: {other:?}"),
        })
        .collect()
}

/// The color the magnifier's center cell shows.
fn center_of(shapes: &[ScanoutShape]) -> [f32; 3] {
    let solids = solids(shapes);
    assert_eq!(solids.len(), MAGNIFIER, "the magnifier");
    let [r, g, b, _] = solids[8 + SIDE * (SIDE / 2) + SIDE / 2].color.components();
    [r, g, b]
}

fn as_f32(color: [f64; 3]) -> [f32; 3] {
    color.map(|c| c as f32)
}

/// m6-plan 4.6 (X4): while the color pick is active the output under the pointer is read
/// back (the whole output, forced, without the cursor) and the magnifier shows the pixels
/// around the pointer, on its output alone, dimming nothing; once the pointer moves to the
/// other output (another scale), that one is read and shows it.
#[test]
fn the_magnifier_shows_the_pixels_around_the_pointer_and_follows_it() {
    let (mut fixture, _client) = desk(2);
    let reply = begin(&mut fixture, 1);
    assert!(fixture.state().screenshot_owns_input());
    fixture.pointer_at(100.4, 200.7);
    fixture.settle(&mut []).unwrap();
    let (carried, shapes) = frame(&mut fixture, 0);
    assert!(shapes.is_empty(), "nothing read yet, nothing dimmed");
    assert!(
        frame(&mut fixture, 1).0.is_empty(),
        "the other output is not read"
    );
    read_back(&mut fixture, 0, carried);
    let (carried, shapes) = frame(&mut fixture, 0);
    assert!(carried.is_empty(), "the pointer did not move");
    // 1.5 × (100.4, 200.7) is in physical pixel (150, 301).
    assert_eq!(center_of(&shapes), as_f32(color_of(150, 301)));
    assert!(
        solids(&shapes).iter().all(|s| s.color.a() == 1.0),
        "opaque: nothing dims"
    );
    assert!(
        frame(&mut fixture, 1).1.is_empty(),
        "not where the pointer is not"
    );

    fixture.pointer_at(1280.0 + 40.5, 30.5);
    fixture.settle(&mut []).unwrap();
    assert!(
        frame(&mut fixture, 0).1.is_empty(),
        "the pointer left output 0"
    );
    let (carried, _) = frame(&mut fixture, 1);
    read_back(&mut fixture, 1, carried);
    assert_eq!(
        center_of(&frame(&mut fixture, 1).1),
        as_f32(color_of(40, 30))
    );
    assert!(
        matches!(answered(reply), Err(ReplyError::TimedOut(_))),
        "nothing picked yet"
    );
}

/// m6-plan 4.6 (the cover in no capture, as X3's cover since J-4699): the magnifier is drawn
/// on the output's scanout alone: none of it is an overlay of the scene (which the output's
/// captures, and the magnifier's own next readback, encode), and the scanout's shapes are the
/// magnifier's alone (no dim, no frame of a window).
#[test]
fn the_magnifier_is_on_the_scanout_alone() {
    let (mut fixture, _client) = desk(1);
    let _reply = begin(&mut fixture, 1);
    fixture.pointer_at(100.4, 200.7);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 0);
    read_back(&mut fixture, 0, carried);
    let id = fixture.output_ids()[0];
    let scene = fixture.state_mut().scene_for(id);
    assert!(
        scene.overlays.is_empty(),
        "no piece of the magnifier is in the scene: {:?}",
        scene.overlays.len()
    );
    let fills: Vec<_> = scene
        .scanout_shapes
        .iter()
        .filter_map(|s| match s.shape {
            crate::elements::scene::ScanoutShape::Fill { color, .. } => Some(color),
            _ => None,
        })
        .collect();
    assert_eq!(
        (fills.len(), scene.scanout_shapes.len()),
        (MAGNIFIER, MAGNIFIER),
        "the scanout shows the magnifier's squares alone"
    );
    assert!(fills.iter().all(|c| c.a() == 1.0), "opaque: nothing dims");
}

/// m6-plan 3 の 40: a left click picks the pixel under the pointer: it reaches no window, the
/// output is read back once more, encoded as the output's captures (an SDR output's: the
/// clip), and the pixel's SDR codes over 255 are the answer, though the pointer moved on;
/// the input is the clients' again and the magnifier is gone.
#[test]
fn a_click_answers_the_color_of_the_pixel_under_the_pointer() {
    let (mut fixture, mut client) = desk(2);
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(100.4, 200.7);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.pointer_at(300.0, 300.0);
    fixture.settle(&mut []).unwrap();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        !client
            .take_seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "the click reached no window"
    );
    assert!(fixture.state().screenshot_owns_input(), "until it is read");
    let (carried, _) = frame(&mut fixture, 0);
    assert_eq!(carried.len(), 1, "the chosen pixel's readback");
    assert_eq!(carried[0].tone, CaptureTone::Clip);
    read_back(&mut fixture, 0, carried);
    assert_eq!(answered(reply), Ok(Ok(Picked::Color(color_of(150, 301)))));
    assert!(!fixture.state().screenshot_owns_input());
    let (carried, shapes) = frame(&mut fixture, 0);
    assert!(carried.is_empty() && shapes.is_empty(), "the pick is over");
    let next = begin(&mut fixture, 2);
    assert!(fixture.state().screenshot_owns_input(), "not busy");
    drop(next);
}

/// The frame the chosen pixel's readback rides shows no magnifier over the pixel clicked,
/// though the pointer moved on before it was drawn (up and left of it, where the magnifier
/// next to the pointer would cover it): the magnifier is gone from the click on.
#[test]
fn the_chosen_pixels_frame_shows_no_magnifier_over_it() {
    let (mut fixture, _client) = desk(1);
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(400.5, 300.5);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 0);
    read_back(&mut fixture, 0, carried);
    assert_eq!(
        solids(&frame(&mut fixture, 0).1).len(),
        MAGNIFIER,
        "the magnifier shows"
    );
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.pointer_at(360.0, 260.0);
    fixture.settle(&mut []).unwrap();
    let (carried, shapes) = frame(&mut fixture, 0);
    assert_eq!(carried.len(), 1, "the chosen pixel's readback");
    let clicked = Point::new(400.5, 300.5);
    assert!(
        solids(&shapes)
            .iter()
            .all(|s| !s.rect.contains_point(clicked)),
        "the magnifier is drawn over the pixel clicked"
    );
    read_back(&mut fixture, 0, carried);
    assert_eq!(answered(reply), Ok(Ok(Picked::Color(color_of(400, 300)))));
}

/// m6-plan 4.6: Escape and a right click cancel the color pick (`PickColor`'s error), also
/// while the chosen pixel is read: what is read then answers nothing more.
#[test]
fn escape_and_a_right_click_cancel_also_while_the_pixel_is_read() {
    let (mut fixture, _client) = desk(1);
    let reply = begin(&mut fixture, 1);
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));

    let reply = begin(&mut fixture, 2);
    fixture.pointer_at(10.5, 10.5);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 0);
    fixture.button(BTN_RIGHT, true);
    fixture.button(BTN_RIGHT, false);
    assert!(!fixture.state().screenshot_owns_input());
    read_back(&mut fixture, 0, carried);
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
    assert!(frame(&mut fixture, 0).0.is_empty(), "nothing more is read");
}

/// m6-plan 4.9: the device's loss while the chosen pixel is read ends the pick once, with
/// `PickColor`'s error; the old device's completion is dropped.
#[test]
fn the_loss_while_the_pixel_is_read_ends_the_pick_once() {
    let (mut fixture, _client) = desk(1);
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(10.5, 10.5);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 0);
    let mut drawer = FakeCaptureDrawer::new();
    drawer.paint(painted(&fixture, 0));
    assert_eq!(drawer.draw(carried), 1);
    fixture.settle(&mut []).unwrap();
    fixture.state_mut().capture_device_lost();
    assert!(!fixture.state().screenshot_owns_input());
    drawer.complete();
    fixture.settle(&mut []).unwrap();
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
    assert!(frame(&mut fixture, 0).0.is_empty(), "nothing rides again");
}

/// m6-plan 4.9 (the wave 4b audit): the device's loss lets go at once of what the color
/// pick's readback drew on the lost device: the magnifier's answered and not yet taken, the
/// magnifier's taken and waiting for its GPU work, and the chosen pixel's, so that nothing
/// keeps the lost device alive through the rebuild (a real one would fail it with
/// `OldDeviceRetained`).
#[test]
fn the_loss_lets_go_at_once_of_what_the_readback_drew() {
    for (clicked, taken) in [(false, false), (false, true), (true, true)] {
        let what = format!("clicked {clicked}, taken {taken}");
        let (mut fixture, _client) = desk(1);
        let reply = begin(&mut fixture, 1);
        fixture.pointer_at(10.5, 10.5);
        if clicked {
            fixture.button(BTN_LEFT, true);
            fixture.button(BTN_LEFT, false);
        }
        fixture.settle(&mut []).unwrap();
        let (carried, _) = frame(&mut fixture, 0);
        let mut drawer = FakeCaptureDrawer::new();
        drawer.paint(painted(&fixture, 0));
        assert_eq!(drawer.draw(carried), 1, "{what}");
        if taken {
            fixture.settle(&mut []).unwrap();
        }
        assert_eq!(drawer.held(), 1, "{what}: the readback holds its device");
        fixture.state_mut().capture_device_lost();
        assert_eq!(drawer.held(), 0, "{what}: nothing holds the lost device");
        fixture.settle(&mut []).unwrap();
        assert_eq!(
            answered(reply),
            Ok(Err(PickError::Cancelled)),
            "{what}: the pick ends"
        );
    }
}

/// An output that goes while the magnifier's readback of it is under way, another output
/// left, does not end the color pick (`super::pick`: only the area's output or the last one
/// ends a pick): the magnifier reads at the pointer again.
#[test]
fn an_outputs_going_while_the_magnifier_reads_it_leaves_the_pick_open() {
    let (mut fixture, _client) = desk(2);
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(1280.0 + 40.5, 30.5);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 1);
    assert_eq!(carried.len(), 1, "the magnifier's readback");
    let second = fixture.output_ids()[1];
    fixture.remove_output(second);
    fixture.settle(&mut []).unwrap();
    drop(carried);
    fixture.settle(&mut []).unwrap();
    assert!(fixture.state().screenshot_owns_input(), "the pick goes on");
    fixture.pointer_at(100.5, 200.5);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 0);
    assert_eq!(carried.len(), 1, "the magnifier reads at the pointer");
    read_back(&mut fixture, 0, carried);
    assert!(fixture.state().screenshot_owns_input(), "the pick goes on");
    assert!(
        matches!(answered(reply), Err(ReplyError::TimedOut(_))),
        "nothing answered"
    );
}

/// A readback the renderer refuses fails the pick (`PickColor`'s error, not a cancel); one it
/// drops (a frame that failed) rides the next frame again.
#[test]
fn a_refused_readback_fails_the_pick_and_a_dropped_one_rides_again() {
    let (mut fixture, _client) = desk(1);
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(10.5, 10.5);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 0);
    drop(carried);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 0);
    let [capture] = &carried[..] else {
        panic!("it rides again: {carried:?}");
    };
    capture.ticket.clone().fulfil(CaptureOutcome::Refused);
    fixture.settle(&mut []).unwrap();
    assert!(
        matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
        "failed"
    );
    assert!(!fixture.state().screenshot_owns_input());
}

/// Moves output `n` so that its top-left corner is at (`x`, `y`) on the desktop.
fn move_output(fixture: &mut Fixture, n: usize, (x, y): (i32, i32)) {
    let id = fixture.output_ids()[n];
    let old = fixture.state().output_frame(id).expect("the output");
    let moved = OutputFrame::new(
        Point::new(x, y),
        old.mode_size(),
        old.scale(),
        old.transform(),
    )
    .expect("a frame");
    fixture.state_mut().output_changed(id, moved);
}

/// Reads back what each output carries, `rounds` times: whether one still carried a
/// readback in the last round.
fn read_back_rounds(fixture: &mut Fixture, rounds: usize) -> bool {
    let mut carried_any = false;
    for _ in 0..rounds {
        carried_any = false;
        for n in 0..fixture.output_ids().len() {
            let (carried, _) = frame(fixture, n);
            if !carried.is_empty() {
                carried_any = true;
                read_back(fixture, n, carried);
            }
        }
    }
    carried_any
}

/// A readback dropped after its output moved off the point it reads does not ride for ever:
/// the chosen pixel's fails the pick (the pixel clicked is no longer the output's).
#[test]
fn a_chosen_pixel_whose_output_moved_off_it_fails_the_pick() {
    let (mut fixture, _client) = desk(2);
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(1280.0 + 40.5, 30.5);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut []).unwrap();
    // It rides, then its output moves (one that moved first rides nothing: J-5080).
    let (carried, _) = frame(&mut fixture, 1);
    assert_eq!(carried.len(), 1, "the chosen pixel's readback");
    move_output(&mut fixture, 1, (1280, 800));
    drop(carried);
    fixture.settle(&mut []).unwrap();
    assert!(!read_back_rounds(&mut fixture, 3), "it rides no more");
    assert!(
        matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
        "failed"
    );
    assert!(!fixture.state().screenshot_owns_input());
}

/// The magnifier's readback dropped after its output moved off the point it reads does not
/// ride for ever: the magnifier reads at the pointer again.
#[test]
fn a_magnifier_readback_whose_output_moved_off_it_rides_no_more() {
    let (mut fixture, _client) = desk(2);
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(1280.0 + 40.5, 30.5);
    fixture.settle(&mut []).unwrap();
    // It rides, then its output moves (one that moved first rides nothing: J-5080).
    let (carried, _) = frame(&mut fixture, 1);
    assert_eq!(carried.len(), 1, "the magnifier's readback");
    move_output(&mut fixture, 1, (1280, 800));
    drop(carried);
    fixture.settle(&mut []).unwrap();
    assert!(!read_back_rounds(&mut fixture, 3), "it rides no more");
    assert!(fixture.state().screenshot_owns_input(), "the pick goes on");
    assert!(
        matches!(answered(reply), Err(ReplyError::TimedOut(_))),
        "nothing picked"
    );
}

/// L0: the operation's `fail` answers the error once while it is active, and the operation is
/// done at the next settle; not before it is active, nor after it was answered.
#[test]
fn fail_answers_once_while_active() {
    let (answer, reply) = Reply::channel();
    let mut op = ScreenshotOp::new(
        PickRequest {
            id: PickId::from_raw(1),
            kind: PickKind::Color,
        },
        answer,
    );
    assert!(!op.fail("waiting"), "not before it is active");
    assert!(op.opened());
    assert!(op.fail("unreadable"));
    assert!(!op.fail("again"), "answered once");
    assert!(!op.pick(Picked::Color([0.0; 3])), "answered once");
    assert_eq!(op.settle(), Some(Phase::Active));
    assert_eq!(op.phase(), Phase::Done);
    assert_eq!(
        reply.wait_blocking(Duration::ZERO),
        Ok(Err(PickError::Failed("unreadable".into())))
    );
}

/// J-4726: the readbacks of one color pick (the magnifier's as the pointer moves, and the
/// chosen pixel's) are encoded into one image of the compositor's, its key the pick's, not a
/// new image each time the pointer moved; the pick's end lets the key go (the renderer's
/// next sweep drops the image).
#[test]
fn the_readbacks_of_a_pick_share_one_image_let_go_with_it() {
    let (mut fixture, _client) = desk(2);
    let reply = begin(&mut fixture, 1);
    let key_of = |carried: &[CaptureEncode]| match carried {
        [
            CaptureEncode {
                dest: CaptureDest::Host { image, .. },
                ..
            },
        ] => image.downgrade(),
        other => panic!("one readback: {other:?}"),
    };
    let mut keys = Vec::new();
    for (x, y) in [(100.4, 200.7), (300.0, 20.0)] {
        fixture.pointer_at(x, y);
        fixture.settle(&mut []).unwrap();
        let (carried, _) = frame(&mut fixture, 0);
        keys.push(key_of(&carried));
        read_back(&mut fixture, 0, carried);
    }
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(&mut fixture, 0);
    keys.push(key_of(&carried));
    read_back(&mut fixture, 0, carried);
    assert_eq!(answered(reply), Ok(Ok(Picked::Color(color_of(450, 30)))));
    assert!(
        keys.windows(2).all(|pair| pair[0].ptr_eq(&pair[1])),
        "one image for the pick's readbacks"
    );
    assert!(
        keys[0].upgrade().is_none(),
        "the pick's end let its image's key go"
    );
}

/// Clicks the pixel under (`x`, `y`) of the active color pick and lets the loop ask for its
/// readback: what output `n` carries for it in its next frame (rode).
fn choose(fixture: &mut Fixture, n: usize, (x, y): (f64, f64)) -> Vec<CaptureEncode> {
    fixture.pointer_at(x, y);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = frame(fixture, n);
    assert_eq!(carried.len(), 1, "the chosen pixel's readback");
    carried
}

/// Output 1 of `fixture` shows HDR10 from now on (as the TTY's head tells it once its first
/// frame in HDR was shown).
fn present_hdr(fixture: &mut Fixture, n: usize) {
    use koke_color::{DisplayLuminance, Nits, OutputColor, Primaries};
    let nits = |v| Nits::new(v).unwrap();
    let hdr = OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(800.0),
            min: nits(0.1),
        },
    };
    let id = fixture.output_ids()[n];
    fixture.state_mut().output_color_presented(
        id,
        crate::app::color::outputs::output_description(&hdr, Primaries::BT2020),
    );
}

/// m6-s11 2.1 (s11-screenshot, PickColor on DP-2 in HDR answers the SDR value): once a color
/// is the pick's answer, kokeWM's INFO `a color is picked` tells the pick's id, the output
/// read back (its connector's name), whether that output showed HDR when its pixels were read
/// back, and the color answered; nothing of it while the pixel is read.
#[test]
fn the_color_answered_is_logged_with_its_output_and_its_hdr_state() {
    const PICKED: &str = "a color is picked";
    for hdr in [false, true] {
        let (mut fixture, _client) = desk(2);
        if hdr {
            present_hdr(&mut fixture, 1);
        }
        let reply = begin(&mut fixture, 3);
        let (carried, chosen) = capture(|| choose(&mut fixture, 1, (1280.0 + 40.5, 30.5)));
        assert!(chosen.lines(PICKED).is_empty(), "hdr {hdr}: not before");
        let ((), read) = capture(|| read_back(&mut fixture, 1, carried));
        let color = color_of(40, 30);
        assert_eq!(answered(reply), Ok(Ok(Picked::Color(color))), "hdr {hdr}");
        let [line] = &read.lines(PICKED)[..] else {
            panic!("hdr {hdr}: one line: {read:?}");
        };
        assert_eq!(line.level, tracing::Level::INFO);
        let hdr_text = hdr.to_string();
        let color_text = format!("{color:?}");
        for (field, value) in [
            ("id", "3"),
            ("output", "fixture-2"),
            ("hdr", hdr_text.as_str()),
            ("color", color_text.as_str()),
        ] {
            assert_eq!(
                line.field(field),
                Some(value),
                "hdr {hdr}, {field}: {line:?}"
            );
        }
        if hdr {
            // The HDR pick's line, as S11's report reads it.
            crate::testkit::pinned_log::assert_pinned(line, &[]);
        }
    }
}

/// CP-M6-4 I1-1: the chosen pixel's readback rode a frame of its output as it was, then the
/// output changed (its scale, its position or its transform; the same mode) before it was
/// read back: it is read again on the output as it is now, so that the pixel answered is the
/// one under the point now, not the one the old frame put there (at scale 2, (100, 100) is
/// (200, 200)).
#[test]
fn a_readback_whose_output_changed_after_it_rode_is_read_again() {
    use koke_geom::{Scale120, Transform};
    let at = (100.5, 100.5);
    for change in ["scale", "position", "transform"] {
        let (mut fixture, _client) = desk(1);
        let reply = begin(&mut fixture, 1);
        let carried = choose(&mut fixture, 0, at);
        let id = fixture.output_ids()[0];
        let old = fixture.state().output_frame(id).expect("the output");
        let (origin, scale, transform) = match change {
            "scale" => (
                old.origin(),
                Scale120::from_wire(240).unwrap(),
                old.transform(),
            ),
            "position" => (Point::new(30, 20), old.scale(), old.transform()),
            _ => (old.origin(), old.scale(), Transform::_180),
        };
        let now = OutputFrame::new(origin, old.mode_size(), scale, transform).expect("a frame");
        fixture.state_mut().output_changed(id, now);
        read_back(&mut fixture, 0, carried);
        let (again, _) = frame(&mut fixture, 0);
        assert_eq!(again.len(), 1, "{change}: it is read again");
        read_back(&mut fixture, 0, again);
        let expected = super::grid::Grid::read(&painted(&fixture, 0), &now, Point::new(at.0, at.1))
            .expect("the point is on the output")
            .color();
        assert_ne!(expected, color_of(100, 100), "{change}: another pixel now");
        assert_eq!(answered(reply), Ok(Ok(Picked::Color(expected))), "{change}");
    }
}

/// CP-M6-4 I1-2 (a): the color pick's readback holds its output's bytes of the 512 MiB the
/// shots under way hold (m6-plan 3 の 56): while the shots under way leave less than output
/// 0's readback (1920x1200, 9,216,000 bytes: 16 shots of the screen and 3 of output 1 leave
/// 4,390,912), the chosen pixel's readback on it fails the pick (`PickColor`'s error) and
/// nothing rides for it; once they ended, a pick reads it again.
#[test]
fn the_color_readback_holds_its_bytes_of_the_shots_budget() {
    use koke_dbus::mutter::{ShotArea, ShotKind, ShotName, ShotRequest};
    let (mut fixture, _client) = desk(2);
    let shoot = |fixture: &mut Fixture, kind| {
        let (answer, reply) = Reply::channel();
        fixture.state_mut().take_screenshot(
            ShotRequest {
                kind,
                include_cursor: false,
                name: ShotName::parse("Screenshot").expect("a name"),
            },
            answer,
        );
        reply
    };
    let mut shots: Vec<_> = (0..16)
        .map(|_| shoot(&mut fixture, ShotKind::Screen))
        .collect();
    let second = ShotKind::Area(ShotArea {
        x: 1280,
        y: 0,
        width: 1280,
        height: 800,
    });
    shots.extend((0..3).map(|_| shoot(&mut fixture, second)));
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(100.5, 100.5);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut []).unwrap();
    assert!(
        matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
        "past the shots' budget"
    );
    let (carried, _) = frame(&mut fixture, 0);
    assert_eq!(carried.len(), 16, "the screens' parts alone ride");

    drop(shots);
    fixture.settle(&mut []).unwrap();
    let reply = begin(&mut fixture, 2);
    let carried = choose(&mut fixture, 0, (100.4, 200.7));
    read_back(&mut fixture, 0, carried);
    assert_eq!(answered(reply), Ok(Ok(Picked::Color(color_of(150, 301)))));
}

/// CP-M6-4 I1-1 and I1-2 (a), at the ride: the chosen pixel's readback waits, and the loop
/// changes its output's mode before it draws in the same iteration (it follows the pick only
/// at its end). The readback rides no frame of the output as it is now (it holds the old
/// mode's bytes); the loop's look reads it again with the new mode's bytes, and the pixel
/// answered is the one under the point now.
#[test]
fn a_readback_rides_no_frame_of_an_output_changed_since_it_was_asked() {
    use crate::app::screenshot::limits::readback_bytes;
    let at = (100.5, 100.5);
    let (mut fixture, _client) = desk(1);
    let reply = begin(&mut fixture, 1);
    fixture.pointer_at(at.0, at.1);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut []).unwrap();
    let id = fixture.output_ids()[0];
    let old = fixture.state().output_frame(id).expect("the output");
    let grown = OutputFrame::new(
        old.origin(),
        Size::new(2560, 1600).unwrap(),
        old.scale(),
        old.transform(),
    )
    .expect("a frame");
    fixture.state_mut().output_changed(id, grown);
    let (carried, _) = frame(&mut fixture, 0);
    assert!(
        carried.is_empty(),
        "nothing rides the changed output's frame"
    );
    fixture.settle(&mut []).unwrap();
    assert_eq!(
        fixture.state().screenshots.in_flight.bytes(),
        readback_bytes(2560, 1600),
        "the new mode's bytes"
    );
    let (again, _) = frame(&mut fixture, 0);
    read_back(&mut fixture, 0, again);
    let expected = super::grid::Grid::read(&painted(&fixture, 0), &grown, Point::new(at.0, at.1))
        .expect("the point is on the output")
        .color();
    assert_eq!(answered(reply), Ok(Ok(Picked::Color(expected))));
}

/// The chosen pixel's readback, whose caller stops waiting while its GPU work completes (as
/// the D-Bus side drops the reply between the loop's look at the pick and its look at the
/// readback): its pixels are `image` once polled.
#[derive(Debug)]
struct CallerGoesAsItCompletes {
    reply: Option<Reply<PickResult>>,
    pixels: crate::output::capture::HostPixels,
    image: Option<HostImage>,
}

impl crate::output::capture::CaptureDelivery for CallerGoesAsItCompletes {
    fn poll(&mut self) -> std::task::Poll<Result<(), crate::output::capture::DeliveryError>> {
        drop(self.reply.take());
        if let Some(image) = self.image.take() {
            self.pixels.put(image);
        }
        std::task::Poll::Ready(Ok(()))
    }
}

/// CP-M6-R R1-3 (J-5068): a color read back for a caller that stopped waiting as it was read
/// is no answer: no INFO `a color is picked`; the pick is over all the same (the input is the
/// clients' again, the next pick is not busy).
#[test]
fn a_color_whose_caller_went_as_it_was_read_is_not_logged() {
    let (mut fixture, _client) = desk(1);
    let reply = begin(&mut fixture, 1);
    let carried = choose(&mut fixture, 0, (10.5, 10.5));
    let [readback] = &carried[..] else {
        panic!("one readback: {carried:?}");
    };
    let CaptureDest::Host { pixels, .. } = &readback.dest else {
        panic!("a readback into kokeWM's memory: {readback:?}");
    };
    readback.ticket.clone().fulfil(CaptureOutcome::Drawn(
        crate::output::capture::CaptureDrawn {
            scene: crate::capture::CaptureHistory::new().now(),
            damage: koke_render::EncodeDamage::Full,
            tone: None,
            delivery: Box::new(CallerGoesAsItCompletes {
                reply: Some(reply),
                pixels: pixels.clone(),
                image: Some(painted(&fixture, 0)),
            }),
        },
    ));
    let ((), read) = capture(|| fixture.settle(&mut []).unwrap());
    assert!(
        read.lines("a color is picked").is_empty(),
        "no answer, no line: {read:?}"
    );
    assert!(!fixture.state().screenshot_owns_input(), "the pick is over");
    let next = begin(&mut fixture, 2);
    assert!(fixture.state().screenshot_owns_input(), "not busy");
    drop(next);
}
