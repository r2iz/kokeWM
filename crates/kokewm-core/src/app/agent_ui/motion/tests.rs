// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use super::*;

const OUT: [f64; 4] = [0.2, 0., 0., 1.];
const MOTION: ButtonMotion = ButtonMotion {
    enter: Ease {
        ms: 100,
        bezier: OUT,
    },
    leave: Ease {
        ms: 140,
        bezier: OUT,
    },
    press: Ease {
        ms: 60,
        bezier: OUT,
    },
    release: Ease {
        ms: 120,
        bezier: OUT,
    },
};

const DENY: ButtonKey = ButtonKey {
    surface: SurfaceKey::Main,
    decision: Decision::Deny,
};
const ALLOW: ButtonKey = ButtonKey {
    decision: Decision::Allow,
    ..DENY
};

fn ms(t: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(t))
}

fn paint(state: ButtonState) -> ButtonPaint {
    let (fill, edge) = match state {
        ButtonState::Asleep => (0x1010_10FF, 0x1818_18FF),
        ButtonState::Rest => (0x4060_80FF, 0x5070_90FF),
        ButtonState::Hovered => (0x80A0_C0FF, 0x90B0_D0FF),
        ButtonState::Pressed => (0x2030_40FF, 0x3040_50FF),
    };
    ButtonPaint {
        fill: Color(fill),
        edge: Color(edge),
    }
}

fn look(key: ButtonKey, state: ButtonState) -> ButtonLook {
    ButtonLook {
        key,
        state,
        paint: paint(state),
    }
}

/// Deny as it goes to `state` at `t`.
fn go(motions: &mut ButtonMotions, state: ButtonState, t: u64) {
    motions.follow(Some(&MOTION), 1, vec![look(DENY, state)], ms(t));
}

fn fill(motions: &ButtonMotions, t: u64) -> Option<[u8; 4]> {
    motions.paints(ms(t)).get(DENY).map(|p| p.fill.rgba())
}

#[test]
fn a_hover_moves_the_color_between_its_ends_and_then_rests_on_the_declared_one() {
    let mut motions = ButtonMotions::default();
    go(&mut motions, ButtonState::Rest, 0);
    assert!(!motions.moves(ms(0)), "a new button is as declared at once");
    assert_eq!(fill(&motions, 0), None);

    go(&mut motions, ButtonState::Hovered, 1000);
    assert_eq!(
        motions.paints(ms(1000)).get(DENY),
        Some(paint(ButtonState::Rest))
    );
    let mut last = paint(ButtonState::Rest).fill.rgba();
    for t in (1010..1100).step_by(10) {
        assert!(motions.moves(ms(t)));
        let now = fill(&motions, t).unwrap();
        assert!((0..4).all(|i| last[i] <= now[i]), "{t}: {last:?} {now:?}");
        assert!((0..4).all(|i| now[i] <= paint(ButtonState::Hovered).fill.rgba()[i]));
        last = now;
    }
    assert!(last > paint(ButtonState::Rest).fill.rgba());
    assert!(!motions.moves(ms(1100)));
    assert_eq!(fill(&motions, 1100), None, "the declared color, exactly");
}

#[test]
fn each_change_takes_its_own_time() {
    use ButtonState::{Hovered, Pressed, Rest};
    for (from, to, ends) in [
        (Rest, Hovered, 100),
        (Hovered, Rest, 140),
        (Hovered, Pressed, 60),
        (Pressed, Hovered, 120),
        (Pressed, Rest, 120),
        (Rest, Pressed, 60),
    ] {
        let mut motions = ButtonMotions::default();
        go(&mut motions, from, 0);
        go(&mut motions, to, 1000);
        assert!(motions.moves(ms(1000 + ends - 1)), "{from:?} to {to:?}");
        assert!(!motions.moves(ms(1000 + ends)), "{from:?} to {to:?}");
    }
}

#[test]
fn a_change_midway_goes_on_from_the_color_shown_and_stays_within_the_declared_ones() {
    use ButtonState::{Hovered, Pressed, Rest};
    let mut motions = ButtonMotions::default();
    go(&mut motions, Rest, 0);
    let changes = [Hovered, Pressed, Hovered, Rest, Hovered, Rest, Pressed];
    for (i, state) in changes.into_iter().enumerate() {
        let t = 1000 + 15 * i as u64;
        let before = fill(&motions, t);
        go(&mut motions, state, t);
        if i > 0 {
            assert_eq!(fill(&motions, t), before, "no jump at {t}");
        }
        for t in t..t + 15 {
            let now = fill(&motions, t).unwrap();
            let (low, high) = (paint(Pressed).fill.rgba(), paint(Hovered).fill.rgba());
            assert!((0..4).all(|i| (low[i]..=high[i]).contains(&now[i])));
        }
    }
}

#[test]
fn the_same_look_again_neither_restarts_nor_keeps_it_moving() {
    let mut motions = ButtonMotions::default();
    go(&mut motions, ButtonState::Rest, 0);
    go(&mut motions, ButtonState::Hovered, 1000);
    let midway = fill(&motions, 1050);
    go(&mut motions, ButtonState::Hovered, 1040);
    assert_eq!(fill(&motions, 1050), midway);
    for t in [1100, 1200, 9000] {
        go(&mut motions, ButtonState::Hovered, t);
        assert!(!motions.moves(ms(t)));
    }
}

#[test]
fn arming_and_other_colors_and_another_panel_show_at_once() {
    use ButtonState::{Asleep, Hovered, Pressed, Rest};
    for (from, to) in [(Asleep, Rest), (Asleep, Hovered), (Pressed, Asleep)] {
        let mut motions = ButtonMotions::default();
        go(&mut motions, from, 0);
        go(&mut motions, to, 1000);
        assert!(!motions.moves(ms(1000)), "{from:?} to {to:?}");
    }

    let mut motions = ButtonMotions::default();
    go(&mut motions, Rest, 0);
    go(&mut motions, Hovered, 1000);
    let warned = ButtonLook {
        paint: paint(Asleep),
        ..look(DENY, Hovered)
    };
    motions.follow(Some(&MOTION), 1, vec![warned], ms(1010));
    assert!(!motions.moves(ms(1010)), "another color of the same state");

    go(&mut motions, Rest, 2000);
    assert!(motions.moves(ms(2010)));
    motions.follow(Some(&MOTION), 2, vec![look(DENY, Hovered)], ms(2010));
    assert!(!motions.moves(ms(2010)), "another revision");
}

#[test]
fn a_color_never_passes_to_another_button() {
    use ButtonState::{Hovered, Rest};
    let badge = ButtonKey {
        surface: SurfaceKey::Badge(WindowId::from_parts(3, 1)),
        decision: Decision::Take(7),
    };
    let card = ButtonKey {
        surface: SurfaceKey::Main,
        ..badge
    };
    let mut motions = ButtonMotions::default();
    let all = |hovered| {
        [DENY, ALLOW, card, badge]
            .map(|key| look(key, if key == hovered { Hovered } else { Rest }))
            .to_vec()
    };
    motions.follow(Some(&MOTION), 1, all(DENY), ms(0));
    motions.follow(Some(&MOTION), 1, all(badge), ms(1000));
    let paints = motions.paints(ms(1020));
    assert!(paints.get(DENY).is_some() && paints.get(badge).is_some());
    assert!(paints.get(ALLOW).is_none() && paints.get(card).is_none());

    // It went and came back: as new.
    motions.follow(Some(&MOTION), 1, vec![look(ALLOW, Rest)], ms(1030));
    assert!(!motions.moves(ms(1030)));
    motions.follow(Some(&MOTION), 1, all(DENY), ms(1040));
    assert!(!motions.moves(ms(1040)));
}

#[test]
fn with_no_motion_every_change_is_at_once() {
    let mut motions = ButtonMotions::default();
    go(&mut motions, ButtonState::Rest, 0);
    go(&mut motions, ButtonState::Hovered, 1000);
    motions.follow(None, 1, vec![look(DENY, ButtonState::Hovered)], ms(1010));
    assert!(!motions.moves(ms(1010)), "turned off midway");
    motions.follow(None, 1, vec![look(DENY, ButtonState::Rest)], ms(1020));
    assert!(!motions.moves(ms(1020)));

    let broken = ButtonMotion {
        enter: Ease {
            ms: 100,
            bezier: [f64::NAN, 0., 0., 1.],
        },
        ..MOTION
    };
    let hovered = vec![look(DENY, ButtonState::Hovered)];
    motions.follow(Some(&broken), 1, hovered, ms(2000));
    assert!(!motions.moves(ms(2000)), "no such curve");
}

#[test]
fn the_embedded_motion_is_short_and_never_overshoots() {
    let ButtonMotion {
        enter,
        leave,
        press,
        release,
    } = &super::super::template::PANEL.motion;
    for ease in [enter, leave, press, release] {
        assert!((1..=200).contains(&ease.ms), "{ease:?}");
        assert!(ease.bezier.iter().all(|v| (0. ..=1.).contains(v)));
        assert!(matches!(ease.animation(), Animation::Timed { .. }));
    }
}
