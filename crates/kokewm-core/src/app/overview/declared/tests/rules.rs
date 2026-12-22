// SPDX-License-Identifier: GPL-3.0-or-later
//! The input rules against today's Rust modes: the cube's release (`prism.nearest` and
//! `(shown + face) mod n`) and its snap's motion, its wheel and its drag; expo's hover
//! (`expo_pointer_moved`) and its click (`expo_clicked`).

use std::f64::consts::TAU;
use std::time::Duration;

use koke_anim::{Anim, Curve};
use koke_geom::{GlobalLogical, OutputPhysical, Point, Rect, Size};
use koke_ui::animate::Precision;
use koke_ui::{Animation, SpringSpec, Stage};

use super::super::super::cube::NOTCH_PX;
use super::super::super::cube::prism::{MAX_TILT, OPEN_BACK, Prism};
use super::super::super::expo::{Layout, OFFSET};
use super::super::mode::{Input, Paging, SnapTo, Source, Symbol, View};
use super::super::rules::{
    DragAxis, GroupWindow, Shows, Snapped, hover, notches, page_of, snap, snap_from, snap_motion,
    under_pointer, wheel,
};
use super::super::scene::{Frame, Scene};
use super::{Config, Out, Ticking, at, checked, group, parts, program, rect, state, template};

/// The cube's release: CHOICE and the snapped spin are `prism.nearest(spin)`'s, for 2 to 8
/// faces and spins round and round either way (the cube's paging is 2π, reversed).
#[test]
fn the_paging_snap_is_the_cube_s_nearest_face() {
    let pages = SnapTo::Pages(Paging {
        period: TAU,
        reversed: true,
    });
    for faces in 2..=8 {
        let prism = Prism::new(faces, Size::new(2560.0, 1440.0).expect("a size")).expect("a prism");
        for i in -400..=400 {
            let spin = f64::from(i) * 0.0371;
            let (face, to) = prism.nearest(spin);
            let snapped = snap(spin, pages, faces);
            assert_eq!(snapped.choice, Some(face), "{faces} faces, spin {spin}");
            assert!(
                (snapped.to - to).abs() < 1e-12,
                "{faces}: {spin}: {} {to}",
                snapped.to
            );
        }
        // GROUP_ROW's items count from the group shown at the open: the item at CHOICE is the
        // cube's `groups[(shown + face) % n]`.
        let groups: Vec<u32> = (0..faces as u32).map(|g| g * 10).collect();
        let shown = faces / 2;
        let items: Vec<u32> = (0..faces).map(|i| groups[(shown + i) % faces]).collect();
        for spin in [-7.0, -1.0, 0.3, 2.0, 9.5] {
            let (face, _) = prism.nearest(spin);
            let choice = snap(spin, pages, faces).choice.expect("a page");
            assert_eq!(items[choice], groups[(shown + face) % faces]);
        }
    }
    let forward = SnapTo::Pages(Paging {
        period: 4.0,
        reversed: false,
    });
    assert_eq!(snap(1.1, forward, 4).choice, Some(1));
    assert_eq!(snap(1.1, forward, 4), snap_from(1.1, forward, 4, 0));
    assert_eq!(snap(-1.1, forward, 4).choice, Some(3));
    assert_eq!(snap(f64::NAN, forward, 4).choice, None);
    assert_eq!(snap(1.0, forward, 0).choice, None);
    assert_eq!(snap(0.74, SnapTo::Multiple(0.5), 4).to, 0.5);
    assert_eq!(snap(0.74, SnapTo::Nowhere, 4).to, 0.74);
}

/// O4 (CUBE): the page a refusal or a cancel turns back to is today's cube's `spin_to`: the
/// nearest spin that brings the face of the item chosen at the open to the front, for 2 to 8
/// faces, any item and spins round and round either way; from an origin other than item 0
/// the item's page moves with it; no page without paging, items or a finite value.
#[test]
fn the_page_back_is_the_cube_s_spin_to() {
    let paging = Paging {
        period: TAU,
        reversed: true,
    };
    for faces in 2..=8 {
        let prism = Prism::new(faces, Size::new(2560.0, 1440.0).expect("a size")).expect("a prism");
        for item in 0..faces {
            for i in -400..=400 {
                let spin = f64::from(i) * 0.0371;
                let to = page_of(item, spin, SnapTo::Pages(paging), faces, 0).expect("a page");
                let today = prism.spin_to(item, spin);
                assert!(
                    (to - today).abs() < 1e-12,
                    "{faces}: {item} at {spin}: {to} {today}"
                );
                assert_eq!(snap(to, SnapTo::Pages(paging), faces).choice, Some(item));
            }
        }
    }
    let forward = SnapTo::Pages(Paging {
        period: 4.0,
        reversed: false,
    });
    assert_eq!(page_of(2, 0.2, forward, 4, 1), Some(1.0));
    assert_eq!(page_of(1, 3.9, forward, 4, 1), Some(4.0));
    assert_eq!(page_of(0, 0.2, SnapTo::Multiple(0.5), 4, 0), None);
    assert_eq!(page_of(0, 0.2, SnapTo::Nowhere, 4, 0), None);
    assert_eq!(page_of(0, 0.2, forward, 0, 0), None);
    assert_eq!(page_of(0, f64::NAN, forward, 4, 0), None);
}

/// The default snap's motion is the cube's: from where it is let go to the face's spin over
/// 350 ms of WF's circle, still (`Pose::towards` at the motion's progress); a spring starts
/// at the release's velocity (m7-plan 12.10).
#[test]
fn the_snap_motion_is_the_cube_s_timed_one_or_a_release_spring() {
    let timed = Animation::Timed {
        duration_ms: 350,
        curve: Some(Curve::wf_circle()),
    };
    let motion = snap_motion(&timed, 0.6, 5.0, 0.0, at(1000), Precision::Fraction);
    let curve = Curve::wf_circle();
    for ms in [1000, 1100, 1200, 1349, 1350, 1500] {
        let u = ((ms - 1000) as f64 / 350.0).clamp(0.0, 1.0);
        let cube = 0.6 + (0.0 - 0.6) * curve.value(u);
        assert!(
            (motion.sample(at(ms)) - cube).abs() < 1e-12,
            "{ms}: {} {cube}",
            motion.sample(at(ms))
        );
    }
    let anim = Anim::new(
        0.6,
        0.0,
        at(1000),
        Duration::from_millis(350),
        Curve::wf_circle(),
    );
    assert_eq!(motion.sample(at(1200)), anim.sample(at(1200)));
    let spring = snap_motion(
        &Animation::Spring(SpringSpec::SNAPPY),
        0.6,
        5.0,
        0.0,
        at(1000),
        Precision::Fraction,
    );
    assert!((spring.velocity(at(1000)) - 5.0).abs() < 1e-9);
    let none = snap_motion(
        &Animation::None,
        0.6,
        5.0,
        0.0,
        at(1000),
        Precision::Fraction,
    );
    assert_eq!(none.sample(at(1000)), 0.0);
}

fn logical(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// An expo-like declared mode over Wayfire's 4x3 grid on a 1000x500 output (logical = the
/// output's physical px here), fully open: each tile's map (expo's `onto_tile` then its view)
/// comes as its item's edges (x move, y move, and the scale times the output's width and
/// height: the unit square's homography).
fn expo_like() -> (Layout, Frame) {
    let layout = Layout::new(logical(0.0, 0.0, 1000.0, 500.0), 4, 3, OFFSET).expect("a layout");
    let view = layout.view(1.0, Point::new(500.0, 250.0));
    let items: Vec<_> = (0..12u32)
        .map(|i| {
            let map = layout.onto_tile((i % 4, i / 4)).then(&view);
            group(
                i + 1,
                [
                    map.offset.x(),
                    map.offset.y(),
                    map.scale * 1000.0,
                    map.scale * 500.0,
                ],
            )
        })
        .collect();
    let mut parts = parts(
        Source::GroupGrid,
        vec![template(View::Group, true)],
        expo_program(),
    );
    parts.pointer_chooses = true;
    let mut scene = Scene::open(checked(parts), &Config::default());
    let frame = scene
        .evaluate(at(0), &state(), &items, &Ticking::new(0))
        .clone();
    (layout, frame)
}

/// The expo-like frame program: the unit square's x' = sw·u + left, y' = sh·v + top (sw, sh:
/// the item's right and bottom edges).
fn expo_program() -> super::ProgramParts {
    use Out::{Const, In};
    program(
        vec![
            Input::Symbol(Symbol::ItemRight),
            Input::Symbol(Symbol::ItemLeft),
            Input::Symbol(Symbol::ItemBottom),
            Input::Symbol(Symbol::ItemTop),
        ],
        &[
            In(0),
            Const(0.0),
            In(1),
            Const(0.0),
            In(2),
            In(3),
            Const(0.0),
            Const(0.0),
            Const(1.0),
            Const(1.0),
            Const(1.0),
            Const(0.0),
        ],
    )
}

/// Hover chooses what expo's `expo_pointer_moved` selects: the cell whose tile holds the
/// point as the expo shows it (`Layout::cell_at` of the view's inverse); a gap keeps CHOICE.
#[test]
fn hover_chooses_expo_s_cell_under_the_pointer() {
    let (layout, frame) = expo_like();
    let view = layout.view(1.0, Point::new(500.0, 250.0));
    let mut seen = (0, 0);
    for yi in 0..100 {
        for xi in 0..200 {
            let (x, y) = (f64::from(xi) * 5.0 + 0.37, f64::from(yi) * 5.0 + 0.41);
            let expo = view
                .invert(Point::new(x, y))
                .and_then(|q| layout.cell_at(q))
                .map(|(c, r)| (r * 4 + c) as usize);
            let declared = hover(&frame, Point::<f64, OutputPhysical>::new(x, y)).map(|(i, _)| i);
            assert_eq!(declared, expo, "({x}, {y})");
            if declared.is_some() {
                seen.0 += 1;
            } else {
                seen.1 += 1;
            }
        }
    }
    assert!(seen.0 > 1000 && seen.1 > 100, "{seen:?}");
}

/// A click under the pointer is expo's `expo_clicked`: the point mapped back through the
/// tile's map (`tile_map(cell).invert`), the first of the group's shown windows (front to
/// back) holding it, else the tile's group.
#[test]
fn a_click_under_the_pointer_is_expo_s_click() {
    let (layout, frame) = expo_like();
    let view = layout.view(1.0, Point::new(500.0, 250.0));
    // Group 6 (cell (1, 1)): a window in front at (100, 100) 300x200, one behind it at (0, 0)
    // 600x300.
    let windows = [
        ("front", rect(100.0, 100.0, 300.0, 200.0)),
        ("back", rect(0.0, 0.0, 600.0, 300.0)),
    ];
    let tile = layout.onto_tile((1, 1)).then(&view);
    let flat = || {
        windows.map(|(id, rect)| GroupWindow {
            id,
            rect,
            projection: None,
        })
    };
    for (x, y, expected) in [
        (250.0, 150.0, Shows::Window("front")),
        (50.0, 50.0, Shows::Window("back")),
        (800.0, 400.0, Shows::Item),
    ] {
        let on_output = tile.apply(Point::new(x, y));
        let p = Point::<f64, OutputPhysical>::new(on_output.x(), on_output.y());
        let hit = frame.hit(p).expect("the tile's node");
        assert_eq!(hit.item.map(|i| i.0), Some(5));
        assert!((hit.at.x() - x).abs() < 1e-9 && (hit.at.y() - y).abs() < 1e-9);
        let back = tile.invert(on_output).expect("expo maps it back");
        let expo = windows
            .iter()
            .find(|(_, r)| logical(r.left(), r.top(), r.width(), r.height()).contains_point(back))
            .map_or(Shows::Item, |(w, _)| Shows::Window(*w));
        assert_eq!(under_pointer(&hit, flat()), expected);
        assert_eq!(expected, expo);
    }
    // A WINDOW node's click is its own item.
    let mut hit = frame.hit(Point::new(400.0, 200.0)).expect("a node");
    hit.view = View::Window;
    assert_eq!(under_pointer(&hit, flat()), Shows::Item);
    // Between the tiles nothing is hit: expo's click does nothing either.
    assert!(frame.hit(Point::new(5.0, 5.0)).is_none());
    assert_eq!(layout.cell_at(Point::new(5.0, 5.0)), None);
}

/// The wheel: the cube's notches (v120 / 120, else value / 15 px) and step, clamped to its
/// zoom's range; a part of a notch steps a part; a step that is not finite is dropped.
#[test]
fn the_wheel_steps_as_the_cube_s() {
    let cube = |zoom: f64, v120: i32, value: f64, speed: f64| {
        let notches = if v120 != 0 {
            f64::from(v120) / 120.0
        } else {
            value / NOTCH_PX
        };
        let next = (zoom + notches * speed).clamp(-OPEN_BACK, 10.0);
        if next.is_finite() { next } else { zoom }
    };
    for (zoom, v120, value) in [
        (0.1, 120, 15.0),
        (0.1, -120, -15.0),
        (0.1, 60, 0.0),
        (0.1, 0, 7.5),
        (0.1, 0, -3.0),
        (9.99, 240, 0.0),
        (-1.4, -480, 0.0),
        (0.1, 0, f64::INFINITY),
    ] {
        let declared = wheel(zoom, notches(v120, value), 0.07, -OPEN_BACK, 10.0);
        assert_eq!(
            declared,
            cube(zoom, v120, value, 0.07),
            "{zoom} {v120} {value}"
        );
    }
    assert_eq!(notches(60, 99.0), 0.5);
    assert_eq!(notches(0, 7.5), 0.5);
    assert_eq!(wheel(0.1, f64::NAN, 0.07, -1.0, 1.0), 0.1);
}

/// The drag: the cube's spin (no edge) and its tilt (clamped as it moves, so a move back
/// starts from the end); a rubber axis keeps the whole move and gives past its ends.
#[test]
fn the_drag_axes_move_as_the_cube_s() {
    let speed = 0.02;
    let mut spin = DragAxis::new(0.0, None);
    let mut tilt = DragAxis::new(
        0.0,
        Some(Stage::Clamp {
            min: -MAX_TILT as f32,
            max: MAX_TILT as f32,
        }),
    );
    let (mut cube_spin, mut cube_tilt) = (0.0f64, 0.0f64);
    for (dx, dy) in [
        (10.0, 5.0),
        (-3.0, 60.0),
        (0.5, -10.0),
        (100.0, -200.0),
        (-7.0, 30.0),
    ] {
        spin.moved(dx, speed);
        tilt.moved(dy, -speed);
        cube_spin += dx * speed;
        cube_tilt = (cube_tilt - dy * speed).clamp(-MAX_TILT, MAX_TILT);
        assert!((spin.value() - cube_spin).abs() < 1e-12);
        assert!(
            (tilt.value() - cube_tilt).abs() < 1e-6,
            "{} {cube_tilt}",
            tilt.value()
        );
    }
    let mut rubber = DragAxis::new(
        0.0,
        Some(Stage::Rubber {
            min: -1.0,
            max: 1.0,
            range: 0.5,
        }),
    );
    rubber.moved(150.0, 0.02);
    assert!(
        rubber.value() > 1.0 && rubber.value() < 1.5,
        "{}",
        rubber.value()
    );
    rubber.moved(-100.0, 0.02);
    assert!(
        (rubber.value() - 1.0).abs() < 1e-12,
        "the whole move is kept"
    );
    rubber.moved(f64::NAN, 0.02);
    assert!((rubber.value() - 1.0).abs() < 1e-12);
}

/// A snap whose target is not finite (a step too fine for the value: a multiple or a page
/// of a period that is finite and above 0, but whose quotient overflows) stays where it was
/// let go and chooses nothing.
#[test]
fn a_snap_whose_target_is_not_finite_stays() {
    let stays = |x: f64| Snapped {
        to: x,
        choice: None,
    };
    assert_eq!(snap(1e10, SnapTo::Multiple(1e-320), 4), stays(1e10));
    let pages = SnapTo::Pages(Paging {
        period: 1e-310,
        reversed: false,
    });
    assert_eq!(snap(1.0, pages, 64), stays(1.0));
}

/// J-6818: paging pages from the item chosen at the open (a group row's is item 0, the group
/// shown: the cube's rule), so a release that did not move keeps it, for any source: page k
/// chooses `(origin ± k) mod COUNT`.
#[test]
fn paging_pages_from_the_item_chosen_at_the_open() {
    let forward = SnapTo::Pages(Paging {
        period: 4.0,
        reversed: false,
    });
    let backward = SnapTo::Pages(Paging {
        period: 4.0,
        reversed: true,
    });
    assert_eq!(snap_from(0.0, forward, 4, 2).choice, Some(2), "still");
    assert_eq!(snap_from(0.3, backward, 4, 2).choice, Some(2), "still");
    assert_eq!(snap_from(1.1, forward, 4, 2).choice, Some(3));
    assert_eq!(snap_from(2.2, forward, 4, 3).choice, Some(1));
    assert_eq!(snap_from(1.1, backward, 4, 2).choice, Some(1));
    assert_eq!(snap_from(-1.1, backward, 4, 3).choice, Some(0));
    assert_eq!(
        snap_from(1.1, forward, 4, 2).to,
        1.0,
        "the snap is the page's"
    );
    assert_eq!(snap_from(1.0, forward, 0, 0).choice, None, "no item");
    assert_eq!(
        snap_from(0.0, forward, 4, 9).choice,
        Some(1),
        "an origin past COUNT wraps"
    );
}
