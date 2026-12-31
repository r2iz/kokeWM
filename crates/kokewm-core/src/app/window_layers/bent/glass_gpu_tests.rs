// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (feature `gpu-tests`, through `scripts/check-gpu.sh`): a bent window's glass on the GPU
//! (the user's request of 2026-11-16: the blur stays while a window is dragged). A window
//! whose UI decoration is a glass (a tinted backdrop that blurs, under its translucent client
//! too) lies across the edge of a red and a blue window; while fx bends it (the default
//! package's declared wobbly, squeezimize), the edge under its glass and under its client is
//! blurred (neither the raw edge nor the raw edge under the tint alone), the tint is still on
//! top, and outside the mesh the edge stays sharp. Where the client is opaque nothing is
//! blurred under it, and an output whose glasses fell back to the tint draws the tint alone.
//! The blur reads what lies behind the window, never the window's own content, and keeps on
//! outputs of fractional scale and on HDR outputs. Where a user's shader draws the mesh, it
//! draws the glass's mask too: the blur shows where it keeps the window alone.

use std::time::Duration;

use koke_anim::Curve;
use koke_render::reference::Image8;
use koke_time::{Clock as _, MonoTime};

use super::testing::{after, fling_on, rect};
use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::Effect;
use crate::app::ui::paint::decorations::UiShows;
use crate::fx::{EffectKind, EffectParams, TransitionChoice, TransitionSpec};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The output: 200 × 160 at scale 1.
const OUTPUT: (i32, i32) = (200, 160);
/// The background: a red window on the left half, a blue one on the right; their edge.
const HALF: (i32, i32) = (100, 160);
pub(crate) const EDGE: u32 = 100;
/// The glass window's client area (the glass decoration around it: a bar of 24 above the
/// client, 6 around the rest).
pub(crate) const CLIENT: (i32, i32) = (80, 60);
/// Where its frame rests: across the edge (the frame keeps its size: a resize would wait
/// for the client's answer).
const REST: (f64, f64) = (54.0, 30.0);
/// Rows of the output: in the glass's bar and in its client wherever the bend has it in
/// these tests, and above the window (outside the mesh).
pub(crate) const BAR_ROW: u32 = 45;
pub(crate) const CLIENT_ROW: u32 = 90;
pub(crate) const OUTSIDE_ROW: u32 = 8;

/// The most the channels of the two pixels at the edge differ by on a blurred row, and the
/// least they differ by on a sharp one (the raw edge under the tint alone: about 0x60).
pub(crate) const BLURRED: u8 = 0x30;
pub(crate) const SHARP: u8 = 0x50;

/// The largest difference of the red, green and blue channels of the pixels on either side
/// of the edge on row `y`.
pub(crate) fn edge_contrast(image: &Image8, y: u32) -> u8 {
    let (a, b) = (image.rgba(EDGE - 1, y), image.rgba(EDGE, y));
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

/// Maps a toplevel of `contents` at `at`, decorated by kokeWM if `decorated`, filled with
/// `pixel` (its B, G, R and A bytes) if any; its toplevel and id.
fn map(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    contents: ShmContents,
    pixel: Option<[u8; 4]>,
    at: (f64, f64),
    decorated: bool,
) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    if decorated {
        client
            .decorate(toplevel, Some(DecorationMode::Server))
            .expect("a decoration");
    }
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, contents)
        .expect("mapped");
    if let Some(pixel) = pixel {
        client
            .fill(toplevel, pixel, [0, 0, 4096, 4096])
            .expect("filled");
    }
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let id = gpu
        .fixture()
        .state()
        .windows()
        .focus()
        .expect("the new window");
    let state = gpu.fixture().state_mut();
    let size = state.windows().rect(id).expect("a frame").size();
    let to = koke_geom::Rect::new(koke_geom::Point::new(at.0, at.1), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, to)));
    (toplevel, id)
}

/// The scene: the red and the blue window, and across their edge the glass window (its
/// client transparent; opaque by its opaque region if `opaque`), its frame resting at
/// [`REST`]; the client (kept alive), the glass window's id and its frame at rest.
pub(crate) fn glass_scene(
    gpu: &mut GpuFixture,
    opaque: bool,
) -> (
    TestClient,
    WindowId,
    koke_geom::Rect<f64, koke_geom::GlobalLogical>,
) {
    let sparse = ShmContents::Sparse {
        width: CLIENT.0,
        height: CLIENT.1,
        stride: CLIENT.0 * 4,
    };
    glass_scene_of(gpu, koke_geom::Scale120::ONE, sparse, opaque)
}

/// [`glass_scene`] on an output of scale `scale` (the same physical px: every logical size
/// is the physical one over the scale, a whole number for the scales the tests use), the
/// glass window's client holding `contents` (of [`CLIENT`]'s physical size over the scale).
pub(crate) fn glass_scene_of(
    gpu: &mut GpuFixture,
    scale: koke_geom::Scale120,
    contents: ShmContents,
    opaque: bool,
) -> (
    TestClient,
    WindowId,
    koke_geom::Rect<f64, koke_geom::GlobalLogical>,
) {
    let k = scale.as_f64();
    let logical = |px: i32| (f64::from(px) / k) as i32;
    let half = (logical(HALF.0), logical(HALF.1));
    let client_size = (logical(CLIENT.0), logical(CLIENT.1));
    gpu.set_output(OUTPUT.0, OUTPUT.1, scale);
    let mut client = gpu.fixture().connect().expect("a client");
    let white = |(width, height)| ShmContents::White { width, height };
    let red = Some([0x20, 0x20, 0xE0, 0xFF]);
    let blue = Some([0xE0, 0x60, 0x10, 0xFF]);
    map(gpu, &mut client, white(half), red, (0.0, 0.0), false);
    map(
        gpu,
        &mut client,
        white(half),
        blue,
        (f64::from(EDGE) / k, 0.0),
        false,
    );
    let (toplevel, id) = map(gpu, &mut client, contents, None, (0.0, 0.0), true);
    if opaque {
        // Smithay takes the opaque region in with a new buffer.
        client
            .set_opaque_region(toplevel, [0, 0, client_size.0, client_size.1], &[])
            .expect("an opaque region");
        client.attach_shm(toplevel, contents).expect("a buffer");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    }
    let revision = crate::app::effects::glass_tests::glass_decoration(
        (client_size.0 as u32, client_size.1 as u32),
        6.0,
        None,
        None,
    );
    let state = gpu.fixture().state_mut();
    state
        .ui_paint
        .published(id, Some(UiShows::Decoration(revision)));
    let size = state.windows().rect(id).expect("a frame").size();
    let rest = rect(REST.0 / k, REST.1 / k, size.w(), size.h());
    state.apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    (client, id, rest)
}

/// Presents the window at rest and checks the direct path's glass: the edge blurred under it,
/// sharp above it.
pub(crate) fn at_rest(gpu: &mut GpuFixture) {
    assert!(gpu.present(), "the window as it is");
    let image = gpu.read_output();
    assert!(
        edge_contrast(&image, BAR_ROW) < BLURRED,
        "at rest the glass blurs: {:#x} {:?} {:?}",
        edge_contrast(&image, BAR_ROW),
        image.rgba(EDGE - 1, BAR_ROW),
        image.rgba(EDGE, BAR_ROW)
    );
    assert!(edge_contrast(&image, OUTSIDE_ROW) > SHARP, "sharp above");
}

/// Flings window `id` from its rest 10 px right and 10 px down on the default package's
/// declared wobbly, as the bent layers' L3 does; when it started.
fn fling_declared(
    gpu: &mut GpuFixture,
    id: WindowId,
    rest: koke_geom::Rect<f64, koke_geom::GlobalLogical>,
) -> MonoTime {
    let declared = crate::fx::SimulationChoice::Declared(
        crate::app::effects::simulations::default_wobbly::fx_wobbly(1),
    );
    let start = super::testing::fling_start();
    let state = gpu.fixture().state_mut();
    state.declared_config_applied();
    state
        .fx_mut()
        .set_cpu_meter(std::rc::Rc::new(super::testing::Untimed));
    let to = rect(
        rest.left() + 10.0,
        rest.top() + 10.0,
        rest.width(),
        rest.height(),
    );
    fling_on(gpu.fixture(), id, rest, to, start, true, &declared);
    start
}

/// Ends a test: the fixture settles.
pub(crate) fn finish(mut gpu: GpuFixture, client: TestClient) {
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The user's request: a translucent window whose decoration is a glass, bent by the default
/// package's declared wobbly, keeps its blur: under its glass's bar and under its translucent
/// client the edge behind it is blurred (not the raw edge, nor the raw edge under the tint
/// alone, which is today's cut candidate J-4417), the tint is on top of the blur, and above
/// the window (outside the mesh) the edge is sharp. Its frames' GPU times are written to the
/// test's artifacts (J-6105's perf edge: a 200 × 160 output only).
#[test]
fn a_glass_window_bent_by_the_declared_wobbly_keeps_its_blur_on_the_gpu() {
    let name = "a_glass_window_bent_by_the_declared_wobbly_keeps_its_blur_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let (client, id, rest) = glass_scene(&mut gpu, false);
    at_rest(&mut gpu);
    let start = fling_declared(&mut gpu, id, rest);
    for ms in [30, 60, 120] {
        let scene = gpu.present_prepared_at(after(start, ms));
        assert!(
            scene.windows.iter().any(|w| w.visual.is_some()),
            "{ms} ms: bent"
        );
        let image = gpu.read_output();
        for (row, what) in [(BAR_ROW, "the bar"), (CLIENT_ROW, "the client")] {
            let contrast = edge_contrast(&image, row);
            assert!(
                contrast < BLURRED,
                "{ms} ms: the edge under {what} is blurred: {contrast:#x} {:?} {:?}",
                image.rgba(EDGE - 1, row),
                image.rgba(EDGE, row)
            );
        }
        let outside = edge_contrast(&image, OUTSIDE_ROW);
        assert!(outside > SHARP, "{ms} ms: sharp outside: {outside:#x}");
        // The tint over the blur of the red half far from the edge: bluer and darker than
        // the raw red.
        let [r, _, b, _] = image.rgba(80, CLIENT_ROW);
        assert!(
            r < 0xC8 && b > 0x30,
            "{ms} ms: the tint on top: {r:#x} {b:#x}"
        );
    }
    let times = gpu.present_measured_passes_at(after(start, 150));
    let record = format!(
        "a bent glass window, 200x160 output: blur {:?}, scene {:?}, layer {:?}, total {:?}\n",
        times.blur,
        times.scene,
        times.layer,
        times.total()
    );
    eprint!("{record}");
    let dir = gpu.env().artifact_dir();
    let _ = std::fs::write(dir.join("bent-glass-times.txt"), record);
    assert!(times.blur.is_some(), "the frame blurred: {times:?}");
    finish(gpu, client);
}

/// The same glass window minimized into the middle of the output's bottom edge by the default
/// package's squeezimize keeps its blur under its glass and its client while it squeezes, and
/// outside the mesh the edge stays sharp.
#[test]
fn a_glass_window_squeezed_by_squeezimize_keeps_its_blur_on_the_gpu() {
    use crate::app::effects::declared::default_package;
    use crate::fx::Trigger;
    let name = "a_glass_window_squeezed_by_squeezimize_keeps_its_blur_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let (client, id, _) = glass_scene(&mut gpu, false);
    at_rest(&mut gpu);
    let start = MonotonicClock.now();
    let spec = TransitionSpec {
        effect: EffectKind::Squeezimize,
        duration: Duration::from_millis(500),
        curve: Curve::wf_sigmoid(),
        params: Some(EffectParams::Squeezimize {
            target: Some(rect(100.0, 160.0, 0.0, 0.0)),
        }),
    };
    let state = gpu.fixture().state_mut();
    state.hold_the_default_package();
    let choice = default_package::choice(state, id, Trigger::Minimize, false, &spec);
    assert!(
        matches!(choice, TransitionChoice::Declared(_)),
        "{choice:?}"
    );
    // fx is driven past the gate here (CX5-3), so its trial is bypassed.
    state.bypass_trial_markers();
    state.fx_mut().hide(id, &choice, start);
    for ms in [40, 80] {
        let scene = gpu.present_prepared_at(after(start, ms));
        assert!(
            scene.windows.iter().any(|w| w.visual.is_some()),
            "{ms} ms: squeezed"
        );
        let image = gpu.read_output();
        let contrast = edge_contrast(&image, BAR_ROW);
        assert!(
            contrast < BLURRED,
            "{ms} ms: the edge under the bar is blurred: {contrast:#x}"
        );
        let outside = edge_contrast(&image, OUTSIDE_ROW);
        assert!(outside > SHARP, "{ms} ms: sharp outside: {outside:#x}");
    }
    finish(gpu, client);
}

/// Gives glass window `id` a clear glass (its blur alone, no tint: nothing of it is drawn in
/// the bent layer) in place of [`glass_scene`]'s tinted one.
fn clear_glass(gpu: &mut GpuFixture, id: WindowId) {
    let revision = crate::app::effects::glass_tests::tinted_glass_decoration(
        (CLIENT.0 as u32, CLIENT.1 as u32),
        6.0,
        koke_ui::Color(0),
        None,
        None,
    );
    gpu.fixture()
        .state_mut()
        .ui_paint
        .published(id, Some(UiShows::Decoration(revision)));
}

/// A clear glass draws nothing in the bent layer (it has no tint), but its blur is bent with the
/// window all the same: under its bar and under its client the edge behind it is blurred while
/// the window wobbles and while it squeezes, and sharp outside the mesh.
#[test]
fn a_clear_glass_keeps_its_blur_around_the_client_while_bent_on_the_gpu() {
    use crate::app::effects::declared::default_package;
    use crate::fx::Trigger;
    let name = "a_clear_glass_keeps_its_blur_around_the_client_while_bent_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let (client, id, rest) = glass_scene(&mut gpu, false);
    clear_glass(&mut gpu, id);
    at_rest(&mut gpu);
    let blurred = |gpu: &mut GpuFixture, what: &str| {
        let image = gpu.read_output();
        for (row, part) in [(BAR_ROW, "the bar"), (CLIENT_ROW, "the client")] {
            let contrast = edge_contrast(&image, row);
            assert!(
                contrast < BLURRED,
                "{what}: the edge under {part} is blurred: {contrast:#x} {:?} {:?}",
                image.rgba(EDGE - 1, row),
                image.rgba(EDGE, row)
            );
        }
        let outside = edge_contrast(&image, OUTSIDE_ROW);
        assert!(outside > SHARP, "{what}: sharp outside: {outside:#x}");
    };
    let start = fling_declared(&mut gpu, id, rest);
    for ms in [30, 60, 120] {
        let scene = gpu.present_prepared_at(after(start, ms));
        assert!(
            scene.windows.iter().any(|w| w.visual.is_some()),
            "{ms} ms: bent"
        );
        blurred(&mut gpu, &format!("wobbling at {ms} ms"));
    }
    finish(gpu, client);

    let mut gpu = GpuFixture::new(&format!("{name}-squeezed"));
    let (client, id, _) = glass_scene(&mut gpu, false);
    clear_glass(&mut gpu, id);
    at_rest(&mut gpu);
    let start = MonotonicClock.now();
    let spec = TransitionSpec {
        effect: EffectKind::Squeezimize,
        duration: Duration::from_millis(500),
        curve: Curve::wf_sigmoid(),
        params: Some(EffectParams::Squeezimize {
            target: Some(rect(100.0, 160.0, 0.0, 0.0)),
        }),
    };
    let state = gpu.fixture().state_mut();
    state.hold_the_default_package();
    let choice = default_package::choice(state, id, Trigger::Minimize, false, &spec);
    state.bypass_trial_markers();
    state.fx_mut().hide(id, &choice, start);
    for ms in [40, 80] {
        let scene = gpu.present_prepared_at(after(start, ms));
        assert!(
            scene.windows.iter().any(|w| w.visual.is_some()),
            "{ms} ms: squeezed"
        );
        blurred(&mut gpu, &format!("squeezing at {ms} ms"));
    }
    finish(gpu, client);
}

/// C-45 while bent: under a client whose opaque region covers it nothing is blurred (the
/// edge shows through its transparent pixels sharp, under the tint), while the glass's bar
/// still blurs.
#[test]
fn a_bent_glass_window_blurs_nothing_under_its_opaque_region_on_the_gpu() {
    let name = "a_bent_glass_window_blurs_nothing_under_its_opaque_region_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let (client, id, rest) = glass_scene(&mut gpu, true);
    assert!(gpu.present(), "the window as it is");
    gpu.read_output();
    let start = fling_declared(&mut gpu, id, rest);
    for ms in [30, 60] {
        gpu.present_prepared_at(after(start, ms));
        let image = gpu.read_output();
        let bar = edge_contrast(&image, BAR_ROW);
        assert!(bar < BLURRED, "{ms} ms: the bar blurs: {bar:#x}");
        let under = edge_contrast(&image, CLIENT_ROW);
        assert!(
            under > SHARP,
            "{ms} ms: nothing blurred under the client: {under:#x}"
        );
    }
    finish(gpu, client);
}

/// An output whose glasses fell back to the tint (its blur's images failed: the output's
/// glass rules refuse) draws a bent glass window's tint alone: the edge under it is sharp.
#[test]
fn a_bent_glass_window_on_an_output_whose_glasses_fell_back_draws_its_tint_alone_on_the_gpu() {
    let name =
        "a_bent_glass_window_on_an_output_whose_glasses_fell_back_draws_its_tint_alone_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let (client, id, rest) = glass_scene(&mut gpu, false);
    let output = gpu.fixture().output_id();
    let now = MonotonicClock.now();
    gpu.fixture()
        .state_mut()
        .effects_mut()
        .blur_allocation_failed(output, now);
    let start = fling_declared(&mut gpu, id, rest);
    gpu.present_prepared_at(after(start, 30));
    let image = gpu.read_output();
    let bar = edge_contrast(&image, BAR_ROW);
    assert!(bar > SHARP, "the tint alone: {bar:#x}");
    let [r, _, b, _] = image.rgba(80, CLIENT_ROW);
    assert!(r < 0xC8 && b > 0x30, "the tint: {r:#x} {b:#x}");
    finish(gpu, client);
}

/// The mean, over the pixels of row `y` from `xs.start` to `xs.end`, of the largest channel
/// difference from the next pixel: how much fine detail the row shows.
fn detail(image: &Image8, y: u32, xs: std::ops::Range<u32>) -> u32 {
    let n = xs.len() as u32;
    let sum: u32 = xs
        .map(|x| {
            let (a, b) = (image.rgba(x, y), image.rgba(x + 1, y));
            (0..3)
                .map(|c| u32::from(a[c].abs_diff(b[c])))
                .max()
                .unwrap_or(0)
        })
        .sum();
    sum / n
}

/// Columns of the client far from the edge behind it (over the red window, left of the tint
/// check), where the client's own fine pattern shows.
const PATTERN_COLUMNS: std::ops::Range<u32> = 64..90;

/// The blur reads what lies behind the bent window, never the window itself: a translucent
/// client whose content is a fine pattern (no opaque region: the glass lies under all of it)
/// shows that pattern as sharp while fx bends the window as at rest (the glass is drawn
/// under the bent layer; one drawn over the layer, or a blur that read the layer, would
/// smooth the pattern away), and the edge under the bar is still blurred.
#[test]
fn a_bent_glass_window_blurs_what_lies_behind_it_not_its_own_content_on_the_gpu() {
    let name = "a_bent_glass_window_blurs_what_lies_behind_it_not_its_own_content_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let pattern = ShmContents::SizedPattern {
        width: CLIENT.0,
        height: CLIENT.1,
    };
    let (client, id, rest) = glass_scene_of(&mut gpu, koke_geom::Scale120::ONE, pattern, false);
    assert!(gpu.present(), "the window as it is");
    let image = gpu.read_output();
    let at_rest = detail(&image, CLIENT_ROW, PATTERN_COLUMNS);
    assert!(at_rest > 0x20, "the pattern at rest: {at_rest:#x}");
    let start = fling_declared(&mut gpu, id, rest);
    for ms in [30, 60, 120] {
        gpu.present_prepared_at(after(start, ms));
        let image = gpu.read_output();
        let bent = detail(&image, CLIENT_ROW, PATTERN_COLUMNS);
        assert!(
            bent * 2 > at_rest,
            "{ms} ms: the client's own pattern stays sharp: {bent:#x} (at rest {at_rest:#x})"
        );
        let bar = edge_contrast(&image, BAR_ROW);
        assert!(bar < BLURRED, "{ms} ms: the bar blurs: {bar:#x}");
    }
    finish(gpu, client);
}

/// The same glass window bent on an output of fractional scale 1.25 (its masks and layer at
/// that scale, their pieces moved by whole physical px) keeps its blur under its glass and
/// its client, and outside the mesh the edge stays sharp.
#[test]
fn a_glass_window_bent_on_a_fractional_scale_output_keeps_its_blur_on_the_gpu() {
    let name = "a_glass_window_bent_on_a_fractional_scale_output_keeps_its_blur_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let scale = koke_geom::Scale120::from_wire(150).expect("scale 1.25");
    let (w, h) = (CLIENT.0 * 4 / 5, CLIENT.1 * 4 / 5);
    let sparse = ShmContents::Sparse {
        width: w,
        height: h,
        stride: w * 4,
    };
    let (client, id, rest) = glass_scene_of(&mut gpu, scale, sparse, false);
    at_rest(&mut gpu);
    let start = fling_declared(&mut gpu, id, rest);
    for ms in [30, 60, 120] {
        let scene = gpu.present_prepared_at(after(start, ms));
        assert!(
            scene.windows.iter().any(|w| w.visual.is_some()),
            "{ms} ms: bent"
        );
        let image = gpu.read_output();
        for (row, what) in [(BAR_ROW, "the bar"), (CLIENT_ROW, "the client")] {
            let contrast = edge_contrast(&image, row);
            assert!(
                contrast < BLURRED,
                "{ms} ms: the edge under {what} is blurred: {contrast:#x}"
            );
        }
        let outside = edge_contrast(&image, OUTSIDE_ROW);
        assert!(outside > SHARP, "{ms} ms: sharp outside: {outside:#x}");
    }
    finish(gpu, client);
}

/// The same glass window bent on an HDR10 output (its frames encoded with the PQ plan into
/// 10-bit host buffers): the edge under its glass and its client is blurred, well below the
/// sharp edge above the window.
#[test]
fn a_glass_window_bent_on_an_hdr_output_keeps_its_blur_on_the_gpu() {
    let name = "a_glass_window_bent_on_an_hdr_output_keeps_its_blur_on_the_gpu";
    let mut gpu = GpuFixture::ten_bit(name);
    let (client, id, rest) = glass_scene(&mut gpu, false);
    let nits = |v| koke_color::Nits::new(v).expect("a luminance");
    gpu.next_output_color(&koke_color::OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: koke_color::DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    });
    let contrast = |image: &koke_render::reference::Image10, y: u32| -> u16 {
        let (a, b) = (image.rgba(EDGE - 1, y), image.rgba(EDGE, y));
        (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
    };
    assert!(gpu.present(), "the window as it is");
    gpu.read_output_10bit();
    let start = fling_declared(&mut gpu, id, rest);
    for ms in [30, 60] {
        let scene = gpu.present_prepared_at(after(start, ms));
        assert!(
            scene.windows.iter().any(|w| w.visual.is_some()),
            "{ms} ms: bent"
        );
        let image = gpu.read_output_10bit();
        let outside = contrast(&image, OUTSIDE_ROW);
        for (row, what) in [(BAR_ROW, "the bar"), (CLIENT_ROW, "the client")] {
            let under = contrast(&image, row);
            assert!(
                under * 4 < outside,
                "{ms} ms: the edge under {what} is blurred: {under} (outside {outside})"
            );
        }
    }
    finish(gpu, client);
}

/// Output `gpu`'s frame of target `at` in which the user's shader of `look` draws the bent
/// windows' meshes (set by hand on the scene before it is prepared, where the app resolves it).
fn shaded_frame(gpu: &mut GpuFixture, at: MonoTime, look: &crate::fx::ShaderLook) -> Image8 {
    let scene = gpu.prepared_scene_with(at, |scene| {
        for visual in scene.windows.iter_mut().filter_map(|w| w.visual.as_mut()) {
            visual.shader = Some(look.clone());
        }
    });
    assert!(gpu.present_scene(&scene), "a frame committed");
    gpu.read_output()
}

/// A window bent by an effect whose user's shader draws it (a policy's `WindowMesh`) keeps the
/// blur of its glass where the shader keeps the window, and leaves none where the shader makes
/// the window clear: by the place in the window, by its values alone (nothing moves between the
/// first two frames), and by the window's own colors.
#[test]
fn a_glass_window_a_users_shader_draws_keeps_its_blur_where_it_is_kept_on_the_gpu() {
    use crate::testkit::user_shaders::{cutting, install};
    let name = "a_glass_window_a_users_shader_draws_keeps_its_blur_where_it_is_kept_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let (client, id, rest) = glass_scene(&mut gpu, false);
    install(&mut gpu);
    at_rest(&mut gpu);
    let start = fling_declared(&mut gpu, id, rest);
    let rows = [(BAR_ROW, "the bar"), (CLIENT_ROW, "the client")];

    let image = shaded_frame(&mut gpu, after(start, 60), &cutting(1.0, 1.0, 0.0));
    for (row, what) in rows {
        let contrast = edge_contrast(&image, row);
        assert!(
            contrast < BLURRED,
            "kept whole: the edge under {what} is blurred: {contrast:#x} {:?} {:?}",
            image.rgba(EDGE - 1, row),
            image.rgba(EDGE, row)
        );
    }
    let [r, _, b, _] = image.rgba(80, CLIENT_ROW);
    assert!(r < 0xC8 && b > 0x30, "the tint on top: {r:#x} {b:#x}");
    let outside = edge_contrast(&image, OUTSIDE_ROW);
    assert!(outside > SHARP, "sharp outside: {outside:#x}");

    // The window, 92 px wide, starts between its rest at 54 and 64, where it was let go: a
    // quarter of it ends between 77 and 87.
    let raw = |image: &Image8, xs: &[u32], what: &str| {
        for (row, part) in rows {
            for &x in xs {
                assert_eq!(
                    image.rgba(x, row),
                    image.rgba(x, OUTSIDE_ROW),
                    "{what}: nothing of the window or its glass at {x} under {part}"
                );
            }
        }
    };
    let image = shaded_frame(&mut gpu, after(start, 60), &cutting(0.25, 1.0, 0.0));
    raw(&image, &[EDGE - 8, EDGE - 1, EDGE, EDGE + 20], "cut");
    let [r, ..] = image.rgba(70, CLIENT_ROW);
    assert!(r < 0xC8, "the tint left of the cut: {r:#x}");

    // The glass's tint and the transparent client are all darker than that.
    let image = shaded_frame(&mut gpu, after(start, 61), &cutting(1.0, 1.0, 0.5));
    raw(&image, &[70, EDGE - 1, EDGE, EDGE + 20], "cleared by color");
    finish(gpu, client);
}

/// A user's shader may let an opaque client be seen through: what shows of the desktop there is
/// blurred as under the rest of the window (without a shader nothing is under what surely
/// covers it).
#[test]
fn a_shader_that_makes_an_opaque_client_translucent_shows_the_blur_under_it_on_the_gpu() {
    use crate::testkit::user_shaders::{cutting, install};
    let name = "a_shader_that_makes_an_opaque_client_translucent_shows_the_blur_under_it";
    let mut gpu = GpuFixture::new(name);
    let (width, height) = CLIENT;
    let white = ShmContents::White { width, height };
    let (client, id, rest) = glass_scene_of(&mut gpu, koke_geom::Scale120::ONE, white, true);
    install(&mut gpu);
    at_rest(&mut gpu);
    let start = fling_declared(&mut gpu, id, rest);
    let image = shaded_frame(&mut gpu, after(start, 60), &cutting(1.0, 0.5, 0.0));
    // Half of the edge shows through the client, and half of that is the blur's.
    let under = edge_contrast(&image, CLIENT_ROW);
    assert!(under < SHARP, "the edge under the client: {under:#x}");
    let [r, g, b, _] = image.rgba(80, CLIENT_ROW);
    assert!(
        r.min(g).min(b) > 0x80,
        "half the white client: {r:#x} {g:#x} {b:#x}"
    );
    finish(gpu, client);
}

/// A user's shader whose pipeline the frame does not find draws neither the window nor its
/// glass's mask: koke-render draws the layer on the built-in mesh in its place (J-8314), the
/// tint in it, and no blur under it.
#[test]
fn a_glass_window_whose_shader_has_no_pipeline_draws_its_tint_alone_on_the_gpu() {
    let name = "a_glass_window_whose_shader_has_no_pipeline_draws_its_tint_alone_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let (client, id, rest) = glass_scene(&mut gpu, false);
    at_rest(&mut gpu);
    let start = fling_declared(&mut gpu, id, rest);
    let look = crate::testkit::user_shaders::cutting(1.0, 1.0, 0.0);
    let image = shaded_frame(&mut gpu, after(start, 60), &look);
    for (row, what) in [(BAR_ROW, "the bar"), (CLIENT_ROW, "the client")] {
        let contrast = edge_contrast(&image, row);
        assert!(
            contrast > SHARP,
            "nothing blurs under {what}: {contrast:#x} {:?} {:?}",
            image.rgba(EDGE - 1, row),
            image.rgba(EDGE, row)
        );
    }
    let [r, _, b, _] = image.rgba(80, CLIENT_ROW);
    assert!(r < 0xC8 && b > 0x30, "the tint: {r:#x} {b:#x}");
    finish(gpu, client);
}

/// UB4-3 / F2b-b-3 / J-11567 (W8's M1): a bent window's layer draws its surfaces where they are
/// counted and where its glass's mask leaves them out (made at the tree's origin, moved by
/// whole px). At 1.5 a clear glass window over the red and the blue halves has an opaque white
/// subsurface at logical x = -3 (-4.5 px: Smithay rounds it to -5 from the tree's origin, to
/// -4 from a corner 5 px or more left of it), the tree's origin placed at x = 104 so that the
/// subsurface's columns are [99, 102) beside the halves' edge; bent on an identity squeeze
/// (t = 0, the mesh the frame), column 99 is the white subsurface and column 102 the blurred
/// edge (neither white nor the raw blue). Expected red before W8 (not seen: no GPU run): the
/// layer had the subsurface at [100, 103) and the mask's hole at [99, 102), so column 99 showed
/// the raw background and column 102 the white subsurface. If the bent layer or its mask is
/// missing, or the tree's origin is not at 104, read the premise first.
#[test]
fn a_bent_windows_subsurface_at_a_negative_half_pixel_lies_in_its_glass_hole_on_the_gpu() {
    use crate::elements::scene::SceneSnapshot;
    use crate::fx::{Squeeze, VisualState};

    let name =
        "a_bent_windows_subsurface_at_a_negative_half_pixel_lies_in_its_glass_hole_on_the_gpu";
    let mut gpu = GpuFixture::new(name);
    let scale = koke_geom::Scale120::from_wire(180).expect("1.5");
    let k = scale.as_f64();
    // The red and the blue halves (as `glass_scene_of` lays them), and the clear glass window.
    gpu.set_output(OUTPUT.0, OUTPUT.1, scale);
    let mut client = gpu.fixture().connect().expect("a client");
    let half = (
        (f64::from(HALF.0) / k) as i32,
        (f64::from(HALF.1) / k) as i32,
    );
    let white = ShmContents::White {
        width: half.0,
        height: half.1,
    };
    map(
        &mut gpu,
        &mut client,
        white,
        Some([0x20, 0x20, 0xE0, 0xFF]),
        (0.0, 0.0),
        false,
    );
    let blue = Some([0xE0, 0x60, 0x10, 0xFF]);
    map(
        &mut gpu,
        &mut client,
        white,
        blue,
        (f64::from(EDGE) / k, 0.0),
        false,
    );
    let sparse = ShmContents::Sparse {
        width: 53,
        height: 40,
        stride: 53 * 4,
    };
    let (toplevel, id) = map(&mut gpu, &mut client, sparse, None, (0.0, 0.0), true);
    let state = gpu.fixture().state_mut();
    state.ui_paint.published(
        id,
        Some(UiShows::Decoration(
            crate::app::effects::glass_tests::tinted_glass_decoration(
                (53, 40),
                6.0,
                koke_ui::Color(0),
                None,
                None,
            ),
        )),
    );
    let size = state.windows().rect(id).expect("a frame").size();
    let rest = rect(REST.0 / k, REST.1 / k, size.w(), size.h());
    state.apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    // The client's own box: without it the window's geometry grows with the subsurface, and the
    // place below, of the size it had, is a resize that waits for the client.
    client
        .set_window_geometry(toplevel, [0, 0, 53, 40])
        .expect("a geometry");
    let sub = client
        .create_subsurface(toplevel, (-3, 10))
        .expect("a subsurface");
    client
        .set_opaque_region(sub, [0, 0, 2, 6], &[])
        .expect("its opaque region");
    client
        .attach_subsurface_shm(
            sub,
            ShmContents::White {
                width: 2,
                height: 6,
            },
        )
        .expect("its buffer");
    client.commit(toplevel).expect("a commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");

    let output = gpu.fixture().output_id();
    let tree = |gpu: &mut GpuFixture| {
        let out = gpu
            .fixture()
            .state()
            .output_frame(output)
            .expect("the output");
        let scene = gpu
            .fixture()
            .state_mut()
            .scene_at(output, MonotonicClock.now());
        let w = scene.windows.iter().find(|w| w.decoration.is_some());
        w.and_then(|w| w.tree_origin(&out).ok())
            .expect("the glass window's tree")
    };
    // Its tree's origin moved to x = 104 (the frame by the px it lacks, over the scale).
    let shift = f64::from(104 - tree(&mut gpu).x) / k;
    let rest = rect(rest.left() + shift, rest.top(), rest.width(), rest.height());
    let state = gpu.fixture().state_mut();
    state.apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    let loc = tree(&mut gpu);
    assert_eq!(loc.x, 104, "the premise: the tree's origin at x = 104");

    let target = MonotonicClock.now();
    let bend = |scene: &mut SceneSnapshot| {
        for w in scene.windows.iter_mut().filter(|w| w.decoration.is_some()) {
            w.visual = Some(VisualState {
                squeeze: Some(Squeeze {
                    into: rect(0.0, 0.0, 8.0, 8.0),
                    t: 0.0,
                }),
                ..VisualState::identity(rest)
            });
        }
    };
    let scene = gpu.prepared_scene_with(target, bend);
    let ui = (scene.windows.iter())
        .find_map(|w| w.decoration.as_ref().map(|d| &d.ui))
        .expect("the glass window's decoration");
    assert!(
        ui.bent.is_some() && !ui.bent_glasses.is_empty(),
        "the premise: its bent layer and its glass's mask"
    );
    assert!(gpu.present_scene(&scene), "a frame");
    let image = gpu.read_output();
    let raw_blue_red = 0x10u8;
    for y in (loc.y + 16)..(loc.y + 23) {
        let y = u32::try_from(y).expect("on the output");
        let surface = image.rgba(99, y);
        assert!(
            surface[..3].iter().all(|&c| c >= 0xF0),
            "row {y}: column 99 is the white subsurface: {surface:?}"
        );
        let beside = image.rgba(102, y);
        assert!(
            beside[..3].iter().any(|&c| c < 0xC0) && beside[0] >= raw_blue_red + 0x10,
            "row {y}: column 102 is the blurred edge, not the subsurface nor the raw blue: \
             {beside:?}"
        );
    }
    finish(gpu, client);
}

/// A UI draw of the GPU's textures that makes glasses for `0`'s frame (as the output's frame
/// preparation does), and no text or image.
struct GlassDraw(crate::elements::ui::aero::AeroFrame);

impl crate::elements::ui::UiDraw<crate::vk_smithay::texture::VkTexture> for GlassDraw {
    fn shape_color(
        &self,
        color: koke_ui::Color,
        opacity: f32,
        _tint: koke_ui::Color,
    ) -> smithay::backend::renderer::Color32F {
        let [r, g, b, a] = color.rgba().map(|c| f32::from(c) / 255.0);
        let a = a * opacity;
        smithay::backend::renderer::Color32F::new(r * a, g * a, b * a, a)
    }

    fn texture_tint(&self, opacity: f32, _tint: koke_ui::Color) -> [f32; 4] {
        [opacity; 4]
    }

    fn text(
        &mut self,
        _run: &crate::elements::ui::UiTextRun<'_>,
    ) -> Option<crate::elements::ui::UiTextBands<crate::vk_smithay::texture::VkTexture>> {
        None
    }

    fn image(
        &mut self,
        _key: &[u8],
    ) -> Option<crate::elements::ui::UiImage<crate::vk_smithay::texture::VkTexture>> {
        None
    }

    fn aero(&mut self) -> Option<&mut crate::elements::ui::aero::AeroFrame> {
        Some(&mut self.0)
    }
}

/// F2b-b-5 (W8's M9): `WindowLayers::attach_bent` masks only the glasses its mesh blurs anew
/// (`mesh_glasses`): a bent window whose decoration has two glasses (its frame's and its
/// bar's, made by an output's frame as its preparation makes them), the second past the
/// output's blur area (kept only), gets one bent glass, the first's (its blur). Expected red
/// with the mask loop over every glass (not seen: no GPU run): two. The L0
/// `a_glass_past_the_area_makes_no_bent_glass` stays the CPU guard of `mesh_glasses`.
#[test]
fn a_bent_windows_glass_past_the_area_gets_no_mask_on_the_gpu() {
    use std::any::Any;
    use std::rc::Rc;

    use crate::app::window_layers::WindowLayers;
    use crate::elements::scene::{SceneDecoration, SceneUi};
    use crate::elements::ui::aero::{AeroFrame, ClientCover, GlassDrawn, MaskReach};
    use crate::elements::ui::{UiElementIds, UiOps, UiPiece, UiPlace, scene_pieces};
    use crate::fx::{Squeeze, VisualState};
    use crate::vk_smithay::texture::VkTexture;

    let mut gpu = GpuFixture::new("a_bent_windows_glass_past_the_area_gets_no_mask_on_the_gpu");
    let (client, id, rest) = glass_scene(&mut gpu, false);
    let glass = koke_ui::Style {
        backdrop: Some(koke_ui::Backdrop {
            blur_radius: 6.0,
            saturation: None,
            tint: koke_ui::Color(0xFFFF_FF40),
            under_client: None,
        }),
        ..koke_ui::Style::default()
    };
    let revision = super::testing::framed_looking(
        (CLIENT.0 as u32, CLIENT.1 as u32),
        glass.clone(),
        Some(glass),
    );
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    frame.window(id, ClientCover::none());
    let anywhere = MaskReach::Anywhere(smithay::utils::Rectangle::from_size(OUTPUT.into()));
    frame.draws(id, GlassDrawn::Masked(anywhere));
    let mut draw = GlassDraw(frame);
    let place = UiPlace {
        window: id,
        origin: koke_geom::Point::new(rest.left(), rest.top()),
        scale: koke_geom::Scale120::ONE,
    };
    let mut pieces: Vec<UiPiece<VkTexture>> = scene_pieces(
        revision.scene(),
        &place,
        &mut draw,
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    );
    let mut glasses = pieces.iter_mut().filter_map(|piece| match piece {
        UiPiece::Glass(glass) => Some(glass),
        _ => None,
    });
    let first = (glasses.next())
        .and_then(|glass| glass.blur())
        .expect("the first glass's blur");
    glasses.next().expect("the second glass").keep_only(true);

    let output = gpu.fixture().output_id();
    let out = gpu
        .fixture()
        .state()
        .output_frame(output)
        .expect("the output");
    let window = (gpu.fixture().state().windows().get(id))
        .expect("the glass window")
        .window()
        .clone();
    let mut scene = gpu
        .fixture()
        .state_mut()
        .scene_at(output, MonotonicClock.now());
    let w = (scene.windows.iter_mut())
        .find(|w| w.window == window)
        .expect("the glass window in the scene");
    w.decoration = Some(SceneDecoration {
        ui: SceneUi {
            pieces: Some(Rc::new(pieces) as Rc<dyn Any>),
            ..SceneUi::of(id)
        },
    });
    w.visual = Some(VisualState {
        squeeze: Some(Squeeze {
            into: rect(0.0, 0.0, 8.0, 8.0),
            t: 0.25,
        }),
        ..VisualState::identity(rest)
    });
    let mut layers = WindowLayers::default();
    layers.attach_bent(&mut gpu.renderer().borrow_mut(), &mut scene, &out);
    let ui = (scene.windows.iter())
        .find(|w| w.window == window)
        .and_then(|w| w.decoration.as_ref())
        .map(|d| &d.ui)
        .expect("its decoration");
    assert!(ui.bent.is_some(), "the premise: its bent layer");
    let blurs: Vec<_> = ui.bent_glasses.iter().map(|g| g.blur).collect();
    assert_eq!(blurs, [first], "the first glass's mask alone");
    drop(layers);
    finish(gpu, client);
}
