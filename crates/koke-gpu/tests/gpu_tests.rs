// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU tests of koke-gpu (feature `gpu-tests`). Run through `scripts/check-gpu.sh`; every
//! test creates its device through `koke_gpu::testing::GpuTestEnv`, and ends with
//! `GpuTestEnv::finish`, which requires zero validation messages (synchronization
//! validation included).

use std::num::NonZeroU32;

use koke_gpu::testing::{GbmUsage, GpuTestEnv, TestBuffer};
use koke_gpu::{
    Blend, ContractError, DeviceOptions, DmabufPlane, DrmNodeId, Filter, ForeignUsage, Fourcc,
    Geometry, GpuDevice, GpuError, ImageDesc, ImageFormat, ImageUsage, ImportError, Input, Load,
    MemoryCategory, Modifier, OpenError, PipelineDesc, PxRect, QuiesceOutcome, SubmitError,
    SyncError, SyncFile, Target, Validation, census_keys,
};

use support::{
    CLEAR, CLEAR_8BIT, Frames, Frames10, Pipelines, compare, compare_10bit, full, image_desc, quad,
    rgb_modifier, rgb_modifiers, spv, wait,
};

#[path = "gpu_tests/client_formats.rs"]
mod client_formats;
#[path = "gpu_tests/half_float.rs"]
mod half_float;
#[path = "gpu_tests/staging.rs"]
mod staging;

/// Shaders, pipelines, the two frames the dmabuf tests draw, and image comparison.
mod support {
    use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
    use koke_gpu::{
        Blend, Filter, ForeignImage, Fourcc, Geometry, GpuDevice, ImageDesc, ImageFormat,
        ImageUsage, Input, Load, MemoryCategory, Modifier, Pipeline, PipelineDesc, PxRect,
        RenderFence, ShaderCode, SyncFile, Target,
    };

    /// LINEAR, 4_TILED, 4_TILED_DG2_RC_CCS and 4_TILED_DG2_RC_CCS_CC (two planes).
    pub const DG2_MODIFIERS: [(&str, Modifier, u32); 4] = [
        ("LINEAR", Modifier::LINEAR, 1),
        ("4_TILED", Modifier(0x0100_0000_0000_0009), 1),
        ("RC_CCS", Modifier(0x0100_0000_0000_000a), 1),
        ("RC_CCS_CC", Modifier(0x0100_0000_0000_000c), 2),
    ];

    pub fn nvidia(device: &GpuDevice) -> bool {
        device.cache_identity().vendor_id == 0x10de
    }

    pub fn rgb_modifiers(device: &GpuDevice) -> Vec<(String, Modifier, u32)> {
        let render = device.formats().render_modifiers(Fourcc::ARGB8888);
        if nvidia(device) {
            render
                .iter()
                .map(|m| (format!("{:#x}", m.modifier.0), m.modifier, m.planes))
                .collect()
        } else {
            let has = |i: usize| render.iter().any(|m| m.modifier == DG2_MODIFIERS[i].1);
            let slice = if has(2) || has(3) {
                &DG2_MODIFIERS[..]
            } else if has(1) {
                &DG2_MODIFIERS[..2]
            } else {
                &DG2_MODIFIERS[..1]
            };
            slice
                .iter()
                .map(|&(name, modifier, planes)| (name.to_owned(), modifier, planes))
                .collect()
        }
    }

    pub fn rgb_modifier(device: &GpuDevice) -> Modifier {
        rgb_modifiers(device)[0].1
    }

    pub fn clear_modifier(device: &GpuDevice) -> Modifier {
        rgb_modifiers(device).last().expect("an RGB modifier").1
    }

    pub fn storage_format(device: &GpuDevice, format: Fourcc) -> Fourcc {
        if nvidia(device) && format == Fourcc::XRGB2101010 {
            Fourcc::ARGB2101010
        } else {
            format
        }
    }

    pub fn two_plane_buffer(device: &GpuDevice) -> koke_gpu::ExportedDmabuf {
        let (format, modifier) = match rgb_modifiers(device).iter().find(|m| m.2 == 2) {
            Some(&(_, modifier, _)) => (Fourcc::ARGB8888, modifier),
            None => (Fourcc::NV12, Modifier::LINEAR),
        };
        koke_gpu::testing::export_dmabuf(device, format, modifier, 2, (64, 64))
    }

    /// A clear color that FP16 holds exactly.
    pub const CLEAR: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
    /// A clear color of exact 8-bit codes, for 8-bit targets: a float between two codes may
    /// be converted to either of them (Vulkan fundamentals, fixed-point conversion).
    pub const CLEAR_8BIT: [f32; 4] = [128.0 / 255.0, 64.0 / 255.0, 192.0 / 255.0, 1.0];

    /// The share of pixels that may be off by one code, all of them blended (the plan's
    /// tolerance table; koke-render's `reference::Tolerance::BLENDED`).
    pub const MAX_OFF_BY_ONE_FRACTION: f64 = 0.005;

    /// Committed SPIR-V from `shaders/compile.sh`.
    pub fn spv(name: &str) -> ShaderCode<'static> {
        koke_gpu::testing::committed_shader(name)
    }

    pub fn full(size: (u32, u32)) -> PxRect {
        PxRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        }
    }

    /// The push constants of quad.vert with solid.frag or texture.frag: the corners of
    /// `dst` normalized to `size`, texture coordinates and a premultiplied color (texture.frag
    /// uses its alpha as the opacity).
    pub fn quad(dst: PxRect, size: (u32, u32), uv: [f32; 4], color: [f32; 4]) -> Vec<u8> {
        let (w, h) = (size.0 as f32, size.1 as f32);
        let corners = [
            dst.x as f32 / w,
            dst.y as f32 / h,
            (dst.x as f32 + dst.width as f32) / w,
            (dst.y as f32 + dst.height as f32) / h,
        ];
        [corners, uv, color]
            .iter()
            .flatten()
            .flat_map(|v| v.to_ne_bytes())
            .collect()
    }

    pub fn image_desc(size: (u32, u32), format: ImageFormat, usage: ImageUsage) -> ImageDesc {
        ImageDesc {
            width: size.0,
            height: size.1,
            format,
            usage,
            opaque: false,
            category: MemoryCategory::SceneBuffer,
            mip_levels: 1,
        }
    }

    pub fn wait(fence: &RenderFence) {
        assert_eq!(
            fence.wait_blocking(koke_gpu::testing::FENCE_WAIT).ok(),
            Some(true),
            "the GPU did not finish in time"
        );
    }

    /// The test pipelines of one target format.
    pub struct Pipelines {
        pub solid: Pipeline,
        pub texture: Pipeline,
        pub heavy: Pipeline,
    }

    impl Pipelines {
        pub fn new(device: &GpuDevice, target: ImageFormat) -> Self {
            let create = |vertex: &str, fragment: &str, target, blend, geometry| {
                device
                    .create_pipeline(&PipelineDesc {
                        vertex: spv(vertex),
                        fragment: spv(fragment),
                        target,
                        blend,
                        geometry,
                    })
                    .unwrap_or_else(|e| panic!("{vertex} + {fragment}: {e}"))
            };
            Self {
                solid: create(
                    "quad.vert.spv",
                    "solid.frag.spv",
                    target,
                    Blend::PremultipliedOver,
                    Geometry::Quad,
                ),
                texture: create(
                    "quad.vert.spv",
                    "texture.frag.spv",
                    target,
                    Blend::PremultipliedOver,
                    Geometry::Quad,
                ),
                heavy: create(
                    "fullscreen.vert.spv",
                    "heavy.frag.spv",
                    ImageFormat::Rgba8Unorm,
                    Blend::Replace,
                    Geometry::FullscreenTriangle,
                ),
            }
        }
    }

    /// A 64x64 heavy pass to keep work in flight across GPU speeds.
    pub struct Heavy {
        target: koke_gpu::Image,
        iterations: u32,
    }

    impl Heavy {
        pub const ITERATIONS: u32 = 350_000;

        pub fn new(device: &GpuDevice) -> Self {
            let usage = ImageUsage {
                render_target: true,
                ..ImageUsage::default()
            };
            // Faster discrete GPUs (e.g. RTX 5070 Ti) finish 350k iterations in ~2 ms,
            // racing ahead of subsequent CPU submission checks.
            let iterations = if nvidia(device) {
                2_000_000
            } else {
                Self::ITERATIONS
            };
            Self {
                target: device
                    .create_image(&image_desc((64, 64), ImageFormat::Rgba8Unorm, usage))
                    .expect("the heavy target"),
                iterations,
            }
        }

        /// Submits the heavy pass alone.
        pub fn submit(&self, device: &GpuDevice, pipelines: &Pipelines) -> RenderFence {
            let mut s = device.begin_submission().expect("a slot");
            {
                let mut pass = s
                    .render(
                        Target::Image(&self.target),
                        Load::Discard,
                        full((64, 64)),
                        &[],
                    )
                    .expect("the heavy pass");
                pass.draw(&pipelines.heavy, &self.iterations.to_ne_bytes(), None)
                    .expect("the heavy draw");
            }
            s.submit().expect("the heavy submission")
        }
    }

    /// The two frames of the dmabuf tests on a 64x64 target, and their expected pixels.
    ///
    /// Frame 1: a clear, an opaque red rectangle, a 50% gray rectangle over it and the
    /// clear, and a 16x16 texture that the second device produced (an ARGB8888
    /// dmabuf) drawn 1:1. Frame 2: only the damage `DAMAGE` is redrawn in blue. Every
    /// color is an exact 8-bit code, and every blended channel lies a quarter code away
    /// from a rounding tie, so only blended pixels may be off by one.
    pub struct Frames {
        pub pipelines: Pipelines,
        texture: TextureBuffer,
    }

    struct TextureBuffer {
        _buffer: koke_gpu::testing::TestBuffer,
        image: ForeignImage,
        ready: Option<SyncFile>,
    }

    impl Frames {
        pub const SIZE: (u32, u32) = (64, 64);
        const RED: PxRect = rect(8, 8, 24, 24);
        const BLEND: PxRect = rect(20, 20, 24, 24);
        /// Premultiplied gray in exact UNORM8 codes, including alpha, so quantizing
        /// the source before blending does not change the reference.
        const BLEND_COLOR: [f32; 4] = [64.0 / 255.0, 64.0 / 255.0, 64.0 / 255.0, 128.0 / 255.0];
        const TEXTURE: PxRect = rect(44, 4, 16, 16);
        const TEXTURE_CLEAR: [f32; 4] = [26.0 / 255.0, 51.0 / 255.0, 77.0 / 255.0, 1.0];
        const TEXTURE_RECT: PxRect = rect(4, 4, 8, 8);
        pub const DAMAGE: PxRect = rect(16, 16, 16, 16);

        pub fn new(env: &GpuTestEnv, second: &SecondDevice) -> Self {
            let buffer = env.buffers().allocate(
                16,
                16,
                Fourcc::ARGB8888,
                rgb_modifier(env.device()),
                GbmUsage::Rendering,
            );
            let planes = buffer.planes();
            let ready = second.produce_fast_cleared(
                &buffer.desc(&planes),
                Self::TEXTURE_CLEAR,
                Self::TEXTURE_RECT,
            );
            let image = env
                .device()
                .import_dmabuf(&buffer.desc(&planes), koke_gpu::ForeignUsage::Sampled)
                .expect("the texture import");
            Self {
                pipelines: Pipelines::new(env.device(), ImageFormat::Bgra8Unorm),
                texture: TextureBuffer {
                    _buffer: buffer,
                    image,
                    ready: Some(ready),
                },
            }
        }

        /// Frame 1 on the whole of `target`.
        pub fn frame1(&mut self, device: &GpuDevice, target: &ForeignImage) -> RenderFence {
            let mut s = device.begin_submission().expect("a slot");
            if let Some(ready) = self.texture.ready.take() {
                s.wait_for(ready);
            }
            let size = Self::SIZE;
            {
                let inputs = [Input::Foreign(&self.texture.image)];
                let mut pass = s
                    .render(
                        Target::Foreign(target),
                        Load::Clear(CLEAR_8BIT),
                        full(size),
                        &inputs,
                    )
                    .expect("frame 1");
                let p = &self.pipelines;
                pass.draw(
                    &p.solid,
                    &quad(Self::RED, size, [0.0; 4], [1.0, 0.0, 0.0, 1.0]),
                    None,
                )
                .expect("red");
                pass.draw(
                    &p.solid,
                    &quad(Self::BLEND, size, [0.0; 4], Self::BLEND_COLOR),
                    None,
                )
                .expect("blend");
                pass.draw(
                    &p.texture,
                    &quad(Self::TEXTURE, size, [0.0, 0.0, 1.0, 1.0], [1.0; 4]),
                    Some((0, Filter::Nearest)),
                )
                .expect("texture");
            }
            s.submit().expect("frame 1 submission")
        }

        /// Frame 2: blue in `DAMAGE` only (the rest of the target is preserved).
        pub fn frame2(&self, device: &GpuDevice, target: &ForeignImage) -> RenderFence {
            let mut s = device.begin_submission().expect("a slot");
            {
                let mut pass = s
                    .render(Target::Foreign(target), Load::Preserve, Self::DAMAGE, &[])
                    .expect("frame 2");
                pass.draw(
                    &self.pipelines.solid,
                    &quad(full(Self::SIZE), Self::SIZE, [0.0; 4], [0.0, 0.0, 1.0, 1.0]),
                    None,
                )
                .expect("blue");
            }
            s.submit().expect("frame 2 submission")
        }

        /// The expected BGRA8 pixel (memory order) of `frame`, and whether it is blended.
        pub fn expected(frame: u32, x: u32, y: u32) -> ([u8; 4], bool) {
            let inside = |r: PxRect| {
                (r.x as u32..r.x as u32 + r.width).contains(&x)
                    && (r.y as u32..r.y as u32 + r.height).contains(&y)
            };
            let mut blended = false;
            let rgba: [f64; 4] = if frame >= 2 && inside(Self::DAMAGE) {
                [0.0, 0.0, 1.0, 1.0]
            } else if inside(Self::TEXTURE) {
                let (tx, ty) = (x - Self::TEXTURE.x as u32, y - Self::TEXTURE.y as u32);
                let texel = if (4..12).contains(&tx) && (4..12).contains(&ty) {
                    SecondDevice::RECT_COLOR
                } else {
                    Self::TEXTURE_CLEAR
                };
                // The texture holds 8-bit texels.
                texel.map(|c| f64::from(unorm8(f64::from(c))) / 255.0)
            } else {
                let mut c = CLEAR_8BIT.map(f64::from);
                if inside(Self::RED) {
                    c = [1.0, 0.0, 0.0, 1.0];
                }
                if inside(Self::BLEND) {
                    let src = Self::BLEND_COLOR.map(f64::from);
                    c = std::array::from_fn(|i| src[i] + c[i] * (1.0 - src[3]));
                    blended = true;
                }
                c
            };
            let [r, g, b, a] = rgba.map(unorm8);
            ([b, g, r, a], blended)
        }
    }

    const fn rect(x: i32, y: i32, width: u32, height: u32) -> PxRect {
        PxRect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn unorm8(c: f64) -> u8 {
        (c.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    /// The two frames of the 10-bit target tests on a 64x64 target, and their expected
    /// codes.
    ///
    /// Frame 1: a clear (a fast clear on CCS modifiers), an opaque rectangle, and a 50% gray
    /// rectangle at 50% opacity over both. Frame 2: only `DAMAGE` is redrawn. The clear and
    /// the opaque colors are 10-bit codes that a round trip through 8 bits moves by two
    /// codes, so a path that drops to 8 bits fails the one-code tolerance.
    pub struct Frames10;

    impl Frames10 {
        pub const SIZE: (u32, u32) = (64, 64);
        const CLEAR: [u16; 3] = [102, 596, 901];
        const OPAQUE: PxRect = rect(8, 8, 24, 24);
        const OPAQUE_CODES: [u16; 3] = [997, 183, 311];
        const BLEND: PxRect = rect(20, 20, 24, 24);
        /// Premultiplied: over any code, every channel lands on a quarter code.
        const BLEND_COLOR: [f32; 4] = [0.25, 0.25, 0.25, 0.5];
        const DAMAGE: PxRect = rect(16, 16, 16, 16);
        const DAMAGE_CODES: [u16; 3] = [6, 720, 335];

        fn color(codes: [u16; 3]) -> [f32; 4] {
            let [r, g, b] = codes.map(|c| f32::from(c) / 1023.0);
            [r, g, b, 1.0]
        }

        /// Frame 1 on the whole of `target` with `solid`, a solid pipeline of its format.
        pub fn frame1(device: &GpuDevice, solid: &Pipeline, target: &ForeignImage) -> RenderFence {
            let size = Self::SIZE;
            let mut s = device.begin_submission().expect("a slot");
            {
                let mut pass = s
                    .render(
                        Target::Foreign(target),
                        Load::Clear(Self::color(Self::CLEAR)),
                        full(size),
                        &[],
                    )
                    .expect("frame 1");
                let opaque = quad(
                    Self::OPAQUE,
                    size,
                    [0.0; 4],
                    Self::color(Self::OPAQUE_CODES),
                );
                pass.draw(solid, &opaque, None).expect("opaque");
                pass.draw(
                    solid,
                    &quad(Self::BLEND, size, [0.0; 4], Self::BLEND_COLOR),
                    None,
                )
                .expect("blend");
            }
            s.submit().expect("frame 1 submission")
        }

        /// Frame 2: `DAMAGE` only (the rest of the target is preserved).
        pub fn frame2(device: &GpuDevice, solid: &Pipeline, target: &ForeignImage) -> RenderFence {
            let mut s = device.begin_submission().expect("a slot");
            {
                let mut pass = s
                    .render(Target::Foreign(target), Load::Preserve, Self::DAMAGE, &[])
                    .expect("frame 2");
                let fill = Self::color(Self::DAMAGE_CODES);
                pass.draw(
                    solid,
                    &quad(full(Self::SIZE), Self::SIZE, [0.0; 4], fill),
                    None,
                )
                .expect("damage");
            }
            s.submit().expect("frame 2 submission")
        }

        /// The expected 10-bit (r, g, b) codes of `frame` at (x, y).
        pub fn expected(frame: u32, x: u32, y: u32) -> [u16; 3] {
            let inside = |r: PxRect| {
                (r.x as u32..r.x as u32 + r.width).contains(&x)
                    && (r.y as u32..r.y as u32 + r.height).contains(&y)
            };
            if frame >= 2 && inside(Self::DAMAGE) {
                return Self::DAMAGE_CODES;
            }
            let codes = if inside(Self::OPAQUE) {
                Self::OPAQUE_CODES
            } else {
                Self::CLEAR
            };
            if !inside(Self::BLEND) {
                return codes;
            }
            let [src, .., alpha] = Self::BLEND_COLOR.map(f64::from);
            codes.map(|c| {
                let dst = f64::from(c) / 1023.0;
                ((src + dst * (1.0 - alpha)) * 1023.0).round() as u16
            })
        }
    }

    /// The (r, g, b) codes of a little-endian 2101010 word of `format`.
    pub fn rgb_2101010(format: Fourcc, word: u32) -> [u16; 3] {
        let channel = |shift: u32| ((word >> shift) & 0x3ff) as u16;
        match format {
            Fourcc::XRGB2101010 | Fourcc::ARGB2101010 => [channel(20), channel(10), channel(0)],
            Fourcc::XBGR2101010 | Fourcc::ABGR2101010 => [channel(0), channel(10), channel(20)],
            other => panic!("{other:?} is not a 2101010 format"),
        }
    }

    /// Compares tightly packed 2101010 pixels of `format` with `expected` (r, g, b) codes:
    /// every channel within one code. Alpha is not compared.
    pub fn compare_10bit(
        what: &str,
        format: Fourcc,
        actual: &[u8],
        size: (u32, u32),
        expected: impl Fn(u32, u32) -> [u16; 3],
    ) -> Result<(), String> {
        let (w, h) = size;
        assert_eq!(actual.len(), (w * h * 4) as usize, "{what}: readback size");
        let mut bad = Vec::new();
        for (i, word) in actual.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let word = u32::from_le_bytes(*word);
            let (want, got) = (expected(x, y), rgb_2101010(format, word));
            if want.iter().zip(got).any(|(&e, g)| e.abs_diff(g) > 1) {
                bad.push((x, y, want, got));
            }
        }
        if bad.is_empty() {
            return Ok(());
        }
        Err(format!(
            "{what}: {} of {} px are more than one code off; first {:?} (x, y, expected, \
             actual)",
            bad.len(),
            w * h,
            &bad[..bad.len().min(4)]
        ))
    }

    /// Compares tightly packed BGRA8 pixels with the plan's tolerance: `expected` gives each
    /// pixel and whether it is blended. Opaque pixels must match exactly, blended ones may
    /// be off by one code per channel, and at most [`MAX_OFF_BY_ONE_FRACTION`] of all
    /// pixels may be. `rgb_only` ignores alpha (X formats). On failure, writes expected,
    /// actual and diff PPMs to the artifact directory.
    pub fn compare(
        env: &GpuTestEnv,
        what: &str,
        actual: &[u8],
        size: (u32, u32),
        rgb_only: bool,
        expected: impl Fn(u32, u32) -> ([u8; 4], bool),
    ) -> Result<(), String> {
        let (w, h) = size;
        assert_eq!(actual.len(), (w * h * 4) as usize, "{what}: readback size");
        let channels = if rgb_only { 0..3 } else { 0..4 };
        let mut bad = Vec::new();
        let mut off_by_one = 0usize;
        for y in 0..h {
            for x in 0..w {
                let o = ((y * w + x) * 4) as usize;
                let (want, blended) = expected(x, y);
                let got = &actual[o..o + 4];
                let worst = channels
                    .clone()
                    .map(|c| want[c].abs_diff(got[c]))
                    .max()
                    .unwrap_or(0);
                match worst {
                    0 => {}
                    1 if blended => off_by_one += 1,
                    _ => bad.push((x, y, want, [got[0], got[1], got[2], got[3]])),
                }
            }
        }
        let max_off_by_one = (MAX_OFF_BY_ONE_FRACTION * f64::from(w * h)) as usize;
        if bad.is_empty() && off_by_one <= max_off_by_one {
            return Ok(());
        }
        let expected = |x, y| expected(x, y).0;
        let name = what.replace(['/', ' ', '|'], "_");
        let dir = env.artifact_dir();
        let ppm = |suffix: &str, pixel: &dyn Fn(u32, u32) -> [u8; 3]| {
            let mut bytes = format!("P6\n{w} {h}\n255\n").into_bytes();
            for y in 0..h {
                for x in 0..w {
                    bytes.extend(pixel(x, y));
                }
            }
            let path = dir.join(format!("{name}-{suffix}.ppm"));
            if let Err(e) = std::fs::write(&path, bytes) {
                eprintln!("{}: {e}", path.display());
            }
        };
        let rgb = |p: [u8; 4]| [p[2], p[1], p[0]];
        let at = |x: u32, y: u32| {
            let o = ((y * w + x) * 4) as usize;
            [actual[o], actual[o + 1], actual[o + 2], actual[o + 3]]
        };
        ppm("expected", &|x, y| rgb(expected(x, y)));
        ppm("actual", &|x, y| rgb(at(x, y)));
        ppm("diff", &|x, y| {
            let (e, a) = (expected(x, y), at(x, y));
            std::array::from_fn(|i| e[2 - i].abs_diff(a[2 - i]).saturating_mul(16))
        });
        Err(format!(
            "{what}: {} of {} px differ, {off_by_one} blended px are off by one (at most \
             {max_off_by_one}); first {:?} (x, y, expected, actual); PPMs in {}",
            bad.len(),
            w * h,
            &bad[..bad.len().min(4)],
            dir.display()
        ))
    }
}

/// `R16G16B16A16_SFLOAT` channel to f32.
fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    sign * match exponent {
        0 => mantissa * 2f32.powi(-24),
        31 => f32::INFINITY,
        e => (1.0 + mantissa / 1024.0) * 2f32.powi(e - 15),
    }
}

fn contract(result: Result<impl std::fmt::Debug, GpuError>) -> ContractError {
    match result {
        Err(GpuError::Contract(e)) => e,
        other => panic!("expected a contract violation, got {other:?}"),
    }
}

fn usage(sampled: bool, render_target: bool, upload_dst: bool, copy_src: bool) -> ImageUsage {
    ImageUsage {
        sampled,
        render_target,
        upload_dst,
        copy_src,
    }
}

// ---------------------------------------------------------------------------------------
// Device and formats

#[test]
fn open_render_node_reports_vulkan_1_3() {
    let env = GpuTestEnv::new("open_render_node_reports_vulkan_1_3");
    let info = env.device().info().clone();
    assert!(info.api_version >= (1, 3, 0), "{info:?}");
    assert!(!info.name.is_empty() && !info.driver.is_empty(), "{info:?}");
    let node = std::env::var_os("KOKE_GPU_NODE").unwrap_or_else(|| "/dev/dri/renderD128".into());
    let node = DrmNodeId::from_path(node.as_ref()).expect("the test node");
    assert!(
        info.render_node == node || info.primary_node == Some(node),
        "{info:?} vs {node:?}"
    );
    assert_eq!(DrmNodeId::from_dev(node.as_dev()), node);
    env.finish();
}

#[test]
fn open_unknown_node_fails_with_reasons() {
    let env = GpuTestEnv::new("open_unknown_node_fails_with_reasons");
    let null = DrmNodeId::from_path("/dev/null".as_ref()).expect("/dev/null");
    let result = GpuDevice::open(DeviceOptions {
        node: null,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2"),
        epoch: koke_gpu::DeviceEpoch::FIRST,
        timeline_from: Default::default(),
    });
    match result {
        Err(OpenError::NoSuitableDevice { node, reasons }) => {
            assert_eq!(node, null);
            assert!(!reasons.is_empty());
            assert!(reasons.iter().all(|r| !r.missing.is_empty()), "{reasons:?}");
        }
        other => panic!("expected NoSuitableDevice, got {other:?}"),
    }
    env.finish();
}

#[test]
fn format_table_lists_render_modifiers() {
    let env = GpuTestEnv::new("format_table_lists_render_modifiers");
    let table = env.device().formats();
    for format in [
        Fourcc::ARGB8888,
        Fourcc::XRGB8888,
        Fourcc::ARGB2101010,
        Fourcc::XRGB2101010,
        Fourcc::ABGR2101010,
        Fourcc::XBGR2101010,
    ] {
        for (name, modifier, planes) in rgb_modifiers(env.device()) {
            for list in [
                table.render_modifiers(format),
                table.sample_modifiers(format),
            ] {
                let info = list
                    .iter()
                    .find(|m| m.modifier == modifier)
                    .unwrap_or_else(|| panic!("{format:?} lacks {name}: {list:?}"));
                assert_eq!(info.planes, planes, "{format:?} {name}");
                assert!(info.max_extent.0 >= 4096 && info.max_extent.1 >= 4096);
            }
        }
    }
    env.finish();
}

// ---------------------------------------------------------------------------------------
// Submit and fence

#[test]
fn empty_submission_fence_exports_fresh_fds_and_signals() {
    use std::os::fd::AsRawFd;
    let env = GpuTestEnv::new("empty_submission_fence_exports_fresh_fds_and_signals");
    let device = env.device();
    let fence = device
        .begin_submission()
        .expect("a slot")
        .submit()
        .expect("an empty submission");
    assert_eq!(fence.point(), device.last_submitted());
    let (a, b) = (fence.export(), fence.export());
    let (a, b) = (a.expect("a sync_file"), b.expect("a sync_file"));
    assert_ne!(a.as_raw_fd(), b.as_raw_fd());
    wait(&fence);
    assert!(fence.is_signaled());
    assert!(SyncFile::from_fd(a).is_signaled());
    assert!(SyncFile::from_fd(b).is_signaled());
    assert!(device.completed().expect("completed") >= fence.point());
    env.finish();
}

#[test]
fn busy_when_all_slots_in_flight() {
    let env = GpuTestEnv::new("busy_when_all_slots_in_flight");
    let node = env.device().info().render_node;
    let device = GpuDevice::open(DeviceOptions {
        node,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2"),
        epoch: koke_gpu::DeviceEpoch::FIRST,
        timeline_from: Default::default(),
    })
    .expect("a device with two slots");
    let diagnostics = device.diagnostics();
    let pipelines = Pipelines::new(&device, ImageFormat::Bgra8Unorm);
    let heavy = support::Heavy::new(&device);
    // The heavy pass is about 20 ms of work. If it completes before the third
    // begin_submission, that call rightly reclaims its slot: try again.
    let mut busy = false;
    for _ in 0..5 {
        let fences = [
            heavy.submit(&device, &pipelines),
            device
                .begin_submission()
                .expect("the second slot")
                .submit()
                .expect("a submission"),
        ];
        let third = device.begin_submission();
        let heavy_done = fences[0].is_signaled();
        match third {
            Err(GpuError::Busy) => busy = true,
            Ok(_) => assert!(heavy_done, "a slot was free while both were in flight"),
            Err(e) => panic!("unexpected error: {e}"),
        }
        for fence in &fences {
            wait(fence);
        }
        if busy {
            break;
        }
    }
    assert!(busy, "the heavy pass always finished before the check");
    drop((heavy, pipelines, device));
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
    env.finish();
}

#[test]
fn one_submission_records_at_a_time() {
    let env = GpuTestEnv::new("one_submission_records_at_a_time");
    let device = env.device();
    let recording = device.begin_submission().expect("a slot");
    // Two recordings would both start from the same committed image layouts.
    assert!(matches!(device.begin_submission(), Err(GpuError::Busy)));
    drop(recording);
    let fence = device
        .begin_submission()
        .expect("the recording ended")
        .submit()
        .expect("submit");
    assert!(
        device.begin_submission().is_ok(),
        "a submitted recording has ended"
    );
    wait(&fence);
    env.finish();
}

#[test]
fn reclaim_without_explicit_maintain() {
    let env = GpuTestEnv::new("reclaim_without_explicit_maintain");
    let device = env.device();
    let mut last = None;
    for _ in 0..4 {
        last = Some(
            device
                .begin_submission()
                .expect("a slot")
                .submit()
                .expect("submit"),
        );
    }
    wait(last.as_ref().expect("four submissions"));
    // No maintain: begin_submission reclaims completed slots by itself.
    for _ in 0..8 {
        let fence = device
            .begin_submission()
            .expect("a reclaimed slot")
            .submit()
            .expect("submit");
        wait(&fence);
    }
    env.finish();
}

#[test]
fn completed_is_monotonic_and_reaches_last_submitted() {
    let env = GpuTestEnv::new("completed_is_monotonic_and_reaches_last_submitted");
    let device = env.device();
    let mut seen = device.completed().expect("completed");
    let mut last = None;
    for _ in 0..16 {
        last = Some(
            device
                .begin_submission()
                .expect("a slot")
                .submit()
                .expect("submit"),
        );
        let now = device.completed().expect("completed");
        assert!(now >= seen, "{now:?} < {seen:?}");
        assert!(now <= device.last_submitted());
        seen = now;
        if device.begin_submission().is_err() {
            wait(last.as_ref().expect("a submission"));
        }
    }
    wait(last.as_ref().expect("a submission"));
    assert_eq!(
        device.completed().expect("completed"),
        device.last_submitted()
    );
    env.finish();
}

#[test]
fn wait_semaphores_retire_with_their_submission() {
    let mut env = GpuTestEnv::new("wait_semaphores_retire_with_their_submission");
    let pipelines = Pipelines::new(env.device(), ImageFormat::Bgra8Unorm);
    let heavy = support::Heavy::new(env.device());
    env.settle();
    let device = env.device().clone();
    let first = heavy.submit(&device, &pipelines);
    let mut s = device.begin_submission().expect("a slot");
    s.wait_for(SyncFile::from_fd(first.export().expect("a pending fence")));
    let second = s.submit().expect("a waiting submission");
    let pending = || env.census().snapshot().count(census_keys::RETIRE_PENDING);
    assert!(!first.is_signaled(), "the heavy pass finished too early");
    assert_eq!(pending(), 1, "the wait semaphore waits for its point");
    device.maintain().expect("maintain");
    if !second.is_signaled() {
        assert_eq!(pending(), 1, "maintain keeps it until its point completes");
    }
    wait(&second);
    device.maintain().expect("maintain");
    assert_eq!(pending(), 0);
    drop((heavy, pipelines, device));
    env.finish();
}

// ---------------------------------------------------------------------------------------
// Import and synchronization with external dmabufs

#[test]
fn import_gbm_dmabuf_all_modifiers_as_target_and_sampled() {
    let env = GpuTestEnv::new("import_gbm_dmabuf_all_modifiers_as_target_and_sampled");
    for (name, modifier, _) in rgb_modifiers(env.device()) {
        for format in [
            Fourcc::ARGB8888,
            Fourcc::XRGB8888,
            Fourcc::ARGB2101010,
            Fourcc::XRGB2101010,
            Fourcc::ABGR2101010,
            Fourcc::XBGR2101010,
        ] {
            for gbm_usage in [GbmUsage::Rendering, GbmUsage::ScanoutRendering] {
                let storage = support::storage_format(env.device(), format);
                let buffer = env.buffers().allocate(96, 64, storage, modifier, gbm_usage);
                let planes = buffer.planes();
                let mut desc = buffer.desc(&planes);
                desc.format = format;
                for usage in [ForeignUsage::RenderTarget, ForeignUsage::Sampled] {
                    let image = env
                        .device()
                        .import_dmabuf(&desc, usage)
                        .unwrap_or_else(|e| {
                            panic!("{name} {format:?} {gbm_usage:?} {usage:?}: {e}")
                        });
                    assert_eq!(image.size(), (96, 64));
                    assert_eq!(image.format(), format);
                    assert_eq!(image.modifier(), modifier);
                }
            }
        }
    }
    env.finish();
}

#[test]
fn import_rejects_unknown_modifier_and_plane_mismatch() {
    let env = GpuTestEnv::new("import_rejects_unknown_modifier_and_plane_mismatch");
    let device = env.device();
    let buffer = support::two_plane_buffer(device);
    let planes = buffer.planes();
    let mut unknown = buffer.desc(&planes);
    unknown.modifier = Modifier(0x0100_0000_0000_0099);
    assert!(matches!(
        device.import_dmabuf(&unknown, ForeignUsage::Sampled),
        Err(ImportError::UnsupportedModifier { .. })
    ));
    let one_plane = buffer.desc(&planes[..1]);
    assert!(matches!(
        device.import_dmabuf(&one_plane, ForeignUsage::Sampled),
        Err(ImportError::PlaneCount {
            expected: 2,
            got: 1
        })
    ));
    // The YCbCr formats' refusals are tests/gpu_tests/client_formats.rs's
    // `yuv_imports_refuse_the_modifiers_and_planes_they_do_not_take`.
    env.finish();
}

#[test]
fn import_rejects_split_bo_multiplane() {
    let env = GpuTestEnv::new("import_rejects_split_bo_multiplane");
    let allocate = || support::two_plane_buffer(env.device());
    let (a, b) = (allocate(), allocate());
    let a_planes = a.planes();
    let split = [
        a_planes[0],
        DmabufPlane {
            fd: b.fd(),
            ..a_planes[1]
        },
    ];
    assert!(matches!(
        env.device()
            .import_dmabuf(&a.desc(&split), ForeignUsage::Sampled),
        Err(ImportError::PlaneLayout)
    ));
    let dup = a.fd().try_clone_to_owned().expect("dup");
    let same_bo = [
        a_planes[0],
        DmabufPlane {
            fd: std::os::fd::AsFd::as_fd(&dup),
            ..a_planes[1]
        },
    ];
    let image = env
        .device()
        .import_dmabuf(&a.desc(&same_bo), ForeignUsage::Sampled)
        .expect("a dup of the same BO is one BO");
    drop(image);
    env.finish();
}

#[test]
fn import_rejects_undersized_dmabuf() {
    let env = GpuTestEnv::new("import_rejects_undersized_dmabuf");
    for (name, modifier, _) in rgb_modifiers(env.device()).iter().take(2) {
        let small =
            env.buffers()
                .allocate(256, 16, Fourcc::ARGB8888, *modifier, GbmUsage::Rendering);
        let planes = small.planes();
        let mut declared = small.desc(&planes);
        declared.height = 1024;
        // Checked against the size of the dma-buf before Vulkan sees it, not left to the
        // driver's BO size check.
        let result = env.device().import_dmabuf(&declared, ForeignUsage::Sampled);
        match result {
            Err(ImportError::BufferTooSmall { size, needed }) => {
                assert!(size < needed, "{name}: {size} >= {needed}");
                assert!(needed >= 256 * 4 * 1024, "{name}: {needed}");
            }
            other => panic!("{name}: a 256x16 BO imported as 256x1024: {other:?}"),
        }
    }
    env.finish();
}

#[test]
fn import_rejects_fds_that_are_not_dmabufs() {
    use std::os::fd::AsFd;
    let env = GpuTestEnv::new("import_rejects_fds_that_are_not_dmabufs");
    let buffer = env.buffers().allocate(
        64,
        64,
        Fourcc::ARGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    let memfd = rustix::fs::memfd_create("koke-gpu-not-a-dmabuf", rustix::fs::MemfdFlags::CLOEXEC)
        .expect("memfd_create");
    rustix::fs::ftruncate(&memfd, 1 << 20).expect("ftruncate");
    let (pipe, _writer) = std::io::pipe().expect("a pipe");
    let pipe = std::os::fd::OwnedFd::from(pipe);
    for fd in [memfd.as_fd(), pipe.as_fd()] {
        let not_dmabuf = [DmabufPlane { fd, ..planes[0] }];
        for usage in [ForeignUsage::Sampled, ForeignUsage::RenderTarget] {
            let result = env.device().import_dmabuf(&buffer.desc(&not_dmabuf), usage);
            assert!(
                matches!(result, Err(ImportError::NotDmabuf)),
                "{usage:?}: {result:?}"
            );
        }
    }
    env.finish();
}

/// Render into the peer GPU’s LINEAR scanout slot, including partial damage.
#[test]
#[ignore = "requires KOKE_GPU_PEER pointing at a second physical GPU"]
fn cross_gpu_scanout_preserves_pixels_and_fences() {
    let path = std::env::var_os("KOKE_GPU_PEER").expect("KOKE_GPU_PEER");
    let env = GpuTestEnv::new("cross_gpu_scanout_preserves_pixels_and_fences");
    {
        let peer = env.peer_device(DrmNodeId::from_path(path.as_ref()).expect("peer node"));
        let local = env.second_device();
        for format in [Fourcc::XRGB8888, Fourcc::ARGB8888] {
            let mut frames = Frames::new(&env, &local);
            let buffers = koke_gpu::testing::TestBuffers::open(path.as_ref());
            let buffer =
                buffers.allocate(64, 64, format, Modifier::LINEAR, GbmUsage::ScanoutRendering);
            let planes = buffer.planes();
            let desc = buffer.desc(&planes);
            let target = env
                .device()
                .import_scanout(&desc)
                .expect("LINEAR render target");
            for frame in [1, 2] {
                let fence = if frame == 1 {
                    frames.frame1(env.device(), &target)
                } else {
                    frames.frame2(env.device(), &target)
                };
                let bytes = peer.read_back(&desc);
                assert!(fence.is_signaled());
                compare(
                    &env,
                    "cross-gpu",
                    &bytes,
                    Frames::SIZE,
                    format == Fourcc::XRGB8888,
                    |x, y| Frames::expected(frame, x, y),
                )
                .unwrap();
            }
        }
    }
    env.finish();
}

/// Optional two-GPU transfer. The producer must render LINEAR and the peer
/// must support sampling and transfer from that allocation.
#[test]
#[ignore = "requires KOKE_GPU_PEER pointing at a second physical GPU"]
fn cross_gpu_linear_preserves_pixels_and_fences() {
    let path = std::env::var_os("KOKE_GPU_PEER").expect("KOKE_GPU_PEER");
    let env = GpuTestEnv::new("cross_gpu_linear_preserves_pixels_and_fences");
    {
        let peer = env.peer_device(DrmNodeId::from_path(path.as_ref()).expect("peer node"));
        let local = env.second_device();
        let mut frames = Frames::new(&env, &local);
        let buffer = env.buffers().allocate(
            64,
            64,
            Fourcc::ARGB8888,
            Modifier::LINEAR,
            GbmUsage::Rendering,
        );
        let planes = buffer.planes();
        let desc = buffer.desc(&planes);
        let target = env
            .device()
            .import_dmabuf(&desc, ForeignUsage::RenderTarget)
            .expect("LINEAR render target");
        for frame in [1, 2] {
            let fence = if frame == 1 {
                frames.frame1(env.device(), &target)
            } else {
                frames.frame2(env.device(), &target)
            };
            let bytes = peer.read_back(&desc);
            assert!(fence.is_signaled());
            compare(&env, "cross-gpu", &bytes, Frames::SIZE, false, |x, y| {
                Frames::expected(frame, x, y)
            })
            .unwrap();
        }
    }
    env.finish();
}

/// Frame 1, B reads it, frame 2 (damage only), B reads it, on every modifier, format and
/// GBM usage. B is an independent instance and device; LINEAR is also read by the CPU.
#[test]
fn independent_consumer_sees_encoded_frame_all_modifiers() {
    let env = GpuTestEnv::new("independent_consumer_sees_encoded_frame_all_modifiers");
    let second = env.second_device();
    let mut frames = Frames::new(&env, &second);
    let mut failures = Vec::new();
    for (name, modifier, _) in rgb_modifiers(env.device()) {
        for format in [Fourcc::ARGB8888, Fourcc::XRGB8888] {
            for gbm_usage in [GbmUsage::Rendering, GbmUsage::ScanoutRendering] {
                let case = format!("{name}/{format:?}/{gbm_usage:?}");
                let buffer = env.buffers().allocate(64, 64, format, modifier, gbm_usage);
                let planes = buffer.planes();
                let desc = buffer.desc(&planes);
                let target = env
                    .device()
                    .import_dmabuf(&desc, ForeignUsage::RenderTarget)
                    .unwrap_or_else(|e| panic!("{case}: {e}"));
                let rgb_only = format == Fourcc::XRGB8888;
                let f1 = frames.frame1(env.device(), &target);
                let read1 = second.read_back(&desc);
                assert!(f1.is_signaled(), "{case}: B read before A's fence signaled");
                failures.extend(
                    compare(
                        &env,
                        &format!("{case} frame 1"),
                        &read1,
                        Frames::SIZE,
                        rgb_only,
                        |x, y| Frames::expected(1, x, y),
                    )
                    .err(),
                );
                let f2 = frames.frame2(env.device(), &target);
                let read2 = second.read_back(&desc);
                wait(&f2);
                failures.extend(
                    compare(
                        &env,
                        &format!("{case} frame 2"),
                        &read2,
                        Frames::SIZE,
                        rgb_only,
                        |x, y| Frames::expected(2, x, y),
                    )
                    .err(),
                );
                if modifier == Modifier::LINEAR {
                    failures.extend(
                        compare(
                            &env,
                            &format!("{case} CPU"),
                            &buffer.cpu_read(),
                            Frames::SIZE,
                            rgb_only,
                            |x, y| Frames::expected(2, x, y),
                        )
                        .err(),
                    );
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(frames);
    drop(second);
    env.finish();
}

/// XR30 and XB30 BOs of the render node as render targets, on every tested RGB modifier and GBM
/// usage: frame 1, B reads it, frame 2 (damage only), B reads it; LINEAR is also read by
/// the CPU through GBM. Every channel within one 10-bit code.
#[test]
fn ten_bit_targets_render_known_codes_all_modifiers() {
    let env = GpuTestEnv::new("ten_bit_targets_render_known_codes_all_modifiers");
    let second = env.second_device();
    let mut failures = Vec::new();
    for (format, image_format) in [
        (Fourcc::XRGB2101010, ImageFormat::A2r10g10b10Unorm),
        (Fourcc::XBGR2101010, ImageFormat::A2b10g10r10Unorm),
    ] {
        let pipelines = Pipelines::new(env.device(), image_format);
        for (name, modifier, _) in rgb_modifiers(env.device()) {
            for gbm_usage in [GbmUsage::Rendering, GbmUsage::ScanoutRendering] {
                let case = format!("{name}/{format:?}/{gbm_usage:?}");
                let size = Frames10::SIZE;
                let storage = support::storage_format(env.device(), format);
                let buffer = env
                    .buffers()
                    .allocate(size.0, size.1, storage, modifier, gbm_usage);
                let planes = buffer.planes();
                let mut desc = buffer.desc(&planes);
                desc.format = format;
                let target = env
                    .device()
                    .import_dmabuf(&desc, ForeignUsage::RenderTarget)
                    .unwrap_or_else(|e| panic!("{case}: {e}"));
                let f1 = Frames10::frame1(env.device(), &pipelines.solid, &target);
                let read1 = second.read_back(&desc);
                assert!(f1.is_signaled(), "{case}: B read before A's fence signaled");
                failures.extend(
                    compare_10bit(&format!("{case} frame 1"), format, &read1, size, |x, y| {
                        Frames10::expected(1, x, y)
                    })
                    .err(),
                );
                let f2 = Frames10::frame2(env.device(), &pipelines.solid, &target);
                let read2 = second.read_back(&desc);
                wait(&f2);
                failures.extend(
                    compare_10bit(&format!("{case} frame 2"), format, &read2, size, |x, y| {
                        Frames10::expected(2, x, y)
                    })
                    .err(),
                );
                if modifier == Modifier::LINEAR {
                    failures.extend(
                        compare_10bit(
                            &format!("{case} CPU"),
                            format,
                            &buffer.cpu_read(),
                            size,
                            |x, y| Frames10::expected(2, x, y),
                        )
                        .err(),
                    );
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(second);
    env.finish();
}

#[test]
fn pending_foreign_reader_is_waited_before_rerender() {
    let env = GpuTestEnv::new("pending_foreign_reader_is_waited_before_rerender");
    let second = env.second_device();
    let mut frames = Frames::new(&env, &second);
    let mut failures = Vec::new();
    for (name, modifier, _) in rgb_modifiers(env.device()) {
        let buffer =
            env.buffers()
                .allocate(64, 64, Fourcc::ARGB8888, modifier, GbmUsage::Rendering);
        let planes = buffer.planes();
        let desc = buffer.desc(&planes);
        let target = env
            .device()
            .import_dmabuf(&desc, ForeignUsage::RenderTarget)
            .expect("the target");
        wait(&frames.frame1(env.device(), &target));
        let heavy_read = second.begin_heavy_read(&desc);
        let reader_pending = !heavy_read.fence().is_signaled();
        let f2 = frames.frame2(env.device(), &target);
        let seen = heavy_read.wait();
        assert!(
            reader_pending,
            "{name}: the heavy read ended before A's frame 2"
        );
        failures.extend(
            compare(
                &env,
                &format!("{name} heavy read"),
                &seen,
                Frames::SIZE,
                false,
                |x, y| Frames::expected(1, x, y),
            )
            .err(),
        );
        wait(&f2);
        let after = second.read_back(&desc);
        failures.extend(
            compare(
                &env,
                &format!("{name} after"),
                &after,
                Frames::SIZE,
                false,
                |x, y| Frames::expected(2, x, y),
            )
            .err(),
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(frames);
    drop(second);
    env.finish();
}

#[test]
fn xrgb8888_target_renders_with_identity_view() {
    let env = GpuTestEnv::new("xrgb8888_target_renders_with_identity_view");
    let second = env.second_device();
    let mut frames = Frames::new(&env, &second);
    let buffer = env.buffers().allocate(
        64,
        64,
        Fourcc::XRGB8888,
        support::clear_modifier(env.device()),
        GbmUsage::ScanoutRendering,
    );
    let planes = buffer.planes();
    let desc = buffer.desc(&planes);
    let target = env
        .device()
        .import_dmabuf(&desc, ForeignUsage::RenderTarget)
        .expect("the XRGB8888 target");
    frames.frame1(env.device(), &target);
    let read = second.read_back(&desc);
    compare(&env, "xrgb8888", &read, Frames::SIZE, true, |x, y| {
        Frames::expected(1, x, y)
    })
    .unwrap_or_else(|e| panic!("{e}"));
    drop((frames, target, second));
    env.finish();
}

/// A sampled X-format dmabuf is opaque whatever its X byte holds: texels with X = 0 are
/// drawn over the background, not blended with it.
#[test]
fn sampled_xrgb8888_ignores_the_x_byte() {
    let env = GpuTestEnv::new("sampled_xrgb8888_ignores_the_x_byte");
    let second = env.second_device();
    let device = env.device();
    let size = (16, 16);
    let buffer = env.buffers().allocate(
        size.0,
        size.1,
        Fourcc::XRGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    // The client clears with alpha 0, so X = 0 outside its opaque rectangle (X = 0xff).
    let texel = [26.0 / 255.0, 51.0 / 255.0, 77.0 / 255.0, 0.0];
    let rect = PxRect {
        x: 4,
        y: 4,
        width: 8,
        height: 8,
    };
    let ready = second.produce_fast_cleared(&buffer.desc(&planes), texel, rect);
    let inside = |x: u32, y: u32| (4..12).contains(&x) && (4..12).contains(&y);
    let written = if buffer.desc(&planes).modifier != Modifier::LINEAR {
        second.read_back(&buffer.desc(&planes))
    } else {
        buffer.cpu_read()
    };
    assert_eq!(written[3], 0x00, "the X byte of a cleared texel");
    assert_eq!(
        written[(5 * 16 + 5) * 4 + 3],
        0xff,
        "the X byte of the rectangle"
    );

    let texture = device
        .import_dmabuf(&buffer.desc(&planes), ForeignUsage::Sampled)
        .expect("a sampled XRGB8888 import");
    let pipelines = Pipelines::new(device, ImageFormat::Bgra8Unorm);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Bgra8Unorm,
            usage(false, true, false, true),
        ))
        .expect("an image");
    let mut s = device.begin_submission().expect("a slot");
    s.wait_for(ready);
    {
        let inputs = [Input::Foreign(&texture)];
        let mut pass = s
            .render(
                Target::Image(&image),
                Load::Clear(CLEAR_8BIT),
                full(size),
                &inputs,
            )
            .expect("a pass");
        let push = quad(full(size), size, [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        pass.draw(&pipelines.texture, &push, Some((0, Filter::Nearest)))
            .expect("the texture");
    }
    let readback = s
        .copy_to_host(Input::Image(&image), full(size))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    let bgra = |c: [f32; 4]| {
        let [r, g, b, _] = c.map(|c| support::unorm8(f64::from(c)));
        [b, g, r, 255]
    };
    compare(
        &env,
        "sampled xrgb8888",
        readback.bytes().expect("complete"),
        size,
        false,
        |x, y| {
            let color = if inside(x, y) {
                koke_gpu::testing::SecondDevice::RECT_COLOR
            } else {
                texel
            };
            (bgra(color), false)
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((readback, image, texture, pipelines, second));
    env.finish();
}

#[test]
fn foreign_target_fast_clear_read_by_second_device() {
    let env = GpuTestEnv::new("foreign_target_fast_clear_read_by_second_device");
    let second = env.second_device();
    for format in [Fourcc::ARGB8888, Fourcc::XRGB8888] {
        let buffer = env.buffers().allocate(
            512,
            512,
            format,
            support::clear_modifier(env.device()),
            GbmUsage::Rendering,
        );
        let planes = buffer.planes();
        let desc = buffer.desc(&planes);
        let target = env
            .device()
            .import_dmabuf(&desc, ForeignUsage::RenderTarget)
            .expect("the clear target");
        let mut s = env.device().begin_submission().expect("a slot");
        drop(
            s.render(
                Target::Foreign(&target),
                Load::Clear(CLEAR_8BIT),
                full((512, 512)),
                &[],
            )
            .expect("a full clear"),
        );
        let fence = s.submit().expect("submit");
        let read = second.read_back(&desc);
        assert!(fence.is_signaled());
        let clear = {
            let [r, g, b, a] = CLEAR_8BIT.map(|c| support::unorm8(f64::from(c)));
            [b, g, r, a]
        };
        compare(
            &env,
            &format!("fast clear {format:?}"),
            &read,
            (512, 512),
            format == Fourcc::XRGB8888,
            |_, _| (clear, false),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    }
    drop(second);
    env.finish();
}

// ---------------------------------------------------------------------------------------
// Resource lifetime

#[test]
fn image_bytes_retained_until_point_completes() {
    let mut env = GpuTestEnv::new("image_bytes_retained_until_point_completes");
    let pipelines = Pipelines::new(env.device(), ImageFormat::Bgra8Unorm);
    let heavy = support::Heavy::new(env.device());
    env.settle();
    let device = env.device().clone();
    let image = device
        .create_image(&ImageDesc {
            category: MemoryCategory::ShmTexture,
            mip_levels: 1,
            ..image_desc(
                (256, 256),
                ImageFormat::Rgba8Unorm,
                usage(true, false, true, false),
            )
        })
        .expect("an image");
    let shm = || {
        let snapshot = env.census().snapshot();
        (
            snapshot.count(census_keys::IMAGE_SHM),
            snapshot.bytes(census_keys::IMAGE_SHM),
        )
    };
    let (count, bytes) = shm();
    assert_eq!(count, 1);
    assert!(bytes >= 256 * 256 * 4, "{bytes}");
    let busy = heavy.submit(&device, &pipelines);
    let mut s = device.begin_submission().expect("a slot");
    s.upload(
        &image,
        &[full((256, 256))],
        &vec![0x80; 256 * 256 * 4],
        256 * 4,
    )
    .expect("an upload");
    let fence = s.submit().expect("submit");
    drop(image);
    device.maintain().expect("maintain");
    assert!(!busy.is_signaled(), "the heavy pass finished too early");
    assert_eq!(
        shm(),
        (count, bytes),
        "the image outlives its handle until its point"
    );
    wait(&fence);
    device.maintain().expect("maintain");
    assert_eq!(shm(), (0, 0));
    drop((heavy, pipelines, device));
    env.finish();
}

#[test]
fn maintain_frees_without_rendering() {
    let env = GpuTestEnv::new("maintain_frees_without_rendering");
    let device = env.device();
    let image = device
        .create_image(&image_desc(
            (64, 64),
            ImageFormat::Rgba8Unorm,
            usage(false, false, true, false),
        ))
        .expect("an image");
    let mut s = device.begin_submission().expect("a slot");
    s.upload(&image, &[full((64, 64))], &[7; 64 * 64 * 4], 64 * 4)
        .expect("an upload");
    let fence = s.submit().expect("submit");
    drop(image);
    wait(&fence);
    let maintained = device.maintain().expect("maintain");
    assert!(maintained.destroyed >= 1, "the image: {maintained:?}");
    assert_eq!(maintained.pending, 0);
    let census = env.census().snapshot();
    assert_eq!(census.count(census_keys::IMAGE_SCENE), 0);
    assert_eq!(census.count(census_keys::BUFFER_STAGING), 0);
    assert_eq!(
        census.count(census_keys::BUFFER_STAGING_IDLE),
        1,
        "the staging buffer stays idle for reuse (m3-plan Z4)"
    );
    assert_eq!(census.count(census_keys::RETIRE_PENDING), 0);
    env.finish();
}

#[test]
fn memory_report_lists_categories_and_budget() {
    let env = GpuTestEnv::new("memory_report_lists_categories_and_budget");
    let device = env.device();
    let image = device
        .create_image(&image_desc(
            (128, 128),
            ImageFormat::Rgba16Float,
            usage(true, true, false, false),
        ))
        .expect("a scene image");
    let report = device.memory_report();
    let scene = report
        .by_category
        .iter()
        .find(|(c, _, _)| *c == MemoryCategory::SceneBuffer)
        .expect("the scene category");
    assert_eq!(scene.1, 1);
    assert!(scene.2 >= 128 * 128 * 8);
    assert_eq!(report.by_category.len(), 14);
    assert!(report.allocator_reserved >= report.allocator_allocated);
    assert!(report.heaps.iter().any(|h| h.device_local), "{report:?}");
    assert!(report.heaps.iter().all(|h| h.budget > 0 && h.size > 0));
    drop(image);
    env.finish();
}

// ---------------------------------------------------------------------------------------
// Pipelines and drawing

#[test]
fn pipelines_create_without_validation_messages() {
    let env = GpuTestEnv::new("pipelines_create_without_validation_messages");
    let device = env.device();
    let mut pipelines = Vec::new();
    for target in [
        ImageFormat::Rgba16Float,
        ImageFormat::Bgra8Unorm,
        ImageFormat::Rgba8Unorm,
        ImageFormat::A2r10g10b10Unorm,
        ImageFormat::A2b10g10r10Unorm,
    ] {
        for blend in [Blend::Replace, Blend::PremultipliedOver] {
            for (vertex, fragment, geometry) in [
                ("quad.vert.spv", "solid.frag.spv", Geometry::Quad),
                ("quad.vert.spv", "texture.frag.spv", Geometry::Quad),
                (
                    "fullscreen.vert.spv",
                    "encode.frag.spv",
                    Geometry::FullscreenTriangle,
                ),
            ] {
                pipelines.push(
                    device
                        .create_pipeline(&PipelineDesc {
                            vertex: spv(vertex),
                            fragment: spv(fragment),
                            target,
                            blend,
                            geometry,
                        })
                        .unwrap_or_else(|e| panic!("{vertex} + {fragment}: {e}")),
                );
            }
        }
    }
    assert_eq!(
        env.census().snapshot().count(census_keys::PIPELINE),
        pipelines.len() as u64
    );
    let invalid = device.create_pipeline(&PipelineDesc {
        vertex: spv("quad.vert.spv"),
        fragment: spv("contract/storage_buffer.frag.spv"),
        target: ImageFormat::Rgba8Unorm,
        blend: Blend::Replace,
        geometry: Geometry::Quad,
    });
    assert!(matches!(contract(invalid), ContractError::InvalidShader(_)));
    drop(pipelines);
    env.finish();
}

#[test]
fn clear_and_solid_readback_fp16() {
    let env = GpuTestEnv::new("clear_and_solid_readback_fp16");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Rgba16Float);
    let size = (32, 32);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Rgba16Float,
            usage(false, true, false, true),
        ))
        .expect("an FP16 image");
    let rect = PxRect {
        x: 8,
        y: 8,
        width: 16,
        height: 16,
    };
    let mut s = device.begin_submission().expect("a slot");
    {
        let mut pass = s
            .render(Target::Image(&image), Load::Clear(CLEAR), full(size), &[])
            .expect("a pass");
        pass.draw(
            &pipelines.solid,
            &quad(rect, size, [0.0; 4], [0.5, 0.0, 0.0, 0.5]),
            None,
        )
        .expect("a blended rectangle");
    }
    let readback = s
        .copy_to_host(Input::Image(&image), full(size))
        .expect("a copy");
    assert!(readback.bytes().is_none(), "not before the submit");
    let fence = s.submit().expect("submit");
    wait(&fence);
    let bytes = readback.bytes().expect("complete");
    assert_eq!(readback.stride(), 32 * 8);
    for y in 0..32 {
        for x in 0..32 {
            let o = (y * 32 + x) * 8;
            let got: [f32; 4] = std::array::from_fn(|c| {
                half_to_f32(u16::from_le_bytes([bytes[o + 2 * c], bytes[o + 2 * c + 1]]))
            });
            let inside = (8..24).contains(&x) && (8..24).contains(&y);
            let want = if inside {
                [0.625, 0.25, 0.375, 1.0]
            } else {
                CLEAR
            };
            assert_eq!(got, want, "pixel ({x}, {y})");
        }
    }
    drop((readback, image, pipelines));
    env.finish();
}

#[test]
fn forgotten_render_pass_is_ended_by_the_submission() {
    let env = GpuTestEnv::new("forgotten_render_pass_is_ended_by_the_submission");
    let device = env.device();
    let size = (8, 8);
    let desc = image_desc(
        size,
        ImageFormat::Rgba16Float,
        usage(false, true, false, true),
    );
    let first = device.create_image(&desc).expect("an image");
    let second = device.create_image(&desc).expect("an image");
    let mut s = device.begin_submission().expect("a slot");
    // Leaking a pass is safe, so the submission must end it before recording anything else.
    std::mem::forget(
        s.render(Target::Image(&first), Load::Clear(CLEAR), full(size), &[])
            .expect("a pass"),
    );
    std::mem::forget(
        s.render(
            Target::Image(&second),
            Load::Clear([0.0; 4]),
            full(size),
            &[],
        )
        .expect("a pass after a forgotten one"),
    );
    let readback = s
        .copy_to_host(Input::Image(&first), full(size))
        .expect("a copy after a forgotten pass");
    let fence = s.submit().expect("submit after a forgotten pass");
    wait(&fence);
    let bytes = readback.bytes().expect("complete");
    for pixel in bytes.as_chunks::<8>().0 {
        let got: [f32; 4] = std::array::from_fn(|c| {
            half_to_f32(u16::from_le_bytes([pixel[2 * c], pixel[2 * c + 1]]))
        });
        assert_eq!(got, CLEAR);
    }
    drop((readback, first, second));
    env.finish();
}

#[test]
fn draw_with_undeclared_texture_is_error() {
    let env = GpuTestEnv::new("draw_with_undeclared_texture_is_error");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Rgba8Unorm);
    let target = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("a target");
    let input = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(true, false, true, false),
        ))
        .expect("an input");
    let mut s = device.begin_submission().expect("a slot");
    {
        let inputs = [Input::Image(&input)];
        let mut pass = s
            .render(
                Target::Image(&target),
                Load::Discard,
                full((16, 16)),
                &inputs,
            )
            .expect("a pass");
        let push = quad(full((16, 16)), (16, 16), [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        assert!(matches!(
            contract(pass.draw(&pipelines.solid, &push, Some((0, Filter::Nearest)))),
            ContractError::UndeclaredTexture
        ));
        assert!(matches!(
            contract(pass.draw(&pipelines.texture, &push, None)),
            ContractError::MissingTexture
        ));
        assert!(matches!(
            contract(pass.draw(&pipelines.texture, &push, Some((1, Filter::Linear)))),
            ContractError::OutOfBounds { .. }
        ));
        pass.draw(&pipelines.texture, &push, Some((0, Filter::Linear)))
            .expect("a declared texture");
    }
    drop(s);
    drop((target, input, pipelines));
    env.finish();
}

#[test]
fn draw_with_oversized_push_is_error() {
    let env = GpuTestEnv::new("draw_with_oversized_push_is_error");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Rgba8Unorm);
    let target = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("a target");
    let mut s = device.begin_submission().expect("a slot");
    {
        let mut pass = s
            .render(Target::Image(&target), Load::Discard, full((16, 16)), &[])
            .expect("a pass");
        match contract(pass.draw(&pipelines.solid, &[0; 49], None)) {
            ContractError::PushConstantsTooLarge { max: 48, got: 49 } => {}
            other => panic!("{other:?}"),
        }
        pass.draw(&pipelines.solid, &[0; 16], None)
            .expect("a shorter push is padded with zeros");
    }
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((target, pipelines));
    env.finish();
}

#[test]
fn upload_after_render_is_error() {
    let env = GpuTestEnv::new("upload_after_render_is_error");
    let device = env.device();
    let target = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("a target");
    let texture = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(true, false, true, false),
        ))
        .expect("a texture");
    let mut s = device.begin_submission().expect("a slot");
    s.upload(&texture, &[full((16, 16))], &[1; 16 * 16 * 4], 64)
        .expect("an upload before the pass");
    drop(
        s.render(Target::Image(&target), Load::Discard, full((16, 16)), &[])
            .expect("a pass"),
    );
    assert!(matches!(
        contract(s.upload(&texture, &[full((16, 16))], &[1; 16 * 16 * 4], 64)),
        ContractError::UploadAfterPass
    ));
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((target, texture));
    env.finish();
}

/// Pixels staged while no submission records (the source can be released at once) are
/// copied by a later submission; a staged upload follows the rules of `upload`.
#[test]
fn staged_upload_is_recorded_by_a_later_submission() {
    let env = GpuTestEnv::new("staged_upload_is_recorded_by_a_later_submission");
    let device = env.device();
    let size = (8, 4);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Rgba8Unorm,
            usage(false, true, true, true),
        ))
        .expect("an image");
    // Two rectangles of a 40-byte-stride source: the left half and the right half.
    let stride = 40;
    let src: Vec<u8> = (0..stride * size.1).map(|i| i as u8).collect();
    let halves = [
        PxRect {
            x: 0,
            y: 0,
            width: 4,
            height: 4,
        },
        PxRect {
            x: 4,
            y: 0,
            width: 4,
            height: 4,
        },
    ];
    let staged = device
        .stage_upload(&image, &halves, &src, stride)
        .expect("staged")
        .expect("two rectangles to copy");
    let expected: Vec<u8> = (0..size.1)
        .flat_map(|y| src[(y * stride) as usize..][..(size.0 * 4) as usize].to_vec())
        .collect();
    drop(src);
    assert!(
        device
            .stage_upload(&image, &[], &[], stride)
            .expect("nothing to stage")
            .is_none()
    );

    let mut s = device.begin_submission().expect("a slot");
    s.record_upload(staged).expect("recorded before any pass");
    assert_eq!(s.transfer_bytes(), (128, 0));
    let readback = s
        .copy_to_host(Input::Image(&image), full(size))
        .expect("a copy");
    drop(
        s.render(Target::Image(&image), Load::Preserve, full(size), &[])
            .expect("a pass"),
    );
    let late = device
        .stage_upload(&image, &[full(size)], &[0; 8 * 4 * 4], 32)
        .expect("staged")
        .expect("one rectangle");
    assert!(matches!(
        contract(s.record_upload(late)),
        ContractError::UploadAfterPass
    ));
    assert_eq!(
        s.transfer_bytes(),
        (128, 128),
        "no padding or rejected upload"
    );
    let fence = s.submit().expect("submit");
    wait(&fence);
    assert_eq!(readback.bytes().expect("complete"), expected.as_slice());
    drop((readback, image));
    env.finish();
}

// ---------------------------------------------------------------------------------------
// Contracts: the safe API never reaches undefined behavior (and validation stays at zero)

/// Images, imports and pipelines of another device are refused before anything is
/// recorded, as every command of a submission, and the submission stays usable.
#[test]
fn resources_of_another_device_are_refused() {
    let env = GpuTestEnv::new("resources_of_another_device_are_refused");
    let device = env.device();
    let other = GpuDevice::open(DeviceOptions {
        node: device.info().render_node,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2"),
        epoch: koke_gpu::DeviceEpoch::FIRST,
        timeline_from: Default::default(),
    })
    .expect("a second device");
    let diagnostics = other.diagnostics();
    let size = (16, 16);
    let all = usage(true, true, true, true);
    let ours = device
        .create_image(&image_desc(size, ImageFormat::Bgra8Unorm, all))
        .expect("an image of the device");
    let theirs = other
        .create_image(&image_desc(size, ImageFormat::Bgra8Unorm, all))
        .expect("an image of the other device");
    let their_pipeline = Pipelines::new(&other, ImageFormat::Bgra8Unorm).solid;
    let our_pipeline = Pipelines::new(device, ImageFormat::Bgra8Unorm).solid;
    let buffer = env.buffers().allocate(
        size.0,
        size.1,
        Fourcc::ARGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    let their_target = other
        .import_dmabuf(&buffer.desc(&planes), ForeignUsage::RenderTarget)
        .expect("a target import on the other device");
    let their_texture = other
        .import_dmabuf(&buffer.desc(&planes), ForeignUsage::Sampled)
        .expect("a sampled import on the other device");
    let pixels = vec![0xff; 16 * 16 * 4];

    let mut s = device.begin_submission().expect("a slot");
    let wrong = |e: ContractError| matches!(e, ContractError::WrongDevice);
    assert!(wrong(contract(s.upload(
        &theirs,
        &[full(size)],
        &pixels,
        64
    ))));
    let staged = other
        .stage_upload(&theirs, &[full(size)], &pixels, 64)
        .expect("staged on the other device")
        .expect("one rectangle");
    assert!(wrong(contract(s.record_upload(staged))));
    for target in [Target::Image(&theirs), Target::Foreign(&their_target)] {
        assert!(wrong(contract(
            s.render(target, Load::Discard, full(size), &[]).map(drop)
        )));
    }
    for input in [Input::Image(&theirs), Input::Foreign(&their_texture)] {
        let inputs = [input];
        assert!(wrong(contract(
            s.render(Target::Image(&ours), Load::Discard, full(size), &inputs)
                .map(drop)
        )));
        assert!(wrong(contract(s.copy_to_host(input, full(size)))));
    }
    {
        let mut pass = s
            .render(Target::Image(&ours), Load::Clear(CLEAR), full(size), &[])
            .expect("a pass on the device's own image");
        let push = quad(full(size), size, [0.0; 4], [1.0; 4]);
        assert!(wrong(contract(pass.draw(&their_pipeline, &push, None))));
        pass.draw(&our_pipeline, &push, None)
            .expect("the device's own pipeline still draws");
    }
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((their_target, their_texture, their_pipeline, theirs, other));
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
    drop((our_pipeline, ours));
    env.finish();
}

/// After a rebuild, the new generation's device refuses every object of the earlier one
/// with the typed `GpuError::StaleDevice` before anything is recorded, at every command of a
/// submission, and the submission stays usable. Its timeline starts at the old device's last
/// point, so the old points count as complete on it and its own points follow them
/// (ADR-021, m3-plan 3 の 5, B1-05).
#[test]
fn resources_of_an_earlier_generation_are_stale() {
    use koke_resource::retire::CompletionSource;

    let env = GpuTestEnv::new("resources_of_an_earlier_generation_are_stale");
    let old = env.device();
    let size = (16, 16);
    let all = usage(true, true, true, true);
    let old_image = old
        .create_image(&image_desc(size, ImageFormat::Bgra8Unorm, all))
        .expect("an image of the old generation");
    let old_pipeline = Pipelines::new(old, ImageFormat::Bgra8Unorm).solid;
    let mut s = old.begin_submission().expect("a slot");
    s.render(
        Target::Image(&old_image),
        Load::Clear(CLEAR),
        full(size),
        &[],
    )
    .map(drop)
    .expect("a pass of the old generation");
    wait(&s.submit().expect("submit"));
    let from = old.last_submitted();
    assert!(from.get() > 0, "the old device submitted");

    let new = GpuDevice::open(DeviceOptions {
        node: old.info().render_node,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2"),
        epoch: old.epoch().next(),
        timeline_from: from,
    })
    .expect("the next generation's device");
    let diagnostics = new.diagnostics();
    assert_eq!(new.epoch(), old.epoch().next());
    assert_eq!(
        new.last_submitted(),
        from,
        "the new timeline starts at the old last point"
    );
    assert!(new.completed().expect("the timeline") >= from);
    assert!(
        CompletionSource::completed(&new) >= from,
        "the old points count as complete on the new device"
    );
    let image = new
        .create_image(&image_desc(size, ImageFormat::Bgra8Unorm, all))
        .expect("an image of the new generation");
    let pipeline = Pipelines::new(&new, ImageFormat::Bgra8Unorm).solid;
    let pixels = vec![0xff; 16 * 16 * 4];

    let stale = |r: Result<(), GpuError>| matches!(r, Err(GpuError::StaleDevice));
    assert!(stale(
        new.stage_upload(&old_image, &[full(size)], &pixels, 64)
            .map(drop)
    ));
    let mut s = new.begin_submission().expect("a slot");
    assert!(stale(s.upload(&old_image, &[full(size)], &pixels, 64)));
    let staged = old
        .stage_upload(&old_image, &[full(size)], &pixels, 64)
        .expect("staged on the old device")
        .expect("one rectangle");
    assert!(stale(s.record_upload(staged)));
    assert!(stale(
        s.render(Target::Image(&old_image), Load::Discard, full(size), &[])
            .map(drop)
    ));
    let inputs = [Input::Image(&old_image)];
    assert!(stale(
        s.render(Target::Image(&image), Load::Discard, full(size), &inputs)
            .map(drop)
    ));
    assert!(stale(
        s.copy_to_host(Input::Image(&old_image), full(size))
            .map(drop)
    ));
    {
        let mut pass = s
            .render(Target::Image(&image), Load::Clear(CLEAR), full(size), &[])
            .expect("a pass on the new generation's image");
        let push = quad(full(size), size, [0.0; 4], [1.0; 4]);
        assert!(stale(pass.draw(&old_pipeline, &push, None)));
        pass.draw(&pipeline, &push, None)
            .expect("the new generation's pipeline still draws");
    }
    let fence = s.submit().expect("submit");
    wait(&fence);
    assert!(fence.point() > from, "the new points follow the old ones");
    drop((pipeline, image, new));
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
    drop((old_pipeline, old_image));
    env.finish();
}

/// After an injected loss (`mark_lost`) the GPU still runs the device's submissions, so
/// `discard_deferred` waits for the device to go idle before it destroys the garbage: no
/// handle is destroyed while a submission may still use it (ADR-021, ADR-014). After a real
/// loss the wait returns at once.
#[test]
fn discard_deferred_waits_for_the_work_in_flight() {
    let env = GpuTestEnv::new("discard_deferred_waits_for_the_work_in_flight");
    let device = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2"),
        epoch: koke_gpu::DeviceEpoch::FIRST,
        timeline_from: Default::default(),
    })
    .expect("a device to mark lost");
    let diagnostics = device.diagnostics();
    let pipelines = Pipelines::new(&device, ImageFormat::Bgra8Unorm);
    let heavy = support::Heavy::new(&device);
    let pending = || env.census().snapshot().count(census_keys::RETIRE_PENDING);
    let before = pending();
    let fence = heavy.submit(&device, &pipelines);
    let garbage = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Bgra8Unorm,
            usage(true, false, false, false),
        ))
        .expect("an image");
    drop(garbage);
    assert!(pending() > before, "the dropped image waits for retirement");
    device.mark_lost();
    let outcome = device.discard_deferred(koke_gpu::testing::FENCE_WAIT);
    assert!(
        matches!(outcome, Ok(QuiesceOutcome::Idle)),
        "an injected loss leaves the driver fine: {outcome:?}"
    );
    assert!(
        fence.is_signaled(),
        "the garbage was destroyed while the heavy pass could still run"
    );
    assert_eq!(
        pending(),
        before,
        "the garbage was destroyed without retirement"
    );
    drop((heavy, pipelines));
    assert!(device.destroy().is_ok(), "the test holds the only handle");
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
    env.finish();
}

/// The options of a device of a loss test on the test environment's node, in `census`.
fn generation_options(
    env: &GpuTestEnv,
    census: &koke_resource::census::Census,
    epoch: koke_gpu::DeviceEpoch,
    timeline_from: koke_resource::retire::GpuPoint,
) -> DeviceOptions {
    DeviceOptions {
        node: env.device().info().render_node,
        census: census.clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(4).expect("4"),
        epoch,
        timeline_from,
    }
}

/// A2 (ADR-021, the rebuild plan's R8g): a submission refused by an injected loss hands
/// out no point, so the successor's timeline, which starts at the lost device's
/// `last_submitted`, has completed every point the lost device handed out.
#[test]
fn a_successor_completes_every_point_the_lost_device_handed_out() {
    use koke_resource::retire::CompletionSource;

    let env = GpuTestEnv::new("a_successor_completes_every_point_the_lost_device_handed_out");
    let lost = GpuDevice::open(generation_options(
        &env,
        env.census(),
        koke_gpu::DeviceEpoch::FIRST,
        Default::default(),
    ))
    .expect("the device to lose");
    let diagnostics = lost.diagnostics();
    let size = (16, 16);
    let image = lost
        .create_image(&image_desc(
            size,
            ImageFormat::Bgra8Unorm,
            usage(true, true, false, false),
        ))
        .expect("an image");
    let clear = |device: &GpuDevice| {
        let mut s = device.begin_submission().expect("a slot");
        s.render(Target::Image(&image), Load::Clear(CLEAR), full(size), &[])
            .map(drop)
            .expect("a pass");
        s.submit()
    };
    let handed_out: Vec<_> = (0..3)
        .map(|_| clear(&lost).expect("a submission before the loss"))
        .collect();
    let last = lost.last_submitted();
    koke_gpu::testing::inject_loss_at_submission(&lost, 1);
    let refused = clear(&lost);
    assert!(
        matches!(refused, Err(SubmitError::DeviceLost)),
        "{refused:?}"
    );
    assert_eq!(
        lost.last_submitted(),
        last,
        "the refused submission has no point"
    );
    lost.mark_lost();
    let outcome = lost.discard_deferred(koke_gpu::testing::FENCE_WAIT);
    assert!(matches!(outcome, Ok(QuiesceOutcome::Idle)), "{outcome:?}");

    let successor = GpuDevice::open_with_diagnostics(
        generation_options(&env, env.census(), lost.epoch().next(), last),
        lost.diagnostics(),
    )
    .expect("the successor");
    let completed = successor.completed().expect("the new timeline");
    for fence in &handed_out {
        assert!(
            completed >= fence.point(),
            "{completed:?} < {:?}",
            fence.point()
        );
        assert!(CompletionSource::completed(&successor) >= fence.point());
    }
    drop((handed_out, image));
    assert!(lost.destroy().is_ok(), "nothing holds the lost device");
    assert!(
        successor.destroy().is_ok(),
        "the test holds the only handle"
    );
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
    env.finish();
}

/// A3 (the rebuild plan's 2.4 stop condition at the koke-gpu level): a hundred losses, each
/// followed by the successor, leave one live device, the census and memory of a fresh
/// device, the same fds and no validation error across the generations' shared sink.
#[test]
fn a_hundred_successive_generations_leave_one_device_and_the_memory_baseline() {
    let env = GpuTestEnv::new(
        "a_hundred_successive_generations_leave_one_device_and_the_memory_baseline",
    );
    let census = koke_resource::census::Census::default();
    let sink = std::sync::Arc::new(koke_gpu::Diagnostics::default());
    let open = |epoch, from| {
        GpuDevice::open_with_diagnostics(
            generation_options(&env, &census, epoch, from),
            std::sync::Arc::clone(&sink),
        )
        .expect("a generation's device")
    };
    let mut device = open(koke_gpu::DeviceEpoch::FIRST, Default::default());
    let census_baseline = census.snapshot();
    let memory_baseline = device.memory_report().by_category;
    let fd_baseline = koke_gpu::testing::FdHistogram::capture();
    for generation in 0..100 {
        let setup = ChurnSetup {
            pipelines: Pipelines::new(&device, ImageFormat::Bgra8Unorm),
            target_buffer: env.buffers().allocate(
                64,
                64,
                Fourcc::ARGB8888,
                support::clear_modifier(env.device()),
                GbmUsage::ScanoutRendering,
            ),
            pixels: (0..16 * 16 * 4).map(|i| (i * 7) as u8).collect(),
            device: device.clone(),
        };
        for i in 0..2 {
            churn_iteration(&env, &setup, i);
        }
        koke_gpu::testing::inject_loss_at_submission(&device, 1);
        let refused = device.begin_submission().expect("a slot").submit();
        assert!(
            matches!(refused, Err(SubmitError::DeviceLost)),
            "generation {generation}: {refused:?}"
        );
        let outcome = device.discard_deferred(koke_gpu::testing::FENCE_WAIT);
        assert!(
            matches!(outcome, Ok(QuiesceOutcome::Idle)),
            "generation {generation}: {outcome:?}"
        );
        let successor = open(device.epoch().next(), device.last_submitted());
        drop(setup);
        let lost = std::mem::replace(&mut device, successor);
        assert!(
            lost.destroy().is_ok(),
            "generation {generation}: something still holds the lost device"
        );
        let now = census.snapshot();
        assert_eq!(
            now.count(census_keys::DEVICES),
            1,
            "generation {generation}"
        );
        assert!(
            now == census_baseline,
            "generation {generation}: {}",
            census_baseline.diff(&now)
        );
        assert_eq!(
            device.memory_report().by_category,
            memory_baseline,
            "generation {generation}"
        );
        assert_eq!(
            koke_gpu::testing::FdHistogram::capture(),
            fd_baseline,
            "generation {generation}"
        );
        assert_eq!(
            sink.error_count(),
            0,
            "generation {generation}: {:?}",
            sink.messages()
        );
    }
    assert!(device.destroy().is_ok(), "the test holds the only handle");
    assert_eq!(sink.error_count(), 0, "{:?}", sink.messages());
    env.finish();
}

/// M-FENCE-DEVICE: two devices opened on one node have their own ids, and the fence of a
/// submission names the device that submitted it.
#[test]
fn fences_name_the_device_that_submitted_them() {
    let env = GpuTestEnv::new("fences_name_the_device_that_submitted_them");
    let device = env.device();
    let other = GpuDevice::open(DeviceOptions {
        node: device.info().render_node,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2"),
        epoch: koke_gpu::DeviceEpoch::FIRST,
        timeline_from: Default::default(),
    })
    .expect("a second device");
    let diagnostics = other.diagnostics();
    assert_ne!(device.id(), other.id());
    assert_eq!(
        device.id(),
        device.clone().id(),
        "a clone is the same device"
    );

    let ours = device
        .begin_submission()
        .expect("a slot")
        .submit()
        .expect("a submission of the device");
    let theirs = other
        .begin_submission()
        .expect("a slot")
        .submit()
        .expect("a submission of the other device");
    assert_eq!(ours.device(), device.id());
    assert_eq!(theirs.device(), other.id());
    wait(&ours);
    wait(&theirs);
    drop(other);
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
    env.finish();
}

#[test]
fn target_in_inputs_is_error() {
    let env = GpuTestEnv::new("target_in_inputs_is_error");
    let device = env.device();
    let image = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(true, true, false, false),
        ))
        .expect("an image");
    let clone = image.clone();
    let mut s = device.begin_submission().expect("a slot");
    let result = s
        .render(
            Target::Image(&image),
            Load::Discard,
            full((16, 16)),
            &[Input::Image(&clone)],
        )
        .map(drop);
    assert!(matches!(contract(result), ContractError::TargetIsInput));
    let buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ARGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    let foreign = device
        .import_dmabuf(&buffer.desc(&planes), ForeignUsage::RenderTarget)
        .expect("an import");
    let result = s
        .render(
            Target::Foreign(&foreign),
            Load::Discard,
            full((16, 16)),
            &[Input::Foreign(&foreign)],
        )
        .map(drop);
    assert!(matches!(contract(result), ContractError::TargetIsInput));
    drop(s);
    drop((image, clone, foreign));
    env.finish();
}

/// Two imports of one buffer object are two Vulkan images of the same memory: rendering to
/// one while sampling the other is the target read as an input.
#[test]
fn target_and_input_of_one_bo_is_error() {
    let env = GpuTestEnv::new("target_and_input_of_one_bo_is_error");
    let device = env.device();
    let buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ARGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    let target = device
        .import_dmabuf(&buffer.desc(&planes), ForeignUsage::RenderTarget)
        .expect("the target import");
    let texture = device
        .import_dmabuf(&buffer.desc(&planes), ForeignUsage::Sampled)
        .expect("the texture import");
    let mut s = device.begin_submission().expect("a slot");
    let result = s
        .render(
            Target::Foreign(&target),
            Load::Discard,
            full((16, 16)),
            &[Input::Foreign(&texture)],
        )
        .map(drop);
    assert!(matches!(contract(result), ContractError::TargetIsInput));
    drop(s);
    drop((target, texture));
    env.finish();
}

/// Imports of one buffer object in one submission (GPU-5): reading it through several
/// imports is allowed, as a client may send one BO as several `wl_buffer`s. Each import is
/// acquired from and released to the foreign queue family on its own; none of them writes.
#[test]
fn read_only_imports_of_one_bo_share_a_submission() {
    let env = GpuTestEnv::new("read_only_imports_of_one_bo_share_a_submission");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Rgba8Unorm);
    let target = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, true),
        ))
        .expect("a target");
    let buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ARGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    let import = |usage| {
        device
            .import_dmabuf(&buffer.desc(&planes), usage)
            .expect("an import")
    };
    let green = [0.0, 1.0, 0.0, 1.0];
    let writer = import(ForeignUsage::RenderTarget);
    let mut s = device.begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Foreign(&writer),
            Load::Clear(green),
            full((16, 16)),
            &[],
        )
        .expect("the clear"),
    );
    wait(&s.submit().expect("the clear"));
    drop(writer);

    let (first, second) = (import(ForeignUsage::Sampled), import(ForeignUsage::Sampled));
    let mut s = device.begin_submission().expect("a slot");
    {
        let mut pass = s
            .render(
                Target::Image(&target),
                Load::Clear([0.0; 4]),
                full((16, 16)),
                &[Input::Foreign(&first), Input::Foreign(&second)],
            )
            .expect("two read-only imports of one BO");
        let half = |x| PxRect {
            x,
            y: 0,
            width: 8,
            height: 16,
        };
        for (input, x, u) in [(0, 0, 0.0), (1, 8, 0.5)] {
            pass.draw(
                &pipelines.texture,
                &quad(half(x), (16, 16), [u, 0.0, u + 0.5, 1.0], [1.0; 4]),
                Some((input, Filter::Nearest)),
            )
            .expect("a draw");
        }
    }
    let direct = s
        .copy_to_host(Input::Foreign(&second), full((16, 16)))
        .expect("a copy of the second import in the same submission");
    let rendered = s
        .copy_to_host(Input::Image(&target), full((16, 16)))
        .expect("a copy of the target");
    wait(&s.submit().expect("submit"));
    // ARGB8888 is B, G, R, A in memory; green reads the same either way.
    for (name, read) in [("direct", &direct), ("rendered", &rendered)] {
        let bytes = read.bytes().expect("completed");
        let (pixels, _) = bytes.as_chunks::<4>();
        for (i, px) in pixels.iter().enumerate() {
            assert_eq!(*px, [0, 255, 0, 255], "{name}: pixel {i}");
        }
    }
    drop((direct, rendered, first, second, target, pipelines));
    env.finish();
}

/// A submission that writes a buffer object through one import uses no other import of it,
/// whichever comes first: the acquire of one import is not ordered against the writes
/// through the other.
#[test]
fn a_written_bo_is_used_through_one_import_per_submission() {
    let env = GpuTestEnv::new("a_written_bo_is_used_through_one_import_per_submission");
    let device = env.device();
    let own = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("a target");
    let buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ARGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    let import = |usage| {
        device
            .import_dmabuf(&buffer.desc(&planes), usage)
            .expect("an import")
    };
    let (written, read) = (
        import(ForeignUsage::RenderTarget),
        import(ForeignUsage::Sampled),
    );
    let sample = |s: &mut koke_gpu::Submission<'_>| {
        s.render(
            Target::Image(&own),
            Load::Discard,
            full((16, 16)),
            &[Input::Foreign(&read)],
        )
        .map(drop)
    };
    let write = |s: &mut koke_gpu::Submission<'_>| {
        s.render(
            Target::Foreign(&written),
            Load::Clear([0.0; 4]),
            full((16, 16)),
            &[],
        )
        .map(drop)
    };

    let mut s = device.begin_submission().expect("a slot");
    write(&mut s).expect("the write");
    assert!(matches!(
        contract(sample(&mut s)),
        ContractError::AliasedImport
    ));
    let result = s.copy_to_host(Input::Foreign(&read), full((16, 16)));
    assert!(matches!(contract(result), ContractError::AliasedImport));
    write(&mut s).expect("the written import may be used again");
    wait(&s.submit().expect("the write"));

    let mut s = device.begin_submission().expect("a slot");
    sample(&mut s).expect("the other import in the next submission");
    assert!(matches!(
        contract(write(&mut s)),
        ContractError::AliasedImport
    ));
    wait(&s.submit().expect("the read"));
    drop((written, read, own));
    env.finish();
}

/// A fence of `wait_for` must be a sync_file before Vulkan imports it: a pipe that is not
/// readable yet fails the submission without a Vulkan call.
#[test]
fn wait_for_rejects_a_non_sync_file() {
    let env = GpuTestEnv::new("wait_for_rejects_a_non_sync_file");
    let device = env.device();
    let (pipe, _writer) = std::io::pipe().expect("a pipe");
    let mut s = device.begin_submission().expect("a slot");
    s.wait_for(SyncFile::from_fd(std::os::fd::OwnedFd::from(pipe)));
    let result = s.submit();
    assert!(
        matches!(
            result,
            Err(SubmitError::Gpu(GpuError::Sync(SyncError::Ioctl(_))))
        ),
        "{result:?}"
    );
    let fence = device
        .begin_submission()
        .expect("the slot is back")
        .submit()
        .expect("a submission");
    wait(&fence);
    env.finish();
}

#[test]
fn sync_file_checked_constructor_accepts_only_sync_files() {
    let env = GpuTestEnv::new("sync_file_checked_constructor_accepts_only_sync_files");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Bgra8Unorm);
    let heavy = support::Heavy::new(device);
    let fence = heavy.submit(device, &pipelines);
    let exported = fence
        .try_export()
        .expect("a duplicate")
        .expect("a pending fence");
    let checked = SyncFile::try_from_fd(exported.into_fd()).expect("a render fence is a sync_file");
    let (pipe, _writer) = std::io::pipe().expect("a pipe");
    assert!(SyncFile::try_from_fd(std::os::fd::OwnedFd::from(pipe)).is_err());
    let buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ARGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let dmabuf = buffer.fd().try_clone_to_owned().expect("dup");
    assert!(SyncFile::try_from_fd(dmabuf).is_err(), "a dmabuf");
    wait(&fence);
    assert!(checked.is_signaled());
    drop((heavy, pipelines));
    env.finish();
}

/// Every sync_file that koke-gpu hands out is counted in `fd.sync_file` until it is dropped
/// or turned into a plain fd.
#[test]
fn handed_out_sync_files_are_counted() {
    let env = GpuTestEnv::new("handed_out_sync_files_are_counted");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Bgra8Unorm);
    let heavy = support::Heavy::new(device);
    let count = || env.census().snapshot().count(census_keys::FD_SYNC_FILE);
    let fence = heavy.submit(device, &pipelines);
    let before = count();
    let watched = device
        .completion_fence()
        .expect("the pending heavy pass has a fence");
    assert_eq!(count(), before + 1, "completion_fence");
    let exported = fence.try_export().expect("a duplicate").expect("pending");
    assert_eq!(count(), before + 2, "try_export");
    let clone = exported.try_clone().expect("a duplicate");
    assert_eq!(count(), before + 3, "a clone of a counted sync_file");
    let fd = clone.into_fd();
    assert_eq!(count(), before + 2, "a plain fd is no longer counted");
    drop((fd, exported, watched));
    assert_eq!(count(), before);
    wait(&fence);
    assert!(
        device.completion_fence().is_none(),
        "nothing to watch once the latest submission completed"
    );
    drop((heavy, pipelines));
    env.finish();
}

/// The largest render target is read from the device at open: the smaller of
/// maxFramebuffer and maxViewportDimensions, at least the 4096 that Vulkan guarantees.
#[test]
fn max_render_size_is_read_at_open() {
    let env = GpuTestEnv::new("max_render_size_is_read_at_open");
    let (width, height) = env.device().max_render_size();
    assert!(width >= 4096 && height >= 4096, "{width}x{height}");
    env.finish();
}

#[test]
fn area_out_of_bounds_is_error() {
    let env = GpuTestEnv::new("area_out_of_bounds_is_error");
    let device = env.device();
    let image = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("an image");
    let mut s = device.begin_submission().expect("a slot");
    for area in [
        PxRect {
            x: 0,
            y: 0,
            width: 0,
            height: 16,
        },
        PxRect {
            x: -1,
            y: 0,
            width: 8,
            height: 8,
        },
        PxRect {
            x: 8,
            y: 8,
            width: 9,
            height: 8,
        },
        PxRect {
            x: i32::MAX,
            y: 0,
            width: u32::MAX,
            height: 1,
        },
    ] {
        let result = s
            .render(Target::Image(&image), Load::Discard, area, &[])
            .map(drop);
        assert!(
            matches!(contract(result), ContractError::OutOfBounds { .. }),
            "{area:?}"
        );
    }
    drop(s);
    drop(image);
    env.finish();
}

/// The viewport is the whole target whatever the pass area: a quad placed in coordinates
/// of the whole target lands on the same pixels in a pass on part of it.
#[test]
fn quads_are_placed_in_whole_target_coordinates_in_a_partial_pass() {
    let env = GpuTestEnv::new("quads_are_placed_in_whole_target_coordinates_in_a_partial_pass");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Bgra8Unorm);
    let size = (64, 64);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Bgra8Unorm,
            usage(false, true, false, true),
        ))
        .expect("an image");
    let area = PxRect {
        x: 16,
        y: 16,
        width: 32,
        height: 32,
    };
    let dst = PxRect {
        x: 20,
        y: 24,
        width: 8,
        height: 12,
    };
    let mut s = device.begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Image(&image),
            Load::Clear([0.0, 0.0, 0.0, 1.0]),
            full(size),
            &[],
        )
        .expect("the background"),
    );
    {
        let mut pass = s
            .render(Target::Image(&image), Load::Preserve, area, &[])
            .expect("a pass on part of the target");
        let red = quad(dst, size, [0.0; 4], [1.0, 0.0, 0.0, 1.0]);
        pass.draw(&pipelines.solid, &red, None).expect("red");
    }
    let readback = s
        .copy_to_host(Input::Image(&image), full(size))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    compare(
        &env,
        "partial pass",
        readback.bytes().expect("complete"),
        size,
        false,
        |x, y| {
            let inside = (20..28).contains(&x) && (24..36).contains(&y);
            (
                if inside {
                    [0, 0, 255, 255]
                } else {
                    [0, 0, 0, 255]
                },
                false,
            )
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((readback, image, pipelines));
    env.finish();
}

#[test]
fn scissor_is_clamped_to_area() {
    let env = GpuTestEnv::new("scissor_is_clamped_to_area");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Bgra8Unorm);
    let size = (32, 32);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Bgra8Unorm,
            usage(false, true, false, true),
        ))
        .expect("an image");
    let area = PxRect {
        x: 8,
        y: 8,
        width: 16,
        height: 16,
    };
    let everywhere = quad(full(size), size, [0.0; 4], [1.0, 0.0, 0.0, 1.0]);
    let mut s = device.begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Image(&image),
            Load::Clear([0.0, 0.0, 0.0, 1.0]),
            full(size),
            &[],
        )
        .expect("the background"),
    );
    {
        let mut pass = s
            .render(Target::Image(&image), Load::Preserve, area, &[])
            .expect("a pass on the area");
        pass.scissor(PxRect {
            x: -100,
            y: -100,
            width: 1000,
            height: 1000,
        });
        pass.draw(&pipelines.solid, &everywhere, None).expect("red");
        pass.scissor(PxRect {
            x: 100,
            y: 100,
            width: 4,
            height: 4,
        });
        let green = quad(full(size), size, [0.0; 4], [0.0, 1.0, 0.0, 1.0]);
        pass.draw(&pipelines.solid, &green, None)
            .expect("an empty scissor draws nothing");
    }
    let readback = s
        .copy_to_host(Input::Image(&image), full(size))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    compare(
        &env,
        "scissor",
        readback.bytes().expect("complete"),
        size,
        false,
        |x, y| {
            let inside = (8..24).contains(&x) && (8..24).contains(&y);
            (
                if inside {
                    [0, 0, 255, 255]
                } else {
                    [0, 0, 0, 255]
                },
                false,
            )
        },
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((readback, image, pipelines));
    env.finish();
}

#[test]
fn upload_rect_outside_image_is_error() {
    let env = GpuTestEnv::new("upload_rect_outside_image_is_error");
    let device = env.device();
    let image = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, false, true, false),
        ))
        .expect("an image");
    let src = [0u8; 32 * 32 * 4];
    let mut s = device.begin_submission().expect("a slot");
    for rect in [
        PxRect {
            x: 8,
            y: 0,
            width: 9,
            height: 1,
        },
        PxRect {
            x: -1,
            y: 0,
            width: 1,
            height: 1,
        },
        PxRect {
            x: 0,
            y: 16,
            width: 1,
            height: 1,
        },
    ] {
        assert!(
            matches!(
                contract(s.upload(&image, &[rect], &src, 16 * 4)),
                ContractError::OutOfBounds { .. }
            ),
            "{rect:?}"
        );
    }
    drop(s);
    drop(image);
    env.finish();
}

/// B1-02: the rectangles of one upload are the regions of one copy, which must not write a
/// texel twice (VUID-vkCmdCopyBufferToImage-pRegions-12483; validation does not check it):
/// overlapping ones are refused, staged or recorded at once. Rectangles that only touch
/// are disjoint.
#[test]
fn overlapping_upload_rectangles_are_refused() {
    let env = GpuTestEnv::new("overlapping_upload_rectangles_are_refused");
    let device = env.device();
    let size = (8, 4);
    let image = device
        .create_image(&image_desc(
            size,
            ImageFormat::Rgba8Unorm,
            usage(false, false, true, false),
        ))
        .expect("an image");
    let src = [0u8; 8 * 4 * 4];
    let rect = |x, y, width, height| PxRect {
        x,
        y,
        width,
        height,
    };
    let left = rect(0, 0, 4, 4);
    let overlapping = [
        ("the same rectangle twice", [left, left]),
        ("one inside the other", [full(size), rect(2, 1, 2, 2)]),
        ("a partial overlap", [left, rect(3, 2, 4, 2)]),
    ];
    let mut s = device.begin_submission().expect("a slot");
    for (what, rects) in overlapping {
        assert!(
            matches!(
                contract(device.stage_upload(&image, &rects, &src, 32)),
                ContractError::OverlappingRegions
            ),
            "staged: {what}"
        );
        assert!(
            matches!(
                contract(s.upload(&image, &rects, &src, 32)),
                ContractError::OverlappingRegions
            ),
            "recorded: {what}"
        );
    }
    let touching = [left, rect(4, 0, 4, 4)];
    assert!(
        device
            .stage_upload(&image, &touching, &src, 32)
            .expect("touching rectangles are disjoint")
            .is_some()
    );
    s.upload(&image, &touching, &src, 32)
        .expect("touching rectangles are disjoint");
    wait(&s.submit().expect("submit"));
    drop(image);
    env.finish();
}

/// The largest texture that uploads fill is read from the device at open: an upload image
/// of every format can be that wide and that tall, and one of some format not a pixel
/// more (the limit is the smallest of the formats').
#[test]
fn max_texture_size_fits_every_upload_format() {
    let env = GpuTestEnv::new("max_texture_size_fits_every_upload_format");
    let device = env.device();
    let (width, height) = device.max_texture_size();
    assert!(width >= 4096 && height >= 4096, "{width}x{height}");
    let upload = usage(true, false, true, false);
    let refused = |size, format| {
        matches!(
            device.create_image(&image_desc(size, format, upload)),
            Err(GpuError::Contract(ContractError::OutOfBounds {
                what: "image size"
            }))
        )
    };
    let formats = [
        ImageFormat::Rgba16Float,
        ImageFormat::Bgra8Unorm,
        ImageFormat::Rgba8Unorm,
        ImageFormat::A2r10g10b10Unorm,
        ImageFormat::A2b10g10r10Unorm,
        ImageFormat::R8Unorm,
    ];
    for format in formats {
        for size in [(width, 1), (1, height)] {
            device
                .create_image(&image_desc(size, format, upload))
                .unwrap_or_else(|e| panic!("{format:?} {size:?}: {e}"));
        }
    }
    assert!(formats.iter().any(|&f| refused((width + 1, 1), f)));
    assert!(formats.iter().any(|&f| refused((1, height + 1), f)));
    env.finish();
}

#[test]
fn upload_short_src_is_error() {
    let env = GpuTestEnv::new("upload_short_src_is_error");
    let device = env.device();
    let image = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, false, true, false),
        ))
        .expect("an image");
    let mut s = device.begin_submission().expect("a slot");
    let whole = full((16, 16));
    assert!(matches!(
        contract(s.upload(&image, &[whole], &[0; 16 * 16 * 4], 15 * 4)),
        ContractError::OutOfBounds { .. }
    ));
    assert!(matches!(
        contract(s.upload(&image, &[whole], &[0; 16 * 16 * 4 - 1], 16 * 4)),
        ContractError::OutOfBounds { .. }
    ));
    let last_row = PxRect {
        x: 4,
        y: 15,
        width: 4,
        height: 1,
    };
    // The last row ends at 15 * 80 + 8 * 4 = 1232 bytes with a stride of 80.
    assert!(matches!(
        contract(s.upload(&image, &[last_row], &[0; 1231], 80)),
        ContractError::OutOfBounds { .. }
    ));
    s.upload(&image, &[last_row], &[0; 1232], 80)
        .expect("exactly long enough");
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop(image);
    env.finish();
}

#[test]
fn pipeline_format_mismatch_is_error() {
    let env = GpuTestEnv::new("pipeline_format_mismatch_is_error");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Bgra8Unorm);
    let image = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba16Float,
            usage(false, true, false, false),
        ))
        .expect("an image");
    let buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ABGR8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    let abgr = device
        .import_dmabuf(&buffer.desc(&planes), ForeignUsage::RenderTarget)
        .expect("an ABGR8888 target");
    let push = quad(full((16, 16)), (16, 16), [0.0; 4], [1.0; 4]);
    let mut s = device.begin_submission().expect("a slot");
    {
        let mut pass = s
            .render(Target::Image(&image), Load::Discard, full((16, 16)), &[])
            .expect("a pass");
        assert!(matches!(
            contract(pass.draw(&pipelines.solid, &push, None)),
            ContractError::FormatMismatch
        ));
    }
    {
        let mut pass = s
            .render(Target::Foreign(&abgr), Load::Discard, full((16, 16)), &[])
            .expect("a pass");
        assert!(matches!(
            contract(pass.draw(&pipelines.solid, &push, None)),
            ContractError::FormatMismatch
        ));
    }
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((image, abgr, pipelines));
    env.finish();
}

#[test]
fn missing_usage_is_error() {
    let env = GpuTestEnv::new("missing_usage_is_error");
    let device = env.device();
    let sampled_only = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(true, false, false, false),
        ))
        .expect("an image");
    let target_only = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("an image");
    let buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ARGB8888,
        rgb_modifier(env.device()),
        GbmUsage::Rendering,
    );
    let planes = buffer.planes();
    let desc = buffer.desc(&planes);
    let sampled_import = device
        .import_dmabuf(&desc, ForeignUsage::Sampled)
        .expect("an import");
    let target_import = device
        .import_dmabuf(&desc, ForeignUsage::RenderTarget)
        .expect("an import");
    let area = full((16, 16));
    let mut s = device.begin_submission().expect("a slot");
    let needed = |e: ContractError| match e {
        ContractError::MissingUsage { needed } => needed,
        other => panic!("{other:?}"),
    };
    let render = |s: &mut koke_gpu::Submission<'_>, t: Target<'_>, i: &[Input<'_>]| {
        s.render(t, Load::Discard, area, i).map(drop)
    };
    assert_eq!(
        needed(contract(render(&mut s, Target::Image(&sampled_only), &[]))),
        "render_target"
    );
    assert_eq!(
        needed(contract(render(
            &mut s,
            Target::Foreign(&sampled_import),
            &[]
        ))),
        "render_target"
    );
    assert_eq!(
        needed(contract(render(
            &mut s,
            Target::Image(&target_only),
            &[Input::Foreign(&target_import)]
        ))),
        "sampled"
    );
    assert_eq!(
        needed(contract(render(
            &mut s,
            Target::Foreign(&target_import),
            &[Input::Image(&target_only)]
        ))),
        "sampled"
    );
    assert_eq!(
        needed(contract(s.upload(&sampled_only, &[area], &[0; 1024], 64))),
        "upload_dst"
    );
    assert_eq!(
        needed(contract(s.copy_to_host(Input::Image(&sampled_only), area))),
        "copy_src"
    );
    drop(s);
    drop((sampled_only, target_only, sampled_import, target_import));
    env.finish();
}

// ---------------------------------------------------------------------------------------
// Churn

/// The resources that every churn iteration shares.
struct ChurnSetup {
    device: GpuDevice,
    pipelines: Pipelines,
    target_buffer: TestBuffer,
    pixels: Vec<u8>,
}

/// One iteration: imports a texture and the target, uploads an shm texture, draws both,
/// submits and drops everything.
fn churn_iteration(env: &GpuTestEnv, setup: &ChurnSetup, i: usize) {
    let device = &setup.device;
    let modifiers = rgb_modifiers(device);
    let texture_buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ARGB8888,
        modifiers[i % modifiers.len()].1,
        GbmUsage::Rendering,
    );
    let planes = texture_buffer.planes();
    let texture = device
        .import_dmabuf(&texture_buffer.desc(&planes), ForeignUsage::Sampled)
        .expect("a texture import");
    let target_planes = setup.target_buffer.planes();
    let target = device
        .import_dmabuf(
            &setup.target_buffer.desc(&target_planes),
            ForeignUsage::RenderTarget,
        )
        .expect("a target import");
    let shm = device
        .create_image(&ImageDesc {
            category: MemoryCategory::ShmTexture,
            mip_levels: 1,
            ..image_desc(
                (16, 16),
                ImageFormat::Bgra8Unorm,
                usage(true, false, true, false),
            )
        })
        .expect("an shm texture");
    let mut s = device.begin_submission().expect("a slot");
    s.upload(&shm, &[full((16, 16))], &setup.pixels, 64)
        .expect("an upload");
    {
        let inputs = [Input::Foreign(&texture), Input::Image(&shm)];
        let mut pass = s
            .render(
                Target::Foreign(&target),
                Load::Clear(CLEAR),
                full((64, 64)),
                &inputs,
            )
            .expect("a pass");
        for (index, x) in [(0, 0), (1, 32)] {
            let dst = PxRect {
                x,
                y: 0,
                width: 32,
                height: 32,
            };
            pass.draw(
                &setup.pipelines.texture,
                &quad(dst, (64, 64), [0.0, 0.0, 1.0, 1.0], [1.0; 4]),
                Some((index, Filter::Linear)),
            )
            .expect("a draw");
        }
    }
    let fence = s.submit().expect("submit");
    if i % 3 == 2 {
        wait(&fence);
        device.maintain().expect("maintain");
    }
}

fn churn(test: &str, iterations: usize) {
    let mut env = GpuTestEnv::new(test);
    let device = env.device().clone();
    let setup = ChurnSetup {
        pipelines: Pipelines::new(&device, ImageFormat::Bgra8Unorm),
        target_buffer: env.buffers().allocate(
            64,
            64,
            Fourcc::ARGB8888,
            support::clear_modifier(env.device()),
            GbmUsage::ScanoutRendering,
        ),
        pixels: (0..16 * 16 * 4).map(|i| (i * 7) as u8).collect(),
        device,
    };
    // The warm-up as a GPU that finishes each upload before the next; the end as one too
    // slow to finish any of a cycle's uploads. The baseline holds either way: the idle
    // staging buffers are a cache whose size follows the GPU's pace, so both ends first
    // fill it to the most a cycle can hold.
    for i in 0..8 {
        churn_iteration(&env, &setup, i);
        env.settle();
    }
    churn_uploads_at_once(&setup);
    let baseline = env.baseline();
    for i in 0..iterations {
        churn_iteration(&env, &setup, i);
    }
    env.settle();
    churn_uploads_at_once(&setup);
    env.assert_back_to(&baseline);
    drop(setup);
    env.finish();
}

/// The most uploads a churn cycle has in flight at once: three iterations go by between
/// waits (`churn_iteration`).
const CHURN_UPLOADS_IN_FLIGHT: usize = 3;

/// Uploads as many shm textures in one submission as a churn cycle can have in flight, then
/// waits: none of their staging buffers can be reused within the submission, so the idle
/// staging buffers (m3-plan Z4) reach the most that a GPU too slow to finish any of a
/// cycle's uploads before the next leaves them.
fn churn_uploads_at_once(setup: &ChurnSetup) {
    let device = &setup.device;
    let images: Vec<_> = (0..CHURN_UPLOADS_IN_FLIGHT)
        .map(|_| {
            device
                .create_image(&ImageDesc {
                    category: MemoryCategory::ShmTexture,
                    mip_levels: 1,
                    ..image_desc(
                        (16, 16),
                        ImageFormat::Bgra8Unorm,
                        usage(true, false, true, false),
                    )
                })
                .expect("an shm texture")
        })
        .collect();
    let mut s = device.begin_submission().expect("a slot");
    for image in &images {
        s.upload(image, &[full((16, 16))], &setup.pixels, 64)
            .expect("an upload");
    }
    wait(&s.submit().expect("submit"));
    device.maintain().expect("maintain");
}

#[test]
fn churn_import_upload_draw_drop_returns_to_baseline() {
    churn("churn_import_upload_draw_drop_returns_to_baseline", 200);
}

#[test]
#[ignore = "heavy: 1000 iterations; run with --run-ignored only after asking"]
fn churn_import_upload_draw_drop_returns_to_baseline_1000() {
    churn(
        "churn_import_upload_draw_drop_returns_to_baseline_1000",
        1000,
    );
}

/// Records `count` sections on a 64x64 target and marks each with its index from 1: the
/// odd ones a heavy draw of `iterations`, the even ones a clear only.
fn marked_sections(
    device: &GpuDevice,
    pipelines: &Pipelines,
    count: u16,
    iterations: u32,
) -> koke_gpu::RenderFence {
    let usage = ImageUsage {
        render_target: true,
        ..ImageUsage::default()
    };
    let target = device
        .create_image(&image_desc((64, 64), ImageFormat::Rgba8Unorm, usage))
        .expect("the target");
    let mut s = device.begin_submission().expect("a slot");
    for tag in 1..=count {
        {
            let mut pass = s
                .render(
                    Target::Image(&target),
                    Load::Clear(CLEAR_8BIT),
                    full((64, 64)),
                    &[],
                )
                .expect("the pass");
            if tag % 2 == 1 {
                pass.draw(&pipelines.heavy, &iterations.to_ne_bytes(), None)
                    .expect("the heavy draw");
            }
        }
        s.mark_time(tag);
    }
    s.submit().expect("the submission")
}

/// Z3 (m3-plan 3 の 52): the timestamps between a submission's marked sections, read once it
/// has completed, are monotonic (each section begins where the one before ended), name the
/// marks' tags in order, put the heavy sections above the clears, and together lie within
/// the time from the submit to the fence's signal. The device's one query pool is counted.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the submission's span is wall time; there is no Clock to inject"
)]
fn marked_sections_are_monotonic_and_within_the_submissions_span() {
    let env = GpuTestEnv::new("marked_sections_are_monotonic_and_within_the_submissions_span");
    let device = env.device();
    assert!(device.writes_timestamps(), "the queue writes timestamps");
    assert_eq!(env.census().snapshot().count(census_keys::QUERY_POOLS), 1);
    let pipelines = Pipelines::new(device, ImageFormat::Rgba8Unorm);
    let submitted = std::time::Instant::now();
    let fence = marked_sections(device, &pipelines, 4, support::Heavy::ITERATIONS / 10);
    wait(&fence);
    let span = submitted.elapsed();
    let koke_gpu::SubmissionTimes::Measured(sections) = device.submission_times(fence.point())
    else {
        panic!("no times: {:?}", device.submission_times(fence.point()));
    };
    let tags: Vec<u16> = sections.iter().map(|s| s.tag).collect();
    assert_eq!(tags, [1, 2, 3, 4]);
    assert_eq!(sections[0].start, std::time::Duration::ZERO);
    for pair in sections.windows(2) {
        assert_eq!(pair[1].start, pair[0].end, "{sections:?}");
    }
    assert!(sections.iter().all(|s| s.end >= s.start), "{sections:?}");
    let sum: std::time::Duration = sections.iter().map(|s| s.duration()).sum();
    assert_eq!(sum, sections[3].end);
    assert!(sum <= span, "{sum:?} of sections in a span of {span:?}");
    for heavy in [0, 2] {
        assert!(
            sections[heavy].duration() > sections[heavy + 1].duration(),
            "{sections:?}"
        );
    }
    drop((fence, pipelines));
    env.finish();
}

/// Z3: the times of a submission still running are pending, and asking does not wait for it.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the submission's span is wall time; there is no Clock to inject"
)]
fn the_times_of_a_running_submission_are_pending_without_a_wait() {
    let env = GpuTestEnv::new("the_times_of_a_running_submission_are_pending_without_a_wait");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Rgba8Unorm);
    let fence = marked_sections(device, &pipelines, 1, support::Heavy::ITERATIONS);
    let asked = std::time::Instant::now();
    let times = device.submission_times(fence.point());
    let took = asked.elapsed();
    assert_eq!(times, koke_gpu::SubmissionTimes::Pending);
    assert!(
        took < std::time::Duration::from_millis(5),
        "asking took {took:?}"
    );
    wait(&fence);
    assert!(matches!(
        device.submission_times(fence.point()),
        koke_gpu::SubmissionTimes::Measured(s) if s.len() == 1
    ));
    drop((fence, pipelines));
    env.finish();
}

/// Z3: a queue that writes no timestamps (`timestampValidBits` 0, as the testing hook makes
/// this one), a submission without marks, one with more marks than a submission holds (63
/// since M7's G5, ADR-014's addendum: the 64th is one too many), and a point the device never
/// submitted have unknown times.
#[test]
fn times_without_timestamps_are_unknown() {
    let env = GpuTestEnv::new("times_without_timestamps_are_unknown");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Rgba8Unorm);
    let unknown = |fence: &koke_gpu::RenderFence| {
        wait(fence);
        assert_eq!(
            device.submission_times(fence.point()),
            koke_gpu::SubmissionTimes::Unknown
        );
    };
    unknown(&device.begin_submission().unwrap().submit().unwrap());
    let full = marked_sections(device, &pipelines, 63, 1);
    wait(&full);
    assert!(matches!(
        device.submission_times(full.point()),
        koke_gpu::SubmissionTimes::Measured(s) if s.len() == 63
    ));
    unknown(&marked_sections(device, &pipelines, 64, 1));
    assert_eq!(
        device.submission_times(device.last_submitted().next()),
        koke_gpu::SubmissionTimes::Unknown
    );
    koke_gpu::testing::write_timestamps(device, false);
    assert!(!device.writes_timestamps());
    unknown(&marked_sections(device, &pipelines, 2, 1));
    drop(pipelines);
    env.finish();
}

// ---------------------------------------------------------------------------------------
// M4: the shared layout (ADR-014 addendum M4) and the order of passes and uploads

/// A 16x16 RGBA8 image of one color.
fn filled(device: &GpuDevice, rgba: [u8; 4], usage: ImageUsage) -> koke_gpu::Image {
    let image = device
        .create_image(&image_desc((16, 16), ImageFormat::Rgba8Unorm, usage))
        .expect("an image");
    let mut s = device.begin_submission().expect("a slot");
    s.upload(&image, &[full((16, 16))], &rgba.repeat(16 * 16), 64)
        .expect("the upload");
    wait(&s.submit().expect("submit"));
    image
}

fn pipeline(
    device: &GpuDevice,
    vertex: &str,
    fragment: &str,
    geometry: Geometry,
) -> Result<koke_gpu::Pipeline, GpuError> {
    device.create_pipeline(&PipelineDesc {
        vertex: spv(vertex),
        fragment: spv(fragment),
        target: ImageFormat::Rgba8Unorm,
        blend: Blend::Replace,
        geometry,
    })
}

/// ADR-014 addendum M4, 4 (P0's path 2): a pass marked before uploads samples a texture,
/// then the same submission uploads new texels into it. The pass's result holds the old
/// texels and the texture the new ones, with no synchronization validation message: the
/// tracked uses order the upload's write after the pass's read.
#[test]
fn a_pass_before_uploads_samples_the_old_texels() {
    let env = GpuTestEnv::new("a_pass_before_uploads_samples_the_old_texels");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Rgba8Unorm);
    let old = [10, 20, 30, 255];
    let new = [200, 150, 100, 255];
    let texture = filled(device, old, usage(true, false, true, true));
    let result = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, true),
        ))
        .expect("the pass's target");
    let mut s = device.begin_submission().expect("a slot");
    {
        let inputs = [Input::Image(&texture)];
        let mut pass = s
            .render_before_uploads(
                Target::Image(&result),
                Load::Clear([0.0; 4]),
                full((16, 16)),
                &inputs,
            )
            .expect("a pass before uploads");
        let push = quad(full((16, 16)), (16, 16), [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        pass.draw(&pipelines.texture, &push, Some((0, Filter::Nearest)))
            .expect("the texture");
    }
    s.upload(&texture, &[full((16, 16))], &new.repeat(16 * 16), 64)
        .expect("an upload after a pass before uploads");
    let staged = device
        .stage_upload(
            &texture,
            &[PxRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            }],
            &new,
            64,
        )
        .expect("staged")
        .expect("a rectangle");
    s.record_upload(staged)
        .expect("a staged upload after a pass before uploads");
    let passed = s
        .copy_to_host(Input::Image(&result), full((16, 16)))
        .expect("a copy of the pass's result");
    let uploaded = s
        .copy_to_host(Input::Image(&texture), full((16, 16)))
        .expect("a copy of the texture");
    wait(&s.submit().expect("submit"));
    assert_eq!(passed.bytes().expect("complete"), old.repeat(16 * 16));
    assert_eq!(uploaded.bytes().expect("complete"), new.repeat(16 * 16));
    drop((passed, uploaded, texture, result, pipelines));
    env.finish();
}

/// A pass marked before uploads comes before every upload and every other pass of its
/// submission; an upload never follows an unmarked pass.
#[test]
fn a_pass_before_uploads_after_an_upload_or_a_pass_is_refused() {
    let env = GpuTestEnv::new("a_pass_before_uploads_after_an_upload_or_a_pass_is_refused");
    let device = env.device();
    let target = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("a target");
    let texture = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(true, false, true, false),
        ))
        .expect("a texture");
    let pixels = [7; 16 * 16 * 4];

    let mut s = device.begin_submission().expect("a slot");
    drop(
        s.render_before_uploads(Target::Image(&target), Load::Discard, full((16, 16)), &[])
            .expect("a first pass before uploads"),
    );
    drop(
        s.render_before_uploads(Target::Image(&target), Load::Preserve, full((16, 16)), &[])
            .expect("a second pass before uploads"),
    );
    s.upload(&texture, &[full((16, 16))], &pixels, 64)
        .expect("an upload");
    assert!(matches!(
        contract(s.render_before_uploads(
            Target::Image(&target),
            Load::Preserve,
            full((16, 16)),
            &[]
        )),
        ContractError::PassOrder
    ));
    drop(
        s.render(Target::Image(&target), Load::Preserve, full((16, 16)), &[])
            .expect("a pass after the uploads"),
    );
    assert!(matches!(
        contract(s.upload(&texture, &[full((16, 16))], &pixels, 64)),
        ContractError::UploadAfterPass
    ));
    assert!(matches!(
        contract(s.render_before_uploads(
            Target::Image(&target),
            Load::Preserve,
            full((16, 16)),
            &[]
        )),
        ContractError::PassOrder
    ));
    wait(
        &s.submit()
            .expect("the refused steps leave the submission usable"),
    );

    let mut s = device.begin_submission().expect("a slot");
    drop(
        s.render(Target::Image(&target), Load::Discard, full((16, 16)), &[])
            .expect("a pass"),
    );
    assert!(matches!(
        contract(s.render_before_uploads(
            Target::Image(&target),
            Load::Preserve,
            full((16, 16)),
            &[]
        )),
        ContractError::PassOrder
    ));
    drop(s);
    drop((target, texture));
    env.finish();
}

/// ADR-014 addendum M4, 5: a pipeline samples binding 0, binding 1 or both; each binding
/// takes its own pass input.
#[test]
fn a_pipeline_samples_binding_0_and_1() {
    let env = GpuTestEnv::new("a_pipeline_samples_binding_0_and_1");
    let device = env.device();
    let sampled = usage(true, false, true, false);
    let red = filled(device, [255, 0, 0, 255], sampled);
    let green = filled(device, [0, 255, 0, 255], sampled);
    let both = pipeline(
        device,
        "quad.vert.spv",
        "contract/binding01.frag.spv",
        Geometry::Quad,
    )
    .expect("binding 0 and 1");
    let second = pipeline(
        device,
        "fullscreen.vert.spv",
        "contract/binding1.frag.spv",
        Geometry::FullscreenTriangle,
    )
    .expect("binding 1 only");
    let texture = Pipelines::new(device, ImageFormat::Rgba8Unorm).texture;
    let target = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, true),
        ))
        .expect("a target");
    let push = quad(full((16, 16)), (16, 16), [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
    let left = PxRect {
        x: 0,
        y: 0,
        width: 8,
        height: 16,
    };
    let right = PxRect { x: 8, ..left };
    let mut s = device.begin_submission().expect("a slot");
    {
        let inputs = [Input::Image(&red), Input::Image(&green)];
        let mut pass = s
            .render(
                Target::Image(&target),
                Load::Clear([0.0; 4]),
                full((16, 16)),
                &inputs,
            )
            .expect("a pass");
        // Red from binding 0 and green from binding 1: yellow on the left.
        pass.scissor(left);
        pass.draw_textures(
            &both,
            &push,
            [Some((0, Filter::Nearest)), Some((1, Filter::Nearest))],
        )
        .expect("both bindings");
        // Swapped, each channel reads the other image's zero: black on the right.
        pass.scissor(right);
        pass.draw_textures(
            &both,
            &push,
            [Some((1, Filter::Nearest)), Some((0, Filter::Nearest))],
        )
        .expect("both bindings, swapped");
        assert!(matches!(
            contract(pass.draw(&both, &push, Some((0, Filter::Nearest)))),
            ContractError::MissingTexture
        ));
        assert!(matches!(
            contract(pass.draw_textures(
                &texture,
                &push,
                [Some((0, Filter::Nearest)), Some((1, Filter::Nearest))]
            )),
            ContractError::UndeclaredTexture
        ));
        assert!(matches!(
            contract(pass.draw(&second, &[], Some((0, Filter::Nearest)))),
            ContractError::UndeclaredTexture
        ));
        assert!(matches!(
            contract(pass.draw_textures(&second, &[], [None, Some((2, Filter::Nearest))])),
            ContractError::OutOfBounds { .. }
        ));
    }
    let readback = s
        .copy_to_host(Input::Image(&target), full((16, 16)))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    let bytes = readback.bytes().expect("complete");
    for y in 0..16 {
        for x in 0..16 {
            let at = (y * 16 + x) * 4;
            let expected = if x < 8 {
                [255, 255, 0, 255]
            } else {
                [0, 0, 0, 255]
            };
            assert_eq!(bytes[at..at + 4], expected, "({x}, {y})");
        }
    }
    drop(readback);

    // A pipeline of binding 1 alone reads its input through that binding.
    let mut s = device.begin_submission().expect("a slot");
    {
        let inputs = [Input::Image(&green)];
        let mut pass = s
            .render(
                Target::Image(&target),
                Load::Discard,
                full((16, 16)),
                &inputs,
            )
            .expect("a pass");
        pass.draw_textures(&second, &[], [None, Some((0, Filter::Nearest))])
            .expect("binding 1");
    }
    let readback = s
        .copy_to_host(Input::Image(&target), full((16, 16)))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    assert_eq!(
        readback.bytes().expect("complete"),
        [0, 255, 0, 255].repeat(16 * 16)
    );
    drop((readback, red, green, both, second, texture, target));
    env.finish();
}

/// ADR-014 addendum M4, 2: a fragment stage reads all 256 bytes of the push range.
#[test]
fn a_push_block_of_256_bytes_reaches_the_shader() {
    let env = GpuTestEnv::new("a_push_block_of_256_bytes_reaches_the_shader");
    let device = env.device();
    let wide = pipeline(
        device,
        "fullscreen.vert.spv",
        "contract/push256.frag.spv",
        Geometry::FullscreenTriangle,
    )
    .expect("a 256-byte push block");
    let target = device
        .create_image(&image_desc(
            (16, 1),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, true),
        ))
        .expect("a target");
    // Column x shows v[x]: 16 colors of exact 8-bit codes.
    let colors: Vec<[u8; 4]> = (0..16u8).map(|i| [i * 16, 255 - i, i, 255]).collect();
    let push: Vec<u8> = colors
        .iter()
        .flat_map(|c| c.map(|v| f32::from(v) / 255.0))
        .flat_map(f32::to_ne_bytes)
        .collect();
    assert_eq!(push.len(), 256);
    let mut s = device.begin_submission().expect("a slot");
    {
        let mut pass = s
            .render(Target::Image(&target), Load::Discard, full((16, 1)), &[])
            .expect("a pass");
        pass.draw(&wide, &push, None).expect("256 bytes");
        assert!(matches!(
            contract(pass.draw(&wide, &[0; 257], None)),
            ContractError::PushConstantsTooLarge { max: 256, got: 257 }
        ));
    }
    let readback = s
        .copy_to_host(Input::Image(&target), full((16, 1)))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    assert_eq!(readback.bytes().expect("complete"), colors.concat());
    drop((readback, wide, target));
    env.finish();
}

/// ADR-014 addendum M4, 6: a grid pipeline draws 6 vertices per cell, so a 4x3 grid that
/// spans the target covers every cell; a grid without cells is refused.
#[test]
fn a_grid_pipeline_draws_every_cell() {
    let env = GpuTestEnv::new("a_grid_pipeline_draws_every_cell");
    let device = env.device();
    let grid = pipeline(
        device,
        "grid.vert.spv",
        "solid.frag.spv",
        Geometry::Grid { cols: 4, rows: 3 },
    )
    .expect("a grid");
    assert!(matches!(
        contract(pipeline(
            device,
            "grid.vert.spv",
            "solid.frag.spv",
            Geometry::Grid { cols: 0, rows: 3 },
        )),
        ContractError::OutOfBounds {
            what: "grid geometry"
        }
    ));
    let size = (32, 24);
    let target = device
        .create_image(&image_desc(
            size,
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, true),
        ))
        .expect("a target");
    let mut push = quad(full(size), size, [0.0, 0.0, 1.0, 1.0], CLEAR_8BIT);
    push.extend([4u32, 3, 0, 0].iter().flat_map(|v| v.to_ne_bytes()));
    let mut s = device.begin_submission().expect("a slot");
    {
        let mut pass = s
            .render(
                Target::Image(&target),
                Load::Clear([0.0; 4]),
                full(size),
                &[],
            )
            .expect("a pass");
        pass.draw(&grid, &push, None).expect("the grid");
    }
    let readback = s
        .copy_to_host(Input::Image(&target), full(size))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    let color = CLEAR_8BIT.map(|c| (c * 255.0).round() as u8);
    assert_eq!(
        readback.bytes().expect("complete"),
        color.repeat(32 * 24),
        "every cell drawn"
    );
    drop((readback, grid, target));
    env.finish();
}

/// ADR-005 addendum M4, 1 (the pool's budget counts real bytes): `image_bytes` tells, without
/// creating the image, the bytes the census counts once it is created, for every size class
/// shape the pools use, with mips, and for each format; and refuses what `create_image`
/// refuses.
#[test]
fn image_bytes_are_the_bytes_the_census_counts() {
    let env = GpuTestEnv::new("image_bytes_are_the_bytes_the_census_counts");
    let device = env.device();
    let census = || env.census().snapshot();
    let pooled = usage(true, true, false, true);
    let mut descs = vec![
        image_desc((64, 64), ImageFormat::Rgba16Float, pooled),
        image_desc((1280, 64), ImageFormat::Rgba16Float, pooled),
        image_desc((3840, 2304), ImageFormat::Rgba16Float, pooled),
        image_desc(
            (300, 199),
            ImageFormat::Rgba8Unorm,
            usage(true, false, true, false),
        ),
        image_desc(
            (63, 17),
            ImageFormat::A2b10g10r10Unorm,
            usage(false, true, false, true),
        ),
        ImageDesc {
            mip_levels: 12,
            ..image_desc(
                (3840, 2160),
                ImageFormat::Rgba8Unorm,
                usage(true, true, true, true),
            )
        },
    ];
    for format in [ImageFormat::Bgra8Unorm, ImageFormat::A2r10g10b10Unorm] {
        descs.push(image_desc((256, 128), format, pooled));
    }
    for d in descs {
        let bytes = device.image_bytes(&d).expect("a valid description");
        let before = census().bytes(census_keys::IMAGE_SCENE);
        let image = device.create_image(&d).expect("an image");
        assert_eq!(
            census().bytes(census_keys::IMAGE_SCENE) - before,
            bytes,
            "{d:?}"
        );
        assert!(
            bytes >= u64::from(d.width) * u64::from(d.height) * 4,
            "{d:?}: {bytes}"
        );
        drop(image);
    }
    assert!(matches!(
        contract(device.image_bytes(&image_desc((0, 64), ImageFormat::Rgba16Float, pooled))),
        ContractError::OutOfBounds { .. }
    ));
    assert!(matches!(
        contract(device.image_bytes(&image_desc(
            (64, 64),
            ImageFormat::Rgba16Float,
            ImageUsage::default()
        ))),
        ContractError::MissingUsage { .. }
    ));
    device.maintain().expect("maintain");
    env.finish();
}

/// ADR-005 addendum M4, 2: a pool image is counted under the key of its current holder.
#[test]
fn an_image_is_counted_as_its_holder() {
    let env = GpuTestEnv::new("an_image_is_counted_as_its_holder");
    let device = env.device();
    let image = device
        .create_image(&ImageDesc {
            category: MemoryCategory::PoolIdle,
            ..image_desc(
                (64, 64),
                ImageFormat::Rgba16Float,
                usage(true, true, false, false),
            )
        })
        .expect("an idle pool image");
    let census = || env.census().snapshot();
    let bytes = census().bytes(census_keys::IMAGE_POOL_IDLE);
    assert!(bytes >= 64 * 64 * 8, "{bytes}");
    assert_eq!(census().count(census_keys::IMAGE_POOL_IDLE), 1);
    image.count_as(MemoryCategory::Layer);
    assert_eq!(census().count(census_keys::IMAGE_POOL_IDLE), 0);
    assert_eq!(census().bytes(census_keys::IMAGE_POOL_IDLE), 0);
    assert_eq!(census().count(census_keys::IMAGE_LAYER), 1);
    assert_eq!(census().bytes(census_keys::IMAGE_LAYER), bytes);
    image.count_as(MemoryCategory::PoolReturning);
    assert_eq!(census().count(census_keys::IMAGE_LAYER), 0);
    assert_eq!(census().bytes(census_keys::IMAGE_POOL_RETURNING), bytes);
    drop(image);
    let maintained = device.maintain().expect("maintain");
    assert_eq!(maintained.pending, 0, "the unused image is destroyed");
    assert_eq!(census().count(census_keys::IMAGE_POOL_RETURNING), 0);
    env.finish();
}
