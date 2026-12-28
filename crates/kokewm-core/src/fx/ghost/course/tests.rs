// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of a ghost's course: it holds the ghost wherever it is until its end, and nothing far from
//! its way.

use std::f64::consts::PI;

use super::*;

fn rect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

/// When a ghost's motion starts.
const FROM: u64 = 5_000;

/// 100 x 40 px whose middle lies at (`x`, 100), turned by `rotation`.
fn box_at(x: f64, rotation: f64) -> Stop {
    let (sin, cos) = (rotation.sin().abs(), rotation.cos().abs());
    let (w, h) = (50.0 * cos + 20.0 * sin, 50.0 * sin + 20.0 * cos);
    Stop {
        within: Some(rect(x - w, 100.0 - h, x + w, 100.0 + h)),
        rotation,
        arm: Some(50f64.hypot(20.0)),
    }
}

/// The course of the box over `ms`, its middle and its turn as `way` tells from the part of the
/// time that is past.
fn course(ms: u64, way: impl Fn(f64) -> (f64, f64)) -> Course {
    Course::of(
        at_ms(FROM),
        |t| t >= at_ms(FROM + ms),
        |t| {
            assert!(t < at_ms(FROM + ms), "asked once it is over");
            let past = t.saturating_duration_since(at_ms(FROM)).as_secs_f64();
            let (x, rotation) = way(past / (ms as f64 / 1000.0));
            box_at(x, rotation)
        },
    )
}

/// How far a ghost went, and its turn, when a part of its time in [0, 1] is past.
type Way = fn(f64) -> (f64, f64);

/// Whatever way it goes (at a constant pace, to and fro, swinging out past its end, round and
/// round, shaken in step with the stops it is looked at), what it covers at a time is where its
/// course comes to then.
#[test]
fn a_course_holds_the_ghost_wherever_it_goes() {
    let ways: [(&str, Way); 8] = [
        ("straight", |p| (300.0 * p, 0.0)),
        ("to and fro", |p| {
            (300.0 * (1.0 - (2.0 * p - 1.03).abs()), 0.0)
        }),
        ("swinging", |p| {
            (300.0 - 300.0 * (-5.0 * p).exp() * (12.0 * p).cos(), 0.0)
        }),
        ("turning", |p| (0.0, 1.5 * p)),
        ("round and round", |p| (80.0 * p, 20.0 * p)),
        ("shaken 8 times", |p| (100.0 * (16.0 * PI * p).sin(), 0.0)),
        ("shaken 16 times", |p| (100.0 * (32.0 * PI * p).sin(), 0.0)),
        ("rocked 8 times", |p| (0.0, 0.8 * (16.0 * PI * p).sin())),
    ];
    for (what, way) in ways {
        for ms in [3, 400, 7_000] {
            let course = course(ms, way);
            for step in 0..1_000 {
                let part = f64::from(step) / 1_000.0;
                let t = at_ms(FROM)
                    .checked_add(Duration::from_secs_f64(ms as f64 / 1000.0 * part))
                    .expect("a time");
                let (x, rotation) = way(part);
                let within = box_at(x, rotation).within.expect("drawn");
                for (x, y) in [
                    (within.left(), 100.0),
                    (within.right(), 100.0),
                    (x, within.top()),
                    (x, within.bottom()),
                ] {
                    let there = rect(x - 1e-3, y - 1e-3, x + 1e-3, y + 1e-3);
                    let held = course.comes_to(&there, t);
                    assert!(held, "{what} for {ms} ms: {part} of the way, at {x}, {y}");
                }
            }
        }
    }
}

/// One that stays comes to nothing around it; one that goes, not behind it, nor where it has been.
#[test]
fn a_course_comes_to_nothing_far_from_it() {
    let start = at_ms(FROM);
    let stays = course(400, |_| (0.0, 0.7));
    let whole = box_at(0.0, 0.7).within.expect("drawn");
    let beside = rect(whole.right(), 0.0, whole.right() + 500.0, 500.0);
    assert!(!stays.comes_to(&beside, start));

    let goes = course(400, |p| (400.0 * p, 0.0));
    let behind = rect(-500.0, 0.0, -65.0, 500.0);
    assert!(!goes.comes_to(&behind, start));
    let at_its_start = rect(-60.0, 90.0, -40.0, 110.0);
    assert!(goes.comes_to(&at_its_start, start));
    assert!(!goes.comes_to(&at_its_start, at_ms(FROM + 100)));
    let at_its_end = rect(449.0, 90.0, 500.0, 110.0);
    assert!(goes.comes_to(&at_its_end, start));
    assert!(!goes.comes_to(&at_its_end, at_ms(FROM + 410)), "it is over");
}

/// Where it may be is not known of one that does not end, nor of one a turn swings otherwise than
/// round: it may come anywhere, until its end. One that draws nothing comes nowhere.
#[test]
fn a_ghost_that_cannot_be_told_ahead_may_come_anywhere() {
    let far = rect(9_000.0, 9_000.0, 9_001.0, 9_001.0);
    let start = at_ms(FROM);
    let held = Course::of(start, |_| false, |_| box_at(0.0, 0.0));
    assert!(held.comes_to(&far, start) && held.comes_to(&far, at_ms(1_000_000)));

    let tilted = |rotation: fn(f64) -> f64| {
        let over = at_ms(FROM + 400);
        Course::of(
            start,
            |t| t >= over,
            |t| Stop {
                arm: None,
                ..box_at(0.0, rotation(t.since_origin().as_secs_f64()))
            },
        )
    };
    assert!(tilted(|t| t).comes_to(&far, start));
    assert!(!tilted(|t| t).comes_to(&far, at_ms(FROM + 410)));
    assert!(!tilted(|_| 0.3).comes_to(&far, start), "it does not turn");

    let clear = Course::of(
        start,
        |t| t >= at_ms(FROM + 400),
        |_| Stop {
            within: None,
            ..box_at(0.0, 0.0)
        },
    );
    assert!(!clear.comes_to(&rect(-1e6, -1e6, 1e6, 1e6), start));
}
