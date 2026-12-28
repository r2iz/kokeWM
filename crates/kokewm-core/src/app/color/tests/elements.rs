// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan W1 (4.2 steps 3–5; 3 の 15, 16; ADR-029 decisions 9, 10, 22–24, 39): what the
//! scene draws a surface with, from its applied color. An untagged surface and one of an
//! identity description are Smithay's plain elements; any other is drawn in color (its
//! decode, the same on every output, and its window's adaptation to the output's target)
//! under an id of its color and of the adaptation, so that a new color of the surface or of
//! its window (its headroom) draws it whole. Under the curve, a window of two or more
//! visible surfaces is its raw layer adapted once (CP-M5b-0's D-2); its planes under an
//! effect draw in color; every kind of root draws its surfaces in color.

use koke_color::{AdaptKind, AdaptTarget, DisplayLuminance, Nits, OutputColor, SurfaceDecode, Tf};
use koke_geom::{OutputFrame, Rect, Scale120, Size};
use koke_render::ops::TextureColor;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::{Frame, ImportMem, Renderer};
use smithay::utils::Rectangle;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::{bound, children, described, gamma22, named, pq, window_surface};
use crate::app::color::planned_colors;
use crate::elements::overlay::{OverlayCache, output_elements_at};
use crate::elements::scene::{OutputElement, SceneSnapshot, SceneWindowLayer};
use crate::fx::VisualState;
use crate::testkit::client::{
    ClientColorManager, ClientSurface, ClientToplevel, LayerSpec, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordedOp, RecordingFramebuffer, RecordingRenderer};

const PERCEPTUAL: u32 = 0;

type Elements = Vec<OutputElement<RecordingRenderer>>;

/// The target of DP-2 in HDR10 (peak 1107.1 cd/m² over SDR white at 203).
fn hdr10() -> AdaptTarget {
    let nits = |v| Nits::new(v).expect("a luminance");
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
    .adapt_target()
    .expect("a target")
}

/// The fixture's output's frame.
fn frame(fixture: &Fixture) -> OutputFrame {
    fixture
        .state()
        .output_frame(fixture.output_id())
        .expect("the fixture's output")
}

/// The scene of the fixture's output now, as the app makes it.
fn scene(fixture: &mut Fixture) -> SceneSnapshot {
    let id = fixture.output_id();
    fixture.state_mut().scene_for(id)
}

/// The elements of `scene` on the fixture's output for `target`.
fn elements_at(
    fixture: &Fixture,
    renderer: &mut RecordingRenderer,
    scene: &SceneSnapshot,
    target: AdaptTarget,
) -> Elements {
    let placed = output_elements_at(
        renderer,
        scene,
        &frame(fixture),
        &mut OverlayCache::new(),
        target,
    )
    .expect("the elements");
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    placed.elements
}

/// The elements of the fixture's scene now for `target`.
fn drawn(fixture: &mut Fixture, target: AdaptTarget) -> Elements {
    let scene = scene(fixture);
    elements_at(fixture, &mut RecordingRenderer::new(), &scene, target)
}

/// The element of `surface` among `elements`: its plain element, or the color element of
/// its client buffer.
fn element_of<'a>(
    elements: &'a Elements,
    surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
) -> &'a OutputElement<RecordingRenderer> {
    let plain = Id::from_wayland_resource(surface);
    elements
        .iter()
        .find(|e| match e {
            OutputElement::Surface(e) => *e.id() == plain,
            OutputElement::ColorSurface(e) => *e.surface_id() == plain,
            _ => false,
        })
        .unwrap_or_else(|| panic!("no element of the surface in {elements:?}"))
}

/// The color `element` draws in; `None` for a plain element.
fn color_of(element: &OutputElement<RecordingRenderer>) -> Option<TextureColor> {
    match element {
        OutputElement::Surface(_) => None,
        OutputElement::ColorSurface(e) => Some(e.color()),
        other => panic!("not a surface's element: {other:?}"),
    }
}

/// A v2 client of `fixture` with a mapped toplevel and its color object.
fn colored_toplevel(
    fixture: &mut Fixture,
) -> (
    TestClient,
    ClientColorManager,
    ClientToplevel,
    crate::testkit::client::ClientColorSurface,
) {
    let (mut client, manager) = bound(fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (client, manager, toplevel, color)
}

/// Sets the description of `requests` on `color` and commits `surface`.
fn tag(
    fixture: &mut Fixture,
    client: &mut TestClient,
    manager: ClientColorManager,
    color: crate::testkit::client::ClientColorSurface,
    surface: impl Into<ClientSurface>,
    requests: &[crate::testkit::client::ParamsRequest],
) {
    let description = described(client, manager, requests);
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .set_surface_description(color, description, PERCEPTUAL)
        .expect("a set");
    client.commit_surface(surface).expect("a commit");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// The decode of `color`, which draws a surface's samples.
fn decode_of(color: TextureColor) -> SurfaceDecode {
    color.decode.expect("a decode")
}

/// m5b-plan 3 の 15 (L2): an untagged surface, one whose color object set nothing, and one
/// of the identity description (gamma22 on sRGB's primaries) are Smithay's plain elements,
/// under the surface's own id, on SDR and on HDR alike.
#[test]
fn untagged_and_identity_surfaces_are_their_plain_elements() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    let surface = window_surface(&fixture);
    for target in [AdaptTarget::sdr(), hdr10()] {
        let elements = drawn(&mut fixture, target);
        assert!(
            color_of(element_of(&elements, &surface)).is_none(),
            "untagged"
        );
    }
    tag(
        &mut fixture,
        &mut client,
        manager,
        color,
        toplevel,
        &gamma22(),
    );
    for target in [AdaptTarget::sdr(), hdr10()] {
        let elements = drawn(&mut fixture, target);
        let element = element_of(&elements, &surface);
        assert!(color_of(element).is_none(), "the identity");
        assert_eq!(*element.id(), Id::from_wayland_resource(&surface));
    }
}

/// ADR-029 decisions 9, 10 and 22 (L2): a PQ surface is drawn decoded (PQ on BT.2020, the
/// same decode on every output) and adapted to the output's target (the curve toward SDR
/// white on SDR, toward the panel's peak on HDR10), under an id that is neither the
/// surface's nor the same on both outputs; the frame draws it with its color.
#[test]
fn a_pq_window_is_drawn_decoded_and_adapted_to_its_outputs_target() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    tag(&mut fixture, &mut client, manager, color, toplevel, &pq());
    let surface = window_surface(&fixture);

    let mut ids = Vec::new();
    let mut decodes = Vec::new();
    for target in [AdaptTarget::sdr(), hdr10()] {
        let elements = drawn(&mut fixture, target);
        let element = element_of(&elements, &surface);
        let color = color_of(element).expect("in color");
        assert_eq!(decode_of(color).tf(), Tf::St2084Pq);
        let adapt = color.adapt.expect("adapted");
        assert_eq!(adapt.kind(), AdaptKind::Curve, "PQ's headroom is past both");
        assert_eq!(adapt.target(), target);
        assert_ne!(*element.id(), Id::from_wayland_resource(&surface));
        ids.push(element.id().clone());
        decodes.push(decode_of(color));
    }
    assert_ne!(ids[0], ids[1], "another adaptation, another element");
    assert_eq!(decodes[0], decodes[1], "the decode is the output's to none");

    let scene = scene(&mut fixture);
    let mut renderer = RecordingRenderer::new();
    let elements = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    let element = element_of(&elements, &surface);
    let expected = color_of(element).expect("in color");
    let ops = draw_whole(&mut renderer, element, &frame(&fixture));
    let [RecordedOp::SurfaceColor { color, alpha, .. }] = ops.as_slice() else {
        panic!("{ops:?}");
    };
    assert_eq!((*color, *alpha), (expected, 1.0));
}

/// Draws `element` whole on a frame of `out` of `renderer`: what the frame records.
fn draw_whole(
    renderer: &mut RecordingRenderer,
    element: &impl RenderElement<RecordingRenderer>,
    out: &OutputFrame,
) -> Vec<RecordedOp> {
    let size = out.mode_size();
    let mut framebuffer = RecordingFramebuffer::new((size.w(), size.h()).into());
    let scale = smithay::utils::Scale::from(1.0);
    let geometry = element.geometry(scale);
    let mut frame = renderer
        .render(
            &mut framebuffer,
            (size.w(), size.h()).into(),
            smithay::utils::Transform::Normal,
        )
        .expect("a frame");
    element
        .draw(
            &mut frame,
            element.src(),
            geometry,
            &[Rectangle::from_size(geometry.size)],
            &[],
            None,
        )
        .expect("drawn");
    let _ = frame.finish().expect("finished");
    renderer.take_frames().pop().expect("a frame").ops
}

/// m5b-plan 4.2's table of invalidations, rows 1 and 2 (L2): the same color keeps the
/// element; a new color of the surface (a commit of the description alone) is another
/// element; and so is a new adaptation of its window, when another surface of it (a
/// subsurface) comes to need the curve.
#[test]
fn a_new_color_or_a_new_window_headroom_is_another_element() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, top_color) = colored_toplevel(&mut fixture);
    // gamma22 on BT.2020: not the identity, no headroom over SDR white: the clamp.
    let wide = named(TransferFunction::Gamma22, Primaries::Bt2020);
    tag(
        &mut fixture,
        &mut client,
        manager,
        top_color,
        toplevel,
        &wide,
    );
    let surface = window_surface(&fixture);
    let id = |fixture: &mut Fixture| {
        let elements = drawn(fixture, AdaptTarget::sdr());
        let element = element_of(&elements, &surface);
        (element.id().clone(), color_of(element).expect("in color"))
    };
    let (first, clamped) = id(&mut fixture);
    assert_eq!(clamped.adapt.map(|a| a.kind()), Some(AdaptKind::ClampOnly));
    assert_eq!(
        id(&mut fixture).0,
        first,
        "the same color, the same element"
    );

    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a new buffer, the same color");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(id(&mut fixture).0, first, "a new buffer of the same color");

    let subsurface = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a buffer");
    client
        .set_subsurface_sync(subsurface, false)
        .expect("desync");
    client.commit(toplevel).expect("the parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        id(&mut fixture).0,
        first,
        "an untagged subsurface needs nothing"
    );

    let sub_color = client
        .get_color_surface(manager, subsurface)
        .expect("a color object");
    tag(
        &mut fixture,
        &mut client,
        manager,
        sub_color,
        subsurface,
        &pq(),
    );
    let (curved, color) = id(&mut fixture);
    assert_eq!(color.adapt.map(|a| a.kind()), Some(AdaptKind::Curve));
    assert_ne!(curved, first, "the window's headroom changed");

    tag(
        &mut fixture,
        &mut client,
        manager,
        top_color,
        toplevel,
        &pq(),
    );
    let (recolored, _) = id(&mut fixture);
    assert_ne!(recolored, curved, "a new color of the surface");
}

/// A layer texture of `renderer` for a scene's window: an image of `w`x`h`.
fn layer_texture(renderer: &mut RecordingRenderer, w: i32, h: i32) -> SceneWindowLayer {
    let texture = renderer
        .import_memory(
            &vec![0; (w * h * 4) as usize],
            smithay::backend::allocator::Fourcc::Argb8888,
            (w, h).into(),
            false,
        )
        .expect("an import");
    SceneWindowLayer {
        id: Id::new(),
        texture: std::rc::Rc::new(texture),
        rect: Rectangle::from_size((w, h).into()),
        scale: Scale120::ONE,
        revision: 1,
    }
}

/// CP-M5b-0's D-2 (J-2353, L2): under the curve, a window that shows two or more surfaces
/// (a PQ video and its untagged OSD subsurface) is its raw layer adapted once, when the scene
/// carries it: one element, none of its surfaces; without the layer, each surface is curved
/// on its own (the OSD too). A window of one such surface is the surface, curved.
#[test]
fn a_curved_window_of_two_surfaces_is_its_layer_adapted_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    tag(&mut fixture, &mut client, manager, color, toplevel, &pq());
    let alone = drawn(&mut fixture, AdaptTarget::sdr());
    assert!(
        !alone.iter().any(|e| matches!(e, OutputElement::Layer(_))),
        "one surface: no layer"
    );
    let subsurface = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a buffer");
    client.commit(toplevel).expect("the parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let surface = window_surface(&fixture);
    let osd = children(&surface).pop().expect("the subsurface");

    let without = drawn(&mut fixture, AdaptTarget::sdr());
    let video_color = color_of(element_of(&without, &surface)).expect("in color");
    let adapt = video_color.adapt.expect("curved");
    assert_eq!(adapt.kind(), AdaptKind::Curve);
    assert_eq!(
        color_of(element_of(&without, &osd)),
        Some(TextureColor::adapted(adapt)),
        "the OSD takes its window's curve"
    );

    let mut renderer = RecordingRenderer::new();
    let mut scene = scene(&mut fixture);
    scene.windows[0].layer = Some(layer_texture(&mut renderer, 64, 48));
    let with = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    let layers: Vec<_> = with
        .iter()
        .filter_map(|e| match e {
            OutputElement::Layer(layer) => Some(layer.adapt()),
            _ => None,
        })
        .collect();
    assert_eq!(layers, [adapt], "the layer, adapted once");
    assert!(
        !with.iter().any(|e| matches!(
            e,
            OutputElement::Surface(_) | OutputElement::ColorSurface(_)
        )),
        "no surface of it: {with:?}"
    );
    let layer = with
        .iter()
        .find(|e| matches!(e, OutputElement::Layer(_)))
        .expect("the layer");
    let ops = draw_whole(&mut renderer, layer, &frame(&fixture));
    let [RecordedOp::SurfaceColor { color, .. }] = ops.as_slice() else {
        panic!("{ops:?}");
    };
    assert_eq!(*color, TextureColor::adapted(adapt));
}

#[test]
fn a_rounded_client_and_translucent_popup_are_adapted_as_one_composite() {
    use crate::app::window_layers::{Slot, wanted_layers};
    use crate::elements::effect::Radii;
    use crate::elements::scene::{SceneDecoration, SceneUi};
    use crate::testkit::client::{PopupParent, PopupSpec};
    use smithay::desktop::PopupManager;

    let mut fixture = Fixture::new().unwrap();
    let (mut client, manager, top, color) = colored_toplevel(&mut fixture);
    tag(&mut fixture, &mut client, manager, color, top, &pq());
    let popup = client
        .create_popup(
            PopupParent::Toplevel(top),
            PopupSpec::at((60, 43), (12, 12)),
        )
        .unwrap();
    client.commit_popup(popup).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    client.set_alpha_multiplier(popup, u32::MAX / 2).unwrap();
    client
        .ack_popup_and_attach(
            popup,
            ShmContents::White {
                width: 12,
                height: 12,
            },
        )
        .unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let root = window_surface(&fixture);
    let (popup, _) = PopupManager::popups_for_surface(&root).next().unwrap();
    let mut scene = scene(&mut fixture);
    let (id, _) = fixture.state().windows().iter().next().unwrap();
    let mut ui = SceneUi::of(id);
    ui.client_radii = Radii([0.0, 0.0, 8.0, 8.0]);
    let mut renderer = RecordingRenderer::new();
    let composite = layer_texture(&mut renderer, 72, 55);
    let id = composite.id.clone();
    ui.client_composite = Some(composite);
    scene.windows[0].decoration = Some(SceneDecoration { ui });
    assert_eq!(
        wanted_layers(&scene, &crate::app::color::planned_colors(), Scale120::ONE),
        [Slot::Window(0)]
    );
    let elements = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    let [OutputElement::Layer(layer)] = elements.as_slice() else {
        panic!("one adapted composite: {elements:?}");
    };
    assert_eq!(layer.adapt().kind(), AdaptKind::Curve);
    assert_eq!(
        layer.surface_ids(),
        &[
            Id::from_wayland_resource(popup.wl_surface()),
            Id::from_wayland_resource(&root)
        ]
    );
    assert_ne!(layer.id(), &id);
}

/// ADR-040: a window's layer shows its popup and its subsurface with its lowest surface, so
/// that nothing lies between them to blur: of the glasses their surfaces ask for the lowest's
/// alone is drawn, right behind the layer; as the window rests, and as fx fades it.
#[test]
fn only_the_lowest_surfaces_glass_lies_behind_a_layer() {
    use crate::app::ui::paint::testing::attach_recorded_in;
    use crate::elements::ui::UiElement;
    use crate::elements::ui::aero::AeroElement;
    use crate::testkit::client::{PopupParent, PopupSpec};

    let white = |width, height| ShmContents::White { width, height };
    for faded in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager, top, color) = colored_toplevel(&mut fixture);
        client.attach_shm(top, white(64, 48)).expect("translucent");
        tag(&mut fixture, &mut client, manager, color, top, &pq());
        let child = client.create_subsurface(top, (10, 10)).expect("one");
        client
            .attach_subsurface_shm(child, white(20, 20))
            .expect("contents");
        client
            .set_blur_region(child, Some(&[(0, 0, 20, 20)]))
            .expect("asked");
        client.commit_subsurface(child).expect("a commit");
        // While fx draws the window, a popup keeps it from its layer.
        if !faded {
            let spec = PopupSpec::at((30, 30), (12, 12));
            let popup = client
                .create_popup(PopupParent::Toplevel(top), spec)
                .expect("a popup");
            client.commit_popup(popup).expect("its initial commit");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            client
                .set_blur_region(popup, Some(&[(0, 0, 12, 12)]))
                .expect("asked");
            client
                .ack_popup_and_attach(popup, white(12, 12))
                .expect("mapped");
        }
        client
            .set_blur_region(top, Some(&[(0, 0, 64, 48)]))
            .expect("asked");
        client.commit(top).expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let mut renderer = RecordingRenderer::new();
        let mut scene = scene(&mut fixture);
        let window = &mut scene.windows[0];
        window.layer = Some(layer_texture(&mut renderer, 64, 48));
        if faded {
            let size = Size::new(64.0, 48.0).expect("a size");
            let rest = Rect::new(window.loc, size).expect("a rect");
            window.visual = Some(VisualState {
                alpha: 0.5,
                ..VisualState::identity(rest)
            });
        }
        let output = fixture.output_id();
        let size = frame(&fixture).physical_size();
        let state = fixture.state_mut();
        let mut glasses =
            state.glass_frame(output, (size.w(), size.h()).into(), Default::default());
        attach_recorded_in(state, output, &mut scene, Some(&mut glasses));
        let elements = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
        let [
            OutputElement::Layer(_) | OutputElement::Picture(_),
            OutputElement::Ui(UiElement::Aero(behind)),
        ] = elements.as_slice()
        else {
            panic!("{faded}: the layer and one glass: {elements:?}");
        };
        let AeroElement::Glass(glass) = &**behind else {
            panic!("{faded}: {behind:?}");
        };
        let shown: Vec<_> = glass.shown().map(|r| (r.size.w, r.size.h)).collect();
        assert_eq!(shown, [(64, 48)], "{faded}");
    }
}

/// m5b-plan 4.2 step 4 (L2): a window fx draws (here half faded) is its surfaces on planes,
/// each in its color: the plane of a PQ surface decodes it and adapts it.
#[test]
fn an_effect_windows_planes_draw_in_color() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    tag(&mut fixture, &mut client, manager, color, toplevel, &pq());
    let mut scene = scene(&mut fixture);
    let window = &mut scene.windows[0];
    let size = window.window.geometry().size;
    let rest = Rect::new(
        window.loc,
        Size::new(f64::from(size.w), f64::from(size.h)).expect("a size"),
    )
    .expect("a rect");
    window.visual = Some(VisualState {
        alpha: 0.5,
        ..VisualState::identity(rest)
    });
    let elements = elements_at(
        &fixture,
        &mut RecordingRenderer::new(),
        &scene,
        AdaptTarget::sdr(),
    );
    let planes: Vec<TextureColor> = elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Plane(plane) => Some(plane.effect().color),
            _ => None,
        })
        .collect();
    let [color] = planes.as_slice() else {
        panic!("one plane: {elements:?}");
    };
    assert_eq!(decode_of(*color).tf(), Tf::St2084Pq);
    assert_eq!(color.adapt.map(|a| a.kind()), Some(AdaptKind::Curve));
}

/// m5b-plan 4.2's table of roots (L2): a layer surface draws its surface in color, adapted
/// on its own.
#[test]
fn a_layer_surface_draws_in_color() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let layer = client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30))
        .expect("a layer surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(layer).expect("a drawn layer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let color = client
        .get_color_surface(manager, layer)
        .expect("a color object");
    tag(&mut fixture, &mut client, manager, color, layer, &pq());
    let elements = drawn(&mut fixture, AdaptTarget::sdr());
    let colored: Vec<TextureColor> = elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::ColorSurface(e) => Some(e.color()),
            _ => None,
        })
        .collect();
    let [color] = colored.as_slice() else {
        panic!("{elements:?}");
    };
    assert_eq!(decode_of(*color).tf(), Tf::St2084Pq);
    assert_eq!(color.adapt.map(|a| a.kind()), Some(AdaptKind::Curve));
}

/// PQ on BT.2020 in an 8-bit buffer, as koke-color decodes it.
fn pq_decode() -> SurfaceDecode {
    use koke_color::{
        BufferFormat, ImageDescription, NamedPrimaries, ParametricParams, PrimariesParam,
        Representation, SurfaceColorState,
    };
    let description = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
        ..ParametricParams::default()
    })
    .expect("a description");
    SurfaceDecode::from_state(&SurfaceColorState {
        description: Some(description),
        representation: Representation::default(),
        format: BufferFormat::Unorm8Rgb,
    })
    .expect("a decode")
}

/// m5b-plan 4.2's table of roots (a snapshot's seed) and CP-M5b-0's D-3 (L2): a ghost is
/// adapted to the output from the decodes its snapshot was taken with (none: drawn as it
/// is); a crossfade adapts its mix once, from the old snapshot's decodes and the window's
/// now, so an untagged window crossfading from PQ contents is curved, and from untagged
/// contents is not.
#[test]
fn snapshots_are_adapted_from_the_decodes_they_were_taken_with() {
    use crate::elements::effect::SnapshotKey;
    use crate::elements::scene::{SceneCrossfade, SceneGhost, SceneSample};
    use koke_color::OutputAdapt;
    use koke_geom::Point;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("an untagged toplevel");
    let decode = pq_decode();
    let curve = OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
    assert_eq!(curve.kind(), AdaptKind::Curve);
    let mut renderer = RecordingRenderer::new();
    let (old, new) = (SnapshotKey(9001), SnapshotKey(9002));
    renderer.add_snapshot(old, (32, 24).into());
    renderer.add_snapshot(new, (32, 24).into());

    let mut with_ghosts = scene(&mut fixture);
    let place =
        Rect::new(Point::new(0.0, 0.0), Size::new(32.0, 24.0).expect("a size")).expect("a rect");
    let ghost = |key, decodes| SceneGhost {
        key,
        id: Id::new(),
        content: (32, 24).into(),
        drawn: place,
        alpha: 1.0,
        decodes,
        glass: Default::default(),
        clip: None,
        look: None,
    };
    with_ghosts.ghosts = vec![ghost(old, vec![decode]), ghost(new, Vec::new())];
    let elements = elements_at(&fixture, &mut renderer, &with_ghosts, AdaptTarget::sdr());
    let ghosts: Vec<Vec<RecordedOp>> = elements
        .iter()
        .filter(|e| matches!(e, OutputElement::Ghost(_)))
        .map(|e| draw_whole(&mut renderer, e, &frame(&fixture)))
        .collect();
    match ghosts.as_slice() {
        [pq, untagged] => {
            assert!(
                matches!(pq.as_slice(), [RecordedOp::SurfaceColor { color, .. }]
                    if *color == TextureColor::adapted(curve)),
                "the PQ snapshot, curved: {pq:?}"
            );
            assert!(
                matches!(untagged.as_slice(), [RecordedOp::Texture { .. }]),
                "the untagged snapshot, as it is: {untagged:?}"
            );
        }
        other => panic!("two ghosts: {other:?}"),
    }

    let mut crossfade_adapt = |old_decodes: Vec<SurfaceDecode>, fixture: &mut Fixture| {
        let mut scene = scene(fixture);
        let window = &mut scene.windows[0];
        let size = window.window.geometry().size;
        let rest = Rect::new(
            window.loc,
            Size::new(f64::from(size.w), f64::from(size.h)).expect("a size"),
        )
        .expect("a rect");
        window.visual = Some(VisualState::identity(rest));
        let sample = |key, decodes| SceneSample {
            key,
            src: Rectangle::from_size((32.0, 24.0).into()),
            revision: 1,
            decodes,
        };
        window.crossfade = Some(SceneCrossfade {
            old: sample(old, old_decodes),
            new: Some(sample(new, Vec::new())),
            id: Id::new(),
            t: 0.5,
            old_clip: None,
        });
        let elements = elements_at(fixture, &mut renderer, &scene, AdaptTarget::sdr());
        let pictures: Vec<Option<OutputAdapt>> = elements
            .iter()
            .filter_map(|e| match e {
                OutputElement::Picture(plane) => Some(plane.effect().color.adapt),
                _ => None,
            })
            .collect();
        match pictures.as_slice() {
            [adapt] => *adapt,
            other => panic!("one crossfade: {other:?} in {elements:?}"),
        }
    };
    assert_eq!(
        crossfade_adapt(vec![decode], &mut fixture),
        Some(curve),
        "from PQ contents: the mix curved once"
    );
    assert_eq!(
        crossfade_adapt(Vec::new(), &mut fixture),
        None,
        "from untagged contents: as it is"
    );
}

/// The scene's only window moved onto the only face of a cube, seen straight and unlit.
fn on_a_cube(scene: &mut SceneSnapshot) {
    use crate::elements::scene::{SceneCover, SceneCube, SceneFace};
    let window = scene.windows.remove(0);
    scene.cube = Some(SceneCube {
        background: SceneCover {
            id: Id::new(),
            color: smithay::backend::renderer::Color32F::new(0.0, 0.0, 0.0, 1.0),
        },
        faces: vec![SceneFace {
            part: 0,
            map: koke_geom::Homography::identity(),
            fold: None,
            brightness: 1.0,
            fill: Id::new(),
            windows: vec![window],
        }],
    });
}

/// The color of the one solid `elements` draw that is no black behind the windows, whatever
/// draws it.
fn solid_drawn(fixture: &Fixture, elements: &Elements) -> [f32; 4] {
    use crate::elements::effect::SdfShape;
    let mut solids = Vec::new();
    for element in elements {
        match element {
            OutputElement::Shape(shape) => match shape.shape() {
                SdfShape::Fill { color, .. }
                    if *color == smithay::backend::renderer::Color32F::BLACK => {}
                SdfShape::Fill { color, .. } => solids.push(color.components()),
                other => panic!("a fill: {other:?}"),
            },
            OutputElement::ColorSurface(_) | OutputElement::Effect(_) => {
                match &draw_whole(&mut RecordingRenderer::new(), element, &frame(fixture))[..] {
                    [RecordedOp::Solid { color, .. }] => solids.push(color.components()),
                    other => panic!("a solid: {other:?}"),
                }
            }
            _ => {}
        }
    }
    let [solid] = solids[..] else {
        panic!("one solid: {elements:?}");
    };
    solid
}

/// ADR-035 decision 1: a single-pixel buffer in PQ is drawn as its color decoded and adapted,
/// as a buffer of pixels is, also faded, tilted and on a cube's face; in its window's raw layer
/// (a capture of the window, a thumbnail) it is decoded.
#[test]
fn a_pq_single_pixel_is_its_decoded_solid_wherever_it_is_drawn() {
    use crate::fx::Tilt;
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    let value = 0.6_f64;
    let code = (value * f64::from(u32::MAX)) as u32;
    client
        .set_viewport(toplevel, None, Some((64, 48)))
        .expect("a viewport");
    let _pixel = client
        .attach_pixel(toplevel, [code, code, code, u32::MAX])
        .expect("a pixel");
    tag(&mut fixture, &mut client, manager, color, toplevel, &pq());

    let decode = pq_decode();
    let adapt = koke_color::OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
    let whole = adapt
        .apply(decode.apply([value, value, value, 1.0]))
        .map(|v| v as f32);
    assert!((f64::from(whole[0]) - value).abs() > 0.01, "not its code");
    let mut scene = scene(&mut fixture);
    let assert_solid = |scene: &SceneSnapshot, want: [f32; 4], what: &str| {
        let mut renderer = RecordingRenderer::new();
        let elements = elements_at(&fixture, &mut renderer, scene, AdaptTarget::sdr());
        let got = solid_drawn(&fixture, &elements);
        for (got, want) in got.into_iter().zip(want) {
            assert!((got - want).abs() < 1e-4, "{what}: {got} {want}");
        }
    };

    assert_solid(&scene, whole, "as it is");
    let rest = {
        let window = &scene.windows[0];
        let size = Size::new(64.0, 48.0).expect("a size");
        Rect::new(window.loc, size).expect("a rect")
    };
    scene.windows[0].visual = Some(VisualState {
        alpha: 0.5,
        ..VisualState::identity(rest)
    });
    assert_solid(&scene, whole.map(|v| v * 0.5), "faded");
    scene.windows[0].visual = Some(VisualState {
        tilt: Tilt::default().rotated(0.4, 0.2),
        ..VisualState::identity(rest)
    });
    assert_solid(&scene, whole, "tilted");
    scene.windows[0].visual = None;
    let window = scene.windows[0].window.clone();
    on_a_cube(&mut scene);
    assert_solid(&scene, whole, "on a cube");

    let layer = crate::elements::layer::window_layer_elements(
        &mut RecordingRenderer::new(),
        &window,
        (0, 0).into(),
        1.0.into(),
        &planned_colors(),
    );
    let [pixel] = &layer[..] else {
        panic!("one surface: {layer:?}");
    };
    let ops = draw_whole(&mut RecordingRenderer::new(), pixel, &frame(&fixture));
    let [RecordedOp::Solid { color, .. }] = &ops[..] else {
        panic!("a solid: {ops:?}");
    };
    let want = decode.apply([value, value, value, 1.0]);
    for (got, want) in color.components().into_iter().zip(want) {
        assert!(
            (f64::from(got) - want).abs() < 1e-4,
            "in its layer: {ops:?}"
        );
    }
}

/// The colors of the planes among `elements` that draw a surface, and of those that draw a
/// renderer's image (a layer, a thumbnail).
fn plane_colors(elements: &Elements) -> (Vec<TextureColor>, Vec<TextureColor>) {
    let surfaces = elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Plane(plane) => Some(plane.effect().color),
            _ => None,
        })
        .collect();
    let pictures = elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Picture(plane) => Some(plane.effect().color),
            _ => None,
        })
        .collect();
    (surfaces, pictures)
}

/// A PQ toplevel of a v2 client with an untagged 8x8 subsurface (a video and its OSD).
fn pq_window_with_an_osd(
    fixture: &mut Fixture,
) -> (TestClient, ClientColorManager, ClientToplevel) {
    let (mut client, manager, toplevel, color) = colored_toplevel(fixture);
    tag(fixture, &mut client, manager, color, toplevel, &pq());
    let subsurface = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a buffer");
    client.commit(toplevel).expect("the parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (client, manager, toplevel)
}

/// J-2930 (CP-M5b-0's D-2 on the cube): a curved window of two surfaces on a cube's face is
/// its raw layer on one plane, adapted once, when the scene carries the layer; without it,
/// each surface's plane is curved on its own.
#[test]
fn a_curved_window_of_two_surfaces_on_a_cube_face_is_its_layer_adapted_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_client, _manager, _toplevel) = pq_window_with_an_osd(&mut fixture);
    let mut renderer = RecordingRenderer::new();
    let mut scene = scene(&mut fixture);
    on_a_cube(&mut scene);

    let without = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    let (surfaces, pictures) = plane_colors(&without);
    assert_eq!(surfaces.len(), 2, "each surface on its plane: {without:?}");
    assert!(pictures.is_empty());
    let adapt = surfaces[0].adapt.expect("curved");
    assert_eq!(adapt.kind(), AdaptKind::Curve);
    assert!(surfaces.iter().all(|c| c.adapt == Some(adapt)));

    let cube = scene.cube.as_mut().expect("the cube");
    cube.faces[0].windows[0].layer = Some(layer_texture(&mut renderer, 64, 48));
    let with = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    let (surfaces, pictures) = plane_colors(&with);
    assert!(surfaces.is_empty(), "no surface of it: {with:?}");
    assert_eq!(
        pictures,
        [TextureColor::adapted(adapt)],
        "the layer, adapted once"
    );
}

/// J-2929 (ADR-027 decision 2): a curved window of two surfaces that fx draws on planes is
/// its layer on one plane while it has no popup; with one, its popup stays as it is, in
/// front and out of the window's map and alpha, and its surfaces are curved one by one
/// (the layer, which shows the popup, is not drawn).
#[test]
fn an_effect_window_with_a_popup_keeps_its_popup_out_of_its_layer() {
    use crate::testkit::client::{PopupParent, PopupSpec};
    use smithay::desktop::PopupManager;

    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, _manager, toplevel) = pq_window_with_an_osd(&mut fixture);
    let mut renderer = RecordingRenderer::new();
    let faded = |fixture: &mut Fixture, renderer: &mut RecordingRenderer| {
        let mut scene = scene(fixture);
        let window = &mut scene.windows[0];
        let size = window.window.geometry().size;
        let rest = Rect::new(
            window.loc,
            Size::new(f64::from(size.w), f64::from(size.h)).expect("a size"),
        )
        .expect("a rect");
        window.visual = Some(VisualState {
            alpha: 0.5,
            ..VisualState::identity(rest)
        });
        window.layer = Some(layer_texture(renderer, 64, 48));
        scene
    };
    let scene = faded(&mut fixture, &mut renderer);
    let alone = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    let (surfaces, pictures) = plane_colors(&alone);
    assert!(surfaces.is_empty(), "{alone:?}");
    let [layer] = pictures.as_slice() else {
        panic!("the layer on one plane: {alone:?}");
    };
    let adapt = layer.adapt.expect("curved");

    let popup = client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            PopupSpec::at((4, 4), (16, 16)),
        )
        .expect("a popup");
    client.commit_popup(popup).expect("its initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("a drawn popup");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let surface = window_surface(&fixture);
    let (popup_surface, _) = PopupManager::popups_for_surface(&surface)
        .next()
        .expect("the popup");
    let popup_surface = popup_surface.wl_surface().clone();

    let scene = faded(&mut fixture, &mut renderer);
    let with = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    let (surfaces, pictures) = plane_colors(&with);
    assert!(pictures.is_empty(), "not through the layer: {with:?}");
    assert_eq!(surfaces.len(), 2, "each surface on its plane");
    assert!(surfaces.iter().all(|c| c.adapt == Some(adapt)));
    let popup_element = element_of(&with, &popup_surface);
    assert_eq!(
        color_of(popup_element),
        Some(TextureColor::adapted(adapt)),
        "the popup as it is, curved with its window"
    );
    assert_eq!(popup_element.alpha(), 1.0, "out of the window's alpha");
}

/// J-2918 (m5b-plan 4.2's table of roots): a client's cursor surface is drawn in its color:
/// a PQ one's piece decodes and curves it (drawn into the cursor tile), an identity one is
/// its plain surface (which the cursor plane can take).
#[test]
fn a_cursor_surface_draws_in_color() {
    use crate::elements::cursor::CursorPiece;

    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    fixture.map_toplevel(&mut client).expect("a toplevel");
    fixture.pointer_at(10.0, 20.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let color = client
        .get_color_surface(manager, ClientSurface::Cursor)
        .expect("a color object");
    tag(
        &mut fixture,
        &mut client,
        manager,
        color,
        ClientSurface::Cursor,
        &pq(),
    );
    let mut renderer = RecordingRenderer::new();
    let scene = scene(&mut fixture);
    let elements = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    let cursor = elements
        .iter()
        .find(|e| matches!(e, OutputElement::Cursor(_)))
        .expect("the cursor");
    let OutputElement::Cursor(element) = cursor else {
        unreachable!()
    };
    let [CursorPiece::ColorSurface(piece)] = element.pieces() else {
        panic!("one piece in color: {element:?}");
    };
    let in_color = piece.color();
    assert_eq!(decode_of(in_color).tf(), Tf::St2084Pq);
    assert_eq!(in_color.adapt.map(|a| a.kind()), Some(AdaptKind::Curve));
    let ops = draw_whole(&mut renderer, cursor, &frame(&fixture));
    assert!(
        ops.iter()
            .any(|op| matches!(op, RecordedOp::SurfaceColor { color, .. } if *color == in_color)),
        "{ops:?}"
    );

    tag(
        &mut fixture,
        &mut client,
        manager,
        color,
        ClientSurface::Cursor,
        &gamma22(),
    );
    let elements = drawn(&mut fixture, AdaptTarget::sdr());
    let pieces = elements
        .iter()
        .find_map(|e| match e {
            OutputElement::Cursor(cursor) => Some(cursor.pieces()),
            _ => None,
        })
        .expect("the cursor");
    assert!(
        matches!(pieces, [CursorPiece::Surface(_)]),
        "the identity: {pieces:?}"
    );
}

/// J-2918 (4.11): a capture's offscreen draws its surfaces in their colors, as an output of
/// the offscreen's target shows them: a PQ window decoded and curved toward SDR, and a PQ
/// cursor surface (the cursor's own capture) too.
#[test]
fn a_captures_offscreen_draws_its_surfaces_in_color() {
    use crate::app::color::planned_colors;
    use crate::elements::overlay::capture_elements;
    use crate::elements::scene::CaptureContent;

    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    tag(&mut fixture, &mut client, manager, color, toplevel, &pq());
    let window = scene(&mut fixture).windows[0].window.clone();
    let out = OutputFrame::new(
        koke_geom::Point::new(0, 0),
        Size::new(64, 48).expect("a size"),
        Scale120::ONE,
        koke_geom::Transform::Normal,
    )
    .expect("an offscreen's frame");
    let in_color = |content: &CaptureContent| {
        let placed = capture_elements(
            &mut RecordingRenderer::new(),
            content,
            &out,
            &mut OverlayCache::new(),
            &planned_colors(),
        )
        .expect("the elements");
        assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
        match placed.elements.as_slice() {
            [OutputElement::ColorSurface(e)] => e.color(),
            other => panic!("one surface in color: {other:?}"),
        }
    };
    let drawn = in_color(&CaptureContent::Window(window));
    assert_eq!(decode_of(drawn).tf(), Tf::St2084Pq);
    assert_eq!(drawn.adapt.map(|a| a.kind()), Some(AdaptKind::Curve));
    assert_eq!(drawn.adapt.map(|a| a.target()), Some(AdaptTarget::sdr()));

    fixture.pointer_at(10.0, 20.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_cursor_surface((16, 16), (3, 5))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let cursor_color = client
        .get_color_surface(manager, ClientSurface::Cursor)
        .expect("a color object");
    tag(
        &mut fixture,
        &mut client,
        manager,
        cursor_color,
        ClientSurface::Cursor,
        &pq(),
    );
    let id = fixture.output_id();
    let cursor = fixture.state_mut().scene_cursor(id).expect("the cursor");
    let drawn = in_color(&CaptureContent::Cursor(cursor));
    assert_eq!(decode_of(drawn).tf(), Tf::St2084Pq);
}

/// CP-M5b-4 K1-2 (J-2926): a thumbnail is adapted from the decodes of the layer it copied,
/// not from its window's colors now, so that one that waits for its turn (the window changed
/// since: an overview of more windows changing than a frame draws) shows the window as its
/// image does: a PQ thumbnail of a window untagged since is curved, and an untagged one of a
/// window tagged PQ since is drawn as it is.
#[test]
fn a_thumbnail_is_adapted_from_the_decodes_it_copied() {
    use crate::elements::effect::ThumbnailKey;
    use crate::elements::scene::{SceneMiniature, SceneOverview, SceneThumbnail};
    use koke_color::OutputAdapt;

    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    let decode = pq_decode();
    let curve = OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
    let mut renderer = RecordingRenderer::new();
    let key = ThumbnailKey(9101);
    renderer.add_thumbnail(key, (32, 24).into());
    let thumbnail_adapt = |fixture: &mut Fixture,
                           renderer: &mut RecordingRenderer,
                           decodes: Vec<SurfaceDecode>| {
        let mut scene = scene(fixture);
        let window = scene.windows[0].window.clone();
        let loc = scene.windows[0].loc;
        scene.overview = Some(SceneOverview {
            backdrop: None,
            windows: vec![SceneMiniature {
                window,
                id: Id::new(),
                part: 0,
                loc,
                projection: None,
                scale: 0.5,
                offset: koke_geom::Point::new(0.0, 0.0),
                tint: [1.0; 4],
                decoration: None,
                thumbnail: Some(SceneThumbnail {
                    key,
                    rest: Rect::new(loc, Size::new(64.0, 48.0).expect("a size")).expect("a rect"),
                    revision: 1,
                    decodes,
                    names: crate::capture::AllNames::default(),
                }),
            }],
        });
        let elements = elements_at(fixture, renderer, &scene, AdaptTarget::sdr());
        let (_, pictures) = plane_colors(&elements);
        match pictures.as_slice() {
            [color] => color.adapt,
            other => panic!("one thumbnail: {other:?} in {elements:?}"),
        }
    };
    assert_eq!(
        thumbnail_adapt(&mut fixture, &mut renderer, vec![decode]),
        Some(curve),
        "a PQ image of a window untagged now: curved"
    );
    tag(&mut fixture, &mut client, manager, color, toplevel, &pq());
    assert_eq!(
        thumbnail_adapt(&mut fixture, &mut renderer, Vec::new()),
        None,
        "an untagged image of a window PQ now: as it is"
    );
}

/// CP-M5b-4 K1-5 (J-2914): a window fx bends on a mesh, frames before its layer is drawn (or
/// when it cannot be had), shows a color-managed RGB surface in its color: a mesh adapts and
/// does not decode, so the surface is moved and scaled as a surface through its decode and its
/// window's adaptation (as a YCbCr one is), not bent with its samples read undecoded.
#[test]
fn a_bent_window_without_its_layer_draws_its_managed_surface_decoded() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    tag(&mut fixture, &mut client, manager, color, toplevel, &pq());
    let mut scene = scene(&mut fixture);
    let window = &mut scene.windows[0];
    let size = window.window.geometry().size;
    let rest = Rect::new(
        window.loc,
        Size::new(f64::from(size.w), f64::from(size.h)).expect("a size"),
    )
    .expect("a rect");
    let now = koke_time::MonoTime::from_since_origin(std::time::Duration::from_secs(1));
    let mut wobbly = koke_anim::Wobbly::new(
        rest,
        Scale120::ONE,
        koke_anim::WobblyParams::new(0.5, 0.5).expect("wobbly's parameters"),
        now,
    );
    wobbly.grab(koke_geom::Point::new(8.0, 8.0), now);
    window.visual = Some(VisualState {
        mesh: Some(wobbly.sample(now)),
        ..VisualState::identity(rest)
    });
    assert!(window.layer.is_none(), "no layer yet");
    let mut renderer = RecordingRenderer::new();
    let elements = elements_at(&fixture, &mut renderer, &scene, AdaptTarget::sdr());
    assert!(
        !elements.iter().any(|e| matches!(e, OutputElement::Mesh(_))),
        "not bent undecoded: {elements:?}"
    );
    let effect = elements
        .iter()
        .find(|e| matches!(e, OutputElement::Effect(_)))
        .unwrap_or_else(|| panic!("moved as a surface: {elements:?}"));
    let ops = draw_whole(&mut renderer, effect, &frame(&fixture));
    let [RecordedOp::SurfaceColor { color, .. }] = ops.as_slice() else {
        panic!("drawn in its color: {ops:?}");
    };
    assert_eq!(decode_of(*color).tf(), Tf::St2084Pq);
    assert_eq!(color.adapt.map(|a| a.kind()), Some(AdaptKind::Curve));
}

/// The FB2 reviewer's open item (J-3037, J-3062): the runtime gives a window its raw layer
/// only where its elements draw it. A curved window of two surfaces that fx draws on planes
/// wants it while it has no popup; with one, its surfaces are curved one by one (the layer
/// would show the popup under the window's map), so it wants none, nor does a faded one of a
/// single surface with a popup. A plain curved window with a popup (two surfaces shown) and
/// a bent one (the layer bends its popups with it) want theirs.
#[test]
fn a_window_wants_its_layer_only_where_its_elements_draw_it() {
    use crate::app::color::planned_colors;
    use crate::app::window_layers::{Slot, wanted_layers};
    use crate::testkit::client::{PopupParent, PopupSpec};

    let faded = |scene: &mut SceneSnapshot| {
        let window = &mut scene.windows[0];
        let size = window.window.geometry().size;
        let rest = Rect::new(
            window.loc,
            Size::new(f64::from(size.w), f64::from(size.h)).expect("a size"),
        )
        .expect("a rect");
        window.visual = Some(VisualState {
            alpha: 0.5,
            ..VisualState::identity(rest)
        });
        rest
    };
    let with_popup = |fixture: &mut Fixture, client: &mut TestClient, toplevel| {
        let popup = client
            .create_popup(
                PopupParent::Toplevel(toplevel),
                PopupSpec::at((4, 4), (16, 16)),
            )
            .expect("a popup");
        client.commit_popup(popup).expect("its initial commit");
        fixture.roundtrip(client).expect("a roundtrip");
        client
            .ack_popup_and_attach(popup, ShmContents::Zero)
            .expect("a drawn popup");
        fixture.roundtrip(client).expect("a roundtrip");
    };

    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, _manager, toplevel) = pq_window_with_an_osd(&mut fixture);
    let mut two = scene(&mut fixture);
    faded(&mut two);
    assert_eq!(
        wanted_layers(&two, &planned_colors(), Scale120::ONE),
        [Slot::Window(0)],
        "faded, two surfaces, no popup"
    );
    with_popup(&mut fixture, &mut client, toplevel);
    let mut two = scene(&mut fixture);
    assert_eq!(
        wanted_layers(&two, &planned_colors(), Scale120::ONE),
        [Slot::Window(0)],
        "as it is, with a popup"
    );
    let rest = faded(&mut two);
    assert_eq!(
        wanted_layers(&two, &planned_colors(), Scale120::ONE),
        [],
        "faded, with a popup"
    );
    let now = koke_time::MonoTime::from_since_origin(std::time::Duration::from_secs(1));
    let mut wobbly = koke_anim::Wobbly::new(
        rest,
        Scale120::ONE,
        koke_anim::WobblyParams::new(0.5, 0.5).expect("wobbly's parameters"),
        now,
    );
    wobbly.grab(koke_geom::Point::new(8.0, 8.0), now);
    if let Some(visual) = two.windows[0].visual.as_mut() {
        visual.mesh = Some(wobbly.sample(now));
    }
    assert_eq!(
        wanted_layers(&two, &planned_colors(), Scale120::ONE),
        [Slot::Window(0)],
        "bent, with a popup"
    );

    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, toplevel, color) = colored_toplevel(&mut fixture);
    tag(&mut fixture, &mut client, manager, color, toplevel, &pq());
    with_popup(&mut fixture, &mut client, toplevel);
    let mut one = scene(&mut fixture);
    faded(&mut one);
    assert_eq!(
        wanted_layers(&one, &planned_colors(), Scale120::ONE),
        [],
        "faded, one surface and a popup"
    );
}
