// SPDX-License-Identifier: GPL-3.0-or-later
//! The glasses of a frame (m6-plan 5 U8's notes): the content cache's rule (the filter-run
//! counter's cases (1) to (5) of the CP-M6-1 note; case (6) is the blur monitor's), the
//! batches in drawing order (note (1)), and the draws of the Aero paints.

use koke_color::{EncodePlan, OutputColor};
use koke_geom::{Buffer, Framebuffer, Homography, Point, Rect, Size};
use koke_gpu::Load;

use super::{
    DisplayList, Draw, EncodeSpec, FramePlan, Pass, PipelineKind, Push, Source, TileRead, plan,
};
use crate::backdrop::{BackdropKey, Backdrops};
use crate::frame::EncodeDamage;
use crate::ops::{
    BlendMode, BlurFilter, CornerRadii, DrawOp, Filter, Glass, GlassId, Gradient, GradientShape,
    GradientStop, ImageAnchor, ImagePaint, Paint, Piece, Premultiplied, RoundedRect, Sampling,
    SdfShape, Straight,
};
use crate::plan::{BlendBase, BlendPass};
use crate::scene::EncodeFormat;

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
    Rect::from_edges(l, t, r, b).unwrap()
}

fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
    Rect::from_edges(l, t, r, b).unwrap()
}

fn scene() -> Size<i32, Framebuffer> {
    Size::new(400, 300).unwrap()
}

fn glass(id: u64, region: Rect<i32, Framebuffer>) -> Glass {
    Glass {
        id: GlassId(id),
        context: 1,
        region,
        filter: BlurFilter::new(12.0),
    }
}

fn solid(dst: Rect<i32, Framebuffer>) -> DrawOp<u32> {
    DrawOp::Solid {
        dst,
        damage: vec![dst],
        color: Premultiplied([0.5, 0.25, 0.0, 1.0]),
    }
}

fn back(key: &BackdropKey, dst: Rect<i32, Framebuffer>) -> DrawOp<u32> {
    DrawOp::Backdrop {
        key: key.clone(),
        dst,
        damage: vec![dst],
    }
}

/// One frame of an output: its display list on `backdrops`, submitted at the end.
struct Frame<'b> {
    backdrops: &'b mut Backdrops,
    list: DisplayList<u32>,
}

impl<'b> Frame<'b> {
    fn begin(backdrops: &'b mut Backdrops) -> Self {
        backdrops.begin_frame();
        Self {
            backdrops,
            list: DisplayList::default(),
        }
    }

    fn record(&mut self, op: DrawOp<u32>) {
        self.list.record(op);
    }

    fn glass(&mut self, g: &Glass, below: &[Rect<i32, Framebuffer>]) -> BackdropKey {
        let reusable = self.list.glass_reusable(self.backdrops, scene(), g, below);
        let key = self.list.glass(self.backdrops, scene(), g, below);
        assert_eq!(
            reusable,
            self.list.captures.iter().all(|c| c.key != key),
            "glass_reusable tells what glass does"
        );
        key
    }

    fn submit(self) -> DisplayList<u32> {
        self.backdrops.commit_frame();
        self.list
    }
}

fn runs(b: &Backdrops) -> u64 {
    b.glass_stats().runs
}

/// A frame that draws the wallpaper, then the glass `g` and a tint over it.
fn glass_frame(b: &mut Backdrops, g: &Glass, below: &[Rect<i32, Framebuffer>]) -> BackdropKey {
    let mut f = Frame::begin(b);
    f.record(solid(Rect::from_size(scene())));
    let key = f.glass(g, below);
    f.record(back(&key, g.region));
    f.submit();
    key
}

/// (1) Damage elsewhere only: the glass draws its earlier blur and the filter does not run.
#[test]
fn damage_elsewhere_runs_no_filter() {
    let mut b = Backdrops::new();
    let g = glass(1, rect(100, 80, 200, 160));
    let first = glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 1);
    let read = g.filter.read_region(g.region, scene()).unwrap();
    let far = rect(read.right() + 1, 0, read.right() + 20, 20);
    let again = glass_frame(&mut b, &g, &[far]);
    assert_eq!(again, first, "the same backdrop");
    assert_eq!(runs(&b), 1);
    assert_eq!(b.glass_stats().reuses, 1);
}

/// (2) A change under the glass where it reads (in the reach past its region too) blurs
/// it anew.
#[test]
fn a_change_where_the_glass_reads_runs_the_filter() {
    let mut b = Backdrops::new();
    let g = glass(1, rect(100, 80, 200, 160));
    let first = glass_frame(&mut b, &g, &[]);
    let read = g.filter.read_region(g.region, scene()).unwrap();
    assert!(
        read.left() < 100,
        "the read region reaches past the glass: {read:?}"
    );
    let in_reach = rect(read.left(), 100, read.left() + 1, 101);
    let again = glass_frame(&mut b, &g, &[in_reach]);
    assert_ne!(again, first);
    assert_eq!(runs(&b), 2);
    let inside = rect(150, 120, 151, 121);
    glass_frame(&mut b, &g, &[inside]);
    assert_eq!(runs(&b), 3);
}

/// (3) A glass that moved (over a still wallpaper: no damage under its new place), a new
/// radius, and a new context (the output's scale or transform) blur anew; the same key
/// does not.
#[test]
fn a_moved_glass_a_new_radius_or_context_runs_the_filter() {
    let mut b = Backdrops::new();
    let mut g = glass(1, rect(100, 80, 200, 160));
    glass_frame(&mut b, &g, &[]);
    g.region = rect(101, 80, 201, 160);
    glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 2, "moved");
    g.filter = BlurFilter::new(13.0);
    glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 3, "radius");
    g.context = 2;
    glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 4, "scale or transform");
    g.filter = g.filter.with_seed(7);
    glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 5, "seed");
    glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 5, "the same key");
}

/// (4) A change of the lower glass's tint (its color multiply) blurs it anew, and so the
/// glass above it that reads it, though nothing else changed under that one; a glass
/// beside them keeps its blur.
#[test]
fn a_lower_glass_blurred_anew_blurs_the_glass_above_it() {
    let mut b = Backdrops::new();
    let mut low = glass(1, rect(50, 50, 200, 150));
    let high = glass(2, rect(150, 100, 240, 190));
    let beside = glass(3, rect(320, 220, 390, 290));
    let frame = |b: &mut Backdrops, low: &Glass| {
        let mut f = Frame::begin(b);
        f.record(solid(Rect::from_size(scene())));
        for g in [low, &high, &beside] {
            let key = f.glass(g, &[]);
            f.record(back(&key, g.region));
        }
        f.submit();
    };
    frame(&mut b, &low);
    assert_eq!(runs(&b), 3);
    frame(&mut b, &low);
    assert_eq!(runs(&b), 3, "nothing changed");
    low.filter = low
        .filter
        .with_multiply(Premultiplied([0.5, 0.5, 0.5, 1.0]));
    frame(&mut b, &low);
    assert_eq!(runs(&b), 5, "the lower glass and the one above it");
}

/// (5) After a device loss the output's backdrops are new (another table): every glass
/// blurs anew, and the old table's backdrops draw nothing in it, nor does it hold them (what
/// a glass that kept its blurs asks: J-4861's (c)).
#[test]
fn new_backdrops_after_a_loss_run_the_filter() {
    let mut lost = Backdrops::new();
    let g = glass(1, rect(100, 80, 200, 160));
    let old = glass_frame(&mut lost, &g, &[]);
    let mut b = Backdrops::new();
    let new = glass_frame(&mut b, &g, &[]);
    assert_ne!(old, new);
    assert_eq!(runs(&b), 1);
    b.begin_frame();
    assert_eq!(b.drawable_area(&old), None);
    assert!(!b.holds(&old));
    assert!(b.holds(&new));
    assert!(lost.holds(&old));
}

/// A frame that was not submitted leaves no blur to reuse; a glass forgotten blurs anew.
#[test]
fn an_unsubmitted_or_forgotten_glass_runs_the_filter() {
    let mut b = Backdrops::new();
    let g = glass(1, rect(100, 80, 200, 160));
    {
        let mut f = Frame::begin(&mut b);
        f.glass(&g, &[]);
    }
    glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 2, "the dropped frame's blur draws nothing");
    glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 2);
    b.forget_glass(g.id);
    glass_frame(&mut b, &g, &[]);
    assert_eq!(runs(&b), 3);
}

/// The plan of `list` on [`scene`] with the SDR encode; every backdrop of `backdrops` draws
/// as it says.
fn plan_of(list: &DisplayList<u32>, backdrops: &Backdrops) -> FramePlan {
    let color: EncodePlan = OutputColor::Sdr.encode_plan();
    let spec = EncodeSpec {
        scanout: false,
        damage: &EncodeDamage::Full,
        color: &color,
        format: EncodeFormat::Bgra8,
        opaque: false,
        cursor: TileRead::None,
        warp: None,
    };
    plan(
        list,
        scene(),
        &[spec],
        |k| backdrops.drawable(k),
        |_: &u32| Size::<i32, Buffer>::new(16, 16).unwrap(),
    )
    .unwrap()
}

/// The windows of reference::frame's `glasses` scene, wider: A's glass, tint and client;
/// B over A; C apart. B's glass reads A's, so it opens a new batch; C's reads none of what
/// was recorded since B's capture, so it joins B's (note (1)): two batches, in drawing order.
#[test]
fn glasses_batch_in_drawing_order() {
    let mut b = Backdrops::new();
    let mut f = Frame::begin(&mut b);
    f.record(solid(Rect::from_size(scene())));
    let windows = [
        (glass(1, rect(20, 20, 140, 120)), rect(40, 40, 120, 100)),
        (glass(2, rect(100, 60, 240, 180)), rect(120, 80, 220, 160)),
        (glass(3, rect(330, 200, 395, 290)), rect(340, 210, 380, 280)),
    ];
    let mut points = Vec::new();
    for (g, client) in &windows {
        let key = f.glass(g, &[]);
        points.push(f.list.captures.last().unwrap().before);
        f.record(back(&key, g.region));
        f.record(solid(g.region));
        f.record(solid(*client));
    }
    assert_eq!(points, [1, 4, 4]);
    let list = f.submit();
    b.begin_frame();
    let p = plan_of(&list, &b);
    let kinds: Vec<_> = p
        .passes
        .iter()
        .map(|pass| match pass {
            Pass::Scene(_) => "scene",
            Pass::Blur(batch) => {
                assert!(batch.captures.len() <= 2, "{batch:?}");
                "blur"
            }
            Pass::Encode { .. } => "encode",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["scene", "blur", "scene", "blur", "scene", "encode"]);
    let batches: Vec<&super::BlurBatch> = p
        .passes
        .iter()
        .filter_map(|pass| match pass {
            Pass::Blur(batch) => Some(batch),
            _ => None,
        })
        .collect();
    assert_eq!(batches[0].captures, [0]);
    assert_eq!(batches[1].captures, [1, 2]);
    assert_eq!(b.glass_stats().batches, 2);
}

/// A blur capture that is not a glass's never joins a batch, and closes the open one.
#[test]
fn a_plain_capture_closes_the_batch() {
    let mut b = Backdrops::new();
    let mut f = Frame::begin(&mut b);
    f.record(solid(Rect::from_size(scene())));
    f.glass(&glass(1, rect(10, 10, 60, 60)), &[]);
    f.list.capture(
        f.backdrops,
        scene(),
        rect(300, 200, 350, 250),
        crate::ops::BackdropEffect::Blur(BlurFilter::new(4.0)),
    );
    f.record(solid(rect(0, 0, 1, 1)));
    f.glass(&glass(2, rect(200, 100, 250, 150)), &[]);
    let points: Vec<usize> = f.list.captures.iter().map(|c| c.before).collect();
    assert_eq!(points, [1, 1, 2]);
}

/// Each level of a batch's chain is drawn over its captures' rectangles of that level
/// (from the level below, bilinearly), and each capture's own image from the level below
/// its own; a capture of a lower level draws fewer levels.
#[test]
fn a_batch_halves_each_level_over_its_captures() {
    let mut b = Backdrops::new();
    let mut f = Frame::begin(&mut b);
    f.record(solid(Rect::from_size(scene())));
    let big = glass(1, rect(20, 20, 140, 120));
    let mut small = glass(2, rect(300, 180, 390, 290));
    small.filter = BlurFilter::new(4.0);
    f.glass(&big, &[]);
    f.glass(&small, &[]);
    let list = f.submit();
    b.begin_frame();
    let p = plan_of(&list, &b);
    let Some(Pass::Blur(batch)) = p.passes.iter().find(|p| matches!(p, Pass::Blur(_))) else {
        panic!("a blur pass");
    };
    let (kb, ks) = (big.filter.level(), small.filter.level());
    assert_eq!((kb, ks), (4, 2));
    let layouts: Vec<_> = list
        .captures
        .iter()
        .map(|c| c.blur.clone().unwrap())
        .collect();
    assert_eq!(
        batch.levels.len(),
        3,
        "levels 1 to 3 for the big glass's level 4"
    );
    let scissors = |j: usize| -> Vec<Rect<i32, Framebuffer>> {
        batch.levels[j].draws.iter().map(|d| d.scissor).collect()
    };
    assert_eq!(scissors(0), [layouts[0].at(1), layouts[1].at(1)]);
    assert_eq!(
        scissors(1),
        [layouts[0].at(2)],
        "the small glass's own level"
    );
    assert_eq!(scissors(2), [layouts[0].at(3)]);
    for (j, level) in batch.levels.iter().enumerate() {
        assert_eq!(level.load, Load::Discard);
        for d in &level.draws {
            assert_eq!(d.pipeline, PipelineKind::BlurDown);
            assert_eq!(d.source, Some(Source::BlurLevel { level: j as u32 }));
        }
    }
    let finals: Vec<(usize, Rect<i32, Framebuffer>, Option<Source>)> = batch
        .finals
        .iter()
        .map(|(c, pass)| (*c, pass.area, pass.draws[0].source))
        .collect();
    let image = |l: &crate::blur::BlurLayout| Rect::from_size(l.image_size());
    assert_eq!(
        finals,
        [
            (0, image(&layouts[0]), Some(Source::BlurLevel { level: 3 })),
            (1, image(&layouts[1]), Some(Source::BlurLevel { level: 1 })),
        ]
    );
}

fn draws_of(op: DrawOp<u32>, opaque: bool) -> Vec<Draw> {
    let full = Rect::from_size(scene());
    let draws = super::SceneDraws {
        target: super::Ndc::new(scene()),
        full,
        drawable: |_: &BackdropKey| None,
        texture_size: |_: &u32| Size::<i32, Buffer>::new(16, 16).unwrap(),
        opaque,
        users: false,
    };
    draws.of(std::slice::from_ref(&op), 0)
}

fn sdf(dst: Rect<f64, Framebuffer>) -> DrawOp<u32> {
    DrawOp::Sdf {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: dst,
                radii: CornerRadii::uniform(4.0),
            },
            color: Premultiplied([0.2, 0.2, 0.2, 0.5]),
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![rect(0, 0, 400, 300)],
    }
}

/// m6-plan 4.3a: a blended operation draws its draws with its mode's pipelines (a multiply
/// once over the opaque scene, twice in a layer); an operation that cannot blend otherwise
/// draws nothing; an inner blend keeps its own mode.
#[test]
fn blended_draws_take_their_modes_pipelines() {
    let shape = frect(10.0, 10.0, 50.0, 40.0);
    let plain = draws_of(sdf(shape), true);
    assert_eq!(plain.len(), 1);
    let blended = |mode, op: DrawOp<u32>, opaque| {
        draws_of(
            DrawOp::Blended {
                blend: mode,
                op: Box::new(op),
            },
            opaque,
        )
    };
    let pipelines = |d: &[Draw]| d.iter().map(|d| d.pipeline).collect::<Vec<_>>();
    let kind = |pass| PipelineKind::Blended {
        base: BlendBase::Sdf,
        pass,
    };
    assert_eq!(
        pipelines(&blended(BlendMode::Add, sdf(shape), true)),
        [kind(BlendPass::Add)]
    );
    assert_eq!(
        pipelines(&blended(BlendMode::Screen, sdf(shape), false)),
        [kind(BlendPass::Screen)]
    );
    assert_eq!(
        pipelines(&blended(BlendMode::Multiply, sdf(shape), true)),
        [kind(BlendPass::MultiplyProduct)]
    );
    assert_eq!(
        pipelines(&blended(BlendMode::Multiply, sdf(shape), false)),
        [
            kind(BlendPass::MultiplyProduct),
            kind(BlendPass::MultiplyRest)
        ]
    );
    let same = blended(BlendMode::Add, sdf(shape), true);
    assert_eq!(
        (same[0].push, same[0].scissor),
        (plain[0].push, plain[0].scissor)
    );
    assert_eq!(
        pipelines(&blended(BlendMode::Normal, sdf(shape), true)),
        [PipelineKind::Sdf]
    );
    let clear = DrawOp::Clear {
        color: Premultiplied([1.0; 4]),
        at: vec![rect(0, 0, 10, 10)],
    };
    assert!(
        blended(BlendMode::Add, clear, true).is_empty(),
        "a clear cannot blend"
    );
    let inner = DrawOp::Blended {
        blend: BlendMode::Screen,
        op: Box::new(sdf(shape)),
    };
    assert_eq!(
        pipelines(&blended(BlendMode::Add, inner, true)),
        [kind(BlendPass::Screen)],
        "the inner mode"
    );
    let solid_op = solid(rect(0, 0, 20, 20));
    assert_eq!(
        pipelines(&blended(BlendMode::Add, solid_op, true)),
        [PipelineKind::Blended {
            base: BlendBase::Solid,
            pass: BlendPass::Add
        }]
    );
}

/// The draws of an operation in pieces mix by its mode, each piece as the whole would.
#[test]
fn a_blended_operation_in_pieces_blends_in_each() {
    let piece = |l, r| Piece {
        part: [(l, 0.0), (r, 0.0), (l, 60.0), (r, 60.0)].map(|(x, y)| Point::new(x, y)),
        map: Homography::identity(),
    };
    let op = DrawOp::Blended {
        blend: BlendMode::Screen,
        op: Box::new(DrawOp::Pieces {
            op: Box::new(sdf(frect(10.0, 10.0, 50.0, 40.0))),
            pieces: vec![piece(0.0, 20.0), piece(20.0, 60.0)],
        }),
    };
    let kind = PipelineKind::Blended {
        base: BlendBase::Sdf,
        pass: BlendPass::Screen,
    };
    let drawn: Vec<_> = draws_of(op, true).iter().map(|d| d.pipeline).collect();
    assert_eq!(drawn, [kind, kind]);
}

fn stop(offset: f32, c: [f32; 4]) -> GradientStop {
    GradientStop {
        offset,
        color: Straight(c),
    }
}

/// A gradient's fill pushes its geometry and its stops in halves; an image's its copy, tint
/// and coordinates and samples its texture; both draw within the shape's bounds.
#[test]
fn paints_push_their_gradient_or_image() {
    let shape = RoundedRect {
        rect: frect(10.0, 20.0, 110.0, 70.0),
        radii: CornerRadii::uniform(6.0),
    };
    let gradient = Gradient::new(
        GradientShape::Linear {
            from: Point::new(10.0, 20.0),
            to: Point::new(110.0, 20.0),
        },
        &[
            stop(0.0, [1.0, 0.0, 0.0, 1.0]),
            stop(0.25, [0.0, 1.0, 0.0, 0.5]),
            stop(1.0, [0.0, 0.0, 1.0, 1.0]),
        ],
    )
    .unwrap();
    let op = |paint| DrawOp::Paint {
        shape,
        paint,
        map: Homography::identity(),
        clip: None,
        damage: vec![rect(0, 0, 400, 300)],
    };
    let [draw] = &draws_of(op(Paint::Gradient(gradient)), true)[..] else {
        panic!("one draw");
    };
    assert_eq!(draw.pipeline, PipelineKind::GradientFill);
    assert_eq!(draw.source, None);
    assert_eq!(
        draw.scissor,
        rect(8, 18, 112, 72),
        "the shape, its edge and the quad's pixel"
    );
    let Push::Paint(push) = draw.push else {
        panic!("a paint push");
    };
    assert_eq!(push.meta, [super::PaintPush::LINEAR, 3, 0, 0]);
    assert_eq!(push.data[0].map(f32::from_bits), [10.0, 20.0, 110.0, 20.0]);
    assert_eq!(push.data[1][0], 0x0000_3c00, "red, green of the first stop");
    assert_eq!(push.data[1][1], 0x3c00_0000, "blue, alpha");
    assert_eq!(push.data[5][0], 0x3400_0000, "offsets 0 and 0.25");
    assert_eq!(push.data[5][1], 0x3c00_3c00, "offset 1 and the padding 1");
    assert_eq!(draw.push.bytes().len(), 256);
    let image = ImagePaint {
        sampling: Sampling {
            src: Rect::<f64, Buffer>::from_edges(0.0, 0.0, 16.0, 16.0).unwrap(),
            uv_transform: koke_geom::Transform::Normal,
            y_invert: false,
        },
        copy: frect(10.0, 20.0, 42.0, 52.0),
        anchor: ImageAnchor::Shape,
        tile: true,
        over_black: false,
        tint: Premultiplied([0.5; 4]),
        filter: Filter::Linear,
    };
    let [draw] = &draws_of(op(Paint::Image { tex: 7, image }), true)[..] else {
        panic!("one draw");
    };
    assert_eq!(draw.pipeline, PipelineKind::ImageFill);
    assert_eq!(
        draw.source,
        Some(Source::OpTexture {
            op: 0,
            filter: koke_gpu::Filter::Linear
        })
    );
    let Push::Paint(push) = draw.push else {
        panic!("a paint push");
    };
    assert_eq!(push.meta, [super::PaintPush::IMAGE, 0, 1, 0]);
    assert_eq!(push.data[0].map(f32::from_bits), [10.0, 20.0, 42.0, 52.0]);
    assert_eq!(push.data[1].map(f32::from_bits), [0.5; 4]);
    assert_eq!(push.data[2].map(f32::from_bits), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(push.data[3].map(f32::from_bits), [0.0, 1.0, 0.0, 0.0]);
}

/// An image over black tells the shader so.
#[test]
fn an_image_over_black_pushes_its_ground() {
    let image = |over_black| ImagePaint {
        sampling: Sampling {
            src: Rect::<f64, Buffer>::from_edges(0.0, 0.0, 16.0, 16.0).unwrap(),
            uv_transform: koke_geom::Transform::Normal,
            y_invert: false,
        },
        copy: frect(0.0, 0.0, 400.0, 300.0),
        anchor: ImageAnchor::Shape,
        tile: false,
        over_black,
        tint: Premultiplied([1.0; 4]),
        filter: Filter::Nearest,
    };
    let metas = [false, true].map(|over_black| {
        let op = DrawOp::Paint {
            shape: RoundedRect {
                rect: frect(100.0, 100.0, 200.0, 160.0),
                radii: CornerRadii::uniform(8.0),
            },
            paint: Paint::Image {
                tex: 7,
                image: image(over_black),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![rect(0, 0, 400, 300)],
        };
        let [draw] = &draws_of(op, true)[..] else {
            panic!("one draw");
        };
        let Push::Paint(push) = draw.push else {
            panic!("a paint push");
        };
        push.meta
    });
    let kind = super::PaintPush::IMAGE;
    assert_eq!(metas, [[kind, 0, 0, 0], [kind, 1, 0, 0]]);
}

/// An image fixed to the target (a window's, the screen's) pushes its shape's map, row by
/// row, for the shader to sample where the shape lands (ADR-031 decision 38); one fixed to
/// the shape samples its own units and pushes none.
#[test]
fn an_image_fixed_to_the_target_pushes_the_shapes_map() {
    let map = koke_geom::Affine2::rotation(0.25)
        .then(&koke_geom::Affine2::translation(5.0, -3.0))
        .homography();
    let push_of = |anchor| {
        let image = ImagePaint {
            sampling: Sampling {
                src: Rect::<f64, Buffer>::from_edges(0.0, 0.0, 16.0, 16.0).unwrap(),
                uv_transform: koke_geom::Transform::Normal,
                y_invert: false,
            },
            copy: frect(0.0, 0.0, 400.0, 300.0),
            anchor,
            tile: false,
            over_black: false,
            tint: Premultiplied([1.0; 4]),
            filter: Filter::Nearest,
        };
        let op = DrawOp::Paint {
            shape: RoundedRect {
                rect: frect(100.0, 100.0, 200.0, 160.0),
                radii: CornerRadii::SQUARE,
            },
            paint: Paint::Image { tex: 7, image },
            map,
            clip: None,
            damage: vec![rect(0, 0, 400, 300)],
        };
        let [draw] = &draws_of(op, true)[..] else {
            panic!("one draw");
        };
        let Push::Paint(push) = draw.push else {
            panic!("a paint push");
        };
        push
    };
    let fixed = push_of(ImageAnchor::Target);
    assert_eq!(fixed.meta, [super::PaintPush::IMAGE, 0, 0, 1]);
    let rows = map.rows();
    for (i, row) in rows.iter().enumerate() {
        let pushed = fixed.data[4 + i].map(f32::from_bits);
        assert_eq!(&pushed[..3], &row.map(|v| v as f32)[..], "row {i}");
    }
    let carried = push_of(ImageAnchor::Shape);
    assert_eq!(carried.meta, [super::PaintPush::IMAGE, 0, 0, 0]);
    assert_eq!(carried.data[4..], [[0u32; 4]; 3]);
}

/// A glass in pieces draws its blur in each piece, within what was captured.
#[test]
fn a_glass_in_pieces_draws_its_blur_in_each() {
    let mut b = Backdrops::new();
    let mut f = Frame::begin(&mut b);
    f.record(solid(Rect::from_size(scene())));
    let key = f.glass(&glass(1, rect(100, 80, 200, 160)), &[]);
    let piece = |l: f64, r: f64| {
        let p = Point::new;
        crate::ops::Piece {
            part: [p(l, 90.0), p(r, 90.0), p(l, 150.0), p(r, 150.0)],
            map: Homography::identity(),
        }
    };
    f.record(DrawOp::Pieces {
        op: Box::new(DrawOp::Glass {
            key,
            shape: RoundedRect {
                rect: frect(90.0, 90.0, 190.0, 150.0),
                radii: CornerRadii::uniform(8.0),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![rect(0, 0, 400, 300)],
        }),
        pieces: vec![piece(90.0, 120.0), piece(120.0, 190.0), piece(200.0, 210.0)],
    });
    let list = f.submit();
    b.begin_frame();
    let drawn: Vec<_> = plan_of(&list, &b)
        .passes
        .iter()
        .filter_map(|pass| match pass {
            Pass::Scene(pass) => Some(pass.draws.clone()),
            _ => None,
        })
        .flatten()
        .filter(|d| d.pipeline == PipelineKind::GlassOver)
        .map(|d| (d.scissor, d.source))
        .collect();
    let blur = Some(Source::BlurredBackdrop { op: 1 });
    assert_eq!(
        drawn,
        [
            (rect(100, 90, 120, 150), blur),
            (rect(120, 90, 190, 150), blur)
        ]
    );
}

/// A glass draws its blur (the capture's image, bilinearly) within its shape and the
/// captured region; a backdrop of a blur writes it as a rectangle; a glass of a copy
/// draws nothing.
#[test]
fn a_glass_draws_its_blur_within_its_shape_and_region() {
    let mut b = Backdrops::new();
    let mut f = Frame::begin(&mut b);
    f.record(solid(Rect::from_size(scene())));
    let g = glass(1, rect(100, 80, 200, 160));
    let key = f.glass(&g, &[]);
    let shape = RoundedRect {
        rect: frect(90.0, 90.0, 190.0, 150.0),
        radii: CornerRadii::uniform(8.0),
    };
    f.record(DrawOp::Glass {
        key: key.clone(),
        shape,
        map: Homography::identity(),
        clip: None,
        damage: vec![rect(0, 0, 400, 300)],
    });
    f.record(back(&key, rect(150, 80, 260, 160)));
    let copy = f.list.capture(
        f.backdrops,
        scene(),
        rect(0, 0, 10, 10),
        crate::ops::BackdropEffect::Copy,
    );
    f.record(DrawOp::Glass {
        key: copy,
        shape,
        map: Homography::identity(),
        clip: None,
        damage: vec![rect(0, 0, 400, 300)],
    });
    let list = f.submit();
    b.begin_frame();
    let p = plan_of(&list, &b);
    let draws: Vec<&Draw> = p
        .passes
        .iter()
        .filter_map(|pass| match pass {
            Pass::Scene(pass) => Some(pass),
            _ => None,
        })
        .flat_map(|pass| &pass.draws)
        .filter(|d| {
            matches!(
                d.pipeline,
                PipelineKind::GlassOver | PipelineKind::GlassReplace
            )
        })
        .collect();
    let summary: Vec<_> = draws
        .iter()
        .map(|d| (d.pipeline, d.scissor, d.source))
        .collect();
    assert_eq!(
        summary,
        [
            (
                PipelineKind::GlassOver,
                rect(100, 88, 192, 152),
                Some(Source::BlurredBackdrop { op: 1 })
            ),
            (
                PipelineKind::GlassReplace,
                rect(150, 80, 200, 160),
                Some(Source::BlurredBackdrop { op: 2 })
            ),
        ]
    );
    let Push::Glass(push) = draws[0].push else {
        panic!("a glass push");
    };
    let layout = list.captures[0].blur.clone().unwrap();
    let k = layout.level();
    let image = layout.at(k);
    assert_eq!(
        push.level,
        [
            image.left() as f32,
            image.top() as f32,
            1.0 / (1u32 << k) as f32,
            g.filter.disc() as f32
        ]
    );
    assert_eq!(push.ints, [g.filter.taps(), g.filter.seed(), 0, 0]);
    assert_eq!(draws[0].push.bytes().len(), 192);
}
