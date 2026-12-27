// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{Affine2, Projective};

use super::*;

const WIDTH: f64 = 400.0;
const HEIGHT: f64 = 300.0;

type Map = Homography<OutputPhysical, OutputPhysical>;

/// How the eye, 700 px away, sees a face as large as the output turned by `turn` about its
/// vertical middle, tilted by `tilt` and moved `back`.
fn eye(turn: f64, tilt: f64, back: f64) -> Projective<OutputPhysical, OutputPhysical> {
    let (w, h) = (WIDTH / 2.0, HEIGHT / 2.0);
    Projective::translation(-w, -h, 0.0)
        .then(&Projective::rotation_y(turn))
        .then(&Projective::rotation_x(tilt))
        .then(&Projective::translation(0.0, 0.0, -back))
        .then(&Projective::perspective(700.0))
        .then(&Projective::translation(w, h, 0.0))
}

/// A face of `strips` strips, each line `depth(x)` before the flat face's plane, `x` from −1
/// at its left edge to 1 at its right one; its light falls towards its edges.
fn face(
    seen: &Projective<OutputPhysical, OutputPhysical>,
    strips: usize,
    depth: impl Fn(f64) -> f64,
) -> Option<Fold> {
    let [x, y, _, w] = seen.rows();
    let lines = (0..=strips)
        .map(|i| {
            let x_on_face = WIDTH * i as f64 / strips as f64;
            let across = 2.0 * x_on_face / WIDTH - 1.0;
            FoldLine {
                x: x_on_face,
                top: [x, y, w].map(|row| row[0] * x_on_face + row[2] * depth(across) + row[3]),
                light: 1.0 - 0.5 * across * across,
            }
        })
        .collect();
    Fold::new(lines, [x, y, w].map(|row| row[1]), HEIGHT)
}

fn bulging(across: f64) -> f64 {
    90.0 * (1.0 - across * across)
}

fn rect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, OutputPhysical> {
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

/// How many of `pieces` have `p` inside.
fn over(pieces: &[Piece], p: Point<f64, OutputPhysical>) -> usize {
    (pieces.iter())
        .filter(|piece| {
            let [a, b, d, c] = (piece.part).map(|corner| piece.map.map(corner).expect("seen"));
            let side = |p1: Point<f64, _>, p2: Point<f64, _>| {
                (p2.x() - p1.x()) * (p.y() - p1.y()) - (p2.y() - p1.y()) * (p.x() - p1.x())
            };
            let sides = [side(a, b), side(b, c), side(c, d), side(d, a)];
            sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
        })
        .count()
}

/// Points all over the output and around it, on no line of a face.
fn points() -> impl Iterator<Item = Point<f64, OutputPhysical>> {
    (-20..120).flat_map(|i| {
        (-20..120).map(move |j| Point::new(f64::from(i) * 4.013, f64::from(j) * 3.017))
    })
}

/// A flat face cut in strips is the plane it was: seen where that is, in pieces that leave
/// nothing out and lie on each other nowhere.
#[test]
fn a_flat_face_in_strips_is_its_plane() {
    let seen = eye(0.6, -0.4, 200.0);
    let whole: Map = seen.plane();
    let fold = face(&seen, 7, |_| 0.0).expect("seen");
    let window = rect(60.0, 40.0, 310.0, 250.0);
    let drawn = fold.part(window).expect("on the face");
    assert_eq!(drawn, window);
    let pieces = fold.pieces(drawn, &Homography::identity());
    let back = whole.inverse().expect("inverts");
    let mut inside = 0;
    for p in points() {
        let q = back.map(p).expect("in front");
        let on_face = rect(0.0, 0.0, WIDTH, HEIGHT).contains_point(q);
        match fold.at(p) {
            Some(at) => assert!(
                on_face && (at.x() - q.x()).hypot(at.y() - q.y()) < 1e-6,
                "{at:?}"
            ),
            None => assert!(!on_face, "{p:?}"),
        }
        if window.contains_point(q) {
            assert_eq!(over(&pieces, p), 1, "{p:?}");
            inside += 1;
        } else {
            assert!(over(&pieces, p) <= 1, "{p:?}");
        }
    }
    assert!(inside > 1000, "{inside}");
}

/// Every pixel that an edge of what is drawn covers has its middle in a piece: one next to a
/// window's edges, and next to the outline of all that is seen of the face, however steeply
/// the eye sees its last strip there. Only at the ends of a strip hardly a pixel across, where
/// a pixel is longer than [`Fold::past`], they may be cut short.
#[test]
fn the_pieces_reach_a_pixel_past_what_they_draw() {
    let window = rect(60.0, 40.0, 310.0, 250.0);
    let whole = rect(0.0, 0.0, WIDTH, HEIGHT);
    let tilts = [0.0, 0.2, -0.5, 0.785];
    let poses = tilts.map(|tilt| (0..30).map(move |i| (f64::from(i) * 0.062 - 0.9, tilt)));
    let mut ends_early = 0;
    for (turn, tilt) in poses.into_iter().flatten() {
        let fold = face(&eye(turn, tilt, 100.0), 9, bulging).expect("before the eye");
        ends_early += usize::from(fold.is_seen() && fold.seen != (0..9));
        for drawn in [window, whole] {
            let Some(drawn) = fold.part(drawn) else {
                continue;
            };
            let pieces = fold.pieces(drawn, &Homography::identity());
            let margins = fold.margins(drawn);
            let on_edges = (0..=20).flat_map(|i| {
                let t = f64::from(i) / 20.0;
                let x = drawn.left() + drawn.width() * t;
                let y = drawn.top() + drawn.height() * t;
                [
                    (x, drawn.top()),
                    (x, drawn.bottom()),
                    (drawn.left(), y),
                    (drawn.right(), y),
                ]
            });
            for (x, y) in on_edges {
                let mut strips = fold.strips.iter().zip(fold.lines.windows(2));
                let at = strips.position(|(strip, ends)| {
                    strip.is_some() && (ends[0].x..=ends[1].x).contains(&x)
                });
                let at = at.expect("seen");
                let map = fold.strips[at].expect("seen").map;
                let beside = &margins[at.saturating_sub(1)..(at + 2).min(margins.len())];
                let down = beside.iter().map(|m| m[1]).fold(0.0, f64::max);
                let from_end = (y - drawn.top()).min(drawn.bottom() - y);
                if down > Fold::past(HEIGHT) && from_end < down {
                    continue;
                }
                let p = map.map(Point::new(x, y)).expect("seen");
                for i in 0..8 {
                    let (s, c) = (f64::from(i) * std::f64::consts::TAU / 8.0).sin_cos();
                    let near = Point::new(p.x() + 0.8 * c, p.y() + 0.8 * s);
                    assert!(
                        over(&pieces, near) >= 1,
                        "turned {turn}, tilted {tilt}: ({x}, {y}) towards {i}"
                    );
                }
            }
        }
    }
    assert!(ends_early > 20, "{ends_early}");
}

/// A face that bulges towards the eye, turned far away: the strips past its brow show their
/// backs, are neither drawn nor hit, and what lies there is cut at the brow.
#[test]
fn strips_that_turn_their_backs_are_not_seen() {
    let fold = face(&eye(1.1, 0.0, 300.0), 16, bulging).expect("it is before the eye");
    assert_eq!(fold.seen.start, 0);
    let brow = fold.lines[fold.seen.end].x;
    assert!(brow < WIDTH, "{brow}");
    assert_eq!(
        fold.part(rect(-10.0, -10.0, 500.0, 500.0)),
        Some(rect(0.0, 0.0, brow, HEIGHT))
    );
    assert_eq!(fold.part(rect(brow + 1.0, 10.0, WIDTH, 20.0)), None);
    for p in points() {
        assert!(fold.at(p).is_none_or(|at| at.x() <= brow), "{p:?}");
    }
    let behind = face(&eye(3.0, 0.0, 300.0), 16, bulging).expect("it is before the eye");
    assert!(fold.is_seen() && !behind.is_seen());
    assert_eq!(behind.part(rect(0.0, 0.0, WIDTH, HEIGHT)), None);
}

/// A window with a turn of its own lies on the bent face as it did on the flat one: each of
/// its points where the face has it, none past the face's edges.
#[test]
fn a_turned_window_bends_with_the_face() {
    let fold = face(&eye(0.4, -0.3, 150.0), 9, bulging).expect("seen");
    let window = rect(210.0, 60.0, 390.0, 220.0);
    let slanted = Projective::translation(-300.0, -140.0, 0.0)
        .then(&Projective::rotation_y(0.7))
        .then(&Projective::rotation_z(0.5))
        .then(&Projective::perspective(900.0))
        .then(&Projective::translation(300.0, 140.0, 0.0))
        .plane();
    let turned: Map = Affine2::rotation(0.4)
        .about(Point::new(380.0, 140.0))
        .homography();
    for turn in [slanted, turned] {
        let pieces = fold.pieces(window, &turn);
        let back = turn.inverse().expect("inverts");
        let (mut inside, mut cut) = (0, 0);
        for p in points() {
            let count = over(&pieces, p);
            let on_window = fold.at(p).and_then(|q| back.map(q).ok());
            if on_window.is_some_and(|q| window.contains_point(q)) {
                assert_eq!(count, 1, "{p:?}");
                let piece = pieces.iter().find(|piece| over(&[**piece], p) == 1);
                let map = piece.expect("the piece").map.inverse().expect("inverts");
                let (a, b) = (map.map(p).expect("seen"), on_window.expect("on it"));
                assert!((a.x() - b.x()).hypot(a.y() - b.y()) < 1e-6, "{a:?} {b:?}");
                inside += 1;
            }
            if fold.at(p).is_none() {
                assert_eq!(count, 0, "past the face: {p:?}");
                cut += 1;
            }
        }
        assert!(inside > 300 && cut > 300, "{inside} {cut}");
    }
}

/// A face that comes behind the eye has no bent form.
#[test]
fn a_face_behind_the_eye_is_refused() {
    assert_eq!(face(&eye(0.0, 0.0, -650.0), 5, bulging), None);
    assert_eq!(face(&eye(0.0, 0.0, f64::NAN), 5, bulging), None);
}

/// The shades take the face from its brightest line's light to every line's.
#[test]
fn shades_give_each_line_its_light() {
    let fold = face(&eye(0.3, 0.0, 100.0), 20, bulging).expect("seen");
    assert_eq!(fold.brightest(), 1.0);
    let shades = fold.shades(0.5);
    let strips: usize = shades.iter().map(|shade| shade.pieces.len()).sum();
    assert_eq!((shades.len(), strips), (3, 20));
    for shade in &shades {
        let GradientLine::Linear { from, to } = shade.gradient.line else {
            panic!("{shade:?}");
        };
        assert!(shade.gradient.stops.len() <= Gradient::MAX_STOPS);
        for (offset, [r, g, b, alpha]) in &shade.gradient.stops {
            let x = from.x() + (to.x() - from.x()) * f64::from(*offset);
            let across = 2.0 * x / WIDTH - 1.0;
            assert_eq!([*r, *g, *b], [0.0; 3]);
            assert!(
                (f64::from(*alpha) - 0.5 * 0.5 * across * across).abs() < 1e-6,
                "{x}: {alpha}"
            );
        }
        let ends = (shade.pieces.first()).zip(shade.pieces.last());
        let (first, last) = ends.expect("pieces");
        assert!(first.part[0].x() <= from.x() && last.part[1].x() >= to.x());
    }

    let lines = (fold.lines.iter()).map(|line| FoldLine {
        light: 0.7,
        ..*line
    });
    let [x, y, _, w] = eye(0.3, 0.0, 100.0).rows();
    let even = Fold::new(lines.collect(), [x, y, w].map(|row| row[1]), HEIGHT).expect("seen");
    assert_eq!(even.shades(1.0), Vec::new(), "as bright all over");
}
