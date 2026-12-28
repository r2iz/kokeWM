// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: an output that a closed window's ghost has yet to come to draws on for it, from its first
//! frame without it until the ghost is past; one it never comes to draws nothing for it.

use super::*;

const RIGHT: OutputId = OutputId(2);
/// How long the effects take.
const LONG: u32 = 1000;

fn rect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

fn beside() -> Rect<f64, GlobalLogical> {
    rect(1920.0, 0.0, 3840.0, 1080.0)
}

/// A close that gives each of `outputs` from a value of its own, from and to `ends` as `motion`
/// has the value of each place.
fn moving(
    id: u32,
    ends: &[(f64, f64)],
    outputs: Vec<Output>,
    motion: impl Fn(usize) -> Motion,
) -> DeclaredEffect {
    let values = (0..ends.len())
        .map(|i| (Channel::User(i as u32 + 1), Precision::Px, motion(i)))
        .collect();
    effect(id, &[Kind::Close], ends, values, outputs)
}

/// The frames of the output beside, a monitor as the window's own is, once window 1, resting at
/// `frame` with an image of `covers`, closed by `effect`: when it drew each, and whether the ghost
/// was on it.
fn frames_beside(
    effect: DeclaredEffect,
    rotation: f64,
    frame: Rect<f64, GlobalLogical>,
    covers: Rect<f64, GlobalLogical>,
) -> Vec<(u64, bool)> {
    frames_of([Desk::Monitors; 2], effect, rotation, frame, covers)
}

/// The same with the outputs of `desks`, the first the window's own. Both draw a frame at the
/// close, and then each only those it asks for.
fn frames_of(
    desks: [Desk; 2],
    effect: DeclaredEffect,
    rotation: f64,
    frame: Rect<f64, GlobalLogical>,
    covers: Rect<f64, GlobalLogical>,
) -> Vec<(u64, bool)> {
    let mut fx = quiet();
    fx.begin_frame(RIGHT, at_ms(0));
    let id = effect.id;
    fx.declare_effect(effect);
    fx.set_rotation(window(1), rotation);
    let mut chosen = choice(id, Kind::Close, false);
    let TransitionChoice::Declared(declared) = &mut chosen else {
        unreachable!("a declared choice");
    };
    declared.context = Some(Box::new(StartContext::new(
        Kind::Close,
        false,
        frame,
        output(),
    )));
    let ghost = fx.close(window(1), desks[0], frame, covers, &chosen, at_ms(10_000));
    fx.give_ghost_image(ghost.expect("a ghost"), Some(()));
    fx.forget(window(1));
    let mut drew = Vec::new();
    for ms in (0..3 * u64::from(LONG)).step_by(16) {
        let t = at_ms(10_000 + ms);
        for (output, desk, area) in [(OUT, desks[0], output()), (RIGHT, desks[1], beside())] {
            if ms > 0 && !fx.needs_frame(output) {
                continue;
            }
            fx.begin_frame(output, t);
            let shown = !fx.ghosts(output, desk, &area, t).is_empty();
            if output == RIGHT {
                drew.push((ms, shown));
            }
        }
    }
    assert!(!fx.needs_frame(OUT) && !fx.needs_frame(RIGHT), "it ended");
    drew
}

fn linear(_: usize) -> Motion {
    Motion::Animation(timed(LONG, Curve::Linear))
}

/// It turns, it moves (its shadow first), it springs past its end, it comes and goes: the output
/// beside its own, where none of it is at first, shows it when it comes, and erases it.
#[test]
fn an_output_a_ghost_comes_to_draws_it_when_it_does() {
    let tall = rect(1720.0, 290.0, 1820.0, 790.0);
    let wide = rect(1500.0, 400.0, 1700.0, 500.0);
    let shadowed = rect(1460.0, 360.0, 1740.0, 540.0);
    let to = |r: Rect<f64, GlobalLogical>, by: f64| {
        vec![
            (r.left(), r.left() + by),
            (r.top(), r.top()),
            (r.right(), r.right() + by),
            (r.bottom(), r.bottom()),
        ]
    };
    let there_and_back = |i: usize| {
        let half = |to: usize| SegmentParts {
            delay: Duration::ZERO,
            duration: Duration::from_millis(u64::from(LONG) / 2),
            to,
            curve: Curve::Linear,
        };
        Motion::Segments(vec![half(2 * i + 1), half(2 * i)])
    };
    let spring = |_| {
        Motion::Animation(Animation::Spring(SpringSpec {
            response: 0.4,
            damping_fraction: 0.3,
        }))
    };
    let reaching = |mut effect: DeclaredEffect| {
        effect.reach = 512.0;
        effect
    };
    let turning = moving(1, &[(0.0, 1.47)], vec![Output::Rotation], linear);
    let shadow_only = reaching(moving(2, &to(wide, 200.0), EDGES.to_vec(), linear));
    let springing = reaching(moving(3, &to(wide, 210.0), EDGES.to_vec(), spring));
    let visiting = moving(4, &to(wide, 300.0), EDGES.to_vec(), there_and_back);
    let cases = [
        ("turning", turning, 0.1, tall, tall),
        ("its shadow", shadow_only, 0.0, wide, shadowed),
        ("a spring", springing, 0.0, wide, wide),
        ("there and back", reaching(visiting), 0.0, wide, wide),
    ];
    for (what, effect, rotation, frame, covers) in cases {
        let drew = frames_beside(effect, rotation, frame, covers);
        assert_eq!(drew.first(), Some(&(0, false)), "{what}: not at first");
        let on: Vec<u64> = drew
            .iter()
            .filter(|(_, on)| *on)
            .map(|(ms, _)| *ms)
            .collect();
        assert!(on.len() > 4, "{what}: it shows there: {drew:?}");
        let (last, shown) = *drew.last().expect("frames");
        assert!(
            !shown && last > *on.last().expect("shown"),
            "{what}: and is erased"
        );
        if what == "there and back" {
            assert!(
                last < u64::from(LONG),
                "it asks for none once it is past: {last}"
            );
        }
    }
}

/// A ghost whose way lies across an output that no window of its desk is on is not on it, and asks
/// nothing of it: a monitor's beside a virtual output, and the other way round.
#[test]
fn an_output_of_another_desk_draws_nothing_for_a_ghost_on_its_way() {
    let wide = rect(1500.0, 400.0, 1700.0, 500.0);
    let ends = [
        (1500.0, 1800.0),
        (400.0, 400.0),
        (1700.0, 2000.0),
        (500.0, 500.0),
    ];
    let leaving = || {
        let mut effect = moving(1, &ends, EDGES.to_vec(), linear);
        effect.reach = 512.0;
        effect
    };
    let shown = frames_beside(leaving(), 0.0, wide, wide);
    assert!(shown.iter().any(|(_, on)| *on), "the premise: {shown:?}");
    for desks in [
        [Desk::Monitors, Desk::Virtual(RIGHT)],
        [Desk::Virtual(OUT), Desk::Monitors],
    ] {
        let drew = frames_of(desks, leaving(), 0.0, wide, wide);
        assert_eq!(drew, [(0, false)], "{desks:?}");
    }
}

/// A ghost that never comes there asks nothing of the output beside its own: faded where it is
/// (also if the effect says where), turned and still, or on its way off.
#[test]
fn an_output_a_ghost_never_comes_to_draws_nothing_for_it() {
    let near = rect(1500.0, 400.0, 1900.0, 500.0);
    // Turned upright it is off the output beside, where it would rest.
    let over = rect(1600.0, 400.0, 2000.0, 500.0);
    let edges = |r: Rect<f64, GlobalLogical>, by: f64| {
        let [l, t, r, b] = [r.left(), r.top(), r.right(), r.bottom()];
        vec![(l, l + by), (t, t), (r, r + by), (b, b), (1.0, 0.0)]
    };
    let placed: Vec<Output> = EDGES.into_iter().chain([Output::Alpha]).collect();
    let square = std::f64::consts::FRAC_PI_2;
    let fades = || moving(1, &[(1.0, 0.0)], vec![Output::Alpha], linear);
    let stays = moving(2, &edges(near, 0.0), placed.clone(), linear);
    let mut leaves = moving(3, &edges(near, -300.0), placed, linear);
    leaves.reach = 512.0;
    for (what, effect, rotation, frame) in [
        ("a fade", fades(), 0.0, near),
        ("a fade that tells its place", stays, 0.0, near),
        ("a turned fade", fades(), square, over),
        ("on its way off", leaves, 0.0, near),
    ] {
        let drew = frames_beside(effect, rotation, frame, frame);
        assert_eq!(drew, [(0, false)], "{what}");
    }
}
