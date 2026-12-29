// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: a window the user turned (wrot: ADR-027 decision 4) closes as it is turned: its ghost
//! starts where the window was drawn, and the built-ins' and the default package's closes move,
//! scale and fade it from there as they do a live window turned so.

use std::f64::consts::PI;

use super::*;
use crate::fx::ghost::DrawnGhost;
use crate::fx::{GroupSwitch, Tilt, VisualState};

/// A window's own turn: in its plane, and in depth.
type Turn = (f64, Tilt);

/// Turns in the plane alone, in depth alone (the window's front and its back) and in both.
fn turns() -> [Turn; 6] {
    let tilt = |yaw, pitch| Tilt::default().rotated(yaw, pitch);
    [
        (0.4, Tilt::default()),
        (PI, Tilt::default()),
        (0.0, tilt(0.9, 0.0)),
        (0.0, tilt(0.3, -1.1)),
        (0.0, tilt(PI, 0.0)),
        (-2.0, tilt(2.6, 0.4)),
    ]
}

fn turn(fx: &mut Fx<Image>, id: WindowId, (rotation, tilt): Turn) {
    fx.set_rotation(id, rotation);
    fx.set_tilt(id, tilt);
}

fn zap(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Zap,
        duration: Duration::from_millis(ms),
        curve: Curve::wf_linear(),
        params: None,
    })
}

type Corners = [Point<f64, GlobalLogical>; 4];

/// Where `visual` draws the corners of what covers `area` while its window rests.
fn corners(visual: &VisualState, area: Rect<f64, GlobalLogical>) -> Corners {
    let quad = visual.projection().project(area);
    quad.expect("in front of the eye").corners()
}

/// Where `ghost`'s image has its corners.
fn image_corners(ghost: &DrawnGhost<'_, Image>) -> Corners {
    match &ghost.look {
        Some(look) => corners(&look.visual, look.area),
        None => corners(&VisualState::identity(ghost.drawn), ghost.drawn),
    }
}

fn assert_same_corners(what: &str, drawn: &Corners, wanted: &Corners) {
    for (a, b) in drawn.iter().zip(wanted) {
        assert!(
            (a.x() - b.x()).abs() < 1e-6 && (a.y() - b.y()).abs() < 1e-6,
            "{what}: {drawn:?}, not {wanted:?}"
        );
    }
}

/// The left output's frame for `target` draws one ghost, where the live window that looks like
/// `live` has `covers` and at its alpha.
fn assert_drawn_as(
    what: &str,
    fx: &mut Fx<Image>,
    target: MonoTime,
    live: &VisualState,
    covers: Rect<f64, GlobalLogical>,
) {
    fx.begin_frame(LEFT, target);
    let ghosts = fx.ghosts(LEFT, Desk::Monitors, &output_area(LEFT), target, true);
    let [ghost] = &ghosts[..] else {
        panic!("{what}: one ghost: {ghosts:?}");
    };
    assert_same_corners(what, &image_corners(ghost), &corners(live, covers));
    assert!(
        (ghost.alpha - live.alpha).abs() < 1e-9,
        "{what}: at {}, not {}",
        ghost.alpha,
        live.alpha
    );
}

/// How the left output's frame for `target` draws window `id`, which rests at [`frame`].
fn live(fx: &mut Fx<Image>, id: WindowId, target: MonoTime) -> VisualState {
    fx.begin_frame(LEFT, target);
    fx.sample(LEFT, id, frame(), target)
}

on_both_paths! {
/// The ghost's first frame shows the window where its last frame did, whatever turned it and
/// whatever closes it.
#[test]
fn a_turned_windows_ghost_starts_where_the_window_was_drawn() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    for own in turns() {
        for choice in [fade(200), zoom(200), zap(200)] {
            let mut fx = quiet_desktop();
            fx.set_opacity(window(1), 0.7);
            turn(&mut fx, window(1), own);
            let before = live(&mut fx, window(1), now);
            closed(&mut fx, &choice, now, &image);
            fx.forget(window(1));
            let what = format!("{own:?} by {choice:?}");
            assert_drawn_as(&what, &mut fx, now, &before, area());
        }
    }
}
}

on_both_paths! {
/// The close scales the window about its middle and then turns it, as the same effect does a
/// live window turned so.
#[test]
fn a_turned_ghost_moves_as_a_live_window_turned_so_does() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    for own in turns() {
        for choice in [fade(200), zoom(200), zap(200)] {
            let mut fx = quiet_desktop();
            for id in [window(1), window(2)] {
                turn(&mut fx, id, own);
            }
            fx.hide(window(2), &choice, now);
            closed(&mut fx, &choice, now, &image);
            fx.forget(window(1));
            for ms in [30, 90, 110, 170] {
                let t = after(now, ms);
                let hiding = live(&mut fx, window(2), t);
                let what = format!("{own:?} by {choice:?} after {ms} ms");
                assert_drawn_as(&what, &mut fx, t, &hiding, area());
            }
        }
    }
}
}

on_both_paths! {
/// A turned window that closes on its way (opening, sliding with its workspace) leaves its ghost
/// where it was drawn then.
#[test]
fn a_turned_window_closed_on_its_way_leaves_its_ghost_there() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    let mid = after(now, 100);
    let slide = TransitionSpec {
        effect: EffectKind::Slide,
        duration: Duration::from_millis(400),
        curve: Curve::wf_linear(),
        params: None,
    };
    for own in turns() {
        for slides in [false, true] {
            let mut fx = quiet_desktop();
            turn(&mut fx, window(1), own);
            if slides {
                let switch = GroupSwitch {
                    output: LEFT,
                    cells: (0, 1),
                    size: output_area(LEFT).size(),
                    hidden: Vec::new(),
                    shown: vec![window(1)],
                    stays: Vec::new(),
                };
                fx.slide(switch, &slide, now);
            } else {
                fx.show(window(1), &zoom(400), now);
            }
            let before = live(&mut fx, window(1), mid);
            assert_ne!(before.drawn, frame(), "the premise: on its way");
            closed(&mut fx, &fade(200), mid, &image);
            fx.forget(window(1));
            let what = format!("{own:?}, sliding: {slides}");
            assert_drawn_as(&what, &mut fx, mid, &before, area());
        }
    }
}
}

on_both_paths! {
/// A turned ghost is drawn on every output its turn takes it to, and that output erases it: a
/// window that rests on the left output alone, a little of it on the right one as it is turned.
#[test]
fn a_turned_ghost_is_drawn_on_the_output_beside_its_own() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    let at_the_edge = rect(1509.0, 400.0, 400.0, 300.0);
    let tilt = |yaw| Tilt::default().rotated(yaw, 0.0);
    for (own, crosses) in [
        ((0.0, Tilt::default()), false),
        ((PI / 4.0, Tilt::default()), true),
        // Its near edge grows toward the right output, or away from it.
        ((0.0, tilt(0.2)), false),
        ((0.0, tilt(-0.2)), true),
        ((PI, tilt(0.2)), true),
        ((PI, tilt(-0.2)), false),
    ] {
        let mut fx = quiet_desktop();
        turn(&mut fx, window(1), own);
        let bounds = fx.drawn_bounds(window(1), at_the_edge, &[at_the_edge], now);
        let live = bounds.iter().any(|r| r.intersects(&output_area(RIGHT)));
        assert_eq!(live, crosses, "{own:?}: the premise");
        let ghost = fx.close(window(1), at_the_edge, at_the_edge, &fade(200), now);
        fx.give_ghost_image(ghost.expect("a ghost"), Some(image.clone()));
        fx.forget(window(1));
        let t = after(now, 10);
        assert_eq!(frame_of(&mut fx, LEFT, t).len(), 1, "{own:?}");
        assert_eq!(frame_of(&mut fx, RIGHT, t).len(), usize::from(crosses), "{own:?}");
        assert_eq!(fx.needs_frame(RIGHT), crosses, "{own:?}: its next frame");
        fx.end_ghosts();
        assert_eq!(fx.needs_frame(RIGHT), crosses, "{own:?}: what erases it");
    }
}
}

on_both_paths! {
/// The ghost keeps the turn its window closed at, and the window none: straightened or turned
/// after its close (wrot's reset, its next mapping), neither changes the other.
#[test]
fn a_ghosts_turn_and_its_windows_next_mapping_are_apart() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    for own in turns() {
        let mut fx = quiet_desktop();
        turn(&mut fx, window(1), own);
        let before = live(&mut fx, window(1), now);
        closed(&mut fx, &fade(200), now, &image);
        fx.forget(window(1));
        assert!(fx.turned().is_empty(), "{own:?}");
        assert!(live(&mut fx, window(1), now).is_identity(), "{own:?}");
        turn(&mut fx, window(1), (1.0, Tilt::default()));
        fx.straighten(window(1));
        assert_drawn_as(&format!("{own:?}"), &mut fx, now, &before, area());
    }
}
}

on_both_paths! {
/// A window that is not turned closes as it always did: moved, scaled and faded over its place.
#[test]
fn an_upright_windows_ghost_has_no_look() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    for choice in [fade(200), zoom(200), zap(200)] {
        let mut fx = quiet_desktop();
        turn(&mut fx, window(1), (0.4, Tilt::default().rotated(0.3, 0.0)));
        fx.straighten(window(1));
        closed(&mut fx, &choice, now, &image);
        for ms in [0, 90] {
            let t = after(now, ms);
            fx.begin_frame(LEFT, t);
            let ghosts = fx.ghosts(LEFT, Desk::Monitors, &output_area(LEFT), t, true);
            assert_eq!(ghosts.len(), 1);
            assert_eq!(ghosts[0].look, None, "{choice:?} after {ms} ms");
        }
    }
}
}
