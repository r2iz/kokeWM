// SPDX-License-Identifier: GPL-3.0-or-later
//! The Aero paints (m6-plan 5 U8's L3 rows) drawn as the CPU reference draws them: the
//! backdrop blur (a glass within its shape, a rectangle, at a scene corner, with saturation
//! and a color multiply; an SDR and an HDR output), the three-glass scene of the CP-M6-1
//! note (the batched path, the sequential path and the CPU agree), the blend modes over the
//! scene and in a layer (α = 0 and translucent destinations; SDR and HDR), the gradient and
//! image fills (the three fits, fixed to a node, a window and the screen), a shadow's spread
//! and a glow; the pipelines and blurs after a device loss; and a glass's kept blur drawn
//! after a change under it, then blurred anew (judgment-log 134).

use std::num::NonZeroU32;
use std::sync::Arc;

use koke_color::{
    BufferFormat, ImageDescription, NamedPrimaries, ParametricParams, PrimariesParam,
    Representation, SurfaceColorState, SurfaceDecode, Tf,
};
use koke_geom::{Affine2, Framebuffer, Homography, Point, Rect, Size, Transform};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice, inject_loss_at_submission};
use koke_gpu::{DeviceEpoch, DeviceOptions, Fourcc, GpuDevice, Validation};
use koke_render::ops::{
    BackdropEffect, BlendMode, BlurFilter, CornerRadii, DrawOp, Filter, Glass, GlassId, Gradient,
    GradientShape, GradientStop, ImageAnchor, ImageFit, ImagePaint, Paint, PlaneDraw, PlanePlace,
    Premultiplied, RoundedRect, Sampling, SdfShape, Straight, TextureColor, TextureDraw,
};
use koke_render::reference::{
    Image8, Image10, RefFrame, RefTexture, Tolerance, compare, compare_10bit,
};
use koke_render::{
    BackdropKey, Backdrops, EncodeDamage, FrameRecorder, OffscreenKind, RenderError, Renderer,
    ShmFormat, Texture,
};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;

use super::effects::{Either, MapTextures};
use super::import_target;
use super::support::{
    self, assert_matches, check_within, effect_cache, fp16_color, frame_size, full, hdr10, rect,
    sdr, target_image, target_image10, wait,
};

const W: i32 = 256;
const H: i32 = 128;

fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
    Rect::from_edges(l, t, r, b).expect("a valid rectangle")
}

fn premultiplied(r: u8, g: u8, b: u8, a: u8) -> Premultiplied {
    let a = f32::from(a) / 255.0;
    let c = |v: u8| f32::from(v) / 255.0 * a;
    Premultiplied([c(r), c(g), c(b), a])
}

/// Stripes of saturated colors and translucent blocks over an opaque clear: what a glass
/// blurs. With `hdr`, the stripes are brighter than SDR white (FP16 values the scene holds
/// exactly).
fn busy<T>(w: i32, h: i32, hdr: bool) -> Vec<DrawOp<T>> {
    let all = full(w, h);
    let mut ops = vec![DrawOp::Clear {
        color: if hdr {
            fp16_color([0.2, 0.25, 0.3])
        } else {
            premultiplied(40, 60, 90, 255)
        },
        at: vec![all],
    }];
    let colors = if hdr {
        [
            fp16_color([3.0, 0.5, 0.25]),
            fp16_color([0.25, 2.0, 0.5]),
            fp16_color([0.5, 0.75, 4.0]),
        ]
    } else {
        [
            premultiplied(240, 48, 32, 255),
            premultiplied(32, 208, 64, 255),
            premultiplied(48, 64, 224, 255),
        ]
    };
    for i in 0..(w / 6) {
        ops.push(DrawOp::Solid {
            dst: rect(i * 6, 0, i * 6 + 3, h),
            damage: vec![all],
            color: colors[i as usize % 3],
        });
    }
    for (l, t, r, b) in [
        (w / 3, h / 4, w / 2, h * 3 / 4),
        (w * 2 / 3, 8, w - 20, h / 2),
    ] {
        ops.push(DrawOp::Solid {
            dst: rect(l, t, r, b),
            damage: vec![all],
            color: premultiplied(255, 255, 255, 128),
        });
    }
    ops
}

/// A frame of the GPU or the CPU: one scene function records both.
trait Canvas<T> {
    fn record(&mut self, op: DrawOp<T>);
    fn capture(&mut self, region: Rect<i32, Framebuffer>, effect: BackdropEffect) -> BackdropKey;
    /// A glass: batched and cached on the GPU, captured in order on the CPU.
    fn glass(&mut self, glass: &Glass) -> BackdropKey;
}

impl Canvas<Texture> for FrameRecorder<'_> {
    fn record(&mut self, op: DrawOp<Texture>) {
        FrameRecorder::record(self, op);
    }
    fn capture(&mut self, region: Rect<i32, Framebuffer>, effect: BackdropEffect) -> BackdropKey {
        FrameRecorder::capture(self, region, effect)
    }
    fn glass(&mut self, glass: &Glass) -> BackdropKey {
        FrameRecorder::glass(self, glass, &[])
    }
}

impl Canvas<RefTexture> for RefFrame {
    fn record(&mut self, op: DrawOp<RefTexture>) {
        RefFrame::record(self, op);
    }
    fn capture(&mut self, region: Rect<i32, Framebuffer>, effect: BackdropEffect) -> BackdropKey {
        RefFrame::capture(self, region, effect)
    }
    fn glass(&mut self, glass: &Glass) -> BackdropKey {
        RefFrame::capture(self, glass.region, BackdropEffect::Blur(glass.filter))
    }
}

/// The glass of `key` within `shape`, over the whole scene's damage.
fn glass_op<T>(
    key: BackdropKey,
    shape: RoundedRect,
    map: Homography<Framebuffer, Framebuffer>,
) -> DrawOp<T> {
    DrawOp::Glass {
        key,
        shape,
        map,
        clip: None,
        damage: vec![full(W, H)],
    }
}

/// The GPU's and the CPU's images of a frame of `w`x`h` on an 8-bit or a 10-bit target.
enum Pair {
    Eight(Image8, Image8),
    Ten(Image10, Image10),
}

/// Draws `scene` on the GPU (a frame of a renderer of `env`'s device) and on the CPU, with
/// the SDR encode into ARGB8888 or, with `hdr`, the PQ encode into ARGB2101010.
fn draw_both(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    hdr: bool,
    scene: impl Fn(&mut dyn Canvas<Texture>, &mut dyn Canvas<RefTexture>),
) -> Pair {
    let format = if hdr {
        Fourcc::ARGB2101010
    } else {
        Fourcc::ARGB8888
    };
    let buffer = env.buffers().allocate_default(
        env.device(),
        W as u32,
        H as u32,
        format,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut gpu_scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut gpu_scene, &mut backdrops, &target);
    let mut cpu = RefFrame::new(W as u32, H as u32, format);
    scene(&mut frame, &mut cpu);
    let plan = if hdr { hdr10() } else { sdr() };
    wait(&frame.finish(EncodeDamage::Full, &plan).expect("the frame"));
    if hdr {
        Pair::Ten(
            cpu.finish_10bit(&plan, &EncodeDamage::Full, None),
            target_image10(second, &buffer),
        )
    } else {
        Pair::Eight(
            cpu.finish(&EncodeDamage::Full, None),
            target_image(second, &buffer),
        )
    }
}

/// `pair` within `tol` (8 bits) or within `codes` color codes (10 bits).
fn within(
    env: &GpuTestEnv,
    name: &str,
    pair: &Pair,
    tol: Tolerance,
    codes: u16,
) -> Result<(), String> {
    match pair {
        Pair::Eight(e, a) => check_within(env, name, e, a, tol),
        Pair::Ten(e, a) => compare_10bit(e, a, codes).map_err(|d| format!("{name}: {d:?}")),
    }
}

/// A blur case: a glass's region, filter and where it shows.
#[derive(Copy, Clone)]
struct BlurCase {
    name: &'static str,
    region: Rect<i32, Framebuffer>,
    filter: BlurFilter,
    shape: RoundedRect,
    map: Homography<Framebuffer, Framebuffer>,
}

impl BlurCase {
    /// The case's glass over the busy scene with `tint` over it, drawn as a glass or (`as_rect`)
    /// as a rectangle.
    fn draw<T>(&self, c: &mut dyn Canvas<T>, hdr: bool, as_rect: bool, tint: Premultiplied) {
        for op in busy(W, H, hdr) {
            c.record(op);
        }
        let key = c.capture(self.region, BackdropEffect::Blur(self.filter));
        if as_rect {
            c.record(DrawOp::Backdrop {
                key,
                dst: rect(0, 0, W, H),
                damage: vec![full(W, H)],
            });
        } else {
            c.record(glass_op(key, self.shape, self.map));
        }
        c.record(DrawOp::Solid {
            dst: self.region,
            damage: vec![full(W, H)],
            color: tint,
        });
    }
}

/// The blur cases, each drawn over the busy scene with a tint over it.
fn blur_cases() -> Vec<BlurCase> {
    let shape = |l, t, r, b, radius| RoundedRect {
        rect: frect(l, t, r, b),
        radii: CornerRadii::uniform(radius),
    };
    let turn = Affine2::rotation(0.3)
        .about(Point::new(128.0, 64.0))
        .homography();
    vec![
        BlurCase {
            name: "radius 6 in a rounded glass",
            region: rect(40, 20, 200, 110),
            filter: BlurFilter::new(6.0),
            shape: shape(40.0, 20.0, 200.0, 110.0, 12.0),
            map: Homography::identity(),
        },
        BlurCase {
            name: "radius 12 at the scene's corner",
            region: rect(-30, -20, 90, 60),
            filter: BlurFilter::new(12.0).with_seed(3),
            shape: shape(0.0, 0.0, 90.0, 60.0, 0.0),
            map: Homography::identity(),
        },
        BlurCase {
            name: "radius 24, saturation and multiply",
            region: rect(10, 10, 246, 118),
            filter: BlurFilter::new(24.0)
                .with_saturation(0.4)
                .with_multiply(Premultiplied([0.9, 0.8, 1.0, 1.0])),
            shape: shape(10.0, 10.0, 246.0, 118.0, 20.0),
            map: Homography::identity(),
        },
        BlurCase {
            name: "radius 8, saturation 2 (clamped to the colors' range)",
            region: rect(20, 10, 150, 100),
            filter: BlurFilter::new(8.0).with_saturation(2.0),
            shape: shape(20.0, 10.0, 150.0, 100.0, 6.0),
            map: Homography::identity(),
        },
        BlurCase {
            name: "radius 3, no grain, 4 taps, a turned shape",
            region: rect(60, 10, 200, 118),
            filter: BlurFilter::new(3.0).with_grain(0.0).with_taps(4),
            shape: shape(90.0, 30.0, 170.0, 98.0, 6.0),
            map: turn,
        },
    ]
}

/// L3: each blur case's glass, and the same blur written as a rectangle (a backdrop draw),
/// as the CPU reference computes them, on an SDR and an HDR output.
#[test]
fn blurs_match_the_cpu_reference() {
    let env = GpuTestEnv::new("blurs_match_the_cpu_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let tint = premultiplied(255, 255, 255, 40);
    let mut failures = Vec::new();
    for hdr in [false, true] {
        for case in blur_cases() {
            let name = case.name;
            for as_rect in [false, true] {
                let pair = draw_both(&env, &second, &mut renderer, hdr, |gpu, cpu| {
                    case.draw(gpu, hdr, as_rect, tint);
                    case.draw(cpu, hdr, as_rect, tint);
                });
                let case = format!(
                    "{name}{}{}",
                    if as_rect { " as a rectangle" } else { "" },
                    if hdr { " (HDR)" } else { "" }
                );
                failures.extend(within(&env, &case, &pair, Tolerance::FILTERED, 2).err());
            }
        }
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// The three windows of the CP-M6-1 note's scene: each its glass (a blur under the whole
/// window), a black tint at a quarter and its client on top; B overlaps A, C lies apart. B's
/// glass reads A's tinted glass and client.
fn three_glasses<T>(c: &mut dyn Canvas<T>, batched: bool, hdr: bool) {
    let windows = [
        (rect(10, 10, 100, 80), rect(25, 30, 85, 70)),
        (rect(60, 40, 160, 120), rect(80, 60, 140, 110)),
        (rect(200, 10, 250, 60), rect(210, 20, 240, 50)),
    ];
    for op in busy(W, H, hdr) {
        c.record(op);
    }
    for (i, (region, client)) in windows.into_iter().enumerate() {
        let glass = Glass {
            id: GlassId(i as u64),
            context: 0,
            region,
            filter: BlurFilter::new(6.0).with_seed(i as u32),
        };
        let key = if batched {
            c.glass(&glass)
        } else {
            c.capture(region, BackdropEffect::Blur(glass.filter))
        };
        let shape = RoundedRect {
            rect: region.to_f64(),
            radii: CornerRadii::uniform(8.0),
        };
        c.record(glass_op(key, shape, Homography::identity()));
        c.record(DrawOp::Solid {
            dst: region,
            damage: vec![full(W, H)],
            color: Premultiplied([0.0, 0.0, 0.0, 0.25]),
        });
        c.record(DrawOp::Solid {
            dst: client,
            damage: vec![full(W, H)],
            color: premultiplied(230, 230, 200, 255),
        });
    }
}

/// L3 (the CP-M6-1 note's C3-1, red first with one batch of every glass): the three-glass
/// scene's batched path (glasses whose read regions meet nothing recorded since a batch's
/// point share it: two batches here), its sequential path (each glass captured where it is
/// drawn) and the CPU reference agree; the two GPU paths exactly.
#[test]
fn three_glasses_batched_sequential_and_cpu_agree() {
    let env = GpuTestEnv::new("three_glasses_batched_sequential_and_cpu_agree");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    for hdr in [false, true] {
        let batched = draw_both(&env, &second, &mut renderer, hdr, |gpu, cpu| {
            three_glasses(gpu, true, hdr);
            three_glasses(cpu, false, hdr);
        });
        let sequential = draw_both(&env, &second, &mut renderer, hdr, |gpu, cpu| {
            three_glasses(gpu, false, hdr);
            three_glasses(cpu, false, hdr);
        });
        let what = if hdr { " (HDR)" } else { "" };
        failures.extend(
            within(
                &env,
                &format!("batched{what}"),
                &batched,
                Tolerance::FILTERED,
                2,
            )
            .err(),
        );
        failures.extend(
            within(
                &env,
                &format!("sequential{what}"),
                &sequential,
                Tolerance::FILTERED,
                2,
            )
            .err(),
        );
        let same = match (&batched, &sequential) {
            (Pair::Eight(_, a), Pair::Eight(_, b)) => a == b,
            (Pair::Ten(_, a), Pair::Ten(_, b)) => a == b,
            _ => false,
        };
        if !same {
            failures.push(format!("the batched and sequential paths differ{what}"));
        }
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// A translucent gradient over the busy scene's left half, and an opaque background:
/// destinations of every value for the blends.
fn blend_backdrop<T>(hdr: bool) -> Vec<DrawOp<T>> {
    let mut ops = busy(W, H, hdr);
    ops.push(DrawOp::Solid {
        dst: rect(0, 0, W / 2, H),
        damage: vec![full(W, H)],
        color: premultiplied(20, 20, 20, 160),
    });
    ops
}

/// The blended paints of the blend tests: a solid, a rounded fill (SDF), a gradient and a
/// glow (a shadow), each at α = 0 (a light), translucent and opaque, in `mode`.
fn blended_paints<T>(mode: BlendMode, y: i32) -> Vec<DrawOp<T>> {
    let mut ops = Vec::new();
    let colors = [
        Premultiplied([0.25, 0.125, 0.0, 0.0]),
        premultiplied(200, 100, 50, 128),
        premultiplied(60, 180, 240, 255),
    ];
    for (i, color) in colors.into_iter().enumerate() {
        let x = 4 + i as i32 * 84;
        let solid = DrawOp::Solid {
            dst: rect(x, y, x + 20, y + 30),
            damage: vec![full(W, H)],
            color,
        };
        let fill = DrawOp::Sdf {
            shape: SdfShape::Fill {
                shape: RoundedRect {
                    rect: frect(
                        f64::from(x) + 22.5,
                        f64::from(y) + 0.5,
                        f64::from(x) + 44.5,
                        f64::from(y) + 29.5,
                    ),
                    radii: CornerRadii::uniform(5.0),
                },
                color,
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![full(W, H)],
        };
        let [r, g, b, a] = color.0;
        let straight = |v: f32| if a > 0.0 { v / a } else { v };
        let gradient = Gradient::new(
            GradientShape::Linear {
                from: Point::new(f64::from(x) + 46.0, 0.0),
                to: Point::new(f64::from(x) + 64.0, 0.0),
            },
            &[
                GradientStop {
                    offset: 0.0,
                    color: Straight([straight(r), straight(g), straight(b), a]),
                },
                GradientStop {
                    offset: 1.0,
                    color: Straight([0.1, 0.9, 0.3, a.max(0.5)]),
                },
            ],
        )
        .expect("a gradient");
        let paint = DrawOp::Paint {
            shape: RoundedRect {
                rect: frect(
                    f64::from(x) + 46.0,
                    f64::from(y),
                    f64::from(x) + 64.0,
                    f64::from(y) + 30.0,
                ),
                radii: CornerRadii::SQUARE,
            },
            paint: Paint::Gradient(gradient),
            map: Homography::identity(),
            clip: None,
            damage: vec![full(W, H)],
        };
        let glow = DrawOp::Sdf {
            shape: SdfShape::Shadow {
                shape: RoundedRect {
                    rect: frect(
                        f64::from(x) + 68.0,
                        f64::from(y) + 6.0,
                        f64::from(x) + 76.0,
                        f64::from(y) + 24.0,
                    ),
                    radii: CornerRadii::uniform(3.0),
                }
                .spread(2.0),
                sigma: 3.0,
                color,
                cutout: None,
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![full(W, H)],
        };
        for op in [solid, fill, paint, glow] {
            ops.push(DrawOp::Blended {
                blend: mode,
                op: Box::new(op),
            });
        }
    }
    ops
}

const MODES: [BlendMode; 4] = [
    BlendMode::Normal,
    BlendMode::Add,
    BlendMode::Screen,
    BlendMode::Multiply,
];

/// L3: the four blend modes over the scene (opaque; the multiply's second draw left out),
/// of lights (α = 0), translucent and opaque paints over translucent and opaque parts of
/// the scene, on an SDR and an HDR output (the HDR scene's values past 1, as the formula
/// has them).
#[test]
fn blends_over_the_scene_match_the_cpu_reference() {
    let env = GpuTestEnv::new("blends_over_the_scene_match_the_cpu_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    for hdr in [false, true] {
        let pair = draw_both(&env, &second, &mut renderer, hdr, |gpu, cpu| {
            fn draw<T>(c: &mut dyn Canvas<T>, hdr: bool) {
                for op in blend_backdrop(hdr) {
                    c.record(op);
                }
                for (i, mode) in MODES.into_iter().enumerate() {
                    for op in blended_paints(mode, 2 + i as i32 * 31) {
                        c.record(op);
                    }
                }
            }
            draw(gpu, hdr);
            draw(cpu, hdr);
        });
        let name = if hdr { "blends (HDR)" } else { "blends" };
        failures.extend(within(&env, name, &pair, Tolerance::EDGED, 2).err());
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// L3: the blend modes in a layer (an isolated group: its pixels start transparent, so the
/// multiply draws both its parts and add keeps the layer's alpha), over transparent (α = 0)
/// and translucent pixels of the layer, as the CPU reference draws them from transparent
/// black.
#[test]
fn blends_in_a_layer_match_the_cpu_reference() {
    let env = GpuTestEnv::new("blends_in_a_layer_match_the_cpu_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let size = support::buffer_size(W, H);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, size)
        .expect("a layer");
    fn ops<T>() -> Vec<DrawOp<T>> {
        let mut ops = vec![DrawOp::Solid {
            dst: rect(0, 0, W, H / 2),
            damage: vec![full(W, H)],
            color: premultiplied(90, 150, 210, 140),
        }];
        for (i, mode) in MODES.into_iter().enumerate() {
            ops.extend(blended_paints(mode, 2 + i as i32 * 31));
        }
        ops
    }
    renderer.draw_layer(&layer, ops()).expect("queued");
    let buffer = env.buffers().allocate_default(
        env.device(),
        W as u32,
        H as u32,
        Fourcc::ARGB8888,
        GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(DrawOp::Texture {
        tex: layer.clone(),
        draw: support::one_to_one(W, H, full(W, H)),
        damage: vec![full(W, H)],
        blend: false,
    });
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    let actual = target_image(&second, &buffer);
    let mut cpu = RefFrame::new(W as u32, H as u32, Fourcc::ARGB8888);
    for op in ops() {
        cpu.record(op);
    }
    let expected = cpu.finish(&EncodeDamage::Full, None);
    let result = check_within(
        &env,
        "blends in a layer",
        &expected,
        &actual,
        Tolerance::EDGED,
    );
    drop((scene, backdrops, target, layer));
    assert_matches(result.err().into_iter().collect());
    drop((renderer, second));
    env.finish();
}

/// A 24x16 premultiplied image of four colored quarters and a translucent column.
fn image() -> Image8 {
    Image8::from_fn(24, 16, Fourcc::ARGB8888, |x, y| {
        if x >= 20 {
            return [60, 60, 60, 128];
        }
        match (x < 10, y < 8) {
            (true, true) => [220, 40, 40, 255],
            (false, true) => [40, 200, 60, 255],
            (true, false) => [50, 70, 230, 255],
            (false, false) => [230, 220, 60, 255],
        }
    })
}

/// The fills of the paint test, with the image as `tex`: linear gradients of 8 stops (a
/// hard edge among them) and of 2, a radial one; the image stretched over a node's box,
/// tiled from a window's corner and covering from the screen's origin (each frame the image
/// is fixed to), one of them turned.
fn paint_ops<T: Clone>(tex: &T) -> Vec<DrawOp<T>> {
    let mut ops = vec![DrawOp::Clear {
        color: premultiplied(30, 30, 40, 255),
        at: vec![full(W, H)],
    }];
    let stops: Vec<GradientStop> = (0..8)
        .map(|i| GradientStop {
            offset: [0.0, 0.1, 0.3, 0.3, 0.5, 0.7, 0.9, 1.0][i],
            color: Straight([
                (i % 3) as f32 / 2.0,
                ((i + 1) % 4) as f32 / 3.0,
                (7 - i) as f32 / 7.0,
                0.4 + i as f32 * 0.08,
            ]),
        })
        .collect();
    let shape = |l, t, r, b, radius| RoundedRect {
        rect: frect(l, t, r, b),
        radii: CornerRadii::uniform(radius),
    };
    let paint = |shape: RoundedRect, paint: Paint<T>, map| DrawOp::Paint {
        shape,
        paint,
        map,
        clip: None,
        damage: vec![full(W, H)],
    };
    let linear = Gradient::new(
        GradientShape::Linear {
            from: Point::new(4.0, 4.0),
            to: Point::new(84.0, 60.0),
        },
        &stops,
    )
    .expect("a gradient");
    ops.push(paint(
        shape(4.0, 4.0, 84.0, 60.0, 10.0),
        Paint::Gradient(linear),
        Homography::identity(),
    ));
    let radial = Gradient::new(
        GradientShape::Radial {
            center: Point::new(120.0, 30.0),
            radius: 28.0,
        },
        &stops[2..6],
    )
    .expect("a gradient");
    ops.push(paint(
        shape(90.5, 4.5, 150.5, 59.5, 6.0),
        Paint::Gradient(radial),
        Homography::identity(),
    ));
    let two = Gradient::new(
        GradientShape::Linear {
            from: Point::new(160.0, 0.0),
            to: Point::new(160.0, 60.0),
        },
        &[stops[0], stops[7]],
    )
    .expect("a gradient");
    let turn = Affine2::rotation(-0.4)
        .about(Point::new(200.0, 32.0))
        .homography();
    ops.push(paint(
        shape(160.0, 8.0, 240.0, 56.0, 8.0),
        Paint::Gradient(two),
        turn,
    ));
    let sampling = Sampling {
        src: Rect::from_edges(0.0, 0.0, 24.0, 16.0).expect("a rect"),
        uv_transform: Transform::Normal,
        y_invert: false,
    };
    // Over black: the shape is opaque where the image is clear, and past its copy.
    ops.push(paint(
        shape(4.0, 20.0, 60.0, 60.0, 9.0),
        Paint::Image {
            tex: tex.clone(),
            image: ImagePaint {
                sampling,
                copy: frect(10.0, 14.0, 54.0, 50.0),
                anchor: ImageAnchor::Shape,
                tile: false,
                over_black: true,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
            },
        },
        Homography::identity(),
    ));
    let image_size = Size::new(24.0, 16.0).expect("a size");
    let fills = [
        // Fixed to the node's own box, stretched.
        (
            shape(4.0, 68.0, 64.0, 124.0, 6.0),
            frect(4.0, 68.0, 64.0, 124.0),
            ImageFit::Stretch,
            Filter::Linear,
        ),
        // Fixed to its window (from 70, 64), tiled.
        (
            shape(74.0, 70.0, 150.0, 124.0, 0.0),
            frect(70.0, 64.0, 160.0, 128.0),
            ImageFit::Tile,
            Filter::Nearest,
        ),
        // Fixed to the screen, covering it.
        (
            shape(160.0, 66.0, 250.0, 124.0, 12.0),
            frect(0.0, 0.0, f64::from(W), f64::from(H)),
            ImageFit::Cover,
            Filter::Linear,
        ),
    ];
    for (shape, frame, fit, filter) in fills {
        let (copy, tile) = fit.place(frame, image_size);
        let image = ImagePaint {
            sampling,
            copy,
            anchor: ImageAnchor::Shape,
            tile,
            over_black: false,
            tint: Premultiplied([0.9; 4]),
            filter,
        };
        ops.push(paint(
            shape,
            Paint::Image {
                tex: tex.clone(),
                image,
            },
            Homography::identity(),
        ));
    }
    // Fixed to the screen, tiled, under a turned shape: the image stays where the screen has
    // it (ADR-031 decision 38).
    let (copy, tile) =
        ImageFit::Tile.place(frect(0.0, 0.0, f64::from(W), f64::from(H)), image_size);
    ops.push(paint(
        shape(196.0, 68.0, 244.0, 120.0, 4.0),
        Paint::Image {
            tex: tex.clone(),
            image: ImagePaint {
                sampling,
                copy,
                anchor: ImageAnchor::Target,
                tile,
                over_black: false,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
            },
        },
        Affine2::rotation(0.35)
            .about(Point::new(220.0, 94.0))
            .homography(),
    ));
    ops
}

/// The pixels whose centers lie at least 1.5 px inside `shape` mapped by `map`.
fn inside(
    shape: &Rect<f64, Framebuffer>,
    map: &Homography<Framebuffer, Framebuffer>,
) -> Vec<(u32, u32)> {
    let back = map.inverse().expect("an inverse");
    (0..H as u32)
        .flat_map(|y| (0..W as u32).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let p = back
                .map(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5))
                .expect("mapped");
            p.x() > shape.left() + 1.5
                && p.x() < shape.right() - 1.5
                && p.y() > shape.top() + 1.5
                && p.y() < shape.bottom() - 1.5
        })
        .collect()
}

/// L3: an image fixed to the target (a window's, the screen's) shows the same image at each
/// pixel while its shape's map moves it by 1 px, scales or turns it over the image; one fixed
/// to the shape moves with it; each as the CPU reference draws it (ADR-031 decision 38).
#[test]
fn an_image_fixed_to_the_target_stays_under_its_shapes_map() {
    let env = GpuTestEnv::new("an_image_fixed_to_the_target_stays_under_its_shapes_map");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    // 24 x 16 texels, each its own color.
    let img = Image8::from_fn(24, 16, Fourcc::ARGB8888, |x, y| {
        [(x * 10) as u8, (y * 15) as u8, ((x + y) * 6) as u8, 255]
    });
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(24, 16),
            img.stride,
            &img.bytes,
        )
        .expect("a texture");
    renderer.flush_uploads().expect("the upload");
    let reference = RefTexture { image: img };
    let shape = frect(30.0, 20.0, 90.0, 60.0);
    let center = Point::new(60.0, 40.0);
    let maps = [
        ("still", Homography::identity()),
        ("moved", Affine2::translation(1.0, 0.0).homography()),
        (
            "scaled",
            Affine2::scaling(1.25, 1.25).about(center).homography(),
        ),
        ("turned", Affine2::rotation(0.3).about(center).homography()),
    ];
    fn op<T>(
        tex: T,
        shape: Rect<f64, Framebuffer>,
        anchor: ImageAnchor,
        map: Homography<Framebuffer, Framebuffer>,
    ) -> Vec<DrawOp<T>> {
        let image = ImagePaint {
            sampling: Sampling {
                src: Rect::from_edges(0.0, 0.0, 24.0, 16.0).expect("a rect"),
                uv_transform: Transform::Normal,
                y_invert: false,
            },
            // 4 px a texel, bilinear: a turned shape's nearest texel would flip between the
            // GPU and the CPU where a pixel center lies on a texel's edge.
            copy: frect(0.0, 0.0, 96.0, 64.0),
            anchor,
            tile: false,
            over_black: false,
            tint: Premultiplied([1.0; 4]),
            filter: Filter::Linear,
        };
        vec![
            DrawOp::Clear {
                color: premultiplied(30, 30, 40, 255),
                at: vec![full(W, H)],
            },
            DrawOp::Paint {
                shape: RoundedRect {
                    rect: shape,
                    radii: CornerRadii::SQUARE,
                },
                paint: Paint::Image { tex, image },
                map,
                clip: None,
                damage: vec![full(W, H)],
            },
        ]
    }
    let mut failures = Vec::new();
    for anchor in [ImageAnchor::Target, ImageAnchor::Shape] {
        let mut shown = Vec::new();
        for (name, map) in &maps {
            let pair = draw_both(&env, &second, &mut renderer, false, |gpu, cpu| {
                for o in op(Either::Gpu(texture.clone()), shape, anchor, *map) {
                    gpu.record(o.map_textures(Either::gpu));
                }
                for o in op(Either::Cpu(reference.clone()), shape, anchor, *map) {
                    cpu.record(o.map_textures(Either::cpu));
                }
            });
            let name = format!("{anchor:?}-{name}");
            failures.extend(within(&env, &name, &pair, Tolerance::EDGED, 2).err());
            let Pair::Eight(_, gpu) = pair else {
                unreachable!("an 8-bit target")
            };
            shown.push(gpu);
        }
        let still = inside(&shape, &maps[0].1);
        for ((name, map), gpu) in maps.iter().zip(&shown).skip(1) {
            let cells: Vec<_> = inside(&shape, map)
                .into_iter()
                .filter(|p| still.contains(p))
                .collect();
            assert!(cells.len() > 1000, "{name}: {} pixels", cells.len());
            let same = |&&(x, y): &&(u32, u32)| {
                let (a, b) = (gpu.rgba(x, y), shown[0].rgba(x, y));
                (0..4).all(|c| a[c].abs_diff(b[c]) <= 1)
            };
            let differ = cells.iter().filter(|p| !same(p)).count();
            match anchor {
                ImageAnchor::Target => {
                    if differ > 0 {
                        failures.push(format!(
                            "{anchor:?}-{name}: {differ} of {} pixels moved",
                            cells.len()
                        ));
                    }
                }
                ImageAnchor::Shape => {
                    if differ * 8 <= cells.len() {
                        failures.push(format!(
                            "{anchor:?}-{name}: only {differ} of {} pixels moved",
                            cells.len()
                        ));
                    }
                }
            }
        }
    }
    drop(texture);
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// L3: the gradient and image fills as the CPU reference draws them.
#[test]
fn gradients_and_images_match_the_cpu_reference() {
    let env = GpuTestEnv::new("gradients_and_images_match_the_cpu_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let img = image();
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(24, 16),
            img.stride,
            &img.bytes,
        )
        .expect("a texture");
    renderer.flush_uploads().expect("the upload");
    let reference = RefTexture { image: img };
    let pair = draw_both(&env, &second, &mut renderer, false, |gpu, cpu| {
        for op in paint_ops(&Either::Gpu(texture.clone())) {
            gpu.record(op.map_textures(Either::gpu));
        }
        for op in paint_ops(&Either::Cpu(reference.clone())) {
            cpu.record(op.map_textures(Either::cpu));
        }
    });
    let result = within(&env, "gradients and images", &pair, Tolerance::EDGED, 2);
    drop(texture);
    assert_matches(result.err().into_iter().collect());
    drop((renderer, second));
    env.finish();
}

/// The decoded paints of G4-4's L3: the image read as sRGB on BT.2020 (a decode that is
/// not the blend space's) on a quad and on a plane, each in every mode over the blend
/// backdrop.
fn decoded_blends<T: Clone>(tex: &T) -> Vec<DrawOp<T>> {
    let decode = SurfaceDecode::from_state(&SurfaceColorState {
        description: Some(
            ImageDescription::parametric(ParametricParams {
                tf: Some(Tf::Srgb),
                primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
                ..Default::default()
            })
            .expect("a description"),
        ),
        representation: Representation::default(),
        format: BufferFormat::Unorm8Rgb,
    })
    .expect("a decode");
    let color = TextureColor::decoded(decode, None);
    let src =
        Rect::<f64, koke_geom::Buffer>::from_edges(0.0, 0.0, 24.0, 16.0).expect("a rectangle");
    let mut ops = blend_backdrop(false);
    for (i, mode) in MODES.into_iter().enumerate() {
        let y = 2 + i as i32 * 31;
        let texture = DrawOp::Texture {
            tex: tex.clone(),
            draw: TextureDraw {
                src,
                dst: rect(4, y, 52, y + 30),
                uv_transform: Transform::Normal,
                y_invert: false,
                alpha: 0.75,
                filter: Filter::Linear,
                color,
                added_rows: 0,
            },
            damage: vec![full(W, H)],
            blend: true,
        };
        let plane = DrawOp::Plane {
            tex: tex.clone(),
            draw: PlaneDraw {
                sampling: Sampling {
                    src,
                    uv_transform: Transform::Normal,
                    y_invert: false,
                },
                place: PlanePlace::at(frect(100.5, f64::from(y) + 0.5, 150.5, f64::from(y) + 29.5)),
                tint: Premultiplied([0.8; 4]),
                filter: Filter::Linear,
                color,
            },
            damage: vec![full(W, H)],
        };
        for op in [texture, plane] {
            ops.push(DrawOp::Blended {
                blend: mode,
                op: Box::new(op),
            });
        }
    }
    ops
}

/// L3 (G4-4 (a), cp-m6-3-review): a texture and a plane that decode their samples, in each
/// blend mode over translucent and opaque parts of the scene, as the CPU reference draws
/// them (none of them is dropped).
#[test]
fn decoded_textures_and_planes_blend_as_the_cpu_reference() {
    let env = GpuTestEnv::new("decoded_textures_and_planes_blend_as_the_cpu_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let img = image();
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(24, 16),
            img.stride,
            &img.bytes,
        )
        .expect("a texture");
    renderer.flush_uploads().expect("the upload");
    let reference = RefTexture { image: img };
    let pair = draw_both(&env, &second, &mut renderer, false, |gpu, cpu| {
        for op in decoded_blends(&Either::Gpu(texture.clone())) {
            gpu.record(op.map_textures(Either::gpu));
        }
        for op in decoded_blends(&Either::Cpu(reference.clone())) {
            cpu.record(op.map_textures(Either::cpu));
        }
    });
    let result = within(&env, "decoded blends", &pair, Tolerance::EDGED, 2);
    drop(texture);
    assert_matches(result.err().into_iter().collect());
    drop((renderer, second));
    env.finish();
}

/// L3: a shadow spread past its box (and drawn under it), and glows (colored shadows added
/// and screened) over the busy scene, as the CPU reference draws them.
#[test]
fn spread_shadows_and_glows_match_the_cpu_reference() {
    let env = GpuTestEnv::new("spread_shadows_and_glows_match_the_cpu_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    fn ops<T>() -> Vec<DrawOp<T>> {
        let mut ops = busy(W, H, false);
        let window = RoundedRect {
            rect: frect(30.0, 30.0, 110.0, 100.0),
            radii: CornerRadii::uniform(8.0),
        };
        let shadow = |shape: RoundedRect, sigma, color, cutout| DrawOp::Sdf {
            shape: SdfShape::Shadow {
                shape,
                sigma,
                color,
                cutout,
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![full(W, H)],
        };
        ops.push(shadow(
            window.spread(6.0),
            5.0,
            premultiplied(0, 0, 0, 120),
            Some(window),
        ));
        ops.push(shadow(
            window.spread(-4.0),
            2.0,
            premultiplied(0, 0, 0, 200),
            Some(window),
        ));
        let glow = RoundedRect {
            rect: frect(150.0, 40.0, 220.0, 90.0),
            radii: CornerRadii::uniform(10.0),
        };
        for (mode, by) in [(BlendMode::Add, 4.0), (BlendMode::Screen, 10.0)] {
            ops.push(DrawOp::Blended {
                blend: mode,
                op: Box::new(shadow(
                    glow.spread(by),
                    6.0,
                    premultiplied(80, 180, 255, 0),
                    None,
                )),
            });
        }
        ops
    }
    let pair = draw_both(&env, &second, &mut renderer, false, |gpu, cpu| {
        for op in ops() {
            gpu.record(op);
        }
        for op in ops() {
            cpu.record(op);
        }
    });
    let result = within(&env, "spread shadows and glows", &pair, Tolerance::EDGED, 2);
    assert_matches(result.err().into_iter().collect());
    drop((renderer, second));
    env.finish();
}

/// A device of its own on the test device's node, counted in `census`, whose validation
/// messages go to the test device's diagnostics.
fn own_device(env: &GpuTestEnv, census: &Census) -> GpuDevice {
    GpuDevice::open_with_diagnostics(
        DeviceOptions {
            node: env.device().info().render_node,
            census: census.clone(),
            validation: Validation::CoreAndSync,
            max_in_flight: NonZeroU32::new(4).expect("4"),
            epoch: DeviceEpoch::FIRST,
            timeline_from: GpuPoint::ZERO,
        },
        Arc::clone(&env.device().diagnostics()),
    )
    .expect("a device of the test's own")
}

/// One frame of a glass over the busy scene on `renderer`'s device: the GPU's image.
fn glass_frame(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    backdrops: &mut Backdrops,
    glass: &Glass,
) -> Result<Image8, RenderError> {
    let buffer = env.buffers().allocate_default(
        env.device(),
        W as u32,
        H as u32,
        Fourcc::ARGB8888,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H))?;
    let mut frame = renderer.frame(&mut scene, backdrops, &target);
    for op in busy(W, H, false) {
        frame.record(op);
    }
    let key = frame.glass(glass, &[]);
    frame.record(DrawOp::Backdrop {
        key,
        dst: glass.region,
        damage: vec![full(W, H)],
    });
    wait(&frame.finish(EncodeDamage::Full, &sdr())?);
    Ok(target_image(second, &buffer))
}

/// L2 (m6-plan 4.9, ADR-021): the blur's pipelines and its chain's images belong to the
/// renderer's generation and its output's backdrops. A device lost mid-frame refuses the
/// frame; the next generation's renderer (a new device) builds every pipeline again, its
/// new backdrops blur the glass anew (they keep nothing of the lost table), the image is
/// the CPU reference's, and the lost device's census is back to nothing once its renderer
/// and backdrops are gone.
#[test]
fn the_blur_is_built_again_after_a_device_loss() {
    let env = GpuTestEnv::new("the_blur_is_built_again_after_a_device_loss");
    let second = env.second_device();
    let glass = Glass {
        id: GlassId(1),
        context: 0,
        region: rect(40, 20, 200, 110),
        filter: BlurFilter::new(12.0),
    };
    let census = Census::default();
    let lost = own_device(&env, &census);
    {
        let mut renderer = Renderer::new(&lost).expect("a renderer");
        let mut backdrops = Backdrops::new();
        glass_frame(&env, &second, &mut renderer, &mut backdrops, &glass).expect("a frame");
        assert!(
            effect_cache(&lost).0 > 0,
            "the chain's and the glass's images"
        );
        inject_loss_at_submission(&lost, 1);
        let mut again = glass;
        again.region = rect(41, 20, 201, 110);
        let refused = glass_frame(&env, &second, &mut renderer, &mut backdrops, &again);
        assert!(refused.is_err(), "the lost device refuses the frame");
        assert_eq!(backdrops.glass_stats().runs, 2);
    }
    assert!(
        lost.destroy().is_ok(),
        "nothing of the lost generation holds its device"
    );

    let mut renderer = Renderer::new(env.device()).expect("the next generation's renderer");
    let mut backdrops = Backdrops::new();
    let actual =
        glass_frame(&env, &second, &mut renderer, &mut backdrops, &glass).expect("a frame");
    assert_eq!(backdrops.glass_stats().runs, 1, "blurred anew");
    let mut cpu = RefFrame::new(W as u32, H as u32, Fourcc::ARGB8888);
    for op in busy(W, H, false) {
        cpu.record(op);
    }
    let key = cpu.capture(glass.region, BackdropEffect::Blur(glass.filter));
    cpu.record(DrawOp::Backdrop {
        key,
        dst: glass.region,
        damage: vec![full(W, H)],
    });
    let expected = cpu.finish(&EncodeDamage::Full, None);
    let result = check_within(
        &env,
        "after the loss",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    drop((backdrops, renderer));
    assert_matches(result.err().into_iter().collect());
    drop(second);
    env.finish();
}

/// The chain's and the glasses' images are EffectCache, and go with the output's backdrops;
/// a glass reused draws its kept blur without new images.
#[test]
fn the_blur_images_are_effect_cache_and_go_with_the_backdrops() {
    let mut env = GpuTestEnv::new("the_blur_images_are_effect_cache_and_go_with_the_backdrops");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let glass = Glass {
        id: GlassId(1),
        context: 0,
        region: rect(40, 20, 200, 110),
        filter: BlurFilter::new(12.0),
    };
    // A warm-up of the same frame, its backdrops gone: the baseline holds the device's
    // steady state (its latest fence, the allocator's empty block).
    let mut warm_up = Backdrops::new();
    glass_frame(&env, &second, &mut renderer, &mut warm_up, &glass).expect("a frame");
    drop(warm_up);
    let baseline = env.baseline();
    let mut backdrops = Backdrops::new();
    let first = glass_frame(&env, &second, &mut renderer, &mut backdrops, &glass).expect("a frame");
    let images = effect_cache(env.device());
    assert_eq!(
        images.0, 4,
        "levels 1 to 3 of the chain and the glass's level 4: {images:?}"
    );
    let again = glass_frame(&env, &second, &mut renderer, &mut backdrops, &glass).expect("a frame");
    assert_eq!(backdrops.glass_stats().reuses, 1);
    assert_eq!(effect_cache(env.device()), images, "no new image");
    assert_eq!(first, again, "the kept blur draws the same");
    drop(backdrops);
    env.assert_back_to(&baseline);
    drop((renderer, second));
    env.finish();
}

/// What a frame of [`kept_glass_frame`] asks of its glass.
#[derive(Copy, Clone, Debug)]
enum Ask {
    /// A blur ([`FrameRecorder::glass`]: an earlier one if it applies, else a new one).
    Blur,
    /// The blur the output's backdrops kept of it ([`FrameRecorder::glass_kept`]), told
    /// whether what lies under it changed.
    Kept { changed_below: bool },
}

/// What lies under [`kept_glass_frame`]'s glass: the busy scene and, if `changed`, an opaque
/// white block within the glass.
fn under_the_glass<T>(changed: bool) -> Vec<DrawOp<T>> {
    let mut ops = busy(W, H, false);
    if changed {
        ops.push(DrawOp::Solid {
            dst: rect(70, 40, 110, 80),
            damage: vec![full(W, H)],
            color: premultiplied(255, 255, 255, 255),
        });
    }
    ops
}

/// One frame of a glass over [`under_the_glass`] on `renderer`'s device, its glass asked as
/// `ask`, drawn and told drawn: the GPU's image, and the CPU reference's with the glass
/// blurred anew; `None` if no kept blur was served.
fn kept_glass_frame(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    backdrops: &mut Backdrops,
    glass: &Glass,
    changed: bool,
    ask: Ask,
) -> Option<(Image8, Image8)> {
    let buffer = env.buffers().allocate_default(
        env.device(),
        W as u32,
        H as u32,
        Fourcc::ARGB8888,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut frame = renderer.frame(&mut scene, backdrops, &target);
    for op in under_the_glass(changed) {
        frame.record(op);
    }
    let key = match ask {
        Ask::Blur => frame.glass(glass, &[]),
        Ask::Kept { changed_below } => frame.glass_kept(glass, changed_below)?,
    };
    frame.record(DrawOp::Backdrop {
        key: key.clone(),
        dst: glass.region,
        damage: vec![full(W, H)],
    });
    frame.glass_drawn(&key);
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    let mut cpu = RefFrame::new(W as u32, H as u32, Fourcc::ARGB8888);
    for op in under_the_glass(changed) {
        cpu.record(op);
    }
    let key = cpu.capture(glass.region, BackdropEffect::Blur(glass.filter));
    cpu.record(DrawOp::Backdrop {
        key,
        dst: glass.region,
        damage: vec![full(W, H)],
    });
    Some((
        target_image(second, &buffer),
        cpu.finish(&EncodeDamage::Full, None),
    ))
}

/// The pixels of `image` within `r`.
fn crop(image: &Image8, r: Rect<i32, Framebuffer>) -> Image8 {
    Image8::from_fn(r.width() as u32, r.height() as u32, image.format, |x, y| {
        image.rgba(r.left() as u32 + x, r.top() as u32 + y)
    })
}

/// Judgment-log 134 (J-10043): a glass its caller does not let blur anew draws the blur the
/// output's backdrops kept of it. After a change under it (`changed_below`), the frame draws
/// the earlier blur as the GPU drew it (not one of the changed scene), counts it as kept and
/// not as blurred, and the glass is stale; the next frame that lets it blur, though told of
/// no change below, blurs it anew (a stale glass's blur is not reused), as the CPU reference
/// blurs the changed scene, and the glass is no longer stale.
#[test]
fn a_glass_kept_after_a_change_below_draws_its_earlier_blur() {
    let env = GpuTestEnv::new("a_glass_kept_after_a_change_below_draws_its_earlier_blur");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let glass = Glass {
        id: GlassId(1),
        context: 0,
        region: rect(40, 20, 200, 110),
        filter: BlurFilter::new(12.0),
    };
    let mut backdrops = Backdrops::new();
    let mut failures = Vec::new();
    let (first, _) = kept_glass_frame(
        &env,
        &second,
        &mut renderer,
        &mut backdrops,
        &glass,
        false,
        Ask::Blur,
    )
    .expect("a frame");
    let (kept, changed) = kept_glass_frame(
        &env,
        &second,
        &mut renderer,
        &mut backdrops,
        &glass,
        true,
        Ask::Kept {
            changed_below: true,
        },
    )
    .expect("the glass's kept blur");
    let inside = |image: &Image8| crop(image, glass.region);
    failures.extend(
        compare(&inside(&first), &inside(&kept), Tolerance::Exact)
            .err()
            .map(|d| format!("the kept blur is the first frame's: {d:?}")),
    );
    if compare(&inside(&changed), &inside(&kept), Tolerance::FILTERED).is_ok() {
        failures.push("the kept blur is not one of the changed scene".to_owned());
    }
    let stats = backdrops.glass_stats();
    if (stats.runs, stats.kept, stats.reuses) != (1, 1, 0) {
        failures.push(format!("blurred once, drawn kept once: {stats:?}"));
    }
    if backdrops.stale_glasses() != [(glass.id, 1)] {
        failures.push(format!("stale: {:?}", backdrops.stale_glasses()));
    }
    let (again, expected) = kept_glass_frame(
        &env,
        &second,
        &mut renderer,
        &mut backdrops,
        &glass,
        true,
        Ask::Blur,
    )
    .expect("a frame");
    failures
        .extend(check_within(&env, "blurred anew", &expected, &again, Tolerance::FILTERED).err());
    if backdrops.glass_stats().runs != 2 || !backdrops.stale_glasses().is_empty() {
        failures.push(format!(
            "blurred anew, no longer stale: {:?}, {:?}",
            backdrops.glass_stats(),
            backdrops.stale_glasses()
        ));
    }
    drop((backdrops, renderer));
    assert_matches(failures);
    drop(second);
    env.finish();
}

/// A 40x30 mask of a bent window's glass: covered but for a hole where the window's opaque
/// content lies, and a translucent band.
fn glass_mask() -> Image8 {
    Image8::from_fn(40, 30, Fourcc::ARGB8888, |x, y| {
        if (12..28).contains(&x) && (10..22).contains(&y) {
            return [0; 4];
        }
        if y < 4 {
            return [128, 128, 128, 128];
        }
        [255; 4]
    })
}

/// The mesh glasses of the L3 (the user's request of 2026-11-16): the busy scene's blur on a
/// wobbled patch and on a squeeze (into `into`), where the mask covers it, tinted, the mask's own
/// texture drawn over it on the same mesh.
fn mesh_glass_ops<T: Clone>(c: &mut dyn Canvas<T>, mask: &T, into: Option<Rect<f64, Framebuffer>>) {
    use koke_render::ops::{MeshDraw, MeshSurface, SqueezeLead};
    for op in busy(W, H, false) {
        c.record(op);
    }
    let window = frect(60.0, 20.0, 180.0, 110.0);
    let surface = match into {
        Some(into) => MeshSurface::squeeze(window, into, 0.3, SqueezeLead::Bottom),
        None => super::effects::wobbled(window, 6.0),
    };
    let draw = MeshDraw {
        sampling: Sampling {
            src: Rect::<f64, koke_geom::Buffer>::from_edges(0.0, 0.0, 40.0, 30.0).expect("a rect"),
            uv_transform: Transform::Normal,
            y_invert: false,
        },
        surface,
        size: Size::new(120.0, 90.0).expect("a size"),
        radii: CornerRadii::SQUARE,
        tint: Premultiplied([0.9; 4]),
        filter: Filter::Linear,
        adapt: None,
    };
    let bounds = draw
        .bounds()
        .and_then(|b| b.round_out().ok())
        .expect("bounds");
    let glass = Glass {
        id: GlassId(9),
        context: 0,
        region: bounds,
        filter: BlurFilter::new(6.0).with_multiply(Premultiplied([0.9, 0.95, 1.0, 1.0])),
    };
    let key = c.glass(&glass);
    c.record(DrawOp::MeshGlass {
        key,
        mask: mask.clone(),
        draw,
        damage: vec![full(W, H)],
    });
    c.record(DrawOp::Mesh {
        tex: mask.clone(),
        draw: MeshDraw {
            tint: Premultiplied([0.1, 0.1, 0.2, 0.25]),
            ..draw
        },
        damage: vec![full(W, H)],
    });
}

/// L3: a glass on a mesh (a bent window's glass while fx bends it) as the CPU reference draws
/// it: the blur of the scene at each pixel the mesh covers, times the mask through the mesh
/// (nothing in its hole, half in its band) and the tint; nothing outside the mesh.
#[test]
fn mesh_glasses_match_the_cpu_reference() {
    let env = GpuTestEnv::new("mesh_glasses_match_the_cpu_reference");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let img = glass_mask();
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            support::buffer_size(40, 30),
            img.stride,
            &img.bytes,
        )
        .expect("a texture");
    renderer.flush_uploads().expect("the upload");
    let reference = RefTexture { image: img };
    let mut failures = Vec::new();
    // The last lies a hair above the window's middle, 65, from which no f32 tells it.
    for (name, into) in [
        ("wobbled", None),
        ("squeezed", Some(frect(120.0, 124.0, 124.0, 128.0))),
        (
            "squeezed-beside",
            Some(frect(240.0, 65.0 - 2e-6, 240.0, 65.0 - 2e-6)),
        ),
    ] {
        let pair = draw_both(&env, &second, &mut renderer, false, |gpu, cpu| {
            let gpu_mask = Either::Gpu(texture.clone());
            let cpu_mask = Either::Cpu(reference.clone());
            mesh_glass_ops(&mut MappedCanvas(gpu, Either::gpu), &gpu_mask, into);
            mesh_glass_ops(&mut MappedCanvas(cpu, Either::cpu), &cpu_mask, into);
        });
        failures.extend(within(&env, name, &pair, Tolerance::EDGED, 2).err());
    }
    drop(texture);
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// A turned and tilted glass over the busy scene, whole or cut in four pieces that go on past
/// its box and share their edges, at an opacity of a half.
fn tilted_glass_ops<T>(c: &mut dyn Canvas<T>, cut: bool) {
    for op in busy(W, H, false) {
        c.record(op);
    }
    let map: Homography<Framebuffer, Framebuffer> = Homography::from_rows([
        [0.86, -0.42, 60.0],
        [0.4, 0.9, -18.0],
        [0.0007, 0.0004, 1.0],
    ]);
    let area = frect(40.0, 20.0, 170.0, 100.0);
    let key = c.glass(&Glass {
        id: GlassId(11),
        context: 0,
        region: full(W, H),
        filter: BlurFilter::new(6.0).with_multiply(Premultiplied([0.5; 4])),
    });
    let op = DrawOp::Glass {
        key,
        shape: RoundedRect {
            rect: area,
            radii: CornerRadii([12.0, 0.0, 20.0, 4.0]),
        },
        map,
        clip: None,
        damage: vec![full(W, H)],
    };
    if !cut {
        return c.record(op);
    }
    let (xs, ys) = ([30.0, 91.3, 180.0], [10.0, 47.7, 110.0]);
    let pieces = (0..4).map(|i| {
        let (x, y) = (i % 2, i / 2);
        let corner = |a: usize, b: usize| Point::new(xs[x + a], ys[y + b]);
        koke_render::ops::Piece {
            part: [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)],
            map,
        }
    });
    c.record(DrawOp::Pieces {
        op: Box::new(op),
        pieces: pieces.collect(),
    });
}

/// L3: a turned glass cut in pieces (what a client asked to be blurred, on a turned window) is
/// the glass it was, as the reference draws it: no line of the unblurred scene shows where two
/// pieces meet, and none is blurred twice.
#[test]
fn a_tilted_glass_in_pieces_is_the_whole_glass() {
    let env = GpuTestEnv::new("a_tilted_glass_in_pieces_is_the_whole_glass");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    let mut drawn = Vec::new();
    for (name, cut) in [("whole", false), ("in pieces", true)] {
        let pair = draw_both(&env, &second, &mut renderer, false, |gpu, cpu| {
            tilted_glass_ops(gpu, cut);
            tilted_glass_ops(cpu, cut);
        });
        failures.extend(within(&env, name, &pair, Tolerance::EDGED, 2).err());
        let Pair::Eight(_, gpu) = pair else {
            unreachable!("an SDR frame has 8 bits");
        };
        drawn.push(gpu);
    }
    failures.extend(
        // The interpolated coverage of an edge rounds otherwise in a piece's own triangles.
        compare(&drawn[0], &drawn[1], Tolerance::BLENDED)
            .err()
            .map(|d| format!("in pieces as whole: {d:?}")),
    );
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// A canvas of `Either` textures over a canvas of `U`'s, each texture mapped by its function.
struct MappedCanvas<'a, U>(&'a mut dyn Canvas<U>, fn(Either) -> U);

impl<U> Canvas<Either> for MappedCanvas<'_, U> {
    fn record(&mut self, op: DrawOp<Either>) {
        self.0.record(op.map_textures(self.1));
    }
    fn capture(&mut self, region: Rect<i32, Framebuffer>, effect: BackdropEffect) -> BackdropKey {
        self.0.capture(region, effect)
    }
    fn glass(&mut self, glass: &Glass) -> BackdropKey {
        self.0.glass(glass)
    }
}
