// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU time of a frame's passes (m3-plan Z3): measured by the timestamps the frame's one
//! submission writes, within the frame's span; unknown on a device that writes no
//! timestamps; and what writing them costs.

use std::time::{Duration, Instant};

use koke_gpu::testing::{GbmUsage, GpuTestEnv, write_timestamps};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{BackdropEffect, DrawOp, Premultiplied, TextureDraw};
use koke_render::{Backdrops, EncodeDamage, FrameRecorder, FrameTimes, Renderer};

use super::timing::{Spread, describe_build};
use super::{FrameFixture, frame_ops, frame_size, full, import_target, rect, sdr, wait};

/// Records `frame_ops` and an inverted capture of most of the scene drawn back.
fn split_frame<T: Clone>(frame: &mut impl super::support::Canvas<T>, client: &T, shm: &T) {
    for op in frame_ops(client, shm) {
        frame.record(op);
    }
    let inverted = frame.capture(rect(8, 8, 56, 56), BackdropEffect::Invert);
    frame.record(DrawOp::Backdrop {
        key: inverted,
        dst: full(64, 64),
        damage: vec![full(64, 64)],
    });
}

/// A frame with an upload, scene passes split by a capture, its backdrop pass and the
/// encode has the GPU time of each pass once its fence signaled: the scene, backdrop and
/// encode passes above zero, together within the time from `finish()` to the fence. On a
/// device that writes no timestamps (`timestampValidBits` 0), the next frame's times are
/// unknown.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the frame's span is wall time; there is no Clock to inject"
)]
fn a_frames_pass_times_are_measured_within_its_span() {
    let env = GpuTestEnv::new("a_frames_pass_times_are_measured_within_its_span");
    let second = env.second_device();
    let mut fx = FrameFixture::new(&env, &second);
    let buffer = env.buffers().allocate(
        64,
        64,
        Fourcc::ARGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(&fx.renderer, &buffer);
    let mut scene = fx
        .renderer
        .create_scene(frame_size(64, 64))
        .expect("a scene");
    let (client, shm) = (fx.client.clone(), fx.shm.clone());

    let mut frame = fx.frame(&mut scene, &target);
    split_frame(&mut frame, &client, &shm);
    let start = Instant::now();
    let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("the frame");
    wait(&fence);
    let span = start.elapsed();
    let FrameTimes::Measured(times) = fx.renderer.frame_times(fence.point()) else {
        panic!("{:?}", fx.renderer.frame_times(fence.point()));
    };
    for (pass, time) in [
        ("scene", times.scene),
        ("backdrop", times.backdrop),
        ("encode", times.encode),
    ] {
        assert!(time > Duration::ZERO, "{pass}: {times:?}");
    }
    assert!(times.total() <= span, "{times:?} in a span of {span:?}");

    write_timestamps(env.device(), false);
    let mut frame = fx.frame(&mut scene, &target);
    split_frame(&mut frame, &client, &shm);
    let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("the frame");
    wait(&fence);
    assert_eq!(fx.renderer.frame_times(fence.point()), FrameTimes::Unknown);
    drop((fence, client, shm, scene, target, fx, second));
    env.finish();
}

/// m5b-plan E3's L3 (6.4): the color paths enter the times. A frame onto an HDR10 target
/// that draws a PQ texture decoded and adapted and a P010 buffer through its YCbCr decode,
/// and encodes a capture tone-mapped to SDR, tells those three paths with its times and the
/// tone-mapped capture's GPU time apart (above zero), the passes together within the frame's
/// span; the next frame, whose texture is drawn as it is and which encodes no capture, tells
/// no path and no tone map.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the frame's span is wall time; there is no Clock to inject"
)]
fn a_color_frames_paths_and_tone_map_are_measured_within_its_span() {
    use koke_color::ycbcr::{CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
    use koke_color::{
        AdaptTarget, BufferFormat, ImageDescription, NamedPrimaries, OutputAdapt, ParametricParams,
        PrimariesParam, Representation, SurfaceColorState, SurfaceDecode, Tf,
    };
    use koke_render::ops::{ColorPaths, TextureColor};
    use koke_render::reference::YcbcrPicture;
    use koke_render::{EncodeDest, EncodeTarget};

    use super::support::{buffer_size, hdr10, one_to_one, tone_mapped};

    const S: i32 = 64;
    let env = GpuTestEnv::new("a_color_frames_paths_and_tone_map_are_measured_within_its_span");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer = env.buffers().allocate(
        S as u32,
        S as u32,
        Fourcc::XRGB2101010,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(S, S)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let pixels: Vec<u8> = (0..S * S)
        .flat_map(|i| [(i % 251) as u8, (i % 113) as u8, 200, 255])
        .collect();
    let rgb = renderer
        .texture_from_pixels(
            koke_render::ShmFormat::Argb8888,
            buffer_size(S, S),
            (S * 4) as u32,
            &pixels,
        )
        .expect("a texture");
    let description = |tf| {
        ImageDescription::parametric(ParametricParams {
            tf: Some(tf),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            ..Default::default()
        })
        .expect("a description")
    };
    let state = |format, ycbcr| SurfaceColorState {
        description: Some(description(Tf::St2084Pq)),
        representation: Representation {
            ycbcr,
            ..Representation::default()
        },
        format,
    };
    let pq = SurfaceDecode::from_state(&state(BufferFormat::Unorm8Rgb, None)).expect("PQ");
    let target_hdr = AdaptTarget::new(2.0, koke_color::TargetGamut::Bt2020).expect("a target");
    let adapt = OutputAdapt::for_window(target_hdr, [&pq]);
    assert_ne!(adapt.kind(), koke_color::AdaptKind::None, "{adapt:?}");
    let model = YcbcrModel::new(YcbcrCoefficients::Bt2020, YcbcrRange::Limited);
    let yuv = SurfaceDecode::from_state(&state(
        BufferFormat::Ycbcr420(CodeDepth::Bits10),
        Some(model),
    ))
    .expect("a YCbCr decode");
    let picture = YcbcrPicture::from_fn(
        (S as u32, S as u32),
        CodeDepth::Bits10,
        |x, y| (64 + (x * 13 + y * 7) % 876) as u16,
        |x, y| [(64 + (x * 5) % 896) as u16, (64 + (y * 9) % 896) as u16],
    )
    .expect("a picture");
    let [luma, chroma] = picture.plane_bytes();
    let export = renderer
        .gpu()
        .export_filled_ycbcr(
            Fourcc::P010,
            Modifier::LINEAR,
            picture.size(),
            &[&luma, &chroma],
        )
        .expect("a P010 buffer");
    let planes = export.planes();
    let video = renderer
        .import_texture(&export.desc(&planes))
        .expect("the P010 texture");
    drop(planes);
    let capture = renderer
        .create_capture_image(frame_size(S, S), Fourcc::XRGB8888)
        .expect("a capture image");
    let half = S / 2;

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(DrawOp::Texture {
        tex: rgb.clone(),
        draw: TextureDraw {
            color: TextureColor::decoded(pq, Some(adapt)),
            ..one_to_one(S, S, full(S, S))
        },
        damage: vec![full(S, S)],
        blend: false,
    });
    frame.record(DrawOp::TextureYuv {
        tex: video.clone(),
        draw: TextureDraw {
            color: TextureColor::decoded(yuv, None),
            ..one_to_one(S, S, rect(0, 0, half, half))
        },
        damage: vec![rect(0, 0, half, half)],
        blend: false,
    });
    let captures = [EncodeTarget {
        dest: EncodeDest::Image(&capture),
        damage: EncodeDamage::Full,
        color: tone_mapped(),
        cursor: None,
        readback: None,
    }];
    let start = Instant::now();
    let encoded = frame
        .finish_with(EncodeDamage::Full, &hdr10(), &captures)
        .expect("the frame");
    wait(&encoded.fence);
    let span = start.elapsed();
    let FrameTimes::Measured(times) = renderer.frame_times(encoded.fence.point()) else {
        panic!("{:?}", renderer.frame_times(encoded.fence.point()));
    };
    assert_eq!(
        times.color,
        ColorPaths {
            decode: true,
            yuv: true,
            adapt: true,
        },
        "{times:?}"
    );
    let tone_map = times.tone_map.expect("the tone-mapped capture is timed");
    assert!(tone_map > Duration::ZERO, "{times:?}");
    assert_eq!(times.capture, Duration::ZERO, "no plain capture: {times:?}");
    assert!(times.total() <= span, "{times:?} in a span of {span:?}");

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(DrawOp::Texture {
        tex: rgb.clone(),
        draw: one_to_one(S, S, full(S, S)),
        damage: vec![full(S, S)],
        blend: false,
    });
    let fence = frame
        .finish(EncodeDamage::Full, &hdr10())
        .expect("the frame");
    wait(&fence);
    let FrameTimes::Measured(times) = renderer.frame_times(fence.point()) else {
        panic!("{:?}", renderer.frame_times(fence.point()));
    };
    assert_eq!(times.color, ColorPaths::NONE, "{times:?}");
    assert_eq!(times.tone_map, None, "{times:?}");
    drop((
        fence, encoded, capture, video, export, rgb, scene, backdrops, target,
    ));
    drop(renderer);
    env.finish();
}

/// Measures what the pass timestamps cost, without validation (`GpuTestEnv::for_timing`):
/// 4K frames (a clear, eight solids over the whole scene, an inverted capture of half of it
/// drawn back, the encode into a 4K LINEAR XRGB8888 target) alternate in blocks with and
/// without timestamps; each is timed from `finish()` to its fence, and `finish()` itself
/// (the recording on the CPU). Writes `result.txt` to the test's artifact directory with
/// both spreads, the difference of the medians and the passes' GPU times.
#[test]
#[ignore = "a timing measurement without validation: run alone with --run-ignored only"]
#[allow(
    clippy::disallowed_methods,
    reason = "the measurement needs wall time; there is no Clock to inject"
)]
fn measure_the_cost_of_the_pass_timestamps() {
    const WARM_UP: usize = 20;
    const BLOCKS: usize = 20;
    const BLOCK: usize = 10;
    const W: i32 = 3840;
    const H: i32 = 2160;
    let mut env = GpuTestEnv::for_timing("measure_the_cost_of_the_pass_timestamps");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer = env.buffers().allocate(
        W as u32,
        H as u32,
        Fourcc::XRGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let device = env.device().clone();
    let mut frame_at = |renderer: &mut Renderer, timestamps: bool| {
        write_timestamps(&device, timestamps);
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        heavy_scene(&mut frame, W, H);
        let start = Instant::now();
        let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("a frame");
        let recorded = start.elapsed();
        wait(&fence);
        (
            recorded,
            start.elapsed(),
            renderer.frame_times(fence.point()),
        )
    };
    for i in 0..WARM_UP {
        frame_at(&mut renderer, i % 2 == 0);
    }
    let baseline = env.baseline();
    let (mut with, mut without) = (Samples::default(), Samples::default());
    for block in 0..BLOCKS {
        let on = block % 2 == 0;
        for _ in 0..BLOCK {
            let (recorded, span, times) = frame_at(&mut renderer, on);
            let samples = if on { &mut with } else { &mut without };
            samples.recorded.push(recorded);
            samples.span.push(span);
            if let FrameTimes::Measured(t) = times {
                samples.passes.push(t);
            }
        }
    }
    write_timestamps(env.device(), true);
    assert_eq!(
        with.passes.len(),
        with.span.len(),
        "every timed frame is measured"
    );
    assert!(
        without.passes.is_empty(),
        "no frame without timestamps is measured"
    );
    let spread = |d: &[Duration]| Spread::of(d).expect("frames");
    let (span_on, span_off) = (spread(&with.span), spread(&without.span));
    let (rec_on, rec_off) = (spread(&with.recorded), spread(&without.recorded));
    let pass = |f: fn(&koke_render::PassTimes) -> Duration| {
        spread(&with.passes.iter().map(f).collect::<Vec<_>>())
    };
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    let result = format!(
        "measure_the_cost_of_the_pass_timestamps (m3-plan Z3)\n\
         device: {} ({}); validation off\nbuild: {}\n\
         {W}x{H} frames (a clear, 8 solids over the scene, an inverted capture of half of it \
         drawn back, the encode into XRGB8888 LINEAR): {WARM_UP} warm-up frames, then \
         {BLOCKS} blocks of {BLOCK} alternating with and without timestamps (5 marks a frame)\n\
         finish() to the fence, with:    {span_on}\n\
         finish() to the fence, without: {span_off}\n\
         difference of the medians: {:+.1} us\n\
         finish() (recording and submit), with:    {rec_on}\n\
         finish() (recording and submit), without: {rec_off}\n\
         difference of the medians: {:+.1} us\n\
         the passes' GPU times, with timestamps:\n  upload {}\n  scene {}\n  backdrop {}\n  \
         encode {}\n  total {}\n",
        device.info().name,
        device.info().driver,
        describe_build(
            &std::env::current_exe().unwrap_or_default(),
            cfg!(debug_assertions)
        ),
        us(span_on.p50) - us(span_off.p50),
        us(rec_on.p50) - us(rec_off.p50),
        pass(|t| t.upload),
        pass(|t| t.scene),
        pass(|t| t.backdrop),
        pass(|t| t.encode),
        pass(koke_render::PassTimes::total),
    );
    let path = env.artifact_dir().join("result.txt");
    std::fs::write(&path, &result)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{result}");
    env.assert_back_to(&baseline);
    drop((scene, backdrops, target, renderer, device));
    env.finish();
}

/// The frames of one setting of [`measure_the_cost_of_the_pass_timestamps`].
#[derive(Default)]
struct Samples {
    recorded: Vec<Duration>,
    span: Vec<Duration>,
    passes: Vec<koke_render::PassTimes>,
}

/// A clear, eight translucent solids over the whole `w`x`h` scene, and an inverted capture
/// of its left half drawn back.
fn heavy_scene(frame: &mut FrameRecorder<'_>, w: i32, h: i32) {
    frame.record(DrawOp::Clear {
        color: Premultiplied([0.25, 0.5, 0.75, 1.0]),
        at: vec![full(w, h)],
    });
    for i in 0..8 {
        let a = 0.125 * f32::from(u8::try_from(i).expect("small"));
        frame.record(DrawOp::Solid {
            dst: full(w, h),
            damage: vec![full(w, h)],
            color: Premultiplied([0.5 * a, 0.25 * a, 0.125 * a, a]),
        });
    }
    let half = rect(0, 0, w / 2, h);
    let key = frame.capture(half, BackdropEffect::Invert);
    frame.record(DrawOp::Backdrop {
        key,
        dst: half,
        damage: vec![half],
    });
}
