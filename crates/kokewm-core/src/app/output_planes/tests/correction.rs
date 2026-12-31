// SPDX-License-Identifier: GPL-3.0-or-later
//! The planes of an output whose frames are shown through a 3D LUT (ADR-048).

use super::*;
use crate::elements::scene::{SceneCursor, SceneCursorDecoration, SceneImage};
use std::rc::Rc;

/// A LUT that swaps red and blue.
fn swap() -> Arc<Lut3> {
    Arc::new(Lut3::bake(2, |[r, g, b]| [b, g, r]).unwrap())
}

fn rig() -> Rig {
    Rig::with_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: true,
    })
}

/// Pixels (B, G, R, A, premultiplied): opaque red, half of it, and nothing.
const RED: [u8; 12] = [0, 0, 255, 255, 0, 0, 128, 128, 0, 0, 0, 0];
/// [`RED`] through [`swap`].
const BLUE: [u8; 12] = [255, 0, 0, 255, 128, 0, 0, 128, 0, 0, 0, 0];

/// [`RED`] in a row at `at`, called `key`.
fn picture(key: u64, at: (f64, f64)) -> SceneImage {
    thread_local! {
        static PIXELS: Rc<[u8]> = Rc::from(RED);
    }
    SceneImage {
        key: OverlayKey(key),
        pixels: PIXELS.with(Rc::clone),
        size: Size::new(3, 1).unwrap(),
        loc: Point::new(at.0, at.1),
    }
}

fn image(at: f64) -> SceneCursor {
    SceneCursor::Image(picture(1, (at, 1.0)))
}

#[test]
fn a_fullscreen_buffer_is_composited_while_the_output_is_corrected() {
    let mut rig = rig();
    for (lut, scanned_out) in [(None, true), (Some(swap()), false), (None, true)] {
        rig.lut = lut;
        rig.commit();
        let (flags, id, planes, _) = rig.frame(Capture::None).unwrap();
        assert_eq!(flags.primary, scanned_out);
        let on_primary = matches!(planes.primary, PrimaryOutcome::Scanout(_));
        assert_eq!(on_primary, scanned_out);
        rig.flip(id);
    }
    assert_eq!(rig.holds().len(), 1);
}

#[test]
fn the_cursor_plane_gets_the_cursor_corrected() {
    let mut rig = rig();
    rig.lut = Some(swap());
    let mut first = None;
    for at in [1.0, 5.0] {
        let mut scene = rig.scene();
        scene.cursor = Some(image(at));
        assert!(rig.wish(&mut scene).cursor);
        let memory = scene.encoded_cursor.expect("corrected pixels");
        assert_eq!(memory.to_vec(), BLUE);
        let kept = *first.get_or_insert(memory.as_ptr());
        assert_eq!(kept, memory.as_ptr(), "encoded once");
    }

    // Another LUT, and none.
    rig.lut = Some(Arc::new(Lut3::bake(2, |_| [0.0, 1.0, 0.0]).unwrap()));
    let mut scene = rig.scene();
    scene.cursor = Some(image(1.0));
    assert!(rig.wish(&mut scene).cursor);
    assert_eq!(
        &scene.encoded_cursor.unwrap()[..8],
        &[0, 255, 0, 255, 0, 128, 0, 128]
    );
    rig.lut = None;
    let mut scene = rig.scene();
    scene.cursor = Some(image(1.0));
    assert!(rig.wish(&mut scene).cursor);
    assert!(scene.encoded_cursor.is_none(), "the cursor's own pixels");
}

#[test]
fn a_client_cursor_is_corrected_from_its_buffer() {
    let mut rig = rig();
    rig.lut = Some(swap());
    rig.fixture.pointer_at(10.0, 10.0);
    rig.settle();
    rig.show_cursor = true;
    rig.client
        .set_cursor_surface_with(
            crate::testkit::client::ShmContents::SizedPattern {
                width: 4,
                height: 4,
            },
            (1, 1),
        )
        .unwrap();
    rig.settle();
    let mut plain = rig.scene();
    let mut facts = rig.facts(Capture::None, false);
    assert!(
        rig.planes
            .wish(&facts, &OutputColor::Sdr, &mut plain, &rig.frame, now())
            .cursor
    );
    let corrected = plain.encoded_cursor.expect("corrected pixels").to_vec();
    // The identity gives the buffer's own pixels, whose red and blue the LUT swaps.
    facts.lut = Some(Arc::new(Lut3::bake(2, |rgb| rgb).unwrap()));
    let mut scene = rig.scene();
    rig.planes
        .wish(&facts, &OutputColor::Sdr, &mut scene, &rig.frame, now());
    let own = scene.encoded_cursor.expect("pixels").to_vec();
    let swapped: Vec<u8> = (own.as_chunks::<4>().0.iter())
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    assert_eq!(corrected, swapped);
    assert_ne!(corrected, own);
}

/// A cursor drawn in the tile goes through the output's LUT with the rest of the frame: it has
/// no pixels of its own then.
#[test]
fn a_composited_cursor_is_not_corrected_twice() {
    let mut rig = rig();
    rig.lut = Some(swap());
    let mut facts = rig.facts(Capture::Embedded, false);
    for plane in [true, false] {
        facts.settings.cursor_plane = plane;
        let mut scene = rig.scene();
        scene.cursor = Some(image(1.0));
        let flags = (rig.planes).wish(&facts, &OutputColor::Sdr, &mut scene, &rig.frame, now());
        assert!(!flags.cursor);
        assert!(scene.encoded_cursor.is_none());
    }
}

/// A cursor of the policy's, instead of the plain one or joined with it (a row under its own),
/// is on the plane through the LUT, once. A plane that does not take it leaves its own pixels
/// to the same frame, which draws them into the tile that the output's encode corrects.
#[test]
fn a_cursor_of_the_policys_is_corrected_once_on_its_plane_and_off_it() {
    for replaces in [true, false] {
        let mut rig = rig();
        rig.lut = Some(swap());
        let shows = |at: f64| {
            move |scene: &mut SceneSnapshot| {
                scene.cursor = Some(image(at));
                scene.cursor_decoration = Some(SceneCursorDecoration {
                    size: Size::new(3.0, 1.0).unwrap(),
                    replaces,
                    brightness: 1.0,
                    picture: picture(2, (at, 2.0)),
                });
            }
        };
        let rows = if replaces { 1 } else { 2 };
        let (_, id, planes, _) = rig.frame_with(Capture::None, shows(1.0)).unwrap();
        assert_eq!(planes.cursor, CursorOutcome::OnPlane, "{replaces}");
        rig.flip(id);
        let chain = rig.render.presenter_mut().chain();
        let on_plane = chain.on_screen_cursor_pixels().expect("copied from memory");
        assert_eq!(on_plane.to_vec(), BLUE.repeat(rows), "{replaces}");

        (rig.render.presenter_mut().chain_mut())
            .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
        let (_, _, planes, _) = rig.frame_with(Capture::None, shows(20.0)).unwrap();
        assert_eq!(planes.cursor, CursorOutcome::NotTaken(NotTakenAt::Test));
        let drawn = rig.renderer.frames().last().expect("a frame");
        let drawn: Vec<_> = (drawn.ops.iter())
            .filter_map(|op| match op {
                RecordedOp::CursorPixels { pixels, .. } => Some(pixels.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            drawn,
            [RED.repeat(rows)],
            "{replaces}: its own pixels, once"
        );
    }
}
