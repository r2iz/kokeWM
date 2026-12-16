// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (m6-plan U4 → U5, 4.2 step 4; feature `gpu-tests`, through `scripts/check-gpu.sh`): a
//! window's UI decoration drawn by the app's render path on the GPU, the scene prepared as
//! the runtime prepares it and the decorations' texts taken up once a loop, read back by an
//! independent device: an opaque bar over the 28 px top inset above a white window, the
//! title's light glyphs in it, and none of the theme's border on the window's other sides;
//! and the state's decorations deadline while a title's bands are left to go up (CP-M6-3
//! G3-2).

use std::time::Duration;

use koke_render::reference::Image8;
use koke_ui::Color;

use crate::app::ui::paint::decorations::UiShows;
use crate::app::ui::paint::testing::{decoration_with, decoration_with_font};
use crate::testkit::client::{DecorationMode, ShmContents};
use crate::testkit::gpu_fixture::GpuFixture;

/// The bar's color (opaque).
const BAR: [u8; 3] = [0x20, 0x50, 0xC0];

/// Where the white 64x48 window lies (the theme's insets still place it: 3, 28), and its
/// bar above it (the decoration's top inset, 28, its left 0).
const WINDOW: (u32, u32, u32, u32) = (3, 28, 64, 48);

fn rgb(image: &Image8, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = image.rgba(x, y);
    [r, g, b]
}

/// The pixels of the bar's rows whose red is past the bar's by more than `by` (the title's
/// glyphs, white over the bar).
fn light_in_bar(image: &Image8, by: u8) -> usize {
    let (left, top, width, _) = WINDOW;
    (0..top)
        .flat_map(|y| (left..left + width).map(move |x| (x, y)))
        .filter(|&(x, y)| rgb(image, x, y)[0] > BAR[0].saturating_add(by))
        .count()
}

#[test]
fn a_ui_decoration_is_drawn_around_the_window_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_ui_decoration_is_drawn_around_the_window_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (_, _, width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: width as i32,
                height: height as i32,
            },
        )
        .expect("mapped");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let window = gpu
        .fixture()
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("a window");
    let bar = Color(u32::from_be_bytes([BAR[0], BAR[1], BAR[2], 0xFF]));
    let revision = decoration_with("kokeWM", None, (width, height), bar);
    gpu.fixture()
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(revision)));
    gpu.set_output(160, 120, koke_geom::Scale120::ONE);

    let renderer = gpu.renderer();
    let mut image = None;
    for _ in 0..2_000 {
        gpu.present();
        let ran = gpu
            .fixture()
            .state_mut()
            .run_ui_paint(&mut *renderer.borrow_mut());
        if ran.drawn {
            gpu.present();
            let read = gpu.read_output();
            if light_in_bar(&read, 64) > 0 {
                image = Some(read);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let image = image.expect("the title came and was drawn");

    let (left, top, w, h) = WINDOW;
    let mut bar_pixels = 0;
    for y in 0..top {
        for x in left..left + w {
            let [r, g, b] = rgb(&image, x, y);
            // The bar, or a glyph over it (lighter in every channel).
            let is_bar = [r, g, b]
                .iter()
                .zip(BAR)
                .all(|(c, bar)| c.abs_diff(bar) <= 1);
            let is_glyph = r > BAR[0] && g > BAR[1] && b >= BAR[2] - 1;
            assert!(is_bar || is_glyph, "({x}, {y}) is {:?}", [r, g, b]);
            bar_pixels += usize::from(is_bar);
        }
    }
    assert!(bar_pixels > 1000, "{bar_pixels} pixels of the bar");
    assert!(light_in_bar(&image, 64) > 20, "the title's glyphs");
    for y in top..top + h {
        for x in left..left + w {
            assert_eq!(rgb(&image, x, y), [255; 3], "({x}, {y}): the window");
        }
        // No theme border beside the window: the black clear.
        for x in (0..left).chain(left + w..left + w + 3) {
            assert_eq!(rgb(&image, x, y), [0; 3], "({x}, {y}): no theme border");
        }
    }
    for x in left..left + w {
        assert_eq!(rgb(&image, x, top + h), [0; 3], "({x}): nothing below");
    }

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    drop(renderer);
    gpu.settle();
    gpu.finish();
}

/// CP-M6-3 G3-2: while a title's raster has bands left for the next loops, the state's
/// decorations deadline brings the loop back soon (no input, no maintenance timer needed);
/// once all of it is up there is none again.
#[test]
fn bands_left_to_go_up_keep_a_decorations_deadline() {
    let mut gpu = GpuFixture::new("bands_left_to_go_up_keep_a_decorations_deadline");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (_, _, width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: width as i32,
                height: height as i32,
            },
        )
        .expect("mapped");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let window = gpu
        .fixture()
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("a window");
    gpu.set_output(
        160,
        120,
        koke_geom::Scale120::from_wire(240).expect("a scale"),
    );
    let before = gpu.fixture().state().decorations_deadline();
    // A 200 px title on a bar 1000 px wide: at scale 2, bands of several loops' budgets.
    gpu.fixture().state_mut().ui_paint.published(
        window,
        Some(UiShows::Decoration(decoration_with_font(
            "WWWWWW",
            (1000, 300),
            200.0,
        ))),
    );
    let renderer = gpu.renderer();
    let (mut left, mut whole) = (0, false);
    for _ in 0..2_000 {
        gpu.present();
        gpu.release_host_buffers();
        let ran = gpu
            .fixture()
            .state_mut()
            .run_ui_paint(&mut *renderer.borrow_mut());
        let state = gpu.fixture().state();
        if ran.uploads_left {
            left += 1;
            assert!(
                state.decorations_deadline().is_some(),
                "bands left: the loop comes again soon"
            );
        }
        let usage = state.ui_paint.texts().usage();
        if ran.drawn && usage.uploading == 0 && usage.gpu_in_use.count > 0 {
            assert!(!ran.uploads_left);
            whole = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(whole, "the title went up");
    assert!(left >= 2, "{left} loops left bands for the next");
    let ran = gpu
        .fixture()
        .state_mut()
        .run_ui_paint(&mut *renderer.borrow_mut());
    assert!(!ran.uploads_left);
    assert_eq!(
        gpu.fixture().state().decorations_deadline().is_some(),
        before.is_some(),
        "no deadline of the uploads once all is up"
    );

    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    drop(renderer);
    gpu.settle();
    gpu.finish();
}
