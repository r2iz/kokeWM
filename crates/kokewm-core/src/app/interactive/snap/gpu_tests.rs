// SPDX-License-Identifier: GPL-3.0-or-later
//! L3: the snap preview on the GPU (feature `gpu-tests`; run through `scripts/check-gpu.sh`):
//! Wayfire's translucent blue over the output's usable area with a border 3 pixels wide
//! inside its edge (m4-plan E10), over the window the user moves and under the cursor, read
//! back by an independent device.

use koke_render::reference::Tolerance;
use smithay::backend::allocator::Fourcc as DrmFourcc;

use crate::app::gpu_tests::assert_matches;
use crate::testkit::client::ShmContents;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::vk_smithay::testing;

/// The fixture's output mode (scale 1).
const W: u32 = 160;
const H: u32 = 120;

/// The preview's fill and border, `#8080FF80` and `#404080CC`, premultiplied.
const FILL: [f64; 4] = premultiplied([0x80, 0x80, 0xFF, 0x80]);
const BORDER: [f64; 4] = premultiplied([0x40, 0x40, 0x80, 0xCC]);

/// The border's width (scale 1).
const BORDER_WIDTH: u32 = 3;

const fn premultiplied([r, g, b, a]: [u8; 4]) -> [f64; 4] {
    let a = a as f64 / 255.0;
    [
        r as f64 / 255.0 * a,
        g as f64 / 255.0 * a,
        b as f64 / 255.0 * a,
        a,
    ]
}

/// `top` over the opaque `below` (premultiplied), each channel to 8 bits.
fn over(top: [f64; 4], below: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| top[i] + below[i] * (1.0 - top[3]))
}

/// The cursor's size (fake theme, scale 1): its hotspot is at (6, 8).
const CURSOR: u32 = 24;

/// A white 64x48 window, Mod+dragged by (20, 40) to the pointer at (100, 4): its bottom 12
/// rows show at (80, 0). The whole output is the usable area, tinted; the cursor (the fake
/// theme's closed hand) is over it.
#[test]
fn the_snap_preview_tints_the_usable_area_over_the_moving_window() {
    let mut gpu = GpuFixture::new("the_snap_preview_tints_the_usable_area_over_the_moving_window");
    gpu.fixture().state_mut().use_cursor_images(
        Box::new(FakeCursorTheme::with(&["default", "grabbing"])),
        CURSOR,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("mapped");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");

    let fixture = gpu.fixture();
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(20.0, 40.0);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(60.0, 60.0);
    fixture.pointer_at(100.0, 4.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "a frame is committed");
    let actual = gpu.read_output();

    let cursor = FakeCursorTheme::image("grabbing", CURSOR);
    let (left, top) = (100 - CURSOR as i32 / 4, 4 - CURSOR as i32 / 3);
    let expected = testing::image(W, H, DrmFourcc::Xrgb8888, |x, y| {
        let (cx, cy) = (x as i32 - left, y as i32 - top);
        let on_cursor = (0..CURSOR as i32).contains(&cx) && (0..CURSOR as i32).contains(&cy);
        let at = 4 * (cy * CURSOR as i32 + cx) as usize;
        if on_cursor && cursor.pixels[at + 3] == 255 {
            let [b, g, r] = [0, 1, 2].map(|i| cursor.pixels[at + i]);
            return [r, g, b, 255];
        }
        let below = if (80..144).contains(&x) && y < 12 {
            [1.0; 3]
        } else {
            [0.0; 3]
        };
        let mut c = over(FILL, below);
        let edge =
            x < BORDER_WIDTH || y < BORDER_WIDTH || x >= W - BORDER_WIDTH || y >= H - BORDER_WIDTH;
        if edge {
            c = over(BORDER, c);
        }
        let [r, g, b] = c.map(|v| (v * 255.0).round() as u8);
        [r, g, b, 255]
    });
    assert_matches(
        &mut gpu,
        "snap-preview",
        &expected,
        &actual,
        Tolerance::EDGED,
    );

    // Away from the edge first: the drop only moves the window.
    gpu.fixture().pointer_at(100.0, 60.0);
    gpu.fixture().button(BTN_LEFT, false);
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
