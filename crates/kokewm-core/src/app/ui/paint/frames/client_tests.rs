// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (ADR-040) of the blur clients ask for behind their surfaces, in an output's frame: what
//! of a region is blurred, which element the glass lies right behind, how it goes with what fx
//! draws, and how it shares the output's blur area with the decorations'.

use super::{AtRest, attach};
use koke_geom::{
    Affine2, GlobalLogical, Homography, OutputFrame, Point, Rect, Scale120, Size, Transform,
};
use koke_resource::census::Census;
use koke_ui::{Backdrop, Color, Style};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::{Element, Id};
use smithay::reexports::wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use smithay::utils::{Physical, Rectangle, Transform as SmithayTransform};

use crate::app::policy::bridge::Effect;
use crate::app::policy::images::{ImageBudget, ImageStore};
use crate::app::ui::paint::decorations::{UiPaint, UiShows};
use crate::app::ui::paint::testing::RecordingStore;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::testing::library;
use crate::app::window_layers::bent::testing::{framed, framed_looking, ssd};
use crate::elements::effect::SnapshotKey;
use crate::elements::fold::Piece;
use crate::elements::ghost::GhostGlass;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneSnapshot};
use crate::elements::ui::aero::{
    AeroElement, AeroFrame, ClientBlur, GlassDrawn, GlassElement, GlassMap, GlassRights, MaskReach,
};
use crate::elements::ui::{UiElement, UiPiece};
use crate::fx::{Tilt, VisualState};
use crate::testkit::client::{
    ClientPopup, ClientSurface, ClientToplevel, LayerSpec, PopupParent, PopupSpec, ShmContents,
    TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{
    RecordedOp, RecordingFramebuffer, RecordingRenderer, RecordingTexture,
};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

type Elements = Vec<OutputElement<RecordingRenderer>>;

/// 4 logical px reach far less than the windows are apart.
const BLUR: ClientBlur = ClientBlur {
    radius: 4.0,
    saturation: 1.3,
};

fn px(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn white(width: i32, height: i32) -> ShmContents {
    ShmContents::White { width, height }
}

/// A frame of the fixture's output whose glasses blur, the clients' as [`BLUR`].
fn frame_of(fixture: &Fixture) -> AeroFrame {
    let out = output(fixture).physical_size();
    AeroFrame::new((out.w(), out.h()).into(), true).with_client_blur(Some(BLUR))
}

fn output(fixture: &Fixture) -> OutputFrame {
    let id = fixture.output_id();
    fixture.state().output_frame(id).expect("the output")
}

/// The scene of the fixture's output.
fn scene_of(fixture: &mut Fixture) -> SceneSnapshot {
    let id = fixture.output_id();
    fixture.state_mut().scene_for(id)
}

/// Makes what `frame` admits of `scene`'s decorations, as the windows' were published, and of
/// its clients' glasses, and returns what made them.
fn attached(
    fixture: &mut Fixture,
    scene: &mut SceneSnapshot,
    frame: &mut AeroFrame,
) -> UiPaint<RecordingTexture> {
    let census = Census::default();
    let mut paint = UiPaint::new(&census, library());
    for w in &scene.windows {
        let Some(window) = w.decoration.as_ref().map(|d| d.ui.window) else {
            continue;
        };
        let shown = fixture.state().ui_paint.shown_revision(window).cloned();
        paint.published(window, shown.map(UiShows::Decoration));
    }
    let mut images = ImageStore::new(&census, ImageBudget::PLAN);
    attach(
        &mut paint,
        &mut images,
        &RecordingStore::default(),
        fixture.output_id(),
        &output(fixture),
        scene,
        &AtRest,
        Some(frame),
    );
    paint
}

/// Makes `scene`'s glasses in `frame`, and the scene's elements.
fn drawn_in(fixture: &mut Fixture, scene: &mut SceneSnapshot, frame: &mut AeroFrame) -> Elements {
    attached(fixture, scene, frame);
    let out = output(fixture);
    output_elements(
        &mut RecordingRenderer::new(),
        scene,
        &out,
        &mut OverlayCache::new(),
    )
    .expect("the elements")
    .elements
}

fn drawn(fixture: &mut Fixture) -> Elements {
    let mut scene = scene_of(fixture);
    let mut frame = frame_of(fixture);
    drawn_in(fixture, &mut scene, &mut frame)
}

/// The client's glass `element` is, if it is one.
fn glass(element: &OutputElement<RecordingRenderer>) -> Option<&GlassElement> {
    match element {
        OutputElement::Ui(UiElement::Aero(aero)) => match &**aero {
            AeroElement::Glass(glass) => glass.is_clients().then_some(glass),
            _ => None,
        },
        _ => None,
    }
}

fn glasses(elements: &Elements) -> Vec<&GlassElement> {
    elements.iter().filter_map(glass).collect()
}

/// Where `glass` draws, in reading order.
fn shown(glass: &GlassElement) -> Vec<Rectangle<i32, Physical>> {
    let mut shown: Vec<_> = glass.shown().collect();
    shown.sort_by_key(|r| (r.loc.y, r.loc.x));
    shown
}

/// The glasses of `pieces`, a decoration's or a ghost's.
fn glass_pieces(pieces: Option<&std::rc::Rc<dyn std::any::Any>>) -> Vec<GlassElement> {
    pieces
        .and_then(|p| p.downcast_ref::<Vec<UiPiece<RecordingTexture>>>())
        .into_iter()
        .flatten()
        .filter_map(|p| match p {
            UiPiece::Glass(glass) => Some((**glass).clone()),
            _ => None,
        })
        .collect()
}

/// What a glass among `elements` that is turned or tilted is drawn in.
fn pieces_drawn(fixture: &Fixture, elements: &Elements) -> Vec<Piece> {
    let out = output(fixture).physical_size();
    let mut renderer = RecordingRenderer::new();
    let mut fb = RecordingFramebuffer::new((out.w(), out.h()).into());
    OutputDamageTracker::new((out.w(), out.h()), 1.0, SmithayTransform::Normal)
        .render_output(&mut renderer, &mut fb, 0, elements, Color32F::TRANSPARENT)
        .expect("a frame");
    let ops = renderer.take_frames().into_iter().flat_map(|f| f.ops);
    ops.filter_map(|op| match op {
        RecordedOp::BeginPieces(pieces) => Some(pieces),
        _ => None,
    })
    .flatten()
    .collect()
}

fn covered(rects: &[Rectangle<i32, Physical>]) -> i32 {
    rects.iter().map(|r| r.size.w * r.size.h).sum()
}

/// `s` for a surface, `g` for a client's glass, `-` for anything else, front to back.
fn order(elements: &Elements) -> String {
    elements
        .iter()
        .map(|e| match e {
            _ if glass(e).is_some() => 'g',
            OutputElement::Surface(_) | OutputElement::ColorSurface(_) => 's',
            OutputElement::Plane(_) | OutputElement::Effect(_) => 's',
            _ => '-',
        })
        .collect()
}

fn blur(
    fixture: &mut Fixture,
    client: &mut TestClient,
    surface: impl Into<ClientSurface>,
    region: &[(i32, i32, i32, i32)],
) {
    let surface = surface.into();
    client
        .set_blur_region(surface, Some(region))
        .expect("a blur region");
    client.commit_surface(surface).expect("a commit");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// A mapped window of 64 x 48 that kokeWM does not decorate, its frame's corner at `at`.
fn bare(fixture: &mut Fixture, client: &mut TestClient, at: (f64, f64)) -> ClientToplevel {
    let toplevel = fixture.map_toplevel(client).expect("a window");
    client
        .attach_shm(toplevel, white(64, 48))
        .expect("translucent contents");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(client).expect("a roundtrip");
    let id = latest(fixture);
    place(fixture, id, at);
    toplevel
}

/// A mapped popup of 30 x 20 at (5, 6) in `toplevel`, asking for a blur of all of it.
fn popup(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel) -> ClientPopup {
    let spec = PopupSpec::at((5, 6), (30, 20));
    let popup = client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    client.commit_popup(popup).expect("its initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_popup_and_attach(popup, white(30, 20))
        .expect("mapped");
    blur(fixture, client, popup, &[(0, 0, 30, 20)]);
    popup
}

/// A mapped panel at the output's top, on `layer`, asking for a blur of its first 40 x 30.
fn panel(fixture: &mut Fixture, client: &mut TestClient, layer: Layer) {
    let panel = client
        .create_layer_surface(&LayerSpec::top_panel(layer, 30))
        .expect("a panel");
    fixture.roundtrip(client).expect("a roundtrip");
    client.ack_layer_and_attach(panel).expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    blur(fixture, client, panel, &[(0, 0, 40, 30)]);
}

/// `toplevel`'s next contents of 64 x 48 are opaque in `region` (which goes with a buffer).
fn opaque(client: &mut TestClient, toplevel: ClientToplevel, region: [i32; 4]) {
    client
        .set_opaque_region(toplevel, region, &[])
        .expect("an opaque region");
    client
        .attach_shm(toplevel, white(64, 48))
        .expect("contents");
}

fn latest(fixture: &Fixture) -> WindowId {
    let windows = fixture.state().windows();
    windows.iter().map(|(id, _)| id).last().expect("a window")
}

fn place(fixture: &mut Fixture, window: WindowId, at: (f64, f64)) {
    let rect = fixture.state().windows().rect(window).expect("a frame");
    let to = Rect::new(Point::new(at.0, at.1), rect.size()).expect("a rectangle");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(window, to)));
}

fn rest_of(fixture: &Fixture, window: WindowId) -> Rect<f64, GlobalLogical> {
    fixture.state().windows().rect(window).expect("a frame")
}

/// A region of 64 x 48 without its corners, a rectangle a row.
fn rounded_rows() -> Vec<(i32, i32, i32, i32)> {
    let inset = |y: i32| (8 - y).max(y - 39).max(0);
    (0..48)
        .map(|y| (inset(y), y, 64 - 2 * inset(y), 1))
        .collect()
}

/// A decorated window of 64 x 48 at (100, 100) (its client's corner at (103, 128)), whose
/// decoration is `look`, asking for a blur of all of its surface.
fn decorated(
    fixture: &mut Fixture,
    client: &mut TestClient,
    look: UiSceneRevision,
) -> (ClientToplevel, WindowId) {
    let (toplevel, window) = ssd(fixture, client, (64, 48));
    place(fixture, window, (100.0, 100.0));
    blur(fixture, client, toplevel, &[(0, 0, 64, 48)]);
    fixture
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(look)));
    (toplevel, window)
}

/// A frame of a translucent color, under the client too, as the default decoration's.
fn plain_frame() -> UiSceneRevision {
    framed((64, 48), Color(0xFF00_0080), None)
}

/// A frame whose root is a glass, under the client too unless `under_client` says no.
fn glass_frame(under_client: Option<bool>, corner_radius: Option<f32>) -> UiSceneRevision {
    framed_looking((64, 48), glass_look(under_client, corner_radius), None)
}

fn glass_look(under_client: Option<bool>, corner_radius: Option<f32>) -> Style {
    Style {
        backdrop: Some(Backdrop {
            blur_radius: 12.0,
            saturation: None,
            tint: Color(0xFFFF_FF40),
            under_client,
        }),
        corner_radius,
        ..Style::default()
    }
}

#[test]
fn a_region_is_blurred_right_behind_its_surface_within_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (10.0, 20.0));
    assert_eq!(order(&drawn(&mut fixture)), "s", "nothing asked");

    // The second rectangle goes past the surface's right edge.
    blur(
        &mut fixture,
        &mut client,
        toplevel,
        &[(4, 6, 20, 10), (50, 30, 100, 8)],
    );
    let elements = drawn(&mut fixture);
    assert_eq!(order(&elements), "sg");
    let [glass] = glasses(&elements)[..] else {
        panic!("one glass: {elements:?}");
    };
    assert_eq!(shown(glass), [px(14, 26, 20, 10), px(60, 50, 14, 8)]);
    assert_eq!(glass.blurs()[0].radius, 4.0);
    assert_eq!(glass.blurs()[0].saturation, 1.3);
    assert!(glass.is_framebuffer_effect());

    client.set_blur_region(toplevel, None).expect("no region");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(order(&drawn(&mut fixture)), "s", "no longer asked");
}

/// At 1.5 the surface's edges and the region's round as Smithay's elements round: a region of
/// the whole surface is the whole element, one of two halves has no gap between them.
#[test]
fn a_region_lies_on_the_surfaces_pixels_at_a_fractional_scale() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (11.0, 21.0));
    let size = Size::new(1280, 720).expect("a size");
    let scale = Scale120::from_wire(180).expect("a scale");
    let frame = OutputFrame::new(Point::new(0, 0), size, scale, Transform::Normal);
    fixture.change_output(frame.expect("an output"));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let window = latest(&fixture);
    place(&mut fixture, window, (11.0, 21.0));
    blur(
        &mut fixture,
        &mut client,
        toplevel,
        &[(0, 0, 33, 48), (33, 0, 31, 48)],
    );
    let elements = drawn(&mut fixture);
    let surface = elements[0].geometry(1.5.into());
    let [glass] = glasses(&elements)[..] else {
        panic!("one glass: {elements:?}");
    };
    let [left, right] = shown(glass)[..] else {
        panic!("two halves: {glass:?}");
    };
    assert_eq!(left.merge(right), surface);
    assert_eq!(left.loc.x + left.size.w, right.loc.x, "no gap, no overlap");
    assert_eq!(glass.blurs()[0].radius, 6.0, "in the output's px");
}

/// What the surface covers opaquely is not blurred; all of it opaque, or seen through nothing,
/// there is no glass, so nothing reads the scene.
#[test]
fn nothing_is_blurred_under_opaque_content() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (0.0, 0.0));
    opaque(&mut client, toplevel, [0, 0, 64, 40]);
    blur(&mut fixture, &mut client, toplevel, &[(0, 0, 64, 48)]);
    let elements = drawn(&mut fixture);
    assert_eq!(shown(glasses(&elements)[0]), [px(0, 40, 64, 8)]);

    opaque(&mut client, toplevel, [0, 0, 64, 48]);
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let elements = drawn(&mut fixture);
    assert_eq!(order(&elements), "s");
    assert!(!elements.iter().any(OutputElement::reads_scene));
}

/// At fractional scales too, where a region's edges lie between pixels: the opaque content and
/// the region end on the same ones, so a frame that shows no blur has no glass.
#[test]
fn opaque_content_leaves_no_seam_of_a_region_at_fractional_scales() {
    for wire in [150, 180, 210] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = bare(&mut fixture, &mut client, (0.0, 0.0));
        let size = Size::new(1280, 720).expect("a size");
        let scale = Scale120::from_wire(wire).expect("a scale");
        let frame = OutputFrame::new(Point::new(0, 0), size, scale, Transform::Normal);
        fixture.change_output(frame.expect("an output"));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let window = latest(&fixture);
        place(&mut fixture, window, (11.0, 21.0));

        // All of it but a hole, which several rectangles go around.
        client
            .set_opaque_region(toplevel, [5, 3, 57, 43], &[[20, 11, 9, 7]])
            .expect("an opaque region");
        client
            .attach_shm(toplevel, white(64, 48))
            .expect("contents");
        let around = [
            (5, 3, 57, 8),
            (5, 11, 15, 7),
            (29, 11, 33, 7),
            (5, 18, 57, 28),
        ];
        blur(&mut fixture, &mut client, toplevel, &around);
        let elements = drawn(&mut fixture);
        assert_eq!(order(&elements), "s", "{wire}: {elements:?}");

        blur(&mut fixture, &mut client, toplevel, &[(5, 3, 57, 43)]);
        let elements = drawn(&mut fixture);
        let [glass] = glasses(&elements)[..] else {
            panic!("{wire}: one glass: {elements:?}");
        };
        let [hole] = shown(glass)[..] else {
            panic!("{wire}: the hole alone: {glass:?}");
        };
        let k = f64::from(wire) / 120.0;
        let corner = elements[0].geometry(k.into()).loc;
        let at = |v: i32| (f64::from(v) * k).round() as i32;
        let (x, y) = (corner.x + at(20), corner.y + at(11));
        let expected = px(x, y, at(29) - at(20), at(18) - at(11));
        assert_eq!(hole, expected, "{wire}");
    }
}

#[test]
fn a_surface_hidden_behind_opaque_windows_is_not_blurred() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let behind = bare(&mut fixture, &mut client, (0.0, 0.0));
    blur(&mut fixture, &mut client, behind, &[(0, 0, 64, 48)]);
    let front = bare(&mut fixture, &mut client, (0.0, 0.0));
    opaque(&mut client, front, [0, 0, 64, 48]);
    client.commit(front).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(order(&drawn(&mut fixture)), "ss", "hidden whole");

    let front = latest(&fixture);
    place(&mut fixture, front, (30.0, 0.0));
    let elements = drawn(&mut fixture);
    assert_eq!(order(&elements), "ssg", "seen in part");
    assert_eq!(
        shown(glasses(&elements)[0]),
        [px(0, 0, 64, 48)],
        "all of it: it stays while the window in front moves over it"
    );
}

/// A blur of next to nothing is as strong as the renderer keeps in small images; one of nothing
/// is none.
#[test]
fn a_blur_has_a_least_radius_unless_it_is_none() {
    use koke_render::ops::BlurFilter;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (0.0, 0.0));
    blur(&mut fixture, &mut client, toplevel, &[(0, 0, 64, 48)]);
    let mut radii = |radius| -> Vec<f64> {
        let asked = Some(ClientBlur { radius, ..BLUR });
        let mut frame = frame_of(&fixture).with_client_blur(asked);
        let mut scene = scene_of(&mut fixture);
        let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
        let made = glasses(&elements);
        made.iter().map(|g| g.blurs()[0].radius).collect()
    };
    let least = radii(0.5)[0];
    assert!(BlurFilter::new(least).level() >= 2, "{least}");
    assert_eq!(radii(20.0), [20.0]);
    assert!(radii(0.0).is_empty());

    // Its window's ghost on an output of a smaller scale too.
    let mut scene = scene_of(&mut fixture);
    let asked = Some(ClientBlur {
        radius: 2.0,
        ..BLUR
    });
    let mut frame = frame_of(&fixture).with_client_blur(asked);
    let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
    let twice = Scale120::from_wire(240).expect("a scale");
    let ghost = GhostGlass::of(glasses(&elements)[0].lie(), (0, 0), twice).expect("in the image");
    let map = GlassDrawn::Mapped(GlassMap {
        map: Homography::identity(),
        alpha: 1.0,
    });
    let there = ghost.glass(SnapshotKey(9203), &map, Scale120::ONE, &frame);
    assert_eq!(there.expect("its glass").blurs()[0].radius, least);
}

/// Parts of a region far apart are glasses of their own, so that what changes between them asks
/// none of them to blur again; each keeps its id where it moves.
#[test]
fn parts_of_a_region_far_apart_are_glasses_of_their_own() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let panel = client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Overlay, 700))
        .expect("a panel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(panel).expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let parts = [(0, 0, 600, 20), (0, 650, 600, 20)];
    blur(&mut fixture, &mut client, panel, &parts);
    let out = output(&fixture).physical_size();
    let made = |fixture: &mut Fixture, down: f64| {
        let mut scene = scene_of(fixture);
        let at = scene.layers[0].loc;
        scene.layers[0].loc = Point::new(at.x(), at.y() + down);
        let mut frame = frame_of(fixture);
        let elements = drawn_in(fixture, &mut scene, &mut frame);
        assert_eq!(order(&elements), "sgg", "{out:?}");
        let made = glasses(&elements);
        let made = made
            .iter()
            .map(|g| (g.id().clone(), g.glass_ids().collect(), shown(g)));
        made.collect::<Vec<(Id, Vec<u64>, _)>>()
    };
    let rest = made(&mut fixture, 0.0);
    let shows: Vec<_> = rest.iter().map(|(_, _, shown)| shown.clone()).collect();
    assert_eq!(shows, [[px(0, 0, 600, 20)], [px(0, 650, 600, 20)]]);
    assert_ne!(rest[0].0, rest[1].0);
    assert_ne!(rest[0].1, rest[1].1, "their blurs are kept apart");
    let moved = made(&mut fixture, 30.0);
    for (rest, moved) in rest.iter().zip(&moved) {
        assert_eq!((&rest.0, &rest.1), (&moved.0, &moved.1));
    }
}

/// A decorated window's lowest surface keeps one glass, which bends and closes with the window;
/// of another the parts of one surface leave some glasses to the others.
#[test]
fn the_parts_of_a_region_leave_the_other_surfaces_their_glasses() {
    let islands = |n: i32| -> Vec<_> { (0..n).map(|i| (100 * i, 100 * i, 8, 8)).collect() };
    let cases = [
        ("decorated", true, 4, 1),
        ("bare", false, 4, 4),
        ("bare, more than its share", false, 5, 1),
    ];
    for (what, with_decoration, parts, expected) in cases {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = if with_decoration {
            decorated(&mut fixture, &mut client, plain_frame()).0
        } else {
            bare(&mut fixture, &mut client, (0.0, 0.0))
        };
        let size = ShmContents::White {
            width: 600,
            height: 500,
        };
        client.attach_shm(toplevel, size).expect("contents");
        blur(&mut fixture, &mut client, toplevel, &islands(parts));
        popup(&mut fixture, &mut client, toplevel);
        let elements = drawn(&mut fixture);
        let popup = shown(glasses(&elements)[0]);
        assert_eq!(covered(&popup), 30 * 20, "{what}: the popup's");
        assert_eq!(glasses(&elements).len(), 1 + expected, "{what}");
    }
}

/// The blur of the lowest surface of a decorated window lies behind all of its decoration, on
/// what no glass of the decoration covers: it is of what is behind the window, and the frame's
/// own color does not run into it.
#[test]
fn a_decorations_glass_is_not_blurred_again() {
    let whole = px(103, 128, 64, 48);
    let cases = [
        ("no glass", plain_frame(), Some(whole)),
        ("a glass under the client", glass_frame(None, None), None),
        ("one around it", glass_frame(Some(false), None), Some(whole)),
    ];
    for (what, look, expected) in cases {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        decorated(&mut fixture, &mut client, look);
        let elements = drawn(&mut fixture);
        let made: Vec<_> = glasses(&elements).iter().map(|g| shown(g)).collect();
        assert_eq!(made, Vec::from_iter(expected.map(|r| vec![r])), "{what}");
        if expected.is_some() {
            let order = order(&elements);
            assert!(order.starts_with("s-"), "{what}: {elements:?}");
            assert_eq!(order.find('g'), Some(order.len() - 1), "{what}: {order}");
        }
    }
}

/// Under an opaque decoration nothing shows through the client: no blur of it reads the scene.
#[test]
fn nothing_is_blurred_under_an_opaque_decoration() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let opaque = framed((64, 48), Color(0xFF00_00FF), None);
    let (toplevel, _) = decorated(&mut fixture, &mut client, opaque);
    let elements = drawn(&mut fixture);
    assert!(!elements.iter().any(OutputElement::reads_scene));

    // What lies between it and the client is still blurred.
    let sub = client.create_subsurface(toplevel, (10, 10)).expect("one");
    client
        .attach_subsurface_shm(sub, white(20, 20))
        .expect("contents");
    client.commit(toplevel).expect("a commit");
    blur(&mut fixture, &mut client, sub, &[(0, 0, 20, 20)]);
    let elements = drawn(&mut fixture);
    assert!(order(&elements).starts_with("sgs-"), "{elements:?}");
}

/// An opaque decoration of a window drawn translucent lets what is behind through: there it is
/// blurred, as it is under a translucent one.
#[test]
fn an_opaque_decoration_that_fades_with_its_window_leaves_the_blur() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let opaque = framed((64, 48), Color(0xFF00_00FF), None);
    let (_, window) = decorated(&mut fixture, &mut client, opaque);
    let rest = rest_of(&fixture, window);
    for (alpha, blurred) in [(1.0, 0), (0.6, 1)] {
        let mut scene = scene_of(&mut fixture);
        scene.windows[0].visual = Some(VisualState {
            alpha,
            ..VisualState::identity(rest)
        });
        let mut frame = frame_of(&fixture);
        let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
        assert_eq!(glasses(&elements).len(), blurred, "{alpha}");
    }
}

/// A decoration whose glass is itself translucent (it fades in) hides nothing: the client's
/// blur stays until the glass is all there.
#[test]
fn a_translucent_glass_of_the_decoration_leaves_the_clients_blur() {
    for (opacity, blurred) in [(0.0, 1), (0.5, 1), (1.0, 0)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let look = Style {
            opacity: Some(opacity),
            ..glass_look(None, None)
        };
        let look = framed_looking((64, 48), look, None);
        decorated(&mut fixture, &mut client, look);
        let elements = drawn(&mut fixture);
        assert_eq!(glasses(&elements).len(), blurred, "{opacity}");
    }
}

/// Short of blur area a decoration keeps its own, whatever its client asks for under it.
#[test]
fn a_decoration_has_the_blur_area_before_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    decorated(&mut fixture, &mut client, glass_frame(Some(false), None));
    let rights = |fixture: &mut Fixture, area: Option<u64>| {
        let mut scene = scene_of(fixture);
        let mut frame = frame_of(fixture);
        if let Some(area) = area {
            frame = frame.with_blur_area(area);
        }
        attached(fixture, &mut scene, &mut frame);
        let ui = scene.windows[0].decoration.as_ref().map(|d| &d.ui);
        let made = glass_pieces(ui.and_then(|ui| ui.pieces.as_ref()));
        let made = made
            .iter()
            .map(|g| (g.is_clients(), g.rights(), g.read_area()));
        made.collect::<Vec<_>>()
    };
    let [(false, _, decorations), (true, ..)] = rights(&mut fixture, None)[..] else {
        panic!("the client's under the decoration's");
    };
    let short = rights(&mut fixture, Some(decorations));
    let kept = GlassRights::KeptOnly { draws_stale: true };
    let made: Vec<_> = short.iter().map(|(_, rights, _)| *rights).collect();
    assert_eq!(made, [GlassRights::Blurs, kept]);
}

/// A client drawn through its decoration's round corners is blurred through them.
#[test]
fn a_rounded_client_is_blurred_within_its_corners() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let look = Style {
        corner_radius: Some(12.0),
        ..Style::default()
    };
    decorated(
        &mut fixture,
        &mut client,
        framed_looking((64, 48), look, None),
    );
    let mut scene = scene_of(&mut fixture);
    let mut frame = frame_of(&fixture);
    let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
    let radii = scene.windows[0].client_radii();
    assert_ne!(radii, crate::elements::effect::Radii::SQUARE);
    let [glass] = glasses(&elements)[..] else {
        panic!("one glass: {elements:?}");
    };
    assert_eq!(glass.area().radii, radii);
}

/// Of a rounded region (a rectangle a row) nothing is left over a decoration's glass, and over
/// opaque contents what each row has beside them.
#[test]
fn many_rows_are_each_cut_by_what_covers_them() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (toplevel, _) = decorated(&mut fixture, &mut client, glass_frame(None, None));
    opaque(&mut client, toplevel, [32, 0, 32, 48]);
    blur(&mut fixture, &mut client, toplevel, &rounded_rows());
    assert!(glasses(&drawn(&mut fixture)).is_empty(), "all of it");

    let toplevel = bare(&mut fixture, &mut client, (300.0, 300.0));
    opaque(&mut client, toplevel, [32, 0, 32, 48]);
    blur(&mut fixture, &mut client, toplevel, &rounded_rows());
    let elements = drawn(&mut fixture);
    let left = shown(glasses(&elements)[0]);
    assert!(left.iter().all(|r| r.loc.x + r.size.w <= 332), "{left:?}");
    let rows = rounded_rows();
    let asked: i32 = rows.iter().map(|r| 32 - r.0).sum();
    assert_eq!(covered(&left), asked);
}

/// Of a window whose surfaces all ask 16 are looked at, the lowest and the front ones, also those
/// that need no glass.
#[test]
fn a_window_has_a_share_of_surfaces_looked_at() {
    for (opaque, blurred) in [(14, 2), (15, 1)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = bare(&mut fixture, &mut client, (0.0, 0.0));
        // The translucent one is the lowest of the subsurfaces.
        for n in 0..=opaque {
            let at = if n == 0 { (4, 4) } else { (20, 20) };
            let sub = client.create_subsurface(toplevel, at).expect("one");
            if n > 0 {
                client
                    .set_opaque_region(sub, [0, 0, 2, 2], &[])
                    .expect("an opaque region");
            }
            client
                .attach_subsurface_shm(sub, white(2, 2))
                .expect("contents");
            client
                .set_blur_region(sub, Some(&[(0, 0, 2, 2)]))
                .expect("asked");
            client.commit_surface(sub).expect("a commit");
        }
        blur(&mut fixture, &mut client, toplevel, &[(0, 0, 64, 48)]);
        let elements = drawn(&mut fixture);
        assert_eq!(glasses(&elements).len(), blurred, "{opaque}");
    }
}

/// Of all windows together 64 surfaces are looked at, from the front.
#[test]
fn a_frame_has_a_most_of_surfaces_looked_at() {
    for (windows, blurred) in [(3, 1), (4, 0)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let last = bare(&mut fixture, &mut client, (0.0, 0.0));
        blur(&mut fixture, &mut client, last, &[(0, 0, 64, 48)]);
        for n in 1..=windows {
            let at = (100.0 * f64::from(n), 100.0);
            let toplevel = bare(&mut fixture, &mut client, at);
            for _ in 0..16 {
                let sub = client.create_subsurface(toplevel, (4, 4)).expect("one");
                client
                    .set_opaque_region(sub, [0, 0, 2, 2], &[])
                    .expect("an opaque region");
                client
                    .attach_subsurface_shm(sub, white(2, 2))
                    .expect("contents");
                client
                    .set_blur_region(sub, Some(&[(0, 0, 2, 2)]))
                    .expect("asked");
                client.commit_surface(sub).expect("a commit");
            }
            client.commit(toplevel).expect("a commit");
            fixture.roundtrip(&mut client).expect("a roundtrip");
        }
        let elements = drawn(&mut fixture);
        assert_eq!(glasses(&elements).len(), blurred, "{windows}");
    }
}

/// Of a client that asks for more than a frame blurs, the surfaces in front are blurred, and
/// the lowest of a decorated window.
#[test]
fn a_window_has_a_share_of_glasses_from_the_front() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (toplevel, _) = decorated(&mut fixture, &mut client, plain_frame());
    for n in 0..20 {
        let sub = client.create_subsurface(toplevel, (3 * n, 0)).expect("one");
        client
            .attach_subsurface_shm(sub, white(2, 2))
            .expect("contents");
        client
            .set_blur_region(sub, Some(&[(0, 0, 2, 2)]))
            .expect("asked");
        client.commit_surface(sub).expect("a commit");
    }
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let elements = drawn(&mut fixture);
    let made: Vec<_> = glasses(&elements).iter().map(|g| shown(g)).collect();
    // The subsurface made last is in front.
    let mut expected: Vec<_> = (12..20)
        .rev()
        .map(|n| vec![px(103 + 3 * n, 128, 2, 2)])
        .collect();
    expected.push(vec![px(103, 128, 64, 48)]);
    assert_eq!(made, expected);
}

/// Where one picture shows all of the window (its corners are rounded), nothing lies between
/// its surfaces to blur: only the lowest has a glass.
#[test]
fn a_rounded_windows_subsurface_has_no_blur_of_its_own() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let look = glass_frame(None, Some(12.0));
    let (toplevel, _) = decorated(&mut fixture, &mut client, look);
    let sub = client.create_subsurface(toplevel, (10, 10)).expect("one");
    client
        .attach_subsurface_shm(sub, white(20, 20))
        .expect("contents");
    client.commit(toplevel).expect("a commit");
    blur(&mut fixture, &mut client, sub, &[(0, 0, 20, 20)]);
    assert!(glasses(&drawn(&mut fixture)).is_empty());
}

/// A subsurface's blur is of the surface under it too: it lies between the two, and keeps its
/// own though the decoration's glass lies under both.
#[test]
fn a_subsurface_is_blurred_between_it_and_its_parent() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (toplevel, _) = decorated(&mut fixture, &mut client, glass_frame(None, None));
    let sub = client.create_subsurface(toplevel, (10, 10)).expect("one");
    client
        .attach_subsurface_shm(sub, white(20, 20))
        .expect("contents");
    client.commit(toplevel).expect("a commit");
    blur(&mut fixture, &mut client, sub, &[(0, 0, 20, 20)]);
    let elements = drawn(&mut fixture);
    assert!(order(&elements).starts_with("sgs-"), "{elements:?}");
    assert_eq!(shown(glasses(&elements)[0]), [px(113, 138, 20, 20)]);
}

#[test]
fn a_popup_is_blurred_over_its_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (10.0, 20.0));
    popup(&mut fixture, &mut client, toplevel);
    let elements = drawn(&mut fixture);
    assert_eq!(order(&elements), "sgs");
    assert_eq!(shown(glasses(&elements)[0]), [px(15, 26, 30, 20)]);
}

/// A panel is blurred over the windows behind it, at the alpha it fades in at.
#[test]
fn a_panel_is_blurred_over_the_windows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    bare(&mut fixture, &mut client, (0.0, 0.0));
    panel(&mut fixture, &mut client, Layer::Top);
    let mut scene = scene_of(&mut fixture);
    scene.layers[0].alpha = 0.5;
    let mut frame = frame_of(&fixture);
    let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
    assert_eq!(order(&elements), "sgs");
    let glass = glasses(&elements)[0];
    assert_eq!(shown(glass), [px(0, 0, 40, 30)]);
    assert_eq!(glass.blurs()[0].multiply, [0.5; 4]);
}

/// KDE's whole surface is the window's geometry, not the shadow its client draws around it.
#[test]
fn a_whole_surface_ends_at_its_window_geometry() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (0.0, 0.0));
    client
        .set_window_geometry(toplevel, [4, 5, 50, 40])
        .expect("a geometry");
    client.kde_blur(toplevel, None).expect("a blur");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let window = latest(&fixture);
    place(&mut fixture, window, (100.0, 100.0));
    let elements = drawn(&mut fixture);
    assert_eq!(shown(glasses(&elements)[0]), [px(100, 100, 50, 40)]);
}

// ---- while fx draws the window ----

/// The looks fx gives a window resting at `rest`: half its size and faded; turned; tilted.
fn looks(rest: Rect<f64, GlobalLogical>) -> [(&'static str, VisualState); 3] {
    let still = VisualState::identity(rest);
    let half = Size::new(rest.width() / 2.0, rest.height() / 2.0).expect("a size");
    [
        (
            "scaled, moved and faded",
            VisualState {
                drawn: Rect::new(Point::new(300.0, 200.0), half).expect("a rectangle"),
                alpha: 0.5,
                ..still.clone()
            },
        ),
        (
            "turned",
            VisualState {
                rotation: 0.3,
                ..still.clone()
            },
        ),
        (
            "tilted",
            VisualState {
                tilt: Tilt::default().rotated(0.4, 0.2),
                ..still
            },
        ),
    ]
}

/// Scaled, moved and faded, turned or tilted, the blur goes with the window, a decorated one or
/// one that is not.
#[test]
fn the_blur_goes_with_a_window_on_its_plane() {
    for with_decoration in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        if with_decoration {
            decorated(&mut fixture, &mut client, plain_frame());
        } else {
            let toplevel = bare(&mut fixture, &mut client, (100.0, 100.0));
            blur(&mut fixture, &mut client, toplevel, &[(0, 0, 64, 48)]);
        }
        let window = latest(&fixture);
        let rest = rest_of(&fixture, window);
        let resting = {
            let elements = drawn(&mut fixture);
            let [glass] = glasses(&elements)[..] else {
                panic!("one glass: {elements:?}");
            };
            (glass.id().clone(), glass.glass_ids().collect::<Vec<_>>())
        };
        for (what, look) in looks(rest) {
            let mut scene = scene_of(&mut fixture);
            scene.windows[0].visual = Some(look.clone());
            let mut frame = frame_of(&fixture);
            let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
            let [glass] = glasses(&elements)[..] else {
                panic!("{what}, {with_decoration}: {elements:?}");
            };
            let order = order(&elements);
            assert!(order.starts_with('s'), "{what}: {elements:?}");
            assert_eq!(order.find('g'), Some(order.len() - 1), "{what}: {order}");
            // The client's corner is (3, 28) from its frame's.
            let (dx, dy) = if with_decoration {
                (3.0, 28.0)
            } else {
                (0.0, 0.0)
            };
            let corner = Point::new(rest.left() + dx, rest.top() + dy);
            let client = Rect::new(corner, Size::new(64.0, 48.0).expect("a size"));
            let there = look.projection().project(client.expect("a client"));
            let there = there.expect("a plane").bounds();
            let bounds = shown(glass).into_iter().reduce(|a, b| a.merge(b));
            let bounds = bounds.expect("drawn");
            // Out to whole pixels, and past a turned edge to where its coverage ends.
            let past = if look.rotation == 0.0 && look.tilt.is_flat() {
                1.0
            } else {
                4.0
            };
            let past = |bound: i32, edge: f64| (0.0..=past).contains(&(edge - f64::from(bound)));
            let (right, bottom) = (bounds.loc.x + bounds.size.w, bounds.loc.y + bounds.size.h);
            assert!(
                past(bounds.loc.x, there.left())
                    && past(bounds.loc.y, there.top())
                    && past(-right, -there.right())
                    && past(-bottom, -there.bottom()),
                "{what}, {with_decoration}: {bounds:?} of {there:?}"
            );
            assert_eq!(glass.blurs()[0].multiply, [look.alpha as f32; 4]);
            assert_ne!(*glass.id(), resting.0, "named apart");
            let mapped: Vec<_> = glass.glass_ids().collect();
            assert_ne!(mapped, resting.1, "kept apart from the one at rest");
            let kept = frame.take_clients_blurred();
            assert!(
                mapped.iter().chain(&resting.1).all(|id| kept.contains(id)),
                "the blur it kept at rest stays"
            );
            assert_eq!(frame.mapped_blurs(), 1);
        }
    }
}

/// Turned, the blur goes a little under the opaque contents it was cut around, and not into what
/// its client left out of the region.
#[test]
fn a_turned_windows_blur_goes_under_opaque_contents_and_fills_no_gap() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (100.0, 100.0));
    opaque(&mut client, toplevel, [0, 0, 64, 20]);
    let bars = [(0, 0, 30, 48), (31, 0, 33, 48)];
    blur(&mut fixture, &mut client, toplevel, &bars);
    let rest = rest_of(&fixture, latest(&fixture));
    let mut scene = scene_of(&mut fixture);
    scene.windows[0].visual = Some(VisualState {
        rotation: 0.3,
        ..VisualState::identity(rest)
    });
    let mut frame = frame_of(&fixture);
    let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
    let pieces = pieces_drawn(&fixture, &elements);
    let times = |x: f64, y: f64| {
        let holds = |piece: &&Piece| {
            let [from, .., to] = piece.part;
            let (x, y) = (100.0 + x, 100.0 + y);
            (from.x()..to.x()).contains(&x) && (from.y()..to.y()).contains(&y)
        };
        pieces.iter().filter(holds).count()
    };
    for x in [15.0, 50.0] {
        assert_eq!([18.0, 19.6, 30.0].map(|y| times(x, y)), [0, 1, 1], "{x}");
    }
    assert_eq!([30.1, 30.5, 30.9].map(|x| times(x, 30.0)), [0; 3]);
}

/// On a mesh, the glass of a decorated window is its decoration's to bend with it (the pieces
/// hold it where the window rests); one that is not decorated is not blurred, nor a popup, which
/// bends in its window's picture.
#[test]
fn on_a_mesh_only_a_decorated_windows_glass_is_left_to_bend() {
    for with_decoration in [true, false] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = if with_decoration {
            decorated(&mut fixture, &mut client, plain_frame()).0
        } else {
            let toplevel = bare(&mut fixture, &mut client, (100.0, 100.0));
            blur(&mut fixture, &mut client, toplevel, &[(0, 0, 64, 48)]);
            toplevel
        };
        popup(&mut fixture, &mut client, toplevel);
        let window = latest(&fixture);
        let rest = rest_of(&fixture, window);
        let mut scene = scene_of(&mut fixture);
        scene.windows[0].visual = Some(VisualState {
            squeeze: Some(crate::fx::Squeeze {
                into: Rect::new(Point::new(600.0, 700.0), rest.size()).expect("a target"),
                t: 0.4,
            }),
            ..VisualState::identity(rest)
        });
        let mut frame = frame_of(&fixture);
        let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
        assert!(glasses(&elements).is_empty(), "{elements:?}");
        let admitted = !frame.take_clients_blurred().is_empty();
        assert_eq!(admitted, with_decoration, "nor admitted");
        let ui = scene.windows[0].decoration.as_ref().map(|d| &d.ui);
        let bent = glass_pieces(ui.and_then(|ui| ui.pieces.as_ref()));
        assert_eq!(bent.len(), usize::from(with_decoration));
        for glass in bent {
            assert_eq!(glass.rights(), GlassRights::Blurs);
            assert_eq!(glass.coverage::<()>(&[]).len(), 1, "its mask: the client");
            assert_eq!(glass.coverage::<()>(&[px(103, 128, 64, 48)]).len(), 0);
        }
    }
}

/// 512 px of a checkerboard.
fn checkered() -> Vec<(i32, i32, i32, i32)> {
    let rows = (0..32).flat_map(|y| (0..32).map(move |x| (x, y)));
    let odd = rows.filter(|(x, y)| (x + y) % 2 == 0);
    odd.map(|(x, y)| (x, y, 1, 1)).collect()
}

/// `rest`, squeezed into a box at the output's bottom.
fn bent(rest: Rect<f64, GlobalLogical>) -> VisualState {
    VisualState {
        squeeze: Some(crate::fx::Squeeze {
            into: Rect::new(Point::new(300.0, 700.0), rest.size()).expect("a target"),
            t: 0.4,
        }),
        ..VisualState::identity(rest)
    }
}

/// The glasses of clients that bend with their windows share the rectangles one frame draws with
/// all others, those of their masks: of five windows whose regions are 512 px of a checkerboard
/// each, the four in front blur.
#[test]
fn bent_windows_glasses_draw_no_more_rectangles_than_a_frame_may() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    for at in 0..5 {
        let (toplevel, window) = decorated(&mut fixture, &mut client, plain_frame());
        blur(&mut fixture, &mut client, toplevel, &checkered());
        place(&mut fixture, window, (10.0 + 100.0 * f64::from(at), 100.0));
    }
    let mut scene = scene_of(&mut fixture);
    assert_eq!(scene.windows.len(), 5);
    for w in &mut scene.windows {
        let rest = rest_of(
            &fixture,
            w.decoration.as_ref().expect("decorated").ui.window,
        );
        w.visual = Some(bent(rest));
    }
    let mut frame = frame_of(&fixture);
    attached(&mut fixture, &mut scene, &mut frame);
    let masks = scene.windows.iter().map(|w| {
        let ui = w.decoration.as_ref().map(|d| &d.ui);
        let glasses = glass_pieces(ui.and_then(|ui| ui.pieces.as_ref()));
        let drawn = glasses.iter().filter(|g| g.rights() == GlassRights::Blurs);
        drawn.map(|glass| glass.coverage::<()>(&[]).len()).sum()
    });
    let masks: Vec<usize> = masks.collect();
    assert_eq!(masks, [512, 512, 512, 512, 0], "front to back");
}

/// The masks of closed windows' ghosts count among those rectangles in the frame that draws them,
/// after the windows that stay: a ghost's past the most is settled as none. Once drawn a mask
/// takes no more of them.
#[test]
fn ghosts_masks_draw_what_the_windows_leave_of_a_frames_rectangles() {
    use crate::elements::ghost::GhostMask;
    use crate::elements::scene::SceneGhost;
    use crate::fx::{GhostLook, part_of};

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let at = |n: usize| (10.0 + 100.0 * n as f64, 100.0);
    for n in 0..3 {
        let (toplevel, window) = decorated(&mut fixture, &mut client, plain_frame());
        blur(&mut fixture, &mut client, toplevel, &checkered());
        place(&mut fixture, window, at(n));
    }
    let bent_scene = |fixture: &mut Fixture| {
        let mut scene = scene_of(fixture);
        for w in &mut scene.windows {
            let window = w.decoration.as_ref().expect("decorated").ui.window;
            w.visual = Some(bent(rest_of(fixture, window)));
        }
        scene
    };
    let mut scene = bent_scene(&mut fixture);
    let mut frame = frame_of(&fixture);
    let paint = attached(&mut fixture, &mut scene, &mut frame);
    // Closed windows as those that stay, their images their decorated boxes.
    let window = latest(&fixture);
    let pieces = paint.latest_pieces(window, fixture.output_id());
    let lie = pieces.expect("its latest").glasses().next();
    let lie = lie.expect("its client's").clone();
    let corner = rest_of(&fixture, window);
    let by = (-corner.left() as i32, -corner.top() as i32);
    let glasses: Vec<_> = (0..4)
        .map(|_| GhostGlass::of(&lie, by, Scale120::ONE).expect("in the image"))
        .collect();
    let out = output(&fixture);
    let ghost = |n: usize, masks| {
        let size = Size::new(70.0, 79.0).expect("a size");
        let (x, y) = at(n);
        let area = Rect::new(Point::new(x, y + 200.0), size).expect("a rectangle");
        SceneGhost {
            key: SnapshotKey(9300 + n as u64),
            id: Id::new(),
            content: (70, 79).into(),
            drawn: area,
            alpha: 1.0,
            decodes: Vec::new(),
            glass: Default::default(),
            clip: None,
            look: Some(GhostLook {
                visual: bent(area),
                area,
                part: part_of(area, area),
            }),
        }
        .with_glasses([glasses[n].clone()].into(), masks, &out)
    };
    // How many rectangles the windows' masks draw in the frame, which ghosts' it draws for the
    // first time or settles as none, and which ghosts blur.
    let mut framed = |ghosts: Vec<SceneGhost>| {
        let mut scene = bent_scene(&mut fixture);
        scene.ghosts = ghosts;
        let mut frame = frame_of(&fixture);
        attached(&mut fixture, &mut scene, &mut frame);
        let windows = scene.windows.iter().flat_map(|w| {
            let ui = w.decoration.as_ref().map(|d| &d.ui);
            glass_pieces(ui.and_then(|ui| ui.pieces.as_ref()))
        });
        let windows = windows.filter(|g| g.rights() == GlassRights::Blurs);
        let drawn: usize = windows.map(|g| g.coverage::<()>(&[]).len()).sum();
        let ghosts = scene.ghosts.iter().map(|ghost| {
            let unsettled = ghost.glass.unsettled.iter().map(|mask| mask.admitted);
            let blurs = glass_pieces(ghost.glass.pieces.as_ref()).len();
            (unsettled.collect::<Vec<_>>(), blurs)
        });
        (drawn, ghosts.collect::<Vec<_>>())
    };
    let first = framed((0..3).map(|n| ghost(n, Vec::new())).collect());
    let (yes, no) = (vec![true], vec![false]);
    assert_eq!(
        first,
        (3 * 512, vec![(yes.clone(), 1), (no.clone(), 0), (no, 0)])
    );

    let mask = |n: usize, image| vec![GhostMask::of(&glasses[n], image)];
    let settled = [
        ghost(0, mask(0, Some(SnapshotKey(9400)))),
        ghost(1, mask(1, None)),
        ghost(2, mask(2, None)),
        ghost(3, Vec::new()),
    ];
    let next = framed(settled.into());
    let none = Vec::new();
    let settled = [(none.clone(), 1), (none.clone(), 0), (none, 0), (yes, 1)];
    assert_eq!(next, (3 * 512, settled.into()), "a window closed later");
}

/// What lies over a bent window's glass is cut out of its mask while that makes no more rectangles
/// of it than the frame counted: what is left in lies under it.
#[test]
fn a_masks_holes_make_no_more_rectangles_than_were_counted() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (toplevel, window) = decorated(&mut fixture, &mut client, plain_frame());
    // Its surface's upper half, then a row under it.
    let region = [(0, 0, 64, 24), (0, 30, 64, 1)];
    blur(&mut fixture, &mut client, toplevel, &region);
    let rest = rest_of(&fixture, window);
    let mut scene = scene_of(&mut fixture);
    scene.windows[0].visual = Some(VisualState {
        squeeze: Some(crate::fx::Squeeze {
            into: Rect::new(Point::new(600.0, 700.0), rest.size()).expect("a target"),
            t: 0.4,
        }),
        ..VisualState::identity(rest)
    });
    let mut frame = frame_of(&fixture);
    attached(&mut fixture, &mut scene, &mut frame);
    let ui = scene.windows[0].decoration.as_ref().map(|d| &d.ui);
    let glasses = glass_pieces(ui.and_then(|ui| ui.pieces.as_ref()));
    let [glass] = &glasses[..] else {
        panic!("its client's: {glasses:?}");
    };
    // The client's corner is at (103, 128).
    let mask = |hole| glass.coverage::<()>(&[hole]).len();
    assert_eq!(mask(px(103, 158, 64, 1)), 1, "the row is hidden whole");
    assert_eq!(mask(px(103, 128, 32, 24)), 2, "half of the upper one");
    assert_eq!(mask(px(120, 135, 9, 9)), 2, "not in four around it");
}

/// The popup of a window with rounded corners does not bend with it: it stays as it is, and so
/// does its blur.
#[test]
fn on_a_mesh_a_rounded_windows_popup_keeps_its_blur() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let look = Style {
        corner_radius: Some(12.0),
        ..Style::default()
    };
    let look = framed_looking((64, 48), look, None);
    let (toplevel, window) = decorated(&mut fixture, &mut client, look);
    popup(&mut fixture, &mut client, toplevel);
    let resting = drawn(&mut fixture);
    let popups = shown(glasses(&resting)[0]);
    let rest = rest_of(&fixture, window);
    let mut scene = scene_of(&mut fixture);
    scene.windows[0].visual = Some(VisualState {
        squeeze: Some(crate::fx::Squeeze {
            into: Rect::new(Point::new(600.0, 700.0), rest.size()).expect("a target"),
            t: 0.4,
        }),
        in_place: 0.5,
        ..VisualState::identity(rest)
    });
    let mut frame = frame_of(&fixture);
    let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
    assert!(order(&elements).starts_with("sg"), "{elements:?}");
    let [glass] = glasses(&elements)[..] else {
        panic!("the popup's: {elements:?}");
    };
    assert_eq!(shown(glass), popups);
    assert_eq!(glass.blurs()[0].multiply, [0.5; 4]);
}

/// A decorated window's blur goes into its ghost as it closes: moved into the ghost's image,
/// blurred where the ghost is drawn, at its alpha.
#[test]
fn the_blur_goes_with_a_closing_window() {
    use crate::elements::scene::SceneGhost;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    decorated(&mut fixture, &mut client, plain_frame());
    let elements = drawn(&mut fixture);
    // Its image: the decorated box at (100, 100), drawn at half its width.
    let glass = glasses(&elements)[0];
    let taken = GhostGlass::of(glass.lie(), (-100, -100), Scale120::ONE).expect("in the image");
    let half = Size::new(35.0, 79.0).expect("a size");
    let ghost = SceneGhost {
        key: SnapshotKey(9201),
        id: Id::new(),
        content: (70, 79).into(),
        drawn: Rect::new(Point::new(600.0, 100.0), half).expect("a rectangle"),
        alpha: 0.5,
        decodes: Vec::new(),
        glass: Default::default(),
        clip: None,
        look: None,
    };
    let mut scene = SceneSnapshot {
        ghosts: vec![ghost.with_glasses([taken].into(), Vec::new(), &output(&fixture))],
        ..SceneSnapshot::default()
    };
    let mut frame = frame_of(&fixture);
    attached(&mut fixture, &mut scene, &mut frame);
    let made = glass_pieces(scene.ghosts[0].glass.pieces.as_ref());
    let [glass] = &made[..] else {
        panic!("the ghost's glass: {made:?}");
    };
    // The client lies at (3, 28) in the image: out to whole pixels.
    assert_eq!(shown(glass), [px(601, 128, 33, 48)]);
    assert_eq!(glass.blurs()[0].multiply, [0.5; 4]);
    assert_eq!(glass.rights(), GlassRights::Blurs);
}

/// A decoration's glass that leaves the client out is drawn over it too while its window is scaled
/// and moved: the client's gives way to it just then. A window closed at any time leaves its ghost
/// both, to be drawn by the same rule.
#[test]
fn a_clients_blur_gives_way_to_a_decorations_drawn_whole() {
    for scaled in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let look = glass_frame(Some(false), None);
        let (_, window) = decorated(&mut fixture, &mut client, look);
        let rest = rest_of(&fixture, window);
        let mut scene = scene_of(&mut fixture);
        if scaled {
            let half = Size::new(rest.width() / 2.0, rest.height() / 2.0).expect("a size");
            scene.windows[0].visual = Some(VisualState {
                drawn: Rect::new(Point::new(300.0, 200.0), half).expect("a rectangle"),
                ..VisualState::identity(rest)
            });
        }
        let mut frame = frame_of(&fixture);
        let paint = attached(&mut fixture, &mut scene, &mut frame);
        let ui = scene.windows[0].decoration.as_ref().map(|d| &d.ui);
        let live = glass_pieces(ui.and_then(|ui| ui.pieces.as_ref()));
        let clients = live.iter().filter(|g| g.is_clients()).count();
        assert_eq!(clients, usize::from(!scaled), "scaled: {scaled}");

        let latest = paint.latest_pieces(window, fixture.output_id());
        let lies = latest.expect("its latest").glasses();
        // Its image: the decorated box, whose corner lay at (100, 100).
        let taken = lies.map(|lie| GhostGlass::of(lie, (-100, -100), Scale120::ONE));
        let taken: Vec<_> = taken.map(|g| g.expect("in the image")).collect();
        let to = Affine2::translation(600.0, 100.0);
        let mapped = |map: Affine2<_>| {
            GlassDrawn::Mapped(GlassMap {
                map: map.then(&to).homography(),
                alpha: 1.0,
            })
        };
        let cases = [
            ("moved", mapped(Affine2::identity()), 0),
            ("scaled", mapped(Affine2::scaling(0.5, 0.5)), 0),
            ("turned", mapped(Affine2::rotation(0.3)), 1),
            (
                "through its mask",
                GlassDrawn::Masked(MaskReach::Anywhere(px(0, 0, 400, 300))),
                1,
            ),
        ];
        let frame = frame_of(&fixture);
        for (what, drawn, expected) in cases {
            let made = taken.iter();
            let made = made.filter_map(|g| g.glass(SnapshotKey(1), &drawn, Scale120::ONE, &frame));
            let (clients, decorations): (Vec<_>, Vec<_>) = made.partition(|g| g.is_clients());
            let numbers = (clients.len(), decorations.len());
            assert_eq!(numbers, (expected, 1), "{what}, closed scaled: {scaled}");
        }
        // The client's corner is (3, 28) from its frame's.
        let clients = taken.iter().filter(|g| g.lie().is_clients());
        let regions: Vec<_> = clients.map(|g| g.lie().whole()).collect();
        assert_eq!(regions, [Some(px(3, 28, 64, 48))]);
    }
}

/// In a crossfade the blur lies behind the one plane that draws both contents.
#[test]
fn the_blur_lies_behind_a_crossfade() {
    use crate::elements::scene::{SceneCrossfade, SceneSample};

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (100.0, 100.0));
    blur(&mut fixture, &mut client, toplevel, &[(0, 0, 64, 48)]);
    let window = latest(&fixture);
    let (_, look) = looks(rest_of(&fixture, window))[0].clone();
    let mut scene = scene_of(&mut fixture);
    let mut renderer = RecordingRenderer::new();
    let mut sample = |key| {
        renderer.add_snapshot(SnapshotKey(key), (64, 48).into());
        SceneSample {
            key: SnapshotKey(key),
            src: Rectangle::from_size((64.0, 48.0).into()),
            revision: 1,
            decodes: Vec::new(),
        }
    };
    let (old, new) = (sample(1), Some(sample(2)));
    scene.windows[0].visual = Some(look);
    scene.windows[0].crossfade = Some(SceneCrossfade {
        old,
        new,
        id: Id::new(),
        t: 0.5,
        old_clip: None,
    });
    let mut frame = frame_of(&fixture);
    attached(&mut fixture, &mut scene, &mut frame);
    let out = output(&fixture);
    let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
        .expect("the elements")
        .elements;
    assert!(matches!(
        &elements[..],
        [OutputElement::Picture(_), behind] if glass(behind).is_some()
    ));
}

/// A window an overview mode shows small or on a face has no blur there; what lies in front of
/// the mode keeps its own, and so does a window that rests behind a backdrop that lets it
/// through.
#[test]
fn an_overview_modes_windows_have_no_blur() {
    use crate::elements::declared::SceneDeclared;
    use crate::elements::effect::ThumbnailKey;
    use crate::elements::scene::{
        SceneCover, SceneCube, SceneFace, SceneMiniature, SceneOverview, SceneThumbnail,
    };

    const KEY: ThumbnailKey = ThumbnailKey(9202);
    let cover = |alpha| SceneCover {
        id: Id::new(),
        color: Color32F::new(0.0, 0.0, 0.0, alpha),
    };
    let overview = |scene: &SceneSnapshot, alpha| {
        let w = &scene.windows[0];
        let size = Size::new(64.0, 48.0).expect("a size");
        SceneOverview {
            backdrop: Some(cover(alpha)),
            windows: vec![SceneMiniature {
                window: w.window.clone(),
                id: Id::new(),
                part: 0,
                loc: w.loc,
                projection: None,
                scale: 0.5,
                offset: Point::new(300.0, 300.0),
                tint: [1.0; 4],
                decoration: None,
                thumbnail: Some(SceneThumbnail {
                    key: KEY,
                    rest: Rect::new(w.loc, size).expect("a rectangle"),
                    revision: 1,
                    decodes: Vec::new(),
                    names: crate::capture::AllNames::default(),
                }),
            }],
        }
    };
    for (mode, behind) in [("expo", 0), ("switcher", 1), ("cube", 0), ("declared", 0)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = bare(&mut fixture, &mut client, (100.0, 100.0));
        blur(&mut fixture, &mut client, toplevel, &[(0, 0, 64, 48)]);
        panel(&mut fixture, &mut client, Layer::Overlay);
        let mut scene = scene_of(&mut fixture);
        match mode {
            "expo" => scene.overview = Some(overview(&scene, 1.0)),
            "switcher" => scene.overview = Some(overview(&scene, 0.5)),
            "cube" => {
                let windows = std::mem::take(&mut scene.windows);
                scene.cube = Some(SceneCube {
                    background: cover(1.0),
                    faces: vec![SceneFace {
                        part: 0,
                        map: koke_geom::Homography::identity(),
                        fold: None,
                        brightness: 1.0,
                        fill: Id::new(),
                        windows,
                    }],
                });
            }
            _ => {
                scene.declared = Some(SceneDeclared {
                    background: Some(cover(1.0)),
                    nodes: Vec::new(),
                });
            }
        }
        let mut frame = frame_of(&fixture);
        attached(&mut fixture, &mut scene, &mut frame);
        let mut renderer = RecordingRenderer::new();
        renderer.add_thumbnail(KEY, (32, 24).into());
        let out = output(&fixture);
        let elements = output_elements(&mut renderer, &scene, &out, &mut OverlayCache::new())
            .expect("the elements")
            .elements;
        assert!(order(&elements).starts_with("sg"), "{mode}: {elements:?}");
        let made: Vec<_> = glasses(&elements).iter().map(|g| shown(g)).collect();
        let resting = vec![px(100, 100, 64, 48)];
        let mut expected = vec![vec![px(0, 0, 40, 30)]];
        expected.extend(std::iter::repeat_n(resting, behind));
        assert_eq!(made, expected, "{mode}");
        let pictures = elements.len() - made.len();
        assert!(pictures > 2 || mode == "declared", "{mode}: {elements:?}");
    }
}

// ---- the output's blur area ----

/// A frame whose glasses do not blur (switched off, its blur fallen back), or that hides the
/// windows, has none.
#[test]
fn a_frame_that_does_not_blur_makes_no_glass() {
    use crate::elements::scene::{SceneCover, SceneLock};

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (0.0, 0.0));
    blur(&mut fixture, &mut client, toplevel, &[(0, 0, 64, 48)]);
    let frames = [
        ("switched off", frame_of(&fixture).with_client_blur(None)),
        (
            "fallen back",
            AeroFrame::new((800, 600).into(), false).with_client_blur(Some(BLUR)),
        ),
    ];
    for (what, mut frame) in frames {
        let mut scene = scene_of(&mut fixture);
        let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
        assert_eq!(order(&elements), "s", "{what}");
        assert_eq!(frame.take_clients_blurred().len(), 0, "{what}");
    }

    let mut scene = scene_of(&mut fixture);
    scene.lock = Some(SceneLock {
        surface: None,
        cover: SceneCover {
            id: Id::new(),
            color: Color32F::BLACK,
        },
    });
    let mut frame = frame_of(&fixture);
    drawn_in(&mut fixture, &mut scene, &mut frame);
    assert_eq!(frame.take_clients_blurred().len(), 0, "locked");
}

/// What lies over the frontmost window goes first, then that window; past the area a client's
/// glass draws the blur the output kept, and is counted.
#[test]
fn clients_glasses_share_the_outputs_blur_area_from_the_front() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let behind = bare(&mut fixture, &mut client, (400.0, 300.0));
    blur(&mut fixture, &mut client, behind, &[(0, 0, 64, 48)]);
    let front = bare(&mut fixture, &mut client, (100.0, 100.0));
    blur(&mut fixture, &mut client, front, &[(0, 0, 64, 48)]);
    let elements = drawn(&mut fixture);
    let made = glasses(&elements);
    assert_eq!(
        shown(made[0]),
        [px(100, 100, 64, 48)],
        "the window in front"
    );
    let one = made[0].read_area();
    assert_eq!(made.len(), 2);

    let popup = popup(&mut fixture, &mut client, front);
    let elements = drawn(&mut fixture);
    let small = glasses(&elements)[0].read_area();
    assert!(small < one);
    let mut scene = scene_of(&mut fixture);
    let mut frame = frame_of(&fixture).with_blur_area(small);
    let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
    let rights: Vec<_> = glasses(&elements).iter().map(|g| g.rights()).collect();
    let kept = GlassRights::KeptOnly { draws_stale: true };
    assert_eq!(rights, [GlassRights::Blurs, kept, kept], "the popup first");
    client.destroy_popup(popup).expect("closed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let mut scene = scene_of(&mut fixture);
    let mut frame = frame_of(&fixture).with_blur_area(one);
    let elements = drawn_in(&mut fixture, &mut scene, &mut frame);
    let rights: Vec<_> = glasses(&elements).iter().map(|g| g.rights()).collect();
    assert_eq!(
        rights,
        [
            GlassRights::Blurs,
            GlassRights::KeptOnly { draws_stale: true }
        ]
    );
    assert_eq!(
        (frame.clients_past().kept, frame.clients_past().unblurred),
        (1, 0)
    );
    assert!(frame.past_area().is_empty(), "no decoration's");
    let ids: Vec<u64> = glasses(&elements)
        .iter()
        .flat_map(|g| g.glass_ids())
        .collect();
    assert_eq!(frame.take_clients_blurred(), ids.into_iter().collect());
}

/// A region of a rounded shape, a rectangle a row, is one blur drawn on the rows alone.
#[test]
fn a_region_of_many_rows_is_one_blur() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = bare(&mut fixture, &mut client, (0.0, 0.0));
    let rows = rounded_rows();
    blur(&mut fixture, &mut client, toplevel, &rows);
    let elements = drawn(&mut fixture);
    let [glass] = glasses(&elements)[..] else {
        panic!("one glass: {elements:?}");
    };
    assert_eq!(glass.blurs().len(), 1);
    let asked: i32 = rows.iter().map(|r| r.2).sum();
    assert_eq!(covered(&shown(glass)), asked);
}
