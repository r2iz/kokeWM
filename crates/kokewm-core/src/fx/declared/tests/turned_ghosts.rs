// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: a policy's own close effect over the turn its window closed at (wrot: ADR-027 decision
//! 4) draws the ghost as the same effect draws a live window turned so: the same order, about
//! the same middle, at every turn.

use std::f64::consts::{FRAC_PI_2, PI};

use super::*;
use crate::fx::Tilt;

/// An effect of `outputs` at the constant `values`, of a close and a minimize alike.
fn hiding(id: u32, values: &[f64], outputs: Vec<Output>) -> DeclaredEffect {
    let mut effect = closing(id, values, outputs);
    effect.kinds.push(Kind::Minimize);
    effect
}

/// The effects compared: what each does beside the turn.
fn effects() -> Vec<DeclaredEffect> {
    let moved = [150.0, 90.0, 390.0, 200.0];
    let mut shaded = hiding(5, &[0.5, 0.3], vec![Output::Alpha, Output::Rotation]);
    shaded.shader = Some(ShaderParts {
        key: [7; 32],
        params: vec![1.5],
        second: None,
    });
    let mut all = moved.to_vec();
    all.extend([0.5, 1.0]);
    let mut outputs = EDGES.to_vec();
    outputs.extend([Output::Alpha, Output::Rotation]);
    vec![
        hiding(1, &[0.5], vec![Output::Alpha]),
        hiding(2, &[2.9], vec![Output::Rotation]),
        hiding(3, &moved, EDGES.to_vec()),
        hiding(4, &all, outputs),
        shaded,
        hiding(6, &[0.25], vec![Output::Squeeze]),
        hiding(7, &[0.25, 0.3], vec![Output::Squeeze, Output::Rotation]),
    ]
}

#[test]
fn a_policys_own_close_is_laid_over_the_turn_as_over_a_live_windows() {
    let tilt = |yaw, pitch| Tilt::default().rotated(yaw, pitch);
    let (now, t) = (at_ms(10_000), at_ms(10_050));
    let covers = Rect::from_edges(90.0, 45.0, 512.0, 365.0).expect("a rectangle");
    for (rotation, tilt) in [
        (0.4, Tilt::default()),
        (FRAC_PI_2, Tilt::default()),
        (0.0, tilt(0.9, -0.3)),
        (-2.0, tilt(PI - 0.4, 0.2)),
    ] {
        for effect in effects() {
            let id = effect.id;
            let what = format!("effect {id} over {rotation} and {tilt:?}");
            let mut fx = quiet();
            fx.declare_effect(effect);
            for turned in [window(1), window(2)] {
                fx.set_rotation(turned, rotation);
                fx.set_tilt(turned, tilt);
            }
            let still = sample(&mut fx, window(2), now);
            fx.hide(window(2), &choice(id, Kind::Minimize, false), now);
            let chosen = choice(id, Kind::Close, false);
            let ghost = fx.close(
                window(1),
                Desk::Monitors,
                ImageAtRest::of(rest(), covers),
                &chosen,
                now,
            );
            fx.give_ghost_image(ghost.expect("a ghost"), Some(()));
            fx.forget(window(1));

            let live = sample(&mut fx, window(2), t);
            assert_ne!(live, still, "{what}: the premise: the effect runs");
            // In depth it keeps its plane.
            let bends = matches!(id, 6 | 7) && tilt.is_flat();
            assert_eq!(live.squeeze.is_some(), bends, "{what}: the premise");
            let look = ghost_looks(&mut fx, t).pop().expect("a ghost");
            let look = look.unwrap_or_else(|| panic!("{what}: upright"));
            assert_eq!(look.area, covers, "{what}");
            assert_eq!(look.visual, live, "{what}");
        }
    }
}

/// A default effect's own squeeze and turn stay out of its ghost, as over an upright window; the
/// window's own turn does not.
#[test]
fn a_default_close_effect_keeps_its_windows_turn_alone() {
    let mut fx = quiet();
    let bend = closing(
        1,
        &[0.5, 0.25, 0.3],
        vec![Output::Alpha, Output::Squeeze, Output::Rotation],
    );
    fx.declare_effect(bend.standing_for(EffectKind::Zap));
    fx.set_rotation(window(1), 0.4);
    let own = fx.rotation(window(1));
    let ghost = ghost(&mut fx, &choice(1, Kind::Close, false), at_ms(10_000));
    ghost.expect("a ghost");
    let look = ghost_looks(&mut fx, at_ms(10_050)).pop().expect("a ghost");
    let mut wanted = VisualState::identity(rest());
    (wanted.alpha, wanted.rotation) = (0.5, own);
    assert_eq!(look.map(|look| look.visual), Some(wanted));
}
