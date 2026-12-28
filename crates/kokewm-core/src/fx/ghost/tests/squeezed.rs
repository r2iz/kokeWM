// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: a window that closes while it is minimized or comes back closes from where it was then:
//! its ghost starts as the squeeze drew the window, turned by the user or not, and comes out of
//! the target it went into, on both paths.

use std::f64::consts::PI;

use super::*;
use crate::fx::{Squeeze, Tilt, VisualState};

/// Where the window is minimized to: not where a close would send it.
fn taskbar() -> Rect<f64, GlobalLogical> {
    rect(300.0, 1040.0, 60.0, 40.0)
}

fn squeezimize(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Squeezimize,
        duration: Duration::from_millis(ms),
        curve: Curve::wf_linear(),
        params: Some(EffectParams::Squeezimize {
            target: Some(taskbar()),
        }),
    })
}

fn zap(ms: u64) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Zap,
        duration: Duration::from_millis(ms),
        curve: Curve::wf_linear(),
        params: None,
    })
}

/// How the left output's frame for `target` draws the one ghost: the look of its window, as
/// a live window's.
fn ghost_as(fx: &mut Fx<Image>, target: MonoTime) -> VisualState {
    fx.begin_frame(LEFT, target);
    let ghosts = fx.ghosts(LEFT, Desk::Monitors, &output_area(LEFT), target, true);
    let [ghost] = &ghosts[..] else {
        panic!("one ghost: {ghosts:?}");
    };
    match &ghost.look {
        Some(look) => {
            assert_eq!(look.area, area());
            look.visual.clone()
        }
        // Its image covers the shadow around the frame.
        None => {
            let (across, down) = (
                ghost.drawn.width() / area().width(),
                ghost.drawn.height() / area().height(),
            );
            let mut upright = VisualState::identity(frame());
            upright.alpha = ghost.alpha;
            upright.drawn = rect(
                ghost.drawn.left() + 10.0 * across,
                ghost.drawn.top() + 10.0 * down,
                frame().width() * across,
                frame().height() * down,
            );
            upright
        }
    }
}

fn assert_near(what: &str, ghost: &VisualState, wanted: &VisualState) {
    let edges = |r: &Rect<f64, GlobalLogical>| [r.left(), r.top(), r.right(), r.bottom()];
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let drawn = edges(&ghost.drawn).into_iter().zip(edges(&wanted.drawn));
    assert!(
        drawn.into_iter().all(|(a, b)| near(a, b)) && near(ghost.alpha, wanted.alpha),
        "{what}: {ghost:?}, not {wanted:?}"
    );
    assert_eq!(ghost.rotation, wanted.rotation, "{what}");
    assert_eq!(ghost.tilt, wanted.tilt, "{what}");
    match (ghost.squeeze, wanted.squeeze) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            assert_eq!(a.into, b.into, "{what}: into what");
            assert!(near(a.t, b.t), "{what}: {a:?}, not {b:?}");
        }
        (a, b) => panic!("{what}: squeezed as {a:?}, not {b:?}"),
    }
}

/// The window's turns, and none.
fn turns() -> [(f64, Tilt); 5] {
    let tilt = |yaw, pitch| Tilt::default().rotated(yaw, pitch);
    [
        (0.0, Tilt::default()),
        (0.5, Tilt::default()),
        (PI, Tilt::default()),
        (0.0, tilt(0.9, 0.0)),
        (-2.0, tilt(2.6, 0.4)),
    ]
}

/// Window 1, turned by `turn`, on its way into the taskbar (or out of it, if `back`) at the
/// returned time.
fn halfway(
    fx: &mut Driven<Image>,
    (rotation, tilt): (f64, Tilt),
    back: bool,
    now: MonoTime,
) -> MonoTime {
    fx.set_rotation(window(1), rotation);
    fx.set_tilt(window(1), tilt);
    fx.hide(window(1), &squeezimize(400), now);
    if !back {
        return after(now, 200);
    }
    fx.show(window(1), &squeezimize(400), after(now, 400));
    after(now, 600)
}

on_both_paths! {
#[test]
fn a_window_closed_as_it_is_squeezed_closes_from_there() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    for own in turns() {
        for back in [false, true] {
            for choice in [fade(200), zoom(200), zap(200)] {
                let what = format!("{own:?}, back: {back}, by {choice:?}");
                let mut fx = quiet_desktop();
                let mid = halfway(&mut fx, own, back, now);
                fx.begin_frame(LEFT, mid);
                let before = fx.sample(LEFT, window(1), frame(), mid);
                match before.squeeze {
                    Some(Squeeze { into, t }) => {
                        assert_eq!(into, taskbar(), "{what}: the premise");
                        assert!((t - 0.5).abs() < 1e-3, "{what}: the premise: {t}");
                    }
                    // In depth it keeps its plane.
                    None => assert!(!own.1.is_flat() && before.drawn != frame(), "{what}"),
                }
                closed(&mut fx, &choice, mid, &image);
                fx.forget(window(1));
                assert_near(&what, &ghost_as(&mut fx, mid), &before);

                // It then goes as the built-in goes on from there.
                let mut plain = Fx::new();
                plain.begin_frame(LEFT, at_ms(0));
                let mut plain = Driven::<Image>::built_in(plain, frame());
                let same = halfway(&mut plain, own, back, now);
                assert_eq!(same, mid);
                plain.hide(window(1), &choice, mid);
                for ms in [40, 110, 190] {
                    let t = after(mid, ms);
                    plain.begin_frame(LEFT, t);
                    let live = plain.sample(LEFT, window(1), frame(), t);
                    let what = format!("{what}, {ms} ms on");
                    assert_near(&what, &ghost_as(&mut fx, t), &live);
                }
            }
        }
    }
}
}

on_both_paths! {
/// One that came all the way back closes where it rests: nothing is left of the target it was in.
#[test]
fn a_window_closed_once_it_is_back_closes_at_its_rest() {
    let image: Image = Rc::new("snapshot");
    let now = at_ms(10_000);
    for own in turns() {
        let mut fx = quiet_desktop();
        halfway(&mut fx, own, true, now);
        let landed = after(now, 800);
        fx.begin_frame(LEFT, landed);
        closed(&mut fx, &fade(200), landed, &image);
        for ms in [0, 90] {
            let ghost = ghost_as(&mut fx, after(landed, ms));
            assert_eq!(ghost.squeeze, None, "{own:?}");
            assert_eq!(ghost.drawn, frame(), "{own:?}");
        }
    }
}
}
