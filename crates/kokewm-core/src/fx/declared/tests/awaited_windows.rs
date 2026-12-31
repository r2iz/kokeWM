// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: a policy's own effect may take its window anywhere if it gives where the window is drawn,
//! whatever starts it: the outputs that do not draw the window await it until its end, or until
//! it breaks.

use super::*;

const BESIDE: OutputId = OutputId(2);

/// A frame of the output beside the window's own, which does not draw it: whether it asks for
/// another.
fn awaits(fx: &mut Fx, t: MonoTime) -> bool {
    fx.begin_frame(BESIDE, t);
    if fx.leaves_its_rest(window(1), t) {
        fx.awaits(BESIDE, window(1), rest(), t);
    }
    fx.needs_frame(BESIDE)
}

#[test]
fn an_effect_that_gives_where_its_window_is_drawn_is_awaited_until_its_end() {
    let linear = || Motion::Animation(timed(200, Curve::Linear));
    let edges = [100.0, 50.0, 500.0, 350.0];
    let cases = [
        (vec![Output::Alpha], vec![0.5], false),
        (EDGES.to_vec(), edges.to_vec(), true),
        (vec![Output::Rotation], vec![0.5], true),
        (vec![Output::Squeeze], vec![0.5], true),
    ];
    for (outputs, values, comes) in cases {
        let shows = [Kind::Open, Kind::Restore, Kind::State, Kind::GroupSwitch];
        for kind in shows.into_iter().chain([Kind::Minimize]) {
            let what = format!("{outputs:?} on {kind:?}");
            let ends: Vec<(f64, f64)> = values.iter().map(|&v| (v, v)).collect();
            let driven = (0..ends.len())
                .map(|i| (Channel::User(i as u32 + 1), Precision::Px, linear()))
                .collect();
            let mut fx = quiet();
            fx.declare_effect(effect(1, &[kind], &ends, driven, outputs.clone()));
            let start = at_ms(10_000);
            match kind {
                Kind::Minimize => fx.hide(window(1), &choice(1, kind, false), start),
                _ => fx.show(window(1), &choice(1, kind, true), start),
            }
            for (ms, asks) in [(16, comes), (184, comes), (200, false), (216, false)] {
                assert_eq!(awaits(&mut fx, at_ms(10_000 + ms)), asks, "{what}: +{ms}");
            }
        }
    }
}

/// An effect whose frame faults puts its window back at once: no output awaits it after that.
#[test]
fn an_effect_that_broke_is_not_awaited() {
    let mut fx = quiet();
    let faulty = [100.0, 50.0, 500.0, f64::NAN];
    fx.declare_effect(constant_look(1, &faulty, EDGES.to_vec(), 0.0));
    fx.show(window(1), &choice(1, Kind::Open, true), at_ms(10_000));
    let t = at_ms(10_016);
    assert!(sample(&mut fx, window(1), t).is_identity(), "it broke");
    assert!(!fx.needs_frame(OUT) && !awaits(&mut fx, t));
    assert!(!awaits(&mut fx, at_ms(10_032)));
}
