// SPDX-License-Identifier: GPL-3.0-or-later
//! M-ALIAS (ADR-015): read-only aliases of one compressed buffer object. A client may send
//! one BO as several `wl_buffer`s; each import acquires the BO from the foreign queue family
//! and releases it on its own, which was checked on LINEAR only. Here the BO is RC_CCS or
//! RC_CCS_CC, fast-cleared by another device and handed over compressed. RC_CCS carries no
//! clear color, so the hand-over to FOREIGN resolves its fast-cleared blocks (ANV's default
//! aux state for the modifier, S1); RC_CCS_CC keeps them, with the clear color plane. What
//! is checked is the pixels and the BO, not the aux state itself.

use crate::dmabuf::ForeignUsage;
use crate::format::{Fourcc, Modifier};
use crate::image::ImageFormat;
use crate::pipeline::{Blend, Geometry, PipelineDesc};
use crate::submit::{Filter, Input, Load, PxRect, Target};
use crate::testing::{GbmUsage, GpuTestEnv, SecondDevice, committed_shader};

const SIZE: (u32, u32) = (64, 64);
const FULL: PxRect = rect(0, 0, SIZE.0, SIZE.1);
/// The client's clear, in exact 8-bit codes (26, 51, 77).
const CLEAR: [f32; 4] = [26.0 / 255.0, 51.0 / 255.0, 77.0 / 255.0, 1.0];
/// The client's opaque rectangle, across the middle: each half of the frame shows part of it.
const RECT: PxRect = rect(16, 8, 32, 16);

const fn rect(x: i32, y: i32, width: u32, height: u32) -> PxRect {
    PxRect {
        x,
        y,
        width,
        height,
    }
}

/// The BGRA8 pixel (memory order of ARGB8888) the client drew at (x, y).
fn client_pixel(x: u32, y: u32) -> [u8; 4] {
    let inside = |r: PxRect| {
        (r.x as u32..r.x as u32 + r.width).contains(&x)
            && (r.y as u32..r.y as u32 + r.height).contains(&y)
    };
    let color = if inside(RECT) {
        SecondDevice::RECT_COLOR
    } else {
        CLEAR
    };
    let [r, g, b, a] = color.map(|c| (c * 255.0).round() as u8);
    [b, g, r, a]
}

/// The pixels of `read` (tightly packed BGRA8 rows of `SIZE`) that are not the client's.
fn mismatches(read: &[u8]) -> Vec<(u32, u32, [u8; 4])> {
    let (pixels, _) = read.as_chunks::<4>();
    assert_eq!(
        pixels.len(),
        (SIZE.0 * SIZE.1) as usize,
        "the readback size"
    );
    pixels
        .iter()
        .enumerate()
        .map(|(i, px)| (i as u32 % SIZE.0, i as u32 / SIZE.0, *px))
        .filter(|&(x, y, px)| px != client_pixel(x, y))
        .collect()
}

/// Both imports of a fast-cleared RC_CCS and RC_CCS_CC BO are sampled in one submission,
/// each drawing one half of a LINEAR frame 1:1, in two submissions; the independent device
/// reads the frames and then the BO itself, which the read-only imports must leave intact.
#[test]
fn read_only_aliases_of_a_fast_cleared_ccs_bo_share_a_submission() {
    let env = GpuTestEnv::new("read_only_aliases_of_a_fast_cleared_ccs_bo_share_a_submission");
    let second = env.second_device();
    let device = env.device();
    let pipeline = device
        .create_pipeline(&PipelineDesc {
            vertex: committed_shader("quad.vert.spv"),
            fragment: committed_shader("texture.frag.spv"),
            target: ImageFormat::Bgra8Unorm,
            blend: Blend::Replace,
            geometry: Geometry::Quad,
        })
        .expect("the texture pipeline");
    let frame_mod = crate::testing::render_modifier(device, Fourcc::ARGB8888);
    let frame = env.buffers().allocate(
        SIZE.0,
        SIZE.1,
        Fourcc::ARGB8888,
        frame_mod,
        GbmUsage::Rendering,
    );
    let frame_planes = frame.planes();
    let frame_desc = frame.desc(&frame_planes);
    let target = device
        .import_dmabuf(&frame_desc, ForeignUsage::RenderTarget)
        .expect("the frame");
    // quad.vert's push constants: the half's corners in the frame, its half of the texture
    // and an opacity of 1.
    let half = |i: u32| {
        let (x0, x1) = (i as f32 * 0.5, (i + 1) as f32 * 0.5);
        [[x0, 0.0, x1, 1.0], [x0, 0.0, x1, 1.0], [1.0; 4]]
            .iter()
            .flatten()
            .flat_map(|v| v.to_ne_bytes())
            .collect::<Vec<u8>>()
    };

    let render_mods = device.formats().render_modifiers(Fourcc::ARGB8888);
    let ccs: Vec<(&str, Modifier)> = [
        ("RC_CCS", Modifier(0x0100_0000_0000_000a)),
        ("RC_CCS_CC", Modifier(0x0100_0000_0000_000c)),
    ]
    .into_iter()
    .filter(|&(_, m)| render_mods.iter().any(|info| info.modifier == m))
    .collect();
    let test_mods: Vec<(&str, Modifier)> = if !ccs.is_empty() {
        ccs
    } else {
        render_mods
            .iter()
            .find(|info| info.modifier != Modifier::LINEAR)
            .or_else(|| render_mods.first())
            .map(|info| ("TILED", info.modifier))
            .into_iter()
            .collect()
    };
    assert!(!test_mods.is_empty(), "no renderable ARGB8888 modifier");
    let mut failures = Vec::new();
    for (name, modifier) in test_mods {
        let buffer = env.buffers().allocate(
            SIZE.0,
            SIZE.1,
            Fourcc::ARGB8888,
            modifier,
            GbmUsage::Rendering,
        );
        let planes = buffer.planes();
        let desc = buffer.desc(&planes);
        let mut ready = Some(second.produce_fast_cleared(&desc, CLEAR, RECT));
        let import = || {
            device
                .import_dmabuf(&desc, ForeignUsage::Sampled)
                .unwrap_or_else(|e| panic!("{name}: a read-only import: {e}"))
        };
        let first = import();
        let bos = device.0.foreign_bo_count();
        let alias = import();
        assert_eq!(
            device.0.foreign_bo_count(),
            bos,
            "{name}: both imports share the BO's state"
        );

        for round in 1..=2 {
            let mut s = device.begin_submission().expect("a slot");
            if let Some(ready) = ready.take() {
                s.wait_for(ready);
            }
            {
                let inputs = [Input::Foreign(&first), Input::Foreign(&alias)];
                let mut pass = s
                    .render(
                        Target::Foreign(&target),
                        Load::Clear([0.0; 4]),
                        FULL,
                        &inputs,
                    )
                    .unwrap_or_else(|e| panic!("{name}: both imports in one pass: {e}"));
                for input in 0..2 {
                    pass.draw(
                        &pipeline,
                        &half(input),
                        Some((input as usize, Filter::Nearest)),
                    )
                    .unwrap_or_else(|e| panic!("{name}: a draw: {e}"));
                }
            }
            let fence = s.submit().expect("the submission");
            let read = second.read_back(&frame_desc);
            assert!(fence.is_signaled(), "{name}: read before the frame's fence");
            let wrong = mismatches(&read);
            if !wrong.is_empty() {
                failures.push(format!(
                    "{name} frame {round}: {} px differ, first {:?} (x, y, BGRA)",
                    wrong.len(),
                    &wrong[..wrong.len().min(4)]
                ));
            }
        }
        drop((first, alias));
        let wrong = mismatches(&second.read_back(&desc));
        if !wrong.is_empty() {
            failures.push(format!(
                "{name} BO after the reads: {} px differ, first {:?} (x, y, BGRA)",
                wrong.len(),
                &wrong[..wrong.len().min(4)]
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop((target, pipeline, second));
    env.finish();
}
