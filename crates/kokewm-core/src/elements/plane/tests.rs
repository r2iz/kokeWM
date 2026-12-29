// SPDX-License-Identifier: GPL-3.0-or-later
//! The plane and shape elements under Smithay's real `OutputDamageTracker`: their geometry
//! holds what they draw, an alpha change redraws them, a steady one does not, and rounded
//! corners are never opaque.

use koke_geom::{Affine2, Homography, OutputPhysical, Point, Rect};
use koke_render::ops::{SqueezeLead, TextureColor};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Color32F, ImportMem,
            damage::OutputDamageTracker,
            element::{Element, Id, Kind, render_elements, solid::SolidColorRenderElement},
            utils::CommitCounter,
        },
    },
    utils::{Buffer, Physical, Rectangle, Scale, Transform},
};

use super::{PlaneElement, Sampled, ShapeElement, cropped_src, without_corners};
use crate::elements::effect::{
    EffectRenderer, MeshEffect, MeshPart, MeshShape, PlaneEffect, Radii, RoundedArea, SdfShape,
    ShapePlace, UserBinding, UserShade, UserSurface,
};
use crate::testkit::recording::{
    RecordedOp, RecordingFramebuffer, RecordingRenderer, RecordingTexture,
};

const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn area(l: f64, t: f64, r: f64, b: f64, radii: [f64; 4]) -> RoundedArea {
    RoundedArea {
        rect: Rect::from_edges(l, t, r, b).expect("a rectangle"),
        radii: Radii(radii),
    }
}

render_elements! {
    Scene<R> where R: EffectRenderer;
    Solid = SolidColorRenderElement,
    Plane = PlaneElement<R>,
    Shape = ShapeElement,
    Mesh = super::MeshElement<R>,
}

/// A window's texture on a plane over an opaque background, rendered through a damage
/// tracker on the recording renderer.
struct Harness {
    renderer: RecordingRenderer,
    framebuffer: RecordingFramebuffer,
    tracker: OutputDamageTracker,
    texture: RecordingTexture,
    plane_id: Id,
    background: Id,
}

impl Harness {
    fn new() -> Self {
        let mut renderer = RecordingRenderer::new();
        let texture = renderer
            .import_memory(&[0; 6 * 4 * 4], Fourcc::Argb8888, (6, 4).into(), false)
            .expect("a texture");
        Self {
            renderer,
            framebuffer: RecordingFramebuffer::new((100, 100).into()),
            tracker: OutputDamageTracker::new((100, 100), 1.0, Transform::Normal),
            texture,
            plane_id: Id::new(),
            background: Id::new(),
        }
    }

    fn plane(
        &self,
        commit: usize,
        transform: Homography<OutputPhysical, OutputPhysical>,
        tint: [f32; 4],
    ) -> PlaneElement<RecordingRenderer> {
        PlaneElement::new(
            self.plane_id.clone(),
            CommitCounter::from(commit),
            self.texture.clone(),
            Rectangle::<f64, Buffer>::from_size((6.0, 4.0).into()),
            Transform::Normal,
            PlaneEffect {
                area: area(20.0, 20.0, 60.0, 50.0, [6.0; 4]),
                transform,
                tint,
                color: TextureColor::BLEND_SPACE,
            },
        )
        .expect("a plane that draws")
    }

    /// The planes drawn by a frame of `plane` over the background, with their damage.
    fn render(&mut self, plane: PlaneElement<RecordingRenderer>) -> Vec<RecordedOp> {
        let background = SolidColorRenderElement::new(
            self.background.clone(),
            rect(0, 0, 100, 100),
            CommitCounter::default(),
            Color32F::new(0.2, 0.2, 0.2, 1.0),
            Kind::Unspecified,
        );
        let elements: Vec<Scene<RecordingRenderer>> =
            vec![Scene::from(plane), Scene::from(background)];
        self.tracker
            .render_output(
                &mut self.renderer,
                &mut self.framebuffer,
                1,
                &elements,
                CLEAR,
            )
            .expect("the recording renderer does not fail");
        self.renderer
            .take_frames()
            .into_iter()
            .flat_map(|frame| frame.ops)
            .filter(|op| matches!(op, RecordedOp::Plane { .. }))
            .collect()
    }
}

fn turned() -> Homography<OutputPhysical, OutputPhysical> {
    Affine2::rotation(0.3)
        .about(Point::new(40.0, 35.0))
        .homography()
}

/// G2: a plane element is redrawn when its alpha changes (Smithay's tracker compares the
/// alpha), and when its commit advances with a new map; a steady one draws nothing.
#[test]
fn a_plane_is_redrawn_when_its_alpha_or_map_changes_and_not_otherwise() {
    let mut h = Harness::new();
    let first = h.render(h.plane(0, turned(), [0.5; 4]));
    let [RecordedOp::Plane { effect, dst, .. }] = &first[..] else {
        panic!("the first frame draws the plane: {first:?}");
    };
    assert_eq!(effect.tint, [0.5; 4]);
    assert_eq!(Some(*dst), effect.reach());

    assert_eq!(h.render(h.plane(0, turned(), [0.5; 4])), [], "steady");

    let faded = h.render(h.plane(0, turned(), [0.8; 4]));
    let [RecordedOp::Plane { effect, damage, .. }] = &faded[..] else {
        panic!("an alpha change redraws the plane: {faded:?}");
    };
    assert_eq!(effect.tint, [0.8; 4]);
    assert!(!damage.is_empty());

    let moved = Affine2::rotation(0.5)
        .about(Point::new(40.0, 35.0))
        .homography();
    let again = h.render(h.plane(1, moved, [0.8; 4]));
    assert_eq!(
        again.len(),
        1,
        "a new map with a new commit redraws: {again:?}"
    );
}

#[test]
fn a_turned_planes_damage_stays_inside_its_projected_face() {
    let mut h = Harness::new();
    let mut plane = h.plane(0, turned(), [1.0; 4]);
    let face = ShapePlace {
        map: Affine2::rotation(0.3)
            .about(Point::new(40.0, 35.0))
            .homography(),
        clip: Some(Rect::from_edges(0.0, 0.0, 40.0, 80.0).unwrap()),
    };
    plane.clip_to(face);
    let drawn = h.render(plane);
    let [RecordedOp::Plane { dst, damage, .. }] = drawn.as_slice() else {
        panic!("a clipped plane");
    };
    let inverse = face.map.inverse().unwrap();
    for y in 25..45 {
        for x in 25..55 {
            let p = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
            let inside = face.clip.unwrap().contains_point(inverse.map(p).unwrap());
            let covered = damage
                .iter()
                .filter(|d| d.contains((x - dst.loc.x, y - dst.loc.y)))
                .count();
            assert_eq!(covered, usize::from(inside), "at ({x}, {y})");
        }
    }
}

/// G2: the element's geometry is the plane's reach: its projected corners and a pixel.
#[test]
fn a_planes_geometry_holds_its_projected_corners_and_a_pixel() {
    let h = Harness::new();
    let plane = h.plane(0, turned(), [1.0; 4]);
    let geometry = plane.geometry(Scale::from(1.0));
    let projected = plane.effect().projected().expect("projects");
    let g = geometry.to_f64();
    assert!(g.loc.x <= projected.left() - 1.0 && g.loc.y <= projected.top() - 1.0);
    assert!(g.loc.x + g.size.w >= projected.right() + 1.0);
    assert!(g.loc.y + g.size.h >= projected.bottom() + 1.0);
    assert_eq!(plane.alpha(), 1.0);
    assert!(
        plane.opaque_regions(Scale::from(1.0)).is_empty(),
        "drawn as a plane, blended"
    );
}

#[test]
fn a_plane_draws_on_both_sides_but_must_project() {
    let h = Harness::new();
    let mirrored = Affine2::scaling(-1.0, 1.0)
        .about(Point::new(40.0, 35.0))
        .homography();
    let make = |transform| {
        PlaneElement::<RecordingRenderer>::new(
            Id::new(),
            CommitCounter::default(),
            h.texture.clone(),
            Rectangle::from_size((6.0, 4.0).into()),
            Transform::Normal,
            PlaneEffect {
                area: area(20.0, 20.0, 60.0, 50.0, [0.0; 4]),
                transform,
                tint: [1.0; 4],
                color: TextureColor::BLEND_SPACE,
            },
        )
    };
    assert!(make(mirrored).is_some());
    assert!(make(Affine2::scaling(0.0, 1.0).homography()).is_none());
    let behind = Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.05, 0.0, 1.0]]);
    assert!(make(behind).is_none());
    assert!(make(Homography::identity()).is_some());
}

/// G3: the opaque regions of a window with rounded corners leave out its corner squares, so
/// that the tracker still redraws what shows through the corners (m4-plan 3 の 15).
#[test]
fn rounded_corners_are_left_out_of_the_opaque_regions() {
    let window = Rect::<f64, OutputPhysical>::from_edges(10.0, 10.0, 50.0, 40.0).expect("a rect");
    let opaque = without_corners(&[rect(10, 10, 40, 30)], window, Radii([4.0, 0.0, 6.5, 0.0]));
    let area = |v: &[Rectangle<i32, Physical>]| v.iter().map(|r| r.size.w * r.size.h).sum::<i32>();
    assert_eq!(area(&opaque), 40 * 30 - 4 * 4 - 7 * 7);
    for r in &opaque {
        assert!(!r.overlaps(rect(10, 10, 4, 4)), "{opaque:?}");
        assert!(!r.overlaps(rect(43, 33, 7, 7)), "{opaque:?}");
    }
    assert_eq!(
        without_corners(&[rect(10, 10, 40, 30)], window, Radii::SQUARE),
        [rect(10, 10, 40, 30)]
    );
    assert_eq!(
        area(&without_corners(
            &[rect(10, 10, 40, 30)],
            window,
            Radii([100.0; 4])
        )),
        40 * 30 - 4 * 15 * 15,
        "radii past half the shorter side are fitted to it"
    );
}

/// G3: a shape element reaches its whole shadow (three sigmas and a pixel), and draws it.
#[test]
fn a_shadows_element_reaches_its_whole_shadow() {
    let shadow = SdfShape::Shadow {
        area: area(30.0, 30.0, 70.0, 60.0, [4.0; 4]),
        sigma: 5.0,
        color: Color32F::new(0.0, 0.0, 0.0, 0.44),
        cutout: Some(area(30.0, 30.0, 70.0, 60.0, [4.0; 4])),
    };
    let element = ShapeElement::new(Id::new(), CommitCounter::default(), shadow).expect("draws");
    assert_eq!(element.geometry(Scale::from(1.0)), rect(14, 14, 72, 62));
    let mut renderer = RecordingRenderer::new();
    let mut framebuffer = RecordingFramebuffer::new((100, 100).into());
    let mut tracker = OutputDamageTracker::new((100, 100), 1.0, Transform::Normal);
    let elements: Vec<Scene<RecordingRenderer>> = vec![Scene::from(element)];
    tracker
        .render_output(&mut renderer, &mut framebuffer, 0, &elements, CLEAR)
        .expect("the recording renderer does not fail");
    let drawn: Vec<_> = renderer
        .take_frames()
        .into_iter()
        .flat_map(|f| f.ops)
        .filter(|op| matches!(op, RecordedOp::Sdf { .. }))
        .collect();
    assert_eq!(
        drawn,
        [RecordedOp::Sdf {
            shape: shadow,
            place: ShapePlace::identity(),
            dst: rect(14, 14, 72, 62),
            damage: vec![rect(0, 0, 72, 62)],
        }]
    );
    let none = SdfShape::Border {
        area: area(30.0, 30.0, 70.0, 60.0, [4.0; 4]),
        width: 0.0,
        color: Color32F::new(1.0, 1.0, 1.0, 1.0),
    };
    assert!(ShapeElement::new(Id::new(), CommitCounter::default(), none).is_none());
}

/// m4-plan E12: a shape on a cube's face, seen in perspective and cut off at the face's edge
/// (its clip, in its own units), reaches the image of its reach within the clip and a pixel,
/// and is drawn with its place; one whose clip leaves nothing, or whose map puts a corner
/// behind the eye, draws nothing.
#[test]
fn a_projected_clipped_shapes_element_reaches_its_clipped_image() {
    let fill = SdfShape::Fill {
        area: area(20.0, 20.0, 60.0, 60.0, [0.0; 4]),
        color: Color32F::new(1.0, 1.0, 1.0, 1.0),
    };
    // x' = x / (1 + x / 200): the far side shrinks.
    let tilt = Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.005, 0.0, 1.0]]);
    let clip = Rect::from_edges(0.0, 0.0, 40.0, 100.0).expect("a clip");
    let place = ShapePlace {
        map: tilt,
        clip: Some(clip),
    };
    let element =
        ShapeElement::projected(Id::new(), CommitCounter::default(), fill, place).expect("draws");
    // The reach (19, 19, 61, 61) within the clip, (19, 19, 40, 61), projected: x from
    // 19 / 1.095 = 17.35 to 40 / 1.2 = 33.33, y from 19 / 1.2 = 15.83 to 61 / 1.095 = 55.71;
    // a pixel around, in whole pixels.
    assert_eq!(element.geometry(Scale::from(1.0)), rect(16, 14, 19, 43));
    let mut renderer = RecordingRenderer::new();
    let mut framebuffer = RecordingFramebuffer::new((100, 100).into());
    let mut tracker = OutputDamageTracker::new((100, 100), 1.0, Transform::Normal);
    let elements: Vec<Scene<RecordingRenderer>> = vec![Scene::from(element)];
    tracker
        .render_output(&mut renderer, &mut framebuffer, 0, &elements, CLEAR)
        .expect("the recording renderer does not fail");
    let drawn: Vec<_> = renderer
        .take_frames()
        .into_iter()
        .flat_map(|f| f.ops)
        .filter_map(|op| match op {
            RecordedOp::Sdf { place, .. } => Some(place),
            _ => None,
        })
        .collect();
    assert_eq!(drawn, [place]);
    let outside = ShapePlace {
        map: tilt,
        clip: Some(Rect::from_edges(70.0, 0.0, 90.0, 10.0).expect("a clip")),
    };
    assert!(ShapeElement::projected(Id::new(), CommitCounter::default(), fill, outside).is_none());
    let behind = ShapePlace {
        map: Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.05, 0.0, 1.0]]),
        clip: None,
    };
    assert!(ShapeElement::projected(Id::new(), CommitCounter::default(), fill, behind).is_none());
}

/// m4-plan E12: a surface cut off at a cube face's edge samples the part of its buffer that
/// shows in the part of it left (as Smithay's `CropRenderElement` crops): for a buffer as it
/// is, a quarter turn and a flip, and cut fractionally.
#[test]
fn a_surface_cut_off_samples_the_part_of_its_buffer_left() {
    let geometry = rect(10, 10, 100, 50).to_f64();
    let left = Rect::<f64, OutputPhysical>::from_edges(10.0, 10.0, 60.0, 60.0).expect("left");
    let right = Rect::<f64, OutputPhysical>::from_edges(60.0, 10.0, 110.0, 60.0).expect("right");
    let src = |x: f64, y: f64, w: f64, h: f64| {
        Rectangle::<f64, Buffer>::new((x, y).into(), (w, h).into())
    };
    let landscape = src(0.0, 0.0, 100.0, 50.0);
    let portrait = src(0.0, 0.0, 50.0, 100.0);
    assert_eq!(
        cropped_src(landscape, Transform::Normal, geometry, left),
        src(0.0, 0.0, 50.0, 50.0)
    );
    assert_eq!(
        cropped_src(landscape, Transform::Normal, geometry, right),
        src(50.0, 0.0, 50.0, 50.0)
    );
    assert_eq!(
        cropped_src(portrait, Transform::_90, geometry, left),
        src(0.0, 0.0, 50.0, 50.0)
    );
    assert_eq!(
        cropped_src(portrait, Transform::_90, geometry, right),
        src(0.0, 50.0, 50.0, 50.0)
    );
    assert_eq!(
        cropped_src(landscape, Transform::Flipped, geometry, left),
        src(50.0, 0.0, 50.0, 50.0)
    );
    // A buffer at scale 2 already cropped by its viewport at (8, 4), cut at a third.
    let viewport = src(8.0, 4.0, 200.0, 100.0);
    let third = Rect::<f64, OutputPhysical>::from_edges(10.0, 10.0, 10.0 + 100.0 / 3.0, 60.0)
        .expect("a third");
    let cut = cropped_src(viewport, Transform::Normal, geometry, third);
    assert!(
        (cut.loc.x - 8.0).abs() < 1e-9 && (cut.size.w - 200.0 / 3.0).abs() < 1e-9,
        "{cut:?}"
    );
    assert_eq!((cut.loc.y, cut.size.h), (4.0, 100.0));
}

/// G2: a crossfade element draws its old and new textures into one plane.
#[test]
fn a_crossfade_element_draws_both_textures_into_one_plane() {
    let mut h = Harness::new();
    let new = h
        .renderer
        .import_memory(&[0; 8 * 8 * 4], Fourcc::Argb8888, (8, 8).into(), false)
        .expect("a texture");
    let whole = |w: f64, hh: f64| Rectangle::<f64, Buffer>::from_size((w, hh).into());
    let effect = PlaneEffect {
        area: area(20.0, 20.0, 60.0, 50.0, [0.0; 4]),
        transform: Homography::identity(),
        tint: [1.0; 4],
        color: TextureColor::BLEND_SPACE,
    };
    let element = PlaneElement::crossfade(
        h.plane_id.clone(),
        CommitCounter::default(),
        Sampled {
            texture: h.texture.clone(),
            src: whole(6.0, 4.0),
            transform: Transform::Normal,
        },
        Sampled {
            texture: new.clone(),
            src: whole(8.0, 8.0),
            transform: Transform::_90,
        },
        0.25,
        effect,
    )
    .expect("a plane that draws");
    let elements: Vec<Scene<RecordingRenderer>> = vec![Scene::from(element)];
    h.tracker
        .render_output(&mut h.renderer, &mut h.framebuffer, 0, &elements, CLEAR)
        .expect("the recording renderer does not fail");
    let drawn: Vec<_> = h
        .renderer
        .take_frames()
        .into_iter()
        .flat_map(|f| f.ops)
        .filter(|op| matches!(op, RecordedOp::Crossfade { .. }))
        .collect();
    let [RecordedOp::Crossfade { old, new: n, t, .. }] = &drawn[..] else {
        panic!("{drawn:?}");
    };
    assert_eq!((old.0.id(), n.0.id(), *t), (h.texture.id(), new.id(), 0.25));
    assert_eq!((old.2, n.2), (Transform::Normal, Transform::_90));
}

fn shade() -> UserShade {
    UserShade {
        pipeline: koke_render::UserDrawKey {
            shader: [3; 32],
            vertex: koke_render::UserVertex::Plane,
        },
        time: 0.5,
        scale: 1.5,
        size: [60.0, 45.0, 40.0, 30.0],
        values: koke_render::ops::UserValues::packed(
            &[1.0],
            &[2.0],
            koke_render::UserVertex::Plane,
        )
        .expect("2 values"),
        second: UserBinding::Old,
    }
}

/// G3 (m7-plan 4.7): a plane element with a user's shader draws through `draw_user`, its
/// plane as the surface, its texture at binding 0 and a crossfade's old texture at binding
/// 1, and leaves nothing opaque; a mesh element draws its surface with binding 1 empty.
#[test]
fn an_element_with_a_users_shader_draws_its_surface_through_it() {
    let mut h = Harness::new();
    let plane = h
        .plane(0, Homography::identity(), [1.0; 4])
        .with_user(shade());
    assert!(
        plane
            .opaque_regions(Scale::from(1.0))
            .into_iter()
            .next()
            .is_none(),
        "a shader's output may be translucent"
    );
    let effect = *plane.effect();
    let elements: Vec<Scene<RecordingRenderer>> = vec![Scene::from(plane)];
    h.tracker
        .render_output(&mut h.renderer, &mut h.framebuffer, 0, &elements, CLEAR)
        .expect("the recording renderer does not fail");
    let drawn: Vec<_> = h
        .renderer
        .take_frames()
        .into_iter()
        .flat_map(|f| f.ops)
        .filter(|op| matches!(op, RecordedOp::User { .. }))
        .collect();
    let [
        RecordedOp::User {
            texture,
            second,
            surface,
            shade: drawn_shade,
            ..
        },
    ] = &drawn[..]
    else {
        panic!("{drawn:?}");
    };
    assert_eq!(texture.id(), h.texture.id());
    assert!(second.is_none());
    assert_eq!(*surface, UserSurface::Plane(effect));
    assert_eq!(*drawn_shade, shade());

    let mut h = Harness::new();
    let frame = Rect::from_edges(10.0, 10.0, 50.0, 40.0).expect("a frame");
    let mesh = MeshEffect {
        shape: MeshShape::Squeeze {
            from: frame,
            to: Rect::from_edges(20.0, 80.0, 30.0, 90.0).expect("a target"),
            t: 0.5,
            leads: SqueezeLead::Bottom,
        },
        map: Affine2::identity(),
        part: MeshPart::WHOLE,
        size: koke_geom::Size::new(40.0, 30.0).expect("a size"),
        radii: Radii::SQUARE,
        tint: [1.0; 4],
        adapt: None,
    };
    let element = super::MeshElement::<RecordingRenderer>::new(
        Id::new(),
        CommitCounter::default(),
        Sampled {
            texture: h.texture.clone(),
            src: Rectangle::<f64, Buffer>::from_size((6.0, 4.0).into()),
            transform: Transform::Normal,
        },
        mesh,
    )
    .expect("a mesh that draws")
    .with_user(shade());
    let elements: Vec<Scene<RecordingRenderer>> = vec![Scene::from(element)];
    h.tracker
        .render_output(&mut h.renderer, &mut h.framebuffer, 0, &elements, CLEAR)
        .expect("the recording renderer does not fail");
    let ops: Vec<_> = h
        .renderer
        .take_frames()
        .into_iter()
        .flat_map(|f| f.ops)
        .filter(|op| matches!(op, RecordedOp::User { .. }))
        .collect();
    let [
        RecordedOp::User {
            surface, second, ..
        },
    ] = &ops[..]
    else {
        panic!("{ops:?}");
    };
    assert_eq!(*surface, UserSurface::Mesh(mesh));
    assert!(second.is_none());
}

/// A11 (b): a user's shade leaves the window's own plane as the user draw's surface: a frame
/// whose common budget refuses the draw (koke-render's `resolve_user_draws`, which draws the
/// surface's plane instead: `user_draws_without_a_pipeline_or_past_the_cap_draw_their_
/// fallbacks`) draws the same effect's look without the shader, never another effect's.
#[test]
fn a_users_shade_keeps_the_same_effect_as_what_a_refused_draw_draws() {
    let mut h = Harness::new();
    let plain = *h.plane(0, Homography::identity(), [1.0; 4]).effect();
    let plane = h
        .plane(0, Homography::identity(), [1.0; 4])
        .with_user(shade());
    assert_eq!(*plane.effect(), plain);
    let elements: Vec<Scene<RecordingRenderer>> = vec![Scene::from(plane)];
    h.tracker
        .render_output(&mut h.renderer, &mut h.framebuffer, 0, &elements, CLEAR)
        .expect("the recording renderer does not fail");
    let surfaces: Vec<UserSurface> = (h.renderer.take_frames().into_iter())
        .flat_map(|f| f.ops)
        .filter_map(|op| match op {
            RecordedOp::User { surface, .. } => Some(surface),
            _ => None,
        })
        .collect();
    assert_eq!(surfaces, [UserSurface::Plane(plain)]);
}

/// J-7236 (wave G's JOIN): a plane whose shader reads the backdrop at binding 1 captures what
/// is drawn behind its geometry as it draws, then draws with that capture; a mesh's binding 1
/// stays empty whatever the shade says (a bent surface has no backdrop).
#[test]
fn a_users_shader_reading_the_backdrop_captures_it_at_the_element() {
    let mut h = Harness::new();
    let shade = UserShade {
        second: UserBinding::Backdrop,
        ..shade()
    };
    let plane = h
        .plane(0, Homography::identity(), [1.0; 4])
        .with_user(shade);
    let geometry = plane.geometry(Scale::from(1.0));
    let elements: Vec<Scene<RecordingRenderer>> = vec![Scene::from(plane)];
    h.tracker
        .render_output(&mut h.renderer, &mut h.framebuffer, 0, &elements, CLEAR)
        .expect("the recording renderer does not fail");
    let ops: Vec<_> = h
        .renderer
        .take_frames()
        .into_iter()
        .flat_map(|f| f.ops)
        .filter(|op| {
            matches!(
                op,
                RecordedOp::User { .. } | RecordedOp::CaptureBackdrop { .. }
            )
        })
        .collect();
    let [
        RecordedOp::CaptureBackdrop {
            effect,
            region,
            backdrop: captured,
        },
        RecordedOp::User {
            second, backdrop, ..
        },
    ] = &ops[..]
    else {
        panic!("{ops:?}");
    };
    assert_eq!(*effect, crate::elements::effect::BackdropEffect::Copy);
    assert_eq!(*region, geometry);
    assert!(second.is_none());
    assert_eq!(*backdrop, Some(*captured));
}

/// Judgment-log 146.1: a shaded element's commit takes the bits of its shade, and tells apart
/// exactly what the old text commit did.
#[test]
fn a_shades_commit_commits_apart_what_the_text_told_apart() {
    use crate::elements::commit::oracle::{Moved, assert_commits_like, neighbourhood};

    /// [`super::shade_commit`] before judgment-log 146.1.
    fn old_shade_commit(commit: CommitCounter, shade: &UserShade) -> CommitCounter {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        format!("{commit:?} {shade:?}").hash(&mut hasher);
        CommitCounter::from(hasher.finish() as usize)
    }

    assert_commits_like(
        &neighbourhood(&(CommitCounter::sample(), UserShade::sample())),
        |(commit, shade)| super::shade_commit(*commit, shade),
        |(commit, shade)| old_shade_commit(*commit, shade),
    );
}

/// W8-R3#4: at a fractional scale an opaque side is kept only where it is surely the surface's
/// edge. At 1.25 a surface 7 logical px wide at a whole pixel is drawn 9 px wide: its region
/// x ∈ [2, 7) reaches its edge from inside, and Smithay claims [3, 9) for it; the far side, on
/// the edge with the near side inside, gives up column 8 though the region covers it (the cost
/// of telling the sides apart without the logical region: a pixel drawn under it). A region
/// over all of it keeps all of it, and one past its far edge is cut there; at an integer scale
/// every claim is kept as it is, within the surface.
#[test]
fn an_opaque_side_stays_only_on_the_surfaces_own_edge() {
    use super::surely_opaque;

    let rect = |x, w| Rectangle::<i32, Physical>::new((x, 0).into(), (w, 60).into());
    let geometry = rect(0, 9);
    let fractional = Scale::from(1.25);
    assert_eq!(
        surely_opaque(rect(3, 6), geometry, fractional),
        Some(rect(4, 4)),
        "reaching the far edge from inside: both sides in"
    );
    assert_eq!(
        surely_opaque(rect(0, 9), geometry, fractional),
        Some(geometry),
        "all of it"
    );
    assert_eq!(
        surely_opaque(rect(3, 7), geometry, fractional),
        Some(rect(4, 5)),
        "past the far edge: cut there"
    );
    assert_eq!(
        surely_opaque(rect(3, 7), geometry, Scale::from(2.0)),
        Some(rect(3, 6)),
        "an integer scale: as claimed, within the surface"
    );
}
