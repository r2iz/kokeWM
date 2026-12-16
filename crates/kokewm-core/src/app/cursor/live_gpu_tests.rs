// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 of a live cursor on the GPU (m8-plan 3.2's L3 rows; J-8411, J-8437): its rest and pressed
//! pictures in the frames read back by an independent device, its pressed picture on an HDR
//! output the same codes as a still cursor's of that picture (its SDR colors and brightness in
//! the blend space alike), and a thousand picture changes leaving the compositor's images as
//! many as one (each new picture's texture taking the old one's place). Run through
//! `scripts/check-gpu.sh` (after the user's answer to M7's Q38; written in M8's W-C C2, not run
//! there).

use koke_color::{DisplayLuminance, Nits, OutputColor};
use koke_geom::Scale120;
use koke_gpu::census_keys::IMAGE_COMPOSITOR;
use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_policy::contract::{CursorDecl, CursorLive, CursorLook, Point};

use super::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::BTN_LEFT;

/// A 16 px box of `rest` (`0xRRGGBBAA`), of `pressed` while pressed.
fn tree(rest: u32, pressed: Option<u32>) -> UiNode {
    UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(16.0)),
            height: Some(UiLength::Px(16.0)),
            fill: Some(UiFill::Solid(rest)),
            ..UiStyle::default()
        }),
        pressed: pressed.map(|color| UiStyle {
            fill: Some(UiFill::Solid(color)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    }
}

/// The policy of `gpu`'s fixture declares cursor 1 everywhere, replacing the plain one, of
/// `root`, live or not, at `brightness`, its corner on the pointer.
fn declare(gpu: &mut GpuFixture, root: UiNode, live: bool, brightness: f64) {
    let (root, _) = koke_policy::ui::check::cursor_tree(root, live).expect("the contract takes it");
    let decl = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: Point { x: 0.0, y: 0.0 },
        scope: CursorScope::Everywhere,
        form: CursorForm::Replace,
        brightness,
        live: live.then_some(CursorLive { buttons: 0 }),
    };
    let cursor = CursorDeclaration::of(CursorId(1), &decl).expect("a look");
    gpu.fixture()
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
}

fn fixture(test: &str) -> GpuFixture {
    let mut gpu = GpuFixture::new(test);
    gpu.fixture()
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    gpu.set_output(160, 120, Scale120::ONE);
    gpu
}

/// Its rest picture (red), its pressed one from the frame after the press (green), and the
/// rest one again at the release, at the pointer, over the black of an empty output.
#[test]
fn a_live_cursors_rest_and_pressed_pictures_show() {
    let mut gpu = fixture("a_live_cursors_rest_and_pressed_pictures_show");
    declare(&mut gpu, tree(0xFF00_00FF, Some(0x00FF_00FF)), true, 1.0);
    gpu.fixture().pointer_at(40.0, 30.0);
    assert!(gpu.present());
    let at = |gpu: &mut GpuFixture| gpu.read_output().rgba(48, 38);
    assert_eq!(at(&mut gpu), [255, 0, 0, 255], "at rest");
    assert_eq!(gpu.read_output().rgba(20, 20), [0, 0, 0, 255], "off it");

    gpu.fixture().button(BTN_LEFT, true);
    let _ = gpu.present();
    let _ = gpu.present();
    assert_eq!(at(&mut gpu), [0, 255, 0, 255], "pressed");
    gpu.fixture().button(BTN_LEFT, false);
    let _ = gpu.present();
    assert_eq!(
        at(&mut gpu),
        [255, 0, 0, 255],
        "released: the rest picture kept"
    );
    gpu.settle();
    gpu.finish();
}

/// On an HDR output a live cursor's pressed picture, at its brightness, is the codes a still
/// cursor of that picture is.
#[test]
fn a_live_cursors_picture_on_hdr_is_a_still_ones() {
    let hdr = OutputColor::Hdr10 {
        reference_white: Nits::new(203.0).expect("a luminance"),
        display: DisplayLuminance {
            peak: Nits::new(1000.0).expect("a luminance"),
            max_frame_average: Nits::new(400.0).expect("a luminance"),
            min: Nits::new(0.1).expect("a luminance"),
        },
    };
    let code = |live: bool| {
        let mut gpu = GpuFixture::ten_bit(if live {
            "a_live_cursors_picture_on_hdr_is_a_still_ones_live"
        } else {
            "a_live_cursors_picture_on_hdr_is_a_still_ones_still"
        });
        gpu.fixture()
            .state_mut()
            .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
        gpu.next_output_color(&hdr);
        let root = if live {
            tree(0xFF00_00FF, Some(0x40C0_80FF))
        } else {
            tree(0x40C0_80FF, None)
        };
        declare(&mut gpu, root, live, 2.5);
        gpu.fixture().pointer_at(40.0, 30.0);
        if live {
            gpu.fixture().button(BTN_LEFT, true);
            let _ = gpu.present();
        }
        let _ = gpu.present();
        let image = gpu.read_output_10bit();
        let code = image.rgba(48, 38);
        gpu.settle();
        gpu.finish();
        code
    };
    assert_eq!(code(true), code(false));
}

/// J-8411 (a picture imported for each change, the path P0-C2 kept: J-8793): a thousand picture
/// changes (presses and releases of a tree of two colors, each picture new: a declaration again
/// forgets the old ones) leave the compositor's images as many as after the first, with no
/// validation message.
#[test]
fn a_thousand_picture_changes_keep_the_compositor_images_flat() {
    let mut gpu = fixture("a_thousand_picture_changes_keep_the_compositor_images_flat");
    declare(&mut gpu, tree(0xFF00_00FF, Some(0x00FF_00FF)), true, 1.0);
    gpu.fixture().pointer_at(40.0, 30.0);
    assert!(gpu.present());
    let images = |gpu: &mut GpuFixture| gpu.env().census().snapshot().count(IMAGE_COMPOSITOR);
    let first = images(&mut gpu);
    for n in 0..1000_u32 {
        // A new declaration each time: its pictures are new rasters, new `Rc`s.
        let rest = 0xFF00_00FF | ((n % 200) << 8);
        declare(&mut gpu, tree(rest, Some(0x00FF_00FF)), true, 1.0);
        gpu.fixture().button(BTN_LEFT, n % 2 == 0);
        // The host shows each frame and gives its buffer back, and paces the frames: a
        // nested swapchain whose buffers the host holds is exhausted.
        for _ in 0..2 {
            let _ = gpu.present();
            gpu.release_host_buffers();
        }
        gpu.settle();
    }
    gpu.fixture().button(BTN_LEFT, false);
    let _ = gpu.present();
    gpu.release_host_buffers();
    gpu.settle();
    assert_eq!(images(&mut gpu), first, "the compositor's images, flat");
    gpu.finish();
}
