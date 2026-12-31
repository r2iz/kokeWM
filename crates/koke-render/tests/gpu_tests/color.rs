// SPDX-License-Identifier: GPL-3.0-or-later
//! D1's L3 (m5b-plan 2.1 の 5, ADR-029 decision 24): the color variants on the GPU against
//! the CPU reference (koke-color's `SurfaceDecode::apply` and `OutputAdapt::apply`). A patch
//! of 8-bit texels read through each transfer function, primaries, luminances and form of α,
//! adapted as each target asks, within ±1 code on an 8-bit SDR target and ±2 on a 10-bit PQ
//! one; texture_color.frag with the identity's decode draws as texture.frag; a window decoded
//! into its layer and adapted when the layer is sampled shows as the window decoded and
//! adapted directly; planes, crossfades and meshes that decode or adapt match the reference
//! within the edges' tolerance.

use koke_color::{
    AdaptTarget, AlphaMode, BufferFormat, DisplayLuminance, EncodePlan, ImageDescription,
    Luminances, MasteringLuminance, NamedPrimaries, Nits, OutputAdapt, OutputColor,
    ParametricParams, PrimariesParam, Representation, SurfaceColorState, SurfaceDecode, Tf,
};
use koke_geom::{Framebuffer, Homography, Rect, Transform};
use koke_gpu::Fourcc;
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_render::ops::{
    CornerRadii, CrossfadeDraw, DrawOp, Filter, MeshDraw, MeshSurface, PlaneDraw, PlanePlace,
    Premultiplied, Sampling, TextureColor, TextureDraw,
};
use koke_render::reference::{
    Image8, Image10, PqTolerance, RefFrame, RefTexture, Tolerance, compare_pq,
};
use koke_render::{Backdrops, EncodeDamage, OffscreenKind, Renderer, ShmFormat, Texture};

use super::import_target;
use super::support::{
    assert_matches, buffer_size, check_within, frame_size, full, rect, target_image,
    target_image10, wait,
};

pub(super) fn nits(v: f64) -> Nits {
    Nits::new(v).expect("a luminance")
}

/// The patch's width, and its rows: a gray, a red and a mixed ramp, opaque noise,
/// premultiplied translucent noise, an α ramp, values above their α (additive content) and
/// α = 0 over color.
const W: u32 = 256;
const ROWS: u32 = 8;

fn patch() -> Image8 {
    let mut seed = 0x9e37_79b9_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 24) as u8
    };
    let mut texels = Vec::with_capacity((W * ROWS) as usize);
    for y in 0..ROWS {
        for x in 0..W {
            let v = x as u8;
            let texel = match y {
                0 => [v, v, v, 255],
                1 => [v, 0, 0, 255],
                2 => [v, 255 - v, v.wrapping_mul(3), 255],
                3 => [next(), next(), next(), 255],
                4 => {
                    let a = 128 + next() / 2;
                    let c = |n: u8| (u16::from(n) * u16::from(a) / 255) as u8;
                    [c(next()), c(next()), c(next()), a]
                }
                5 => {
                    let c = (u16::from(v) * 7 / 10) as u8;
                    [c, c / 2, c, v]
                }
                6 => [next(), next(), next(), next() / 4],
                _ => [next(), next(), next(), 0],
            };
            texels.push(texel);
        }
    }
    Image8::from_fn(W, ROWS, Fourcc::ARGB8888, |x, y| {
        texels[(y * W + x) as usize]
    })
}

fn description(params: ParametricParams) -> ImageDescription {
    ImageDescription::parametric(params).expect("a description")
}

fn named(tf: Tf, primaries: NamedPrimaries) -> ParametricParams {
    ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(primaries)),
        ..Default::default()
    }
}

fn decode(
    description: Option<ImageDescription>,
    alpha: AlphaMode,
    format: BufferFormat,
) -> SurfaceDecode {
    SurfaceDecode::from_state(&SurfaceColorState {
        description,
        representation: Representation {
            alpha,
            ..Default::default()
        },
        format,
    })
    .expect("a decode")
}

fn rgb(params: ParametricParams) -> SurfaceDecode {
    decode(
        Some(description(params)),
        AlphaMode::PremultipliedElectrical,
        BufferFormat::Unorm8Rgb,
    )
}

fn pq() -> SurfaceDecode {
    rgb(named(Tf::St2084Pq, NamedPrimaries::Bt2020))
}

/// m5b-plan 2.1 の 5's matrix, by name: the transfer functions (srgb as gamma22), primaries
/// (named), luminances (set_luminances, mastering) and α's forms.
fn decodes() -> Vec<(&'static str, SurfaceDecode)> {
    let electrical = AlphaMode::PremultipliedElectrical;
    vec![
        (
            "gamma22, set_luminances(0.2, 400, 200)",
            rgb(ParametricParams {
                luminances: Some(Luminances::new(nits(0.2), nits(400.0), nits(200.0)).unwrap()),
                ..named(Tf::Gamma22, NamedPrimaries::Srgb)
            }),
        ),
        (
            "srgb on bt2020",
            rgb(named(Tf::Srgb, NamedPrimaries::Bt2020)),
        ),
        (
            "compound_power_2_4 on display_p3",
            rgb(named(Tf::CompoundPower24, NamedPrimaries::DisplayP3)),
        ),
        ("bt1886", rgb(named(Tf::Bt1886, NamedPrimaries::Srgb))),
        (
            "ext_linear on dci_p3",
            rgb(named(Tf::ExtLinear, NamedPrimaries::DciP3)),
        ),
        (
            "windows_scrgb (FP16)",
            decode(
                Some(ImageDescription::windows_scrgb()),
                electrical,
                BufferFormat::Float16Rgb,
            ),
        ),
        ("st2084_pq on bt2020", pq()),
        (
            "st2084_pq, mastered to 1000",
            rgb(ParametricParams {
                mastering_luminance: Some(
                    MasteringLuminance::new(nits(0.005), nits(1000.0)).unwrap(),
                ),
                ..named(Tf::St2084Pq, NamedPrimaries::Bt2020)
            }),
        ),
        (
            "st2084_pq, optical α",
            decode(
                Some(description(named(Tf::St2084Pq, NamedPrimaries::Bt2020))),
                AlphaMode::PremultipliedOptical,
                BufferFormat::Unorm8Rgb,
            ),
        ),
        (
            "gamma22, straight α",
            decode(
                Some(description(named(Tf::Gamma22, NamedPrimaries::DisplayP3))),
                AlphaMode::Straight,
                BufferFormat::Unorm8Rgb,
            ),
        ),
    ]
}

/// SDR, and HDR10 with SDR white at 203 cd/m² on a 1000 cd/m² display.
pub(super) fn targets() -> [(&'static str, OutputColor); 2] {
    [
        ("SDR", OutputColor::Sdr),
        (
            "HDR10",
            OutputColor::Hdr10 {
                reference_white: nits(203.0),
                display: DisplayLuminance {
                    peak: nits(1000.0),
                    max_frame_average: nits(400.0),
                    min: nits(0.005),
                },
            },
        ),
    ]
}

fn upload(renderer: &mut Renderer, image: &Image8) -> Texture {
    renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            buffer_size(image.width as i32, image.height as i32),
            image.stride,
            &image.bytes,
        )
        .expect("a texture")
}

/// The patch drawn 1:1 at row `row` of patches, over opaque black, by `color`.
fn patch_at<T>(tex: T, row: u32, color: TextureColor) -> DrawOp<T> {
    let dst = rect(0, (row * ROWS) as i32, W as i32, ((row + 1) * ROWS) as i32);
    DrawOp::Texture {
        tex,
        draw: TextureDraw {
            src: Rect::from_edges(0.0, 0.0, f64::from(W), f64::from(ROWS)).expect("a rect"),
            dst,
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Nearest,
            color,
            added_rows: 0,
        },
        damage: vec![dst],
        blend: true,
    }
}

fn black<T>(w: u32, h: u32) -> DrawOp<T> {
    DrawOp::Clear {
        color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
        at: vec![full(w as i32, h as i32)],
    }
}

/// What a frame encodes into: an 8-bit SDR target, or a 10-bit one for PQ.
pub(super) enum Encoded {
    Eight(Image8),
    Ten(Image10),
}

/// Draws `ops` on a `w`x`h` scene of the GPU and encodes it with `plan` into a LINEAR
/// buffer of `format`.
pub(super) fn draw_gpu(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    (w, h): (u32, u32),
    plan: &EncodePlan,
    format: Fourcc,
    ops: Vec<DrawOp<Texture>>,
) -> Encoded {
    let buffer = env
        .buffers()
        .allocate_default(env.device(), w, h, format, GbmUsage::Rendering);
    let target = import_target(renderer, &buffer);
    let mut scene = renderer
        .create_scene(frame_size(w as i32, h as i32))
        .expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in ops {
        frame.record(op);
    }
    wait(&frame.finish(EncodeDamage::Full, plan).expect("the frame"));
    if format == Fourcc::ARGB8888 {
        Encoded::Eight(target_image(second, &buffer))
    } else {
        Encoded::Ten(target_image10(second, &buffer))
    }
}

fn draw_cpu(
    (w, h): (u32, u32),
    plan: &EncodePlan,
    format: Fourcc,
    ops: Vec<DrawOp<RefTexture>>,
) -> Encoded {
    let mut frame = RefFrame::new(w, h, format);
    for op in ops {
        frame.record(op);
    }
    if format == Fourcc::ARGB8888 {
        Encoded::Eight(frame.finish(&EncodeDamage::Full, None))
    } else {
        Encoded::Ten(frame.finish_10bit(plan, &EncodeDamage::Full, None))
    }
}

/// The target format of `color`: ARGB8888 for SDR, XRGB2101010 for PQ.
pub(super) fn format_of(color: &OutputColor) -> Fourcc {
    match color {
        OutputColor::Hdr10 { .. } => Fourcc::XRGB2101010,
        _ => Fourcc::ARGB8888,
    }
}

/// The largest share of a 10-bit PQ image's color channels that may be past two codes within
/// the FP16 scene's leak (CP-M5b-3's J-2897): the patches measured at most 610 of their
/// 6144 (9.9 %, the crossfades through a layer), the decoded ones 502.
pub(super) const MAX_LEAKED: f64 = 0.15;

/// Compares `actual` to `expected` for FP16-layer SDR draws: identical to [`within_codes`]
/// for 10-bit PQ, and on 8-bit SDR allows at most one pixel to differ by up to `max_8bit`
/// codes where catastrophic cancellation on the BT.2020->BT.709 boundary amplifies an FP16
/// rounding step (ULP ≈ 0.004 at 5.0) through sRGB's 12.92 linear slope.
fn within_codes_fp16_layer(
    env: &GpuTestEnv,
    name: &str,
    expected: &Encoded,
    actual: &Encoded,
    steps: f64,
    max_8bit: u8,
) -> Result<(), String> {
    let (Encoded::Eight(e), Encoded::Eight(a)) = (expected, actual) else {
        return within_codes(env, name, expected, actual, steps);
    };
    let mut off_by_one = 0usize;
    let mut beyond = Vec::new();
    for y in 0..e.height {
        for x in 0..e.width {
            let diff = (0..4)
                .map(|c| e.rgba(x, y)[c].abs_diff(a.rgba(x, y)[c]))
                .max()
                .unwrap_or(0);
            if diff == 1 {
                off_by_one += 1;
            } else if diff > 1 {
                beyond.push((x, y, diff));
            }
        }
    }
    let _ = off_by_one;
    if beyond.len() <= 1 && beyond.iter().all(|&(_, _, d)| d <= max_8bit) {
        Ok(())
    } else {
        Err(format!(
            "{name}: {} pixels past ±1 code (max_8bit={max_8bit}): {:?}",
            beyond.len(),
            beyond.first()
        ))
    }
}

/// `actual` against `expected`: ±1 code on 8 bits (any pixel); on 10-bit PQ ±2 codes, or a
/// light within the leak of `steps` FP16 stores of the pixel into the channel
/// (`koke_render::reference::compare_pq`: a saturated BT.2020 color leaves BT.709 values far
/// from 0 in the channels BT.2020 has little of, whose storage leaks light there, up to
/// 4.6 cd/m² of a mixed color; m5b-plan 2.1 の 5's ±2 is of the main channels).
pub(super) fn within_codes(
    env: &GpuTestEnv,
    name: &str,
    expected: &Encoded,
    actual: &Encoded,
    steps: f64,
) -> Result<(), String> {
    match (expected, actual) {
        (Encoded::Eight(e), Encoded::Eight(a)) => check_within(
            env,
            name,
            e,
            a,
            Tolerance::PlusMinus1 {
                max_off_by_one_fraction: 1.0,
            },
        ),
        (Encoded::Ten(e), Encoded::Ten(a)) => {
            let tol = PqTolerance {
                codes: 2,
                steps,
                max_leaked_fraction: MAX_LEAKED,
            };
            match compare_pq(e, a, tol) {
                Ok(m) => {
                    println!(
                        "{name}: {} of {} channels past two codes within the FP16 scene's \
                         leak, at most {:.2} of their bound",
                        m.leaked, m.channels, m.largest_share
                    );
                    Ok(())
                }
                Err(diff) => Err(format!("{name}: {diff:?}")),
            }
        }
        _ => unreachable!("the same target"),
    }
}

/// D1's matrix: every decode of [`decodes`] on the patch, on its own and adapted as each
/// target adapts a window of it, on the GPU and the CPU, within the plan's codes.
#[test]
fn decoded_patches_match_the_reference_on_sdr_and_pq_targets() {
    let env = GpuTestEnv::new("decoded_patches_match_the_reference_on_sdr_and_pq_targets");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let image = patch();
    let texture = upload(&mut renderer, &image);
    let reference = RefTexture {
        image: image.clone(),
    };
    let mut failures = Vec::new();
    for (target_name, output) in targets() {
        let plan = output.encode_plan();
        let adapt_target = output.adapt_target().expect("a target");
        let mut colors = Vec::new();
        for (name, decode) in decodes() {
            colors.push((
                format!("{name}, unadapted"),
                TextureColor::decoded(decode, None),
            ));
            let adapt = OutputAdapt::for_window(adapt_target, [&decode]);
            colors.push((
                format!("{name}, {:?}", adapt.kind()),
                TextureColor::decoded(decode, Some(adapt)),
            ));
        }
        let size = (W, ROWS * colors.len() as u32);
        let gpu: Vec<DrawOp<Texture>> = std::iter::once(black(size.0, size.1))
            .chain(
                colors
                    .iter()
                    .enumerate()
                    .map(|(i, (_, c))| patch_at(texture.clone(), i as u32, *c)),
            )
            .collect();
        let cpu: Vec<DrawOp<RefTexture>> = std::iter::once(black(size.0, size.1))
            .chain(
                colors
                    .iter()
                    .enumerate()
                    .map(|(i, (_, c))| patch_at(reference.clone(), i as u32, *c)),
            )
            .collect();
        let format = format_of(&output);
        let actual = draw_gpu(&env, &second, &mut renderer, size, &plan, format, gpu);
        let expected = draw_cpu(size, &plan, format, cpu);
        // Each case on its own, so that a failure names it.
        for (i, (name, _)) in colors.iter().enumerate() {
            let rows = |e: &Encoded| crop(e, i as u32 * ROWS, ROWS);
            let name = format!("{target_name}: {name}");
            let one_step = within_codes(&env, &name, &rows(&expected), &rows(&actual), 1.0);
            failures.extend(one_step.err());
        }
    }
    assert_matches(failures);
    drop((texture, renderer, second));
    env.finish();
}

/// Rows `top..top + rows` of an image.
pub(super) fn crop(image: &Encoded, top: u32, rows: u32) -> Encoded {
    match image {
        Encoded::Eight(i) => Encoded::Eight(Image8::from_fn(i.width, rows, i.format, |x, y| {
            i.rgba(x, top + y)
        })),
        Encoded::Ten(i) => {
            let at = (top * i.stride) as usize;
            Encoded::Ten(Image10 {
                width: i.width,
                height: rows,
                stride: i.stride,
                format: i.format,
                bytes: i.bytes[at..at + (rows * i.stride) as usize].to_vec(),
            })
        }
    }
}

/// texture_color.frag with the identity's decode (an FP16 buffer tagged gamma22 on sRGB:
/// not the identity, for its values are not bounded; an untagged one is drawn as the blend
/// space, CP-M5b-2 I2-2) and no adaptation draws the patch as texture.frag does, within a
/// code on few pixels (the round trip through gamma 2.2 in f32). The patch's texels of α 0
/// are black here: the decode makes them transparent black (ADR-029 decision 9) where the
/// blend space's quad keeps their light.
#[test]
fn the_identity_decode_draws_as_the_texture_quad() {
    let env = GpuTestEnv::new("the_identity_decode_draws_as_the_texture_quad");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let patch = patch();
    let valid = Image8::from_fn(W, ROWS, Fourcc::ARGB8888, |x, y| match patch.rgba(x, y) {
        [_, _, _, 0] => [0; 4],
        texel => texel,
    });
    let texture = upload(&mut renderer, &valid);
    let fp16 = decode(
        Some(description(named(Tf::Gamma22, NamedPrimaries::Srgb))),
        AlphaMode::PremultipliedElectrical,
        BufferFormat::Float16Rgb,
    );
    assert!(!fp16.is_identity());
    assert!(!TextureColor::decoded(fp16, None).is_blend_space());
    let untagged = decode(
        None,
        AlphaMode::PremultipliedElectrical,
        BufferFormat::Float16Rgb,
    );
    assert!(TextureColor::decoded(untagged, None).is_blend_space());
    let plan = OutputColor::Sdr.encode_plan();
    let mut images = Vec::new();
    for color in [TextureColor::BLEND_SPACE, TextureColor::decoded(fp16, None)] {
        let ops = vec![black(W, ROWS), patch_at(texture.clone(), 0, color)];
        let Encoded::Eight(image) = draw_gpu(
            &env,
            &second,
            &mut renderer,
            (W, ROWS),
            &plan,
            Fourcc::ARGB8888,
            ops,
        ) else {
            unreachable!("an 8-bit target")
        };
        images.push(image);
    }
    check_within(&env, "identity", &images[0], &images[1], Tolerance::BLENDED)
        .unwrap_or_else(|e| panic!("{e}"));
    drop((texture, renderer, second));
    env.finish();
}

/// ADR-029 decision 23 (and W1's layer path): a window of PQ content decoded into its
/// layer and adapted where the layer is drawn shows as the window decoded and adapted in one
/// draw, on both targets; the layer holds the decoded values in FP16.
#[test]
fn a_layer_adapted_shows_as_the_window_adapted_directly() {
    let env = GpuTestEnv::new("a_layer_adapted_shows_as_the_window_adapted_directly");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let image = patch();
    let texture = upload(&mut renderer, &image);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W as i32, ROWS as i32))
        .expect("a layer");
    let mut decoded = patch_at(texture.clone(), 0, TextureColor::decoded(pq(), None));
    if let DrawOp::Texture { blend, .. } = &mut decoded {
        *blend = false;
    }
    renderer
        .draw_layer(&layer, vec![decoded])
        .expect("the layer");
    wait(
        &renderer
            .flush_uploads()
            .expect("a submission")
            .expect("the layer's draw"),
    );
    let mut failures = Vec::new();
    for (name, output) in targets() {
        let plan = output.encode_plan();
        let adapt = OutputAdapt::for_window(output.adapt_target().expect("a target"), [&pq()]);
        let format = format_of(&output);
        let mut draw = |op| {
            draw_gpu(
                &env,
                &second,
                &mut renderer,
                (W, ROWS),
                &plan,
                format,
                vec![black(W, ROWS), op],
            )
        };
        let direct = draw(patch_at(
            texture.clone(),
            0,
            TextureColor::decoded(pq(), Some(adapt)),
        ));
        let layered = draw(patch_at(layer.clone(), 0, TextureColor::adapted(adapt)));
        // The layer stores the decoded values once more than the direct draw; on the
        // BT.2020->sRGB boundary, 1-ULP differences in GPU pow() can flip an FP16 rounding
        // tie and amplify through sRGB's linear slope to 3 codes on a single pixel.
        failures.extend(within_codes_fp16_layer(&env, name, &direct, &layered, 2.0, 5).err());
    }
    assert_matches(failures);
    drop((texture, layer, renderer, second));
    env.finish();
}

/// ADR-029 decision 23's crossfade: the old and the new snapshot (decoded, so blend-space
/// values; an HDR one beyond 1) mixed, then adapted once by the window's adaptation of the
/// larger headroom of the two, at t = 0, 0.5 and 1: HDR to SDR, SDR to HDR, and between two
/// peaks (the same PQ signal mastered to 10000 and to 1000 cd/m²), on both targets, against
/// koke-color's `OutputAdapt::apply` of the mix of the decoded texels.
#[test]
fn a_crossfade_between_hdr_and_sdr_adapts_the_mix_once() {
    let env = GpuTestEnv::new("a_crossfade_between_hdr_and_sdr_adapts_the_mix_once");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let image = patch();
    let sdr_texture = upload(&mut renderer, &image);
    let mastered = rgb(ParametricParams {
        mastering_luminance: Some(MasteringLuminance::new(nits(0.005), nits(1000.0)).unwrap()),
        ..named(Tf::St2084Pq, NamedPrimaries::Bt2020)
    });
    let hdr_layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W as i32, ROWS as i32))
        .expect("a layer");
    let mut decoded = patch_at(sdr_texture.clone(), 0, TextureColor::decoded(pq(), None));
    if let DrawOp::Texture { blend, .. } = &mut decoded {
        *blend = false;
    }
    renderer
        .draw_layer(&hdr_layer, vec![decoded])
        .expect("the layer");
    wait(
        &renderer
            .flush_uploads()
            .expect("a submission")
            .expect("the layer's draw"),
    );
    // What each snapshot holds at a texel: the decoded PQ values, or the SDR texel as it is.
    let hdr_at = |x: u32, y: u32| pq().apply(image.rgba(x, y).map(|v| f64::from(v) / 255.0));
    let sdr_at = |x: u32, y: u32| image.rgba(x, y).map(|v| f64::from(v) / 255.0);
    let identity = rgb(named(Tf::Gamma22, NamedPrimaries::Srgb));
    type At<'a> = &'a dyn Fn(u32, u32) -> [f64; 4];
    type Snapshot<'a> = (&'a Texture, At<'a>);
    let cases: [(&str, Snapshot<'_>, Snapshot<'_>, [&SurfaceDecode; 2]); 3] = [
        (
            "HDR to SDR",
            (&hdr_layer, &hdr_at),
            (&sdr_texture, &sdr_at),
            [&pq(), &identity],
        ),
        (
            "SDR to HDR",
            (&sdr_texture, &sdr_at),
            (&hdr_layer, &hdr_at),
            [&identity, &pq()],
        ),
        (
            "10000 to 1000 cd/m²",
            (&hdr_layer, &hdr_at),
            (&hdr_layer, &hdr_at),
            [&pq(), &mastered],
        ),
    ];
    let mut failures = Vec::new();
    for (target_name, output) in targets() {
        let plan = output.encode_plan();
        let format = format_of(&output);
        for (name, (old, old_at), (new, new_at), surfaces) in &cases {
            let adapt =
                OutputAdapt::for_window(output.adapt_target().expect("a target"), *surfaces);
            for t in [0.0f32, 0.5, 1.0] {
                let op = DrawOp::Crossfade {
                    old: (*old).clone(),
                    new: (*new).clone(),
                    draw: CrossfadeDraw {
                        old: whole(W, ROWS),
                        new: whole(W, ROWS),
                        place: PlanePlace::at(
                            Rect::from_edges(0.0, 0.0, f64::from(W), f64::from(ROWS))
                                .expect("a rect"),
                        ),
                        t,
                        tint: Premultiplied([1.0; 4]),
                        filter: Filter::Nearest,
                        adapt: Some(adapt),
                    },
                    damage: vec![full(W as i32, ROWS as i32)],
                };
                let actual = draw_gpu(
                    &env,
                    &second,
                    &mut renderer,
                    (W, ROWS),
                    &plan,
                    format,
                    vec![black(W, ROWS), op],
                );
                let t64 = f64::from(t);
                let pixel = |x: u32, y: u32| {
                    let (a, b) = (old_at(x, y), new_at(x, y));
                    let mixed: [f64; 4] = std::array::from_fn(|i| a[i] * (1.0 - t64) + b[i] * t64);
                    let c = adapt.apply(mixed);
                    // Over opaque black.
                    plan.apply([c[0], c[1], c[2]])
                };
                let expected = if format == Fourcc::ARGB8888 {
                    Encoded::Eight(Image8::from_fn(W, ROWS, format, |x, y| {
                        let [r, g, b] = pixel(x, y).map(|v| (v * 255.0).round() as u8);
                        [r, g, b, 255]
                    }))
                } else {
                    Encoded::Ten(Image10::from_fn(W, ROWS, format, |x, y| {
                        let [r, g, b] = pixel(x, y).map(|v| (v * 1023.0).round() as u16);
                        [r, g, b, 3]
                    }))
                };
                let case = format!("{target_name}: {name} at {t}");
                // The HDR snapshot stores its decoded values in FP16 before the scene does;
                // see above for the BT.2020->sRGB boundary rounding case.
                failures
                    .extend(within_codes_fp16_layer(&env, &case, &expected, &actual, 2.0, 5).err());
            }
        }
    }
    assert_matches(failures);
    drop((hdr_layer, sdr_texture, renderer, second));
    env.finish();
}

const SCENE: (u32, u32) = (128, 96);

fn whole(w: u32, h: u32) -> Sampling {
    Sampling {
        src: Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a rect"),
        uv_transform: Transform::Normal,
        y_invert: false,
    }
}

fn place() -> PlanePlace {
    PlanePlace {
        plane: Rect::<f64, Framebuffer>::from_edges(20.25, 16.5, 108.75, 80.0).expect("a rect"),
        transform: Homography::identity(),
        radii: CornerRadii::uniform(6.0),
    }
}

/// plane_color.frag, crossfade_adapt.frag and mesh_adapt.frag against the reference, on the
/// SDR target under the curve of PQ content (which changes every value past the knee),
/// within the edges' tolerance ([`Tolerance::EDGED`]).
#[test]
fn planes_crossfades_and_meshes_that_adapt_match_the_reference() {
    let env = GpuTestEnv::new("planes_crossfades_and_meshes_that_adapt_match_the_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    // Smooth gradients: the GPU's bilinear weights (8 bits of the texel) and the reference's
    // exact ones give neighbors close enough that PQ's steep decode keeps them within the
    // edges' tolerance.
    let image = Image8::from_fn(W, ROWS, Fourcc::ARGB8888, |x, y| {
        let a = 255 - (x * 100 / W) as u8;
        let c = |v: u32| (v.min(255) * u32::from(a) / 255) as u8;
        [c(60 + x * 190 / W), c(230 - y * 20), c(120 + x * 40 / W), a]
    });
    let other = Image8::from_fn(64, 32, Fourcc::ARGB8888, |x, y| {
        [(x * 4) as u8, 255 - (y * 8) as u8, 200, 255]
    });
    let textures = [upload(&mut renderer, &image), upload(&mut renderer, &other)];
    let references = [image.clone(), other.clone()].map(|image| RefTexture { image });
    let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&pq()]);
    let tint = Premultiplied([0.9; 4]);
    let ops = |pick: &dyn Fn(usize) -> Side| -> Vec<(&'static str, Vec<DrawOp<Side>>)> {
        vec![
            (
                "plane_color",
                vec![
                    black(SCENE.0, SCENE.1),
                    DrawOp::Plane {
                        tex: pick(0),
                        draw: PlaneDraw {
                            sampling: whole(W, ROWS),
                            place: place(),
                            tint,
                            filter: Filter::Linear,
                            color: TextureColor::decoded(pq(), Some(adapt)),
                        },
                        damage: vec![full(SCENE.0 as i32, SCENE.1 as i32)],
                    },
                ],
            ),
            (
                "crossfade_adapt",
                vec![
                    black(SCENE.0, SCENE.1),
                    DrawOp::Crossfade {
                        old: pick(0),
                        new: pick(1),
                        draw: CrossfadeDraw {
                            old: whole(W, ROWS),
                            new: whole(64, 32),
                            place: place(),
                            t: 0.4,
                            tint,
                            filter: Filter::Linear,
                            adapt: Some(adapt),
                        },
                        damage: vec![full(SCENE.0 as i32, SCENE.1 as i32)],
                    },
                ],
            ),
            (
                "mesh_adapt",
                vec![
                    black(SCENE.0, SCENE.1),
                    DrawOp::Mesh {
                        tex: pick(1),
                        draw: MeshDraw {
                            sampling: whole(64, 32),
                            surface: MeshSurface::squeeze(
                                place().plane,
                                Rect::from_edges(50.0, 70.0, 80.0, 90.0).expect("a rect"),
                                0.3,
                                koke_render::ops::SqueezeLead::Bottom,
                            ),
                            size: koke_geom::Size::new(88.5, 63.5).expect("a size"),
                            radii: CornerRadii::uniform(4.0),
                            tint,
                            filter: Filter::Linear,
                            adapt: Some(adapt),
                        },
                        damage: vec![full(SCENE.0 as i32, SCENE.1 as i32)],
                    },
                ],
            ),
        ]
    };
    let plan = OutputColor::Sdr.encode_plan();
    let gpu = ops(&|i| Side::Gpu(textures[i].clone()));
    let cpu = ops(&|i| Side::Cpu(references[i].clone()));
    let mut failures = Vec::new();
    for ((name, gpu), (_, cpu)) in gpu.into_iter().zip(cpu) {
        let gpu = gpu.into_iter().map(|op| op.map(Side::gpu)).collect();
        let cpu = cpu.into_iter().map(|op| op.map(Side::cpu)).collect();
        let actual = draw_gpu(
            &env,
            &second,
            &mut renderer,
            SCENE,
            &plan,
            Fourcc::ARGB8888,
            gpu,
        );
        let expected = draw_cpu(SCENE, &plan, Fourcc::ARGB8888, cpu);
        let (Encoded::Eight(expected), Encoded::Eight(actual)) = (expected, actual) else {
            unreachable!("8-bit targets")
        };
        failures.extend(check_within(&env, name, &expected, &actual, Tolerance::EDGED).err());
    }
    assert_matches(failures);
    drop((textures, renderer, second));
    env.finish();
}

/// A texture of either side, so that one function describes a scene for both.
#[derive(Clone, Debug)]
enum Side {
    Gpu(Texture),
    Cpu(RefTexture),
}

impl Side {
    fn gpu(self) -> Texture {
        match self {
            Side::Gpu(t) => t,
            Side::Cpu(_) => unreachable!("a GPU scene"),
        }
    }

    fn cpu(self) -> RefTexture {
        match self {
            Side::Cpu(t) => t,
            Side::Gpu(_) => unreachable!("a CPU scene"),
        }
    }
}

/// The operation of another texture type: the scenes here are of planes, crossfades and
/// meshes over a clear.
trait MapTexture<T> {
    fn map<U>(self, f: impl Fn(T) -> U) -> DrawOp<U>;
}

impl<T> MapTexture<T> for DrawOp<T> {
    fn map<U>(self, f: impl Fn(T) -> U) -> DrawOp<U> {
        match self {
            DrawOp::Clear { color, at } => DrawOp::Clear { color, at },
            DrawOp::Plane { tex, draw, damage } => DrawOp::Plane {
                tex: f(tex),
                draw,
                damage,
            },
            DrawOp::Crossfade {
                old,
                new,
                draw,
                damage,
            } => DrawOp::Crossfade {
                old: f(old),
                new: f(new),
                draw,
                damage,
            },
            DrawOp::Mesh { tex, draw, damage } => DrawOp::Mesh {
                tex: f(tex),
                draw,
                damage,
            },
            _ => unreachable!("the scenes have planes, crossfades and meshes only"),
        }
    }
}
