// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of a closed window's ghost's glasses on an output (judgment-log 139): drawn right behind
//! the ghost, under the map they were made for, named in the output's effect namespace from the
//! ids the ghost's image keeps; a ghost without glasses is its image alone.

use std::any::Any;
use std::rc::Rc;

use koke_geom::{OutputFrame, Point, Rect, Scale120, Size, Transform};
use smithay::backend::renderer::element::{Element, Id};

use super::GhostGlass;
use crate::app::ui::paint::testing::ghost_glass;
use crate::elements::color::SceneColor;
use crate::elements::effect::SnapshotKey;
use crate::elements::scene::{
    EffectNamespace, OutputElement, SceneGhost, SceneSnapshot, ghost_elements,
};
use crate::elements::ui::aero::{AeroElement, AeroFrame};
use crate::elements::ui::{UiElement, UiPiece};
use crate::input::OutputId;
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};
use crate::wm::WindowId;

/// Judgment-log 139 (D14): the scene draws a closed window's ghost's glass right behind the
/// ghost, under the map it was made for (the one its scene holds), named in the output's
/// effect namespace from the id the ghost's image keeps, also behind an image shown through its
/// client's corners (ADR-040); a ghost without glasses (an undecorated window's) is its image
/// alone.
#[test]
fn a_ghosts_glass_is_drawn_under_its_image_named_in_the_outputs_namespace() {
    use crate::elements::effect::Radii;
    use crate::elements::layer::ClientClip;

    let out = OutputFrame::new(
        Point::new(0, 0),
        Size::new(640, 480).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("an output");
    let key = SnapshotKey(9201);
    let content = (70, 79);
    let mut renderer = RecordingRenderer::new();
    renderer.add_snapshot(key, content.into());
    let glass = ghost_glass(WindowId::from_parts(78, 1), (64, 48), Scale120::ONE);
    let drawn = Rect::new(
        Point::new(300.0, 200.0),
        Size::new(63.0, 71.1).expect("a size"),
    )
    .expect("a rectangle");
    let effects = EffectNamespace::of(OutputId(3));
    let scene_with = |glasses: Vec<GhostGlass>, clip| {
        let mut ghost = SceneGhost {
            key,
            id: Id::new(),
            content: content.into(),
            drawn,
            alpha: 0.5,
            decodes: Vec::new(),
            glass: Default::default(),
            clip,
            look: None,
            hidden: None,
        }
        .with_glasses(glasses.into(), Vec::new(), &out);
        // As the frame's preparation makes them (`app::ui::paint::frames`).
        let frame = AeroFrame::new((640, 480).into(), true);
        let pieces: Vec<UiPiece<RecordingTexture>> = ghost
            .glass
            .map
            .into_iter()
            .flat_map(|map| {
                ghost
                    .glass
                    .glasses
                    .iter()
                    .filter_map(|g| g.glass(key, map, out.scale(), &frame))
                    .collect::<Vec<_>>()
            })
            .map(|g| UiPiece::Glass(Box::new(g)))
            .collect();
        if !pieces.is_empty() {
            ghost.glass.pieces = Some(Rc::new(pieces) as Rc<dyn Any>);
        }
        SceneSnapshot {
            ghosts: vec![ghost],
            effects,
            ..SceneSnapshot::default()
        }
    };

    let scene = scene_with(vec![glass.clone()], None);
    let elements = ghost_elements(&mut renderer, &scene, &out, &SceneColor::default()).elements;
    let [ghost, behind] = elements.as_slice() else {
        panic!("the ghost and its glass: {elements:?}");
    };
    assert!(matches!(ghost, OutputElement::Ghost(_)), "{ghost:?}");
    assert_eq!(
        ghost.id(),
        &effects.id(&scene.ghosts[0].id),
        "the ghost, in front"
    );
    let OutputElement::Ui(UiElement::Aero(aero)) = behind else {
        panic!("its glass behind it: {behind:?}");
    };
    let AeroElement::Glass(drawn_glass) = &**aero else {
        panic!("its glass behind it: {aero:?}");
    };
    assert_eq!(
        behind.id(),
        &effects.id(glass.id()),
        "named in the output's namespace from the id its image keeps"
    );
    assert_eq!(
        drawn_glass.made_under(),
        scene.ghosts[0].glass.map.as_ref().map(|m| &m.map),
        "under the map it was made for"
    );

    let clip = ClientClip {
        rect: smithay::utils::Rectangle::new((3, 28).into(), (64, 48).into()),
        radii: Radii([8.0; 4]),
    };
    let scene = scene_with(vec![glass.clone()], Some(clip));
    let elements = ghost_elements(&mut renderer, &scene, &out, &SceneColor::default()).elements;
    let [OutputElement::Picture(_), behind] = elements.as_slice() else {
        panic!("the client through its corners and its glass: {elements:?}");
    };
    assert_eq!(behind.id(), &effects.id(glass.id()));

    let scene = scene_with(Vec::new(), None);
    let elements = ghost_elements(&mut renderer, &scene, &out, &SceneColor::default()).elements;
    assert!(
        matches!(elements.as_slice(), [OutputElement::Ghost(_)]),
        "its image alone: {elements:?}"
    );
}

/// UB4-7's rest: the ghost of a window's surfaces as they are (not dressed in its decoration,
/// or its composition refused) whose frame rounded its client's corners draws its client box
/// alone through them: one plane of the box (its image's px) mapped where the image is drawn,
/// at the ghost's alpha, rounded as the clip; none of the image square. A ghost without a clip
/// is its image whole, as before.
#[test]
fn a_ghost_of_a_rounded_windows_surfaces_draws_its_client_through_its_corners() {
    use smithay::backend::renderer::damage::OutputDamageTracker;
    use smithay::utils::Rectangle;

    use crate::elements::effect::{Radii, RoundedArea};
    use crate::elements::layer::ClientClip;
    use crate::testkit::recording::{RecordedOp, RecordingFramebuffer};

    let out = OutputFrame::new(
        Point::new(0, 0),
        Size::new(320, 240).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("an output");
    let key = SnapshotKey(9202);
    let content = (80, 60);
    let mut renderer = RecordingRenderer::new();
    let snapshot = renderer.add_snapshot(key, content.into());
    let drawn = Rect::new(
        Point::new(100.0, 50.0),
        Size::new(40.0, 30.0).expect("a size"),
    )
    .expect("a rectangle");
    let radii = Radii([0.0, 0.0, 8.0, 8.0]);
    let clip = ClientClip {
        rect: Rectangle::new((4, 2).into(), (72, 56).into()),
        radii,
    };
    let ghost = |clip| SceneGhost {
        key,
        id: Id::new(),
        content: content.into(),
        drawn,
        alpha: 0.5,
        decodes: Vec::new(),
        glass: Default::default(),
        clip,
        look: None,
        hidden: None,
    };
    let ops_of = |renderer: &mut RecordingRenderer, ghost: SceneGhost| {
        let scene = SceneSnapshot {
            ghosts: vec![ghost],
            effects: EffectNamespace::of(OutputId(3)),
            ..SceneSnapshot::default()
        };
        let elements = ghost_elements(renderer, &scene, &out, &SceneColor::default()).elements;
        let mut framebuffer = RecordingFramebuffer::new((320, 240).into());
        OutputDamageTracker::new((320, 240), 1.0, smithay::utils::Transform::Normal)
            .render_output(
                renderer,
                &mut framebuffer,
                1,
                &elements,
                smithay::backend::renderer::Color32F::new(0.0, 0.0, 0.0, 0.0),
            )
            .expect("the recording renderer does not fail");
        let map = scene.ghosts[0].glass_map(&out).expect("drawn").map;
        let ops: Vec<RecordedOp> = renderer
            .take_frames()
            .into_iter()
            .flat_map(|frame| frame.ops)
            .collect();
        (ops, map)
    };

    let (ops, map) = ops_of(&mut renderer, ghost(Some(clip)));
    let rect = koke_geom::Rect::from_edges(4.0, 2.0, 76.0, 58.0).expect("the client box");
    let through = ops.iter().any(|op| {
        matches!(
            op,
            RecordedOp::Plane { texture, src, effect, .. }
                if *texture == snapshot
                    && *src == Rectangle::new((4.0, 2.0).into(), (72.0, 56.0).into())
                    && effect.area == RoundedArea { rect, radii }
                    && effect.transform == map.homography()
                    && effect.tint == [0.5; 4]
        )
    });
    let square = ops
        .iter()
        .any(|op| matches!(op, RecordedOp::Texture { texture, .. } if *texture == snapshot));
    assert!(
        through && !square,
        "its client through its corners alone (through {through}, square {square}): {ops:?}"
    );

    let (ops, _) = ops_of(&mut renderer, ghost(None));
    assert!(
        ops.iter()
            .any(|op| matches!(op, RecordedOp::Texture { texture, .. } if *texture == snapshot)),
        "without a clip, its image whole: {ops:?}"
    );
}
