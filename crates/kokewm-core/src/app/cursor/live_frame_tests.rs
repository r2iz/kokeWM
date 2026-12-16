// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of a live cursor's frames against the headless fixture (m8-plan 3.2's L2 rows that the
//! frame path makes true; J-8435, J-8436, J-8452, J-8468): each output draws its scene at the
//! frame's target time from a later frame on (its raster is the runner's), asks for frames while
//! it moves or is behind and for none once it is still and current (an angle's chase and spin
//! back too: judgment-log 132.3), always reaches the latest
//! picture whatever the requests a newer one took the place of (counted), asks for nothing off
//! the output or while a client hides it, draws a pressed style that grows the root in the rest
//! box, pins and draws a pressed-only image, and, replacing the plain cursor, gives way to
//! kokeWM's own shape under the move grab. The runner of the tests is the held one
//! (`super::raster::HeldRaster`): it rasterizes in the request unless the test holds it.

use std::rc::Rc;
use std::time::Duration;

use koke_policy::contract::ui::{
    UiAnimation, UiBindTarget, UiBinding, UiFill, UiImageFill, UiInputComponent, UiInteraction,
    UiLength, UiMotion, UiMotionValue, UiNode, UiNodeId, UiSegment, UiStyle, UiTrack, UiTrigger,
    UiVec2,
};
use koke_policy::contract::{
    AnimationSpec, CursorDecl, CursorLive, CursorLook, DeclareImage, Effect, Point,
};
use koke_time::{Clock as _, MonoTime};

use super::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use crate::app::census_keys::{CURSOR_POLICY_PICTURES, POLICY_IMAGES_PINNED};
use crate::app::clock::MonotonicClock;
use crate::app::policy::images::ImageKey;
use crate::elements::scene::SceneCursorDecoration;
use crate::input::OutputId;
use crate::testkit::client::CursorShape;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};

/// A time `ms` from now (the fixture's clock is the monotonic one).
fn later(ms: u64) -> MonoTime {
    MonotonicClock
        .now()
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

/// A 16 px red box with `pressed` its pressed style and `motion` its tracks.
fn ring(pressed: UiStyle, motion: Option<UiMotion>) -> UiNode {
    UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(16.0)),
            height: Some(UiLength::Px(16.0)),
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        pressed: Some(pressed),
        motion,
        ..UiNode::new(UiNodeId(1))
    }
}

/// The ring half transparent while pressed.
fn half() -> UiNode {
    ring(
        UiStyle {
            opacity: Some(0.5),
            ..UiStyle::default()
        },
        None,
    )
}

/// The ring whose press scales it to a half in 200 ms (a ripple's track).
fn ripple() -> UiNode {
    ring(
        UiStyle::default(),
        Some(UiMotion {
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
    )
}

/// `fixture` with the theme's default shape, its policy having declared a live cursor of
/// `root` everywhere, of `form`, its hotspot at its corner, every button pressing it.
fn with_live(fixture: Fixture, root: UiNode, form: CursorForm) -> Fixture {
    with_live_at(fixture, root, form, Point { x: 0.0, y: 0.0 })
}

/// [`with_live`] with the hotspot at `hotspot`.
fn with_live_at(mut fixture: Fixture, root: UiNode, form: CursorForm, hotspot: Point) -> Fixture {
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let (root, _) = koke_policy::ui::check::cursor_tree(root, true).expect("the contract takes it");
    let decl = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot,
        scope: CursorScope::Everywhere,
        form,
        brightness: 1.0,
        live: Some(CursorLive { buttons: 0 }),
    };
    let cursor = CursorDeclaration::of(CursorId(1), &decl).expect("a look");
    fixture
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
    fixture
}

/// What output `id`'s frame for `t` draws of the policy's cursor.
fn frame(fixture: &mut Fixture, id: OutputId, t: MonoTime) -> Option<SceneCursorDecoration> {
    fixture.state_mut().scene_at(id, t).cursor_decoration
}

/// The alpha of the first pixel of `drawn`'s picture.
fn alpha(drawn: &SceneCursorDecoration) -> u8 {
    drawn.picture.pixels[3]
}

fn same(a: &SceneCursorDecoration, b: &SceneCursorDecoration) -> bool {
    Rc::ptr_eq(&a.picture.pixels, &b.picture.pixels)
}

/// A press shows the pressed picture from the frame after the one that asked for it (the one
/// between draws the picture it has, and asks for the next frame); once current and still the
/// output asks for none; the release's picture is the rest one kept, the same `Rc`, at once.
#[test]
fn a_press_shows_its_picture_from_the_next_frame_then_asks_for_none() {
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        half(),
        CursorForm::Decorate,
    );
    let id = fixture.output_id();
    fixture.pointer_at(300.0, 300.0);
    let rest = frame(&mut fixture, id, later(0)).expect("drawn");
    assert_eq!(alpha(&rest), 255);
    assert!(!fixture.state().output_animating(id), "still and current");

    fixture.button(BTN_LEFT, true);
    let behind = frame(&mut fixture, id, later(16)).expect("drawn");
    assert!(same(&behind, &rest), "a frame behind, the picture it had");
    assert!(
        fixture.state().output_animating(id),
        "it asks for the next frame"
    );
    let pressed = frame(&mut fixture, id, later(32)).expect("drawn");
    assert_eq!(alpha(&pressed), 128, "half transparent");
    assert!(!fixture.state().output_animating(id), "current and still");

    fixture.button(BTN_LEFT, false);
    let released = frame(&mut fixture, id, later(48)).expect("drawn");
    assert!(same(&released, &rest), "the rest picture, kept");
    assert!(!fixture.state().output_animating(id));
    let counts = fixture.state().cursor_raster_counts();
    assert_eq!((counts.rasters, counts.skipped), (2, 0), "{counts:?}");
}

/// A press's ripple asks for frames while it plays, and for none once it settled and its last
/// picture shows (J-8435's latest picture reached).
#[test]
fn the_ripple_asks_for_frames_until_it_settles() {
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        ripple(),
        CursorForm::Decorate,
    );
    let id = fixture.output_id();
    fixture.pointer_at(300.0, 300.0);
    let rest = frame(&mut fixture, id, later(0)).expect("drawn");
    fixture.button(BTN_LEFT, true);
    let t = later(50);
    for ms in [0, 50, 100, 150] {
        let _ = frame(&mut fixture, id, later(ms));
        assert!(fixture.state().output_animating(id), "{ms} ms: it plays");
    }
    let _ = frame(&mut fixture, id, t);
    let _ = frame(&mut fixture, id, t);
    assert!(
        fixture.state().output_animating(id),
        "current at its time, it still moves: the next frame is asked for"
    );
    let _ = frame(&mut fixture, id, later(1000));
    let settled = frame(&mut fixture, id, later(1016)).expect("drawn");
    assert!(!fixture.state().output_animating(id), "settled and current");
    assert!(!same(&settled, &rest), "the ripple's end, not the rest");
    let again = frame(&mut fixture, id, later(1032)).expect("drawn");
    assert!(
        same(&again, &settled),
        "the same picture: nothing rasterized"
    );
}

/// J-8435, J-8468: requests a newer one takes the place of before the runner reaches them are
/// skipped and counted; the latest picture is always reached, and the output asks for frames
/// until it is.
#[test]
fn the_latest_picture_is_reached_and_the_skipped_are_counted() {
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        ripple(),
        CursorForm::Decorate,
    );
    let id = fixture.output_id();
    fixture.pointer_at(300.0, 300.0);
    let rest = frame(&mut fixture, id, later(0)).expect("drawn");
    fixture
        .state_mut()
        .cursor
        .declared
        .held_rasters()
        .hold(true);
    fixture.button(BTN_LEFT, true);
    for ms in [10, 40, 70, 100] {
        let shown = frame(&mut fixture, id, later(ms)).expect("drawn");
        assert!(same(&shown, &rest), "{ms} ms: none came yet");
        assert!(fixture.state().output_animating(id));
    }
    let held = fixture.state_mut().cursor.declared.held_rasters();
    held.run();
    assert_eq!(held.ran, 1, "the latest request alone");
    let _ = frame(&mut fixture, id, later(110));
    assert_eq!(fixture.state().cursor_raster_counts().skipped, 3);
    fixture
        .state_mut()
        .cursor
        .declared
        .held_rasters()
        .hold(false);
    let _ = frame(&mut fixture, id, later(1000));
    assert!(
        fixture.state().output_animating(id),
        "behind the settled scene"
    );
    let settled = frame(&mut fixture, id, later(1016)).expect("drawn");
    assert!(!fixture.state().output_animating(id), "the latest reached");
    assert!(!same(&settled, &rest));
}

/// An output the cursor is not on asks for no picture and no frame; nor does one while a client
/// hides the cursor, whose press follows unseen; shown again, it draws pressed.
#[test]
fn off_an_output_or_hidden_it_asks_for_nothing() {
    let mut fixture = with_live(
        Fixture::two_outputs().expect("a fixture"),
        ripple(),
        CursorForm::Decorate,
    );
    let ids = fixture.output_ids();
    let (left, right) = (ids[0], ids[1]);
    fixture.pointer_at(1500.0, 300.0);
    let _ = frame(&mut fixture, right, later(0)).expect("drawn on the right");
    fixture.button(BTN_LEFT, true);
    let rasters = fixture.state().cursor_raster_counts().rasters;
    assert!(frame(&mut fixture, left, later(16)).is_none());
    assert!(!fixture.state().output_animating(left), "not on the left");
    assert_eq!(fixture.state().cursor_raster_counts().rasters, rasters);
    let _ = frame(&mut fixture, right, later(16)).expect("drawn");
    assert!(
        fixture.state().output_animating(right),
        "it plays on the right"
    );
    fixture.button(BTN_LEFT, false);

    // A window on the left output (where the pointer is when it maps).
    fixture.pointer_at(300.0, 300.0);
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(10.0, 30.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let _ = frame(&mut fixture, left, later(2000)).expect("drawn on the client");
    fixture.button(BTN_LEFT, true);
    let _ = frame(&mut fixture, left, later(4)).expect("drawn on the client");
    assert!(fixture.state().output_animating(left), "its ripple plays");
    fixture.button(BTN_LEFT, false);
    client.hide_cursor().expect("hidden");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.button(BTN_LEFT, true);
    let rasters = fixture.state().cursor_raster_counts().rasters;
    for ms in [2016, 2032, 2048] {
        assert!(frame(&mut fixture, left, later(ms)).is_none(), "hidden");
        assert!(
            !fixture.state().output_animating(left),
            "{ms}: no frame asked"
        );
    }
    assert_eq!(
        fixture.state().cursor_raster_counts().rasters,
        rasters,
        "no raster"
    );
    client
        .set_cursor_shape(CursorShape::Text)
        .expect("a shape request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let _ = frame(&mut fixture, left, later(2064)).expect("shown again");
    assert!(
        fixture.state().output_animating(left),
        "it appears pressed, its ripple playing"
    );
}

/// J-8452: a pressed style that grows the root is drawn in the rest style's box (the picture's
/// size; what is past it is cut).
#[test]
fn a_pressed_style_that_grows_the_root_is_drawn_in_the_rest_box() {
    let grows = ring(
        UiStyle {
            width: Some(UiLength::Px(40.0)),
            height: Some(UiLength::Px(40.0)),
            fill: Some(UiFill::Solid(0x00FF_00FF)),
            ..UiStyle::default()
        },
        None,
    );
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        grows,
        CursorForm::Decorate,
    );
    let id = fixture.output_id();
    fixture.pointer_at(300.0, 300.0);
    let _ = frame(&mut fixture, id, later(0));
    fixture.button(BTN_LEFT, true);
    let _ = frame(&mut fixture, id, later(16));
    let pressed = frame(&mut fixture, id, later(32)).expect("drawn");
    assert_eq!(
        (pressed.picture.size.w(), pressed.picture.size.h()),
        (16, 16)
    );
    assert_eq!((pressed.rect.width(), pressed.rect.height()), (16.0, 16.0));
    assert_eq!(
        &pressed.picture.pixels[..4],
        [0, 255, 0, 255],
        "the pressed fill"
    );
}

/// J-8434 through the frames: an image of the pressed style alone is pinned while the cursor is
/// declared (its pictures counted), drawn when pressed, and let go with the declaration.
#[test]
fn a_pressed_only_image_is_pinned_drawn_and_let_go() {
    let rgba = vec![200; 16 * 16 * 4];
    let image = DeclareImage {
        key: ImageKey::of(16, 16, 120, &rgba).as_bytes().to_vec(),
        width: 16,
        height: 16,
        scale120: 120,
        rgba,
    };
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().restore_policy_images([image.clone()]);
    let pressed_image = ring(
        UiStyle {
            fill: Some(UiFill::Image(UiImageFill {
                image_key: image.key.clone(),
                anchor: None,
                fit: None,
                opacity: None,
            })),
            ..UiStyle::default()
        },
        None,
    );
    let mut fixture = with_live(fixture, pressed_image, CursorForm::Decorate);
    let id = fixture.output_id();
    fixture.state_mut().trim_policy_images();
    assert_eq!(fixture.census().count(POLICY_IMAGES_PINNED), 1, "pinned");
    fixture.pointer_at(300.0, 300.0);
    let rest = frame(&mut fixture, id, later(0)).expect("drawn");
    assert_eq!(&rest.picture.pixels[..4], [0, 0, 255, 255], "the red fill");
    fixture.button(BTN_LEFT, true);
    let _ = frame(&mut fixture, id, later(16));
    let pressed = frame(&mut fixture, id, later(32)).expect("drawn");
    assert_eq!(&pressed.picture.pixels[..4], [200; 4], "the image");
    assert_eq!(fixture.census().count(CURSOR_POLICY_PICTURES), 2);
    fixture.state_mut().forget_policy_cursor(CursorId(1));
    fixture.state_mut().trim_policy_images();
    assert_eq!(fixture.census().count(POLICY_IMAGES_PINNED), 0, "let go");
    assert_eq!(fixture.census().count(CURSOR_POLICY_PICTURES), 0);
}

/// J-4597, J-8409: a live cursor that replaces the plain one gives way to kokeWM's own shape
/// under the move grab (Mod and a drag); its press follows unseen, and it shows again after.
#[test]
fn a_replacing_live_cursor_gives_way_under_the_move_grab() {
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        half(),
        CursorForm::Replace,
    );
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(10.0, 30.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(frame(&mut fixture, id, later(0)).is_some(), "on the window");
    fixture.key(KEY_LEFTMETA, true);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(40.0, 50.0);
    assert!(
        frame(&mut fixture, id, later(16)).is_none(),
        "the grab's shape"
    );
    assert!(!fixture.state().output_animating(id));
    assert!(
        fixture.state_mut().scene_cursor(id).is_some(),
        "the plain cursor"
    );
    fixture.button(BTN_LEFT, false);
    let _ = frame(&mut fixture, id, later(32)).expect("shown again");
    let shown = frame(&mut fixture, id, later(48)).expect("shown again");
    assert_eq!(alpha(&shown), 255, "released: at rest");
    drop(client);
}

/// The B, G, R, A bytes of `drawn`'s picture at `(x, y)`.
fn pixel(drawn: &SceneCursorDecoration, x: i32, y: i32) -> [u8; 4] {
    let i = ((y * drawn.picture.size.w() + x) * 4) as usize;
    drawn.picture.pixels[i..i + 4].try_into().expect("4 bytes")
}

/// m8-stage5-freeze 1.4's PRESS source: its offset from the press point is in global logical
/// px, so that a press dragged from an output of scale 1.5 onto one of 1 moves its binding on
/// alike: a 64 px cursor across both draws its dot (moved by the press's X) 40 logical px in on
/// each, 60 px of the one and 40 of the other.
#[test]
fn a_press_dragged_across_two_scales_moves_on_alike() {
    let dot = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(8.0)),
            height: Some(UiLength::Px(8.0)),
            fill: Some(UiFill::Solid(0x0000_FFFF)),
            ..UiStyle::default()
        }),
        bindings: vec![UiBinding {
            target: UiBindTarget::OffsetX,
            source: UiInteraction::Press,
            component: UiInputComponent::X,
            stages: Vec::new(),
            mix_to: 0,
            chase: None,
            spin_back: None,
            spin_back_ms_per_degree: 0.0,
        }],
        ..UiNode::new(UiNodeId(2))
    };
    let mut root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(64.0)),
            height: Some(UiLength::Px(64.0)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    root.children.push(dot);
    let mut fixture = with_live_at(
        Fixture::two_outputs().expect("a fixture"),
        root,
        CursorForm::Decorate,
        Point { x: 32.0, y: 32.0 },
    );
    let ids = fixture.output_ids();
    let (left, right) = (ids[0], ids[1]);
    fixture.pointer_at(1250.0, 300.0);
    let _ = frame(&mut fixture, left, later(0)).expect("on the left");
    let _ = frame(&mut fixture, right, later(0)).expect("on the right");
    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(1290.0, 300.0);
    for ms in [16, 32] {
        let _ = frame(&mut fixture, left, later(ms));
        let _ = frame(&mut fixture, right, later(ms));
    }
    let t = later(48);
    let on_left = frame(&mut fixture, left, t).expect("on the left");
    let on_right = frame(&mut fixture, right, t).expect("on the right");
    let blue = [255, 0, 0, 255];
    assert_eq!(on_left.picture.size.w(), 96, "at 1.5");
    assert_eq!(pixel(&on_left, 66, 6), blue, "40 logical px in at 1.5");
    assert_eq!(pixel(&on_left, 6, 6), [0; 4]);
    assert_eq!(on_right.picture.size.w(), 64, "at 1");
    assert_eq!(pixel(&on_right, 44, 4), blue, "40 logical px in at 1");
    assert_eq!(pixel(&on_right, 4, 4), [0; 4]);
    fixture.button(BTN_LEFT, false);
}

/// The pointer leaving a client's surface while a live cursor is declared: Smithay asks for the
/// default shape from inside its pointer's lock, and the live cursors follow later, at a point
/// where the pointer's place can be read (before, reading it there waited for ever).
#[test]
fn leaving_a_clients_surface_does_not_wait_on_the_pointer() {
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        half(),
        CursorForm::Decorate,
    );
    let id = fixture.output_id();
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(10.0, 30.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_at(600.0, 600.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let drawn = frame(&mut fixture, id, later(0)).expect("drawn off the client");
    assert_eq!(drawn.rect.origin().x(), 600.0);
}

/// J-8452: while a client's drag-and-drop goes on (begun on the press, its button still down),
/// the live cursor stays pressed under its icon, and a move draws the whole scene again (the
/// icon's and the live picture's places both), not the cursor alone.
#[test]
fn a_drag_keeps_it_pressed_and_its_move_draws_the_icon_and_the_cursor() {
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        half(),
        CursorForm::Decorate,
    );
    let id = fixture.output_id();
    let mut source = fixture.connect().expect("a client");
    source.create_data_device().expect("a data device");
    let window = fixture
        .map_toplevel(&mut source)
        .expect("a mapped toplevel");
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut source).expect("a roundtrip");
    source
        .start_drag(window, "text/plain", b"live", true)
        .expect("a drag");
    fixture.settle(&mut [&mut source]).expect("settled");
    let _ = frame(&mut fixture, id, later(0));
    let pressed = frame(&mut fixture, id, later(16)).expect("drawn");
    assert_eq!(alpha(&pressed), 128, "pressed under the drag");
    let _ = fixture.state_mut().take_redraw();
    fixture.pointer_at(100.0, 80.0);
    fixture.settle(&mut [&mut source]).expect("settled");
    let redraw = fixture.state_mut().take_redraw();
    assert!(
        redraw.iteration_damage().is_some_and(|d| !d.only_cursor()),
        "{redraw:?}"
    );
    let scene = fixture.state_mut().scene_at(id, later(32));
    assert!(scene.drag_icon.is_some(), "the icon");
    let drawn = scene.cursor_decoration.expect("the live cursor");
    assert_eq!(alpha(&drawn), 128, "still pressed");
    assert_eq!(drawn.rect.origin().x(), 100.0);
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut [&mut source]).expect("settled");
}

/// A linear timed spec of `duration_ms` (its effect is not read).
fn linear(duration_ms: u32) -> AnimationSpec {
    AnimationSpec {
        effect: Effect::Unspecified,
        duration_ms,
        curve: None,
        params: None,
        user_effect: None,
    }
}

/// The half transparent ring turned by `source`'s angle, with `chase` and `spin_back`.
fn turning(
    source: UiInteraction,
    chase: Option<UiAnimation>,
    spin_back: Option<AnimationSpec>,
) -> UiNode {
    UiNode {
        bindings: vec![UiBinding {
            target: UiBindTarget::Rotation,
            source,
            component: UiInputComponent::Angle,
            stages: Vec::new(),
            mix_to: 0,
            chase,
            spin_back,
            spin_back_ms_per_degree: 0.0,
        }],
        ..half()
    }
}

/// judgment-log 132.3 (J-9051): a chase of the pointer's angle asks for frames while it moves
/// (1 s, linear: past the frame that only catches up with the input's picture, and when the
/// picture of the frame's time is current), and for none once it landed and its last picture
/// shows.
#[test]
fn a_chase_asks_for_frames_until_it_lands_then_none() {
    let chase = Some(UiAnimation::Timed(linear(1000)));
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        turning(UiInteraction::Pointer, chase, None),
        CursorForm::Decorate,
    );
    let id = fixture.output_id();
    fixture.pointer_at(300.0, 300.0);
    let _ = frame(&mut fixture, id, later(0));
    for y in [310.0, 320.0, 330.0] {
        fixture.pointer_at(300.0, y);
    }
    let _ = frame(&mut fixture, id, later(16));
    for ms in [32, 48, 300] {
        let _ = frame(&mut fixture, id, later(ms));
        assert!(fixture.state().output_animating(id), "{ms} ms: it chases");
    }
    let t = later(400);
    let _ = frame(&mut fixture, id, t);
    let _ = frame(&mut fixture, id, t);
    assert!(
        fixture.state().output_animating(id),
        "current at its time, it still chases: the next frame is asked for"
    );
    let _ = frame(&mut fixture, id, later(3000));
    let _ = frame(&mut fixture, id, later(3016));
    assert!(!fixture.state().output_animating(id), "landed and current");
}

/// judgment-log 132.3 (J-9045, J-9051): a press's angle wound 3 turns spins back on release (3 s,
/// linear: past the spring today's way back would have landed by), asking for frames until it
/// ends, then none.
#[test]
fn a_spin_back_asks_for_frames_until_it_ends_then_none() {
    let mut fixture = with_live(
        Fixture::new().expect("a fixture"),
        turning(UiInteraction::Press, None, Some(linear(3000))),
        CursorForm::Decorate,
    );
    let id = fixture.output_id();
    fixture.pointer_at(300.0, 300.0);
    let _ = frame(&mut fixture, id, later(0));
    fixture.button(BTN_LEFT, true);
    for step in 0..=36_u32 {
        let turned = f64::from(step * 30).to_radians();
        fixture.pointer_at(300.0 + 20.0 * turned.cos(), 300.0 + 20.0 * turned.sin());
    }
    fixture.button(BTN_LEFT, false);
    for ms in [16, 32] {
        let _ = frame(&mut fixture, id, later(ms));
    }
    assert!(fixture.state().output_animating(id), "it goes back");
    let _ = frame(&mut fixture, id, later(1984));
    let _ = frame(&mut fixture, id, later(2000));
    assert!(
        fixture.state().output_animating(id),
        "2 s on: it still spins back"
    );
    let _ = frame(&mut fixture, id, later(5000));
    let _ = frame(&mut fixture, id, later(5016));
    assert!(!fixture.state().output_animating(id), "back and current");
}
