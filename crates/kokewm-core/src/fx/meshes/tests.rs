// SPDX-License-Identifier: GPL-3.0-or-later
//! fx's per-window simulations (the module's table): two choices side by side, the built-in
//! path as the bare reference, the CPU watch on a slow declared step, a value that goes not
//! finite, and the catch-up cap's order.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_anim::{DeclaredSimulation, IrSimulation, Wobbly, WobblyMesh, WobblyParams};
use koke_anim::{SimEntry, SimulationParts};
use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_time::MonoTime;

use super::{ForcedRest, Meshes};
use crate::fx::declared::ConfigTable;
use crate::fx::{CpuMeter, DeclaredSim, Fx, SimulationChoice};
use crate::input::OutputId;
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;

pub(super) use super::programs;

const OUT: OutputId = OutputId(1);
const CPU_STOPPED: &str = "the CPU watch stopped a declared simulation for the session: its \
                           windows rest and the rules that name it read as none (said once a \
                           stop)";
const NOT_FINITE: &str = "a declared simulation's value went not finite: its windows rest and \
                          it is stopped for the session (said once)";

fn window(index: u32) -> WindowId {
    WindowId::from_parts(index, 0)
}

fn at_ms(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(1000) + Duration::from_millis(ms))
}

fn rect_at(left: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(
        Point::new(left, 50.0),
        Size::new(400.0, 300.0).expect("a size"),
    )
    .expect("a rect")
}

/// Each measurement takes `step` of CPU time.
#[derive(Debug)]
struct Ticking {
    now: Cell<Duration>,
    step: Duration,
}

impl CpuMeter for Ticking {
    fn taken(&self) -> Duration {
        let now = self.now.get() + self.step;
        self.now.set(now);
        now
    }
}

/// Every measurement (a pair of readings) is `us` µs.
fn ticking(us: u64) -> Rc<Ticking> {
    Rc::new(Ticking {
        now: Cell::new(Duration::ZERO),
        step: Duration::from_micros(us),
    })
}

/// A quiet desktop whose config.toml has Wayfire's spring_k.
fn quiet() -> Fx {
    let mut fx = Fx::new();
    let mut config = ConfigTable::default();
    config.set_number("effects.wobbly.spring_k", 8.0);
    fx.set_config_table(config);
    fx.begin_frame(OUT, at_ms(0));
    fx
}

fn declared(id: u32, revision: u64, parts: SimulationParts) -> SimulationChoice {
    SimulationChoice::Declared(DeclaredSim {
        id,
        revision,
        body: Arc::new(DeclaredSimulation::check(parts).expect("a simulation")),
    })
}

fn jelly(revision: u64) -> SimulationChoice {
    declared(1, revision, programs::jelly(4))
}

fn wayfire() -> SimulationChoice {
    SimulationChoice::BuiltIn(WobblyParams::WAYFIRE)
}

/// The mesh window `id`, resting at `rest`, is drawn on in the frame for `target`.
fn mesh(
    fx: &mut Fx,
    id: WindowId,
    rest: Rect<f64, GlobalLogical>,
    target: MonoTime,
) -> Option<WobblyMesh> {
    fx.begin_frame(OUT, target);
    fx.sample(OUT, id, rest, target).mesh
}

fn bits(mesh: &WobblyMesh) -> Vec<u64> {
    mesh.points()
        .iter()
        .flat_map(|p| [p.x().to_bits(), p.y().to_bits()])
        .collect()
}

/// Grabs window `id` with `choice`, drags it 30 px right over 10 points and lets it go.
fn drag(fx: &mut Fx, id: WindowId, choice: &SimulationChoice, from: f64, start: u64) {
    fx.grab(
        id,
        choice,
        rect_at(from),
        Scale120::ONE,
        Point::new(from + 10.0, 60.0),
        at_ms(start),
    );
    for k in 1..=10 {
        fx.drag_to(
            id,
            rect_at(from + 3.0 * k as f64),
            Scale120::ONE,
            at_ms(start + k),
        );
    }
    fx.release(id, at_ms(start + 11));
}

/// Two windows on different choices wobble side by side, each exactly as its bare
/// simulation driven the same way: the built-in as `koke_anim::Wobbly` (bit for bit as
/// before the per-window choice), the declared one as `koke_anim::IrSimulation`.
#[test]
fn two_windows_run_their_own_choices_each_as_its_bare_simulation() {
    let mut fx = quiet();
    let jelly = jelly(1);
    let start = at_ms(10_000);
    fx.grab(
        window(1),
        &wayfire(),
        rect_at(100.0),
        Scale120::ONE,
        Point::new(110.0, 60.0),
        start,
    );
    fx.grab(
        window(2),
        &jelly,
        rect_at(600.0),
        Scale120::ONE,
        Point::new(610.0, 60.0),
        start,
    );
    let mut builtin = Wobbly::new(rect_at(100.0), Scale120::ONE, WobblyParams::WAYFIRE, start);
    builtin.grab(Point::new(110.0, 60.0), start);
    let SimulationChoice::Declared(sim) = &jelly else {
        unreachable!()
    };
    let mut ir = IrSimulation::new(
        rect_at(600.0),
        Scale120::ONE,
        Arc::clone(&sim.body),
        &|_| 8.0,
        start,
    );
    ir.grab(Point::new(610.0, 60.0), start);
    for k in 1..=10 {
        let t = at_ms(10_000 + k);
        let (one, two) = (
            rect_at(100.0 + 3.0 * k as f64),
            rect_at(600.0 + 3.0 * k as f64),
        );
        fx.drag_to(window(1), one, Scale120::ONE, t);
        fx.drag_to(window(2), two, Scale120::ONE, t);
        builtin.drag_to(one.origin(), t);
        ir.drag_to(two.origin(), t);
    }
    fx.release(window(1), at_ms(10_011));
    fx.release(window(2), at_ms(10_011));
    builtin.release(at_ms(10_011));
    ir.release(at_ms(10_011));
    let mut differ = false;
    for ms in (10_012..10_400).step_by(7) {
        let t = at_ms(ms);
        let (one, two) = (rect_at(130.0), rect_at(630.0));
        let got_one = mesh(&mut fx, window(1), one, t);
        let got_two = fx.sample(OUT, window(2), two, t).mesh;
        builtin.step(t);
        ir.step(t);
        let want_one = (!builtin.rests_at(t)).then(|| builtin.sample(t));
        let want_two = (!ir.rests_at(t)).then(|| ir.sample(t));
        assert_eq!(
            got_one.as_ref().map(bits),
            want_one.as_ref().map(bits),
            "built-in at {ms}"
        );
        assert_eq!(
            got_two.as_ref().map(bits),
            want_two.as_ref().map(bits),
            "declared at {ms}"
        );
        if let (Some(a), Some(b)) = (&got_one, &got_two) {
            let shifted: Vec<f64> = b.points().iter().map(|p| p.x() - 500.0).collect();
            differ |= a.points().iter().zip(shifted).any(|(p, x)| p.x() != x);
        }
    }
    assert!(differ, "the two windows wobble on their own simulations");
}

/// A slow declared step on 4 windows: the CPU watch stops the simulation within its
/// window of frames, once; its windows rest, a choice of it wobbles as none and fx says it
/// is stopped; a new revision wobbles, and the reset brings the first back.
#[test]
fn the_cpu_watch_stops_a_slow_simulation_and_a_new_revision_or_a_reset_brings_it_back() {
    let mut fx = quiet();
    let slow = jelly(1);
    for i in 0..4 {
        drag(
            &mut fx,
            window(i),
            &slow,
            100.0 + 100.0 * f64::from(i),
            10_000,
        );
    }
    fx.set_cpu_meter(ticking(60));
    let ((), log) = capture(|| {
        for i in 1..=40 {
            fx.begin_frame(OUT, at_ms(10_020 + i * 7));
        }
    });
    assert_eq!(log.lines(CPU_STOPPED).len(), 1, "{log:?}");
    let stops = fx.cpu_watch().stops();
    assert_eq!(stops.len(), 1);
    assert_eq!(
        (stops[0].declaration.id, stops[0].declaration.revision),
        (1, 1)
    );
    assert!(fx.simulation_stopped(1, 1));
    assert!((0..4).all(|i| !fx.wobbles(window(i))), "its windows rest");
    // A choice of it wobbles as none.
    fx.set_cpu_meter(ticking(0));
    drag(&mut fx, window(0), &slow, 100.0, 11_000);
    assert!(!fx.wobbles(window(0)));
    // A new revision wobbles.
    drag(&mut fx, window(1), &jelly(2), 200.0, 11_100);
    assert!(fx.wobbles(window(1)));
    assert!(!fx.simulation_stopped(1, 2));
    // The reset brings the first revision back.
    fx.reset_cpu_watch();
    assert!(!fx.simulation_stopped(1, 1));
    drag(&mut fx, window(2), &slow, 300.0, 11_200);
    assert!(fx.wobbles(window(2)));
}

/// A step that stores a value that is not finite rests every window of its simulation and
/// stops it for the session, said once; a new revision runs again.
#[test]
fn a_value_that_is_not_finite_stops_the_simulation_once() {
    let mut fx = quiet();
    let broken = || {
        programs::hand(
            [
                programs::init_at_rest(&[]),
                programs::not_finite(SimEntry::Step),
                programs::mover(SimEntry::Grab, 5.0, None),
                programs::nothing(SimEntry::Release),
            ],
            1.0,
        )
    };
    let first = declared(7, 1, broken());
    let ((), log) = capture(|| {
        fx.grab(
            window(1),
            &first,
            rect_at(100.0),
            Scale120::ONE,
            Point::new(110.0, 60.0),
            at_ms(10_000),
        );
        fx.grab(
            window(2),
            &first,
            rect_at(600.0),
            Scale120::ONE,
            Point::new(610.0, 60.0),
            at_ms(10_000),
        );
        assert!(fx.wobbles(window(1)) && fx.wobbles(window(2)));
        fx.begin_frame(OUT, at_ms(10_007));
        fx.begin_frame(OUT, at_ms(10_014));
    });
    assert_eq!(log.lines(NOT_FINITE).len(), 1, "{log:?}");
    assert!(!fx.wobbles(window(1)) && !fx.wobbles(window(2)));
    assert!(fx.simulation_stopped(7, 1));
    fx.grab(
        window(1),
        &first,
        rect_at(100.0),
        Scale120::ONE,
        Point::new(110.0, 60.0),
        at_ms(10_020),
    );
    assert!(!fx.wobbles(window(1)), "chosen as none");
    fx.grab(
        window(1),
        &declared(7, 2, broken()),
        rect_at(100.0),
        Scale120::ONE,
        Point::new(110.0, 60.0),
        at_ms(10_030),
    );
    assert!(fx.wobbles(window(1)), "a new revision runs");
    fx.reset_cpu_watch();
    assert!(!fx.simulation_stopped(7, 1));
}

/// Past the simulations' share, the windows left jump to rest: the grabbed window steps
/// first, then the others front to back, so the back windows rest first.
#[test]
fn the_catch_up_cap_rests_the_back_windows_first_and_steps_the_grabbed_one() {
    let mut fx = quiet();
    let choice = jelly(1);
    for i in 1..=5 {
        drag(&mut fx, window(i), &choice, 100.0 * f64::from(i), 10_000);
    }
    // Window 4 is held again.
    fx.grab(
        window(4),
        &choice,
        rect_at(430.0),
        Scale120::ONE,
        Point::new(440.0, 60.0),
        at_ms(10_013),
    );
    fx.set_stacking(vec![window(3), window(1), window(5), window(2), window(4)]);
    fx.begin_frame(OUT, at_ms(10_014));
    fx.set_cpu_meter(ticking(60));
    let target = at_ms(10_021);
    fx.begin_frame(OUT, target);
    // 60 µs each: window 4 (held), 3, 1 step (180 µs, over the 150 µs share); 5 and 2 rest.
    assert_eq!(fx.forced_rests(), 2);
    let drawn = |fx: &mut Fx, i: u32| {
        let rest = rect_at(100.0 * f64::from(i) + 30.0);
        fx.sample(OUT, window(i), rest, target).mesh.is_some()
    };
    for (i, wobbles) in [(4, true), (3, true), (1, true), (5, false), (2, false)] {
        assert_eq!(drawn(&mut fx, i), wobbles, "window {i}");
    }
    assert!(fx.holds(window(4)), "the grab goes on");
    // A frame under the share rests none.
    fx.set_cpu_meter(ticking(10));
    fx.begin_frame(OUT, at_ms(10_028));
    assert_eq!(fx.forced_rests(), 2);
}

/// A window that still wobbles keeps its mesh for the same declaration and rests for a
/// replaced one (a new revision starts at rest).
#[test]
fn a_replaced_simulation_rests_the_window_and_the_same_one_goes_on() {
    let mut fx = quiet();
    drag(&mut fx, window(1), &jelly(1), 100.0, 10_000);
    let t = at_ms(10_020);
    assert!(mesh(&mut fx, window(1), rect_at(130.0), t).is_some());
    fx.grab(
        window(1),
        &jelly(1),
        rect_at(130.0),
        Scale120::ONE,
        Point::new(140.0, 60.0),
        t,
    );
    assert!(
        fx.sample(OUT, window(1), rect_at(130.0), t).mesh.is_some(),
        "goes on"
    );
    fx.release(window(1), t);
    fx.grab(
        window(1),
        &jelly(2),
        rect_at(130.0),
        Scale120::ONE,
        Point::new(140.0, 60.0),
        t,
    );
    assert!(
        fx.sample(OUT, window(1), rect_at(130.0), t).mesh.is_none(),
        "rests"
    );
    assert!(fx.holds(window(1)));
    // Nor does a built-in keep a declared mesh.
    fx.release(window(1), t);
    fx.grab(
        window(1),
        &wayfire(),
        rect_at(130.0),
        Scale120::ONE,
        Point::new(140.0, 60.0),
        t,
    );
    assert!(fx.holds(window(1)));
}

/// A catch-up that alone would be over the share at its simulation's latest time a step
/// jumps to rest without running (J-5439); one within it runs, the first window too.
#[test]
fn a_catch_up_alone_over_the_share_rests_without_running() {
    let stall = |us_a_catch_up: u64| {
        let mut fx = quiet();
        drag(&mut fx, window(1), &jelly(1), 100.0, 10_000);
        fx.grab(
            window(1),
            &jelly(1),
            rect_at(130.0),
            Scale120::ONE,
            Point::new(140.0, 60.0),
            at_ms(10_012),
        );
        fx.set_cpu_meter(ticking(us_a_catch_up));
        // Frames of 4 points teach the time a step.
        for i in 1..=3 {
            fx.begin_frame(OUT, at_ms(10_012 + i * 16));
        }
        assert_eq!(fx.forced_rests(), 0);
        // A stall of 60 points.
        fx.begin_frame(OUT, at_ms(10_060 + 250));
        fx.forced_rests()
    };
    // 60 µs for 4 points: 15 µs a step, 900 µs for 60.
    assert_eq!(stall(60), 1);
    // 8 µs for 4 points: 2 µs a step, 120 µs for 60.
    assert_eq!(stall(8), 0);
}

/// One slow catch-up teaches a time a step that would rest every later catch-up of its
/// simulation: the estimate rests the windows of one frame, and the next catch-up runs and
/// measures again, so that the held window wobbles on; the reset forgets it too.
#[test]
fn one_slow_catch_up_does_not_rest_the_later_ones() {
    let mut fx = quiet();
    drag(&mut fx, window(1), &jelly(1), 100.0, 10_000);
    fx.grab(
        window(1),
        &jelly(1),
        rect_at(130.0),
        Scale120::ONE,
        Point::new(140.0, 60.0),
        at_ms(10_012),
    );
    // One frame of 4 points at 400 µs (a cold, slow CPU): 100 µs a step.
    fx.set_cpu_meter(ticking(400));
    fx.begin_frame(OUT, at_ms(10_028));
    assert_eq!(fx.forced_rests(), 0);
    fx.set_cpu_meter(ticking(4));
    for i in 1..=6 {
        fx.begin_frame(OUT, at_ms(10_028 + i * 16));
    }
    assert!(fx.forced_rests() <= 1, "rested {} times", fx.forced_rests());
    assert!(fx.holds(window(1)));
    // The reset forgets the time a step.
    fx.set_cpu_meter(ticking(400));
    fx.begin_frame(OUT, at_ms(10_028 + 7 * 16));
    let before = fx.forced_rests();
    fx.reset_cpu_watch();
    fx.set_cpu_meter(ticking(4));
    fx.begin_frame(OUT, at_ms(10_028 + 8 * 16));
    assert_eq!(fx.forced_rests(), before, "the reset forgot the slow step");
}

/// A CPU clock the test moves.
#[derive(Debug)]
struct Shared(Rc<Cell<Duration>>);

impl CpuMeter for Shared {
    fn taken(&self) -> Duration {
        self.0.get()
    }
}

/// A new mesh's first `init` (run as it is made, reading its named values) is measured with
/// its grab: the frame's costs hold all the time it took.
#[test]
fn a_new_mesh_s_first_init_is_measured() {
    let clock = Rc::new(Cell::new(Duration::ZERO));
    let meter = Shared(Rc::clone(&clock));
    let named = |_: &str| {
        clock.set(clock.get() + Duration::from_micros(100));
        8.0
    };
    let mut meshes = Meshes::default();
    meshes.grab(
        window(1),
        &jelly(1),
        rect_at(100.0),
        Scale120::ONE,
        Point::new(110.0, 60.0),
        at_ms(10_000),
        &named,
        &|_| false,
        &meter,
    );
    assert!(clock.get() > Duration::ZERO, "the jelly names a value");
    let costs: Vec<_> = meshes.take_costs().collect();
    assert_eq!(costs.len(), 1);
    assert_eq!(costs[0].sum, clock.get(), "the making is measured");
}

/// Window 1 held and window 2 let go, both wobbling, with no CPU time.
fn two_moving(meter: &dyn CpuMeter) -> Meshes {
    let mut meshes = Meshes::default();
    let choice = jelly(1);
    for (i, left) in [(1, 100.0), (2, 600.0)] {
        meshes.grab(
            window(i),
            &choice,
            rect_at(left),
            Scale120::ONE,
            Point::new(left + 10.0, 60.0),
            at_ms(10_000),
            &|_| 8.0,
            &|_| false,
            meter,
        );
        for k in 1..=5 {
            let rect = rect_at(left + 3.0 * k as f64);
            meshes.drag_to(window(i), rect, Scale120::ONE, at_ms(10_000 + k), meter);
        }
    }
    meshes.release(window(2), at_ms(10_006), meter);
    meshes.step(at_ms(10_008), meter);
    meshes.end_catch_up();
    for i in [1, 2] {
        let mesh = meshes.get(window(i)).expect("a mesh");
        assert!(mesh.moves_after(at_ms(10_008)), "window {i} wobbles");
    }
    meshes
}

/// A catch-up over the 61-step cap rests each moving mesh, counted as a forced rest.
#[test]
fn a_catch_up_over_the_step_cap_counts_its_forced_rests() {
    let meter = ticking(0);
    let mut meshes = two_moving(meter.as_ref());
    // 62 points and more.
    meshes.step(at_ms(10_008 + 260), meter.as_ref());
    assert_eq!(meshes.forced_rests(), 2);
    assert_eq!(meshes.forced_rests_for(ForcedRest::StepCap), 2);
}

/// A jump of the clock rests each moving mesh, counted as a forced rest.
#[test]
fn a_jump_of_the_clock_counts_its_forced_rests() {
    let meter = ticking(0);
    let mut meshes = two_moving(meter.as_ref());
    meshes.jump(at_ms(10_010), meter.as_ref());
    assert_eq!(meshes.forced_rests(), 2);
    assert_eq!(meshes.forced_rests_for(ForcedRest::ClockJump), 2);
}

/// Past the share, a later advance of the same frame (an event's, then the frame's own)
/// steps the grabbed window on and rests each other window once: the grabbed one keeps
/// wobbling, and a window that rests already is not rested again.
#[test]
fn later_advances_of_a_frame_over_the_share_rest_each_back_window_once() {
    let mut fx = quiet();
    let choice = jelly(1);
    drag(&mut fx, window(1), &choice, 100.0, 10_000);
    drag(&mut fx, window(2), &choice, 600.0, 10_000);
    let held = window(3);
    fx.grab(
        held,
        &choice,
        rect_at(1100.0),
        Scale120::ONE,
        Point::new(1110.0, 60.0),
        at_ms(10_000),
    );
    for k in 1..=10 {
        let rect = rect_at(1100.0 + 3.0 * k as f64);
        fx.drag_to(held, rect, Scale120::ONE, at_ms(10_000 + k));
    }
    fx.begin_frame(OUT, at_ms(10_012));
    // 60 µs a window: the first event's catch-up is 180 µs, over the 150 µs share.
    fx.set_cpu_meter(ticking(60));
    fx.drag_to(held, rect_at(1133.0), Scale120::ONE, at_ms(10_030));
    assert_eq!(fx.forced_rests(), 0);
    fx.drag_to(held, rect_at(1136.0), Scale120::ONE, at_ms(10_036));
    let target = at_ms(10_042);
    fx.begin_frame(OUT, target);
    assert_eq!(fx.forced_rests(), 2, "windows 1 and 2, once each");
    assert_eq!(fx.meshes.forced_rests_for(ForcedRest::CatchUpShare), 2);
    assert!(fx.holds(held));
    assert!(
        fx.sample(OUT, held, rect_at(1136.0), target).mesh.is_some(),
        "the grabbed window wobbles on"
    );
}
