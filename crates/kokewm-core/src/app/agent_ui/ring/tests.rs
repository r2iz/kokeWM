// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use super::*;

const FADE: Ease = Ease {
    ms: 120,
    bezier: [0., 0., 1., 1.],
};
const GRANT: u64 = 7;
const HERE: OutputId = OutputId(1);
const THERE: OutputId = OutputId(2);

fn ms(t: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(t))
}

/// The ring in a scene of `HERE` for `t`.
fn scene(rings: &mut Rings, held: bool, t: u64) -> u8 {
    rings.begin(HERE);
    rings.draw(HERE, GRANT, held, ms(t))
}

#[test]
fn a_held_ring_is_whole_at_once_and_asks_for_no_frame() {
    let mut rings = Rings::default();
    assert_eq!(scene(&mut rings, true, 0), WHOLE);
    assert!(!rings.moves(HERE, ms(0)));
}

#[test]
fn a_released_ring_fades_and_stops() {
    let mut rings = Rings::default();
    rings.release(GRANT, &FADE, ms(1000));
    let seen = [1000, 1030, 1060, 1090, 1119].map(|t| {
        let alpha = scene(&mut rings, false, t);
        assert!(rings.moves(HERE, ms(t)), "{t}");
        alpha
    });
    assert_eq!(seen[0], WHOLE);
    assert!(seen.is_sorted_by(|a, b| a > b), "{seen:?}");
    assert!(seen[2].abs_diff(128) <= 2, "{seen:?}");
    for t in [1120, 1200] {
        assert_eq!(scene(&mut rings, false, t), 0);
        assert!(!rings.moves(HERE, ms(t)), "{t}");
    }
}

#[test]
fn an_interrupted_fade_is_cleared_by_one_more_frame() {
    let cuts: [fn(&mut Rings); 2] = [|r| r.interrupt(GRANT), Rings::interrupt_all];
    for cut in cuts {
        let mut rings = Rings::default();
        rings.release(GRANT, &FADE, ms(0));
        assert!(scene(&mut rings, false, 30) > 0);
        cut(&mut rings);
        assert!(rings.moves(HERE, ms(30)), "the ring is still on screen");
        assert_eq!(scene(&mut rings, false, 46), 0);
        assert!(!rings.moves(HERE, ms(46)));
    }
}

#[test]
fn a_press_during_a_fade_is_whole_and_the_next_release_starts_over() {
    let mut rings = Rings::default();
    rings.release(GRANT, &FADE, ms(0));
    scene(&mut rings, false, 60);
    rings.interrupt(GRANT);
    assert_eq!(scene(&mut rings, true, 70), WHOLE);
    assert!(!rings.moves(HERE, ms(70)));
    rings.release(GRANT, &FADE, ms(80));
    assert_eq!(scene(&mut rings, false, 80), WHOLE);
}

#[test]
fn only_an_output_that_drew_the_fade_asks_for_frames() {
    let mut rings = Rings::default();
    rings.release(GRANT, &FADE, ms(0));
    assert!(!rings.moves(HERE, ms(0)), "not drawn");
    scene(&mut rings, false, 10);
    assert!(rings.moves(HERE, ms(10)) && !rings.moves(THERE, ms(10)));
    rings.begin(HERE);
    assert!(!rings.moves(HERE, ms(20)), "hidden midway");
    assert_eq!(rings.draw(HERE, GRANT + 1, false, ms(20)), 0);
    assert!(!rings.moves(HERE, ms(20)));

    scene(&mut rings, false, 30);
    rings.retain(|id| id != HERE);
    assert!(!rings.moves(HERE, ms(30)), "the output went");
}
