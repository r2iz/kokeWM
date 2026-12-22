// SPDX-License-Identifier: GPL-3.0-or-later
//! The half-float client formats through koke-render (m5b-plan D4, 12 の 8): a client's
//! ABGR16161616F or XBGR16161616F texture drawn by a frame puts its values outside [0, 1]
//! into the FP16 scene unchanged, so the encode sees them: HDR10's PQ encodes the values above
//! 1 above SDR white and clamps the negatives to black, SDR clamps both, each within one code
//! of `EncodePlan::apply` of the written values. (The texture is untagged: the identity
//! decode.)
//!
//! CP-M5b-3's J3-2: NaN and ±∞ of a client's half floats read as 0 where a draw samples
//! them (ADR-029 decision 6), untagged ones too, on every path a client's texture or a
//! window's layer reaches the scene by; a layer stores 0 there, so that nothing that filters
//! it later spreads them. J1-2 / J3-3 / J1-4 and CP-M5b-1 (e): half floats outside the
//! range (negative, above 1, past the primaries, non-finite, tiny and large α) decoded by
//! D1's `texture_color.frag` (windows_scrgb, ext_linear, gamma22, PQ; each form of α) and
//! adapted, drawn directly and through a window's layer, against koke-color's
//! `SurfaceDecode::apply` and `OutputAdapt::apply`. The scene is read through the encodes:
//! SDR's, and PQ's, which keeps the values above 1 up to 10000 cd/m²; a gray background
//! under translucent texels shows negative and non-finite values too.

use koke_color::{
    AlphaMode, BlendSpace, BufferFormat, EncodePlan, ImageDescription, NamedPrimaries, OutputAdapt,
    OutputColor, ParametricParams, PrimariesParam, Representation, SurfaceColorState,
    SurfaceDecode, Tf,
};
use koke_geom::{Framebuffer, Rect, Transform};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, TestBuffer};
use koke_gpu::{ForeignUsage, Fourcc, Load, Modifier, PxRect, Target};
use koke_render::ops::{
    CornerRadii, CrossfadeDraw, DrawOp, Filter, MeshDraw, MeshSurface, PlaneDraw, PlanePlace,
    Premultiplied, Sampling, TextureColor, TextureDraw,
};
use koke_render::reference::{
    Image8, Image10, PqTolerance, Tolerance, compare, compare_10bit, compare_pq_lit,
};
use koke_render::{Backdrops, EncodeDamage, OffscreenKind, Renderer, Texture};

use super::color::{Encoded, MAX_LEAKED, crop, draw_gpu, format_of, targets, within_codes};
use super::import_target;
use super::support::{
    assert_matches, buffer_size, frame_size, full, hdr10, one_to_one, rect, sdr, target_image,
    target_image10, wait, with_desc,
};

const HALF_FLOAT: [Fourcc; 2] = [Fourcc::ABGR16161616F, Fourcc::XBGR16161616F];

/// scRGB values (red, green, blue, premultiplied by alpha), FP16 values all: black, SDR white,
/// negatives, values above 1, scRGB's 125 (10000 cd/m²) and FP16's nearest to 2.5375
/// (203 cd/m²), FP16's largest, and translucent ones.
const STIMULI: [[f32; 4]; 12] = [
    [0.0, 0.0, 0.0, 1.0],
    [1.0, 1.0, 1.0, 1.0],
    [-0.5, 0.25, -2.0, 1.0],
    [1.5, 3.0, 5.875, 1.0],
    [125.0, 62.5, 2598.0 / 1024.0, 1.0],
    [2598.0 / 1024.0, 2598.0 / 1024.0, 2598.0 / 1024.0, 1.0],
    [65504.0, -65504.0, 0.5, 1.0],
    [-1.0 / 1024.0, 0.0, 1000.0, 1.0],
    [0.25, 0.5, 0.75, 1.0],
    [0.5, -0.25, 1.75, 0.5],
    [4.0, 0.125, -8.0, 0.25],
    [0.75, 0.75, 0.75, 0.0],
];

/// The width of the stimulus grid: one pixel each.
const W: u32 = 4;
const H: u32 = STIMULI.len() as u32 / W;

/// A client's buffer of `format` and `modifier`, `w` texels wide, holding `texels` row after
/// row, written through a render target import as another client would.
fn client_texels(
    env: &GpuTestEnv,
    format: Fourcc,
    modifier: Modifier,
    w: u32,
    texels: &[[f32; 4]],
) -> TestBuffer {
    let h = texels.len() as u32 / w;
    assert_eq!(texels.len() as u32, w * h, "whole rows");
    let buffer = env
        .buffers()
        .allocate_with_fallback(w, h, format, modifier, GbmUsage::Rendering);
    let writer = with_desc(&buffer, |d| {
        env.device().import_dmabuf(d, ForeignUsage::RenderTarget)
    })
    .unwrap_or_else(|e| panic!("{format:?} {modifier:?}: {e}"));
    let mut s = env.device().begin_submission().expect("a slot");
    for (i, &color) in texels.iter().enumerate() {
        let pixel = PxRect {
            x: (i as u32 % w) as i32,
            y: (i as u32 / w) as i32,
            width: 1,
            height: 1,
        };
        drop(
            s.render(Target::Foreign(&writer), Load::Clear(color), pixel, &[])
                .expect("a clear"),
        );
    }
    wait(&s.submit().expect("the client's frame"));
    drop(writer);
    buffer
}

/// A client's buffer of `format` and `modifier` holding [`STIMULI`].
fn client_buffer(env: &GpuTestEnv, format: Fourcc, modifier: Modifier) -> TestBuffer {
    client_texels(env, format, modifier, W, &STIMULI)
}

/// The frame's ops: opaque black, then the texture 1:1, premultiplied over it.
fn ops(texture: &koke_render::Texture) -> Vec<DrawOp<koke_render::Texture>> {
    let area = full(W as i32, H as i32);
    vec![
        DrawOp::Clear {
            color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
            at: vec![area],
        },
        DrawOp::Texture {
            tex: texture.clone(),
            draw: one_to_one(W as i32, H as i32, area),
            damage: vec![area],
            blend: true,
        },
    ]
}

/// The codes of `plan` at `max` for `stimulus` over opaque black: its premultiplied color
/// (an X format's alpha is 1, which leaves the color as well).
fn expected(plan: &EncodePlan, stimulus: &[f32; 4], max: f64) -> [u16; 3] {
    let [r, g, b, _] = *stimulus;
    plan.apply([r, g, b].map(f64::from))
        .map(|v| (v * max).round() as u16)
}

/// D4's L3 through a frame: both formats on LINEAR and 4_TILED, into a PQ and an SDR target,
/// every color code within one of the encode of the written values.
#[test]
fn half_float_textures_reach_the_scene_with_their_scrgb_values() {
    let env = GpuTestEnv::new("half_float_textures_reach_the_scene_with_their_scrgb_values");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let (pq, sd) = (hdr10(), sdr());
    let mut failures = Vec::new();
    for format in HALF_FLOAT {
        let fp_mods: Vec<(String, Modifier)> = [
            ("LINEAR", Modifier::LINEAR),
            ("4_TILED", Modifier(0x0100_0000_0000_0009)),
        ]
        .into_iter()
        .filter(|&(_, m)| {
            env.device()
                .formats()
                .render_modifiers(format)
                .iter()
                .any(|r| r.modifier == m)
        })
        .map(|(n, m)| (n.to_owned(), m))
        .collect();
        let fp_mods = if fp_mods.is_empty() {
            env.device()
                .formats()
                .render_modifiers(format)
                .iter()
                .take(1)
                .map(|r| (format!("{:#x}", r.modifier.0), r.modifier))
                .collect()
        } else {
            fp_mods
        };
        for (name, modifier) in fp_mods {
            let case = format!("{format:?} {name}");
            let client = client_buffer(&env, format, modifier);
            let texture = with_desc(&client, |d| renderer.import_texture(d))
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            for (target_format, plan, max) in [
                (Fourcc::XRGB2101010, &pq, 1023.0),
                (Fourcc::XRGB8888, &sd, 255.0),
            ] {
                let buffer = env.buffers().allocate_default(
                    env.device(),
                    W,
                    H,
                    target_format,
                    GbmUsage::Rendering,
                );
                let target = import_target(&renderer, &buffer);
                let mut scene = renderer
                    .create_scene(frame_size(W as i32, H as i32))
                    .expect("a scene");
                let mut backdrops = Backdrops::new();
                let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
                for op in ops(&texture) {
                    frame.record(op);
                }
                wait(&frame.finish(EncodeDamage::Full, plan).expect("the frame"));
                let at = |i: usize| (i as u32 % W, i as u32 / W);
                let codes: Vec<[u16; 3]> = if target_format == Fourcc::XRGB8888 {
                    let image = target_image(&second, &buffer);
                    (0..STIMULI.len())
                        .map(|i| {
                            let (x, y) = at(i);
                            let rgba = image.rgba(x, y);
                            [rgba[0], rgba[1], rgba[2]].map(u16::from)
                        })
                        .collect()
                } else {
                    let image = target_image10(&second, &buffer);
                    (0..STIMULI.len())
                        .map(|i| {
                            let (x, y) = at(i);
                            let rgba = image.rgba(x, y);
                            [rgba[0], rgba[1], rgba[2]]
                        })
                        .collect()
                };
                for (stimulus, got) in STIMULI.iter().zip(codes) {
                    let want = expected(plan, stimulus, max);
                    if (0..3).any(|c| got[c].abs_diff(want[c]) > 1) {
                        failures.push(format!(
                            "{case} into {target_format:?}: stimulus {stimulus:?}: {got:?} != \
                             {want:?}"
                        ));
                    }
                }
                drop((target, buffer, scene));
            }
            drop(texture);
        }
    }
    // The PQ codes of values above 1 are above SDR white's: the scene did not clamp them.
    let white = expected(&pq, &STIMULI[1], 1023.0);
    let above = expected(&pq, &STIMULI[3], 1023.0);
    assert!(
        above.iter().zip(white).all(|(&a, w)| a > w),
        "{above:?} {white:?}"
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop((renderer, second));
    env.finish();
}

/// The background of the decode L3s: blend-space gray, opaque.
const GRAY: f64 = 0.5;

fn gray<T>(w: u32, h: u32) -> DrawOp<T> {
    DrawOp::Clear {
        color: Premultiplied([GRAY as f32, GRAY as f32, GRAY as f32, 1.0]),
        at: vec![full(w as i32, h as i32)],
    }
}

/// `t`'s NaN and ±∞ as 0.
fn sanitized(t: [f32; 4]) -> [f32; 4] {
    t.map(|v| if v.is_finite() { v } else { 0.0 })
}

/// The width of [`non_finite`]'s texels.
const NON_FINITE_W: u32 = 4;

/// CP-M5b-3 J3-2's texels: NaN, +∞ and −∞ in each channel of a translucent texel with values
/// outside [0, 1] (α's channel too), and finite ones: 4 x 4.
fn non_finite() -> Vec<[f32; 4]> {
    let base = [0.75, -0.25, 1.5, 0.5];
    let mut texels = Vec::new();
    for c in 0..4 {
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut t = base;
            t[c] = v;
            texels.push(t);
        }
    }
    texels.extend([
        [0.25, 0.5, 0.75, 0.5],
        [2.0, -1.0, 0.5, 1.0],
        [0.0; 4],
        [1.0; 4],
    ]);
    texels
}

fn src(w: u32, h: u32) -> Rect<f64, koke_geom::Buffer> {
    Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a rect")
}

fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
    Rect::from_edges(l, t, r, b).expect("a rect")
}

fn sampling(w: u32, h: u32) -> Sampling {
    Sampling {
        src: src(w, h),
        uv_transform: Transform::Normal,
        y_invert: false,
    }
}

/// The 4 x 4 `tex` drawn onto `dst` by `filter` and `color`, blended.
fn quad<T>(tex: T, dst: Rect<i32, Framebuffer>, filter: Filter, color: TextureColor) -> DrawOp<T> {
    DrawOp::Texture {
        tex,
        draw: TextureDraw {
            src: src(NON_FINITE_W, NON_FINITE_W),
            dst,
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter,
            color,
            added_rows: 0,
        },
        damage: vec![dst],
        blend: true,
    }
}

fn plane<T>(tex: T, at: Rect<f64, Framebuffer>, filter: Filter, color: TextureColor) -> DrawOp<T> {
    DrawOp::Plane {
        tex,
        draw: PlaneDraw {
            sampling: sampling(NON_FINITE_W, NON_FINITE_W),
            place: PlanePlace::at(at),
            tint: Premultiplied([1.0; 4]),
            filter,
            color,
        },
        damage: vec![outer(at)],
    }
}

fn crossfade<T: Clone>(
    tex: T,
    at: Rect<f64, Framebuffer>,
    filter: Filter,
    adapt: Option<OutputAdapt>,
) -> DrawOp<T> {
    DrawOp::Crossfade {
        old: tex.clone(),
        new: tex,
        draw: CrossfadeDraw {
            old: sampling(NON_FINITE_W, NON_FINITE_W),
            new: sampling(NON_FINITE_W, NON_FINITE_W),
            place: PlanePlace::at(at),
            t: 0.5,
            tint: Premultiplied([1.0; 4]),
            filter,
            adapt,
        },
        damage: vec![outer(at)],
    }
}

fn mesh<T>(
    tex: T,
    at: Rect<f64, Framebuffer>,
    filter: Filter,
    adapt: Option<OutputAdapt>,
) -> DrawOp<T> {
    DrawOp::Mesh {
        tex,
        draw: MeshDraw {
            sampling: sampling(NON_FINITE_W, NON_FINITE_W),
            surface: MeshSurface::flat(at),
            size: koke_geom::Size::new(at.width(), at.height()).expect("a size"),
            radii: CornerRadii::SQUARE,
            tint: Premultiplied([1.0; 4]),
            filter,
            adapt,
        },
        damage: vec![outer(at)],
    }
}

/// The pixels a draw onto `at` may touch.
fn outer(at: Rect<f64, Framebuffer>) -> Rect<i32, Framebuffer> {
    rect(
        at.left().floor() as i32 - 1,
        at.top().floor() as i32 - 1,
        at.right().ceil() as i32 + 1,
        at.bottom().ceil() as i32 + 1,
    )
}

/// A decode of half floats by `description` (`None`: untagged) and α's form.
fn half_float_decode(description: Option<ImageDescription>, alpha: AlphaMode) -> SurfaceDecode {
    SurfaceDecode::from_state(&SurfaceColorState {
        description,
        representation: Representation {
            alpha,
            ..Default::default()
        },
        format: BufferFormat::Float16Rgb,
    })
    .expect("a decode")
}

fn named(tf: Tf, primaries: NamedPrimaries) -> ImageDescription {
    ImageDescription::parametric(ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(primaries)),
        ..Default::default()
    })
    .expect("a description")
}

/// The scene of CP-M5b-3 J3-2's L3 (96 x 32 over gray): `tex` (untagged) through
/// texture.frag 1:1 and 2x, plane.frag, crossfade.frag and the mesh, all nearest; tagged
/// windows_scrgb (`scrgb`, adapted by `adapt`) through texture_color.frag and
/// plane_color.frag; and `layer` (the texture drawn into a window's layer) through
/// texture.frag, texture_color.frag (adapted), crossfade.frag, crossfade_adapt.frag and
/// mesh_adapt.frag, filtered (3x).
fn non_finite_scene(
    tex: &Texture,
    layer: &Texture,
    scrgb: SurfaceDecode,
    adapt: OutputAdapt,
) -> Vec<DrawOp<Texture>> {
    let near = Filter::Nearest;
    let linear = Filter::Linear;
    let blend = TextureColor::BLEND_SPACE;
    let tagged = TextureColor::decoded(scrgb, Some(adapt));
    vec![
        gray(96, 32),
        quad(tex.clone(), rect(0, 0, 4, 4), near, blend),
        quad(tex.clone(), rect(6, 0, 14, 8), near, blend),
        plane(tex.clone(), frect(17.0, 1.0, 25.0, 9.0), near, blend),
        crossfade(tex.clone(), frect(28.0, 1.0, 36.0, 9.0), near, None),
        mesh(tex.clone(), frect(39.0, 1.0, 47.0, 9.0), near, None),
        quad(tex.clone(), rect(50, 0, 58, 8), near, tagged),
        plane(tex.clone(), frect(61.0, 1.0, 69.0, 9.0), near, tagged),
        quad(layer.clone(), rect(0, 16, 12, 28), linear, blend),
        quad(
            layer.clone(),
            rect(14, 16, 26, 28),
            linear,
            TextureColor::adapted(adapt),
        ),
        crossfade(layer.clone(), frect(29.0, 17.0, 41.0, 29.0), linear, None),
        crossfade(
            layer.clone(),
            frect(44.0, 17.0, 56.0, 29.0),
            linear,
            Some(adapt),
        ),
        mesh(
            layer.clone(),
            frect(59.0, 17.0, 71.0, 29.0),
            linear,
            Some(adapt),
        ),
    ]
}

/// CP-M5b-3 J3-2 (ADR-029 decision 6): a client's half floats with NaN, +∞ or −∞ in any
/// channel draw on every path as the same texels with 0 there, exactly, on an SDR and a
/// PQ target: texture.frag, plane.frag, crossfade.frag and the mesh untagged, the decode's
/// texture_color.frag and plane_color.frag tagged; and a window's layer of them stores 0
/// there, so that its filtered draws (texture.frag, the adaptation's texture_color.frag,
/// crossfade.frag, crossfade_adapt.frag and mesh_adapt.frag) spread nothing. The untagged
/// 1:1 draw is the sanitized texels over the gray (koke-color's `SurfaceDecode::apply` of
/// untagged content) within the encode's code.
#[test]
fn non_finite_half_floats_draw_as_0_on_every_path() {
    let env = GpuTestEnv::new("non_finite_half_floats_draw_as_0_on_every_path");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let texels = non_finite();
    let clean: Vec<[f32; 4]> = texels.iter().copied().map(sanitized).collect();
    let scrgb = half_float_decode(
        Some(ImageDescription::windows_scrgb()),
        AlphaMode::PremultipliedElectrical,
    );
    let untagged = half_float_decode(None, AlphaMode::PremultipliedElectrical);
    let mut sides = Vec::new();
    for (name, texels) in [("non-finite", &texels), ("sanitized", &clean)] {
        let fp_mod = koke_gpu::testing::render_modifier(env.device(), Fourcc::ABGR16161616F);
        let buffer = client_texels(&env, Fourcc::ABGR16161616F, fp_mod, NON_FINITE_W, texels);
        let texture = with_desc(&buffer, |d| renderer.import_texture(d))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let layer = renderer
            .lease_offscreen(
                OffscreenKind::Layer,
                buffer_size(NON_FINITE_W as i32, NON_FINITE_W as i32),
            )
            .expect("a layer");
        let mut into_layer = quad(
            texture.clone(),
            rect(0, 0, NON_FINITE_W as i32, NON_FINITE_W as i32),
            Filter::Nearest,
            TextureColor::decoded(untagged, None),
        );
        if let DrawOp::Texture { blend, .. } = &mut into_layer {
            *blend = false;
        }
        renderer
            .draw_layer(&layer, vec![into_layer])
            .expect("the layer");
        sides.push((name, buffer, texture, layer));
    }
    wait(
        &renderer
            .flush_uploads()
            .expect("a submission")
            .expect("the layers' draws"),
    );
    let mut failures = Vec::new();
    for (target_name, output) in targets() {
        let plan = output.encode_plan();
        let format = format_of(&output);
        let adapt = OutputAdapt::for_window(output.adapt_target().expect("a target"), [&scrgb]);
        let frames: Vec<Encoded> = sides
            .iter()
            .map(|(_, _, texture, layer)| {
                draw_gpu(
                    &env,
                    &second,
                    &mut renderer,
                    (96, 32),
                    &plan,
                    format,
                    non_finite_scene(texture, layer, scrgb, adapt),
                )
            })
            .collect();
        let same = match (&frames[0], &frames[1]) {
            (Encoded::Eight(a), Encoded::Eight(b)) => {
                compare(b, a, Tolerance::Exact).map_err(|d| format!("{d:?} at {:?}", d.first))
            }
            (Encoded::Ten(a), Encoded::Ten(b)) => {
                compare_10bit(b, a, 0).map_err(|d| format!("{d:?}"))
            }
            _ => unreachable!("one target"),
        };
        if let Err(e) = same {
            failures.push(format!("{target_name}: the non-finite texels' draws: {e}"));
        }
        // The 1:1 untagged draw: each sanitized texel over the gray.
        let pixel = |x: u32, y: u32| {
            let c = clean[(y * NON_FINITE_W + x) as usize].map(f64::from);
            let over: [f64; 3] = std::array::from_fn(|i| c[i] + GRAY * (1.0 - c[3]));
            plan.apply(over)
        };
        let n = NON_FINITE_W;
        let expected = match &frames[0] {
            Encoded::Eight(_) => Encoded::Eight(Image8::from_fn(n, n, Fourcc::ARGB8888, |x, y| {
                let [r, g, b] = pixel(x, y).map(|v| (v * 255.0).round() as u8);
                [r, g, b, 255]
            })),
            Encoded::Ten(_) => Encoded::Ten(Image10::from_fn(n, n, format, |x, y| {
                let [r, g, b] = pixel(x, y).map(|v| (v * 1023.0).round() as u16);
                [r, g, b, 3]
            })),
        };
        let actual = match crop(&frames[0], 0, n) {
            Encoded::Eight(i) => {
                Encoded::Eight(Image8::from_fn(n, n, i.format, |x, y| i.rgba(x, y)))
            }
            Encoded::Ten(i) => Encoded::Ten(Image10::from_fn(n, n, i.format, |x, y| i.rgba(x, y))),
        };
        let name = format!("{target_name}: untagged 1:1 against the sanitized texels");
        failures.extend(within_codes(&env, &name, &expected, &actual, 1.0).err());
    }
    assert_matches(failures);
    drop((sides, renderer, second));
    env.finish();
}

/// The stimuli of the decode L3 (red, green, blue, α as the buffer holds them, premultiplied
/// as each case's α reads): in range, negatives, above 1, scRGB's largest light, FP16's
/// largest of either sign, BT.2020's red in BT.709, translucent, α 0 over color, NaN and ±∞
/// in color and α, tiny α (a subnormal and FP16's smallest normal: signals far past 1 once
/// unpremultiplied), signals past 65504 once unpremultiplied (J1-4), and α above 1.
const DECODE_STIMULI: [[f32; 4]; 18] = [
    [0.5, 0.25, 0.125, 1.0],
    [-0.5, 0.25, -2.0, 1.0],
    [1.5, 3.0, 5.875, 1.0],
    [125.0, 62.5, 2.5, 1.0],
    [65504.0, -65504.0, 0.5, 1.0],
    [425.0 / 256.0, -255.0 / 2048.0, -75.0 / 4096.0, 1.0],
    [0.5, -0.25, 1.75, 0.5],
    [4.0, 0.125, -8.0, 0.25],
    [0.75, 0.75, 0.75, 0.0],
    [f32::NAN, 0.5, 0.25, 1.0],
    [0.5, f32::INFINITY, 0.25, 0.5],
    [0.5, 0.25, f32::NEG_INFINITY, 1.0],
    [0.5, 0.25, 0.125, f32::NAN],
    [0.5, 0.25, 0.125, f32::INFINITY],
    [
        1.0 / 1048576.0,
        1.0 / 2097152.0,
        1.0 / 4194304.0,
        1.0 / 16777216.0,
    ],
    [0.25, 0.125, 0.0625, 1.0 / 16384.0],
    [60000.0, 20000.0, 40000.0, 0.5],
    [0.5, 0.25, 0.125, 2.0],
];

/// The decodes of the decode L3: untagged (drawn as it is), windows_scrgb, ext_linear on
/// BT.2020 with optical α, gamma22 on sRGB (not the identity for half floats: J1-4's
/// signals), gamma22 on display_p3 with straight α, and PQ on BT.2020.
fn half_float_decodes() -> Vec<(&'static str, SurfaceDecode)> {
    let electrical = AlphaMode::PremultipliedElectrical;
    vec![
        ("untagged", half_float_decode(None, electrical)),
        (
            "windows_scrgb",
            half_float_decode(Some(ImageDescription::windows_scrgb()), electrical),
        ),
        (
            "ext_linear on bt2020, optical α",
            half_float_decode(
                Some(named(Tf::ExtLinear, NamedPrimaries::Bt2020)),
                AlphaMode::PremultipliedOptical,
            ),
        ),
        (
            "gamma22 on srgb",
            half_float_decode(Some(named(Tf::Gamma22, NamedPrimaries::Srgb)), electrical),
        ),
        (
            "gamma22 on display_p3, straight α",
            half_float_decode(
                Some(named(Tf::Gamma22, NamedPrimaries::DisplayP3)),
                AlphaMode::Straight,
            ),
        ),
        (
            "st2084_pq on bt2020",
            half_float_decode(
                Some(named(Tf::St2084Pq, NamedPrimaries::Bt2020)),
                electrical,
            ),
        ),
    ]
}

/// One row of the decode L3: a decode, its window's adaptation (if any) and whether it goes
/// through the window's layer.
struct DecodeRow {
    name: String,
    decode: SurfaceDecode,
    adapt: Option<OutputAdapt>,
    layer: Option<usize>,
}

/// J1-2 / J3-3 / J1-4 (CP-M5b-3) and CP-M5b-1 (e)'s range of values: a client's half
/// floats ([`DECODE_STIMULI`]) decoded by each of [`half_float_decodes`] (untagged as it
/// is), unadapted and adapted as each target adapts the window, drawn 1:1 over gray directly
/// and from the window's layer (the decode into the layer, the adaptation where the layer is
/// drawn: W1's layer path), on an SDR and a PQ target, against koke-color: within one 8-bit
/// code, and two PQ codes or the leak of one (directly) or two (through the layer) FP16
/// stores.
#[test]
fn half_floats_outside_the_range_decode_as_the_reference_directly_and_through_a_layer() {
    let env = GpuTestEnv::new(
        "half_floats_outside_the_range_decode_as_the_reference_directly_and_through_a_layer",
    );
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let w = DECODE_STIMULI.len() as u32;
    let fp_mod = koke_gpu::testing::render_modifier(env.device(), Fourcc::ABGR16161616F);
    let buffer = client_texels(&env, Fourcc::ABGR16161616F, fp_mod, w, &DECODE_STIMULI);
    let texture = with_desc(&buffer, |d| renderer.import_texture(d)).expect("a texture");
    let decodes = half_float_decodes();
    let mut layers = Vec::new();
    for (_, decode) in &decodes {
        let layer = renderer
            .lease_offscreen(OffscreenKind::Layer, buffer_size(w as i32, 1))
            .expect("a layer");
        let dst = rect(0, 0, w as i32, 1);
        renderer
            .draw_layer(
                &layer,
                vec![DrawOp::Texture {
                    tex: texture.clone(),
                    draw: TextureDraw {
                        color: TextureColor::decoded(*decode, None),
                        ..one_to_one(w as i32, 1, dst)
                    },
                    damage: vec![dst],
                    blend: false,
                }],
            )
            .expect("the layer");
        layers.push(layer);
    }
    wait(
        &renderer
            .flush_uploads()
            .expect("a submission")
            .expect("the layers' draws"),
    );
    let mut failures = Vec::new();
    let (mut leaked, mut channels) = (0, 0);
    for (target_name, output) in targets() {
        let plan = output.encode_plan();
        let format = format_of(&output);
        let target = output.adapt_target().expect("a target");
        let mut rows = Vec::new();
        for (i, (name, decode)) in decodes.iter().enumerate() {
            let adapts = if decode.is_untagged() {
                vec![None]
            } else {
                vec![None, Some(OutputAdapt::for_window(target, [decode]))]
            };
            for adapt in adapts {
                for layer in [None, Some(i)] {
                    let how = match adapt {
                        None => "unadapted".to_string(),
                        Some(a) => format!("{:?}", a.kind()),
                    };
                    let path = if layer.is_some() { "layer" } else { "direct" };
                    rows.push(DecodeRow {
                        name: format!("{target_name}: {name}, {how}, {path}"),
                        decode: *decode,
                        adapt,
                        layer,
                    });
                }
            }
        }
        let h = rows.len() as u32;
        let mut ops = vec![gray(w, h)];
        for (y, row) in rows.iter().enumerate() {
            let dst = rect(0, y as i32, w as i32, y as i32 + 1);
            let (tex, color) = match (row.layer, row.adapt) {
                (Some(l), Some(adapt)) => (layers[l].clone(), TextureColor::adapted(adapt)),
                (Some(l), None) => (layers[l].clone(), TextureColor::BLEND_SPACE),
                (None, adapt) => (texture.clone(), TextureColor::decoded(row.decode, adapt)),
            };
            ops.push(DrawOp::Texture {
                tex,
                draw: TextureDraw {
                    color,
                    ..one_to_one(w as i32, 1, dst)
                },
                damage: vec![dst],
                blend: true,
            });
        }
        let actual = draw_gpu(&env, &second, &mut renderer, (w, h), &plan, format, ops);
        // The scene's blend-space value of each pixel, and its encode.
        let pixel_light = |x: u32, y: u32| {
            let row = &rows[y as usize];
            let texel = DECODE_STIMULI[x as usize].map(f64::from);
            let decoded = row.decode.apply(texel);
            let c = row.adapt.map_or(decoded, |a| a.apply(decoded));
            std::array::from_fn(|i| c[i] + GRAY * (1.0 - c[3]))
        };
        let pixel = |x: u32, y: u32| plan.apply(pixel_light(x, y));
        let expected = match &actual {
            Encoded::Eight(_) => Encoded::Eight(Image8::from_fn(w, h, Fourcc::ARGB8888, |x, y| {
                let [r, g, b] = pixel(x, y).map(|v| (v * 255.0).round() as u8);
                [r, g, b, 255]
            })),
            Encoded::Ten(_) => Encoded::Ten(Image10::from_fn(w, h, format, |x, y| {
                let [r, g, b] = pixel(x, y).map(|v| (v * 1023.0).round() as u16);
                [r, g, b, 3]
            })),
        };
        for (y, row) in rows.iter().enumerate() {
            let steps = if row.layer.is_some() { 2.0 } else { 1.0 };
            let (e, a) = (crop(&expected, y as u32, 1), crop(&actual, y as u32, 1));
            let result = match (&e, &a, &output) {
                (
                    Encoded::Ten(e),
                    Encoded::Ten(a),
                    OutputColor::Hdr10 {
                        reference_white, ..
                    },
                ) => {
                    // The leak of the scene's light: the extreme stimuli's BT.709 values are
                    // far past what PQ's codes show.
                    let tol = PqTolerance {
                        codes: 2,
                        steps,
                        max_leaked_fraction: 1.0,
                    };
                    let light = |x: u32, _| {
                        BlendSpace::to_display_nits(pixel_light(x, y as u32), *reference_white)
                    };
                    compare_pq_lit(e, a, tol, light)
                        .map(|m| {
                            println!(
                                "{}: {} of {} channels on the leak, at most {:.2} of its \
                                 bound",
                                row.name, m.leaked, m.channels, m.largest_share
                            );
                            leaked += m.leaked;
                            channels += m.channels;
                        })
                        .map_err(|d| format!("{}: {d:?}", row.name))
                }
                _ => within_codes(&env, &row.name, &e, &a, steps),
            };
            failures.extend(result.err());
        }
    }
    println!("PQ: {leaked} of {channels} channels on the leak");
    assert!(
        leaked as f64 <= MAX_LEAKED * channels as f64,
        "{leaked} of {channels} channels on the leak"
    );
    assert_matches(failures);
    drop((layers, texture, buffer, renderer, second));
    env.finish();
}
