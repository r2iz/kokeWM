// SPDX-License-Identifier: GPL-3.0-or-later
//! The half-float client formats of M5b (m5b-plan D4, 12 の 8): ABGR16161616F and
//! XBGR16161616F, the scRGB buffers of Proton / DXVK and of Mesa's `EXTENDED_SRGB_LINEAR`.
//! Their values outside [0, 1] (negative, above 1, up to FP16's largest) reach the FP16
//! scene as they are, and the start-up check checks those values (CP-M5b-1 (e), J-2535).

use koke_gpu::testing::{GbmUsage, GpuTestEnv};
use koke_gpu::{
    CheckOutcome, Filter, ForeignUsage, Fourcc, ImageFormat, Input, Load, PxRect, Target,
};

use super::support::{Pipelines, full, image_desc, quad, rgb_modifiers, wait};
use super::{half_to_f32, usage};

const HALF_FLOAT: [Fourcc; 2] = [Fourcc::ABGR16161616F, Fourcc::XBGR16161616F];

/// The scRGB stimuli of the test (red, green, blue, alpha), FP16 values all: negatives, values
/// above 1, scRGB's 125 (10000 cd/m²) and FP16's nearest to its reference white 2.5375
/// (203 cd/m²), FP16's largest of either sign, BT.2020 red in BT.709 (negative green and
/// blue), and alphas.
const STIMULI: [[f32; 4]; 12] = [
    [0.0, 0.0, 0.0, 1.0],
    [1.0, 1.0, 1.0, 1.0],
    [-0.5, 0.25, -2.0, 1.0],
    [1.5, 3.0, 5.875, 1.0],
    [125.0, 62.5, 2598.0 / 1024.0, 1.0],
    [2598.0 / 1024.0, 2598.0 / 1024.0, 2598.0 / 1024.0, 1.0],
    [65504.0, -65504.0, 0.5, 1.0],
    [425.0 / 256.0, -255.0 / 2048.0, -75.0 / 4096.0, 1.0],
    [-1.0 / 1024.0, 0.0, 1000.0, 1.0],
    [0.5, -0.25, 1.75, 0.5],
    [4.0, 0.125, -8.0, 0.25],
    [0.75, 0.75, 0.75, 0.0],
];

/// The stimulus of pixel `(x, y)`: 2 x 2 blocks, row after row.
fn stimulus(x: u32, y: u32, w: u32) -> [f32; 4] {
    let blocks_per_row = w / 2;
    STIMULI[((y / 2) * blocks_per_row + x / 2) as usize % STIMULI.len()]
}

/// Both formats render and sample with every tested modifier of the RGB formats (ANV also lists
/// X_TILED for both, Mesa 26.2.4); the lists are printed for the record.
#[test]
fn format_table_lists_half_float_modifiers() {
    let env = GpuTestEnv::new("format_table_lists_half_float_modifiers");
    let table = env.device().formats();
    for format in HALF_FLOAT {
        eprintln!(
            "{format:?}: render {:?}, sample {:?}",
            table.render_modifiers(format),
            table.sample_modifiers(format)
        );
        for &(name, modifier, planes) in rgb_modifiers(env.device()) {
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

/// D4's L3: a client's half-float buffer, written as another client would (through a render
/// target import) with scRGB values outside [0, 1], imported as a client buffer is and drawn
/// 1:1 over transparent black into the FP16 scene format, reads back with every value as
/// written (the X format's alpha as 1), on every tested modifier.
#[test]
fn half_float_client_buffers_keep_scrgb_values_all_modifiers() {
    let env = GpuTestEnv::new("half_float_client_buffers_keep_scrgb_values_all_modifiers");
    let device = env.device();
    let size = (16, 16);
    let pipelines = Pipelines::new(device, ImageFormat::Rgba16Float);
    let mut failures = Vec::new();
    for format in HALF_FLOAT {
        let opaque = koke_gpu::FormatTable::is_opaque(format);
        for &(name, modifier, _) in rgb_modifiers(env.device()) {
            let case = format!("{format:?} {name}");
            let buffer =
                env.buffers()
                    .allocate(size.0, size.1, format, modifier, GbmUsage::Rendering);
            let planes = buffer.planes();
            let desc = buffer.desc(&planes);
            let writer = device
                .import_dmabuf(&desc, ForeignUsage::RenderTarget)
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            let mut s = device.begin_submission().expect("a slot");
            for y in (0..size.1).step_by(2) {
                for x in (0..size.0).step_by(2) {
                    let block = PxRect {
                        x: x as i32,
                        y: y as i32,
                        width: 2,
                        height: 2,
                    };
                    let color = Load::Clear(stimulus(x, y, size.0));
                    drop(
                        s.render(Target::Foreign(&writer), color, block, &[])
                            .expect("a clear"),
                    );
                }
            }
            s.submit().expect("the client's frame");
            let texture = device
                .import_dmabuf(&desc, ForeignUsage::Sampled)
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            let image = device
                .create_image(&image_desc(
                    size,
                    ImageFormat::Rgba16Float,
                    usage(false, true, false, true),
                ))
                .expect("an image");
            let mut s = device.begin_submission().expect("a slot");
            {
                let inputs = [Input::Foreign(&texture)];
                let mut pass = s
                    .render(
                        Target::Image(&image),
                        Load::Clear([0.0; 4]),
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
            let bytes = readback.bytes().expect("complete");
            let stride = readback.stride() as usize;
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let at = y as usize * stride + x as usize * 8;
                    let got: [f32; 4] = std::array::from_fn(|c| {
                        half_to_f32(u16::from_le_bytes([
                            bytes[at + 2 * c],
                            bytes[at + 2 * c + 1],
                        ]))
                    });
                    let mut want = stimulus(x, y, size.0);
                    if opaque {
                        want[3] = 1.0;
                    }
                    if got != want {
                        failures.push(format!("{case} ({x}, {y}): {got:?} != {want:?}"));
                    }
                }
            }
            drop((readback, image, texture, writer));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(pipelines);
    env.finish();
}

/// The start-up check (ADR-029 decision 30) supports both formats on every sample modifier
/// the device lists for them, writing and reading back values outside [0, 1]; the check
/// leaves nothing behind.
#[test]
fn client_format_check_supports_half_float() {
    let mut env = GpuTestEnv::new("client_format_check_supports_half_float");
    wait(
        &env.device()
            .begin_submission()
            .expect("a slot")
            .submit()
            .expect("an empty submission"),
    );
    let baseline = env.baseline();
    let candidates: Vec<(Fourcc, koke_gpu::Modifier)> = HALF_FLOAT
        .iter()
        .flat_map(|&f| {
            env.device()
                .formats()
                .sample_modifiers(f)
                .iter()
                .map(move |m| (f, m.modifier))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(candidates.len() >= 4, "{candidates:?}");
    let table = env
        .device()
        .check_client_formats(&candidates, std::time::Duration::from_secs(2));
    eprintln!("{:#?}", table.entries());
    for &(format, modifier) in &candidates {
        let render = env.device().formats().render_modifiers(format);
        let expected = if render.iter().any(|m| m.modifier == modifier) {
            CheckOutcome::Supported
        } else {
            CheckOutcome::Unsupported
        };
        assert_eq!(
            table.outcome(format, modifier),
            Some(expected),
            "{format:?} {modifier:?}"
        );
    }
    env.assert_back_to(&baseline);
    env.finish();
}
