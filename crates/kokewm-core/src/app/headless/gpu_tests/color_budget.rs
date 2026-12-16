// SPDX-License-Identifier: GPL-3.0-or-later
//! `headless_color_budget` (m5b-plan E3, 6.4): what the color paths cost on the GPU, and
//! whether they make kokeWM miss more. `#[ignore]`d for its length (about 9.5 minutes) and
//! run without validation; `scripts/check-gpu.sh --tier full` runs it alone after the GPU
//! tests (`scripts/e2e-tiers.sh`'s `GPU_FULL_IGNORED`). It writes `result.txt` to its artifact
//! directory, and fails on a failed verdict.
//!
//! It takes both GPU slots, so that no other GPU test of the gates runs beside it (the
//! desktop's own GPU work it cannot hold off).
//!
//! The table (6.4's): koke-render's frames of the plan's load on DP-2's stand-in (3840x2160,
//! an HDR10 target of 203 cd/m² white on a 1000 cd/m² display), one rung of color paths added
//! at a time, alternating in blocks: a 4K video drawn as it is, decoded (PQ, BT.2020), as a
//! P010 buffer, adapted; two 1080p PQ windows decoded and then adapted; ten SDR windows
//! throughout; the output's capture plain and tone-mapped to SDR; and apart, a 4K window of
//! two surfaces adapted after their composite in a layer against each adapted alone. Each
//! path's cost is the difference of the medians of the rungs' GPU times; the full load (the
//! tone-mapped capture's rung) keeps to the budget's p99. The first frame of each rung (no
//! pipeline is made for it: the renderer makes them all at its start) and the renderer's
//! creation are recorded.
//!
//! The A/B (2.1 の 15, 6.4's rule; `testkit::color_ab`): kokeWM's headless backend with the
//! same load on a 3840x2160 output at 59.940 Hz (`color_ab::REFRESH_MHZ`: 60 Hz's class, its
//! phase against timers of whole seconds elsewhere on the machine crossing a frame in each
//! section; headless outputs are SDR: the video and the PQ
//! windows are adapted to SDR, and the capture's tone map is the table's alone), the video a
//! fullscreen-sized window drawing a new frame at each of its frame callbacks, the color paths
//! on (a P010 video in BT.2020 limited range, PQ; the windows PQ) and off (an XRGB8888 video,
//! nothing tagged) in turns after a warm-up, each setting measured for about 256 s. The
//! verdicts are the rule's, and that each setting took its paths.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use koke_color::ycbcr::{CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{
    AdaptTarget, BufferFormat, DisplayLuminance, ImageDescription, NamedPrimaries, Nits,
    OutputAdapt, OutputColor, ParametricParams, PrimariesParam, Representation, SurfaceColorState,
    SurfaceDecode, Tf,
};
use koke_geom::{Buffer, Framebuffer, Rect, Size, Transform};
use koke_gpu::ExportedDmabuf;
use koke_gpu::testing::{GpuTestEnv, TestBuffer};
use koke_render::ops::{DrawOp, Filter, TextureColor, TextureDraw};
use koke_render::reference::YcbcrPicture;
use koke_render::{
    Backdrops, EncodeDamage, EncodeDest, EncodeTarget, FrameTimes, OffscreenKind, PassTimes,
    Renderer, ShmFormat, Texture,
};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};
use wayland_protocols::wp::color_representation::v1::client::wp_color_representation_surface_v1::{
    Coefficients, Range,
};

use super::Session;
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::testkit::client::{
    ClientBuffer, ClientColorSurface, ClientImageDescription, ClientRepresentation,
    ClientRepresentationManager, ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane,
    ShmContents, TestClient,
};
use crate::testkit::color_ab::{self, FrameLine, Half, Verdict};
use crate::vk_smithay::formats::fourcc_to_gpu;

/// DP-2's stand-in.
const W: i32 = 3840;
const H: i32 = 2160;
/// The PQ windows' size, and the SDR windows'.
const PQ_WINDOW: (i32, i32) = (1920, 1080);
const SDR_WINDOW: (i32, i32) = (480, 320);
const SDR_WINDOWS: i32 = 10;
/// The table's frames of each rung: the warm-up, then blocks of each rung in turn.
const TABLE_WARM_UP: usize = 10;
const TABLE_BLOCKS: usize = 20;
const TABLE_BLOCK: usize = 10;
/// The A/B's warm-up and sections (6.4: 5 s of warm-up, at least 3600 frames over 60 s of
/// each setting; the rule's `color_ab::MIN_FRAMES` asks for 14400, about 256 s of each setting
/// in 8 sections of `color_ab::SECTION`; each section's first `color_ab::EDGE` is left out).
const WARM_UP: Duration = Duration::from_secs(5);
const SECTIONS: usize = 16;
/// The share of a setting's frames that must name its color paths.
const PATH_SHARE: f64 = 0.9;
/// `render_intent` perceptual.
const PERCEPTUAL: u32 = 0;

#[test]
#[ignore = "a timing measurement without validation (m5b-plan E3, 6.4): check-gpu.sh's full tier runs it"]
fn headless_color_budget() {
    let mut env = GpuTestEnv::for_timing("headless_color_budget");
    // Both GPU slots: no other GPU test of the machine's gates runs beside the measurement.
    let alone = koke_gpu::testing::GpuSlot::acquire();
    let mut result = String::from("headless_color_budget (m5b-plan E3, 6.4)\n");
    let mut verdicts = table(&env, &mut result);
    verdicts.extend(ab(&env, &mut result));
    let failed: Vec<&Verdict> = verdicts.iter().filter(|v| !v.passed).collect();
    result.insert_str(
        0,
        if failed.is_empty() {
            "passed\n"
        } else {
            "failed\n"
        },
    );
    for v in &verdicts {
        let _ = writeln!(
            result,
            "{} {}",
            if v.passed { "ok  " } else { "FAIL" },
            v.text
        );
    }
    let path = env.artifact_dir().join("result.txt");
    std::fs::write(&path, &result).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{result}");
    drop(alone);
    env.settle();
    env.finish();
    assert!(failed.is_empty(), "{failed:#?}; see {}", path.display());
}

fn nits(v: f64) -> Nits {
    Nits::new(v).expect("a luminance")
}

/// DP-2's HDR10 with SDR white at 203 cd/m² on a 1000 cd/m² display.
fn hdr10() -> OutputColor {
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    }
}

/// Its capture tone-mapped to SDR.
fn tone_mapped() -> OutputColor {
    OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    }
}

/// A PQ BT.2020 surface's decode, of RGB or of YCbCr (BT.2020, limited range) in 10 bits.
fn pq(ycbcr: bool) -> SurfaceDecode {
    let description = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
        ..Default::default()
    })
    .expect("a description");
    let (format, model) = if ycbcr {
        (
            BufferFormat::Ycbcr420(CodeDepth::Bits10),
            Some(YcbcrModel::new(
                YcbcrCoefficients::Bt2020,
                YcbcrRange::Limited,
            )),
        )
    } else {
        (BufferFormat::Unorm8Rgb, None)
    };
    SurfaceDecode::from_state(&SurfaceColorState {
        description: Some(description),
        representation: Representation {
            ycbcr: model,
            ..Representation::default()
        },
        format,
    })
    .expect("a decode")
}

/// The video's picture: a ramp with a fine pattern, chroma in steps.
fn picture() -> YcbcrPicture {
    YcbcrPicture::from_fn(
        (W as u32, H as u32),
        CodeDepth::Bits10,
        |x, y| (64 + (x * 3 + y * 5 + (x ^ y) % 17) % 876) as u16,
        |x, y| [(64 + (x / 7) % 896) as u16, (64 + (y / 5) % 896) as u16],
    )
    .expect("a picture")
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, Framebuffer> {
    Rect::from_edges(x, y, x + w, y + h).expect("a rect")
}

/// A texture of `w`x`h` drawn 1:1 at `dst`, with `color`.
fn draw(w: i32, h: i32, dst: Rect<i32, Framebuffer>, color: TextureColor) -> TextureDraw {
    TextureDraw {
        src: Rect::<f64, Buffer>::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a rect"),
        dst,
        uv_transform: Transform::Normal,
        y_invert: false,
        alpha: 1.0,
        filter: Filter::Linear,
        color,
        added_rows: 0,
    }
}

/// A rung of the table: what its frames draw.
#[derive(Copy, Clone, Debug)]
struct Rung {
    name: &'static str,
    /// The video's color: decoded, as P010, adapted.
    decode: bool,
    yuv: bool,
    adapt: bool,
    /// The PQ windows: decoded (else as they are), adapted.
    windows_decoded: bool,
    windows_adapted: bool,
    /// The output's capture, tone-mapped or plain (SDR clipped).
    capture: Option<bool>,
}

const RUNGS: [Rung; 8] = [
    Rung {
        name: "base",
        decode: false,
        yuv: false,
        adapt: false,
        windows_decoded: false,
        windows_adapted: false,
        capture: None,
    },
    Rung {
        name: "video decoded",
        decode: true,
        yuv: false,
        adapt: false,
        windows_decoded: false,
        windows_adapted: false,
        capture: None,
    },
    Rung {
        name: "video P010",
        decode: true,
        yuv: true,
        adapt: false,
        windows_decoded: false,
        windows_adapted: false,
        capture: None,
    },
    Rung {
        name: "video adapted",
        decode: true,
        yuv: true,
        adapt: true,
        windows_decoded: false,
        windows_adapted: false,
        capture: None,
    },
    Rung {
        name: "windows decoded",
        decode: true,
        yuv: true,
        adapt: true,
        windows_decoded: true,
        windows_adapted: false,
        capture: None,
    },
    Rung {
        name: "windows adapted",
        decode: true,
        yuv: true,
        adapt: true,
        windows_decoded: true,
        windows_adapted: true,
        capture: None,
    },
    Rung {
        name: "capture plain",
        decode: true,
        yuv: true,
        adapt: true,
        windows_decoded: true,
        windows_adapted: true,
        capture: Some(false),
    },
    Rung {
        name: "capture tone-mapped (the full load)",
        decode: true,
        yuv: true,
        adapt: true,
        windows_decoded: true,
        windows_adapted: true,
        capture: Some(true),
    },
];

/// The textures of the table's frames.
struct Textures {
    rgb_video: Texture,
    yuv_video: Texture,
    pq_window: Texture,
    sdr_window: Texture,
    _export: ExportedDmabuf,
}

impl Textures {
    fn new(renderer: &mut Renderer) -> Self {
        let pixels = |w: i32, h: i32, seed: u32| -> Vec<u8> {
            (0..(w * h) as u32)
                .flat_map(|i| {
                    let v = i.wrapping_mul(2_654_435_761).wrapping_add(seed);
                    [(v >> 8) as u8, (v >> 16) as u8, (v >> 24) as u8, 255]
                })
                .collect()
        };
        let mut upload = |w: i32, h: i32, seed| {
            renderer
                .texture_from_pixels(
                    ShmFormat::Argb8888,
                    Size::new(w, h).expect("a size"),
                    (w * 4) as u32,
                    &pixels(w, h, seed),
                )
                .expect("a texture")
        };
        let rgb_video = upload(W, H, 1);
        let pq_window = upload(PQ_WINDOW.0, PQ_WINDOW.1, 2);
        let sdr_window = upload(SDR_WINDOW.0, SDR_WINDOW.1, 3);
        let export = crate::vk_smithay::testing::export_ycbcr(
            renderer.gpu(),
            DrmFourcc::P010,
            DrmModifier::Linear,
            &picture(),
        );
        let planes = export.planes();
        let yuv_video = renderer
            .import_texture(&export.desc(&planes))
            .expect("the P010 texture");
        drop(planes);
        Self {
            rgb_video,
            yuv_video,
            pq_window,
            sdr_window,
            _export: export,
        }
    }
}

/// Where the PQ windows and the SDR windows are.
fn pq_windows() -> [Rect<i32, Framebuffer>; 2] {
    [
        rect(200, 200, PQ_WINDOW.0, PQ_WINDOW.1),
        rect(1600, 900, PQ_WINDOW.0, PQ_WINDOW.1),
    ]
}

fn sdr_windows() -> Vec<Rect<i32, Framebuffer>> {
    (0..SDR_WINDOWS)
        .map(|i| {
            rect(
                100 + 360 * i,
                120 + 160 * (i % 5),
                SDR_WINDOW.0,
                SDR_WINDOW.1,
            )
        })
        .collect()
}

/// The operations of a frame of `rung`.
fn rung_ops(rung: Rung, t: &Textures, target: AdaptTarget) -> Vec<DrawOp<Texture>> {
    let full = rect(0, 0, W, H);
    let mut ops = Vec::new();
    let video_decode = pq(rung.yuv);
    let video_adapt = rung
        .adapt
        .then(|| OutputAdapt::for_window(target, [&video_decode]));
    let video_color = if rung.decode {
        TextureColor::decoded(video_decode, video_adapt)
    } else {
        TextureColor::BLEND_SPACE
    };
    let video = draw(W, H, full, video_color);
    ops.push(if rung.yuv {
        DrawOp::TextureYuv {
            tex: t.yuv_video.clone(),
            draw: video,
            damage: vec![full],
            blend: false,
        }
    } else {
        DrawOp::Texture {
            tex: t.rgb_video.clone(),
            draw: video,
            damage: vec![full],
            blend: false,
        }
    });
    let window_decode = pq(false);
    let window_adapt = rung
        .windows_adapted
        .then(|| OutputAdapt::for_window(target, [&window_decode]));
    for dst in pq_windows() {
        let color = if rung.windows_decoded {
            TextureColor::decoded(window_decode, window_adapt)
        } else {
            TextureColor::BLEND_SPACE
        };
        ops.push(DrawOp::Texture {
            tex: t.pq_window.clone(),
            draw: draw(PQ_WINDOW.0, PQ_WINDOW.1, dst, color),
            damage: vec![dst],
            blend: true,
        });
    }
    for dst in sdr_windows() {
        ops.push(DrawOp::Texture {
            tex: t.sdr_window.clone(),
            draw: draw(SDR_WINDOW.0, SDR_WINDOW.1, dst, TextureColor::BLEND_SPACE),
            damage: vec![dst],
            blend: true,
        });
    }
    ops
}

/// The GPU times of a rung's frames, and its first frame's.
#[derive(Default)]
struct Times {
    first: Option<PassTimes>,
    frames: Vec<PassTimes>,
    unknown: usize,
}

impl Times {
    fn totals(&self) -> Vec<u64> {
        self.frames
            .iter()
            .map(|t| t.total().as_nanos() as u64)
            .collect()
    }

    fn median(&self) -> u64 {
        color_ab::percentile(&self.totals(), 50).unwrap_or(0)
    }
}

/// `v` ns in milliseconds.
fn ms(v: u64) -> String {
    format!("{:.3}", v as f64 / 1e6)
}

/// The difference of `a`'s median over `b`'s, in milliseconds.
fn delta(a: &Times, b: &Times) -> String {
    format!("{:+.3}", (a.median() as f64 - b.median() as f64) / 1e6)
}

/// The table: each rung's frames, and the layer's pair, in turn (see the module
/// documentation); writes it to `result` and returns the budget's verdict.
fn table(env: &GpuTestEnv, result: &mut String) -> Vec<Verdict> {
    let clock = MonotonicClock;
    let started = clock.now();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let created = clock.now().saturating_duration_since(started);
    let buffer = crate::vk_smithay::testing::render_buffer(
        env,
        W as u32,
        H as u32,
        DrmFourcc::Xrgb2101010,
        DrmModifier::Linear,
    );
    let planes = buffer.planes();
    let target = renderer
        .import_target(&buffer.desc(&planes))
        .expect("the HDR10 target");
    drop(planes);
    let size = Size::new(W, H).expect("a size");
    let mut scene = renderer.create_scene(size).expect("a scene");
    let mut backdrops = Backdrops::new();
    let capture = renderer
        .create_capture_image(size, fourcc_to_gpu(DrmFourcc::Xrgb8888))
        .expect("a capture image");
    let textures = Textures::new(&mut renderer);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, Size::new(W, H).expect("a size"))
        .expect("a layer");
    let output = hdr10();
    let plan = output.encode_plan();
    let adapt_target = output.adapt_target().expect("a target");

    // The layer's pair: the video and a PQ window adapted each, or composited in a layer
    // decoded and adapted once there (ADR-029 decision 23's D-2).
    let layer_ops = |layered: bool| -> (Vec<DrawOp<Texture>>, Vec<DrawOp<Texture>>) {
        let full = rect(0, 0, W, H);
        let (video_decode, window_decode) = (pq(true), pq(false));
        let adapt = OutputAdapt::for_window(adapt_target, [&video_decode, &window_decode]);
        let adapted = (!layered).then_some(adapt);
        let window = pq_windows()[0];
        let surfaces = vec![
            DrawOp::TextureYuv {
                tex: textures.yuv_video.clone(),
                draw: draw(W, H, full, TextureColor::decoded(video_decode, adapted)),
                damage: vec![full],
                blend: false,
            },
            DrawOp::Texture {
                tex: textures.pq_window.clone(),
                draw: draw(
                    PQ_WINDOW.0,
                    PQ_WINDOW.1,
                    window,
                    TextureColor::decoded(window_decode, adapted),
                ),
                damage: vec![window],
                blend: true,
            },
        ];
        if layered {
            let shown = vec![DrawOp::Texture {
                tex: layer.clone(),
                draw: draw(W, H, full, TextureColor::adapted(adapt)),
                damage: vec![full],
                blend: false,
            }];
            (surfaces, shown)
        } else {
            (Vec::new(), surfaces)
        }
    };

    let kinds = RUNGS.len() + 2;
    let mut times: Vec<Times> = (0..kinds).map(|_| Times::default()).collect();
    let mut frame_of = |renderer: &mut Renderer, kind: usize| -> FrameTimes {
        let (layer_draw, mut ops) = match kind.checked_sub(RUNGS.len()) {
            None => (Vec::new(), rung_ops(RUNGS[kind], &textures, adapt_target)),
            Some(pair) => layer_ops(pair == 1),
        };
        if kind >= RUNGS.len() {
            for dst in sdr_windows() {
                ops.push(DrawOp::Texture {
                    tex: textures.sdr_window.clone(),
                    draw: draw(SDR_WINDOW.0, SDR_WINDOW.1, dst, TextureColor::BLEND_SPACE),
                    damage: vec![dst],
                    blend: true,
                });
            }
        }
        if !layer_draw.is_empty() {
            renderer.draw_layer(&layer, layer_draw).expect("the layer");
        }
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        for op in ops {
            frame.record(op);
        }
        let capture_color = RUNGS.get(kind).and_then(|r| r.capture).map(|tone| {
            if tone {
                tone_mapped()
            } else {
                OutputColor::Sdr
            }
        });
        let captures: Vec<EncodeTarget<'_>> = capture_color
            .iter()
            .map(|color| EncodeTarget {
                dest: EncodeDest::Image(&capture),
                damage: EncodeDamage::Full,
                color: color.encode_plan(),
                cursor: None,
                readback: None,
            })
            .collect();
        let encoded = frame
            .finish_with(EncodeDamage::Full, &plan, &captures)
            .expect("a frame");
        assert_eq!(
            encoded
                .fence
                .wait_blocking(koke_gpu::testing::FENCE_WAIT)
                .ok(),
            Some(true),
            "the GPU finished the frame"
        );
        renderer.frame_times(encoded.fence.point())
    };
    let record = |times: &mut Times, t: FrameTimes, first: bool| match t {
        FrameTimes::Measured(t) if first => times.first = Some(t),
        FrameTimes::Measured(t) => times.frames.push(t),
        FrameTimes::Pending | FrameTimes::Unknown => times.unknown += 1,
    };
    for (kind, kind_times) in times.iter_mut().enumerate() {
        for n in 0..TABLE_WARM_UP {
            let t = frame_of(&mut renderer, kind);
            if n == 0 {
                record(kind_times, t, true);
            }
        }
    }
    for _ in 0..TABLE_BLOCKS {
        for (kind, kind_times) in times.iter_mut().enumerate() {
            for _ in 0..TABLE_BLOCK {
                let t = frame_of(&mut renderer, kind);
                record(kind_times, t, false);
            }
        }
    }

    let _ = writeln!(
        result,
        "device: {} ({}); validation off; renderer (every pipeline) created in {created:?}\n\
         the table: {W}x{H}, HDR10 (203 cd/m2 white, 1000 cd/m2 peak) target XRGB2101010, \
         {TABLE_WARM_UP} warm-up frames then {TABLE_BLOCKS} blocks of {TABLE_BLOCK} of each \
         rung in turn; GPU time of the passes together (ms)",
        env.device().info().name,
        env.device().info().driver,
    );
    let names: Vec<&str> = RUNGS
        .iter()
        .map(|r| r.name)
        .chain(["layer pair: adapted apart", "layer pair: through a layer"])
        .collect();
    for (name, t) in names.iter().zip(&times) {
        let totals = t.totals();
        let p = |q| color_ab::percentile(&totals, q).map_or("-".to_owned(), ms);
        let first = t
            .first
            .map_or("-".to_owned(), |f| ms(f.total().as_nanos() as u64));
        let tone = t
            .frames
            .iter()
            .filter_map(|f| f.tone_map)
            .collect::<Vec<_>>();
        let capture = t.frames.iter().map(|f| f.capture).collect::<Vec<_>>();
        let median = |d: &[Duration]| {
            color_ab::percentile(
                &d.iter().map(|d| d.as_nanos() as u64).collect::<Vec<_>>(),
                50,
            )
            .map_or("-".to_owned(), ms)
        };
        let _ = writeln!(
            result,
            "  {name}: p50 {} p99 {} (first frame {first}; capture {} tone map {}; {} \
             unknown; color {:?})",
            p(50),
            p(99),
            median(&capture),
            median(&tone),
            t.unknown,
            t.frames.first().map(|f| f.color),
        );
    }
    let r = |i: usize| &times[i];
    let tone_delta = {
        let tone = |t: &Times| {
            color_ab::percentile(
                &t.frames
                    .iter()
                    .map(|f| (f.tone_map.unwrap_or_default() + f.capture).as_nanos() as u64)
                    .collect::<Vec<_>>(),
                50,
            )
            .unwrap_or(0)
        };
        (tone(r(7)) as f64 - tone(r(6)) as f64) / 1e6
    };
    let windows = (r(5).median() as f64 - r(4).median() as f64) / 2e6;
    let _ = writeln!(
        result,
        "6.4's rows (difference of the medians, ms; the hypothesis in brackets):\n  \
         decode, the 4K surface: {} [0.3]\n  YUV, the 4K surface over RGB: {} [0.3]\n  \
         adaptation and gamut map, the 4K video: {} [0.1 + 0.1]\n  adaptation and gamut \
         map, a 1080p window: {windows:+.3} [0.1 + 0.1]\n  the curved window's layer (two \
         surfaces, 4K): {} [0.3]\n  the capture's tone map over the plain capture: \
         {tone_delta:+.3} [0.2]\n  (the PQ windows' decode, two 1080p: {})",
        delta(r(1), r(0)),
        delta(r(2), r(1)),
        delta(r(3), r(2)),
        delta(r(9), r(8)),
        delta(r(4), r(3)),
    );
    let full = r(7).totals();
    let p99 = color_ab::percentile(&full, 99).map(Duration::from_nanos);
    let mut verdicts = vec![Verdict {
        passed: p99.is_some_and(|p| p <= color_ab::GPU_P99_BUDGET),
        text: format!(
            "the table's full load at p99 {p99:?} <= {:?}",
            color_ab::GPU_P99_BUDGET
        ),
    }];
    let measured = times.iter().all(|t| t.unknown == 0);
    verdicts.push(Verdict {
        passed: measured,
        text: "every table frame was measured".to_owned(),
    });
    drop((
        textures, layer, capture, scene, backdrops, target, buffer, renderer,
    ));
    verdicts
}

/// A client buffer of the dmabuf `planes` of `width`x`height` in `fourcc`, LINEAR.
fn client_buffer(
    s: &mut Session,
    client: &mut TestClient,
    (width, height): (i32, i32),
    fourcc: DrmFourcc,
    planes: &[koke_gpu::DmabufPlane<'_>],
) -> ClientBuffer {
    let spec = DmabufSpec {
        width,
        height,
        fourcc: fourcc as u32,
        modifier: u64::from(DrmModifier::Linear),
        planes: planes
            .iter()
            .map(|p| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: p.stride,
            })
            .collect(),
    };
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    s.iterate(Some(client));
    buffer
}

/// The A/B's clients: the video, the PQ windows and the SDR windows, and their color objects.
struct Load {
    video: ClientToplevel,
    pq: [ClientToplevel; 2],
    pq_color: [ClientColorSurface; 2],
    video_color: ClientColorSurface,
    description: ClientImageDescription,
    representations: ClientRepresentationManager,
    representation: Option<ClientRepresentation>,
    /// The video's buffers of each setting (two of each, in turn).
    yuv: [ClientBuffer; 2],
    rgb: [ClientBuffer; 2],
    on: bool,
    frames: usize,
    next: usize,
    _bos: (Vec<ExportedDmabuf>, Vec<TestBuffer>),
}

impl Load {
    /// Maps the load, the color paths off.
    fn map(s: &mut Session, client: &mut TestClient, env: &GpuTestEnv) -> Self {
        let manager = client.bind_color_manager(2).expect("a color manager");
        let representations = client
            .bind_color_representation(1)
            .expect("a representation manager");
        let description = client
            .create_parametric_description(manager, TransferFunction::St2084Pq, Primaries::Bt2020)
            .expect("a description");
        sync(s, client);

        let picture = picture();
        let exports: Vec<ExportedDmabuf> = (0..2)
            .map(|_| {
                crate::vk_smithay::testing::export_ycbcr(
                    env.device(),
                    DrmFourcc::P010,
                    DrmModifier::Linear,
                    &picture,
                )
            })
            .collect();
        let rgb_bos: Vec<TestBuffer> = (0..2)
            .map(|_| {
                crate::vk_smithay::testing::render_buffer(
                    env,
                    W as u32,
                    H as u32,
                    DrmFourcc::Xrgb8888,
                    DrmModifier::Linear,
                )
            })
            .collect();
        let yuv = [0, 1].map(|i| {
            let planes = exports[i].planes();
            client_buffer(s, client, (W, H), DrmFourcc::P010, &planes)
        });
        let rgb = [0, 1].map(|i| {
            let planes = rgb_bos[i].planes();
            client_buffer(s, client, (W, H), DrmFourcc::Xrgb8888, &planes)
        });

        let video = configured(s, client);
        client
            .ack_configure_and_attach_buffer(video, rgb[0])
            .expect("the video's first frame");
        let video_color = client
            .get_color_surface(manager, video)
            .expect("a color object");
        let pq = [0, 1].map(|_| {
            let toplevel = configured(s, client);
            client
                .ack_configure_and_attach_shm(
                    toplevel,
                    ShmContents::SizedPattern {
                        width: PQ_WINDOW.0,
                        height: PQ_WINDOW.1,
                    },
                )
                .expect("a PQ window");
            toplevel
        });
        let pq_color = pq.map(|toplevel| {
            client
                .get_color_surface(manager, toplevel)
                .expect("a color object")
        });
        for _ in 0..SDR_WINDOWS {
            let toplevel = configured(s, client);
            client
                .ack_configure_and_attach_shm(
                    toplevel,
                    ShmContents::White {
                        width: SDR_WINDOW.0,
                        height: SDR_WINDOW.1,
                    },
                )
                .expect("an SDR window");
        }
        sync(s, client);
        let mut load = Self {
            video,
            pq,
            pq_color,
            video_color,
            description,
            representations,
            representation: None,
            yuv,
            rgb,
            on: false,
            frames: client.frames_done(video),
            next: 1,
            _bos: (exports, rgb_bos),
        };
        load.present(client);
        load
    }

    /// Switches the color paths: the PQ windows' descriptions now, the video's with its
    /// next frame (its representation and description, and its buffers).
    fn set(&mut self, client: &mut TestClient, on: bool) {
        self.on = on;
        for (toplevel, color) in self.pq.iter().zip(self.pq_color) {
            if on {
                client
                    .set_surface_description(color, self.description, PERCEPTUAL)
                    .expect("a description");
            } else {
                client
                    .unset_surface_description(color)
                    .expect("no description");
            }
            client.commit(*toplevel).expect("the window's commit");
        }
        if on {
            let object = client
                .get_representation(self.representations, self.video)
                .expect("a representation");
            client
                .set_coefficients_and_range(object, Coefficients::Bt2020, Range::Limited)
                .expect("the coefficients");
            client
                .set_surface_description(self.video_color, self.description, PERCEPTUAL)
                .expect("a description");
            self.representation = Some(object);
        } else {
            if let Some(object) = self.representation.take() {
                client
                    .destroy_representation(object)
                    .expect("no representation");
            }
            client
                .unset_surface_description(self.video_color)
                .expect("no description");
        }
    }

    /// The video's next frame, whole.
    fn present(&mut self, client: &mut TestClient) {
        let buffers = if self.on { self.yuv } else { self.rgb };
        let buffer = buffers[self.next % 2];
        self.next += 1;
        client
            .attach_buffer_for_frame(self.video, buffer, [0, 0, W, H])
            .expect("the video's frame");
    }

    /// Runs the load for `length`: the video draws a frame at each of its frame callbacks.
    fn run(&mut self, s: &mut Session, client: &mut TestClient, length: Duration) {
        let until = MonotonicClock.now().checked_add(length).expect("a time");
        while MonotonicClock.now() < until {
            s.iterate(Some(client));
            let done = client.frames_done(self.video);
            if done > self.frames {
                self.frames = done;
                self.present(client);
            }
        }
    }
}

/// A configured toplevel of `client`.
fn configured(s: &mut Session, client: &mut TestClient) -> ClientToplevel {
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    toplevel
}

/// Iterates until the compositor has handled what `client` sent.
fn sync(s: &mut Session, client: &mut TestClient) {
    let token = client.sync();
    s.until(client, "the requests are handled", |_, c| {
        c.is_synced(token)
    });
}

/// The A/B's output mode: `WxH@HZ` with the refresh of `color_ab::REFRESH_MHZ`.
fn mode() -> String {
    let mhz = color_ab::REFRESH_MHZ;
    format!("{W}x{H}@{}.{:03}", mhz / 1000, mhz % 1000)
}

/// The frame lines of `HEADLESS-1` in the stats file `path`.
fn head_lines(path: &Path) -> Vec<FrameLine> {
    std::fs::read_to_string(path)
        .expect("the stats file")
        .lines()
        .filter_map(FrameLine::parse)
        .filter(|l| l.output.as_deref() == Some("HEADLESS-1"))
        .collect()
}

/// The A/B on the headless backend (see the module documentation); writes it to `result`
/// and returns its verdicts.
fn ab(env: &GpuTestEnv, result: &mut String) -> Vec<Verdict> {
    let dir = env.artifact_dir();
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let stats = dir.join("stats.log");
    let stats_arg = stats.to_str().expect("a UTF-8 path").to_owned();
    let mut s = Session::start_with(env, &mode(), ValidationMode::Off, &["--stats", &stats_arg]);
    s.app.runtime.state_mut().set_predictive(true);
    let mut client = s.connect();
    let mut load = Load::map(&mut s, &mut client, env);
    load.set(&mut client, true);
    load.run(&mut s, &mut client, WARM_UP);
    let mut on = Vec::new();
    let mut off = Vec::new();
    let nanos = |t: MonoTime| t.since_origin().as_nanos() as u64;
    for n in 0..SECTIONS {
        let setting = n % 2 == 1;
        load.set(&mut client, setting);
        let from = nanos(MonotonicClock.now());
        load.run(&mut s, &mut client, color_ab::SECTION);
        let to = nanos(MonotonicClock.now());
        if setting { &mut on } else { &mut off }.push((from, to));
    }
    // The first section is off: the warm-up was on.
    drop(client);
    s.until_alone("the outputs settle", Session::settled);
    s.end();

    let lines = head_lines(&stats);
    let (on_sections, off_sections) = (on, off);
    let (on, off) = (
        Half::of(&lines, &on_sections),
        Half::of(&lines, &off_sections),
    );
    let _ = writeln!(
        result,
        "the A/B: kokeWM's headless backend, {} (SDR), the prediction on; a \
         {}x{} video (P010 BT.2020 limited, PQ / XRGB8888 untagged) drawn at each frame \
         callback, two {}x{} windows (PQ / untagged), {SDR_WINDOWS} SDR windows; warm-up {} s \
         with the paths on, then {SECTIONS} sections of {} s, off first, the first {} s of \
         each left out",
        mode(),
        W,
        H,
        PQ_WINDOW.0,
        PQ_WINDOW.1,
        WARM_UP.as_secs(),
        color_ab::SECTION.as_secs(),
        color_ab::EDGE.as_secs()
    );
    let _ = writeln!(result, "  {}", on.line("on"));
    let _ = writeln!(result, "  {}", off.line("off"));
    let section_misses = |sections: &[(u64, u64)]| -> Vec<usize> {
        sections
            .iter()
            .map(|&section| Half::of(&lines, &[section]).compositor_misses())
            .collect()
    };
    let _ = writeln!(
        result,
        "  kokeWM's misses of each section: on {:?}, off {:?}",
        section_misses(&on_sections),
        section_misses(&off_sections)
    );
    let mut verdicts = color_ab::verdicts(&on, &off, color_ab::MIN_FRAMES);
    let share = |half: &Half, paths: &str| {
        let n = half
            .colors
            .iter()
            .find(|(c, _)| c == paths)
            .map_or(0, |(_, n)| *n);
        n as f64 / half.frames.max(1) as f64
    };
    for (name, half, paths) in [("on", &on, "decode+yuv+adapt"), ("off", &off, "")] {
        let got = share(half, paths);
        verdicts.push(Verdict {
            passed: got >= PATH_SHARE,
            text: format!(
                "{name}: {:.1} % of the frames took the color paths {paths:?} (at least {:.0} %)",
                got * 100.0,
                PATH_SHARE * 100.0
            ),
        });
    }
    verdicts
}
