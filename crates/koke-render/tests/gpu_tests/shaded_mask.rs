// SPDX-License-Identifier: GPL-3.0-or-later
//! A glass on a bent surface whose mask a user's shader draws (`DrawOp::MeshGlass`'s `shade`):
//! `user/cut.frag` keeps the window left of `p0.x` of its width, at an opacity of `p0.y`. The
//! blur shows where the shader keeps the mask, at the opacity it gives it, and nowhere else;
//! past the frame's common budget, without a ready pipeline or without an image for the mask it
//! shows nowhere. Each submission is a few draws on 192×96 pixels (far under 200 ms).

use koke_geom::{Framebuffer, Rect, Size, Transform};
use koke_gpu::spirv_bounds::Allowance;
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{Fourcc, Modifier, Pipeline, PipelineDesc};
use koke_render::ops::{
    BlurFilter, CornerRadii, DrawOp, Filter, Glass, GlassId, MaskShade, MeshDraw, MeshSurface,
    Premultiplied, Sampling, UserValues,
};
use koke_render::reference::Image8;
use koke_render::{
    Backdrops, EncodeDamage, Renderer, SceneBuffer, ShmFormat, Texture, UserDrawKey, UserPipeline,
    UserPipelineLookup, UserShaderCost, UserVertex, ValidatedSpirv,
};

use super::support::{buffer_size, frame_size, full, rect, sdr, target_image, wait};

const W: i32 = 192;
const H: i32 = 96;
/// The window's box before it is bent.
const WINDOW: (f64, f64, f64, f64) = (32.0, 16.0, 160.0, 80.0);
/// Rows well inside the window, and its columns left and right of a cut at half its width.
const ROWS: std::ops::Range<u32> = 28..68;
const LEFT: std::ops::Range<u32> = 44..88;
const RIGHT: std::ops::Range<u32> = 104..148;

/// The test's table: the cutting shader's pipeline, at a cost of the test's.
struct Cut {
    key: UserDrawKey,
    pipeline: Pipeline,
    cost: UserShaderCost,
}

impl Cut {
    fn new(env: &GpuTestEnv) -> Self {
        let words = include_bytes!("user/cut.frag.spv")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect();
        let shader =
            ValidatedSpirv::new(words, UserVertex::Mesh, Allowance { demote: false }, true)
                .expect("cut.frag is within the bounds of a window mesh");
        let key = UserDrawKey {
            shader: [11; 32],
            vertex: UserVertex::Mesh,
        };
        let (vertex, fragment) = shader.shaders();
        let pipeline = env
            .device()
            .create_pipeline(&PipelineDesc {
                vertex,
                fragment,
                target: UserDrawKey::TARGET,
                blend: UserDrawKey::BLEND,
                geometry: key.geometry(),
            })
            .expect("the user pipeline");
        Self {
            key,
            pipeline,
            cost: UserShaderCost {
                instructions: 30,
                samples: 1,
            },
        }
    }
}

impl UserPipelineLookup for Cut {
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>> {
        (*key == self.key).then_some(UserPipeline {
            pipeline: &self.pipeline,
            samples: [true, false],
            cost: self.cost,
        })
    }
}

/// Stripes of 4 px: what the glass blurs to nearly one color.
fn stripes() -> impl Iterator<Item = DrawOp<Texture>> {
    let clear = DrawOp::Clear {
        color: Premultiplied([0.1, 0.1, 0.8, 1.0]),
        at: vec![full(W, H)],
    };
    std::iter::once(clear).chain((0..W / 8).map(|i| DrawOp::Solid {
        dst: rect(i * 8, 0, i * 8 + 4, H),
        damage: vec![full(W, H)],
        color: Premultiplied([0.9, 0.6, 0.1, 1.0]),
    }))
}

/// The window's glass: on `surface`, its mask drawn by `shade` if any, over `damage`.
struct Shown {
    surface: MeshSurface,
    shade: Option<MaskShade>,
    damage: Rect<i32, Framebuffer>,
}

impl Shown {
    fn flat(shade: Option<MaskShade>) -> Self {
        let (l, t, r, b) = WINDOW;
        Self {
            surface: MeshSurface::flat(Rect::from_edges(l, t, r, b).expect("a rect")),
            shade,
            damage: full(W, H),
        }
    }
}

/// The image of the stripes under `glass` (if any) in a scene of its own, and the user
/// pipelines the frame drew.
fn frame(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    users: &Cut,
    mask: &Texture,
    glass: Option<&Shown>,
) -> (Image8, Vec<UserDrawKey>) {
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    frame_of(env, second, renderer, &mut scene, users, mask, glass)
}

/// As [`frame`], the next frame of `scene`.
fn frame_of(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    scene: &mut SceneBuffer,
    users: &Cut,
    mask: &Texture,
    glass: Option<&Shown>,
) -> (Image8, Vec<UserDrawKey>) {
    let buffer = env.buffers().allocate(
        W.unsigned_abs(),
        H.unsigned_abs(),
        Fourcc::ARGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = super::import_target(renderer, &buffer);
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(scene, &mut backdrops, &target);
    frame.user_pipelines(users);
    for op in stripes() {
        frame.record(op);
    }
    if let Some(shown) = glass {
        let draw = MeshDraw {
            sampling: Sampling {
                src: Rect::from_edges(0.0, 0.0, 16.0, 16.0).expect("a rect"),
                uv_transform: Transform::Normal,
                y_invert: false,
            },
            surface: shown.surface,
            size: Size::new(WINDOW.2 - WINDOW.0, WINDOW.3 - WINDOW.1).expect("a size"),
            radii: CornerRadii::SQUARE,
            tint: Premultiplied([1.0; 4]),
            filter: Filter::Linear,
            adapt: None,
        };
        let region = draw
            .bounds()
            .and_then(|b| b.round_out().ok())
            .expect("bounds");
        let key = frame.glass(
            &Glass {
                id: GlassId(5),
                context: 0,
                region,
                filter: BlurFilter::new(12.0),
            },
            &[],
        );
        frame.record(DrawOp::MeshGlass {
            key,
            mask: mask.clone(),
            shade: shown.shade,
            draw,
            damage: vec![shown.damage],
        });
    }
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &[])
        .expect("the frame");
    wait(&encoded.fence);
    (target_image(second, &buffer), encoded.user_drawn)
}

fn shade(users: &Cut, kept: f32, opacity: f32) -> Option<MaskShade> {
    Some(MaskShade {
        pipeline: users.key,
        values: UserValues::packed(&[kept, opacity], &[], UserVertex::Mesh).expect("2 values"),
    })
}

/// The largest difference of a color code of `a` and `b` over `columns` of [`ROWS`], `mix` of
/// `b` and `c` in `b`'s place.
fn apart(a: &Image8, (b, c, mix): (&Image8, &Image8, f64), columns: std::ops::Range<u32>) -> u32 {
    ROWS.flat_map(|y| columns.clone().map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let (a, b, c) = (a.rgba(x, y), b.rgba(x, y), c.rgba(x, y));
            (0..3).map(move |i| {
                let expected = f64::from(b[i]) * mix + f64::from(c[i]) * (1.0 - mix);
                (f64::from(a[i]) - expected).abs().round() as u32
            })
        })
        .max()
        .expect("pixels")
}

/// A mask of opaque white: the glass covers the whole window.
fn white(renderer: &mut Renderer) -> Texture {
    let image = Image8::from_fn(16, 16, Fourcc::ARGB8888, |_, _| [255; 4]);
    let texture = renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            buffer_size(16, 16),
            image.stride,
            &image.bytes,
        )
        .expect("a texture");
    renderer.flush_uploads().expect("the upload");
    texture
}

/// The blur shows where the shader keeps the mask, as strong as the shader leaves it, and
/// nothing of it where the shader makes the window clear; on a bent surface the shader keeps
/// whole it is the glass of the plain mask; and it is drawn only where the glass is damaged.
#[test]
fn a_glass_shows_its_blur_where_the_users_shader_keeps_the_window() {
    let env = GpuTestEnv::new("a_glass_shows_its_blur_where_the_users_shader_keeps_the_window");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mask = white(&mut renderer);
    let users = Cut::new(&env);
    let mut draw =
        |glass: Option<&Shown>| frame(&env, &second, &mut renderer, &users, &mask, glass);

    let (raw, _) = draw(None);
    let (plain, none) = draw(Some(&Shown::flat(None)));
    assert_eq!(none, [], "a plain mask draws no user's shader");
    assert!(
        apart(&plain, (&raw, &raw, 1.0), LEFT) > 40,
        "the plain glass blurs the stripes"
    );

    let (cut, drawn) = draw(Some(&Shown::flat(shade(&users, 0.5, 1.0))));
    assert_eq!(drawn, [users.key], "told as a user's shader drawn");
    assert!(
        apart(&cut, (&plain, &plain, 1.0), LEFT) <= 1,
        "kept: blurred"
    );
    assert!(apart(&cut, (&raw, &raw, 1.0), RIGHT) == 0, "cut: as it was");

    let (half, _) = draw(Some(&Shown::flat(shade(&users, 1.0, 0.5))));
    for columns in [LEFT, RIGHT] {
        let off = apart(&half, (&plain, &raw, 0.5), columns);
        assert!(off <= 2, "half the glass: {off} codes off");
    }

    let (l, t, r, b) = WINDOW;
    let window = Rect::from_edges(l, t, r, b).expect("a rect");
    let bent = |shade| Shown {
        surface: super::effects::wobbled(window, 5.0),
        ..Shown::flat(shade)
    };
    let (bent_plain, _) = draw(Some(&bent(None)));
    let (bent_whole, _) = draw(Some(&bent(shade(&users, 2.0, 1.0))));
    for columns in [LEFT, RIGHT] {
        let off = apart(&bent_whole, (&bent_plain, &bent_plain, 1.0), columns);
        assert!(off <= 1, "on a bent surface: {off} codes off");
    }

    let corner = Shown {
        damage: rect(0, 0, 100, H),
        ..Shown::flat(shade(&users, 1.0, 1.0))
    };
    let (damaged, _) = draw(Some(&corner));
    assert!(apart(&damaged, (&plain, &plain, 1.0), LEFT) <= 1);
    assert!(apart(&damaged, (&raw, &raw, 1.0), RIGHT) == 0, "undamaged");

    drop((mask, users, renderer));
    env.finish();
}

/// A mask that cannot be drawn leaves no blur at all, never the uncut mask's, and the frame is
/// drawn: a shader past the common budget, one without a ready pipeline, and a pool of images
/// without room for the mask. Once there is room again the glass is back.
#[test]
fn a_glass_whose_mask_cannot_be_drawn_shows_no_blur() {
    let env = GpuTestEnv::new("a_glass_whose_mask_cannot_be_drawn_shows_no_blur");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mask = white(&mut renderer);
    let mut users = Cut::new(&env);
    let (raw, _) = frame(&env, &second, &mut renderer, &users, &mask, None);
    let shown = Shown::flat(shade(&users, 0.5, 1.0));

    let cost = users.cost;
    users.cost = UserShaderCost {
        instructions: u32::MAX,
        samples: 0,
    };
    let (heavy, drawn) = frame(&env, &second, &mut renderer, &users, &mask, Some(&shown));
    assert_eq!(drawn, []);
    assert!(heavy.bytes == raw.bytes, "past the budget: no glass");
    users.cost = cost;

    let mut unready = Shown::flat(shade(&users, 0.5, 1.0));
    if let Some(shade) = &mut unready.shade {
        shade.pipeline.shader = [12; 32];
    }
    let (image, _) = frame(&env, &second, &mut renderer, &users, &mask, Some(&unready));
    assert!(image.bytes == raw.bytes, "no ready pipeline: no glass");

    let budget = renderer.offscreen_use().budget;
    renderer.set_offscreen_budget(0);
    let (image, drawn) = frame(&env, &second, &mut renderer, &users, &mask, Some(&shown));
    assert_eq!(drawn, []);
    assert!(image.bytes == raw.bytes, "no image for the mask: no glass");
    renderer.set_offscreen_budget(budget);
    let (image, _) = frame(&env, &second, &mut renderer, &users, &mask, Some(&shown));
    assert!(
        apart(&image, (&raw, &raw, 1.0), LEFT) > 40,
        "the glass is back"
    );

    drop((mask, users, renderer));
    env.finish();
}

/// The masks of an output's frames are drawn in the images its scene keeps: frame after frame,
/// the surface bending on, a glass needs no more room of the pool than its first frame took
/// (what a frame lets go of comes back with the pool's maintenance alone, which the app runs
/// about once a second); a frame without a shaded mask lets the images go.
#[test]
fn a_glass_a_shader_masks_frame_after_frame_keeps_its_blur_in_the_room_of_one_image() {
    let env = GpuTestEnv::new("a_glass_a_shader_masks_frame_after_frame");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mask = white(&mut renderer);
    let users = Cut::new(&env);
    let (raw, _) = frame(&env, &second, &mut renderer, &users, &mask, None);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let (l, t, r, b) = WINDOW;
    let window = Rect::from_edges(l, t, r, b).expect("a rect");
    let before = renderer.offscreen_use();
    // The largest first: an image grows with the size class of its mask.
    for bent in (0..6).rev() {
        let shown = Shown {
            surface: super::effects::wobbled(window, f64::from(bent)),
            ..Shown::flat(shade(&users, 2.0, 1.0))
        };
        let shown = Some(&shown);
        let (image, drawn) = frame_of(
            &env,
            &second,
            &mut renderer,
            &mut scene,
            &users,
            &mask,
            shown,
        );
        assert_eq!(drawn, [users.key], "frame {bent}: its mask is drawn");
        assert!(
            apart(&image, (&raw, &raw, 1.0), LEFT) > 40,
            "frame {bent}: the blur stays"
        );
        // From the first frame on: no room but what it took.
        renderer.set_offscreen_budget(renderer.offscreen_use().in_use);
    }
    renderer.set_offscreen_budget(before.budget);
    frame_of(
        &env,
        &second,
        &mut renderer,
        &mut scene,
        &users,
        &mask,
        None,
    );
    let now = koke_time::MonoTime::ORIGIN;
    renderer.maintain_offscreen(now).expect("the maintenance");
    renderer.maintain_offscreen(now).expect("the maintenance");
    assert_eq!(
        renderer.offscreen_use().in_use,
        before.in_use,
        "the scene lets its image go"
    );

    drop((mask, users, scene, renderer));
    env.finish();
}
