// SPDX-License-Identifier: GPL-3.0-or-later
//! The planes and shapes of M4's effects (m4-plan G2, G3, 6.2) drawn as the CPU reference
//! draws them, within the plan's tolerance ([`Tolerance::EDGED`]): a texture on a plane at
//! half pixels, rotated, in perspective (switcher's corner), with rounded corners and tinted;
//! a crossfade of an opaque and a translucent texture; a window's shadow, fill and border at
//! the five scales; line segments; a texture on a bent mesh (wobbly's patch, folded over
//! itself, and squeezimize at a quarter, a half and three quarters: G4). An identity plane on
//! whole pixels draws exactly as M1a's texture quad, and a flat mesh as its plane. And the
//! GPU time of their scene passes (6.3).

use std::time::Duration;

use koke_geom::{Affine2, Framebuffer, Homography, Point, Projective, Rect, Size, Transform};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{
    CornerRadii, CrossfadeDraw, DrawOp, Filter, MeshDraw, MeshSurface, PlaneDraw, PlanePlace,
    Premultiplied, RoundedRect, Sampling, SdfShape, SqueezeLead, TextureDraw,
};
use koke_render::reference::{Image8, RefFrame, RefTexture, Tolerance, compare};
use koke_render::{Backdrops, EncodeDamage, FrameTimes, Renderer, ShmFormat, Texture, Warp};

use super::support::{
    self, CLEAR_8BIT, assert_matches, check_within, frame_size, full, sdr, target_image, wait,
};
use super::{import_target, rect};

/// A premultiplied ARGB8888 texture of smooth gradients, whose alpha falls from opaque at
/// the left to about a third at the right: filtering between neighbors stays close.
fn smooth_texture(w: u32, h: u32) -> Image8 {
    Image8::from_fn(w, h, Fourcc::ARGB8888, |x, y| {
        let a = 255 - (x * 160 / w.max(1)) as u8;
        let c = |v: u32| (v * u32::from(a) / 255) as u8;
        [
            c(40 + x * 180 / w),
            c(220 - y * 160 / h),
            c(90 + (x + y) * 60 / (w + h)),
            a,
        ]
    })
}

/// An opaque ARGB8888 texture of other gradients.
fn opaque_texture(w: u32, h: u32) -> Image8 {
    Image8::from_fn(w, h, Fourcc::ARGB8888, |x, y| {
        [(30 + y * 200 / h) as u8, (60 + x * 150 / w) as u8, 200, 255]
    })
}

fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
    Rect::from_edges(l, t, r, b).expect("a valid rectangle")
}

fn whole(w: u32, h: u32) -> Sampling {
    Sampling {
        src: Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).expect("a valid rect"),
        uv_transform: Transform::Normal,
        y_invert: false,
    }
}

/// The renderer and the textures of the tests, on the GPU and as the reference sees them.
pub(super) struct Fixture {
    renderer: Renderer,
    textures: Vec<(Texture, RefTexture)>,
}

impl Fixture {
    pub(super) fn new(env: &GpuTestEnv, images: &[Image8]) -> Self {
        let mut renderer = Renderer::new(env.device()).expect("a renderer");
        let textures = images
            .iter()
            .map(|image| {
                let texture = renderer
                    .texture_from_pixels(
                        ShmFormat::Argb8888,
                        support::buffer_size(image.width as i32, image.height as i32),
                        image.stride,
                        &image.bytes,
                    )
                    .expect("a texture");
                (
                    texture,
                    RefTexture {
                        image: image.clone(),
                    },
                )
            })
            .collect();
        renderer.flush_uploads().expect("the uploads");
        Self { renderer, textures }
    }

    /// The GPU texture of image `i`.
    pub(super) fn texture(&self, i: usize) -> Texture {
        self.textures[i].0.clone()
    }

    /// The `w`x`h` ARGB8888 image of `ops` drawn on the GPU, read back by the independent
    /// device.
    pub(super) fn draw(
        &mut self,
        env: &GpuTestEnv,
        second: &SecondDevice,
        (w, h): (i32, i32),
        ops: Vec<DrawOp<Texture>>,
    ) -> Image8 {
        let buffer = env.buffers().allocate(
            w.unsigned_abs(),
            h.unsigned_abs(),
            Fourcc::ARGB8888,
            Modifier::LINEAR,
            GbmUsage::Rendering,
        );
        let target = import_target(&self.renderer, &buffer);
        let mut scene = self
            .renderer
            .create_scene(frame_size(w, h))
            .expect("a scene");
        let mut backdrops = Backdrops::new();
        let mut frame = self.renderer.frame(&mut scene, &mut backdrops, &target);
        for op in ops {
            frame.record(op);
        }
        wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
        target_image(second, &buffer)
    }

    /// Draws the ops `scene` makes of the fixture's textures on the GPU and on the CPU, and
    /// compares them within `tol`.
    pub(super) fn check<F>(
        &mut self,
        env: &GpuTestEnv,
        second: &SecondDevice,
        name: &str,
        size: (i32, i32),
        tol: Tolerance,
        scene: F,
    ) -> Result<(), String>
    where
        F: Fn(&dyn Fn(usize) -> Either) -> Vec<DrawOp<Either>>,
    {
        let gpu = scene(&|i| Either::Gpu(self.textures[i].0.clone()))
            .into_iter()
            .map(|op| op.map_textures(Either::gpu))
            .collect();
        let actual = self.draw(env, second, size, gpu);
        let cpu: Vec<DrawOp<RefTexture>> = scene(&|i| Either::Cpu(self.textures[i].1.clone()))
            .into_iter()
            .map(|op| op.map_textures(Either::cpu))
            .collect();
        let expected = reference(size, cpu);
        check_within(env, name, &expected, &actual, tol)
    }
}

/// A texture of either side, so that one function describes a scene for both.
#[derive(Clone, Debug)]
pub(super) enum Either {
    Gpu(Texture),
    Cpu(RefTexture),
}

impl Either {
    pub(super) fn gpu(self) -> Texture {
        match self {
            Either::Gpu(t) => t,
            Either::Cpu(_) => unreachable!("a GPU scene"),
        }
    }

    pub(super) fn cpu(self) -> RefTexture {
        match self {
            Either::Cpu(t) => t,
            Either::Gpu(_) => unreachable!("a CPU scene"),
        }
    }
}

/// Maps the textures of an operation.
pub(super) trait MapTextures<T> {
    fn map_textures<U>(self, f: impl Fn(T) -> U) -> DrawOp<U>;
}

impl<T> MapTextures<T> for DrawOp<T> {
    fn map_textures<U>(self, f: impl Fn(T) -> U) -> DrawOp<U> {
        map_op(self, &f)
    }
}

/// `op` with its textures mapped by `f`.
fn map_op<T, U>(op: DrawOp<T>, f: &dyn Fn(T) -> U) -> DrawOp<U> {
    {
        match op {
            DrawOp::Glass {
                key,
                shape,
                map,
                clip,
                damage,
            } => DrawOp::Glass {
                key,
                shape,
                map,
                clip,
                damage,
            },
            DrawOp::MeshGlass {
                key,
                mask,
                draw,
                damage,
            } => DrawOp::MeshGlass {
                key,
                mask: f(mask),
                draw,
                damage,
            },
            DrawOp::ShadedGlass {
                key,
                mask,
                draw,
                damage,
            } => DrawOp::ShadedGlass {
                key,
                mask: f(mask),
                draw,
                damage,
            },
            DrawOp::Paint {
                shape,
                paint,
                map,
                clip,
                damage,
            } => DrawOp::Paint {
                shape,
                paint: match paint {
                    koke_render::ops::Paint::Gradient(g) => koke_render::ops::Paint::Gradient(g),
                    koke_render::ops::Paint::Image { tex, image } => {
                        koke_render::ops::Paint::Image { tex: f(tex), image }
                    }
                },
                map,
                clip,
                damage,
            },
            DrawOp::Pieces { op, pieces } => DrawOp::Pieces {
                op: Box::new(map_op(*op, f)),
                pieces,
            },
            DrawOp::Blended { blend, op } => DrawOp::Blended {
                blend,
                op: Box::new(map_op(*op, f)),
            },
            DrawOp::Clear { color, at } => DrawOp::Clear { color, at },
            DrawOp::Solid { dst, damage, color } => DrawOp::Solid { dst, damage, color },
            DrawOp::Texture {
                tex,
                draw,
                damage,
                blend,
            } => DrawOp::Texture {
                tex: f(tex),
                draw,
                damage,
                blend,
            },
            DrawOp::Backdrop { key, dst, damage } => DrawOp::Backdrop { key, dst, damage },
            DrawOp::User {
                tex,
                second,
                draw,
                damage,
            } => DrawOp::User {
                tex: f(tex),
                second: match second {
                    koke_render::ops::UserSecond::Clear => koke_render::ops::UserSecond::Clear,
                    koke_render::ops::UserSecond::Texture(t) => {
                        koke_render::ops::UserSecond::Texture(f(t))
                    }
                    koke_render::ops::UserSecond::Backdrop(k) => {
                        koke_render::ops::UserSecond::Backdrop(k)
                    }
                },
                draw,
                damage,
            },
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
            DrawOp::Sdf {
                shape,
                map,
                clip,
                damage,
            } => DrawOp::Sdf {
                shape,
                map,
                clip,
                damage,
            },
            DrawOp::Sky { tex, draw, damage } => DrawOp::Sky {
                tex: f(tex),
                draw,
                damage,
            },
            DrawOp::Mesh { tex, draw, damage } => DrawOp::Mesh {
                tex: f(tex),
                draw,
                damage,
            },
            DrawOp::TextureYuv {
                tex,
                draw,
                damage,
                blend,
            } => DrawOp::TextureYuv {
                tex: f(tex),
                draw,
                damage,
                blend,
            },
        }
    }
}

/// The reference image of `ops` on a scene of `size`, encoded into ARGB8888.
fn reference((w, h): (i32, i32), ops: Vec<DrawOp<RefTexture>>) -> Image8 {
    let mut frame = RefFrame::new(w.unsigned_abs(), h.unsigned_abs(), Fourcc::ARGB8888);
    for op in ops {
        frame.record(op);
    }
    frame.finish(&EncodeDamage::Full, None)
}

/// The opaque background of every scene.
pub(super) fn background<T>(size: (i32, i32)) -> DrawOp<T> {
    DrawOp::Clear {
        color: CLEAR_8BIT,
        at: vec![full(size.0, size.1)],
    }
}

const SCENE: (i32, i32) = (128, 96);
const TEX: (u32, u32) = (48, 32);

/// The plane cases of G2's goldens: where the 48x32 texture is drawn.
fn plane_cases() -> Vec<(&'static str, PlanePlace, Premultiplied, Filter)> {
    let plane = frect(40.0, 32.0, 88.0, 64.0);
    let center = Point::new(64.0, 48.0);
    let opaque = Premultiplied([1.0; 4]);
    let switcher = Projective::<Framebuffer, Framebuffer>::translation(-64.0, -48.0, 0.0)
        .then(&Projective::rotation_y(std::f64::consts::FRAC_PI_6))
        .then(&Projective::perspective(160.0))
        .then(&Projective::translation(64.0, 48.0, 0.0))
        .plane();
    vec![
        (
            "half pixel",
            PlanePlace::at(frect(10.5, 7.5, 58.5, 39.5)),
            opaque,
            Filter::Linear,
        ),
        (
            "scaled to three quarters at a fraction",
            PlanePlace {
                plane,
                transform: Affine2::scaling(0.75, 0.75).about(center).homography(),
                radii: CornerRadii::SQUARE,
            },
            opaque,
            Filter::Linear,
        ),
        (
            "rotated 45 degrees",
            PlanePlace {
                plane,
                transform: Affine2::rotation(std::f64::consts::FRAC_PI_4)
                    .about(center)
                    .homography(),
                radii: CornerRadii::SQUARE,
            },
            opaque,
            Filter::Linear,
        ),
        (
            "turned 30 degrees in perspective",
            PlanePlace {
                plane,
                transform: switcher,
                radii: CornerRadii::SQUARE,
            },
            opaque,
            Filter::Linear,
        ),
        (
            "rounded corners",
            PlanePlace {
                plane,
                transform: Homography::identity(),
                radii: CornerRadii([8.0, 3.5, 0.0, 12.0]),
            },
            opaque,
            Filter::Nearest,
        ),
        (
            "rounded, rotated and tinted",
            PlanePlace {
                plane,
                transform: Affine2::rotation(0.3).about(center).homography(),
                radii: CornerRadii::uniform(6.0),
            },
            Premultiplied([0.6, 0.3, 0.9, 0.7]),
            Filter::Linear,
        ),
    ]
}

/// G2's planes: half pixels, a fractional scale, rotation, perspective, rounded corners and
/// a tint, each over an opaque background, within the plan's tolerance.
#[test]
fn planes_match_the_reference() {
    let env = GpuTestEnv::new("planes_match_the_reference");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[smooth_texture(TEX.0, TEX.1)]);
    let mut failures = Vec::new();
    for (name, place, tint, filter) in plane_cases() {
        let result = fx.check(&env, &second, name, SCENE, Tolerance::EDGED, |tex| {
            vec![
                background(SCENE),
                DrawOp::Plane {
                    tex: tex(0),
                    draw: PlaneDraw {
                        sampling: whole(TEX.0, TEX.1),
                        place,
                        tint,
                        filter,
                        color: Default::default(),
                    },
                    damage: vec![full(SCENE.0, SCENE.1)],
                },
            ]
        });
        failures.extend(result.err());
    }
    assert_matches(failures);
    drop(fx);
    env.finish();
}

/// An identity plane on whole pixels, untinted and nearest, draws exactly what M1a's texture
/// quad draws: its edge coverage is whole or nothing, every channel equal.
#[test]
fn an_identity_plane_on_whole_pixels_draws_as_a_texture_quad() {
    let env = GpuTestEnv::new("an_identity_plane_on_whole_pixels_draws_as_a_texture_quad");
    let second = env.second_device();
    let image = smooth_texture(TEX.0, TEX.1);
    let mut fx = Fixture::new(&env, std::slice::from_ref(&image));
    let tex = fx.textures[0].0.clone();
    let dst = rect(13, 9, 61, 41);
    let quad = fx.draw(
        &env,
        &second,
        SCENE,
        vec![
            background(SCENE),
            DrawOp::Texture {
                tex: tex.clone(),
                draw: TextureDraw {
                    src: whole(TEX.0, TEX.1).src,
                    dst,
                    uv_transform: Transform::Normal,
                    y_invert: false,
                    alpha: 1.0,
                    filter: Filter::Nearest,
                    color: Default::default(),
                    added_rows: 0,
                },
                damage: vec![full(SCENE.0, SCENE.1)],
                blend: true,
            },
        ],
    );
    let plane = fx.draw(
        &env,
        &second,
        SCENE,
        vec![
            background(SCENE),
            DrawOp::Plane {
                tex,
                draw: PlaneDraw {
                    sampling: whole(TEX.0, TEX.1),
                    place: PlanePlace::at(dst.to_f64()),
                    tint: Premultiplied([1.0; 4]),
                    filter: Filter::Nearest,
                    color: Default::default(),
                },
                damage: vec![full(SCENE.0, SCENE.1)],
            },
        ],
    );
    assert_eq!(compare(&quad, &plane, Tolerance::Exact), Ok(()));
    drop(fx);
    env.finish();
}

/// G2's crossfade of an opaque old texture and a translucent new one, at t = 0, 0.5 and 1:
/// within the tolerance of the reference, and at t = 1 the reference is the new texture's
/// plane alone (nothing of the old is left where the new is translucent).
#[test]
fn a_crossfade_matches_the_reference_and_leaves_nothing_old_at_its_end() {
    let env =
        GpuTestEnv::new("a_crossfade_matches_the_reference_and_leaves_nothing_old_at_its_end");
    let second = env.second_device();
    let mut fx = Fixture::new(
        &env,
        &[opaque_texture(TEX.0, TEX.1), smooth_texture(24, 16)],
    );
    let place = PlanePlace {
        plane: frect(30.25, 20.0, 94.25, 70.0),
        transform: Homography::identity(),
        radii: CornerRadii::uniform(5.0),
    };
    let crossfade = |t: f32| {
        move |tex: &dyn Fn(usize) -> Either| {
            vec![
                background(SCENE),
                DrawOp::Crossfade {
                    old: tex(0),
                    new: tex(1),
                    draw: CrossfadeDraw {
                        old: whole(TEX.0, TEX.1),
                        new: whole(24, 16),
                        place,
                        t,
                        tint: Premultiplied([0.9; 4]),
                        filter: Filter::Linear,
                        adapt: None,
                    },
                    damage: vec![full(SCENE.0, SCENE.1)],
                },
            ]
        }
    };
    let mut failures = Vec::new();
    for t in [0.0, 0.5, 1.0] {
        let name = format!("crossfade at {t}");
        failures.extend(
            fx.check(&env, &second, &name, SCENE, Tolerance::EDGED, crossfade(t))
                .err(),
        );
    }
    let ends = |tex: RefTexture, sampling| {
        vec![
            background(SCENE),
            DrawOp::Plane {
                tex,
                draw: PlaneDraw {
                    sampling,
                    place,
                    tint: Premultiplied([0.9; 4]),
                    filter: Filter::Linear,
                    color: Default::default(),
                },
                damage: vec![full(SCENE.0, SCENE.1)],
            },
        ]
    };
    let at_end: Vec<DrawOp<RefTexture>> =
        crossfade(1.0)(&|i| Either::Cpu(fx.textures[i].1.clone()))
            .into_iter()
            .map(|op| op.map_textures(Either::cpu))
            .collect();
    assert_eq!(
        reference(SCENE, at_end),
        reference(SCENE, ends(fx.textures[1].1.clone(), whole(24, 16))),
        "at t = 1 the crossfade is the new texture alone"
    );
    assert_matches(failures);
    drop(fx);
    env.finish();
}

/// A Bézier patch bent like a wobbly window held near its top-left corner and dragged: the
/// rows and columns of `rect`'s evenly spaced control points pulled by `pull` per step from
/// the far corner, and sheared.
pub(super) fn wobbled(rect: Rect<f64, Framebuffer>, pull: f64) -> MeshSurface {
    let MeshSurface::Bezier(points) = MeshSurface::flat(rect) else {
        unreachable!("a flat surface is a patch")
    };
    MeshSurface::Bezier(std::array::from_fn(|k| {
        let (i, j) = ((k % 4) as f64, (k / 4) as f64);
        let p = points[k];
        let far = (i + j) / 6.0;
        Point::new(
            p.x() + pull * far * far * 3.0 - j * 1.5,
            p.y() + pull * far * 2.0 + (i - 1.5).powi(2) * 0.8,
        )
    }))
}

/// The mesh cases of G4's goldens: the 48x32 texture on a bent patch, a patch folded over
/// itself (translucent, so each layer shows), a flat patch tinted with rounded corners, and
/// a 96x64 window squeezing into a target at the scene's bottom middle.
fn mesh_cases() -> Vec<(String, MeshDraw)> {
    let window = frect(16.0, 8.0, 112.0, 72.0);
    let draw = |surface, size: (f64, f64), radii, tint| MeshDraw {
        sampling: whole(TEX.0, TEX.1),
        surface,
        size: Size::new(size.0, size.1).expect("a size"),
        radii,
        tint,
        filter: Filter::Linear,
        adapt: None,
    };
    let opaque = Premultiplied([1.0; 4]);
    let mut folded = [Point::new(0.0, 0.0); 16];
    for (k, p) in folded.iter_mut().enumerate() {
        let (i, j) = ((k % 4) as f64, (k / 4) as f64);
        *p = Point::new(30.0 + 22.0 * i + 4.0 * j, [20.0, 90.0, -10.0, 40.0][k / 4]);
    }
    let mut cases = vec![
        (
            "a patch bent like a dragged wobbly window".to_owned(),
            draw(
                wobbled(window, 9.0),
                (96.0, 64.0),
                CornerRadii::uniform(5.0),
                opaque,
            ),
        ),
        (
            "a patch folded over itself".to_owned(),
            draw(
                MeshSurface::Bezier(folded),
                (48.0, 32.0),
                CornerRadii::SQUARE,
                Premultiplied([0.5; 4]),
            ),
        ),
        (
            "a flat patch at a fraction, rounded and tinted".to_owned(),
            draw(
                MeshSurface::flat(frect(20.25, 13.5, 99.75, 70.5)),
                (96.0, 64.0),
                CornerRadii([9.0, 2.0, 0.0, 14.0]),
                Premultiplied([0.6, 0.3, 0.9, 0.7]),
            ),
        ),
    ];
    for t in [0.25, 0.5, 0.75] {
        let squeeze = MeshSurface::squeeze(
            window,
            frect(56.0, 88.0, 72.0, 94.0),
            t,
            SqueezeLead::Bottom,
        );
        cases.push((
            format!("squeezimize at {t}"),
            draw(squeeze, (96.0, 64.0), CornerRadii::SQUARE, opaque),
        ));
    }
    // The rows it is told go first, as the reference has it: the target beside the window's
    // middle, 40, does not tell.
    let beside = frect(120.0, 40.0, 120.0, 40.0);
    for leads in [SqueezeLead::Bottom, SqueezeLead::Top] {
        let beside = MeshSurface::squeeze(window, beside, 0.25, leads);
        cases.push((
            format!("a squeeze to a target beside its middle, {leads:?} first"),
            draw(beside, (96.0, 64.0), CornerRadii::SQUARE, opaque),
        ));
    }
    // m4-plan E3: a window's subsurface (a part of its frame's squeeze, past it at the left)
    // on an output turned by 90° (the squeeze computed in the output's space and mapped onto
    // the framebuffer).
    let turned = Affine2::from_rows([[0.0, -1.0, 96.0], [1.0, 0.0, 16.0]]);
    let parted = MeshSurface::squeeze(
        frect(0.0, 0.0, 64.0, 96.0),
        frect(28.0, 96.0, 36.0, 96.0),
        0.5,
        SqueezeLead::Bottom,
    )
    .part(koke_render::ops::MeshPart {
        u: [-0.1, 0.6],
        v: [0.2, 0.9],
    })
    .mapped(&turned);
    cases.push((
        "a part of a squeeze on a turned output".to_owned(),
        draw(parted, (45.0, 67.0), CornerRadii::SQUARE, opaque),
    ));
    cases
}

/// A plane and a mesh that sample a part of a larger image (a window's raw layer in its pool
/// image of a size class, m4-plan E5) take nothing from beyond the part: the white left half
/// of a texture whose right half is colored, magnified 4 times, drawn as the reference draws
/// it, shows no color along its right edge.
#[test]
fn a_part_of_an_image_samples_nothing_beyond_it() {
    let env = GpuTestEnv::new("a_part_of_an_image_samples_nothing_beyond_it");
    let second = env.second_device();
    let halves = Image8::from_fn(16, 16, Fourcc::ARGB8888, |x, _| {
        if x < 8 {
            [255, 255, 255, 255]
        } else {
            [0, 0, 255, 255]
        }
    });
    let mut fx = Fixture::new(&env, &[halves]);
    let left = Sampling {
        src: Rect::from_edges(0.0, 0.0, 8.0, 16.0).expect("a rect"),
        uv_transform: Transform::Normal,
        y_invert: false,
    };
    let plane = frect(10.0, 10.0, 42.0, 74.0);
    let mut failures = Vec::new();
    for (name, mesh) in [("plane", false), ("mesh", true)] {
        let result = fx.check(&env, &second, name, SCENE, Tolerance::EDGED, |tex| {
            let op = if mesh {
                DrawOp::Mesh {
                    tex: tex(0),
                    draw: MeshDraw {
                        sampling: left,
                        surface: MeshSurface::flat(plane),
                        size: Size::new(32.0, 64.0).expect("a size"),
                        radii: CornerRadii::SQUARE,
                        tint: Premultiplied([1.0; 4]),
                        filter: Filter::Linear,
                        adapt: None,
                    },
                    damage: vec![full(SCENE.0, SCENE.1)],
                }
            } else {
                DrawOp::Plane {
                    tex: tex(0),
                    draw: PlaneDraw {
                        sampling: left,
                        place: PlanePlace::at(plane),
                        tint: Premultiplied([1.0; 4]),
                        filter: Filter::Linear,
                        color: Default::default(),
                    },
                    damage: vec![full(SCENE.0, SCENE.1)],
                }
            };
            vec![background(SCENE), op]
        });
        failures.extend(result.err());
        let image = fx.draw(
            &env,
            &second,
            SCENE,
            vec![background(SCENE), {
                let tex = fx.textures[0].0.clone();
                if mesh {
                    DrawOp::Mesh {
                        tex,
                        draw: MeshDraw {
                            sampling: left,
                            surface: MeshSurface::flat(plane),
                            size: Size::new(32.0, 64.0).expect("a size"),
                            radii: CornerRadii::SQUARE,
                            tint: Premultiplied([1.0; 4]),
                            filter: Filter::Linear,
                            adapt: None,
                        },
                        damage: vec![full(SCENE.0, SCENE.1)],
                    }
                } else {
                    DrawOp::Plane {
                        tex,
                        draw: PlaneDraw {
                            sampling: left,
                            place: PlanePlace::at(plane),
                            tint: Premultiplied([1.0; 4]),
                            filter: Filter::Linear,
                            color: Default::default(),
                        },
                        damage: vec![full(SCENE.0, SCENE.1)],
                    }
                }
            }],
        );
        for y in [12, 40, 72] {
            let [r, g, b, _] = image.rgba(41, y);
            assert!(
                r == g && g == b,
                "{name}: the right edge at (41, {y}) takes color from beyond the part: {:?}",
                (r, g, b)
            );
        }
    }
    assert_matches(failures);
    drop(fx);
    env.finish();
}

/// G4's goldens: the texture on bent, folded and squeezed meshes as the reference rasterizes
/// their grids, within the plan's tolerance.
#[test]
fn meshes_match_the_reference() {
    let env = GpuTestEnv::new("meshes_match_the_reference");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[smooth_texture(TEX.0, TEX.1)]);
    let mut failures = Vec::new();
    for (name, draw) in mesh_cases() {
        let result = fx.check(&env, &second, &name, SCENE, Tolerance::EDGED, |tex| {
            vec![
                background(SCENE),
                DrawOp::Mesh {
                    tex: tex(0),
                    draw,
                    damage: vec![full(SCENE.0, SCENE.1)],
                },
            ]
        });
        failures.extend(result.err());
    }
    assert_matches(failures);
    drop(fx);
    env.finish();
}

/// A flat mesh draws its plane on the GPU too (the triangles of its grid, its margin and
/// corners alike), within the blend's rounding.
#[test]
fn a_flat_mesh_draws_as_its_plane() {
    let env = GpuTestEnv::new("a_flat_mesh_draws_as_its_plane");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[smooth_texture(TEX.0, TEX.1)]);
    let tex = fx.textures[0].0.clone();
    let rect = frect(10.0, 20.0, 58.0, 44.0);
    let radii = CornerRadii([6.0, 0.0, 3.0, 10.0]);
    let tint = Premultiplied([0.8, 0.6, 0.7, 0.8]);
    let plane = fx.draw(
        &env,
        &second,
        SCENE,
        vec![
            background(SCENE),
            DrawOp::Plane {
                tex: tex.clone(),
                draw: PlaneDraw {
                    sampling: whole(TEX.0, TEX.1),
                    place: PlanePlace {
                        plane: rect,
                        transform: Homography::identity(),
                        radii,
                    },
                    tint,
                    filter: Filter::Linear,
                    color: Default::default(),
                },
                damage: vec![full(SCENE.0, SCENE.1)],
            },
        ],
    );
    let mesh = fx.draw(
        &env,
        &second,
        SCENE,
        vec![
            background(SCENE),
            DrawOp::Mesh {
                tex,
                draw: MeshDraw {
                    sampling: whole(TEX.0, TEX.1),
                    surface: MeshSurface::flat(rect),
                    size: Size::new(48.0, 24.0).expect("a size"),
                    radii,
                    tint,
                    filter: Filter::Linear,
                    adapt: None,
                },
                damage: vec![full(SCENE.0, SCENE.1)],
            },
        ],
    );
    assert_eq!(compare(&plane, &mesh, Tolerance::BLENDED), Ok(()));
    drop(fx);
    env.finish();
}

/// The premultiplied color of 8-bit straight `r`, `g`, `b`, `a`.
fn premultiplied(r: u8, g: u8, b: u8, a: u8) -> Premultiplied {
    let a = f32::from(a) / 255.0;
    let c = |v: u8| f32::from(v) / 255.0 * a;
    Premultiplied([c(r), c(g), c(b), a])
}

/// An SSD window's decoration as E6 and E7 will draw it with the WF values, for a window of
/// `logical` size at `scale` whose top-left lies at `at`: its shadow (#00000070, the radius
/// 60 as three sigmas, 5 down, clipped inside), its translucent fill (#222222AA) with
/// rounded corners (6) over the top `fill` logical pixels (a title bar, or the whole
/// window), and its border (3, #333333DD), all drawn within `damage`.
fn decoration_ops<T>(
    scale: f64,
    logical: (f64, f64),
    at: (f64, f64),
    fill: f64,
    damage: Rect<i32, Framebuffer>,
) -> Vec<DrawOp<T>> {
    let window = frect(
        at.0,
        at.1,
        at.0 + logical.0 * scale,
        at.1 + logical.1 * scale,
    );
    let shape = RoundedRect {
        rect: window,
        radii: CornerRadii::uniform(6.0 * scale),
    };
    let down = 5.0 * scale;
    let shadow = RoundedRect {
        rect: frect(
            window.left(),
            window.top() + down,
            window.right(),
            window.bottom() + down,
        ),
        radii: shape.radii,
    };
    vec![
        DrawOp::Sdf {
            shape: SdfShape::Shadow {
                shape: shadow,
                sigma: 20.0 * scale,
                color: premultiplied(0, 0, 0, 0x70),
                cutout: Some(shape),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![damage],
        },
        DrawOp::Sdf {
            shape: SdfShape::Fill {
                shape: if fill < logical.1 {
                    let r = 6.0 * scale;
                    RoundedRect {
                        rect: frect(
                            window.left(),
                            window.top(),
                            window.right(),
                            window.top() + fill * scale,
                        ),
                        radii: CornerRadii([r, r, 0.0, 0.0]),
                    }
                } else {
                    shape
                },
                color: premultiplied(0x22, 0x22, 0x22, 0xAA),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![damage],
        },
        DrawOp::Sdf {
            shape: SdfShape::Border {
                shape,
                width: 3.0 * scale,
                color: premultiplied(0x33, 0x33, 0x33, 0xDD),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![damage],
        },
    ]
}

/// The scene of a 100x60 window's decoration at `scale`, half a pixel off the grid, on a
/// background that holds its shadow.
fn decoration<T>(scale: f64) -> ((i32, i32), Vec<DrawOp<T>>) {
    let reach = 60.0 * scale;
    let size = (
        (2.0 * reach + 100.0 * scale + 1.0).ceil() as i32,
        (2.0 * reach + 60.0 * scale + 5.0 * scale).ceil() as i32,
    );
    let mut ops = vec![background(size)];
    ops.extend(decoration_ops(
        scale,
        (100.0, 60.0),
        (reach + 0.5, reach),
        60.0,
        full(size.0, size.1),
    ));
    (size, ops)
}

/// G3's goldens: the decoration's shadow, rounded fill and border at the five scales.
#[test]
fn a_decoration_matches_the_reference_at_five_scales() {
    let env = GpuTestEnv::new("a_decoration_matches_the_reference_at_five_scales");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[]);
    let mut failures = Vec::new();
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let (size, _) = decoration::<Either>(scale);
        assert!(size.0 <= 512 && size.1 <= 512, "{size:?}");
        let name = format!("decoration at {scale}");
        let result = fx.check(&env, &second, &name, size, Tolerance::EDGED, |_| {
            decoration(scale).1
        });
        failures.extend(result.err());
    }
    assert_matches(failures);
    drop(fx);
    env.finish();
}

/// m4-plan E16: the decoration of a window wrot turns by 45° (and by 30° at 1.5) about its
/// middle: its shadow, fill and border mapped as the window is.
#[test]
fn a_turned_decoration_matches_the_reference() {
    let env = GpuTestEnv::new("a_turned_decoration_matches_the_reference");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[]);
    let mut failures = Vec::new();
    for (scale, degrees) in [(1.0, 45.0), (1.5, 30.0)] {
        let (size, _) = decoration::<Either>(scale);
        let middle = Point::new(f64::from(size.0) / 2.0, f64::from(size.1) / 2.0);
        let turn = Affine2::rotation(f64::to_radians(degrees)).about(middle);
        let name = format!("decoration at {scale} turned {degrees}");
        let result = fx.check(&env, &second, &name, size, Tolerance::EDGED, |_| {
            decoration(scale)
                .1
                .into_iter()
                .map(|op| match op {
                    DrawOp::Sdf { shape, damage, .. } => DrawOp::Sdf {
                        shape,
                        map: turn.homography(),
                        clip: None,
                        damage,
                    },
                    op => op,
                })
                .collect()
        });
        failures.extend(result.err());
    }
    assert_matches(failures);
    drop(fx);
    env.finish();
}

/// m4-plan E12: the decoration seen on a cube's face, turned 30° about the vertical axis
/// through its middle in perspective (an eye 2.4 widths away), and clipped to the left 70 %
/// of its scene in its own units (the face's edge): its shadow, fill and border projected
/// and cut off at the clip's image, as the reference does.
#[test]
fn a_projected_clipped_decoration_matches_the_reference() {
    let env = GpuTestEnv::new("a_projected_clipped_decoration_matches_the_reference");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[]);
    let mut failures = Vec::new();
    for scale in [1.0, 1.5] {
        let (size, _) = decoration::<Either>(scale);
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        let face: Homography<Framebuffer, Framebuffer> =
            Projective::translation(-w / 2.0, -h / 2.0, 0.0)
                .then(&Projective::rotation_y(f64::to_radians(30.0)))
                .then(&Projective::perspective(2.4 * w))
                .then(&Projective::translation(w / 2.0, h / 2.0, 0.0))
                .plane();
        let clip = frect(0.0, 0.0, 0.7 * w, h);
        let name = format!("decoration at {scale} on a face");
        let result = fx.check(&env, &second, &name, size, Tolerance::EDGED, |_| {
            decoration(scale)
                .1
                .into_iter()
                .map(|op| match op {
                    DrawOp::Sdf { shape, damage, .. } => DrawOp::Sdf {
                        shape,
                        map: face,
                        clip: Some(clip),
                        damage,
                    },
                    op => op,
                })
                .collect()
        });
        failures.extend(result.err());
    }
    assert_matches(failures);
    drop(fx);
    env.finish();
}

/// m4-plan E17, E18: a frame post-processed by a zoom (2.5× about a point off the pixel
/// grid, nearest, and 3× linear) and by a fisheye lens (radius 40, zoom 7) shows the same
/// pixels as the reference: the scene sampled where the warp maps each pixel. The scene
/// holds the G3 decoration and a grid of segments, which the warps magnify.
#[test]
fn post_processed_frames_match_the_reference() {
    let env = GpuTestEnv::new("post_processed_frames_match_the_reference");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[]);
    let (w, h) = SCENE;
    let ops = |_: ()| -> Vec<DrawOp<Texture>> {
        let mut ops = vec![background(SCENE)];
        ops.extend(decoration_ops(
            1.0,
            (60.0, 40.0),
            (30.5, 20.0),
            12.0,
            full(w, h),
        ));
        for i in 0..8 {
            let x = 8.0 + 15.0 * f64::from(i);
            ops.push(DrawOp::Sdf {
                shape: SdfShape::Segment {
                    from: Point::new(x, 4.0),
                    to: Point::new(x + 6.0, 90.0),
                    width: 1.5,
                    color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
                },
                map: Homography::identity(),
                clip: None,
                damage: vec![full(w, h)],
            });
        }
        ops
    };
    let mut failures = Vec::new();
    for (name, warp) in [
        (
            "zoom nearest",
            Warp::Zoom {
                center: Point::new(57.3, 41.7),
                factor: 2.5,
                filter: Filter::Nearest,
            },
        ),
        (
            "zoom linear",
            Warp::Zoom {
                center: Point::new(70.0, 50.0),
                factor: 3.0,
                filter: Filter::Linear,
            },
        ),
        (
            "fisheye",
            Warp::Fisheye {
                center: Point::new(64.2, 47.9),
                radius: 40.0,
                zoom: 7.0,
            },
        ),
    ] {
        let buffer = env.buffers().allocate(
            w.unsigned_abs(),
            h.unsigned_abs(),
            Fourcc::ARGB8888,
            Modifier::LINEAR,
            GbmUsage::Rendering,
        );
        let target = import_target(&fx.renderer, &buffer);
        let mut scene = fx.renderer.create_scene(frame_size(w, h)).expect("a scene");
        let mut backdrops = Backdrops::new();
        let mut frame = fx.renderer.frame(&mut scene, &mut backdrops, &target);
        for op in ops(()) {
            frame.record(op);
        }
        frame.post_process(warp);
        let damage = EncodeDamage::Partial(vec![Rect::from_edges(0, 0, 4, 4).expect("a rect")]);
        wait(&frame.finish(damage.clone(), &sdr()).expect("the frame"));
        let actual = target_image(&second, &buffer);
        let mut reference = RefFrame::new(w.unsigned_abs(), h.unsigned_abs(), Fourcc::ARGB8888);
        let cpu: Vec<DrawOp<RefTexture>> = ops(())
            .into_iter()
            .map(|op| op.map_textures(|_| unreachable!("no textures")))
            .collect();
        for op in cpu {
            reference.record(op);
        }
        reference.post_process(warp);
        let expected = reference.finish(&damage, None);
        failures.extend(check_within(&env, name, &expected, &actual, Tolerance::FILTERED).err());
    }
    assert_matches(failures);
    drop(fx);
    env.finish();
}

/// G3's segments (annotate's lines): horizontal, diagonal and short, 3 pixels wide, red.
#[test]
fn segments_match_the_reference() {
    let env = GpuTestEnv::new("segments_match_the_reference");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[]);
    let red = Premultiplied([1.0, 0.0, 0.0, 1.0]);
    let segment = |from: (f64, f64), to: (f64, f64)| DrawOp::Sdf {
        shape: SdfShape::Segment {
            from: Point::new(from.0, from.1),
            to: Point::new(to.0, to.1),
            width: 3.0,
            color: red,
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![full(SCENE.0, SCENE.1)],
    };
    let result = fx.check(&env, &second, "segments", SCENE, Tolerance::EDGED, |_| {
        vec![
            background(SCENE),
            segment((10.0, 10.5), (110.0, 10.5)),
            segment((12.0, 20.0), (100.0, 85.0)),
            segment((60.3, 50.2), (61.0, 52.9)),
            segment((40.0, 90.0), (40.0, 90.0)),
        ]
    });
    assert_matches(result.err().into_iter().collect());
    drop(fx);
    env.finish();
}

/// The scene pass's GPU time of `ops` on a 3840x2160 offscreen scene: the median of
/// `frames` frames after `warm_up`, from the passes' timestamps (m3-plan Z3).
fn scene_time(
    fx: &mut Fixture,
    ops: &dyn Fn(&Fixture) -> Vec<DrawOp<Texture>>,
    frames: usize,
    warm_up: usize,
) -> Duration {
    let mut scene = fx
        .renderer
        .create_scene(frame_size(3840, 2160))
        .expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut times = Vec::with_capacity(frames);
    for i in 0..warm_up + frames {
        let recorded = ops(fx);
        let mut frame = fx.renderer.offscreen_frame(&mut scene, &mut backdrops);
        for op in recorded {
            frame.record(op);
        }
        let encoded = frame
            .finish_with(EncodeDamage::Full, &sdr(), &[])
            .expect("a frame");
        wait(&encoded.fence);
        if i >= warm_up {
            match fx.renderer.frame_times(encoded.fence.point()) {
                FrameTimes::Measured(t) => times.push(t.scene),
                other => panic!("the scene's time: {other:?}"),
            }
        }
    }
    times.sort();
    times[times.len() / 2]
}

/// G2 and G3's GPU time on a 4K scene (m4-plan 6.3), measured by the scene pass's
/// timestamps against the same scene without the effect (A/B): the shadows, title bars and
/// borders of 10 SSD windows of 600x400 at scale 1.5 (budget 0.3 ms), a 2400x1500 window
/// opening (a plane at 0.9 and opacity 0.5, budget 0.3 ms) against its texture quad, the
/// same window turned 30 degrees in perspective, and a crossfade of two such windows.
/// Printed for the record (the plan's acceptance numbers come from the #[ignore]d
/// measurement without validation); a tenfold overrun fails.
#[test]
fn effect_scene_passes_are_timed_against_their_budgets() {
    let env = GpuTestEnv::new("effect_scene_passes_are_timed_against_their_budgets");
    let window = opaque_texture(2400, 1500);
    let mut fx = Fixture::new(&env, &[window.clone(), window]);
    let (frames, warm_up) = (24, 6);
    let all = full(3840, 2160);
    let base = |_: &Fixture| vec![background::<Texture>((3840, 2160))];
    let decorations = |_: &Fixture| {
        let mut ops = vec![background::<Texture>((3840, 2160))];
        for i in 0..10 {
            let (col, row) = (f64::from(i % 5), f64::from(i / 5));
            let at = (60.0 + col * 740.0, 120.0 + row * 1000.0);
            ops.extend(decoration_ops(1.5, (600.0, 400.0), at, 25.0, all));
        }
        ops
    };
    let window_plane = |place: PlanePlace| {
        move |fx: &Fixture| {
            let mut ops = base(fx);
            ops.push(DrawOp::Plane {
                tex: fx.textures[0].0.clone(),
                draw: PlaneDraw {
                    sampling: whole(2400, 1500),
                    place,
                    tint: Premultiplied([0.5; 4]),
                    filter: Filter::Linear,
                    color: Default::default(),
                },
                damage: vec![all],
            });
            ops
        }
    };
    let window_rect = frect(720.0, 330.0, 3120.0, 1830.0);
    let window_quad = |fx: &Fixture| {
        let mut ops = base(fx);
        ops.push(DrawOp::Texture {
            tex: fx.textures[0].0.clone(),
            draw: TextureDraw {
                src: whole(2400, 1500).src,
                dst: rect(720, 330, 3120, 1830),
                uv_transform: Transform::Normal,
                y_invert: false,
                alpha: 0.5,
                filter: Filter::Linear,
                color: Default::default(),
                added_rows: 0,
            },
            damage: vec![all],
            blend: true,
        });
        ops
    };
    let center = Point::new(1920.0, 1080.0);
    let opening = PlanePlace {
        plane: window_rect,
        transform: Affine2::scaling(0.9, 0.9).about(center).homography(),
        radii: CornerRadii::uniform(9.0),
    };
    let turned = PlanePlace {
        plane: window_rect,
        transform: Projective::<Framebuffer, Framebuffer>::translation(-1920.0, -1080.0, 0.0)
            .then(&Projective::rotation_y(std::f64::consts::FRAC_PI_6))
            .then(&Projective::perspective(4000.0))
            .then(&Projective::translation(1920.0, 1080.0, 0.0))
            .plane(),
        radii: CornerRadii::SQUARE,
    };
    let crossfade = |fx: &Fixture| {
        let mut ops = base(fx);
        ops.push(DrawOp::Crossfade {
            old: fx.textures[0].0.clone(),
            new: fx.textures[1].0.clone(),
            draw: CrossfadeDraw {
                old: whole(2400, 1500),
                new: whole(2400, 1500),
                place: PlanePlace::at(window_rect),
                t: 0.5,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                adapt: None,
            },
            damage: vec![all],
        });
        ops
    };
    let plain = scene_time(&mut fx, &base, frames, warm_up);
    let shapes = scene_time(&mut fx, &decorations, frames, warm_up);
    let shadows_alone = |_: &Fixture| {
        let mut ops = vec![background::<Texture>((3840, 2160))];
        for i in 0..10 {
            let (col, row) = (f64::from(i % 5), f64::from(i / 5));
            let at = (60.0 + col * 740.0, 120.0 + row * 1000.0);
            let one: Vec<DrawOp<Texture>> = decoration_ops(1.5, (600.0, 400.0), at, 25.0, all);
            ops.extend(one.into_iter().take(1));
        }
        ops
    };
    let shadows = scene_time(&mut fx, &shadows_alone, frames, warm_up);
    let quad = scene_time(&mut fx, &window_quad, frames, warm_up);
    let plane = scene_time(&mut fx, &window_plane(opening), frames, warm_up);
    let perspective = scene_time(&mut fx, &window_plane(turned), frames, warm_up);
    let faded = scene_time(&mut fx, &crossfade, frames, warm_up);
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let diff = |a: Duration, b: Duration| ms(a) - ms(b);
    let report = format!(
        "G2/G3 scene pass, 3840x2160 FP16, median of {frames} frames (validation on):\n\
         clear only: {:.3} ms\n\
         10 SSD decorations of 600x400 (shadow, title bar, border) at 1.5: {:.3} ms, +{:.3} ms \
         (budget 0.3); their shadows alone +{:.3} ms\n\
         2400x1500 window as a texture quad at 0.5: {:.3} ms\n\
         the same as a plane at 0.9, rounded: {:.3} ms, +{:.3} ms over the quad (budget 0.3)\n\
         the same turned 30 degrees in perspective: {:.3} ms, +{:.3} ms over the quad\n\
         a crossfade of two such windows: {:.3} ms, +{:.3} ms over the quad\n",
        ms(plain),
        ms(shapes),
        diff(shapes, plain),
        diff(shadows, plain),
        ms(quad),
        ms(plane),
        diff(plane, quad),
        ms(perspective),
        diff(perspective, quad),
        ms(faded),
        diff(faded, quad),
    );
    let path = env.artifact_dir().join("result.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{report}");
    assert!(diff(shapes, plain) < 3.0, "{report}");
    assert!(diff(plane, quad) < 3.0, "{report}");
    drop(fx);
    env.finish();
}

/// G4's GPU time on a 4K scene (m4-plan 6.3), by the scene pass's timestamps against the
/// same window as a texture quad (A/B): a 2400x1500 window on a wobbly mesh (budget 0.3 ms,
/// a single surface), and squeezing at a half (minimize, budget 0.3 ms). Printed for the
/// record (validation on; the acceptance numbers come from the measurement without it); a
/// tenfold overrun fails.
#[test]
fn mesh_scene_passes_are_timed_against_their_budgets() {
    let env = GpuTestEnv::new("mesh_scene_passes_are_timed_against_their_budgets");
    let mut fx = Fixture::new(&env, &[opaque_texture(2400, 1500)]);
    let (frames, warm_up) = (24, 6);
    let all = full(3840, 2160);
    let window_rect = frect(720.0, 330.0, 3120.0, 1830.0);
    let window_quad = |fx: &Fixture| {
        vec![
            background::<Texture>((3840, 2160)),
            DrawOp::Texture {
                tex: fx.textures[0].0.clone(),
                draw: TextureDraw {
                    src: whole(2400, 1500).src,
                    dst: rect(720, 330, 3120, 1830),
                    uv_transform: Transform::Normal,
                    y_invert: false,
                    alpha: 1.0,
                    filter: Filter::Linear,
                    color: Default::default(),
                    added_rows: 0,
                },
                damage: vec![all],
                blend: true,
            },
        ]
    };
    let window_mesh = |surface: MeshSurface| {
        move |fx: &Fixture| {
            vec![
                background::<Texture>((3840, 2160)),
                DrawOp::Mesh {
                    tex: fx.textures[0].0.clone(),
                    draw: MeshDraw {
                        sampling: whole(2400, 1500),
                        surface,
                        size: Size::new(2400.0, 1500.0).expect("a size"),
                        radii: CornerRadii::uniform(9.0),
                        tint: Premultiplied([1.0; 4]),
                        filter: Filter::Linear,
                        adapt: None,
                    },
                    damage: vec![all],
                },
            ]
        }
    };
    let into = frect(1880.0, 2100.0, 1960.0, 2160.0);
    let squeezing = MeshSurface::squeeze(window_rect, into, 0.5, SqueezeLead::Bottom);
    let quad = scene_time(&mut fx, &window_quad, frames, warm_up);
    let wobbly = scene_time(
        &mut fx,
        &window_mesh(wobbled(window_rect, 220.0)),
        frames,
        warm_up,
    );
    let squeeze = scene_time(&mut fx, &window_mesh(squeezing), frames, warm_up);
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let diff = |a: Duration, b: Duration| ms(a) - ms(b);
    let report = format!(
        "G4 scene pass, 3840x2160 FP16, median of {frames} frames (validation on):\n\
         2400x1500 window as a texture quad: {:.3} ms\n\
         the same on a wobbly mesh: {:.3} ms, +{:.3} ms over the quad (budget 0.3)\n\
         the same squeezing at a half: {:.3} ms, +{:.3} ms over the quad (budget 0.3)\n",
        ms(quad),
        ms(wobbly),
        diff(wobbly, quad),
        ms(squeeze),
        diff(squeeze, quad),
    );
    let path = env.artifact_dir().join("result.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{report}");
    assert!(diff(wobbly, quad) < 3.0, "{report}");
    assert!(diff(squeeze, quad) < 3.0, "{report}");
    drop(fx);
    env.finish();
}

/// E8's GPU time on a 4K scene (m4-plan 6.3: a vswitch slide between two groups, budget
/// 1.0 ms of the scene pass): a slide redraws the whole output every frame, with the windows
/// of both groups where they are halfway (each moved by half the output's width and the gap,
/// as `fx` slides them). Timed by the scene pass's timestamps against the same group drawn
/// whole and still, and against a clear alone. Printed for the record (validation on); a
/// tenfold overrun fails.
#[test]
fn a_group_slide_scene_pass_is_timed_against_its_budget() {
    let env = GpuTestEnv::new("a_group_slide_scene_pass_is_timed_against_its_budget");
    let mut fx = Fixture::new(&env, &[opaque_texture(1200, 700)]);
    let (frames, warm_up) = (24, 6);
    let all = full(3840, 2160);
    // Six windows of a group, in two rows of three.
    let group = |fx: &Fixture, shift: i32| -> Vec<DrawOp<Texture>> {
        (0..6)
            .filter_map(|i| {
                let (x, y) = (60 + (i % 3) * 1250 + shift, 120 + (i / 3) * 1000);
                let dst = rect(x, y, x + 1200, y + 700);
                let damage = dst.intersection(&all)?;
                Some(DrawOp::Texture {
                    tex: fx.textures[0].0.clone(),
                    draw: TextureDraw {
                        src: whole(1200, 700).src,
                        dst,
                        uv_transform: Transform::Normal,
                        y_invert: false,
                        alpha: 1.0,
                        filter: Filter::Nearest,
                        color: Default::default(),
                        added_rows: 0,
                    },
                    damage: vec![damage],
                    blend: false,
                })
            })
            .collect()
    };
    let cleared = |_: &Fixture| vec![background::<Texture>((3840, 2160))];
    let still = |fx: &Fixture| {
        let mut ops = cleared(fx);
        ops.extend(group(fx, 0));
        ops
    };
    let half = (3840 + 20) / 2;
    let sliding = |fx: &Fixture| {
        let mut ops = cleared(fx);
        ops.extend(group(fx, -half));
        ops.extend(group(fx, 3860 - half));
        ops
    };
    let clear = scene_time(&mut fx, &cleared, frames, warm_up);
    let whole_group = scene_time(&mut fx, &still, frames, warm_up);
    let slide = scene_time(&mut fx, &sliding, frames, warm_up);
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let report = format!(
        "E8 scene pass, 3840x2160 FP16, median of {frames} frames (validation on):\n\
         clear only: {:.3} ms\n\
         one group of six 1200x700 windows, still: {:.3} ms\n\
         two groups halfway through a slide: {:.3} ms, +{:.3} ms over the clear (budget 1.0), \
         {:+.3} ms against the group still\n",
        ms(clear),
        ms(whole_group),
        ms(slide),
        ms(slide) - ms(clear),
        ms(slide) - ms(whole_group),
    );
    let path = env.artifact_dir().join("result.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{report}");
    assert!(ms(slide) - ms(clear) < 10.0, "{report}");
    drop(fx);
    env.finish();
}
