// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU tests of client rendering (feature `gpu-tests`), composed with
//! `testkit::gpu_fixture` only, and of the exit's check that the device is destroyed, on a
//! runtime of its own. Run through `scripts/check-gpu.sh`.
//!
//! The output is read back by an independent device. At scale 1 the expected image is
//! computed directly: the client's premultiplied pixels over the opaque black clear are
//! their color channels. At other scales it is what the CPU reference draws for the element
//! list that the recording renderer records through the same Smithay damage tracker and
//! the adapter's conversion (`frame_ops::replay`), compared over the whole output and over
//! the windows alone. A failed comparison leaves its images in the test's artifact
//! directory.

use std::num::NonZeroU32;
use std::path::Path;
use std::time::Duration;

use calloop::EventLoop;
use koke_geom::Scale120;
use koke_gpu::testing::{FdHistogram, GpuTestEnv, SecondDevice};
use koke_gpu::{DeviceOptions, GpuDevice, PxRect, Validation};
use koke_render::EncodeDamage;
use koke_render::reference::{Image8, RefTexture, Tolerance, compare, diff_image, write_ppm};
use koke_resource::census::Census;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Element;
use smithay::reexports::wayland_server::Display;
use smithay::utils::{Physical, Rectangle, Scale, Transform};

use super::State;
use super::cli::ValidationMode;
use super::entry::LaunchError;
use super::runtime::{ExitChecks, Runtime};
use super::selfcheck::ExitStatus;
use super::stop::{SessionStop, Stop};
use crate::assert_census_eq;
use crate::elements::scene::surface_elements;
use crate::testkit::client::{
    ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane, PATTERN_OFFSET, PATTERN_POOL_LEN,
    PATTERN_STRIDE, ShmContents, TestClient, pattern_byte,
};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
use crate::vk_smithay::formats::{FormatUse, modifier_from_gpu};
use crate::vk_smithay::frame_ops::{TextureFilters, replay};
use crate::vk_smithay::testing;
use crate::vk_smithay::{ModifierPolicy, VkRenderer};

/// The output mode of these tests.
const W: i32 = 160;
const H: i32 = 120;
/// The client's buffers (`testkit::client`).
const CLIENT: (i32, i32) = (64, 48);
/// The clear color of the presenter.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// The pool of a [`ShmContents::Pattern`] buffer, every byte inverted `inverted` times.
fn pattern_pool(inverted: bool) -> Vec<u8> {
    let len = usize::try_from(PATTERN_POOL_LEN).expect("a positive length");
    (0..len)
        .map(|i| {
            let b = pattern_byte(i);
            if inverted { !b } else { b }
        })
        .collect()
}

/// A pattern buffer's pixels (ARGB8888 in memory, premultiplied by the protocol).
fn pattern_image(pool: &[u8]) -> Image8 {
    let offset = usize::try_from(PATTERN_OFFSET).expect("a positive offset");
    testing::image_from_bytes(
        CLIENT.0 as u32,
        CLIENT.1 as u32,
        PATTERN_STRIDE as u32,
        DrmFourcc::Argb8888,
        pool[offset..].to_vec(),
    )
}

/// The output at scale 1 with `texture` drawn at the origin over the black clear: the
/// texture's color channels (premultiplied over opaque black).
fn at_origin(texture: &Image8) -> Image8 {
    testing::image(W as u32, H as u32, DrmFourcc::Xrgb8888, |x, y| {
        if x < texture.width && y < texture.height {
            let [r, g, b, _] = texture.rgba(x, y);
            [r, g, b, 255]
        } else {
            [0, 0, 0, 255]
        }
    })
}

/// What the CPU reference draws for the fixture's windows on its current output, with the
/// window textures of `texture` (recording texture ids are in import order), and the region
/// of the output the windows cover.
fn reference(
    gpu: &mut GpuFixture,
    texture: impl Fn(u64) -> Image8,
) -> (Image8, Rectangle<i32, Physical>) {
    let frame = gpu.frame();
    let id = gpu.fixture().output_id();
    assert_eq!(
        gpu.fixture().state().output_frame(id),
        Some(frame),
        "the windows are placed in the frame the output renders"
    );
    let snapshot = gpu.fixture().state().scene_snapshot();
    let mut recording = RecordingRenderer::new();
    let placed = surface_elements(
        &mut recording,
        &snapshot,
        &frame,
        &crate::elements::color::SceneColor::default(),
    );
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    let size = frame.mode_size();
    let mut framebuffer = RecordingFramebuffer::new((size.w(), size.h()).into());
    let mut tracker = OutputDamageTracker::new(
        (size.w(), size.h()),
        frame.scale().as_f64(),
        Transform::Normal,
    );
    tracker
        .render_output(&mut recording, &mut framebuffer, 0, &placed.elements, CLEAR)
        .expect("the recording renderer does not fail");
    let recorded = recording.frames().last().expect("a recorded frame");
    let (w, h) = (size.w() as u32, size.h() as u32);
    let mut scene = testing::ref_frame(w, h, DrmFourcc::Xrgb8888);
    for op in replay(recorded, TextureFilters::default(), |t| RefTexture {
        image: texture(t.id()),
    }) {
        scene.record(op);
    }
    let scale = Scale::from(frame.scale().as_f64());
    let windows = placed
        .elements
        .iter()
        .map(|e| e.geometry(scale))
        .reduce(Rectangle::merge)
        .expect("a window on the output");
    (scene.finish(&EncodeDamage::Full, None), windows)
}

/// The part of `image` in `region`.
fn crop(image: &Image8, region: Rectangle<i32, Physical>) -> Image8 {
    let px = |v: i32| u32::try_from(v).expect("a region inside the image");
    let (x0, y0) = (px(region.loc.x), px(region.loc.y));
    Image8::from_fn(
        px(region.size.w),
        px(region.size.h),
        image.format,
        |x, y| image.rgba(x0 + x, y0 + y),
    )
}

/// Compares a filtered draw within [`Tolerance::FILTERED`]: the whole output (every channel
/// within 2, the background included), then the `windows` region alone, as the exact
/// background around it would dilute the mean.
fn assert_filtered(
    gpu: &mut GpuFixture,
    what: &str,
    expected: &Image8,
    actual: &Image8,
    windows: Rectangle<i32, Physical>,
) {
    assert_matches(gpu, what, expected, actual, Tolerance::FILTERED);
    assert_matches(
        gpu,
        &format!("{what}-windows"),
        &crop(expected, windows),
        &crop(actual, windows),
        Tolerance::FILTERED,
    );
}

/// Compares, writing the images to the test's artifact directory on a difference.
pub(super) fn assert_matches(
    gpu: &mut GpuFixture,
    what: &str,
    expected: &Image8,
    actual: &Image8,
    tol: Tolerance,
) {
    if let Err(diff) = compare(expected, actual, tol) {
        let dir = gpu.env().artifact_dir();
        write_failure_images(&dir, what, expected, actual);
        panic!(
            "{what}: the output differs from the expected image: {diff:?}; see {}",
            dir.display()
        );
    }
}

/// Writes the images of a failed comparison to `dir`: `<what>-expected.ppm`,
/// `<what>-actual.ppm` and `<what>-diff.ppm` ([`diff_image`]). A failure to write is only
/// reported.
fn write_failure_images(dir: &Path, what: &str, expected: &Image8, actual: &Image8) {
    let diff = diff_image(expected, actual);
    for (name, img) in [("expected", expected), ("actual", actual), ("diff", &diff)] {
        let path = dir.join(format!("{what}-{name}.ppm"));
        if let Err(e) = write_ppm(&path, img) {
            eprintln!("{}: {e}", path.display());
        }
    }
}

/// L4: the images of a failed comparison are the expected and actual images and their
/// difference.
#[test]
fn failure_images_are_expected_actual_and_diff() {
    let dir = tempfile::tempdir().expect("a directory");
    let expected = testing::image(2, 1, DrmFourcc::Xrgb8888, |_, _| [100, 100, 100, 255]);
    let actual = testing::image(2, 1, DrmFourcc::Xrgb8888, |x, _| {
        let v = if x == 0 { 103 } else { 100 };
        [v, 100, 100, 255]
    });
    write_failure_images(dir.path(), "off", &expected, &actual);
    for (name, pixels) in [
        ("expected", [100, 100, 100, 100, 100, 100]),
        ("actual", [103, 100, 100, 100, 100, 100]),
        ("diff", [96, 0, 0, 0, 0, 0]),
    ] {
        let path = dir.path().join(format!("off-{name}.ppm"));
        let written = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut ppm = b"P6\n2 1\n255\n".to_vec();
        ppm.extend(pixels);
        assert_eq!(written, ppm, "{name}");
    }
}

/// Destroys `toplevel` and disconnects `client`, so that no surface keeps a texture.
fn close(gpu: &mut GpuFixture, mut client: TestClient, toplevel: ClientToplevel) {
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
}

#[test]
fn shm_client_renders_at_scales_1_125_15_2() {
    let mut gpu = GpuFixture::new("shm_client_renders_at_scales_1_125_15_2");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a mapped toplevel");
    let texture = pattern_image(&pattern_pool(false));

    for wire in [120, 150, 180, 240] {
        gpu.set_output(W, H, Scale120::from_wire(wire).expect("a valid scale"));
        assert!(gpu.present(), "scale {wire}: a frame is committed");
        let actual = gpu.read_output();
        let what = format!("scale{wire}");
        if wire == 120 {
            let expected = at_origin(&texture);
            assert_matches(&mut gpu, &what, &expected, &actual, Tolerance::BLENDED);
        } else {
            let (expected, windows) = reference(&mut gpu, |_| texture.clone());
            assert_filtered(&mut gpu, &what, &expected, &actual, windows);
        }
    }

    close(&mut gpu, client, toplevel);
    gpu.settle();
    gpu.finish();
}

/// L3: a client drawing at buffer scale 2 is shrunk with bilinear filtering on an output of
/// scale 1.5, M1a's path on a fractional output (clients draw at ceil(1.5) = 2).
#[test]
fn buffer_scale_2_client_is_downscaled_at_scale_15() {
    let mut gpu = GpuFixture::new("buffer_scale_2_client_is_downscaled_at_scale_15");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(&mut client, ShmContents::Pattern, |c, t| {
            c.set_buffer_scale(t, 2)
        })
        .expect("a mapped toplevel");
    let texture = pattern_image(&pattern_pool(false));

    gpu.set_output(W, H, Scale120::from_wire(180).expect("a valid scale"));
    assert!(gpu.present(), "a frame is committed");
    let actual = gpu.read_output();
    let (expected, windows) = reference(&mut gpu, |_| texture.clone());
    // The 64x48 buffer is 32x24 logical pixels, 48x36 output pixels.
    assert_eq!(
        (windows.size.w, windows.size.h),
        (48, 36),
        "the window is shrunk: {windows:?}"
    );
    assert_filtered(&mut gpu, "downscale", &expected, &actual, windows);

    close(&mut gpu, client, toplevel);
    gpu.settle();
    gpu.finish();
}

/// L3 (m2-plan A13): a viewport whose source rectangle has fractional edges shows that part
/// of the buffer stretched to its destination, at scale 1 and at 1.5: the element samples
/// exactly that rectangle, and the GPU draws what the CPU reference draws for it.
#[test]
fn a_viewport_with_a_fractional_source_renders_its_part_of_the_buffer() {
    let mut gpu =
        GpuFixture::new("a_viewport_with_a_fractional_source_renders_its_part_of_the_buffer");
    let mut client = gpu.fixture().connect().expect("a client");
    let source = [8.5, 4.25, 30.5, 20.75];
    let destination = (61, 41);
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(&mut client, ShmContents::Pattern, |c, t| {
            c.set_viewport(t, Some(source), Some(destination))
        })
        .expect("a mapped toplevel");
    let texture = pattern_image(&pattern_pool(false));

    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a valid scale");
        gpu.set_output(W, H, scale);
        let snapshot = gpu.fixture().state().scene_snapshot();
        let frame = gpu.frame();
        let placed = surface_elements(
            &mut RecordingRenderer::new(),
            &snapshot,
            &frame,
            &crate::elements::color::SceneColor::default(),
        );
        let [x, y, w, h] = source;
        assert_eq!(
            placed.elements.iter().map(Element::src).collect::<Vec<_>>(),
            [Rectangle::new((x, y).into(), (w, h).into())],
            "scale {wire}: the element samples the fractional source"
        );
        let geometry = placed.elements[0].geometry(Scale::from(scale.as_f64()));
        let physical = |logical: i32| (f64::from(logical) * scale.as_f64()).round() as i32;
        assert_eq!(
            (geometry.size.w, geometry.size.h),
            (physical(destination.0), physical(destination.1)),
            "scale {wire}: the destination size"
        );

        assert!(gpu.present(), "scale {wire}: a frame is committed");
        let actual = gpu.read_output();
        let (expected, windows) = reference(&mut gpu, |_| texture.clone());
        assert_filtered(
            &mut gpu,
            &format!("viewport{wire}"),
            &expected,
            &actual,
            windows,
        );
    }

    close(&mut gpu, client, toplevel);
    gpu.settle();
    gpu.finish();
}

/// L3 (m2-plan A13): a client drawing for scale 1.5 as fractional-scale clients do (a buffer
/// of 1.5 times its surface size, shown at that size through its viewport) is drawn one
/// texel per pixel: a 32x24 surface showing the buffer's 48x36 corner covers the output's
/// 48x36 corner with exactly those texels.
#[test]
fn a_buffer_for_scale_15_shown_through_its_viewport_is_drawn_1_to_1() {
    let mut gpu =
        GpuFixture::new("a_buffer_for_scale_15_shown_through_its_viewport_is_drawn_1_to_1");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(&mut client, ShmContents::Pattern, |c, t| {
            c.set_viewport(t, Some([0.0, 0.0, 48.0, 36.0]), Some((32, 24)))
        })
        .expect("a mapped toplevel");
    let texture = pattern_image(&pattern_pool(false));

    gpu.set_output(W, H, Scale120::from_wire(180).expect("a valid scale"));
    assert!(gpu.present(), "a frame is committed");
    let actual = gpu.read_output();
    let expected = testing::image(W as u32, H as u32, DrmFourcc::Xrgb8888, |x, y| {
        if x < 48 && y < 36 {
            let [r, g, b, _] = texture.rgba(x, y);
            [r, g, b, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    assert_matches(
        &mut gpu,
        "fractional",
        &expected,
        &actual,
        Tolerance::BLENDED,
    );

    close(&mut gpu, client, toplevel);
    gpu.settle();
    gpu.finish();
}

/// A commit that damages one rectangle uploads only that rectangle: the client changed every
/// byte, but outside the damage the output keeps the old pixels.
#[test]
fn partial_shm_commit_uploads_only_damage() {
    let mut gpu = GpuFixture::new("partial_shm_commit_uploads_only_damage");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(&mut client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a mapped toplevel");
    let old = pattern_image(&pattern_pool(false));
    assert!(gpu.present());
    let first = gpu.read_output();
    assert_matches(
        &mut gpu,
        "first",
        &at_origin(&old),
        &first,
        Tolerance::BLENDED,
    );

    let [x, y, w, h] = [8, 4, 16, 8];
    client
        .rewrite(toplevel, [x, y, w, h])
        .expect("a partial re-commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the damaged frame is committed");
    let actual = gpu.read_output();

    let new = pattern_image(&pattern_pool(true));
    let inside = |px: u32, py: u32| {
        (x as u32..(x + w) as u32).contains(&px) && (y as u32..(y + h) as u32).contains(&py)
    };
    let expected = testing::image(W as u32, H as u32, DrmFourcc::Xrgb8888, |px, py| {
        if px < old.width && py < old.height {
            let [r, g, b, _] = if inside(px, py) {
                new.rgba(px, py)
            } else {
                old.rgba(px, py)
            };
            [r, g, b, 255]
        } else {
            [0, 0, 0, 255]
        }
    });
    assert_ne!(expected, at_origin(&new), "the whole buffer changed");
    assert_matches(&mut gpu, "partial", &expected, &actual, Tolerance::BLENDED);

    close(&mut gpu, client, toplevel);
    gpu.settle();
    gpu.finish();
}

/// The clear color of the client buffers, in exact 8-bit codes (51, 102, 153).
const CLIENT_CLEAR: [f32; 4] = [51.0 / 255.0, 102.0 / 255.0, 153.0 / 255.0, 1.0];
/// The rectangle the client draws over its clear.
const CLIENT_RECT: PxRect = PxRect {
    x: 8,
    y: 4,
    width: 16,
    height: 8,
};

/// A client dmabuf of every modifier stage, drawn by another device (a fast clear on the
/// CCS modifiers, as Vulkan and GL clients clear every frame), is shown exactly.
#[test]
fn dmabuf_client_all_modifiers() {
    let mut gpu = GpuFixture::new("dmabuf_client_all_modifiers");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (w, h) = (CLIENT.0 as u32, CLIENT.1 as u32);
    let byte = |c: f32| (c * 255.0).round() as u8;
    let expected_client = testing::image(w, h, DrmFourcc::Xrgb8888, |x, y| {
        let in_rect = (8..24).contains(&x) && (4..12).contains(&y);
        let c = if in_rect {
            SecondDevice::RECT_COLOR
        } else {
            CLIENT_CLEAR
        };
        [byte(c[0]), byte(c[1]), byte(c[2]), 255]
    });
    let expected = at_origin(&expected_client);

    let formats = gpu.env().device().formats();
    let code = koke_gpu::Fourcc::XRGB8888;
    let modifiers: Vec<_> = formats
        .render_modifiers(code)
        .iter()
        .filter(|m| {
            formats
                .sample_modifiers(code)
                .iter()
                .any(|s| s.modifier == m.modifier)
        })
        .map(|m| modifier_from_gpu(m.modifier))
        .filter(|&m| ModifierPolicy::CcsCc.allows(m, FormatUse::Sample))
        .collect();
    assert!(!modifiers.is_empty(), "no shared client/render modifier");
    let mut buffers = Vec::new();
    for (index, modifier) in modifiers.into_iter().enumerate() {
        let bo = testing::render_buffer(gpu.env(), w, h, DrmFourcc::Xrgb8888, modifier);
        let planes = bo.planes();
        let fence =
            gpu.second_device()
                .produce_fast_cleared(&bo.desc(&planes), CLIENT_CLEAR, CLIENT_RECT);
        let spec = DmabufSpec {
            width: CLIENT.0,
            height: CLIENT.1,
            fourcc: DrmFourcc::Xrgb8888 as u32,
            modifier: u64::from(modifier),
            planes: planes
                .iter()
                .map(|p| DmabufSpecPlane {
                    fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                    offset: p.offset,
                    stride: p.stride,
                })
                .collect(),
        };
        drop(planes);
        let buffer = client
            .create_dmabuf_with(spec, DmabufCreate::Immediate)
            .expect("a client dmabuf");
        if index == 0 {
            client
                .ack_configure_and_attach_buffer(toplevel, buffer)
                .expect("the first commit");
        } else {
            client
                .attach_buffer(toplevel, buffer)
                .expect("a new buffer");
        }
        wait_for(&fence);
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        gpu.fixture()
            .await_fences(&mut client)
            .expect("the commit applies once the client's fence signals");
        assert!(gpu.present(), "{modifier:?}: a frame is committed");
        let actual = gpu.read_output();
        assert_matches(
            &mut gpu,
            &format!("modifier-{:#x}", u64::from(modifier)),
            &expected,
            &actual,
            Tolerance::BLENDED,
        );
        buffers.push((bo, fence));
    }

    close(&mut gpu, client, toplevel);
    gpu.settle();
    drop(buffers);
    gpu.finish();
}

/// Blocks until the client's drawing is done (at most 10 s).
fn wait_for(fence: &koke_gpu::SyncFile) {
    let mut fds = [rustix::event::PollFd::new(
        fence,
        rustix::event::PollFlags::IN,
    )];
    let timeout = rustix::event::Timespec {
        tv_sec: 10,
        tv_nsec: 0,
    };
    rustix::event::poll(&mut fds, Some(&timeout)).expect("poll the client's fence");
    assert!(
        fds[0].revents().contains(rustix::event::PollFlags::IN),
        "the client's drawing did not finish"
    );
}

/// Maps a pattern window, presents it, destroys it, presents the empty output and waits for
/// the GPU.
fn map_render_destroy(gpu: &mut GpuFixture, client: &mut TestClient) {
    let toplevel = gpu
        .fixture()
        .map_toplevel_with(client, ShmContents::Pattern, |_, _| Ok(()))
        .expect("a mapped toplevel");
    assert!(gpu.present());
    gpu.release_host_buffers();
    client.destroy_toplevel(toplevel).expect("destroyed");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    if gpu.present() {
        gpu.release_host_buffers();
    }
    // At most a frame in flight: the submit slots are few, and the host would pace frames.
    gpu.settle();
}

/// Waits until `open` memfds are open, as before a client's window: Smithay closes the pool of
/// one that went on a thread of its own, in its own time.
fn await_closed_pools(open: usize) {
    for _ in 0..10_000 {
        if FdHistogram::capture().memfd == open {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("not {open} memfds: {:?}", FdHistogram::capture());
}

#[test]
fn map_render_destroy_200_back_to_baseline() {
    let mut gpu = GpuFixture::new("map_render_destroy_200_back_to_baseline");
    let mut client = gpu.fixture().connect().expect("a client");
    let memfds = FdHistogram::capture().memfd;
    map_render_destroy(&mut gpu, &mut client);
    gpu.settle();
    await_closed_pools(memfds);
    let gpu_baseline = gpu.env().baseline();
    let app_baseline = gpu.fixture().census();

    for _ in 0..200 {
        map_render_destroy(&mut gpu, &mut client);
    }

    gpu.settle();
    await_closed_pools(memfds);
    gpu.env().assert_back_to(&gpu_baseline);
    assert_census_eq!(app_baseline, gpu.fixture().census());
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The ERROR the exit logs when something still holds the GPU device.
const DEVICE_KEPT: &str = "the GPU device outlived the exit: something still holds it";

/// A runtime as the modes build it, on a device of its own (on the node of `env`, whose GPU
/// slot it runs under), with nothing drawn: the runtime holds the device's only handles.
/// `env`'s device cannot serve, as `env` keeps a handle to it and the exit would always
/// find it kept; the tests check this device's validation messages themselves.
fn runtime_of_its_own(env: &GpuTestEnv) -> Runtime {
    let census = Census::default();
    let gpu = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: census.clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(4).expect("not zero"),
        epoch: koke_gpu::DeviceEpoch::FIRST,
        timeline_from: koke_resource::retire::GpuPoint::ZERO,
    })
    .expect("a device of the runtime's own");
    let render = koke_render::Renderer::new(&gpu).expect("koke-render on the device");
    let vk = VkRenderer::new(render, ModifierPolicy::CcsCc);
    let display = Display::<State>::new().expect("a display");
    let state = State::new(&display.handle(), census.clone());
    Runtime::new(display, state, vk, census)
}

/// Ends `runtime` through `Runtime::exit` (the runtime is the whole loop data) and concludes
/// a requested stop as `--census-check --validation fatal` does; returns the checks, the
/// status and what was logged.
fn exit_checked(runtime: Runtime) -> (ExitChecks, Result<ExitStatus, LaunchError>, CapturedLog) {
    let event_loop: EventLoop<'static, Runtime> = EventLoop::try_new().expect("an event loop");
    let ((checks, status), log) = capture(|| {
        let checks = Runtime::exit(runtime, |rt| rt, &event_loop.handle(), |_| {}, |rt| rt);
        let status =
            SessionStop::conclude(Some(Stop::Requested), &checks, true, ValidationMode::Fatal);
        (checks, status)
    });
    (checks, status, log)
}

/// L1: the exit destroys the device when the runtime held its last handles, and says so in
/// the summary.
#[test]
fn the_exit_destroys_the_device() {
    let env = GpuTestEnv::new("the_exit_destroys_the_device");
    let (checks, status, log) = exit_checked(runtime_of_its_own(&env));
    assert!(!checks.device_kept, "{checks:?}");
    assert_eq!(checks.validation_errors, 0, "{checks:?}");
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    assert!(log.lines(DEVICE_KEPT).is_empty());
    let summary = log.lines("exit");
    assert!(
        matches!(summary[..], [line] if line.field("device") == Some("destroyed")),
        "{summary:?}"
    );
    env.finish();
}

/// L1's negative control: a handle of the device kept past the exit keeps the device alive,
/// so the validation layer's reports of leaked objects never run. The census does not see
/// it (it counts GPU objects, not the device's handles); the exit logs it, says
/// `device=kept`, and with `--census-check` ends with the census check's code (3).
#[test]
fn a_device_handle_kept_past_the_exit_fails_the_exit_check() {
    let env = GpuTestEnv::new("a_device_handle_kept_past_the_exit_fails_the_exit_check");
    let mut runtime = runtime_of_its_own(&env);
    let kept = runtime.renderer_mut().gpu().clone();
    let diagnostics = kept.diagnostics();

    let (checks, status, log) = exit_checked(runtime);
    assert!(checks.device_kept, "{checks:?}");
    assert!(checks.census.is_empty(), "{checks:?}");
    let status = status.expect("a stop with a failed check");
    assert_eq!(status, ExitStatus::CensusCheckFailed);
    assert_eq!(status.code(), 3);
    let errors = log.lines(DEVICE_KEPT);
    assert!(
        matches!(errors[..], [line] if line.level == tracing::Level::ERROR),
        "{errors:?}"
    );
    let summary = log.lines("exit");
    assert!(
        matches!(summary[..], [line] if line.field("device") == Some("kept")
            && line.field("census") == Some("ok")
            && line.field("status") == Some("3")),
        "{summary:?}"
    );

    // Dropping the handle destroys the device, cleanly.
    assert!(kept.destroy().is_ok(), "the kept handle is the last one");
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
    env.finish();
}

/// The census curve (m2-plan 3.41): the exit logs its line first, with what the session
/// held as it ended (a client still connected), before the exit's summary.
#[test]
fn the_exit_logs_the_census_curve_line_before_closing_the_clients() {
    let env = GpuTestEnv::new("the_exit_logs_the_census_curve_line_before_closing_the_clients");
    let mut runtime = runtime_of_its_own(&env);
    let (ours, _theirs) = std::os::unix::net::UnixStream::pair().expect("a socket pair");
    runtime.insert_client(ours).expect("a client");

    let (_checks, status, log) = exit_checked(runtime);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    let lines = log.lines("census");
    assert!(
        matches!(lines[..], [line] if line.field("at") == Some("exit")
            && line.field("n") == Some("1")
            && line.field("kinds").is_some_and(|kinds| kinds.split(',').any(|k| k == "clients:1"))),
        "{lines:?}"
    );
    let order: Vec<&str> = log
        .at_or_above(tracing::Level::INFO)
        .iter()
        .map(|line| line.message.as_str())
        .filter(|message| ["census", "exit"].contains(message))
        .collect();
    assert_eq!(order, ["census", "exit"], "{log:?}");
    env.finish();
}

/// The census curve's interval line comes with the idle maintenance once it is due, and once.
#[test]
fn the_maintenance_logs_the_census_curve_line_when_it_is_due() {
    let env = GpuTestEnv::new("the_maintenance_logs_the_census_curve_line_when_it_is_due");
    let mut runtime = runtime_of_its_own(&env);
    let ((), log) = capture(|| runtime.maintain_for_test().expect("maintained"));
    assert!(log.lines("census").is_empty(), "not due yet: {log:?}");

    runtime.make_census_line_due();
    let ((), log) = capture(|| {
        runtime.maintain_for_test().expect("maintained");
        runtime.maintain_for_test().expect("maintained");
    });
    let lines = log.lines("census");
    assert!(
        matches!(lines[..], [line] if line.field("at") == Some("interval")
            && line.field("n") == Some("1")
            && line.field("rss_kib").is_some_and(|kib| kib != "unknown")),
        "{lines:?}"
    );
    let (checks, status, _) = exit_checked(runtime);
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{checks:?}"
    );
    env.finish();
}
