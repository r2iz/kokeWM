// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of a closed window's ghost its close effect bends, turns or shades (the user's decision
//! of 2026-12-26): its image on the mesh or the plane a live window of the same look is drawn
//! on, its glasses through their masks on the same mesh, by the same shader; without a mask,
//! and on a plane, the glass's tint in the image alone.

use std::any::Any;
use std::rc::Rc;

use koke_color::{NamedPrimaries, SurfaceDecode, Tf};
use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_render::{UserDrawKey, UserVertex, ops::UserValues};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::{Element, Id};
use smithay::utils::{Buffer, Rectangle};

use crate::app::ui::paint::testing::ghost_glass;
use crate::elements::color::SceneColor;
use crate::elements::commit::oracle::decode;
use crate::elements::effect::{MeshPart, MeshShape, Radii, SnapshotKey, UserSurface};
use crate::elements::ghost::{GhostGlass, GhostMask};
use crate::elements::layer::ClientClip;
use crate::elements::scene::{
    EffectNamespace, OutputElement, SceneGhost, SceneSnapshot, ghost_elements,
};
use crate::elements::ui::UiPiece;
use crate::elements::ui::aero::AeroFrame;
use crate::fx::{GhostLook, ShaderDrawn, ShaderLook, Squeeze, VisualState};
use crate::input::OutputId;
use crate::testkit::recording::{
    RecordedOp, RecordingFramebuffer, RecordingRenderer, RecordingTexture,
};
use crate::wm::WindowId;

/// The ghost's image and its glass's mask, of [`CONTENT`] px.
const IMAGE: SnapshotKey = SnapshotKey(9301);
const MASK: SnapshotKey = SnapshotKey(9302);
const CONTENT: (i32, i32) = (70, 80);
const EFFECTS: OutputId = OutputId(3);

fn rect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

/// An output of 640 × 480 at scale 1.
fn out() -> OutputFrame {
    let size = Size::new(640, 480).expect("a size");
    OutputFrame::new(Point::new(0, 0), size, Scale120::ONE, Transform::Normal).expect("an output")
}

/// What the ghost's image covers at rest, 5 px past its window's frame on each side.
fn area() -> Rect<f64, GlobalLogical> {
    rect(300.0, 200.0, 370.0, 280.0)
}

/// Its window's frame at rest at an alpha of ½.
fn faded() -> VisualState {
    VisualState {
        alpha: 0.5,
        ..VisualState::identity(rect(305.0, 205.0, 365.0, 275.0))
    }
}

/// [`faded`] squeezed a quarter into a box at the output's bottom.
fn squeezed() -> VisualState {
    let into = rect(100.0, 460.0, 140.0, 480.0);
    VisualState {
        squeeze: Some(Squeeze { into, t: 0.25 }),
        ..faded()
    }
}

/// PQ content of BT.2020 primaries: a decode the output adapts.
fn pq() -> SurfaceDecode {
    decode(Tf::St2084Pq, NamedPrimaries::Bt2020, None)
}

/// A user's shader of `vertex`'s kind, as the app resolved it for the frame.
fn shader(vertex: UserVertex) -> ShaderLook {
    ShaderLook {
        key: [9; 32],
        effect: 1,
        values: Vec::new(),
        time: 0.25,
        second: None,
        drawn: Some(ShaderDrawn {
            pipeline: UserDrawKey {
                shader: [9; 32],
                vertex,
            },
            values: UserValues::packed(&[0.5], &[], vertex).expect("a value"),
        }),
    }
}

/// The ghost of a glass window drawn as `visual`, with the mask of its glass if `masked`, hidden
/// from the captures if `withheld`.
struct Case {
    visual: VisualState,
    masked: bool,
    withheld: bool,
    clip: Option<ClientClip>,
    decodes: Vec<SurfaceDecode>,
}

impl Case {
    fn of(visual: VisualState) -> Self {
        Self {
            visual,
            masked: true,
            withheld: false,
            clip: None,
            decodes: Vec::new(),
        }
    }
}

/// What an output's frame makes of `case`'s ghost: its elements and what they draw, back to
/// front; and the ids of the ghost and of its mask.
struct Drawn {
    elements: Vec<OutputElement<RecordingRenderer>>,
    ops: Vec<RecordedOp>,
    ids: [Id; 2],
}

fn drawn(case: Case) -> Drawn {
    let out = out();
    let mut renderer = RecordingRenderer::new();
    renderer.add_snapshot(IMAGE, CONTENT.into());
    renderer.add_snapshot(MASK, CONTENT.into());
    let glass = ghost_glass(WindowId::from_parts(78, 1), (64, 48), Scale120::ONE);
    let mask = GhostMask::of(&glass, MASK);
    let ids = [Id::new(), mask.id.clone()];
    let glasses: Rc<[GhostGlass]> = [glass].into();
    let alpha = case.visual.alpha as f32;
    let mut ghost = SceneGhost {
        key: IMAGE,
        id: ids[0].clone(),
        content: CONTENT.into(),
        drawn: area(),
        alpha,
        decodes: case.decodes,
        glass: Default::default(),
        clip: case.clip,
        look: Some(GhostLook {
            visual: case.visual,
            area: area(),
        }),
        hidden: None,
    }
    .with_glasses(
        glasses.clone(),
        case.masked.then_some(mask).into_iter().collect(),
        &out,
    );
    // As the frame's preparation makes them (`app::ui::paint::frames`).
    let frame = AeroFrame::new((640, 480).into(), true);
    let made = ghost.glass.map.and_then(|map| {
        let glass = glasses[0].glass(IMAGE, map, out.scale(), &frame)?;
        Some(vec![UiPiece::<RecordingTexture>::Glass(Box::new(glass))])
    });
    ghost.glass.pieces = made.map(|pieces| Rc::new(pieces) as Rc<dyn Any>);
    let effects = EffectNamespace::of(EFFECTS);
    let scene = SceneSnapshot {
        ghosts: vec![ghost],
        effects,
        ..SceneSnapshot::default()
    };
    let mut color = SceneColor::default();
    if case.withheld {
        color.withheld.ghost(IMAGE);
    }
    let elements = ghost_elements(&mut renderer, &scene, &out, &color).elements;
    let mut framebuffer = RecordingFramebuffer::new((640, 480).into());
    OutputDamageTracker::new((640, 480), 1.0, smithay::utils::Transform::Normal)
        .render_output(
            &mut renderer,
            &mut framebuffer,
            1,
            &elements,
            smithay::backend::renderer::Color32F::new(0.0, 0.0, 0.0, 0.0),
        )
        .expect("the recording renderer does not fail");
    let frames = renderer.take_frames().into_iter();
    Drawn {
        elements,
        ops: frames.flat_map(|frame| frame.ops).collect(),
        ids: ids.map(|id| effects.id(&id)),
    }
}

/// The image of `size` px whole.
fn whole((w, h): (i32, i32)) -> Rectangle<f64, Buffer> {
    Rectangle::from_size((f64::from(w), f64::from(h)).into())
}

/// A squeezed ghost is its image on the mesh its window would be on: the window's frame
/// squeezed into the target, the image over its own part of it (past the frame, its shadow),
/// at the ghost's alpha. Its glass blurs on the same mesh through its mask, the alpha taken
/// once: the mesh's tint has it, the blur none.
#[test]
fn a_squeezed_ghost_and_its_glass_are_on_one_mesh() {
    let Drawn { elements, ops, ids } = drawn(Case::of(squeezed()));
    let [OutputElement::Mesh(_), OutputElement::Ui(_)] = elements.as_slice() else {
        panic!("its image and its glass behind it: {elements:?}");
    };
    assert_eq!([elements[0].id(), elements[1].id()], [&ids[0], &ids[1]]);
    let image = ops.iter().find_map(|op| match op {
        RecordedOp::Mesh { src, effect, .. } => Some((*src, *effect)),
        _ => None,
    });
    let (src, effect) = image.unwrap_or_else(|| panic!("a mesh: {ops:?}"));
    assert_eq!(src, whole(CONTENT));
    let physical = |r: Rect<f64, GlobalLogical>| {
        Rect::from_edges(r.left(), r.top(), r.right(), r.bottom()).expect("a rectangle")
    };
    let frame = physical(faded().rest);
    assert_eq!(
        effect.shape,
        MeshShape::Squeeze {
            from: frame,
            to: Rect::from_edges(100.0, 460.0, 140.0, 480.0).expect("a rectangle"),
            t: 0.25
        }
    );
    assert_eq!(Some(effect.part), MeshPart::of(physical(area()), frame));
    assert_eq!((effect.size.w(), effect.size.h()), (70.0, 80.0));
    assert_eq!((effect.radii, effect.tint), (Radii::SQUARE, [0.5; 4]));
    let glass = ops.iter().find_map(|op| match op {
        RecordedOp::DrawMeshGlass {
            mask,
            effect,
            shade,
            ..
        } => Some((mask.1, *effect, *shade)),
        _ => None,
    });
    assert_eq!(glass, Some((whole(CONTENT), effect, None)), "{ops:?}");
    let blurred = ops.iter().find_map(|op| match op {
        RecordedOp::Glass { glass, .. } => Some(glass.multiply),
        _ => None,
    });
    assert_eq!(blurred.map(|m| m[3]), Some(1.0), "the alpha once: {ops:?}");
}

/// A glass without its mask (the pool refused it, or koke-render dropped its draw) draws no
/// blur on the mesh: its tint is in the image.
#[test]
fn a_squeezed_ghosts_glass_without_a_mask_is_its_tint_alone() {
    let case = Case {
        masked: false,
        ..Case::of(squeezed())
    };
    let Drawn { elements, .. } = drawn(case);
    let [OutputElement::Mesh(_)] = elements.as_slice() else {
        panic!("its image alone: {elements:?}");
    };
}

/// A user's shader of the mesh's kind draws the ghost's image and its glass's mask with the
/// same values; none is drawn where the image needs color adaptation, or shows its client
/// alone through its corners, which the shader would not keep: the bend without it.
#[test]
fn a_users_shader_draws_a_squeezed_ghost_and_its_glasss_mask() {
    let shaded = || {
        Case::of(VisualState {
            shader: Some(shader(UserVertex::Mesh)),
            ..squeezed()
        })
    };
    let user = |ops: &[RecordedOp]| {
        ops.iter().find_map(|op| match op {
            RecordedOp::User {
                surface: UserSurface::Mesh(effect),
                shade,
                ..
            } => Some((*effect, *shade)),
            _ => None,
        })
    };
    let Drawn { ops, .. } = drawn(shaded());
    let (effect, shade) = user(&ops).unwrap_or_else(|| panic!("the shader's image: {ops:?}"));
    assert_eq!(shade.size, [60.0, 70.0, 60.0, 70.0], "its window's frame");
    let glass = ops.iter().any(|op| {
        matches!(op, RecordedOp::DrawMeshGlass { effect: on, shade: by, .. }
            if *on == effect && *by == Some(shade))
    });
    assert!(glass, "by the same shader: {ops:?}");

    let radii = Radii([8.0; 4]);
    let clipped = Case {
        clip: Some(ClientClip {
            rect: Rectangle::new((5, 15).into(), (60, 60).into()),
            radii,
        }),
        ..shaded()
    };
    let Drawn { ops, .. } = drawn(clipped);
    assert_eq!(user(&ops), None, "{ops:?}");
    let client = ops.iter().find_map(|op| match op {
        RecordedOp::Mesh { src, effect, .. } => Some((*src, effect.radii, effect.size)),
        _ => None,
    });
    let size = Size::new(60.0, 60.0).expect("a size");
    assert_eq!(
        client,
        Some((
            Rectangle::new((5.0, 15.0).into(), (60.0, 60.0).into()),
            radii,
            size
        )),
        "its client through its corners: {ops:?}"
    );

    let managed = Case {
        decodes: vec![pq()],
        ..shaded()
    };
    let Drawn { ops, .. } = drawn(managed);
    assert_eq!(user(&ops), None, "{ops:?}");
    let adapted = (ops.iter())
        .any(|op| matches!(op, RecordedOp::Mesh { effect, .. } if effect.adapt.is_some()));
    assert!(adapted, "in its color on the mesh: {ops:?}");
}

/// A turned ghost is its image on the turned plane of its window, and one a plane's shader
/// draws is on its window's plane by that shader; neither blurs, as a live window's glass does
/// not (its tint is in the image).
#[test]
fn a_turned_or_plane_shaded_ghost_is_on_its_windows_plane() {
    let turned = VisualState {
        rotation: std::f64::consts::FRAC_PI_2,
        ..faded()
    };
    let Drawn { elements, ops, .. } = drawn(Case::of(turned));
    let [OutputElement::Picture(_)] = elements.as_slice() else {
        panic!("its image alone: {elements:?}");
    };
    let plane = ops.iter().find_map(|op| match op {
        RecordedOp::Plane { effect, .. } => Some(*effect),
        _ => None,
    });
    let plane = plane.unwrap_or_else(|| panic!("a plane: {ops:?}"));
    let bounds = plane.projected().expect("in front of the viewer");
    // 70 × 80 px turned by a quarter about its frame's middle, (335, 240).
    for (got, want) in [
        (bounds.left(), 295.0),
        (bounds.top(), 205.0),
        (bounds.right(), 375.0),
        (bounds.bottom(), 275.0),
    ] {
        assert!((got - want).abs() < 1e-6, "{bounds:?}");
    }
    assert_eq!(plane.tint, [0.5; 4]);

    let shaded = VisualState {
        shader: Some(shader(UserVertex::Plane)),
        ..faded()
    };
    let Drawn { elements, ops, .. } = drawn(Case::of(shaded));
    let [OutputElement::Picture(_)] = elements.as_slice() else {
        panic!("its image alone: {elements:?}");
    };
    let user = ops.iter().any(|op| {
        matches!(
            op,
            RecordedOp::User {
                surface: UserSurface::Plane(_),
                ..
            }
        )
    });
    assert!(user, "by the shader: {ops:?}");
}

/// ADR-045: a ghost hidden from the captures is black where its image would be, whatever its
/// effect draws it on: its image, its glass's mask and the blur in it are not drawn at all.
#[test]
fn a_withheld_ghost_is_black_on_a_mesh_a_plane_and_by_a_shader() {
    let turned = VisualState {
        rotation: std::f64::consts::FRAC_PI_4,
        ..faded()
    };
    let shaded = |visual: VisualState, vertex| VisualState {
        shader: Some(shader(vertex)),
        ..visual
    };
    for visual in [
        squeezed(),
        turned,
        shaded(squeezed(), UserVertex::Mesh),
        shaded(faded(), UserVertex::Plane),
    ] {
        let shown = drawn(Case::of(visual.clone()));
        let black = drawn(Case {
            withheld: true,
            ..Case::of(visual.clone())
        });
        let [OutputElement::Solid(over)] = black.elements.as_slice() else {
            panic!("{visual:?}: black alone: {:?}", black.elements);
        };
        let scale = smithay::utils::Scale::from(1.0);
        assert_eq!(over.geometry(scale), shown.elements[0].geometry(scale));
        let nothing_else = (black.ops.iter())
            .all(|op| matches!(op, RecordedOp::Clear { .. } | RecordedOp::Solid { .. }));
        assert!(nothing_else, "{visual:?}: {:?}", black.ops);
    }
}
