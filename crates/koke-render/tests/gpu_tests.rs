// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU tests of koke-render (feature `gpu-tests`). Run through `scripts/check-gpu.sh`; every
//! test creates its device through `koke_gpu::testing::GpuTestEnv` and ends with
//! `GpuTestEnv::finish`, which requires zero validation messages (synchronization
//! validation included). The exception is the `#[ignore]` timing measurement, whose device
//! comes from `GpuTestEnv::for_timing` without validation; the pure tests of its statistics
//! (`timing`) are in this binary too, so they run under `scripts/check-gpu.sh` only.
//!
//! Expected images come from the CPU reference (`koke_render::reference`) at test time:
//! opaque pixels must match exactly, blended pixels within
//! [`Tolerance::BLENDED`](koke_render::reference::Tolerance::BLENDED). The scenes use exact
//! 8-bit colors and blends a quarter code away from a rounding tie (the plan's 許容差).

use koke_geom::{Framebuffer, Rect, Transform};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice, TestBuffer};
use koke_gpu::{ContractError, Fourcc, GpuError, Modifier, PxRect, SyncFile};
use koke_render::ops::{DrawOp, Premultiplied, TextureDraw};
use koke_render::reference::{Image8, RefFrame, RefTexture};
use koke_render::{
    Backdrops, EncodeDamage, FrameRecorder, RenderError, RenderTarget, Renderer, SceneBuffer,
    ShmFormat,
};

use support::{
    BLEND, CLEAR_8BIT, SOLID_8BIT, assert_matches, check, device_modifiers, frame_size, full,
    hdr10, one_to_one, rect, sdr, staging, target_image, wait, with_desc,
};

#[path = "gpu_tests/aero.rs"]
mod aero;
#[path = "gpu_tests/blur_time.rs"]
mod blur_time;
#[path = "gpu_tests/bounded_loop.rs"]
mod bounded_loop;
#[path = "gpu_tests/capture.rs"]
mod capture;
#[path = "gpu_tests/color.rs"]
mod color;
#[path = "gpu_tests/correction.rs"]
mod correction;
#[path = "gpu_tests/cursor.rs"]
mod cursor;
#[path = "gpu_tests/cursor_color.rs"]
mod cursor_color;
#[path = "gpu_tests/delay.rs"]
mod delay;
#[path = "gpu_tests/effects.rs"]
mod effects;
#[path = "gpu_tests/filled.rs"]
mod filled;
#[path = "gpu_tests/half_float.rs"]
mod half_float;
#[path = "gpu_tests/layers.rs"]
mod layers;
#[path = "gpu_tests/offscreen.rs"]
mod offscreen;
#[path = "gpu_tests/overflow.rs"]
mod overflow;
#[path = "gpu_tests/pass_times.rs"]
mod pass_times;
#[path = "gpu_tests/piece.rs"]
mod piece;
#[path = "gpu_tests/pipeline_time.rs"]
mod pipeline_time;
#[path = "gpu_tests/pq.rs"]
mod pq;
#[path = "gpu_tests/scanout.rs"]
mod scanout;
#[path = "gpu_tests/shaded_mask.rs"]
mod shaded_mask;
#[path = "gpu_tests/single_pass.rs"]
mod single_pass;
#[path = "gpu_tests/sky.rs"]
mod sky;
#[path = "gpu_tests/snapshot.rs"]
mod snapshot;
#[path = "gpu_tests/split.rs"]
mod split;
#[path = "gpu_tests/tone_map.rs"]
mod tone_map;
#[path = "gpu_tests/user_draw.rs"]
mod user_draw;
#[path = "gpu_tests/user_fill.rs"]
mod user_fill;
#[path = "gpu_tests/user_matrix_cost.rs"]
mod user_matrix_cost;
#[path = "gpu_tests/user_pipelines.rs"]
mod user_pipelines;
#[path = "gpu_tests/user_shader_cost.rs"]
mod user_shader_cost;
#[path = "gpu_tests/yuv.rs"]
mod yuv;

/// Buffers, colors, scenes and comparison.
mod support {
    use std::fmt::Write as _;
    use std::path::Path;
    use std::time::Duration;

    use koke_color::{DisplayLuminance, EncodePlan, Nits, OutputColor};
    use koke_geom::{Buffer, Framebuffer, Rect, Size, Transform};
    use koke_gpu::testing::{GpuTestEnv, SecondDevice, TestBuffer};
    use koke_gpu::{DmabufDesc, GpuDevice, MemoryCategory, Modifier, RenderFence};
    use koke_render::ops::{BackdropEffect, DrawOp, Filter, Premultiplied, TextureDraw};
    use koke_render::reference::{
        Image8, Image10, RefFrame, RefTexture, Tolerance, compare, compare_10bit, diff_image,
        write_ppm,
    };
    use koke_render::{BackdropKey, FrameRecorder, Texture};

    /// LINEAR, 4_TILED, 4_TILED_DG2_RC_CCS and 4_TILED_DG2_RC_CCS_CC (two planes).
    pub const DG2_MODIFIERS: [(&str, Modifier); 4] = [
        ("LINEAR", Modifier::LINEAR),
        ("4_TILED", Modifier(0x0100_0000_0000_0009)),
        ("RC_CCS", Modifier(0x0100_0000_0000_000a)),
        ("RC_CCS_CC", Modifier(0x0100_0000_0000_000c)),
    ];

    /// Renderable modifiers for `format` on `device`: the supported subset of
    /// [`DG2_MODIFIERS`] when `LINEAR` is renderable (Intel), else every modifier the
    /// device renders into `format` (e.g. NVIDIA block-linear).
    pub fn device_modifiers(
        device: &GpuDevice,
        format: koke_gpu::Fourcc,
    ) -> Vec<(String, Modifier)> {
        let render = device.formats().render_modifiers(format);
        if render.iter().any(|m| m.modifier == Modifier::LINEAR) {
            DG2_MODIFIERS
                .into_iter()
                .filter(|&(_, m)| render.iter().any(|r| r.modifier == m))
                .map(|(name, m)| (name.to_owned(), m))
                .collect()
        } else {
            render
                .iter()
                .map(|m| (format!("{:#x}", m.modifier.0), m.modifier))
                .collect()
        }
    }

    /// Exact 8-bit codes (128, 64, 192), opaque.
    pub const CLEAR_8BIT: Premultiplied =
        Premultiplied([128.0 / 255.0, 64.0 / 255.0, 192.0 / 255.0, 1.0]);
    /// Exact 8-bit codes (32, 200, 100), opaque.
    pub const SOLID_8BIT: Premultiplied =
        Premultiplied([32.0 / 255.0, 200.0 / 255.0, 100.0 / 255.0, 1.0]);
    /// 50% gray at 50% opacity: over an exact 8-bit color, every channel lands a quarter
    /// code away from a rounding tie (0.25 * 255 + c / 2).
    pub const BLEND: Premultiplied = Premultiplied([0.25, 0.25, 0.25, 0.5]);

    pub fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).expect("a valid rectangle")
    }

    /// M1a's encode.
    pub fn sdr() -> EncodePlan {
        OutputColor::Sdr.encode_plan()
    }

    /// A PQ encode with SDR white at 203 cd/m².
    pub fn hdr10() -> EncodePlan {
        let nits = |v| Nits::new(v).expect("a luminance");
        OutputColor::Hdr10 {
            reference_white: nits(203.0),
            display: DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(400.0),
                min: nits(0.005),
            },
        }
        .encode_plan()
    }

    /// The tone-mapped capture of [`hdr10`]'s output (ADR-029 decision 25).
    pub fn tone_mapped() -> EncodePlan {
        let nits = |v| Nits::new(v).expect("a luminance");
        OutputColor::SdrToneMapped {
            reference_white: nits(203.0),
            source: DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(400.0),
                min: nits(0.005),
            },
        }
        .encode_plan()
    }

    pub fn frame_size(w: i32, h: i32) -> Size<i32, Framebuffer> {
        Size::new(w, h).expect("a valid size")
    }

    pub fn full(w: i32, h: i32) -> Rect<i32, Framebuffer> {
        Rect::from_size(frame_size(w, h))
    }

    /// Draws the `w`x`h` texture 1:1 at `dst`, nearest, opaque.
    pub fn one_to_one(w: i32, h: i32, dst: Rect<i32, Framebuffer>) -> TextureDraw {
        TextureDraw {
            src: Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a valid rect"),
            dst,
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Nearest,
            color: Default::default(),
            added_rows: 0,
        }
    }

    pub fn buffer_size(w: i32, h: i32) -> Size<i32, Buffer> {
        Size::new(w, h).expect("a valid size")
    }

    pub fn wait(fence: &RenderFence) {
        assert_eq!(
            fence.wait_blocking(koke_gpu::testing::FENCE_WAIT).ok(),
            Some(true),
            "the GPU did not finish in time"
        );
    }

    /// Calls `f` with the buffer as a dmabuf description.
    pub fn with_desc<R>(b: &TestBuffer, f: impl FnOnce(&DmabufDesc<'_>) -> R) -> R {
        let planes = b.planes();
        f(&b.desc(&planes))
    }

    /// The buffer read back by the independent device, which waits for its implicit fences.
    pub fn target_image(second: &SecondDevice, b: &TestBuffer) -> Image8 {
        with_desc(b, |d| Image8 {
            width: d.width,
            height: d.height,
            stride: d.width * 4,
            format: d.format,
            bytes: second.read_back(d),
        })
    }

    /// The (count, bytes) of staging buffers alive on `device`.
    pub fn staging(device: &GpuDevice) -> (u64, u64) {
        device
            .memory_report()
            .by_category
            .into_iter()
            .find(|(c, _, _)| *c == MemoryCategory::Staging)
            .map(|(_, count, bytes)| (count, bytes))
            .expect("a staging category")
    }

    /// Opaque pixels (outside `blended`) exactly, blended ones within
    /// [`Tolerance::BLENDED`]. Writes expected, actual and diff PPMs on failure.
    pub fn check(
        env: &GpuTestEnv,
        name: &str,
        expected: &Image8,
        actual: &Image8,
        blended: &[Rect<i32, Framebuffer>],
    ) -> Result<(), String> {
        let mut opaque_only = actual.clone();
        for y in 0..expected.height {
            for x in 0..expected.width {
                let (xi, yi) = (x as i32, y as i32);
                if blended.iter().any(|r| {
                    (r.left()..r.right()).contains(&xi) && (r.top()..r.bottom()).contains(&yi)
                }) {
                    let at = (y * expected.stride + x * 4) as usize;
                    let from = (y * actual.stride + x * 4) as usize;
                    opaque_only.bytes[from..from + 4].copy_from_slice(&expected.bytes[at..at + 4]);
                }
            }
        }
        let results = [
            (
                "opaque exact",
                compare(expected, &opaque_only, Tolerance::Exact),
            ),
            ("blended", compare(expected, actual, Tolerance::BLENDED)),
        ];
        compare_result(env, name, expected, actual, &results)
    }

    /// Every pixel within `tol`. Writes expected, actual and diff PPMs on failure.
    pub fn check_within(
        env: &GpuTestEnv,
        name: &str,
        expected: &Image8,
        actual: &Image8,
        tol: Tolerance,
    ) -> Result<(), String> {
        let results = [("within tolerance", compare(expected, actual, tol))];
        compare_result(env, name, expected, actual, &results)
    }

    fn compare_result(
        env: &GpuTestEnv,
        name: &str,
        expected: &Image8,
        actual: &Image8,
        results: &[(&str, Result<(), koke_render::reference::ImageDiff>)],
    ) -> Result<(), String> {
        let failed: Vec<String> = results
            .iter()
            .filter_map(|(what, r)| r.as_ref().err().map(|d| format!("{what}: {d:?}")))
            .collect();
        if failed.is_empty() {
            return Ok(());
        }
        let file: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let dir = env.artifact_dir();
        let write = |suffix: &str, img: &Image8| {
            let path = dir.join(format!("{file}-{suffix}.ppm"));
            if let Err(e) = write_ppm(Path::new(&path), img) {
                eprintln!("cannot write {}: {e}", path.display());
            }
        };
        write("expected", expected);
        write("actual", actual);
        write("diff", &diff_image(expected, actual));
        Err(format!("{name}: {}", failed.join("; ")))
    }

    pub fn assert_matches(failures: Vec<String>) {
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// `tol` without a limit on the share of off-by-one pixels.
    pub const PLUS_MINUS_1: Tolerance = Tolerance::PlusMinus1 {
        max_off_by_one_fraction: 1.0,
    };

    /// Samples `(x, y)` of `w`x`h` pixels in rows.
    pub fn pixels(w: u32, h: u32) -> impl Iterator<Item = (u32, u32)> {
        (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)))
    }

    /// The one pixel of `img` at (x, y) in memory order.
    pub fn raw_pixel(img: &Image8, x: u32, y: u32) -> [u8; 4] {
        let at = (y * img.stride + x * 4) as usize;
        img.bytes[at..at + 4].try_into().expect("4 bytes")
    }

    /// How often a test retries when the independent device's heavy read (about 20 ms)
    /// completed before the test could depend on it being pending.
    pub const HEAVY_ATTEMPTS: usize = 5;

    /// Waits for `f` to hold, checking every millisecond for up to 10 seconds.
    pub fn poll_until(mut f: impl FnMut() -> bool) -> bool {
        for _ in 0..10_000 {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }

    /// What a frame records, on the GPU ([`FrameRecorder`]) or the CPU ([`RefFrame`]): one
    /// scene function draws both.
    pub trait Canvas<T> {
        fn record(&mut self, op: DrawOp<T>);
        fn capture(
            &mut self,
            region: Rect<i32, Framebuffer>,
            effect: BackdropEffect,
        ) -> BackdropKey;
    }

    impl Canvas<Texture> for FrameRecorder<'_> {
        fn record(&mut self, op: DrawOp<Texture>) {
            FrameRecorder::record(self, op);
        }

        fn capture(
            &mut self,
            region: Rect<i32, Framebuffer>,
            effect: BackdropEffect,
        ) -> BackdropKey {
            FrameRecorder::capture(self, region, effect)
        }
    }

    impl Canvas<RefTexture> for RefFrame {
        fn record(&mut self, op: DrawOp<RefTexture>) {
            RefFrame::record(self, op);
        }

        fn capture(
            &mut self,
            region: Rect<i32, Framebuffer>,
            effect: BackdropEffect,
        ) -> BackdropKey {
            RefFrame::capture(self, region, effect)
        }
    }

    /// `v` as the FP16 scene stores it: the nearest FP16 value (ties to even), and
    /// ±infinity beyond the FP16 range. Zeros, infinities and NaN stay.
    pub fn fp16(v: f32) -> f32 {
        if !v.is_finite() || v == 0.0 {
            return v;
        }
        let a = f64::from(v.abs());
        let exponent = ((a.to_bits() >> 52) & 0x7ff) as i32 - 1023;
        // 11 significant bits; below 2^-14 the spacing of the subnormals, 2^-24.
        let spacing = 2f64.powi(exponent.max(-14) - 10);
        let rounded = (a / spacing).round_ties_even() * spacing;
        let rounded = if rounded > 65504.0 {
            f64::INFINITY
        } else {
            rounded
        };
        (rounded as f32).copysign(v)
    }

    /// An opaque premultiplied color of the FP16 values of `rgb`: the scene stores it
    /// exactly, whatever the GPU's rounding.
    pub fn fp16_color(rgb: [f64; 3]) -> Premultiplied {
        let [r, g, b] = rgb.map(|v| fp16(v as f32));
        Premultiplied([r, g, b, 1.0])
    }

    /// The 10-bit buffer read back by the independent device.
    pub fn target_image10(second: &SecondDevice, b: &TestBuffer) -> Image10 {
        with_desc(b, |d| Image10 {
            width: d.width,
            height: d.height,
            stride: d.width * 4,
            format: d.format,
            bytes: second.read_back(d),
        })
    }

    /// Every color code within one, alpha equal ([`compare_10bit`]). Prints how many color
    /// codes are off by one. On failure, writes each mismatched pixel, named by `what_at`,
    /// to `<name>-mismatches.txt`.
    pub fn check10(
        env: &GpuTestEnv,
        name: &str,
        expected: &Image10,
        actual: &Image10,
        what_at: impl Fn(u32, u32) -> String,
    ) -> Result<(), String> {
        let Err(diff) = compare_10bit(expected, actual, 1) else {
            let off_by_one = pixels(expected.width, expected.height)
                .flat_map(|(x, y)| {
                    let (e, a) = (expected.rgba(x, y), actual.rgba(x, y));
                    (0..3).map(move |c| e[c] != a[c])
                })
                .filter(|&off| off)
                .count();
            let codes = expected.width * expected.height * 3;
            println!("{name}: within one code; {off_by_one} of {codes} color codes off by one");
            return Ok(());
        };
        let mut report = String::new();
        for (x, y) in pixels(expected.width, expected.height) {
            let (e, a) = (expected.rgba(x, y), actual.rgba(x, y));
            let off = (0..3).any(|c| e[c].abs_diff(a[c]) > 1) || e[3] != a[3];
            if off {
                let _ = writeln!(
                    report,
                    "({x}, {y}) {}: expected {e:?}, actual {a:?}",
                    what_at(x, y)
                );
            }
        }
        let file: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let path = env.artifact_dir().join(format!("{file}-mismatches.txt"));
        if let Err(e) = std::fs::write(&path, &report) {
            eprintln!("cannot write {}: {e}", path.display());
        }
        Err(format!(
            "{name}: {} px off (max {} codes), first {:?}; all in {}",
            diff.mismatched,
            diff.max,
            diff.first,
            path.display()
        ))
    }

    /// The (count, bytes) of effect cache images (backdrops) alive on `device`.
    pub fn effect_cache(device: &GpuDevice) -> (u64, u64) {
        device
            .memory_report()
            .by_category
            .into_iter()
            .find(|(c, _, _)| *c == MemoryCategory::EffectCache)
            .map(|(_, count, bytes)| (count, bytes))
            .expect("an effect cache category")
    }

    mod tests {
        use super::fp16;

        #[test]
        fn fp16_rounds_to_the_nearest_half_ties_to_even() {
            let cases: [(f32, f32); 10] = [
                (1.0, 1.0),
                (1.0 + 2f32.powi(-11), 1.0),
                (1.0 + 3.0 * 2f32.powi(-11), 1.0 + 2f32.powi(-9)),
                (0.3, 0.300_048_83),
                (-0.3, -0.300_048_83),
                (65519.0, 65504.0),
                (65520.0, f32::INFINITY),
                (1.0e-8, 0.0),
                (3.0e-8, 2f32.powi(-24)),
                (1.0e6, f32::INFINITY),
            ];
            for (v, stored) in cases {
                assert_eq!(fp16(v), stored, "{v}");
            }
            assert!(fp16(f32::NAN).is_nan());
            assert_eq!(fp16(f32::NEG_INFINITY), f32::NEG_INFINITY);
        }
    }
}

/// The 32x32 client buffer that frames sample: an exact 8-bit clear color and the
/// independent device's opaque rectangle.
const CLIENT_CLEAR: [f32; 4] = [26.0 / 255.0, 51.0 / 255.0, 77.0 / 255.0, 1.0];
const CLIENT_RECT: PxRect = PxRect {
    x: 8,
    y: 4,
    width: 16,
    height: 12,
};

/// The client's pixels as the reference sees them.
fn client_pixels(w: u32, h: u32, clear: [f32; 4], format: Fourcc) -> Image8 {
    let code = |c: f32| (f64::from(c) * 255.0).round() as u8;
    Image8::from_fn(w, h, format, |x, y| {
        let inside = (CLIENT_RECT.x as u32..CLIENT_RECT.x as u32 + CLIENT_RECT.width).contains(&x)
            && (CLIENT_RECT.y as u32..CLIENT_RECT.y as u32 + CLIENT_RECT.height).contains(&y);
        (if inside {
            SecondDevice::RECT_COLOR
        } else {
            clear
        })
        .map(code)
    })
}

/// A 16x16 XRGB8888 gradient whose X bytes are 0: sampled opaque whatever they hold.
fn shm_gradient() -> Image8 {
    Image8::from_fn(16, 16, Fourcc::XRGB8888, |x, y| {
        [(x * 16) as u8, (y * 16) as u8, ((x + y) * 8) as u8, 0]
    })
}

/// The 64x64 scene of the frame tests: a clear, an opaque and a blended solid, the client
/// dmabuf 1:1, the shm gradient blended (opaque texels), and the gradient again turned by
/// 90 degrees and y-inverted.
fn frame_ops<T: Clone>(client: &T, shm: &T) -> Vec<DrawOp<T>> {
    let whole = full(64, 64);
    vec![
        DrawOp::Clear {
            color: CLEAR_8BIT,
            at: vec![whole],
        },
        DrawOp::Solid {
            dst: rect(0, 0, 32, 32),
            damage: vec![whole],
            color: SOLID_8BIT,
        },
        DrawOp::Solid {
            dst: rect(16, 16, 48, 48),
            damage: vec![whole],
            color: BLEND,
        },
        DrawOp::Texture {
            tex: client.clone(),
            draw: one_to_one(32, 32, rect(32, 32, 64, 64)),
            damage: vec![whole],
            blend: false,
        },
        DrawOp::Texture {
            tex: shm.clone(),
            draw: one_to_one(16, 16, rect(0, 40, 16, 56)),
            damage: vec![whole],
            blend: true,
        },
        DrawOp::Texture {
            tex: shm.clone(),
            draw: TextureDraw {
                uv_transform: Transform::_90,
                y_invert: true,
                ..one_to_one(16, 16, rect(16, 48, 32, 64))
            },
            damage: vec![rect(16, 48, 32, 64)],
            blend: false,
        },
    ]
}

/// The blended rectangle of [`frame_ops`] (the texture over part of it is exact anyway).
const FRAME_BLENDED: [(i32, i32, i32, i32); 1] = [(16, 16, 48, 48)];

fn frame_blended() -> Vec<Rect<i32, Framebuffer>> {
    FRAME_BLENDED
        .iter()
        .map(|&(l, t, r, b)| rect(l, t, r, b))
        .collect()
}

/// Frame 2 redraws [`DAMAGE`] and, outside the encoded damage, the scene's top-left corner.
const DAMAGE: (i32, i32, i32, i32) = (40, 4, 56, 20);

fn frame2_ops<T>() -> Vec<DrawOp<T>> {
    let damage = rect(DAMAGE.0, DAMAGE.1, DAMAGE.2, DAMAGE.3);
    let corner = rect(0, 0, 8, 8);
    vec![
        DrawOp::Solid {
            dst: damage,
            damage: vec![damage],
            color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
        },
        DrawOp::Solid {
            dst: corner,
            damage: vec![corner],
            color: Premultiplied([0.0, 0.0, 1.0, 1.0]),
        },
    ]
}

/// The reference image of `ops` on a `w`x`h` frame encoded into `format`.
fn reference(
    w: u32,
    h: u32,
    format: Fourcc,
    frames: &[(Vec<DrawOp<RefTexture>>, EncodeDamage)],
) -> Image8 {
    let mut previous: Option<Image8> = None;
    for i in 0..frames.len() {
        let mut frame = RefFrame::new(w, h, format);
        for (ops, _) in &frames[..=i] {
            for op in ops {
                frame.record(op.clone());
            }
        }
        previous = Some(frame.finish(&frames[i].1, previous.as_ref()));
    }
    previous.expect("at least one frame")
}

/// A renderer, the independent device, the client dmabuf it produced and the shm gradient.
struct FrameFixture {
    renderer: Renderer,
    client: koke_render::Texture,
    client_ref: RefTexture,
    /// The client's write fence until the first frame waits for it.
    client_written: Option<SyncFile>,
    shm: koke_render::Texture,
    shm_ref: RefTexture,
    backdrops: Backdrops,
    _client_buffer: TestBuffer,
}

impl FrameFixture {
    fn new(env: &GpuTestEnv, second: &SecondDevice) -> Self {
        let mut renderer = Renderer::new(env.device()).expect("a renderer");
        let client_buffer = env.buffers().allocate_default(
            env.device(),
            32,
            32,
            Fourcc::ARGB8888,
            GbmUsage::Rendering,
        );
        let (client, client_written) = with_desc(&client_buffer, |d| {
            let written = second.produce_fast_cleared(d, CLIENT_CLEAR, CLIENT_RECT);
            let texture = renderer.import_texture(d).expect("the client texture");
            (texture, written)
        });
        let gradient = shm_gradient();
        let shm = renderer
            .texture_from_pixels(
                ShmFormat::Xrgb8888,
                support::buffer_size(16, 16),
                gradient.stride,
                &gradient.bytes,
            )
            .expect("the shm texture");
        Self {
            renderer,
            client,
            client_ref: RefTexture {
                image: client_pixels(32, 32, CLIENT_CLEAR, Fourcc::ARGB8888),
            },
            client_written: Some(client_written),
            shm,
            shm_ref: RefTexture { image: gradient },
            backdrops: Backdrops::new(),
            _client_buffer: client_buffer,
        }
    }

    /// Starts a frame. Sampling the client needs its write fence (the renderer waits only
    /// for the implicit fences of the target), so the first frame waits for it; later frames
    /// start after the first one completed (the tests wait for every frame).
    fn frame<'a>(
        &'a mut self,
        scene: &'a mut SceneBuffer,
        target: &'a RenderTarget,
    ) -> FrameRecorder<'a> {
        let written = self.client_written.take();
        let mut frame = self.renderer.frame(scene, &mut self.backdrops, target);
        if let Some(w) = written {
            frame.wait_for(w);
        }
        frame
    }

    fn ops(&self) -> Vec<DrawOp<koke_render::Texture>> {
        frame_ops(&self.client, &self.shm)
    }

    fn ref_ops(&self) -> Vec<DrawOp<RefTexture>> {
        frame_ops(&self.client_ref, &self.shm_ref)
    }
}

/// Imports `b` as a render target.
fn import_target(renderer: &Renderer, b: &TestBuffer) -> RenderTarget {
    with_desc(b, |d| renderer.import_target(d)).expect("the render target")
}

// ---------------------------------------------------------------------------------------
// Frames and encode

/// S1's claim through the domain API: every modifier, both formats and both GBM usages;
/// the independent device reads what one frame encoded.
#[test]
fn frame_full_encode_matches_reference_all_modifiers() {
    let env = GpuTestEnv::new("frame_full_encode_matches_reference_all_modifiers");
    let second = env.second_device();
    let mut fx = FrameFixture::new(&env, &second);
    let mut failures = Vec::new();
    for (name, modifier) in device_modifiers(env.device(), Fourcc::ARGB8888) {
        for format in [Fourcc::ARGB8888, Fourcc::XRGB8888] {
            for usage in [GbmUsage::Rendering, GbmUsage::ScanoutRendering] {
                let case = format!("{name}/{format:?}/{usage:?}");
                let buffer = env
                    .buffers()
                    .allocate_with_fallback(64, 64, format, modifier, usage);
                let target = import_target(&fx.renderer, &buffer);
                let mut scene = fx
                    .renderer
                    .create_scene(frame_size(64, 64))
                    .expect("a scene");
                let ops = fx.ops();
                let mut frame = fx.frame(&mut scene, &target);
                for op in ops {
                    frame.record(op);
                }
                let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("the frame");
                let actual = target_image(&second, &buffer);
                assert!(
                    fence.is_signaled(),
                    "{case}: B read before the frame's fence signaled"
                );
                let expected = reference(64, 64, format, &[(fx.ref_ops(), EncodeDamage::Full)]);
                failures.extend(check(&env, &case, &expected, &actual, &frame_blended()).err());
                if modifier == Modifier::LINEAR {
                    let cpu = Image8 {
                        bytes: buffer.cpu_read(),
                        ..actual.clone()
                    };
                    failures.extend(
                        check(
                            &env,
                            &format!("{case} CPU"),
                            &expected,
                            &cpu,
                            &frame_blended(),
                        )
                        .err(),
                    );
                }
            }
        }
    }
    assert_matches(failures);
    drop((fx, second));
    env.finish();
}

#[test]
fn partial_encode_preserves_outside_damage() {
    let env = GpuTestEnv::new("partial_encode_preserves_outside_damage");
    let second = env.second_device();
    let mut fx = FrameFixture::new(&env, &second);
    let damage = rect(DAMAGE.0, DAMAGE.1, DAMAGE.2, DAMAGE.3);
    let mut failures = Vec::new();
    let mods = device_modifiers(env.device(), Fourcc::ARGB8888);
    let partial_mods = if mods.len() >= 2 {
        vec![mods[0].clone(), mods[mods.len() - 1].clone()]
    } else {
        mods
    };
    for (name, modifier) in partial_mods {
        let buffer = env.buffers().allocate_with_fallback(
            64,
            64,
            Fourcc::ARGB8888,
            modifier,
            GbmUsage::Rendering,
        );
        let target = import_target(&fx.renderer, &buffer);
        let mut scene = fx
            .renderer
            .create_scene(frame_size(64, 64))
            .expect("a scene");
        let ops = fx.ops();
        let mut frame = fx.frame(&mut scene, &target);
        for op in ops {
            frame.record(op);
        }
        wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 1"));
        let mut frame = fx.frame(&mut scene, &target);
        for op in frame2_ops() {
            frame.record(op);
        }
        let partial = EncodeDamage::Partial(vec![damage]);
        wait(&frame.finish(partial.clone(), &sdr()).expect("frame 2"));
        let actual = target_image(&second, &buffer);
        let expected = reference(
            64,
            64,
            Fourcc::ARGB8888,
            &[(fx.ref_ops(), EncodeDamage::Full), (frame2_ops(), partial)],
        );
        failures.extend(check(&env, &name, &expected, &actual, &frame_blended()).err());
    }
    assert_matches(failures);
    drop((fx, second));
    env.finish();
}

#[test]
fn encode_clamps_and_scrubs_nan() {
    let env = GpuTestEnv::new("encode_clamps_and_scrubs_nan");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer =
        env.buffers()
            .allocate_default(env.device(), 16, 16, Fourcc::ARGB8888, GbmUsage::Rendering);
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(16, 16)).expect("a scene");
    let mut backdrops = Backdrops::new();
    /// Out-of-range and NaN channels; the FP16 scene turns ±1e6 into infinities.
    fn ops<T>() -> Vec<DrawOp<T>> {
        vec![
            DrawOp::Clear {
                color: Premultiplied([2.0, -1.0, f32::NAN, 1.5]),
                at: vec![rect(0, 0, 8, 16)],
            },
            DrawOp::Clear {
                color: Premultiplied([f32::NAN, 1.0e6, -1.0e6, f32::NAN]),
                at: vec![rect(8, 0, 16, 16)],
            },
        ]
    }
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in ops() {
        frame.record(op);
    }
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    let actual = target_image(&second, &buffer);
    let expected = reference(16, 16, Fourcc::ARGB8888, &[(ops(), EncodeDamage::Full)]);
    assert_eq!(
        expected.rgba(0, 0),
        [255, 0, 0, 255],
        "the reference clamps"
    );
    assert_eq!(
        expected.rgba(8, 0),
        [0, 255, 0, 0],
        "the reference scrubs NaN"
    );
    check(&env, "clamp and NaN", &expected, &actual, &[]).unwrap_or_else(|e| panic!("{e}"));
    drop((scene, target, renderer, second));
    env.finish();
}

/// A PQ encode into an 8-bit target is a contract error (ADR-014 decision 4) that queues
/// nothing and gives its capture no image; the next frame, with M1a's encode, draws as
/// usual.
#[test]
fn pq_encode_into_an_8_bit_target_is_refused() {
    let env = GpuTestEnv::new("pq_encode_into_an_8_bit_target_is_refused");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer =
        env.buffers()
            .allocate_default(env.device(), 8, 8, Fourcc::XRGB8888, GbmUsage::Rendering);
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(8, 8)).expect("a scene");
    let mut backdrops = Backdrops::new();
    fn ops<T>() -> Vec<DrawOp<T>> {
        vec![DrawOp::Clear {
            color: CLEAR_8BIT,
            at: vec![full(8, 8)],
        }]
    }
    let before = env.device().last_submitted();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in ops() {
        frame.record(op);
    }
    let _key = frame.capture(full(8, 8), koke_render::ops::BackdropEffect::Invert);
    let refused = frame.finish(EncodeDamage::Full, &hdr10());
    assert!(
        matches!(
            refused,
            Err(RenderError::Gpu(GpuError::Contract(
                ContractError::EncodeTarget
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(env.device().last_submitted(), before, "nothing was queued");
    assert_eq!(
        support::effect_cache(env.device()),
        (0, 0),
        "no backdrop image for a refused frame"
    );

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in ops() {
        frame.record(op);
    }
    wait(
        &frame
            .finish(EncodeDamage::Full, &sdr())
            .expect("the SDR frame"),
    );
    let expected = reference(8, 8, Fourcc::XRGB8888, &[(ops(), EncodeDamage::Full)]);
    let actual = target_image(&second, &buffer);
    check(&env, "after a refused frame", &expected, &actual, &[]).unwrap_or_else(|e| panic!("{e}"));
    drop((scene, target, renderer, second));
    env.finish();
}

#[test]
fn dropped_recorder_submits_nothing() {
    let env = GpuTestEnv::new("dropped_recorder_submits_nothing");
    let second = env.second_device();
    let mut fx = FrameFixture::new(&env, &second);
    let buffer =
        env.buffers()
            .allocate_default(env.device(), 64, 64, Fourcc::ARGB8888, GbmUsage::Rendering);
    let target = import_target(&fx.renderer, &buffer);
    let mut scene = fx
        .renderer
        .create_scene(frame_size(64, 64))
        .expect("a scene");
    let ops = fx.ops();
    let mut frame = fx.frame(&mut scene, &target);
    for op in ops {
        frame.record(op);
    }
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 1"));
    let submitted = env.device().last_submitted();

    let mut dropped = fx.frame(&mut scene, &target);
    for op in frame2_ops() {
        dropped.record(op);
    }
    dropped.wait_for(SyncFile::from_fd(
        std::fs::File::open("/dev/null").expect("/dev/null").into(),
    ));
    drop(dropped);
    assert_eq!(
        env.device().last_submitted(),
        submitted,
        "a dropped recorder submitted"
    );

    // An empty frame encodes the unchanged scene.
    wait(
        &fx.frame(&mut scene, &target)
            .finish(EncodeDamage::Full, &sdr())
            .expect("frame 3"),
    );
    let actual = target_image(&second, &buffer);
    let expected = reference(
        64,
        64,
        Fourcc::ARGB8888,
        &[(fx.ref_ops(), EncodeDamage::Full)],
    );
    check(
        &env,
        "after the dropped frame",
        &expected,
        &actual,
        &frame_blended(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((scene, target, fx, second));
    env.finish();
}

/// The frame's submission attaches a read fence to a sampled client dmabuf: a client that
/// renders into the buffer again waits for the frame, so the frame shows the old contents.
#[test]
fn sampled_client_dmabuf_gets_read_fence() {
    let env = GpuTestEnv::new("sampled_client_dmabuf_gets_read_fence");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let alloc = || {
        env.buffers()
            .allocate_default(env.device(), 32, 32, Fourcc::ARGB8888, GbmUsage::Rendering)
    };
    let (client_buffer, target_buffer, gate_buffer) = (alloc(), alloc(), alloc());
    let target = import_target(&renderer, &target_buffer);
    let mut scene = renderer.create_scene(frame_size(32, 32)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let old = [204.0 / 255.0, 102.0 / 255.0, 51.0 / 255.0, 1.0];
    let new = [0.0, 0.0, 1.0, 1.0];
    let mut attempt = 0;
    let (frame_fence, rewritten) = loop {
        attempt += 1;
        let written = with_desc(&client_buffer, |d| {
            second.produce_fast_cleared(d, old, CLIENT_RECT)
        });
        let client =
            with_desc(&client_buffer, |d| renderer.import_texture(d)).expect("the client texture");
        // The frame waits for the independent device's heavy read (about 20 ms), so its
        // read fence on the client stays pending while the client renders again.
        let heavy = with_desc(&gate_buffer, |d| second.begin_heavy_read(d));
        let Some(gate) = heavy.fence().export() else {
            heavy.wait();
            assert!(
                attempt < support::HEAVY_ATTEMPTS,
                "the heavy read never stayed pending"
            );
            continue;
        };
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        frame.wait_for(SyncFile::from_fd(gate));
        frame.wait_for(written);
        frame.record(DrawOp::Texture {
            tex: client,
            draw: one_to_one(32, 32, full(32, 32)),
            damage: vec![full(32, 32)],
            blend: false,
        });
        let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("the frame");
        let pending = !fence.is_signaled();
        let rewritten = with_desc(&client_buffer, |d| {
            second.produce_fast_cleared(d, new, CLIENT_RECT)
        });
        heavy.wait();
        if pending {
            break (fence, rewritten);
        }
        wait(&fence);
        assert!(
            attempt < support::HEAVY_ATTEMPTS,
            "the frame never stayed pending behind the heavy read"
        );
    };
    // Once the second render is seen done, the frame must already be done.
    let mut frame_done = false;
    let rewrite_done = support::poll_until(|| {
        let done = rewritten.is_signaled();
        if done {
            frame_done = frame_fence.is_signaled();
        }
        done
    });
    assert!(rewrite_done, "the client's second render did not finish");
    assert!(
        frame_done,
        "the client's second render finished before the frame that samples the buffer"
    );
    let expected = client_pixels(32, 32, old, Fourcc::ARGB8888);
    let actual = target_image(&second, &target_buffer);
    check(&env, "old contents", &expected, &actual, &[]).unwrap_or_else(|e| panic!("{e}"));
    drop((scene, target, renderer, second));
    env.finish();
}

/// XRGB8888 and XBGR8888 (the RGBA-layout encode pipeline) targets.
#[test]
fn xrgb_target_encodes_alpha_one() {
    let env = GpuTestEnv::new("xrgb_target_encodes_alpha_one");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    for format in [Fourcc::XRGB8888, Fourcc::XBGR8888] {
        failures.extend(encode_alpha_one(&env, &second, &mut renderer, format).err());
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// One case of [`xrgb_target_encodes_alpha_one`].
fn encode_alpha_one(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    format: Fourcc,
) -> Result<(), String> {
    let buffer = env
        .buffers()
        .allocate_default(env.device(), 16, 16, format, GbmUsage::Rendering);
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(16, 16)).expect("a scene");
    let mut backdrops = Backdrops::new();
    /// A transparent scene with a half-transparent square.
    fn ops<T>() -> Vec<DrawOp<T>> {
        vec![
            DrawOp::Clear {
                color: Premultiplied([0.0; 4]),
                at: vec![full(16, 16)],
            },
            DrawOp::Solid {
                dst: rect(4, 4, 12, 12),
                damage: vec![full(16, 16)],
                color: BLEND,
            },
        ]
    }
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in ops() {
        frame.record(op);
    }
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    let actual = target_image(second, &buffer);
    let case = format!("{format:?}");
    if let Some((x, y)) =
        support::pixels(16, 16).find(|&(x, y)| support::raw_pixel(&actual, x, y)[3] != 255)
    {
        return Err(format!("{case}: the X byte of ({x}, {y}) is not 255"));
    }
    let expected = reference(16, 16, format, &[(ops(), EncodeDamage::Full)]);
    check(env, &case, &expected, &actual, &[rect(4, 4, 12, 12)])
}

/// The RGBA byte layouts: ABGR8888 and XBGR8888 targets (the RGBA-layout encode pipeline)
/// show an Abgr8888 texture with varying alpha and an Xbgr8888 texture whose X bytes are 0
/// (blended over red: they would let it through if they counted as alpha). A swap of red
/// and blue anywhere shows against the reference.
#[test]
fn rgba_layouts_match_reference() {
    let env = GpuTestEnv::new("rgba_layouts_match_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let gradient = argb_gradient(16, 16, 13);
    let abgr = Image8::from_fn(16, 16, Fourcc::ABGR8888, |x, y| gradient.rgba(x, y));
    let xbgr = Image8::from_fn(16, 16, Fourcc::XBGR8888, |x, y| {
        [(x * 16) as u8, (y * 16) as u8, ((x + y) * 8) as u8, 0]
    });
    let upload = |renderer: &mut Renderer, f: ShmFormat, img: &Image8| {
        renderer
            .texture_from_pixels(f, support::buffer_size(16, 16), img.stride, &img.bytes)
            .expect("a shm texture")
    };
    let textures = [
        upload(&mut renderer, ShmFormat::Abgr8888, &abgr),
        upload(&mut renderer, ShmFormat::Xbgr8888, &xbgr),
    ];
    let refs = [RefTexture { image: abgr }, RefTexture { image: xbgr }];
    /// Red, the ABGR texture replacing the left half, the XBGR one blended over the right.
    fn ops<T: Clone>(textures: &[T; 2]) -> Vec<DrawOp<T>> {
        vec![
            DrawOp::Clear {
                color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
                at: vec![full(32, 16)],
            },
            DrawOp::Texture {
                tex: textures[0].clone(),
                draw: one_to_one(16, 16, rect(0, 0, 16, 16)),
                damage: vec![full(32, 16)],
                blend: false,
            },
            DrawOp::Texture {
                tex: textures[1].clone(),
                draw: one_to_one(16, 16, rect(16, 0, 32, 16)),
                damage: vec![full(32, 16)],
                blend: true,
            },
        ]
    }
    let mut failures = Vec::new();
    for format in [Fourcc::ABGR8888, Fourcc::XBGR8888] {
        let buffer =
            env.buffers()
                .allocate_default(env.device(), 32, 16, format, GbmUsage::Rendering);
        let target = import_target(&renderer, &buffer);
        let mut scene = renderer.create_scene(frame_size(32, 16)).expect("a scene");
        let mut backdrops = Backdrops::new();
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        for op in ops(&textures) {
            frame.record(op);
        }
        wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
        let actual = target_image(&second, &buffer);
        let expected = reference(32, 16, format, &[(ops(&refs), EncodeDamage::Full)]);
        failures.extend(check(&env, &format!("{format:?}"), &expected, &actual, &[]).err());
    }
    assert_matches(failures);
    drop((textures, renderer, second));
    env.finish();
}

/// X-format textures and targets ignore alpha; A formats keep it.
#[test]
fn x_formats_are_opaque() {
    let env = GpuTestEnv::new("x_formats_are_opaque");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let pixels = [0u8; 4 * 4 * 4];
    for (format, opaque) in [
        (ShmFormat::Argb8888, false),
        (ShmFormat::Xrgb8888, true),
        (ShmFormat::Abgr8888, false),
        (ShmFormat::Xbgr8888, true),
    ] {
        let t = renderer
            .texture_from_pixels(format, support::buffer_size(4, 4), 16, &pixels)
            .expect("a shm texture");
        assert_eq!(t.opaque(), opaque, "{format:?}");
    }
    for (format, opaque) in [(Fourcc::ARGB8888, false), (Fourcc::XRGB8888, true)] {
        let buffer =
            env.buffers()
                .allocate_default(env.device(), 16, 16, format, GbmUsage::Rendering);
        let texture = with_desc(&buffer, |d| renderer.import_texture(d)).expect("a texture");
        assert_eq!(texture.opaque(), opaque, "dmabuf {format:?}");
        let target = import_target(&renderer, &buffer);
        assert_eq!(target.format(), format);
    }
    wait(
        &renderer
            .flush_uploads()
            .expect("flush")
            .expect("pending uploads"),
    );
    drop(renderer);
    env.finish();
}

/// Frames wait for the writers of a client dmabuf from `import_texture`; those of one from
/// `import_awaited_texture` are left to the caller. Textures of pixels have no such writers.
#[test]
fn imported_textures_say_who_waits_for_their_writers() {
    let env = GpuTestEnv::new("imported_textures_say_who_waits_for_their_writers");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer =
        env.buffers()
            .allocate_default(env.device(), 16, 16, Fourcc::ARGB8888, GbmUsage::Rendering);
    let waited = with_desc(&buffer, |d| renderer.import_texture(d)).expect("a texture");
    let awaited =
        with_desc(&buffer, |d| renderer.import_awaited_texture(d)).expect("an awaited texture");
    let pixels = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(4, 4),
            16,
            &[0u8; 4 * 4 * 4],
        )
        .expect("a shm texture");
    assert!(!waited.writers_awaited());
    assert!(awaited.writers_awaited());
    assert!(!pixels.writers_awaited());
    wait(
        &renderer
            .flush_uploads()
            .expect("flush")
            .expect("pending uploads"),
    );
    drop((waited, awaited, pixels, renderer));
    env.finish();
}

// ---------------------------------------------------------------------------------------
// shm uploads

/// Draws `texture` 1:1 over a `w`x`h` LINEAR ARGB8888 target and reads it back.
fn draw_one_to_one(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    texture: &koke_render::Texture,
    blend: bool,
) -> Image8 {
    let (w, h) = (texture.size().w(), texture.size().h());
    let buffer = env.buffers().allocate_default(
        env.device(),
        w.unsigned_abs(),
        h.unsigned_abs(),
        Fourcc::ARGB8888,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(DrawOp::Clear {
        color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
        at: vec![full(w, h)],
    });
    frame.record(DrawOp::Texture {
        tex: texture.clone(),
        draw: one_to_one(w, h, full(w, h)),
        damage: vec![full(w, h)],
        blend,
    });
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    target_image(second, &buffer)
}

/// The reference of [`draw_one_to_one`].
fn one_to_one_reference(texture: &Image8, blend: bool) -> Image8 {
    let (w, h) = (texture.width as i32, texture.height as i32);
    let ops = vec![
        DrawOp::Clear {
            color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
            at: vec![full(w, h)],
        },
        DrawOp::Texture {
            tex: RefTexture {
                image: texture.clone(),
            },
            draw: one_to_one(w, h, full(w, h)),
            damage: vec![full(w, h)],
            blend,
        },
    ];
    reference(
        texture.width,
        texture.height,
        Fourcc::ARGB8888,
        &[(ops, EncodeDamage::Full)],
    )
}

/// A premultiplied ARGB8888 gradient whose alpha varies.
fn argb_gradient(w: u32, h: u32, seed: u32) -> Image8 {
    Image8::from_fn(w, h, Fourcc::ARGB8888, |x, y| {
        let a = ((x * 7 + y * 3 + seed) % 256) as u8;
        let c = |k: u32| ((x * k + y + seed) % (u32::from(a) + 1)) as u8;
        [c(3), c(5), c(11), a]
    })
}

#[test]
fn shm_upload_visible_in_same_frame() {
    let env = GpuTestEnv::new("shm_upload_visible_in_same_frame");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let first = argb_gradient(24, 20, 0);
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(24, 20),
            first.stride,
            &first.bytes,
        )
        .expect("a texture");
    // The pending upload goes into the frame's one submission.
    let before = env.device().last_submitted();
    let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, false);
    assert_eq!(env.device().last_submitted(), before.next(), "created");
    check(
        &env,
        "created",
        &one_to_one_reference(&first, false),
        &actual,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));

    let second_contents = argb_gradient(24, 20, 99);
    let damage = Rect::from_edges(4, 2, 20, 18).expect("a rect");
    renderer
        .update_texture(
            &texture,
            &[damage],
            second_contents.stride,
            &second_contents.bytes,
        )
        .expect("an update");
    let before = env.device().last_submitted();
    let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, false);
    assert_eq!(env.device().last_submitted(), before.next(), "updated");
    let updated = Image8::from_fn(24, 20, Fourcc::ARGB8888, |x, y| {
        let inside = (4..20).contains(&x) && (2..18).contains(&y);
        if inside {
            second_contents.rgba(x, y)
        } else {
            first.rgba(x, y)
        }
    });
    check(
        &env,
        "updated",
        &one_to_one_reference(&updated, false),
        &actual,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((texture, renderer, second));
    env.finish();
}

#[test]
fn update_texture_copies_only_damage() {
    let env = GpuTestEnv::new("update_texture_copies_only_damage");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let old = argb_gradient(256, 64, 1);
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(256, 64),
            old.stride,
            &old.bytes,
        )
        .expect("a texture");
    wait(
        &renderer
            .flush_uploads()
            .expect("flush")
            .expect("the creation upload"),
    );
    env.device().maintain().expect("maintain");
    assert_eq!(staging(env.device()), (0, 0), "staging after the flush");

    let new = argb_gradient(256, 64, 2);
    let damage = [
        Rect::from_edges(0, 0, 64, 16).expect("a rect"),
        Rect::from_edges(128, 40, 192, 56).expect("a rect"),
    ];
    renderer
        .update_texture(&texture, &damage, new.stride, &new.bytes)
        .expect("an update");
    // The rows of the damage only: 2 rectangles of 16 rows of 64 pixels.
    assert_eq!(staging(env.device()), (1, 2 * 16 * 64 * 4));

    let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, false);
    let updated = Image8::from_fn(256, 64, Fourcc::ARGB8888, |x, y| {
        let (xi, yi) = (x as i32, y as i32);
        let inside = damage
            .iter()
            .any(|r| (r.left()..r.right()).contains(&xi) && (r.top()..r.bottom()).contains(&yi));
        if inside {
            new.rgba(x, y)
        } else {
            old.rgba(x, y)
        }
    });
    check(
        &env,
        "damage only",
        &one_to_one_reference(&updated, false),
        &actual,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((texture, renderer, second));
    env.finish();
}

/// B1-02: overlapping damage (Smithay does not merge it) is staged as disjoint rectangles,
/// each texel of its union once: one copy must not write a texel twice
/// (VUID-vkCmdCopyBufferToImage-pRegions-12483), which validation does not report.
#[test]
fn update_texture_with_overlapping_damage_stages_each_texel_once() {
    let env = GpuTestEnv::new("update_texture_with_overlapping_damage_stages_each_texel_once");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let old = argb_gradient(256, 64, 1);
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(256, 64),
            old.stride,
            &old.bytes,
        )
        .expect("a texture");
    wait(
        &renderer
            .flush_uploads()
            .expect("flush")
            .expect("the creation upload"),
    );
    env.device().maintain().expect("maintain");
    assert_eq!(staging(env.device()), (0, 0), "staging after the flush");

    let new = argb_gradient(256, 64, 2);
    let damage = [
        Rect::from_edges(0, 0, 64, 16).expect("a rect"),
        Rect::from_edges(0, 0, 64, 16).expect("a rect"),
        Rect::from_edges(32, 8, 96, 24).expect("a rect"),
    ];
    renderer
        .update_texture(&texture, &damage, new.stride, &new.bytes)
        .expect("an update");
    // The union once: two 64x16 rectangles that share 32x8 pixels.
    assert_eq!(staging(env.device()), (1, (1024 + 1024 - 256) * 4));

    let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, false);
    let updated = Image8::from_fn(256, 64, Fourcc::ARGB8888, |x, y| {
        let (xi, yi) = (x as i32, y as i32);
        let inside = damage
            .iter()
            .any(|r| (r.left()..r.right()).contains(&xi) && (r.top()..r.bottom()).contains(&yi));
        if inside {
            new.rgba(x, y)
        } else {
            old.rgba(x, y)
        }
    });
    check(
        &env,
        "overlapping damage",
        &one_to_one_reference(&updated, false),
        &actual,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((texture, renderer, second));
    env.finish();
}

/// Records a frame that fails at submit, before the queue sees it: it waits for a fence
/// that cannot be imported (a pipe, refused before Vulkan sees it).
fn fail_a_frame(env: &GpuTestEnv, renderer: &mut Renderer) {
    let buffer =
        env.buffers()
            .allocate_default(env.device(), 8, 8, Fourcc::ARGB8888, GbmUsage::Rendering);
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(8, 8)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let (read, write) = std::io::pipe().expect("a pipe");
    let before = env.device().last_submitted();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(DrawOp::Clear {
        color: Premultiplied([0.0, 0.0, 1.0, 1.0]),
        at: vec![full(8, 8)],
    });
    frame.wait_for(SyncFile::from_fd(read.into()));
    assert!(
        frame.finish(EncodeDamage::Full, &sdr()).is_err(),
        "a pipe is not a sync_file"
    );
    drop(write);
    assert_eq!(env.device().last_submitted(), before, "nothing was queued");
}

/// Uploads recorded into a submission that fails before the queue accepts it are recorded
/// again by the next one: created and updated textures keep their pixels.
#[test]
fn uploads_survive_a_failed_submission() {
    let env = GpuTestEnv::new("uploads_survive_a_failed_submission");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let first = argb_gradient(24, 20, 3);
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(24, 20),
            first.stride,
            &first.bytes,
        )
        .expect("a texture");

    fail_a_frame(&env, &mut renderer);
    assert_eq!(staging(env.device()).0, 1, "the upload is still pending");
    let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, false);
    check(
        &env,
        "created",
        &one_to_one_reference(&first, false),
        &actual,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));

    let newer = argb_gradient(24, 20, 77);
    let damage = Rect::from_edges(2, 6, 18, 14).expect("a rect");
    renderer
        .update_texture(&texture, &[damage], newer.stride, &newer.bytes)
        .expect("an update");
    fail_a_frame(&env, &mut renderer);
    fail_a_frame(&env, &mut renderer);
    let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, false);
    env.device().maintain().expect("maintain");
    assert_eq!(staging(env.device()), (0, 0), "staging after the frame");
    let updated = Image8::from_fn(24, 20, Fourcc::ARGB8888, |x, y| {
        if (2..18).contains(&x) && (6..14).contains(&y) {
            newer.rgba(x, y)
        } else {
            first.rgba(x, y)
        }
    });
    check(
        &env,
        "updated",
        &one_to_one_reference(&updated, false),
        &actual,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((texture, renderer, second));
    env.finish();
}

#[test]
fn stride_padding() {
    let env = GpuTestEnv::new("stride_padding");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let image = argb_gradient(20, 12, 5);
    let stride = 20 * 4 + 44;
    let padded: Vec<u8> = image
        .bytes
        .chunks(image.stride as usize)
        .flat_map(|row| row.iter().copied().chain([0xab; 44]))
        .collect();
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(20, 12),
            stride,
            &padded,
        )
        .expect("a texture");
    let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, false);
    check(
        &env,
        "padded rows",
        &one_to_one_reference(&image, false),
        &actual,
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((texture, renderer, second));
    env.finish();
}

#[test]
fn xrgb_alpha_ignored() {
    let env = GpuTestEnv::new("xrgb_alpha_ignored");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let image = shm_gradient();
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Xrgb8888,
            support::buffer_size(16, 16),
            image.stride,
            &image.bytes,
        )
        .expect("a texture");
    assert!(texture.opaque());
    // Blended over red: X bytes of 0 would let the red through if they counted as alpha.
    let actual = draw_one_to_one(&env, &second, &mut renderer, &texture, true);
    let expected = one_to_one_reference(&image, true);
    assert_eq!(
        expected.rgba(3, 5),
        [48, 80, 64, 255],
        "the reference is opaque"
    );
    check(&env, "xrgb over red", &expected, &actual, &[]).unwrap_or_else(|e| panic!("{e}"));
    drop((texture, renderer, second));
    env.finish();
}

#[test]
fn flush_uploads_without_frame_frees_staging() {
    let env = GpuTestEnv::new("flush_uploads_without_frame_frees_staging");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    assert!(
        renderer.flush_uploads().expect("flush").is_none(),
        "nothing pending"
    );
    let image = argb_gradient(64, 16, 3);
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(64, 16),
            image.stride,
            &image.bytes,
        )
        .expect("a texture");
    let (count, bytes) = staging(env.device());
    assert_eq!(count, 1);
    assert!(bytes >= 64 * 16 * 4, "{bytes} staged bytes");
    let fence = renderer
        .flush_uploads()
        .expect("flush")
        .expect("the upload");
    wait(&fence);
    env.device().maintain().expect("maintain");
    assert_eq!(staging(env.device()), (0, 0), "staging after the flush");
    assert!(
        renderer.flush_uploads().expect("flush").is_none(),
        "nothing pending after the flush"
    );
    drop((texture, renderer));
    env.finish();
}

// ---------------------------------------------------------------------------------------
// Client buffers fast-cleared by another device (S1 step 7)

/// S1 step 7 through the domain API: the independent device, as a client, fast-clears
/// RC_CCS and RC_CCS_CC buffers (ARGB8888 and XRGB8888) and draws a rectangle; A samples
/// them with `import_texture` and encodes them into a LINEAR target that B reads back.
///
/// That the clears were fast is proven like S1: for each case, a child process of this
/// test runs the same case with `INTEL_DEBUG=perf` and must report no declined fast clear
/// while the client renders; a control child whose clear ANV must decline (a partial render
/// area) shows that declines reach the parent.
#[test]
fn sample_fast_cleared_client_buffers_rc_ccs_and_cc() {
    if let Some(case) = probe::case_from_env() {
        probe::serve(case);
        return;
    }
    // This test specifically verifies Intel DG2 RC_CCS / RC_CCS_CC fast clears via
    // INTEL_DEBUG=perf; skip cleanly when the active GPU does not advertise both modifiers.
    {
        let env = GpuTestEnv::new("sample_fast_cleared_client_buffers_rc_ccs_and_cc_probe");
        let render = env.device().formats().render_modifiers(Fourcc::ARGB8888);
        let has_dg2_ccs = render
            .iter()
            .any(|m| m.modifier == Modifier(0x0100_0000_0000_000a))
            && render
                .iter()
                .any(|m| m.modifier == Modifier(0x0100_0000_0000_000c));
        env.finish();
        if !has_dg2_ccs {
            eprintln!("skipping DG2 RC_CCS/RC_CCS_CC fast-clear proof: GPU lacks both modifiers");
            return;
        }
    }
    // The probe children run first, while this process holds no GPU slot and no device:
    // each child takes a slot of its own under the machine-wide limit.
    let mut failures: Vec<String> = probe::inherited_intel_debug().into_iter().collect();
    let control = probe::run(probe::Case::Control);
    println!("fast-clear control: {control}");
    if !control.completed || control.declines.is_empty() {
        failures.push(format!(
            "fast-clear control: a partial clear must be declined visibly, or INTEL_DEBUG=perf \
             cannot prove fast clears: {control}"
        ));
    }
    for case in probe::Case::clients() {
        let outcome = probe::run(case);
        println!("fast-clear probe {case}: {outcome}");
        if !outcome.completed || !outcome.failures.is_empty() {
            failures.push(format!("fast-clear probe {case}: {outcome}"));
        } else if !outcome.declines.is_empty() {
            failures.push(format!(
                "{case}: the client's clear was not fast: {}",
                outcome.declines.join(" | ")
            ));
        }
    }
    let env = GpuTestEnv::new("sample_fast_cleared_client_buffers_rc_ccs_and_cc");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    for case in probe::Case::clients() {
        failures.extend(sample_client(&env, &second, &mut renderer, case).err());
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// The size of the fast-cleared client buffers: larger than 256x256 (the plan's margin
/// against ANV's slow clears of small surfaces on other generations).
const FAST_CLEAR_SIZE: u32 = 512;
/// The background under the client; exact 8-bit codes (32, 64, 96).
const BACKGROUND: Premultiplied = Premultiplied([32.0 / 255.0, 64.0 / 255.0, 96.0 / 255.0, 1.0]);

/// One case of step 7: the client renders `case`, A samples it over the background into a
/// LINEAR target, B reads the target back. The client's clear color may be converted to
/// either neighboring code (0.5 of 255 is a tie), so every pixel may be off by one.
fn sample_client(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    case: probe::Case,
) -> Result<(), String> {
    let probe::Case::Client {
        modifier,
        format,
        clear,
    } = case
    else {
        unreachable!("clients only")
    };
    let size = FAST_CLEAR_SIZE;
    let client_buffer = env
        .buffers()
        .allocate(size, size, format, modifier, GbmUsage::Rendering);
    let target_buffer = env.buffers().allocate_default(
        env.device(),
        size,
        size,
        Fourcc::ARGB8888,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &target_buffer);
    let mut scene = renderer
        .create_scene(frame_size(size as i32, size as i32))
        .expect("a scene");
    let mut backdrops = Backdrops::new();
    probe::client_begins();
    let written = with_desc(&client_buffer, |d| {
        second.produce_fast_cleared(d, clear, CLIENT_RECT)
    });
    probe::client_ends();
    let client = with_desc(&client_buffer, |d| renderer.import_texture(d))
        .map_err(|e| format!("{case}: import_texture: {e}"))?;
    /// The client 1:1 over the background.
    fn ops<T>(tex: T) -> Vec<DrawOp<T>> {
        let s = FAST_CLEAR_SIZE as i32;
        vec![
            DrawOp::Clear {
                color: BACKGROUND,
                at: vec![full(s, s)],
            },
            DrawOp::Texture {
                tex,
                draw: one_to_one(s, s, full(s, s)),
                damage: vec![full(s, s)],
                blend: true,
            },
        ]
    }
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.wait_for(written);
    for op in ops(client) {
        frame.record(op);
    }
    wait(
        &frame
            .finish(EncodeDamage::Full, &sdr())
            .map_err(|e| format!("{case}: the frame: {e}"))?,
    );
    let actual = target_image(second, &target_buffer);
    let client_ref = RefTexture {
        image: client_pixels(size, size, clear, format),
    };
    let expected = reference(
        size,
        size,
        Fourcc::ARGB8888,
        &[(ops(client_ref), EncodeDamage::Full)],
    );
    support::check_within(
        env,
        &format!("sample {case}"),
        &expected,
        &actual,
        support::PLUS_MINUS_1,
    )
}

/// The fast-clear proof: a child process of this test binary runs one case with
/// `INTEL_DEBUG=perf` (this process's environment is never changed). ANV then logs its
/// performance warnings to stderr (`enable_debug_logging`), each warning site once per
/// process, so every case gets its own child. The child marks on stderr where the client
/// renders; the parent collects ANV's declined fast clears and lost aux surfaces between
/// the marks.
///
/// Only the client clears in the child (the renderer's clears are draws), so a declined
/// clear between the marks is the client's.
mod probe {
    use std::fmt;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use koke_gpu::testing::GpuTestEnv;
    use koke_gpu::{ForeignUsage, Fourcc, Load, Modifier, PxRect, Target};
    use koke_render::Renderer;

    use super::support::{wait, with_desc};

    const TEST: &str = "sample_fast_cleared_client_buffers_rc_ccs_and_cc";
    /// Set on the child only: the case to run.
    const CASE_VAR: &str = "KOKE_RENDER_FAST_CLEAR_PROBE";
    const BEGIN_MARK: &str = "KOKE-RENDER-PROBE-CLIENT-BEGIN";
    const END_MARK: &str = "KOKE-RENDER-PROBE-CLIENT-END";
    const FAILURE_MARK: &str = "KOKE-RENDER-PROBE-FAILURE ";
    const DONE_MARK: &str = "KOKE-RENDER-PROBE-DONE";
    /// Every way anv_can_fast_clear_color (anv_image.c) reports declining a fast clear.
    const NOT_FAST: [&str; 3] = ["Slow clearing", "Not fast clearing", "Don't fast-clear"];
    /// Every way anv_image.c reports a color image without its aux surface.
    const AUX_LOST: [&str; 2] = ["Skipping aux", "Disabling aux"];
    /// How long the parent waits for a child, in 50 ms steps: 11 minutes, the child's wait
    /// for a GPU slot (at most 10 minutes) and its case. nextest ends the whole test after
    /// 12 minutes anyway.
    const CHILD_POLLS: u32 = 13_200;

    /// One case of the probe.
    #[derive(Copy, Clone, Debug, PartialEq)]
    pub enum Case {
        /// The client fast-clears a buffer with `clear` and draws its rectangle.
        Client {
            modifier: Modifier,
            format: Fourcc,
            clear: [f32; 4],
        },
        /// The renderer's device clears a partial area of an RC_CCS_CC buffer, which ANV
        /// declines to fast-clear.
        Control,
    }

    impl Case {
        /// RC_CCS and RC_CCS_CC in ARGB8888 and XRGB8888 with the plan's clear color; RC_CCS
        /// also with the default clear value (0, 0, 0, 0).
        pub fn clients() -> Vec<Case> {
            let rc_ccs = Modifier(0x0100_0000_0000_000a);
            let rc_ccs_cc = Modifier(0x0100_0000_0000_000c);
            let color = [0.25, 0.5, 0.75, 1.0];
            let mut cases = Vec::new();
            for format in [Fourcc::ARGB8888, Fourcc::XRGB8888] {
                for (modifier, clear) in [(rc_ccs, color), (rc_ccs, [0.0; 4]), (rc_ccs_cc, color)] {
                    cases.push(Case::Client {
                        modifier,
                        format,
                        clear,
                    });
                }
            }
            cases
        }

        fn encode(self) -> String {
            match self {
                Case::Control => "control".to_owned(),
                Case::Client {
                    modifier,
                    format,
                    clear,
                } => {
                    let [r, g, b, a] = clear.map(f32::to_bits);
                    format!("{:x} {:x} {r:x} {g:x} {b:x} {a:x}", modifier.0, format.0)
                }
            }
        }

        fn decode(spec: &str) -> Case {
            if spec == "control" {
                return Case::Control;
            }
            let hex = |s: &str| u64::from_str_radix(s, 16).expect("a hex field");
            let fields: Vec<u64> = spec.split_whitespace().map(hex).collect();
            let [modifier, format, r, g, b, a] = fields[..] else {
                panic!("malformed {CASE_VAR}: {spec}");
            };
            let color = |bits: u64| f32::from_bits(bits as u32);
            Case::Client {
                modifier: Modifier(modifier),
                format: Fourcc(format as u32),
                clear: [color(r), color(g), color(b), color(a)],
            }
        }
    }

    impl fmt::Display for Case {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Case::Control => write!(f, "control"),
                Case::Client {
                    modifier,
                    format,
                    clear,
                } => {
                    let name = if modifier.0 == 0x0100_0000_0000_000c {
                        "RC_CCS_CC"
                    } else {
                        "RC_CCS"
                    };
                    let [a, b, c, d] = format.0.to_le_bytes().map(char::from);
                    write!(f, "{name}/{a}{b}{c}{d}/clear {clear:?}")
                }
            }
        }
    }

    /// The case when this process is a probe child.
    pub fn case_from_env() -> Option<Case> {
        std::env::var(CASE_VAR).ok().map(|spec| Case::decode(&spec))
    }

    /// The probe child sets `INTEL_DEBUG=perf` itself. Any inherited value (`noccs`,
    /// `nofc`, ...) would change what the parent's clears and samples exercise.
    pub fn inherited_intel_debug() -> Option<String> {
        let value = std::env::var_os("INTEL_DEBUG").filter(|v| !v.is_empty())?;
        Some(format!(
            "INTEL_DEBUG={value:?} is inherited; this test runs without it (the probe child \
             sets its own)"
        ))
    }

    /// Marks the start of the client's work on stderr, where ANV logs.
    pub fn client_begins() {
        eprintln!("{BEGIN_MARK}");
    }

    /// Marks the end of the client's work on stderr.
    pub fn client_ends() {
        eprintln!("{END_MARK}");
    }

    /// In the child: runs `case` on devices of its own, in a GPU slot of its own (the
    /// parent holds none while its children run).
    pub fn serve(case: Case) {
        let env = GpuTestEnv::new(&format!("{TEST}-probe"));
        let second = env.second_device();
        let mut renderer = Renderer::new(env.device()).expect("a renderer");
        let result = match case {
            Case::Control => {
                control(&env);
                Ok(())
            }
            Case::Client { .. } => super::sample_client(&env, &second, &mut renderer, case),
        };
        if let Err(failure) = result {
            println!("{FAILURE_MARK}{failure}");
        }
        drop((renderer, second));
        env.finish();
        println!("{DONE_MARK}");
    }

    /// A clear that ANV must decline to make fast: a partial render area.
    fn control(env: &GpuTestEnv) {
        let size = super::FAST_CLEAR_SIZE;
        let buffer = env.buffers().allocate(
            size,
            size,
            Fourcc::ARGB8888,
            Modifier(0x0100_0000_0000_000c),
            koke_gpu::testing::GbmUsage::Rendering,
        );
        let device = env.device();
        let image = with_desc(&buffer, |d| {
            device.import_dmabuf(d, ForeignUsage::RenderTarget)
        })
        .expect("the control buffer");
        client_begins();
        let mut s = device.begin_submission().expect("a submission");
        let area = PxRect {
            x: 8,
            y: 8,
            width: size - 16,
            height: size - 16,
        };
        drop(
            s.render(
                Target::Foreign(&image),
                Load::Clear([0.25, 0.5, 0.75, 1.0]),
                area,
                &[],
            )
            .expect("the partial clear"),
        );
        let fence = s.submit().expect("the control submission");
        client_ends();
        wait(&fence);
    }

    /// What a probe child reported.
    pub struct Outcome {
        /// The child exited successfully after finishing (zero validation messages).
        pub completed: bool,
        /// ANV's declined fast clears and lost aux surfaces while the client rendered
        /// (deduplicated).
        pub declines: Vec<String>,
        /// The child's failed comparisons.
        pub failures: Vec<String>,
        status: String,
        tail: String,
    }

    impl fmt::Display for Outcome {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                f,
                "{}, completed {}, failures {:?}, declines {:?}",
                self.status, self.completed, self.failures, self.declines
            )?;
            if !self.completed {
                write!(f, "; output tail:\n{}", self.tail)?;
            }
            Ok(())
        }
    }

    /// Runs this test binary as a child with `INTEL_DEBUG=perf` and `case`. The child
    /// inherits `KOKEWM_LOCK_DIR`, so it waits for a GPU slot like any GPU test.
    pub fn run(case: Case) -> Outcome {
        let dir = output_dir(&case);
        let (out, err) = (dir.join("stdout"), dir.join("stderr"));
        let file = |p: &PathBuf| std::fs::File::create(p).expect("a probe output file");
        let exe = std::env::current_exe().expect("the test binary");
        let mut child = Command::new(exe)
            .args([TEST, "--exact", "--nocapture", "--test-threads=1"])
            .env(CASE_VAR, case.encode())
            .env("INTEL_DEBUG", "perf")
            .stdin(Stdio::null())
            .stdout(file(&out))
            .stderr(file(&err))
            .spawn()
            .expect("spawning the probe child");
        let mut status = None;
        for _ in 0..CHILD_POLLS {
            status = child.try_wait().expect("waitpid");
            if status.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let status = match status {
            Some(s) => s.to_string(),
            None => {
                let _ = child.kill();
                let _ = child.wait();
                "killed after 11 minutes".to_owned()
            }
        };
        let stdout = std::fs::read_to_string(&out).unwrap_or_default();
        let stderr = std::fs::read_to_string(&err).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        let mut declines: Vec<String> = stderr
            .lines()
            .skip_while(|l| !l.contains(BEGIN_MARK))
            .take_while(|l| !l.contains(END_MARK))
            .filter(|l| NOT_FAST.iter().chain(&AUX_LOST).any(|m| l.contains(m)))
            .map(|l| l.trim().to_owned())
            .collect();
        declines.sort();
        declines.dedup();
        let marked = stderr.contains(BEGIN_MARK) && stderr.contains(END_MARK);
        let tail: Vec<&str> = stdout.lines().chain(stderr.lines()).collect();
        Outcome {
            completed: status == "exit status: 0" && marked && stdout.contains(DONE_MARK),
            declines,
            failures: stdout
                .lines()
                .filter_map(|l| l.strip_prefix(FAILURE_MARK))
                .map(str::to_owned)
                .collect(),
            status,
            tail: tail[tail.len().saturating_sub(40)..].join("\n"),
        }
    }

    /// A new directory under TMPDIR for the outputs of one child.
    fn output_dir(case: &Case) -> PathBuf {
        let name: String = case
            .encode()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let dir =
            std::env::temp_dir().join(format!("koke-render-probe-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the probe directory");
        dir
    }
}

// ---------------------------------------------------------------------------------------
// Churn and measurement

#[test]
fn churn_textures_and_scenes_back_to_baseline() {
    let mut env = GpuTestEnv::new("churn_textures_and_scenes_back_to_baseline");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let pixels = argb_gradient(32, 32, 7);
    let iteration = |env: &GpuTestEnv, renderer: &mut Renderer, i: usize| {
        let mods = device_modifiers(env.device(), Fourcc::ARGB8888);
        let (name, modifier) = &mods[i % mods.len()];
        let target_buffer = env.buffers().allocate_with_fallback(
            32,
            32,
            Fourcc::ARGB8888,
            *modifier,
            GbmUsage::Rendering,
        );
        let client_buffer = env.buffers().allocate_default(
            env.device(),
            32,
            32,
            Fourcc::XRGB8888,
            GbmUsage::Rendering,
        );
        let target = import_target(renderer, &target_buffer);
        let client = with_desc(&client_buffer, |d| renderer.import_texture(d))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let shm = renderer
            .texture_from_pixels(
                ShmFormat::Argb8888,
                support::buffer_size(32, 32),
                pixels.stride,
                &pixels.bytes,
            )
            .expect("a shm texture");
        renderer
            .update_texture(
                &shm,
                &[Rect::from_edges(0, 0, 8, 8).expect("a rect")],
                pixels.stride,
                &pixels.bytes,
            )
            .expect("an update");
        let mut scene = renderer.create_scene(frame_size(32, 32)).expect("a scene");
        let mut backdrops = Backdrops::new();
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        for tex in [client, shm] {
            frame.record(DrawOp::Texture {
                tex,
                draw: one_to_one(32, 32, full(32, 32)),
                damage: vec![full(32, 32)],
                blend: true,
            });
        }
        wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("a frame"));
    };
    iteration(&env, &mut renderer, 0);
    let baseline = env.baseline();
    for i in 0..40 {
        iteration(&env, &mut renderer, i);
    }
    env.assert_back_to(&baseline);
    drop(renderer);
    env.finish();
}

/// The statistics of the timing measurements: spreads, frame budgets and bandwidth; and the
/// build they ran in.
mod timing {
    use std::fmt;
    use std::path::Path;
    use std::time::Duration;

    /// The refresh rates whose frame times a measurement is compared with.
    pub const BUDGETS_HZ: [u32; 2] = [60, 144];

    /// A series of durations: its size, and its smallest, median, 99th percentile and
    /// largest (nearest rank).
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub struct Spread {
        pub n: usize,
        pub min: Duration,
        pub p50: Duration,
        pub p99: Duration,
        pub max: Duration,
    }

    impl Spread {
        /// The spread of `samples`; `None` if there are none.
        pub fn of(samples: &[Duration]) -> Option<Self> {
            let mut sorted = samples.to_vec();
            sorted.sort_unstable();
            let last = sorted.len().checked_sub(1)?;
            let at = |q: f64| sorted[(last as f64 * q).round() as usize];
            Some(Self {
                n: sorted.len(),
                min: at(0.0),
                p50: at(0.5),
                p99: at(0.99),
                max: at(1.0),
            })
        }

        /// The p50 and p99 as shares of the frame time at each of [`BUDGETS_HZ`].
        pub fn budgets(&self) -> String {
            BUDGETS_HZ
                .map(|hz| {
                    format!(
                        "p50 {:.1}% / p99 {:.1}% of {hz} Hz",
                        budget_percent(self.p50, hz),
                        budget_percent(self.p99, hz)
                    )
                })
                .join(", ")
        }
    }

    impl fmt::Display for Spread {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            let ms = |d: Duration| d.as_secs_f64() * 1e3;
            write!(
                f,
                "n {}: min {:.3} ms, p50 {:.3} ms, p99 {:.3} ms, max {:.3} ms",
                self.n,
                ms(self.min),
                ms(self.p50),
                ms(self.p99),
                ms(self.max)
            )
        }
    }

    /// The share of the frame time at `hz` that `d` takes, in percent.
    pub fn budget_percent(d: Duration, hz: u32) -> f64 {
        d.as_secs_f64() * f64::from(hz) * 100.0
    }

    /// `bytes` moved in `d`, in GB/s (10^9 bytes a second).
    pub fn gigabytes_per_second(bytes: u64, d: Duration) -> f64 {
        bytes as f64 / d.as_secs_f64() / 1e9
    }

    /// The build of the test binary at `test_binary`, for a measurement's record: its Cargo
    /// profile, from the binary's directory (`target/<profile>/deps/`; `debug` for dev and
    /// test), and whether `debug_assertions` are on.
    pub fn describe_build(test_binary: &Path, debug_assertions: bool) -> String {
        let profile = test_binary
            .parent()
            .filter(|dir| dir.ends_with("deps"))
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(|name| name.to_str());
        let profile = match profile {
            Some("debug") => "`debug` (dev/test: this workspace's crates unoptimized, so the \
                              CPU times are not a release build's)"
                .to_owned(),
            Some(name) => format!("`{name}`"),
            None => "unknown".to_owned(),
        };
        let assertions = if debug_assertions { "on" } else { "off" };
        format!("Cargo profile {profile}, debug assertions {assertions}")
    }

    mod tests {
        use std::path::Path;
        use std::time::Duration;

        use super::{Spread, budget_percent, describe_build, gigabytes_per_second};

        const MS: Duration = Duration::from_millis(1);

        #[test]
        fn spread_takes_the_nearest_ranks() {
            let samples: Vec<Duration> = (0..=100).rev().map(|i| MS * i).collect();
            let spread = Spread::of(&samples).expect("samples");
            assert_eq!(
                spread,
                Spread {
                    n: 101,
                    min: Duration::ZERO,
                    p50: MS * 50,
                    p99: MS * 99,
                    max: MS * 100,
                }
            );
            assert_eq!(
                spread.to_string(),
                "n 101: min 0.000 ms, p50 50.000 ms, p99 99.000 ms, max 100.000 ms"
            );
            assert_eq!(Spread::of(&[]), None);
        }

        #[test]
        fn budgets_are_shares_of_the_frame_time() {
            let half_of_60_hz = Duration::from_secs(1) / 120;
            assert!((budget_percent(half_of_60_hz, 60) - 50.0).abs() < 1e-4);
            assert!((budget_percent(half_of_60_hz, 144) - 120.0).abs() < 1e-4);
            let spread = Spread::of(&[half_of_60_hz]).expect("a sample");
            assert_eq!(
                spread.budgets(),
                "p50 50.0% / p99 50.0% of 60 Hz, p50 120.0% / p99 120.0% of 144 Hz"
            );
        }

        #[test]
        fn bandwidth_is_bytes_per_second_in_gigabytes() {
            let gbs = gigabytes_per_second(331_776_000, MS * 3);
            assert!((gbs - 110.592).abs() < 1e-9, "{gbs}");
        }

        #[test]
        fn a_build_is_named_by_the_profile_directory_of_its_test_binary() {
            assert_eq!(
                describe_build(Path::new("/w/target/debug/deps/gpu_tests-0123"), true),
                "Cargo profile `debug` (dev/test: this workspace's crates unoptimized, so the \
                 CPU times are not a release build's), debug assertions on"
            );
            assert_eq!(
                describe_build(Path::new("/w/target/release/deps/gpu_tests-0123"), false),
                "Cargo profile `release`, debug assertions off"
            );
            assert_eq!(
                describe_build(Path::new("/w/debug/gpu_tests"), true),
                "Cargo profile unknown, debug assertions on"
            );
        }
    }
}

/// The bytes a frame of [`record_4k_scene`] reads and writes per pixel: the clear writes
/// the FP16 scene (8); the one texture over each pixel is read (4) and blended over the
/// scene (8 read, 8 written); the encode reads the scene (8) and writes the target (4). An
/// estimate: caches, compression (CCS) and sampling footprints are left out.
const FRAME_BYTES_PER_PIXEL: u64 = 8 + (4 + 8 + 8) + (8 + 4);

/// Records the measured 4K frame: a clear and the 8 `textures` of 960x1080 tiled 4x2 over
/// 3840x2160, blended, all with full damage.
fn record_4k_scene(frame: &mut FrameRecorder<'_>, textures: &[koke_render::Texture]) {
    let whole = full(3840, 2160);
    frame.record(DrawOp::Clear {
        color: CLEAR_8BIT,
        at: vec![whole],
    });
    for (i, tex) in textures.iter().enumerate() {
        let (col, row) = (i as i32 % 4, i as i32 / 4);
        let dst = rect(col * 960, row * 1080, (col + 1) * 960, (row + 1) * 1080);
        frame.record(DrawOp::Texture {
            tex: tex.clone(),
            draw: one_to_one(960, 1080, dst),
            damage: vec![whole],
            blend: true,
        });
    }
}

/// The GPU time and bandwidth of a 4K FP16 frame (M1a acceptance 7), without validation
/// (`GpuTestEnv::for_timing`; the validated tests above check the same operations): after
/// a warm-up, frames of [`record_4k_scene`] encoded in full into an ARGB8888 RC_CCS_CC
/// target, (a) one at a time, for the CPU time of a frame and the time from `finish()`
/// (an upper bound of the GPU time) and from its return to the fence, and (b) two in
/// flight, for the interval between completions. Writes `result.txt` to the test's
/// artifact directory, with the build ([`timing::describe_build`]; nextest's
/// `--cargo-profile release` gives the CPU times of an optimized build); the census must
/// come back to its baseline.
#[test]
#[ignore = "heavy: a 4K measurement; run with --run-ignored only after asking the user"]
#[allow(
    clippy::disallowed_methods,
    reason = "the measurement needs wall time; there is no Clock to inject"
)]
fn measure_4k_fp16_frame() {
    use std::time::Instant;

    use timing::{BUDGETS_HZ, Spread, describe_build, gigabytes_per_second};

    const WARM_UP: usize = 30;
    const FRAMES: usize = 600;
    let (w, h) = (3840, 2160);
    let mut env = GpuTestEnv::for_timing("measure_4k_fp16_frame");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mods = device_modifiers(env.device(), Fourcc::ARGB8888);
    let (modifier_name, modifier) = mods.last().expect("a render modifier").clone();
    let buffer = env.buffers().allocate_with_fallback(
        w as u32,
        h as u32,
        Fourcc::ARGB8888,
        modifier,
        GbmUsage::ScanoutRendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tile = argb_gradient(960, 1080, 11);
    let textures: Vec<_> = (0..8)
        .map(|_| {
            renderer
                .texture_from_pixels(
                    ShmFormat::Argb8888,
                    support::buffer_size(960, 1080),
                    tile.stride,
                    &tile.bytes,
                )
                .expect("a texture")
        })
        .collect();
    for _ in 0..WARM_UP {
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        record_4k_scene(&mut frame, &textures);
        wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("a frame"));
    }
    let baseline = env.baseline();

    let mut cpu = Vec::with_capacity(FRAMES);
    let mut to_signal = Vec::with_capacity(FRAMES);
    let mut after_finish = Vec::with_capacity(FRAMES);
    for _ in 0..FRAMES {
        let start = Instant::now();
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        record_4k_scene(&mut frame, &textures);
        let finishing = Instant::now();
        let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("a frame");
        let finished = Instant::now();
        wait(&fence);
        let signaled = Instant::now();
        cpu.push(finished - start);
        to_signal.push(signaled - finishing);
        after_finish.push(signaled - finished);
    }

    let mut in_flight = std::collections::VecDeque::with_capacity(2);
    let mut completed = Vec::with_capacity(FRAMES);
    for _ in 0..FRAMES {
        if in_flight.len() == 2 {
            wait(&in_flight.pop_front().expect("two frames in flight"));
            completed.push(Instant::now());
        }
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        record_4k_scene(&mut frame, &textures);
        in_flight.push_back(frame.finish(EncodeDamage::Full, &sdr()).expect("a frame"));
    }
    for fence in in_flight {
        wait(&fence);
        completed.push(Instant::now());
    }
    let intervals: Vec<_> = completed.windows(2).map(|t| t[1] - t[0]).collect();

    let spread = |samples: &[_]| Spread::of(samples).expect("measured frames");
    let (cpu, to_signal, after_finish) = (spread(&cpu), spread(&to_signal), spread(&after_finish));
    let intervals = spread(&intervals);
    let frame_bytes = FRAME_BYTES_PER_PIXEL * (w * h) as u64;
    let info = env.device().info();
    let (major, minor, patch) = info.api_version;
    let budgets = BUDGETS_HZ
        .map(|hz| format!("{hz} Hz {:.3} ms", 1e3 / f64::from(hz)))
        .join(", ");
    let build = describe_build(
        &std::env::current_exe().unwrap_or_default(),
        cfg!(debug_assertions),
    );
    let result = format!(
        "measure_4k_fp16_frame (M1a acceptance 7)\n\
         device: {} ({}, Vulkan {major}.{minor}.{patch}); validation off\n\
         build: {build}\n\
         frame: {w}x{h} FP16 scene, full damage: a clear and 8 blended 960x1080 textures; \
         encoded in full into ARGB8888 {modifier_name}\n\
         {WARM_UP} warm-up frames, then {FRAMES} frames each way\n\
         budgets: {budgets}\n\
         (a) one frame at a time\n  \
         CPU, frame() to the return of finish(): {cpu}\n    {}\n  \
         finish() to the fence (an upper bound of the GPU time): {to_signal}\n    {}\n  \
         the return of finish() to the fence (about the GPU time; finish() ends with the \
         submission): {after_finish}\n    {}\n\
         (b) two frames in flight\n  \
         interval between completions (the larger of the CPU and GPU time): {intervals}\n    \
         {}\n\
         bandwidth estimate, {FRAME_BYTES_PER_PIXEL} bytes per pixel ({:.1} MB per frame): \
         {:.1} GB/s at the p50 of (b), at least {:.1} GB/s at the p50 of finish() to the \
         fence\n",
        info.name,
        info.driver,
        cpu.budgets(),
        to_signal.budgets(),
        after_finish.budgets(),
        intervals.budgets(),
        frame_bytes as f64 / 1e6,
        gigabytes_per_second(frame_bytes, intervals.p50),
        gigabytes_per_second(frame_bytes, to_signal.p50),
    );
    let path = env.artifact_dir().join("result.txt");
    std::fs::write(&path, &result)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{result}");

    env.assert_back_to(&baseline);
    drop((textures, scene, target, renderer));
    env.finish();
}

/// G-R3 (M1b plan 2.2): the GPU time of a 4K split frame, without validation
/// (`GpuTestEnv::for_timing`; `split::invert_split_pass_matches_the_reference_in_one_submit`
/// checks the same operations). The split frame is [`record_4k_scene`], a capture of the
/// whole scene inverted, and its backdrop drawn back over the whole scene; the plain frame
/// is M1a's [`record_4k_scene`] alone. Both encode in full into an ARGB8888 RC_CCS_CC target.
/// A split frame's key lives until the next split frame's `finish()`, which reuses its image
/// (a backdrop captured every frame, in the steady state: one EffectCache image throughout).
/// After a warm-up, the two kinds of frame alternate one at a time; each is timed from the
/// return of `finish()` to its fence (about the GPU time, as in `measure_4k_fp16_frame`).
/// Writes `result.txt` and asserts the gate: the split frame's p50 at most 1 ms above the
/// plain frame's.
#[test]
#[ignore = "heavy: a 4K measurement; run with --run-ignored only after asking the user"]
#[allow(
    clippy::disallowed_methods,
    reason = "the measurement needs wall time; there is no Clock to inject"
)]
fn measure_split_4k() {
    use std::time::Instant;

    use koke_render::ops::BackdropEffect;
    use timing::{Spread, describe_build};

    const WARM_UP: usize = 30;
    const FRAMES: usize = 300;
    const GATE_MS: f64 = 1.0;
    let (w, h) = (3840, 2160);
    let mut env = GpuTestEnv::for_timing("measure_split_4k");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mods = device_modifiers(env.device(), Fourcc::ARGB8888);
    let (modifier_name, modifier) = mods.last().expect("a render modifier").clone();
    let buffer = env.buffers().allocate_with_fallback(
        w as u32,
        h as u32,
        Fourcc::ARGB8888,
        modifier,
        GbmUsage::ScanoutRendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tile = argb_gradient(960, 1080, 11);
    let textures: Vec<_> = (0..8)
        .map(|_| {
            renderer
                .texture_from_pixels(
                    ShmFormat::Argb8888,
                    support::buffer_size(960, 1080),
                    tile.stride,
                    &tile.bytes,
                )
                .expect("a texture")
        })
        .collect();
    let whole = full(w, h);
    let mut last_split = None;
    // Returns (finish() to the fence, the return of finish() to the fence).
    let mut frame_time = |split: bool| {
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        record_4k_scene(&mut frame, &textures);
        if split {
            let key = frame.capture(whole, BackdropEffect::Invert);
            frame.record(DrawOp::Backdrop {
                key: key.clone(),
                dst: whole,
                damage: vec![whole],
            });
            last_split = Some(key);
        }
        let finishing = Instant::now();
        let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("a frame");
        let finished = Instant::now();
        wait(&fence);
        let signaled = Instant::now();
        (signaled - finishing, signaled - finished)
    };
    for i in 0..2 * WARM_UP {
        frame_time(i % 2 == 1);
    }
    let baseline = env.baseline();
    let (mut plain, mut split) = (Vec::new(), Vec::new());
    for _ in 0..FRAMES {
        plain.push(frame_time(false));
        split.push(frame_time(true));
    }
    assert_eq!(
        support::effect_cache(env.device()).0,
        1,
        "the last split frame reused its backdrop image (no new one waits for maintenance)"
    );
    let spread = |samples: &[(std::time::Duration, std::time::Duration)], gpu: bool| {
        let picked: Vec<_> = samples
            .iter()
            .map(|&(all, after)| if gpu { after } else { all })
            .collect();
        Spread::of(&picked).expect("measured frames")
    };
    let (plain_gpu, split_gpu) = (spread(&plain, true), spread(&split, true));
    let (plain_all, split_all) = (spread(&plain, false), spread(&split, false));
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
    let delta = ms(split_gpu.p50) - ms(plain_gpu.p50);
    let verdict = if delta <= GATE_MS { "pass" } else { "FAIL" };
    let info = env.device().info();
    let result = format!(
        "measure_split_4k (M1b G-R3)\n\
         device: {} ({}); validation off\n\
         build: {}\n\
         frames: {w}x{h} FP16 scene, full damage: a clear and 8 blended 960x1080 textures; \
         split: then the whole scene captured inverted and drawn back; encoded in full into \
         ARGB8888 {modifier_name}\n\
         {WARM_UP} warm-up frames of each, then {FRAMES} of each, alternating\n\
         the return of finish() to the fence (about the GPU time):\n  \
         plain: {plain_gpu}\n  split: {split_gpu}\n\
         finish() to the fence:\n  plain: {plain_all}\n  split: {split_all}\n\
         G-R3: split p50 - plain p50 = {delta:.3} ms (gate: at most {GATE_MS} ms over M1a's \
         0.57 ms): {verdict}\n",
        info.name,
        info.driver,
        describe_build(
            &std::env::current_exe().unwrap_or_default(),
            cfg!(debug_assertions)
        ),
    );
    let path = env.artifact_dir().join("result.txt");
    std::fs::write(&path, &result)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{result}");
    env.assert_back_to(&baseline);
    assert!(delta <= GATE_MS, "G-R3: {delta:.3} ms over the plain frame");
    drop((last_split, backdrops, textures, scene, target, renderer));
    env.finish();
}
