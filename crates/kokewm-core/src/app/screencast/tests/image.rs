// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (judgment-log 140, S4): `[capture] policy_cursor = "image"` on fake streams and the fake
//! capture drawer. A metadata cast's cursor image is the picture of the cursor of the policy's
//! that shows, at the cast's scale (one past the metadata's 384 pixels a side at the largest
//! lower scale it fits in), its frames never embedding it; the plain cursor's image again once
//! the policy's gives way or the value goes back to `theme`. A live cursor's animation asks for
//! the image again with no input (and asks for nothing under the default `theme`), a live
//! cursor declared anew keeps its picture until an output draws the new one, and a still
//! tree's picture at a window cast's own scale, which no output has, is rastered once.

use std::rc::Rc;
use std::time::Duration;

use koke_dbus::mutter::{CastSource, CursorMode};
use koke_geom::{Framebuffer, OutputFrame, Point, Scale120, Size, Transform};
use koke_pipewire::VideoFormat;
use koke_policy::contract::ui::{
    UiFill, UiLength, UiMotion, UiMotionValue, UiNode, UiNodeId, UiSegment, UiStyle, UiTrack,
    UiTrigger, UiVec2,
};
use koke_policy::contract::{
    CursorDecl, CursorLive, CursorLook, DeclareImage, Point as PolicyPoint,
};
use koke_render::EncodeDamage;
use koke_time::{Clock as _, MonoTime};

use super::{
    FORMAT, Told, consume, draw_offscreens, fake_cursor, mapped, monitor, placed, published_window,
    scale, size, start_of, told,
};
use crate::app::clock::MonotonicClock;
use crate::app::cursor::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use crate::app::cursor::look::Look;
use crate::app::policy::images::ImageKey;
use crate::config::PolicyCursorCapture;
use crate::elements::scene::CaptureContent;
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fake_cast_stream::FakeStream;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;

/// The first output of `Fixture::two_outputs`: 1920 × 1200 at 1.5.
const SCALED: VideoFormat = VideoFormat {
    width: 1920,
    height: 1200,
    ..FORMAT
};

/// The plain cursor's image at 1.5: the fake theme's 24 px image is 36 pixels.
const PLAIN: Option<(u32, u32, usize)> = Some((36, 36, 36 * 36 * 4));
/// The plain image's hotspot at 1.5 (the fake theme's at (size / 4, size / 3)).
const HOTSPOT: (i32, i32) = (9, 12);

/// A time `ms` from now (the fixture's clock is the monotonic one).
fn later(ms: u64) -> MonoTime {
    MonotonicClock
        .now()
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

/// The configuration's `[capture] policy_cursor` is `value` from now on, as a reload makes
/// it.
fn policy_cursor(fixture: &mut Fixture, value: PolicyCursorCapture) {
    let mut config = fixture.state().config().clone();
    config.capture.policy_cursor = value;
    fixture.state_mut().use_config(config);
}

/// The policy declares its cursor 1 everywhere, of `form`: an opaque blue image `side` pixels
/// a side at scale 1, its hotspot at `hotspot`.
fn declare(fixture: &mut Fixture, form: CursorForm, side: u32, hotspot: (f64, f64)) {
    let rgba = [0, 0, 255, 255].repeat((side * side) as usize);
    let image = DeclareImage {
        key: ImageKey::of(side, side, 120, &rgba).as_bytes().to_vec(),
        width: side,
        height: side,
        scale120: 120,
        rgba,
    };
    let key = ImageKey::from_wire(&image.key).expect("a key");
    fixture.state_mut().restore_policy_images([image]);
    fixture
        .state_mut()
        .declare_policy_cursor(CursorDeclaration {
            id: CursorId(1),
            look: Look::Image(key),
            hotspot: PolicyPoint {
                x: hotspot.0,
                y: hotspot.1,
            },
            scope: CursorScope::Everywhere,
            form,
            brightness: 1.0,
            live: None,
        })
        .expect("declared");
}

/// The policy declares its cursor 1 everywhere as the tree of `root`, of `form`, live (every
/// button pressing it) if `live`, its hotspot at (8, 8).
fn declare_tree(fixture: &mut Fixture, root: UiNode, form: CursorForm, live: bool) {
    let (root, _) = koke_policy::ui::check::cursor_tree(root, live).expect("the contract takes it");
    let decl = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: PolicyPoint { x: 8.0, y: 8.0 },
        scope: CursorScope::Everywhere,
        form,
        brightness: 1.0,
        live: live.then_some(CursorLive { buttons: 0 }),
    };
    let cursor = CursorDeclaration::of(CursorId(1), &decl).expect("a look");
    fixture
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
}

/// A 16 px red box.
fn red_box() -> UiNode {
    UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(16.0)),
            height: Some(UiLength::Px(16.0)),
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    }
}

/// The red box, its press scaling it to a half in 200 ms (a ripple's track).
fn ripple() -> UiNode {
    UiNode {
        motion: Some(UiMotion {
            tracks: vec![UiTrack {
                trigger: UiTrigger::Press,
                segments: vec![UiSegment {
                    delay_ms: 0,
                    duration_ms: 200,
                    value: UiMotionValue::Scale(UiVec2 { x: 0.5, y: 0.5 }),
                    curve: None,
                }],
                repeat: None,
            }],
        }),
        ..red_box()
    }
}

/// The policy forgets its cursor.
fn forget(fixture: &mut Fixture) {
    fixture.state_mut().forget_policy_cursor(CursorId(1));
}

/// The metadata cast 7 of the first output, placed and negotiated as `format` with four
/// memfds.
fn metadata_cast(fixture: &mut Fixture, format: VideoFormat) -> FakeStream {
    let (_streams, stream, reply) = start_of(fixture, monitor("fixture-1"), CursorMode::Metadata);
    placed(fixture, &stream, reply, format, 4);
    stream
}

/// The drawers of an output's frames and of the casts' offscreens (the cursor's image).
struct Drawers {
    output: FakeCaptureDrawer,
    images: FakeCaptureDrawer,
}

impl Drawers {
    fn new() -> Self {
        Self {
            output: FakeCaptureDrawer::new(),
            images: FakeCaptureDrawer::new(),
        }
    }
}

/// An offscreen's job: its size, its scale and what it shows.
type Job = (Size<i32, Framebuffer>, Scale120, &'static str);

/// One iteration of the first output, its frame for `t` (its scene changed) drawn by
/// `drawers.output` (it shows no cursor), the offscreens (the cursor's image) by
/// `drawers.images` (their pictures changed if `changed`), both completed, then the
/// iteration's end: the offscreens' jobs, and the cursor the one frame queued tells; the
/// consumer gives its buffers back and the next paced deadline passes.
fn frame(
    fixture: &mut Fixture,
    drawers: &mut Drawers,
    stream: &FakeStream,
    t: MonoTime,
    changed: bool,
) -> (Vec<Job>, Option<Told>) {
    let id = fixture.output_ids()[0];
    drawers.output.frame(EncodeDamage::Full);
    let captures = fixture.state_mut().scene_at(id, t).captures;
    assert!(
        captures.iter().all(|c| !c.cursor),
        "a frame shows no cursor"
    );
    drawers.output.draw(captures);
    let jobs = draw_offscreens(fixture, &mut drawers.images, changed);
    drawers.output.complete();
    drawers.images.complete();
    fixture.state_mut().refresh_published();
    let queued = stream.take_queued();
    consume(fixture, stream);
    std::thread::sleep(Duration::from_millis(2));
    assert_eq!(queued.len(), 1, "one frame: {queued:?}");
    (jobs, told(&queued[0]))
}

/// Judgment-log 140 (S4: D12, D13): under `image`, a metadata cast's cursor image is the
/// picture of the cursor of the policy's that shows, drawn on the cast's offscreen at the
/// cast's scale (a 16 px picture is 24 pixels at 1.5, its hotspot (8, 8) at (12, 12)), and its
/// frames never embed it; once the policy forgets it, the plain cursor's image is told again,
/// and so it is when the value goes back to `theme`.
#[test]
fn an_image_metadata_cast_tells_the_policys_picture() {
    let mut fixture = Fixture::two_outputs().unwrap();
    fake_cursor(&mut fixture, 24);
    fixture.pointer_at(100.0, 50.0);
    policy_cursor(&mut fixture, PolicyCursorCapture::Image);
    declare(&mut fixture, CursorForm::Replace, 16, (8.0, 8.0));
    let stream = metadata_cast(&mut fixture, SCALED);
    let mut drawers = Drawers::new();
    let picture = Some((24, 24, 24 * 24 * 4));

    let (jobs, cursor) = frame(&mut fixture, &mut drawers, &stream, later(0), true);
    assert_eq!(jobs, [(size(24, 24), scale(180), "policy cursor")]);
    assert_eq!(cursor, Some(((150, 75), (12, 12), picture)));

    // The pointer moves: the picture did not change; the frame tells where.
    fixture.pointer_at(200.0, 50.0);
    let (_, cursor) = frame(&mut fixture, &mut drawers, &stream, later(0), false);
    assert_eq!(cursor, Some(((300, 75), (12, 12), None)));

    // Forgotten: the plain cursor's image.
    forget(&mut fixture);
    let (jobs, cursor) = frame(&mut fixture, &mut drawers, &stream, later(0), true);
    assert_eq!(jobs, [], "the theme's own pixels");
    assert_eq!(cursor, Some(((300, 75), HOTSPOT, PLAIN)));

    // Declared again, then the value goes back to the theme: the plain cursor's image.
    declare(&mut fixture, CursorForm::Replace, 16, (8.0, 8.0));
    let (jobs, cursor) = frame(&mut fixture, &mut drawers, &stream, later(0), true);
    assert_eq!(jobs, [(size(24, 24), scale(180), "policy cursor")]);
    assert_eq!(cursor, Some(((300, 75), (12, 12), picture)));
    policy_cursor(&mut fixture, PolicyCursorCapture::Theme);
    let (jobs, cursor) = frame(&mut fixture, &mut drawers, &stream, later(0), true);
    assert_eq!(jobs, [], "the theme's own pixels");
    assert_eq!(cursor, Some(((300, 75), HOTSPOT, PLAIN)));
}

/// G2-1: an image asked for before `[capture] policy_cursor` changes is never told. The
/// policy's picture is drawn under `image` and its GPU work completes after the value went back
/// to `theme`: the next frame tells the plain cursor's image, asked for anew, not that picture.
#[test]
fn an_image_read_back_across_a_reload_of_policy_cursor_is_not_told() {
    let mut fixture = Fixture::two_outputs().unwrap();
    fake_cursor(&mut fixture, 24);
    fixture.pointer_at(100.0, 50.0);
    policy_cursor(&mut fixture, PolicyCursorCapture::Image);
    declare(&mut fixture, CursorForm::Replace, 16, (8.0, 8.0));
    let stream = metadata_cast(&mut fixture, SCALED);
    let mut drawers = Drawers::new();

    // The frame and the policy's picture are drawn; the picture's GPU work does not complete.
    let id = fixture.output_ids()[0];
    drawers.output.frame(EncodeDamage::Full);
    let captures = fixture.state_mut().scene_at(id, later(0)).captures;
    drawers.output.draw(captures);
    let jobs = draw_offscreens(&mut fixture, &mut drawers.images, true);
    assert_eq!(jobs, [(size(24, 24), scale(180), "policy cursor")]);
    drawers.output.complete();
    fixture.state_mut().refresh_published();
    let queued = stream.take_queued();
    assert_eq!(queued.len(), 1);
    assert!(
        told(&queued[0]).is_some_and(|(_, _, image)| image.is_none()),
        "no image read back yet: {:?}",
        told(&queued[0])
    );
    consume(&mut fixture, &stream);
    std::thread::sleep(Duration::from_millis(2));

    // Back to the theme; the picture's work completes with the next frame.
    policy_cursor(&mut fixture, PolicyCursorCapture::Theme);
    let (jobs, cursor) = frame(&mut fixture, &mut drawers, &stream, later(0), true);
    assert_eq!(cursor, Some(((150, 75), HOTSPOT, PLAIN)));
    assert_eq!(jobs, [], "the theme's own pixels");
}

/// Judgment-log 140 (S4: D15; the plan's P6): a live cursor's picture changes as it plays,
/// with no input. Under `image` each new picture an output draws asks the cast for its image
/// again (the captures' changes move), so the consumer follows the animation; under the
/// default `theme` the animation asks for nothing (the plain cursor's image did not change).
#[test]
fn a_live_cursors_animation_asks_an_image_casts_cursor_again() {
    for (value, asks) in [
        (PolicyCursorCapture::Image, true),
        (PolicyCursorCapture::Theme, false),
    ] {
        let mut fixture = Fixture::two_outputs().unwrap();
        fake_cursor(&mut fixture, 24);
        fixture.pointer_at(100.0, 50.0);
        policy_cursor(&mut fixture, value);
        declare_tree(&mut fixture, ripple(), CursorForm::Replace, true);
        let stream = metadata_cast(&mut fixture, SCALED);
        let mut drawers = Drawers::new();
        // At rest: once drawn, a still frame asks for nothing.
        let _ = frame(&mut fixture, &mut drawers, &stream, later(0), true);
        let (jobs, _) = frame(&mut fixture, &mut drawers, &stream, later(16), true);
        assert_eq!(jobs, [], "{value:?}: still");

        // The press (an input) asks; the ripple's frames after it ask with no input.
        fixture.button(BTN_LEFT, true);
        let _ = frame(&mut fixture, &mut drawers, &stream, later(32), true);
        let asked: Vec<Vec<Job>> = [50, 100, 150]
            .into_iter()
            .map(|ms| frame(&mut fixture, &mut drawers, &stream, later(ms), true).0)
            .collect();
        let want: Vec<Vec<Job>> = if asks {
            vec![vec![(size(24, 24), scale(180), "policy cursor")]; 3]
        } else {
            vec![Vec::new(); 3]
        };
        assert_eq!(asked, want, "{value:?}");
    }
}

/// Judgment-log 140 (the fixup): a live cursor the policy declares anew (changed) keeps the
/// pictures the outputs drew last until an output draws the new one, which then replaces them
/// at every scale. In between (a loop or more before the next output frame) a capture's image
/// is still the policy's, not the plain cursor's (which would flip a cursor session's size
/// twice and flash the theme's arrow in an `image` share); after it, no scale keeps the old
/// look (a 16 px box, then 20 px: 24 and 30 pixels at 1.5, 16 and 20 at 1).
#[test]
fn a_live_cursor_declared_anew_keeps_its_picture_until_an_output_draws_the_new_one() {
    let mut fixture = Fixture::two_outputs().unwrap();
    fake_cursor(&mut fixture, 24);
    policy_cursor(&mut fixture, PolicyCursorCapture::Image);
    declare_tree(&mut fixture, red_box(), CursorForm::Replace, true);
    let [scaled, unscaled] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    // Each output draws it: at 1 (the pointer on the second output), then at 1.5.
    fixture.pointer_at(1400.0, 50.0);
    let _ = fixture.state_mut().scene_at(unscaled, later(0));
    fixture.pointer_at(100.0, 50.0);
    let _ = fixture.state_mut().scene_at(scaled, later(0));
    let side = |fixture: &mut Fixture, wire: u32| {
        let captured = fixture
            .state_mut()
            .cursor_capture(scale(wire))
            .expect("an image");
        assert!(
            matches!(captured.content, CaptureContent::PolicyCursor { .. }),
            "{wire}: the policy's picture, not the plain cursor's {:?}",
            captured.size
        );
        captured.size.w()
    };
    assert_eq!(side(&mut fixture, 180), 24);

    let wider = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(20.0)),
            height: Some(UiLength::Px(20.0)),
            ..red_box().style.expect("a style")
        }),
        ..red_box()
    };
    declare_tree(&mut fixture, wider, CursorForm::Replace, true);
    assert_eq!(
        side(&mut fixture, 180),
        24,
        "no output drew the new one yet"
    );
    let _ = fixture.state_mut().scene_at(scaled, later(16));
    assert_eq!(side(&mut fixture, 180), 30, "drawn at 1.5");
    assert_eq!(side(&mut fixture, 120), 20, "not the old one at 1");
}

/// Judgment-log 140 (S4: D16): the metadata takes images of at most 384 pixels a side. A
/// picture of the policy's larger at the cast's scale (a 256 px image is 768 pixels at 3) is
/// drawn at the largest lower scale it fits in (1.5: 384 pixels), its hotspot with it ((128,
/// 128) at (192, 192), not (384, 384)), rather than refused (the consumer would keep the image
/// it had).
#[test]
fn a_policy_picture_too_large_for_the_metadata_is_drawn_smaller() {
    let mut fixture = Fixture::new().unwrap();
    fixture.change_output(
        OutputFrame::new(
            Point::new(0, 0),
            Size::new(3840, 2400).expect("a size"),
            scale(360),
            Transform::Normal,
        )
        .expect("a frame"),
    );
    fake_cursor(&mut fixture, 24);
    fixture.pointer_at(100.0, 50.0);
    policy_cursor(&mut fixture, PolicyCursorCapture::Image);
    declare(&mut fixture, CursorForm::Replace, 256, (128.0, 128.0));
    let format = VideoFormat {
        width: 3840,
        height: 2400,
        ..FORMAT
    };
    let stream = metadata_cast(&mut fixture, format);
    let mut drawers = Drawers::new();
    let (jobs, cursor) = frame(&mut fixture, &mut drawers, &stream, later(0), true);
    assert_eq!(jobs, [(size(384, 384), scale(180), "policy cursor")]);
    assert_eq!(
        cursor,
        Some(((300, 150), (192, 192), Some((384, 384, 384 * 384 * 4))))
    );
}

/// Judgment-log 140 (S4: D17): under `image`, a still tree's pictures are kept at the scales
/// of the casts that tell the cursor too, not at the outputs' alone. A window's cast keeps the
/// scale it started at, which no output has once its output's scale changed; each image it
/// asks for there is of the one picture rastered once (each output frame, which forgets the
/// pictures at the scales no output draws at, would have it rastered again).
#[test]
fn a_still_trees_picture_at_a_window_casts_own_scale_is_rastered_once() {
    let mut fixture = Fixture::new().unwrap();
    fake_cursor(&mut fixture, 24);
    let (mut app, _toplevel) = mapped(&mut fixture);
    fixture.pointer_at(10.0, 20.0);
    fixture.roundtrip(&mut app).unwrap();
    policy_cursor(&mut fixture, PolicyCursorCapture::Image);
    let id = published_window(&fixture);
    let (_streams, stream, reply) = start_of(
        &mut fixture,
        CastSource::Window { id },
        CursorMode::Metadata,
    );
    placed(&mut fixture, &stream, reply, super::WINDOW_FORMAT, 4);
    // The output goes to 2; the cast keeps 1.
    fixture.change_output(
        OutputFrame::new(
            Point::new(0, 0),
            Size::new(2560, 1600).expect("a size"),
            scale(240),
            Transform::Normal,
        )
        .expect("a frame"),
    );
    // Decorating, the plain cursor is drawn: each output frame keeps the sizes it draws at.
    declare_tree(&mut fixture, red_box(), CursorForm::Decorate, false);
    let output = fixture.output_id();
    let mut drawer = FakeCaptureDrawer::new();
    let mut pictures: Vec<Rc<[u8]>> = Vec::new();
    for x in [10.0, 20.0, 30.0] {
        fixture.pointer_at(x, 20.0);
        let _ = fixture.state_mut().scene_for(output);
        for job in fixture.state_mut().offscreen_captures(&mut |_, _, _| false) {
            if let CaptureContent::PolicyCursor { picture, .. } = &job.content {
                assert_eq!(job.scale, scale(120), "{x}: the cast's own scale");
                pictures.push(Rc::clone(&picture.picture.pixels));
            }
            drawer.frame(EncodeDamage::Full);
            drawer.paint_blank(job.size);
            drawer.draw(job.captures);
        }
        drawer.complete();
        fixture.state_mut().refresh_published();
        consume(&mut fixture, &stream);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(pictures.len(), 3, "an image a move");
    assert!(
        pictures.iter().all(|p| Rc::ptr_eq(p, &pictures[0])),
        "rastered once"
    );
}
