// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 of the bent layers (m6-plan U9's row): a window fx bends with its UI decoration wants
//! its bent layer until the effect ends, and then goes back to the direct draw path; the
//! mesh bends the bent layer alone (a layer that cannot be had leaves M4's path); the pieces
//! lie in the layer as on the output, moved by whole px, a glass as its tint; the glass under
//! the layer takes the user's shader that draws the mesh, if one does; the pointer
//! hits the decoration on its rest rectangle while it bends.

use std::rc::Rc;

use koke_geom::{OutputFrame, Point, Scale120};
use koke_render::ops::UserValues;
use koke_render::{UserDrawKey, UserVertex};
use koke_resource::census::Census;
use koke_time::Clock as _;
use koke_ui::{Backdrop, Color, Fill, Gradient, Shadow, Stop, Style};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem as _;
use smithay::backend::renderer::element::{Element, Id};
use smithay::utils::{Rectangle, Scale, Transform};

use super::bent_windows;
use super::testing::{INSETS, aero_pieces, after, fling, framed, rect, ssd};
use crate::app::clock::MonotonicClock;
use crate::app::color::planned_colors;
use crate::app::policy::images::{ImageBudget, ImageStore};
use crate::app::ui::paint::decorations::{UiPaint, UiShows};
use crate::app::ui::paint::frames::{AtRest, attach};
use crate::app::ui::paint::images::ImageCopy;
use crate::app::ui::paint::testing::RecordingStore;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::testing::library;
use crate::elements::effect::{MeshPart, SnapshotKey};
use crate::elements::overlay::{OverlayCache, output_elements, redacted_elements};
use crate::elements::scene::{
    OutputElement, SceneCrossfade, SceneSample, SceneSnapshot, SceneWindowLayer,
};
use crate::elements::ui::aero::{GlassDrawn, MaskReach};
use crate::elements::ui::{UiElement, UiPiece, bent_elements, ui_elements};
use crate::elements::withheld::Withheld;
use crate::fx::{ShaderDrawn, ShaderLook};
use crate::geom_bridge::rect_to_smithay;
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordingRenderer, RecordingTexture};
use crate::wm::WindowId;

/// The white window's client area.
const SIZE: (i32, i32) = (64, 48);
/// The frame's color: opaque red.
const RED: Color = Color(0xFF00_00FF);

/// The draw path of a test, of the recording renderer's textures.
struct Draw {
    paint: UiPaint<RecordingTexture>,
    images: ImageStore<ImageCopy<RecordingTexture>>,
    store: RecordingStore,
}

impl Draw {
    fn new() -> Self {
        let census = Census::default();
        Self {
            paint: UiPaint::new(&census, library()),
            images: ImageStore::new(&census, ImageBudget::PLAN),
            store: RecordingStore::default(),
        }
    }

    /// Makes `scene`'s pieces as the runtime does (the decorations of these tests have no
    /// text: nothing waits for the worker).
    fn attach(&mut self, fixture: &Fixture, scene: &mut SceneSnapshot) {
        let id = fixture.output_id();
        let out = fixture.state().output_frame(id).expect("the output");
        attach(
            &mut self.paint,
            &mut self.images,
            &self.store,
            id,
            &out,
            scene,
            &AtRest,
            None,
        );
    }
}

/// A fixture with a white window kokeWM decorates, its UI decoration `revision` published to
/// the state's draw path and to `draw`'s.
fn decorated(revision: impl Fn() -> UiSceneRevision) -> (Fixture, WindowId, Draw) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client, SIZE);
    // The client lives with the fixture's display for the test.
    std::mem::forget(client);
    fixture
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(revision())));
    let mut draw = Draw::new();
    draw.paint
        .published(window, Some(UiShows::Decoration(revision())));
    (fixture, window, draw)
}

fn frame_revision() -> UiSceneRevision {
    framed((SIZE.0 as u32, SIZE.1 as u32), RED, None)
}

/// The scene of the fixture's output at `target`, its decorations' pieces made by `draw`.
fn scene_at(fixture: &mut Fixture, draw: &mut Draw, target: koke_time::MonoTime) -> SceneSnapshot {
    let id = fixture.output_id();
    let mut scene = fixture.state_mut().scene_at(id, target);
    draw.attach(fixture, &mut scene);
    scene
}

/// A stand-in of a window's bent layer: a recording texture covering `rect` (the surface
/// tree's physical space).
fn stand_in(
    renderer: &mut RecordingRenderer,
    rect: Rectangle<i32, smithay::utils::Physical>,
) -> SceneWindowLayer {
    let (w, h) = (rect.size.w, rect.size.h);
    let texture = renderer
        .import_memory(
            &vec![255; usize::try_from(4 * w * h).expect("a size")],
            Fourcc::Argb8888,
            (w, h).into(),
            false,
        )
        .expect("a texture");
    SceneWindowLayer {
        id: Id::new(),
        texture: Rc::new(texture),
        rect,
        scale: Scale120::ONE,
        revision: 1,
    }
}

/// Where the mesh of `scene`'s window may draw any of its bent layer: what the frame has its
/// glasses blur ([`GlassDrawn::Masked`]).
fn mask_region(
    scene: &SceneSnapshot,
    out: &OutputFrame,
) -> Rectangle<i32, smithay::utils::Physical> {
    let window = &scene.windows[0];
    let rest = window.visual.as_ref().expect("it bends").rest;
    let picture = out.rect_to_physical(rest).expect("a rectangle");
    let GlassDrawn::Masked(reach) = window.glass_drawn(out, Some(picture.to_f64())) else {
        panic!("through its masks");
    };
    reach.of(rect_to_smithay(picture)).expect("drawn")
}

/// Drawn through their masks, anywhere on the output of [`aero_pieces`].
fn masked() -> GlassDrawn {
    GlassDrawn::Masked(MaskReach::Anywhere(Rectangle::from_size((400, 300).into())))
}

fn kinds(elements: &[OutputElement<RecordingRenderer>]) -> Vec<&'static str> {
    elements
        .iter()
        .map(|e| match e {
            OutputElement::Mesh(_) => "mesh",
            OutputElement::Ui(_) => "ui",
            OutputElement::Surface(_) | OutputElement::Plane(_) | OutputElement::Effect(_) => {
                "surface"
            }
            _ => "other",
        })
        .collect()
}

/// m6-plan U9: a window fx wobbles with its UI decoration's pieces made wants its bent layer
/// while it wobbles; once it rests it wants none (the decoration goes back to the direct
/// path); a window of the theme's decoration never wants one.
#[test]
fn a_bending_window_wants_its_bent_layer_until_its_effect_ends() {
    let (mut fixture, window, mut draw) = decorated(frame_revision);
    let id = fixture.output_id();
    let start = MonotonicClock.now();
    let scene = scene_at(&mut fixture, &mut draw, start);
    assert!(
        bent_windows(&scene, &planned_colors()).is_empty(),
        "at rest: the direct path"
    );

    let from = fixture.state().windows().rect(window).expect("its frame");
    let to = rect(
        from.left() + 80.0,
        from.top() + 40.0,
        from.width(),
        from.height(),
    );
    fling(&mut fixture, window, from, to, start, true);
    let scene = scene_at(&mut fixture, &mut draw, after(start, 40));
    assert!(
        scene.windows[0]
            .visual
            .as_ref()
            .is_some_and(|v| v.mesh.is_some()),
        "it wobbles"
    );
    assert_eq!(bent_windows(&scene, &planned_colors()), [0]);

    // Its pieces not made: nothing to bend with it yet.
    let unmade = fixture.state_mut().scene_at(id, after(start, 40));
    assert!(bent_windows(&unmade, &planned_colors()).is_empty());

    let mut target = after(start, 40);
    while fixture.state_mut().fx_mut().needs_frame(id) {
        target = after(target, 16);
        let _ = scene_at(&mut fixture, &mut draw, target);
        assert!(target < after(start, 4000), "it rests within 4 s");
    }
    let scene = scene_at(&mut fixture, &mut draw, after(target, 16));
    assert!(scene.windows[0].visual.is_none(), "at rest");
    assert!(
        bent_windows(&scene, &planned_colors()).is_empty(),
        "the direct path again"
    );

    // The theme's decoration (no UI decoration) is bent as M4 bends it.
    fixture.state_mut().ui_paint.forget_window(window);
    let start = MonotonicClock.now();
    fling(&mut fixture, window, to, from, start, true);
    let scene = fixture.state_mut().scene_at(id, after(start, 40));
    assert!(scene.windows[0].visual.is_some(), "it wobbles");
    assert!(bent_windows(&scene, &planned_colors()).is_empty());
}

/// While the window bends, the mesh draws its bent layer alone, over the part of its frame
/// the layer covers (its surfaces and decoration are in it); without the layer (one that
/// could not be had) the decoration is drawn on its own, as M4 draws it; at rest it is drawn
/// where it lies, by the direct path.
#[test]
fn the_mesh_bends_the_bent_layer_alone_and_the_direct_path_comes_back_at_rest() {
    let (mut fixture, window, mut draw) = decorated(frame_revision);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let start = MonotonicClock.now();
    let from = fixture.state().windows().rect(window).expect("its frame");
    let to = rect(
        from.left() + 80.0,
        from.top() + 40.0,
        from.width(),
        from.height(),
    );
    fling(&mut fixture, window, from, to, start, true);
    let mut scene = scene_at(&mut fixture, &mut draw, after(start, 40));
    let mut renderer = RecordingRenderer::new();

    // The frame: the decoration's box, 3 px left of and 28 px above the client's corner.
    let (l, t) = (i32::from(INSETS.left as u16), i32::from(INSETS.top as u16));
    let box_size = (
        SIZE.0 + l + INSETS.right as i32,
        SIZE.1 + t + INSETS.bottom as i32,
    );
    let layer = stand_in(
        &mut renderer,
        Rectangle::new((-l, -t).into(), box_size.into()),
    );
    let layer_id = layer.id.clone();
    let ui = scene.windows[0]
        .decoration
        .as_mut()
        .map(|d| &mut d.ui)
        .expect("a UI decoration");
    ui.bent = Some(layer);
    let bent = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    assert_eq!(kinds(&bent), ["mesh"], "{bent:?}");
    let OutputElement::Mesh(mesh) = &bent[0] else {
        unreachable!()
    };
    assert_ne!(
        *mesh.id(),
        layer_id,
        "named in the output's effect namespace"
    );
    assert_eq!(
        (mesh.effect().size.w(), mesh.effect().size.h()),
        (f64::from(box_size.0), f64::from(box_size.1)),
        "the layer's plane"
    );
    let MeshPart { u, v } = mesh.effect().part;
    for (got, want) in [(u, [0.0, 1.0]), (v, [0.0, 1.0])] {
        assert!(
            (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
            "the layer covers the frame: {got:?}"
        );
    }

    // A layer of another scale is not this frame's: M4's path.
    if let Some(ui) = scene.windows[0].decoration.as_mut().map(|d| &mut d.ui) {
        ui.bent = ui.bent.take().map(|l| SceneWindowLayer {
            scale: Scale120::from_wire(180).expect("a scale"),
            ..l
        });
    }
    let other = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    assert!(kinds(&other).contains(&"ui"), "{other:?}");
    if let Some(ui) = scene.windows[0].decoration.as_mut().map(|d| &mut d.ui) {
        ui.bent = None;
    }
    let alone = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    let kinds_alone = kinds(&alone);
    assert!(
        kinds_alone.contains(&"mesh") && kinds_alone.contains(&"ui"),
        "the surface bent, the decoration on its own: {kinds_alone:?}"
    );

    let mut target = after(start, 40);
    while fixture.state_mut().fx_mut().needs_frame(id) {
        target = after(target, 16);
        let _ = scene_at(&mut fixture, &mut draw, target);
        assert!(target < after(start, 4000), "it rests within 4 s");
    }
    let rested = scene_at(&mut fixture, &mut draw, after(target, 16));
    let plain = output_elements(&mut renderer, &rested, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    assert_eq!(kinds(&plain), ["surface", "ui"], "{plain:?}");
}

/// A window that cross-fades while it wobbles goes on its plane, which its glasses are made for:
/// it wants no bent layer, and while its new contents cannot be had it is drawn as it is on that
/// plane with its decoration, bent by no mesh.
#[test]
fn a_crossfade_without_its_new_contents_is_drawn_on_the_windows_plane() {
    let (_fixture, mut scene, out, mut renderer) = bent_glass_scene();
    assert_eq!(bent_windows(&scene, &planned_colors()), [0], "it wobbles");
    let picture = scene.windows[0].visual.as_ref().expect("it wobbles").rest;
    let picture = out.rect_to_physical(picture).expect("a rectangle").to_f64();
    scene.windows[0].crossfade = Some(SceneCrossfade {
        old: SceneSample {
            key: SnapshotKey(9301),
            src: Rectangle::from_size((64.0, 48.0).into()),
            revision: 0,
            decodes: Vec::new(),
        },
        new: None,
        id: Id::new(),
        t: 0.5,
        old_clip: None,
    });
    assert!(bent_windows(&scene, &planned_colors()).is_empty());
    let drawn = scene.windows[0].glass_drawn(&out, Some(picture));
    assert!(matches!(drawn, GlassDrawn::Mapped(_)), "{drawn:?}");
    let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    let kinds = kinds(&elements);
    assert!(
        kinds.contains(&"surface") && kinds.contains(&"ui") && !kinds.contains(&"mesh"),
        "{elements:?}"
    );
}

/// A bent window's glass (the user's request of 2026-11-16): with its mask, the glass is
/// drawn under the bent layer on the same mesh (its blur over the mesh's bounds, blurred
/// before the mesh draws the mask's glass, the layer over it); without one (its glasses do
/// not blur: their tints, in the layer, are drawn alone) the mesh draws the layer alone.
#[test]
fn a_bent_windows_glass_is_drawn_on_its_mesh_under_its_bent_layer() {
    use crate::elements::effect::GlassBlur;
    use crate::elements::scene::SceneBentGlass;
    use crate::elements::ui::aero::AeroElement;
    use crate::testkit::recording::{RecordedOp, RecordingFramebuffer};
    use smithay::backend::renderer::damage::OutputDamageTracker;

    let (mut fixture, window, mut draw) = decorated(frame_revision);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let start = MonotonicClock.now();
    let from = fixture.state().windows().rect(window).expect("its frame");
    let to = rect(
        from.left() + 80.0,
        from.top() + 40.0,
        from.width(),
        from.height(),
    );
    fling(&mut fixture, window, from, to, start, true);
    let mut scene = scene_at(&mut fixture, &mut draw, after(start, 40));
    let mut renderer = RecordingRenderer::new();
    let (l, t) = (INSETS.left as i32, INSETS.top as i32);
    let box_size = (
        SIZE.0 + l + INSETS.right as i32,
        SIZE.1 + t + INSETS.bottom as i32,
    );
    let rect_of = Rectangle::new((-l, -t).into(), box_size.into());
    let layer = stand_in(&mut renderer, rect_of);
    let mask = stand_in(&mut renderer, rect_of);
    let blur = GlassBlur {
        id: 7,
        region: mask_region(&scene, &out),
        radius: 6.0,
        saturation: 1.0,
        multiply: [1.0; 4],
        epoch: 0,
    };
    let ui = scene.windows[0]
        .decoration
        .as_mut()
        .map(|d| &mut d.ui)
        .expect("a UI decoration");
    ui.bent = Some(layer);
    ui.bent_glasses = vec![SceneBentGlass {
        mask,
        blur,
        commit: Default::default(),
    }];
    let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    assert_eq!(kinds(&elements), ["mesh", "ui"], "{elements:?}");
    let (OutputElement::Mesh(mesh), OutputElement::Ui(UiElement::Aero(glass))) =
        (&elements[0], &elements[1])
    else {
        unreachable!()
    };
    let AeroElement::BentGlass(glass) = &**glass else {
        panic!("a bent glass: {glass:?}");
    };
    let reach = mesh.effect().reach().expect("a reach");
    assert_eq!(
        glass.blur().region,
        blur.region,
        "what the frame made it for"
    );
    assert!(blur.region.contains_rect(reach), "all that the mesh draws");
    assert_eq!(glass.blur().id, 7, "under its glass's id");
    assert!(glass.is_framebuffer_effect());
    let size = out.physical_size();
    let shown = reach
        .intersection(Rectangle::from_size((size.w(), size.h()).into()))
        .expect("on the output");
    let read = glass.geometry(Scale::from(1.0));
    assert!(
        read.contains_rect(shown) && read != shown,
        "it reads what the blur reaches on the output: {read:?} {shown:?}"
    );

    let size = out.mode_size();
    let mut framebuffer = RecordingFramebuffer::new((size.w(), size.h()).into());
    let mut tracker = OutputDamageTracker::new((size.w(), size.h()), 1.0, Transform::Normal);
    tracker
        .render_output(
            &mut renderer,
            &mut framebuffer,
            0,
            &elements,
            smithay::backend::renderer::Color32F::new(0.0, 0.0, 0.0, 1.0),
        )
        .expect("the recording renderer does not fail");
    let ops = &renderer.frames().last().expect("a frame").ops;
    let at = |what: fn(&RecordedOp) -> bool| ops.iter().position(what);
    let blurred = at(|op| matches!(op, RecordedOp::Glass { glass, .. } if glass.id == 7));
    let on_mesh = at(|op| matches!(op, RecordedOp::DrawMeshGlass { .. }));
    let layer = at(|op| matches!(op, RecordedOp::Mesh { .. }));
    assert!(
        blurred < on_mesh && on_mesh < layer && blurred.is_some(),
        "blurred, drawn on the mesh, then the layer: {ops:?}"
    );
    let Some(RecordedOp::DrawMeshGlass { effect, .. }) = on_mesh.map(|i| &ops[i]) else {
        unreachable!()
    };
    assert_eq!(effect, mesh.effect(), "the layer's mesh");

    if let Some(ui) = scene.windows[0].decoration.as_mut().map(|d| &mut d.ui) {
        ui.bent_glasses.clear();
    }
    let alone = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    assert_eq!(kinds(&alone), ["mesh"], "the tint alone: {alone:?}");
}

/// A scene in which the fixture's white window wobbles, its bent layer and the mask of one
/// glass (blur id 7) stood in for as `WindowLayers::attach_bent` gives them; the fixture (the
/// window lives with it), the output's frame and the renderer of the stand-ins.
fn bent_glass_scene() -> (Fixture, SceneSnapshot, OutputFrame, RecordingRenderer) {
    use crate::elements::effect::GlassBlur;
    use crate::elements::scene::SceneBentGlass;

    let (mut fixture, window, mut draw) = decorated(frame_revision);
    let id = fixture.output_id();
    let out = fixture.state().output_frame(id).expect("the output");
    let start = MonotonicClock.now();
    let from = fixture.state().windows().rect(window).expect("its frame");
    let to = rect(
        from.left() + 80.0,
        from.top() + 40.0,
        from.width(),
        from.height(),
    );
    fling(&mut fixture, window, from, to, start, true);
    let mut scene = scene_at(&mut fixture, &mut draw, after(start, 40));
    let mut renderer = RecordingRenderer::new();
    let (l, t) = (INSETS.left as i32, INSETS.top as i32);
    let box_size = (
        SIZE.0 + l + INSETS.right as i32,
        SIZE.1 + t + INSETS.bottom as i32,
    );
    let rect_of = Rectangle::new((-l, -t).into(), box_size.into());
    let layer = stand_in(&mut renderer, rect_of);
    let mask = stand_in(&mut renderer, rect_of);
    let region = mask_region(&scene, &out);
    let ui = scene.windows[0]
        .decoration
        .as_mut()
        .map(|d| &mut d.ui)
        .expect("a UI decoration");
    ui.bent = Some(layer);
    ui.bent_glasses = vec![SceneBentGlass {
        mask,
        blur: GlassBlur {
            id: 7,
            region,
            radius: 6.0,
            saturation: 1.0,
            multiply: [1.0; 4],
            epoch: 0,
        },
        commit: Default::default(),
    }];
    (fixture, scene, out, renderer)
}

/// A user's shader as the app resolves it for a frame (m7-plan 4.7): drawn by its pipeline of
/// `vertex`'s kind, or, for `None`, not drawn (A11: the effect's look is drawn without it).
fn user_look(vertex: Option<UserVertex>) -> ShaderLook {
    ShaderLook {
        key: [9; 32],
        effect: 1,
        values: Vec::new(),
        time: 0.25,
        second: None,
        drawn: vertex.map(|vertex| ShaderDrawn {
            pipeline: UserDrawKey {
                shader: [9; 32],
                vertex,
            },
            values: UserValues::packed(&[], &[], vertex).expect("no values"),
        }),
    }
}

/// Window 0 of `scene`, which wobbles, drawn with `look` (a user's shader, if any).
fn shade(scene: &mut SceneSnapshot, look: Option<ShaderLook>) {
    scene.windows[0].visual.as_mut().expect("it wobbles").shader = look;
}

/// What the recording renderer draws of `elements` on the output of `out`.
fn drawn_ops(
    renderer: &mut RecordingRenderer,
    out: &OutputFrame,
    elements: &[OutputElement<RecordingRenderer>],
) -> Vec<crate::testkit::recording::RecordedOp> {
    use crate::testkit::recording::RecordingFramebuffer;
    use smithay::backend::renderer::damage::OutputDamageTracker;

    let size = out.mode_size();
    let mut framebuffer = RecordingFramebuffer::new((size.w(), size.h()).into());
    let mut tracker = OutputDamageTracker::new((size.w(), size.h()), 1.0, Transform::Normal);
    tracker
        .render_output(
            renderer,
            &mut framebuffer,
            0,
            elements,
            smithay::backend::renderer::Color32F::new(0.0, 0.0, 0.0, 1.0),
        )
        .expect("the recording renderer does not fail");
    renderer.frames().last().expect("a frame").ops.clone()
}

/// ADR-045: a window hidden from the captures is black in their scene while fx bends it, with a
/// user's shader or without. Nothing of it is drawn there: not its bent layer, nor the mask of
/// its glass, nor the blur in it.
#[test]
fn a_withheld_bent_window_is_black_with_its_glass() {
    for look in [None, Some(user_look(Some(UserVertex::Mesh)))] {
        let shaded = look.is_some();
        let (_fixture, mut scene, out, mut renderer) = bent_glass_scene();
        shade(&mut scene, look);
        let mut withheld = Withheld::default();
        let toplevel = scene.windows[0].window.toplevel().expect("a toplevel");
        withheld.root(toplevel.wl_surface().clone());
        let mut drawn = |withheld: &Withheld| {
            redacted_elements(
                &mut renderer,
                &scene,
                withheld,
                &out,
                &mut OverlayCache::new(),
                koke_color::AdaptTarget::sdr(),
            )
            .expect("the elements")
            .elements
        };
        let shown = drawn(&Withheld::default());
        assert_eq!(kinds(&shown), ["mesh", "ui"], "shader: {shaded}");
        let black = drawn(&withheld);
        let [OutputElement::Solid(over)] = black.as_slice() else {
            panic!("black alone (shader: {shaded}): {black:?}");
        };
        let scale = Scale::from(1.0);
        assert_eq!(over.geometry(scale), shown[0].geometry(scale));
        assert!(over.color().is_opaque(), "{:?}", over.color());
    }
}

/// While a user's shader draws a bent window's mesh, it draws the mask of the glass under the
/// bent layer too, on the same surface with the same values: the blur stays where the shader
/// keeps the window, and none is left where it makes the window clear (J-8077; until 2026-12-27
/// no glass was drawn at all: Q29, J-8271).
#[test]
fn a_users_shader_draws_the_mask_of_the_glass_under_the_bent_layer_it_draws() {
    use crate::elements::effect::UserSurface;
    use crate::testkit::recording::RecordedOp;

    let (_fixture, mut scene, out, mut renderer) = bent_glass_scene();
    shade(&mut scene, Some(user_look(Some(UserVertex::Mesh))));
    let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    assert_eq!(kinds(&elements), ["mesh", "ui"], "its glass: {elements:?}");
    let ops = drawn_ops(&mut renderer, &out, &elements);
    let window = ops.iter().position(|op| {
        matches!(
            op,
            RecordedOp::User {
                surface: UserSurface::Mesh(_),
                ..
            }
        )
    });
    let glass = (ops.iter()).position(|op| matches!(op, RecordedOp::DrawShadedGlass { .. }));
    let (Some(window), Some(glass)) = (window, glass) else {
        panic!("the shader's window and its glass: {ops:?}");
    };
    assert!(glass < window, "under the window: {ops:?}");
    let (
        RecordedOp::User {
            surface: UserSurface::Mesh(on),
            shade: drawn,
            ..
        },
        RecordedOp::DrawShadedGlass {
            surface: UserSurface::Mesh(effect),
            shade,
            ..
        },
    ) = (&ops[window], &ops[glass])
    else {
        panic!("both on the mesh: {ops:?}");
    };
    assert_eq!((effect, shade), (on, drawn));
}

/// A shader whose values change draws the window and the mask of its glass again, on a mesh
/// that stays where it is: both elements' commits follow the values.
#[test]
fn a_shaders_values_draw_its_windows_glass_again() {
    let (_fixture, mut scene, out, mut renderer) = bent_glass_scene();
    let mut commits = |value: f32| {
        let mut look = user_look(Some(UserVertex::Mesh));
        let drawn = look.drawn.as_mut().expect("drawn");
        drawn.values = UserValues::packed(&[value], &[], UserVertex::Mesh).expect("one value");
        shade(&mut scene, Some(look));
        let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
            .expect("the elements")
            .elements;
        assert_eq!(kinds(&elements), ["mesh", "ui"], "{elements:?}");
        [elements[0].current_commit(), elements[1].current_commit()]
    };
    let first = commits(0.25);
    assert_eq!(commits(0.25), first, "the same values");
    let [window, glass] = commits(0.5);
    assert_ne!(window, first[0], "the window");
    assert_ne!(glass, first[1], "its glass");
}

/// The mask of a glass is drawn as it lies while no user's shader draws the mesh over it: a built-in effect (the CPU watch's fallback to one among them:
/// J-7988), a shader that does not draw this frame (A11: not ready, refused, sent back), and a
/// shader of the plane's kind, which the mesh draws without (J-7228).
#[test]
fn a_glasss_mask_is_drawn_as_it_lies_while_no_users_shader_draws_the_mesh() {
    use crate::elements::ui::aero::AeroElement;
    use crate::testkit::recording::RecordedOp;

    let (_fixture, mut scene, out, mut renderer) = bent_glass_scene();
    let looks = [
        ("a built-in effect", None),
        ("a shader not drawn", Some(user_look(None))),
        (
            "a shader of the plane's kind",
            Some(user_look(Some(UserVertex::Plane))),
        ),
    ];
    for (what, look) in looks {
        shade(&mut scene, look);
        let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
            .expect("the elements")
            .elements;
        assert_eq!(kinds(&elements), ["mesh", "ui"], "{what}: {elements:?}");
        let OutputElement::Ui(UiElement::Aero(glass)) = &elements[1] else {
            unreachable!()
        };
        assert!(
            matches!(&**glass, AeroElement::BentGlass(g) if g.blur().id == 7),
            "{what}: its glass under the layer: {glass:?}"
        );
        let ops = drawn_ops(&mut renderer, &out, &elements);
        assert!(
            (ops.iter()).any(|op| matches!(op, RecordedOp::DrawMeshGlass { .. })),
            "{what}: its mask as it lies: {ops:?}"
        );
    }
}

/// The pieces lie in a bent layer as they lie on the output, moved by whole px: every element
/// (the frame's fill, the bar's gradient and shadow, the glass's tint) at its place moved,
/// the same size and kind; the glass (which blurs what is under it on the output) is left
/// out, its tint drawn alone.
#[test]
fn the_pieces_lie_in_the_bent_layer_as_on_the_output_moved_by_whole_px() {
    let revision = framed(
        (SIZE.0 as u32, SIZE.1 as u32),
        RED,
        Some(Style {
            fill: Some(Fill::Gradient(Gradient {
                shape: None,
                stops: vec![
                    Stop {
                        offset: 0.0,
                        color: Color(0x2050_C0FF),
                    },
                    Stop {
                        offset: 1.0,
                        color: Color(0x80A0_FFFF),
                    },
                ],
            })),
            backdrop: Some(Backdrop {
                blur_radius: 12.0,
                saturation: None,
                tint: Color(0xFFFF_FF40),
                under_client: None,
            }),
            shadows: Some(vec![Shadow {
                color: Color(0x0000_0080),
                radius: 8.0,
                offset_x: 0.0,
                offset_y: 2.0,
                spread: 1.0,
                blend: None,
            }]),
            ..Style::default()
        }),
    );
    let pieces = aero_pieces(&revision, (40.0, 30.0), GlassDrawn::Lying);
    let lying: Vec<UiElement<RecordingRenderer>> = ui_elements(&pieces, None);
    let by = (-37, 11);
    let moved: Vec<UiElement<RecordingRenderer>> = bent_elements(&pieces, by);
    let scale = Scale::from(1.0);
    let not_glass = |e: &&UiElement<RecordingRenderer>| !e.is_framebuffer_effect();
    assert!(
        lying.iter().any(|e| e.is_framebuffer_effect()),
        "a glass where it lies: {lying:?}"
    );
    assert!(
        lying
            .iter()
            .any(|e| matches!(e, UiElement::Aero(_)) && !e.is_framebuffer_effect()),
        "a fill where it lies: {lying:?}"
    );
    assert!(!moved.iter().any(|e| e.is_framebuffer_effect()), "no glass");
    let lying: Vec<_> = lying.iter().filter(not_glass).collect();
    assert_eq!(lying.len(), moved.len(), "every piece but the glass");
    for (l, m) in lying.iter().zip(&moved) {
        let (lg, mg) = (l.geometry(scale), m.geometry(scale));
        assert_eq!(mg.size, lg.size, "{l:?} → {m:?}");
        assert_eq!(
            (mg.loc.x - lg.loc.x, mg.loc.y - lg.loc.y),
            by,
            "{l:?} → {m:?}"
        );
        // A layer has no opaque region to tell (it is drawn whole): an opaque fill is a
        // shape there.
        let kind = |e: &UiElement<RecordingRenderer>| match e {
            UiElement::Shape(_) | UiElement::Opaque(..) => "shape",
            UiElement::Plane(_) => "plane",
            UiElement::Aero(_) => "aero",
        };
        assert_eq!(kind(l), kind(m), "the same kind");
    }
}

/// Judgment-log 134 (J-10053): only a glass that may blur anew makes bent glass on the mesh; a
/// glass past the output's blur area (it draws the blur it kept, never a new one) makes none,
/// and the bent window draws its tint alone, as before.
#[test]
fn a_glass_past_the_area_makes_no_bent_glass() {
    use super::mesh_glasses;
    let revision = framed(
        (SIZE.0 as u32, SIZE.1 as u32),
        RED,
        Some(Style {
            backdrop: Some(Backdrop {
                blur_radius: 12.0,
                saturation: None,
                tint: Color(0xFFFF_FF40),
                under_client: None,
            }),
            ..Style::default()
        }),
    );
    let lying = aero_pieces(&revision, (40.0, 30.0), GlassDrawn::Lying);
    assert_eq!(mesh_glasses(&lying).count(), 0, "one drawn where it lies");
    let mut pieces = aero_pieces(&revision, (40.0, 30.0), masked());
    assert_eq!(mesh_glasses(&pieces).count(), 1, "a glass that blurs");
    for piece in &mut pieces {
        if let UiPiece::Glass(glass) = piece {
            glass.keep_only(true);
        }
    }
    assert_eq!(mesh_glasses(&pieces).count(), 0, "a glass past the area");
}

/// A host of the third stage that said `Hello`, connected to `fixture`, and declared
/// `decoration` in slot 1.
fn hosted(
    fixture: &mut Fixture,
    decoration: koke_policy::contract::ui::UiDecoration,
) -> (
    crate::testkit::fake_policy::FakePolicy,
    crate::app::policy::remote::ConnectionId,
) {
    use koke_policy::contract::ui::UiSlotKind;
    use koke_policy::contract::{Command, FromPolicy, UiDeclare, UiSlotId};
    let (ours, mut host) = crate::testkit::fake_policy::FakePolicy::pair().expect("a socket pair");
    let conn = fixture.state_mut().connect_policy(ours).expect("connected");
    host.hello_in(3);
    assert!(fixture.state_mut().policy_readable(conn));
    let _welcome = host.pending();
    host.send(FromPolicy::Commands(vec![Command::UiDeclare(Box::new(
        UiDeclare {
            slot: UiSlotId(1),
            kind: Some(UiSlotKind::Decoration(decoration)),
            revision: 1,
        },
    ))]));
    assert!(fixture.state_mut().policy_readable(conn));
    fixture.settle(&mut []).expect("settled");
    (host, conn)
}

/// The host answers the next placement with the origin, server-side decorated.
fn place_at_origin(
    fixture: &mut Fixture,
    host: &mut crate::testkit::fake_policy::FakePolicy,
    conn: crate::app::policy::remote::ConnectionId,
) {
    use koke_policy::contract::{
        Answer, DecorationMode, FromPolicy, ManageReply, Reply, RequestKind, ToPolicy, WindowState,
    };
    let request = loop {
        match host.recv() {
            Some(ToPolicy::Request(request)) => break request,
            Some(_) => {}
            None => panic!("no request came"),
        }
    };
    assert!(matches!(request.kind, RequestKind::Manage { .. }));
    host.send(FromPolicy::Answer(Answer {
        seq: request.seq,
        reply: Reply::Manage(ManageReply {
            x: 0.0,
            y: 0.0,
            size: None,
            state: WindowState::Normal,
            focus: true,
            decoration: DecorationMode::Server,
            open: None,
            group: None,
            tiled: koke_policy::contract::TiledEdges::NONE,
        }),
        along: Vec::new(),
    }));
    assert!(fixture.state_mut().policy_readable(conn));
}

/// While the window bends, the pointer hits its tree decoration where the window manager has
/// it (its rest rectangle, ADR-027 decision 5), not where the mesh draws it: the title bar at
/// rest, nothing where only the bent drawing is.
#[test]
fn the_decoration_is_hit_on_its_rest_rectangle_while_it_bends() {
    use crate::testkit::client::{DecorationMode, ShmContents};
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut host, conn) = hosted(&mut fixture, crate::app::ui::test_support::bar(30));
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    place_at_origin(&mut fixture, &mut host, conn);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: SIZE.0,
                height: SIZE.1,
            },
        )
        .expect("mapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    let window = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("a window");
    assert!(
        fixture.state().decoration_is_ui(window),
        "a tree decorates it"
    );

    let start = MonotonicClock.now();
    let from = fixture.state().windows().rect(window).expect("its frame");
    let to = rect(
        from.left() + 200.0,
        from.top() + 150.0,
        from.width(),
        from.height(),
    );
    fling(&mut fixture, window, from, to, start, false);
    let target = after(start, 30);
    let id = fixture.output_id();
    let scene = fixture.state_mut().scene_at(id, target);
    assert!(
        scene.windows[0]
            .visual
            .as_ref()
            .is_some_and(|v| v.mesh.is_some()),
        "it wobbles"
    );
    let bounds = fixture
        .state_mut()
        .fx_mut()
        .mesh_bounds(window, to, target)
        .expect("its mesh");
    let drawn_only = Point::new(bounds.left() + 2.0, bounds.top() + 2.0);
    assert!(
        drawn_only.x() < to.left() - 1.0 && drawn_only.y() < to.top() - 1.0,
        "the mesh lags behind the rest: {bounds:?}, {to:?}"
    );
    let state = fixture.state();
    assert_eq!(state.windows().rect(window), Some(to), "the rest rectangle");
    let bar = Point::new(to.left() + 30.0, to.top() + 10.0);
    assert_eq!(
        state.decoration_at(window, bar),
        Some(crate::decor::Part::TitleBar),
        "the bar at rest"
    );
    assert_eq!(
        state.decoration_at(window, drawn_only),
        None,
        "nothing where only the bent drawing is"
    );
    drop(client);
}

/// The mask that a user's shader draws holds the bent layer's own colors, opaque, in the
/// glass's shape: on each part the plain mask covers, the layer's image, drawn once. It is drawn
/// again when the layer shows something else, and not while the window moves by whole px.
#[test]
fn a_mask_for_a_users_shader_shows_the_bent_layer_in_the_glasss_shape() {
    use crate::elements::ui::aero::{AeroElement, LyingImage};

    let revision = crate::app::effects::glass_tests::tinted_glass_decoration(
        (SIZE.0 as u32, SIZE.1 as u32),
        6.0,
        Color(0x3040_6080),
        None,
        None,
    );
    let mut renderer = RecordingRenderer::new();
    let whole = Rectangle::new((0, 0).into(), (SIZE.0 + 12, SIZE.1 + 30).into());
    let layer = stand_in(&mut renderer, whole);
    let texture = (layer.texture)
        .downcast_ref::<RecordingTexture>()
        .expect("the renderer's")
        .clone();
    let scale = Scale::from(1.0);
    let mask = |at: (i32, i32), identity: u64| {
        let origin = (f64::from(at.0), f64::from(at.1));
        let pieces = aero_pieces(&revision, origin, masked());
        let glass = (pieces.iter())
            .find_map(|piece| match piece {
                UiPiece::Glass(glass) => Some(glass.clone()),
                _ => None,
            })
            .expect("a glass");
        let holes = [Rectangle::new(
            (at.0 + 16, at.1 + 34).into(),
            (20, 12).into(),
        )];
        let (left, top) = (f64::from(at.0), f64::from(at.1));
        let image = LyingImage {
            texture: texture.clone(),
            size: (whole.size.w as u32, whole.size.h as u32),
            at: koke_geom::Rect::from_edges(
                left,
                top,
                left + f64::from(whole.size.w),
                top + f64::from(whole.size.h),
            )
            .expect("a rect"),
            identity,
        };
        let by = (-at.0, -at.1);
        let plain: Vec<UiElement<RecordingRenderer>> = bent_elements(&glass.coverage(&holes), by);
        let shown: Vec<UiElement<RecordingRenderer>> =
            bent_elements(&glass.coverage_showing(&holes, &image), by);
        (plain, shown)
    };
    let (plain, shown) = mask((40, 30), 1);
    assert!(plain.len() > 1, "cut around the hole: {plain:?}");
    assert_eq!(shown.len(), plain.len(), "{shown:?}");
    for (part, over) in plain.iter().zip(&shown) {
        let UiElement::Aero(image) = over else {
            panic!("the image: {over:?}");
        };
        assert!(matches!(&**image, AeroElement::Fill(_)), "{image:?}");
        assert_eq!(image.geometry(scale), part.geometry(scale));
    }
    let commits = |elements: &[UiElement<RecordingRenderer>]| -> Vec<_> {
        (elements.iter())
            .map(|e| (e.current_commit(), e.geometry(scale)))
            .collect()
    };
    let first = commits(&shown);
    assert_eq!(commits(&mask((48, 25), 1).1), first, "moved by whole px");
    assert_ne!(commits(&mask((40, 30), 2).1), first, "another layer");
}
