// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of a closed window's ghost its close effect bends, turns or shades (the user's decision
//! of 2026-12-26): its image on the mesh or the plane a live window of the same look is drawn
//! on, its glasses through their masks on the same mesh, by the same shader, or mapped with the
//! image on a plane; without the mask it needs, the glass's tint in the image alone.

use std::any::Any;
use std::rc::Rc;

use koke_color::{NamedPrimaries, SurfaceDecode, Tf};
use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_render::ops::{SqueezeLead, UserValues};
use koke_render::{UserDrawKey, UserVertex};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::{Element, Id};
use smithay::utils::{Buffer, Rectangle};

use crate::app::ui::paint::testing::{ghost_glass, ghost_glass_at};
use crate::elements::color::SceneColor;
use crate::elements::commit::oracle::decode;
use crate::elements::effect::{GlassBlur, MeshPart, MeshShape, Radii, SnapshotKey, UserSurface};
use crate::elements::ghost::{GhostGlass, GhostMask};
use crate::elements::layer::ClientClip;
use crate::elements::scene::{
    EffectNamespace, OutputElement, SceneGhost, SceneSnapshot, ghost_elements,
};
use crate::elements::ui::UiPiece;
use crate::elements::ui::aero::{AeroFrame, FrameWindow, GlassHolder, admit_frame};
use crate::fx::{
    GhostLook, ShaderDrawn, ShaderLook, ShaderSecond, Squeeze, Tilt, VisualState, part_of,
};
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
    /// Its decoration's glasses.
    glasses: Vec<GhostGlass>,
    /// What its image covers at rest.
    covers: Rect<f64, GlobalLogical>,
}

impl Case {
    fn of(visual: VisualState) -> Self {
        let glass = ghost_glass(WindowId::from_parts(78, 1), (64, 48), Scale120::ONE);
        Self {
            glasses: vec![glass],
            covers: area(),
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
    /// What each glass the frame let blur takes of the output's blur area, px.
    glasses_read: Vec<u64>,
}

fn drawn(case: Case) -> Drawn {
    let out = out();
    let mut renderer = RecordingRenderer::new();
    let covers = case.covers;
    let content = (covers.width() as i32, covers.height() as i32);
    renderer.add_snapshot(IMAGE, content.into());
    renderer.add_snapshot(MASK, content.into());
    let glasses: Rc<[GhostGlass]> = case.glasses.into();
    let masks: Vec<_> = (glasses.iter())
        .map(|glass| GhostMask::of(glass, case.masked.then_some(MASK)))
        .collect();
    let ids = [Id::new(), masks[0].id.clone()];
    let alpha = case.visual.alpha as f32;
    let part = part_of(covers, case.visual.rest);
    let mut ghost = SceneGhost {
        key: IMAGE,
        id: ids[0].clone(),
        content: content.into(),
        drawn: covers,
        alpha,
        decodes: case.decodes,
        glass: Default::default(),
        clip: case.clip,
        look: Some(GhostLook {
            visual: case.visual,
            area: covers,
            part,
        }),
        hidden: None,
    }
    .with_glasses(glasses.clone(), masks, &out);
    // As the frame's preparation makes and admits them (`app::ui::paint::frames`).
    let mut frame = AeroFrame::new((640, 480).into(), true);
    let mut made: Vec<UiPiece<RecordingTexture>> = (ghost.glass.drawn.iter())
        .flat_map(|drawn| ghost.glass.glasses.iter().map(move |glass| (glass, drawn)))
        .filter_map(|(glass, drawn)| glass.glass(IMAGE, drawn, out.scale(), &frame))
        .map(|glass| UiPiece::Glass(Box::new(glass)))
        .collect();
    let holder = GlassHolder::Window(WindowId::from_parts(78, 1));
    admit_frame(
        &mut frame,
        &mut [FrameWindow {
            holder,
            drawn: true,
            pieces: &mut made,
        }],
    );
    let glasses_read = (made.iter())
        .filter_map(|piece| match piece {
            UiPiece::Glass(glass) if glass.blurs_anew() => Some(glass.read_area()),
            _ => None,
        })
        .collect();
    ghost.glass.pieces = (!made.is_empty()).then(|| Rc::new(made) as Rc<dyn Any>);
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
        glasses_read,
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
    let Drawn {
        elements, ops, ids, ..
    } = drawn(Case::of(squeezed()));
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
            t: 0.25,
            leads: SqueezeLead::Bottom,
        }
    );
    assert_eq!(Some(effect.part), MeshPart::of(physical(area()), frame));
    assert_eq!((effect.size.w(), effect.size.h()), (70.0, 80.0));
    assert_eq!((effect.radii, effect.tint), (Radii::SQUARE, [0.5; 4]));
    let glass = ops.iter().find_map(|op| match op {
        RecordedOp::DrawMeshGlass { mask, effect, .. } => Some((mask.1, *effect)),
        _ => None,
    });
    assert_eq!(glass, Some((whole(CONTENT), effect)), "{ops:?}");
    let blurred = ops.iter().find_map(|op| match op {
        RecordedOp::Glass { glass, .. } => Some(glass.multiply),
        _ => None,
    });
    assert_eq!(blurred.map(|m| m[3]), Some(1.0), "the alpha once: {ops:?}");
}

/// A squeezed window closes from where its last frame drew it: every point of it lies on the
/// ghost's mesh where it lay on the window's. Its rows lead or trail by where the frame rests and
/// where the target is, and each is as far on its way as its place on the window says, whatever
/// px the frame, its image or the target is rounded to (a target beside the middle of the turned
/// frame, which each rounds elsewhere; a low window that rests between two rows of px, on its way
/// to a taskbar far aside).
#[test]
fn a_squeezed_ghosts_points_lie_where_its_windows_did() {
    use crate::elements::scene::{SceneWindow, frame_on_pixels, surface_elements};
    use crate::testkit::client::ShmContents;
    use crate::testkit::fixture::Fixture;

    let square = std::f64::consts::FRAC_PI_2;
    let at = |x: f64, y: f64| rect(x, y, x, y);
    // The scale, the frame, its turn, its target and how far it is on its way.
    let cases = [
        (
            120,
            rect(249.5, 1050.0, 350.5, 1150.0),
            square - 0.00025,
            at(300.0, 1600.0),
            0.25,
        ),
        (
            120,
            rect(249.5, 1050.0, 350.5, 1150.0),
            -square + 0.00025,
            at(300.0, 600.0),
            0.25,
        ),
        (
            150,
            rect(100.4, 100.0, 300.4, 300.0),
            square - 0.00025,
            at(200.4, 700.0),
            0.25,
        ),
        (
            150,
            rect(100.0, 100.4, 300.0, 300.4),
            0.0,
            at(500.0, 200.5),
            0.25,
        ),
        (
            120,
            rect(100.0, 100.49, 500.0, 140.49),
            0.0,
            rect(1740.0, 1040.0, 1800.0, 1080.0),
            0.15,
        ),
        (
            150,
            rect(100.3, 100.3, 501.3, 141.3),
            0.0,
            rect(1740.0, 1040.0, 1800.0, 1080.0),
            0.15,
        ),
    ];
    for (wire, rest, rotation, into, t) in cases {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let (width, height) = (rest.width().round() as i32, rest.height().round() as i32);
        let contents = ShmContents::SizedPattern { width, height };
        fixture
            .map_toplevel_with(&mut client, contents, |_, _| Ok(()))
            .expect("a toplevel");
        let window = (fixture.state().windows().iter().next())
            .map(|(_, record)| record.window().clone())
            .expect("one window");
        let size = Size::new(2400, 2000).expect("a size");
        let scale = Scale120::from_wire(wire).expect("a scale");
        let out =
            OutputFrame::new(Point::new(0, 0), size, scale, Transform::Normal).expect("an output");
        let k = scale.as_f64();
        let visual = VisualState {
            rotation,
            squeeze: Some(Squeeze { into, t }),
            ..VisualState::identity(rest)
        };
        let px = |logical: f64| (logical * k).round();
        let content = (px(rest.width()) as i32, px(rest.height()) as i32);
        let covers = Size::new(f64::from(content.0) / k, f64::from(content.1) / k).expect("a size");
        let on_the_pixels = Point::new(px(rest.left()) / k, px(rest.top()) / k);
        // As its last frame laid its image on its frame.
        let (image, tree) = (
            Rect::from_edges(0.0, 0.0, px(rest.width()), px(rest.height())),
            (0, 0),
        );
        let frame = frame_on_pixels(&window, false, rest.origin(), rest, tree.into(), scale);
        let part = part_of(image.expect("a rectangle"), frame.expect("a rectangle"));
        // Undressed, its image lies where the window did; dressed, on the output's pixels.
        for origin in [rest.origin(), on_the_pixels] {
            let area = Rect::new(origin, covers).expect("a rectangle");
            let ghost = SceneGhost {
                key: IMAGE,
                id: Id::new(),
                content: content.into(),
                drawn: area,
                alpha: 1.0,
                decodes: Vec::new(),
                glass: Default::default(),
                clip: None,
                look: Some(GhostLook {
                    visual: visual.clone(),
                    area,
                    part,
                }),
                hidden: None,
            };
            let live = SceneWindow {
                window: window.clone(),
                loc: rest.origin(),
                decoration: None,
                visual: Some(visual.clone()),
                layer: None,
                crossfade: None,
            };
            let mut renderer = RecordingRenderer::new();
            renderer.add_snapshot(IMAGE, content.into());
            let mut drawn = |windows, ghosts| {
                let scene = SceneSnapshot {
                    windows,
                    ghosts,
                    ..SceneSnapshot::default()
                };
                let color = SceneColor::default();
                surface_elements(&mut renderer, &scene, &out, &color).elements
            };
            let (window, ghost) = (drawn(vec![live], vec![]), drawn(vec![], vec![ghost]));
            let surface = |elements: &[OutputElement<RecordingRenderer>]| {
                let [OutputElement::Mesh(mesh)] = elements else {
                    panic!("one mesh: {elements:?}");
                };
                mesh.effect().surface()
            };
            let (window, ghost) = (surface(&window), surface(&ghost));
            let reach = visual.on_the_mesh(rest).expect("drawn");
            for v in 0..=8 {
                for u in [0.0, 0.5, 1.0] {
                    let v = f64::from(v) / 8.0;
                    let (a, b) = (window.point(u, v), ghost.point(u, v));
                    assert!(
                        (a.x() - b.x()).abs() <= 1e-6 && (a.y() - b.y()).abs() <= 1e-6,
                        "{rest:?} at {k}, its image at {origin:?}: ({u}, {v}) at {a:?} and {b:?}"
                    );
                    let held = (reach.left() * k - 1.0..=reach.right() * k + 1.0).contains(&a.x())
                        && (reach.top() * k - 1.0..=reach.bottom() * k + 1.0).contains(&a.y());
                    assert!(held, "{rest:?} at {k}: {a:?} past {reach:?}");
                }
            }
        }
    }
}

/// The blurs that `ops` ask for.
fn blurs(ops: &[RecordedOp]) -> impl Iterator<Item = GlassBlur> {
    ops.iter().filter_map(|op| match op {
        RecordedOp::Glass { glass, .. } => Some(*glass),
        _ => None,
    })
}

/// The blurs of a bent ghost take of the output's blur area what they read: each of a few small
/// glasses that lie apart in a window blurs under its own part of the mesh; under all of it where
/// a user's shader draws the mesh, and the one the area has no room for is not blurred.
#[test]
fn a_bent_ghosts_glasses_blur_within_the_outputs_area() {
    use crate::elements::ui::aero::{area as area_of, reach, read_region};

    let small = |x| ghost_glass_at(Rectangle::new((x, 0).into(), (100, 24).into()), 4.0);
    let window = rect(20.0, 20.0, 620.0, 460.0);
    let into = rect(320.0, 480.0, 320.0, 480.0);
    let output = 640 * 480;
    for (what, shader, blurred, most) in [
        ("the mesh", None, 3, output / 4),
        ("a shader", Some(shader(UserVertex::Mesh)), 2, output),
    ] {
        let case = Case {
            glasses: [0, 200, 400].map(small).into(),
            covers: window,
            ..Case::of(VisualState {
                squeeze: Some(Squeeze { into, t: 0.01 }),
                shader,
                ..VisualState::identity(window)
            })
        };
        let Drawn {
            ops, glasses_read, ..
        } = drawn(case);
        let read = blurs(&ops).map(|glass| {
            let output = Rectangle::from_size((640, 480).into());
            read_region(glass.region, reach(glass.radius), output).map_or(0, area_of)
        });
        // Drawn from the back.
        let mut read: Vec<u64> = read.collect();
        read.reverse();
        assert_eq!(read, glasses_read, "{what}: what each took");
        assert_eq!(read.len(), blurred, "{what}: {read:?}");
        assert!(read.iter().all(|read| *read <= most), "{what}: {read:?}");
        assert!(read.iter().sum::<u64>() <= 2 * output, "{what}: {read:?}");
    }
}

/// A glass that rests off the output is blurred where the mesh brings it onto it.
#[test]
fn a_glass_from_past_the_output_blurs_where_the_mesh_brings_it() {
    let window = rect(-500.0, 100.0, 100.0, 300.0);
    let glass = ghost_glass_at(Rectangle::new((10, 80).into(), (40, 40).into()), 4.0);
    let half_turn = |turned: bool| {
        let case = Case {
            glasses: vec![glass.clone()],
            covers: window,
            ..Case::of(VisualState {
                rotation: if turned { std::f64::consts::PI } else { 0.0 },
                squeeze: Some(Squeeze {
                    into: rect(-300.0, 480.0, -300.0, 480.0),
                    t: 0.001,
                }),
                ..VisualState::identity(window)
            })
        };
        let ops = drawn(case).ops;
        blurs(&ops).map(|glass| glass.region).collect::<Vec<_>>()
    };
    assert_eq!(half_turn(false), [], "it stays off the output");
    // The window's middle is at -200, 200: its left end comes to the output's x of 50 to 90.
    let made = half_turn(true);
    let [region] = made[..] else {
        panic!("turned onto the output: {made:?}");
    };
    let glass = Rectangle::new((52, 182).into(), (36, 36).into());
    assert!(region.contains_rect(glass), "{region:?} holds {glass:?}");
    assert!(region.size.w < 320 && region.size.h < 240, "{region:?}");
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
        matches!(op, RecordedOp::DrawShadedGlass { surface: UserSurface::Mesh(on), shade: by, .. }
            if *on == effect && *by == shade)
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

/// A turned ghost is its image on the turned plane of its window, with its glass on the same
/// plane behind it, at the ghost's alpha, as a live window's is; it needs no mask.
#[test]
fn a_turned_ghost_and_its_glass_are_on_its_windows_plane() {
    let turned = VisualState {
        rotation: std::f64::consts::FRAC_PI_2,
        ..faded()
    };
    let Drawn { elements, ops, .. } = drawn(Case {
        masked: false,
        ..Case::of(turned)
    });
    let [OutputElement::Picture(_), OutputElement::Ui(_)] = elements.as_slice() else {
        panic!("its image and its glass behind it: {elements:?}");
    };
    let glass = ops.iter().find_map(|op| match op {
        RecordedOp::DrawGlass { area, place, .. } => Some(place.map.project(area.rect)),
        _ => None,
    });
    let glass = glass.unwrap_or_else(|| panic!("its glass: {ops:?}"));
    let glass = glass.expect("in front of the viewer").bounds();
    let blurred = ops.iter().find_map(|op| match op {
        RecordedOp::Glass { glass, .. } => Some((glass.region, glass.multiply)),
        _ => None,
    });
    let (region, multiply) = blurred.expect("a blur");
    assert_eq!(multiply, [0.5; 4], "at the ghost's alpha");
    assert!(
        f64::from(region.loc.x) <= glass.left()
            && f64::from(region.loc.y) <= glass.top()
            && f64::from(region.loc.x + region.size.w) >= glass.right()
            && f64::from(region.loc.y + region.size.h) >= glass.bottom(),
        "under all that it draws: {region:?}, {glass:?}"
    );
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
    let image = bounds.grown(1e-6).expect("a little more");
    assert_eq!(glass.intersection(&image), Some(glass), "within its image");
}

/// A ghost turned in depth is on its window's plane whole: its image, its glass with the blur
/// under all of it, its client alone through its corners.
#[test]
fn a_tilted_ghost_and_its_glass_are_on_its_windows_plane() {
    let close = |a: Rect<f64, _>, b: Rect<f64, _>, by: f64| {
        let edges = |r: Rect<f64, _>| [r.left(), r.top(), r.right(), r.bottom()];
        (edges(a).into_iter().zip(edges(b))).all(|(a, b)| (a - b).abs() <= by)
    };
    for (yaw, pitch) in [(0.8, -0.4), (std::f64::consts::PI - 0.5, 0.2)] {
        let tilted = || VisualState {
            tilt: Tilt::default().rotated(yaw, pitch),
            rotation: 0.3,
            ..faded()
        };
        let there = |part: Rect<f64, GlobalLogical>| {
            let quad = tilted().projection().project(part);
            let to = quad.expect("in front of the viewer").bounds();
            Rect::from_edges(to.left(), to.top(), to.right(), to.bottom()).expect("a rectangle")
        };
        let Drawn { elements, ops, .. } = drawn(Case {
            masked: false,
            ..Case::of(tilted())
        });
        let [OutputElement::Picture(_), OutputElement::Ui(_)] = elements.as_slice() else {
            panic!("its image and its glass behind it: {elements:?}");
        };
        let plane = |ops: &[RecordedOp]| {
            let plane = ops.iter().find_map(|op| match op {
                RecordedOp::Plane { effect, .. } => Some(*effect),
                _ => None,
            });
            plane.unwrap_or_else(|| panic!("a plane: {ops:?}"))
        };
        let image = plane(&ops);
        let bounds = image.projected().expect("in front of the viewer");
        assert!(close(bounds, there(area()), 1e-6), "{bounds:?}");
        assert_eq!(image.tint, [0.5; 4]);
        let glass = ops.iter().find_map(|op| match op {
            RecordedOp::DrawGlass { area, place, .. } => Some(place.map.project(area.rect)),
            _ => None,
        });
        let glass = glass.unwrap_or_else(|| panic!("its glass: {ops:?}"));
        let glass = glass.expect("in front of the viewer").bounds();
        let region = blurs(&ops).next().expect("a blur").region;
        assert!(
            f64::from(region.loc.x) <= glass.left()
                && f64::from(region.loc.y) <= glass.top()
                && f64::from(region.loc.x + region.size.w) >= glass.right()
                && f64::from(region.loc.y + region.size.h) >= glass.bottom(),
            "under all that it draws: {region:?}, {glass:?}"
        );

        let radii = Radii([8.0; 4]);
        let clip = Some(ClientClip {
            rect: Rectangle::new((5, 15).into(), (60, 60).into()),
            radii,
        });
        let alone = plane(
            &drawn(Case {
                clip,
                ..Case::of(tilted())
            })
            .ops,
        );
        assert_eq!(alone.area.radii, radii);
        let bounds = alone.projected().expect("in front of the viewer");
        let client = rect(305.0, 215.0, 365.0, 275.0);
        assert!(close(bounds, there(client), 1e-6), "{bounds:?}");
    }
}

/// A plane's shader draws a ghost's image, and its glass's mask with the same values, so that the
/// blur stays where the shader keeps the window. One that reads what is behind the window would
/// find nothing behind a mask: its glass, as one without a mask, is its tint in the image alone.
#[test]
fn a_planes_shader_draws_a_ghost_and_its_glasss_mask() {
    let shaded = |second| VisualState {
        shader: Some(ShaderLook {
            second,
            ..shader(UserVertex::Plane)
        }),
        ..faded()
    };
    let user = |ops: &[RecordedOp]| {
        ops.iter().find_map(|op| match op {
            RecordedOp::User {
                surface: UserSurface::Plane(effect),
                shade,
                ..
            } => Some((*effect, *shade)),
            _ => None,
        })
    };
    let Drawn { elements, ops, .. } = drawn(Case::of(shaded(None)));
    let [OutputElement::Picture(_), OutputElement::Ui(_)] = elements.as_slice() else {
        panic!("its image and its glass behind it: {elements:?}");
    };
    let (effect, shade) = user(&ops).unwrap_or_else(|| panic!("by the shader: {ops:?}"));
    let glass = ops.iter().any(|op| {
        matches!(op, RecordedOp::DrawShadedGlass { surface: UserSurface::Plane(on), shade: by, .. }
            if *on == effect && *by == shade)
    });
    assert!(glass, "by the same shader: {ops:?}");

    let without_a_mask = Case {
        masked: false,
        ..Case::of(shaded(None))
    };
    for case in [
        Case::of(shaded(Some(ShaderSecond::Backdrop))),
        without_a_mask,
    ] {
        let Drawn { elements, ops, .. } = drawn(case);
        let [OutputElement::Picture(_)] = elements.as_slice() else {
            panic!("its image alone: {elements:?}");
        };
        assert!(user(&ops).is_some(), "by the shader: {ops:?}");
    }
}

/// ADR-045: a ghost hidden from the captures is black where its image would be, whatever its
/// effect draws it on: its image, its glass's mask and the blur in it are not drawn at all.
#[test]
fn a_withheld_ghost_is_black_on_a_mesh_a_plane_and_by_a_shader() {
    let turned = VisualState {
        rotation: std::f64::consts::FRAC_PI_4,
        ..faded()
    };
    let tilted = VisualState {
        tilt: Tilt::default().rotated(0.8, -0.4),
        ..turned.clone()
    };
    let shaded = |visual: VisualState, vertex| VisualState {
        shader: Some(shader(vertex)),
        ..visual
    };
    for visual in [
        squeezed(),
        turned,
        tilted,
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
