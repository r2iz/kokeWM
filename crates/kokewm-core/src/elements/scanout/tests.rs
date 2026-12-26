// SPDX-License-Identifier: GPL-3.0-or-later
//! The panels' geometry, and what they ask of the renderer's textures.

use koke_geom::{OutputFrame, Rect, Scale120};

use super::*;
use crate::elements::effect::{Radii, RoundedArea, SharedSceneKey};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::SceneSnapshot;
use crate::testkit::recording::{RecordedOp, RecordingRenderer};
use crate::testkit::scanout_elements::text_raster;

const INK: Color32F = Color32F::new(0.2, 0.4, 0.6, 1.0);

fn fill(l: f64, t: f64, r: f64, b: f64) -> ScanoutItem {
    ScanoutItem::Shape(SdfShape::Fill {
        area: RoundedArea {
            rect: Rect::from_edges(l, t, r, b).unwrap(),
            radii: Radii::SQUARE,
        },
        color: INK,
    })
}

fn text(texture: &ScanoutTexture, x: i32, y: i32) -> ScanoutItem {
    ScanoutItem::Texture {
        texture: texture.clone(),
        at: (x, y).into(),
        tint: INK,
    }
}

fn panel(items: Vec<ScanoutItem>) -> ScanoutShapeElement {
    ScanoutShapeElement::mixed(items).expect("a panel")
}

/// How many elements a frame that shows `panels` has.
fn shown(
    renderer: &mut RecordingRenderer,
    cache: &mut OverlayCache,
    panels: &[&ScanoutShapeElement],
) -> usize {
    let scene = SceneSnapshot {
        scanout_panels: panels.iter().map(|&p| p.clone()).collect(),
        ..SceneSnapshot::default()
    };
    let out = OutputFrame::new(
        koke_geom::Point::new(0, 0),
        koke_geom::Size::new(200, 100).unwrap(),
        Scale120::ONE,
        koke_geom::Transform::Normal,
    )
    .unwrap();
    let placed = output_elements(renderer, &scene, &out, cache);
    placed.expect("a panel never fails a frame").elements.len()
}

fn imports(renderer: &RecordingRenderer) -> usize {
    let ops = renderer.resource_ops().iter();
    ops.filter(|op| matches!(op, RecordedOp::ImportMemory { .. }))
        .count()
}

#[test]
fn a_panel_reaches_over_its_shapes_and_texts() {
    let texture = ScanoutTexture::new(text_raster("Allow"));
    let (w, h) = texture.raster().size_px();
    let (w, h) = (w as i32, h as i32);
    let alone = panel(vec![text(&texture, 30, 20)]);
    let scale = Scale::from(1.0);
    let at = Rectangle::new((30, 20).into(), (w, h).into());
    assert_eq!(alone.geometry(scale), at, "exactly the raster");
    let shape = panel(vec![fill(2., 2., 10., 10.)]);
    let both = panel(vec![fill(2., 2., 10., 10.), text(&texture, 30, 20)]);
    assert_eq!(both.geometry(scale), shape.geometry(scale).merge(at));
    assert!(both.opaque_regions(scale).is_empty());
    assert!(ScanoutShapeElement::mixed(vec![]).is_none());
    let past = vec![fill(2., 2., 10., 10.), text(&texture, i32::MAX - 1, 0)];
    assert!(ScanoutShapeElement::mixed(past).is_none());
}

#[test]
fn a_texture_is_imported_once_while_a_frame_shows_it() {
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let texture = ScanoutTexture::new(text_raster("Deny"));
    let first = panel(vec![text(&texture, 0, 0), text(&texture, 0, 30)]);
    let next = panel(vec![text(&texture, 5, 0)]);
    assert_eq!(shown(&mut renderer, &mut cache, &[&first]), 1);
    assert_eq!(shown(&mut renderer, &mut cache, &[&next, &first]), 2);
    assert_eq!(imports(&renderer), 1);
    let (w, h) = texture.raster().size_px();
    assert!(renderer.resource_ops().contains(&RecordedOp::ImportMemory {
        size: (w as i32, h as i32).into(),
        format: smithay::backend::allocator::Fourcc::Abgr8888,
        flipped: false,
    }));

    cache.forget_images();
    shown(&mut renderer, &mut cache, &[&first]);
    assert_eq!(imports(&renderer), 2, "the device was rebuilt");
    shown(&mut renderer, &mut cache, &[]);
    shown(&mut renderer, &mut cache, &[&first]);
    assert_eq!(imports(&renderer), 3, "a frame without it let it go");
}

/// One text that cannot be uploaded takes every panel with it, and stays known: another
/// output that could upload it must not make this one's frame a confirmation.
#[test]
fn a_failed_upload_shows_no_panel_and_is_told() {
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let plain = panel(vec![fill(2., 2., 10., 10.)]);
    let written = panel(vec![text(&ScanoutTexture::new(text_raster("Allow")), 0, 0)]);
    renderer.fail_imports(true);
    assert_eq!(shown(&mut renderer, &mut cache, &[&plain, &written]), 0);
    assert!(written.upload_failed() && !plain.upload_failed());
    // A group has no texture to tell it by: the app must ask all of an output's panels.
    let ScanoutItem::Shape(shape) = fill(20., 2., 30., 10.) else {
        unreachable!("a fill is a shape");
    };
    let group = ScanoutShapeElement::group(vec![shape]).expect("a group");
    assert_eq!(shown(&mut renderer, &mut cache, &[&written, &group]), 0);
    assert!(!group.upload_failed());
    assert!([&written, &group].iter().any(|panel| panel.upload_failed()));
    assert_eq!(shown(&mut renderer, &mut cache, &[&plain]), 1, "without it");
    renderer.fail_imports(false);
    let mut other = OverlayCache::new();
    assert_eq!(shown(&mut renderer, &mut other, &[&plain, &written]), 2);
    assert!(written.clone().upload_failed());
    let again = panel(vec![text(&ScanoutTexture::new(text_raster("Allow")), 0, 0)]);
    assert!(!again.upload_failed(), "a new texture starts anew");
}

#[test]
fn a_failed_upload_of_a_dispensable_panel_hides_that_one_alone() {
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let written = panel(vec![text(&ScanoutTexture::new(text_raster("Allow")), 0, 0)]);
    let plain = panel(vec![fill(2., 2., 10., 10.)]);
    let name = panel(vec![text(&ScanoutTexture::new(text_raster("Name")), 0, 40)]).dispensable();
    assert_eq!(shown(&mut renderer, &mut cache, &[&written]), 1);
    renderer.fail_imports(true);
    let all = [&written, &name, &plain];
    assert_eq!(shown(&mut renderer, &mut cache, &all), 2);
    assert!(name.upload_failed() && !written.upload_failed());
    renderer.fail_imports(false);
    assert_eq!(shown(&mut renderer, &mut cache, &all), 3);
    // It saves no other: a panel that must be whole still takes them all.
    renderer.fail_imports(true);
    let next = panel(vec![text(&ScanoutTexture::new(text_raster("Deny")), 0, 0)]);
    assert_eq!(shown(&mut renderer, &mut cache, &[&name, &next]), 0);
}

/// A picture of the renderer that draws it needs no upload, and none of another's fails.
#[test]
fn a_picture_is_dispensable_and_of_its_own_renderer() {
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let at = Rectangle::new((30, 20).into(), (40, 10).into());
    let texture = renderer.add_shared_scene(SharedSceneKey(1), (40, 10).into());
    let commit = CommitCounter::from(3);
    let picture = ScanoutShapeElement::picture(Id::new(), commit, texture, at, 0.5);
    assert_eq!(picture.geometry(Scale::from(1.0)), at);
    assert_eq!(picture.current_commit(), commit);
    assert!(picture.opaque_regions(Scale::from(1.0)).is_empty());
    assert!(picture.is_picture() && picture.is_dispensable());
    renderer.fail_imports(true);
    assert_eq!(shown(&mut renderer, &mut cache, &[&picture]), 1);
    assert!(!picture.upload_failed());
    let foreign = ScanoutShapeElement::picture(Id::new(), commit, "no texture", at, 0.5);
    let written = panel(vec![fill(2., 2., 10., 10.)]);
    assert!(!written.is_picture());
    assert_eq!(shown(&mut renderer, &mut cache, &[&foreign, &written]), 2);
}
