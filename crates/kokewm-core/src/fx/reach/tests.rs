// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of where a mesh draws what lies around a window's frame.

use super::*;
use crate::fx::Squeeze;

fn rect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

/// What the mesh draws of the frame, and of its shadow past it, lies in what the look tells,
/// turned as it is squeezed or not.
#[test]
fn a_squeezed_window_is_within_its_reach_with_its_shadow() {
    let rest = rect(100.0, 50.0, 500.0, 350.0);
    let around = rect(80.0, 30.0, 530.0, 390.0);
    let into = rect(900.0, 700.0, 960.0, 740.0);
    for rotation in [0.0, 0.6, std::f64::consts::FRAC_PI_2] {
        for t in [0.0, 0.3, 0.9] {
            let visual = VisualState {
                rotation,
                squeeze: Some(Squeeze { into, t }),
                ..VisualState::identity(rest)
            };
            let there = visual.on_the_mesh(around).expect("drawn");
            let placement = visual.placement();
            let corners = [
                (900.0, 700.0),
                (960.0, 700.0),
                (900.0, 740.0),
                (960.0, 740.0),
            ];
            let into = before_placement(&placement, corners.map(|(x, y)| Point::new(x, y)));
            let into = into.expect("a box");
            let fb = |r: Rect<f64, GlobalLogical>| {
                Rect::<f64, Framebuffer>::from_edges(r.left(), r.top(), r.right(), r.bottom())
                    .expect("a rectangle")
            };
            let surface = MeshSurface::squeeze(fb(rest), fb(into), t);
            let steps = || (0..=16).map(|i| f64::from(i) / 16.0);
            for (a, b) in steps().flat_map(|a| steps().map(move |b| (a, b))) {
                let u = (around.left() + a * around.width() - rest.left()) / rest.width();
                let v = (around.top() + b * around.height() - rest.top()) / rest.height();
                let p = surface.point(u, v);
                let p = placement.map(Point::new(p.x(), p.y()));
                let held = (there.left() - 1e-6..=there.right() + 1e-6).contains(&p.x())
                    && (there.top() - 1e-6..=there.bottom() + 1e-6).contains(&p.y());
                assert!(held, "{rotation} at {t}: {p:?} is not in {there:?}");
            }
        }
    }
    assert_eq!(VisualState::identity(rest).on_the_mesh(around), None);
}

/// Before a turn, a box is what holds its corners turned back.
#[test]
fn a_box_before_a_turn_holds_its_corners() {
    let corners = [(0.0, 0.0), (4.0, 0.0), (0.0, 2.0), (4.0, 2.0)].map(|(x, y)| Point::new(x, y));
    let turn = Affine2::<GlobalLogical>::rotation(std::f64::consts::FRAC_PI_2);
    let before = before_placement(&turn, corners).expect("a box");
    let edges = [before.left(), before.top(), before.right(), before.bottom()];
    for (got, want) in edges.into_iter().zip([0.0, -4.0, 2.0, 0.0]) {
        assert!((got - want).abs() < 1e-9, "{before:?}");
    }
}
