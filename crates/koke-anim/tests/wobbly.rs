// SPDX-License-Identifier: GPL-3.0-or-later
//! The wobbly model: determinism on the 1/240 s grid, the step cap, pure sampling, and the
//! exact return to the window's rectangle after a release (ADR-006 decisions 6 and 7).

use std::time::Duration;

use koke_anim::{Wobbly, WobblyError, WobblyMesh, WobblyParams};
use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_time::MonoTime;
use proptest::prelude::*;

type P = Point<f64, GlobalLogical>;

fn at_ns(ns: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_nanos(ns))
}

fn at_ms(ms: f64) -> MonoTime {
    at_ns((ms * 1e6).round() as u64)
}

fn ns_of(t: MonoTime) -> u64 {
    t.since_origin().as_nanos() as u64
}

/// The first 1/240 s grid point whose time, rounded up to the nanosecond, is at or after `t`.
fn point_at_or_after(t: MonoTime) -> u128 {
    let ns = u128::from(ns_of(t));
    let k = ns * 6 / 25_000_000;
    if (k * 25_000_000).div_ceil(6) < ns {
        k + 1
    } else {
        k
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
}

/// The control points of a mesh at rest on `r`: thirds of its width and height.
fn rest_points(r: Rect<f64, GlobalLogical>) -> [P; 16] {
    std::array::from_fn(|i| {
        let (col, row) = ((i % 4) as f64, (i / 4) as f64);
        Point::new(
            r.left() + col * r.width() / 3.0,
            r.top() + row * r.height() / 3.0,
        )
    })
}

fn is_rest_on(mesh: &WobblyMesh, r: Rect<f64, GlobalLogical>) -> bool {
    *mesh.points() == rest_points(r)
}

/// Some 1/240 s grid points start a millisecond in: the clock's origin is not on a frame.
const T0: f64 = 5_000.3;

fn scale(n: u32) -> Scale120 {
    Scale120::from_wire(n).unwrap()
}

/// A mesh grabbed and dragged 300 px to the right over 100 ms, with pointer events every
/// 8 ms, still held.
fn dragged() -> (Wobbly, MonoTime) {
    let r = rect(100.0, 100.0, 800.0, 600.0);
    let mut w = Wobbly::new(r, Scale120::ONE, WobblyParams::WAYFIRE, at_ms(T0));
    w.grab(Point::new(500.0, 400.0), at_ms(T0));
    let mut t = T0;
    for i in 1..=12 {
        t = T0 + 8.0 * f64::from(i);
        w.drag_to(Point::new(100.0 + 25.0 * f64::from(i), 100.0), at_ms(t));
    }
    (w, at_ms(t))
}

#[test]
fn a_new_mesh_is_exactly_its_rectangle() {
    let r = rect(10.5, -20.0, 333.0, 101.0);
    let w = Wobbly::new(r, scale(150), WobblyParams::WAYFIRE, at_ms(T0));
    assert!(w.is_settled());
    assert!(!w.is_grabbed());
    assert!(is_rest_on(&w.sample(at_ms(T0)), r));
    assert_eq!(w.sample(at_ms(T0)).bounds(), r);
}

#[test]
fn stepping_in_two_calls_equals_stepping_in_one() {
    let (a, t) = dragged();
    let mut split = a.clone();
    let mut whole = a;
    split.step(t.checked_add(Duration::from_millis(100)).unwrap());
    split.step(t.checked_add(Duration::from_millis(110)).unwrap());
    whole.step(t.checked_add(Duration::from_millis(110)).unwrap());
    assert_eq!(split, whole);
}

#[test]
fn a_step_to_the_past_does_nothing() {
    let (mut w, t) = dragged();
    w.step(t.checked_add(Duration::from_millis(50)).unwrap());
    let before = w.clone();
    w.step(t);
    w.step(t.checked_add(Duration::from_millis(50)).unwrap());
    assert_eq!(w, before);
}

#[test]
fn the_order_outputs_sample_in_does_not_matter() {
    let (mut w, t) = dragged();
    // A 144 Hz and a 60 Hz output, each stepping to its own target, then sampling it.
    let fast = t.checked_add(Duration::from_nanos(6_944_444)).unwrap();
    let slow = t.checked_add(Duration::from_nanos(16_666_667)).unwrap();
    let mut other = w.clone();

    w.step(fast);
    let fast_first = w.sample(fast);
    w.step(slow);
    let slow_second = w.sample(slow);

    other.step(slow);
    let slow_first = other.sample(slow);
    let fast_second = other.sample(fast);

    assert_eq!(fast_first, fast_second);
    assert_eq!(slow_first, slow_second);
    assert_eq!(w, other);
}

#[test]
fn a_sample_interpolates_between_grid_states() {
    let (mut w, t) = dragged();
    let later = t.checked_add(Duration::from_millis(30)).unwrap();
    w.step(later);
    // A grid point and the next, 1/240 s apart, and their midpoint.
    let k = ns_of(t) * 6 / 25_000_000 + 2;
    let a = at_ns((k * 25_000_000).div_ceil(6));
    let b = at_ns(((k + 1) * 25_000_000).div_ceil(6));
    let mid = at_ns(((2 * k + 1) * 25_000_000).div_ceil(12));
    let (ma, mb, mm) = (w.sample(a), w.sample(b), w.sample(mid));
    for i in 0..16 {
        let (pa, pb, pm) = (ma.points()[i], mb.points()[i], mm.points()[i]);
        assert!((pm.x() - (pa.x() + pb.x()) / 2.0).abs() < 1e-4, "point {i}");
        assert!((pm.y() - (pa.y() + pb.y()) / 2.0).abs() < 1e-4, "point {i}");
    }
}

#[test]
fn the_anchor_follows_the_rectangle() {
    let (mut w, t) = dragged();
    let later = t.checked_add(Duration::from_millis(20)).unwrap();
    w.step(later);
    assert!(w.is_grabbed());
    assert_eq!(w.rect(), rect(400.0, 100.0, 800.0, 600.0));
    // The grab at (500, 400) took the nearest control point, (366.67, 300) + ... = index 5
    // or 6; whichever, it sits exactly on its place on the moved rectangle.
    let mesh = w.sample(later);
    let rest = rest_points(w.rect());
    assert!(
        (0..16).any(|i| mesh.points()[i] == rest[i]),
        "the anchor is on the rectangle"
    );
    assert!(!w.is_settled(), "the rest of the mesh lags behind");
}

#[test]
fn up_to_the_cap_a_step_integrates_and_past_it_the_mesh_jumps_to_rest() {
    let (w, t) = dragged();
    // The state is on the grid point at or after t; 61 more steps are allowed.
    let k = point_at_or_after(t);
    let within = at_ns(((k + 61) * 25_000_000).div_ceil(6) as u64);
    let beyond = at_ns(((k + 62) * 25_000_000).div_ceil(6) as u64);

    let mut stepped = w.clone();
    stepped.step(within);
    assert!(
        !stepped.is_settled(),
        "61 steps after the drag it still wobbles"
    );

    let mut jumped = w;
    jumped.step(beyond);
    assert!(jumped.is_settled());
    assert!(jumped.is_grabbed(), "a jump keeps the grab");
    assert!(is_rest_on(&jumped.sample(beyond), jumped.rect()));
    // Every earlier time sees the end state too.
    assert!(is_rest_on(&jumped.sample(t), jumped.rect()));
}

#[test]
fn a_jump_puts_the_mesh_at_rest_and_keeps_the_grab() {
    let (mut w, t) = dragged();
    w.jump(t);
    assert!(w.is_settled());
    assert!(w.is_grabbed());
    assert!(is_rest_on(&w.sample(t), w.rect()));
    // The grab goes on: a drag wobbles again.
    w.drag_to(Point::new(500.0, 100.0), t);
    w.step(t.checked_add(Duration::from_millis(20)).unwrap());
    assert!(!w.is_settled());
}

#[test]
fn a_change_does_not_rewrite_the_states_before_it() {
    let (mut w, t) = dragged();
    let later = t.checked_add(Duration::from_millis(40)).unwrap();
    w.step(later);
    let before = w.sample(t);
    w.drag_to(Point::new(-500.0, 300.0), later);
    assert_eq!(w.sample(t), before);
}

#[test]
fn bad_parameters_are_refused() {
    assert_eq!(
        WobblyParams::new(0.0, 8.0),
        Err(WobblyError::OutOfRange {
            name: "friction",
            value: 0.0
        })
    );
    assert!(matches!(
        WobblyParams::new(3.0, 51.0),
        Err(WobblyError::OutOfRange {
            name: "spring_k",
            ..
        })
    ));
    assert!(WobblyParams::new(3.0, f64::NAN).is_err());
    assert_eq!(WobblyParams::new(3.0, 8.0), Ok(WobblyParams::WAYFIRE));
}

/// A pointer event of a scenario, at a time in ms after the grab.
#[derive(Clone, Copy, Debug)]
enum Event {
    /// The window's rectangle moves to this origin.
    Drag(f64, f64),
    /// The window's rectangle takes this size at this origin.
    Resize(f64, f64, f64, f64),
    Release,
    /// The pointer grabs again at this point.
    Grab(f64, f64),
}

struct Scenario {
    name: &'static str,
    rect: (f64, f64, f64, f64),
    grab: (f64, f64),
    events: Vec<(f64, Event)>,
}

/// Pointer events every `period` ms moving the origin from `from` to `to` over `ms`.
fn drag_line(
    start: f64,
    ms: f64,
    period: f64,
    from: (f64, f64),
    to: (f64, f64),
) -> Vec<(f64, Event)> {
    let n = (ms / period).round() as u32;
    (1..=n)
        .map(|i| {
            let f = f64::from(i) / f64::from(n);
            (
                start + period * f64::from(i),
                Event::Drag(
                    (from.0 + (to.0 - from.0) * f).round(),
                    (from.1 + (to.1 - from.1) * f).round(),
                ),
            )
        })
        .collect()
}

/// The eight grab-and-drag scenarios of m4-plan 2.1 の 3.
fn scenarios() -> Vec<Scenario> {
    let mut v = Vec::new();
    // A fling: 400 px in 100 ms, released while moving.
    let mut events = drag_line(0.0, 100.0, 8.0, (100.0, 100.0), (500.0, 100.0));
    events.push((104.0, Event::Release));
    v.push(Scenario {
        name: "fling",
        rect: (100.0, 100.0, 800.0, 600.0),
        grab: (500.0, 120.0),
        events,
    });
    // A slow drag, held still, then released.
    let mut events = drag_line(0.0, 1000.0, 8.0, (100.0, 100.0), (300.0, 250.0));
    events.push((1200.0, Event::Release));
    v.push(Scenario {
        name: "slow",
        rect: (100.0, 100.0, 800.0, 600.0),
        grab: (110.0, 110.0),
        events,
    });
    // A diagonal across outputs, grabbed at a corner.
    let mut events = drag_line(0.0, 300.0, 7.0, (0.0, 0.0), (2560.0, 1440.0));
    events.push((300.0, Event::Release));
    v.push(Scenario {
        name: "diagonal",
        rect: (0.0, 0.0, 1280.0, 720.0),
        grab: (1280.0, 720.0),
        events,
    });
    // A shake: five swings of ±150 px at 60 Hz events.
    let mut events = Vec::new();
    for swing in 0..5 {
        let (a, b) = if swing % 2 == 0 {
            (200.0, 500.0)
        } else {
            (500.0, 200.0)
        };
        events.extend(drag_line(
            100.0 * f64::from(swing),
            100.0,
            16.7,
            (a, 200.0),
            (b, 200.0),
        ));
    }
    events.push((520.0, Event::Release));
    v.push(Scenario {
        name: "shake",
        rect: (200.0, 200.0, 640.0, 480.0),
        grab: (520.0, 210.0),
        events,
    });
    // A tiny window.
    let mut events = drag_line(0.0, 150.0, 8.0, (50.0, 50.0), (650.0, 50.0));
    events.push((150.0, Event::Release));
    v.push(Scenario {
        name: "tiny",
        rect: (50.0, 50.0, 64.0, 48.0),
        grab: (60.0, 55.0),
        events,
    });
    // A window as large as a 4K output, released at 2000 px/s.
    let mut events = drag_line(0.0, 200.0, 4.0, (0.0, 0.0), (400.0, 0.0));
    events.push((200.0, Event::Release));
    v.push(Scenario {
        name: "huge-fast",
        rect: (0.0, 0.0, 3840.0, 2160.0),
        grab: (1920.0, 20.0),
        events,
    });
    // Released, grabbed again while it wobbles, dragged back, released.
    let mut events = drag_line(0.0, 100.0, 8.0, (100.0, 100.0), (600.0, 100.0));
    events.push((100.0, Event::Release));
    events.push((180.0, Event::Grab(700.0, 400.0)));
    events.extend(drag_line(180.0, 100.0, 8.0, (600.0, 100.0), (200.0, 300.0)));
    events.push((290.0, Event::Release));
    v.push(Scenario {
        name: "regrab",
        rect: (100.0, 100.0, 800.0, 600.0),
        grab: (150.0, 150.0),
        events,
    });
    // A maximized window dragged off its maximized size (it shrinks under the pointer).
    let mut events = vec![(30.0, Event::Resize(500.0, 0.0, 1200.0, 800.0))];
    events.extend(drag_line(30.0, 200.0, 8.0, (500.0, 0.0), (700.0, 300.0)));
    events.push((240.0, Event::Release));
    v.push(Scenario {
        name: "unmaximize",
        rect: (0.0, 0.0, 2560.0, 1440.0),
        grab: (1100.0, 15.0),
        events,
    });
    v
}

/// The 144 Hz frame targets of one output, from `from` for `ms`.
fn frames(from: f64, ms: f64) -> impl Iterator<Item = f64> {
    let period = 1000.0 / 144.0;
    let n = (ms / period).ceil() as u32;
    (1..=n).map(move |i| from + period * f64::from(i))
}

/// Runs a scenario at `scale` with a 144 Hz output; returns the simulation time from the last
/// release to rest, or None if the mesh was not at rest 3 s after it.
fn settle_after_release(s: &Scenario, scale: Scale120) -> Option<f64> {
    let (x, y, w, h) = s.rect;
    let mut wob = Wobbly::new(rect(x, y, w, h), scale, WobblyParams::WAYFIRE, at_ms(T0));
    wob.grab(Point::new(s.grab.0, s.grab.1), at_ms(T0));
    let last_event = s.events.last().map_or(0.0, |&(t, _)| t);
    let mut events = s.events.iter().peekable();
    let mut released_at = None;
    for frame in frames(T0, last_event + 3_100.0) {
        while let Some(&&(t, event)) = events.peek() {
            if T0 + t > frame {
                break;
            }
            let now = at_ms(T0 + t);
            match event {
                Event::Drag(x, y) => wob.drag_to(Point::new(x, y), now),
                Event::Resize(x, y, w, h) => wob.resize(rect(x, y, w, h), now),
                Event::Release => {
                    wob.release(now);
                    released_at = Some(T0 + t);
                }
                Event::Grab(x, y) => {
                    wob.grab(Point::new(x, y), now);
                    released_at = None;
                }
            }
            events.next();
        }
        wob.step(at_ms(frame));
        let mesh = wob.sample(at_ms(frame));
        if let Some(released) = released_at
            && events.peek().is_none()
        {
            if wob.is_settled() {
                // From the grid point it settled on, the mesh is exactly the rectangle; the
                // frame, up to 1/240 s before it, is within the threshold of rest.
                let settled_point = at_ms(frame + 1000.0 / 240.0);
                assert!(
                    is_rest_on(&wob.sample(settled_point), wob.rect()),
                    "{}: a settled mesh is exactly the rectangle",
                    s.name
                );
                let rest = rest_points(wob.rect());
                let within = 0.25 / scale.as_f64();
                for (p, r) in mesh.points().iter().zip(rest) {
                    assert!(
                        (p.x() - r.x()).hypot(p.y() - r.y()) <= within + 1e-9,
                        "{}: the frame before rest is within it",
                        s.name
                    );
                }
                return Some(frame - released);
            }
            if frame - released > 3_000.0 {
                return None;
            }
        }
    }
    None
}

/// m4-plan 2.1 の 3: every scenario settles exactly on the rectangle within 3 s of simulation
/// after the release, at every scale n/120 for n = 1..=1920.
#[test]
fn every_scenario_settles_exactly_within_three_seconds_at_every_scale() {
    let scenarios = scenarios();
    // One thread per scenario: 1920 scales each.
    let slowest: Vec<(f64, u32)> = std::thread::scope(|scope| {
        let runs: Vec<_> = scenarios
            .iter()
            .map(|s| {
                scope.spawn(move || {
                    let mut slowest = (0.0, 0);
                    for n in 1..=Scale120::MAX_WIRE {
                        let settle = settle_after_release(s, scale(n)).unwrap_or_else(|| {
                            panic!("{} at scale {n}/120 is not at rest 3 s after", s.name)
                        });
                        if settle > slowest.0 {
                            slowest = (settle, n);
                        }
                    }
                    slowest
                })
            })
            .collect();
        runs.into_iter()
            .map(|run| {
                run.join()
                    .expect("a scenario's thread panics only on a failure")
            })
            .collect()
    });
    // The measurement ADR-027 decision 8 records (`cargo test -- --nocapture`).
    for (s, (ms, n)) in scenarios.iter().zip(slowest) {
        println!(
            "wobbly settle: {:<10} slowest {ms:7.1} ms at scale {n}/120",
            s.name
        );
    }
}

proptest! {
    /// However a span is cut into steps, the state at its end is the same.
    #[test]
    fn any_cut_of_a_span_into_steps_ends_in_the_same_state(
        cuts in proptest::collection::vec(0u64..250_000_000, 0..8),
    ) {
        let (base, t) = dragged();
        let end = t.checked_add(Duration::from_millis(250)).unwrap();
        let mut whole = base.clone();
        whole.step(end);
        let mut cut = base;
        let mut times: Vec<u64> = cuts.iter().map(|c| ns_of(t) + c).collect();
        times.sort_unstable();
        for ns in times {
            cut.step(at_ns(ns));
        }
        cut.step(end);
        prop_assert_eq!(cut, whole);
    }

    /// A sample within the held span does not depend on the steps taken to reach it.
    #[test]
    fn a_sample_does_not_depend_on_the_steps_before_it(
        cuts in proptest::collection::vec(0u64..200_000_000, 0..8),
        probe in 0u64..200_000_000,
    ) {
        let (base, t) = dragged();
        let end = t.checked_add(Duration::from_millis(200)).unwrap();
        let mut whole = base.clone();
        whole.step(end);
        let mut cut = base;
        for c in cuts {
            cut.step(at_ns(ns_of(t) + c));
            let _ = cut.sample(at_ns(ns_of(t) + c));
        }
        cut.step(end);
        let at = at_ns(ns_of(t) + probe);
        prop_assert_eq!(cut.sample(at), whole.sample(at));
    }
}

/// CP-M4-2's K2-2: whether the mesh rests at a time is a pure function of the time, as its
/// sample is: a time before the settling sees the mesh in motion even once the state settled,
/// and a mesh that rests where its last held states rest says so.
#[test]
fn whether_a_mesh_rests_at_a_time_follows_its_sample_there() {
    let (mut w, t) = dragged();
    assert!(!w.rests_at(t), "dragged and wobbling");
    w.release(t);
    let mut now = t;
    while !w.is_settled() {
        now = now.checked_add(Duration::from_millis(5)).unwrap();
        w.step(now);
    }
    // The settled state is held at the grid point at or after `now`: a frame on the grid
    // after it sees the rest.
    now = now.checked_add(Duration::from_millis(5)).unwrap();
    w.step(now);
    let r = w.rect();
    assert!(w.rests_at(now), "settled at {now:?}");
    assert!(is_rest_on(&w.sample(now), r));
    // 25 ms before, the sample was still in motion.
    let before = MonoTime::from_since_origin(now.since_origin() - Duration::from_millis(25));
    assert!(!is_rest_on(&w.sample(before), r));
    assert!(!w.rests_at(before), "in motion at {before:?}");
    // A held mesh that settled rests too, even while the pointer holds it.
    let mut held = Wobbly::new(r, Scale120::ONE, WobblyParams::WAYFIRE, now);
    held.grab(Point::new(r.left() + 1.0, r.top() + 1.0), now);
    let later = now.checked_add(Duration::from_secs(4)).unwrap();
    for ms in (0..=4000).step_by(10) {
        held.step(now.checked_add(Duration::from_millis(ms)).unwrap());
    }
    assert!(held.is_grabbed());
    assert!(held.rests_at(later));
}

/// CP-M4-2's K2-2: a mesh that rests from a time on rests at every later time: not while the
/// pointer holds it, not while a kick it got has not moved it yet, not while a held state
/// after the time is in motion.
#[test]
fn a_mesh_rests_from_a_time_on_only_if_every_later_sample_rests() {
    let r = rect(100.0, 100.0, 300.0, 200.0);
    let t0 = at_ms(T0);
    let mut w = Wobbly::new(r, Scale120::ONE, WobblyParams::WAYFIRE, t0);
    assert!(w.rests_since(t0), "a new mesh rests");
    // Grabbed and let go at once: the kick has not moved anything yet.
    w.grab(Point::new(101.0, 101.0), t0);
    assert!(!w.rests_since(t0), "held");
    w.release(t0);
    assert!(w.rests_at(t0), "nothing moved yet");
    assert!(!w.rests_since(t0), "but it will");
    let mut now = t0;
    while !w.is_settled() {
        now = now.checked_add(Duration::from_millis(5)).unwrap();
        w.step(now);
    }
    now = now.checked_add(Duration::from_millis(5)).unwrap();
    w.step(now);
    assert!(w.rests_since(now), "settled");
    let before = MonoTime::from_since_origin(now.since_origin() - Duration::from_millis(100));
    assert!(!w.rests_since(before), "in motion 100 ms before");
}

/// A mesh carried from its rectangle onto another keeps each point's place relative to the
/// rectangle, scaled with its size; carried onto the same rectangle it is the same mesh, bit
/// for bit (kokewm-core's fx: a window placed where the springs were not told of).
#[test]
fn a_carried_mesh_keeps_its_place_relative_to_the_rectangle() {
    let from = rect(100.0, 50.0, 400.0, 300.0);
    let mut w = Wobbly::new(from, Scale120::ONE, WobblyParams::WAYFIRE, at_ms(0.0));
    w.grab(P::new(110.0, 60.0), at_ms(0.0));
    w.drag_to(P::new(160.0, 90.0), at_ms(30.0));
    let from = w.rect();
    let mesh = w.sample(at_ms(40.0));
    assert_eq!(mesh.carried(from, from), mesh);

    let to = rect(900.0, 500.0, 800.0, 150.0);
    let carried = mesh.carried(from, to);
    for (p, q) in mesh.points().iter().zip(carried.points()) {
        let want = P::new(
            to.left() + (p.x() - from.left()) * 2.0,
            to.top() + (p.y() - from.top()) * 0.5,
        );
        assert!((q.x() - want.x()).abs() < 1e-9 && (q.y() - want.y()).abs() < 1e-9);
    }
}
