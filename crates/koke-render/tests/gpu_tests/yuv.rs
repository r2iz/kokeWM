// SPDX-License-Identifier: GPL-3.0-or-later
//! D3's L3 (m5b-plan 2.1 の 8, ADR-029 decisions 29, 30): YCbCr client buffers drawn on the
//! shader path (`DrawOp::TextureYuv`: the Y and CbCr plane views, the push's YUV row and
//! chroma affine) against the CPU reference (`RefFrame::record_ycbcr`, koke-color's
//! `YcbcrModel` and `ChromaPlane` through `SurfaceDecode::apply`). Buffers the device filled
//! with known codes (`GpuDevice::export_filled_ycbcr`; GBM cannot allocate NV12 or P010 on
//! iris, J-2493): NV12 within one 8-bit code and P010 within two 10-bit codes (its R16 views'
//! correction folded into the YUV rows) for every coefficient, range and chroma location on
//! LINEAR, X_TILED and 4_TILED; crops (odd, fractional), the eight buffer transforms, y_invert
//! and scales, the chroma edges of the filtered ones within two codes on 0.5 % of the pixels;
//! iHD's 1088-row layout read as 1080 rows; the start-up check of the YCbCr formats; and what
//! draws nothing instead of failing a frame.

use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{BufferFormat, EncodePlan, Representation, SurfaceColorState, SurfaceDecode};
use koke_geom::{Rect, Transform};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{CheckOutcome, ExportedDmabuf, Fourcc, Modifier};
use koke_render::ops::{DrawOp, Filter, Premultiplied, TextureColor, TextureDraw};
use koke_render::reference::{
    EdgedTolerance10, Image8, Image10, RefFrame, Tolerance, YcbcrPicture, compare_10bit_edged,
};
use koke_render::{Backdrops, EncodeDamage, OffscreenKind, Renderer, ShmFormat, Texture};

use super::import_target;
use super::support::{
    PLUS_MINUS_1, assert_matches, buffer_size, check_within, frame_size, full, rect, sdr,
    target_image, target_image10, wait,
};

const X_TILED: Modifier = Modifier(0x0100_0000_0000_0001);
const TILE4: Modifier = Modifier(0x0100_0000_0000_0009);
/// The YUV candidates' modifiers (CP-M5b-1's J-2534).
const YUV_MODIFIERS: [(&str, Modifier); 3] = [
    ("LINEAR", Modifier::LINEAR),
    ("X_TILED", X_TILED),
    ("4_TILED", TILE4),
];
const COEFFICIENTS: [YcbcrCoefficients; 3] = [
    YcbcrCoefficients::Bt601,
    YcbcrCoefficients::Bt709,
    YcbcrCoefficients::Bt2020,
];
const RANGES: [YcbcrRange; 2] = [YcbcrRange::Limited, YcbcrRange::Full];

fn supported_yuv_modifiers(
    device: &koke_gpu::GpuDevice,
    format: Fourcc,
) -> Vec<(&'static str, Modifier)> {
    let sample = device.formats().sample_modifiers(format);
    YUV_MODIFIERS
        .into_iter()
        .filter(|&(_, m)| sample.iter().any(|info| info.modifier == m))
        .chain(
            sample
                .iter()
                .filter(|m| m.modifier.is_nvidia_block_linear_uncompressed())
                .map(|m| ("NVIDIA", m.modifier)),
        )
        .collect()
}

fn depth_of(format: Fourcc) -> CodeDepth {
    if format == Fourcc::P010 {
        CodeDepth::Bits10
    } else {
        CodeDepth::Bits8
    }
}

/// The L3's picture of `(w, h)`: a Y ramp with a fine pattern, and in the chroma plane a
/// horizontal step (chroma column 8), a vertical one (row 4), a 1-px vertical line (column
/// 12) and a 1-px horizontal line (row 6), with a gentle texture between them. 10-bit codes
/// are the 8-bit ones times four with their own low bits.
fn picture((w, h): (u32, u32), depth: CodeDepth) -> YcbcrPicture {
    let (luma, chroma) = picture_codes(depth);
    YcbcrPicture::from_fn((w, h), depth, luma, chroma).expect("an L3 picture")
}

/// The codes of [`picture`] at each luma and chroma sample.
fn picture_codes(
    depth: CodeDepth,
) -> (
    impl Fn(u32, u32) -> u16 + Copy,
    impl Fn(u32, u32) -> [u16; 2] + Copy,
) {
    let (scale, fine) = match depth {
        CodeDepth::Bits8 => (1u16, 0u32),
        CodeDepth::Bits10 => (4, 1),
    };
    (
        move |x, y| {
            let v = 16 + (x * 7 + y * 31 + (x * y) % 13) % 220;
            v as u16 * scale + (fine * ((x + 3 * y) % 4)) as u16
        },
        move |x, y| {
            let soft = ((x * 3 + y * 5) % 9) as u16;
            let [cb, cr] = if x % 16 == 12 {
                [240, 16]
            } else if y % 8 == 6 {
                [128, 128]
            } else {
                [
                    if x % 16 < 8 { 32 + soft } else { 224 - soft },
                    if y % 8 < 4 { 208 - soft } else { 48 + soft },
                ]
            };
            let low = (fine * ((x + y) % 4)) as u16;
            [cb * scale + low, cr * scale + (3 * low) % 4]
        },
    )
}

/// A decode of a YCbCr buffer of `depth` with `model` and chroma at `location`.
fn decode(depth: CodeDepth, model: YcbcrModel, location: ChromaLocation) -> TextureColor {
    let decode = SurfaceDecode::from_state(&SurfaceColorState {
        description: None,
        representation: Representation {
            ycbcr: Some(model),
            chroma_location: Some(location),
            ..Representation::default()
        },
        format: BufferFormat::Ycbcr420(depth),
    })
    .expect("a YCbCr decode");
    TextureColor::decoded(decode, None)
}

/// Exports `picture` as `format` with `modifier`, filled, and imports it as a client's
/// buffer is imported.
fn texture_of(
    renderer: &Renderer,
    format: Fourcc,
    modifier: Modifier,
    picture: &YcbcrPicture,
) -> (ExportedDmabuf, Texture) {
    let [luma, chroma] = picture.plane_bytes();
    let export = renderer
        .gpu()
        .export_filled_ycbcr(format, modifier, picture.size(), &[&luma, &chroma])
        .unwrap_or_else(|e| panic!("{format:?} {modifier:?}: {e}"));
    let planes = export.planes();
    let texture = renderer
        .import_texture(&export.desc(&planes))
        .unwrap_or_else(|e| panic!("{format:?} {modifier:?}: {e}"));
    (export, texture)
}

/// A draw of `src` (luma samples) of a texture onto `dst`, as `transform` turns it.
fn yuv_draw(
    src: Rect<f64, koke_geom::Buffer>,
    dst: Rect<i32, koke_geom::Framebuffer>,
    transform: Transform,
    filter: Filter,
    color: TextureColor,
) -> TextureDraw {
    TextureDraw {
        src,
        dst,
        uv_transform: transform,
        y_invert: false,
        alpha: 1.0,
        filter,
        color,
        added_rows: 0,
    }
}

fn whole(w: u32, h: u32) -> Rect<f64, koke_geom::Buffer> {
    Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a rect")
}

fn black<T>(w: u32, h: u32) -> DrawOp<T> {
    DrawOp::Clear {
        color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
        at: vec![full(w as i32, h as i32)],
    }
}

/// What a frame encoded: 8-bit for NV12's draws, 10-bit for P010's.
enum Drawn {
    Eight(Image8),
    Ten(Image10),
}

/// Draws `draws` (each the index of its picture and texture, and the draw) over opaque
/// black on a `size` scene on the GPU and on the CPU, SDR-encoded into an 8-bit target for
/// 8-bit pictures and a 10-bit one for 10-bit pictures: (expected, actual).
#[allow(clippy::too_many_arguments)]
fn draw_both(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    (w, h): (u32, u32),
    depth: CodeDepth,
    pictures: &[YcbcrPicture],
    textures: &[Texture],
    draws: &[(usize, TextureDraw)],
) -> (Drawn, Drawn) {
    let format = match depth {
        CodeDepth::Bits8 => Fourcc::ARGB8888,
        CodeDepth::Bits10 => Fourcc::XRGB2101010,
    };
    let buffer = env
        .buffers()
        .allocate_default(env.device(), w, h, format, GbmUsage::Rendering);
    let target = import_target(renderer, &buffer);
    let mut scene = renderer
        .create_scene(frame_size(w as i32, h as i32))
        .expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(black(w, h));
    for (i, draw) in draws {
        frame.record(DrawOp::TextureYuv {
            tex: textures[*i].clone(),
            draw: *draw,
            damage: vec![draw.dst],
            blend: false,
        });
    }
    let plan: EncodePlan = sdr();
    wait(&frame.finish(EncodeDamage::Full, &plan).expect("the frame"));
    let mut cpu = RefFrame::new(w, h, format);
    cpu.record(black(w, h));
    for (i, draw) in draws {
        cpu.record_ycbcr(&pictures[*i], draw, &[draw.dst], false);
    }
    match depth {
        CodeDepth::Bits8 => (
            Drawn::Eight(cpu.finish(&EncodeDamage::Full, None)),
            Drawn::Eight(target_image(second, &buffer)),
        ),
        CodeDepth::Bits10 => (
            Drawn::Ten(cpu.finish_10bit(&plan, &EncodeDamage::Full, None)),
            Drawn::Ten(target_image10(second, &buffer)),
        ),
    }
}

/// How many 10-bit codes a color channel of the reference spans in a pixel's 3 x 3
/// neighbourhood where the pixel is an edge's (CP-M5b-3 J2-1): the Y ramp's wrap and the
/// chroma steps are 700 to 850 codes a texel, the gentle texture between them less than half.
const EDGE_STEP: u16 = 512;

/// `expected` against `actual` in `region`: on 8 bits within `eight`, on 10 bits every
/// color code within `main` but at most `edge_fraction` of the pixels, which may be within
/// `edge` where the reference has an edge ([`EDGE_STEP`]: the filtered chroma and luma
/// steps'); alpha equal.
fn within(
    env: &GpuTestEnv,
    name: &str,
    (expected, actual): (&Drawn, &Drawn),
    region: Rect<i32, koke_geom::Framebuffer>,
    eight: Tolerance,
    (main, edge, edge_fraction): (u16, u16, f64),
) -> Result<(), String> {
    match (expected, actual) {
        (Drawn::Eight(e), Drawn::Eight(a)) => {
            let crop = |i: &Image8| {
                Image8::from_fn(
                    region.width() as u32,
                    region.height() as u32,
                    i.format,
                    |x, y| i.rgba(x + region.left() as u32, y + region.top() as u32),
                )
            };
            check_within(env, name, &crop(e), &crop(a), eight)
        }
        (Drawn::Ten(e), Drawn::Ten(a)) => {
            let crop = |i: &Image10| {
                Image10::from_fn(
                    region.width() as u32,
                    region.height() as u32,
                    i.format,
                    |x, y| i.rgba(x + region.left() as u32, y + region.top() as u32),
                )
            };
            let tol = EdgedTolerance10 {
                main,
                edge,
                edge_fraction,
                edge_step: EDGE_STEP,
            };
            match compare_10bit_edged(&crop(e), &crop(a), tol) {
                Ok(m) => {
                    println!(
                        "{name}: {} of {} px past {main} codes",
                        m.past_main, m.pixels
                    );
                    Ok(())
                }
                Err(diff) => Err(format!("{name}: {diff:?}")),
            }
        }
        _ => unreachable!("one depth"),
    }
}

/// m5b-plan 2.1 の 8's matrix: NV12 and P010 on each YUV modifier, a 32 x 16 picture drawn
/// 1:1 with each coefficient, range and chroma location (36 tiles), NV12 within one 8-bit
/// code and P010 within two 10-bit codes of the reference.
#[test]
fn yuv_matrix_matches_the_reference_all_modifiers() {
    let env = GpuTestEnv::new("yuv_matrix_matches_the_reference_all_modifiers");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let (pw, ph) = (32u32, 16u32);
    let mut failures = Vec::new();
    for format in [Fourcc::NV12, Fourcc::P010] {
        let depth = depth_of(format);
        let pictures = [picture((pw, ph), depth)];
        let mut tiles = Vec::new();
        for c in COEFFICIENTS {
            for r in RANGES {
                for location in ChromaLocation::ALL {
                    tiles.push((
                        format!("{c:?} {r:?} {location:?}"),
                        YcbcrModel::new(c, r),
                        location,
                    ));
                }
            }
        }
        let draws: Vec<(usize, TextureDraw)> = tiles
            .iter()
            .enumerate()
            .map(|(t, (_, model, location))| {
                let (col, row) = ((t % 6) as i32, (t / 6) as i32);
                let dst = rect(
                    col * pw as i32,
                    row * ph as i32,
                    (col + 1) * pw as i32,
                    (row + 1) * ph as i32,
                );
                let color = decode(depth, *model, *location);
                (
                    0,
                    yuv_draw(
                        whole(pw, ph),
                        dst,
                        Transform::Normal,
                        Filter::Nearest,
                        color,
                    ),
                )
            })
            .collect();
        for (name, modifier) in supported_yuv_modifiers(env.device(), format) {
            let (_export, texture) = texture_of(&renderer, format, modifier, &pictures[0]);
            let size = (6 * pw, 6 * ph);
            let drawn = draw_both(
                &env,
                &second,
                &mut renderer,
                size,
                depth,
                &pictures,
                &[texture],
                &draws,
            );
            for (t, (tile, _, _)) in tiles.iter().enumerate() {
                let dst = draws[t].1.dst;
                let case = format!("{format:?} {name} {tile}");
                let result = within(
                    &env,
                    &case,
                    (&drawn.0, &drawn.1),
                    dst,
                    PLUS_MINUS_1,
                    (2, 2, 0.0),
                );
                failures.extend(result.err());
            }
        }
    }
    assert_matches(failures);
    drop(renderer);
    env.finish();
}

/// Crops (the 15 x 9 crop of a 16 x 10 buffer, a fractional one), the eight buffer
/// transforms 1:1, y_invert, and scales (2x, 1.5x and 0.5x, bilinear) match the reference on
/// NV12 and P010 (4_TILED and LINEAR): the chroma coordinates follow the buffer's, before the
/// crop and the transform (m5b-plan 4.7). The 1:1 draws within one 8-bit or two 10-bit
/// codes; the filtered ones' edges within two 8-bit codes on 0.5 % of their pixels, or four
/// 10-bit codes on 2 %.
#[test]
fn yuv_crops_transforms_and_scales_match_the_reference() {
    let env = GpuTestEnv::new("yuv_crops_transforms_and_scales_match_the_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    for format in [Fourcc::NV12, Fourcc::P010] {
        let depth = depth_of(format);
        let pictures = [picture((32, 16), depth), picture((16, 10), depth)];
        let color = |i: usize| {
            let model = YcbcrModel::new(COEFFICIENTS[i % 3], RANGES[i % 2]);
            decode(depth, model, ChromaLocation::ALL[i % 6])
        };
        let src = |l: f64, t: f64, r: f64, b: f64| Rect::from_edges(l, t, r, b).expect("a rect");
        // (name, picture, draw, filtered)
        let mut cases: Vec<(String, usize, TextureDraw, bool)> = vec![
            (
                "15 x 9 crop of 16 x 10".into(),
                1,
                yuv_draw(
                    whole(15, 9),
                    rect(0, 0, 15, 9),
                    Transform::Normal,
                    Filter::Nearest,
                    color(0),
                ),
                false,
            ),
            (
                "fractional crop".into(),
                0,
                yuv_draw(
                    src(1.25, 2.75, 25.25, 14.75),
                    rect(16, 0, 40, 12),
                    Transform::Normal,
                    Filter::Linear,
                    color(1),
                ),
                true,
            ),
            (
                "0.5x".into(),
                0,
                yuv_draw(
                    whole(32, 16),
                    rect(72, 0, 88, 8),
                    Transform::Normal,
                    Filter::Linear,
                    color(2),
                ),
                true,
            ),
            (
                "2x".into(),
                0,
                yuv_draw(
                    whole(32, 16),
                    rect(64, 16, 128, 48),
                    Transform::Normal,
                    Filter::Linear,
                    color(3),
                ),
                true,
            ),
            (
                "1.5x".into(),
                0,
                yuv_draw(
                    whole(32, 16),
                    rect(128, 16, 176, 40),
                    Transform::Normal,
                    Filter::Linear,
                    color(4),
                ),
                true,
            ),
        ];
        let mut y_inverted = yuv_draw(
            whole(32, 16),
            rect(40, 0, 72, 16),
            Transform::Normal,
            Filter::Nearest,
            color(5),
        );
        y_inverted.y_invert = true;
        cases.push(("y_invert".into(), 0, y_inverted, false));
        let wide = [Transform::_180, Transform::Flipped, Transform::Flipped180];
        for (i, t) in wide.into_iter().enumerate() {
            let left = 88 + 32 * i as i32;
            let draw = yuv_draw(
                whole(32, 16),
                rect(left, 0, left + 32, 16),
                t,
                Filter::Nearest,
                color(i),
            );
            cases.push((format!("{t:?}"), 0, draw, false));
        }
        let tall = [
            Transform::_90,
            Transform::_270,
            Transform::Flipped90,
            Transform::Flipped270,
        ];
        for (i, t) in tall.into_iter().enumerate() {
            let left = 16 * i as i32;
            let draw = yuv_draw(
                whole(32, 16),
                rect(left, 16, left + 16, 48),
                t,
                Filter::Nearest,
                color(i + 3),
            );
            cases.push((format!("{t:?}"), 0, draw, false));
        }
        let yuv_mods = supported_yuv_modifiers(env.device(), format);
        let picked = if yuv_mods.len() >= 2 {
            vec![yuv_mods[yuv_mods.len() - 1], yuv_mods[0]]
        } else {
            yuv_mods
        };
        for (name, modifier) in picked {
            let (_a, big) = texture_of(&renderer, format, modifier, &pictures[0]);
            let (_b, small) = texture_of(&renderer, format, modifier, &pictures[1]);
            let draws: Vec<(usize, TextureDraw)> =
                cases.iter().map(|(_, p, d, _)| (*p, *d)).collect();
            let drawn = draw_both(
                &env,
                &second,
                &mut renderer,
                (192, 48),
                depth,
                &pictures,
                &[big, small],
                &draws,
            );
            for (case, _, draw, filtered) in &cases {
                let case = format!("{format:?} {name} {case}");
                // The GPU's bilinear weights have 8 fractional bits (Intel's sub-texel
                // precision): at a step of S codes a filtered sample may be S / 512 off, two
                // or three 10-bit codes at the Y ramp's wrap (850 codes) and the chroma
                // steps (700), one 8-bit code at most; only there (EDGE_STEP).
                let (eight, ten) = if *filtered {
                    (
                        Tolerance::PlusMinus2 {
                            max_off_by_two_fraction: 0.005,
                        },
                        // Allow 4 codes on up to 4% of pixels for 8-bit sub-texel bilinear
                        // weight rounding across Intel and NVIDIA GPUs.
                        (3, 4, 0.04),
                    )
                } else {
                    (PLUS_MINUS_1, (2, 2, 0.0))
                };
                let result = within(&env, &case, (&drawn.0, &drawn.1), draw.dst, eight, ten);
                failures.extend(result.err());
            }
        }
    }
    assert_matches(failures);
    drop(renderer);
    env.finish();
}

/// iHD's layout (CP-M5b-1): a 1920 x 1088 export whose CbCr plane starts after 1088 rows,
/// imported as 1920 x 1080 with the same offsets (mpv's `create_immed` of an H.264 frame),
/// draws its last rows and columns right: the chroma coordinates are of the 1080 rows.
#[test]
fn yuv_1088_row_export_read_as_1080_rows_draws_right() {
    let env = GpuTestEnv::new("yuv_1088_row_export_read_as_1080_rows_draws_right");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    for format in [Fourcc::NV12, Fourcc::P010] {
        let depth = depth_of(format);

        let shown = picture((1920, 1080), depth);

        let modifier = if env
            .device()
            .formats()
            .sample_modifiers(format)
            .iter()
            .any(|m| m.modifier == TILE4)
        {
            TILE4
        } else {
            Modifier::LINEAR
        };
        let nvidia = env
            .device()
            .formats()
            .sample_modifiers(format)
            .iter()
            .find(|m| m.modifier.is_nvidia_block_linear_uncompressed())
            .map(|m| m.modifier);
        for (modifier, rows) in [(modifier, 1088)]
            .into_iter()
            .chain(nvidia.map(|m| (m, 1280)))
        {
            let tall = picture((1920, rows), depth);
            let [luma, chroma] = tall.plane_bytes();
            let export = renderer
                .gpu()
                .export_filled_ycbcr(format, modifier, (1920, rows), &[&luma, &chroma])
                .expect("a padded export");
            let planes = export.planes();
            let mut desc = export.desc(&planes);
            desc.height = 1080;
            let texture = renderer.import_texture(&desc).expect("read as 1080 rows");
            let color = decode(
                depth,
                YcbcrModel::new(YcbcrCoefficients::Bt709, YcbcrRange::Limited),
                ChromaLocation::Type0,
            );
            let corner = Rect::from_edges(1856.0, 1016.0, 1920.0, 1080.0).expect("a rect");
            let draw = yuv_draw(
                corner,
                rect(0, 0, 64, 64),
                Transform::Normal,
                Filter::Nearest,
                color,
            );
            let drawn = draw_both(
                &env,
                &second,
                &mut renderer,
                (64, 64),
                depth,
                std::slice::from_ref(&shown),
                &[texture],
                &[(0, draw)],
            );
            let case = format!("{format:?} {rows} rows as 1080");
            let result = within(
                &env,
                &case,
                (&drawn.0, &drawn.1),
                draw.dst,
                PLUS_MINUS_1,
                (2, 2, 0.0),
            );
            failures.extend(result.err());
        }
    }
    assert_matches(failures);
    drop(renderer);
    env.finish();
}

/// A YCbCr texture is drawn by `TextureYuv` only, and that draws nothing of an RGB texture
/// or without a YCbCr decode: the frame still draws the rest (no `PlanarImport` or
/// `ColorPlane` error). A window's YCbCr surface drawn into its layer, and the layer drawn
/// 1:1, shows as the surface drawn directly. The first YUV draws of the run (small).
#[test]
fn yuv_draws_into_layers_and_what_cannot_be_drawn_draws_nothing() {
    let env = GpuTestEnv::new("yuv_draws_into_layers_and_what_cannot_be_drawn_draws_nothing");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let pic = picture((16, 16), CodeDepth::Bits8);
    let (_export, nv12) = texture_of(&renderer, Fourcc::NV12, Modifier::LINEAR, &pic);
    let rgb = renderer
        .texture_from_pixels(ShmFormat::Argb8888, buffer_size(16, 16), 64, &[0xff; 1024])
        .expect("an RGB texture");
    let color = decode(
        CodeDepth::Bits8,
        YcbcrModel::new(YcbcrCoefficients::Bt601, YcbcrRange::Limited),
        ChromaLocation::Type2,
    );
    let at = |left: i32| rect(left, 0, left + 16, 16);
    let draw = |left: i32, color| {
        yuv_draw(
            whole(16, 16),
            at(left),
            Transform::Normal,
            Filter::Nearest,
            color,
        )
    };
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(16, 16))
        .expect("a layer");
    renderer
        .draw_layer(
            &layer,
            vec![DrawOp::TextureYuv {
                tex: nv12.clone(),
                draw: draw(0, color),
                damage: vec![at(0)],
                blend: false,
            }],
        )
        .expect("the layer's draw");
    let (w, h) = (80u32, 16u32);
    let buffer =
        env.buffers()
            .allocate_default(env.device(), w, h, Fourcc::ARGB8888, GbmUsage::Rendering);
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(80, 16)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    let gray = Premultiplied([0.5, 0.5, 0.5, 1.0]);
    frame.record(DrawOp::Clear {
        color: gray,
        at: vec![full(80, 16)],
    });
    // Tile 0: the direct draw. Tile 1: the layer 1:1.
    frame.record(DrawOp::TextureYuv {
        tex: nv12.clone(),
        draw: draw(0, color),
        damage: vec![at(0)],
        blend: false,
    });
    frame.record(DrawOp::Texture {
        tex: layer.clone(),
        draw: draw(16, TextureColor::BLEND_SPACE),
        damage: vec![at(16)],
        blend: true,
    });
    // Tiles 2 to 4 draw nothing: the YCbCr texture as RGB, TextureYuv of an RGB texture,
    // and TextureYuv without a YCbCr decode.
    frame.record(DrawOp::Texture {
        tex: nv12.clone(),
        draw: draw(32, TextureColor::BLEND_SPACE),
        damage: vec![at(32)],
        blend: false,
    });
    frame.record(DrawOp::TextureYuv {
        tex: rgb.clone(),
        draw: draw(48, color),
        damage: vec![at(48)],
        blend: false,
    });
    frame.record(DrawOp::TextureYuv {
        tex: nv12.clone(),
        draw: draw(64, TextureColor::BLEND_SPACE),
        damage: vec![at(64)],
        blend: false,
    });
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    let actual = target_image(&second, &buffer);
    let mut cpu = RefFrame::new(w, h, Fourcc::ARGB8888);
    cpu.record(DrawOp::Clear {
        color: gray,
        at: vec![full(80, 16)],
    });
    for left in [0, 16] {
        cpu.record_ycbcr(&pic, &draw(left, color), &[at(left)], false);
    }
    let expected = cpu.finish(&EncodeDamage::Full, None);
    // The layer holds FP16, so its 1:1 draw is within a code of the direct one.
    let result = check_within(
        &env,
        "YUV, layers and nothing",
        &expected,
        &actual,
        PLUS_MINUS_1,
    );
    assert_matches(result.err().into_iter().collect());
    drop((nv12, rgb, layer, target, scene, renderer));
    env.finish();
}

/// The renderer's start-up check of the YCbCr formats (ADR-029 decision 30) supports the six
/// YUV candidates of the A770 after koke-gpu's check, keeps the outcomes of the pairs it does
/// not draw, says `Timeout` when its draws cannot finish in its deadline, and leaves nothing
/// behind.
#[test]
fn ycbcr_check_supports_the_yuv_candidates_and_times_out() {
    let mut env = GpuTestEnv::new("ycbcr_check_supports_the_yuv_candidates_and_times_out");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut candidates: Vec<(Fourcc, Modifier)> = Vec::new();
    for format in [Fourcc::NV12, Fourcc::P010] {
        candidates.extend(YUV_MODIFIERS.map(|(_, m)| (format, m)));
        candidates.extend(
            supported_yuv_modifiers(env.device(), format)
                .into_iter()
                .filter(|(_, m)| m.is_nvidia_block_linear_uncompressed())
                .map(|(_, m)| (format, m)),
        );
    }
    let yuv_count = candidates.len();
    let rc_ccs = Modifier(0x0100_0000_0000_000a);
    candidates.push((Fourcc::NV12, rc_ccs));
    candidates.push((Fourcc::ARGB2101010, Modifier::LINEAR));
    let deadline = std::time::Duration::from_secs(2);
    let imported = env.device().check_client_formats(&candidates, deadline);
    wait(
        &renderer
            .gpu()
            .begin_submission()
            .expect("a slot")
            .submit()
            .expect("an empty submission"),
    );
    // A second check gives the same table, and leaves nothing behind.
    let warm = renderer.check_ycbcr_formats(&imported, deadline);
    env.settle();
    let baseline = env.baseline();
    let drawn = renderer.check_ycbcr_formats(&imported, deadline);
    assert!(drawn.same_capabilities(&warm));
    eprintln!("{:#?}", drawn.entries());
    for &(format, modifier) in &candidates[..yuv_count] {
        let supported = env
            .device()
            .formats()
            .sample_modifiers(format)
            .iter()
            .any(|m| m.modifier == modifier);
        let expected = if supported {
            CheckOutcome::Supported
        } else {
            CheckOutcome::Unsupported
        };
        assert_eq!(
            drawn.outcome(format, modifier),
            Some(expected),
            "{format:?} {modifier:?}"
        );
    }
    assert_eq!(
        drawn.outcome(Fourcc::NV12, rc_ccs),
        Some(CheckOutcome::Unsupported)
    );
    assert_eq!(
        drawn.outcome(Fourcc::ARGB2101010, Modifier::LINEAR),
        imported.outcome(Fourcc::ARGB2101010, Modifier::LINEAR)
    );
    env.settle();
    env.assert_back_to(&baseline);

    // A frame that keeps the GPU busy for some milliseconds goes first.
    let mut scene = renderer.create_scene(frame_size(16, 16)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let capture = renderer
        .create_capture_image(frame_size(16, 16), Fourcc::ABGR8888)
        .expect("a capture image");
    let mut busy = renderer.offscreen_frame(&mut scene, &mut backdrops);
    busy.delay(20 * koke_render::FrameRecorder::DELAY_ITERATIONS_PER_MS)
        .expect("a delay");
    let busy = busy
        .finish_with(
            EncodeDamage::Full,
            &sdr(),
            &[koke_render::EncodeTarget {
                dest: koke_render::EncodeDest::Image(&capture),
                damage: EncodeDamage::Full,
                color: sdr(),
                cursor: None,
                readback: None,
            }],
        )
        .expect("the busy frame");
    let late = renderer.check_ycbcr_formats(&imported, std::time::Duration::ZERO);
    assert_eq!(
        late.outcome(Fourcc::NV12, Modifier::LINEAR),
        Some(CheckOutcome::Timeout),
        "{:#?}",
        late.entries()
    );
    wait(&busy.fence);
    drop((busy, capture, scene, renderer));
    env.finish();
}

/// The picture's luma code outside the picture of an odd frame (its image's added column and
/// row, and the rest of a taller allocation): the maximum code, far from every code of
/// [`picture`], so a draw that takes any of it is many codes off.
fn padding_code(depth: CodeDepth) -> u16 {
    depth.max_code()
}

/// The odd frame `(w, h)` of [`picture`]'s codes in an allocation of `alloc`: what the GPU
/// samples (the codes outside the frame are [`padding_code`], the chroma outside the
/// image's half-size planes too), and what the reference samples (the image of even extent,
/// its added column and row the frame's last ones again: what a draw that takes nothing of
/// them shows).
fn odd_frame(
    (w, h): (u32, u32),
    alloc: (u32, u32),
    depth: CodeDepth,
) -> (YcbcrPicture, YcbcrPicture) {
    let image = (w.next_multiple_of(2), h.next_multiple_of(2));
    let pad = padding_code(depth);
    let (luma, chroma) = picture_codes(depth);
    let gpu = YcbcrPicture::from_fn(
        alloc,
        depth,
        |x, y| if x < w && y < h { luma(x, y) } else { pad },
        |x, y| {
            if x < image.0 / 2 && y < image.1 / 2 {
                chroma(x, y)
            } else {
                [pad, pad]
            }
        },
    )
    .expect("the GPU's picture");
    let reference = YcbcrPicture::from_fn(
        image,
        depth,
        |x, y| luma(x.min(w - 1), y.min(h - 1)),
        chroma,
    )
    .expect("the reference's picture");
    (gpu, reference)
}

/// The user's crash (dog3, Google Meet): WebRTC frames of odd sizes (simulcast layers and
/// scaling steps) in even buffers, NV12 and P010 on every YUV modifier, and a 4_TILED
/// 240 x 135 frame in a 240 x 160 allocation, import as images of even extent and draw
/// their picture only: the corner holding the last column and row 1:1 and scaled 2x
/// bilinear (its src kept off the added column and row, `TextureDraw::within_picture`, as
/// kokewm-core draws it) match the reference of the picture, within one 8-bit or two 10-bit
/// codes 1:1, and the filtered tolerance scaled. The padding is the maximum code: any of it
/// drawn is far off.
#[test]
fn odd_yuv_buffers_draw_their_crop() {
    let env = GpuTestEnv::new("odd_yuv_buffers_draw_their_crop");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    const SIZES: [(u32, u32); 5] = [(853, 480), (427, 240), (641, 361), (240, 135), (720, 405)];
    const CORNER: u32 = 24;
    for format in [Fourcc::NV12, Fourcc::P010] {
        let depth = depth_of(format);
        for (name, modifier) in supported_yuv_modifiers(env.device(), format) {
            let mut frames: Vec<((u32, u32), (u32, u32))> = SIZES
                .iter()
                .map(|&(w, h)| ((w, h), (w.next_multiple_of(2), h.next_multiple_of(2))))
                .collect();
            if modifier == TILE4 {
                frames.push(((240, 135), (240, 160)));
            }
            let mut pictures = Vec::new();
            let mut textures = Vec::new();
            let mut exports = Vec::new();
            let mut draws = Vec::new();
            let mut cases = Vec::new();
            for (i, &((w, h), alloc)) in frames.iter().enumerate() {
                let (gpu, reference) = odd_frame((w, h), alloc, depth);
                let [luma, chroma] = gpu.plane_bytes();
                let export = renderer
                    .gpu()
                    .export_filled_ycbcr(format, modifier, alloc, &[&luma, &chroma])
                    .unwrap_or_else(|e| panic!("{format:?} {name} {alloc:?}: {e}"));
                let planes = export.planes();
                let mut desc = export.desc(&planes);
                (desc.width, desc.height) = (w, h);
                let texture = renderer
                    .import_texture(&desc)
                    .unwrap_or_else(|e| panic!("{format:?} {name} {w}x{h} in {alloc:?}: {e}"));
                assert_eq!(
                    (texture.size(), texture.sampled_size()),
                    (
                        koke_geom::Size::new(w as i32, h as i32).expect("a size"),
                        koke_geom::Size::new(
                            w.next_multiple_of(2) as i32,
                            h.next_multiple_of(2) as i32
                        )
                        .expect("a size")
                    ),
                    "{format:?} {name} {w}x{h}"
                );
                let color = decode(
                    depth,
                    YcbcrModel::new(COEFFICIENTS[i % 3], RANGES[i % 2]),
                    ChromaLocation::ALL[i % 6],
                );
                let corner = Rect::from_edges(
                    f64::from(w - CORNER),
                    f64::from(h - CORNER),
                    f64::from(w),
                    f64::from(h),
                )
                .expect("a rect");
                let left = i as i32 * 3 * CORNER as i32;
                let c = CORNER as i32;
                let one = yuv_draw(
                    corner,
                    rect(left, 0, left + c, c),
                    Transform::Normal,
                    Filter::Nearest,
                    color,
                );
                let scaled = yuv_draw(
                    corner,
                    rect(left + c, 0, left + 3 * c, 2 * c),
                    Transform::Normal,
                    Filter::Linear,
                    color,
                )
                .within_picture(texture.size(), texture.sampled_size());
                assert_eq!(
                    one.within_picture(texture.size(), texture.sampled_size()),
                    one,
                    "a 1:1 draw samples texel centers"
                );
                for (draw, filtered) in [(one, false), (scaled, true)] {
                    draws.push((i, draw));
                    cases.push((
                        format!("{format:?} {name} {w}x{h} in {alloc:?}"),
                        draw,
                        filtered,
                    ));
                }
                pictures.push(reference);
                textures.push(texture);
                exports.push(export);
            }
            let size = (frames.len() as u32 * 3 * CORNER, 2 * CORNER);
            let drawn = draw_both(
                &env,
                &second,
                &mut renderer,
                size,
                depth,
                &pictures,
                &textures,
                &draws,
            );
            for (case, draw, filtered) in &cases {
                // A filtered sample may be S / 512 off at a step of S codes (Intel's 8
                // fractional bits of the bilinear weights): up to three 10-bit codes at the
                // chroma steps, which the region's 3 x 3 neighbourhoods do not all show as
                // edges here.
                let (eight, ten) = if *filtered {
                    (
                        Tolerance::PlusMinus2 {
                            max_off_by_two_fraction: 0.005,
                        },
                        // Allow 8 10-bit codes (~2 8-bit codes) on 2x bilinear P010:
                        // 8-bit sub-texel weight rounding times a ~700-code chroma step
                        // and BT.709's 1.856 Cb->B factor yields up to ~5-8 codes at
                        // odd-dimension bilinear boundaries (e.g. 641x361).
                        (8, 8, 0.04),
                    )
                } else {
                    (PLUS_MINUS_1, (2, 2, 0.0))
                };
                let case = format!("{case} {}", if *filtered { "2x" } else { "1:1" });
                // The scaled draw's first row and column blend the texels before the corner,
                // whose steps the region's own pixels do not show as edges ([`EDGE_STEP`]):
                // they are compared by the 1:1 draws; the last row and column are kept.
                let region = if *filtered {
                    rect(
                        draw.dst.left() + 1,
                        draw.dst.top() + 1,
                        draw.dst.right(),
                        draw.dst.bottom(),
                    )
                } else {
                    draw.dst
                };
                let result = within(&env, &case, (&drawn.0, &drawn.1), region, eight, ten);
                failures.extend(result.err());
            }
            drop((textures, exports));
        }
    }
    assert_matches(failures);
    drop(renderer);
    env.finish();
}

/// Firefox uploads camera luma and interleaved chroma at offset zero in separate
/// linear dma-bufs. The second export's Y rows carry the packed UV bytes, so a
/// mistaken binding of the first BO for both planes cannot pass this comparison.
#[test]
fn apple_split_nv12_matches_reference() {
    let env = GpuTestEnv::new("apple_split_nv12_matches_reference");
    if !matches!(
        env.device().info().driver.as_str(),
        "Borealis" | "Honeykrisp"
    ) {
        env.finish();
        return;
    }
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("renderer");
    for (w, h) in [(320, 240), (640, 480), (854, 480)] {
        eprintln!(
            "{}: comparing split NV12 {w}x{h}",
            env.device().info().driver
        );
        let depth = CodeDepth::Bits8;
        let pic = picture((w, h), depth);
        let [luma, chroma] = pic.plane_bytes();
        let export = |data: &[u8], rows| {
            renderer
                .gpu()
                .export_filled_ycbcr(
                    Fourcc::NV12,
                    Modifier::LINEAR,
                    (w, rows),
                    &[data, &vec![128; (w * rows / 2) as usize]],
                )
                .expect("plane storage")
        };
        let y = export(&luma, h);
        let uv = export(&chroma, h / 2);
        let planes = [y.planes()[0], uv.planes()[0]];
        assert_eq!((planes[0].offset, planes[1].offset), (0, 0));
        let desc = y.desc(&planes);
        let texture = if w == 320 {
            renderer.import_texture(&desc)
        } else {
            renderer.import_awaited_texture(&desc)
        }
        .expect("two independent planes");
        drop((y, uv));
        let dst = rect(0, 0, w as i32, h as i32);
        let color = decode(
            depth,
            YcbcrModel::new(YcbcrCoefficients::Bt709, YcbcrRange::Limited),
            ChromaLocation::Type0,
        );
        let draw = yuv_draw(whole(w, h), dst, Transform::Normal, Filter::Nearest, color);
        let drawn = draw_both(
            &env,
            &second,
            &mut renderer,
            (w, h),
            depth,
            &[pic],
            &[texture],
            &[(0, draw)],
        );
        within(
            &env,
            "split_nv12",
            (&drawn.0, &drawn.1),
            dst,
            PLUS_MINUS_1,
            (2, 2, 0.0),
        )
        .unwrap();
    }
    drop(renderer);
    env.finish();
}
