// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the glasses' pieces, reach and frame, the fills' geometry, and L2 (m6-plan U8's row
//! and its notes; C-45, C-46, C-53) of Aero's elements with the recording renderer and
//! Smithay's damage tracker: the glass under the client but where the client surely covers
//! it, frame-only over an opaque window, the tint alone when the output's blur fell back or
//! past the area, the blur's reach in the damage, reads below an occluder, two overlapping
//! glasses in order, the fills and the blends; the frame's order of the glasses and the kept
//! blurs' waits (L0), and over many frames with the effects' `KeptGlasses` the stale glasses
//! blurred again in turn until the output goes idle (judgment-log 134).

use std::collections::HashMap;
use std::sync::Arc;

use koke_geom::{Affine2, Homography, OutputPhysical, Point, Scale120};
use koke_render::ops::BlendMode;
use koke_ui::{
    AtRest, Backdrop, Blend, Color, Combination, Content, Decoration, Direction, Fill,
    FixedAdvance, Gradient, GradientShape, ImageFill, Insets, Item, LayoutInput, Length, Node,
    Paint, PointerState, Selection, Shadow, Sides, Stop, Style, Tree, UiScene, WindowFacts,
    WindowSize, layout,
};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Color32F, ImportMem};
use smithay::utils::{Physical, Rectangle, Scale, Transform};

use super::pieces::{MAX_PIECES, area, pieces, reach, read_region};
use super::{
    Admission, AeroElement, AeroFrame, BackdropTable, ClientCover, GlassDrawn, GlassHolder,
    GlassMap, GlassRights, MAX_BACKDROP_NODES, PastArea,
};
use crate::app::effects::kept::{KeptGlasses, REFRESH_AFTER_FRAMES};
use crate::elements::effect::{
    GradientLine, Radii, RoundedArea, SdfShape, ShapePlace, SnapshotKey,
};
use crate::elements::fold::Piece;
use crate::elements::ghost::GhostGlass;
use crate::elements::scene::EffectNamespace;
use crate::elements::ui::{
    UiDraw, UiElement, UiElementIds, UiImage, UiOps, UiPiece, UiPlace, UiTextBands, UiTextRun,
    UiUnder, scene_elements, scene_pieces, ui_elements,
};
use crate::testkit::recording::{
    RecordedFill, RecordedOp, RecordingFramebuffer, RecordingRenderer, RecordingTexture,
};
use crate::wm::WindowId;

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn window(i: u32) -> WindowId {
    WindowId::from_parts(i, 1)
}

const OUTPUT: (i32, i32) = (400, 300);
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

// ---- L0: pieces, reach, the frame ----

#[test]
fn a_glass_is_its_box_but_its_holes_in_at_most_eight_pieces() {
    let bounds = rect(0, 0, 100, 80);
    assert_eq!(pieces(bounds, &[]), vec![bounds]);
    let ring = pieces(bounds, &[rect(10, 20, 80, 50)]);
    let total: u64 = ring.iter().copied().map(area).sum();
    assert_eq!(total, 100 * 80 - 80 * 50);
    for p in &ring {
        assert!(!p.overlaps(rect(10, 20, 80, 50)), "{p:?} in the hole");
        assert!(bounds.contains_rect(*p));
    }
    assert!(pieces(bounds, &[rect(-5, -5, 200, 200)]).is_empty());
    // A hole outside changes nothing.
    assert_eq!(pieces(bounds, &[rect(200, 0, 10, 10)]), vec![bounds]);
    // Too many holes: the pieces' bounds, whole.
    let holes: Vec<_> = (0..12).map(|i| rect(4 + 8 * i, 30, 2, 2)).collect();
    let cut = pieces(bounds, &holes);
    assert!(cut.len() <= MAX_PIECES);
    assert_eq!(cut, vec![bounds]);
}

#[test]
fn the_reach_holds_what_the_blur_reads_wherever_it_lies() {
    use koke_geom::{Framebuffer, Rect, Size};
    use koke_render::ops::BlurFilter;
    let scene = Size::<i32, Framebuffer>::new(4096, 4096).expect("a scene");
    for radius in [1.0, 3.0, 8.0, 12.0, 24.0, 36.0, 64.0, 96.0, 256.0] {
        let r = reach(radius);
        assert!(r > 0, "{radius}");
        let filter = BlurFilter::new(radius);
        for (x, y, w, h) in [
            (1000, 1000, 1, 1),
            (1001, 1003, 37, 5),
            (1500, 1207, 300, 200),
        ] {
            let region = Rect::from_edges(x, y, x + w, y + h).expect("a region");
            let read = filter.read_region(region, scene).expect("on the scene");
            let grown = Rect::from_edges(x - r, y - r, x + w + r, y + h + r).expect("grown");
            assert_eq!(read.intersection(&grown), Some(read), "{radius} at {x},{y}");
        }
    }
    // About twice the radius, as m6-plan 4.3a guessed, and no more than four times it.
    assert!(
        reach(36.0) >= 36 && reach(36.0) <= 4 * 36 + 64,
        "{}",
        reach(36.0)
    );
}

#[test]
fn a_read_region_is_clipped_to_the_output() {
    let out = rect(0, 0, 100, 100);
    assert_eq!(
        read_region(rect(10, 10, 20, 20), 5, out),
        Some(rect(5, 5, 30, 30))
    );
    assert_eq!(read_region(rect(-50, 0, 20, 20), 5, out), None);
    assert_eq!(
        read_region(rect(90, 90, 20, 20), 5, out),
        Some(rect(85, 85, 15, 15))
    );
}

/// Judgment-log 145 (W2C-2 of the W2 review): a glass's box as wide or as far as the
/// coordinates go (a client sizes its window, and so its glasses, past any output) is grown by
/// its reach without overflowing `i32`: it reads the output's part of the grown box, or nothing
/// if that misses the output.
#[test]
fn a_read_region_as_wide_as_the_coordinates_go_is_clipped_to_the_output() {
    let out = rect(0, 0, 100, 100);
    assert_eq!(
        read_region(rect(-100, 0, i32::MAX - 100, 10), 64, out),
        Some(rect(0, 0, 100, 74))
    );
    assert_eq!(
        read_region(rect(0, -100, 10, i32::MAX - 100), 64, out),
        Some(rect(0, 0, 74, 100))
    );
    assert_eq!(read_region(rect(i32::MIN + 10, 0, 100, 10), 64, out), None);
    assert_eq!(read_region(rect(0, i32::MIN + 10, 10, 100), 64, out), None);
}

/// Judgment-log 134 (J-10039): a glass within the area blurs; one past it stays and draws only
/// its kept blur, taking no area; one of an output whose blur fell back, or past the window's
/// glasses, is refused, past the area or not.
#[test]
fn the_frame_admits_glasses_while_their_area_and_the_window_allow() {
    let mut frame = AeroFrame::new((100, 100).into(), true);
    assert_eq!(frame.area_left(), 20_000);
    assert_eq!(frame.admit(window(1), 12_000, None), Admission::Blurs);
    assert_eq!(
        frame.admit(window(2), 9_000, None),
        Admission::KeptOnly,
        "past the area"
    );
    assert_eq!(frame.area_left(), 8_000, "a kept glass takes no area");
    assert_eq!(frame.admit(window(2), 8_000, None), Admission::Blurs);
    assert_eq!(frame.area_left(), 0);
    let mut frame = AeroFrame::new((100, 100).into(), true);
    frame.window(window(3), ClientCover::none());
    for _ in 0..MAX_BACKDROP_NODES {
        assert_eq!(frame.admit(window(3), 1, None), Admission::Blurs);
    }
    assert_eq!(
        frame.admit(window(3), 1, None),
        Admission::Refused,
        "past the window's glasses"
    );
    assert_eq!(
        frame.admit(window(3), 1_000_000, None),
        Admission::Refused,
        "past the window's glasses and the area"
    );
    frame.window(window(4), ClientCover::none());
    assert_eq!(frame.admit(window(4), 1, None), Admission::Blurs);
    let mut fallen = AeroFrame::new((100, 100).into(), false);
    assert_eq!(fallen.admit(window(1), 1, None), Admission::Refused);
    assert_eq!(
        fallen.admit(window(1), 30_000, None),
        Admission::Refused,
        "its blur fell back: past the area too"
    );
}

/// Judgment-log 131, 134: a glass past the output's blur area is recorded with what it reads,
/// the area that was left and that it draws its kept blur, with the frame's whole area (the
/// log tells each window's first; `kokectl effects status` counts them). A glass of an output
/// whose blur fell back, or one past the window's glasses, is not past the area.
#[test]
fn a_glass_past_the_area_is_recorded_with_what_it_reads_and_what_was_left() {
    let mut frame = AeroFrame::new((100, 100).into(), true);
    assert_eq!(frame.blur_area(), 20_000);
    assert_eq!(frame.admit(window(1), 12_000, None), Admission::Blurs);
    assert_eq!(frame.admit(window(2), 9_000, None), Admission::KeptOnly);
    assert_eq!(frame.admit(window(2), 8_000, None), Admission::Blurs);
    assert_eq!(frame.admit(window(3), 1, None), Admission::KeptOnly);
    assert_eq!(
        frame.past_area(),
        [
            PastArea {
                window: window(2),
                read: 9_000,
                left: 8_000,
                kept: true,
            },
            PastArea {
                window: window(3),
                read: 1,
                left: 0,
                kept: true,
            },
        ]
    );
    let mut fallen = AeroFrame::new((100, 100).into(), false);
    assert_eq!(fallen.admit(window(1), 30_000, None), Admission::Refused);
    assert_eq!(fallen.past_area(), [], "its blur fell back");
    let mut full = AeroFrame::new((100, 100).into(), true);
    for _ in 0..MAX_BACKDROP_NODES {
        assert_eq!(full.admit(window(4), 5_000, None), Admission::Blurs);
    }
    assert_eq!(full.area_left(), 0);
    assert_eq!(full.admit(window(4), 1, None), Admission::Refused);
    assert_eq!(
        full.past_area(),
        [],
        "past the window's glasses, not the area"
    );
}

/// Judgment-log 134 (J-10039): a glass past the output's blur area keeps its element, under
/// its tints, and draws only the blur its output kept of it; the glasses within the area
/// blur.
#[test]
fn a_glass_past_the_area_keeps_its_element_under_its_tints() {
    let scene = decoration(glass(10.0), Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let rights = |area: u64| {
        let frame = AeroFrame::new(OUTPUT.into(), true).with_blur_area(area);
        let mut draw = AeroDraw::new(Some(frame));
        let elements = scene_elements::<RecordingRenderer>(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
        );
        let glass_at = elements
            .iter()
            .position(|e| e.is_framebuffer_effect())
            .expect("the glass element");
        let tints: Vec<usize> = elements
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, UiElement::Shape(_)))
            .map(|(i, _)| i)
            .collect();
        assert!(
            !tints.is_empty() && tints.iter().all(|&i| i < glass_at),
            "its tints over it (front to back): {elements:?}"
        );
        glass_of(&elements).expect("a glass").rights()
    };
    assert_eq!(rights(1_000_000), GlassRights::Blurs);
    assert_eq!(rights(1), GlassRights::KeptOnly { draws_stale: true });
}

/// Judgment-log 134 (J-10045): a frame's glass carries the render epoch its frame's table is
/// drawn at, under which its blurs are kept.
#[test]
fn a_frames_glass_carries_its_render_epoch() {
    let scene = decoration(glass(10.0), Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let frame = AeroFrame::new(OUTPUT.into(), true).drawn_with(BackdropTable::new(3).at_epoch(7));
    let mut draw = AeroDraw::new(Some(frame));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let blurs = glass_of(&elements).expect("a glass").blurs();
    assert!(!blurs.is_empty());
    assert!(blurs.iter().all(|b| b.epoch == 7), "{blurs:?}");
}

// ---- L0: the frame's order and the kept blurs' waits (judgment-log 134) ----

/// The pieces of `scene` at `place` made for `frame`, told the window's cover first (none).
fn pieces_for(
    frame: &mut AeroFrame,
    scene: &UiScene,
    place: &UiPlace,
) -> Vec<UiPiece<RecordingTexture>> {
    frame.window(place.window, ClientCover::none());
    let mut draw = AeroDraw::new(Some(frame.clone()));
    let pieces = scene_pieces(
        scene,
        place,
        &mut draw,
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    );
    *frame = draw.frame.take().expect("the frame");
    pieces
}

/// The glasses of `pieces` (front to back).
fn glasses_of(
    pieces: &[UiPiece<RecordingTexture>],
) -> impl Iterator<Item = &super::GlassElement> + '_ {
    pieces.iter().filter_map(|p| match p {
        UiPiece::Glass(g) => Some(&**g),
        _ => None,
    })
}

/// The glass ids of the glass of `scene` at `place` (one glass).
fn ids_of(scene: &UiScene, place: &UiPlace) -> Vec<u64> {
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    let pieces = pieces_for(&mut frame, scene, place);
    glasses_of(&pieces).flat_map(|g| g.glass_ids()).collect()
}

/// The windows `(scene, place, drawn)` (front to back) made for `frame` and admitted in one
/// pass; each window's rights and commit of its glass (`None`: left out).
fn admit_windows(
    frame: &mut AeroFrame,
    windows: &[(&UiScene, UiPlace, bool)],
) -> Vec<Option<(GlassRights, CommitCounter)>> {
    let mut made: Vec<Vec<UiPiece<RecordingTexture>>> = windows
        .iter()
        .map(|(scene, place, _)| pieces_for(frame, scene, place))
        .collect();
    let mut asked: Vec<super::FrameWindow<'_, RecordingTexture>> = windows
        .iter()
        .zip(made.iter_mut())
        .map(|((_, place, drawn), pieces)| super::FrameWindow {
            holder: place.window.into(),
            drawn: *drawn,
            pieces,
        })
        .collect();
    super::admit_frame(frame, &mut asked);
    made.iter()
        .map(|pieces| {
            glasses_of(pieces)
                .next()
                .map(|g| (g.rights(), g.current_commit()))
        })
        .collect()
}

/// A stale glass's wait: first seen stale at attempt `since`, due or not, eligible, not
/// expired.
fn waiting(since: u64, due: bool) -> super::Wait {
    super::Wait {
        since,
        due,
        expired: false,
        eligible: true,
    }
}

/// The view of the glasses of `ids` (each a glass's pieces) stale with these waits.
fn stale_view(stale: &[(&[u64], super::Wait)]) -> super::KeptView {
    super::KeptView::new(
        stale
            .iter()
            .flat_map(|(ids, wait)| ids.iter().map(move |id| (*id, *wait))),
        [],
    )
}

const KEPT: GlassRights = GlassRights::KeptOnly { draws_stale: true };

/// Judgment-log 134 (J-10046): one pass over the frame's windows. The frontmost window's glass
/// first; then the stale glasses whose wait is over and that may go ahead, the oldest first
/// (as old: the lowest window's first), one not due or that may not go ahead (its refresh did
/// not take) not among them; then the rest from the front. The glasses past the area draw
/// their kept blur, asked in that order; those that blurred again move on a generation.
#[test]
fn the_frame_admits_the_front_window_then_due_stale_glasses_oldest_first_then_the_rest_front_to_back()
 {
    let scene = decoration(glass(8.0), Style::default());
    // Front to back; all on one place (their reads the same, none clipped).
    let places: Vec<UiPlace> = (1..=5).map(|i| place_at(window(i), 60.0, 60.0)).collect();
    let ids: Vec<Vec<u64>> = places.iter().map(|p| ids_of(&scene, p)).collect();
    let read = {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = pieces_for(&mut frame, &scene, &places[0]);
        glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
    };
    let [_, b, c, d, e] = &ids[..] else {
        panic!("five windows");
    };
    let not_yet = super::Wait {
        eligible: false,
        ..waiting(0, true)
    };
    let view = stale_view(&[
        (b, not_yet),
        (c, waiting(2, true)),
        (d, waiting(2, true)),
        (e, waiting(3, true)),
    ]);
    // The front window's glass and two more.
    let mut frame = AeroFrame::new(OUTPUT.into(), true)
        .with_blur_area(3 * read + read / 2)
        .with_kept(view);
    let windows: Vec<(&UiScene, UiPlace, bool)> =
        places.iter().map(|p| (&scene, *p, true)).collect();
    let rights: Vec<Option<GlassRights>> = admit_windows(&mut frame, &windows)
        .into_iter()
        .map(|g| g.map(|(r, _)| r))
        .collect();
    assert_eq!(
        rights,
        [
            Some(GlassRights::Blurs),
            Some(KEPT),
            Some(GlassRights::Blurs),
            Some(GlassRights::Blurs),
            Some(KEPT),
        ],
        "front to back"
    );
    let past: Vec<WindowId> = frame.past_area().iter().map(|p| p.window).collect();
    assert_eq!(past, [window(5), window(2)], "asked in this order");
    let report = frame.kept_report();
    let refreshed: Vec<(u64, u64)> = report
        .glasses
        .iter()
        .filter(|g| g.refreshed)
        .map(|g| (g.key, g.generation))
        .collect();
    assert_eq!(refreshed, [(c[0], 1), (d[0], 1)], "{report:?}");
    assert_eq!(report.glasses.len(), 5);
}

/// After the frontmost window's single glass (which reads at most the output's pixels, half
/// the area: 4.11), a due stale glass reading up to one output's pixels is always admitted,
/// ahead of the windows in front of it.
#[test]
fn after_a_single_glass_front_window_a_due_stale_glass_of_one_output_is_admitted() {
    // A client larger than the output: each glass reads all of it.
    let scene = decoration_sized(glass(8.0), Style::default(), 600, 500);
    let places: Vec<UiPlace> = (1..=3).map(|i| place_at(window(i), -20.0, -40.0)).collect();
    let lowest = ids_of(&scene, &places[2]);
    let mut frame =
        AeroFrame::new(OUTPUT.into(), true).with_kept(stale_view(&[(&lowest, waiting(1, true))]));
    let pixels = u64::from(OUTPUT.0.unsigned_abs()) * u64::from(OUTPUT.1.unsigned_abs());
    assert_eq!(frame.blur_area(), 2 * pixels);
    let windows: Vec<(&UiScene, UiPlace, bool)> =
        places.iter().map(|p| (&scene, *p, true)).collect();
    let rights: Vec<Option<GlassRights>> = admit_windows(&mut frame, &windows)
        .into_iter()
        .map(|g| g.map(|(r, _)| r))
        .collect();
    assert_eq!(
        rights,
        [
            Some(GlassRights::Blurs),
            Some(KEPT),
            Some(GlassRights::Blurs)
        ],
        "the lowest, stale and due, before the middle one"
    );
    assert_eq!(
        frame.past_area().first().map(|p| p.read),
        Some(pixels),
        "one output's"
    );
}

/// Judgment-log 134 (J-10040, J-10048): a stale glass that blurs moves on to its next
/// generation, which changes its commit (Smithay asks it to capture: it blurs anew), once:
/// the next frame, the generation kept and the glass no longer stale, its commit stays. A
/// glass that is not stale keeps its commit throughout.
#[test]
fn an_admitted_stale_glass_changes_its_commit_once_and_keeps_it_the_next_frame() {
    let scene = decoration(glass(8.0), Style::default());
    let front = place_at(window(1), 150.0, 120.0);
    let stale = place_at(window(2), 30.0, 30.0);
    let ids = ids_of(&scene, &stale);
    let windows = [(&scene, front, true), (&scene, stale, true)];
    let commits = |view: super::KeptView| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true).with_kept(view);
        let made = admit_windows(&mut frame, &windows);
        let made: Vec<(GlassRights, CommitCounter)> = made.into_iter().flatten().collect();
        assert!(
            made.iter().all(|(r, _)| *r == GlassRights::Blurs),
            "{made:?}"
        );
        (made[0].1, made[1].1, frame.kept_report())
    };
    let (front0, stale0, _) = commits(super::KeptView::default());
    let (front1, stale1, report) = commits(stale_view(&[(&ids, waiting(1, false))]));
    assert_ne!(stale1, stale0, "it blurs again: its commit changed");
    assert_eq!(front1, front0, "not stale: the same commit");
    let made = report
        .glasses
        .iter()
        .find(|g| g.key == ids[0])
        .expect("the stale glass");
    assert!(made.refreshed && made.generation == 1, "{made:?}");
    let (front2, stale2, report) = commits(super::KeptView::new([], [(ids[0], 1)]));
    assert_eq!(stale2, stale1, "the next frame: the same commit");
    assert_eq!(front2, front0);
    assert!(report.glasses.iter().all(|g| !g.refreshed), "{report:?}");
}

/// Judgment-log 134 (J-10049): a glass past the area whose kept blur has been stale for
/// KEPT_FOR draws nothing (its tints show) and is told as its tint alone; its commit changes
/// once (Smithay damages it, so its tints show at once) and stays while it stays so.
#[test]
fn a_glass_past_the_area_and_past_kept_for_draws_nothing_counts_as_tint_and_changes_its_commit_once()
 {
    let scene = decoration(glass(8.0), Style::default());
    let front = place_at(window(1), 150.0, 120.0);
    let past = place_at(window(2), 30.0, 30.0);
    let ids = ids_of(&scene, &past);
    let read_of = |place: &UiPlace| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = pieces_for(&mut frame, &scene, place);
        glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
    };
    let (read, past_read) = (read_of(&front), read_of(&past));
    let windows = [(&scene, front, true), (&scene, past, true)];
    let frame_of = |wait: Option<super::Wait>| {
        let view = wait.map_or_else(super::KeptView::default, |w| stale_view(&[(&ids, w)]));
        let mut frame = AeroFrame::new(OUTPUT.into(), true)
            .with_blur_area(read)
            .with_kept(view);
        let made = admit_windows(&mut frame, &windows);
        let (rights, commit) = made[1].expect("its glass stays");
        (rights, commit, frame.past_area().to_vec())
    };
    let (_, base, _) = frame_of(None);
    let (rights, commit, told) = frame_of(Some(waiting(1, false)));
    assert_eq!(rights, KEPT);
    assert_eq!(commit, base, "stale, its kept blur drawn: the same commit");
    assert!(told.iter().all(|p| p.kept), "{told:?}");
    let expired = super::Wait {
        expired: true,
        ..waiting(1, false)
    };
    let (rights, late, told) = frame_of(Some(expired));
    assert_eq!(rights, GlassRights::KeptOnly { draws_stale: false });
    assert_ne!(late, base, "its commit changed");
    assert_eq!(
        told,
        [PastArea {
            window: window(2),
            read: past_read,
            left: 0,
            kept: false,
        }],
        "its tint alone"
    );
    let (_, again, _) = frame_of(Some(expired));
    assert_eq!(again, late, "once");
}

/// ADR-040: a client's glass past the area is counted by what is left of it: the blur its
/// output kept, or nothing once that is stale for too long.
#[test]
fn a_clients_glass_past_the_area_is_counted_as_kept_or_as_not_blurred() {
    let mut frame = AeroFrame::new(OUTPUT.into(), true).with_blur_area(10);
    let mut admit = |window, wait| frame.admit_client(GlassHolder::Bare(window), 10, 1, wait);
    assert_eq!(admit(0, None), Admission::Blurs);
    assert_eq!(admit(1, None), Admission::KeptOnly);
    assert_eq!(admit(2, Some(waiting(1, false))), Admission::KeptOnly);
    let expired = super::Wait {
        expired: true,
        ..waiting(1, false)
    };
    assert_eq!(admit(3, Some(expired)), Admission::KeptOnly);
    let past = frame.clients_past();
    assert_eq!((past.kept, past.unblurred), (2, 1));
    assert!(frame.past_area().is_empty(), "no decoration's");
}

/// ADR-040: however many windows ask, a frame blurs so many clients' glasses, and draws them on
/// so many rectangles; the decorations' are not among them.
#[test]
fn a_frame_has_a_most_of_clients_glasses_and_of_their_rectangles() {
    let blurred = |rects: usize| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let admitted: Vec<_> = (0..100)
            .map(|holder| frame.admit_client(GlassHolder::Over(holder), 1, rects, None))
            .collect();
        assert_eq!(frame.admit(window(1), 1, None), Admission::Blurs);
        let blurs = admitted.iter().filter(|a| **a == Admission::Blurs).count();
        let first = admitted[..blurs].iter().all(|a| *a == Admission::Blurs);
        assert!(first, "from the front");
        blurs
    };
    assert_eq!(blurred(1), 32);
    assert_eq!(blurred(1000), 2);
}

/// Judgment-log 134 (J-10050, J-10095): the frame tells each glass it made admissible (a
/// frame can let it blur, so a stale one asks its output to draw again) when it is one of
/// the frontmost window's glasses and blurs, or reads no more than the area those left: not
/// the frontmost window's glass past the area, nor a lower glass that reads more than the
/// front window left (though it is asked before the smaller one under it, which is).
#[test]
fn the_frame_tells_a_glass_admissible_when_it_fits_after_the_frontmost_window_s_glasses() {
    let small = decoration(glass(8.0), Style::default());
    let large = decoration_sized(glass(8.0), Style::default(), 300, 200);
    // Front to back: a small window, a large one, a small one.
    let front = place_at(window(1), 150.0, 140.0);
    let big = place_at(window(2), 10.0, 10.0);
    let low = place_at(window(3), 160.0, 20.0);
    let read_of = |scene: &UiScene, place: &UiPlace| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = pieces_for(&mut frame, scene, place);
        glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
    };
    let front_read = read_of(&small, &front);
    let big_read = read_of(&large, &big);
    let low_read = read_of(&small, &low);
    // What the front window leaves: the large glass does not fit in it, the low one does.
    let left = big_read - 1;
    assert!(low_read <= left, "{low_read} {left}");
    let keys = [
        ids_of(&small, &front)[0],
        ids_of(&large, &big)[0],
        ids_of(&small, &low)[0],
    ];
    let windows = [
        (&small, front, true),
        (&large, big, true),
        (&small, low, true),
    ];
    let told = |area: u64| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true).with_blur_area(area);
        let rights: Vec<GlassRights> = admit_windows(&mut frame, &windows)
            .into_iter()
            .map(|g| g.expect("a glass").0)
            .collect();
        let report = frame.kept_report();
        let admissible: Vec<bool> = keys
            .iter()
            .map(|key| {
                report
                    .glasses
                    .iter()
                    .find(|g| g.key == *key)
                    .expect("made")
                    .admissible
            })
            .collect();
        (rights, admissible)
    };
    let (rights, admissible) = told(front_read + left);
    assert_eq!(rights, [GlassRights::Blurs, KEPT, GlassRights::Blurs]);
    assert_eq!(
        admissible,
        [true, false, true],
        "the large one reads more than the front window left"
    );
    let (rights, admissible) = told(front_read / 2);
    assert_eq!(rights[0], KEPT, "the front window's glass past the area");
    assert!(!admissible[0], "it cannot blur: {admissible:?}");
}

/// Judgment-log 134 (J-10052; J-9087): the glasses of a window the scene does not draw (fx has
/// it at an alpha of 0) never go first, not as the frontmost window's nor as a due stale glass,
/// and take the area after those of the windows the scene draws.
#[test]
fn the_glasses_fx_does_not_draw_take_the_area_last_and_never_go_first() {
    let scene = decoration(glass(8.0), Style::default());
    // Front to back: fx's (stale, due, the oldest), two drawn, a drawn stale one.
    let places: Vec<UiPlace> = (1..=4).map(|i| place_at(window(i), 60.0, 60.0)).collect();
    let ids: Vec<Vec<u64>> = places.iter().map(|p| ids_of(&scene, p)).collect();
    let read = {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = pieces_for(&mut frame, &scene, &places[0]);
        glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
    };
    let view = stale_view(&[(&ids[0], waiting(1, true)), (&ids[3], waiting(2, true))]);
    let mut frame = AeroFrame::new(OUTPUT.into(), true)
        .with_blur_area(2 * read + read / 2)
        .with_kept(view);
    let windows: Vec<(&UiScene, UiPlace, bool)> = places
        .iter()
        .enumerate()
        .map(|(i, p)| (&scene, *p, i != 0))
        .collect();
    let rights: Vec<Option<GlassRights>> = admit_windows(&mut frame, &windows)
        .into_iter()
        .map(|g| g.map(|(r, _)| r))
        .collect();
    assert_eq!(
        rights,
        [
            Some(KEPT),
            Some(GlassRights::Blurs),
            Some(KEPT),
            Some(GlassRights::Blurs)
        ],
        "front to back"
    );
    let past: Vec<WindowId> = frame.past_area().iter().map(|p| p.window).collect();
    assert_eq!(past, [window(3), window(1)], "fx's last");
    let report = frame.kept_report();
    let undrawn = report
        .glasses
        .iter()
        .find(|g| g.key == ids[0][0])
        .expect("fx's glass");
    assert!(!undrawn.drawn && !undrawn.refreshed, "{undrawn:?}");
}

/// Judgment-log 134 (J-10039, J-10067; the plan's F3): a window's glasses past
/// [`MAX_BACKDROP_NODES`] are refused however the frame's order interleaves the windows'
/// glasses (the count is the window's, not the last window told).
#[test]
fn a_window_s_glasses_past_max_backdrop_nodes_are_refused_in_any_order() {
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    // As the pieces are made: each window told before its own.
    frame.window(window(1), ClientCover::none());
    frame.window(window(2), ClientCover::none());
    let mut admitted = Vec::new();
    for _ in 0..=MAX_BACKDROP_NODES {
        for w in [1, 2] {
            admitted.push((w, frame.admit(window(w), 1, None)));
        }
    }
    for w in [1, 2] {
        let of: Vec<Admission> = admitted
            .iter()
            .filter(|(at, _)| *at == w)
            .map(|(_, a)| *a)
            .collect();
        let mut expected = vec![Admission::Blurs; MAX_BACKDROP_NODES];
        expected.push(Admission::Refused);
        assert_eq!(of, expected, "window {w}: {admitted:?}");
    }
}

#[test]
fn a_cover_is_the_elements_opaque_regions() {
    let opaque = SolidColorRenderElement::new(
        Id::new(),
        rect(10, 20, 30, 40),
        CommitCounter::default(),
        Color32F::new(0.1, 0.2, 0.3, 1.0),
        Kind::Unspecified,
    );
    let translucent = SolidColorRenderElement::new(
        Id::new(),
        rect(50, 20, 30, 40),
        CommitCounter::default(),
        Color32F::new(0.1, 0.2, 0.3, 0.5),
        Kind::Unspecified,
    );
    let cover = ClientCover::of_elements([&opaque, &translucent], Scale::from(1.0));
    assert_eq!(cover.rects(), &[rect(10, 20, 30, 40)]);
    let mut frame = AeroFrame::new((100, 100).into(), true);
    frame.window(window(1), cover.clone());
    assert_eq!(frame.cover(window(1)), &cover);
    assert!(frame.cover(window(2)).rects().is_empty());
}

#[test]
fn gradients_follow_css_lines_and_images_their_fits() {
    use super::fill::{copy_of, line};
    use koke_geom::{OutputPhysical, Rect};
    let frame = Rect::<f64, OutputPhysical>::from_edges(10.0, 20.0, 110.0, 70.0).expect("a box");
    let near = |a: Point<f64, OutputPhysical>, b: (f64, f64)| {
        (a.x() - b.0).abs() < 1e-9 && (a.y() - b.1).abs() < 1e-9
    };
    let GradientLine::Linear { from, to } = line(None, frame) else {
        panic!("linear")
    };
    assert!(
        near(from, (60.0, 20.0)) && near(to, (60.0, 70.0)),
        "{from:?} {to:?}"
    );
    let GradientLine::Linear { from, to } = line(Some(GradientShape::Linear(90.0)), frame) else {
        panic!("linear")
    };
    assert!(
        near(from, (10.0, 45.0)) && near(to, (110.0, 45.0)),
        "{from:?} {to:?}"
    );
    // 45 degrees: the line reaches the corners' projections, (100 + 50) / √2 long.
    let GradientLine::Linear { from, to } = line(Some(GradientShape::Linear(45.0)), frame) else {
        panic!("linear")
    };
    let len = ((to.x() - from.x()).powi(2) + (to.y() - from.y()).powi(2)).sqrt();
    assert!((len - 150.0 / 2f64.sqrt()).abs() < 1e-9, "{len}");
    let radial = koke_ui::Radial {
        center: Some(koke_ui::Origin { x: 0.0, y: 1.0 }),
        radius: 0.5,
    };
    let GradientLine::Radial { center, radius } = line(Some(GradientShape::Radial(radial)), frame)
    else {
        panic!("radial")
    };
    assert!(near(center, (10.0, 70.0)) && radius == 50.0);

    let (copy, tile) = copy_of(None, frame, (8.0, 8.0)).expect("a stretch");
    assert_eq!((copy, tile), (frame, false));
    let (copy, tile) = copy_of(Some(koke_ui::Fit::Tile), frame, (8.0, 4.0)).expect("a tile");
    assert!(tile && copy.width() == 8.0 && copy.height() == 4.0 && copy.left() == 10.0);
    let (copy, tile) = copy_of(Some(koke_ui::Fit::Cover), frame, (10.0, 10.0)).expect("a cover");
    assert!(!tile && copy.width() == 100.0 && copy.height() == 100.0 && copy.top() == -5.0);
    assert!(copy_of(None, frame, (0.0, 8.0)).is_none());
}

// ---- the scenes ----

/// The app's side for tests: plain premultiplied colors (the tint ignored), the opacity as a
/// texture's tint, no text, an image of 4×4, and the output's frame if the test made one.
struct AeroDraw {
    renderer: RecordingRenderer,
    images: HashMap<Vec<u8>, RecordingTexture>,
    frame: Option<AeroFrame>,
}

impl AeroDraw {
    fn new(frame: Option<AeroFrame>) -> Self {
        Self {
            renderer: RecordingRenderer::new(),
            images: HashMap::new(),
            frame,
        }
    }
}

impl UiDraw<RecordingTexture> for AeroDraw {
    fn shape_color(&self, color: Color, opacity: f32, _tint: Color) -> Color32F {
        let [r, g, b, a] = color.rgba().map(|c| f32::from(c) / 255.0);
        let a = a * opacity;
        Color32F::new(r * a, g * a, b * a, a)
    }

    fn texture_tint(&self, opacity: f32, _tint: Color) -> [f32; 4] {
        [opacity; 4]
    }

    fn text(&mut self, _run: &UiTextRun<'_>) -> Option<UiTextBands<RecordingTexture>> {
        None
    }

    fn image(&mut self, key: &[u8]) -> Option<UiImage<RecordingTexture>> {
        let renderer = &mut self.renderer;
        let texture = self
            .images
            .entry(key.to_vec())
            .or_insert_with(|| {
                renderer
                    .import_memory(&[0; 64], Fourcc::Abgr8888, (4, 4).into(), false)
                    .expect("a texture")
            })
            .clone();
        Some(UiImage {
            texture,
            size: (4, 4),
        })
    }

    fn aero(&mut self) -> Option<&mut AeroFrame> {
        self.frame.as_mut()
    }
}

/// The test decoration's root style: a frame 6 px wide around the client and a bar of 24
/// above it, its root painted with `root`.
fn decoration(root: Style, bar: Style) -> UiScene {
    decoration_sized(root, bar, 200, 100)
}

/// [`decoration`] of a client of `width` × `height`.
fn decoration_sized(root: Style, bar: Style, width: u32, height: u32) -> UiScene {
    let bar = Node::new(2, Content::Box).with_style(Style {
        height: Some(Length::Px(24.0)),
        ..bar
    });
    let client = Node::new(3, Content::ClientArea).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    let root = Node::boxed(1, vec![bar, client]).with_style(Style {
        direction: Some(Direction::Column),
        padding: Some(Sides {
            top: 0.0,
            right: 6.0,
            bottom: 6.0,
            left: 6.0,
        }),
        ..root
    });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: Insets {
                top: 24,
                right: 6,
                bottom: 6,
                left: 6,
            },
            root,
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let facts = WindowFacts::default();
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize { width, height },
        &FixedAdvance::default(),
    );
    UiScene::new(&tree, &selection, &layout(&input), &facts, &AtRest)
}

/// A glass of `radius` logical px under all of the window (as declared by default).
fn glass(radius: f32) -> Style {
    Style {
        backdrop: Some(Backdrop {
            blur_radius: radius,
            saturation: Some(1.2),
            tint: Color(0x2040_6040),
            under_client: Some(true),
        }),
        ..Style::default()
    }
}

fn place_at(window: WindowId, x: f64, y: f64) -> UiPlace {
    UiPlace {
        window,
        origin: Point::new(x, y),
        scale: Scale120::from_wire(120).expect("a scale"),
    }
}

/// The client's box of `scene` at `place`, physical px.
fn client_box(scene: &UiScene, place: &UiPlace) -> Rectangle<i32, Physical> {
    let r = place.rect(scene.client());
    rect(
        r.left().round() as i32,
        r.top().round() as i32,
        r.width().round() as i32,
        r.height().round() as i32,
    )
}

fn aero_of(elements: &[UiElement<RecordingRenderer>]) -> Vec<&AeroElement<RecordingRenderer>> {
    elements
        .iter()
        .filter_map(|e| match e {
            UiElement::Aero(a) => Some(&**a),
            _ => None,
        })
        .collect()
}

fn glass_of(elements: &[UiElement<RecordingRenderer>]) -> Option<&super::GlassElement> {
    aero_of(elements).into_iter().find_map(|a| match a {
        AeroElement::Glass(g) => Some(g),
        _ => None,
    })
}

/// The tints' clips (the pieces), from the shape elements of the backdrop.
fn tint_clips(elements: &[UiElement<RecordingRenderer>]) -> Vec<Rectangle<i32, Physical>> {
    elements
        .iter()
        .filter_map(|e| match e {
            UiElement::Shape(s) => s.place().clip,
            _ => None,
        })
        .map(|c| {
            rect(
                c.left() as i32,
                c.top() as i32,
                c.width() as i32,
                c.height() as i32,
            )
        })
        .collect()
}

// ---- L2: the glass and the client ----

/// Over an opaque client the glass and its tint draw the frame alone: its pieces are its box
/// but the client's, and the area it paints is the frame's (C-45; m6-plan 4.3a "ガラスと中身").
#[test]
fn glass_skips_what_the_client_surely_covers_and_paints_the_frame_only() {
    let scene = decoration(glass(10.0), Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let client = client_box(&scene, &place);
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    frame.window(window(1), ClientCover::of_rects([client]));
    let mut draw = AeroDraw::new(Some(frame));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let glass = glass_of(&elements).expect("a glass");
    let blurs = glass.blurs();
    let outer = place.rect(scene.outer());
    let outer_area = (outer.width() * outer.height()) as u64;
    let painted: u64 = blurs.iter().map(|b| area(b.region)).sum();
    assert_eq!(painted, outer_area - area(client), "the frame's area");
    for b in &blurs {
        assert!(
            !b.region.overlaps(client),
            "{:?} under the client",
            b.region
        );
        assert_eq!(b.radius, 10.0);
        assert_eq!(b.saturation, 1.2);
    }
    let mut clips = tint_clips(&elements);
    let mut regions: Vec<_> = blurs.iter().map(|b| b.region).collect();
    clips.sort_by_key(|r| (r.loc.y, r.loc.x));
    regions.sort_by_key(|r| (r.loc.y, r.loc.x));
    assert_eq!(clips, regions, "the tint is on the same pieces");
    // The element reads around its pieces: its geometry holds each piece's read region.
    let reach = reach(10.0);
    for b in &blurs {
        let read = read_region(b.region, reach, rect(0, 0, OUTPUT.0, OUTPUT.1)).expect("on it");
        assert!(glass.geometry(Scale::from(1.0)).contains_rect(read));
    }
    assert!(glass.is_framebuffer_effect());
}

/// Under a client that covers nothing for sure (a translucent one: its elements report no
/// opaque region) the glass draws all of its box (C-45's `aero_glass_under_a_translucent_client`
/// at L2).
#[test]
fn glass_is_painted_under_a_translucent_client() {
    let scene = decoration(glass(10.0), Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let client = client_box(&scene, &place);
    let translucent = SolidColorRenderElement::new(
        Id::new(),
        client,
        CommitCounter::default(),
        Color32F::new(0.1, 0.1, 0.1, 0.5),
        Kind::Unspecified,
    );
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    frame.window(
        window(1),
        ClientCover::of_elements([&translucent], Scale::from(1.0)),
    );
    let mut draw = AeroDraw::new(Some(frame));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let blurs = glass_of(&elements).expect("a glass").blurs();
    assert_eq!(blurs.len(), 1);
    let outer = place.rect(scene.outer());
    assert_eq!(
        blurs[0].region,
        rect(
            outer.left() as i32,
            outer.top() as i32,
            outer.width() as i32,
            outer.height() as i32
        )
        .merge(blurs[0].region)
        .intersection(blurs[0].region)
        .expect("its box"),
    );
    assert!(blurs[0].region.contains_rect(client));
}

/// A bent window's glass mask (the user's request of 2026-11-16): the glass's coverage is
/// its box in opaque white on its pieces, and what the window's content surely covers is cut
/// out of it as the direct path cuts its pieces (C-45), the rest of the box kept.
#[test]
fn a_glass_covers_its_box_but_the_holes_in_white() {
    let scene = decoration(glass(10.0), Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let client = client_box(&scene, &place);
    let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let glass = glass_of(&elements).expect("a glass");
    let clips = |pieces: &[UiPiece<RecordingTexture>]| -> Vec<Rectangle<i32, Physical>> {
        pieces
            .iter()
            .map(|piece| {
                let UiPiece::Shape {
                    shape: SdfShape::Fill { color, .. },
                    clip: Some(clip),
                    opaque: false,
                    ..
                } = piece
                else {
                    panic!("a clipped fill: {piece:?}");
                };
                assert_eq!(color.components(), [1.0; 4], "opaque white");
                let c = clip.rect().round_out().expect("whole px");
                rect(c.left(), c.top(), c.width(), c.height())
            })
            .collect()
    };
    let whole = clips(&glass.coverage(&[]));
    assert_eq!(
        whole,
        glass.blurs().iter().map(|b| b.region).collect::<Vec<_>>()
    );
    let cut = clips(&glass.coverage(&[client]));
    assert!(cut.len() > 1, "{cut:?}");
    assert!(cut.iter().all(|r| !r.overlaps(client)), "{cut:?}");
    let outer: u64 = whole.iter().map(|r| area(*r)).sum();
    let left: u64 = cut.iter().map(|r| area(*r)).sum();
    assert_eq!(left, outer - area(client), "the rest of the box");
    assert_eq!(
        glass.blur(),
        glass.blurs().first().copied(),
        "the first piece's blur"
    );
}

/// `under_client: false` leaves the client area out whatever covers it.
#[test]
fn under_client_false_paints_the_frame_only() {
    let mut style = glass(10.0);
    style.backdrop.as_mut().expect("a backdrop").under_client = Some(false);
    let scene = decoration(style, Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let client = client_box(&scene, &place);
    let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let blurs = glass_of(&elements).expect("a glass").blurs();
    assert!(blurs.len() > 1);
    assert!(blurs.iter().all(|b| !b.region.overlaps(client)));
    // Without the app's frame (no blur known), the tint alone, still not under the client.
    let mut draw = AeroDraw::new(None);
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    assert!(glass_of(&elements).is_none());
    let clips = tint_clips(&elements);
    assert!(!clips.is_empty() && clips.iter().all(|c| !c.overlaps(client)));
}

/// A client that covers all of the glass leaves nothing of it.
#[test]
fn a_glass_covered_whole_draws_nothing() {
    let scene = decoration(glass(10.0), Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    frame.window(
        window(1),
        ClientCover::of_rects([rect(0, 0, OUTPUT.0, OUTPUT.1)]),
    );
    let mut draw = AeroDraw::new(Some(frame));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    assert!(elements.is_empty(), "{elements:?}");
}

/// The output's blur fallen back (its `BlurGuard`), no frame of the app, or a radius of 0:
/// the tint alone (m6-plan 4.3a "ぼかしの落とし"; the area:
/// `the_blur_area_goes_to_the_glasses_asked_first`).
#[test]
fn the_tint_alone_when_the_blur_falls_back_or_has_no_radius() {
    let scene = decoration(glass(10.0), Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let kinds = |frame: Option<AeroFrame>, scene: &UiScene| {
        let mut draw = AeroDraw::new(frame);
        let elements = scene_elements::<RecordingRenderer>(
            scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
        );
        (glass_of(&elements).is_some(), tint_clips(&elements).len())
    };
    assert_eq!(
        kinds(Some(AeroFrame::new(OUTPUT.into(), true)), &scene),
        (true, 1)
    );
    assert_eq!(
        kinds(Some(AeroFrame::new(OUTPUT.into(), false)), &scene),
        (false, 1)
    );
    assert_eq!(kinds(None, &scene), (false, 1));
    let flat = decoration(glass(0.0), Style::default());
    assert_eq!(
        kinds(Some(AeroFrame::new(OUTPUT.into(), true)), &flat),
        (false, 1)
    );
}

/// The blur area goes to the glasses asked first (the app asks the windows from the frontmost:
/// judgment-log 131); one past it draws only the blur it kept (judgment-log 134), under its
/// tint.
#[test]
fn the_blur_area_goes_to_the_glasses_asked_first() {
    let scene = decoration(glass(10.0), Style::default());
    // Each window's glass reads about (212 + 2 reach) × (130 + 2 reach) px; an output of
    // 240 × 200 has 96,000 px of area: two windows' and not three.
    let mut frame = AeroFrame::new((400, 120).into(), true);
    let mut glasses = Vec::new();
    for i in 0..3 {
        let place = place_at(window(10 + i), 1.0 + 60.0 * f64::from(i), 0.0);
        frame.window(place.window, ClientCover::none());
        let mut draw = AeroDraw::new(Some(frame));
        let elements = scene_elements::<RecordingRenderer>(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
        );
        glasses.push(glass_of(&elements).map(|g| g.rights()));
        frame = draw.frame.take().expect("the frame");
    }
    assert_eq!(
        glasses,
        [
            Some(GlassRights::Blurs),
            Some(GlassRights::Blurs),
            Some(GlassRights::KeptOnly { draws_stale: true })
        ],
        "left: {}",
        frame.area_left()
    );
}

/// Within one window the glasses keep the drawing order (judgment-log 131: the windows are
/// admitted from the frontmost, each window's glasses from its lowest node): the root's glass
/// under the bar's takes the area first, though the bar's, made first, reads less; the bar's
/// draws only the blur it kept (judgment-log 134).
#[test]
fn a_windows_lowest_glass_takes_the_area_before_the_glasses_over_it() {
    let scene = decoration(glass(10.0), glass(10.0));
    let place = place_at(window(20), 40.0, 40.0);
    let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
    let mut pieces = scene_pieces(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    );
    let reads = |pieces: &[UiPiece<RecordingTexture>]| -> Vec<(u64, GlassRights)> {
        pieces
            .iter()
            .filter_map(|p| match p {
                UiPiece::Glass(g) => Some((g.read_area(), g.rights())),
                _ => None,
            })
            .collect()
    };
    // Front to back: the bar's glass, then the root's.
    let made = reads(&pieces);
    let [(bar, _), (root, _)] = made[..] else {
        panic!("two glasses: {made:?}");
    };
    assert!(bar < root, "{made:?}");
    // The area left is the root's alone.
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    assert_eq!(
        frame.admit(window(21), frame.area_left() - root, None),
        Admission::Blurs
    );
    super::admit_frame(
        &mut frame,
        &mut [super::FrameWindow {
            holder: place.window.into(),
            drawn: true,
            pieces: &mut pieces,
        }],
    );
    assert_eq!(
        reads(&pieces),
        [
            (bar, GlassRights::KeptOnly { draws_stale: true }),
            (root, GlassRights::Blurs)
        ],
        "the root's glass blurs, the bar's draws the blur it kept"
    );
}

/// The radius is clamped to 64 logical px and scaled; saturation and opacity go into the blur.
#[test]
fn the_radius_is_clamped_and_scaled() {
    let scene = decoration(glass(100.0), Style::default());
    let place = UiPlace {
        scale: Scale120::from_wire(180).expect("1.5"),
        ..place_at(window(1), 0.0, 0.0)
    };
    let mut draw = AeroDraw::new(Some(AeroFrame::new((1000, 1000).into(), true)));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let blurs = glass_of(&elements).expect("a glass").blurs();
    assert_eq!(blurs[0].radius, 96.0);
    assert_eq!(blurs[0].multiply, [1.0; 4]);
}

/// A glass moved by its transform draws its whole box: nothing is left out under the client.
#[test]
fn a_moved_glass_is_not_cut() {
    let mut style = glass(10.0);
    style.scale = Some(koke_ui::Vec2 { x: 0.5, y: 0.5 });
    let scene = decoration(style, Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let client = client_box(&scene, &place);
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    frame.window(window(1), ClientCover::of_rects([client]));
    let mut draw = AeroDraw::new(Some(frame));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let blurs = glass_of(&elements).expect("a glass").blurs();
    assert_eq!(blurs.len(), 1);
    assert!(
        tint_clips(&elements).is_empty(),
        "the tint is not clipped either"
    );
}

/// How fx maps a window it zooms and moves (`VisualState::placement` without a turn): `rect`
/// scaled by `k` about its middle, then moved by (`dx`, `dy`).
fn zoomed(
    rect: koke_geom::Rect<f64, OutputPhysical>,
    k: f64,
    dx: f64,
    dy: f64,
) -> Affine2<OutputPhysical> {
    let middle = Point::new(
        rect.left() + rect.width() / 2.0,
        rect.top() + rect.height() / 2.0,
    );
    Affine2::scaling(k, k)
        .about(middle)
        .then(&Affine2::translation(dx, dy))
}

/// The pixels a shape over `rect` (square corners) may cover where `map` draws it: what a
/// glass of that box blurs there.
fn mapped_region(
    rect: koke_geom::Rect<f64, OutputPhysical>,
    map: &Affine2<OutputPhysical>,
) -> Rectangle<i32, Physical> {
    SdfShape::Fill {
        area: RoundedArea {
            rect,
            radii: Radii::SQUARE,
        },
        color: CLEAR,
    }
    .reach_on(&ShapePlace::affine(map))
    .expect("a region")
}

/// Judgment-log 136 (J-10223, J-10224, J-10227, J-10233): while fx draws a window mapped
/// (scaled about its middle and moved, opaque), its glass is made where its tints are drawn:
/// one whole piece that blurs what its tint covers under the same map, read around it, drawn
/// under that map alone, named in the output's effect namespace and behind its tints; neither
/// where it lies nor under another map. A map that folds the window to nothing makes no glass.
/// So at a scale of 1, and at the fractional 1.5 of the user's DP-2 from a fractional origin
/// (the review's m3: the box and its tint's reach in fractional px).
#[test]
fn a_glass_fx_draws_mapped_is_mapped_as_its_tints_are() {
    for (wire, x, y) in [(120, 20.0, 30.0), (180, 20.3, 30.7)] {
        mapped_as_its_tints_are(UiPlace {
            window: window(1),
            origin: Point::new(x, y),
            scale: Scale120::from_wire(wire).expect("a scale"),
        });
    }
}

/// [`a_glass_fx_draws_mapped_is_mapped_as_its_tints_are`] at `place`.
fn mapped_as_its_tints_are(place: UiPlace) {
    let at = place.scale.as_f64();
    let scene = decoration(glass(10.0), Style::default());
    let outer = place.rect(scene.outer());
    let map = zoomed(outer, 0.85, 15.0, 10.0);
    let made = |mapped: GlassMap| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        frame.window(place.window, ClientCover::none());
        frame.draws(place.window, GlassDrawn::Mapped(mapped));
        let mut draw = AeroDraw::new(Some(frame));
        let mut pieces = scene_pieces(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
            &mut UiOps::per_frame(),
            false,
        );
        let mut frame = draw.frame.take().expect("the frame");
        super::admit_frame(
            &mut frame,
            &mut [super::FrameWindow {
                holder: place.window.into(),
                drawn: true,
                pieces: &mut pieces,
            }],
        );
        pieces
    };
    let opaque = |map: Affine2<OutputPhysical>| GlassMap {
        map: map.homography(),
        alpha: 1.0,
    };
    let pieces = made(opaque(map));
    let elements = drawn_elements(&pieces, Some(opaque(map)));
    let glass_at = elements
        .iter()
        .position(|e| matches!(e, UiElement::Aero(a) if matches!(**a, AeroElement::Glass(_))))
        .unwrap_or_else(|| panic!("at {at}: its glass under the effect: {elements:?}"));
    let tints: Vec<usize> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, UiElement::Shape(_)))
        .map(|(i, _)| i)
        .collect();
    assert!(
        !tints.is_empty() && tints.iter().all(|&i| i < glass_at),
        "behind its tints (front to back): {elements:?}"
    );
    assert_eq!(glasses_of(&pieces).count(), 1, "one glass");
    let glass = glasses_of(&pieces).next().expect("the glass");
    assert_eq!(
        elements[glass_at].id(),
        &rig_effects().id(glass.id()),
        "named in the output's effect namespace"
    );
    let (tint, tint_map) = pieces
        .iter()
        .find_map(|p| match p {
            UiPiece::Shape { shape, map, .. } => Some((*shape, *map)),
            _ => None,
        })
        .expect("its tint");
    let drawn = ShapePlace::affine(&tint_map.then(&map));
    let region = tint.reach_on(&drawn).expect("what its tint covers");
    let SdfShape::Fill {
        area: tint_area, ..
    } = tint
    else {
        panic!("at {at}: its tint is a fill: {tint:?}");
    };
    assert_eq!(glass.area(), tint_area, "at {at}: the shape of its tint");
    let blurs = glass.blurs();
    assert_eq!(blurs.len(), 1, "at {at}: one whole piece: {blurs:?}");
    assert_eq!(blurs[0].region, region, "at {at}: what its tint covers");
    assert_eq!(
        blurs[0].radius,
        10.0 * at,
        "at {at}: the radius is not mapped"
    );
    assert_eq!(glass.place(), drawn, "at {at}: drawn where its tint is");
    let output = rect(0, 0, OUTPUT.0, OUTPUT.1);
    assert_eq!(
        glass.geometry(Scale::from(1.0)),
        read_region(region, reach(10.0 * at), output).expect("its read"),
        "at {at}: it reads around where it is drawn"
    );
    for (what, elements) in [
        ("where it lies", drawn_elements(&pieces, None)),
        (
            "under another map",
            drawn_elements(&pieces, Some(opaque(zoomed(outer, 0.9, 15.0, 10.0)))),
        ),
    ] {
        assert!(glass_of(&elements).is_none(), "{what}: {elements:?}");
        assert!(
            elements.iter().any(|e| matches!(e, UiElement::Shape(_))),
            "{what}: its tint"
        );
    }
    let folded = made(opaque(zoomed(outer, 0.0, 15.0, 10.0)));
    assert_eq!(
        glasses_of(&folded).count(),
        0,
        "folded to nothing: no glass"
    );
    assert!(
        folded.iter().any(|p| matches!(p, UiPiece::Shape { .. })),
        "folded to nothing: its tint stays"
    );
}

/// Judgment-log 136 (J-10219, J-10232): the glass of a window fx draws mapped and faded blurs
/// at the window's alpha, as its tints are drawn: its color's multiply is the glass's at rest
/// times the alpha, each of its four (premultiplied) channels, and it is drawn under that map.
/// At an alpha of 0 no glass is made: nothing is admitted to the area or kept (and nothing is
/// there to capture); its tint stays a piece (the scene draws nothing of a window at 0).
#[test]
fn a_fading_windows_glass_blurs_at_its_alpha() {
    let scene = decoration(glass(10.0), Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let map = zoomed(place.rect(scene.outer()), 0.9, 6.0, 4.0);
    let made = |mapped: Option<GlassMap>| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        frame.window(place.window, ClientCover::none());
        if let Some(mapped) = mapped {
            frame.draws(place.window, GlassDrawn::Mapped(mapped));
        }
        let mut draw = AeroDraw::new(Some(frame));
        let mut pieces = scene_pieces(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
            &mut UiOps::per_frame(),
            false,
        );
        let mut frame = draw.frame.take().expect("the frame");
        super::admit_frame(
            &mut frame,
            &mut [super::FrameWindow {
                holder: place.window.into(),
                drawn: true,
                pieces: &mut pieces,
            }],
        );
        (pieces, frame)
    };
    let (resting, _) = made(None);
    let at_rest = glasses_of(&resting)
        .next()
        .expect("its glass at rest")
        .blurs()[0]
        .multiply;
    let faded = GlassMap {
        map: map.homography(),
        alpha: 0.4,
    };
    let (pieces, _) = made(Some(faded));
    let glass = glasses_of(&pieces).next().expect("its glass, faded");
    let blurs = glass.blurs();
    assert_eq!(blurs.len(), 1, "one whole piece: {blurs:?}");
    for (channel, (got, rest)) in blurs[0].multiply.iter().zip(at_rest).enumerate() {
        assert!(
            (got - rest * 0.4).abs() < 1e-6,
            "channel {channel}: {got}, not {rest} × 0.4"
        );
    }
    assert!(
        glass_of(&drawn_elements(&pieces, Some(faded))).is_some(),
        "drawn under its map"
    );
    let (unseen, frame) = made(Some(GlassMap {
        alpha: 0.0,
        ..faded
    }));
    assert_eq!(glasses_of(&unseen).count(), 0, "at 0: no glass");
    assert!(
        frame.kept_report().glasses.is_empty(),
        "at 0: nothing admitted or kept"
    );
    assert_eq!(frame.area_left(), frame.blur_area(), "at 0: no area taken");
    assert!(
        unseen.iter().any(|p| matches!(p, UiPiece::Shape { .. })),
        "at 0: its tint stays a piece"
    );
}

/// Judgment-log 136 (J-10237): the frame counts the glasses made mapped with their windows that
/// it admits to blur, and those alone: not a glass that lies where it rests, nor one made
/// mapped past the area (it draws the blur it kept, or its tint): the lowest, still (its look
/// the output's latest frame's), waits in its place (J-10265).
#[test]
fn the_frame_counts_the_glasses_that_blur_mapped() {
    let scene = decoration(glass(8.0), Style::default());
    let made = |frame: &mut AeroFrame, place: &UiPlace, mapped: Option<GlassMap>| {
        frame.window(place.window, ClientCover::none());
        if let Some(mapped) = mapped {
            frame.draws(place.window, GlassDrawn::Mapped(mapped));
        }
        let mut draw = AeroDraw::new(Some(frame.clone()));
        let pieces = scene_pieces(
            &scene,
            place,
            &mut draw,
            &mut UiElementIds::default(),
            &mut UiOps::per_frame(),
            false,
        );
        *frame = draw.frame.take().expect("the frame");
        pieces
    };
    let mapped = |place: &UiPlace| {
        Some(GlassMap {
            map: zoomed(place.rect(scene.outer()), 0.9, 5.0, 5.0).homography(),
            alpha: 1.0,
        })
    };
    // Front to back: mapped, where it rests, mapped.
    let places = [
        place_at(window(1), 20.0, 30.0),
        place_at(window(2), 60.0, 70.0),
        place_at(window(3), 100.0, 110.0),
    ];
    let looks = [
        (places[0], mapped(&places[0])),
        (places[1], None),
        (places[2], mapped(&places[2])),
    ];
    let read = |(place, look): (UiPlace, Option<GlassMap>)| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        glasses_of(&made(&mut frame, &place, look))
            .map(|g| g.read_area())
            .sum::<u64>()
    };
    let still = {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = made(&mut frame, &places[2], looks[2].1);
        let glass = glasses_of(&pieces).next().expect("its glass");
        (glass.glass_ids().next().expect("a piece"), glass.look())
    };
    let mut frame = AeroFrame::new(OUTPUT.into(), true)
        .with_kept(super::KeptView::default().with_looks([still]))
        .with_blur_area(read(looks[0]) + read(looks[1]));
    let mut pieces: Vec<Vec<UiPiece<RecordingTexture>>> = looks
        .iter()
        .map(|(place, look)| made(&mut frame, place, *look))
        .collect();
    let mut windows: Vec<super::FrameWindow<'_, RecordingTexture>> = looks
        .iter()
        .zip(pieces.iter_mut())
        .map(|((place, _), pieces)| super::FrameWindow {
            holder: place.window.into(),
            drawn: true,
            pieces,
        })
        .collect();
    super::admit_frame(&mut frame, &mut windows);
    drop(windows);
    let rights: Vec<Option<GlassRights>> = pieces
        .iter()
        .map(|p| glasses_of(p).next().map(|g| g.rights()))
        .collect();
    assert_eq!(
        rights,
        [
            Some(GlassRights::Blurs),
            Some(GlassRights::Blurs),
            Some(KEPT)
        ],
        "the third past the area"
    );
    assert_eq!(frame.mapped_blurs(), 1, "the front one alone");
}

/// Judgment-log 139 (D14): a closing window's ghost keeps its decoration's glasses as they lie
/// ([`super::GlassLie`]: the glass a frame makes where it lies and the one it makes under fx's
/// map have the same lie), and a lie made under a map at an alpha is the glass the window's
/// item makes while fx draws the window under that map at that alpha: its shape and place, one
/// whole piece under the mapped piece's id (its region what the mapped shape covers), its read,
/// its multiply times the alpha, its look and commit, made under that map; at a scale of 1 and
/// at the user's 1.5 from a fractional origin. None at a map that folds it to nothing, at an
/// alpha of 0, or on an output whose glasses do not blur.
#[test]
fn a_ghosts_glass_is_its_windows_glass_mapped_by_the_ghost() {
    let scene = decoration(glass(10.0), Style::default());
    for (wire, x, y) in [(120, 20.0, 30.0), (180, 20.3, 30.7)] {
        let place = UiPlace {
            window: window(1),
            origin: Point::new(x, y),
            scale: Scale120::from_wire(wire).expect("a scale"),
        };
        let at = place.scale.as_f64();
        let made = |mapped: Option<GlassMap>| {
            let mut frame = AeroFrame::new(OUTPUT.into(), true);
            frame.window(place.window, ClientCover::none());
            if let Some(mapped) = mapped {
                frame.draws(place.window, GlassDrawn::Mapped(mapped));
            }
            let mut draw = AeroDraw::new(Some(frame));
            scene_pieces(
                &scene,
                &place,
                &mut draw,
                &mut UiElementIds::default(),
                &mut UiOps::per_frame(),
                false,
            )
        };
        let resting = made(None);
        let lying = glasses_of(&resting)
            .next()
            .unwrap_or_else(|| panic!("at {at}: its glass where it lies"));
        let lie = lying.lie().clone();
        let outer = place.rect(scene.outer());
        let mapped = GlassMap {
            map: zoomed(outer, 0.85, 15.0, 10.0).homography(),
            alpha: 0.6,
        };
        let under = made(Some(mapped));
        let want = glasses_of(&under)
            .next()
            .unwrap_or_else(|| panic!("at {at}: its glass under the map"));
        assert_eq!(
            want.lie(),
            &lie,
            "at {at}: one lie, where it lies or mapped"
        );

        let frame = AeroFrame::new(OUTPUT.into(), true);
        let id = Id::new();
        let got = lie
            .glass(&GlassDrawn::Mapped(mapped), &[None], &frame, || id.clone())
            .unwrap_or_else(|| panic!("at {at}: the lie's glass under the map"));
        assert_eq!(got.id(), &id, "at {at}: under the id it was given");
        assert_eq!(got.area(), want.area(), "at {at}: its shape");
        assert_eq!(
            got.place(),
            want.place(),
            "at {at}: drawn where fx draws it"
        );
        assert_eq!(
            got.drawn(),
            &GlassDrawn::Mapped(mapped),
            "at {at}: made under the map"
        );
        assert_eq!(got.blurs(), want.blurs(), "at {at}: what it blurs");
        assert_eq!(got.blurs().len(), 1, "at {at}: one whole piece");
        assert!(
            lying
                .glass_ids()
                .all(|id| !got.glass_ids().any(|g| g == id)),
            "at {at}: kept apart from the glass where it lies"
        );
        let rest = lying.blurs()[0].multiply;
        for (channel, (g, r)) in got.blurs()[0].multiply.iter().zip(rest).enumerate() {
            assert!(
                (g - r * 0.6).abs() < 1e-6,
                "at {at}: channel {channel}: {g}, not {r} × 0.6"
            );
        }
        assert_eq!(
            got.geometry(Scale::from(1.0)),
            want.geometry(Scale::from(1.0)),
            "at {at}: what it reads"
        );
        assert_eq!(got.read_area(), want.read_area(), "at {at}");
        assert_eq!(got.look(), want.look(), "at {at}");
        assert_eq!(got.current_commit(), want.current_commit(), "at {at}");

        let folded = GlassMap {
            map: zoomed(outer, 0.0, 15.0, 10.0).homography(),
            alpha: 1.0,
        };
        let unseen = GlassMap {
            alpha: 0.0,
            ..mapped
        };
        let tint_alone = AeroFrame::new(OUTPUT.into(), false);
        for (what, under, frame) in [
            ("folded to nothing", folded, &frame),
            ("at an alpha of 0", unseen, &frame),
            ("the output's glasses do not blur", mapped, &tint_alone),
        ] {
            assert!(
                lie.glass(&GlassDrawn::Mapped(under), &[None], frame, Id::new)
                    .is_none(),
                "at {at}: {what}: no glass"
            );
        }
    }
}

/// Judgment-log 139.5 (the reviews' I1 and INFO-7): a closed window's ghost's glass keeps its
/// blur under a piece of its own, apart from the one its window's glass keeps while fx draws
/// the window mapped: a window that unmaps (its ghost) and maps again under an open effect
/// while its ghost lasts has both glasses blurred in one frame, which one id would mix (one
/// cache entry, stale mark, wait and look). Made under the same map at the same alpha, the two
/// are otherwise the same glass.
#[test]
fn a_ghosts_glass_keeps_its_blur_apart_from_its_windows_mapped_glass() {
    let scene = decoration(glass(10.0), Style::default());
    let place = UiPlace {
        window: window(1),
        origin: Point::new(20.0, 30.0),
        scale: Scale120::ONE,
    };
    let outer = place.rect(scene.outer());
    let mapped = GlassMap {
        map: zoomed(outer, 0.85, 15.0, 10.0).homography(),
        alpha: 0.6,
    };
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    frame.window(place.window, ClientCover::none());
    frame.draws(place.window, GlassDrawn::Mapped(mapped));
    let mut draw = AeroDraw::new(Some(frame));
    let pieces = scene_pieces(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    );
    let windows = glasses_of(&pieces)
        .next()
        .expect("the window's glass under the map");

    let mut resting = AeroFrame::new(OUTPUT.into(), true);
    resting.window(place.window, ClientCover::none());
    let mut draw = AeroDraw::new(Some(resting));
    let lying = scene_pieces(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    );
    let lying = glasses_of(&lying).next().expect("its glass where it lies");
    let ghost = GhostGlass::of(lying.lie(), (0, 0), Scale120::ONE).expect("the ghost's glass");
    let frame = AeroFrame::new(OUTPUT.into(), true);
    let ghosts = ghost
        .glass(
            SnapshotKey(1),
            &GlassDrawn::Mapped(mapped),
            Scale120::ONE,
            &frame,
        )
        .expect("the ghost's glass under the same map");

    assert_eq!(ghosts.area(), windows.area(), "the same shape");
    assert_eq!(ghosts.place(), windows.place(), "drawn in the same place");
    assert_eq!(ghosts.blurs().len(), 1, "one whole piece");
    assert!(
        ghosts
            .glass_ids()
            .all(|id| !windows.glass_ids().any(|w| w == id)),
        "its blur apart from the window's mapped glass's"
    );
    assert!(
        ghosts
            .glass_ids()
            .all(|id| !lying.glass_ids().any(|w| w == id)),
        "and from the window's resting glass's"
    );
}

/// Judgment-log 145 (C8-4 of the M8 review, C5-1): two ghosts of one window at once (it closed,
/// mapped again within the ghost's close, was drawn, and closed again) keep their glasses'
/// blurs apart: each ghost's glass is kept under a piece of its own (its image's key), the
/// same in every frame of it, apart from the other ghost's, the window's mapped glass's and
/// its resting glass's. Made under the same map at the same alpha, they are otherwise the same
/// glass.
#[test]
fn two_ghosts_of_one_window_keep_their_glasses_blurs_apart() {
    let scene = decoration(glass(10.0), Style::default());
    let place = UiPlace {
        window: window(1),
        origin: Point::new(20.0, 30.0),
        scale: Scale120::ONE,
    };
    let outer = place.rect(scene.outer());
    let mapped = GlassMap {
        map: zoomed(outer, 0.85, 15.0, 10.0).homography(),
        alpha: 0.6,
    };
    let made_under = |mapped: Option<GlassMap>| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        frame.window(place.window, ClientCover::none());
        if let Some(mapped) = mapped {
            frame.draws(place.window, GlassDrawn::Mapped(mapped));
        }
        let mut draw = AeroDraw::new(Some(frame));
        scene_pieces(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
            &mut UiOps::per_frame(),
            false,
        )
    };
    let windows = made_under(Some(mapped));
    let windows = glasses_of(&windows)
        .next()
        .expect("the window's mapped glass");
    let lying = made_under(None);
    let lying = glasses_of(&lying).next().expect("its glass where it lies");
    let ghost = GhostGlass::of(lying.lie(), (0, 0), Scale120::ONE).expect("the ghost's glass");
    let frame = AeroFrame::new(OUTPUT.into(), true);
    let of = |key: u64| {
        ghost
            .glass(
                SnapshotKey(key),
                &GlassDrawn::Mapped(mapped),
                Scale120::ONE,
                &frame,
            )
            .expect("a ghost's glass under the map")
    };
    let ids = |glass: &super::GlassElement| glass.glass_ids().collect::<Vec<_>>();
    let (first, second) = (of(41), of(42));
    assert_eq!(first.area(), second.area(), "the same shape");
    assert_eq!(first.place(), second.place(), "drawn in the same place");
    assert_eq!(
        ids(&first),
        ids(&of(41)),
        "the same ghost's, frame after frame"
    );
    assert!(
        ids(&first).iter().all(|id| !ids(&second).contains(id)),
        "the first ghost's apart from the second's: {:?} {:?}",
        ids(&first),
        ids(&second)
    );
    for ghost in [&first, &second] {
        assert!(
            ids(ghost)
                .iter()
                .all(|id| !ids(windows).contains(id) && !ids(lying).contains(id)),
            "a ghost's apart from the window's mapped and resting glasses'"
        );
    }
}

// ---- L2: the fills and the blends ----

#[test]
fn fills_and_blends_are_their_elements() {
    let bar = Style {
        fill: Some(Fill::Gradient(Gradient {
            shape: Some(GradientShape::Linear(90.0)),
            stops: vec![
                Stop {
                    offset: 0.0,
                    color: Color(0xFF00_00FF),
                },
                Stop {
                    offset: 1.0,
                    color: Color(0x0000_FF00),
                },
            ],
        })),
        blend: Some(Blend::Screen),
        shadows: Some(vec![Shadow {
            color: Color(0xFFFF_FF80),
            radius: 6.0,
            offset_x: 0.0,
            offset_y: 0.0,
            spread: 2.0,
            blend: Some(Blend::Add),
        }]),
        ..Style::default()
    };
    let root = Style {
        fill: Some(Fill::Image(ImageFill {
            image_key: vec![1, 2, 3],
            anchor: Some(koke_ui::Anchor::Screen),
            fit: Some(koke_ui::Fit::Tile),
            opacity: Some(0.5),
        })),
        ..Style::default()
    };
    let scene = decoration(root, bar);
    let place = place_at(window(1), 20.0, 30.0);
    let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
    let mut ids = UiElementIds::default();
    let elements = scene_elements::<RecordingRenderer>(&scene, &place, &mut draw, &mut ids);
    let kinds: Vec<String> = aero_of(&elements)
        .iter()
        .map(|a| match a {
            AeroElement::Glass(_) => "glass".to_owned(),
            AeroElement::BentGlass(_) => "bent glass".to_owned(),
            AeroElement::Fill(_) => "fill".to_owned(),
            AeroElement::Blended(b) => format!(
                "{:?}:{}",
                b.blend(),
                match b.inner() {
                    UiElement::Shape(_) | UiElement::Opaque(..) => "shape",
                    UiElement::Aero(_) => "aero",
                    UiElement::Plane(_) => "plane",
                }
            ),
        })
        .collect();
    // Front to back: the bar's gradient (screened), its glow (added), the root's image.
    assert_eq!(kinds, ["Screen:aero", "Add:shape", "fill"]);

    // A blend's commit changes with the blend: another blend damages the element.
    let scene2 = decoration(Style::default(), bar_with_blend(Blend::Multiply));
    let again = scene_elements::<RecordingRenderer>(&scene2, &place, &mut draw, &mut ids);
    let glow = |es: &[UiElement<RecordingRenderer>]| {
        es.iter()
            .find(|e| matches!(e, UiElement::Aero(a) if matches!(&**a, AeroElement::Blended(b) if matches!(b.inner(), UiElement::Shape(_)))))
            .map(|e| (e.id().clone(), e.current_commit()))
            .expect("the glow")
    };
    let (before, after) = (glow(&elements), glow(&again));
    assert_eq!(before.0, after.0, "the same element");
    assert_eq!(before.1, after.1, "the glow's own blend did not change");

    // Drawn through the damage tracker: the blends around their draws, the fills' paints.
    let frames = render(elements, &mut RecordingRenderer::new());
    let ops = &frames[0];
    let begins: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            RecordedOp::BeginBlend(b) => Some(*b),
            _ => None,
        })
        .collect();
    assert_eq!(begins, [BlendMode::Add, BlendMode::Screen]);
    assert_eq!(
        ops.iter()
            .filter(|op| matches!(op, RecordedOp::EndBlend))
            .count(),
        2
    );
    let fills: Vec<_> = ops
        .iter()
        .filter_map(|op| match op {
            RecordedOp::Fill { paint, .. } => Some(paint.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(fills.len(), 2);
    match &fills[0] {
        RecordedFill::Image {
            copy, tile, tint, ..
        } => {
            // Fixed to the screen: one copy at the output's corner, at its own size.
            assert_eq!((copy.left(), copy.top(), copy.width()), (0.0, 0.0, 4.0));
            assert!(*tile);
            assert_eq!(*tint, [0.5; 4]);
        }
        other => panic!("{other:?}"),
    }
    match &fills[1] {
        RecordedFill::Gradient(g) => {
            assert_eq!(g.stops[0], (0.0, [1.0, 0.0, 0.0, 1.0]));
            // A transparent stop keeps its hue.
            assert_eq!(g.stops[1], (1.0, [0.0, 0.0, 1.0, 0.0]));
            assert!(matches!(g.line, GradientLine::Linear { .. }));
        }
        other => panic!("{other:?}"),
    }
}

/// Where the fills' clips of `ops`, which lie in the units their maps map from, are drawn, in
/// order.
fn fill_clips(ops: &[RecordedOp]) -> Vec<(f64, f64, f64, f64)> {
    ops.iter()
        .filter_map(|op| match op {
            RecordedOp::Fill { place, .. } => place.clip.map(|c| {
                let at = |x, y| place.map.map(Point::new(x, y)).expect("in front");
                let (from, to) = (at(c.left(), c.top()), at(c.right(), c.bottom()));
                (from.x(), from.y(), to.x() - from.x(), to.y() - from.y())
            }),
            _ => None,
        })
        .collect()
}

/// m6-plan U9 with U8's `under_client: false` (J-4438): a root fill drawn around the client
/// moves into its window's bent layer with its cuts, every rectangle around the client
/// moved by the layer's whole px as the fill is (not left where the window lies on the
/// output).
#[test]
fn a_fill_around_the_client_moves_into_the_bent_layer_with_its_cuts() {
    use crate::elements::ui::{UiOps, bent_elements, scene_pieces, ui_elements};
    let mut root = glass(10.0);
    root.backdrop.as_mut().expect("a backdrop").under_client = Some(false);
    root.fill = Some(Fill::Gradient(Gradient {
        shape: None,
        stops: vec![
            Stop {
                offset: 0.0,
                color: Color(0x2050_C0FF),
            },
            Stop {
                offset: 1.0,
                color: Color(0x80A0_FFFF),
            },
        ],
    }));
    let scene = decoration(root, Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let mut draw = AeroDraw::new(None);
    let pieces = scene_pieces(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
        &mut UiOps::per_frame(),
        false,
    );
    let lying = fill_clips(
        &render(
            ui_elements::<RecordingRenderer>(&pieces, None),
            &mut RecordingRenderer::new(),
        )[0],
    );
    let by = (13, 7);
    let moved = fill_clips(
        &render(
            bent_elements::<RecordingRenderer>(&pieces, by),
            &mut RecordingRenderer::new(),
        )[0],
    );
    assert!(
        lying.len() > 1,
        "the fill is cut around the client: {lying:?}"
    );
    let expected: Vec<_> = lying
        .iter()
        .map(|&(x, y, w, h)| (x + f64::from(by.0), y + f64::from(by.1), w, h))
        .collect();
    assert_eq!(moved, expected);
}

/// An image fixed to the window or the screen lies in the output's units where the node is
/// drawn, so the node's transform moves the node over it; one fixed to the node lies in the
/// node's own units and moves with it (ADR-031 decision 38).
#[test]
fn images_fixed_to_the_window_or_the_screen_stay_under_the_nodes_transform() {
    use koke_render::ops::ImageAnchor;
    let place = place_at(window(1), 20.0, 30.0);
    for (anchor, expected) in [
        (koke_ui::Anchor::Node, ImageAnchor::Shape),
        (koke_ui::Anchor::Window, ImageAnchor::Target),
        (koke_ui::Anchor::Screen, ImageAnchor::Target),
    ] {
        let bar = Style {
            fill: Some(Fill::Image(ImageFill {
                image_key: vec![4],
                anchor: Some(anchor),
                fit: Some(koke_ui::Fit::Tile),
                opacity: None,
            })),
            offset: Some(koke_ui::Vec2 { x: 1.0, y: 0.0 }),
            rotation: Some(10.0),
            ..Style::default()
        };
        let scene = decoration(Style::default(), bar);
        let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
        let elements = scene_elements::<RecordingRenderer>(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
        );
        let frames = render(elements, &mut RecordingRenderer::new());
        let anchors: Vec<_> = frames[0]
            .iter()
            .filter_map(|op| match op {
                RecordedOp::Fill {
                    paint: RecordedFill::Image { anchor, .. },
                    place,
                    ..
                } => Some((*anchor, place.map.is_identity())),
                _ => None,
            })
            .collect();
        assert_eq!(anchors, [(expected, false)], "{anchor:?}");
    }
}

/// The image fills' copy rectangles and anchors of `ops`, in order.
fn fill_copies(ops: &[RecordedOp]) -> Vec<(koke_render::ops::ImageAnchor, (f64, f64, f64, f64))> {
    ops.iter()
        .filter_map(|op| match op {
            RecordedOp::Fill {
                paint: RecordedFill::Image { copy, anchor, .. },
                ..
            } => Some((
                *anchor,
                (copy.left(), copy.top(), copy.width(), copy.height()),
            )),
            _ => None,
        })
        .collect()
}

/// m6-plan U9 with ADR-031 decision 38 (CP-M6-3's G4-3): an image fixed to the window or the
/// screen lies in the units the shape's map maps onto, so in its window's bent layer its copy
/// moves by the layer's whole px as the shape does; one fixed to the node lies before the
/// map and stays as it is.
#[test]
fn an_image_fixed_to_the_window_or_the_screen_moves_into_the_bent_layer_with_its_copy() {
    use crate::elements::ui::{UiOps, bent_elements, scene_pieces, ui_elements};
    use koke_render::ops::ImageAnchor;
    let by = (13, 7);
    for (anchor, moves) in [
        (koke_ui::Anchor::Node, false),
        (koke_ui::Anchor::Window, true),
        (koke_ui::Anchor::Screen, true),
    ] {
        let bar = Style {
            fill: Some(Fill::Image(ImageFill {
                image_key: vec![4],
                anchor: Some(anchor),
                fit: Some(koke_ui::Fit::Tile),
                opacity: None,
            })),
            ..Style::default()
        };
        let scene = decoration(Style::default(), bar);
        let place = place_at(window(1), 20.0, 30.0);
        let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
        let pieces = scene_pieces(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
            &mut UiOps::per_frame(),
            false,
        );
        let lying = fill_copies(
            &render(
                ui_elements::<RecordingRenderer>(&pieces, None),
                &mut RecordingRenderer::new(),
            )[0],
        );
        let moved = fill_copies(
            &render(
                bent_elements::<RecordingRenderer>(&pieces, by),
                &mut RecordingRenderer::new(),
            )[0],
        );
        assert_eq!(lying.len(), 1, "{anchor:?}: one image fill: {lying:?}");
        let expected: Vec<_> = lying
            .iter()
            .map(|&(a, (x, y, w, h))| {
                let (dx, dy) = if moves {
                    (f64::from(by.0), f64::from(by.1))
                } else {
                    (0.0, 0.0)
                };
                (a, (x + dx, y + dy, w, h))
            })
            .collect();
        assert_eq!(moved, expected, "{anchor:?}");
        assert_eq!(
            lying[0].0,
            if moves {
                ImageAnchor::Target
            } else {
                ImageAnchor::Shape
            }
        );
    }
}

/// The pieces of `scene` at `place` in a frame of their own.
fn own_pieces(scene: &UiScene, place: &UiPlace) -> Vec<UiPiece<RecordingTexture>> {
    pieces_for(&mut AeroFrame::new(OUTPUT.into(), false), scene, place)
}

/// `pieces` as an effect that maps their window by `map` at `alpha` draws them.
fn under(
    pieces: &[UiPiece<RecordingTexture>],
    map: &Affine2<OutputPhysical>,
    alpha: f32,
) -> Vec<UiElement<RecordingRenderer>> {
    let under = UiUnder {
        map: &map.homography(),
        alpha,
        effects: rig_effects(),
    };
    ui_elements::<RecordingRenderer>(pieces, Some(under))
}

/// A gradient from an opaque red to a clear blue.
fn red_to_clear() -> Fill {
    Fill::Gradient(Gradient {
        shape: Some(GradientShape::Linear(90.0)),
        stops: vec![
            Stop {
                offset: 0.0,
                color: Color(0xFF00_00FF),
            },
            Stop {
                offset: 1.0,
                color: Color(0x0000_FF00),
            },
        ],
    })
}

/// J-12546: while an effect draws the window, a gradient fill is mapped after its node's own
/// map and its stops fade with the window (their straight colors kept, a clear one's hue
/// too); it is named in the effect's namespace, the same each frame, and its commit follows
/// the map and the alpha.
#[test]
fn a_gradient_under_an_effect_is_mapped_and_fades_with_its_window() {
    let bar = Style {
        fill: Some(red_to_clear()),
        offset: Some(koke_ui::Vec2 { x: 3.0, y: 0.0 }),
        ..Style::default()
    };
    let place = place_at(window(1), 20.0, 30.0);
    let pieces = own_pieces(&decoration(Style::default(), bar), &place);
    let lying = ui_elements::<RecordingRenderer>(&pieces, None);
    let map = Affine2::scaling(0.5, 0.5).then(&Affine2::translation(7.0, 9.0));
    let mapped = under(&pieces, &map, 0.5);
    let [UiElement::Aero(fill)] = &mapped[..] else {
        panic!("the bar's fill alone: {mapped:?}");
    };
    assert_ne!(fill.id(), lying[0].id(), "named apart from the plain one");
    let same = under(&pieces, &map, 0.5);
    assert_eq!(fill.id(), same[0].id());
    assert_eq!(fill.current_commit(), same[0].current_commit());
    for (what, other) in [
        ("its alpha", under(&pieces, &map, 0.25)),
        ("its map", under(&pieces, &Affine2::identity(), 0.5)),
    ] {
        assert_eq!(fill.id(), other[0].id());
        assert_ne!(fill.current_commit(), other[0].current_commit(), "{what}");
    }

    let frames = render(mapped, &mut RecordingRenderer::new());
    let fills: Vec<_> = (frames[0].iter())
        .filter_map(|op| match op {
            RecordedOp::Fill { paint, place, .. } => Some((paint, place)),
            _ => None,
        })
        .collect();
    let [(RecordedFill::Gradient(gradient), at)] = fills[..] else {
        panic!("one gradient: {fills:?}");
    };
    let own = Affine2::translation(3.0, 0.0);
    assert_eq!(at.map, own.then(&map).homography());
    assert_eq!(
        gradient.stops,
        [(0.0, [1.0, 0.0, 0.0, 0.5]), (1.0, [0.0, 0.0, 1.0, 0.0])]
    );
}

/// J-12546: what a decoration cuts around its client (a gradient, a solid fill, the glass's
/// tint) is still cut around it under an effect: the cuts' edges that meet lie on whole px of
/// the output while the map scales and moves (no pixel is covered in part by two of them),
/// and those on the box's own edge lie past it (the box covers its edge once). A map that
/// turns the window keeps the cuts where they are in it.
#[test]
fn what_is_cut_around_the_client_keeps_its_cuts_under_an_effect() {
    let around = |fill| {
        let mut root = glass(0.0);
        root.backdrop.as_mut().expect("a backdrop").under_client = Some(false);
        root.fill = fill;
        root
    };
    let place = place_at(window(1), 20.0, 30.0);
    let clips = |elements| -> Vec<koke_geom::Rect<f64, OutputPhysical>> {
        render(elements, &mut RecordingRenderer::new())[0]
            .iter()
            .filter_map(|op| match op {
                RecordedOp::Fill { place, .. } | RecordedOp::Sdf { place, .. } => {
                    Some(place.clip.expect("cut around the client"))
                }
                _ => None,
            })
            .collect()
    };
    for (what, fill, kinds) in [
        ("the tint", None, 1),
        ("a gradient and the tint", Some(red_to_clear()), 2),
        (
            "a solid fill and the tint",
            Some(Fill::Solid(Color(0x2050_C080))),
            2,
        ),
    ] {
        let scene = decoration(around(fill), Style::default());
        let (whole, client) = (place.rect(scene.outer()), place.rect(scene.client()));
        let pieces = own_pieces(&scene, &place);
        let lying = clips(ui_elements::<RecordingRenderer>(&pieces, None));
        assert_eq!(lying.len(), 4 * kinds, "{what}: four sides: {lying:?}");

        let map = zoomed(whole, 0.85, 0.3, 0.7);
        // The whole px inside the mapped client: its edges' pixels, which it covers in part,
        // are the pieces' too.
        let hole = {
            let at = |x: f64, y: f64| map.map(Point::new(x, y));
            let (from, to) = (
                at(client.left(), client.top()),
                at(client.right(), client.bottom()),
            );
            let (x, y) = (from.x().ceil() as i32, from.y().ceil() as i32);
            let (right, bottom) = (to.x().floor() as i32, to.y().floor() as i32);
            rect(x, y, right - x, bottom - y)
        };
        // The window's pixels each clip shows, on the output: whole ones but at its box's edge.
        let shown: Vec<Rectangle<i32, Physical>> = clips(under(&pieces, &map, 1.0))
            .iter()
            .map(|clip| {
                let edge = |x: f64, y: f64| map.map(Point::new(x, y));
                let (from, to) = (
                    edge(clip.left(), clip.top()),
                    edge(clip.right(), clip.bottom()),
                );
                let on_px = |v: f64, past_the_box: bool| {
                    let near = (v - v.round()).abs() < 1e-6;
                    assert!(near || past_the_box, "{what}: an edge at {v} of {clip:?}");
                    v.round() as i32
                };
                let (x, y) = (
                    on_px(from.x(), clip.left() < whole.left() - 1.0),
                    on_px(from.y(), clip.top() < whole.top() - 1.0),
                );
                let (right, bottom) = (
                    on_px(to.x(), clip.right() > whole.right() + 1.0),
                    on_px(to.y(), clip.bottom() > whole.bottom() + 1.0),
                );
                rect(x, y, right - x, bottom - y)
            })
            .collect();
        assert_eq!(shown.len(), 4 * kinds, "{what}: {shown:?}");
        for sides in shown.chunks(4) {
            for (i, a) in sides.iter().enumerate() {
                assert!(!a.overlaps(hole), "{what}: {a:?} in the hole {hole:?}");
                let twice = sides[i + 1..].iter().find(|b| a.overlaps(**b));
                assert!(twice.is_none(), "{what}: {a:?} and {twice:?}");
            }
            let (left, top) = (hole.loc.x, hole.loc.y);
            let (right, bottom) = (left + hole.size.w, top + hole.size.h);
            for (x, y) in [
                (left - 1, top + 9),
                (right, top + 9),
                (left + 9, top - 1),
                (left + 9, bottom),
            ] {
                let beside = sides.iter().any(|s| s.overlaps(rect(x, y, 1, 1)));
                assert!(
                    beside,
                    "{what}: ({x}, {y}) beside the hole {hole:?}: {sides:?}"
                );
            }
        }

        let turned = Affine2::rotation(0.4).about(Point::new(100.0, 90.0));
        let drawn = render(under(&pieces, &turned, 1.0), &mut RecordingRenderer::new());
        let cuts: Vec<_> = (drawn[0].iter())
            .filter_map(|op| match op {
                RecordedOp::BeginPieces(cuts) => Some(cuts),
                _ => None,
            })
            .collect();
        assert!(cuts.len() >= kinds, "{what}: {cuts:?}");
        for cut in cuts.into_iter().flatten() {
            let [from, .., to] = cut.part;
            let part = koke_geom::Rect::from_edges(from.x(), from.y(), to.x(), to.y());
            let part = part.expect("a part of the box");
            let within = client.grown(-1.0).expect("the client's inside");
            assert!(
                part.intersection(&within).is_none_or(|r| r.is_empty()),
                "{what}: {part:?} is around the client {client:?}"
            );
        }
    }
}

/// What is cut around the client reaches under all of its edges wherever the client lies in the
/// box, below its middle too (a window shorter than its title bar), and however far between two
/// pixels an effect moves it: every pixel of the box that the client does not cover whole is
/// filled once, and none that it does.
#[test]
fn what_is_cut_around_the_client_reaches_under_its_edges_wherever_it_lies() {
    for (what, fill) in [
        ("a gradient", red_to_clear()),
        ("a solid fill", Fill::Solid(Color(0x2050_C080))),
    ] {
        let mut root = glass(0.0);
        let backdrop = root.backdrop.as_mut().expect("a backdrop");
        (backdrop.under_client, backdrop.tint) = (Some(false), Color(0));
        root.fill = Some(fill);
        let scene = decoration_sized(root, Style::default(), 80, 10);
        let place = place_at(window(1), 20.0, 30.0);
        let (whole, client) = (place.rect(scene.outer()), place.rect(scene.client()));
        let middle = (whole.top() + whole.bottom()) / 2.0;
        assert!(client.top() > middle, "{client:?} below {middle}");
        let pieces = own_pieces(&scene, &place);
        for (k, dx, dy) in [
            (1.0, 0.0, 0.0),
            (1.0, 0.0, 0.75),
            (1.0, 0.3, -0.25),
            (0.85, 0.3, 0.7),
            (1.3, -0.6, 0.1),
        ] {
            let map = zoomed(whole, k, dx, dy);
            let there = |r: &koke_geom::Rect<f64, OutputPhysical>| {
                map.homography().project(*r).expect("a plane").bounds()
            };
            let (seen, covered) = (there(&whole), there(&client));
            let frames = render(under(&pieces, &map, 1.0), &mut RecordingRenderer::new());
            let clips: Vec<_> = (frames[0].iter())
                .filter_map(|op| match op {
                    RecordedOp::Fill { place, .. } | RecordedOp::Sdf { place, .. } => {
                        place.clip.as_ref().map(there)
                    }
                    _ => None,
                })
                .collect();
            assert!(!clips.is_empty(), "{what}: cut around the client");
            let holds = |r: &koke_geom::Rect<f64, OutputPhysical>, x: i32, y: i32| {
                let (x, y) = (f64::from(x), f64::from(y));
                let near = 1e-6;
                (r.left() <= x + near && x + 1.0 <= r.right() + near)
                    && (r.top() <= y + near && y + 1.0 <= r.bottom() + near)
            };
            // The box covers its own edge's pixels in part.
            let (from, to) = (
                (seen.left().ceil() as i32, seen.top().ceil() as i32),
                (seen.right().floor() as i32, seen.bottom().floor() as i32),
            );
            for (x, y) in (from.1..to.1).flat_map(|y| (from.0..to.0).map(move |x| (x, y))) {
                let filled = clips.iter().filter(|clip| holds(clip, x, y)).count();
                let want = usize::from(!holds(&covered, x, y));
                assert_eq!(
                    filled, want,
                    "{what} at {k}, moved by ({dx}, {dy}): ({x}, {y}), the client at {covered:?}: \
                     {clips:?}"
                );
            }
        }
    }
}

/// A glass that leaves its window's client out (`under_client: false`) leaves it out of the turned
/// window too, its blur and its tint, and out of the turned window's ghost: a window may stay
/// turned. Only while the window is scaled or moved is it drawn whole (judgment-log 136).
#[test]
fn a_turned_windows_glass_keeps_around_the_client_it_leaves_out() {
    let mut root = glass(6.0);
    root.backdrop.as_mut().expect("a backdrop").under_client = Some(false);
    let scene = decoration(root, Style::default());
    let place = place_at(window(1), 100.0, 90.0);
    let (whole, client) = (place.rect(scene.outer()), place.rect(scene.client()));
    let made = |frame: &mut AeroFrame, drawn: GlassDrawn| {
        frame.window(place.window, ClientCover::none());
        frame.draws(place.window, drawn);
        let mut draw = AeroDraw::new(Some(frame.clone()));
        scene_pieces(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
            &mut UiOps::per_frame(),
            false,
        )
    };
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    let resting = made(&mut frame, GlassDrawn::Lying);
    let ghost = {
        let resting = glasses_of(&resting).next().expect("its glass at rest");
        GhostGlass::of(resting.lie(), (0, 0), Scale120::ONE).expect("it fits")
    };
    // What each draw of an effect that maps the window by `map` is cut to, where the window
    // rests: `None`, not at all.
    let drawn = |map: Affine2<OutputPhysical>| {
        let mapped = GlassMap {
            map: map.homography(),
            alpha: 1.0,
        };
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = made(&mut frame, GlassDrawn::Mapped(mapped));
        let ghosts = ghost.glass(
            SnapshotKey(1),
            &GlassDrawn::Mapped(mapped),
            Scale120::ONE,
            &frame,
        );
        let ghosts = [UiPiece::Glass(Box::new(ghosts.expect("the ghost's glass")))];
        let cut = |pieces| {
            let mut cuts = Vec::new();
            let mut within = None;
            let elements = drawn_elements(pieces, Some(mapped));
            for op in &render(elements, &mut RecordingRenderer::new())[0] {
                match op {
                    RecordedOp::BeginPieces(pieces) => within = Some(pieces.clone()),
                    RecordedOp::EndPieces => within = None,
                    RecordedOp::DrawGlass { .. } => cuts.push(("glass", within.clone())),
                    RecordedOp::Sdf { .. } => cuts.push(("tint", within.clone())),
                    _ => {}
                }
            }
            cuts
        };
        (cut(&pieces), cut(&ghosts))
    };
    let middle = |r: &koke_geom::Rect<f64, OutputPhysical>| {
        Point::new((r.left() + r.right()) / 2.0, (r.top() + r.bottom()) / 2.0)
    };
    let (turned, ghosts) = drawn(Affine2::rotation(0.3).about(middle(&whole)));
    assert!(turned.iter().any(|(what, _)| *what == "tint"), "{turned:?}");
    assert!(
        turned.iter().any(|(what, _)| *what == "glass"),
        "{turned:?}"
    );
    assert_eq!(ghosts.len(), 1, "{ghosts:?}");
    let bar = Point::new(middle(&whole).x(), (whole.top() + client.top()) / 2.0);
    for kind in ["tint", "glass"] {
        let of = |cuts: &[(&str, Option<Vec<Piece>>)]| -> Vec<Piece> {
            let cuts = cuts.iter().filter(|(what, _)| *what == kind);
            cuts.flat_map(|(_, pieces)| pieces.clone().expect("cut around the client"))
                .collect()
        };
        for (whose, pieces) in [("window", of(&turned)), ("ghost", of(&ghosts))] {
            if whose == "ghost" && kind == "tint" {
                continue;
            }
            let holds = |p: Point<f64, OutputPhysical>| {
                let held = pieces.iter().filter(|piece| {
                    let [from, .., to] = piece.part;
                    (from.x()..to.x()).contains(&p.x()) && (from.y()..to.y()).contains(&p.y())
                });
                held.count()
            };
            assert_eq!(holds(bar), 1, "the {whose}'s {kind} on the bar: {pieces:?}");
            assert_eq!(
                holds(middle(&client)),
                0,
                "the {whose}'s {kind}: {pieces:?}"
            );
            // Half a px of the output under the client.
            let under = |by: f64| holds(Point::new(middle(&client).x(), client.top() + by));
            assert_eq!([0.49, 0.51].map(under), [1, 0], "the {whose}'s {kind}");
        }
    }

    let (zoomed, ghosts) = drawn(zoomed(whole, 0.85, 3.0, 2.0));
    for cuts in [zoomed, ghosts] {
        assert!(!cuts.is_empty() && cuts.iter().all(|(_, pieces)| pieces.is_none()));
    }
}

/// J-12546: under an effect an image fixed to the node or the window goes with the window
/// (its copy where the map has it, or in the node's units while the window is turned), one
/// fixed to the screen stays where the screen has it; each fades with the window.
#[test]
fn images_under_an_effect_go_with_the_window_or_stay_on_the_screen() {
    use koke_render::ops::ImageAnchor;
    let place = place_at(window(1), 20.0, 30.0);
    let grown = Affine2::scaling(2.0, 2.0).then(&Affine2::translation(-30.0, -50.0));
    let turned = Affine2::rotation(0.3).about(Point::new(100.0, 90.0));
    let upside_down = Affine2::rotation(std::f64::consts::PI).about(Point::new(100.0, 90.0));
    for (anchor, lies_in, grown_in) in [
        (
            koke_ui::Anchor::Node,
            ImageAnchor::Shape,
            ImageAnchor::Shape,
        ),
        (
            koke_ui::Anchor::Window,
            ImageAnchor::Target,
            ImageAnchor::Target,
        ),
        (
            koke_ui::Anchor::Screen,
            ImageAnchor::Target,
            ImageAnchor::Target,
        ),
    ] {
        let bar = Style {
            fill: Some(Fill::Image(ImageFill {
                image_key: vec![4],
                anchor: Some(anchor),
                fit: Some(koke_ui::Fit::Stretch),
                opacity: None,
            })),
            offset: Some(koke_ui::Vec2 { x: 3.0, y: 0.0 }),
            ..Style::default()
        };
        let pieces = {
            let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
            let scene = decoration(Style::default(), bar);
            let mut ids = UiElementIds::default();
            scene_pieces(
                &scene,
                &place,
                &mut draw,
                &mut ids,
                &mut UiOps::per_frame(),
                false,
            )
        };
        let copies = |elements| {
            let ops = render(elements, &mut RecordingRenderer::new());
            let tints: Vec<[f32; 4]> = (ops[0].iter())
                .filter_map(|op| match op {
                    RecordedOp::Fill {
                        paint: RecordedFill::Image { tint, .. },
                        ..
                    } => Some(*tint),
                    _ => None,
                })
                .collect();
            (fill_copies(&ops[0]), tints)
        };
        let (lying, tints) = copies(ui_elements::<RecordingRenderer>(&pieces, None));
        let [(at_rest, (x, y, w, h))] = lying[..] else {
            panic!("{anchor:?}: one image fill: {lying:?}");
        };
        assert_eq!(
            (at_rest, &tints[..]),
            (lies_in, &[[1.0; 4]][..]),
            "{anchor:?}"
        );

        let goes = matches!(anchor, koke_ui::Anchor::Window);
        let expected = if goes {
            (2.0 * x - 30.0, 2.0 * y - 50.0, 2.0 * w, 2.0 * h)
        } else {
            (x, y, w, h)
        };
        let (copy, tints) = copies(under(&pieces, &grown, 0.5));
        assert_eq!(copy, [(grown_in, expected)], "{anchor:?}: grown");
        assert_eq!(tints, [[0.5; 4]], "{anchor:?}: faded");

        // The node lies 3 px right of its own units.
        let expected = if goes {
            (ImageAnchor::Shape, (x - 3.0, y, w, h))
        } else {
            (lies_in, (x, y, w, h))
        };
        for (what, map) in [("turned", &turned), ("half a turn", &upside_down)] {
            let (copy, _) = copies(under(&pieces, map, 1.0));
            assert_eq!(copy, [expected], "{anchor:?}: {what}");
        }
    }
}

/// A blend's commit follows the blend: the same element mixed otherwise is damaged.
#[test]
fn a_blend_change_changes_the_commit() {
    let place = place_at(window(1), 20.0, 30.0);
    let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
    let mut ids = UiElementIds::default();
    let commit = |blend, draw: &mut AeroDraw, ids: &mut UiElementIds| {
        let mut bar = bar_with_blend(Blend::Normal);
        bar.shadows = None;
        bar.fill = Some(Fill::Solid(Color(0x8080_80FF)));
        bar.blend = Some(blend);
        let scene = decoration(Style::default(), bar);
        let es = scene_elements::<RecordingRenderer>(&scene, &place, draw, ids);
        let e = es.first().expect("the bar's fill");
        (e.id().clone(), e.current_commit())
    };
    let add = commit(Blend::Add, &mut draw, &mut ids);
    let screen = commit(Blend::Screen, &mut draw, &mut ids);
    let normal = commit(Blend::Normal, &mut draw, &mut ids);
    assert_eq!(add.0, screen.0);
    assert_ne!(add.1, screen.1);
    assert_eq!(add.0, normal.0);
    assert_ne!(add.1, normal.1);
}

/// Judgment-log 146.4 (CC-01, CC-02): the commit `scene_elements` gives a node's fill follows
/// what it draws, counted over the scene's elements: the same scene again changes none, one
/// component of one stop's color or the image's opacity changes the fill's alone, with its id
/// and geometry kept. The node keeps that one id whether its fill is solid (a shape), a
/// gradient or an image (so their commits start with different tags: `aero::fill`).
#[test]
fn a_fills_commit_follows_what_it_draws_and_its_id_stays_through_its_kinds() {
    type Seen = Vec<(Id, Rectangle<i32, Physical>, CommitCounter)>;
    let place = place_at(window(1), 20.0, 30.0);
    let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
    let mut ids = UiElementIds::default();
    let mut seen = |fill: Fill| -> Seen {
        let bar = Style {
            fill: Some(fill),
            ..Style::default()
        };
        let scene = decoration(Style::default(), bar);
        scene_elements::<RecordingRenderer>(&scene, &place, &mut draw, &mut ids)
            .iter()
            .map(|e| {
                let geometry = e.geometry(Scale::from(1.0));
                (e.id().clone(), geometry, e.current_commit())
            })
            .collect()
    };
    let changed = |a: &Seen, b: &Seen| -> usize {
        assert_eq!(a.len(), b.len(), "the same elements");
        a.iter()
            .zip(b)
            .filter(
                |((id_a, geometry_a, commit_a), (id_b, geometry_b, commit_b))| {
                    assert_eq!((id_a, geometry_a), (id_b, geometry_b), "kept");
                    commit_a != commit_b
                },
            )
            .count()
    };
    let gradient = |red: u32| {
        Fill::Gradient(Gradient {
            shape: Some(GradientShape::Linear(90.0)),
            stops: vec![
                Stop {
                    offset: 0.0,
                    color: Color((red << 24) | 0xFF),
                },
                Stop {
                    offset: 1.0,
                    color: Color(0x0000_FFFF),
                },
            ],
        })
    };
    let image = |opacity: f32| {
        Fill::Image(ImageFill {
            image_key: vec![1, 2, 3],
            anchor: Some(koke_ui::Anchor::Window),
            fit: Some(koke_ui::Fit::Tile),
            opacity: Some(opacity),
        })
    };

    let first = seen(gradient(0xFF));
    assert_eq!(first.len(), 1, "the bar's fill: {first:?}");
    assert_eq!(changed(&first, &seen(gradient(0xFF))), 0, "the same scene");
    assert_eq!(changed(&first, &seen(gradient(0xFE))), 1, "one stop's red");
    let images = seen(image(0.5));
    assert_eq!(changed(&images, &seen(image(0.5))), 0, "the same image");
    assert_eq!(changed(&images, &seen(image(0.25))), 1, "its opacity");

    let solid = seen(Fill::Solid(Color(0x8080_80FF)));
    let kinds: Vec<&Id> = [&solid, &first, &images].map(|s| &s[0].0).to_vec();
    assert_eq!(kinds, [&first[0].0; 3], "one id through its kinds");
}

/// A node's blend does not reach its backdrop (koke-ui gives a backdrop item the normal
/// blend), so its glass stays a framebuffer effect that Smithay asks to capture and that
/// draws its blur ([`super::BlendedElement`] does not pass an effect through).
#[test]
fn a_blended_nodes_glass_still_blurs() {
    let root = Style {
        blend: Some(Blend::Screen),
        ..glass(8.0)
    };
    let scene = decoration(root, Style::default());
    let place = place_at(window(1), 20.0, 30.0);
    let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    assert!(
        elements.iter().any(|e| e.is_framebuffer_effect()),
        "{elements:?}"
    );
    let frames = render(elements, &mut RecordingRenderer::new());
    let ops = &frames[0];
    assert!(!glasses_in(ops).is_empty(), "the glass blurs: {ops:?}");
    assert!(
        ops.iter()
            .any(|op| matches!(op, RecordedOp::DrawGlass { .. })),
        "the blur is drawn: {ops:?}"
    );
}

fn bar_with_blend(blend: Blend) -> Style {
    Style {
        blend: Some(blend),
        shadows: Some(vec![Shadow {
            color: Color(0xFFFF_FF80),
            radius: 6.0,
            offset_x: 0.0,
            offset_y: 0.0,
            spread: 2.0,
            blend: Some(Blend::Add),
        }]),
        ..Style::default()
    }
}

#[test]
fn an_item_of_aero_is_told_apart() {
    let scene = decoration(glass(4.0), Style::default());
    let item: &Item = &scene.items()[0];
    assert!(matches!(item.paint, Paint::Backdrop(_)));
    assert!(super::draws(item, &super::ClientLeftOut::of(&scene)));
}

// ---- L2: through Smithay's damage tracker ----

/// An element of the tests' outputs: a decoration's, or a solid (a client, a background).
enum Scene {
    Ui(UiElement<RecordingRenderer>),
    Solid(SolidColorRenderElement),
}

impl Element for Scene {
    fn id(&self) -> &Id {
        match self {
            Self::Ui(e) => e.id(),
            Self::Solid(e) => e.id(),
        }
    }

    fn current_commit(&self) -> CommitCounter {
        match self {
            Self::Ui(e) => e.current_commit(),
            Self::Solid(e) => e.current_commit(),
        }
    }

    fn src(&self) -> Rectangle<f64, smithay::utils::Buffer> {
        match self {
            Self::Ui(e) => e.src(),
            Self::Solid(e) => e.src(),
        }
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        match self {
            Self::Ui(e) => e.geometry(scale),
            Self::Solid(e) => e.geometry(scale),
        }
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> smithay::backend::renderer::utils::DamageSet<i32, Physical> {
        match self {
            Self::Ui(e) => e.damage_since(scale, commit),
            Self::Solid(e) => e.damage_since(scale, commit),
        }
    }

    fn opaque_regions(
        &self,
        scale: Scale<f64>,
    ) -> smithay::backend::renderer::utils::OpaqueRegions<i32, Physical> {
        match self {
            Self::Ui(e) => e.opaque_regions(scale),
            Self::Solid(e) => e.opaque_regions(scale),
        }
    }

    fn alpha(&self) -> f32 {
        match self {
            Self::Ui(e) => e.alpha(),
            Self::Solid(e) => e.alpha(),
        }
    }

    fn is_framebuffer_effect(&self) -> bool {
        match self {
            Self::Ui(e) => e.is_framebuffer_effect(),
            Self::Solid(e) => e.is_framebuffer_effect(),
        }
    }
}

impl RenderElement<RecordingRenderer> for Scene {
    fn capture_framebuffer(
        &self,
        frame: &mut crate::testkit::recording::RecordingFrame<'_>,
        src: Rectangle<f64, smithay::utils::Buffer>,
        dst: Rectangle<i32, Physical>,
        cache: &smithay::utils::user_data::UserDataMap,
    ) -> Result<(), crate::testkit::recording::RecordingError> {
        match self {
            Self::Ui(e) => e.capture_framebuffer(frame, src, dst, cache),
            Self::Solid(_) => Ok(()),
        }
    }

    fn draw(
        &self,
        frame: &mut crate::testkit::recording::RecordingFrame<'_>,
        src: Rectangle<f64, smithay::utils::Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&smithay::utils::user_data::UserDataMap>,
    ) -> Result<(), crate::testkit::recording::RecordingError> {
        match self {
            Self::Ui(e) => e.draw(frame, src, dst, damage, opaque_regions, cache),
            Self::Solid(e) => RenderElement::<RecordingRenderer>::draw(
                e,
                frame,
                src,
                dst,
                damage,
                opaque_regions,
                cache,
            ),
        }
    }
}

/// A solid of a kept id.
struct Part {
    id: Id,
    at: Rectangle<i32, Physical>,
    color: Color32F,
    commit: CommitCounter,
}

impl Part {
    fn new(at: Rectangle<i32, Physical>, color: Color32F) -> Self {
        Self {
            id: Id::new(),
            at,
            color,
            commit: CommitCounter::default(),
        }
    }

    fn element(&self) -> SolidColorRenderElement {
        SolidColorRenderElement::new(
            self.id.clone(),
            self.at,
            self.commit,
            self.color,
            Kind::Unspecified,
        )
    }
}

/// Renders `elements` (front to back) as one frame with a fresh tracker (all of the output);
/// the operations of each frame.
fn render(
    elements: Vec<UiElement<RecordingRenderer>>,
    renderer: &mut RecordingRenderer,
) -> Vec<Vec<RecordedOp>> {
    let mut fb = RecordingFramebuffer::new(OUTPUT.into());
    let mut tracker = OutputDamageTracker::new(OUTPUT, 1.0, Transform::Normal);
    let scene: Vec<Scene> = elements.into_iter().map(Scene::Ui).collect();
    tracker
        .render_output(renderer, &mut fb, 0, &scene, CLEAR)
        .expect("a frame");
    renderer.take_frames().into_iter().map(|f| f.ops).collect()
}

/// Windows of a glass over a background and a moving solid, through one damage tracker:
/// frames after the first at age 1.
struct Rig {
    renderer: RecordingRenderer,
    fb: RecordingFramebuffer,
    tracker: OutputDamageTracker,
    ids: UiElementIds,
    age: usize,
    background: Part,
    /// Below the windows.
    below: Part,
    /// Above the glasses, over part of what they read (another window's opaque content).
    occluder: Option<Part>,
    windows: Vec<(UiScene, UiPlace, Part)>,
    blurs: bool,
    /// The backdrops table its frames are told when a test pins one (a frame drawn with a
    /// table it was not made for); else the renderer's, as the output's scene tells it.
    told: Option<BackdropTable>,
    /// The invalidations of the output's render state but a new plane path's (a render
    /// error's among them: J-5335): each moves both the render epoch and the blur epoch its
    /// frames' table carries.
    epoch: u64,
    /// The new paths of the output's planes: each moves the render epoch alone (J-10098).
    plane_paths: u64,
    /// The blur area of its frames when a test sets one (else twice the output's pixels).
    area: Option<u64>,
    /// Its clock, for the output's kept blurs ([`Rig::frame_kept`]).
    now: koke_time::MonoTime,
    /// The windows fx draws mapped (their decorations under its map, their glasses made
    /// mapped: judgment-log 136); the others lie where they are.
    maps: HashMap<WindowId, GlassMap>,
}

/// The output namespace of the rig's effect elements.
fn rig_effects() -> EffectNamespace {
    EffectNamespace::of(RIG_OUTPUT)
}

/// The cover a window's frame is told: its client's opaque region where it lies, none while fx
/// draws it mapped (`SceneWindow::surely_covered`).
fn rig_cover(client: &Part, mapped: Option<GlassMap>) -> ClientCover {
    match mapped {
        Some(_) => ClientCover::none(),
        None => ClientCover::of_elements([&client.element()], Scale::from(1.0)),
    }
}

/// The elements of `pieces` where they lie, or under fx's `mapped` map as the scene draws a
/// window fx maps (`elements::scene`'s `effect_window_elements`).
fn drawn_elements(
    pieces: &[UiPiece<RecordingTexture>],
    mapped: Option<GlassMap>,
) -> Vec<UiElement<RecordingRenderer>> {
    match mapped {
        None => ui_elements::<RecordingRenderer>(pieces, None),
        Some(m) => ui_elements::<RecordingRenderer>(
            pieces,
            Some(UiUnder {
                map: &m.map,
                alpha: m.alpha,
                effects: rig_effects(),
            }),
        ),
    }
}

/// The pieces of `scene` at `place` made for `draw`'s frame and admitted as its only window
/// (as `scene_elements` makes them), then drawn where they lie or under `mapped`.
fn window_elements(
    scene: &UiScene,
    place: &UiPlace,
    draw: &mut AeroDraw,
    ids: &mut UiElementIds,
    mapped: Option<GlassMap>,
) -> Vec<UiElement<RecordingRenderer>> {
    let mut pieces = scene_pieces(scene, place, draw, ids, &mut UiOps::per_frame(), false);
    if let Some(frame) = draw.frame.as_mut() {
        super::admit_frame(
            frame,
            &mut [super::FrameWindow {
                holder: place.window.into(),
                drawn: true,
                pieces: &mut pieces,
            }],
        );
    }
    drawn_elements(&pieces, mapped)
}

impl Rig {
    fn new(windows: Vec<(UiScene, UiPlace)>) -> Self {
        let windows = windows
            .into_iter()
            .map(|(scene, place)| {
                let client = Part::new(
                    client_box(&scene, &place),
                    Color32F::new(0.2, 0.3, 0.4, 1.0),
                );
                (scene, place, client)
            })
            .collect();
        Self {
            renderer: RecordingRenderer::new(),
            fb: RecordingFramebuffer::new(OUTPUT.into()),
            tracker: OutputDamageTracker::new(OUTPUT, 1.0, Transform::Normal),
            ids: UiElementIds::default(),
            age: 0,
            background: Part::new(
                rect(0, 0, OUTPUT.0, OUTPUT.1),
                Color32F::new(0.5, 0.5, 0.5, 1.0),
            ),
            below: Part::new(rect(330, 250, 20, 20), Color32F::new(1.0, 0.0, 0.0, 1.0)),
            occluder: None,
            windows,
            blurs: true,
            told: None,
            epoch: 0,
            plane_paths: 0,
            area: None,
            now: koke_time::MonoTime::ORIGIN,
            maps: HashMap::new(),
        }
    }

    /// One frame; its operations.
    fn frame(&mut self) -> Vec<RecordedOp> {
        // As the output's scene tells its frame (`State::glass_frame`).
        let table = self.told.unwrap_or_else(|| self.table());
        let mut frame = AeroFrame::new(OUTPUT.into(), self.blurs).drawn_with(table);
        if let Some(area) = self.area {
            frame = frame.with_blur_area(area);
        }
        // Back to front for the frame (the lower windows first), then front to back.
        let mut per_window = Vec::new();
        for (scene, place, client) in &self.windows {
            let mapped = self.maps.get(&place.window).copied();
            frame.window(place.window, rig_cover(client, mapped));
            if let Some(m) = mapped {
                frame.draws(place.window, GlassDrawn::Mapped(m));
            }
            let mut draw = AeroDraw::new(Some(frame));
            let mut elements: Vec<Scene> = vec![Scene::Solid(client.element())];
            elements.extend(
                window_elements(scene, place, &mut draw, &mut self.ids, mapped)
                    .into_iter()
                    .map(Scene::Ui),
            );
            frame = draw.frame.take().expect("the frame");
            per_window.push(elements);
        }
        let mut elements: Vec<Scene> = Vec::new();
        if let Some(o) = &self.occluder {
            elements.push(Scene::Solid(o.element()));
        }
        for w in per_window.into_iter().rev() {
            elements.extend(w);
        }
        elements.push(Scene::Solid(self.below.element()));
        elements.push(Scene::Solid(self.background.element()));
        self.tracker
            .render_output(&mut self.renderer, &mut self.fb, self.age, &elements, CLEAR)
            .expect("a frame");
        self.age = 1;
        // Smithay starts no frame without damage.
        self.renderer
            .take_frames()
            .pop()
            .map(|f| f.ops)
            .unwrap_or_default()
    }

    fn move_below(&mut self, to: Rectangle<i32, Physical>) {
        self.below.at = to;
        self.below.commit.increment();
    }

    /// The backdrops table of the output's scene at its render and blur epochs, as its render
    /// state tells its frames (`OutputGlasses::backdrop_table`).
    fn table(&self) -> BackdropTable {
        BackdropTable::new(self.renderer.backdrop_table())
            .at_epochs(self.epoch + self.plane_paths, self.epoch)
    }

    /// Moves window `at` (of the rig's, from the back) to (`x`, `y`), its client with it.
    fn move_window(&mut self, at: usize, x: f64, y: f64) {
        let (scene, place, client) = &mut self.windows[at];
        *place = place_at(place.window, x, y);
        client.at = client_box(scene, place);
        client.commit.increment();
    }

    /// One frame as the app makes it with the output's kept blurs (judgment-log 134): the
    /// frame told `kept`'s view at the rig's clock, the windows' pieces made, then their
    /// glasses admitted in one pass from the frontmost window (the last: `admit_frame`), what
    /// the frame made told back, and after it the renderer's stale glasses
    /// ([`KeptGlasses::frame_done`]). Its operations (none: Smithay started no frame), and
    /// whether the output is asked to draw again. The clock moves on a frame of 144 Hz.
    fn frame_kept(&mut self, kept: &mut KeptGlasses) -> (Vec<RecordedOp>, bool) {
        let mut frame = AeroFrame::new(OUTPUT.into(), self.blurs)
            .drawn_with(self.table())
            .with_kept(kept.view(RIG_OUTPUT, self.now));
        if let Some(area) = self.area {
            frame = frame.with_blur_area(area);
        }
        let mut made: Vec<Vec<UiPiece<RecordingTexture>>> = Vec::new();
        for (scene, place, client) in &self.windows {
            let mapped = self.maps.get(&place.window).copied();
            frame.window(place.window, rig_cover(client, mapped));
            if let Some(m) = mapped {
                frame.draws(place.window, GlassDrawn::Mapped(m));
            }
            let mut draw = AeroDraw::new(Some(frame));
            made.push(scene_pieces(
                scene,
                place,
                &mut draw,
                &mut self.ids,
                &mut UiOps::per_frame(),
                false,
            ));
            frame = draw.frame.take().expect("the frame");
        }
        let mut windows: Vec<super::FrameWindow<'_, RecordingTexture>> = self
            .windows
            .iter()
            .zip(made.iter_mut())
            .rev()
            .map(|((_, place, _), pieces)| super::FrameWindow {
                holder: place.window.into(),
                drawn: true,
                pieces,
            })
            .collect();
        super::admit_frame(&mut frame, &mut windows);
        drop(windows);
        kept.made(RIG_OUTPUT, frame.kept_report());
        let mut elements: Vec<Scene> = Vec::new();
        if let Some(o) = &self.occluder {
            elements.push(Scene::Solid(o.element()));
        }
        for ((_, place, client), pieces) in self.windows.iter().zip(&made).rev() {
            elements.push(Scene::Solid(client.element()));
            elements.extend(
                drawn_elements(pieces, self.maps.get(&place.window).copied())
                    .into_iter()
                    .map(Scene::Ui),
            );
        }
        elements.push(Scene::Solid(self.below.element()));
        elements.push(Scene::Solid(self.background.element()));
        self.tracker
            .render_output(&mut self.renderer, &mut self.fb, self.age, &elements, CLEAR)
            .expect("a frame");
        self.age = 1;
        let ops = self
            .renderer
            .take_frames()
            .pop()
            .map(|f| f.ops)
            .unwrap_or_default();
        let redraw = kept.frame_done(RIG_OUTPUT, self.renderer.stale_glasses(), self.now);
        self.now = self
            .now
            .checked_add(std::time::Duration::from_micros(6_944))
            .expect("a time");
        (ops, redraw)
    }
}

/// The output of [`Rig::frame_kept`]'s kept blurs.
const RIG_OUTPUT: crate::input::OutputId = crate::input::OutputId(1);

fn glasses_in(ops: &[RecordedOp]) -> Vec<u64> {
    ops.iter()
        .filter_map(|op| match op {
            RecordedOp::Glass { glass, .. } => Some(glass.id),
            _ => None,
        })
        .collect()
}

fn solid_damage(ops: &[RecordedOp], at: Rectangle<i32, Physical>) -> Vec<Rectangle<i32, Physical>> {
    ops.iter()
        .filter_map(|op| match op {
            RecordedOp::Solid { dst, damage, .. } if *dst == at => Some(
                damage
                    .iter()
                    .map(|d| Rectangle::new(d.loc + dst.loc, d.size))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect()
}

/// A change below the glass within its reach, outside its box, blurs it again; its box is
/// damaged and drawn again; a change away from what it reads does not (C-46
/// `blur_damage_grows_by_its_reach`).
#[test]
fn blur_damage_grows_by_its_reach() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    let first = rig.frame();
    assert!(!glasses_in(&first).is_empty(), "the first frame blurs");
    assert!(
        glasses_in(&rig.frame()).is_empty(),
        "a still frame does not"
    );
    // Far away: nothing.
    rig.move_below(rect(360, 260, 20, 20));
    let far = rig.frame();
    assert!(glasses_in(&far).is_empty(), "{far:?}");
    // Just right of the box, within the reach.
    let x = outer.right() as i32 + reach(8.0) / 2;
    rig.move_below(rect(x, 60, 4, 4));
    let near = rig.frame();
    assert!(!glasses_in(&near).is_empty(), "the glass blurs again");
    let drawn: Vec<_> = near
        .iter()
        .filter_map(|op| match op {
            RecordedOp::DrawGlass { dst, damage, .. } => Some((*dst, damage.clone())),
            _ => None,
        })
        .collect();
    assert!(!drawn.is_empty());
    for (dst, damage) in drawn {
        let covered: u64 = damage.iter().copied().map(area).sum();
        assert_eq!(covered, area(dst), "the whole glass is drawn again");
    }
}

/// What lies under an occluder above the glass is drawn before the glass reads it (Smithay
/// drops the occluder's opaque region where the glass reads); C-53
/// `blur_reads_below_an_occluder_above_the_glass`.
#[test]
fn blur_reads_below_an_occluder_above_the_glass() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let reach = reach(8.0);
    let mut rig = Rig::new(vec![(scene, place)]);
    // An opaque window above, right of the glass's box, over what it reads there.
    let right = outer.right() as i32;
    let over = rect(right, 50, 40, 40);
    rig.occluder = Some(Part::new(over, Color32F::new(0.0, 1.0, 0.0, 1.0)));
    rig.frame();
    rig.move_below(rect(right + 2, 60, 4, 4));
    let ops = rig.frame();
    assert!(
        !glasses_in(&ops).is_empty(),
        "a change under the occluder blurs the glass again"
    );
    let background = solid_damage(&ops, rect(0, 0, OUTPUT.0, OUTPUT.1));
    let under = rect(right, 50, reach.min(40), 40);
    let drawn: u64 = background
        .iter()
        .filter_map(|d| d.intersection(under))
        .map(area)
        .sum();
    assert_eq!(
        drawn,
        area(under),
        "the background under the occluder is drawn: {background:?}"
    );
}

/// Two overlapping glasses: a change below the lower one alone, within its reach, blurs the
/// lower and then the upper (whose read meets the lower's); C-53
/// `blur_reads_of_two_overlapping_glasses_in_order` and `blur_damage_spreads_from_a_lower_change`.
#[test]
fn blur_reads_of_two_overlapping_glasses_in_order() {
    let scene = decoration(glass(8.0), Style::default());
    let lower = place_at(window(1), 10.0, 10.0);
    let upper = place_at(window(2), 150.0, 60.0);
    let mut rig = Rig::new(vec![(scene.clone(), lower), (scene, upper)]);
    let first = rig.frame();
    let ids = glasses_in(&first);
    // Each window's frame is its glass's four pieces (the client is opaque).
    assert_eq!(ids.len(), 8);
    let (lower_ids, upper_ids) = ids.split_at(4);
    // Left of the lower window, far from the upper's read.
    rig.move_below(rect(2, 100, 4, 4));
    let ops = rig.frame();
    let again = glasses_in(&ops);
    assert_eq!(again.len(), 8, "{again:?}");
    assert!(
        again[..4].iter().all(|id| lower_ids.contains(id)),
        "the lower first"
    );
    assert!(
        again[4..].iter().all(|id| upper_ids.contains(id)),
        "then the upper"
    );
    // Back where nothing reads it: neither.
    rig.move_below(rect(380, 280, 4, 4));
    rig.frame();
    let ops = rig.frame();
    assert!(glasses_in(&ops).is_empty());
}

/// Every glass element reads its pieces' reach and is a framebuffer effect: an element below
/// it there is overlapped by an element on the primary plane, which Smithay's DRM compositor
/// does not put on an overlay plane (C-53 `blur_reads_keep_lower_surfaces_off_overlay_planes`,
/// at the property the plane assignment reads).
#[test]
fn blur_reads_keep_lower_surfaces_off_overlay_planes() {
    let scene = decoration(glass(12.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let client = client_box(&scene, &place);
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    frame.window(window(1), ClientCover::of_rects([client]));
    let mut draw = AeroDraw::new(Some(frame));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let glass = glass_of(&elements).expect("a glass");
    let geometry = glass.geometry(Scale::from(1.0));
    let r = reach(12.0);
    for b in glass.blurs() {
        let read = read_region(b.region, r, rect(0, 0, OUTPUT.0, OUTPUT.1)).expect("on it");
        assert!(geometry.contains_rect(read));
    }
    // A video surface under the frame's read, inside the client's box (below it).
    let video = rect(client.loc.x + 2, client.loc.y + 2, 8, 8);
    assert!(geometry.overlaps(video));
    assert!(glass.is_framebuffer_effect());
}

/// The tint alone after the output's blur fell back, the glass again once it blurs (the
/// probe): the glass element goes and comes back; its tint is the same elements throughout.
#[test]
fn the_glass_goes_while_the_blur_falls_back_and_comes_back_with_the_probe() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let mut rig = Rig::new(vec![(scene, place)]);
    assert!(!glasses_in(&rig.frame()).is_empty());
    rig.blurs = false;
    let fallen = rig.frame();
    assert!(glasses_in(&fallen).is_empty());
    assert!(
        !fallen
            .iter()
            .any(|op| matches!(op, RecordedOp::DrawGlass { .. }))
    );
    rig.blurs = true;
    let back = rig.frame();
    assert!(!glasses_in(&back).is_empty(), "the probe blurs again");
}

#[test]
fn the_glass_place_has_no_map_at_rest() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    for e in &elements {
        if let UiElement::Shape(s) = e {
            assert_eq!(s.place().map, ShapePlace::identity().map);
        }
    }
}

/// A piece off the output does not blur (its blur would draw nothing); the others do.
#[test]
fn a_piece_off_the_output_does_not_blur() {
    let scene = decoration(glass(4.0), Style::default());
    // The window's left frame band lies left of the output.
    let place = place_at(window(1), -9.0, 20.0);
    let client = client_box(&scene, &place);
    let mut frame = AeroFrame::new(OUTPUT.into(), true);
    frame.window(window(1), ClientCover::of_rects([client]));
    let mut draw = AeroDraw::new(Some(frame));
    let elements = scene_elements::<RecordingRenderer>(
        &scene,
        &place,
        &mut draw,
        &mut UiElementIds::default(),
    );
    let blurs = glass_of(&elements).expect("a glass").blurs();
    let output = rect(0, 0, OUTPUT.0, OUTPUT.1);
    assert!(!blurs.is_empty());
    assert!(blurs.iter().all(|b| b.region.overlaps(output)), "{blurs:?}");
    assert!(
        tint_clips(&elements).len() > blurs.len(),
        "the tint keeps every piece"
    );
}

/// J-4458 (78.2; J-4480's 4a item): a fill's element in its window's bent layer keeps its
/// commit while the window moves on the output (a drag): the layer is not drawn again each
/// frame for a gradient or an image fill (fixed to the node or the window, under a turn of
/// its node too), as it is not for a shape. One fixed to the screen moves under the window,
/// and is drawn again.
#[test]
fn a_moved_fill_keeps_its_commit_while_its_window_moves() {
    use crate::elements::ui::{UiOps, bent_elements, scene_pieces};
    let gradient = Fill::Gradient(Gradient {
        shape: None,
        stops: vec![
            Stop {
                offset: 0.0,
                color: Color(0x2050_C0FF),
            },
            Stop {
                offset: 1.0,
                color: Color(0x80A0_FFFF),
            },
        ],
    });
    let image = |anchor| {
        Fill::Image(ImageFill {
            image_key: vec![4],
            anchor: Some(anchor),
            fit: Some(koke_ui::Fit::Tile),
            opacity: None,
        })
    };
    let turned = |fill: Fill| Style {
        fill: Some(fill),
        rotation: Some(10.0),
        ..Style::default()
    };
    let cases = [
        ("a gradient", gradient.clone(), Style::default(), true),
        (
            "a turned gradient",
            gradient.clone(),
            turned(gradient.clone()),
            true,
        ),
        (
            "a turned image fixed to its node",
            gradient,
            turned(image(koke_ui::Anchor::Node)),
            true,
        ),
        (
            "an image fixed to the window",
            image(koke_ui::Anchor::Window),
            Style::default(),
            true,
        ),
        (
            "an image fixed to the screen",
            image(koke_ui::Anchor::Screen),
            Style::default(),
            false,
        ),
    ];
    for (what, root_fill, bar, kept) in cases {
        let root = Style {
            fill: Some(root_fill),
            ..Style::default()
        };
        let scene = decoration(root, bar);
        let commits = |x: i32, y: i32| {
            let place = place_at(window(1), f64::from(x), f64::from(y));
            let mut draw = AeroDraw::new(Some(AeroFrame::new(OUTPUT.into(), true)));
            let pieces = scene_pieces(
                &scene,
                &place,
                &mut draw,
                &mut UiElementIds::default(),
                &mut UiOps::per_frame(),
                false,
            );
            bent_elements::<RecordingRenderer>(&pieces, (-x, -y))
                .iter()
                .map(|e| (e.geometry(1.0.into()), e.current_commit()))
                .collect::<Vec<_>>()
        };
        let (here, there) = (commits(20, 30), commits(57, 41));
        assert_eq!(here.len(), there.len(), "{what}");
        assert!(!here.is_empty(), "{what}");
        if kept {
            assert_eq!(here, there, "{what}: the layer keeps its elements");
        } else {
            assert_ne!(here, there, "{what}: the screen's image moved under it");
        }
    }
}

/// CP-M6-3 G4-5, recorded as a limit (J-4341 amended): a glass's radius is 64 logical px at
/// most, scaled to the output's physical px; koke-render's blur bounds it again at
/// `BlurFilter::MAX_RADIUS` (256 physical px), so past scale 4 the blur reaches less than 64
/// logical px (32 at scale 8, 16 at scale 16).
#[test]
fn past_scale_four_the_blur_is_bounded_by_the_renderer_s_radius() {
    use koke_render::ops::BlurFilter;
    let scene = decoration(glass(100.0), Style::default());
    for (scale, logical) in [(1u32, 64.0), (4, 64.0), (8, 32.0), (16, 16.0)] {
        let place = UiPlace {
            scale: Scale120::from_wire(120 * scale).expect("a scale"),
            ..place_at(window(1), 0.0, 0.0)
        };
        let mut draw = AeroDraw::new(Some(AeroFrame::new((8000, 8000).into(), true)));
        let elements = scene_elements::<RecordingRenderer>(
            &scene,
            &place,
            &mut draw,
            &mut UiElementIds::default(),
        );
        let blurs = glass_of(&elements).expect("a glass").blurs();
        let s = f64::from(scale);
        assert_eq!(blurs[0].radius, 64.0 * s, "scale {scale}: 64 logical px");
        let drawn = BlurFilter::new(blurs[0].radius).radius();
        assert_eq!(drawn / s, logical, "scale {scale}");
    }
}

/// A glass whose blurs are not of the backdrops its frame draws with (the renderer's table is
/// new, the element's id and Smithay's effect cache are the same) blurs anew in the first
/// frame that draws it, though Smithay asks it for no capture: its frame was told the old
/// table, so its commit is the same, and nothing changed below it. The last guard
/// (J-4861's (c), `holds`) behind the commit's table (CP-M6-R R3-1, J-4861's (b)).
#[test]
fn a_glass_of_another_backdrop_table_blurs_anew_without_a_capture() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    // An opaque window above the glass's left part.
    let over = rect(outer.left() as i32, outer.top() as i32, 30, 30);
    rig.occluder = Some(Part::new(over, Color32F::new(0.0, 1.0, 0.0, 1.0)));
    assert!(
        !glasses_in(&rig.frame()).is_empty(),
        "the first frame blurs"
    );
    assert!(
        glasses_in(&rig.frame()).is_empty(),
        "a still frame does not"
    );
    // On the same table, the occluder's going draws the glass there with its kept blurs.
    let occluder = rig.occluder.as_mut().expect("the occluder");
    occluder.at = rect(over.loc.x, over.loc.y, 20, 20);
    occluder.commit.increment();
    let same = rig.frame();
    assert!(
        glasses_in(&same).is_empty(),
        "nothing changed below: {same:?}"
    );
    assert!(
        same.iter()
            .any(|op| matches!(op, RecordedOp::DrawGlass { .. })),
        "the glass is drawn where the occluder was: {same:?}"
    );
    // A new table its frame is not told: the same again draws the glass with blurs of the
    // new one.
    rig.told = Some(BackdropTable::new(rig.renderer.backdrop_table()));
    rig.renderer.new_backdrop_table();
    let occluder = rig.occluder.as_mut().expect("the occluder");
    occluder.at = rect(over.loc.x, over.loc.y, 10, 10);
    occluder.commit.increment();
    let replaced = rig.frame();
    assert!(
        !glasses_in(&replaced).is_empty(),
        "the glass blurs anew on the new table: {replaced:?}"
    );
    let blurred: Vec<u64> = replaced
        .iter()
        .filter_map(|op| match op {
            RecordedOp::Glass { backdrop, .. } => Some(*backdrop),
            _ => None,
        })
        .collect();
    for op in &replaced {
        if let RecordedOp::DrawGlass { backdrop, .. } = op {
            assert!(
                blurred.contains(backdrop),
                "a blur of the old table drawn: {op:?}"
            );
        }
    }
    assert!(glasses_in(&rig.frame()).is_empty(), "and keeps them");
}

/// CP-M6-R R3-1: the first frame on a new backdrop table (a replaced scene, a rebuilt device)
/// comes at buffer age 0 (`reset_buffer_ages`), and the glass's id and geometry are the
/// same; its commit carries the table (J-4861's (b)), so Smithay asks it to capture and
/// drops the opaque regions above it where it reads: what lies under an occluder that did
/// not move is drawn before the glass blurs it again (else the blur reads pixels nobody drew
/// and its edge by the occluder bleeds).
#[test]
fn a_glass_on_a_new_backdrop_table_reads_what_lies_under_a_still_occluder() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    let over = rect(outer.left() as i32, outer.top() as i32, 30, 30);
    let occluder = Part::new(over, Color32F::new(0.0, 1.0, 0.0, 1.0));
    let occluder_at = occluder.at;
    rig.occluder = Some(occluder);
    assert!(
        !glasses_in(&rig.frame()).is_empty(),
        "the first frame blurs"
    );
    assert!(
        glasses_in(&rig.frame()).is_empty(),
        "a still frame does not"
    );
    rig.renderer.new_backdrop_table();
    rig.age = 0;
    let ops = rig.frame();
    let first_glass = ops
        .iter()
        .position(|op| matches!(op, RecordedOp::Glass { .. }))
        .unwrap_or_else(|| panic!("the glass blurs anew on the new table: {ops:?}"));
    let drawn_below: Vec<Rectangle<i32, Physical>> = ops[..first_glass]
        .iter()
        .filter_map(|op| match op {
            RecordedOp::Solid { dst, damage, .. } if *dst != occluder_at => Some(
                damage
                    .iter()
                    .map(|d| Rectangle::new(d.loc + dst.loc, d.size))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    let undrawn = over.subtract_rects(drawn_below.iter().copied());
    assert!(
        undrawn.iter().all(|r| r.is_empty()),
        "what lies under the occluder is drawn before the glass blurs: {undrawn:?} is not"
    );
}

/// J-5335 (the glass's last guard; m7-plan G3): a frame whose glass blurred again (something
/// below changed) and that was dropped before its submit (a render error: the render state is
/// invalidated, its epoch moves on, the next frame comes at buffer age 0) leaves the glass's
/// blurs of a frame never submitted, which draw nothing. Its table is the same, its commit
/// too, and nothing below changes, so without the epoch in the commit Smithay asks for no
/// capture and the glass would draw nothing until what is below changes; with it, the next
/// frame blurs again.
#[test]
fn a_glass_whose_frame_was_dropped_before_its_submit_blurs_again_in_the_next_frame() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    assert!(
        !glasses_in(&rig.frame()).is_empty(),
        "the first frame blurs"
    );
    assert!(
        glasses_in(&rig.frame()).is_empty(),
        "a still frame does not"
    );
    // Just right of the box, within the blur's reach.
    let x = outer.right() as i32 + reach(8.0) / 2;
    rig.move_below(rect(x, 60, 4, 4));
    assert!(
        !glasses_in(&rig.frame()).is_empty(),
        "what is below changed: it blurs again"
    );
    // That frame never reached its submit: a render error invalidates the render state.
    rig.epoch += 1;
    rig.age = 0;
    let next = rig.frame();
    assert!(
        !glasses_in(&next).is_empty(),
        "the next frame blurs again, nothing below having changed: {next:?}"
    );
    assert!(glasses_in(&rig.frame()).is_empty(), "and keeps that blur");
}

// ---- L2: a glass past the area draws its kept blur (judgment-log 134) ----

/// The blurs a frame computed: each `Glass`'s glass id and the serial of its blur.
fn blurred_in(ops: &[RecordedOp]) -> HashMap<u64, u64> {
    ops.iter()
        .filter_map(|op| match op {
            RecordedOp::Glass {
                glass, backdrop, ..
            } => Some((glass.id, *backdrop)),
            _ => None,
        })
        .collect()
}

/// The kept blurs a frame asked for: each `GlassKept`'s glass id, whether what lies below
/// changed, and the serial of the blur served.
fn kept_in(ops: &[RecordedOp]) -> Vec<(u64, bool, Option<u64>)> {
    ops.iter()
        .filter_map(|op| match op {
            RecordedOp::GlassKept {
                glass,
                changed_below,
                backdrop,
            } => Some((glass.id, *changed_below, *backdrop)),
            _ => None,
        })
        .collect()
}

/// The serials of the blurs a frame drew, sorted.
fn drawn_in(ops: &[RecordedOp]) -> Vec<u64> {
    let mut drawn: Vec<u64> = ops
        .iter()
        .filter_map(|op| match op {
            RecordedOp::DrawGlass { backdrop, .. } => Some(*backdrop),
            _ => None,
        })
        .collect();
    drawn.sort_unstable();
    drawn
}

/// `blurred`'s serials, sorted.
fn serials(blurred: &HashMap<u64, u64>) -> Vec<u64> {
    let mut serials: Vec<u64> = blurred.values().copied().collect();
    serials.sort_unstable();
    serials
}

/// A glass past the output's blur area that Smithay asks to capture (something below it
/// changed) never blurs anew: it draws each piece's blur of the frame that blurred it, and is
/// stale (each piece marked once) until a frame lets it blur.
#[test]
fn a_glass_past_the_area_asked_to_capture_draws_its_kept_blur() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    let blurred = blurred_in(&rig.frame());
    assert!(!blurred.is_empty(), "the first frame blurs");
    rig.area = Some(1);
    // Just right of the box, within the blur's reach.
    let x = outer.right() as i32 + reach(8.0) / 2;
    rig.move_below(rect(x, 60, 4, 4));
    let ops = rig.frame();
    assert!(
        glasses_in(&ops).is_empty(),
        "it does not blur anew: {ops:?}"
    );
    let kept = kept_in(&ops);
    assert_eq!(kept.len(), blurred.len(), "every piece: {ops:?}");
    for (id, changed_below, served) in &kept {
        assert!(changed_below, "asked to capture: {kept:?}");
        assert_eq!(*served, blurred.get(id).copied(), "the first frame's blur");
    }
    assert_eq!(drawn_in(&ops), serials(&blurred), "{ops:?}");
    let mut ids: Vec<(u64, u64)> = blurred.keys().map(|id| (*id, 1)).collect();
    ids.sort_unstable();
    assert_eq!(rig.renderer.stale_glasses(), ids, "stale, each piece once");
}

/// A glass past the area draws its pieces' kept blurs all or none: a piece with none (its
/// region changed: the client under the glass narrower) leaves the whole glass to its tint.
#[test]
fn a_glass_past_the_area_with_a_piece_not_kept_draws_none_of_them() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let mut rig = Rig::new(vec![(scene, place)]);
    let blurred = blurred_in(&rig.frame());
    assert!(blurred.len() > 1, "a glass of pieces: {blurred:?}");
    rig.area = Some(1);
    // The client's right edge in by 10 px: the glass's piece right of it changes, the others
    // stay.
    let client = &mut rig.windows[0].2;
    client.at = rect(
        client.at.loc.x,
        client.at.loc.y,
        client.at.size.w - 10,
        client.at.size.h,
    );
    client.commit.increment();
    let ops = rig.frame();
    assert!(
        glasses_in(&ops).is_empty(),
        "it does not blur anew: {ops:?}"
    );
    let kept = kept_in(&ops);
    assert!(
        kept.iter().any(|(_, _, served)| served.is_some()),
        "some pieces kept: {kept:?}"
    );
    assert!(
        kept.iter().any(|(_, _, served)| served.is_none()),
        "one not: {kept:?}"
    );
    assert_eq!(drawn_in(&ops), Vec::<u64>::new(), "none drawn: {ops:?}");
}

/// A glass past the area that moved has no kept blur: its tint alone.
#[test]
fn a_moved_glass_past_the_area_draws_its_tint_alone() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let mut rig = Rig::new(vec![(scene.clone(), place)]);
    assert!(
        !blurred_in(&rig.frame()).is_empty(),
        "the first frame blurs"
    );
    rig.area = Some(1);
    let moved = place_at(window(1), 70.0, 60.0);
    let (_, at, client) = &mut rig.windows[0];
    *at = moved;
    client.at = client_box(&scene, &moved);
    client.commit.increment();
    let ops = rig.frame();
    assert!(
        glasses_in(&ops).is_empty(),
        "it does not blur anew: {ops:?}"
    );
    let kept = kept_in(&ops);
    assert!(!kept.is_empty(), "{ops:?}");
    assert!(
        kept.iter().all(|(_, _, served)| served.is_none()),
        "{kept:?}"
    );
    assert_eq!(drawn_in(&ops), Vec::<u64>::new(), "{ops:?}");
    assert!(
        ops.iter().any(|op| matches!(op, RecordedOp::Sdf { .. })),
        "its tint: {ops:?}"
    );
}

/// No kept blur is drawn across an invalidation of the render state (another render epoch:
/// a render error, a color or mode change; J-10045) or on another backdrops table (the scene
/// replaced, the device rebuilt): a glass past the area then draws its tint alone.
#[test]
fn a_glass_past_the_area_draws_its_tint_alone_on_another_render_epoch_or_table() {
    type Change = fn(&mut Rig);
    let changes: [(&str, Change); 2] = [
        ("epoch", |rig| rig.epoch += 1),
        ("table", |rig| rig.renderer.new_backdrop_table()),
    ];
    for (what, change) in changes {
        let scene = decoration(glass(8.0), Style::default());
        let place = place_at(window(1), 40.0, 40.0);
        let mut rig = Rig::new(vec![(scene, place)]);
        assert!(
            !blurred_in(&rig.frame()).is_empty(),
            "{what}: the first frame blurs"
        );
        rig.area = Some(1);
        change(&mut rig);
        rig.age = 0;
        let ops = rig.frame();
        assert!(glasses_in(&ops).is_empty(), "{what}: {ops:?}");
        let kept = kept_in(&ops);
        assert!(!kept.is_empty(), "{what}: {ops:?}");
        assert!(
            kept.iter().all(|(_, _, served)| served.is_none()),
            "{what}: {kept:?}"
        );
        assert_eq!(drawn_in(&ops), Vec::<u64>::new(), "{what}: {ops:?}");
    }
}

/// J-10042: a glass that drew its kept blur past the area (its slot let its blurs go) and is
/// within the area again in a frame that draws it for damage above it alone (no capture) draws
/// its kept blurs and holds them, rather than blurring what the frame drew so far there (last
/// frame's composite with its own tint in it: the last guard's blur with the damage as
/// `below`).
#[test]
fn a_glass_that_turns_from_kept_to_blurring_without_a_capture_draws_its_kept_blur() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    let over = rect(outer.left() as i32, outer.top() as i32, 30, 30);
    rig.occluder = Some(Part::new(over, Color32F::new(0.0, 1.0, 0.0, 1.0)));
    let blurred = blurred_in(&rig.frame());
    assert!(!blurred.is_empty(), "the first frame blurs");
    assert!(
        glasses_in(&rig.frame()).is_empty(),
        "a still frame does not"
    );
    let shrink = |rig: &mut Rig, side: i32| {
        let occluder = rig.occluder.as_mut().expect("the occluder");
        occluder.at = rect(over.loc.x, over.loc.y, side, side);
        occluder.commit.increment();
    };
    // Past the area, drawn where the occluder above was: its kept blur, nothing changed below.
    rig.area = Some(1);
    shrink(&mut rig, 20);
    let past = rig.frame();
    assert!(glasses_in(&past).is_empty(), "{past:?}");
    let kept = kept_in(&past);
    assert!(!kept.is_empty(), "{past:?}");
    assert!(
        kept.iter()
            .all(|(id, changed, served)| !changed && *served == blurred.get(id).copied()),
        "{kept:?}"
    );
    assert_eq!(drawn_in(&past), serials(&blurred));
    // Within the area again, drawn for damage above it alone.
    rig.area = None;
    shrink(&mut rig, 10);
    let back = rig.frame();
    assert!(
        glasses_in(&back).is_empty(),
        "no blur of what the frame drew so far: {back:?}"
    );
    let kept = kept_in(&back);
    assert_eq!(kept.len(), blurred.len(), "{back:?}");
    assert!(
        kept.iter()
            .all(|(id, changed, served)| !changed && *served == blurred.get(id).copied()),
        "{kept:?}"
    );
    assert_eq!(drawn_in(&back), serials(&blurred));
    // It holds them: the next such frame draws them as they are.
    shrink(&mut rig, 5);
    let held = rig.frame();
    assert!(
        glasses_in(&held).is_empty() && kept_in(&held).is_empty(),
        "{held:?}"
    );
    assert_eq!(drawn_in(&held), serials(&blurred));
}

/// A glass past the area holds no blur after a frame that drew it (its kept blurs are drawn
/// and let go; the blurs its slot held of an earlier frame go too): the output's backdrops
/// may let them go to make room.
#[test]
fn a_glass_past_the_area_holds_no_blur_after_its_frame() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    assert!(
        !blurred_in(&rig.frame()).is_empty(),
        "the first frame blurs"
    );
    assert!(
        rig.renderer.live_backdrops() > 0,
        "its slot holds its blurs"
    );
    rig.area = Some(1);
    let x = outer.right() as i32 + reach(8.0) / 2;
    rig.move_below(rect(x, 60, 4, 4));
    let ops = rig.frame();
    assert!(!drawn_in(&ops).is_empty(), "it drew its kept blur: {ops:?}");
    assert_eq!(rig.renderer.live_backdrops(), 0, "none held");
}

/// Judgment-log 134 (J-10096): a glass within the area again, drawn for damage above it alone
/// (no capture), one of whose kept blurs the output's backdrops let go (to make room, with no
/// mark) draws nothing in that frame (its tints show) rather than blurring what the frame drew
/// so far there (last frame's composite with its own tint in it, J-4358): the missing piece is
/// marked stale, so the output draws again and the next frame captures it whole.
#[test]
fn a_glass_back_within_the_area_without_a_capture_and_a_kept_blur_draws_none_and_blurs_whole_next()
{
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    let over = rect(outer.left() as i32, outer.top() as i32, 30, 30);
    rig.occluder = Some(Part::new(over, Color32F::new(0.0, 1.0, 0.0, 1.0)));
    let mut kept = KeptGlasses::default();
    let (first, _) = rig.frame_kept(&mut kept);
    let blurred = blurred_in(&first);
    assert!(!blurred.is_empty(), "the first frame blurs");
    let shrink = |rig: &mut Rig, side: i32| {
        let occluder = rig.occluder.as_mut().expect("the occluder");
        occluder.at = rect(over.loc.x, over.loc.y, side, side);
        occluder.commit.increment();
    };
    // Past the area, drawn where the occluder above was: its kept blur (its slot let go).
    rig.area = Some(1);
    shrink(&mut rig, 20);
    let (past, _) = rig.frame_kept(&mut kept);
    assert!(glasses_in(&past).is_empty(), "{past:?}");
    assert_eq!(drawn_in(&past), serials(&blurred), "{past:?}");
    let gone = *blurred.keys().min().expect("a piece");
    rig.renderer.forget_kept(gone);
    assert!(rig.renderer.stale_glasses().is_empty(), "let go unmarked");
    // Within the area again, drawn for damage above it alone.
    rig.area = None;
    shrink(&mut rig, 10);
    let (back, redraw) = rig.frame_kept(&mut kept);
    assert!(
        glasses_in(&back).is_empty(),
        "no blur of what the frame drew so far: {back:?}"
    );
    assert!(drawn_in(&back).is_empty(), "none of its pieces: {back:?}");
    assert!(
        rig.renderer
            .stale_glasses()
            .iter()
            .any(|(id, _)| *id == gone),
        "the missing piece is stale"
    );
    assert!(redraw, "it may blur: the output draws again");
    let (anew, redraw) = rig.frame_kept(&mut kept);
    let mut again: Vec<u64> = blurred_in(&anew).into_keys().collect();
    again.sort_unstable();
    let mut ids: Vec<u64> = blurred.keys().copied().collect();
    ids.sort_unstable();
    assert_eq!(
        again, ids,
        "every piece blurred anew, asked to capture: {anew:?}"
    );
    assert_eq!(drawn_in(&anew).len(), ids.len(), "{anew:?}");
    assert!(rig.renderer.stale_glasses().is_empty(), "none stale");
    assert!(!redraw);
}

/// Judgment-log 134 (J-10099; the review's M2, a bound accepted): a glass that blurred within
/// the area and is past it in a frame that does not draw it (nothing changed over or under it)
/// is not drawn, so its slot keeps the blurs it held, as Smithay keeps an element's cache while
/// the element stays: they are let go at its next draw, or when its window goes. (At small
/// radii, many such glasses can fill `BLUR_BYTES`; its fallback then covers it.)
#[test]
fn an_undrawn_glass_past_the_area_keeps_what_its_slot_held() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let mut rig = Rig::new(vec![(scene, place)]);
    assert!(
        !blurred_in(&rig.frame()).is_empty(),
        "the first frame blurs"
    );
    rig.area = Some(1);
    // Away from all it reads: the frame draws, not the glass.
    rig.move_below(rect(370, 270, 8, 8));
    let ops = rig.frame();
    assert!(!ops.is_empty(), "a frame");
    assert!(
        kept_in(&ops).is_empty() && glasses_in(&ops).is_empty() && drawn_in(&ops).is_empty(),
        "the glass is not drawn: {ops:?}"
    );
    assert!(
        rig.renderer.live_backdrops() > 0,
        "its slot keeps what it held"
    );
}

/// Judgment-log 134 (J-10098): a new path of the planes moves the render epoch (in each
/// glass's commit: Smithay asks every glass to capture) but not the blur epoch: a glass past
/// the area draws the blur it kept and is stale (it blurs again in turn), where another
/// invalidation of the render state leaves it its tints
/// (`a_glass_past_the_area_draws_its_tint_alone_on_another_render_epoch_or_table`).
#[test]
fn a_glass_past_the_area_draws_its_kept_blur_across_a_new_plane_path() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let mut rig = Rig::new(vec![(scene, place)]);
    let blurred = blurred_in(&rig.frame());
    assert!(!blurred.is_empty(), "the first frame blurs");
    rig.area = Some(1);
    rig.plane_paths += 1;
    rig.age = 0;
    let ops = rig.frame();
    assert!(glasses_in(&ops).is_empty(), "{ops:?}");
    let kept = kept_in(&ops);
    assert_eq!(kept.len(), blurred.len(), "every piece asked: {ops:?}");
    assert!(
        kept.iter()
            .all(|(id, changed, served)| *changed && *served == blurred.get(id).copied()),
        "{kept:?}"
    );
    assert_eq!(drawn_in(&ops), serials(&blurred), "{ops:?}");
    let mut stale: Vec<u64> = rig
        .renderer
        .stale_glasses()
        .iter()
        .map(|(id, _)| *id)
        .collect();
    stale.sort_unstable();
    let mut ids: Vec<u64> = blurred.keys().copied().collect();
    ids.sort_unstable();
    assert_eq!(stale, ids, "stale: it blurs again in turn");
}

// ---- L2: the kept glasses blur again in turn, and the output goes idle (judgment-log 134) ----

/// A rig of `n` windows stacked from the back (each 30 px right of and 20 px below the one
/// under it), their clients translucent (their glasses under all of them, so that all of them
/// read what lies under the stack), the solid below under all of them, and the read of one
/// window's glass.
fn stacked(n: u32) -> (Rig, u64) {
    let scene = decoration(glass(8.0), Style::default());
    let windows: Vec<(UiScene, UiPlace)> = (0..n)
        .map(|i| {
            let at = f64::from(i);
            (
                scene.clone(),
                place_at(window(30 + i), 50.0 + 30.0 * at, 50.0 + 20.0 * at),
            )
        })
        .collect();
    let read = {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = pieces_for(&mut frame, &windows[0].0, &windows[0].1);
        glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
    };
    let mut rig = Rig::new(windows);
    for (_, _, client) in &mut rig.windows {
        client.color = Color32F::new(0.1, 0.15, 0.2, 0.5);
    }
    rig.below.at = below_the_stack(0);
    (rig, read)
}

/// Where the solid below lies at step `i`: under every window of [`stacked`]'s, moving.
fn below_the_stack(i: i32) -> Rectangle<i32, Physical> {
    rect(150 + 4 * (i % 8), 120 + 3 * (i % 5), 8, 8)
}

/// The window of each glass that blurred anew in `ops` (by `rig`'s windows' glass ids).
fn blurred_windows(rig: &Rig, ops: &[RecordedOp]) -> Vec<WindowId> {
    let blurred = blurred_in(ops);
    rig.windows
        .iter()
        .filter(|(scene, place, _)| {
            ids_of(scene, place)
                .iter()
                .any(|id| blurred.contains_key(id))
        })
        .map(|(_, place, _)| place.window)
        .collect()
}

/// Judgment-log 134 (J-10034, J-10035, J-10046): of four stacked windows past an area of the
/// frontmost's glass and one more, one change below all of them makes the two lowest's kept
/// blurs stale; while one can blur again the output is asked to draw, and each is blurred
/// again in turn (the lowest first; a refresh makes the glasses over it stale, which blur
/// again in turn too), within K + N + 2 attempts (N: the glasses past the area); then no
/// glass is stale, no redraw is asked, and the next frame draws nothing.
#[test]
fn kept_glasses_refresh_in_turn_and_the_output_goes_idle() {
    const N: u64 = 2;
    let (mut rig, read) = stacked(4);
    let mut kept = KeptGlasses::default();
    let (first, redraw) = rig.frame_kept(&mut kept);
    assert_eq!(
        blurred_windows(&rig, &first).len(),
        4,
        "all blur: {first:?}"
    );
    assert!(!redraw, "none stale");
    rig.area = Some(2 * read + read / 2);
    let (still, redraw) = rig.frame_kept(&mut kept);
    assert!(still.is_empty() && !redraw, "nothing changed: {still:?}");
    rig.move_below(below_the_stack(1));
    let (change, mut redraw) = rig.frame_kept(&mut kept);
    assert_eq!(
        blurred_windows(&rig, &change),
        [window(32), window(33)],
        "the front two blur again: {change:?}"
    );
    let lowest: Vec<u64> = rig.windows[..2]
        .iter()
        .flat_map(|(scene, place, _)| ids_of(scene, place))
        .collect();
    let mut stale: Vec<u64> = rig
        .renderer
        .stale_glasses()
        .iter()
        .map(|(id, _)| *id)
        .collect();
    stale.sort_unstable();
    let mut expected = lowest.clone();
    expected.sort_unstable();
    assert_eq!(stale, expected, "the two lowest's kept blurs are stale");
    assert!(redraw, "a stale glass can blur again");
    let mut refreshed: Vec<WindowId> = Vec::new();
    let mut attempts = 0;
    while redraw {
        attempts += 1;
        assert!(
            attempts <= REFRESH_AFTER_FRAMES + N + 2,
            "no end: still stale {:?}",
            rig.renderer.stale_glasses()
        );
        let (ops, again) = rig.frame_kept(&mut kept);
        refreshed.extend(blurred_windows(&rig, &ops));
        redraw = again;
    }
    assert!(rig.renderer.stale_glasses().is_empty(), "none stale");
    for w in [window(30), window(31)] {
        assert!(refreshed.contains(&w), "{w} blurred again: {refreshed:?}");
    }
    let (idle, redraw) = rig.frame_kept(&mut kept);
    assert!(idle.is_empty(), "idle: {idle:?}");
    assert!(!redraw);
}

/// Judgment-log 134 (J-10035; the design's risk 5): with something moving under the whole
/// stack every frame (a video), the glasses past the area blur again in turn, each at least
/// once in every K + N attempts, while the per-frame blur stays within the area; once it
/// stops, the stack converges and the output goes idle (each glass past the area may wait K
/// attempts after the refresh under it made it stale: N (K + 1) + 2).
#[test]
fn under_video_below_the_rotation_keeps_each_glass_fresh_in_turn_and_ends_idle() {
    const N: u64 = 2;
    let (mut rig, read) = stacked(4);
    let mut kept = KeptGlasses::default();
    let _ = rig.frame_kept(&mut kept);
    let area = 2 * read + read / 2;
    rig.area = Some(area);
    let _ = rig.frame_kept(&mut kept);
    let mut last: HashMap<WindowId, u64> = HashMap::new();
    for step in 1..=30u64 {
        rig.move_below(below_the_stack(i32::try_from(step).expect("a step")));
        let (ops, redraw) = rig.frame_kept(&mut kept);
        let blurred = blurred_windows(&rig, &ops);
        assert!(
            blurred.len() as u64 * read <= area,
            "step {step}: within the area: {blurred:?}"
        );
        for w in blurred {
            last.insert(w, step);
        }
        for (_, place, _) in &rig.windows {
            let since = step - last.get(&place.window).copied().unwrap_or(0);
            assert!(
                since <= REFRESH_AFTER_FRAMES + N,
                "step {step}: {} last blurred {since} attempts ago",
                place.window
            );
        }
        assert!(
            redraw || rig.renderer.stale_glasses().is_empty(),
            "step {step}"
        );
    }
    let mut attempts = 0;
    loop {
        let (_, redraw) = rig.frame_kept(&mut kept);
        if !redraw {
            break;
        }
        attempts += 1;
        assert!(
            attempts <= N * (REFRESH_AFTER_FRAMES + 1) + 2,
            "no end: still stale {:?}",
            rig.renderer.stale_glasses()
        );
    }
    assert!(rig.renderer.stale_glasses().is_empty(), "none stale");
    let (idle, redraw) = rig.frame_kept(&mut kept);
    assert!(idle.is_empty() && !redraw, "idle: {idle:?}");
}

/// Judgment-log 134 (J-10051; the plan's F6): a stale glass hidden under an opaque window is
/// never drawn (Smithay skips it), so its refresh cannot take; once it was tried, it asks no
/// redraw (and stays stale) until it is marked again, so the output goes idle.
#[test]
fn a_stale_glass_hidden_under_an_opaque_window_asks_no_redraw() {
    let scene = decoration(glass(8.0), Style::default());
    let lowest = place_at(window(40), 20.0, 20.0);
    let front = place_at(window(41), 170.0, 160.0);
    let outer = lowest.rect(scene.outer());
    let read = {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = pieces_for(&mut frame, &scene, &front);
        glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
    };
    let mut rig = Rig::new(vec![(scene.clone(), lowest), (scene.clone(), front)]);
    // Translucent clients: each glass one piece under all of its window.
    for (_, _, client) in &mut rig.windows {
        client.color = Color32F::new(0.1, 0.15, 0.2, 0.5);
    }
    let mut kept = KeptGlasses::default();
    let (first, _) = rig.frame_kept(&mut kept);
    assert!(!blurred_in(&first).is_empty(), "the first frame blurs");
    // Past the area, something changes below the lowest: its kept blur is stale.
    rig.area = Some(read);
    let x = outer.right() as i32 + reach(8.0) / 2;
    rig.move_below(rect(x, 60, 4, 4));
    let _ = rig.frame_kept(&mut kept);
    let stale = rig.renderer.stale_glasses();
    let hidden = ids_of(&scene, &lowest);
    assert_eq!(stale.len(), hidden.len(), "{stale:?}");
    // An opaque window over all it reads; the area large again: it may blur.
    let r = reach(8.0);
    rig.occluder = Some(Part::new(
        rect(
            0,
            0,
            outer.right() as i32 + 2 * r,
            outer.bottom() as i32 + 2 * r,
        ),
        Color32F::new(0.0, 1.0, 0.0, 1.0),
    ));
    rig.area = None;
    let mut attempts = 0;
    loop {
        let (ops, redraw) = rig.frame_kept(&mut kept);
        let blurred = blurred_in(&ops);
        assert!(
            hidden.iter().all(|id| !blurred.contains_key(id)),
            "the hidden glass does not blur: {ops:?}"
        );
        if !redraw {
            break;
        }
        attempts += 1;
        assert!(attempts <= 20, "a redraw is asked for ever");
    }
    assert_eq!(
        rig.renderer.stale_glasses(),
        stale,
        "still stale, no new mark"
    );
    let (idle, redraw) = rig.frame_kept(&mut kept);
    assert!(idle.is_empty() && !redraw, "idle: {idle:?}");
}

/// Judgment-log 134 (J-10034, J-10050, J-10095): a lower glass that reads more than the
/// frontmost window's glasses leave can never blur while they stay: once something below it
/// changes, its kept blur is drawn and stale, but the output is not asked to draw again, and
/// the next frame draws nothing (a static desktop goes idle).
#[test]
fn a_stale_glass_that_cannot_fit_after_the_frontmost_window_asks_no_redraw() {
    let large = decoration_sized(glass(8.0), Style::default(), 220, 170);
    let tiny = decoration_sized(glass(8.0), Style::default(), 80, 40);
    let big = place_at(window(50), 10.0, 10.0);
    let front = place_at(window(51), 300.0, 220.0);
    let read_of = |scene: &UiScene, place: &UiPlace| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = pieces_for(&mut frame, scene, place);
        glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
    };
    let (big_read, front_read) = (read_of(&large, &big), read_of(&tiny, &front));
    let mut rig = Rig::new(vec![(large.clone(), big), (tiny, front)]);
    for (_, _, client) in &mut rig.windows {
        client.color = Color32F::new(0.1, 0.15, 0.2, 0.5);
    }
    rig.below.at = rect(60, 100, 8, 8);
    let mut kept = KeptGlasses::default();
    let (first, redraw) = rig.frame_kept(&mut kept);
    assert_eq!(
        blurred_windows(&rig, &first).len(),
        2,
        "both blur: {first:?}"
    );
    assert!(!redraw);
    rig.area = Some(front_read + big_read / 2);
    rig.move_below(rect(70, 100, 8, 8));
    let (change, redraw) = rig.frame_kept(&mut kept);
    let lower = ids_of(&large, &big);
    let asked = kept_in(&change);
    assert!(
        !asked.is_empty()
            && asked
                .iter()
                .all(|(id, changed, served)| lower.contains(id) && *changed && served.is_some()),
        "the lower glass draws its kept blur: {change:?}"
    );
    assert!(
        rig.renderer
            .stale_glasses()
            .iter()
            .all(|(id, _)| lower.contains(id))
            && !rig.renderer.stale_glasses().is_empty(),
        "it is stale"
    );
    assert!(!redraw, "no frame can let it blur: no redraw");
    let (idle, redraw) = rig.frame_kept(&mut kept);
    assert!(idle.is_empty() && !redraw, "idle: {idle:?}");
}

/// Judgment-log 134 (J-10097; the review's MINOR-1): a glass past the area that moves (its own
/// look changes every frame, no fx) draws its tint steadily while it moves (each frame has no
/// kept blur of its new place, and its wait starts again), rather than one blur every K + 1
/// frames; once it stops it blurs again in turn, and the output goes idle.
#[test]
fn a_moving_glass_past_the_area_shows_its_tint_steadily_and_blurs_again_once_it_stops() {
    let tiny = decoration_sized(glass(8.0), Style::default(), 60, 40);
    // From the back: the moving one, the middle one, the front one; their reads apart.
    let places = [
        place_at(window(60), 20.0, 20.0),
        place_at(window(61), 20.0, 200.0),
        place_at(window(62), 300.0, 200.0),
    ];
    let read_of = |place: &UiPlace| {
        let mut frame = AeroFrame::new(OUTPUT.into(), true);
        let pieces = pieces_for(&mut frame, &tiny, place);
        glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
    };
    let reads: Vec<u64> = places.iter().map(read_of).collect();
    let mut rig = Rig::new(places.iter().map(|p| (tiny.clone(), *p)).collect());
    for (_, _, client) in &mut rig.windows {
        client.color = Color32F::new(0.1, 0.15, 0.2, 0.5);
    }
    rig.below.at = rect(200, 130, 8, 8);
    let mut kept = KeptGlasses::default();
    let (first, _) = rig.frame_kept(&mut kept);
    assert_eq!(
        blurred_windows(&rig, &first).len(),
        3,
        "all blur: {first:?}"
    );
    // After the front one's: the middle one (asked first from the front) and not the moving
    // one, which fits there alone (it may go ahead once due).
    rig.area = Some(reads[2] + reads[1] + reads[0] / 2);
    let (still, _) = rig.frame_kept(&mut kept);
    assert!(still.is_empty(), "{still:?}");
    let moving = window(60);
    for step in 1..=12u32 {
        rig.move_window(0, 20.0 + 3.0 * f64::from(step), 20.0);
        let (ops, _) = rig.frame_kept(&mut kept);
        assert!(
            !blurred_windows(&rig, &ops).contains(&moving),
            "step {step}: it does not blur while it moves: {ops:?}"
        );
        assert!(
            drawn_in(&ops).is_empty()
                || !kept_in(&ops).iter().any(|(_, _, served)| served.is_some()),
            "step {step}: no kept blur of its new place: {ops:?}"
        );
    }
    let mut blurred = false;
    let mut attempts = 0;
    loop {
        let (ops, redraw) = rig.frame_kept(&mut kept);
        blurred |= blurred_windows(&rig, &ops).contains(&moving);
        if !redraw {
            break;
        }
        attempts += 1;
        assert!(
            attempts <= REFRESH_AFTER_FRAMES + 3,
            "no end: still stale {:?}",
            rig.renderer.stale_glasses()
        );
    }
    assert!(blurred, "once it stopped it blurred again");
    assert!(rig.renderer.stale_glasses().is_empty(), "none stale");
    let (idle, redraw) = rig.frame_kept(&mut kept);
    assert!(idle.is_empty() && !redraw, "idle: {idle:?}");
}

// ---- L2: a glass fx draws mapped (judgment-log 136) ----

/// The regions of the glasses a frame blurred anew, in its order.
fn blurred_regions(ops: &[RecordedOp]) -> Vec<Rectangle<i32, Physical>> {
    ops.iter()
        .filter_map(|op| match op {
            RecordedOp::Glass { glass, .. } => Some(glass.region),
            _ => None,
        })
        .collect()
}

/// Judgment-log 136 (J-10218, J-10226): a glass fx draws mapped blurs anew, where it is drawn,
/// in each frame its map changes (its commit carries where it is drawn, so Smithay asks it to
/// capture), and in no other: under a still map a change above it alone draws the blur it
/// made, and a change below within its reach blurs it again.
#[test]
fn a_mapped_glass_blurs_anew_each_frame_its_map_changes_and_reuses_while_still() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    // Over its bar where fx draws it, above its client.
    let over = rect(100, 50, 12, 12);
    rig.occluder = Some(Part::new(over, Color32F::new(0.0, 1.0, 0.0, 1.0)));
    let at = |step: u32| {
        let s = f64::from(step);
        zoomed(outer, 0.85 + 0.05 * s, 4.0 * s, 3.0 * s)
    };
    let mut last = HashMap::new();
    for step in 0..3 {
        rig.maps.insert(
            window(1),
            GlassMap {
                map: at(step).homography(),
                alpha: 1.0,
            },
        );
        let ops = rig.frame();
        assert_eq!(
            blurred_regions(&ops),
            [mapped_region(outer, &at(step))],
            "step {step}: it blurs anew where it is drawn: {ops:?}"
        );
        last = blurred_in(&ops);
    }
    let still = rig.frame();
    assert!(glasses_in(&still).is_empty(), "a still frame: {still:?}");
    let occluder = rig.occluder.as_mut().expect("the occluder");
    occluder.at = rect(over.loc.x, over.loc.y, 6, 6);
    occluder.commit.increment();
    let above = rig.frame();
    assert!(
        glasses_in(&above).is_empty(),
        "a change above it alone: {above:?}"
    );
    assert_eq!(drawn_in(&above), serials(&last), "the blur it made");
    let region = mapped_region(outer, &at(2));
    rig.move_below(rect(
        region.loc.x + region.size.w + reach(8.0) / 2,
        region.loc.y + 20,
        4,
        4,
    ));
    let below = rig.frame();
    assert_eq!(
        blurred_regions(&below),
        [region],
        "a change below within its reach: {below:?}"
    );
}

/// Judgment-log 136 (J-10218, J-10229): a glass fx draws mapped that moved past the output's
/// blur area has no kept blur of where it is drawn now: it asks for one of its new region, is
/// served none and draws nothing in that frame, and its tint is drawn.
#[test]
fn a_moving_mapped_glass_past_the_area_draws_its_tints_alone() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    rig.maps.insert(
        window(1),
        GlassMap {
            map: zoomed(outer, 0.85, 0.0, 0.0).homography(),
            alpha: 1.0,
        },
    );
    assert!(
        !blurred_in(&rig.frame()).is_empty(),
        "the first frame blurs"
    );
    rig.area = Some(1);
    let moved = zoomed(outer, 0.9, 6.0, 4.0);
    rig.maps.insert(
        window(1),
        GlassMap {
            map: moved.homography(),
            alpha: 1.0,
        },
    );
    let ops = rig.frame();
    let asked: Vec<(Rectangle<i32, Physical>, Option<u64>)> = ops
        .iter()
        .filter_map(|op| match op {
            RecordedOp::GlassKept {
                glass, backdrop, ..
            } => Some((glass.region, *backdrop)),
            _ => None,
        })
        .collect();
    assert_eq!(
        asked,
        [(mapped_region(outer, &moved), None)],
        "a kept blur of where it is drawn asked for, none served: {ops:?}"
    );
    assert!(
        glasses_in(&ops).is_empty(),
        "it does not blur anew: {ops:?}"
    );
    assert_eq!(drawn_in(&ops), Vec::<u64>::new(), "{ops:?}");
    assert!(
        ops.iter().any(|op| matches!(op, RecordedOp::Sdf { .. })),
        "its tint: {ops:?}"
    );
}

/// Judgment-log 136 (J-10229, J-10232, J-10235): the glass of a window fx draws faded where it
/// rests (the opacity's wheel, the fast switcher's dimming: the identity map at 0.5) blurs at
/// its alpha and is a still glass as a resting one is: a frame where nothing changes draws its
/// blur without a new one, a change below it within its reach blurs it again, and past the
/// output's blur area a change below draws the blur it kept (the same region and filter), not
/// its tint alone.
#[test]
fn a_still_faded_glass_keeps_its_blur_as_a_resting_one() {
    let scene = decoration(glass(8.0), Style::default());
    let place = place_at(window(1), 40.0, 40.0);
    let outer = place.rect(scene.outer());
    let mut rig = Rig::new(vec![(scene, place)]);
    rig.maps.insert(
        window(1),
        GlassMap {
            map: Homography::identity(),
            alpha: 0.5,
        },
    );
    let first = rig.frame();
    let multiplies: Vec<[f32; 4]> = first
        .iter()
        .filter_map(|op| match op {
            RecordedOp::Glass { glass, .. } => Some(glass.multiply),
            _ => None,
        })
        .collect();
    assert_eq!(
        multiplies,
        [[0.5; 4]],
        "it blurs at its alpha (its opacity 1 × 0.5): {first:?}"
    );
    let still = rig.frame();
    assert!(glasses_in(&still).is_empty(), "nothing changed: {still:?}");
    // Just right of the box, within the blur's reach.
    let x = outer.right() as i32 + reach(8.0) / 2;
    rig.move_below(rect(x, 60, 4, 4));
    let below = rig.frame();
    let blurred = blurred_in(&below);
    assert_eq!(blurred.len(), 1, "a change below blurs it again: {below:?}");
    rig.area = Some(1);
    rig.move_below(rect(x, 80, 4, 4));
    let past = rig.frame();
    assert!(
        glasses_in(&past).is_empty(),
        "past the area it does not blur anew: {past:?}"
    );
    let kept = kept_in(&past);
    assert_eq!(kept.len(), 1, "{past:?}");
    let (id, changed_below, served) = kept[0];
    assert!(changed_below, "asked to capture: {kept:?}");
    assert_eq!(served, blurred.get(&id).copied(), "the blur it made");
    assert_eq!(drawn_in(&past), serials(&blurred), "drawn: {past:?}");
}

/// Three windows of tiny glass decorations, their reads apart (from the back: the lowest, the
/// middle one, the front one), their clients translucent; each glass's read.
fn three_tiny_glasses() -> (Rig, Vec<u64>) {
    let tiny = decoration_sized(glass(8.0), Style::default(), 60, 40);
    let places = [
        place_at(window(80), 20.0, 20.0),
        place_at(window(81), 20.0, 200.0),
        place_at(window(82), 300.0, 200.0),
    ];
    let reads: Vec<u64> = places
        .iter()
        .map(|place| {
            let mut frame = AeroFrame::new(OUTPUT.into(), true);
            let pieces = pieces_for(&mut frame, &tiny, place);
            glasses_of(&pieces).map(|g| g.read_area()).sum::<u64>()
        })
        .collect();
    let mut rig = Rig::new(places.iter().map(|p| (tiny.clone(), *p)).collect());
    for (_, _, client) in &mut rig.windows {
        client.color = Color32F::new(0.1, 0.15, 0.2, 0.5);
    }
    rig.below.at = rect(200, 130, 8, 8);
    (rig, reads)
}

/// Judgment-log 136 (the review's m1): the blur of a glass fx draws mapped is kept apart from
/// the blur its resting glass keeps. Of three windows, the lowest's glass past the area (after
/// the front and middle ones'), dimmed as the fast switcher dims it and the middle one (the
/// identity map at 0.7), has no kept blur of its dimmed look and blurs dimmed in turn once its
/// wait is over; once the switcher lets go, its resting glass, past the area again, draws the
/// blur it made before the dimming at once (Smithay asks it to capture: a new element), not
/// its tints alone.
#[test]
fn a_dimmed_glass_s_blur_leaves_the_blur_its_resting_glass_kept() {
    let (mut rig, reads) = three_tiny_glasses();
    let (lowest, middle) = (window(80), window(81));
    let mut kept = KeptGlasses::default();
    let (first, _) = rig.frame_kept(&mut kept);
    let (scene, place, _) = &rig.windows[0];
    let resting = ids_of(scene, place);
    let outer = place.rect(scene.outer());
    let made = blurred_in(&first);
    let before: Vec<u64> = resting
        .iter()
        .map(|id| *made.get(id).expect("the first frame blurs the lowest"))
        .collect();
    rig.area = Some(reads[2] + reads[1] + reads[0] / 2);
    let (still, _) = rig.frame_kept(&mut kept);
    assert!(still.is_empty(), "{still:?}");
    let dimmed = GlassMap {
        map: Homography::identity(),
        alpha: 0.7,
    };
    rig.maps.insert(lowest, dimmed);
    rig.maps.insert(middle, dimmed);
    let lowest_box = rect(
        outer.left() as i32,
        outer.top() as i32,
        outer.width() as i32,
        outer.height() as i32,
    );
    let mut blurred_dimmed = false;
    for _ in 0..REFRESH_AFTER_FRAMES + 3 {
        let (ops, _) = rig.frame_kept(&mut kept);
        blurred_dimmed |= ops.iter().any(|op| {
            matches!(op, RecordedOp::Glass { glass, .. }
                if glass.multiply[3] < 0.9 && glass.region.overlaps(lowest_box))
        });
    }
    assert!(blurred_dimmed, "the lowest blurred dimmed in turn");
    rig.maps.clear();
    let (back, _) = rig.frame_kept(&mut kept);
    let served: Vec<Option<u64>> = kept_in(&back)
        .into_iter()
        .filter(|(id, _, _)| resting.contains(id))
        .map(|(_, _, served)| served)
        .collect();
    assert_eq!(
        served,
        before.iter().copied().map(Some).collect::<Vec<_>>(),
        "its resting glass is served the blur it made before the dimming: {back:?}"
    );
    let drawn = drawn_in(&back);
    for serial in &before {
        assert!(drawn.contains(serial), "drawn: {back:?}");
    }
}

/// Judgment-log 136 (the review's I3): once fx stops drawing a window mapped, its output goes
/// idle. Of three windows, the lowest's glass, zoomed and moving where only the front window's
/// glass fits (its tints alone, stale: none of its new looks has a kept blur), then at rest
/// with room after the front one's: within K + 4 attempts no glass is asked to blur again, no
/// redraw is asked, the next frame draws nothing, and none of the resting glasses is stale (a
/// blur the moving glass left stale asks for no frame).
#[test]
fn once_a_mapped_glass_rests_its_output_goes_idle() {
    let (mut rig, reads) = three_tiny_glasses();
    let lowest = window(80);
    let mut kept = KeptGlasses::default();
    let (first, _) = rig.frame_kept(&mut kept);
    assert_eq!(
        blurred_windows(&rig, &first).len(),
        3,
        "all blur: {first:?}"
    );
    let (scene, place, _) = &rig.windows[0];
    let outer = place.rect(scene.outer());
    rig.area = Some(reads[2] + 1);
    for step in 0..4u32 {
        let s = f64::from(step);
        rig.maps.insert(
            lowest,
            GlassMap {
                map: zoomed(outer, 0.9 + 0.02 * s, 3.0 * s, 2.0 * s).homography(),
                alpha: 1.0,
            },
        );
        let (ops, _) = rig.frame_kept(&mut kept);
        assert!(
            glasses_in(&ops).is_empty(),
            "step {step}: none blurs past the area: {ops:?}"
        );
    }
    rig.maps.clear();
    rig.area = Some(reads[2] + reads[1] + reads[0] / 2);
    let mut attempts = 0;
    loop {
        let (_, redraw) = rig.frame_kept(&mut kept);
        if !redraw {
            break;
        }
        attempts += 1;
        assert!(
            attempts <= REFRESH_AFTER_FRAMES + 4,
            "no end: still stale {:?}",
            rig.renderer.stale_glasses()
        );
    }
    let (idle, redraw) = rig.frame_kept(&mut kept);
    assert!(idle.is_empty() && !redraw, "idle: {idle:?}");
    let resting: Vec<u64> = rig
        .windows
        .iter()
        .flat_map(|(scene, place, _)| ids_of(scene, place))
        .collect();
    let stale = rig.renderer.stale_glasses();
    assert!(
        stale.iter().all(|(id, _)| !resting.contains(id)),
        "no resting glass stale: {stale:?}"
    );
}

/// G6: the app's side answering a shader fill with a cache (its texture of 32×24, a fill that
/// reads the backdrop when `live`).
struct ShaderDraw {
    inner: AeroDraw,
    cache: Option<RecordingTexture>,
    live: bool,
    asked: Vec<(u32, u32)>,
}

impl UiDraw<RecordingTexture> for ShaderDraw {
    fn shape_color(&self, color: Color, opacity: f32, tint: Color) -> Color32F {
        self.inner.shape_color(color, opacity, tint)
    }
    fn texture_tint(&self, opacity: f32, tint: Color) -> [f32; 4] {
        self.inner.texture_tint(opacity, tint)
    }
    fn text(&mut self, run: &UiTextRun<'_>) -> Option<UiTextBands<RecordingTexture>> {
        self.inner.text(run)
    }
    fn image(&mut self, key: &[u8]) -> Option<UiImage<RecordingTexture>> {
        self.inner.image(key)
    }
    fn shader_fill(
        &mut self,
        run: &crate::elements::ui::UiShaderFillRun<'_>,
    ) -> Option<crate::elements::ui::UiShaderCache<RecordingTexture>> {
        self.asked.push(run.physical);
        let texture = self.cache.clone()?;
        Some(crate::elements::ui::UiShaderCache {
            texture,
            size: run.physical,
            commit: 7,
            live: self.live.then(|| koke_render::UserFillDraw {
                pipeline: koke_render::UserDrawKey {
                    shader: [1; 32],
                    vertex: koke_render::UserVertex::Plane,
                },
                size: [run.physical.0 as f32, run.physical.1 as f32, 1.0, 1.0],
                time: 0.0,
                scale: run.scale,
                state: 0,
                values: koke_render::ops::UserValues::packed(
                    &[],
                    &[],
                    koke_render::UserVertex::Plane,
                )
                .unwrap(),
            }),
        })
    }
}

/// G6: a node filled by a shader draws its cache as an image fixed to the node, stretched
/// over its box at the item's opacity; without a cache it draws nothing (the fallback). A
/// fill that reads the backdrop fills its cache first, in the frame's order, from the copy
/// under the node's box.
#[test]
fn a_shader_fill_draws_its_cache_as_the_nodes_image() {
    let shader = Style {
        fill: Some(Fill::Shader(koke_ui::ShaderFill {
            key: vec![1; 32],
            params: vec![0.5],
            animated: false,
        })),
        opacity: Some(0.5),
        ..Style::default()
    };
    let scene = decoration(Style::default(), shader);
    let place = place_at(window(1), 20.0, 30.0);
    let mut ids = UiElementIds::default();
    let mut none = ShaderDraw {
        inner: AeroDraw::new(None),
        cache: None,
        live: false,
        asked: Vec::new(),
    };
    let elements = scene_elements::<RecordingRenderer>(&scene, &place, &mut none, &mut ids);
    assert!(aero_of(&elements).is_empty(), "no cache: nothing drawn");
    assert_eq!(none.asked.len(), 1, "the bar's fill asked once");

    for live in [false, true] {
        let mut renderer = RecordingRenderer::new();
        let cache = renderer
            .import_memory(&[0; 64], Fourcc::Abgr8888, (4, 4).into(), false)
            .expect("a texture");
        let mut draw = ShaderDraw {
            inner: AeroDraw::new(None),
            cache: Some(cache.clone()),
            live,
            asked: Vec::new(),
        };
        let elements = scene_elements::<RecordingRenderer>(&scene, &place, &mut draw, &mut ids);
        let size = draw.asked[0];
        let frames = render(elements, &mut renderer);
        let ops = &frames[0];
        let fill = ops
            .iter()
            .position(|op| matches!(op, RecordedOp::Fill { .. }))
            .expect("the fill");
        match &ops[fill] {
            RecordedOp::Fill {
                paint:
                    RecordedFill::Image {
                        texture,
                        src,
                        copy,
                        tile,
                        tint,
                        ..
                    },
                area,
                ..
            } => {
                assert_eq!(*texture, cache);
                assert_eq!(
                    (src.size.w, src.size.h),
                    (f64::from(size.0), f64::from(size.1))
                );
                assert_eq!(*copy, area.rect, "stretched over the node's box");
                assert!(!tile);
                assert_eq!(*tint, [0.5; 4]);
            }
            other => panic!("{other:?}"),
        }
        let filled = ops
            .iter()
            .position(|op| matches!(op, RecordedOp::UserFill { .. }));
        if live {
            let at = filled.expect("the live fill");
            assert!(at < fill, "filled before it is drawn");
            let RecordedOp::UserFill {
                target, backdrop, ..
            } = &ops[at]
            else {
                unreachable!()
            };
            assert_eq!(*target, cache);
            assert_eq!(
                (backdrop.size.w, backdrop.size.h),
                (size.0 as i32, size.1 as i32),
                "the copy under the node's box"
            );
        } else {
            assert!(
                filled.is_none(),
                "a cached fill is filled by the app's queue"
            );
        }
    }
}
