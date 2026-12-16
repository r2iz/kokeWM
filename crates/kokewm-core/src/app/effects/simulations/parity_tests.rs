// SPDX-License-Identifier: GPL-3.0-or-later
//! The parity of the default package's Wobbly (m7-plan chapter 7's "S: wobbly" row; S4): the
//! C# `Wobbly` as a stage-4 host declares it (the wire fixture `simulation-default`), taken
//! through the app's mapping ([`super::compile`]) and run by kokeWM's rules
//! ([`koke_anim::IrSimulation`]), gives the control points of `koke_anim::Wobbly` (the
//! reference) bit for bit, point by point of the 1/240 s grid, and the same rest at each
//! point: N2's eight scenarios at the golden's scales n/120 and at its three
//! `[effects.wobbly]` values (Wayfire's and two others), as `koke-anim`'s golden
//! (`testdata/wobbly-golden.txt`) records them. The differences are the contract's: the
//! declared mesh is clamped to the rest rectangle grown by its reach, 2,048 logical px
//! (m7-stage4-freeze 1.7; U3, J-6424), which only `diagonal` at the third values (friction 6,
//! spring_k 4: 2,383.9 px) passes, and a mesh let go that has not come to rest 3 s after its
//! release rests then (its `settle_ms`; m7-plan 4.5), which the reference does not (the
//! golden's runs that do not settle within 3 s). A window held through a forced rest keeps
//! its grab, as the reference's does (U1, J-6550).

use std::time::Duration;

use koke_anim::{IrSimulation, Wobbly, WobblyParams};
use koke_geom::{GlobalLogical, Point, Rect, Scale120};
use koke_time::MonoTime;

const GOLDEN: &str = include_str!("../../../../../koke-anim/testdata/wobbly-golden.txt");
/// The golden's clock origin, in ms (N2's `T0`).
const T0: f64 = 5_000.3;
/// The golden's runs go on this many grid points after their last event at most.
const AFTER_LAST_EVENT: u128 = 720;
/// The declared Wobbly's reach (the contract's most).
const REACH: f64 = 2048.0;

fn at_ns(ns: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_nanos(ns))
}

fn at_ms(ms: f64) -> MonoTime {
    at_ns((ms * 1e6).round() as u64)
}

fn point_at_or_after(t: MonoTime) -> u128 {
    let ns = t.since_origin().as_nanos();
    let k = ns * 6 / 25_000_000;
    if (k * 25_000_000).div_ceil(6) < ns {
        k + 1
    } else {
        k
    }
}

fn point(k: u128) -> MonoTime {
    at_ns(u64::try_from((k * 25_000_000).div_ceil(6)).expect("points within u64 ns"))
}

fn edges(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Drag(f64, f64),
    Resize(Rect<f64, GlobalLogical>),
    Release,
    Grab(f64, f64),
    /// The window's output's scale is now n/120 (it moved to another output).
    Scale(u32),
}

#[derive(Debug)]
struct Scenario {
    name: String,
    rest: Rect<f64, GlobalLogical>,
    grab: (f64, f64),
    /// Each at its grid point after the grab's.
    events: Vec<(u128, Event)>,
    /// The golden's runs: (n, friction, spring_k, points, fnv).
    runs: Vec<(u32, f64, f64, u128, u64)>,
}

fn numbers(words: &[&str]) -> Vec<f64> {
    words.iter().map(|w| w.parse().expect("a number")).collect()
}

/// The golden's scenarios, their events and runs.
fn scenarios() -> Vec<Scenario> {
    let mut out: Vec<Scenario> = Vec::new();
    for line in GOLDEN.lines().filter(|l| !l.starts_with('#')) {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["scenario", name, "rest", l, t, r, b, "grab", x, y] => {
                let n = numbers(&[l, t, r, b, x, y]);
                out.push(Scenario {
                    name: (*name).to_owned(),
                    rest: edges(n[0], n[1], n[2], n[3]),
                    grab: (n[4], n[5]),
                    events: Vec::new(),
                    runs: Vec::new(),
                });
            }
            ["event", at, rest @ ..] => {
                let at: u128 = at.parse().expect("a point");
                let event = match rest {
                    ["drag", l, t, ..] => {
                        let n = numbers(&[l, t]);
                        Event::Drag(n[0], n[1])
                    }
                    ["resize", l, t, r, b] => {
                        let n = numbers(&[l, t, r, b]);
                        Event::Resize(edges(n[0], n[1], n[2], n[3]))
                    }
                    ["release"] => Event::Release,
                    ["grab", x, y] => {
                        let n = numbers(&[x, y]);
                        Event::Grab(n[0], n[1])
                    }
                    other => panic!("an event {other:?}"),
                };
                out.last_mut().expect("a scenario").events.push((at, event));
            }
            [
                "run",
                _,
                n,
                friction,
                spring_k,
                "points",
                points,
                "settled",
                _,
                "fnv",
                fnv,
            ] => {
                out.last_mut().expect("a scenario").runs.push((
                    n.parse().expect("a scale"),
                    friction.parse().expect("a friction"),
                    spring_k.parse().expect("a spring_k"),
                    points.parse().expect("points"),
                    u64::from_str_radix(fnv, 16).expect("a digest"),
                ));
            }
            ["check", ..] | [] => {}
            other => panic!("a golden line {other:?}"),
        }
    }
    out
}

struct Fnv(u64);

impl Fnv {
    fn feed(&mut self, bits: u64) {
        for byte in bits.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

fn positions(mesh: &koke_anim::WobblyMesh) -> [f64; 32] {
    let mut out = [0.0; 32];
    for (i, p) in mesh.points().iter().enumerate() {
        out[2 * i] = p.x();
        out[2 * i + 1] = p.y();
    }
    out
}

/// The control points' places on `rest`: its thirds, row by row.
fn rest_of(rest: Rect<f64, GlobalLogical>) -> [f64; 32] {
    std::array::from_fn(|i| {
        let (point, axis) = (i / 2, i % 2);
        if axis == 0 {
            rest.left() + (point % 4) as f64 * rest.width() / 3.0
        } else {
            rest.top() + (point / 4) as f64 * rest.height() / 3.0
        }
    })
}

/// `p` clamped to `rest` grown by the declared reach, as kokeWM holds a declared mesh.
fn clamped(p: [f64; 32], rest: Rect<f64, GlobalLogical>) -> [f64; 32] {
    let (l, t) = (rest.left() - REACH, rest.top() - REACH);
    let (r, b) = (rest.right() + REACH, rest.bottom() + REACH);
    std::array::from_fn(|i| {
        if i % 2 == 0 {
            p[i].clamp(l, r)
        } else {
            p[i].clamp(t, b)
        }
    })
}

/// What one run of the reference and the declared Wobbly side by side gave.
struct Ran {
    /// The reference's digest.
    fnv: u64,
    /// Its points.
    points: u128,
    /// The points where the declared one differs (the first few).
    differences: Vec<String>,
    /// Whether the reach clamped a point of the reference.
    clamped: bool,
}

/// One run of scenario `s` at scale `n`/120 and `[effects.wobbly]`'s `friction` and
/// `spring_k`, the reference and the declared Wobbly side by side.
fn run(s: &Scenario, n: u32, friction: f64, spring_k: f64) -> Ran {
    let scale = Scale120::from_wire(n).expect("a scale");
    let params = WobblyParams::new(friction, spring_k).expect("in range");
    let named = |path: &str| match path {
        "effects.wobbly.friction" => friction,
        "effects.wobbly.spring_k" => spring_k,
        "effects.wobbly.enabled" => 1.0,
        other => panic!("the Wobbly reads {other}"),
    };
    let declared = super::default_wobbly::fx_wobbly(1);
    let settle = u128::from(declared.body.settle_ms()) * 240 / 1000;
    let t0 = at_ms(T0);
    let mut reference = Wobbly::new(s.rest, scale, params, t0);
    let mut sim = IrSimulation::new(s.rest, scale, declared.body, &named, t0);
    let grab = Point::new(s.grab.0, s.grab.1);
    reference.grab(grab, t0);
    sim.grab(grab, t0);
    let start = point_at_or_after(t0);
    let last = s.events.last().map_or(start, |&(k, _)| start + k);
    let mut fnv = Fnv(0xcbf2_9ce4_8422_2325);
    let mut differences = Vec::new();
    let mut was_clamped = false;
    let mut pending = s.events.iter().peekable();
    let mut released: Option<u128> = None;
    let mut k = start;
    while k < last + AFTER_LAST_EVENT {
        k += 1;
        let now = point(k);
        reference.step(now);
        sim.step(now);
        let want = positions(&reference.sample(now));
        for bits in want.map(f64::to_bits) {
            fnv.feed(bits);
        }
        let settled_out = released.is_some_and(|at| k >= at + settle);
        let want = if settled_out {
            rest_of(reference.rect())
        } else {
            let within = clamped(want, reference.rect());
            was_clamped |= within != want;
            within
        };
        let got = positions(&sim.sample(now));
        if differences.len() < 4 {
            if let Some(i) = (0..32).find(|&i| want[i].to_bits() != got[i].to_bits()) {
                differences.push(format!(
                    "point {}: slot {i} {} != {}",
                    k - start,
                    got[i],
                    want[i]
                ));
            } else if !settled_out && reference.is_settled() != sim.is_settled() {
                differences.push(format!(
                    "point {}: settled {} != {}",
                    k - start,
                    sim.is_settled(),
                    reference.is_settled()
                ));
            }
        }
        while let Some(&&(at, event)) = pending.peek() {
            if start + at != k {
                break;
            }
            match event {
                Event::Drag(x, y) => {
                    reference.drag_to(Point::new(x, y), now);
                    sim.drag_to(Point::new(x, y), now);
                }
                Event::Resize(rect) => {
                    reference.resize(rect, now);
                    sim.resize(rect, now);
                }
                Event::Release => {
                    reference.release(now);
                    sim.release(now);
                    released = Some(k);
                }
                Event::Grab(x, y) => {
                    released = None;
                    reference.grab(Point::new(x, y), now);
                    sim.grab(Point::new(x, y), now);
                }
                Event::Scale(n) => {
                    let scale = Scale120::from_wire(n).expect("a scale");
                    reference.set_scale(scale);
                    sim.set_scale(scale);
                }
            }
            pending.next();
        }
        if k > last && reference.is_settled() {
            break;
        }
    }
    Ran {
        fnv: fnv.0,
        points: k - start,
        differences,
        clamped: was_clamped,
    }
}

/// N2's 8 scenarios × 7 scales × 3 values of `[effects.wobbly]` (168 runs): the declared
/// Wobbly's points are the reference's, point for point and bit for bit, and it rests at the
/// same points; the reference runs as the golden recorded it. Since U3 (J-6424: reach 2,048)
/// no run is clamped but `diagonal` at friction 6 and spring_k 4, whose control points go
/// 2,383.9 logical px out (the golden's note), at every scale: Wayfire's values and the
/// second ones are the reference's whole, `diagonal`'s 1,531 px and `unmaximize`'s 851 px too.
#[test]
fn the_default_wobbly_runs_the_reference_s_points_bit_for_bit() {
    let scenarios = scenarios();
    assert_eq!(scenarios.len(), 8, "N2's scenarios");
    let mut failures = Vec::new();
    let mut clamped = Vec::new();
    let mut runs = 0;
    for s in &scenarios {
        for &(n, friction, spring_k, points, digest) in &s.runs {
            let ran = run(s, n, friction, spring_k);
            runs += 1;
            assert_eq!(
                (ran.fnv, ran.points),
                (digest, points),
                "{} at {n} {friction} {spring_k}: the reference as the golden has it",
                s.name
            );
            if !ran.differences.is_empty() {
                failures.push(format!(
                    "{} at {n} {friction} {spring_k}: {:?}",
                    s.name, ran.differences
                ));
            }
            if ran.clamped {
                clamped.push(format!("{} at {n} {friction} {spring_k}", s.name));
            }
        }
    }
    assert_eq!(runs, 168, "every run of the golden");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let past_2048: Vec<String> = [1, 90, 120, 150, 180, 240, 1920]
        .map(|n| format!("diagonal at {n} 6 4"))
        .into();
    assert_eq!(clamped, past_2048, "the runs the reach clamps");
}

/// The scenario N2's runs do not have (J-6426): a grabbed window held still until its mesh
/// rests, then dragged again. The reference puts a resting mesh at its rest place with no
/// velocity, its anchor kept, and steps on from there; the declared one does the same.
#[test]
fn a_held_mesh_that_rests_goes_on_from_its_rest_as_the_reference_does() {
    let rest = edges(100.0, 100.0, 900.0, 700.0);
    let mut s = Scenario {
        name: "held".into(),
        rest,
        grab: (500.0, 120.0),
        events: Vec::new(),
        runs: Vec::new(),
    };
    // A fling, held still two seconds, then dragged again and let go.
    for i in 1..=12u32 {
        s.events.push((
            u128::from(2 * i),
            Event::Drag(100.0 + 30.0 * f64::from(i), 100.0),
        ));
    }
    for i in 1..=12u32 {
        s.events.push((
            u128::from(600 + 2 * i),
            Event::Drag(460.0 - 20.0 * f64::from(i), 100.0 + 10.0 * f64::from(i)),
        ));
    }
    s.events.push((630, Event::Release));
    let differences = run(&s, 120, 3.0, 8.0).differences;
    assert!(differences.is_empty(), "{differences:?}");
}

/// What N2's runs leave out: the window's output's scale changing while it is dragged and
/// while it settles (the `scale` entry), and `[effects.wobbly]`'s values at the ends of their
/// range (0, 50] and between them; the declared Wobbly's points are the reference's.
#[test]
fn the_default_wobbly_runs_the_reference_s_points_across_scales_and_the_range() {
    let scenarios = scenarios();
    let mut failures = Vec::new();
    for s in scenarios
        .iter()
        .filter(|s| ["fling", "shake", "regrab"].contains(&s.name.as_str()))
    {
        let mut moved = Scenario {
            name: format!("{} across scales", s.name),
            rest: s.rest,
            grab: s.grab,
            events: s.events.clone(),
            runs: Vec::new(),
        };
        let last = moved.events.last().map_or(0, |&(k, _)| k);
        moved.events.push((last / 2, Event::Scale(180)));
        moved.events.push((last + 5, Event::Scale(90)));
        moved.events.sort_by_key(|&(k, _)| k);
        for (friction, spring_k) in [
            (3.0, 8.0),
            (50.0, 50.0),
            (0.5, 50.0),
            (50.0, 0.5),
            (0.5, 0.5),
            (10.0, 25.0),
        ] {
            for (scenario, n) in [(s, 120), (s, 180), (&moved, 120), (&moved, 240)] {
                let differences = run(scenario, n, friction, spring_k).differences;
                if !differences.is_empty() {
                    failures.push(format!(
                        "{} at {n} {friction} {spring_k}: {differences:?}",
                        scenario.name
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// How a held window's frames stop for a while.
#[derive(Clone, Copy, Debug)]
enum Pause {
    /// No frame and no event for this many ms (a quiet desktop, or a stall): the next drag's
    /// catch-up is over the 61-step cap.
    Quiet(u64),
    /// The simulation clock jumps this many ms (fx's `jump`: a resume, a clock jump).
    ClockJump(u64),
}

/// The first slot where the declared Wobbly's mesh at `t` is not the reference's, bit for bit.
fn mismatch(reference: &Wobbly, sim: &IrSimulation, t: MonoTime) -> Option<String> {
    let (want, got) = (positions(&reference.sample(t)), positions(&sim.sample(t)));
    (0..32)
        .find(|&i| want[i].to_bits() != got[i].to_bits())
        .map(|i| format!("slot {i} {} != {}", got[i], want[i]))
}

/// U1 (J-6550): a window the pointer holds, dragged at 60 Hz, paused (no frame for 0.4 s on a
/// quiet desktop, the simulation clock jumped, a 5 s stall) and dragged on: the declared
/// default Wobbly's mesh is `koke_anim::Wobbly`'s bit for bit at every frame, at times inside
/// the pause, and at the ten frames after it. The forced rest runs the declaration's `jump`,
/// which keeps the grab (its anchor), and no `grab` runs again: no kick the reference has not.
#[test]
fn a_held_window_paused_and_dragged_on_wobbles_as_the_reference_does() {
    const FRAME_NS: u64 = 16_666_667;
    let named = |path: &str| match path {
        "effects.wobbly.friction" => 3.0,
        "effects.wobbly.spring_k" => 8.0,
        "effects.wobbly.enabled" => 1.0,
        other => panic!("the Wobbly reads {other}"),
    };
    let later = |t: MonoTime, ns: u64| t.checked_add(Duration::from_nanos(ns)).expect("a time");
    let mut differences = Vec::new();
    for pause in [
        Pause::Quiet(400),
        Pause::ClockJump(400),
        Pause::Quiet(5_000),
    ] {
        let rest = edges(100.0, 100.0, 900.0, 700.0);
        let params = WobblyParams::new(3.0, 8.0).expect("in range");
        let t0 = at_ms(T0);
        let mut reference = Wobbly::new(rest, Scale120::ONE, params, t0);
        let declared = super::default_wobbly::fx_wobbly(1);
        let mut sim = IrSimulation::new(rest, Scale120::ONE, declared.body, &named, t0);
        let grab = Point::new(500.0, 120.0);
        reference.grab(grab, t0);
        sim.grab(grab, t0);
        let mut seen = |what: String, reference: &Wobbly, sim: &IrSimulation, t: MonoTime| {
            if let Some(slot) = mismatch(reference, sim, t) {
                differences.push(format!("{pause:?} {what}: {slot}"));
            }
        };
        let mut t = t0;
        let mut x = 100.0;
        let frame = |reference: &mut Wobbly, sim: &mut IrSimulation, t: MonoTime, x: f64| {
            reference.drag_to(Point::new(x, 100.0), t);
            sim.drag_to(Point::new(x, 100.0), t);
            reference.step(t);
            sim.step(t);
        };
        for i in 0..20 {
            t = later(t, FRAME_NS);
            x += 9.0;
            frame(&mut reference, &mut sim, t, x);
            seen(format!("frame {i}"), &reference, &sim, t);
        }
        let ms = match pause {
            Pause::Quiet(ms) | Pause::ClockJump(ms) => ms,
        };
        for part in 1..=4 {
            let inside = later(t, ms * 1_000_000 * part / 5);
            seen(
                format!("inside the pause {part}/5"),
                &reference,
                &sim,
                inside,
            );
        }
        t = later(t, ms * 1_000_000);
        if let Pause::ClockJump(_) = pause {
            reference.jump(t);
            sim.jump(t);
            seen("the jump".into(), &reference, &sim, t);
        }
        for i in 0..10 {
            if i > 0 {
                t = later(t, FRAME_NS);
            }
            x += 9.0;
            frame(&mut reference, &mut sim, t, x);
            seen(format!("frame {i} after"), &reference, &sim, t);
        }
    }
    assert!(differences.is_empty(), "{differences:#?}");
}
