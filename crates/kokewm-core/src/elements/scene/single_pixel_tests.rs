// SPDX-License-Identifier: GPL-3.0-or-later
//! Surfaces of a single-pixel buffer (ADR-035 decision 1): a solid as large as the viewport
//! says, damaged whole by another color, and on no plane.

use koke_geom::{OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_time::MonoTime;
use smithay::backend::renderer::element::{Element, RenderElement};
use smithay::backend::renderer::{Color32F, Frame as _, Renderer as _};
use smithay::utils::{Physical, Rectangle};

use super::{OutputElement, SceneSnapshot, surface_elements};
use crate::app::color::scanout_eligibility;
use crate::app::window_layers::{Slot, wanted_layers};
use crate::elements::color::SceneColor;
use crate::elements::layer::window_layer_elements;
use crate::fx::{Squeeze, VisualState};
use crate::output::planes::{CursorFacts, SourceBuffer};
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::{RecordedOp, RecordingFramebuffer, RecordingRenderer};

/// The size the pixel is shown at.
const SHOWN: (i32, i32) = (64, 48);
const FULL: u32 = u32::MAX;
const HALF: u32 = u32::MAX / 2;

/// A toplevel of the single pixel `rgba`, shown at [`SHOWN`].
fn mapped(rgba: [u32; 4]) -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let top = fixture.map_toplevel(&mut client).unwrap();
    client.set_viewport(top, None, Some(SHOWN)).unwrap();
    show(&mut fixture, &mut client, top, rgba);
    fixture.settle(&mut [&mut client]).unwrap();
    (fixture, client, top)
}

fn show(fixture: &mut Fixture, client: &mut TestClient, top: ClientToplevel, rgba: [u32; 4]) {
    let _pixel = client.attach_pixel(top, rgba).unwrap();
    fixture.roundtrip(client).unwrap();
}

fn frame(size: (i32, i32)) -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(size.0, size.1).unwrap(),
        Scale120::ONE,
        Transform::Normal,
    )
    .unwrap()
}

/// The one element of the scene: the pixel's surface.
fn element(fixture: &mut Fixture) -> OutputElement<RecordingRenderer> {
    let id = fixture.output_id();
    let scene = fixture
        .state_mut()
        .scene_at(id, MonoTime::from_since_origin(std::time::Duration::ZERO));
    let placed = surface_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame((1280, 800)),
        &SceneColor::default(),
    );
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    let mut surfaces: Vec<_> = placed
        .elements
        .into_iter()
        .filter(|e| matches!(e, OutputElement::Surface(_)))
        .collect();
    assert_eq!(surfaces.len(), 1, "{surfaces:?}");
    surfaces.remove(0)
}

fn drawn(element: &impl RenderElement<RecordingRenderer>) -> Vec<RecordedOp> {
    let mut renderer = RecordingRenderer::new();
    let mut framebuffer = RecordingFramebuffer::new((1280, 800).into());
    let dst = element.geometry(1.0.into());
    let mut frame = renderer
        .render(
            &mut framebuffer,
            (1280, 800).into(),
            smithay::utils::Transform::Normal,
        )
        .unwrap();
    element
        .draw(
            &mut frame,
            element.src(),
            dst,
            &[Rectangle::from_size(dst.size)],
            &[],
            None,
        )
        .unwrap();
    let _sync = frame.finish().unwrap();
    renderer.frames()[0].ops.clone()
}

/// `element` draws the premultiplied (1, 0, 0.5, 1) at `dst` alone.
fn assert_drawn_solid(
    element: &(impl RenderElement<RecordingRenderer> + std::fmt::Debug),
    dst: Rectangle<i32, Physical>,
) {
    let [RecordedOp::Solid { dst: at, color, .. }] = &drawn(element)[..] else {
        panic!("a solid: {element:?}");
    };
    assert_eq!(*at, dst);
    let want = Color32F::new(1.0, 0.0, 0.5, 1.0);
    for (got, want) in color.components().into_iter().zip(want.components()) {
        assert!((got - want).abs() < 1e-6, "{color:?}");
    }
}

#[test]
fn a_pixel_is_drawn_as_a_solid_of_the_viewports_size() {
    let (mut fixture, _client, _top) = mapped([FULL, 0, HALF, FULL]);
    let element = element(&mut fixture);
    let dst = element.geometry(1.0.into());
    assert_eq!(dst.size, SHOWN.into());
    assert_drawn_solid(&element, dst);
}

/// A window's capture and its thumbnail are made of its raw layer: the solid is in it too.
#[test]
fn a_pixel_is_a_solid_in_its_windows_layer() {
    let (mut fixture, _client, _top) = mapped([FULL, 0, HALF, FULL]);
    let id = fixture.output_id();
    let scene = fixture
        .state_mut()
        .scene_at(id, MonoTime::from_since_origin(std::time::Duration::ZERO));
    let layer = window_layer_elements(
        &mut RecordingRenderer::new(),
        &scene.windows[0].window,
        (0, 0).into(),
        1.0.into(),
        &SceneColor::default(),
    );
    let [element] = &layer[..] else {
        panic!("one surface: {layer:?}");
    };
    assert_drawn_solid(element, Rectangle::from_size(SHOWN.into()));
}

/// The scene's elements with the window drawn by fx as `look` makes it from its rest.
fn animated(
    fixture: &mut Fixture,
    look: impl FnOnce(VisualState) -> VisualState,
) -> (SceneSnapshot, Vec<OutputElement<RecordingRenderer>>) {
    let id = fixture.output_id();
    let mut scene = fixture
        .state_mut()
        .scene_at(id, MonoTime::from_since_origin(std::time::Duration::ZERO));
    let w = &mut scene.windows[0];
    let size = Size::new(f64::from(SHOWN.0), f64::from(SHOWN.1)).unwrap();
    let rest = Rect::new(w.loc, size).unwrap();
    w.decoration = None;
    w.visual = Some(look(VisualState::identity(rest)));
    let placed = surface_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame((1280, 800)),
        &SceneColor::default(),
    );
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    (scene, placed.elements)
}

/// A window turned in the plane turns its pixel too.
#[test]
fn a_pixel_turns_with_its_window() {
    let (mut fixture, _client, _top) = mapped([FULL, 0, HALF, FULL]);
    let (scene, elements) = animated(&mut fixture, |v| VisualState { rotation: 0.4, ..v });
    let [OutputElement::Shape(fill)] = &elements[..] else {
        panic!("a turned fill: {elements:?}");
    };
    let visual = scene.windows[0].visual.as_ref().unwrap();
    let (rest, map) = (visual.rest, fill.place().map);
    for corner in [
        rest.origin(),
        Point::new(rest.right(), rest.origin().y()),
        Point::new(rest.right(), rest.bottom()),
    ] {
        let want = visual.projection().map(corner).unwrap();
        let drawn = map.map(Point::new(corner.x(), corner.y())).unwrap();
        assert!((drawn.x() - want.x()).abs() < 1e-6, "{drawn:?} {want:?}");
        assert!((drawn.y() - want.y()).abs() < 1e-6, "{drawn:?} {want:?}");
    }
}

/// A mesh bends a window of one pixel in the image it asks for, and until that is there the
/// pixel is drawn straight, at the window's opacity.
#[test]
fn a_bent_window_of_one_pixel_asks_for_its_layer_and_keeps_its_opacity() {
    let (mut fixture, _client, _top) = mapped([FULL, 0, HALF, FULL]);
    let (scene, elements) = animated(&mut fixture, |v| VisualState {
        alpha: 0.5,
        squeeze: Some(Squeeze {
            into: Rect::new(v.rest.origin(), Size::new(8.0, 8.0).unwrap()).unwrap(),
            t: 0.25,
        }),
        ..v
    });
    assert_eq!(
        wanted_layers(&scene, &SceneColor::default(), Scale120::ONE),
        [Slot::Window(0)]
    );
    let [element @ OutputElement::Effect(_)] = &elements[..] else {
        panic!("a moved solid: {elements:?}");
    };
    let [RecordedOp::Solid { color, .. }] = &drawn(element)[..] else {
        panic!("a solid: {element:?}");
    };
    assert!((color.a() - 0.5).abs() < 1e-6, "{color:?}");
    assert!((color.r() - 0.5).abs() < 1e-6, "{color:?}");
}

/// Only a pixel of full alpha hides what is behind it.
#[test]
fn a_pixel_covers_what_is_behind_it_only_at_full_alpha() {
    let whole: Rectangle<i32, Physical> = Rectangle::from_size(SHOWN.into());
    for (rgba, opaque) in [
        ([0, 0, 0, FULL], vec![whole]),
        ([0, 0, 0, HALF], vec![]),
        ([0, 0, 0, 0], vec![]),
    ] {
        let (mut fixture, _client, _top) = mapped(rgba);
        let regions = element(&mut fixture).opaque_regions(1.0.into());
        assert_eq!(regions.to_vec(), opaque, "{rgba:?}");
    }
}

/// A new color damages all the surface shows, one pixel of the buffer as it is.
#[test]
fn another_color_damages_the_whole_surface() {
    let (mut fixture, mut client, top) = mapped([0, 0, 0, FULL]);
    let before = element(&mut fixture).current_commit();
    assert!(
        element(&mut fixture)
            .damage_since(1.0.into(), Some(before))
            .is_empty()
    );
    show(&mut fixture, &mut client, top, [FULL; 4]);
    let after = element(&mut fixture);
    let damage = after.damage_since(1.0.into(), Some(before));
    let whole = Rectangle::from_size(SHOWN.into());
    assert!(
        Rectangle::subtract_rects_many([whole], damage.to_vec()).is_empty(),
        "{:?}",
        damage.to_vec()
    );
}

/// A pixel that covers the output is a candidate the plane policy keeps on composition: it
/// has no buffer a plane could read.
#[test]
fn a_pixel_covering_the_output_is_no_dmabuf_for_the_planes() {
    let (mut fixture, mut client, top) = mapped([0, 0, 0, FULL]);
    client.set_fullscreen(top).unwrap();
    fixture.settle(&mut [&mut client]).unwrap();
    let id = fixture.output_id();
    let scene = fixture
        .state_mut()
        .scene_at(id, MonoTime::from_since_origin(std::time::Duration::ZERO));
    let facts = scene.scanout_facts(
        &frame(SHOWN),
        CursorFacts::Hidden,
        &|_| true,
        &scanout_eligibility,
    );
    assert_eq!(
        facts.frame.primary_candidate.map(|c| c.buffer),
        Some(SourceBuffer::NotDmabuf)
    );
    assert!(
        facts
            .frame
            .overlay_candidates
            .iter()
            .all(|c| c.buffer == SourceBuffer::NotDmabuf)
    );
}
