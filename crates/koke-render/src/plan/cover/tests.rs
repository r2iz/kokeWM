// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the cursor covers the scanout operations before it, and where its tile shows it.

use koke_color::{EncodePlan, OutputColor};
use koke_geom::{Buffer, Framebuffer, Homography, Point, Rect, Size, Transform};
use koke_gpu::{Filter as GpuFilter, Load};

use crate::frame::EncodeDamage;
use crate::ops::{
    CornerRadii, DrawOp, Filter, Premultiplied, RoundedRect, ScanoutOp, SdfShape, TextureDraw,
};
use crate::plan::{
    CursorPass, DisplayList, Draw, DrawPass, EncodePush, EncodeSpec, FramePlan, Pass, PipelineKind,
    Push, Source, TileRead, plan,
};
use crate::scene::EncodeFormat;

type Area = Rect<i32, Framebuffer>;

fn rect(l: i32, t: i32, r: i32, b: i32) -> Area {
    Rect::from_edges(l, t, r, b).unwrap()
}

fn scene() -> Size<i32, Framebuffer> {
    Size::new(200, 100).unwrap()
}

fn texture_size(_: &u32) -> Size<i32, Buffer> {
    Size::new(24, 24).unwrap()
}

/// The cursor's region: 24 pixels square.
fn cursor_at() -> Area {
    rect(30, 20, 54, 44)
}

/// What the frame draws on its scanout alone, in `at`.
fn shape(at: Area) -> ScanoutOp<u32> {
    ScanoutOp::Shape {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: at.to_f64(),
                radii: CornerRadii::SQUARE,
            },
            color: Premultiplied([0.0, 0.0, 0.0, 0.5]),
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![at],
    }
}

/// A frame that draws `under` on its scanout, its cursor, then `over` on its scanout.
fn frame(under: &[Area], over: &[Area]) -> DisplayList<u32> {
    let mut list = DisplayList::default();
    under.iter().for_each(|at| list.draw_on_scanout(shape(*at)));
    let op = DrawOp::Texture {
        tex: 7,
        draw: TextureDraw {
            src: Rect::from_edges(0.0, 0.0, 24.0, 24.0).unwrap(),
            dst: cursor_at(),
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Nearest,
            color: Default::default(),
            added_rows: 0,
        },
        damage: vec![cursor_at()],
        blend: true,
    };
    list.draw_cursor(scene(), cursor_at(), vec![op]);
    over.iter().for_each(|at| list.draw_on_scanout(shape(*at)));
    list
}

fn sdr() -> EncodePlan {
    OutputColor::Sdr.encode_plan()
}

/// The plan of `list` for its own target, encoded in `damage`, and a capture of the whole
/// output that shows the cursor.
fn planned(list: &DisplayList<u32>, damage: &EncodeDamage) -> FramePlan {
    let color = sdr();
    let spec = |damage, scanout| EncodeSpec {
        damage,
        color: &color,
        format: EncodeFormat::Bgra8,
        opaque: true,
        cursor: TileRead::Frame,
        warp: None,
        scanout,
    };
    let specs = [spec(damage, true), spec(&EncodeDamage::Full, false)];
    plan(list, scene(), &specs, |_| None, texture_size).unwrap()
}

fn cover(p: &FramePlan) -> Option<&CursorPass> {
    p.passes.iter().find_map(|pass| match pass {
        Pass::Cover(cover) => Some(cover),
        _ => None,
    })
}

fn encode_of(p: &FramePlan, of: usize) -> &DrawPass {
    let encode = p.passes.iter().find_map(|pass| match pass {
        Pass::Encode { target, pass } if *target == of => Some(pass),
        _ => None,
    });
    encode.expect("an encode")
}

fn scanout(p: &FramePlan) -> &DrawPass {
    let pass = p.passes.iter().find_map(|pass| match pass {
        Pass::Scanout { pass, .. } => Some(pass),
        _ => None,
    });
    pass.expect("a scanout pass")
}

/// The scissors of the draws of `pass` that sample `source`.
fn sampling(pass: &DrawPass, source: Source) -> Vec<Area> {
    let of = |d: &&Draw| d.source == Some(source);
    pass.draws.iter().filter(of).map(|d| d.scissor).collect()
}

/// How often `rects` cover each pixel of the scene.
fn coverage(rects: &[Area]) -> Vec<usize> {
    let pixel = |i: i32| Point::new(i % scene().w(), i / scene().w());
    (0..scene().w() * scene().h())
        .map(|i| rects.iter().filter(|r| r.contains_point(pixel(i))).count())
        .collect()
}

/// Where the cursor meets a drawing recorded before it, the target's encode leaves the cursor
/// out and the scanout pass draws it, once a pixel, after that drawing and before the next;
/// elsewhere the encode reads the tile. The cover is the cursor alone over transparent, and
/// the capture reads the whole cursor from the tile as without the drawings.
#[test]
fn the_cursor_lies_between_the_scanout_operations_around_it() {
    let (under, over) = (rect(0, 0, 40, 100), rect(50, 40, 60, 50));
    let list = frame(&[under, rect(20, 10, 36, 30)], &[over]);
    let p = planned(&list, &EncodeDamage::Full);

    let kinds: Vec<_> = (p.passes.iter())
        .map(|pass| match pass {
            Pass::Cursor(_) => "cursor",
            Pass::Cover(_) => "cover",
            Pass::Encode { .. } => "encode",
            Pass::Scanout { .. } => "scanout",
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(kinds, ["cursor", "cover", "encode", "scanout", "encode"]);

    let meets = rect(30, 20, 40, 44);
    let covered = sampling(scanout(&p), Source::CursorCover);
    assert_eq!(coverage(&covered), coverage(&[meets]));
    let tiled = sampling(encode_of(&p, 0), Source::CursorTile);
    assert_eq!(coverage(&tiled), coverage(&[rect(40, 20, 54, 44)]));
    let captured = sampling(encode_of(&p, 1), Source::CursorTile);
    assert_eq!(
        captured,
        [cursor_at()],
        "the capture shows it from the tile"
    );

    let mut order: Vec<_> = scanout(&p).draws.iter().map(|d| d.source).collect();
    order.dedup();
    assert_eq!(order, [None, Some(Source::CursorCover), None]);
    let draw = (scanout(&p).draws.iter())
        .find(|d| d.source == Some(Source::CursorCover))
        .unwrap();
    assert_eq!(draw.pipeline, PipelineKind::ScanoutTexture);
    let Push::ScanoutTexture { quad, color } = draw.push else {
        panic!("{draw:?}");
    };
    assert_eq!(color, EncodePush::new(&sdr(), false).unwrap());
    assert_eq!(quad.color, [1.0; 4]);
    // 24 of the image's 64 pixels, texel for pixel.
    assert_eq!(
        (quad.uv_origin, quad.uv_s, quad.uv_t),
        ([0.0; 2], [0.375, 0.0], [0.0, 0.375])
    );

    let cover = cover(&p).unwrap();
    assert_eq!(
        (cover.tile, cover.origin),
        (Size::new(64, 64).unwrap(), Point::new(30, 20))
    );
    assert_eq!(cover.pass.load, Load::Clear([0.0; 4]));
    assert_eq!(cover.pass.area, rect(0, 0, 24, 24));
    let [alone] = &cover.pass.draws[..] else {
        panic!("the cursor alone: {cover:?}");
    };
    let filter = GpuFilter::Nearest;
    assert_eq!(alone.source, Some(Source::OpTexture { op: 0, filter }));
}

/// A frame whose encode or whose drawings do not reach the cursor has no cover: neither the
/// drawings after it, nor one beside it, nor one outside what the frame encodes.
#[test]
fn a_cursor_that_meets_no_earlier_drawing_has_no_cover() {
    let everywhere = rect(0, 0, 200, 100);
    let full = EncodeDamage::Full;
    for list in [
        frame(&[], &[everywhere]),
        frame(&[rect(54, 0, 200, 100)], &[]),
        frame(&[], &[]),
    ] {
        let p = planned(&list, &full);
        assert_eq!(cover(&p), None);
        assert_eq!(
            sampling(encode_of(&p, 0), Source::CursorTile),
            [cursor_at()]
        );
    }
    let beside = EncodeDamage::Partial(vec![rect(0, 0, 30, 100)]);
    let p = planned(&frame(&[everywhere], &[]), &beside);
    assert_eq!(cover(&p), None);
}

/// A frame that encodes a part draws the cover there alone, and once where its rectangles
/// overlap.
#[test]
fn a_part_encoded_again_draws_its_part_of_the_cover_once() {
    let part = EncodeDamage::Partial(vec![rect(30, 20, 44, 30), rect(38, 24, 70, 40)]);
    let p = planned(&frame(&[rect(0, 0, 50, 100)], &[]), &part);
    let covered = coverage(&sampling(scanout(&p), Source::CursorCover));
    let expected: Vec<usize> = coverage(&[rect(30, 20, 44, 30), rect(38, 24, 50, 40)])
        .into_iter()
        .map(|n| n.min(1))
        .collect();
    assert_eq!(covered, expected);
}
