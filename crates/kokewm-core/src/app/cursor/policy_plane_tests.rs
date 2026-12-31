// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of a cursor of the policy's on the cursor plane (ADR-028 decision 8), on the fake chain
//! whose cursor plane copies the cursor as Smithay does, with the recording renderer: a
//! picture that replaces the plain cursor is on the plane of each output it is on, one texel a
//! physical pixel; it moves and changes there with nothing drawn nor imported; a plane that
//! does not take it leaves it to the same frame, drawn once where it would have shown; and one
//! that the plane cannot show as it is composites as it did.

use koke_geom::OutputFrame;
use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_policy::contract::{CursorDecl, CursorLive, CursorLook, DeclareImage, Point};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::utils::{Physical, Rectangle};

use super::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use super::plane_tests::{PlaneOutput, on_window, output_frame};
use crate::app::policy::images::ImageKey;
use crate::elements::scene::SceneSnapshot;
use crate::input::touch::FingerAction;
use crate::input::{DeviceId, OutputId};
use crate::output::planes::{CursorMisfit, CursorPath, CursorReason, ScanoutReason};
use crate::output::render_state::FrameOutcome;
use crate::output::{CursorOutcome, NotTakenAt};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::PlaneRefusal;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::testkit::recording::RecordedOp;

/// The policy declares a live cursor of `form` everywhere: a red box `side` px a side, half
/// transparent while pressed, its hotspot in its middle.
fn declare_live(fixture: &mut Fixture, form: CursorForm, side: u8) {
    let middle = f64::from(side) / 2.0;
    let hotspot = Point {
        x: middle,
        y: middle,
    };
    declare_live_at(fixture, form, side, hotspot);
}

/// [`declare_live`] with the hotspot at `hotspot`.
fn declare_live_at(fixture: &mut Fixture, form: CursorForm, side: u8, hotspot: Point) {
    let root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(f32::from(side))),
            height: Some(UiLength::Px(f32::from(side))),
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        pressed: Some(UiStyle {
            opacity: Some(0.5),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let (root, _) = koke_policy::ui::check::cursor_tree(root, true).expect("the contract takes it");
    declare(
        fixture,
        &CursorDecl {
            look: CursorLook::Tree(Box::new(root)),
            hotspot,
            scope: CursorScope::Everywhere,
            form,
            brightness: 1.0,
            live: Some(CursorLive { buttons: 0 }),
        },
    );
}

/// The policy declares a still cursor of `form` everywhere: a 16x16 image at scale 1, its
/// hotspot at (8, 8).
fn declare_image(fixture: &mut Fixture, form: CursorForm) {
    declare_image_at(fixture, form, 1, Point { x: 8.0, y: 8.0 });
}

/// [`declare_image`] of the same 16x16 logical px, made for `scale`, with the hotspot at
/// `hotspot`.
fn declare_image_at(fixture: &mut Fixture, form: CursorForm, scale: u32, hotspot: Point) {
    let side = 16 * scale;
    let rgba = vec![0x80; (side * side * 4) as usize];
    let scale120 = 120 * scale;
    let key = ImageKey::of(side, side, scale120, &rgba)
        .as_bytes()
        .to_vec();
    fixture.state_mut().restore_policy_images([DeclareImage {
        key: key.clone(),
        width: side,
        height: side,
        scale120,
        rgba,
    }]);
    declare(
        fixture,
        &CursorDecl {
            look: CursorLook::Image(key),
            hotspot,
            scope: CursorScope::Everywhere,
            form,
            brightness: 1.0,
            live: None,
        },
    );
}

fn declare(fixture: &mut Fixture, decl: &CursorDecl) {
    let cursor = CursorDeclaration::of(CursorId(1), decl).expect("a look");
    fixture
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// The fixture's output `id` with a cursor plane.
fn plane_output(fixture: &Fixture, id: OutputId) -> PlaneOutput {
    PlaneOutput::new(fixture.state().output_frame(id).expect("the output"))
}

/// The pixels of the policy's picture in `scene`.
fn picture(scene: &SceneSnapshot) -> Vec<u8> {
    let decoration = scene.cursor_decoration.as_ref().expect("the picture");
    decoration.picture.pixels.to_vec()
}

/// The pixels in `output`'s cursor plane.
fn plane_pixels(output: &mut PlaneOutput) -> Vec<u8> {
    let chain = output.state.presenter_mut().chain();
    chain
        .on_screen_cursor_pixels()
        .expect("copied from memory")
        .to_vec()
}

/// The textures `output`'s renderer made of pixels in memory, by their width.
fn imports(output: &PlaneOutput) -> Vec<i32> {
    (output.renderer.resource_ops().iter())
        .filter_map(|op| match op {
            RecordedOp::ImportMemory { size, .. } => Some(size.w),
            _ => None,
        })
        .collect()
}

/// A still image and a live tree that replace the plain cursor are on the plane, each with its
/// corner where the tile would have it (the pointer at (10, 20) less the hotspot): the frame
/// draws no cursor and imports no picture.
#[test]
fn a_replacing_cursor_is_on_the_plane_and_not_drawn() {
    for live in [false, true] {
        let (mut fixture, _client) = on_window();
        if live {
            declare_live(&mut fixture, CursorForm::Replace, 16);
        } else {
            declare_image(&mut fixture, CursorForm::Replace);
        }
        let id = fixture.output_id();
        let mut output = plane_output(&fixture, id);
        let scene = fixture.state_mut().scene_for(id);
        let (wish, cursor, drawn) = output.present(&scene);
        assert_eq!(wish.cursor.path, CursorPath::Plane, "live: {live}");
        assert_eq!(cursor, CursorOutcome::OnPlane, "live: {live}");
        assert!(drawn.is_empty(), "live: {live}: {drawn:?}");
        assert_eq!(output.on_plane(), Some(rect(2, 12, 16, 16)), "live: {live}");
        assert_eq!(plane_pixels(&mut output), picture(&scene), "live: {live}");
        assert!(imports(&output).is_empty(), "live: {live}");
    }
}

/// While a finger leads the pointer no cursor shows, the policy's neither: not in
/// place of the plain cursor, nor around it. The mouse brings it back to the plane.
#[test]
fn a_finger_hides_the_policys_cursor_until_the_mouse_moves() {
    const PANEL: DeviceId = DeviceId(5);
    for form in [CursorForm::Replace, CursorForm::Decorate] {
        let (mut fixture, mut client) = on_window();
        fixture.plug_touch_screen(PANEL);
        declare_live(&mut fixture, form, 16);
        let id = fixture.output_id();
        let mut output = plane_output(&fixture, id);
        let scene = fixture.state_mut().scene_for(id);
        assert!(scene.cursor_decoration.is_some(), "{form:?}");
        output.present(&scene);
        let plane = output.on_plane();
        assert!(plane.is_some(), "{form:?}");

        let there = [30.0 / 1280.0, 20.0 / 800.0];
        fixture.finger(PANEL, FingerAction::Down(there));
        fixture.finger(PANEL, FingerAction::Up);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let scene = fixture.state_mut().scene_for(id);
        assert!(scene.cursor.is_none(), "{form:?}");
        assert!(scene.cursor_decoration.is_none(), "{form:?}");
        let (_, _, drawn) = output.present(&scene);
        assert_eq!(output.on_plane(), None, "{form:?}");
        assert!(drawn.is_empty(), "{form:?}: {drawn:?}");

        fixture.pointer_at(10.0, 20.0);
        let scene = fixture.state_mut().scene_for(id);
        assert!(scene.cursor_decoration.is_some(), "{form:?}");
        output.present(&scene);
        assert_eq!(output.on_plane(), plane, "{form:?}");
    }
}

/// On the plane, neither a move of the pointer nor a new picture of the live tree draws
/// anything: the renderer has no frame, and no texture is made; and once the picture is still,
/// no frame is queued at all.
#[test]
fn a_replacing_cursor_moves_and_changes_with_nothing_drawn() {
    let (mut fixture, _client) = on_window();
    declare_live(&mut fixture, CursorForm::Replace, 16);
    let id = fixture.output_id();
    let mut output = plane_output(&fixture, id);
    let scene = fixture.state_mut().scene_for(id);
    output.settle(&scene);
    let frames = output.renderer.frames().len();

    fixture.pointer_at(40.0, 20.0);
    let scene = fixture.state_mut().scene_for(id);
    let (_, cursor, _) = output.present(&scene);
    assert_eq!(cursor, CursorOutcome::OnPlane);
    assert_eq!(output.on_plane(), Some(rect(32, 12, 16, 16)), "moved");

    let rest = picture(&scene);
    fixture.button(BTN_LEFT, true);
    let mut shown = 0;
    for _ in 0..4 {
        let scene = fixture.state_mut().scene_for(id);
        if picture(&scene) == rest {
            continue;
        }
        shown += 1;
        let flags = output.wish(&scene).flags;
        let outcome = (output.state)
            .present(&mut output.renderer, &scene, flags)
            .expect("a present");
        match outcome {
            FrameOutcome::Queued { frame, planes, .. } => {
                assert_eq!(shown, 1, "the new picture once");
                assert_eq!(planes.cursor, CursorOutcome::OnPlane);
                assert_eq!(frame.gpu_work, None, "nothing for the GPU");
                output.flip();
                assert_eq!(plane_pixels(&mut output), picture(&scene), "the new pixels");
            }
            FrameOutcome::Skipped => assert!(shown > 1, "the new picture is shown"),
            other => panic!("a frame or none: {other:?}"),
        }
    }
    assert!(shown > 1, "the pressed picture came, and stayed");
    assert_eq!(output.renderer.frames().len(), frames, "nothing drawn");
    assert!(imports(&output).is_empty());
}

/// A plane that does not take the picture leaves it to the same frame, which draws the pixels
/// it offered where the plane would have shown them, once; and an output that rests from its
/// plane after two refusals composites the picture from its texture.
#[test]
fn a_refused_picture_is_drawn_by_the_same_frame() {
    let (mut fixture, _client) = on_window();
    declare_live(&mut fixture, CursorForm::Replace, 16);
    let id = fixture.output_id();
    let mut output = plane_output(&fixture, id);
    for x in [10.0, 40.0] {
        fixture.pointer_at(x, 20.0);
        (output.state.presenter_mut().chain_mut())
            .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
        let scene = fixture.state_mut().scene_for(id);
        let frames = output.renderer.frames().len();
        let (wish, cursor, _) = output.present(&scene);
        assert_eq!(wish.cursor.path, CursorPath::Plane);
        assert_eq!(cursor, CursorOutcome::NotTaken(NotTakenAt::Test));
        assert_eq!(output.renderer.frames().len(), frames + 1, "one frame");
        let at = rect(x as i32 - 8, 12, 16, 16);
        let drawn = RecordedOp::CursorPixels {
            pixels: picture(&scene),
            dst: at,
        };
        assert_eq!(cursor_ops(&output, frames), [(at, vec![drawn])]);
    }
    assert!(imports(&output).is_empty());

    fixture.pointer_at(70.0, 20.0);
    let scene = fixture.state_mut().scene_for(id);
    let frames = output.renderer.frames().len();
    let (wish, cursor, _) = output.present(&scene);
    assert_eq!(
        wish.cursor.reason,
        CursorReason::Resting(NotTakenAt::Test),
        "two refusals"
    );
    assert_eq!(cursor, CursorOutcome::NotOffered);
    let drawn = cursor_ops(&output, frames);
    assert!(
        matches!(&drawn[..], [(_, ops)] if matches!(ops[..], [RecordedOp::Plane { .. }])),
        "{drawn:?}"
    );
    assert_eq!(imports(&output), [16], "its texture");
}

/// What `output`'s frames from `since` on drew into the cursor tile, by region.
fn cursor_ops(
    output: &PlaneOutput,
    since: usize,
) -> Vec<(Rectangle<i32, Physical>, Vec<RecordedOp>)> {
    let mut draws = Vec::new();
    let mut open: Option<(Rectangle<i32, Physical>, Vec<RecordedOp>)> = None;
    for op in (output.renderer.frames()[since..].iter()).flat_map(|f| &f.ops) {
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

/// Pixels encoded for the plane alone take the place of the picture's there, and a plane that
/// does not take them leaves the picture's own to the frame, which its output's encode follows.
#[test]
fn pixels_for_the_plane_alone_are_not_what_a_refusal_draws() {
    let (mut fixture, _client) = on_window();
    declare_live(&mut fixture, CursorForm::Replace, 16);
    let id = fixture.output_id();
    let mut output = plane_output(&fixture, id);
    let encoded = [0x11; 16 * 16 * 4];
    let memory = MemoryBuffer::from_slice(&encoded, Fourcc::Argb8888, (16, 16));
    let mut scene = fixture.state_mut().scene_for(id);
    scene.encoded_cursor = Some(memory.clone());
    let (_, cursor, drawn) = output.present(&scene);
    assert_eq!(cursor, CursorOutcome::OnPlane);
    assert!(drawn.is_empty(), "{drawn:?}");
    assert_eq!(plane_pixels(&mut output), encoded);

    (output.state.presenter_mut().chain_mut()).refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    fixture.pointer_at(40.0, 20.0);
    let mut scene = fixture.state_mut().scene_for(id);
    scene.encoded_cursor = Some(memory);
    let frames = output.renderer.frames().len();
    let (_, cursor, _) = output.present(&scene);
    assert_eq!(cursor, CursorOutcome::NotTaken(NotTakenAt::Test));
    let at = rect(32, 12, 16, 16);
    let drawn = RecordedOp::CursorPixels {
        pixels: picture(&scene),
        dst: at,
    };
    assert_eq!(cursor_ops(&output, frames), [(at, vec![drawn])]);
}

/// What the plane shows is one texel a physical pixel: at 1.5 a tree has a picture made for it
/// and is on the plane, up to the plane's size; an image declared at scale 1, and a tree whose
/// raster stops at the largest side, are stretched, so the tile composites them.
#[test]
fn a_stretched_picture_is_composited() {
    /// What it is, how it is declared, and its place on the plane.
    type Case = (
        &'static str,
        fn(&mut Fixture),
        Option<Rectangle<i32, Physical>>,
    );
    let cases: [Case; 4] = [
        (
            "a tree",
            |f| declare_live(f, CursorForm::Replace, 16),
            Some(rect(3, 18, 24, 24)),
        ),
        (
            "a tree as large as the plane",
            |f| declare_live(f, CursorForm::Replace, 170),
            Some(rect(-113, -98, 255, 255)),
        ),
        (
            "a tree past the plane",
            |f| declare_live(f, CursorForm::Replace, 172),
            None,
        ),
        (
            "an image at scale 1",
            |f| declare_image(f, CursorForm::Replace),
            None,
        ),
    ];
    for (what, declare, on_plane) in cases {
        let (mut fixture, _client) = on_window();
        fixture.change_output(output_frame(180));
        fixture.pointer_at(10.0, 20.0);
        declare(&mut fixture);
        let id = fixture.output_id();
        let mut output = plane_output(&fixture, id);
        let scene = fixture.state_mut().scene_for(id);
        let (wish, _, drawn) = output.present(&scene);
        assert_eq!(output.on_plane(), on_plane, "{what}");
        if on_plane.is_none() {
            assert_eq!(
                wish.cursor.reason,
                CursorReason::Misfit(CursorMisfit::Scaled),
                "{what}"
            );
        }
        assert_eq!(drawn.len(), usize::from(on_plane.is_none()), "{what}");
    }
}

/// The size it shows at is the picture's own wherever the pointer is: a tree whose side makes a
/// half pixel at the output's scale (17 at 1.5) stays on the plane, at one size, at places that
/// a rectangle's edges round either way.
#[test]
fn a_replacing_cursor_stays_on_the_plane_at_a_half_pixel_side() {
    let (mut fixture, _client) = on_window();
    fixture.change_output(output_frame(180));
    declare_live(&mut fixture, CursorForm::Replace, 17);
    let id = fixture.output_id();
    let mut output = plane_output(&fixture, id);
    for step in 0..60 {
        let x = 119.6 + f64::from(step) * 0.7;
        fixture.pointer_at(x, 130.7);
        let scene = fixture.state_mut().scene_for(id);
        let (wish, _, drawn) = output.present(&scene);
        assert_eq!(wish.cursor.reason, CursorReason::Plane, "at {x}");
        let shown = output.on_plane().map(|shown| (shown.size.w, shown.size.h));
        assert_eq!(shown, Some((26, 26)), "at {x}");
        assert!(drawn.is_empty(), "at {x}: {drawn:?}");
    }
}

/// An output's last column of pixels shows the cursor whatever its scale: 2560 px at 3 are
/// 853.33 logical px, laid out as 853. It shows there on the plane and composited alike, still or
/// live, and is gone one pixel farther.
#[test]
fn a_replacing_cursor_shows_up_to_its_outputs_last_pixel() {
    let frame = OutputFrame::new(
        koke_geom::Point::new(0, 0),
        koke_geom::Size::new(2560, 1440).expect("a mode"),
        koke_geom::Scale120::from_wire(360).expect("a scale"),
        koke_geom::Transform::Normal,
    )
    .expect("an output");
    for (live, on_plane) in [(false, true), (false, false), (true, true), (true, false)] {
        let what = format!("live: {live}, on the plane: {on_plane}");
        let (mut fixture, _client) = on_window();
        fixture.change_output(frame);
        // 2558.7 px, the pixel 2559.
        fixture.pointer_at(852.9, 20.0);
        let id = fixture.output_id();
        let mut output = plane_output(&fixture, id);
        let mut scene_with = |right: f64| {
            let hotspot = Point {
                x: -right / 3.0,
                y: 0.0,
            };
            if live {
                declare_live_at(&mut fixture, CursorForm::Replace, 16, hotspot);
            } else {
                declare_image_at(&mut fixture, CursorForm::Replace, 3, hotspot);
            }
            fixture.state_mut().scene_for(id)
        };
        let scene = scene_with(0.0);
        assert!(scene.cursor_decoration.is_some(), "{what}");
        if !on_plane {
            (output.state.presenter_mut().chain_mut())
                .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
        }
        let (_, _, drawn) = output.present(&scene);
        let at = rect(2559, 60, 48, 48);
        assert_eq!(output.on_plane(), on_plane.then_some(at), "{what}");
        assert_eq!(drawn.len(), usize::from(!on_plane), "{what}");
        for tile in drawn {
            assert!(tile.contains((2559, 60)), "{what}: {tile:?}");
        }
        assert!(scene_with(1.0).cursor_decoration.is_none(), "{what}");
    }
}

/// Across two outputs (1.5 and 1) the cursor is on the plane of each with the picture made for
/// its scale, and neither draws it.
#[test]
fn a_replacing_cursor_across_two_outputs_is_on_the_plane_of_each() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    fixture.pointer_at(1281.0, 100.0);
    declare_live(&mut fixture, CursorForm::Replace, 16);
    let corner = |frame: &OutputFrame| {
        let at = frame.snap(koke_geom::Point::new(1273.0, 92.0));
        at.expect("a place on the output")
    };
    let sides: Vec<i32> = (fixture.output_ids().into_iter())
        .map(|id| {
            let mut output = plane_output(&fixture, id);
            let scene = fixture.state_mut().scene_for(id);
            let (_, cursor, drawn) = output.present(&scene);
            assert_eq!(cursor, CursorOutcome::OnPlane);
            assert!(drawn.is_empty(), "{drawn:?}");
            let shown = output.on_plane().expect("on the plane");
            let at = corner(&output.frame);
            assert_eq!((shown.loc.x, shown.loc.y), (at.x(), at.y()));
            shown.size.w
        })
        .collect();
    assert_eq!(sides, [24, 16], "each output's own picture");
}

/// Beside the seam of two outputs a decoration may reach over it where the plain cursor does
/// not: alone on that output, it is the cursor on its plane, as one that replaces it.
#[test]
fn a_decoration_alone_on_an_output_is_on_its_plane() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    // The right output begins at 1280: the plain cursor ends 7 px before it.
    fixture.pointer_at(1255.0, 100.0);
    declare_live(&mut fixture, CursorForm::Decorate, 64);
    let [_, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let mut output = plane_output(&fixture, right);
    let scene = fixture.state_mut().scene_for(right);
    assert!(scene.cursor.is_none(), "the premise");
    let (wish, cursor, drawn) = output.present(&scene);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert_eq!(wish.scanout.primary, ScanoutReason::NoCandidate);
    assert_eq!(cursor, CursorOutcome::OnPlane);
    assert!(drawn.is_empty(), "{drawn:?}");
    assert_eq!(output.on_plane(), Some(rect(-57, 68, 64, 64)));
}
