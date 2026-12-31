// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's cursors in the cursor tile on the GPU (m6-plan 4.8 and C3, 12 の 27; L3):
//! through the render state and the TTY's presenter, read back by an independent device. A
//! decoration shows under the plain cursor and a replacement instead of it, in SDR (where
//! its brightness does nothing) and in HDR (its SDR colors multiplied by its brightness in
//! the blend space); the plain cursor on its plane over a frame that holds the decoration
//! shows what the frame shows when it composites both (the same order on both paths); a
//! decoration across the output's edges shows its part on the output; a capture that embeds
//! the cursor shows both, and one that does not (the metadata and hidden modes) neither; a
//! capture's own image drawn the one way is drawn whole by a capture of it the other way.

use std::rc::Rc;

use koke_geom::{Point, Size};
use koke_render::reference::{Image8, Image10, Tolerance, compare, compare_10bit, write_ppm};
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::utils::Transform;

use super::super::{BACKGROUND, MODE, Rgb, Rig, code};
use super::plane::{CURSOR_PLANE, plane_rig};
use super::{CURSOR, TEXELS, captured_at, cursor_pixels, snapshot};
use crate::elements::joined::{JoinedCursor, JoinedLayout};
use crate::elements::scene::{OverlayKey, SceneCursorDecoration, SceneImage, SceneSnapshot};
use crate::output::capture::CaptureImageKey;
use crate::output::drm::ScanoutDepth;
use crate::output::{CursorOutcome, NotTakenAt, PlaneFlags};
use crate::testkit::fake_scanout::PlaneRefusal;
use crate::vk_smithay::testing::{image, read_back, read_image};

/// The decoration's size, logical px (and physical: the rig's scale is 1).
const DECORATION: (i32, i32) = (8, 6);
/// The decoration's texels (B, G, R, A, premultiplied): opaque red and blue, then
/// translucent ones.
const DECORATION_TEXELS: [[u8; 4]; 4] = [
    [0, 0, 255, 255],
    [255, 0, 0, 255],
    [0, 96, 0, 128],
    [48, 0, 24, 96],
];

fn decoration_pixels() -> Rc<[u8]> {
    (0..DECORATION.0 * DECORATION.1)
        .flat_map(|i| DECORATION_TEXELS[(i % 4) as usize])
        .collect::<Vec<u8>>()
        .into()
}

/// The scene of [`snapshot`] (the plain cursor's corner at (`x`, 2)) with the policy's
/// cursor's corner at `at`: under the plain cursor, or instead of it if `replaces`, at
/// `brightness`.
fn decorated(
    pixels: &Rc<[u8]>,
    x: f64,
    at: (f64, f64),
    replaces: bool,
    brightness: f64,
) -> SceneSnapshot {
    let mut scene = snapshot(pixels, x);
    if replaces {
        scene.cursor = None;
    }
    scene.cursor_decoration = Some(SceneCursorDecoration {
        size: Size::new(f64::from(DECORATION.0), f64::from(DECORATION.1)).expect("a valid size"),
        replaces,
        brightness,
        picture: SceneImage {
            key: OverlayKey(9),
            pixels: decoration_pixels(),
            size: Size::new(DECORATION.0, DECORATION.1).expect("a valid size"),
            loc: Point::new(at.0, at.1),
        },
    });
    scene
}

/// `texels` (a picture of `size` whose corner is at `origin`, its colors multiplied by
/// `gain`) source-over `under` at the pixel `at`.
fn over(
    texels: &[[u8; 4]; 4],
    size: (i32, i32),
    origin: (i32, i32),
    gain: f64,
    at: (i32, i32),
    under: Rgb,
) -> Rgb {
    let (ix, iy) = (at.0 - origin.0, at.1 - origin.1);
    if !(0..size.0).contains(&ix) || !(0..size.1).contains(&iy) {
        return under;
    }
    let [b, g, r, a] = texels[((iy * size.0 + ix) % 4) as usize].map(|v| f64::from(v) / 255.0);
    let top = [r, g, b];
    std::array::from_fn(|c| top[c] * gain + (1.0 - a) * under[c])
}

/// What the output shows at `at`: the background, the decoration at `decoration` (its
/// corner and gain) over it, the plain cursor at `cursor` over both.
fn shown(
    decoration: Option<((i32, i32), f64)>,
    cursor: Option<(i32, i32)>,
) -> impl Fn((i32, i32)) -> Rgb {
    move |at| {
        let mut c = BACKGROUND;
        if let Some((origin, gain)) = decoration {
            c = over(&DECORATION_TEXELS, DECORATION, origin, gain, at, c);
        }
        if let Some(origin) = cursor {
            c = over(&TEXELS, CURSOR, origin, 1.0, at, c);
        }
        c
    }
}

impl Rig {
    /// The 8-bit frame on screen.
    fn frame_on_screen(&mut self) -> Image8 {
        let shown = self.on_screen();
        read_image(&self.second, &shown)
    }

    /// The pixels in the cursor plane over the frame on screen, as the display blends them.
    fn plane_over_frame(&mut self) -> Image8 {
        let frame = self.frame_on_screen();
        let chain = self.state.presenter_mut().chain();
        let plane = chain.on_screen_cursor().expect("a cursor on the plane");
        let pixels = chain.on_screen_cursor_pixels().expect("copied from memory");
        image(MODE.0 as u32, MODE.1 as u32, DrmFourcc::Xrgb8888, |x, y| {
            let [r, g, b, _] = frame.rgba(x, y);
            let (ix, iy) = (x as i32 - plane.loc.x, y as i32 - plane.loc.y);
            if !(0..plane.size.w).contains(&ix) || !(0..plane.size.h).contains(&iy) {
                return [r, g, b, 255];
            }
            let at = ((iy * plane.size.w + ix) * 4) as usize;
            let [tb, tg, tr, ta] = [0, 1, 2, 3].map(|i| f64::from(pixels[at + i]) / 255.0);
            let [r, g, b] = [(tr, r), (tg, g), (tb, b)]
                .map(|(top, under)| code(top + f64::from(under) / 255.0 * (1.0 - ta)));
            [r, g, b, 255]
        })
    }

    /// The 8-bit frame on screen shows the colors of `color_at` within one code (two
    /// translucent layers are blended in the scene's own precision before the encode).
    fn assert_near(&mut self, color_at: impl Fn((i32, i32)) -> Rgb, what: &str) {
        let colors = self.expected_by(color_at);
        let (w, h) = (MODE.0 as u32, MODE.1 as u32);
        let expected = image(w, h, DrmFourcc::Xrgb8888, |x, y| {
            let [r, g, b] = colors[(y * w + x) as usize].map(code);
            [r, g, b, 255]
        });
        let actual = self.frame_on_screen();
        self.assert_images(&expected, &actual, what);
    }

    fn assert_images(&mut self, expected: &Image8, actual: &Image8, what: &str) {
        let tolerance = Tolerance::PlusMinus1 {
            max_off_by_one_fraction: 1.0,
        };
        if let Err(diff) = compare(expected, actual, tolerance) {
            let dir = self.env.artifact_dir();
            let name: String = what
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            for (kind, img) in [("expected", expected), ("actual", actual)] {
                let _ = write_ppm(&dir.join(format!("{name}-{kind}.ppm")), img);
            }
            panic!(
                "{what}: the frame on screen differs: {diff:?} (images in {})",
                dir.display()
            );
        }
    }
}

/// m6-plan C3's SDR golden: a decoration is composited under the plain cursor in its tile,
/// one texel a pixel at its place (its brightness does nothing on SDR), both move together;
/// a replacement is drawn instead of the plain cursor.
#[test]
fn a_policy_cursor_shows_under_or_instead_of_the_cursor_in_sdr() {
    let mut rig = Rig::new(
        "a_policy_cursor_shows_under_or_instead_of_the_cursor_in_sdr",
        Transform::Normal,
    );
    let pixels = cursor_pixels();

    let scene = decorated(&pixels, 4.0, (2.0, 1.0), false, 2.5);
    rig.show(&scene, "a decoration at (2, 1)");
    rig.assert_near(shown(Some(((2, 1), 1.0)), Some((4, 2))), "under the cursor");
    rig.settle_snapshot(&scene);
    rig.assert_near(shown(Some(((2, 1), 1.0)), Some((4, 2))), "settled");

    let scene = decorated(&pixels, 20.0, (18.0, 1.0), false, 2.5);
    rig.show(&scene, "both moved");
    rig.assert_near(shown(Some(((18, 1), 1.0)), Some((20, 2))), "moved");
    rig.settle_snapshot(&scene);

    let scene = decorated(&pixels, 20.0, (18.0, 1.0), true, 1.0);
    rig.show(&scene, "a replacement");
    rig.assert_near(shown(Some(((18, 1), 1.0)), None), "instead of the cursor");
    rig.settle_snapshot(&scene);
    rig.assert_near(shown(Some(((18, 1), 1.0)), None), "settled replacement");
    rig.finish();
}

/// m6-plan C3's HDR golden (4.8): on a PQ output with 10-bit buffers the decoration is
/// composited in the blend space, its SDR colors multiplied by its brightness (1 and 2.5),
/// the plain cursor over it at SDR white, within one code of the encode plan.
#[test]
fn a_policy_cursor_shows_at_its_brightness_in_hdr() {
    let mut rig = Rig::new(
        "a_policy_cursor_shows_at_its_brightness_in_hdr",
        Transform::Normal,
    );
    rig.state
        .set_color(&super::super::pq_color(), rig.state.color_epoch().next());
    rig.state
        .presenter_mut()
        .set_format(ScanoutDepth::Bits10)
        .expect("10-bit scanout buffers");
    let pixels = cursor_pixels();
    let plan = super::super::pq();

    for (x, gain) in [(4.0, 1.0), (20.0, 2.5)] {
        let what = format!("brightness {gain}");
        rig.show(&decorated(&pixels, x, (x - 2.0, 1.0), false, gain), &what);
        let on_screen = rig.on_screen();
        assert!(matches!(
            on_screen.format().code,
            DrmFourcc::Xrgb2101010 | DrmFourcc::Argb2101010
        ));
        let colors = rig.expected_by(shown(Some(((x as i32 - 2, 1), gain)), Some((x as i32, 2))));
        let (w, h) = (MODE.0 as u32, MODE.1 as u32);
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
            bytes: read_back(&rig.second, &on_screen),
        };
        if let Err(diff) = compare_10bit(&expected, &actual, 1) {
            panic!("{what}: the PQ frame differs: {diff:?}");
        }
        assert_eq!(
            actual.rgba(x as u32, 2)[..3],
            [594; 3],
            "{what}: the plain cursor's white is PQ(203 cd/m²)"
        );
        rig.settle_snapshot(&decorated(&pixels, x, (x - 2.0, 1.0), false, gain));
    }
    rig.finish();
}

/// m6-plan C3's L3 (12 の 27): the plain cursor on its plane, over a frame that holds its
/// decoration alone, shows what the frame shows when the plane is refused and the tile
/// composites the plain cursor over the decoration: the same order on both paths.
#[test]
fn a_decoration_is_under_the_cursor_on_the_plane_and_composited() {
    let mut rig = plane_rig("a_decoration_is_under_the_cursor_on_the_plane_and_composited");
    let pixels = cursor_pixels();
    let at = |x: f64| decorated(&pixels, x, (x - 2.0, 1.0), false, 1.0);

    rig.show_with(&at(4.0), CURSOR_PLANE, "on the plane");
    rig.settle_snapshot_with(&at(4.0), CURSOR_PLANE);
    rig.state
        .presenter_mut()
        .chain_mut()
        .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let outcome = rig.show_with(&at(10.0), CURSOR_PLANE, "refused");
    assert_eq!(outcome, CursorOutcome::NotTaken(NotTakenAt::Test));
    let composited = rig.frame_on_screen();
    rig.assert_near(shown(Some(((8, 1), 1.0)), Some((10, 2))), "composited");

    rig.show_with(&at(4.0), CURSOR_PLANE, "back on the plane");
    let outcome = rig.show_with(&at(10.0), CURSOR_PLANE, "on the plane at 10");
    assert_eq!(outcome, CursorOutcome::OnPlane);
    let plane = rig
        .state
        .presenter_mut()
        .chain()
        .on_screen_cursor()
        .expect("the plane shows the cursor");
    assert_eq!(
        (plane.loc.x, plane.loc.y, plane.size.w, plane.size.h),
        (10, 2, CURSOR.0, CURSOR.1)
    );
    let frame = rig.frame_on_screen();
    rig.assert_near(
        shown(Some(((8, 1), 1.0)), None),
        "the frame under the plane",
    );
    // The plane over the frame, as the display blends them.
    let (w, h) = (MODE.0 as u32, MODE.1 as u32);
    let seen = image(w, h, DrmFourcc::Xrgb8888, |x, y| {
        let [r, g, b, _] = frame.rgba(x, y);
        let under = [r, g, b].map(|v| f64::from(v) / 255.0);
        let [r, g, b] = over(&TEXELS, CURSOR, (10, 2), 1.0, (x as i32, y as i32), under).map(code);
        [r, g, b, 255]
    });
    rig.assert_images(
        &seen,
        &composited,
        "the plane over the frame is the composite",
    );
    rig.finish();
}

/// ADR-028 decision 8: a replacement on the plane (its pixels in memory, as declared) over the
/// frame under it, which holds nothing of it, is what the frame shows when it composites it
/// from its texture, and when the plane refuses it and the same frame draws those pixels; light
/// alone (its alpha 0) too. The frames after each change leave no trace of it.
#[test]
fn a_replacement_is_the_same_on_the_plane_and_composited() {
    const LIGHT: [u8; 4] = [20, 40, 60, 0];
    let mut rig = plane_rig("a_replacement_is_the_same_on_the_plane_and_composited");
    let pixels = cursor_pixels();
    let (mut texels, mut picture) = (DECORATION_TEXELS, decoration_pixels().to_vec());
    texels[1] = LIGHT;
    let (pixels_of_picture, _) = picture.as_chunks_mut::<4>();
    for pixel in pixels_of_picture.iter_mut().skip(1).step_by(4) {
        *pixel = LIGHT;
    }
    let picture: Rc<[u8]> = picture.into();
    let at = |x: i32| {
        let mut scene = decorated(&pixels, 4.0, (f64::from(x), 1.0), true, 1.0);
        if let Some(decoration) = scene.cursor_decoration.as_mut() {
            decoration.picture.pixels = Rc::clone(&picture);
        }
        scene
    };
    let shows = |x: i32| move |p| over(&texels, DECORATION, (x, 1), 1.0, p, BACKGROUND);

    let outcome = rig.show_with(&at(10), PlaneFlags::COMPOSITE, "composited");
    assert_eq!(outcome, CursorOutcome::NotOffered);
    rig.assert_near(shows(10), "composited from its texture");
    let composited = rig.frame_on_screen();
    rig.settle_snapshot(&at(10));

    for x in [10, 24, 10] {
        let what = format!("on the plane at {x}");
        let outcome = rig.show_with(&at(x), CURSOR_PLANE, &what);
        assert_eq!(outcome, CursorOutcome::OnPlane, "{what}");
        let plane = (rig.state.presenter_mut().chain())
            .on_screen_cursor()
            .expect("the plane shows it");
        assert_eq!(
            (plane.loc.x, plane.loc.y, plane.size.w, plane.size.h),
            (x, 1, DECORATION.0, DECORATION.1)
        );
        rig.assert_near(|_| BACKGROUND, &format!("the frame, {what}"));
        rig.settle_snapshot_with(&at(x), CURSOR_PLANE);
    }
    let seen = rig.plane_over_frame();
    rig.assert_images(&seen, &composited, "the plane over the frame");

    (rig.state.presenter_mut().chain_mut()).refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let outcome = rig.show_with(&at(24), CURSOR_PLANE, "refused");
    assert_eq!(outcome, CursorOutcome::NotTaken(NotTakenAt::Test));
    rig.assert_near(shows(24), "drawn by the frame it was offered to");
    let outcome = rig.show_with(&at(10), PlaneFlags::COMPOSITE, "composited again");
    assert_eq!(outcome, CursorOutcome::NotOffered);
    let again = rig.frame_on_screen();
    rig.assert_images(&composited, &again, "composited again");
    rig.finish();
}

/// ADR-028 decision 8: a decoration and the plain cursor joined into one picture for the
/// plane are, over the frame under it, what the frame shows when it composites the two, and
/// when the plane refuses the picture and the same frame draws it.
#[test]
fn a_joined_cursor_is_the_same_on_the_plane_and_composited() {
    let mut rig = plane_rig("a_joined_cursor_is_the_same_on_the_plane_and_composited");
    let (pixels, picture, out) = (cursor_pixels(), decoration_pixels(), rig.frame);
    // The plain cursor's corner at (`x`, 2), the decoration's 2 pixels left of it and 1 above.
    let two = |x: i32| {
        let mut scene = decorated(&pixels, f64::from(x), (f64::from(x - 2), 1.0), false, 1.0);
        if let Some(decoration) = scene.cursor_decoration.as_mut() {
            decoration.picture.pixels = Rc::clone(&picture);
        }
        scene
    };
    let mut cursor = JoinedCursor::default();
    let mut one = |x: i32| {
        let mut scene = two(x);
        let layout = JoinedLayout::of(&scene, &out).expect("two pictures");
        scene.joined_cursor = cursor.join(&scene, &layout);
        scene
    };
    let shows = |x: i32| shown(Some(((x - 2, 1), 1.0)), Some((x, 2)));

    rig.show(&two(10), "composited");
    rig.assert_near(shows(10), "the two in the tile");
    let composited = rig.frame_on_screen();
    rig.settle_snapshot(&two(10));

    for x in [10, 24, 10] {
        let what = format!("on the plane at {x}");
        let outcome = rig.show_with(&one(x), CURSOR_PLANE, &what);
        assert_eq!(outcome, CursorOutcome::OnPlane, "{what}");
        let plane = (rig.state.presenter_mut().chain())
            .on_screen_cursor()
            .expect("the plane shows it");
        assert_eq!((plane.loc.x, plane.loc.y), (x - 2, 1));
        rig.assert_near(|_| BACKGROUND, &format!("the frame, {what}"));
        rig.settle_snapshot_with(&one(x), CURSOR_PLANE);
    }
    let seen = rig.plane_over_frame();
    rig.assert_images(&seen, &composited, "the plane over the frame");

    (rig.state.presenter_mut().chain_mut()).refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
    let outcome = rig.show_with(&one(24), CURSOR_PLANE, "refused");
    assert_eq!(outcome, CursorOutcome::NotTaken(NotTakenAt::Test));
    rig.assert_near(shows(24), "drawn by the frame it was offered to");
    rig.show(&two(10), "composited again");
    let again = rig.frame_on_screen();
    rig.assert_images(&composited, &again, "composited again");
    rig.finish();
}

/// m6-plan C3's L3: a decoration across the output's right and bottom edges shows its part
/// on the output under the plain cursor, and a replacement across its left and top edges
/// its part there; nothing else changes.
#[test]
fn a_policy_cursor_across_the_outputs_edge_shows_its_part_on_it() {
    let mut rig = Rig::new(
        "a_policy_cursor_across_the_outputs_edge_shows_its_part_on_it",
        Transform::Normal,
    );
    let pixels = cursor_pixels();
    let (right, bottom) = (MODE.0 - 3, MODE.1 - 2);

    let scene = decorated(
        &pixels,
        f64::from(right),
        (f64::from(right), f64::from(bottom)),
        false,
        1.0,
    );
    rig.show(&scene, "across the right and bottom edges");
    rig.assert_near(
        shown(Some(((right, bottom), 1.0)), Some((right, 2))),
        "its part on the output",
    );
    rig.settle_snapshot(&scene);

    let scene = decorated(&pixels, 4.0, (-3.0, -2.0), true, 1.0);
    rig.show(&scene, "across the left and top edges");
    rig.assert_near(shown(Some(((-3, -2), 1.0)), None), "its part, top left");
    rig.settle_snapshot(&scene);
    rig.assert_near(shown(Some(((-3, -2), 1.0)), None), "settled");
    rig.finish();
}

/// m6-plan 4.8's capture modes: a capture of the output that embeds the cursor shows the
/// decoration under the plain cursor (riding a frame, and of the scene as it is); one that
/// does not (the hidden mode, and a metadata frame that tells the cursor beside its pixels:
/// under `[capture] policy_cursor = "embed"` an output's metadata cast asks a frame that has
/// the policy's cursor to embed it instead, judgment-log 140) shows neither.
#[test]
fn a_capture_embeds_the_policy_cursor_with_the_cursor_or_neither() {
    let mut rig = Rig::new(
        "a_capture_embeds_the_policy_cursor_with_the_cursor_or_neither",
        Transform::Normal,
    );
    let pixels = cursor_pixels();
    let scene = || decorated(&pixels, 4.0, (2.0, 1.0), false, 1.0);
    rig.show(&scene(), "the decoration at (2, 1)");
    rig.settle_snapshot(&scene());

    let red = [255, 0, 0];
    let white = [255; 3];
    let background = BACKGROUND.map(code);
    for embeds in [true, false] {
        let image = rig.capture_showing(scene(), embeds, "a capture");
        let seen = [captured_at(&image, (2, 1)), captured_at(&image, (4, 2))];
        let want = if embeds {
            [red, white]
        } else {
            [background, background]
        };
        assert_eq!(seen, want, "embeds the cursor: {embeds}");
    }
    rig.finish();
}

/// Judgment-log 140 (D6): a capture's own image (the shm, memfd and memory paths) drawn
/// embedding the cursor is drawn whole by the next capture through it that does not, over
/// the same still scene: that capture shows neither the decoration nor the plain cursor,
/// not the first one's pixels (nothing changed in the scene since them).
#[test]
fn an_own_image_drawn_with_the_cursor_is_drawn_whole_without_it() {
    own_image_across_a_cursor_switch(
        "an_own_image_drawn_with_the_cursor_is_drawn_whole_without_it",
        true,
    );
}

/// Judgment-log 140 (D6), the other way: an own image drawn without the cursor is drawn
/// whole by the next capture through it that embeds it, which shows both.
#[test]
fn an_own_image_drawn_without_the_cursor_is_drawn_whole_with_it() {
    own_image_across_a_cursor_switch(
        "an_own_image_drawn_without_the_cursor_is_drawn_whole_with_it",
        false,
    );
}

/// Two captures through one own image over the same still scene (the decoration at (2, 1)
/// under the plain cursor at (4, 2)): the first embeds the cursor if `first`, the second,
/// which redraws what changed since the first, does the other way. Each shows what its own
/// way shows.
fn own_image_across_a_cursor_switch(name: &str, first: bool) {
    let mut rig = Rig::new(name, Transform::Normal);
    let pixels = cursor_pixels();
    // One picture for every snapshot: a new one would change the scene where it lies, and
    // the captures' frames would redraw the cursor's tile.
    let picture = decoration_pixels();
    let scene = || {
        let mut scene = decorated(&pixels, 4.0, (2.0, 1.0), false, 1.0);
        if let Some(decoration) = scene.cursor_decoration.as_mut() {
            decoration.picture.pixels = Rc::clone(&picture);
        }
        scene
    };
    rig.show(&scene(), "the decoration at (2, 1)");
    rig.settle_snapshot(&scene());

    let red = [255, 0, 0];
    let white = [255; 3];
    let background = BACKGROUND.map(code);
    let image = CaptureImageKey::new();
    let mut since = None;
    for (embeds, what) in [(first, "the first capture"), (!first, "the next one")] {
        let (captured, shows) = rig.capture_through(scene(), &image, since, embeds, what);
        let seen = [
            captured_at(&captured, (2, 1)),
            captured_at(&captured, (4, 2)),
        ];
        let want = if embeds {
            [red, white]
        } else {
            [background, background]
        };
        assert_eq!(seen, want, "{what}: embeds the cursor: {embeds}");
        since = Some(shows);
    }
    rig.finish();
}
