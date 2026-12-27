// SPDX-License-Identifier: GPL-3.0-or-later
use std::f64::consts::TAU;

use koke_geom::{Homography, OutputPhysical, Point, Rect, Size};

use super::*;
use crate::app::overview::cube::prism::{AMBIENT, MAX_TILT, OPEN_BACK};

const FORMS: [Deform; 2] = [Deform::Cylinder, Deform::Star];

fn prism(faces: usize, w: f64, h: f64) -> Prism {
    Prism::new(faces, Size::new(w, h).expect("a size")).expect("a prism")
}

fn pose(spin: f64, tilt: f64, bend: f64) -> Pose {
    Pose {
        spin,
        tilt,
        back: OPEN_BACK,
        bend,
    }
}

/// What a ray from the eye through output point `(x, y)` meets first of `deform`'s faces from
/// before them: which face, and where on the flat face that lies; reckoned from the forms
/// alone, by walking along each.
fn met(
    prism: &Prism,
    pose: &Pose,
    deform: Deform,
    (x, y): (f64, f64),
) -> Option<(usize, [f64; 2])> {
    let (w, h, a) = (prism.size.w() / 2.0, prism.size.h() / 2.0, prism.apothem());
    // Untilted about the prism's middle: right, down, towards the eye.
    let untilt = |[x, y, z]: [f64; 3]| {
        let (s, c) = pose.tilt.sin_cos();
        [x, c * y + s * z, c * z - s * y]
    };
    let eye = untilt([0.0, 0.0, prism.eye() + a + pose.back * h]);
    let ray = untilt([(x - w) / prism.eye(), (y - h) / prism.eye(), -1.0]);
    let form = |u: f64| -> [f64; 2] {
        let flat = [w * u, a];
        let bent = match deform {
            Deform::None => flat,
            Deform::Cylinder => {
                let angle = u * std::f64::consts::PI / prism.faces as f64;
                let radius = (a * a + w * w).sqrt();
                [radius * angle.sin(), radius * angle.cos()]
            }
            Deform::Star => [w * u, a - 0.4 * a.min(w) * (1.0 - u * u)],
        };
        [0, 1].map(|i| flat[i] + (bent[i] - flat[i]) * pose.bend)
    };
    let mut first: Option<(f64, usize, [f64; 2])> = None;
    for index in 0..prism.faces {
        let (s, c) = (index as f64 * TAU / prism.faces as f64 + pose.spin).sin_cos();
        let turned = |[x, _, z]: [f64; 3]| [c * x - s * z, s * x + c * z];
        let (from, way) = (turned(eye), turned(ray));
        // Above 0 on one side of the ray.
        let side = |[px, pz]: [f64; 2]| (px - from[0]) * way[1] - (pz - from[1]) * way[0];
        const STEPS: usize = 200;
        for i in 0..STEPS {
            let at = |i: usize| 2.0 * i as f64 / STEPS as f64 - 1.0;
            let (p, q) = (form(at(i)), form(at(i + 1)));
            let (sp, sq) = (side(p), side(q));
            if sp.signum() == sq.signum() {
                continue;
            }
            // Its front is before it where its way goes right of the ray's.
            let front = (q[1] - p[1]) * way[0] - (q[0] - p[0]) * way[1] > 0.0;
            let part = sp / (sp - sq);
            let t = {
                let [px, pz] = [0, 1].map(|k| p[k] + (q[k] - p[k]) * part);
                ((px - from[0]) * way[0] + (pz - from[1]) * way[1])
                    / (way[0] * way[0] + way[1] * way[1])
            };
            let down = eye[1] + ray[1] * t;
            if !front || down.abs() > h || first.is_some_and(|(least, ..)| least <= t) {
                continue;
            }
            let u = at(i) + part * 2.0 / STEPS as f64;
            first = Some((t, index, [w * (u + 1.0), down + h]));
        }
    }
    first.map(|(_, index, at)| (index, at))
}

/// Every point of the output shows what a ray from the eye meets first, whatever the form, the
/// count of the faces and the pose: the strips are where the forms are, the backs are left
/// out, and the nearest face is told first. Within a few pixels of an edge another may be met.
#[test]
fn the_eye_sees_what_a_ray_meets_first() {
    let mut met_any = [0; 2];
    for faces in [2, 3, 4, 7] {
        let prism = prism(faces, 640.0, 400.0);
        for (which, deform) in FORMS.into_iter().enumerate() {
            for pose in [
                pose(0.0, 0.0, 1.0),
                pose(0.5, 0.2, 1.0),
                pose(0.8, -MAX_TILT, 1.0),
                pose(-1.9, MAX_TILT, 1.0),
                pose(2.6, -0.3, 0.4),
            ] {
                let Some(bent) = prism.bent(&pose, deform, true) else {
                    assert_eq!(
                        (faces, deform),
                        (2, Deform::Star),
                        "its faces have no depth"
                    );
                    continue;
                };
                for (i, j) in (0..32).flat_map(|i| (0..20).map(move |j| (i, j))) {
                    let at = (f64::from(i) * 20.0 + 9.3, f64::from(j) * 20.0 + 9.7);
                    let seen = |(x, y): (f64, f64)| {
                        let p = Point::new(x, y);
                        bent.iter().find_map(|b| Some((b.index, b.fold.at(p)?)))
                    };
                    let beside = |by: f64| {
                        [(-by, 0.0), (by, 0.0), (0.0, -by), (0.0, by)]
                            .map(|(dx, dy)| (at.0 + dx, at.1 + dy))
                    };
                    let met = |at| met(&prism, &pose, deform, at);
                    let (expected, seen_at) = (met(at), seen(at));
                    let what = format!("{deform:?} of {faces} {pose:?} at {at:?}");
                    if expected.map(|e| e.0) != seen_at.map(|s| s.0) {
                        let near_edge = beside(3.0).into_iter().any(|p| {
                            met(p).map(|m| m.0) != expected.map(|e| e.0)
                                || seen(p).map(|s| s.0) != seen_at.map(|s| s.0)
                        });
                        assert!(near_edge, "{what}: {expected:?} {seen_at:?}");
                        continue;
                    }
                    let Some(((_, [x, y]), (_, q))) = expected.zip(seen_at) else {
                        continue;
                    };
                    met_any[which] += 1;
                    let off = |to: [f64; 2]| (to[0] - x).hypot(to[1] - y);
                    // Where the eye grazes it, a pixel is long on the face.
                    let pixel = beside(1.0).into_iter().filter_map(met).map(|m| off(m.1));
                    let off = off([q.x(), q.y()]);
                    assert!(
                        off < 2.0 || off < pixel.fold(0.0, f64::max),
                        "{what}: {off}"
                    );
                }
            }
        }
    }
    assert!(met_any.iter().all(|&n| n > 1000), "{met_any:?}");
}

/// Hardly bent, the faces are the flat ones, where they are and as bright; not bent at all,
/// they are told flat.
#[test]
fn the_bend_starts_from_the_flat_faces() {
    let prism = prism(4, 3840.0, 2160.0);
    for spin in [0.0, 0.4, 0.9] {
        let standing = pose(spin, 0.3, 0.0);
        assert_eq!(prism.bent(&standing, Deform::Cylinder, true), None);
        let bending = Pose {
            bend: 1e-5,
            ..standing
        };
        assert_eq!(prism.bent(&bending, Deform::None, true), None);
        for deform in FORMS {
            let flat = prism.faces(&standing, true);
            let bent = prism.bent(&bending, deform, true).expect("bent");
            let order: Vec<usize> = flat.iter().map(|face| face.index).collect();
            assert!(bent.iter().map(|face| face.index).eq(order), "{bent:?}");
            for (bent, flat) in bent.iter().zip(&flat) {
                assert_eq!(bent.flat, Some(flat.brightness));
                assert!((bent.fold.brightest() - flat.brightness).abs() < 1e-4);
                for (x, y) in [(5.0, 5.0), (1700.0, 900.0), (3830.0, 2150.0)] {
                    let seen = flat.map.map(Point::new(x, y)).expect("seen");
                    let at = bent.fold.at(seen).expect("on the face");
                    assert!(
                        (at.x() - x).hypot(at.y() - y) < 0.1,
                        "{at:?} for ({x}, {y})"
                    );
                }
            }
        }
    }
}

/// The light at the left and the right edge of what is seen of `face`.
fn edge_light(face: &BentFace) -> [f64; 2] {
    let brightest = face.fold.brightest();
    let shades = face.fold.shades(1.0);
    let alpha = |stop: Option<&(f32, [f32; 4])>| f64::from(stop.expect("a stop").1[3]);
    let first = alpha(shades.first().expect("a shade").gradient.stops.first());
    let last = alpha(shades.last().expect("a shade").gradient.stops.last());
    [first, last].map(|dark| brightest * (1.0 - dark))
}

/// The light goes round a cylinder without a step from face to face, brightest where it is
/// square to the eye; without light every face is as bright all over.
#[test]
fn the_light_goes_smoothly_round_a_cylinder() {
    let prism = prism(6, 1000.0, 600.0);
    let bent = (prism.bent(&pose(0.3, 0.0, 1.0), Deform::Cylinder, true)).expect("bent");
    let face = |index: usize| bent.iter().find(|b| b.index == index).expect("seen");
    let (left, front, right) = (
        edge_light(face(5)),
        edge_light(face(0)),
        edge_light(face(1)),
    );
    assert!((left[1] - front[0]).abs() < 1e-6 && (front[1] - right[0]).abs() < 1e-6);
    assert!(face(0).fold.brightest() > 0.99);
    assert!(front[0] > 0.6 && right[0] < front[0], "{front:?} {right:?}");
    // Its brow, where it turns its back, is the darkest.
    assert!((right[1] - AMBIENT).abs() < 0.05, "{right:?}");

    let plain = (prism.bent(&pose(0.3, 0.0, 1.0), Deform::Cylinder, false)).expect("bent");
    for face in plain {
        assert_eq!(face.fold.brightest(), 1.0);
        assert!(face.fold.shades(1.0).is_empty());
    }
}

/// Every point of every bent face stays in front of the eye, as the flat faces' corners do, and
/// the eye outside the column: where the flat cube shows a face at any spin, so does the bent.
/// Where the eye has no way left to the middle of a face, the faces stay flat.
#[test]
fn every_bent_face_stays_in_front_of_the_eye() {
    let sizes = [(3840.0, 2160.0), (5120.0, 1440.0), (1080.0, 1920.0)];
    let counts = [3, 4, 5, 7, 11, 16];
    let mut near = 0;
    for ((w, h), faces) in (sizes.into_iter()).flat_map(|size| counts.map(|n| (size, n))) {
        let prism = prism(faces, w, h);
        for tilt in [-MAX_TILT, 0.0, MAX_TILT] {
            for back in [0.0, 1.0, OPEN_BACK] {
                let turned = |spin: f64| Pose {
                    back,
                    ..pose(spin, tilt, 1.0)
                };
                // On an edge, where the flat cube shows the least of itself.
                let shows = !prism.faces(&turned(prism.step() / 2.0), false).is_empty();
                let room = prism.room(&turned(0.0), Deform::Cylinder);
                near += usize::from(0.0 < room && room < 1.0);
                let usual = (w, h, faces) == (3840.0, 2160.0, 4);
                assert!(!usual || room >= 1.0, "4K, 4 workspaces: {room}");
                for (turn, deform) in (0..5).flat_map(|turn| FORMS.map(|deform| (turn, deform))) {
                    let pose = turned(f64::from(turn) * TAU / 5.0 + 0.1);
                    let bent = prism.bent(&pose, deform, false);
                    let what = format!("{deform:?} of {faces} {w}x{h} {pose:?}");
                    let Some(bent) = bent else {
                        assert!(deform == Deform::Cylinder && room == 0.0, "{what}: refused");
                        continue;
                    };
                    assert!(!shows || !bent.is_empty(), "{what}: nothing seen");
                }
            }
        }
    }
    assert!(near > 10, "the arcs that bend less: {near}");
}

/// A 4K output's faces are cut in some forty strips, which lie within half a pixel of the
/// form; a hardly bent face is one.
#[test]
fn a_face_has_as_many_strips_as_its_form_asks() {
    let prism = prism(4, 3840.0, 2160.0);
    for deform in FORMS {
        let sheet = |bend| Sheet::new(&prism, deform, bend).expect("bent");
        assert_eq!(sheet(1e-6).strips(), 1);
        let whole = sheet(1.0);
        let count = whole.strips();
        assert!((35..45).contains(&count), "{deform:?}: {count}");
        for i in 0..count {
            let at = |part: f64| whole.at(2.0 * (i as f64 + part) / count as f64 - 1.0).0;
            let (a, b, middle) = (at(0.0), at(1.0), at(0.5));
            let chord = [0, 1].map(|k| (a[k] + b[k]) / 2.0);
            let off = (middle[0] - chord[0]).hypot(middle[1] - chord[1]);
            assert!(off <= SAGITTA_PX * 1.01, "{deform:?} {i}: {off}");
        }
    }
}

/// The maps of a bent face's pieces take its contents where the eye sees them.
#[test]
fn what_lies_on_a_bent_face_is_drawn_where_it_is_seen() {
    let prism = prism(4, 640.0, 400.0);
    for deform in FORMS {
        let bent = prism
            .bent(&pose(0.4, 0.2, 1.0), deform, true)
            .expect("bent");
        let face = &bent[0].fold;
        let window = Rect::from_edges(100.0, 50.0, 400.0, 300.0).expect("a window");
        let pieces = face.pieces(
            window,
            &Homography::<OutputPhysical, OutputPhysical>::identity(),
        );
        assert!(pieces.len() > 3, "{deform:?}: {}", pieces.len());
        for piece in &pieces {
            let [a, _, _, d] = piece.part;
            let middle = Point::new((a.x() + d.x()) / 2.0, (a.y() + d.y()) / 2.0);
            let seen = piece.map.map(middle).expect("seen");
            let at = face.at(seen).expect("on the face");
            assert!((at.x() - middle.x()).hypot(at.y() - middle.y()) < 1e-6);
        }
    }
}
