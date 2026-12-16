// SPDX-License-Identifier: GPL-3.0-or-later
//! The delay pass (M1b G2): it holds the frame back for about the asked time and leaves the
//! scene as it is; its limit; and the measurement of its iterations per millisecond.

use std::time::{Duration, Instant};

use koke_gpu::testing::{GbmUsage, GpuTestEnv};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{DrawOp, Premultiplied};
use koke_render::reference::RefFrame;
use koke_render::{Backdrops, EncodeDamage, FrameRecorder, RenderError, Renderer};

use super::support::{check10, pixels, target_image10};
use super::timing::{Spread, describe_build};
use super::{frame_size, hdr10, import_target, rect, sdr, wait};

/// A 16x16 ramp of dark grays 2^-10 apart, from 0 up, exact in FP16: PQ gives them codes 0
/// to 303, the darkest about two codes apart, so that a change of 10^-3 moves almost every
/// code.
fn dark_ramp<T>() -> Vec<DrawOp<T>> {
    (0..256)
        .map(|i| {
            let v = i as f32 / 1024.0;
            let (x, y) = (i % 16, i / 16);
            DrawOp::Clear {
                color: Premultiplied([v, v, v, 1.0]),
                at: vec![rect(x, y, x + 1, y + 1)],
            }
        })
        .collect()
}

/// A frame of the largest delay takes at least half of its 40 ms (the GPU may be faster
/// than the measured rate, never twice as fast) and well under a second; a frame that only
/// delays leaves the scene as the frame before drew it: [`dark_ramp`] encoded with PQ into
/// XR30 (within one code of the reference) comes out bit for bit the same. One iteration
/// more is refused and leaves the delay.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the delay is GPU time; there is no Clock to inject"
)]
fn delay_holds_the_frame_back_and_keeps_the_scene() {
    let env = GpuTestEnv::new("delay_holds_the_frame_back_and_keeps_the_scene");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::XRGB2101010,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(16, 16)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in dark_ramp() {
        frame.record(op);
    }
    wait(&frame.finish(EncodeDamage::Full, &hdr10()).expect("frame 1"));
    let drawn = target_image10(&second, &buffer);
    let mut reference = RefFrame::new(16, 16, Fourcc::XRGB2101010);
    for op in dark_ramp() {
        reference.record(op);
    }
    let expected = reference.finish_10bit(&hdr10(), &EncodeDamage::Full, None);
    check10(&env, "the ramp", &expected, &drawn, |_, _| String::new())
        .unwrap_or_else(|e| panic!("{e}"));

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame
        .delay(FrameRecorder::MAX_DELAY_ITERATIONS)
        .expect("the largest delay");
    assert!(matches!(
        frame.delay(1),
        Err(RenderError::DelayTooLong {
            max: FrameRecorder::MAX_DELAY_ITERATIONS
        })
    ));
    let start = Instant::now();
    let fence = frame.finish(EncodeDamage::Full, &hdr10()).expect("frame 2");
    wait(&fence);
    let took = start.elapsed();
    assert!(
        (Duration::from_millis(20)..Duration::from_secs(1)).contains(&took),
        "the largest delay took {took:?}"
    );
    let delayed = target_image10(&second, &buffer);
    let changed: Vec<_> = pixels(16, 16)
        .filter(|&(x, y)| drawn.rgba(x, y) != delayed.rgba(x, y))
        .map(|(x, y)| (x, y, drawn.rgba(x, y), delayed.rgba(x, y)))
        .collect();
    assert!(
        drawn.bytes == delayed.bytes,
        "the delay changed the scene: (x, y, before, after) {changed:?}"
    );
    drop((scene, target, renderer, second));
    env.finish();
}

/// Measures the delay pipeline's iterations per millisecond, without validation
/// (`GpuTestEnv::for_timing`): after a warm-up, frames that only delay, by several counts of
/// iterations (and none), are timed from `finish()` to their fence. The rate is the slope
/// between the smallest and the largest count's medians. Writes `result.txt` to the test's
/// artifact directory with the 40 ms limit at that rate, and the constants in use.
#[test]
#[ignore = "a timing measurement without validation: run alone with --run-ignored only"]
#[allow(
    clippy::disallowed_methods,
    reason = "the measurement needs wall time; there is no Clock to inject"
)]
fn measure_delay_iterations_per_ms() {
    const WARM_UP: usize = 10;
    const FRAMES: usize = 15;
    const COUNTS: [u32; 5] = [0, 100_000, 200_000, 400_000, 760_000];
    let mut env = GpuTestEnv::for_timing("measure_delay_iterations_per_ms");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer = env.buffers().allocate(
        64,
        64,
        Fourcc::XRGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(64, 64)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut time = |iterations: u32| {
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        frame.delay(iterations).expect("a delay under the limit");
        let start = Instant::now();
        let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("a frame");
        wait(&fence);
        start.elapsed()
    };
    for _ in 0..WARM_UP {
        time(COUNTS[2]);
    }
    let baseline = env.baseline();
    let mut spreads = Vec::new();
    for iterations in COUNTS {
        let samples: Vec<Duration> = (0..FRAMES).map(|_| time(iterations)).collect();
        spreads.push((iterations, Spread::of(&samples).expect("frames")));
    }
    let (low, high) = (spreads[0], spreads[spreads.len() - 1]);
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let rate = f64::from(high.0 - low.0) / (ms(high.1.p50) - ms(low.1.p50));
    let mut result = format!(
        "measure_delay_iterations_per_ms (M1b G2)\n\
         device: {} ({}); validation off\nbuild: {}\n\
         frames of a 64x64 scene that only delay, encoded into XRGB8888 LINEAR; {WARM_UP} \
         warm-up frames, then {FRAMES} per count; finish() to the fence\n",
        env.device().info().name,
        env.device().info().driver,
        describe_build(
            &std::env::current_exe().unwrap_or_default(),
            cfg!(debug_assertions)
        ),
    );
    for (iterations, spread) in &spreads {
        result += &format!("  {iterations} iterations: {spread}\n");
    }
    result += &format!(
        "rate (slope between {} and {} iterations, p50): {rate:.0} iterations per ms\n\
         40 ms at that rate: {:.0} iterations\n\
         in use: DELAY_ITERATIONS_PER_MS {}, MAX_DELAY_ITERATIONS {}\n",
        low.0,
        high.0,
        rate * 40.0,
        FrameRecorder::DELAY_ITERATIONS_PER_MS,
        FrameRecorder::MAX_DELAY_ITERATIONS,
    );
    let path = env.artifact_dir().join("result.txt");
    std::fs::write(&path, &result)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{result}");
    env.assert_back_to(&baseline);
    drop((scene, target, renderer));
    env.finish();
}
