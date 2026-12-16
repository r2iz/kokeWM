// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (m2-plan A6): the pointer's cursor as the GPU draws it, read back by an independent
//! device. Run through `scripts/check-gpu.sh`.

use koke_geom::Scale120;
use koke_render::reference::{Tolerance, compare, diff_image, write_ppm};
use smithay::backend::allocator::Fourcc as DrmFourcc;

use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::gpu_fixture::GpuFixture;
use crate::vk_smithay::testing;

/// Golden: at scale 1.5 a size-24 cursor is the theme's 36-pixel image, drawn one pixel per
/// physical pixel (not scaled to 54) with its hotspot on the pointer's pixel, over the black
/// of an empty output.
#[test]
fn a_size_24_cursor_at_scale_15_is_a_36_pixel_image_drawn_1_to_1() {
    let mut gpu = GpuFixture::new("a_size_24_cursor_at_scale_15_is_a_36_pixel_image_drawn_1_to_1");
    let theme = FakeCursorTheme::with(&["default"]);
    let loads = theme.loads();
    gpu.fixture()
        .state_mut()
        .use_cursor_images(Box::new(theme), 24);
    let (w, h) = (240, 180);
    gpu.set_output(w, h, Scale120::from_wire(180).expect("a valid scale"));

    // (40.4, 30.2) is the pixel (61, 45); the 36-pixel image's hotspot is (9, 12).
    gpu.fixture().pointer_at(40.4, 30.2);
    assert!(gpu.present(), "a frame is committed");
    let actual = gpu.read_output();

    assert_eq!(*loads.borrow(), [("default".to_owned(), 36)]);
    let cursor = FakeCursorTheme::image("default", 36);
    let (left, top) = (61 - 9, 45 - 12);
    let expected = testing::image(w as u32, h as u32, DrmFourcc::Xrgb8888, |x, y| {
        let (cx, cy) = (x as i32 - left, y as i32 - top);
        if (0..36).contains(&cx) && (0..36).contains(&cy) {
            let at = 4 * (cy * 36 + cx) as usize;
            let [b, g, r, _] = [0, 1, 2, 3].map(|i| cursor.pixels[at + i]);
            // Premultiplied over the opaque black clear: the color channels.
            [r, g, b, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    if let Err(diff) = compare(&expected, &actual, Tolerance::Exact) {
        let dir = gpu.env().artifact_dir();
        let diff_img = diff_image(&expected, &actual);
        for (name, img) in [
            ("expected", &expected),
            ("actual", &actual),
            ("diff", &diff_img),
        ] {
            let path = dir.join(format!("cursor-{name}.ppm"));
            if let Err(e) = write_ppm(&path, img) {
                eprintln!("{}: {e}", path.display());
            }
        }
        panic!(
            "the cursor differs from the golden: {diff:?}; see {}",
            dir.display()
        );
    }

    gpu.settle();
    gpu.finish();
}
