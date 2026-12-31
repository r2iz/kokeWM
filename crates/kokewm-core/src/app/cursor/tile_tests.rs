// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of the policy's cursors in the cursor tile (m6-plan 4.8, C3), on the fake chain whose
//! cursor plane copies the cursor as Smithay does, with the recording renderer: a decoration
//! is drawn in the tile under the plain cursor, which stays on its plane, and when the plane
//! is not taken the same frame draws the plain cursor over it there (one tile, the same order
//! on the plane and composited); a cursor that replaces the plain one, composited, is the
//! tile's one draw;
//! a decoration's move damages its old and new rectangles alone and asks for a cursor-only
//! redraw (what a VRR output's clock holds, M5a's delay); its colors are multiplied by its
//! brightness on an HDR output alone. A capture's image of the cursor (a cursor session's, a
//! cast's metadata) is the plain cursor's under `[capture] policy_cursor` `"theme"` and
//! `"embed"`, and the policy's picture, stretched and placed as the tile has it, under
//! `"image"` (judgment-log 140).

use koke_color::OutputColor;
use koke_policy::contract::{DeclareImage, Point as PolicyPoint};
use smithay::utils::{Physical, Rectangle};

use super::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use super::look::Look;
use super::plane_tests::{PlaneOutput, on_window};
use crate::app::policy::images::ImageKey;
use crate::config::PolicyCursorCapture;
use crate::elements::overlay::{OverlayCache, output_elements_at};
use crate::elements::scene::{CaptureContent, OutputElement, SceneCursor};
use crate::output::planes::{CursorPath, CursorReason};
use crate::output::{CursorOutcome, NotTakenAt};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::PlaneRefusal;
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordedOp, RecordingRenderer};

/// A 16x16 image of `seed` at scale 1.
fn image(seed: u8) -> DeclareImage {
    let rgba = vec![seed; 16 * 16 * 4];
    DeclareImage {
        key: ImageKey::of(16, 16, 120, &rgba).as_bytes().to_vec(),
        width: 16,
        height: 16,
        scale120: 120,
        rgba,
    }
}

/// The policy declares a cursor of `form` everywhere, of a 16x16 image, its hotspot at
/// (8, 8), at `brightness`.
fn declare(fixture: &mut Fixture, form: CursorForm, brightness: f64) {
    declare_at(fixture, form, brightness, PolicyPoint { x: 8.0, y: 8.0 });
}

/// [`declare`] with the hotspot at `hotspot`.
fn declare_at(fixture: &mut Fixture, form: CursorForm, brightness: f64, hotspot: PolicyPoint) {
    let image = image(9);
    let key = ImageKey::from_wire(&image.key).expect("a key");
    fixture.state_mut().restore_policy_images([image]);
    fixture
        .state_mut()
        .declare_policy_cursor(CursorDeclaration {
            id: CursorId(1),
            look: Look::Image(key),
            hotspot,
            scope: CursorScope::Everywhere,
            form,
            brightness,
            live: None,
        })
        .expect("declared");
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// The tile's draws of the frames `output`'s renderer drew from frame `since` on: each
/// cursor's region and what it drew there, in the order drawn (back to front).
fn tile_draws(
    output: &PlaneOutput,
    since: usize,
) -> Vec<(Rectangle<i32, Physical>, Vec<RecordedOp>)> {
    let mut draws = Vec::new();
    let mut open: Option<(Rectangle<i32, Physical>, Vec<RecordedOp>)> = None;
    for op in output.renderer.frames()[since..]
        .iter()
        .flat_map(|f| &f.ops)
    {
        match op {
            RecordedOp::BeginCursor { region } => open = Some((*region, Vec::new())),
            RecordedOp::EndCursor => draws.extend(open.take()),
            op => {
                if let Some((_, ops)) = &mut open {
                    ops.push(op.clone());
                }
            }
        }
    }
    draws
}

/// Where a plane operation drew its plane, and its tint.
fn plane(op: &RecordedOp) -> (koke_geom::Rect<f64, koke_geom::OutputPhysical>, [f32; 4]) {
    match op {
        RecordedOp::Plane { effect, .. } => (effect.area.rect, effect.tint),
        op => panic!("a plane: {op:?}"),
    }
}

fn area(x: f64, y: f64, w: f64, h: f64) -> koke_geom::Rect<f64, koke_geom::OutputPhysical> {
    koke_geom::Rect::new(
        koke_geom::Point::new(x, y),
        koke_geom::Size::new(w, h).expect("a size"),
    )
    .expect("a rect")
}

/// 12 の 27: a decoration is drawn in the tile alone, its picture stretched over its place
/// (the pointer at (10, 20) less its hotspot), while the plain cursor stays on its plane
/// above it (the frame's primary plane composited).
#[test]
fn a_decoration_is_drawn_under_the_plain_cursor_on_its_plane() {
    let (mut fixture, _client) = on_window();
    declare(&mut fixture, CursorForm::Decorate, 1.0);
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    let scene = fixture.state_mut().scene_for(id);
    let (wish, cursor, _) = output.present(&scene);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert_eq!(cursor, CursorOutcome::OnPlane);
    assert!(output.on_plane().is_some(), "the plain cursor on its plane");
    let draws = tile_draws(&output, 0);
    let [(region, ops)] = &draws[..] else {
        panic!("the decoration alone in the tile: {draws:?}");
    };
    let [op] = &ops[..] else {
        panic!("one draw: {ops:?}");
    };
    assert_eq!(plane(op), (area(2.0, 12.0, 16.0, 16.0), [1.0; 4]));
    assert!(region.contains_rect(rect(2, 12, 16, 16)), "{region:?}");
}

/// m5a-plan P1 and 12 の 27: when the plane does not take the plain cursor, the same frame
/// composites it over its decoration in the one tile (the decoration drawn first), as the
/// plane shows it above the decoration: the same order on both paths.
#[test]
fn a_refused_plane_composites_the_plain_cursor_over_its_decoration() {
    let (mut fixture, _client) = on_window();
    declare(&mut fixture, CursorForm::Decorate, 1.0);
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    output
        .state
        .presenter_mut()
        .chain_mut()
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let scene = fixture.state_mut().scene_for(id);
    let frames = output.renderer.frames().len();
    let (wish, cursor, _) = output.present(&scene);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert_eq!(cursor, CursorOutcome::NotTaken(NotTakenAt::Test));
    assert_eq!(output.on_plane(), None);
    assert_eq!(output.renderer.frames().len(), frames + 1, "one frame");
    let draws = tile_draws(&output, frames);
    let [(_, under), (_, over)] = &draws[..] else {
        panic!("the decoration, then the plain cursor: {draws:?}");
    };
    assert_eq!(plane(&under[0]).0, area(2.0, 12.0, 16.0, 16.0));
    assert!(
        matches!(over[..], [RecordedOp::Texture { .. }]),
        "the theme's image: {over:?}"
    );
}

/// A cursor that replaces the plain one is the tile's one draw where no plane is wanted for
/// it (on the plane: `policy_plane_tests`).
#[test]
fn a_replacing_cursor_is_the_tiles_one_draw() {
    let (mut fixture, _client) = on_window();
    declare(&mut fixture, CursorForm::Replace, 1.0);
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    output.cursor_plane = false;
    let scene = fixture.state_mut().scene_for(id);
    let (wish, cursor, _) = output.present(&scene);
    assert_eq!(wish.cursor.reason, CursorReason::Disabled);
    assert_eq!(cursor, CursorOutcome::NotOffered);
    let draws = tile_draws(&output, 0);
    let [(_, ops)] = &draws[..] else {
        panic!("the replacing cursor alone: {draws:?}");
    };
    assert_eq!(plane(&ops[0]).0, area(2.0, 12.0, 16.0, 16.0));
}

/// The damage of each draw of the frames from `since` on, absolute.
fn damage(output: &PlaneOutput, since: usize) -> Vec<Rectangle<i32, Physical>> {
    let relative = |dst: &Rectangle<i32, Physical>, damage: &[Rectangle<i32, Physical>]| {
        damage
            .iter()
            .map(|d| Rectangle::new(dst.loc + d.loc, d.size))
            .collect::<Vec<_>>()
    };
    output.renderer.frames()[since..]
        .iter()
        .flat_map(|f| &f.ops)
        .flat_map(|op| match op {
            RecordedOp::Clear { at, .. } => at.clone(),
            RecordedOp::Solid { dst, damage, .. }
            | RecordedOp::Texture { dst, damage, .. }
            | RecordedOp::SurfaceColor { dst, damage, .. }
            | RecordedOp::Plane { dst, damage, .. } => relative(dst, damage),
            _ => Vec::new(),
        })
        .collect()
}

/// m6-plan C3's L2: a decoration's move damages the tile's rectangles alone, where it was
/// and where it is (each grown by its plane's pixel of edge coverage), while the plain
/// cursor moves on its plane; and the move asks for a cursor-only redraw, which a VRR
/// output's clock holds for its content (M5a's delay, m5a-plan 3 の 16).
#[test]
fn a_decorations_move_damages_its_rectangles_alone() {
    let (mut fixture, _client) = on_window();
    declare(&mut fixture, CursorForm::Decorate, 1.0);
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    let scene = fixture.state_mut().scene_for(id);
    output.settle(&scene);
    let _ = fixture.state_mut().take_redraw();

    fixture.pointer_at(40.0, 20.0);
    let redraw = fixture.state_mut().take_redraw();
    assert!(
        redraw.iteration_damage().is_some_and(|d| d.only_cursor()),
        "a cursor-only redraw: {redraw:?}"
    );
    let frames = output.renderer.frames().len();
    let scene = fixture.state_mut().scene_for(id);
    let (_, cursor, _) = output.present(&scene);
    assert_eq!(cursor, CursorOutcome::OnPlane);
    let was = rect(1, 11, 18, 18);
    let is = rect(31, 11, 18, 18);
    let damaged = damage(&output, frames);
    assert!(!damaged.is_empty(), "something is drawn again");
    for d in &damaged {
        assert!(
            was.contains_rect(*d) || is.contains_rect(*d),
            "{d:?} past the decoration's rectangles {was:?} and {is:?}: {damaged:?}"
        );
    }
}

/// m6-plan 4.8: the decoration's (SDR) colors are multiplied by its brightness on an HDR
/// output, and not on an SDR one.
#[test]
fn a_decorations_brightness_multiplies_it_on_an_hdr_output_alone() {
    let (mut fixture, _client) = on_window();
    declare(&mut fixture, CursorForm::Decorate, 2.5);
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let scene = fixture.state_mut().scene_for(id);
    let hdr = OutputColor::Hdr10 {
        reference_white: koke_color::Nits::new(203.0).expect("a luminance"),
        display: koke_color::DisplayLuminance {
            peak: koke_color::Nits::new(1000.0).expect("a luminance"),
            max_frame_average: koke_color::Nits::new(400.0).expect("a luminance"),
            min: koke_color::Nits::new(0.1).expect("a luminance"),
        },
    };
    for (color, tint) in [(OutputColor::Sdr, [1.0; 4]), (hdr, [2.5, 2.5, 2.5, 1.0])] {
        let mut renderer = RecordingRenderer::new();
        let mut cache = OverlayCache::new();
        let target = color.adapt_target().expect("a target");
        let placed = output_elements_at(&mut renderer, &scene, &frame, &mut cache, target)
            .expect("elements");
        let cursors: Vec<_> = placed
            .elements
            .iter()
            .filter_map(|e| match e {
                OutputElement::Cursor(c) => Some(c),
                _ => None,
            })
            .collect();
        // Composited (not offered to a plane), both are one element, the plain cursor's
        // pieces in front.
        let [cursor] = &cursors[..] else {
            panic!("the plain cursor and its decoration in one element: {cursors:?}");
        };
        let [_, crate::elements::cursor::CursorPiece::Picture(piece)] = cursor.pieces() else {
            panic!(
                "the plain cursor, then the decoration's picture: {:?}",
                cursor.pieces()
            );
        };
        assert_eq!(piece.effect().tint, tint, "{color:?}");
    }
}

/// The tile is composited anew from the cursors a frame draws (m6-plan 4.8): when the plain
/// cursor, composited (its plane turned off), changes its image alone, its decoration, away
/// from it and unchanged, is drawn again with it in the one tile (else the tile, and a
/// capture that embeds the cursor, would lose it); and so is the plain cursor when the
/// decoration alone changes, and when it goes.
#[test]
fn a_change_of_one_cursor_draws_both_in_their_tile() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().use_cursor_images(
        Box::new(FakeCursorTheme::with(&["default", "grabbing"])),
        24,
    );
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(200.0, 100.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    declare_at(
        &mut fixture,
        CursorForm::Decorate,
        1.0,
        PolicyPoint { x: 100.0, y: 0.0 },
    );
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    output.cursor_plane = false;
    let scene = fixture.state_mut().scene_for(id);
    output.settle(&scene);

    fixture
        .state_mut()
        .override_cursor(Some(smithay::input::pointer::CursorIcon::Grabbing));
    let frames = output.renderer.frames().len();
    let scene = fixture.state_mut().scene_for(id);
    let (wish, _, _) = output.present(&scene);
    assert_eq!(wish.cursor.reason, CursorReason::Disabled);
    let draws = tile_draws(&output, frames);
    let [(_, ops)] = &draws[..] else {
        panic!("one composited cursor: {draws:?}");
    };
    let [under, RecordedOp::Texture { .. }] = &ops[..] else {
        panic!("the decoration, then the plain cursor: {ops:?}");
    };
    assert_eq!(plane(under).0, area(100.0, 100.0, 16.0, 16.0));
    output.settle(&scene);

    let image = image(5);
    let key = ImageKey::from_wire(&image.key).expect("a key");
    fixture.state_mut().restore_policy_images([image]);
    fixture
        .state_mut()
        .declare_policy_cursor(CursorDeclaration {
            id: CursorId(1),
            look: Look::Image(key),
            hotspot: PolicyPoint { x: 100.0, y: 0.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Decorate,
            brightness: 1.0,
            live: None,
        })
        .expect("declared again");
    let frames = output.renderer.frames().len();
    let scene = fixture.state_mut().scene_for(id);
    output.present(&scene);
    let draws = tile_draws(&output, frames);
    let [(_, ops)] = &draws[..] else {
        panic!("one composited cursor: {draws:?}");
    };
    assert_eq!(ops.len(), 2, "both again: {ops:?}");
    output.settle(&scene);

    fixture.state_mut().forget_policy_cursor(CursorId(1));
    let frames = output.renderer.frames().len();
    let scene = fixture.state_mut().scene_for(id);
    output.present(&scene);
    let draws = tile_draws(&output, frames);
    let [(_, plain)] = &draws[..] else {
        panic!("the plain cursor alone, drawn again: {draws:?}");
    };
    assert!(
        matches!(plain[..], [RecordedOp::Texture { .. }]),
        "{plain:?}"
    );
}

/// The configuration's `[capture] policy_cursor` is `value` from now on.
fn capture_policy_cursor(fixture: &mut Fixture, value: PolicyCursorCapture) {
    let mut config = fixture.state().config().clone();
    config.capture.policy_cursor = value;
    fixture.state_mut().use_config(config);
}

/// The theme's pixels of a capture's image of the plain cursor.
fn theme_pixels(c: &super::CursorCapture) -> std::rc::Rc<[u8]> {
    match &c.content {
        CaptureContent::Cursor(SceneCursor::Image(image)) => image.pixels.clone(),
        other => panic!("the theme's image: {other:?}"),
    }
}

/// m6-plan 4.8 (J-4602): a cursor session's image (the metadata mode's) is the plain
/// cursor's own, also while a cursor of the policy's replaces it on the outputs; so it stays
/// under `[capture] policy_cursor` `"theme"` (the default) and `"embed"` (judgment-log 140:
/// `"embed"` draws the policy's cursor into an output cast's frames, not into this image).
#[test]
fn a_cursor_sessions_image_is_the_plain_cursor_under_a_replacement() {
    for value in [PolicyCursorCapture::Theme, PolicyCursorCapture::Embed] {
        let (mut fixture, _client) = on_window();
        capture_policy_cursor(&mut fixture, value);
        let plain = fixture
            .state_mut()
            .cursor_capture(koke_geom::Scale120::ONE)
            .expect("the plain cursor's image");
        declare(&mut fixture, CursorForm::Replace, 1.0);
        let id = fixture.output_id();
        assert!(fixture.state_mut().scene_cursor(id).is_none(), "replaced");
        let captured = fixture
            .state_mut()
            .cursor_capture(koke_geom::Scale120::ONE)
            .expect("still the plain cursor's image");
        assert_eq!(theme_pixels(&captured), theme_pixels(&plain), "{value:?}");
        assert_eq!(
            (captured.size, captured.hotspot),
            (plain.size, plain.hotspot),
            "{value:?}"
        );
    }
}

/// Judgment-log 140 (S4: D13, D14): under `[capture] policy_cursor = "image"`, a cursor
/// session's image (and a metadata cast's) is the picture of the cursor of the policy's that
/// shows, stretched over round(its size × the session's scale) pixels as the cursor tile
/// stretches it, its hotspot scaled with it: one that replaces the plain cursor alone; one
/// that decorates it with the plain cursor's image in front of it, in the box that holds
/// both, the pointer where their hotspots meet. Once the policy forgets it, the plain cursor
/// again.
#[test]
fn a_cursor_sessions_image_is_the_policys_picture_under_image() {
    use std::rc::Rc;

    let (mut fixture, _client) = on_window();
    capture_policy_cursor(&mut fixture, PolicyCursorCapture::Image);
    declare(&mut fixture, CursorForm::Replace, 1.0);
    let id = fixture.output_id();
    let declared = fixture
        .state_mut()
        .scene_cursor_decoration(id)
        .expect("drawn on the output")
        .picture
        .pixels;
    let at_origin = (
        koke_geom::Point::new(0.0, 0.0),
        koke_geom::Size::new(16.0, 16.0).expect("a size"),
    );
    // At 1.5 the 16 px picture is 24 pixels, its hotspot (8, 8) at (12, 12).
    for (wire, side, spot) in [(180, 24, 12), (120, 16, 8)] {
        let captured = fixture
            .state_mut()
            .cursor_capture(koke_geom::Scale120::from_wire(wire).expect("a scale"))
            .expect("the policy's picture");
        assert_eq!(
            (captured.size, captured.hotspot),
            (
                koke_geom::Size::new(side, side).expect("a size"),
                koke_geom::Point::new(spot, spot)
            ),
            "{wire}"
        );
        let CaptureContent::PolicyCursor {
            picture,
            plain: None,
        } = &captured.content
        else {
            panic!("{wire}: the policy's picture alone: {:?}", captured.content);
        };
        assert!(Rc::ptr_eq(&picture.picture.pixels, &declared), "{wire}");
        assert_eq!((picture.picture.loc, picture.size), at_origin, "{wire}");
        assert!(picture.replaces, "{wire}");
    }

    // Decorating at scale 1: the fake theme's 24 px image (its hotspot at (6, 8)) in front of
    // the picture (its hotspot at (8, 8)): the box from (-8, -8) to (18, 16) about the pointer.
    declare(&mut fixture, CursorForm::Decorate, 1.0);
    let captured = fixture
        .state_mut()
        .cursor_capture(koke_geom::Scale120::ONE)
        .expect("the policy's picture and the plain cursor");
    assert_eq!(
        (captured.size, captured.hotspot),
        (
            koke_geom::Size::new(26, 24).expect("a size"),
            koke_geom::Point::new(8, 8)
        )
    );
    let CaptureContent::PolicyCursor {
        picture,
        plain: Some(SceneCursor::Image(plain)),
    } = &captured.content
    else {
        panic!("the picture and the theme's image: {:?}", captured.content);
    };
    assert_eq!((picture.picture.loc, picture.size), at_origin);
    assert!(!picture.replaces);
    assert_eq!(plain.loc, koke_geom::Point::new(2.0, 0.0));
    assert_eq!(plain.size, koke_geom::Size::new(24, 24).expect("a size"));

    fixture.state_mut().forget_policy_cursor(CursorId(1));
    let captured = fixture
        .state_mut()
        .cursor_capture(koke_geom::Scale120::ONE)
        .expect("the plain cursor's image");
    theme_pixels(&captured);
    assert_eq!(captured.hotspot, koke_geom::Point::new(6, 8));
}

/// J-4653: a replacement never hides the plain cursor with nothing drawn: a picture smaller
/// than a pixel at the output's scale (a 1x1 image at scale 4, a quarter of a logical px on
/// a scale-1 output) is one pixel, on the plane and drawn.
#[test]
fn a_replacement_smaller_than_a_pixel_draws_one() {
    let (mut fixture, _client) = on_window();
    let rgba = vec![255; 4];
    let image = DeclareImage {
        key: ImageKey::of(1, 1, 480, &rgba).as_bytes().to_vec(),
        width: 1,
        height: 1,
        scale120: 480,
        rgba,
    };
    let key = ImageKey::from_wire(&image.key).expect("a key");
    fixture.state_mut().restore_policy_images([image]);
    fixture
        .state_mut()
        .declare_policy_cursor(CursorDeclaration {
            id: CursorId(1),
            look: Look::Image(key),
            hotspot: PolicyPoint { x: 0.0, y: 0.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Replace,
            brightness: 1.0,
            live: None,
        })
        .expect("declared");
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    let scene = fixture.state_mut().scene_for(id);
    assert!(scene.cursor.is_none(), "replaced");
    output.present(&scene);
    let one = Rectangle::new((10, 20).into(), (1, 1).into());
    assert_eq!(output.on_plane(), Some(one));
    output.cursor_plane = false;
    let frames = output.renderer.frames().len();
    output.present(&scene);
    let draws = tile_draws(&output, frames);
    let [(_, ops)] = &draws[..] else {
        panic!("the replacement drawn: {draws:?}");
    };
    assert_eq!(plane(&ops[0]).0, area(10.0, 20.0, 1.0, 1.0));
}

/// The tile is composited anew from the cursors a frame draws, and Smithay draws only the
/// elements its damage touches: damage under the decoration alone (a window's content
/// changing there, here an overlay's color) must not leave the plain cursor, composited and
/// unchanged, out of the tile (and so out of a capture that embeds the cursor and of the
/// tile the scene holds for later encodes).
#[test]
fn damage_under_one_cursor_draws_every_cursor_of_the_tile() {
    use crate::elements::scene::{OverlayKey, SceneOverlay, SceneSolid};
    use smithay::backend::renderer::Color32F;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.pointer_at(200.0, 100.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    declare_at(
        &mut fixture,
        CursorForm::Decorate,
        1.0,
        PolicyPoint { x: 100.0, y: 0.0 },
    );
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    output.cursor_plane = false;
    let mut under = |c: f32| {
        let mut scene = fixture.state_mut().scene_for(id);
        scene.overlays.push(SceneOverlay::Solid(SceneSolid {
            key: OverlayKey(7),
            rect: koke_geom::Rect::new(
                koke_geom::Point::new(102.0, 102.0),
                koke_geom::Size::new(4.0, 4.0).expect("a size"),
            )
            .expect("a rect"),
            color: Color32F::new(c, c, c, 1.0),
        }));
        scene
    };
    let scene = under(0.25);
    output.settle(&scene);

    let frames = output.renderer.frames().len();
    let scene = under(0.75);
    output.present(&scene);
    let draws = tile_draws(&output, frames);
    let [(_, ops)] = &draws[..] else {
        panic!("the tile composited again: {draws:?}");
    };
    let [under, RecordedOp::Texture { .. }] = &ops[..] else {
        panic!("a frame that composites the tile draws both of its cursors: {ops:?}");
    };
    assert_eq!(plane(under).0, area(100.0, 100.0, 16.0, 16.0));
}
