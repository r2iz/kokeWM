// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of a live cursor in the cursor tile (m8-plan 3.2's tile and plane rows, J-8437; the forms
//! of `tile_tests` and `plane_tests`): a picture that changes under a still pointer is drawn
//! again in the tile alone, where it is, while the plain cursor stays on its plane; when the
//! plane does not take the plain cursor, the frame composites both once; each new picture is a
//! new import whose texture takes the old one's place (the overlay cache holds one); and after a
//! device's loss the same CPU picture is imported again on the new one.

use std::rc::Rc;

use koke_color::OutputColor;
use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_policy::contract::{CursorDecl, CursorLive, CursorLook, Point};
use smithay::utils::{Physical, Rectangle};

use super::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use super::plane_tests::{PlaneOutput, on_window};
use crate::elements::overlay::{OverlayCache, output_elements_at};
use crate::output::planes::CursorPath;
use crate::output::{CursorOutcome, NotTakenAt};
use crate::testkit::fake_scanout::PlaneRefusal;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::testkit::recording::{RecordedOp, RecordingRenderer};

/// The policy declares a live cursor decorating the plain one everywhere: a 16 px red box half
/// transparent while pressed, its hotspot at (8, 8).
fn declare_live(fixture: &mut Fixture) {
    let root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(16.0)),
            height: Some(UiLength::Px(16.0)),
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
    let decl = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: Point { x: 8.0, y: 8.0 },
        scope: CursorScope::Everywhere,
        form: CursorForm::Decorate,
        brightness: 1.0,
        live: Some(CursorLive { buttons: 0 }),
    };
    let cursor = CursorDeclaration::of(CursorId(1), &decl).expect("a look");
    fixture
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// The cursor tiles the frames from `since` on drew: each region and its ops.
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

/// The damage of the frames from `since` on, absolute.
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

/// J-8437: pressed under a still pointer, the live picture changes from the frame after the
/// press: that frame draws it again in the tile alone, its damage within its rectangle (grown by
/// the plane's pixel of edge), while the plain cursor stays on its plane.
#[test]
fn a_picture_that_changes_under_a_still_pointer_is_drawn_again_in_its_tile() {
    let (mut fixture, _client) = on_window();
    declare_live(&mut fixture);
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let mut output = PlaneOutput::new(frame);
    let scene = fixture.state_mut().scene_for(id);
    output.settle(&scene);

    fixture.button(BTN_LEFT, true);
    let behind = fixture.state_mut().scene_for(id);
    output.settle(&behind);
    let frames = output.renderer.frames().len();
    let pressed = fixture.state_mut().scene_for(id);
    let (wish, cursor, _) = output.present(&pressed);
    assert_eq!(wish.cursor.path, CursorPath::Plane);
    assert_eq!(
        cursor,
        CursorOutcome::OnPlane,
        "the plain cursor on its plane"
    );
    let draws = tile_draws(&output, frames);
    let [(_, ops)] = &draws[..] else {
        panic!("the live picture alone in the tile: {draws:?}");
    };
    assert!(matches!(ops[..], [RecordedOp::Plane { .. }]), "{ops:?}");
    let around = rect(1, 11, 18, 18);
    let damaged = damage(&output, frames);
    assert!(!damaged.is_empty(), "drawn again");
    for d in &damaged {
        assert!(
            around.contains_rect(*d),
            "{d:?} past {around:?}: {damaged:?}"
        );
    }
}

/// m5a-plan P1 with a live cursor: when the plane does not take the plain cursor, the frame
/// composites the live picture and the plain cursor over it in the tile, once each.
#[test]
fn a_refused_plane_composites_both_once() {
    let (mut fixture, _client) = on_window();
    declare_live(&mut fixture);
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
    let (_, cursor, _) = output.present(&scene);
    assert_eq!(cursor, CursorOutcome::NotTaken(NotTakenAt::Test));
    let draws = tile_draws(&output, frames);
    let [(_, under), (_, over)] = &draws[..] else {
        panic!("the live picture, then the plain cursor: {draws:?}");
    };
    assert!(matches!(under[..], [RecordedOp::Plane { .. }]), "{under:?}");
    assert!(matches!(over[..], [RecordedOp::Texture { .. }]), "{over:?}");
}

/// Each new picture is imported once, as a new element of the one overlay key: the overlay
/// cache holds one texture of it however many pictures came (its old one let go); and after a
/// device's loss (`OverlayCache::forget_images`) the same CPU picture (one `Rc`) is imported
/// again on the new device.
#[test]
fn each_picture_is_imported_once_and_again_after_a_loss() {
    let (mut fixture, _client) = on_window();
    declare_live(&mut fixture);
    let id = fixture.output_id();
    let frame = fixture.state().output_frame(id).expect("the output");
    let target = OutputColor::Sdr.adapt_target().expect("a target");
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let imports = |renderer: &RecordingRenderer| {
        renderer
            .resource_ops()
            .iter()
            .filter(|op| matches!(op, RecordedOp::ImportMemory { size, .. } if size.w == 16))
            .count()
    };
    let mut pictures = Vec::new();
    for press in [true, false, true, false, true] {
        fixture.button(BTN_LEFT, press);
        for _ in 0..2 {
            let scene = fixture.state_mut().scene_for(id);
            let _ = output_elements_at(&mut renderer, &scene, &frame, &mut cache, target)
                .expect("elements");
            let picture = scene.cursor_decoration.expect("drawn").picture.pixels;
            if !pictures.iter().any(|p: &Rc<[u8]>| Rc::ptr_eq(p, &picture)) {
                pictures.push(picture);
            }
        }
        assert_eq!(cache.len(), 2, "the plain cursor's and the live one's");
    }
    assert_eq!(pictures.len(), 2, "the rest and the pressed picture, kept");
    assert_eq!(imports(&renderer), 5, "a new picture shown is imported");

    cache.forget_images();
    let mut new_device = RecordingRenderer::new();
    let scene = fixture.state_mut().scene_for(id);
    let shown = scene
        .cursor_decoration
        .as_ref()
        .expect("drawn")
        .picture
        .pixels
        .clone();
    assert!(Rc::ptr_eq(&shown, &pictures[0]), "the same CPU picture");
    let _ =
        output_elements_at(&mut new_device, &scene, &frame, &mut cache, target).expect("elements");
    assert_eq!(imports(&new_device), 1, "imported again on the new device");
}
