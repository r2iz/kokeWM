// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU tests of mip chains (ADR-014 addendum M4, 7 and 8): the contents of each level, the
//! use the generation leaves, and the sampler that reads the levels. In the crate, to read
//! each level and the tracked use.

use std::num::NonZeroU32;

use koke_resource::retire::GpuPoint;

use super::{full, wait};
use crate::barrier::ImageUse;
use crate::device::{DeviceEpoch, DeviceOptions, GpuDevice, Validation};
use crate::error::{ContractError, GpuError, SubmitError};
use crate::image::{Image, ImageDesc, ImageFormat, ImageUsage};
use crate::memory::MemoryCategory;
use crate::mip::level_extent;
use crate::pipeline::{Blend, Geometry, PipelineDesc};
use crate::submit::{Filter, Input, Load, Submission, Target};
use crate::testing::{GpuTestEnv, committed_shader, inject_loss_at_submission};

const MIP_USAGE: ImageUsage = ImageUsage {
    sampled: true,
    render_target: true,
    upload_dst: true,
    copy_src: true,
};

fn mipped(device: &GpuDevice, size: (u32, u32), format: ImageFormat, levels: u32) -> Image {
    device
        .create_image(&ImageDesc {
            width: size.0,
            height: size.1,
            format,
            usage: MIP_USAGE,
            opaque: false,
            category: MemoryCategory::Layer,
            mip_levels: levels,
        })
        .unwrap_or_else(|e| panic!("a {size:?} image of {levels} levels: {e}"))
}

/// Deterministic bytes (xorshift32).
fn noise(len: usize, mut seed: u32) -> Vec<u8> {
    (0..len)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 24) as u8
        })
        .collect()
}

/// The linear blit of a whole level of `src_size` (`channels` floats per texel) into one of
/// `dst_size`, as Vulkan defines it: each destination texel center maps into the source,
/// which is filtered bilinearly with its edges clamped.
fn linear_blit(src: &[f64], src_size: (u32, u32), dst_size: (u32, u32)) -> Vec<f64> {
    let (sw, sh) = (src_size.0 as usize, src_size.1 as usize);
    let (dw, dh) = (dst_size.0 as usize, dst_size.1 as usize);
    let taps = |dst: usize, dst_len: usize, src_len: usize| {
        let u = (dst as f64 + 0.5) * src_len as f64 / dst_len as f64 - 0.5;
        let i0 = u.floor();
        let t = u - i0;
        let clamp = |i: f64| (i.max(0.0) as usize).min(src_len - 1);
        (clamp(i0), clamp(i0 + 1.0), t)
    };
    let mut out = Vec::with_capacity(dw * dh * 4);
    for y in 0..dh {
        let (y0, y1, ty) = taps(y, dh, sh);
        for x in 0..dw {
            let (x0, x1, tx) = taps(x, dw, sw);
            for c in 0..4 {
                let at = |xx: usize, yy: usize| src[(yy * sw + xx) * 4 + c];
                let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
                let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
                out.push(top * (1.0 - ty) + bottom * ty);
            }
        }
    }
    out
}

/// Records the copy of every level of `image` to the host.
fn copy_levels(
    s: &mut Submission<'_>,
    image: &Image,
    size: (u32, u32),
    levels: u32,
) -> Vec<crate::submit::HostReadback> {
    (0..levels)
        .map(|level| {
            s.copy_level_to_host(image, level, full(level_extent(size, level)))
                .unwrap_or_else(|e| panic!("a copy of level {level}: {e}"))
        })
        .collect()
}

/// Noise of 64 codes around the middle: the blit's filter weights are rounded to the
/// device's subtexel precision (8 bits on the A770), so a texel is off the exact reference by
/// up to `2^-8` of its neighbours' spread; over 64 codes that is a quarter code, which with
/// the conversion's rounding stays within the one code of m4-plan 6.2. Full-range noise
/// would reach 1.5 codes.
fn mid_noise(len: usize, seed: u32) -> Vec<u8> {
    noise(len, seed)
        .into_iter()
        .map(|b| 96 + (b >> 2))
        .collect()
}

/// m4-plan 6.2: each level of an RGBA8 chain is the linear blit of the level above it, to
/// one code. The reference is computed from the GPU's level above, so the rounding of one
/// level is not carried into the next.
#[test]
fn each_mip_level_is_the_linear_blit_of_the_level_above() {
    let env = GpuTestEnv::new("each_mip_level_is_the_linear_blit_of_the_level_above");
    let device = env.device();
    for (size, what) in [
        ((3840, 2160), "4K"),
        ((63, 17), "odd"),
        ((300, 199), "NPOT"),
        ((1, 77), "1xN"),
    ] {
        let levels = crate::mip::max_levels(size);
        let image = mipped(device, size, ImageFormat::Rgba8Unorm, levels);
        let level0 = mid_noise((size.0 * size.1 * 4) as usize, size.0 * 7919 + size.1);
        let mut s = device.begin_submission().expect("a slot");
        s.upload(&image, &[full(size)], &level0, size.0 * 4)
            .expect("level 0");
        s.mark_time(1);
        s.generate_mips(&image).expect("the mip chain");
        s.mark_time(2);
        let copies = copy_levels(&mut s, &image, size, levels);
        let fence = s.submit().expect("submit");
        wait(&fence);
        if let crate::SubmissionTimes::Measured(sections) = device.submission_times(fence.point())
            && let Some(mips) = sections.iter().find(|s| s.tag == 2)
        {
            eprintln!(
                "{what} {size:?}: {levels} levels generated in {:?}",
                mips.duration()
            );
        }
        let bytes: Vec<&[u8]> = copies
            .iter()
            .map(|c| c.bytes().expect("complete"))
            .collect();
        assert_eq!(bytes[0], level0.as_slice(), "{what}: level 0 is the upload");
        for level in 1..levels as usize {
            let above = level_extent(size, level as u32 - 1);
            let extent = level_extent(size, level as u32);
            let src: Vec<f64> = bytes[level - 1].iter().map(|&b| f64::from(b)).collect();
            let expected = linear_blit(&src, above, extent);
            let worst = bytes[level]
                .iter()
                .zip(&expected)
                .map(|(&got, want)| (f64::from(got) - want).abs())
                .fold(0.0, f64::max);
            assert!(
                worst <= 1.0,
                "{what} {size:?}: level {level} ({extent:?}) is off by {worst} codes"
            );
        }
        drop((copies, image));
    }
    env.finish();
}

/// ADR-014 addendum M4, 11 (m4-plan 5 G1): the GPU time of a 4K RGBA8 chain's generation
/// without validation is at most 0.3 ms, by the median of 50 generations after 10 warm-up
/// ones, each in a submission of its own between two timestamps.
#[test]
#[ignore = "a timing measurement without validation: run alone with --run-ignored only"]
fn measure_the_4k_mip_generation() {
    const WARM_UP: usize = 10;
    const RUNS: usize = 50;
    let env = GpuTestEnv::for_timing("measure_the_4k_mip_generation");
    let device = env.device();
    assert!(device.writes_timestamps(), "the queue writes no timestamps");
    let size = (3840, 2160);
    let levels = crate::mip::max_levels(size);
    let image = mipped(device, size, ImageFormat::Rgba8Unorm, levels);
    let mut s = device.begin_submission().expect("a slot");
    s.upload(
        &image,
        &[full(size)],
        &noise((size.0 * size.1 * 4) as usize, 4),
        size.0 * 4,
    )
    .expect("level 0");
    wait(&s.submit().expect("submit"));
    let mut times = Vec::with_capacity(RUNS);
    for run in 0..WARM_UP + RUNS {
        let mut s = device.begin_submission().expect("a slot");
        s.mark_time(1);
        s.generate_mips(&image).expect("the mip chain");
        s.mark_time(2);
        let fence = s.submit().expect("submit");
        wait(&fence);
        if run < WARM_UP {
            continue;
        }
        match device.submission_times(fence.point()) {
            crate::SubmissionTimes::Measured(sections) => times.push(
                sections
                    .iter()
                    .find(|s| s.tag == 2)
                    .expect("the generation's section")
                    .duration(),
            ),
            other => panic!("run {run}: {other:?}"),
        }
    }
    times.sort();
    let median = times[RUNS / 2];
    eprintln!(
        "4K RGBA8, {levels} levels, validation off: min {:?}, median {median:?}, max {:?}",
        times[0],
        times[RUNS - 1]
    );
    assert!(
        median <= std::time::Duration::from_micros(300),
        "the median generation takes {median:?}"
    );
    drop(image);
    env.finish();
}

fn f32_to_f16(v: f32) -> u16 {
    // Values of the test are in [0, 1]: no infinities or NaN, subnormals flushed to 0.
    let bits = v.to_bits();
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exponent <= 0 {
        return 0;
    }
    let mantissa = bits & 0x7f_ffff;
    // Round to nearest, ties to even, on the 13 dropped bits.
    let mut half = ((exponent as u32) << 10) | (mantissa >> 13);
    let rest = mantissa & 0x1fff;
    if rest > 0x1000 || (rest == 0x1000 && half & 1 == 1) {
        half += 1;
    }
    half as u16
}

fn f16_to_f64(h: u16) -> f64 {
    let exponent = i32::from((h >> 10) & 0x1f);
    let mantissa = f64::from(h & 0x3ff);
    match exponent {
        0 => mantissa * 2f64.powi(-24),
        e => (1.0 + mantissa / 1024.0) * 2f64.powi(e - 15),
    }
}

/// The layers of M4 are RGBA16F: their chain holds the linear blit too, within the subtexel
/// rounding of the weights over a spread of 0.25 (2^-8 × 0.25) and a half float's rounding.
#[test]
fn an_rgba16f_chain_is_the_linear_blit_of_each_level_above() {
    let env = GpuTestEnv::new("an_rgba16f_chain_is_the_linear_blit_of_each_level_above");
    let device = env.device();
    let size = (37, 23);
    let levels = crate::mip::max_levels(size);
    let image = mipped(device, size, ImageFormat::Rgba16Float, levels);
    let level0: Vec<u8> = mid_noise((size.0 * size.1 * 4) as usize, 5)
        .into_iter()
        .flat_map(|b| f32_to_f16(f32::from(b) / 255.0).to_le_bytes())
        .collect();
    let mut s = device.begin_submission().expect("a slot");
    s.upload(&image, &[full(size)], &level0, size.0 * 8)
        .expect("level 0");
    s.generate_mips(&image).expect("the mip chain");
    let copies = copy_levels(&mut s, &image, size, levels);
    wait(&s.submit().expect("submit"));
    let halves = |bytes: &[u8]| -> Vec<f64> {
        let (halves, _) = bytes.as_chunks::<2>();
        halves
            .iter()
            .map(|&b| f16_to_f64(u16::from_le_bytes(b)))
            .collect()
    };
    for level in 1..levels {
        let above = halves(copies[level as usize - 1].bytes().expect("complete"));
        let got = halves(copies[level as usize].bytes().expect("complete"));
        let expected = linear_blit(
            &above,
            level_extent(size, level - 1),
            level_extent(size, level),
        );
        let worst = got
            .iter()
            .zip(&expected)
            .map(|(g, w)| (g - w).abs())
            .fold(0.0, f64::max);
        assert!(worst <= 1.0 / 512.0, "level {level} is off by {worst}");
    }
    drop((copies, image));
    env.finish();
}

/// m4-plan 3 の 16: the generation leaves the whole image sampled once its submission
/// succeeded, and a pass of the next submission, recorded while the generation may still
/// run, samples it with the mip sampler with no barrier before it. Validation checks the
/// layout that draw sees, but reports no hazard across submissions: that the generation's
/// last barriers order the read is checked in one submission by
/// `the_mip_sampler_reads_the_level_of_the_scale`.
#[test]
fn a_generated_chain_is_sampled_after_its_submission() {
    let env = GpuTestEnv::new("a_generated_chain_is_sampled_after_its_submission");
    let device = env.device();
    let image = mipped(device, (64, 64), ImageFormat::Rgba8Unorm, 7);
    let mut s = device.begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Image(&image),
            Load::Clear([0.5; 4]),
            full((64, 64)),
            &[],
        )
        .expect("level 0"),
    );
    s.generate_mips(&image).expect("the mip chain");
    assert_eq!(
        image.state().usage(),
        None,
        "nothing is settled while recording"
    );
    let generated = s.submit().expect("submit");
    assert_eq!(image.state().usage(), Some(ImageUse::Sampled));

    let pipeline = texture_pipeline(device);
    let target = readable_target(device, (8, 8));
    let mut s = device.begin_submission().expect("a slot");
    {
        let inputs = [Input::Image(&image)];
        let mut pass = s
            .render(Target::Image(&target), Load::Discard, full((8, 8)), &inputs)
            .expect("a pass");
        pass.draw(&pipeline, &whole_quad(), Some((0, Filter::LinearMipmap)))
            .expect("the chain, 8 times smaller");
    }
    let drawn = s
        .copy_to_host(Input::Image(&target), full((8, 8)))
        .expect("a copy");
    wait(&s.submit().expect("submit"));
    wait(&generated);
    let bytes = drawn.bytes().expect("complete");
    assert!(
        bytes.iter().all(|&b| b.abs_diff(128) <= 1),
        "level 3 of a chain of 0.5 is drawn as {bytes:?}"
    );

    // A one-level image is just made sampled.
    let single = mipped(device, (8, 8), ImageFormat::Rgba8Unorm, 1);
    let mut s = device.begin_submission().expect("a slot");
    s.upload(&single, &[full((8, 8))], &[9; 8 * 8 * 4], 32)
        .expect("level 0");
    s.generate_mips(&single).expect("no blit");
    wait(&s.submit().expect("submit"));
    assert_eq!(single.state().usage(), Some(ImageUse::Sampled));
    drop((drawn, image, single, pipeline, target));
    env.finish();
}

/// A dropped submission, and one whose submit fails, leave the image's tracked use as it
/// was (ADR-014 decision 5).
#[test]
fn a_dropped_or_failed_submission_settles_no_mip_state() {
    let env = GpuTestEnv::new("a_dropped_or_failed_submission_settles_no_mip_state");
    let device = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2"),
        epoch: DeviceEpoch::FIRST,
        timeline_from: GpuPoint::ZERO,
    })
    .expect("a device to lose");
    let image = mipped(&device, (32, 32), ImageFormat::Rgba8Unorm, 6);
    let mut s = device.begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Image(&image),
            Load::Clear([0.5; 4]),
            full((32, 32)),
            &[],
        )
        .expect("level 0"),
    );
    wait(&s.submit().expect("submit"));
    assert_eq!(image.state().usage(), Some(ImageUse::ColorAttachment));

    let mut s = device.begin_submission().expect("a slot");
    s.generate_mips(&image).expect("the mip chain");
    drop(s);
    assert_eq!(image.state().usage(), Some(ImageUse::ColorAttachment));

    inject_loss_at_submission(&device, 1);
    let mut s = device.begin_submission().expect("a slot");
    s.generate_mips(&image).expect("the mip chain");
    assert!(matches!(s.submit(), Err(SubmitError::DeviceLost)));
    assert_eq!(image.state().usage(), Some(ImageUse::ColorAttachment));
    drop(image);
    let diagnostics = device.diagnostics();
    assert!(device.destroy().is_ok(), "the test holds the only handle");
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
    env.finish();
}

/// m4-plan 3 の 16: a pass never renders to one level of an image while it samples
/// another, which is why the chain is made by blits.
#[test]
fn a_mipped_target_is_never_its_own_input() {
    let env = GpuTestEnv::new("a_mipped_target_is_never_its_own_input");
    let device = env.device();
    let image = mipped(device, (16, 16), ImageFormat::Rgba8Unorm, 5);
    let mut s = device.begin_submission().expect("a slot");
    let inputs = [Input::Image(&image)];
    match s.render(
        Target::Image(&image),
        Load::Preserve,
        full((16, 16)),
        &inputs,
    ) {
        Err(GpuError::Contract(ContractError::TargetIsInput)) => {}
        other => panic!("expected TargetIsInput, got {other:?}"),
    }
    drop(s);
    drop(image);
    env.finish();
}

/// `create_image` refuses a level count past the chain or of none, and a chain without the
/// usage of its blits.
#[test]
fn create_image_checks_the_level_count() {
    let env = GpuTestEnv::new("create_image_checks_the_level_count");
    let device = env.device();
    let desc = |levels, usage| ImageDesc {
        width: 16,
        height: 16,
        format: ImageFormat::Rgba8Unorm,
        usage,
        opaque: false,
        category: MemoryCategory::Layer,
        mip_levels: levels,
    };
    for levels in [0, 6] {
        match device.create_image(&desc(levels, MIP_USAGE)) {
            Err(GpuError::Contract(ContractError::OutOfBounds { what: "mip levels" })) => {}
            other => panic!("{levels} levels: {other:?}"),
        }
    }
    let no_blits = ImageUsage {
        copy_src: false,
        ..MIP_USAGE
    };
    assert!(matches!(
        device.create_image(&desc(5, no_blits)),
        Err(GpuError::Contract(ContractError::MissingUsage { .. }))
    ));
    let image = device.create_image(&desc(5, MIP_USAGE)).expect("5 levels");
    assert_eq!(image.mip_levels(), 5);
    drop(image);
    env.finish();
}

/// The pipeline of `quad.vert` and `texture.frag` that draws into RGBA8.
fn texture_pipeline(device: &GpuDevice) -> crate::pipeline::Pipeline {
    device
        .create_pipeline(&PipelineDesc {
            vertex: committed_shader("quad.vert.spv"),
            fragment: committed_shader("texture.frag.spv"),
            target: ImageFormat::Rgba8Unorm,
            blend: Blend::Replace,
            geometry: Geometry::Quad,
        })
        .expect("the texture pipeline")
}

/// An RGBA8 image of one level to render to and read back.
fn readable_target(device: &GpuDevice, size: (u32, u32)) -> Image {
    device
        .create_image(&ImageDesc {
            width: size.0,
            height: size.1,
            format: ImageFormat::Rgba8Unorm,
            usage: ImageUsage {
                render_target: true,
                copy_src: true,
                ..ImageUsage::default()
            },
            opaque: false,
            category: MemoryCategory::SceneBuffer,
            mip_levels: 1,
        })
        .unwrap_or_else(|e| panic!("a {size:?} target: {e}"))
}

/// The push constants of `texture_pipeline` that draw the whole texture over the whole
/// target, opaque.
fn whole_quad() -> Vec<u8> {
    [[0.0f32, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0], [1.0; 4]]
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect()
}

/// ADR-014 addendum M4, 8: the mip sampler reads the level that fits the scale, where the
/// bilinear one reads level 0. A noise texture drawn 8 times smaller is close to its level
/// 3 with `LinearMipmap` and far from it with `Linear`. The first draw samples the chain
/// right after its generation in the same submission, with no barrier between them; level
/// 3 is copied out last, since a copy moves the whole image to a transfer layout.
#[test]
fn the_mip_sampler_reads_the_level_of_the_scale() {
    let env = GpuTestEnv::new("the_mip_sampler_reads_the_level_of_the_scale");
    let device = env.device();
    let size = (64, 64);
    let texture = mipped(device, size, ImageFormat::Rgba8Unorm, 7);
    let pipeline = texture_pipeline(device);
    let target = readable_target(device, (8, 8));
    let push = whole_quad();
    let mut s = device.begin_submission().expect("a slot");
    s.upload(&texture, &[full(size)], &noise(64 * 64 * 4, 99), 256)
        .expect("level 0");
    s.generate_mips(&texture).expect("the chain");
    let mut drawn = Vec::new();
    for filter in [Filter::LinearMipmap, Filter::Linear] {
        {
            let inputs = [Input::Image(&texture)];
            let mut pass = s
                .render(Target::Image(&target), Load::Discard, full((8, 8)), &inputs)
                .expect("a pass");
            pass.draw(&pipeline, &push, Some((0, filter)))
                .expect("the texture");
        }
        drawn.push(
            s.copy_to_host(Input::Image(&target), full((8, 8)))
                .expect("a copy"),
        );
    }
    let level3 = s
        .copy_level_to_host(&texture, 3, full((8, 8)))
        .expect("level 3");
    wait(&s.submit().expect("submit"));
    let level3_bytes = level3.bytes().expect("complete");
    let mean_difference = |bytes: &[u8]| {
        bytes
            .iter()
            .zip(level3_bytes)
            .map(|(&a, &b)| f64::from(a.abs_diff(b)))
            .sum::<f64>()
            / bytes.len() as f64
    };
    let mipmapped = mean_difference(drawn[0].bytes().expect("complete"));
    let bilinear = mean_difference(drawn[1].bytes().expect("complete"));
    assert!(
        mipmapped <= 3.0,
        "LinearMipmap is {mipmapped} codes from level 3"
    );
    assert!(
        bilinear >= 15.0,
        "Linear is only {bilinear} codes from level 3"
    );
    drop((drawn, level3, texture, pipeline, target));
    env.finish();
}
