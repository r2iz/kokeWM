// SPDX-License-Identifier: GPL-3.0-or-later
//! S3's release measurement (not a gate; m7-plan 4.11's simulations share of 150 µs a frame
//! and the CPU watch's per-window line of 18.75 µs): the S2 golden's Jelly4 and its Rust twin
//! Jelly8 as `IrSimulation`s, held and dragged, for 1, 4 and 8 windows, on the main thread's
//! CPU clock. Steady: a 60 Hz frame's catch-up (4 grid steps a window). Post-stall: one
//! catch-up of 61 steps a window. Then the same through fx (the cap and the watch): its
//! forced rests and stops. Run in release, alone, under
//! `scripts/capped.sh --mem 4G --timeout 1800`:
//! `cargo test --release -p kokewm-core --lib -- --ignored --exact
//! fx::meshes::measure::declared_jellies_against_the_share --nocapture`.
//!
//! S3's JOIN measures the default package's Wobbly (the wire fixture `simulation-default`, as
//! the app takes it) the same way: `fx::meshes::measure::the_default_wobbly_against_the_share`.
//!
//! A short run of each (no thresholds) runs in any build, so that the gates keep them working.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_anim::{DeclaredSimulation, IrSimulation, SimEntry};
use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_time::MonoTime;

use super::tests::programs;
use crate::app::ui::ui_clock::{CpuTime as _, ThreadCpu};
use crate::fx::declared::ConfigTable;
use crate::fx::{CpuMeter, DeclaredSim, Fx, SimulationChoice};
use crate::input::OutputId;
use crate::wm::WindowId;

const OUT: OutputId = OutputId(1);
/// 60 Hz.
const FRAME_NS: u64 = 16_666_667;

/// How much of the scenario a run takes.
#[derive(Debug, Clone, Copy)]
struct Plan {
    /// The steady frames.
    frames: u64,
    /// The stalls after them.
    stalls: usize,
    /// The window counts.
    windows: &'static [u32],
}

impl Plan {
    /// The short run that runs in any build.
    const SHORT: Self = Self {
        frames: 8,
        stalls: 2,
        windows: &[1, 2],
    };
    /// The release measurement's.
    const MEASURED: Self = Self {
        frames: 600,
        stalls: 40,
        windows: &[1, 4, 8],
    };
}

#[derive(Debug)]
struct Meter;

impl CpuMeter for Meter {
    fn taken(&self) -> Duration {
        ThreadCpu.taken()
    }
}

/// config.toml's values the programs name: Wayfire's springs (the jellies read `spring_k`).
fn named(path: &str) -> f64 {
    match path {
        "effects.wobbly.friction" => 3.0,
        "effects.wobbly.enabled" => 1.0,
        _ => 8.0,
    }
}

fn at_ns(ns: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_nanos(ns))
}

fn rest(i: u32, dx: f64) -> Rect<f64, GlobalLogical> {
    let step = f64::from(i) * 40.0;
    Rect::new(
        Point::new(step + dx, step),
        Size::new(800.0, 600.0).unwrap(),
    )
    .unwrap()
}

/// Where a held window is at frame `n`: swinging 60 px to and fro every second.
fn swing(n: u64) -> f64 {
    60.0 * (n as f64 * std::f64::consts::TAU / 60.0).sin()
}

fn percentile(mut values: Vec<Duration>, p: f64) -> Duration {
    values.sort_unstable();
    let at = ((values.len() - 1) as f64 * p).round() as usize;
    values[at]
}

fn us(d: Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

/// The frames' sums over `windows` held jellies: steady (a frame's 4 steps each) and after a
/// stall (61 steps each).
fn direct(
    body: &Arc<DeclaredSimulation>,
    windows: u32,
    plan: Plan,
) -> (Vec<Duration>, Vec<Duration>) {
    let mut sims: Vec<IrSimulation> = (0..windows)
        .map(|i| {
            let mut sim = IrSimulation::new(
                rest(i, 0.0),
                Scale120::ONE,
                Arc::clone(body),
                &named,
                at_ns(0),
            );
            sim.grab(
                Point::new(f64::from(i) * 40.0 + 400.0, f64::from(i) * 40.0 + 10.0),
                at_ns(0),
            );
            sim
        })
        .collect();
    let mut steady = Vec::new();
    let mut n = 0;
    for _ in 0..plan.frames {
        n += 1;
        let t = at_ns(n * FRAME_NS);
        let before = ThreadCpu.taken();
        for sim in &mut sims {
            sim.step(t);
        }
        steady.push(ThreadCpu.taken() - before);
        for (i, sim) in sims.iter_mut().enumerate() {
            sim.drag_to(rest(i as u32, swing(n)).origin(), t);
        }
    }
    let mut stalled = Vec::new();
    let mut t_ns = n * FRAME_NS + 1;
    for _ in 0..plan.stalls {
        // A few frames of motion, then 61 grid steps at once.
        for _ in 0..4 {
            n += 1;
            t_ns += FRAME_NS;
            for sim in &mut sims {
                sim.step(at_ns(t_ns));
            }
            for (i, sim) in sims.iter_mut().enumerate() {
                sim.drag_to(rest(i as u32, swing(n)).origin(), at_ns(t_ns));
            }
        }
        t_ns += 61 * 4_166_667 - 1_000;
        let before = ThreadCpu.taken();
        for sim in &mut sims {
            sim.step(at_ns(t_ns));
        }
        stalled.push(ThreadCpu.taken() - before);
        assert!(sims.iter().all(|s| s.is_grabbed()));
    }
    (steady, stalled)
}

/// The same windows through fx: (the CPU watch's stops, the cap's forced rests) after the
/// steady frames, then after the stalls.
fn through_fx(body: &Arc<DeclaredSimulation>, windows: u32, plan: Plan) -> [(usize, u64); 2] {
    let mut fx: Fx = Fx::new();
    let mut config = ConfigTable::default();
    for path in [
        "effects.wobbly.spring_k",
        "effects.wobbly.friction",
        "effects.wobbly.enabled",
    ] {
        config.set_number(path, named(path));
    }
    fx.set_config_table(config);
    fx.set_cpu_meter(Rc::new(Meter));
    fx.begin_frame(OUT, at_ns(0));
    let choice = SimulationChoice::Declared(DeclaredSim {
        id: 1,
        revision: 1,
        body: Arc::clone(body),
    });
    let ids: Vec<WindowId> = (0..windows)
        .map(|i| WindowId::from_parts(i + 1, 0))
        .collect();
    let mut n = 1;
    for (i, &id) in ids.iter().enumerate() {
        let r = rest(i as u32, 0.0);
        fx.grab(
            id,
            &choice,
            r,
            Scale120::ONE,
            Point::new(r.left() + 400.0, r.top() + 10.0),
            at_ns(FRAME_NS),
        );
    }
    let frame = |fx: &mut Fx, n: u64, t: MonoTime| {
        for (i, &id) in ids.iter().enumerate() {
            fx.drag_to(id, rest(i as u32, swing(n)), Scale120::ONE, t);
        }
        fx.begin_frame(OUT, t);
        for (i, &id) in ids.iter().enumerate() {
            fx.sample(OUT, id, rest(i as u32, swing(n)), t);
        }
    };
    for _ in 0..plan.frames {
        n += 1;
        frame(&mut fx, n, at_ns(n * FRAME_NS));
    }
    let steady = (fx.cpu_watch().stops().len(), fx.forced_rests());
    let mut t_ns = n * FRAME_NS;
    for _ in 0..plan.stalls {
        for _ in 0..4 {
            n += 1;
            t_ns += FRAME_NS;
            frame(&mut fx, n, at_ns(t_ns));
        }
        t_ns += 250_000_000;
        fx.begin_frame(OUT, at_ns(t_ns));
    }
    [steady, (fx.cpu_watch().stops().len(), fx.forced_rests())]
}

/// The jellies' frames in `plan`, direct and through fx, printed.
fn jellies(plan: Plan) {
    let share = Duration::from_micros(150);
    println!(
        "jelly step_units windows steady_median_us steady_p99_us steady_max_us \
         steady_per_window_us stall_median_us stall_max_us stall_per_window_us share_us"
    );
    for (name, parts) in [
        ("Jelly4(golden)", programs::jelly4_golden()),
        ("Jelly8(twin)", programs::jelly(8)),
    ] {
        let body = Arc::new(DeclaredSimulation::check(parts).expect("a jelly"));
        for &windows in plan.windows {
            let (steady, stalled) = direct(&body, windows, plan);
            let median = percentile(steady.clone(), 0.5);
            let stall_median = percentile(stalled.clone(), 0.5);
            println!(
                "{name} {} {windows} {:.1} {:.1} {:.1} {:.2} {:.1} {:.1} {:.1} {:.0}",
                body.cost(SimEntry::Step),
                us(median),
                us(percentile(steady.clone(), 0.99)),
                us(*steady.iter().max().unwrap()),
                us(median) / f64::from(windows),
                us(stall_median),
                us(*stalled.iter().max().unwrap()),
                us(stall_median) / f64::from(windows),
                us(share),
            );
        }
    }
    println!(
        "jelly windows steady_stops steady_forced_rests stall_stops stall_forced_rests ({} stalls)",
        plan.stalls
    );
    for (name, parts) in [
        ("Jelly4(golden)", programs::jelly4_golden()),
        ("Jelly8(twin)", programs::jelly(8)),
    ] {
        let body = Arc::new(DeclaredSimulation::check(parts).expect("a jelly"));
        for &windows in plan.windows {
            let [(s0, f0), (s1, f1)] = through_fx(&body, windows, plan);
            println!("{name} {windows} {s0} {f0} {s1} {f1}");
        }
    }
}

/// The default Wobbly's frames in `plan`, direct and through fx, printed.
fn default_wobbly(plan: Plan) {
    let share = Duration::from_micros(150);
    let body = crate::app::default_wobbly::fx_wobbly(1).body;
    println!(
        "simulation step_units windows steady_median_us steady_p99_us steady_max_us \
         steady_per_window_us stall_median_us stall_max_us stall_per_window_us share_us"
    );
    for &windows in plan.windows {
        let (steady, stalled) = direct(&body, windows, plan);
        let median = percentile(steady.clone(), 0.5);
        let stall_median = percentile(stalled.clone(), 0.5);
        println!(
            "Wobbly(default) {} {windows} {:.1} {:.1} {:.1} {:.2} {:.1} {:.1} {:.1} {:.0}",
            body.cost(SimEntry::Step),
            us(median),
            us(percentile(steady.clone(), 0.99)),
            us(*steady.iter().max().unwrap()),
            us(median) / f64::from(windows),
            us(stall_median),
            us(*stalled.iter().max().unwrap()),
            us(stall_median) / f64::from(windows),
            us(share),
        );
    }
    println!(
        "simulation windows steady_stops steady_forced_rests stall_stops stall_forced_rests ({} stalls)",
        plan.stalls
    );
    for &windows in plan.windows {
        let [(s0, f0), (s1, f1)] = through_fx(&body, windows, plan);
        println!("Wobbly(default) {windows} {s0} {f0} {s1} {f1}");
    }
}

#[test]
#[ignore = "S3's release measurement: run alone in release under scripts/capped.sh --mem 4G"]
fn declared_jellies_against_the_share() {
    jellies(Plan::MEASURED);
}

#[test]
#[ignore = "S3's JOIN's release measurement: run alone in release under scripts/capped.sh --mem 4G"]
fn the_default_wobbly_against_the_share() {
    default_wobbly(Plan::MEASURED);
}

/// In any build: the jellies' scenario runs, direct and through fx (no thresholds; the
/// release run measures).
#[test]
fn declared_jellies_in_a_short_run() {
    jellies(Plan::SHORT);
}

/// In any build: the default Wobbly's scenario runs, direct and through fx (no thresholds).
#[test]
fn the_default_wobbly_in_a_short_run() {
    default_wobbly(Plan::SHORT);
}
