// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor plane on the GPU (m5a-plan C1, 4.4, P1; L3): through the render state and the
//! TTY's presenter over a fake chain whose cursor plane copies the cursor as Smithay does
//! without `renderer_pixman`, the frame on screen, read back by an independent device, holds
//! no cursor while the plane shows it, and no trace of where it was after it moved between
//! the plane and the frame; a composited cursor on a 10-bit SDR output is the plane's 8-bit
//! image within the 10-bit quantization, with exact edges.

use koke_color::OutputColor;
use koke_render::reference::{Image10, compare_10bit};
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::utils::{Physical, Rectangle, Transform};

use super::super::single_pass::{plain, plain_at};
use super::super::{BACKGROUND, CORNER, MODE, Rig, contains, logical, overlay_solid, phys};
use super::{CURSOR, color_at, color_over, cursor_pixels, snapshot};
use crate::elements::scene::SceneSnapshot;
use crate::output::drm::ScanoutDepth;
use crate::output::{CursorOutcome, NotTakenAt, OutputSceneOps as _, PlaneFlags};
use crate::testkit::fake_scanout::{FakePlanes, PlaneRefusal};
use crate::vk_smithay::testing::read_back;

/// The frames offer the cursor to the plane, as the plane policy's do on an SDR output.
pub(super) const CURSOR_PLANE: PlaneFlags = PlaneFlags {
    cursor: true,
    ..PlaneFlags::COMPOSITE
};

/// A rig whose fake chain has a cursor plane of 64x64 that copies as Smithay does.
pub(super) fn plane_rig(test: &str) -> Rig {
    let mut rig = Rig::new(test, Transform::Normal);
    let chain = rig.state.presenter_mut().chain_mut();
    chain.set_planes(FakePlanes {
        cursor: true,
        ..FakePlanes::default()
    });
    chain.copy_cursor_like_smithay((64, 64).into());
    rig
}

/// Where the cursor with its corner at (`x`, 2) shows at scale 1.
fn cursor_at(x: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, 2).into(), CURSOR.into())
}

/// Where the square of [`with_square`] is.
fn square_at() -> Rectangle<i32, Physical> {
    phys(40, 30, 8, 8)
}

/// The scene of [`snapshot`] with an opaque square of `CORNER[k]`, away from the cursor.
fn with_square(pixels: &std::rc::Rc<[u8]>, x: f64, k: usize) -> SceneSnapshot {
    let mut scene = snapshot(pixels, x);
    scene.overlays.insert(
        0,
        overlay_solid(3, logical(40.0, 30.0, 8.0, 8.0), CORNER[k]),
    );
    scene
}

fn on_plane(rig: &mut Rig) -> Option<Rectangle<i32, Physical>> {
    rig.state.presenter_mut().chain().on_screen_cursor()
}

/// m5a-plan C1's L3: while the cursor plane shows the cursor, the encode of the frame on
/// screen holds none (its tile is not read there), also after the cursor moved alone (a
/// frame of the plane only) and once every buffer was drawn.
#[test]
fn a_cursor_on_the_plane_is_not_in_the_frame() {
    let mut rig = plane_rig("a_cursor_on_the_plane_is_not_in_the_frame");
    let pixels = cursor_pixels();

    let outcome = rig.show_with(&snapshot(&pixels, 4.0), CURSOR_PLANE, "on the plane");
    assert_eq!(outcome, CursorOutcome::OnPlane);
    assert_eq!(on_plane(&mut rig), Some(cursor_at(4)));
    rig.assert_shows_by(|_| BACKGROUND, "the frame under the plane");
    rig.settle_snapshot_with(&snapshot(&pixels, 4.0), CURSOR_PLANE);
    rig.assert_shows_by(|_| BACKGROUND, "every buffer");

    let outcome = rig.show_with(&snapshot(&pixels, 30.0), CURSOR_PLANE, "moved alone");
    assert_eq!(outcome, CursorOutcome::OnPlane);
    assert_eq!(on_plane(&mut rig), Some(cursor_at(30)));
    rig.assert_shows_by(|_| BACKGROUND, "the frame after the move");
    rig.finish();
}

/// m5a-plan C1's L3 (P1): a cursor moving from the plane into the frame (refused) shows
/// there where it is now and nowhere else; moving back onto the plane leaves no trace of it
/// in the frame, in the buffer on screen nor in the others as they come round.
#[test]
fn the_cursor_leaves_no_trace_between_the_plane_and_the_frame() {
    let mut rig = plane_rig("the_cursor_leaves_no_trace_between_the_plane_and_the_frame");
    let pixels = cursor_pixels();
    let square = |k: usize| {
        move |at| {
            if contains(square_at(), at) {
                CORNER[k]
            } else {
                BACKGROUND
            }
        }
    };
    rig.show_with(&with_square(&pixels, 4.0, 0), CURSOR_PLANE, "on the plane");
    rig.settle_snapshot_with(&with_square(&pixels, 4.0, 0), CURSOR_PLANE);

    let chain = rig.state.presenter_mut().chain_mut();
    chain.refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let outcome = rig.show_with(&with_square(&pixels, 10.0, 0), CURSOR_PLANE, "refused");
    assert_eq!(outcome, CursorOutcome::NotTaken(NotTakenAt::Test));
    assert_eq!(on_plane(&mut rig), None);
    let cursor = color_at((10, 2));
    rig.assert_shows_by(
        |at| {
            if contains(square_at(), at) {
                CORNER[0]
            } else {
                cursor(at)
            }
        },
        "composited where it is now",
    );

    let outcome = rig.show_with(&with_square(&pixels, 20.0, 0), CURSOR_PLANE, "taken again");
    assert_eq!(outcome, CursorOutcome::OnPlane);
    assert_eq!(on_plane(&mut rig), Some(cursor_at(20)));
    rig.assert_shows_by(square(0), "no trace in the frame");
    // The square changes, so that each buffer is drawn again in turn (at its age).
    for round in 1..=4 {
        let k = round % 2;
        rig.show_with(
            &with_square(&pixels, 20.0, k),
            CURSOR_PLANE,
            "the other buffers",
        );
        assert_eq!(on_plane(&mut rig), Some(cursor_at(20)));
        rig.assert_shows_by(square(k), &format!("no trace, round {round}"));
    }
    rig.finish();
}

/// m5a-plan C1's L3 (3 の 2): on a 10-bit SDR output the cursor may want the plane, whose
/// image is 8-bit; refused, it is composited into the 10-bit frame within one code of the
/// exact blend, an opaque texel exactly the plane's 8-bit value in 10 bits, and the pixels
/// around it exactly the background.
#[test]
fn a_composited_cursor_on_a_10_bit_sdr_output_quantizes_as_the_plane_shows_it() {
    let mut rig =
        plane_rig("a_composited_cursor_on_a_10_bit_sdr_output_quantizes_as_the_plane_shows_it");
    rig.state
        .presenter_mut()
        .set_format(ScanoutDepth::Bits10)
        .expect("10-bit scanout buffers");
    let pixels = cursor_pixels();
    let plan = OutputColor::Sdr.encode_plan();
    let (w, h) = (MODE.0 as u32, MODE.1 as u32);

    rig.state
        .presenter_mut()
        .chain_mut()
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Copy));
    let outcome = rig.show_with(&snapshot(&pixels, 8.0), CURSOR_PLANE, "refused");
    assert_eq!(outcome, CursorOutcome::NotTaken(NotTakenAt::Copy));
    let shown = rig.on_screen();
    assert!(matches!(
        shown.format().code,
        DrmFourcc::Xrgb2101010 | DrmFourcc::Argb2101010
    ));
    let colors = rig.expected_by(color_at((8, 2)));
    let expected = Image10::from_fn(w, h, koke_gpu::Fourcc::XRGB2101010, |x, y| {
        let [r, g, b] = plan
            .apply(colors[(y * w + x) as usize])
            .map(|v| (v * 1023.0).round() as u16);
        [r, g, b, Image10::MAX_ALPHA]
    });
    let actual = Image10 {
        width: w,
        height: h,
        stride: w * 4,
        format: koke_gpu::Fourcc::XRGB2101010,
        bytes: read_back(&rig.second, &shown),
    };
    if let Err(diff) = compare_10bit(&expected, &actual, 1) {
        panic!("the composited cursor differs: {diff:?}");
    }
    // The opaque white and black texels (B, G, R, A): what the plane's 8-bit copy shows.
    let ten = |v: u8| (f64::from(v) / 255.0 * 1023.0).round() as u16;
    assert_eq!(
        actual.rgba(8, 2)[..3],
        [ten(255); 3],
        "the opaque white texel"
    );
    assert_eq!(
        actual.rgba(9, 2)[..3],
        [ten(0); 3],
        "the opaque black texel"
    );
    // The edges: the pixels just around the cursor are the background, exactly.
    let background = plan.apply(BACKGROUND).map(|v| (v * 1023.0).round() as u16);
    let (cw, ch) = CURSOR;
    let around = (7..=8 + cw as u32)
        .flat_map(|x| [(x, 1), (x, 2 + ch as u32)])
        .chain((2..2 + ch as u32).flat_map(|y| [(7, y), (8 + cw as u32, y)]));
    for (x, y) in around {
        assert_eq!(actual.rgba(x, y)[..3], background, "the edge at ({x}, {y})");
    }
    rig.finish();
}

/// Enough frames to have drawn every buffer of the chain: the later ones draw what changed only.
const EVERY_BUFFER: usize = 6;

/// The scene of [`plain`], which goes in a single pass, with the cursor at `x`.
fn plain_with_cursor(pixels: &std::rc::Rc<[u8]>, i: usize, x: f64) -> SceneSnapshot {
    SceneSnapshot {
        cursor: snapshot(pixels, x).cursor,
        ..plain(i)
    }
}

/// ADR-011 decision 9: while the plane shows the cursor, the frames under it go in a single pass,
/// past the scene and the cursor tile, and hold no cursor, also after the cursor moved alone.
#[test]
fn the_frames_under_a_cursor_on_the_plane_go_in_a_single_pass() {
    let mut rig = plane_rig("the_frames_under_a_cursor_on_the_plane_go_in_a_single_pass");
    rig.state.enable_single_pass();
    let pixels = cursor_pixels();
    for i in 0..EVERY_BUFFER {
        let what = format!("frame {i}");
        let outcome = rig.show_with(&plain_with_cursor(&pixels, i, 4.0), CURSOR_PLANE, &what);
        assert_eq!(outcome, CursorOutcome::OnPlane, "{what}");
        assert!(rig.state.scene().is_stale(), "{what}: a single pass");
        assert_eq!(on_plane(&mut rig), Some(cursor_at(4)), "{what}");
        rig.assert_shows_by(plain_at(i), &what);
        rig.env.settle();
    }

    let last = EVERY_BUFFER - 1;
    let moved = plain_with_cursor(&pixels, last, 30.0);
    let outcome = rig.show_with(&moved, CURSOR_PLANE, "moved alone");
    assert_eq!(outcome, CursorOutcome::OnPlane);
    assert_eq!(on_plane(&mut rig), Some(cursor_at(30)));
    rig.assert_shows_by(plain_at(last), "the frame after the move");
    rig.finish();
}

/// ADR-011 decision 9: a cursor that the plane refuses in a frame over a stale scene, where it was
/// or moved, is composited exactly by that same frame, which reads no stale pixel under it. The
/// next frame, whose tile still holds the cursor, draws all of the scene.
#[test]
fn a_cursor_the_plane_refuses_over_a_stale_scene_is_composited_in_the_same_frame() {
    let pixels = cursor_pixels();
    for x in [4, 10] {
        let mut rig = plane_rig(
            "a_cursor_the_plane_refuses_over_a_stale_scene_is_composited_in_the_same_frame",
        );
        rig.state.enable_single_pass();
        for i in 0..EVERY_BUFFER {
            rig.show_with(
                &plain_with_cursor(&pixels, i, 4.0),
                CURSOR_PLANE,
                "on the plane",
            );
            rig.env.settle();
        }
        assert!(rig.state.scene().is_stale(), "x {x}: a single pass");

        let chain = rig.state.presenter_mut().chain_mut();
        chain.refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
        let last = EVERY_BUFFER - 1;
        let refused = plain_with_cursor(&pixels, last, f64::from(x));
        let outcome = rig.show_with(&refused, CURSOR_PLANE, "refused");
        assert_eq!(outcome, CursorOutcome::NotTaken(NotTakenAt::Test), "x {x}");
        assert_eq!(on_plane(&mut rig), None, "x {x}");
        rig.assert_shows_by(color_over(plain_at(last), (x, 2)), "composited where it is");
        rig.env.settle();

        let taken = plain_with_cursor(&pixels, last + 1, f64::from(x));
        let outcome = rig.show_with(&taken, CURSOR_PLANE, "taken again");
        assert_eq!(outcome, CursorOutcome::OnPlane, "x {x}");
        assert!(!rig.state.scene().is_stale(), "x {x}: the scene is drawn");
        rig.assert_shows_by(plain_at(last + 1), "no trace in the frame");
        rig.finish();
    }
}
