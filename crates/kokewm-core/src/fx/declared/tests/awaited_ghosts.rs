// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: while a closed window's ghost may move, every output draws on for it until its end, shown
//! there or not; one that stays where its window closed has the outputs it lies on alone do so.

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

/// The frames of `asked` once window 1, resting at `frame` with an image of `covers`, closed by
/// `effect`: when it drew each, and whether the ghost was on it. Both outputs draw one at the
/// close, and then each only the frames it asks for.
fn frames_of(
    asked: OutputId,
    effect: DeclaredEffect,
    rotation: f64,
    frame: Rect<f64, GlobalLogical>,
    covers: Rect<f64, GlobalLogical>,
) -> Vec<(u64, bool)> {
    frames_on([Desk::Monitors; 2], asked, effect, rotation, frame, covers)
}

/// The same with the outputs of `desks`, the first the window's own.
fn frames_on(
    desks: [Desk; 2],
    asked: OutputId,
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
    let ghost = fx.close(
        window(1),
        desks[0],
        ImageAtRest::of(frame, covers),
        &chosen,
        at_ms(10_000),
    );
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
            let shown = !fx.ghosts(output, desk, &area, t, true).is_empty();
            if output == asked {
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

/// Each value to its other end and back over these ms: the wait before it, the way there, the
/// way back, and the time it stays after.
fn there_and_back([wait, there, back, stay]: [u64; 4]) -> impl Fn(usize) -> Motion {
    move |i: usize| {
        let segment = |delay, duration, to| SegmentParts {
            delay: Duration::from_millis(delay),
            duration: Duration::from_millis(duration),
            to,
            curve: Curve::Linear,
        };
        Motion::Segments(vec![
            segment(wait, there, 2 * i + 1),
            segment(0, back, 2 * i),
            segment(0, stay, 2 * i),
        ])
    }
}

/// It turns, it moves (its shadow first), it springs past its end, it comes and goes, however
/// briefly: the output beside its own, where none of it is at first, shows it when it comes, and
/// erases it.
#[test]
fn an_output_a_ghost_comes_to_draws_it_when_it_does() {
    let tall = rect(1720.0, 290.0, 1820.0, 790.0);
    let wide = rect(1500.0, 400.0, 1700.0, 500.0);
    let near = rect(1570.0, 400.0, 1770.0, 500.0);
    let shadowed = rect(1460.0, 360.0, 1740.0, 540.0);
    let to = |r: Rect<f64, GlobalLogical>, by: f64| {
        vec![
            (r.left(), r.left() + by),
            (r.top(), r.top()),
            (r.right(), r.right() + by),
            (r.bottom(), r.bottom()),
        ]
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
    let visits = |id, r, ms| {
        reaching(moving(
            id,
            &to(r, 300.0),
            EDGES.to_vec(),
            there_and_back(ms),
        ))
    };
    let visiting = visits(4, wide, [0, 500, 500, 0]);
    let glancing = visits(5, near, [24, 44, 44, 1888]);
    let cases = [
        ("turning", turning, 0.1, tall, tall),
        ("its shadow", shadow_only, 0.0, wide, shadowed),
        ("a spring", springing, 0.0, wide, wide),
        ("there and back", visiting, 0.0, wide, wide),
        ("a glance", glancing, 0.0, near, near),
    ];
    for (what, effect, rotation, frame, covers) in cases {
        let drew = frames_of(RIGHT, effect, rotation, frame, covers);
        assert_eq!(drew.first(), Some(&(0, false)), "{what}: not at first");
        let on: Vec<u64> = drew
            .iter()
            .filter(|(_, on)| *on)
            .map(|(ms, _)| *ms)
            .collect();
        match what {
            "a glance" => assert_eq!(on, [48, 64, 80], "{what}: {drew:?}"),
            _ => assert!(on.len() > 4, "{what}: it shows there: {drew:?}"),
        }
        let (last, shown) = *drew.last().expect("frames");
        assert!(
            !shown && last > *on.last().expect("shown"),
            "{what}: and is erased"
        );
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
    let shown = frames_of(RIGHT, leaving(), 0.0, wide, wide);
    assert!(shown.iter().any(|(_, on)| *on), "the premise: {shown:?}");
    for desks in [
        [Desk::Monitors, Desk::Virtual(RIGHT)],
        [Desk::Virtual(OUT), Desk::Monitors],
    ] {
        let drew = frames_on(desks, RIGHT, leaving(), 0.0, wide, wide);
        assert_eq!(drew, [(0, false)], "{desks:?}");
    }
}

/// A ghost that its effect says stays where its window closed asks nothing of the output beside
/// it, turned by the user or not. One that says where it is drawn may come there, as far as is
/// told: that output draws on until its end, and shows none of it if it does not.
#[test]
fn an_output_draws_on_for_a_ghost_that_may_come_to_it() {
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
    for (what, effect, rotation, frame, comes) in [
        ("a fade", fades(), 0.0, near, false),
        ("a turned fade", fades(), square, over, false),
        ("a fade that tells its place", stays, 0.0, near, true),
        ("on its way off", leaves, 0.0, near, true),
    ] {
        let drew = frames_of(RIGHT, effect, rotation, frame, frame);
        assert!(drew.iter().all(|(_, shown)| !shown), "{what}: {drew:?}");
        let last = match comes {
            // The first frame past its end.
            true => 1008,
            false => 0,
        };
        assert_eq!(drew.last(), Some(&(last, false)), "{what}");
    }
}

/// A ghost that fades out and in again where it is: the output it lies on draws on while nothing
/// of it shows, and draws it again.
#[test]
fn an_output_draws_on_for_a_ghost_that_shows_nothing_for_a_while() {
    let here = rect(1000.0, 400.0, 1200.0, 500.0);
    let blinks = moving(1, &[(1.0, 0.0)], vec![Output::Alpha], |i| {
        let segment = |duration, to| SegmentParts {
            delay: Duration::ZERO,
            duration: Duration::from_millis(duration),
            to,
            curve: Curve::Linear,
        };
        let (whole, none) = (2 * i, 2 * i + 1);
        let waits = [(100, none), (300, none), (100, whole), (100, none)];
        Motion::Segments(waits.map(|(ms, to)| segment(ms, to)).to_vec())
    });
    let drew = frames_of(OUT, blinks, 0.0, here, here);
    let shown = |ms: u64| drew.contains(&(ms, true));
    assert!(shown(80) && !shown(240) && shown(480), "{drew:?}");
    assert_eq!(drew.last(), Some(&(608, false)), "until its end");
}
