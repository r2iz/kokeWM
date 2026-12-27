// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan Q5's wiring (4.2, 4.8; m5b-tables 2.5; ADR-029 decisions 18, 21, 22, 29): the
//! commit's `pixel_format` check against what the surface shows once the commit applies —
//! the buffer it attaches, else the last one attached, also by a commit still held (by its
//! buffer's fence, by a synchronized subsurface's parent), and nothing after a null attach;
//! the applied representation in the surface's `SurfaceColorPlan`, planned for a surface
//! with a representation or a YCbCr buffer even without a color-management object; and the
//! color a YCbCr surface is drawn in (its decode, by its revision's element), which its
//! element draws through `ColorRenderer::draw_surface_color`.

use std::os::fd::OwnedFd;

use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{AdaptKind, AdaptTarget, OutputAdapt};
use koke_geom::{OutputFrame, Point, Scale120, Size, Transform as GeomTransform};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Element;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Transform;
use wayland_protocols::wp::color_representation::v1::client::wp_color_representation_surface_v1::{
    AlphaMode, ChromaLocation as WireChroma, Coefficients, Range,
};

use super::{children, error_of, window_surface};
use crate::app::color::{PlannedColors, SurfaceColorPlan, planned_colors, surface_color_plan};
use crate::elements::color::{SurfaceColor, SurfaceColors as _, adapted_id};
use crate::elements::scene::{OutputElement, SceneSnapshot, SceneWindow, surface_elements};
use crate::protocols::color_representation::ColorRepresentation;
use crate::testkit::client::{
    ClientBuffer, ClientRepresentation, ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane,
    ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordedOp, RecordingFramebuffer, RecordingRenderer};

const SURFACE: &str = "wp_color_representation_surface_v1";
/// `wp_color_representation_surface_v1.error.pixel_format`.
const PIXEL_FORMAT: u32 = 3;
/// The size of the YCbCr buffers (`testkit::client`'s shm buffers are 64x48 too).
const W: u32 = 64;
const H: u32 = 48;

/// A fixture whose dmabuf global offers NV12 and P010 besides 8-bit RGB (LINEAR), and a
/// client of it with a mapped toplevel (an ARGB8888 shm buffer) and a representation
/// manager.
fn represented() -> (
    Fixture,
    TestClient,
    ClientToplevel,
    crate::testkit::client::ClientRepresentationManager,
) {
    let mut fixture = Fixture::new().expect("a fixture");
    let formats: FormatSet = [
        Fourcc::Xrgb8888,
        Fourcc::Argb8888,
        Fourcc::Nv12,
        Fourcc::P010,
    ]
    .into_iter()
    .map(|code| Format {
        code,
        modifier: Modifier::Linear,
    })
    .collect();
    let device = fixture.dmabuf_main_device();
    fixture
        .advertise_dmabuf(device, &formats)
        .expect("the formats");
    let mut client = fixture.connect().expect("a client");
    let manager = client.bind_color_representation(1).expect("a manager");
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    (fixture, client, toplevel, manager)
}

/// A memfd of `len` bytes: a plane that is ready at once (always readable).
fn ready_fd(len: u64) -> OwnedFd {
    let fd = rustix::fs::memfd_create("ycbcr", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
    rustix::fs::ftruncate(&fd, len).expect("its size");
    fd
}

/// A `format` (NV12 or P010) dmabuf of `client`'s, both planes in `fd` (one buffer object,
/// as VA-API's and mpv's: m5b Y0b).
fn ycbcr_buffer(
    fixture: &mut Fixture,
    client: &mut TestClient,
    format: Fourcc,
    fd: OwnedFd,
) -> ClientBuffer {
    let bytes = if format == Fourcc::P010 { 2 } else { 1 };
    let stride = W * bytes;
    let spec = DmabufSpec {
        width: W as i32,
        height: H as i32,
        fourcc: format as u32,
        modifier: u64::from(Modifier::Linear),
        planes: vec![
            DmabufSpecPlane {
                fd: fd.try_clone().expect("dup the plane fd"),
                offset: 0,
                stride,
            },
            DmabufSpecPlane {
                fd,
                offset: stride * H,
                stride,
            },
        ],
    };
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a YCbCr dmabuf");
    fixture.roundtrip(client).expect("a roundtrip");
    buffer
}

/// An NV12 dmabuf of `client`'s that is ready at once.
fn nv12(fixture: &mut Fixture, client: &mut TestClient) -> ClientBuffer {
    ycbcr_buffer(
        fixture,
        client,
        Fourcc::Nv12,
        ready_fd(u64::from(W * H * 2)),
    )
}

/// The plan of `surface`: its representation, format and revision.
fn plan(surface: &WlSurface) -> Option<(ColorRepresentation, Option<Fourcc>, u64)> {
    surface_color_plan(surface).map(|p: SurfaceColorPlan| {
        (
            p.representation,
            p.format.map(|f| f.fourcc),
            p.revision.get(),
        )
    })
}

/// The color `surface` is drawn in, if it is not drawn as its buffer is (a YCbCr buffer's
/// decode, which nothing shows the buffer without).
fn drawn_color(surface: &WlSurface) -> Option<SurfaceColor> {
    PlannedColors
        .color(surface)
        .filter(|color| color.decode.ycbcr().is_some())
}

/// The YCbCr model and chroma location `surface` is drawn with, and the depth of its codes.
fn drawn_ycbcr(surface: &WlSurface) -> Option<(YcbcrModel, ChromaLocation, CodeDepth)> {
    let color = drawn_color(surface)?;
    let ycbcr = color.decode.ycbcr()?;
    Some((ycbcr.model, ycbcr.chroma_location, ycbcr.depth))
}

fn bt2020_full() -> YcbcrModel {
    YcbcrModel::new(YcbcrCoefficients::Bt2020, YcbcrRange::Full)
}

/// `object` set to BT.2020 in full range with chroma at type 2.
fn set_bt2020_type2(client: &mut TestClient, object: ClientRepresentation) {
    client
        .set_coefficients_and_range(object, Coefficients::Bt2020, Range::Full)
        .expect("a set");
    client
        .set_chroma_location(object, WireChroma::Type2)
        .expect("a set");
}

// --- the commit's pixel_format check (m5b-tables 2.5) ---

/// A YCbCr matrix on the RGB buffer the commit attaches (here: the one it shows, of the
/// mapped toplevel, committed again with the metadata) ends the client.
#[test]
fn a_matrix_on_an_rgb_buffer_is_the_pixel_format_error() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    client
        .set_coefficients_and_range(object, Coefficients::Bt709, Range::Limited)
        .expect("a set");
    client
        .commit(toplevel)
        .expect("a commit of the metadata alone");
    assert_eq!(
        error_of(fixture.roundtrip(&mut client)),
        (SURFACE.to_owned(), PIXEL_FORMAT)
    );
}

/// A chroma location on an RGB buffer the commit attaches ends the client.
#[test]
fn a_chroma_location_on_an_attached_rgb_buffer_is_the_pixel_format_error() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    client
        .set_chroma_location(object, WireChroma::Type1)
        .expect("a set");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("an RGB buffer");
    assert_eq!(
        error_of(fixture.roundtrip(&mut client)),
        (SURFACE.to_owned(), PIXEL_FORMAT)
    );
}

/// The identity on an NV12 buffer ends the client; a matrix of the YCbCr family on it, and
/// a chroma location, pass.
#[test]
fn the_identity_on_a_ycbcr_buffer_is_the_pixel_format_error_and_a_matrix_fits() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let buffer = nv12(&mut fixture, &mut client);
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    client.attach_buffer(toplevel, buffer).expect("an attach");
    fixture.roundtrip(&mut client).expect("they fit");

    client
        .set_coefficients_and_range(object, Coefficients::Identity, Range::Full)
        .expect("a set");
    client
        .commit(toplevel)
        .expect("a commit of the metadata alone");
    assert_eq!(
        error_of(fixture.roundtrip(&mut client)),
        (SURFACE.to_owned(), PIXEL_FORMAT)
    );
}

/// A null attach shows nothing, which is not checked; nor is a commit of the metadata alone
/// after it.
#[test]
fn a_commit_that_shows_nothing_is_not_checked() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    client
        .set_coefficients_and_range(object, Coefficients::Bt709, Range::Limited)
        .expect("a set");
    client.unmap(toplevel).expect("a null attach");
    fixture.roundtrip(&mut client).expect("nothing is shown");
    client
        .set_chroma_location(object, WireChroma::Type3)
        .expect("a set");
    client
        .commit(toplevel)
        .expect("a commit of the metadata alone");
    fixture.roundtrip(&mut client).expect("still nothing");
}

/// A commit held for its buffer's fence (the plane is not readable yet) attached the NV12
/// buffer the surface shows once it applies: a later commit of YCbCr metadata alone is
/// checked against it, not against the RGB buffer the surface still shows.
#[test]
fn metadata_after_a_held_commit_is_checked_against_the_held_buffer() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let (read, _write) = rustix::pipe::pipe().expect("a pipe");
    let buffer = ycbcr_buffer(&mut fixture, &mut client, Fourcc::Nv12, read);
    client.attach_buffer(toplevel, buffer).expect("an attach");
    fixture.roundtrip(&mut client).expect("held, not refused");
    let server = window_surface(&fixture);
    assert_eq!(
        plan(&server),
        None,
        "the commit waits: no YCbCr buffer applied yet"
    );

    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    client
        .commit(toplevel)
        .expect("a commit of the metadata alone");
    fixture
        .roundtrip(&mut client)
        .expect("checked against the held NV12 buffer");
}

/// A synchronized subsurface's commit waits for its parent's: the buffer it attached is what
/// its later commits are checked against, whatever it shows until then.
#[test]
fn a_synchronized_subsurface_is_checked_against_the_buffer_it_attached_last() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let subsurface = client
        .create_subsurface(toplevel, (4, 4))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("an RGB buffer");
    client.commit(toplevel).expect("the parent takes it");
    client.set_subsurface_sync(subsurface, true).expect("sync");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let buffer = nv12(&mut fixture, &mut client);
    client
        .attach_subsurface_buffer(subsurface, buffer)
        .expect("an NV12 buffer, held for the parent");
    let object = client
        .get_representation(manager, subsurface)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    client
        .commit_surface(subsurface)
        .expect("a commit of the metadata alone");
    fixture
        .roundtrip(&mut client)
        .expect("checked against the NV12 buffer, not the RGB one it shows");

    client
        .set_coefficients_and_range(object, Coefficients::Identity, Range::Full)
        .expect("a set");
    client
        .commit_surface(subsurface)
        .expect("a commit of the metadata alone");
    assert_eq!(
        error_of(fixture.roundtrip(&mut client)),
        (SURFACE.to_owned(), PIXEL_FORMAT),
        "the identity on the NV12 buffer it attached"
    );
}

// --- the plan and the color drawn (m5b-plan 4.2 steps 2 and 3) ---

/// An untagged RGB surface has no plan, so it is drawn as its buffer is.
#[test]
fn an_untagged_rgb_surface_has_no_plan() {
    let (mut fixture, mut client, toplevel, _) = represented();
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let server = window_surface(&fixture);
    assert_eq!(plan(&server), None);
    assert_eq!(drawn_color(&server), None);
}

/// A YCbCr buffer is drawn only through its decode: a surface that shows one is planned
/// without any color object, and drawn as BT.709 in limited range with chroma at type 0
/// (ADR-029 decision 21), by its revision's element.
#[test]
fn a_ycbcr_surface_without_a_color_object_is_drawn_through_the_default_decode() {
    let (mut fixture, mut client, toplevel, _) = represented();
    let buffer = nv12(&mut fixture, &mut client);
    client.attach_buffer(toplevel, buffer).expect("an attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let server = window_surface(&fixture);

    let (representation, format, _) = plan(&server).expect("a plan");
    assert!(representation.is_unset());
    assert_eq!(format, Some(Fourcc::Nv12));
    assert_eq!(
        drawn_ycbcr(&server),
        Some((
            YcbcrModel::new(YcbcrCoefficients::Bt709, YcbcrRange::Limited),
            ChromaLocation::Type0,
            CodeDepth::Bits8
        ))
    );
    let revision = surface_color_plan(&server).expect("a plan").revision;
    assert_eq!(
        drawn_color(&server).map(|c| c.id.clone()),
        Some(revision.element_id().clone())
    );
}

/// The representation applies with the commit and is in the plan: a new one is a new
/// revision and a new element (also by a commit of the metadata alone), the same one again
/// keeps them, and a P010 buffer is drawn with its 10-bit codes.
#[test]
fn the_applied_representation_is_in_the_plan_and_moves_its_revision() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let buffer = nv12(&mut fixture, &mut client);
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let server = window_surface(&fixture);
    assert_eq!(plan(&server), None, "not before the commit");

    client.attach_buffer(toplevel, buffer).expect("an attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (representation, _, first) = plan(&server).expect("a plan");
    assert_eq!(representation.decoded().ycbcr, Some(bt2020_full()));
    assert_eq!(
        drawn_ycbcr(&server),
        Some((bt2020_full(), ChromaLocation::Type2, CodeDepth::Bits8))
    );
    let first_id = drawn_color(&server).expect("a color").id.clone();

    set_bt2020_type2(&mut client, object);
    client.commit(toplevel).expect("the same again");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server).map(|p| p.2), Some(first));
    assert_eq!(
        drawn_color(&server).map(|c| c.id.clone()),
        Some(first_id.clone())
    );

    client
        .set_chroma_location(object, WireChroma::Type5)
        .expect("a set");
    client
        .commit(toplevel)
        .expect("a commit of the metadata alone");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server).map(|p| p.2), Some(first + 1));
    assert_eq!(
        drawn_ycbcr(&server),
        Some((bt2020_full(), ChromaLocation::Type5, CodeDepth::Bits8))
    );
    assert_ne!(
        drawn_color(&server).map(|c| c.id.clone()),
        Some(first_id),
        "a new element: the surface is drawn whole in its new color"
    );

    let p010 = ycbcr_buffer(
        &mut fixture,
        &mut client,
        Fourcc::P010,
        ready_fd(u64::from(W * H * 4)),
    );
    client.attach_buffer(toplevel, p010).expect("an attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        drawn_ycbcr(&server),
        Some((bt2020_full(), ChromaLocation::Type5, CodeDepth::Bits10))
    );
}

/// Destroying the object unsets every value at the next commit (CR:152-160): the surface is
/// drawn through the default decode again.
#[test]
fn destroying_the_object_unsets_its_values_at_the_next_commit() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let buffer = nv12(&mut fixture, &mut client);
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    client.attach_buffer(toplevel, buffer).expect("an attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let server = window_surface(&fixture);
    let (_, _, first) = plan(&server).expect("a plan");

    client.destroy_representation(object).expect("a destroy");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        plan(&server).map(|p| p.2),
        Some(first),
        "not before the commit"
    );
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (representation, _, revision) = plan(&server).expect("a plan");
    assert!(representation.is_unset());
    assert_eq!(revision, first + 1);
    assert_eq!(
        drawn_ycbcr(&server).map(|(model, location, _)| (model, location)),
        Some((
            YcbcrModel::new(YcbcrCoefficients::Bt709, YcbcrRange::Limited),
            ChromaLocation::Type0
        ))
    );
}

/// An RGB surface with an alpha mode alone is planned (its representation is part of its
/// color) but drawn as its buffer is until its alpha mode is drawn (W1's decodes).
#[test]
fn an_rgb_surface_with_an_alpha_mode_is_planned_and_drawn_as_its_buffer() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    client
        .set_alpha_mode(object, AlphaMode::Straight)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let server = window_surface(&fixture);
    let (representation, format, _) = plan(&server).expect("a plan");
    assert_eq!(
        representation.decoded().alpha,
        koke_color::AlphaMode::Straight
    );
    assert_eq!(format, Some(Fourcc::Argb8888));
    assert_eq!(drawn_color(&server), None);
}

/// A synchronized subsurface's representation applies with its parent's commit.
#[test]
fn a_synchronized_subsurfaces_representation_applies_with_its_parent() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let subsurface = client
        .create_subsurface(toplevel, (4, 4))
        .expect("a subsurface");
    let buffer = nv12(&mut fixture, &mut client);
    client
        .attach_subsurface_buffer(subsurface, buffer)
        .expect("an NV12 buffer");
    client.commit(toplevel).expect("the parent takes it");
    client.set_subsurface_sync(subsurface, true).expect("sync");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let server = children(&window_surface(&fixture))
        .into_iter()
        .next()
        .expect("the subsurface");
    let (_, _, first) = plan(&server).expect("a plan");

    let object = client
        .get_representation(manager, subsurface)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    client.commit_surface(subsurface).expect("its own commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        plan(&server).map(|p| p.2),
        Some(first),
        "held for the parent"
    );
    client.commit(toplevel).expect("the parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(plan(&server).map(|p| p.2), Some(first + 1));
    assert_eq!(
        drawn_ycbcr(&server),
        Some((bt2020_full(), ChromaLocation::Type2, CodeDepth::Bits8))
    );
}

// --- the element (m5b-plan 4.2 steps 3 and 5) ---

/// The window's elements on a 1280x800 output at scale 1.
fn window_elements(
    fixture: &Fixture,
    renderer: &mut RecordingRenderer,
) -> Vec<OutputElement<RecordingRenderer>> {
    let window = fixture
        .state()
        .windows()
        .iter()
        .map(|(_, record)| record.window().clone())
        .next()
        .expect("one window");
    let out = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1280, 800).expect("a valid size"),
        Scale120::ONE,
        GeomTransform::Normal,
    )
    .expect("an output frame");
    let scene = SceneSnapshot {
        windows: vec![SceneWindow {
            window,
            loc: Point::new(10.0, 20.0),
            decoration: None,
            visual: None,
            layer: None,
            crossfade: None,
        }],
        ..SceneSnapshot::default()
    };
    let placed = surface_elements(renderer, &scene, &out, &planned_colors());
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    placed.elements
}

/// A YCbCr surface's element is of its revision's id, never scanned out, and draws its
/// texture through `draw_surface_color` with the surface's decode; an RGB surface's is
/// Smithay's element, drawn as its buffer is.
#[test]
fn a_ycbcr_surfaces_element_draws_through_its_decode() {
    let (mut fixture, mut client, toplevel, manager) = represented();
    let mut renderer = RecordingRenderer::new();
    let rgb = window_elements(&fixture, &mut renderer);
    let [OutputElement::Surface(plain)] = &rgb[..] else {
        panic!("one surface element: {rgb:?}");
    };
    assert_eq!(
        plain.id(),
        &smithay::backend::renderer::element::Id::from_wayland_resource(&window_surface(&fixture))
    );

    let buffer = nv12(&mut fixture, &mut client);
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    client.attach_buffer(toplevel, buffer).expect("an attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let server = window_surface(&fixture);
    let color = drawn_color(&server).expect("a color");

    let (id, record) = fixture.state().windows().iter().next().expect("one window");
    let mut ui = crate::elements::scene::SceneUi::of(id);
    ui.client_radii = crate::elements::effect::Radii([0.0, 0.0, 7.0, 7.0]);
    let window = SceneWindow {
        window: record.window().clone(),
        loc: Point::new(10.0, 20.0),
        decoration: Some(crate::elements::scene::SceneDecoration { ui }),
        visual: None,
        layer: None,
        crossfade: None,
    };
    let scene = SceneSnapshot {
        windows: vec![window],
        ..SceneSnapshot::default()
    };
    assert_eq!(
        crate::app::window_layers::wanted_layers(&scene, &planned_colors(), Scale120::ONE),
        [crate::app::window_layers::Slot::Window(0)]
    );

    let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&color.decode]);
    let adapt = (adapt.kind() != AdaptKind::None).then_some(adapt);
    let elements = window_elements(&fixture, &mut renderer);
    let [OutputElement::ColorSurface(element)] = &elements[..] else {
        panic!("one element in color: {elements:?}");
    };
    assert_eq!(element.id(), &adapted_id(&color.id, adapt));
    assert_eq!(
        element.kind(),
        smithay::backend::renderer::element::Kind::Unspecified
    );

    let mut tracker = OutputDamageTracker::new((1280, 800), 1.0, Transform::Normal);
    let mut framebuffer = RecordingFramebuffer::new((1280, 800).into());
    tracker
        .render_output(
            &mut renderer,
            &mut framebuffer,
            0,
            &elements,
            smithay::backend::renderer::Color32F::TRANSPARENT,
        )
        .expect("a frame");
    let frames = renderer.take_frames();
    let drawn: Vec<_> = frames
        .iter()
        .flat_map(|frame| &frame.ops)
        .filter_map(|op| match op {
            RecordedOp::SurfaceColor { color, dst, .. } => Some((*color, *dst)),
            RecordedOp::Texture { .. } => panic!("drawn as its buffer is: {op:?}"),
            _ => None,
        })
        .collect();
    let [(texture_color, dst)] = drawn[..] else {
        panic!("one draw in color: {drawn:?}");
    };
    assert_eq!(texture_color.decode, Some(color.decode));
    assert_eq!(texture_color.adapt, adapt);
    assert_eq!(dst.size, (W as i32, H as i32).into());
}

#[test]
fn a_tilted_video_hits_the_child_cropped_into_its_client_layer() {
    let (mut fixture, mut client, top, _) = represented();
    let buffer = nv12(&mut fixture, &mut client);
    client.set_window_geometry(top, [0, 0, 64, 48]).unwrap();
    let child = client.create_subsurface(top, (-600, 0)).unwrap();
    client
        .attach_subsurface_shm(
            child,
            ShmContents::White {
                width: 650,
                height: 48,
            },
        )
        .unwrap();
    client.attach_buffer(top, buffer).unwrap();
    fixture.roundtrip(&mut client).unwrap();
    let id = fixture.state().windows().focus().unwrap();
    let tilt = crate::fx::Tilt::default().rotated(std::f64::consts::PI / 3.0, 0.0);
    fixture.state_mut().fx_mut().set_tilt(id, tilt);
    fixture.click(32.0, 24.0);
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(client.pointer_focus(), Some(child.into()));
}

#[test]
fn a_tilted_ycbcr_window_projects_its_decoded_client_layer() {
    use crate::app::window_layers::{Slot, wanted_layers};
    use crate::elements::effect::SnapshotKey;
    use crate::elements::scene::SceneWindowLayer;
    use crate::fx::Tilt;

    let (mut fixture, mut client, toplevel, _) = represented();
    let buffer = nv12(&mut fixture, &mut client);
    client.attach_buffer(toplevel, buffer).expect("an attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let output = fixture.output_id();
    let id = fixture.state().windows().focus().expect("mapped");
    fixture
        .state_mut()
        .fx_mut()
        .set_tilt(id, Tilt::default().rotated(2.3, 0.1));
    let mut scene = fixture.state_mut().scene_for(output);
    scene.windows[0].decoration = None;
    assert_eq!(
        wanted_layers(&scene, &planned_colors(), Scale120::ONE),
        [Slot::Window(0)]
    );

    let mut renderer = RecordingRenderer::new();
    let size = (W as i32, H as i32);
    scene.windows[0].layer = Some(SceneWindowLayer {
        id: smithay::backend::renderer::element::Id::new(),
        texture: std::rc::Rc::new(renderer.add_snapshot(SnapshotKey(12), size.into())),
        rect: smithay::utils::Rectangle::from_size(size.into()),
        scale: Scale120::ONE,
        revision: 1,
    });
    let out = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1280, 800).unwrap(),
        Scale120::ONE,
        GeomTransform::Normal,
    )
    .unwrap();
    let placed = surface_elements(&mut renderer, &scene, &out, &planned_colors());
    let [OutputElement::Picture(plane)] = &placed.elements[..] else {
        panic!("expected the decoded layer: {:?}", placed.elements);
    };
    assert!(!plane.effect().transform.is_affine());
    assert!(plane.effect().color.decode.is_none());
}

/// J-2972: a YCbCr window on a cube's face, which no plane samples, is its raw layer (its
/// surface decoded) on one plane in the window's adaptation, when the scene carries the
/// layer; no plane of the surface is drawn then.
#[test]
fn a_ycbcr_window_on_a_cube_face_is_drawn_from_its_layer() {
    use smithay::backend::renderer::ImportMem;

    use crate::elements::overlay::{OverlayCache, output_elements_at};
    use crate::elements::scene::{SceneCover, SceneCube, SceneFace, SceneWindowLayer};
    use koke_render::ops::TextureColor;

    let (mut fixture, mut client, toplevel, manager) = represented();
    let buffer = nv12(&mut fixture, &mut client);
    let object = client
        .get_representation(manager, toplevel)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    client.attach_buffer(toplevel, buffer).expect("an attach");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let color = drawn_color(&window_surface(&fixture)).expect("a color");
    let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&color.decode]);
    let adapt = (adapt.kind() != AdaptKind::None).then_some(adapt);

    let mut renderer = RecordingRenderer::new();
    let window = fixture
        .state()
        .windows()
        .iter()
        .map(|(_, record)| record.window().clone())
        .next()
        .expect("one window");
    let texture = renderer
        .import_memory(
            &vec![0; (W * H * 4) as usize],
            Fourcc::Argb8888,
            (W as i32, H as i32).into(),
            false,
        )
        .expect("an import");
    let scene = SceneSnapshot {
        cube: Some(SceneCube {
            background: SceneCover {
                id: smithay::backend::renderer::element::Id::new(),
                color: smithay::backend::renderer::Color32F::new(0.0, 0.0, 0.0, 1.0),
            },
            faces: vec![SceneFace {
                part: 0,
                map: koke_geom::Homography::identity(),
                fold: None,
                brightness: 1.0,
                fill: smithay::backend::renderer::element::Id::new(),
                windows: vec![SceneWindow {
                    window,
                    loc: Point::new(10.0, 20.0),
                    decoration: None,
                    visual: None,
                    layer: Some(SceneWindowLayer {
                        id: smithay::backend::renderer::element::Id::new(),
                        texture: std::rc::Rc::new(texture),
                        rect: smithay::utils::Rectangle::from_size((W as i32, H as i32).into()),
                        scale: Scale120::ONE,
                        revision: 1,
                    }),
                    crossfade: None,
                }],
            }],
        }),
        surface_colors: Some(crate::app::color::planned_surface_colors()),
        ..SceneSnapshot::default()
    };
    let out = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1280, 800).expect("a valid size"),
        Scale120::ONE,
        GeomTransform::Normal,
    )
    .expect("an output frame");
    let placed = output_elements_at(
        &mut renderer,
        &scene,
        &out,
        &mut OverlayCache::new(),
        AdaptTarget::sdr(),
    )
    .expect("the elements");
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    assert!(
        !placed
            .elements
            .iter()
            .any(|e| matches!(e, OutputElement::Plane(_))),
        "no plane of the YCbCr surface: {:?}",
        placed.elements
    );
    let pictures: Vec<TextureColor> = placed
        .elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Picture(plane) => Some(plane.effect().color),
            _ => None,
        })
        .collect();
    let expected = match adapt {
        Some(adapt) => TextureColor::adapted(adapt),
        None => TextureColor::BLEND_SPACE,
    };
    assert_eq!(pictures, [expected], "the decoded layer on one plane");
}

// --- what `kokectl debug surfaces` tells (m5b-plan 7.2 s10-yuv; J-3182) ---

/// The color report of a toplevel's surfaces, in tree order: its own (an untagged 8-bit shm
/// buffer: no description, drawn as it is, eligible to bypass composition) and its P010
/// subsurface with BT.2020, full range and chroma at type 2 (the fourcc and the modifier,
/// the representation as set, decoded, composited for its format).
#[test]
fn the_surface_report_tells_each_surfaces_buffer_representation_and_scanout() {
    use koke_color::{ScanoutBlock, ScanoutEligibility};

    use crate::app::color::report::SurfaceRole;

    let (mut fixture, mut client, toplevel, manager) = represented();
    let subsurface = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    let p010 = ycbcr_buffer(
        &mut fixture,
        &mut client,
        Fourcc::P010,
        ready_fd(u64::from(W * H * 4)),
    );
    let object = client
        .get_representation(manager, subsurface)
        .expect("an object");
    set_bt2020_type2(&mut client, object);
    client
        .attach_subsurface_buffer(subsurface, p010)
        .expect("an attach");
    client.commit(toplevel).expect("the parent's commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let rows: Vec<_> = fixture
        .state_mut()
        .toplevel_surface_colors()
        .into_iter()
        .map(|s| {
            (
                s.role,
                s.color.format.map(|f| (f.fourcc, f.modifier)),
                s.color.description.is_some(),
                s.color.representation.ycbcr,
                s.color.representation.chroma_location,
                s.color.decoded,
                s.color.scanout,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                SurfaceRole::Toplevel,
                Some((Fourcc::Argb8888, None)),
                false,
                None,
                None,
                false,
                Some(ScanoutEligibility::Eligible),
            ),
            (
                SurfaceRole::Subsurface,
                Some((Fourcc::P010, Some(Modifier::Linear))),
                false,
                Some(bt2020_full()),
                Some(ChromaLocation::Type2),
                true,
                Some(ScanoutEligibility::Ineligible(ScanoutBlock::Format)),
            ),
        ]
    );
}

/// J-3062's open item (J-2972 for the cube's panels): a YCbCr background panel (a video
/// wallpaper) shown on a cube's face, which no plane samples, wants its raw layer while the
/// cube shows (not otherwise), and is that layer (its surface decoded) on one plane in its
/// adaptation when the scene carries it; no plane of its surface is drawn then.
#[test]
fn a_ycbcr_panel_on_a_cube_face_is_drawn_from_its_layer() {
    use smithay::backend::renderer::ImportMem;
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

    use crate::app::window_layers::{Slot, wanted_layers};
    use crate::elements::overlay::{OverlayCache, output_elements_at};
    use crate::elements::scene::{SceneCover, SceneCube, SceneFace, SceneLayer, SceneWindowLayer};
    use crate::testkit::client::LayerSpec;
    use koke_render::ops::TextureColor;

    let (mut fixture, mut client, _toplevel, _manager) = represented();
    let panel = client
        .create_layer_surface(&LayerSpec::centered(
            Layer::Background,
            (W, H),
            KeyboardInteractivity::None,
        ))
        .expect("a layer surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(panel).expect("a drawn panel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let buffer = nv12(&mut fixture, &mut client);
    client
        .attach_layer_buffer(panel, buffer)
        .expect("the video's frame");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let id = fixture.output_id();
    let mut scene = fixture.state_mut().scene_for(id);
    let at = scene
        .layers
        .iter()
        .position(|shown| shown.layer == SceneLayer::Background)
        .expect("the panel");
    let surface = scene.layers[at].surface.wl_surface().clone();
    let color = drawn_color(&surface).expect("a color");
    let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&color.decode]);
    let adapt = (adapt.kind() != AdaptKind::None).then_some(adapt);
    assert!(
        !wanted_layers(&scene, &planned_colors(), Scale120::ONE).contains(&Slot::Panel(at)),
        "drawn as it is without the cube"
    );
    scene.windows.clear();
    scene.cube = Some(SceneCube {
        background: SceneCover {
            id: smithay::backend::renderer::element::Id::new(),
            color: smithay::backend::renderer::Color32F::new(0.0, 0.0, 0.0, 1.0),
        },
        faces: vec![SceneFace {
            part: 0,
            map: koke_geom::Homography::identity(),
            fold: None,
            brightness: 1.0,
            fill: smithay::backend::renderer::element::Id::new(),
            windows: Vec::new(),
        }],
    });
    assert_eq!(
        wanted_layers(&scene, &planned_colors(), Scale120::ONE),
        [Slot::Panel(at)],
        "its layer while the cube shows"
    );

    let mut renderer = RecordingRenderer::new();
    let texture = renderer
        .import_memory(
            &vec![0; (W * H * 4) as usize],
            Fourcc::Argb8888,
            (W as i32, H as i32).into(),
            false,
        )
        .expect("an import");
    scene.layers[at].raw_layer = Some(SceneWindowLayer {
        id: smithay::backend::renderer::element::Id::new(),
        texture: std::rc::Rc::new(texture),
        rect: smithay::utils::Rectangle::from_size((W as i32, H as i32).into()),
        scale: Scale120::ONE,
        revision: 1,
    });
    let out = fixture
        .state()
        .output_frame(id)
        .expect("the fixture's output");
    let placed = output_elements_at(
        &mut renderer,
        &scene,
        &out,
        &mut OverlayCache::new(),
        AdaptTarget::sdr(),
    )
    .expect("the elements");
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    let planes: Vec<TextureColor> = placed
        .elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Plane(plane) => Some(plane.effect().color),
            _ => None,
        })
        .collect();
    assert!(planes.is_empty(), "no plane of its surface: {planes:?}");
    let pictures: Vec<TextureColor> = placed
        .elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Picture(plane) => Some(plane.effect().color),
            _ => None,
        })
        .collect();
    assert_eq!(
        pictures,
        [adapt.map_or(TextureColor::BLEND_SPACE, TextureColor::adapted)],
        "the layer, in the panel's adaptation"
    );
}
