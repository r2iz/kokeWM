// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (feature `gpu-tests`; run through `scripts/check-gpu.sh`): the sky behind the built-in
//! cube and behind the default package's, from the PNG file the configuration names to the
//! output's pixels, against the CPU reference and against directions reckoned by hand.

use std::time::Duration;

use koke_geom::Scale120;
use koke_policy::contract::OverviewOpener;
use koke_render::reference::{Image8, Tolerance};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::allocator::Fourcc as DrmFourcc;

use super::image::read;
use crate::app::clock::MonotonicClock;
use crate::app::gpu_tests::assert_matches;
use crate::app::overview::parity::cube_gpu_tests::{
    cube_groups, declare_defaults, end_and_let_go, forget_defaults, reference_under, turn_cube,
};
use crate::config::{Config, Deform, SkydomeConfig};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::vk_smithay::testing;

/// The output's size, and its scale-1 middle.
const OUTPUT: (i32, i32) = (320, 240);
/// The image's size: a whole turn across, a half turn down, and more than one band.
const IMAGE: (u32, u32) = (2304, 1152);
/// The image's blue, throughout.
const BLUE: u8 = 90;

/// An image of `size`, twice as wide as high: its red tells the turn (its middle straight
/// ahead), its green the height, its blue is `blue` throughout.
pub(in crate::app) fn write_image(path: &std::path::Path, size: (u32, u32), blue: u8) {
    let of = move |at: u32, side: u32| (at * 256 / side) as u8;
    let pixels: Vec<u8> = (0..size.1)
        .flat_map(|y| (0..size.0).flat_map(move |x| [of(x, size.0), of(y, size.1), blue]))
        .collect();
    let file = std::fs::File::create(path).expect("a file");
    let mut encoder = png::Encoder::new(file, size.0, size.1);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().expect("a header");
    writer.write_image_data(&pixels).expect("pixels");
    writer.finish().expect("a PNG");
}

/// The red and the green that output pixel `(x, y)` shows of the sky of a cube turned right
/// by `spin` (its far side, and the sky with it, to the left), level: seen from an eye whose
/// vertical field of view is 45°.
fn seen(spin: f64, x: u32, y: u32) -> [f64; 2] {
    let (across, down) = (
        f64::from(x) + 0.5 - f64::from(OUTPUT.0) / 2.0,
        f64::from(y) + 0.5 - f64::from(OUTPUT.1) / 2.0,
    );
    let eye = f64::from(OUTPUT.1) / 2.0 / 22.5f64.to_radians().tan();
    let turn = (across.atan2(eye) + spin).to_degrees();
    let height = (down / (across * across + eye * eye).sqrt())
        .atan()
        .to_degrees();
    [turn / 360.0, height / 180.0].map(|part| (part + 0.5) * 256.0 - 0.5)
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// Loops and frames as the session has them, from `target` on, until the sky is wholly in; the
/// target of that frame.
pub(in crate::app::overview) fn until_in(gpu: &mut GpuFixture, target: MonoTime) -> MonoTime {
    let output = gpu.fixture().output_id();
    let vk = gpu.renderer();
    let give_up = after(MonotonicClock.now(), 30_000);
    let mut target = target;
    loop {
        assert!(MonotonicClock.now() < give_up, "no sky");
        target = after(target, 1);
        gpu.fixture().state_mut().run_sky(&mut *vk.borrow_mut());
        // The display paces a session's frames.
        gpu.settle();
        gpu.release_host_buffers();
        gpu.present_at(target);
        let state = gpu.fixture().state_mut();
        let scene = state.scene_at(output, target);
        let asks = state.sky_needs_frame(output);
        if scene.sky.is_some_and(|sky| sky.look.alpha >= 1.0) {
            assert!(!asks, "it moves no more");
            return target;
        }
        let comes = state.census.snapshot().count(super::SKY_TEXTURES) > 0;
        assert_eq!(
            asks, comes,
            "the cube is still: the sky asks for its frames"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn background(image: &Image8) -> [u8; 4] {
    image.rgba(1, 1)
}

/// `drawn`, but as `expected` along the edges between the black faces and the sky (whose blue
/// is [`BLUE`] throughout).
fn edges_aside(expected: &Image8, drawn: &Image8) -> Image8 {
    let (width, height) = (expected.width, expected.height);
    let faces = |x: u32, y: u32| expected.rgba(x, y)[2] < BLUE / 2;
    Image8::from_fn(width, height, expected.format, |x, y| {
        let of_faces = (x.saturating_sub(1)..width.min(x + 2))
            .flat_map(|i| (y.saturating_sub(1)..height.min(y + 2)).map(move |j| (i, j)))
            .map(|(i, j)| faces(i, j));
        let edge = of_faces.clone().any(|face| face) && of_faces.clone().any(|face| !face);
        if edge { expected } else { drawn }.rgba(x, y)
    })
}

/// The sky of the cube open now, turned right by `spin`: the plain background first, then
/// the image where the directions put it. The faces' edges are within `edges` of the
/// reference, all else as a filtered draw is. All of it goes through an output's LUT once.
fn check_sky(gpu: &mut GpuFixture, what: &str, spin: f64, sky: &Image8, edges: u8) {
    let target = after(MonotonicClock.now(), 400);
    assert!(gpu.present_at(target), "{what}: the plain cube");
    assert_eq!(background(&gpu.read_output()), [26, 26, 26, 255], "{what}");

    let target = until_in(gpu, target);
    let drawn = gpu.read_output();
    let path = gpu.env().artifact_dir().join(format!("{what}.ppm"));
    koke_render::reference::write_ppm(&path, &drawn).expect("the picture");
    let expected = reference_under(gpu, target, Some(sky));
    let whole = Tolerance::Filtered {
        max: edges,
        mean: 0.25,
    };
    assert_matches(gpu, what, &expected, &drawn, whole);
    let aside = edges_aside(&expected, &drawn);
    assert_matches(gpu, what, &expected, &aside, Tolerance::FILTERED);
    let (right, bottom) = (OUTPUT.0 as u32 - 2, OUTPUT.1 as u32 - 2);
    for (x, y) in [(1, 1), (right, 1), (1, bottom), (right, bottom), (160, 1)] {
        let [red, green, blue, _] = drawn.rgba(x, y);
        let [turn, height] = seen(spin, x, y);
        assert!(
            (f64::from(red) - turn).abs() < 1.5
                && (f64::from(green) - height).abs() < 1.5
                && blue.abs_diff(BLUE) <= 1,
            "{what} at ({x}, {y}): {:?} for [{turn}, {height}]",
            drawn.rgba(x, y)
        );
    }
    let scene = gpu.prepared_scene_at(target);
    assert!(scene.sky.is_some(), "{what}");
    gpu.assert_corrected_once(&scene, &format!("{what}-corrected"));
}

/// Behind the built-in cube and the default package's, turned 30° to the right, the sky is
/// where the directions put it, behind bent faces as well; a lost device takes it, and the next
/// cube has it again. A file that is gone, or none configured, leaves the plain background.
#[test]
fn the_sky_behind_both_cubes_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_sky_behind_both_cubes_on_the_gpu");
    gpu.set_output(OUTPUT.0, OUTPUT.1, Scale120::ONE);
    cube_groups(&mut gpu, &[]);
    let dir = tempfile::tempdir().expect("a directory");
    let skydome = SkydomeConfig {
        texture: dir.path().join("sky.png"),
        mirror: false,
    };
    write_image(&skydome.texture, IMAGE, BLUE);
    let sky = read(&skydome).expect("the image");
    let sky = testing::image(sky.width, sky.height, DrmFourcc::Abgr8888, |x, y| {
        let at = (y * sky.width + x) as usize * 4;
        [0, 1, 2, 3].map(|c| sky.pixels[at + c])
    });
    let mut config = Config::default();
    config.effects.skydome = Some(skydome.clone());
    gpu.fixture().state_mut().use_config(config.clone());

    let spin = 30f64.to_radians();
    let turn = |gpu: &mut GpuFixture| turn_cube(gpu, (160.0, 120.0), spin / 0.02);
    turn(&mut gpu);
    check_sky(&mut gpu, "sky-built-in", spin, &sky, 2);
    end_and_let_go(&mut gpu);

    // As after a loss, whose device's textures no renderer holds.
    gpu.fixture().state_mut().effects_device_lost();
    declare_defaults(&mut gpu, |e| matches!(e.kind, OverviewOpener::Pointer(_)));
    turn(&mut gpu);
    check_sky(&mut gpu, "sky-declared", spin, &sky, 2);
    end_and_let_go(&mut gpu);

    config.effects.cube.deform = Deform::Cylinder;
    gpu.fixture().state_mut().use_config(config);
    gpu.fixture().state_mut().effects_device_lost();
    turn(&mut gpu);
    // The outline is nearly edge-on: there the GPU's differences between pixels and the
    // reference's derivatives smooth it a little differently.
    check_sky(&mut gpu, "sky-round-a-cylinder", spin, &sky, 4);
    end_and_let_go(&mut gpu);

    std::fs::remove_file(&skydome.texture).expect("the file");
    gpu.fixture().state_mut().effects_device_lost();
    turn(&mut gpu);
    let target = after(MonotonicClock.now(), 400);
    let vk = gpu.renderer();
    for i in 0..20 {
        gpu.fixture().state_mut().run_sky(&mut *vk.borrow_mut());
        gpu.release_host_buffers();
        gpu.present_at(after(target, i));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(background(&gpu.read_output()), [26, 26, 26, 255]);
    end_and_let_go(&mut gpu);

    forget_defaults(&mut gpu);
    drop(vk);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
