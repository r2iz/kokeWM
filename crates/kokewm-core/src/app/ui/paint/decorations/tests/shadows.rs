// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m8-plan 3.1's table) of the draw path's text shadows, with the real text worker and the
//! fake generation: a title's shadows drawn under it, tinted by their colors and placed by
//! their masks' own room and their offsets, a blend's shadow mixed; their tint at the node's
//! opacity, not at the text color's alpha; springs of their colors and offsets ask the worker
//! nothing, their pieces' ids stable; a node's layers let go of as its looks drop them (4 → 1
//! → 0, an inherited one taken back, an empty text, an unmap, an output gone) with their
//! bytes, and kept while a title that left fades; the census of the worker's work area, its
//! row gone once the worker idles; and the emergency frame draws none.

use std::time::Duration;

use koke_resource::census::Census;
use koke_text::{ShadowSpec, WorkerLimits};
use koke_ui::{Animator, AtRest, Blend, Color, Look, NodeId, Part, TextShadow};

use super::super::UI_TEXT_SHADOW_WORK_BYTES;
use super::{Rig, UiPaint, UiShows};
use crate::app::policy::images::{ImageBudget, ImageStore};
use crate::app::ui::paint::premultiplied;
use crate::app::ui::paint::testing::{
    Shadows, decoration_shadowed, decoration_shadowed_dimmed, decoration_shadowed_for,
    decoration_untitled,
};
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::testing::{FakeGeneration, FakeTexture, library, window};
use crate::app::ui::text_cache::{UI_TEXT_SHADOW_RASTER_BYTES, UI_TEXT_SHADOW_TEXTURES};
use crate::elements::effect::PlaneEffect;
use crate::elements::ui::{UiElementKey, UiOps, UiPiece};
use crate::input::OutputId;
use crate::wm::WindowId;
use smithay::backend::renderer::element::Id;

const TITLE: NodeId = NodeId(3);

fn shadow(color: u32, radius: f32) -> TextShadow {
    TextShadow {
        color: Color(color),
        radius,
        offset_x: 2.0,
        offset_y: 3.0,
        spread: 1.0,
        blend: None,
    }
}

fn titled(shadows: Vec<TextShadow>) -> Option<UiShows> {
    Some(UiShows::Decoration(decoration_shadowed(
        "kokeWM",
        Shadows {
            bar: None,
            title: Some(shadows),
        },
    )))
}

/// The plane of `id` among `pieces` (in a blend's or not): its index, its effect, its blend,
/// its texture.
fn plane(
    pieces: &[UiPiece<FakeTexture>],
    id: &Id,
) -> Option<(
    usize,
    PlaneEffect,
    Option<koke_render::ops::BlendMode>,
    FakeTexture,
)> {
    pieces.iter().enumerate().find_map(|(i, piece)| {
        let (blend, piece) = match piece {
            UiPiece::Blended { blend, inner } => (Some(*blend), &**inner),
            piece => (None, piece),
        };
        match piece {
            UiPiece::Plane {
                id: of,
                effect,
                texture,
                ..
            } if of == id => Some((i, **effect, blend, texture.clone())),
            _ => None,
        }
    })
}

fn key(window: WindowId, part: Part) -> UiElementKey {
    UiElementKey {
        window,
        node: TITLE,
        part,
        piece: 0,
    }
}

/// m8-plan 3.1: a title's shadows are drawn behind it (back to front), each a plane of its
/// mask tinted by its color premultiplied at the node's opacity, placed where the text's raster
/// is less the mask's own room plus its offset (whole physical px), a blend's mixed by it.
#[test]
fn a_title_s_shadows_are_drawn_under_it_tinted_and_placed_by_their_masks() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    let drop = shadow(0x0000_00CC, 4.0);
    let glow = TextShadow {
        offset_x: 0.0,
        offset_y: 0.0,
        blend: Some(Blend::Add),
        ..shadow(0x80C0_FFFF, 8.0)
    };
    rig.paint.published(w, titled(vec![drop, glow]));
    rig.settle(&[w], &[(1, 180)], &mut generation);
    let pieces = rig.pieces(w, 1, 180, &generation);
    let text = rig.paint.element_id(key(w, Part::Content));
    let (front, back) = (
        rig.paint.element_id(key(w, Part::TextShadow(1))),
        rig.paint.element_id(key(w, Part::TextShadow(0))),
    );
    let (at, text, _, text_texture) = plane(&pieces, &text).expect("the title");
    let (over, glow_plane, glow_blend, glow_texture) = plane(&pieces, &front).expect("the glow");
    let (under, drop_plane, drop_blend, drop_texture) = plane(&pieces, &back).expect("the drop");
    assert!(
        at < over && over < under,
        "front to back: {at} {over} {under}"
    );

    let scale = koke_geom::Scale120::from_wire(180).expect("a scale");
    let pad = |s: &TextShadow| f64::from(ShadowSpec::new(s.radius, s.spread).pad_px(scale));
    let corner = |p: &PlaneEffect| (p.area.rect.left(), p.area.rect.top());
    let (x, y) = corner(&text);
    // Offsets of 2 and 3 logical px at 1.5: 3 and 4.5, rounded to whole px.
    assert_eq!(
        corner(&drop_plane),
        (x - pad(&drop) + 3.0, y - pad(&drop) + 5.0)
    );
    assert_eq!(corner(&glow_plane), (x - pad(&glow), y - pad(&glow)));
    let tint = |c: Color| {
        let p = premultiplied(c, 1.0, Color::WHITE);
        [p.r(), p.g(), p.b(), p.a()]
    };
    assert_eq!(drop_plane.tint, tint(drop.color));
    assert_eq!(glow_plane.tint, tint(glow.color));
    assert_eq!(
        (drop_blend, glow_blend),
        (None, Some(koke_render::ops::BlendMode::Add))
    );
    assert_eq!(
        drop_texture.size.0,
        text_texture.size.0 + 2 * pad(&drop) as u32,
        "the mask's own room"
    );
    assert_eq!(
        glow_texture.size.0,
        text_texture.size.0 + 2 * pad(&glow) as u32
    );
}

/// J-8404 at the draw: a text shadow's tint is its color premultiplied at the node's opacity
/// (and tint), never at its text color's alpha: under a title of #FFFFFF80 at opacity 0.5,
/// each shadow's plane is tinted by its color premultiplied at 0.5.
#[test]
fn a_text_shadow_s_tint_takes_the_node_s_opacity_not_the_text_s_alpha() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    let drop = shadow(0x0000_00CC, 4.0);
    let glow = TextShadow {
        blend: Some(Blend::Add),
        ..shadow(0x80C0_FFFF, 8.0)
    };
    let shadows = Shadows {
        bar: None,
        title: Some(vec![drop, glow]),
    };
    let revision = decoration_shadowed_dimmed("kokeWM", shadows, Color(0xFFFF_FF80), Some(0.5));
    rig.paint.published(w, Some(UiShows::Decoration(revision)));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let pieces = rig.pieces(w, 1, 120, &generation);
    for (index, s) in [drop, glow].iter().enumerate() {
        let id = rig.paint.element_id(key(w, Part::TextShadow(index as u8)));
        let (_, effect, _, _) = plane(&pieces, &id).expect("the shadow");
        let p = premultiplied(s.color, 0.5, Color::WHITE);
        assert_eq!(effect.tint, [p.r(), p.g(), p.b(), p.a()], "shadow {index}");
    }
}

/// Draw-only values of the title's first text shadow: its color and offset across at `t`.
struct Sprung(f32);

impl Animator for Sprung {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        let mut look = target.clone();
        let shadow = look.text_shadows.first_mut().filter(|_| node == TITLE)?;
        shadow.color = Color((self.0 * 25.0) as u32);
        shadow.offset_x = 2.0 + self.0;
        Some(look)
    }
}

/// m8-plan 3.1: while a text shadow's color and offset spring (frame after frame) and in the
/// next revision of another color, the worker is asked nothing and nothing goes up; the
/// shadow's piece keeps its id, its tint and place following the values.
#[test]
fn springs_of_a_shadow_s_color_and_offset_ask_nothing_and_keep_its_id() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    rig.paint
        .published(w, titled(vec![shadow(0x0000_0080, 4.0)]));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    generation.take_uploads();
    let id = rig.paint.element_id(key(w, Part::TextShadow(0)));
    let mut seen = Vec::new();
    for frame in 1..=8 {
        let pieces = rig
            .paint
            .pieces(
                w,
                &Rig::place(w, 120),
                OutputId(1),
                &generation,
                &mut rig.images,
                &mut UiOps::per_frame(),
                Some(&Sprung(frame as f32)),
            )
            .expect("drawn");
        let (_, effect, _, _) = plane(&pieces, &id).expect("the same id");
        seen.push((effect.tint, effect.area.rect.left()));
        let ran = rig.paint.run(&mut generation, &mut rig.images);
        assert_eq!(ran.asked, 0, "frame {frame}");
    }
    seen.dedup();
    assert_eq!(seen.len(), 8, "each frame its own values: {seen:?}");
    rig.paint
        .published(w, titled(vec![shadow(0x4000_00FF, 4.0)]));
    let pieces = rig.pieces(w, 1, 120, &generation);
    assert!(plane(&pieces, &id).is_some(), "the next revision's id");
    assert_eq!(rig.paint.run(&mut generation, &mut rig.images).asked, 0);
    assert!(generation.take_uploads().is_empty(), "nothing went up");
}

/// The text cache's holders of `w` and the GPU rasters they reference (count, bytes).
fn held(rig: &Rig) -> (usize, usize, usize) {
    let usage = rig.paint.texts().usage();
    (
        usage.holders,
        usage.gpu_in_use.count,
        usage.gpu_in_use.bytes,
    )
}

/// J-8429: a node's text shadow layers go as its looks drop them, their masks' references with
/// them: four, one, none; an inherited one, then taken back by an empty list; an empty title;
/// and all of them at an unmap and with their output.
#[test]
fn a_node_s_shadow_layers_go_as_its_looks_drop_them() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    let four: Vec<TextShadow> = [2.0, 4.0, 6.0, 8.0]
        .into_iter()
        .map(|r| shadow(0x0000_0080, r))
        .collect();
    rig.paint.published(w, titled(four.clone()));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let (holders, rasters, all) = held(&rig);
    assert_eq!((holders, rasters), (5, 5), "the text and four masks");
    rig.paint.published(w, titled(four[..1].to_vec()));
    let (holders, rasters, one) = held(&rig);
    assert_eq!((holders, rasters), (2, 2));
    assert!(one < all);
    rig.paint.published(w, titled(Vec::new()));
    let (holders, rasters, none) = held(&rig);
    assert_eq!((holders, rasters), (1, 1), "the text alone");
    assert!(none < one);

    let inherited = |title: Option<Vec<TextShadow>>| {
        Some(UiShows::Decoration(decoration_shadowed(
            "kokeWM",
            Shadows {
                bar: Some(four[..2].to_vec()),
                title,
            },
        )))
    };
    rig.paint.published(w, inherited(None));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    assert_eq!(held(&rig).0, 3, "two inherited");
    rig.paint.published(w, inherited(Some(Vec::new())));
    assert_eq!(held(&rig), (1, 1, none), "taken back");

    rig.paint.published(w, titled(four.clone()));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    rig.paint.published(
        w,
        Some(UiShows::Decoration(decoration_shadowed(
            "",
            Shadows {
                bar: None,
                title: Some(four.clone()),
            },
        ))),
    );
    assert_eq!(held(&rig).0, 1, "no text, no shadow");

    rig.paint.published(w, titled(four.clone()));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    rig.paint.forget_window(w);
    assert_eq!(held(&rig), (0, 0, 0), "unmapped");
    rig.paint.published(w, titled(four));
    rig.paint.follow_outputs([(OutputId(1), true)]);
    rig.settle(&[w], &[(1, 120)], &mut generation);
    assert_eq!(held(&rig).0, 5);
    rig.paint.follow_outputs(std::iter::empty());
    assert_eq!(held(&rig), (0, 0, 0), "its output went");
}

/// J-8429's fading half: a shadowed title that leaves the next revision keeps its shadow
/// layers and their masks while the revision it left fades (a frame draws its shadows from
/// them and asks nothing), and they go once the fade ends.
#[test]
fn a_leaving_title_keeps_its_shadow_layers_while_it_fades() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    let four: Vec<TextShadow> = [2.0, 4.0, 6.0, 8.0]
        .into_iter()
        .map(|r| shadow(0x0000_0080, r))
        .collect();
    let left = decoration_shadowed(
        "kokeWM",
        Shadows {
            bar: None,
            title: Some(four),
        },
    );
    rig.paint
        .published(w, Some(UiShows::Decoration(left.clone())));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let (holders, rasters, all) = held(&rig);
    assert_eq!((holders, rasters), (5, 5), "the text and four masks");

    let untitled = decoration_untitled();
    rig.paint
        .published_over(w, Some(UiShows::Decoration(untitled.clone())), &[&left]);
    assert_eq!(held(&rig), (5, 5, all), "kept while the title fades");
    let fading: Vec<(&UiSceneRevision, Box<dyn Animator>)> = vec![(&left, Box::new(AtRest))];
    let pieces = rig
        .paint
        .pieces_over(
            w,
            &Rig::place(w, 120),
            crate::app::ui::text_cache::TextViewer::Output(OutputId(1)),
            &generation,
            &mut rig.images,
            &mut UiOps::per_frame(),
            None,
            &fading,
            None,
            None,
            |_, _| None,
        )
        .expect("drawn")
        .pieces;
    for index in 0..4 {
        let id = rig.paint.element_id(key(w, Part::TextShadow(index)));
        assert!(plane(&pieces, &id).is_some(), "shadow {index} as it fades");
    }
    assert_eq!(
        rig.paint.run(&mut generation, &mut rig.images).asked,
        0,
        "nothing asked again"
    );
    assert_eq!(held(&rig), (5, 5, all));

    rig.paint.published(w, Some(UiShows::Decoration(untitled)));
    assert_eq!(held(&rig), (0, 0, 0), "the fade ended");
}

/// m8-plan 3.1 (J-8452): the census counts the worker's work area kept between masks, and the
/// masks' textures and CPU bytes on their own rows.
#[test]
fn the_census_counts_the_shadows_work_area_and_masks() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    rig.paint
        .published(w, titled(vec![shadow(0x0000_0080, 4.0)]));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let census = rig.census.snapshot();
    assert_eq!(census.count(UI_TEXT_SHADOW_WORK_BYTES), 1);
    let work = census.bytes(UI_TEXT_SHADOW_WORK_BYTES);
    assert!(work > 0 && work <= 1 << 20, "{work}");
    assert_eq!(census.count(UI_TEXT_SHADOW_TEXTURES), 1);
    assert!(census.bytes(UI_TEXT_SHADOW_RASTER_BYTES) > 0);
}

/// The work area's idle time: once the worker waited its idle limit with no request and let
/// go of the work area, a loop's exchange takes its row out of the census; the masks stay.
#[test]
fn the_census_row_of_the_work_area_goes_when_the_worker_idles() {
    let census = Census::default();
    let limits = WorkerLimits {
        shadow_work_idle: Duration::from_millis(50),
        ..WorkerLimits::default()
    };
    let mut rig = Rig {
        paint: UiPaint::with_worker_limits(&census, library(), limits),
        images: ImageStore::new(&census, ImageBudget::PLAN),
        census,
    };
    let mut generation = FakeGeneration::default();
    let w = window(1);
    rig.paint
        .published(w, titled(vec![shadow(0x0000_0080, 4.0)]));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    for _ in 0..10_000 {
        if rig.census.snapshot().count(UI_TEXT_SHADOW_WORK_BYTES) == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
        rig.paint.run(&mut generation, &mut rig.images);
    }
    let census = rig.census.snapshot();
    assert_eq!(census.count(UI_TEXT_SHADOW_WORK_BYTES), 0);
    assert_eq!(census.bytes(UI_TEXT_SHADOW_WORK_BYTES), 0);
    assert_eq!(census.count(UI_TEXT_SHADOW_TEXTURES), 1, "the mask stays");
}

/// m8-plan 3.1: the emergency frame (Rust's least path) draws no text shadow, even of a tree
/// that has some, and asks for no mask.
#[test]
fn the_emergency_frame_draws_no_text_shadow() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    let revision = decoration_shadowed(
        "kokeWM",
        Shadows {
            bar: None,
            title: Some(vec![shadow(0x0000_0080, 4.0)]),
        },
    );
    rig.paint.published(w, Some(UiShows::Emergency(revision)));
    rig.settle(&[w], &[(1, 120)], &mut generation);
    let pieces = rig.pieces(w, 1, 120, &generation);
    let text = rig.paint.element_id(key(w, Part::Content));
    assert!(plane(&pieces, &text).is_some(), "its title");
    let shadow = rig.paint.element_id(key(w, Part::TextShadow(0)));
    assert!(plane(&pieces, &shadow).is_none());
    assert_eq!(held(&rig).0, 1, "no mask asked");
    assert_eq!(rig.census.snapshot().count(UI_TEXT_SHADOW_TEXTURES), 0);
}

/// Judgment-log 145 (C2-1 of the M8 review; J-8452): a radius that makes a title's shadow's
/// mask past one raster's bounds takes the shadow off the frames: the mask of the radius before
/// is drawn until the worker says it made none, then no more, and that loop says the outputs
/// are to draw again (no upload does: the old mask's place is to be drawn over).
#[test]
fn a_radius_past_the_bounds_takes_the_shadow_before_off_the_frames() {
    let mut rig = Rig::new();
    let mut generation = FakeGeneration::default();
    let w = window(1);
    let title = "kokeWM ".repeat(200);
    let shadowed = |radius: f32| {
        let hard = TextShadow {
            offset_x: 0.0,
            offset_y: 0.0,
            spread: 0.0,
            ..shadow(0x0000_00CC, radius)
        };
        let shadows = Shadows {
            bar: None,
            title: Some(vec![hard]),
        };
        Some(UiShows::Decoration(decoration_shadowed_for(
            &title,
            shadows,
            (4200, 100),
        )))
    };
    rig.paint.published(w, shadowed(0.0));
    rig.settle(&[w], &[(1, 240)], &mut generation);
    let id = rig.paint.element_id(key(w, Part::TextShadow(0)));
    let (_, _, _, texture) =
        plane(&rig.pieces(w, 1, 240, &generation), &id).expect("the hard shadow");
    assert!(
        texture.size.0 > 8000,
        "a mask near the bounds: {:?}",
        texture.size
    );

    rig.paint.published(w, shadowed(64.0));
    assert!(
        plane(&rig.pieces(w, 1, 240, &generation), &id).is_some(),
        "the mask before, until the worker answers"
    );
    let mut drawn = false;
    for _ in 0..10_000 {
        drawn |= rig.paint.run(&mut generation, &mut rig.images).drawn;
        if rig.paint.text_shadows_dropped() > 0 {
            break;
        }
        rig.pieces(w, 1, 240, &generation);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(rig.paint.text_shadows_dropped(), 1);
    assert!(drawn, "the outputs are to draw again");
    assert!(
        plane(&rig.pieces(w, 1, 240, &generation), &id).is_none(),
        "no shadow"
    );
}
