// SPDX-License-Identifier: GPL-3.0-or-later
//! The reference trajectories of `koke_anim::Wobbly` (m7-plan 4.1, 4.5; chapter 7's
//! "S: wobbly" row): N2's eight grab-and-drag scenarios (m4-plan 2.1 の 3) at chosen scales
//! n/120 and at config.toml's `[effects.wobbly]` values, Wayfire's and two others, stepped one
//! 1/240 s grid point at a time. The default package's C# copy of the model
//! (`policy/Koke.Policy.Defaults/Wobbly.cs`) is held to them bit for bit by
//! `Koke.Policy.Tests`' `WobblyGoldenTests`, which drives it as kokeWM drives a declared
//! simulation and reads this file (`testdata/wobbly-golden.txt`).
//!
//! `KOKE_REGEN=1 cargo test -p koke-anim --test wobbly_golden` writes the file; the test
//! fails when it is stale.

use std::fmt::Write as _;
use std::time::Duration;

use koke_anim::{Wobbly, WobblyParams};
use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_time::MonoTime;

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/wobbly-golden.txt");

/// Some 1/240 s grid points start a millisecond in: the clock's origin is not on a frame
/// (N2's `T0`).
const T0: f64 = 5_000.3;

/// The scales of the runs, n of n/120: the smallest and the largest kokeWM takes, and the
/// common fractional and integer ones.
const SCALES: [u32; 7] = [1, 90, 120, 150, 180, 240, 1920];

/// config.toml's `[effects.wobbly]` values of the runs, (friction, spring_k): Wayfire's (the
/// default) and two others within `(0, 50]`.
const PARAMS: [(f64, f64); 3] = [(3.0, 8.0), (1.5, 12.0), (6.0, 4.0)];

/// The scale whose runs keep their positions every [`CHECK_EVERY`] points besides their
/// digest, to say where a copy first goes wrong.
const CHECKED_SCALE: u32 = 120;
const CHECK_EVERY: u128 = 60;

/// The most grid points a run goes on after its last event (3 s).
const AFTER_LAST_EVENT: u128 = 720;

fn at_ns(ns: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_nanos(ns))
}

fn at_ms(ms: f64) -> MonoTime {
    at_ns((ms * 1e6).round() as u64)
}

/// The first 1/240 s grid point whose time, rounded up to the nanosecond, is at or after `t`.
fn point_at_or_after(t: MonoTime) -> u128 {
    let ns = t.since_origin().as_nanos();
    let k = ns * 6 / 25_000_000;
    if (k * 25_000_000).div_ceil(6) < ns {
        k + 1
    } else {
        k
    }
}

/// The time of grid point `k`, rounded up to the nanosecond.
fn point(k: u128) -> MonoTime {
    at_ns(u64::try_from((k * 25_000_000).div_ceil(6)).expect("points within u64 ns"))
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
}

/// A pointer event of a scenario, at a time in ms after the grab (N2's).
#[derive(Clone, Copy, Debug)]
enum Event {
    Drag(f64, f64),
    Resize(f64, f64, f64, f64),
    Release,
    Grab(f64, f64),
}

struct Scenario {
    name: &'static str,
    rect: (f64, f64, f64, f64),
    grab: (f64, f64),
    events: Vec<(f64, Event)>,
}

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

/// N2's eight scenarios (`tests/wobbly.rs`, m4-plan 2.1 の 3), as they are there.
fn scenarios() -> Vec<Scenario> {
    let mut v = Vec::new();
    let mut events = drag_line(0.0, 100.0, 8.0, (100.0, 100.0), (500.0, 100.0));
    events.push((104.0, Event::Release));
    v.push(Scenario {
        name: "fling",
        rect: (100.0, 100.0, 800.0, 600.0),
        grab: (500.0, 120.0),
        events,
    });
    let mut events = drag_line(0.0, 1000.0, 8.0, (100.0, 100.0), (300.0, 250.0));
    events.push((1200.0, Event::Release));
    v.push(Scenario {
        name: "slow",
        rect: (100.0, 100.0, 800.0, 600.0),
        grab: (110.0, 110.0),
        events,
    });
    let mut events = drag_line(0.0, 300.0, 7.0, (0.0, 0.0), (2560.0, 1440.0));
    events.push((300.0, Event::Release));
    v.push(Scenario {
        name: "diagonal",
        rect: (0.0, 0.0, 1280.0, 720.0),
        grab: (1280.0, 720.0),
        events,
    });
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
    let mut events = drag_line(0.0, 150.0, 8.0, (50.0, 50.0), (650.0, 50.0));
    events.push((150.0, Event::Release));
    v.push(Scenario {
        name: "tiny",
        rect: (50.0, 50.0, 64.0, 48.0),
        grab: (60.0, 55.0),
        events,
    });
    let mut events = drag_line(0.0, 200.0, 4.0, (0.0, 0.0), (400.0, 0.0));
    events.push((200.0, Event::Release));
    v.push(Scenario {
        name: "huge-fast",
        rect: (0.0, 0.0, 3840.0, 2160.0),
        grab: (1920.0, 20.0),
        events,
    });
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

/// The shortest decimal that reads back as `x` (Rust's `Display` of an f64).
fn num(x: f64) -> String {
    format!("{x}")
}

fn edges(r: Rect<f64, GlobalLogical>) -> String {
    format!(
        "{} {} {} {}",
        num(r.left()),
        num(r.top()),
        num(r.right()),
        num(r.bottom())
    )
}

/// FNV-1a over 64 bits, fed the positions' bits as little-endian bytes (the C# test's too).
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn feed(&mut self, bits: u64) {
        for byte in bits.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

/// The positions of the 16 control points at the latest grid point, x0 y0 x1 y1 ...
fn positions(wobbly: &Wobbly, k: u128) -> [f64; 32] {
    let mesh = wobbly.sample(point(k));
    let mut out = [0.0; 32];
    for (i, p) in mesh.points().iter().enumerate() {
        out[2 * i] = p.x();
        out[2 * i + 1] = p.y();
    }
    out
}

/// The farthest a control point is outside the rest rectangle, along x or y.
fn outside(r: Rect<f64, GlobalLogical>, p: &[f64; 32]) -> f64 {
    p.chunks(2).fold(0.0f64, |far, xy| {
        far.max(r.left() - xy[0])
            .max(xy[0] - r.right())
            .max(r.top() - xy[1])
            .max(xy[1] - r.bottom())
    })
}

/// The grab's grid point, and the scenario's events on the grid in their order: each at the
/// first point at or after its time, which koke_anim steps to before it acts, and never
/// before the event before it (koke_anim's step does not go back: `regrab` releases at
/// 100 ms after its drag at 104 ms).
fn timed_events(s: &Scenario) -> (u128, Vec<(u128, Event)>) {
    let start = point_at_or_after(at_ms(T0));
    let mut at = start;
    let events = s
        .events
        .iter()
        .map(|&(t, e)| {
            at = at.max(point_at_or_after(at_ms(T0 + t)));
            (at, e)
        })
        .collect();
    (start, events)
}

/// One run: its record lines (with its positions every [`CHECK_EVERY`] points when
/// `checked`), and the farthest a point went outside the rest rectangle.
fn run(
    s: &Scenario,
    n: u32,
    (friction, spring_k): (f64, f64),
    checked: bool,
    out: &mut String,
) -> f64 {
    let (x, y, w, h) = s.rect;
    let params = WobblyParams::new(friction, spring_k).expect("parameters in range");
    let scale = Scale120::from_wire(n).expect("a scale");
    let mut wobbly = Wobbly::new(rect(x, y, w, h), scale, params, at_ms(T0));
    wobbly.grab(Point::new(s.grab.0, s.grab.1), at_ms(T0));
    let (start, events) = timed_events(s);
    let last = events.last().map_or(start, |&(k, _)| k);
    let mut fnv = Fnv::new();
    let mut checks = String::new();
    let mut settled = None;
    let mut far = 0.0f64;
    let mut pending = events.iter().peekable();
    let mut k = start;
    while k < last + AFTER_LAST_EVENT {
        k += 1;
        wobbly.step(point(k));
        let p = positions(&wobbly, k);
        for bits in p.map(f64::to_bits) {
            fnv.feed(bits);
        }
        far = far.max(outside(wobbly.rect(), &p));
        if checked && (k - start) % CHECK_EVERY == 0 {
            let hex: Vec<String> = p.iter().map(|v| format!("{:016x}", v.to_bits())).collect();
            writeln!(checks, "check {} {}", k - start, hex.join(" ")).unwrap();
        }
        while let Some(&&(at, event)) = pending.peek() {
            if at != k {
                break;
            }
            let now = point(k);
            match event {
                Event::Drag(x, y) => wobbly.drag_to(Point::new(x, y), now),
                Event::Resize(x, y, w, h) => wobbly.resize(rect(x, y, w, h), now),
                Event::Release => wobbly.release(now),
                Event::Grab(x, y) => wobbly.grab(Point::new(x, y), now),
            }
            pending.next();
        }
        if k > last && wobbly.is_settled() {
            settled = Some(k - start);
            break;
        }
    }
    assert!(pending.next().is_none(), "{}: every event ran", s.name);
    writeln!(
        out,
        "run {} {n} {} {} points {} settled {} fnv {:016x}",
        s.name,
        num(friction),
        num(spring_k),
        k - start,
        settled.map_or("-".to_owned(), |k| k.to_string()),
        fnv.0
    )
    .unwrap();
    out.push_str(&checks);
    far
}

fn golden() -> String {
    let mut out = String::from(
        "# SPDX-License-Identifier: GPL-3.0-or-later\n\
# koke_anim::Wobbly's trajectories (crates/koke-anim/tests/wobbly_golden.rs writes it with\n\
# KOKE_REGEN=1): N2's eight scenarios at scales n/120 and config.toml's [effects.wobbly]\n\
# values, stepped one 1/240 s grid point at a time from the grab. Koke.Policy.Tests'\n\
# WobblyGoldenTests holds the default package's C# Wobbly to it bit for bit.\n\
#\n\
#   scenario <name> rest <l t r b> grab <x y>      a scenario: its rest rectangle and grab\n\
#   event <point> <kind> ...                       at a grid point after the grab's (the first\n\
#                                                  at or after its time), after that point's\n\
#                                                  step: drag/resize <l t r b> (the rest\n\
#                                                  rectangle after it), release, grab <x y>\n\
#   run <name> <n> <friction> <spring_k> points <p> settled <s|-> fnv <hex>\n\
#                                                  a run of p points: it settled (kokeWM's rest\n\
#                                                  rule) at s after the last event's point, and\n\
#                                                  fnv is FNV-1a 64 of every point's 32\n\
#                                                  positions' bits, x0 y0 x1 y1 ..., as\n\
#                                                  little-endian bytes\n\
#   check <point> <32 hex>                         a point's positions' bits (scale 120,\n\
#                                                  Wayfire's values, every 60 points)\n\
#\n\
# A step integrates first; a point is settled when every control point is within 0.25\n\
# physical px of its rest place and moves at no more than 1 physical px/s, and then it is put\n\
# at its rest place with no velocity (its anchor kept).\n",
    );
    for s in scenarios() {
        let (x, y, w, h) = s.rect;
        writeln!(
            out,
            "scenario {} rest {} grab {} {}",
            s.name,
            edges(rect(x, y, w, h)),
            num(s.grab.0),
            num(s.grab.1)
        )
        .unwrap();
        // The rest rectangle after each event, as koke_anim holds it.
        let mut held = rect(x, y, w, h);
        let (start, events) = timed_events(&s);
        for (k, event) in events {
            let line = match event {
                Event::Drag(x, y) => {
                    held = Rect::new(Point::new(x, y), held.size()).unwrap();
                    format!("drag {}", edges(held))
                }
                Event::Resize(x, y, w, h) => {
                    held = rect(x, y, w, h);
                    format!("resize {}", edges(held))
                }
                Event::Release => "release".to_owned(),
                Event::Grab(x, y) => format!("grab {} {}", num(x), num(y)),
            };
            writeln!(out, "event {} {line}", k - start).unwrap();
        }
        for (at, params) in PARAMS.into_iter().enumerate() {
            let mut far = 0.0f64;
            for n in SCALES {
                let checked = at == 0 && n == CHECKED_SCALE;
                far = far.max(run(&s, n, params, checked, &mut out));
            }
            // What a simulation's reach (m7-stage4-freeze 1.7: at most 2,048 since U3) would cut.
            writeln!(
                out,
                "# {} at {} {}: a control point went {far:.1} logical px outside the rest rectangle at most",
                s.name,
                num(params.0),
                num(params.1)
            )
            .unwrap();
        }
    }
    out
}

#[test]
fn the_reference_trajectories_are_the_committed_golden() {
    let made = golden();
    if std::env::var_os("KOKE_REGEN").is_some_and(|v| v == "1") {
        std::fs::write(GOLDEN, &made).expect("the golden is written");
        return;
    }
    let committed = std::fs::read_to_string(GOLDEN).unwrap_or_default();
    assert!(
        committed == made,
        "{GOLDEN} is not koke_anim::Wobbly's trajectories; \
         regenerate it with KOKE_REGEN=1 cargo test -p koke-anim --test wobbly_golden"
    );
}
