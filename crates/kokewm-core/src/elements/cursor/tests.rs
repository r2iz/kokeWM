// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor's element offered to the cursor plane (m5a-plan C1, 4.4, P1): its kind, its
//! storage and its commit, as `elements::overlay` makes it from a snapshot, with the
//! recording renderer (L0). A cursor surface's storage is in `app::cursor`'s plane tests,
//! with the fixture's clients.

use std::rc::Rc;

use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::{Element, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::CommitCounter;

use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, OverlayKey, SceneCursor, SceneImage, SceneSnapshot};
use crate::testkit::recording::RecordingRenderer;

fn frame() -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(64, 48).expect("a valid size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("a valid output frame")
}

/// A `w`x`h` theme image whose bytes count up.
fn pixels(w: i32, h: i32) -> Rc<[u8]> {
    (0..w * h * 4)
        .map(|i| (i % 251) as u8)
        .collect::<Vec<u8>>()
        .into()
}

fn scene(pixels: &Rc<[u8]>, (w, h): (i32, i32), x: f64) -> SceneSnapshot {
    SceneSnapshot {
        cursor: Some(SceneCursor::Image(SceneImage {
            key: OverlayKey(0),
            pixels: Rc::clone(pixels),
            size: Size::new(w, h).expect("a valid size"),
            loc: Point::new(x, 6.0),
        })),
        ..SceneSnapshot::default()
    }
}

/// The cursor's element of `scene`, offered to the plane or not.
fn cursor(
    renderer: &mut RecordingRenderer,
    cache: &mut OverlayCache,
    scene: &SceneSnapshot,
    offer: bool,
) -> OutputElement<RecordingRenderer> {
    cache.offer_cursor_plane(offer);
    let placed = output_elements(renderer, scene, &frame(), cache).expect("the elements");
    let cursor = placed.elements.into_iter().next().expect("the cursor");
    assert!(matches!(cursor, OutputElement::Cursor(_)), "{cursor:?}");
    cursor
}

/// What the cursor's storage is: the memory's format, size and bytes; `None` without one.
fn memory_of(
    renderer: &mut RecordingRenderer,
    cursor: &OutputElement<RecordingRenderer>,
) -> Option<(Fourcc, (i32, i32), Vec<u8>)> {
    match cursor.underlying_storage(renderer) {
        Some(UnderlyingStorage::Memory(memory)) => Some((
            memory.format(),
            (memory.size().w, memory.size().h),
            memory.to_vec(),
        )),
        Some(UnderlyingStorage::Wayland(_)) => panic!("a theme image has no client buffer"),
        None => None,
    }
}

/// P1 (6 の 1): offered to the plane, the cursor is a `Kind::Cursor` element whose storage
/// is its theme image's pixels, ARGB8888 of its size (what Smithay's fast path copies into
/// the plane's buffer); not offered, an unspecified element without storage, which Smithay
/// tries on no plane (a `Kind::Cursor` element would be tried on the overlay planes too).
#[test]
fn an_offered_cursor_is_a_cursor_element_with_its_image_in_memory() {
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let image = pixels(6, 4);
    let snapshot = scene(&image, (6, 4), 10.0);

    let offered = cursor(&mut renderer, &mut cache, &snapshot, true);
    assert_eq!(offered.kind(), Kind::Cursor);
    assert_eq!(
        memory_of(&mut renderer, &offered),
        Some((Fourcc::Argb8888, (6, 4), image.to_vec())),
        "the image's own pixels, one texel per physical pixel"
    );
    let geometry = offered.geometry(smithay::utils::Scale::from(1.0));
    assert_eq!(
        (geometry.size.w, geometry.size.h),
        (6, 4),
        "the plane's copy is unscaled"
    );

    let composited = cursor(&mut renderer, &mut cache, &snapshot, false);
    assert_eq!(composited.kind(), Kind::Unspecified);
    assert_eq!(memory_of(&mut renderer, &composited), None);
}

/// P1 (3 の 4, 6 の 3): a change of the offer alone makes a new commit, so that a cursor the
/// plane did not take and that did not move is drawn by the first frame that composites it
/// (a capture riding on it would miss it otherwise); frames with the same offer keep it.
#[test]
fn a_change_of_the_offer_alone_makes_a_new_commit() {
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let image = pixels(4, 4);
    let snapshot = scene(&image, (4, 4), 10.0);
    let mut commit = |offer: bool| -> CommitCounter {
        cursor(&mut renderer, &mut cache, &snapshot, offer).current_commit()
    };

    let composited = commit(false);
    assert_eq!(commit(false), composited, "the same cursor, not offered");
    let offered = commit(true);
    assert_ne!(offered, composited, "offered");
    assert_eq!(commit(true), offered, "the same cursor, offered");
    let again = commit(false);
    assert_ne!(again, offered, "no longer offered");
    assert_eq!(commit(false), again);
}

/// The memory of a theme image is made once per image (its pixels are shared, not copied
/// each frame), anew for a new image, and not at all for pixels fewer than its size holds
/// (the plane does not take that cursor).
#[test]
fn the_memory_of_an_image_is_made_once() {
    let mut renderer = RecordingRenderer::new();
    let mut cache = OverlayCache::new();
    let image = pixels(4, 4);
    let storage_ptr = |renderer: &mut RecordingRenderer, cache: &mut OverlayCache, x| {
        let element = cursor(renderer, cache, &scene(&image, (4, 4), x), true);
        match element.underlying_storage(renderer) {
            Some(UnderlyingStorage::Memory(memory)) => memory.as_ptr(),
            other => panic!("memory: {other:?}"),
        }
    };
    let first = storage_ptr(&mut renderer, &mut cache, 10.0);
    // Kept alive, so that a new image's memory cannot take its address.
    let first_element = cursor(
        &mut renderer,
        &mut cache,
        &scene(&image, (4, 4), 10.0),
        true,
    );
    assert_eq!(
        storage_ptr(&mut renderer, &mut cache, 20.0),
        first,
        "a move keeps the image's memory"
    );

    let other = pixels(4, 4);
    let element = cursor(
        &mut renderer,
        &mut cache,
        &scene(&other, (4, 4), 10.0),
        true,
    );
    let Some(UnderlyingStorage::Memory(memory)) = element.underlying_storage(&mut renderer) else {
        panic!("memory");
    };
    assert_ne!(memory.as_ptr(), first, "a new image, new memory");
    drop(first_element);

    // A 4x4 image of the bytes of a 4x2 one: no storage, whatever the texture import did.
    let short: Rc<[u8]> = pixels(4, 2);
    let mut identity_only = crate::elements::cursor::CursorIdentity::default();
    let short_image = SceneImage {
        key: OverlayKey(0),
        pixels: short,
        size: Size::new(4, 4).expect("a valid size"),
        loc: Point::new(0.0, 0.0),
    };
    assert!(identity_only.memory(&short_image).is_none());
}
