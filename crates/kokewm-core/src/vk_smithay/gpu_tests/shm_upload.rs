// SPDX-License-Identifier: GPL-3.0-or-later
//! The shm upload (m3-plan Z4): what a client's pool holds reaches its texture in every
//! format clients get and for every shape of damage, straight through reused staging
//! memory; a renderer on a new device uploads into its own texture and staging memory; and
//! what an upload costs at 4K.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use koke_gpu::census_keys::{BUFFER_STAGING, BUFFER_STAGING_IDLE, IMAGE_SHM};
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_gpu::{DeviceEpoch, DeviceOptions, GpuDevice, Validation};
use koke_resource::census::{Census, CensusKey};
use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::{Bind, Color32F, Frame, ImportMemWl, Renderer, Texture as _};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer, Rectangle, Transform};
use smithay::wayland::compositor::with_states;
use wayland_client::protocol::wl_shm;

use super::{
    buffer, committed_buffer, linear_dmabuf, phys, renderer, scene, scene_of, toplevel_surface,
};
use crate::output::OutputViewSource;
use crate::testkit::client::{
    ClientToplevel, PATTERN_OFFSET, PATTERN_STRIDE, ShmContents, TestClient, pattern_byte,
};
use crate::testkit::fixture::Fixture;
use crate::vk_smithay::testing::read_back;
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{ModifierPolicy, OutputScene, VkRenderer};

/// The size of the test client's patterned buffers.
const SIZE: (i32, i32) = (64, 48);

/// A rectangle of a buffer.
type Area = Rectangle<i32, Buffer>;

/// A rectangle of the buffer: x, y, width, height.
fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// (count, bytes) of `key` in `census`.
fn counted(census: &Census, key: CensusKey) -> (u64, u64) {
    let snapshot = census.snapshot();
    (snapshot.count(key), snapshot.bytes(key))
}

/// A client with a toplevel that shows a patterned 64x48 buffer of `contents`, its
/// surface and the buffer.
struct PatternWindow {
    fixture: Fixture,
    client: TestClient,
    toplevel: ClientToplevel,
    surface: WlSurface,
    wl_buffer: smithay::backend::renderer::utils::Buffer,
}

impl PatternWindow {
    fn new(contents: ShmContents) -> Self {
        let mut fixture = Fixture::new().expect("the headless compositor");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, contents, |_, _| Ok(()))
            .expect("a toplevel with a patterned shm buffer");
        let surface = toplevel_surface(&fixture);
        let wl_buffer = committed_buffer(&surface);
        Self {
            fixture,
            client,
            toplevel,
            surface,
            wl_buffer,
        }
    }

    /// The client inverts every byte of its pool and commits the buffer again.
    fn invert(&mut self) {
        self.client
            .rewrite(self.toplevel, [0, 0, SIZE.0, SIZE.1])
            .expect("the pool is rewritten");
        self.fixture
            .roundtrip(&mut self.client)
            .expect("the commit is processed");
    }

    /// Imports the buffer into `vk`'s surface texture with `damage`.
    fn import(
        &self,
        vk: &mut VkRenderer,
        output: &mut OutputScene,
        damage: &[Rectangle<i32, Buffer>],
    ) -> VkTexture {
        with_states(&self.surface, |states| {
            vk.view(output)
                .import_shm_buffer(&self.wl_buffer, Some(states), damage)
                .expect("the shm import")
        })
    }
}

/// The blue, green and red bytes of the pool of a [`ShmContents::Pattern`] buffer at pixel
/// (x, y), inverted `generation` times.
fn pool_bgr(x: usize, y: usize, generation: u8) -> [u8; 3] {
    let at = PATTERN_OFFSET as usize + y * PATTERN_STRIDE as usize + x * 4;
    [0, 1, 2].map(|i| {
        let b = pattern_byte(at + i);
        if generation.is_multiple_of(2) { b } else { !b }
    })
}

/// Draws `texture` 1:1 over transparent black into a 64x48 XRGB8888 target and reads the
/// blue, green and red bytes back: with nothing under it, a premultiplied texture's color
/// bytes land unchanged (alpha only weighs what lies under it).
fn drawn_bgr(
    env: &GpuTestEnv,
    second: &SecondDevice,
    vk: &mut VkRenderer,
    texture: &VkTexture,
) -> Vec<[u8; 3]> {
    vk.flush_uploads().expect("the uploads are submitted");
    let (w, h) = SIZE;
    let mut output = scene_of(vk, w, h);
    let bo = buffer(env, w as u32, h as u32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&bo, w, h, DrmFourcc::Xrgb8888);
    {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = view
            .render(&mut fb, (w, h).into(), Transform::Normal)
            .expect("a frame");
        let whole = phys(0, 0, w, h);
        frame
            .clear(Color32F::new(0.0, 0.0, 0.0, 0.0), &[whole])
            .expect("clear");
        frame
            .render_texture_from_to(
                texture,
                Rectangle::from_size((f64::from(w), f64::from(h)).into()),
                whole,
                &[whole],
                &[],
                Transform::Normal,
                1.0,
            )
            .expect("draw the texture");
        frame.finish().expect("a frame").wait().expect("done");
    }
    read_back(second, &target)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[b, g, r, _]| [*b, *g, *r])
        .collect()
}

/// For each format the compositor offers clients (ARGB8888 and XRGB8888), a surface's
/// texture shows what the pool holds through a sequence of commits whose damage takes
/// every shape the upload handles: none (all of it), one rectangle, overlapping ones (whose
/// union is staged once, within the buffer's size: B1-02), a column one pixel wide and the
/// last row, damage partly and wholly past the buffer, and more pieces than one copy takes
/// (their bounding rectangle). The client inverts its whole pool before each commit, so a
/// pixel outside the damage that was uploaded anyway would show.
#[test]
fn client_pixels_reach_the_texture_for_every_format_and_damage() {
    let mut env = GpuTestEnv::new("client_pixels_reach_the_texture_for_every_format_and_damage");
    let second = env.second_device();
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    let many: Vec<_> = (0..17).map(|i| area(i * 3, i % 5, 1, 1)).collect();
    // What the commit is, its damage, and the pixels the upload takes from the pool.
    type Step = (&'static str, Vec<Area>, Vec<Area>);
    let steps: Vec<Step> = vec![
        ("no damage", vec![], vec![area(0, 0, 64, 48)]),
        (
            "one rectangle",
            vec![area(2, 3, 4, 5)],
            vec![area(2, 3, 4, 5)],
        ),
        (
            "overlapping",
            vec![area(0, 0, 20, 10), area(10, 5, 20, 10)],
            vec![area(0, 0, 20, 10), area(10, 5, 20, 10)],
        ),
        (
            "a column and the last row",
            vec![area(63, 0, 1, 48), area(0, 47, 64, 1)],
            vec![area(63, 0, 1, 48), area(0, 47, 64, 1)],
        ),
        (
            "partly and wholly past the buffer",
            vec![area(60, 40, 10, 10), area(100, 100, 5, 5)],
            vec![area(60, 40, 4, 8)],
        ),
        (
            "more pieces than a copy takes",
            many,
            vec![area(0, 0, 49, 5)],
        ),
        ("only past the buffer", vec![area(70, 0, 5, 5)], vec![]),
    ];
    for format in [wl_shm::Format::Argb8888, wl_shm::Format::Xrgb8888] {
        let mut window = PatternWindow::new(ShmContents::PatternIn(format));
        let mut vk = renderer(&env);
        let mut output = scene(&mut vk);
        let texture = window.import(&mut vk, &mut output, &[area(0, 0, 64, 48)]);
        let mut generations = vec![0u8; w * h];
        let mut failures = Vec::new();
        for (generation, (what, damage, updated)) in steps.iter().enumerate() {
            let generation = generation as u8 + 1;
            window.invert();
            env.settle();
            let again = window.import(&mut vk, &mut output, damage);
            assert!(
                (again.width(), again.height()) == (64, 48),
                "{format:?} {what}: the surface's texture"
            );
            if *what == "overlapping" {
                let (count, bytes) = counted(env.census(), BUFFER_STAGING);
                assert_eq!(count, 1, "{format:?} {what}");
                assert!(
                    (350 * 4..=64 * 48 * 4).contains(&bytes),
                    "{format:?} {what}: the union once, within the buffer: {bytes}"
                );
            }
            for r in updated {
                for y in r.loc.y..r.loc.y + r.size.h {
                    for x in r.loc.x..r.loc.x + r.size.w {
                        generations[y as usize * w + x as usize] = generation;
                    }
                }
            }
            let shown = drawn_bgr(&env, &second, &mut vk, &texture);
            let expected: Vec<[u8; 3]> = (0..w * h)
                .map(|i| pool_bgr(i % w, i / w, generations[i]))
                .collect();
            if let Some(i) = (0..w * h).find(|&i| shown[i] != expected[i]) {
                failures.push(format!(
                    "{format:?} {what}: pixel ({}, {}) shows {:?}, the pool holds {:?}",
                    i % w,
                    i / w,
                    shown[i],
                    expected[i]
                ));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
        drop((texture, output, vk, window));
    }
    drop(second);
    env.finish();
}

/// B2-01: a buffer one pixel wide, 16384 tall, in rows of 131068 bytes (a sparse pool of
/// almost 2 GiB) stages its pixels alone: 16384 x 4 bytes, not its stride's.
#[test]
fn a_narrow_buffer_of_a_huge_stride_stages_its_pixels_only() {
    let mut env = GpuTestEnv::new("a_narrow_buffer_of_a_huge_stride_stages_its_pixels_only");
    let mut vk = renderer(&env);
    assert!(
        vk.gpu().max_texture_size().1 >= 16384,
        "the device's textures are 16384 tall"
    );
    let window = PatternWindow::new(ShmContents::Sparse {
        width: 1,
        height: 16384,
        stride: 131_068,
    });
    let mut output = scene(&mut vk);
    let texture = vk
        .view(&mut output)
        .import_shm_buffer(&window.wl_buffer, None, &[])
        .expect("the narrow buffer's texture");
    let (count, bytes) = counted(env.census(), BUFFER_STAGING);
    assert_eq!(count, 1);
    assert!(
        (16384 * 4..2 * 16384 * 4).contains(&bytes),
        "the pixels, not the stride: {bytes}"
    );
    vk.flush_uploads().expect("the upload is submitted");
    env.settle();
    drop((texture, output, vk, window));
    env.finish();
}

/// Commits of a surface reuse one staging buffer: each upload takes the idle buffer that
/// the one before left once it completed.
#[test]
fn commits_reuse_the_staging_memory_of_completed_uploads() {
    let mut env = GpuTestEnv::new("commits_reuse_the_staging_memory_of_completed_uploads");
    let mut window = PatternWindow::new(ShmContents::Pattern);
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let whole = [area(0, 0, 64, 48)];
    let texture = window.import(&mut vk, &mut output, &whole);
    vk.flush_uploads().expect("the upload is submitted");
    env.settle();
    let idle = counted(env.census(), BUFFER_STAGING_IDLE);
    assert_eq!(idle.0, 1, "the first upload's buffer, idle");
    for commit in 0..10 {
        window.invert();
        let again = window.import(&mut vk, &mut output, &whole);
        assert_eq!(
            (
                counted(env.census(), BUFFER_STAGING),
                counted(env.census(), BUFFER_STAGING_IDLE)
            ),
            (idle, (0, 0)),
            "commit {commit} takes the idle buffer"
        );
        vk.flush_uploads().expect("the upload is submitted");
        env.settle();
        assert_eq!(
            counted(env.census(), BUFFER_STAGING_IDLE),
            idle,
            "commit {commit} leaves it idle again"
        );
        drop(again);
    }
    drop((texture, output, vk, window));
    env.finish();
}

/// A device of its own on the test device's node, counted in `census`, whose validation
/// messages go to the test device's diagnostics (so `GpuTestEnv::finish` checks them).
fn own_device(env: &GpuTestEnv, census: &Census, epoch: DeviceEpoch) -> GpuDevice {
    GpuDevice::open_with_diagnostics(
        DeviceOptions {
            node: env.device().info().render_node,
            census: census.clone(),
            validation: Validation::CoreAndSync,
            max_in_flight: NonZeroU32::new(4).expect("4"),
            epoch,
            timeline_from: GpuPoint::ZERO,
        },
        Arc::clone(&env.device().diagnostics()),
    )
    .expect("a device of the test's own")
}

/// The rebuild case: the renderer on the device that replaces the old one uploads the
/// surface's buffer into a texture and staging memory of its own (none of the old
/// device's, whose idle staging buffer stays with it), and shows the pool's pixels.
#[test]
fn a_renderer_on_a_new_device_uploads_into_its_own_texture_and_staging() {
    let env =
        GpuTestEnv::new("a_renderer_on_a_new_device_uploads_into_its_own_texture_and_staging");
    let second = env.second_device();
    let (old_census, new_census) = (Census::default(), Census::default());
    let old_device = own_device(&env, &old_census, DeviceEpoch::FIRST);
    let new_device = own_device(&env, &new_census, DeviceEpoch::FIRST.next());
    let mut window = PatternWindow::new(ShmContents::Pattern);
    let whole = [area(0, 0, 64, 48)];

    let render = koke_render::Renderer::new(&old_device).expect("koke-render on the old device");
    let policy = if env
        .device()
        .formats()
        .render_modifiers(koke_gpu::Fourcc::XRGB8888)
        .iter()
        .any(|m| m.modifier == koke_gpu::Modifier::LINEAR)
    {
        ModifierPolicy::Linear
    } else {
        ModifierPolicy::Tiled
    };
    let mut old = VkRenderer::new(render, policy);
    let mut old_output = scene(&mut old);
    let old_texture = window.import(&mut old, &mut old_output, &whole);
    // Submitted, its staging buffer goes idle (reused once the upload completes).
    old.flush_uploads().expect("the upload is submitted");
    let old_idle = counted(&old_census, BUFFER_STAGING_IDLE);
    assert_eq!(old_idle.0, 1, "the old device's idle staging buffer");

    window.invert();
    let render = koke_render::Renderer::new(&new_device).expect("koke-render on the new device");
    let mut new = VkRenderer::new(render, policy);
    let mut new_output = scene(&mut new);
    let new_texture = window.import(&mut new, &mut new_output, &[area(2, 3, 4, 5)]);
    assert_eq!(
        counted(&new_census, IMAGE_SHM).0,
        1,
        "a texture of the new device's own, not the old surface texture"
    );
    assert_eq!(
        counted(&new_census, BUFFER_STAGING).0,
        1,
        "new staging memory"
    );
    assert_eq!(
        counted(&old_census, BUFFER_STAGING_IDLE),
        old_idle,
        "the old device's buffer stays with it"
    );
    let shown = drawn_bgr(&env, &second, &mut new, &new_texture);
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    let expected: Vec<[u8; 3]> = (0..w * h).map(|i| pool_bgr(i % w, i / w, 1)).collect();
    assert!(shown == expected, "the whole inverted pool, uploaded anew");

    drop((old_texture, old_output, old));
    drop((new_texture, new_output, new, window, second));
    assert!(old_device.destroy().is_ok(), "nothing holds the old device");
    assert!(new_device.destroy().is_ok(), "nothing holds the new device");
    env.finish();
}

/// The median and the slowest of some timings, in milliseconds.
fn spread(times: &mut [Duration]) -> String {
    times.sort_unstable();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    format!(
        "median {:.3} ms, max {:.3} ms (of {})",
        ms(times[times.len() / 2]),
        ms(times[times.len() - 1]),
        times.len()
    )
}

/// The 4K upload of a client's whole shm buffer (3840x2160 ARGB8888, 33.2 MB; DP-2 at
/// scale 1), into the surface's persistent texture as each commit does: the import's CPU
/// time (the pool's copy and the staging), and the time until the GPU completed the copy
/// into the texture (the import, its submission and the wait). Also a damage of the bottom
/// quarter. Each upload completes and the device is maintained before the next one, as the
/// compositor retires a frame's garbage. Prints the numbers.
#[test]
#[ignore = "a timing measurement without validation (m3-plan Z4): run alone with \
            --run-ignored only"]
#[allow(
    clippy::disallowed_methods,
    reason = "the measurement needs wall time; there is no Clock to inject"
)]
fn measure_shm_upload_4k() {
    const UPLOADS: usize = 40;
    const SIZE: (i32, i32) = (3840, 2160);
    let mut env = GpuTestEnv::for_timing("measure_shm_upload_4k");
    let mut fixture = Fixture::new().expect("the headless compositor");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel_with(
            &mut client,
            ShmContents::SizedPattern {
                width: SIZE.0,
                height: SIZE.1,
            },
            |_, _| Ok(()),
        )
        .expect("a toplevel with a 4K shm buffer");
    let surface = toplevel_surface(&fixture);
    let wl_buffer = committed_buffer(&surface);
    let mut vk = renderer(&env);
    let mut output = scene(&mut vk);
    let whole = Rectangle::<i32, Buffer>::from_size(SIZE.into());
    let bottom =
        Rectangle::<i32, Buffer>::new((0, SIZE.1 * 3 / 4).into(), (SIZE.0, SIZE.1 / 4).into());

    let mut report = format!(
        "measure_shm_upload_4k (m3-plan Z4): {}x{} ARGB8888, {UPLOADS} uploads each, debug \
         assertions {}",
        SIZE.0,
        SIZE.1,
        if cfg!(debug_assertions) { "on" } else { "off" }
    );
    let texture = with_states(&surface, |states| {
        vk.view(&mut output)
            .import_shm_buffer(&wl_buffer, Some(states), &[whole])
            .expect("the first import")
    });
    vk.flush_uploads().expect("the first upload");
    env.settle();
    for (what, damage) in [("whole", whole), ("bottom quarter", bottom)] {
        let (mut imports, mut completed) = (Vec::new(), Vec::new());
        for _ in 0..UPLOADS {
            let start = Instant::now();
            let updated = with_states(&surface, |states| {
                vk.view(&mut output)
                    .import_shm_buffer(&wl_buffer, Some(states), &[damage])
                    .expect("a damaged import")
            });
            imports.push(start.elapsed());
            vk.flush_uploads().expect("the upload is submitted");
            env.settle();
            completed.push(start.elapsed());
            drop(updated);
        }
        report += &format!(
            "\n{what}: import (CPU) {}\n{what}: import, submit and completion {}",
            spread(&mut imports),
            spread(&mut completed)
        );
    }
    println!("{report}");
    drop((texture, output, vk));
    drop((wl_buffer, surface, client, fixture));
    env.finish();
}
