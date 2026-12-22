// SPDX-License-Identifier: GPL-3.0-or-later
//! A cursor surface in its color through the cursor tile (CP-M5b-4 K3-2's L3; J-3038: a
//! color-managed cursor is composited, its piece drawn into the tile by the scene's own
//! operations): a PQ cursor (decoded and adapted as the output adapts its root), a straight-α
//! one, and NV12 and P010 ones (`DrawOp::TextureYuv` with their YCbCr decode), over a
//! background, on an SDR and an HDR10 target, against the CPU reference of the same cursor
//! drawn into the scene (koke-color's decode and adaptation, koke-render's YCbCr reference):
//! within the plan's codes (±1 on 8 bits, ±2 or the FP16 scene's leak on 10-bit PQ).

use koke_color::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{
    AlphaMode, BufferFormat, ImageDescription, NamedPrimaries, OutputAdapt, ParametricParams,
    PrimariesParam, Representation, SurfaceColorState, SurfaceDecode, Tf,
};
use koke_geom::{Framebuffer, Rect};
use koke_gpu::testing::{GbmUsage, GpuTestEnv};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{DrawOp, Premultiplied, TextureColor, TextureDraw};
use koke_render::reference::{Image8, RefFrame, RefTexture, YcbcrPicture};
use koke_render::{Backdrops, EncodeDamage, Renderer, ShmFormat, Texture};

use super::color::{Encoded, format_of, targets, within_codes};
use super::support::{buffer_size, one_to_one, target_image, target_image10};
use super::{assert_matches, frame_size, import_target, rect, wait};

const W: i32 = 64;
const H: i32 = 48;
/// The cursor's edge.
const C: i32 = 16;
/// Where the cursor's top-left corner is: over the gray solid's edge.
const AT: (i32, i32) = (24, 16);

/// The background: opaque black, and a gray solid over its left half.
fn background<T>() -> Vec<DrawOp<T>> {
    vec![
        DrawOp::Clear {
            color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
            at: vec![rect(0, 0, W, H)],
        },
        DrawOp::Solid {
            dst: rect(0, 0, 32, H),
            damage: vec![rect(0, 0, 32, H)],
            color: Premultiplied([0.5, 0.5, 0.5, 1.0]),
        },
    ]
}

/// The cursor's region.
fn region() -> Rect<i32, Framebuffer> {
    rect(AT.0, AT.1, AT.0 + C, AT.1 + C)
}

/// A `C`x`C` RGB cursor: an opaque ramp of colors inside, a black outline, and a translucent
/// right column and bottom row. Its color channels are premultiplied by α if `premultiplied`,
/// else straight.
fn rgb_cursor(premultiplied: bool) -> Image8 {
    let edge = C as u32;
    Image8::from_fn(edge, edge, Fourcc::ARGB8888, |x, y| {
        let last = edge - 1;
        let (rgb, a) = if x == last || y == last {
            ([220, 120, 40], 96)
        } else if x == 0 || y == 0 {
            ([0, 0, 0], 255)
        } else {
            (
                [(x * 16) as u8, 255 - (y * 12) as u8, ((x + y) * 7) as u8],
                255,
            )
        };
        let c = |v: u8| {
            if premultiplied {
                (u16::from(v) * a / 255) as u8
            } else {
                v
            }
        };
        [c(rgb[0]), c(rgb[1]), c(rgb[2]), a as u8]
    })
}

/// A `C`x`C` YCbCr cursor of `depth`: a gentle luma ramp, one chroma (no edge for the
/// filters to differ on).
fn ycbcr_cursor(depth: CodeDepth) -> YcbcrPicture {
    let scale = match depth {
        CodeDepth::Bits8 => 1u16,
        CodeDepth::Bits10 => 4,
    };
    YcbcrPicture::from_fn(
        (C as u32, C as u32),
        depth,
        move |x, y| (60 + (x + y) as u16 * 4) * scale,
        move |_, _| [100 * scale, 170 * scale],
    )
    .expect("a picture")
}

fn rgb_decode(tf: Tf, primaries: NamedPrimaries, alpha: AlphaMode) -> SurfaceDecode {
    let description = ImageDescription::parametric(ParametricParams {
        tf: Some(tf),
        primaries: Some(PrimariesParam::Named(primaries)),
        ..Default::default()
    })
    .expect("a description");
    SurfaceDecode::from_state(&SurfaceColorState {
        description: Some(description),
        representation: Representation {
            alpha,
            ..Default::default()
        },
        format: BufferFormat::Unorm8Rgb,
    })
    .expect("a decode")
}

fn ycbcr_decode(depth: CodeDepth) -> SurfaceDecode {
    SurfaceDecode::from_state(&SurfaceColorState {
        description: None,
        representation: Representation {
            ycbcr: Some(YcbcrModel::new(
                YcbcrCoefficients::Bt709,
                YcbcrRange::Limited,
            )),
            chroma_location: Some(ChromaLocation::Type0),
            ..Representation::default()
        },
        format: BufferFormat::Ycbcr420(depth),
    })
    .expect("a YCbCr decode")
}

/// A cursor's image: an RGB one (the GPU's texture and the reference's), or a YCbCr one.
enum Image {
    Rgb(Texture, RefTexture),
    Ycbcr(Texture, YcbcrPicture),
}

/// The draw of the cursor 1:1 over [`region`] in `color`.
fn draw(color: TextureColor) -> TextureDraw {
    TextureDraw {
        color,
        ..one_to_one(C, C, region())
    }
}

/// The frame with the cursor drawn in `color` on the GPU (through the cursor tile) and on
/// the CPU (into the scene), encoded with `output`'s plan.
fn drawn(
    env: &GpuTestEnv,
    second: &koke_gpu::testing::SecondDevice,
    renderer: &mut Renderer,
    output: &koke_color::OutputColor,
    image: &Image,
    color: TextureColor,
) -> (Encoded, Encoded) {
    let plan = output.encode_plan();
    let format = format_of(output);
    let buffer = env.buffers().allocate_default(
        env.device(),
        W as u32,
        H as u32,
        format,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in background() {
        frame.record(op);
    }
    let op = match image {
        Image::Rgb(texture, _) => DrawOp::Texture {
            tex: texture.clone(),
            draw: draw(color),
            damage: vec![region()],
            blend: true,
        },
        Image::Ycbcr(texture, _) => DrawOp::TextureYuv {
            tex: texture.clone(),
            draw: draw(color),
            damage: vec![region()],
            blend: true,
        },
    };
    frame.draw_cursor(region(), vec![op]);
    wait(&frame.finish(EncodeDamage::Full, &plan).expect("the frame"));
    let actual = if format == Fourcc::ARGB8888 {
        Encoded::Eight(target_image(second, &buffer))
    } else {
        Encoded::Ten(target_image10(second, &buffer))
    };
    let mut cpu = RefFrame::new(W as u32, H as u32, format);
    for op in background() {
        cpu.record(op);
    }
    match image {
        Image::Rgb(_, reference) => cpu.record(DrawOp::Texture {
            tex: reference.clone(),
            draw: draw(color),
            damage: vec![region()],
            blend: true,
        }),
        Image::Ycbcr(_, picture) => cpu.record_ycbcr(picture, &draw(color), &[region()], true),
    }
    let expected = if format == Fourcc::ARGB8888 {
        Encoded::Eight(cpu.finish(&EncodeDamage::Full, None))
    } else {
        Encoded::Ten(cpu.finish_10bit(&plan, &EncodeDamage::Full, None))
    };
    (expected, actual)
}

/// K3-2's L3: each cursor, in its decode and adapted as each target adapts a root of it,
/// through the cursor tile on the GPU, within the plan's codes of the CPU reference on the
/// SDR and the HDR10 target.
#[test]
fn a_cursor_in_its_color_matches_the_reference_on_sdr_and_hdr() {
    let env = GpuTestEnv::new("a_cursor_in_its_color_matches_the_reference_on_sdr_and_hdr");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let upload = |renderer: &mut Renderer, image: &Image8| {
        renderer
            .texture_from_pixels(
                ShmFormat::Argb8888,
                buffer_size(C, C),
                image.stride,
                &image.bytes,
            )
            .expect("a texture")
    };
    let yuv = |renderer: &Renderer, format: Fourcc, picture: &YcbcrPicture| {
        let [luma, chroma] = picture.plane_bytes();
        let export = renderer
            .gpu()
            .export_filled_ycbcr(format, Modifier::LINEAR, picture.size(), &[&luma, &chroma])
            .unwrap_or_else(|e| panic!("{format:?}: {e}"));
        let planes = export.planes();
        let texture = renderer
            .import_texture(&export.desc(&planes))
            .unwrap_or_else(|e| panic!("{format:?}: {e}"));
        drop(planes);
        (export, texture)
    };
    let premultiplied = rgb_cursor(true);
    let straight = rgb_cursor(false);
    let nv12 = ycbcr_cursor(CodeDepth::Bits8);
    let p010 = ycbcr_cursor(CodeDepth::Bits10);
    let (nv12_export, nv12_texture) = yuv(&renderer, Fourcc::NV12, &nv12);
    let (p010_export, p010_texture) = yuv(&renderer, Fourcc::P010, &p010);
    let cursors = [
        (
            "PQ on BT.2020",
            Image::Rgb(
                upload(&mut renderer, &premultiplied),
                RefTexture {
                    image: premultiplied.clone(),
                },
            ),
            rgb_decode(
                Tf::St2084Pq,
                NamedPrimaries::Bt2020,
                AlphaMode::PremultipliedElectrical,
            ),
        ),
        (
            "gamma22 on Display P3, straight α",
            Image::Rgb(
                upload(&mut renderer, &straight),
                RefTexture {
                    image: straight.clone(),
                },
            ),
            rgb_decode(Tf::Gamma22, NamedPrimaries::DisplayP3, AlphaMode::Straight),
        ),
        (
            "NV12",
            Image::Ycbcr(nv12_texture, nv12.clone()),
            ycbcr_decode(CodeDepth::Bits8),
        ),
        (
            "P010",
            Image::Ycbcr(p010_texture, p010.clone()),
            ycbcr_decode(CodeDepth::Bits10),
        ),
    ];
    let mut failures = Vec::new();
    for (target_name, output) in targets() {
        let adapt_target = output.adapt_target().expect("a target");
        for (name, image, decode) in &cursors {
            let adapt = OutputAdapt::for_window(adapt_target, [decode]);
            let adapt = (adapt.kind() != koke_color::AdaptKind::None).then_some(adapt);
            let color = TextureColor::decoded(*decode, adapt);
            let (expected, actual) = drawn(&env, &second, &mut renderer, &output, image, color);
            let name = format!("{target_name}: {name}");
            failures.extend(within_codes(&env, &name, &expected, &actual, 1.0).err());
        }
    }
    assert_matches(failures);
    drop((cursors, nv12_export, p010_export, renderer, second));
    env.finish();
}
