// SPDX-License-Identifier: GPL-3.0-or-later
//! The conditions of the single pass, one by one; what it leaves stale in the scene; and both
//! together against a model of an output whose targets have ages.

use koke_color::{DisplayLuminance, EncodePlan, Nits, OutputColor};
use koke_geom::{Buffer, Framebuffer, Homography, Point, Rect, Size, Transform};
use koke_gpu::{Filter as GpuFilter, Load};
use proptest::prelude::*;

use super::{StaleRead, TwoPasses, single_pass};
use crate::backdrop::Backdrops;
use crate::frame::EncodeDamage;
use crate::ops::{
    BackdropEffect, BlurFilter, CornerRadii, DrawOp, Filter, Premultiplied, RoundedRect, ScanoutOp,
    SdfShape, TextureColor, TextureDraw,
};
use crate::plan::{
    Correction, DisplayList, Draw, DrawPass, EncodePush, EncodeSpec, FramePlan, Pass, PipelineKind,
    Push, Source, TileRead, f16_bits, f16_value, plan,
};
use crate::post::Warp;
use crate::scene::{EncodeFormat, Region};

/// A texture of 8-bit codes, and one of other values (10 bits, FP16, YCbCr).
const CODES: u32 = 1;
const NOT_CODES: u32 = 100;

const GREY: Premultiplied = Premultiplied([51.0 / 255.0, 102.0 / 255.0, 1.0, 1.0]);

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
    Rect::from_edges(l, t, r, b).unwrap()
}

fn src(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Buffer> {
    Rect::from_edges(l, t, r, b).unwrap()
}

fn scene() -> Size<i32, Framebuffer> {
    Size::new(200, 100).unwrap()
}

fn full() -> Rect<i32, Framebuffer> {
    Rect::from_size(scene())
}

fn tex_size(_: &u32) -> Size<i32, Buffer> {
    Size::new(300, 200).unwrap()
}

fn codes(tex: &u32) -> Option<Size<i32, Buffer>> {
    (*tex < NOT_CODES).then(|| tex_size(tex))
}

/// The texture's top-left part drawn 1:1 over `dst`.
fn one_to_one(dst: Rect<i32, Framebuffer>) -> TextureDraw {
    TextureDraw {
        src: src(0.0, 0.0, f64::from(dst.width()), f64::from(dst.height())),
        dst,
        uv_transform: Transform::Normal,
        y_invert: false,
        added_rows: 0,
        alpha: 1.0,
        filter: Filter::Linear,
        color: TextureColor::BLEND_SPACE,
    }
}

fn texture(draw: TextureDraw, damage: &[Rect<i32, Framebuffer>]) -> DrawOp<u32> {
    DrawOp::Texture {
        tex: CODES,
        draw,
        damage: damage.to_vec(),
        blend: false,
    }
}

fn solid(dst: Rect<i32, Framebuffer>, color: Premultiplied) -> DrawOp<u32> {
    DrawOp::Solid {
        dst,
        damage: vec![dst],
        color,
    }
}

fn hdr10() -> EncodePlan {
    let nits = |v| Nits::new(v).unwrap();
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    }
    .encode_plan()
}

/// A frame of one output, as the recorder gives it to the planner.
struct Frame {
    list: DisplayList<u32>,
    color: EncodePlan,
    format: EncodeFormat,
    opaque: bool,
    damage: EncodeDamage,
    warp: Option<Warp>,
    /// Which cursor its encode shows.
    cursor: TileRead,
    /// Whether the frame has a target of its own (no offscreen scene's).
    scanout: bool,
    /// Whether a capture of the whole output rides on it.
    captured: bool,
}

impl Frame {
    /// A frame that may go in a single pass: `ops` on the whole of an SDR XRGB8888 target.
    fn of(ops: Vec<DrawOp<u32>>) -> Self {
        Self {
            list: DisplayList {
                ops,
                single_pass: true,
                ..DisplayList::default()
            },
            color: OutputColor::Sdr.encode_plan(),
            format: EncodeFormat::Bgra8,
            opaque: true,
            damage: EncodeDamage::Full,
            warp: None,
            cursor: TileRead::Frame,
            scanout: true,
            captured: false,
        }
    }

    /// A frame of the whole scene drawn from one texture.
    fn whole() -> Self {
        Self::of(vec![texture(one_to_one(full()), &[full()])])
    }

    fn specs(&self) -> Vec<EncodeSpec<'_>> {
        let own = EncodeSpec {
            damage: &self.damage,
            color: &self.color,
            format: self.format,
            opaque: self.opaque,
            cursor: self.cursor,
            warp: self.warp,
            scanout: self.scanout,
        };
        let capture = EncodeSpec {
            damage: &EncodeDamage::Full,
            color: &self.color,
            cursor: TileRead::None,
            scanout: false,
            ..own
        };
        std::iter::once(own)
            .chain(self.captured.then_some(capture))
            .collect()
    }

    fn single(&self) -> Result<FramePlan, TwoPasses> {
        single_pass(&self.list, scene(), &self.specs(), codes)
    }

    fn two_passes(&self) -> FramePlan {
        plan(&self.list, scene(), &self.specs(), |_| None, tex_size).unwrap()
    }

    /// Its only pass, on its target.
    fn direct(&self) -> DrawPass {
        match &self.single().unwrap().passes[..] {
            [Pass::Direct { target: 0, pass }] => pass.clone(),
            other => panic!("one pass on the target: {other:?}"),
        }
    }
}

/// The draw of texel `(x − origin.x, y − origin.y)` of operation `op`'s texture at each pixel.
fn texel_draw(op: usize, scissor: Rect<i32, Framebuffer>, origin: [i32; 2], opaque: f32) -> Draw {
    Draw {
        pipeline: PipelineKind::Encode,
        scissor,
        push: Push::EncodeTile {
            color: EncodePush::Sdr {
                max_code: 0,
                opaque,
            },
            origin,
        },
        source: Some(Source::OpTexture {
            op,
            filter: GpuFilter::Nearest,
        }),
        second: None,
    }
}

/// A texture over the whole output is written to the target by the encode's own shader, which
/// reads the texel of each pixel as it would read the scene's, in one pass that discards the
/// target; an X format gets alpha 1, an A format the texture's.
#[test]
fn a_frame_of_8_bit_texels_goes_to_its_target_in_one_pass() {
    for (format, opaque) in [
        (EncodeFormat::Bgra8, true),
        (EncodeFormat::Bgra8, false),
        (EncodeFormat::Rgba8, true),
        (EncodeFormat::Rgba8, false),
    ] {
        let frame = Frame {
            format,
            opaque,
            ..Frame::whole()
        };
        assert_eq!(
            frame.direct(),
            DrawPass {
                load: Load::Discard,
                area: full(),
                draws: vec![texel_draw(
                    0,
                    full(),
                    [0, 0],
                    if opaque { 1.0 } else { 0.0 }
                )],
            }
        );
    }
}

/// A partial frame keeps the rest of the target and draws only its damage.
#[test]
fn a_partial_frame_preserves_the_target_around_its_damage() {
    let damage = [rect(10, 10, 30, 20), rect(100, 40, 150, 90)];
    let frame = Frame {
        damage: EncodeDamage::Partial(damage.to_vec()),
        ..Frame::of(vec![texture(one_to_one(full()), &damage)])
    };
    assert_eq!(
        frame.direct(),
        DrawPass {
            load: Load::Preserve,
            area: rect(10, 10, 150, 90),
            draws: damage.map(|d| texel_draw(0, d, [0, 0], 1.0)).to_vec(),
        }
    );
}

/// A window that shows a part of its buffer somewhere on the output, over the background:
/// each pixel still reads one texel, and the later operation is drawn over the earlier.
#[test]
fn a_cropped_window_reads_its_texels_at_its_place() {
    let window = rect(50, 20, 90, 60);
    let draw = TextureDraw {
        src: src(7.0, 3.0, 47.0, 43.0),
        filter: Filter::Nearest,
        ..one_to_one(window)
    };
    let pass = Frame::of(vec![
        texture(one_to_one(full()), &[full()]),
        texture(draw, &[full()]),
    ])
    .direct();
    assert_eq!(
        pass.draws,
        [
            texel_draw(0, full(), [0, 0], 1.0),
            texel_draw(1, window, [43, 17], 1.0),
        ]
    );
}

/// A clear and an opaque solid of an 8-bit color are drawn by the target's shape pipeline, as
/// a rectangle past the whole target: every pixel lies a pixel or more inside it, so its
/// coverage is 1 and nothing of the target shows through.
#[test]
fn a_clear_and_an_opaque_solid_fill_the_target() {
    let bar = rect(0, 90, 200, 100);
    let frame = Frame::of(vec![
        DrawOp::Clear {
            color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
            at: vec![rect(0, 0, 200, 90)],
        },
        solid(bar, GREY),
    ]);
    let pass = frame.direct();
    assert_eq!(pass.area, full());
    let scissors: Vec<_> = pass.draws.iter().map(|d| d.scissor).collect();
    assert_eq!(scissors, [rect(0, 0, 200, 90), bar]);
    for (draw, color) in pass.draws.iter().zip([[0.0, 0.0, 0.0, 1.0], GREY.0]) {
        assert_eq!((draw.pipeline, draw.source), (PipelineKind::Sdf, None));
        let Push::Sdf(push) = draw.push else {
            panic!("a shape: {draw:?}");
        };
        assert_eq!((push.color, push.radii), (color, [0.0; 4]));
        let [l, t, r, b] = push.rect;
        assert!(
            l <= -1.0 && t <= -1.0 && r >= 201.0 && b >= 101.0,
            "{push:?}"
        );
        let [l, t, r, b] = push.quad.drawn;
        assert!(l <= 0.0 && t <= 0.0 && r >= 200.0 && b >= 100.0, "{push:?}");
    }
}

/// An operation without damage in the scene draws nothing, whatever it is (Smithay clears
/// nothing under an opaque window; a frame without damage of a window still records it): it
/// does not keep the frame's two passes.
#[test]
fn an_operation_that_draws_nothing_does_not_count() {
    let glassy = DrawOp::Sdf {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: rect(0, 0, 9, 9).to_f64(),
                radii: CornerRadii::SQUARE,
            },
            color: Premultiplied([0.1; 4]),
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![rect(300, 0, 310, 10)],
    };
    let clear = DrawOp::Clear {
        color: Premultiplied([0.0; 4]),
        at: Vec::new(),
    };
    let frame = Frame::of(vec![clear, texture(one_to_one(full()), &[full()]), glassy]);
    assert_eq!(frame.direct().draws, [texel_draw(1, full(), [0, 0], 1.0)]);
}

/// A frame without damage has no pass, as with two.
#[test]
fn a_frame_without_damage_has_no_pass() {
    let frame = Frame {
        damage: EncodeDamage::Partial(Vec::new()),
        ..Frame::of(Vec::new())
    };
    assert_eq!(frame.single(), Ok(FramePlan { passes: Vec::new() }));
    assert_eq!(frame.two_passes(), FramePlan { passes: Vec::new() });
}

#[test]
fn a_frame_not_allowed_keeps_two_passes() {
    let mut frame = Frame::whole();
    frame.list.single_pass = false;
    assert_eq!(frame.single(), Err(TwoPasses::NotAllowed));
    assert!(!DisplayList::<u32>::default().single_pass, "off by default");
}

/// A frame that shows its scene elsewhere than on its own target keeps the scene.
#[test]
fn a_captured_or_offscreen_frame_keeps_two_passes() {
    let captured = Frame {
        captured: true,
        ..Frame::whole()
    };
    assert_eq!(captured.single(), Err(TwoPasses::Captures));
    let offscreen = Frame {
        scanout: false,
        ..Frame::whole()
    };
    assert_eq!(offscreen.single(), Err(TwoPasses::Captures));
    let nowhere = Frame::whole();
    assert_eq!(
        single_pass(&nowhere.list, scene(), &[], codes),
        Err(TwoPasses::Captures)
    );
}

/// A frame whose passes read the scene keeps it: a backdrop and a glass's blur (even one
/// whose own operation draws nothing), a post-processing, a cursor in the cursor tile (the
/// frame's, or one the tile holds from an earlier frame).
#[test]
fn a_frame_that_reads_its_scene_keeps_two_passes() {
    for effect in [
        BackdropEffect::Copy,
        BackdropEffect::Invert,
        BackdropEffect::Blur(BlurFilter::new(8.0)),
    ] {
        let mut frame = Frame::whole();
        let mut backdrops = Backdrops::new();
        frame
            .list
            .capture(&mut backdrops, scene(), rect(10, 10, 60, 60), effect);
        assert_eq!(frame.single(), Err(TwoPasses::ReadsScene), "{effect:?}");
    }

    let warped = Frame {
        warp: Some(Warp::Zoom {
            center: Point::new(100.0, 50.0),
            factor: 2.0,
            filter: Filter::Linear,
        }),
        ..Frame::whole()
    };
    assert_eq!(warped.single(), Err(TwoPasses::PostProcessed));

    let mut cursor = Frame::whole();
    let region = rect(20, 20, 44, 44);
    cursor.list.draw_cursor(
        scene(),
        region,
        vec![texture(one_to_one(region), &[region])],
    );
    assert_eq!(cursor.single(), Err(TwoPasses::Cursor));

    let held = Frame {
        cursor: TileRead::Held(region),
        ..Frame::whole()
    };
    assert_eq!(held.single(), Err(TwoPasses::Cursor));
}

#[test]
fn a_fill_a_scanout_shape_and_a_delay_keep_two_passes() {
    let mut frame = Frame::whole();
    frame.list.fills.push(crate::user_fill::LiveFill {
        target: CODES,
        draw: crate::user_fill::UserFillDraw {
            pipeline: crate::UserDrawKey {
                shader: [1; 32],
                vertex: crate::UserVertex::Plane,
            },
            size: [16.0; 4],
            time: 0.0,
            scale: 1.0,
            state: 0,
            values: crate::ops::UserValues::packed(&[], &[], crate::UserVertex::Plane).unwrap(),
        },
        backdrop: None,
        verdict: crate::user_fill::FillVerdict::Undecided,
    });
    assert_eq!(frame.single(), Err(TwoPasses::ReadsScene));

    let mut frame = Frame::whole();
    frame.list.draw_on_scanout(ScanoutOp::Texture {
        tex: CODES,
        dst: rect(0, 0, 10, 10),
        uv_transform: Transform::Normal,
        tint: Premultiplied([1.0; 4]),
        damage: vec![rect(0, 0, 10, 10)],
    });
    assert_eq!(frame.single(), Err(TwoPasses::OnScanout));

    let mut frame = Frame::whole();
    frame.list.add_delay(1).unwrap();
    assert_eq!(frame.single(), Err(TwoPasses::Delayed));
}

/// The encode must be the identity on 8-bit codes: 10-bit targets, PQ, the encodes that
/// adapt to SDR, the dither and the correction keep two passes.
#[test]
fn an_encode_that_changes_the_codes_keeps_two_passes() {
    for format in [EncodeFormat::A2r10g10b10, EncodeFormat::A2b10g10r10] {
        for color in [OutputColor::Sdr.encode_plan(), hdr10()] {
            let frame = Frame {
                format,
                color,
                ..Frame::whole()
            };
            assert_eq!(frame.single(), Err(TwoPasses::Format));
        }
    }
    for color in [hdr10(), EncodePlan::sdr_gamut_mapped()] {
        let frame = Frame {
            color,
            ..Frame::whole()
        };
        assert_eq!(frame.single(), Err(TwoPasses::Color));
    }
    let mut dithered = Frame::whole();
    dithered.list.blue_noise = true;
    assert_eq!(dithered.single(), Err(TwoPasses::Dithered));
    let mut corrected = Frame::whole();
    let lut = koke_color::Lut3::bake(2, |[r, g, b]| [b, r, g]).unwrap();
    corrected.list.correction = Some(Correction {
        lut: std::sync::Arc::new(lut),
        tex: CODES,
    });
    assert_eq!(corrected.single(), Err(TwoPasses::Corrected));
}

/// A texture that is not written 1:1 from 8-bit codes keeps two passes, each way alone.
#[test]
fn a_texture_that_is_not_its_own_pixels_keeps_two_passes() {
    let base = one_to_one(full());
    let draws = [
        ("translucent", TextureDraw { alpha: 0.5, ..base }),
        (
            "scaled",
            TextureDraw {
                src: src(0.0, 0.0, 100.0, 50.0),
                ..base
            },
        ),
        (
            "scaled on one axis",
            TextureDraw {
                src: src(0.0, 0.0, 200.0, 99.0),
                ..base
            },
        ),
        (
            "between the texels",
            TextureDraw {
                src: src(0.5, 0.0, 200.5, 100.0),
                ..base
            },
        ),
        (
            "past the texture",
            TextureDraw {
                src: src(101.0, 0.0, 301.0, 100.0),
                ..base
            },
        ),
        (
            "bottom-up",
            TextureDraw {
                y_invert: true,
                ..base
            },
        ),
        (
            "mirrored",
            TextureDraw {
                uv_transform: Transform::Flipped,
                ..base
            },
        ),
        (
            "turned",
            TextureDraw {
                uv_transform: Transform::_180,
                ..base
            },
        ),
        (
            "from mipmaps",
            TextureDraw {
                filter: Filter::LinearMipmap,
                ..base
            },
        ),
        (
            "adapted",
            TextureDraw {
                color: TextureColor::adapted(
                    EncodePlan::sdr_gamut_mapped().sdr_adaptation().unwrap(),
                ),
                ..base
            },
        ),
    ];
    for (what, draw) in draws {
        let frame = Frame::of(vec![texture(draw, &[full()])]);
        assert_eq!(frame.single(), Err(TwoPasses::Operation), "{what}");
    }
    for (tex, blend) in [(CODES, true), (NOT_CODES, false)] {
        let op = DrawOp::Texture {
            tex,
            draw: base,
            damage: vec![full()],
            blend,
        };
        assert_eq!(Frame::of(vec![op]).single(), Err(TwoPasses::Operation));
    }
    let yuv = DrawOp::TextureYuv {
        tex: CODES,
        draw: base,
        damage: vec![full()],
        blend: false,
    };
    assert_eq!(Frame::of(vec![yuv]).single(), Err(TwoPasses::Operation));
}

/// A bilinear sample is its texel only as far as the coordinates stay near the texel's
/// center: not across a huge texture. The nearest texel has half a texel of room.
#[test]
fn a_bilinear_texture_past_8192_texels_keeps_two_passes() {
    let frame = |filter| {
        Frame::of(vec![texture(
            TextureDraw {
                filter,
                ..one_to_one(full())
            },
            &[full()],
        )])
    };
    let of_width = |frame: Frame, w: i32| {
        single_pass(&frame.list, scene(), &frame.specs(), |_| {
            Some(Size::new(w, 200).unwrap())
        })
    };
    assert!(of_width(frame(Filter::Linear), 8192).is_ok());
    assert_eq!(
        of_width(frame(Filter::Linear), 8193),
        Err(TwoPasses::Operation)
    );
    assert!(of_width(frame(Filter::Nearest), 8193).is_ok());
}

/// A source a rounding error off whole texels (a viewport's) still reads its texels.
#[test]
fn a_rounding_error_in_the_source_is_no_scale() {
    let draw = |by: f64| TextureDraw {
        src: src(4.0 + by, 2.0, 204.0 - by, 102.0 + by),
        ..one_to_one(full())
    };
    let frame = |by| Frame::of(vec![texture(draw(by), &[full()])]);
    assert_eq!(
        frame(1e-9).direct().draws,
        [texel_draw(0, full(), [-4, -2], 1.0)]
    );
    assert_eq!(frame(1e-2).single(), Err(TwoPasses::Operation));
}

/// A color that FP16 and the target could round to different codes, or that blends, keeps two
/// passes.
#[test]
fn a_color_between_the_codes_or_translucent_keeps_two_passes() {
    let half = 100.5 / 255.0;
    for color in [
        [half, 0.0, 0.0, 1.0],
        [0.0, 0.0, 100.4 / 255.0, 1.0],
        [0.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 0.999],
        [1.5, 0.0, 0.0, 1.0],
        [-0.5, 0.0, 0.0, 1.0],
        [f32::NAN, 0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0, f32::NAN],
    ] {
        let color = Premultiplied(color);
        let clear = DrawOp::Clear {
            color,
            at: vec![full()],
        };
        for op in [solid(full(), color), clear] {
            let frame = Frame::of(vec![op]);
            assert_eq!(frame.single(), Err(TwoPasses::Operation), "{color:?}");
        }
    }
}

/// What blends or computes its values keeps two passes: a rounded window's plane, a shadow.
#[test]
fn a_shape_or_a_blended_operation_keeps_two_passes() {
    let shape = DrawOp::Sdf {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: rect(10, 10, 50, 50).to_f64(),
                radii: CornerRadii([4.0; 4]),
            },
            color: GREY,
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![full()],
    };
    let frame = Frame::of(vec![texture(one_to_one(full()), &[full()]), shape]);
    assert_eq!(frame.single(), Err(TwoPasses::Operation));
}

/// A target of age 2 or more, or one whose contents are unknown, is encoded beyond the latest
/// change. A frame that draws only the change has the rest in the scene alone, and keeps two
/// passes; one that draws all it encodes, as Smithay's damage tracker does, goes in one.
#[test]
fn an_older_target_needs_all_of_its_damage_drawn() {
    let (now, before) = (rect(10, 10, 30, 20), rect(100, 40, 150, 90));
    let frame = |damage: EncodeDamage, drawn: &[Rect<i32, Framebuffer>]| Frame {
        damage,
        ..Frame::of(vec![texture(one_to_one(full()), drawn)])
    };
    let aged = EncodeDamage::Partial(vec![now, before]);
    assert_eq!(
        frame(aged.clone(), &[now]).single(),
        Err(TwoPasses::Damage),
        "age 2: the frame before is in the scene only"
    );
    assert!(frame(aged, &[before, now]).single().is_ok());
    assert_eq!(
        frame(EncodeDamage::Full, &[now, before]).single(),
        Err(TwoPasses::Damage),
        "age 0: the rest is in the scene only"
    );
    assert_eq!(
        frame(EncodeDamage::Partial(vec![now]), &[now, before]).single(),
        Err(TwoPasses::Damage),
        "two passes would not show what the encode leaves out"
    );
    let halves = [rect(0, 0, 120, 100), rect(80, 0, 200, 100)];
    assert!(
        frame(EncodeDamage::Full, &halves).single().is_ok(),
        "the rectangles differ, the pixels do not"
    );
}

/// The comparison of what a frame draws and encodes is bounded.
#[test]
fn a_frame_of_very_many_rectangles_keeps_two_passes() {
    let of = |n: i32| {
        let damage: Vec<_> = (0..n).map(|i| rect(2 * i, 0, 2 * i + 1, 1)).collect();
        Frame {
            damage: EncodeDamage::Partial(damage.clone()),
            ..Frame::of(vec![texture(one_to_one(full()), &damage)])
        }
    };
    assert!(of(32).single().is_ok());
    assert_eq!(of(33).single(), Err(TwoPasses::Damage));
}

/// The argument of the module's documentation, on every code: FP16, rounded to the nearest or
/// toward zero, keeps a code within an eighth of a code, so the scene and the target round to
/// the same one; and so for a color up to a quarter off its code.
#[test]
fn fp16_keeps_every_8_bit_code() {
    let code = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    for k in 0..=255u32 {
        for off in [-0.25f32, 0.0, 0.25] {
            let v = (k as f32 + off) / 255.0;
            if !(0.0..=1.0).contains(&v) {
                continue;
            }
            let nearest = f16_value(f16_bits(v));
            let truncated = if nearest > v {
                f16_value(f16_bits(v) - 1)
            } else {
                nearest
            };
            for stored in [nearest, truncated] {
                assert!((stored - v).abs() * 255.0 <= 0.125, "{k} {off}: {stored}");
                assert_eq!((code(stored), code(v)), (k, k), "{k} {off}");
            }
        }
    }
}

/// Stale after `frame` on a scene whose `stale` part is stale.
fn after(frame: &Frame, plan: &FramePlan, stale: &Region) -> Result<Region, StaleRead> {
    plan.stale_after(&frame.list.captures, scene(), stale)
}

/// A single pass leaves stale what it drew; the scene passes of a later frame draw it again,
/// each rectangle alone, and a frame that draws the whole scene leaves nothing stale.
#[test]
fn a_frame_in_two_passes_takes_what_it_draws_out_of_the_stale_part() {
    let part = |r| Frame {
        damage: EncodeDamage::Partial(vec![r]),
        ..Frame::of(vec![texture(one_to_one(full()), &[r])])
    };
    let (left, right) = (rect(0, 0, 100, 100), rect(100, 0, 200, 100));
    let fresh = Region::default();

    let single = part(left);
    let stale = after(&single, &single.single().unwrap(), &fresh).unwrap();
    assert_eq!(stale, Region::of([left]));

    let single = part(right);
    let stale = after(&single, &single.single().unwrap(), &stale).unwrap();
    assert!(stale.meets(&left) && stale.meets(&right));

    let two = part(left);
    let stale = after(&two, &two.two_passes(), &stale).unwrap();
    assert_eq!(stale, Region::of([right]));

    let whole = Frame::whole();
    assert_eq!(after(&whole, &whole.two_passes(), &stale), Ok(fresh));
}

/// A frame that reads a stale part it does not draw first is refused; the same frame is not
/// where it reads elsewhere, or draws the part first.
#[test]
fn a_read_of_a_stale_part_is_refused() {
    let stale = Region::of([rect(0, 0, 50, 50)]);
    let away = [rect(120, 0, 200, 100)];
    let small = |drawn: &[Rect<i32, Framebuffer>]| Frame {
        damage: EncodeDamage::Partial(drawn.to_vec()),
        ..Frame::of(vec![texture(one_to_one(full()), drawn)])
    };
    type Drawing<'a> = &'a dyn Fn(&[Rect<i32, Framebuffer>]) -> Frame;
    let refused = |what: &str, make: Drawing<'_>| {
        let frame = make(&away);
        assert_eq!(
            after(&frame, &frame.two_passes(), &stale),
            Err(StaleRead),
            "{what}"
        );
        let frame = make(&[full()]);
        assert_eq!(
            after(&frame, &frame.two_passes(), &stale),
            Ok(Region::default()),
            "{what}, drawn first"
        );
        let frame = make(&away);
        assert!(
            after(&frame, &frame.two_passes(), &Region::default()).is_ok(),
            "{what}, of a fresh scene"
        );
    };
    refused("a capture of the output", &|drawn| Frame {
        captured: true,
        ..small(drawn)
    });
    refused("a warped encode", &|drawn| Frame {
        warp: Some(Warp::Zoom {
            center: Point::new(150.0, 50.0),
            factor: 8.0,
            filter: Filter::Linear,
        }),
        ..small(drawn)
    });
    refused("an encode of more than is drawn", &|drawn| Frame {
        damage: EncodeDamage::Full,
        ..small(drawn)
    });
    let captured = |effect, region| {
        move |drawn: &[Rect<i32, Framebuffer>]| {
            let mut frame = small(drawn);
            frame
                .list
                .capture(&mut Backdrops::new(), scene(), region, effect);
            frame
        }
    };
    refused(
        "a backdrop",
        &captured(BackdropEffect::Copy, rect(40, 40, 60, 60)),
    );
    let blur = BackdropEffect::Blur(BlurFilter::new(8.0));
    refused(
        "a blur beside it, which reads around itself",
        &captured(blur, rect(55, 20, 80, 40)),
    );
    refused("a cursor", &|drawn| {
        let mut frame = small(drawn);
        frame.damage = EncodeDamage::Partial(vec![rect(120, 0, 200, 100), rect(45, 45, 48, 48)]);
        let region = rect(40, 40, 64, 64);
        frame.list.draw_cursor(scene(), region, Vec::new());
        frame
    });

    let elsewhere = captured(BackdropEffect::Copy, rect(130, 40, 160, 60))(&away);
    assert_eq!(
        after(&elsewhere, &elsewhere.two_passes(), &stale),
        Ok(stale.clone())
    );
}

/// What a capture at an earlier point of the frame reads is not made good by what the frame
/// draws after it.
#[test]
fn a_part_drawn_after_the_read_is_read_stale() {
    let mut frame = Frame::of(Vec::new());
    frame.list.capture(
        &mut Backdrops::new(),
        scene(),
        rect(0, 0, 20, 20),
        BackdropEffect::Copy,
    );
    frame.list.record(texture(one_to_one(full()), &[full()]));
    let stale = Region::of([rect(0, 0, 50, 50)]);
    assert_eq!(after(&frame, &frame.two_passes(), &stale), Err(StaleRead));
}

/// `Renderer::encode_scene`: a submission that draws nothing and encodes the scene as it is.
#[test]
fn an_encode_without_a_frame_is_refused_where_the_scene_is_stale() {
    let stale = Region::of([rect(0, 0, 50, 50)]);
    let of = |damage| Frame {
        damage,
        scanout: false,
        ..Frame::of(Vec::new())
    };
    let whole = of(EncodeDamage::Full);
    assert_eq!(after(&whole, &whole.two_passes(), &stale), Err(StaleRead));
    let beside = of(EncodeDamage::Partial(vec![rect(50, 0, 200, 100)]));
    assert_eq!(
        after(&beside, &beside.two_passes(), &stale),
        Ok(stale.clone())
    );
}

/// The model of an output: what each pixel of the scene and of its targets holds.
mod model {
    use super::*;

    const W: i32 = 24;
    const H: i32 = 16;

    type Pixels = Vec<u64>;

    fn size() -> Size<i32, Framebuffer> {
        Size::new(W, H).unwrap()
    }

    fn all() -> Rect<i32, Framebuffer> {
        Rect::from_size(size())
    }

    fn pixels_of(r: Rect<i32, Framebuffer>) -> impl Iterator<Item = (i32, i32)> {
        (r.top()..r.bottom()).flat_map(move |y| (r.left()..r.right()).map(move |x| (x, y)))
    }

    fn at((x, y): (i32, i32)) -> usize {
        (y * W + x) as usize
    }

    /// The value of a texel: no two of any two textures are the same.
    fn texel(tex: u32, x: i32, y: i32) -> u64 {
        (u64::from(tex) << 32) | ((x as u64) << 16) | y as u64
    }

    #[derive(Clone, Debug)]
    pub(super) struct Window {
        place: Rect<i32, Framebuffer>,
        crop: (i32, i32),
        tex: u32,
    }

    /// What one step changes, and what its frame is.
    #[derive(Clone, Debug)]
    pub(super) struct Step {
        window: usize,
        moved_to: Option<(i32, i32)>,
        /// Which of the targets it is encoded into.
        target: usize,
        kind: Kind,
        allowed: bool,
    }

    #[derive(Copy, Clone, Debug, PartialEq)]
    pub(super) enum Kind {
        Plain,
        /// A window blends (its values are opaque: the model blends nothing).
        Blended,
        /// A backdrop reads this part at the end of the frame.
        Backdrop(i32, i32),
        /// A capture of the whole output rides on it.
        Captured,
    }

    pub(super) fn any_step() -> impl Strategy<Value = Step> {
        let kind = prop_oneof![
            6 => Just(Kind::Plain),
            2 => Just(Kind::Blended),
            2 => (0..W - 4, 0..H - 4).prop_map(|(x, y)| Kind::Backdrop(x, y)),
            1 => Just(Kind::Captured),
        ];
        let moved = proptest::option::of((-4..W, -4..H));
        (0..4usize, moved, 0..3usize, kind, prop::bool::weighted(0.8)).prop_map(
            |(window, moved_to, target, kind, allowed)| Step {
                window,
                moved_to,
                target,
                kind,
                allowed,
            },
        )
    }

    pub(super) struct Output {
        windows: Vec<Window>,
        next_tex: u32,
        scene: Pixels,
        stale: Region,
        /// Each target's pixels, and the number of the frame it shows.
        targets: Vec<(Pixels, Option<usize>)>,
        /// What each frame changed.
        changes: Vec<Vec<Rect<i32, Framebuffer>>>,
        pub(super) singles: usize,
        pub(super) repairs: usize,
    }

    impl Output {
        pub(super) fn new() -> Self {
            let window = |l, t, w, h, tex| Window {
                place: rect(l, t, l + w, t + h),
                crop: (tex as i32, 1),
                tex,
            };
            Self {
                windows: vec![
                    window(0, 0, W, H, 0),
                    window(2, 2, 9, 7, 1),
                    window(8, 5, 10, 8, 2),
                    window(15, 1, 6, 12, 3),
                ],
                next_tex: 4,
                scene: vec![u64::MAX; (W * H) as usize],
                stale: Region::default(),
                targets: vec![(vec![u64::MAX - 1; (W * H) as usize], None); 3],
                changes: Vec::new(),
                singles: 0,
                repairs: 0,
            }
        }

        fn ideal(&self) -> Pixels {
            let mut image = vec![0; (W * H) as usize];
            for w in &self.windows {
                for (x, y) in
                    pixels_of(w.place).filter(|&(x, y)| all().intersects(&rect(x, y, x + 1, y + 1)))
                {
                    image[at((x, y))] = texel(
                        w.tex,
                        x - w.place.left() + w.crop.0,
                        y - w.place.top() + w.crop.1,
                    );
                }
            }
            image
        }

        /// The frame that draws `damage` from scratch, as Smithay's damage tracker does.
        fn frame(&self, step: &Step, damage: &[Rect<i32, Framebuffer>], whole: bool) -> Frame {
            let ops = self.windows.iter().enumerate().map(|(i, w)| {
                let (x, y) = (f64::from(w.crop.0), f64::from(w.crop.1));
                let (width, height) = (f64::from(w.place.width()), f64::from(w.place.height()));
                DrawOp::Texture {
                    tex: w.tex,
                    draw: TextureDraw {
                        src: src(x, y, x + width, y + height),
                        ..one_to_one(w.place)
                    },
                    damage: damage.to_vec(),
                    blend: i > 0 && step.kind == Kind::Blended,
                }
            });
            let mut frame = Frame {
                damage: if whole {
                    EncodeDamage::Full
                } else {
                    EncodeDamage::Partial(damage.to_vec())
                },
                captured: step.kind == Kind::Captured,
                ..Frame::of(ops.collect())
            };
            frame.list.single_pass = step.allowed;
            if let Kind::Backdrop(x, y) = step.kind {
                frame.list.capture(
                    &mut Backdrops::new(),
                    size(),
                    rect(x, y, x + 4, y + 4),
                    BackdropEffect::Copy,
                );
            }
            frame
        }

        fn plan(frame: &Frame) -> (FramePlan, bool) {
            let specs = frame.specs();
            let codes = |_: &u32| Some(tex_size(&0));
            match single_pass(&frame.list, size(), &specs, codes) {
                Ok(plan) => (plan, true),
                Err(_) => (
                    plan(&frame.list, size(), &specs, |_| None, tex_size).unwrap(),
                    false,
                ),
            }
        }

        pub(super) fn step(&mut self, step: &Step) {
            let w = &mut self.windows[step.window];
            let mut changed = vec![w.place];
            w.tex = self.next_tex;
            self.next_tex += 1;
            if let (Some((x, y)), true) = (step.moved_to, step.window > 0) {
                let (width, height) = (w.place.width(), w.place.height());
                w.place = rect(x, y, x + width, y + height);
                changed.push(w.place);
            }
            self.changes.push(changed);
            let now = self.changes.len();
            // The damage since the frame the target shows; all of it if it shows none.
            let (damage, whole) = match self.targets[step.target].1 {
                Some(shown) => (self.changes[shown..].concat(), false),
                None => (vec![all()], true),
            };
            let frame = self.frame(step, &damage, whole);
            let (mut plan, mut single) = Self::plan(&frame);
            let mut stale = plan.stale_after(&frame.list.captures, size(), &self.stale);
            let mut frame = frame;
            if stale == Err(StaleRead) {
                // What the caller does where the scene is stale and the frame reads it: it
                // draws everything.
                self.repairs += 1;
                frame = self.frame(step, &[all()], true);
                (plan, single) = Self::plan(&frame);
                stale = plan.stale_after(&frame.list.captures, size(), &self.stale);
            }
            self.stale = stale.expect("a frame that draws the whole scene reads none stale");
            self.singles += usize::from(single);
            self.targets[step.target].1 = Some(now);
            let ideal = self.ideal();
            self.run(&frame, &plan, step.target, &ideal);

            assert_eq!(self.targets[step.target].0, ideal, "the target");
            for (x, y) in pixels_of(all()) {
                let pixel = rect(x, y, x + 1, y + 1);
                if !self.stale.meets(&pixel) {
                    let i = at((x, y));
                    assert_eq!(self.scene[i], ideal[i], "the scene at {x}, {y}");
                }
            }
        }

        fn run(&mut self, frame: &Frame, plan: &FramePlan, target: usize, ideal: &Pixels) {
            // The texel that a draw of operation `op` writes at a pixel.
            let drawn = |draw: &Draw, x: i32, y: i32| {
                let Some(Source::OpTexture { op, .. }) = draw.source else {
                    panic!("the model draws textures: {draw:?}");
                };
                let DrawOp::Texture { tex, draw: op, .. } = &frame.list.ops[op] else {
                    panic!("a texture");
                };
                let (tx, ty) = match draw.push {
                    Push::EncodeTile { origin, .. } => (x - origin[0], y - origin[1]),
                    _ => (
                        x - op.dst.left() + op.src.left() as i32,
                        y - op.dst.top() + op.src.top() as i32,
                    ),
                };
                texel(*tex, tx, ty)
            };
            for pass in &plan.passes {
                match pass {
                    Pass::Scene(pass) => {
                        for draw in &pass.draws {
                            for (x, y) in pixels_of(draw.scissor) {
                                self.scene[at((x, y))] = drawn(draw, x, y);
                            }
                        }
                    }
                    Pass::Direct { pass, .. } => {
                        for draw in &pass.draws {
                            for (x, y) in pixels_of(draw.scissor) {
                                self.targets[target].0[at((x, y))] = drawn(draw, x, y);
                            }
                        }
                    }
                    Pass::Effect(effect) => {
                        for p in pixels_of(effect.area) {
                            assert_eq!(self.scene[at(p)], ideal[at(p)], "the backdrop at {p:?}");
                        }
                    }
                    Pass::Encode { target: spec, pass } => {
                        for p in pass.draws.iter().flat_map(|d| pixels_of(d.scissor)) {
                            if *spec == 0 {
                                self.targets[target].0[at(p)] = self.scene[at(p)];
                            } else {
                                assert_eq!(self.scene[at(p)], ideal[at(p)], "the capture");
                            }
                        }
                    }
                    other => panic!("the model has no {other:?}"),
                }
            }
        }
    }
}

proptest! {
    /// Whatever goes in one pass and whatever in two, on targets of any age: every target
    /// shows the frame, every capture and backdrop reads it, and the scene holds it outside
    /// the part called stale.
    #[test]
    fn every_target_and_every_read_shows_the_frame(
        steps in prop::collection::vec(model::any_step(), 1..24),
    ) {
        let mut output = model::Output::new();
        for step in &steps {
            output.step(step);
        }
    }
}

/// The model's frames do go in a single pass, and do repair the scene (its property would
/// hold without either).
#[test]
fn the_model_goes_in_and_out_of_the_single_pass() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;
    let mut runner = TestRunner::deterministic();
    let mut output = model::Output::new();
    for _ in 0..200 {
        output.step(&model::any_step().new_tree(&mut runner).unwrap().current());
    }
    assert!(output.singles > 40, "{} single passes", output.singles);
    assert!(output.repairs > 5, "{} repairs", output.repairs);
}
