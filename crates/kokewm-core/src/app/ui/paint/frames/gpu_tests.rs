// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (m6-plan U4 → U5, 4.2 step 4; feature `gpu-tests`, through `scripts/check-gpu.sh`): a
//! window's UI decoration drawn by the app's render path on the GPU, the scene prepared as
//! the runtime prepares it and the decorations' texts taken up once a loop, read back by an
//! independent device: an opaque bar over the 28 px top inset above a white window, the
//! title's light glyphs in it, and none of the theme's border on the window's other sides;
//! the state's decorations deadline while a title's bands are left to go up (CP-M6-3 G3-2);
//! and the frame's fills while fx fades or scales the window (J-12546).

use std::time::Duration;

use koke_anim::Curve;
use koke_render::reference::Image8;
use koke_time::Clock as _;
use koke_ui::{Backdrop, Color, Fill, Gradient, Stop, Style};

use crate::app::clock::MonotonicClock;
use crate::app::ui::paint::decorations::UiShows;
use crate::app::ui::paint::testing::{decoration_with, decoration_with_font};
use crate::app::window_layers::bent::testing::{framed_looking, ssd};
use crate::fx::{EffectKind, EffectParams, TransitionChoice, TransitionSpec};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::wm::WindowId;

/// The bar's color (opaque).
const BAR: [u8; 3] = [0x20, 0x50, 0xC0];

/// Where the white 64x48 window lies (the theme's insets still place it: 3, 28), and its
/// bar above it (the decoration's top inset, 28, its left 0).
pub(super) const WINDOW: (u32, u32, u32, u32) = (3, 28, 64, 48);

pub(super) fn rgb(image: &Image8, x: u32, y: u32) -> [u8; 3] {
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

/// A gradient to the bottom from `from` to `to`.
pub(super) fn gradient(from: u32, to: u32) -> Fill {
    let stop = |offset, color| Stop {
        offset,
        color: Color(color),
    };
    Fill::Gradient(Gradient {
        shape: None,
        stops: vec![stop(0.0, from), stop(1.0, to)],
    })
}

/// Maps a white window of `width` × `height` whose frame (the theme's insets) looks as `look`,
/// alone on an output of 160 × 120.
pub(super) fn framed_window(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    (width, height): (u32, u32),
    look: Style,
) -> (ClientToplevel, WindowId) {
    let (toplevel, window) = ssd(gpu.fixture(), client, (width as i32, height as i32));
    let frame = framed_looking((width, height), look, None);
    gpu.fixture()
        .state_mut()
        .ui_paint
        .published(window, Some(UiShows::Decoration(frame)));
    gpu.set_output(160, 120, koke_geom::Scale120::ONE);
    (toplevel, window)
}

/// Ends a test of [`framed_window`]'s.
pub(super) fn finish(mut gpu: GpuFixture, mut client: TestClient, toplevel: ClientToplevel) {
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// J-12546: a window at half its opacity (the opacity wheel's: fx draws it where it rests at
/// an alpha of ½) keeps its frame's gradient: over the black clear, each pixel of the frame
/// is half of what the opaque window's is.
#[test]
fn a_half_opaque_windows_gradient_frame_is_drawn_at_half_on_the_gpu() {
    let mut gpu =
        GpuFixture::new("a_half_opaque_windows_gradient_frame_is_drawn_at_half_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let look = Style {
        fill: Some(gradient(0xFFC0_40FF, 0x40A0_FFFF)),
        corner_radius: Some(8.0),
        ..Style::default()
    };
    let (left, top, width, height) = WINDOW;
    let (toplevel, window) = framed_window(&mut gpu, &mut client, (width, height), look);
    let mut at = |opacity| {
        let fx = gpu.fixture().state_mut().fx_mut();
        fx.set_opacity(window, opacity);
        gpu.present();
        gpu.read_output()
    };
    let (whole, half) = (at(1.0), at(0.5));

    let in_client =
        |x: u32, y: u32| (left..left + width).contains(&x) && (top..top + height).contains(&y);
    let (mut lit, mut wrong) = (0, Vec::new());
    for (x, y) in (0..120).flat_map(|y| (0..160).map(move |x| (x, y))) {
        if in_client(x, y) {
            continue;
        }
        let (all, faded) = (rgb(&whole, x, y), rgb(&half, x, y));
        lit += usize::from(all.iter().any(|&c| c > 0x80));
        if (0..3).any(|c| (all[c] / 2).abs_diff(faded[c]) > 2) {
            wrong.push(((x, y), all, faded));
        }
    }
    assert!(lit > 1500, "the opaque window's frame: {lit} pixels");
    assert!(
        wrong.is_empty(),
        "{} pixels of the frame are not half the opaque window's: {:?}",
        wrong.len(),
        wrong.first()
    );
    finish(gpu, client, toplevel);
}

/// J-12546: while fx scales a window whose frame is filled around its client alone, nothing
/// behind the window shows between the two, wherever between two pixels the client's edges
/// land: a white window in a white frame (a gradient, a solid fill) over the black clear is
/// at least as light as the frame alone in every pixel inside its box, through a zoom from
/// 0.85. So is a window so low that its client begins in its frame's lower half.
#[test]
fn a_zooming_windows_frame_leaves_no_gap_around_its_client_on_the_gpu() {
    let (gradient, solid) = (
        gradient(0xFFFF_FFFF, 0xFFFF_FFFF),
        Fill::Solid(Color(0xFFFF_FFFF)),
    );
    for (what, fill, height) in [
        ("gradient", gradient.clone(), WINDOW.3),
        ("solid", solid.clone(), WINDOW.3),
        ("low-gradient", gradient, 16),
        ("low-solid", solid, 16),
    ] {
        let name = format!("a_zooming_windows_frame_leaves_no_gap_around_its_client_{what}");
        let mut gpu = GpuFixture::new(&name);
        let mut client = gpu.fixture().connect().expect("a client");
        let look = Style {
            fill: Some(fill),
            backdrop: Some(Backdrop {
                blur_radius: 0.0,
                saturation: None,
                tint: Color(0),
                under_client: Some(false),
            }),
            ..Style::default()
        };
        let size = (WINDOW.2, height);
        let (toplevel, window) = framed_window(&mut gpu, &mut client, size, look);
        let zoom = TransitionChoice::Animate(TransitionSpec {
            effect: EffectKind::Zoom,
            duration: Duration::from_millis(400),
            curve: Curve::Linear,
            params: Some(EffectParams::Zoom { from_scale: 0.85 }),
        });
        let start = MonotonicClock.now();
        gpu.fixture()
            .state_mut()
            .fx_mut()
            .show(window, &zoom, start);
        let mut gaps = Vec::new();
        for ms in (160..400).step_by(20) {
            let target = start
                .checked_add(Duration::from_millis(ms))
                .expect("a time");
            let scene = gpu.present_prepared_at(target);
            let drawn = scene.windows[0].visual.as_ref().expect("zooming").drawn;
            let image = gpu.read_output();
            let middle = (drawn.left() + drawn.right()) / 2.0;
            let frame = rgb(&image, middle as u32, drawn.top() as u32 + 8)[0];
            assert!(frame > 0x50, "{what}, {ms} ms: the frame shows: {frame}");
            let inside = |from: f64, to: f64| (from.ceil() as u32 + 1)..(to.floor() as u32 - 1);
            for y in inside(drawn.top().max(0.0), drawn.bottom()) {
                for x in inside(drawn.left().max(0.0), drawn.right()) {
                    let [light, ..] = rgb(&image, x, y);
                    if light.saturating_add(2) < frame {
                        gaps.push((ms, (x, y), light, frame));
                    }
                }
            }
        }
        assert!(
            gaps.is_empty(),
            "{what}: {} pixels show the background between the client and its frame: {:?}",
            gaps.len(),
            gaps.first()
        );
        finish(gpu, client, toplevel);
    }
}
