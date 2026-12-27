// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of what is left of a box around the client's hole under an effect's map: every pixel
//! outside the hole is drawn once, and none on the hole's edge shows what lies behind.

use koke_geom::Affine2;

use super::*;
use crate::elements::commit::oracle::{Moved, assert_drawn_bits};

fn part(left: f64, top: f64, right: f64, bottom: f64) -> Part {
    Rect::from_edges(left, top, right, bottom).expect("a rectangle")
}

/// A window's frame, its client's hole in it, and what is left, as `pieces` cuts it: above and
/// below the hole, then beside it.
fn framed() -> (Part, Part, Vec<Part>) {
    let (whole, hole) = (
        part(20.0, 30.0, 140.0, 120.0),
        part(24.0, 50.0, 136.0, 116.0),
    );
    let left = vec![
        part(20.0, 30.0, 140.0, 50.0),
        part(20.0, 116.0, 140.0, 120.0),
        part(20.0, 50.0, 24.0, 116.0),
        part(136.0, 50.0, 140.0, 116.0),
    ];
    (whole, hole, left)
}

fn boxes(cuts: Option<Cuts>) -> Vec<Part> {
    match cuts.expect("drawn") {
        Cuts::Boxes(boxes) => boxes.to_vec(),
        Cuts::Pieces(pieces) => panic!("upright: {pieces:?}"),
    }
}

fn pieces(cuts: Option<Cuts>) -> Vec<Piece> {
    match cuts.expect("drawn") {
        Cuts::Pieces(pieces) => pieces.to_vec(),
        Cuts::Boxes(boxes) => panic!("in pieces: {boxes:?}"),
    }
}

fn holds(r: &Part, p: Point<f64, OutputPhysical>) -> bool {
    (r.left()..r.right()).contains(&p.x()) && (r.top()..r.bottom()).contains(&p.y())
}

/// How far `p` lies within the hole, in the output's px under `map`; below 0 outside it.
fn within(hole: &Part, map: &Map, p: Point<f64, OutputPhysical>) -> f64 {
    let [across, down] = pixel(map, p);
    let x = (p.x() - hole.left()).min(hole.right() - p.x()) / across;
    let y = (p.y() - hole.top()).min(hole.bottom() - p.y()) / down;
    x.min(y)
}

/// The middles of the output's pixels that lie in `whole` under `map`, as points of the box.
fn middles(whole: &Part, map: &Map) -> Vec<Point<f64, OutputPhysical>> {
    let there = map.project(*whole).expect("in front").bounds();
    let back = map.inverse().expect("not folded");
    let px =
        |from: f64, to: f64| (from.floor() as i32..to.ceil() as i32).map(|v| f64::from(v) + 0.5);
    px(there.top(), there.bottom())
        .flat_map(|y| px(there.left(), there.right()).map(move |x| Point::new(x, y)))
        .filter_map(|p| back.map(p).ok())
        .filter(|p| holds(whole, *p))
        .collect()
}

#[test]
fn upright_parts_draw_every_pixel_the_client_does_not_cover_whole_once() {
    let (whole, hole, left) = framed();
    let all: Rc<[Part]> = left.into();
    for scale in [0.61, 0.85, 1.0, 1.37] {
        for by in [0.0, 0.25, 0.5, 0.75, -3.3] {
            let map = Affine2::scaling(scale, scale).then(&Affine2::translation(by, by));
            let map = map.homography();
            let together = boxes(Cuts::Boxes(all.clone()).under(&whole, &map));
            let apart = Cut::each(all.clone()).flat_map(|cut| boxes(cut.under(&whole, &map)));
            assert_eq!(
                apart.collect::<Vec<_>>(),
                together,
                "each as beside the others"
            );
            for p in middles(&whole, &map) {
                let drawn = together.iter().filter(|r| holds(r, p)).count();
                let covered = within(&hole, &map, p);
                assert!(drawn <= 1, "{scale} {by}: {p:?} drawn {drawn} times");
                assert!(
                    drawn == 1 || covered >= 0.5 - 1e-2,
                    "{scale} {by}: {p:?} left out, {covered} px within the client"
                );
            }
        }
    }
}

#[test]
fn turned_and_tilted_parts_meet_and_reach_half_a_pixel_under_the_client() {
    let (whole, hole, left) = framed();
    let about = |turn: Map| {
        let to = Affine2::translation(-80.0, -75.0).homography();
        to.then(&turn)
            .then(&Affine2::translation(200.0, 150.0).homography())
    };
    let tilted = Homography::from_rows([[0.9, 0.05, 0.0], [0.0, 1.0, 0.0], [0.0015, 0.001, 1.0]]);
    let turns = [0.02, 0.7, 2.0].map(|by| Affine2::rotation(by).homography());
    for turn in turns.into_iter().chain([tilted]) {
        let map = about(turn);
        let made = pieces(Cuts::Boxes(left.clone().into()).under(&whole, &map));
        let drawn: Vec<Part> = (made.iter())
            .map(|piece| {
                assert_eq!(piece.map, map);
                let [from, .., to] = piece.part;
                part(from.x(), from.y(), to.x(), to.y())
            })
            .collect();
        for p in middles(&whole, &map) {
            let times = drawn.iter().filter(|r| holds(r, p)).count();
            let covered = within(&hole, &map, p);
            assert!(times <= 1, "{p:?} drawn {times} times under {map:?}");
            assert!(
                times == 1 || covered >= 0.5 - 1e-2,
                "{p:?} left out, {covered} px within the client under {map:?}"
            );
        }
        // Past the box, for what its shape covers in part there.
        let most = drawn.iter().fold(f64::MIN, |most, r| most.max(r.right()));
        assert!(most > whole.right() + 1.0, "{most}");
        // Two that meet share their corners: none ends within another's side.
        for corner in made.iter().flat_map(|piece| piece.part) {
            for r in &drawn {
                let on_side = (corner.x() == r.left() || corner.x() == r.right())
                    && corner.y() > r.top()
                    && corner.y() < r.bottom();
                assert!(!on_side, "{corner:?} within a side of {r:?}");
            }
        }
    }
}

/// A box folded to a line, or behind the viewer, draws nothing; one in pieces already keeps them
/// under the next map.
#[test]
fn what_no_map_draws_is_nothing() {
    let (whole, _, left) = framed();
    let cuts = Cuts::Boxes(left.into());
    let folded = Affine2::<OutputPhysical>::scaling(1.0, 0.0).homography();
    assert_eq!(cuts.under(&whole, &folded), None);
    let behind = Homography::from_rows([[1.0, 0.1, 0.0], [0.1, 1.0, 0.0], [-0.05, 0.0, 1.0]]);
    assert_eq!(cuts.under(&whole, &behind), None);

    let turned = Affine2::rotation(0.3).homography();
    let moved = Affine2::translation(7.0, 9.0).homography();
    let once = cuts.under(&whole, &turned).expect("drawn");
    let twice = pieces(once.under(&whole, &moved));
    for (first, then) in pieces(Some(once)).iter().zip(&twice) {
        assert_eq!(then.part, first.part);
        assert_eq!(then.map, first.map.then(&moved));
    }
}

impl Moved for Cuts {
    fn sample() -> Self {
        Self::Boxes(vec![Part::sample()].into())
    }

    fn moved(&self) -> Vec<Self> {
        match self {
            Self::Boxes(parts) => (parts.to_vec().moved().into_iter())
                .map(|parts| Self::Boxes(parts.into()))
                .collect(),
            Self::Pieces(pieces) => (pieces.to_vec().moved().into_iter())
                .map(|pieces| Self::Pieces(pieces.into()))
                .collect(),
        }
    }
}

#[test]
fn the_commit_of_what_is_cut_takes_the_bits_of_its_parts() {
    assert_drawn_bits(&Cuts::sample());
    assert_drawn_bits(&Cuts::Pieces(vec![Piece::sample()].into()));
}
