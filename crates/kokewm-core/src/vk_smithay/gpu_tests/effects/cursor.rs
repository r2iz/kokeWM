// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor tile on the GPU (m3-plan C0, ADR-010 decision 7, L3): through the render
//! state and the TTY's presenter, the cursor reaches the screen as M2 drew it into the
//! scene, in SDR and in HDR; through the adapter's own frames, it never reaches the scene.

use std::rc::Rc;

use koke_geom::{Point, Scale120, Size};
use koke_gpu::testing::GpuTestEnv;
use koke_render::reference::{Image10, compare_10bit};
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::{Bind, Frame};
use smithay::utils::Transform;

use super::super::{buffer, linear_dmabuf, phys, renderer, scene_of};
use super::{
    BACKGROUND, Rgb, Rig, SQUARE, capture, draw, frame16, invert, logical, opaque, overlay_solid,
    pq, rect16, shown16,
};
use crate::elements::cursor::CursorOps;
use crate::elements::scene::{OverlayKey, SceneCursor, SceneImage, SceneSnapshot};
use crate::output::drm::ScanoutDepth;
use crate::output::{OutputViewSource, PlaneFlags};
use crate::vk_smithay::VkSmithayError;
use crate::vk_smithay::testing::read_back;

mod plane;
mod policy;

/// The cursor's texels (B, G, R, A, premultiplied): opaque white and black, then
/// translucent ones, away from the 8-bit rounding ties over [`BACKGROUND`].
const TEXELS: [[u8; 4]; 4] = [
    [255, 255, 255, 255],
    [0, 0, 0, 255],
    [0, 64, 64, 128],
    [32, 0, 16, 64],
];
const CURSOR: (i32, i32) = (6, 4);

/// The scene: the cursor at `x` over a background overlay of the whole output.
fn snapshot(pixels: &Rc<[u8]>, x: f64) -> SceneSnapshot {
    SceneSnapshot {
        overlays: vec![overlay_solid(2, logical(0.0, 0.0, 64.0, 64.0), BACKGROUND)],
        cursor: Some(SceneCursor::Image(SceneImage {
            key: OverlayKey(1),
            pixels: Rc::clone(pixels),
            size: Size::new(CURSOR.0, CURSOR.1).expect("a valid size"),
            loc: Point::new(x, 2.0),
        })),
        ..SceneSnapshot::default()
    }
}

fn cursor_pixels() -> Rc<[u8]> {
    (0..CURSOR.0 * CURSOR.1)
        .flat_map(|i| TEXELS[(i % 4) as usize])
        .collect::<Vec<u8>>()
        .into()
}

/// What M2 showed: the cursor's texels with their top-left corner at `origin` (Physical),
/// source-over the background.
fn color_at(origin: (i32, i32)) -> impl Fn((i32, i32)) -> Rgb {
    color_over(|_| BACKGROUND, origin)
}

/// The cursor's texels with their top-left corner at `origin` (Physical), source-over `under`.
fn color_over(under: impl Fn((i32, i32)) -> Rgb, origin: (i32, i32)) -> impl Fn((i32, i32)) -> Rgb {
    move |(x, y): (i32, i32)| {
        let under = under((x, y));
        let (ix, iy) = (x - origin.0, y - origin.1);
        if !(0..CURSOR.0).contains(&ix) || !(0..CURSOR.1).contains(&iy) {
            return under;
        }
        let [b, g, r, a] =
            TEXELS[((iy * CURSOR.0 + ix) % 4) as usize].map(|v| f64::from(v) / 255.0);
        let top = [r, g, b];
        std::array::from_fn(|c| top[c] + (1.0 - a) * under[c])
    }
}

/// m3-plan C0's golden in SDR: the cursor, composited in its tile, shows exactly what M2
/// drew into the scene (one texel per physical pixel at its snapped place, at scale 1.5),
/// and a move of the cursor alone shows it at its new place and the background where it
/// was.
#[test]
fn the_cursor_shows_as_m2_drew_it_in_sdr() {
    let mut rig = Rig::with_scale(
        "the_cursor_shows_as_m2_drew_it_in_sdr",
        Transform::Normal,
        Scale120::from_wire(180).expect("scale 1.5"),
    );
    let pixels = cursor_pixels();

    rig.show(&snapshot(&pixels, 4.0), "the cursor at (4, 2)");
    rig.assert_shows_by(color_at((6, 3)), "the cursor at (6, 3) at scale 1.5");
    rig.settle_snapshot(&snapshot(&pixels, 4.0));

    rig.show(&snapshot(&pixels, 10.0), "the cursor moved");
    rig.assert_shows_by(color_at((15, 3)), "the cursor moved to (15, 3)");
    rig.settle_snapshot(&snapshot(&pixels, 10.0));
    rig.assert_shows_by(color_at((15, 3)), "the settled cursor at (15, 3)");
    rig.finish();
}

/// m3-plan C0's golden in HDR (ADR-009 decision 1): on a PQ output with 10-bit buffers the
/// cursor, composited in the blend space in its tile, is within one code of the encode plan
/// of what M2 drew into the scene, and its white is the SDR white, PQ(203 cd/m²).
#[test]
fn the_cursor_shows_as_m2_drew_it_in_hdr() {
    let mut rig = Rig::new("the_cursor_shows_as_m2_drew_it_in_hdr", Transform::Normal);
    rig.state
        .set_color(&super::pq_color(), rig.state.color_epoch().next());
    rig.state
        .presenter_mut()
        .set_format(ScanoutDepth::Bits10)
        .expect("10-bit scanout buffers");
    let pixels = cursor_pixels();
    let plan = pq();

    for (x, what) in [(4.0, "the cursor at (4, 2)"), (20.0, "the cursor moved")] {
        rig.show(&snapshot(&pixels, x), what);
        let shown = rig.on_screen();
        assert!(matches!(
            shown.format().code,
            DrmFourcc::Xrgb2101010 | DrmFourcc::Argb2101010
        ));
        let colors = rig.expected_by(color_at((x as i32, 2)));
        let (w, h) = (super::MODE.0 as u32, super::MODE.1 as u32);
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
            panic!("{what}: the PQ frame differs from M2's cursor: {diff:?}");
        }
        assert_eq!(
            actual.rgba(x as u32, 2)[..3],
            [594; 3],
            "{what}: the cursor's white is PQ(203 cd/m²)"
        );
        rig.settle_snapshot(&snapshot(&pixels, x));
    }
    rig.finish();
}

/// ADR-010 decision 7 through the adapter's own frames: the cursor's draws are composited
/// over the scene without reaching it. They repair nothing of an unknown scene; once drawn,
/// an inverted capture of the scene where the cursor is shows the inverted background, not
/// the inverted cursor.
#[test]
fn the_cursor_never_reaches_the_scene() {
    let env = GpuTestEnv::new("the_cursor_never_reaches_the_scene");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let mut output = scene_of(&mut vk, 16, 16);
    let target_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 16, 16, DrmFourcc::Xrgb8888);
    let (whole, region) = (phys(0, 0, 16, 16), phys(4, 4, 8, 8));
    let cursor = |frame: &mut _| {
        let mut ops: &mut crate::vk_smithay::frame::VkFrame<'_, '_> = frame;
        ops.begin_cursor(region).expect("the cursor begins");
        ops.draw_solid(region, &[phys(0, 0, 8, 8)], opaque(SQUARE))
            .expect("the cursor's draw");
        ops.end_cursor().expect("the cursor ends");
    };

    {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = frame16(&mut view, &mut fb);
        frame
            .clear(opaque(BACKGROUND), &[phys(0, 0, 16, 8)])
            .expect("clear");
        let mut ops: &mut crate::vk_smithay::frame::VkFrame<'_, '_> = &mut frame;
        ops.begin_cursor(whole).expect("the cursor begins");
        ops.draw_solid(whole, &[whole], opaque(SQUARE))
            .expect("the cursor's draw");
        ops.end_cursor().expect("the cursor ends");
        assert!(
            matches!(frame.finish(), Err(VkSmithayError::IncompleteSceneRepair)),
            "the cursor repairs nothing of the scene"
        );
    }

    {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(BACKGROUND), &[whole]).expect("clear");
        cursor(&mut frame);
        frame.finish().expect("a frame").wait().expect("done");
    }
    assert_eq!(
        shown16(&second, &target),
        rect16(region, SQUARE, BACKGROUND),
        "the cursor over the background"
    );

    let backdrop = {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = frame16(&mut view, &mut fb);
        let backdrop = capture(&mut frame, region);
        draw(&mut frame, &backdrop, region);
        frame.finish().expect("a frame").wait().expect("done");
        backdrop
    };
    assert_eq!(
        shown16(&second, &target),
        rect16(region, invert(BACKGROUND), BACKGROUND),
        "the scene under the cursor holds the background"
    );
    drop(backdrop);
    drop((output, vk, second, target));
    env.finish();
}

/// The golden on a rotated output (wl_output transform 90°): the cursor's region and the
/// tile follow the framebuffer's orientation, and the cursor shows as M2 drew it, also
/// after a move.
#[test]
fn the_cursor_shows_as_m2_drew_it_on_a_rotated_output() {
    let mut rig = Rig::new(
        "the_cursor_shows_as_m2_drew_it_on_a_rotated_output",
        Transform::_90,
    );
    let pixels = cursor_pixels();

    rig.show(&snapshot(&pixels, 4.0), "the cursor at (4, 2)");
    rig.assert_shows_by(color_at((4, 2)), "the cursor at (4, 2), rotated");
    rig.settle_snapshot(&snapshot(&pixels, 4.0));

    rig.show(&snapshot(&pixels, 30.0), "the cursor moved");
    rig.assert_shows_by(color_at((30, 2)), "the cursor moved to (30, 2), rotated");
    rig.finish();
}

/// The XBGR8888 pixel at `(x, y)` of a capture of the whole `MODE` output into the
/// compositor's memory: red, green, blue.
pub(super) fn captured_at(
    image: &crate::output::capture::HostImage,
    (x, y): (i32, i32),
) -> [u8; 3] {
    let at = y as usize * image.stride + x as usize * 4;
    [image.bytes[at], image.bytes[at + 1], image.bytes[at + 2]]
}

/// A capture of the whole output into the compositor's memory through the own image of
/// `image`, whose pixels show the scene at `since`, showing the cursor if `cursor`: its
/// encode, its receipt and where its pixels come.
pub(super) fn host_capture(
    image: &crate::output::capture::CaptureImageKey,
    since: Option<crate::capture::ScenePoint>,
    cursor: bool,
) -> (
    crate::output::capture::CaptureEncode,
    crate::output::capture::CaptureReceipt,
    crate::output::capture::HostPixels,
) {
    use crate::output::capture::{
        CaptureDest, CaptureEncode, HostFormat, HostPixels, capture_ticket,
    };
    let (ticket, receipt) = capture_ticket();
    let pixels = HostPixels::new();
    let encode = CaptureEncode {
        dest: CaptureDest::Host {
            image: image.clone(),
            pixels: pixels.clone(),
            format: HostFormat::Opaque,
            crop: None,
        },
        damage: Vec::new(),
        cursor,
        since,
        force: true,
        news_since: None,
        tone: Default::default(),
        ticket,
    };
    (encode, receipt, pixels)
}

/// The scene of [`snapshot`] with the cursor at 4 if `cursor`, and an opaque square of
/// `square`'s color far from it.
fn scene_with(pixels: &Rc<[u8]>, cursor: bool, square: Rgb) -> SceneSnapshot {
    let mut scene = snapshot(pixels, 4.0);
    scene
        .overlays
        .insert(0, overlay_solid(3, logical(40.0, 30.0, 8.0, 8.0), square));
    if !cursor {
        scene.cursor = None;
    }
    scene
}

impl super::Rig {
    /// Presents `snapshot` carrying a capture of the whole output that shows the cursor
    /// (riding its frame, or encoding the scene as it is when nothing changed), flips a
    /// submitted frame, and returns the capture's pixels once its GPU work completed.
    fn capture_with(
        &mut self,
        snapshot: SceneSnapshot,
        what: &str,
    ) -> crate::output::capture::HostImage {
        self.capture_showing(snapshot, true, what)
    }

    /// [`Self::capture_with`] of a capture that shows the cursor if `cursor` (else none: the
    /// metadata and hidden modes).
    pub(super) fn capture_showing(
        &mut self,
        snapshot: SceneSnapshot,
        cursor: bool,
        what: &str,
    ) -> crate::output::capture::HostImage {
        let image = crate::output::capture::CaptureImageKey::new();
        self.capture_through(snapshot, &image, None, cursor, what).0
    }

    /// [`Self::capture_showing`] through the own image of `image`, whose pixels show the
    /// scene at `since` (a capture of a session the app keeps): the capture's pixels and the
    /// scene they show.
    fn capture_through(
        &mut self,
        mut snapshot: SceneSnapshot,
        image: &crate::output::capture::CaptureImageKey,
        since: Option<crate::capture::ScenePoint>,
        cursor: bool,
        what: &str,
    ) -> (
        crate::output::capture::HostImage,
        crate::capture::ScenePoint,
    ) {
        use std::task::Poll;

        use crate::output::capture::{CaptureOutcome, Receipt};
        use crate::output::render_state::FrameOutcome;

        let (encode, mut receipt, pixels) = host_capture(image, since, cursor);
        snapshot.captures = vec![encode];
        match self
            .state
            .present(&mut self.vk, &snapshot, PlaneFlags::COMPOSITE)
        {
            Ok(FrameOutcome::Queued { .. }) => {
                let flipped = self.state.presenter_mut().flipped().expect("a flip");
                assert!(flipped.is_some(), "{what}: the queued frame flipped");
            }
            Ok(FrameOutcome::Captured { .. }) => {}
            other => panic!("{what}: expected a frame or a capture, got {other:?}"),
        }
        drop(snapshot);
        let Receipt::Answered(CaptureOutcome::Drawn(mut drawn)) = receipt.take() else {
            panic!("{what}: the capture was not drawn");
        };
        self.env.settle();
        assert!(
            matches!(drawn.delivery.poll(), Poll::Ready(Ok(()))),
            "{what}: the capture completes"
        );
        (pixels.take().expect("the capture's pixels"), drawn.scene)
    }
}

/// CP-M3-1b's E1-03 (ADR-010 decision 7): a frame that changes the output away from the
/// cursor does not draw the cursor (Smithay draws no element without damage; the square
/// changes often enough that no buffer's age brings the cursor's region back), yet a
/// capture riding it that embeds the cursor shows it, and so does a capture of the scene as
/// it is after it. Once the cursor is hidden, neither shows it.
#[test]
fn a_capture_shows_the_cursor_a_frame_does_not_redraw() {
    let mut rig = Rig::new(
        "a_capture_shows_the_cursor_a_frame_does_not_redraw",
        Transform::Normal,
    );
    let pixels = cursor_pixels();
    let colors = [SQUARE, invert(SQUARE)];
    // Each frame's GPU work completes before the next is submitted: seven frames in a row
    // with no wait used up the submit slots under load (J-944: `Gpu(Busy)`).
    rig.show(
        &scene_with(&pixels, true, colors[0]),
        "the cursor at (4, 2)",
    );
    rig.env.settle();
    rig.settle_snapshot(&scene_with(&pixels, true, colors[0]));
    rig.env.settle();
    for i in 1..8 {
        rig.show(
            &scene_with(&pixels, true, colors[i % 2]),
            "the square changes away from the cursor",
        );
        rig.env.settle();
    }

    let white = [255; 3];
    let black = [0; 3];
    let background = BACKGROUND.map(super::code);
    let riding = rig.capture_with(
        scene_with(&pixels, true, colors[0]),
        "the square changes again",
    );
    assert_eq!(captured_at(&riding, (44, 34)), SQUARE.map(super::code));
    assert_eq!(
        [captured_at(&riding, (4, 2)), captured_at(&riding, (5, 2))],
        [white, black],
        "a capture riding a frame that does not redraw the cursor shows it"
    );
    rig.settle_snapshot(&scene_with(&pixels, true, colors[0]));
    rig.env.settle();
    let rest = rig.capture_with(scene_with(&pixels, true, colors[0]), "the scene as it is");
    assert_eq!(
        [captured_at(&rest, (4, 2)), captured_at(&rest, (5, 2))],
        [white, black],
        "a capture of the scene as it is shows the cursor"
    );

    let riding = rig.capture_with(scene_with(&pixels, false, colors[0]), "the cursor hidden");
    assert_eq!(
        [captured_at(&riding, (4, 2)), captured_at(&riding, (5, 2))],
        [background, background],
        "no cursor once it is hidden"
    );
    rig.settle_snapshot(&scene_with(&pixels, false, colors[0]));
    rig.env.settle();
    let rest = rig.capture_with(
        scene_with(&pixels, false, colors[0]),
        "the scene as it is, the cursor hidden",
    );
    assert_eq!(
        [captured_at(&rest, (4, 2)), captured_at(&rest, (5, 2))],
        [background, background],
        "no stale cursor"
    );
    rig.finish();
}
