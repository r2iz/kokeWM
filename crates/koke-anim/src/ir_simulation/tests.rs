// SPDX-License-Identifier: GPL-3.0-or-later
//! The declared simulation's rules (the module's table), driven by the S2 golden's Jelly4,
//! its Rust twin (Jelly8 too) and hand-built programs.

use std::sync::Arc;

use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_ir::{Program, Solver};
use koke_time::MonoTime;

use super::IrSimulation;
use crate::grid;
use crate::test_programs::{
    COUNT, ECHO, echo, golden, golden_config, hand, init_at_rest, init_at_rest_as, jelly,
    jelly4_golden, mover, not_finite, still,
};
use crate::{DeclaredSimulation, MeshSimulation, SimEntry, SimulationParts};

fn rect(left: f64, top: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(left, top), Size::new(w, h).expect("a size")).expect("a rect")
}

/// The golden's rectangle: 100, 100 to 900, 700.
fn golden_rect() -> Rect<f64, GlobalLogical> {
    rect(100.0, 100.0, 800.0, 600.0)
}

fn tick(k: u128) -> MonoTime {
    grid::time(1_000 + k)
}

fn declared(parts: SimulationParts) -> Arc<DeclaredSimulation> {
    Arc::new(DeclaredSimulation::check(parts).expect("a simulation"))
}

fn start(parts: SimulationParts) -> IrSimulation {
    IrSimulation::new(
        golden_rect(),
        Scale120::ONE,
        declared(parts),
        &golden_config,
        tick(0),
    )
}

fn count(sim: &IrSimulation) -> f64 {
    sim.state[COUNT as usize]
}

fn assert_bits(got: &[f64], want: &[f64], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert_eq!(
            g.to_bits(),
            w.to_bits(),
            "{what}: slot {i} is {g:e}, not {w:e}"
        );
    }
}

/// The golden's first runs (init, a step, the grab at 500, 120) are what a new simulation
/// and its grab a grid point later do, bit for bit: kokeWM feeds the entries as the SDK's
/// scenario does.
#[test]
fn the_goldens_init_step_and_grab_are_a_new_simulation_and_its_grab() {
    let golden = golden();
    let mut sim = start(jelly4_golden());
    assert_eq!(golden.runs[0].0, SimEntry::Init);
    assert_bits(&sim.state, &golden.runs[0].2, "init");
    sim.grab(Point::new(500.0, 120.0), tick(1));
    assert_eq!(
        [golden.runs[1].0, golden.runs[2].0],
        [SimEntry::Step, SimEntry::Grab]
    );
    // The grab stepped once, then grabbed: the step's state is the golden's second.
    let mut stepped = golden.runs[0].2.clone();
    let program = sim.body.entry(SimEntry::Step).expect("a step");
    Solver::default()
        .run(
            &program.program,
            program.entry,
            &mut stepped,
            &[100.0, 100.0, 900.0, 700.0, 1.0 / 240.0, 8.0],
        )
        .expect("the step");
    assert_bits(&stepped, &golden.runs[1].2, "step");
    assert_bits(&sim.state, &golden.runs[2].2, "grab");
    assert!(sim.is_grabbed());
}

/// The Rust twin of the SDK's Jelly sample gives the golden's states through its whole
/// scenario, bit for bit: Jelly8 (no golden of its own) is the same sample of side 8.
#[test]
fn the_twin_of_side_4_is_the_goldens_jelly4_bit_for_bit() {
    let golden = golden();
    let twin = declared(jelly(4));
    let mut state = vec![0.0; twin.slots()];
    let mut solver = Solver::default();
    for (n, (entry, symbols, want)) in golden.runs.iter().enumerate() {
        let checked = twin.entry(*entry).expect("the twin's entry");
        let inputs: Vec<f64> = checked
            .inputs
            .iter()
            .map(|input| match input {
                crate::SimInput::Symbol(s) => symbols[s.index()],
                crate::SimInput::Named(name) => golden.config[name],
            })
            .collect();
        solver
            .run(&checked.program, checked.entry, &mut state, &inputs)
            .unwrap_or_else(|f| panic!("{entry:?} #{n}: {f}"));
        assert_bits(&state, want, &format!("{entry:?} #{n}"));
    }
    let _: &Program = &twin.entry(SimEntry::Step).expect("a step").program;
}

#[test]
fn the_state_steps_on_the_grid_only() {
    let mut sim = start(hand(
        [
            init_at_rest(&[]),
            mover(SimEntry::Step, 1.0, None),
            crate::test_programs::nothing(SimEntry::Grab),
            crate::test_programs::nothing(SimEntry::Release),
        ],
        1.0,
    ));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    // 10 ms past a point is 2.4 points: the state steps to the third.
    let t =
        MonoTime::from_since_origin(tick(0).since_origin() + std::time::Duration::from_millis(10));
    assert_eq!(sim.steps_until(t), 3);
    sim.step(t);
    assert_eq!(count(&sim), 3.0);
    assert_eq!(sim.steps_until(t), 0);
    assert_eq!(sim.steps_until(tick(3 + 61)), 61);
    assert_eq!(sim.steps_until(tick(3 + 62)), 0, "past the cap: a rest");
    sim.step(t);
    sim.step(tick(2));
    assert_eq!(count(&sim), 3.0, "no step back, none twice");
    // A sample between points interpolates the held states.
    let half = MonoTime::from_since_origin(
        tick(1).since_origin() + std::time::Duration::from_nanos(2_083_333),
    );
    let x = sim.sample(half).points()[0].x();
    assert!((x - 101.5).abs() < 1e-6, "{x}");
    assert_eq!(sim.sample(tick(3)).points()[0].x(), 103.0);
    // Grid point 1002 is an exact nanosecond: the state held there.
    assert_eq!(sim.sample(tick(2)).points()[0].x(), 102.0);
    assert!((sim.sample(tick(0)).points()[0].x() - 100.0).abs() < 1e-6);
}

#[test]
fn more_than_61_steps_at_once_rest_and_the_grab_goes_on() {
    let parts = || {
        hand(
            [
                init_at_rest(&[]),
                mover(SimEntry::Step, 1.0, None),
                mover(SimEntry::Grab, 0.0, None),
                crate::test_programs::nothing(SimEntry::Release),
            ],
            1.0,
        )
    };
    let mut sim = start(parts());
    sim.grab(Point::new(500.0, 120.0), tick(0));
    assert_eq!(count(&sim), 1.0, "the grab counts");
    sim.step(tick(61));
    assert_eq!(count(&sim), 62.0, "61 steps run");
    sim.step(tick(61 + 62));
    // Rested through init (count 0), then grabbed again where the pointer is (count 1).
    assert_eq!(count(&sim), 1.0);
    assert!(sim.is_grabbed());
    assert!(sim.rests_at(tick(61 + 62)));
    assert_eq!(sim.anchor, [500.0, 120.0]);
}

#[test]
fn a_released_mesh_rests_after_the_settle_time() {
    let mut parts = hand(
        [
            init_at_rest(&[]),
            mover(SimEntry::Step, 0.01, Some(5.0)),
            crate::test_programs::nothing(SimEntry::Grab),
            crate::test_programs::nothing(SimEntry::Release),
        ],
        1.0,
    );
    parts.settle_ms = Some(100);
    let mut sim = start(parts.clone());
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.step(tick(5));
    sim.release(tick(10));
    // 100 ms is 24 points.
    for k in 11..34 {
        sim.step(tick(k));
        assert!(sim.moves_after(tick(k)), "still moving at {k}");
    }
    sim.step(tick(34));
    assert!(sim.rests_since(tick(34)));
    assert_eq!(count(&sim), 0.0, "rested through init");
    // Without a settle time, 3 s.
    parts.settle_ms = None;
    let mut sim = start(parts);
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.release(tick(1));
    for k in (2..=721).step_by(60) {
        sim.step(tick(k));
    }
    sim.step(tick(720));
    assert!(!sim.rests_since(tick(720)));
    sim.step(tick(721));
    assert!(sim.rests_since(tick(721)));
}

#[test]
fn a_value_that_is_not_finite_rests_the_mesh_and_reports_once() {
    let mut sim = start(hand(
        [
            init_at_rest(&[]),
            not_finite(SimEntry::Step),
            mover(SimEntry::Grab, 3.0, None),
            crate::test_programs::nothing(SimEntry::Release),
        ],
        1.0,
    ));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    assert_eq!(count(&sim), 1.0);
    assert!(!sim.take_fault());
    sim.step(tick(1));
    assert!(sim.take_fault());
    assert!(!sim.take_fault(), "reported once");
    assert!(sim.rests_at(tick(1)));
    assert!(sim.state.iter().all(|v| v.is_finite()));
    assert_eq!(count(&sim), 0.0, "rested through init");
    // A faulting grab too.
    let mut sim = start(hand(
        [
            init_at_rest(&[]),
            crate::test_programs::nothing(SimEntry::Step),
            not_finite(SimEntry::Grab),
            crate::test_programs::nothing(SimEntry::Release),
        ],
        1.0,
    ));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    assert!(sim.take_fault());
    assert!(sim.rests_at(tick(0)));
}

#[test]
fn the_mesh_is_clamped_to_the_reach_but_the_state_is_not() {
    let mut parts = hand(
        [
            init_at_rest(&[]),
            mover(SimEntry::Step, 100.0, None),
            crate::test_programs::nothing(SimEntry::Grab),
            crate::test_programs::nothing(SimEntry::Release),
        ],
        1.0,
    );
    parts.reach = 50.0;
    let mut sim = start(parts.clone());
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.step(tick(3));
    let right = golden_rect().right() + 50.0;
    for p in sim.sample(tick(3)).points() {
        assert!(p.x() <= right, "{p:?}");
    }
    assert_eq!(sim.sample(tick(3)).points()[3].x(), right);
    assert_eq!(sim.state[6], 900.0 + 300.0, "the state keeps its own value");
    parts.reach = 0.0;
    let mut sim = start(parts);
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.step(tick(3));
    assert!(
        sim.sample(tick(3))
            .points()
            .iter()
            .all(|p| p.x() <= golden_rect().right())
    );
}

/// Rest reads the velocity slots in px/s through the mesh's unit: a still mesh whose
/// velocities are 0.02 units of 66.7 px/s (1.33 px/s) moves, one of 0.01 (0.67 px/s)
/// rests. Read without the unit, both would rest.
#[test]
fn rest_reads_the_velocities_through_the_unit() {
    let still_moving = |velocity: f64| {
        let mut sim = start(hand(
            [
                init_at_rest(&[]),
                mover(SimEntry::Step, 0.0, Some(velocity)),
                crate::test_programs::nothing(SimEntry::Grab),
                crate::test_programs::nothing(SimEntry::Release),
            ],
            1.0 / 0.015,
        ));
        sim.grab(Point::new(500.0, 120.0), tick(0));
        sim.release(tick(0));
        sim.step(tick(1));
        sim.moves_after(tick(1))
    };
    assert!(still_moving(0.02), "1.33 px/s is not rest");
    assert!(!still_moving(0.01), "0.67 px/s is rest");
    // At scale 2 the threshold is 0.5 logical px/s.
    let mut sim = IrSimulation::new(
        golden_rect(),
        Scale120::from_f64_rounded(2.0).expect("a scale"),
        declared(hand(
            [
                init_at_rest(&[]),
                mover(SimEntry::Step, 0.0, Some(0.01)),
                crate::test_programs::nothing(SimEntry::Grab),
                crate::test_programs::nothing(SimEntry::Release),
            ],
            1.0 / 0.015,
        )),
        &golden_config,
        tick(0),
    );
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.release(tick(0));
    sim.step(tick(1));
    assert!(sim.moves_after(tick(1)));
}

#[test]
fn left_out_entries_only_update_their_inputs() {
    let mut sim = start(hand(
        [
            init_at_rest(&[]),
            echo(SimEntry::Step),
            crate::test_programs::nothing(SimEntry::Grab),
            crate::test_programs::nothing(SimEntry::Release),
        ],
        1.0,
    ));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    let before = sim.state.clone();
    sim.drag_to(Point::new(130.0, 100.0), tick(0));
    sim.resize(rect(130.0, 100.0, 700.0, 600.0), tick(0));
    sim.set_scale(Scale120::from_f64_rounded(2.0).expect("a scale"));
    assert_eq!(sim.state, before, "no entry ran");
    sim.step(tick(1));
    let echo = &sim.state[ECHO as usize..ECHO as usize + 8];
    // rest_left, the anchor (the grab's point), the pointer (carried by the move), its
    // velocity (30 px over the point the grab and the move share: none yet), the scale.
    assert_eq!(echo, [130.0, 500.0, 120.0, 530.0, 120.0, 0.0, 0.0, 2.0]);
    // A move a point later has a velocity: 12 px in 1/240 s.
    sim.drag_to(Point::new(142.0, 100.0), tick(1));
    sim.step(tick(2));
    let echo = &sim.state[ECHO as usize..ECHO as usize + 8];
    assert_eq!(echo[3..7], [542.0, 120.0, 12.0 * 240.0, 0.0]);
    // 50 ms later the pointer is still.
    sim.step(tick(20));
    assert_eq!(sim.state[ECHO as usize + 5], 0.0);
}

#[test]
fn present_entries_run_on_their_events() {
    let mut sim = start(hand(
        [
            init_at_rest(&[]),
            crate::test_programs::nothing(SimEntry::Step),
            echo(SimEntry::Grab),
            echo(SimEntry::Release),
            echo(SimEntry::Drag),
            echo(SimEntry::Resize),
            echo(SimEntry::Scale),
        ],
        1.0,
    ));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.drag_to(Point::new(110.0, 100.0), tick(0));
    sim.resize(rect(110.0, 100.0, 700.0, 600.0), tick(0));
    sim.set_scale(Scale120::from_f64_rounded(1.5).expect("a scale"));
    sim.set_scale(Scale120::from_f64_rounded(1.5).expect("a scale"));
    sim.release(tick(0));
    assert_eq!(
        count(&sim),
        5.0,
        "one run per event (the same scale twice is one)"
    );
    assert_eq!(sim.state[ECHO as usize], 110.0);
}

#[test]
fn a_jump_without_its_entry_is_init_on_the_new_rectangle_and_with_it_the_entry() {
    let mut sim = start(hand(
        [
            init_at_rest(&[]),
            mover(SimEntry::Step, 1.0, None),
            crate::test_programs::nothing(SimEntry::Grab),
            crate::test_programs::nothing(SimEntry::Release),
        ],
        1.0,
    ));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.drag_to(Point::new(300.0, 100.0), tick(0));
    sim.release(tick(1));
    sim.step(tick(5));
    sim.jump(tick(6));
    let fresh = IrSimulation::new(
        rect(300.0, 100.0, 800.0, 600.0),
        Scale120::ONE,
        Arc::clone(&sim.body),
        &golden_config,
        tick(6),
    );
    assert_eq!(
        sim.state, fresh.state,
        "the whole state is init's on the new rectangle"
    );
    assert!(sim.rests_since(tick(6)));
    let mut sim = start(hand(
        [
            init_at_rest(&[]),
            mover(SimEntry::Step, 1.0, None),
            crate::test_programs::nothing(SimEntry::Grab),
            crate::test_programs::nothing(SimEntry::Release),
            init_at_rest_as(SimEntry::Jump, &[(ECHO, 7.0)]),
        ],
        1.0,
    ));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.release(tick(1));
    sim.step(tick(5));
    sim.jump(tick(6));
    assert_eq!(sim.state[ECHO as usize], 7.0, "the jump entry ran");
}

#[test]
fn every_forced_rest_resets_the_whole_state_through_init() {
    let parts = || {
        let mut parts = hand(
            [
                init_at_rest(&[]),
                mover(SimEntry::Step, 1.0, Some(9.0)),
                crate::test_programs::nothing(SimEntry::Grab),
                crate::test_programs::nothing(SimEntry::Release),
            ],
            1.0,
        );
        parts.settle_ms = Some(50);
        parts
    };
    let at_rest = |sim: &IrSimulation| {
        let fresh = IrSimulation::new(
            sim.rect(),
            Scale120::ONE,
            Arc::clone(&sim.body),
            &golden_config,
            tick(0),
        );
        sim.state == fresh.state
    };
    // The settle time.
    let mut sim = start(parts());
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.release(tick(3));
    sim.step(tick(20));
    assert!(at_rest(&sim), "settle");
    // A catch-up over the cap.
    let mut sim = start(parts());
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.release(tick(3));
    sim.step(tick(70));
    assert!(at_rest(&sim), "catch-up");
    // A jump.
    let mut sim = start(parts());
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.release(tick(3));
    sim.jump(tick(4));
    assert!(at_rest(&sim), "jump");
}

/// Jelly4 dragged and let go wobbles, comes to rest on the dropped rectangle by itself, and
/// is then exactly it; so does Jelly8 by its settle time.
#[test]
fn the_jellies_wobble_and_rest_where_they_were_dropped() {
    for side in [4, 8] {
        let mut sim = start(jelly(side));
        sim.grab(Point::new(500.0, 120.0), tick(0));
        for k in 1..=30 {
            sim.drag_to(Point::new(100.0 + 3.0 * k as f64, 100.0), tick(k as u128));
        }
        assert!(sim.moves_after(tick(30)), "Jelly{side} wobbles");
        sim.release(tick(31));
        let mut k = 31;
        while !sim.rests_since(tick(k)) {
            k += 4;
            sim.step(tick(k));
            assert!(k <= 31 + 721, "Jelly{side} rests by the settle time");
        }
        assert!(sim.rests_at(tick(k)));
        assert_eq!(sim.rect(), rect(190.0, 100.0, 800.0, 600.0));
        let corner = sim.sample(tick(k)).points()[15];
        assert_eq!((corner.x(), corner.y()), (990.0, 700.0), "Jelly{side}");
    }
}

#[test]
fn the_trait_is_the_same_surface() {
    let mut sim: Box<dyn MeshSimulation> = Box::new(start(jelly(4)));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.drag_to(Point::new(110.0, 100.0), tick(1));
    sim.step(tick(3));
    assert!(sim.is_grabbed());
    assert!(!sim.rests_at(tick(3)));
    let _ = still();
}

/// A forced rest is the whole state anew: what `init` does not store is what a new
/// simulation's state holds there (0), not what an entry stored before (m7-plan 4.5: no
/// part of the slots is kept).
#[test]
fn a_forced_rest_clears_the_slots_init_does_not_store() {
    let parts = || {
        let mut parts = hand(
            [
                init_at_rest(&[]),
                mover(SimEntry::Step, 1.0, Some(9.0)),
                echo(SimEntry::Grab),
                crate::test_programs::nothing(SimEntry::Release),
            ],
            1.0,
        );
        parts.settle_ms = Some(50);
        parts
    };
    let fresh = |sim: &IrSimulation| {
        IrSimulation::new(
            sim.rect(),
            Scale120::ONE,
            Arc::clone(&sim.body),
            &golden_config,
            tick(0),
        )
        .state
    };
    let grabbed = || {
        let mut sim = start(parts());
        sim.grab(Point::new(500.0, 120.0), tick(0));
        assert_eq!(
            sim.state[ECHO as usize + 1],
            500.0,
            "the grab stored the anchor"
        );
        sim.release(tick(3));
        sim
    };
    let mut sim = grabbed();
    sim.step(tick(20));
    assert_eq!(sim.state, fresh(&sim), "settle");
    let mut sim = grabbed();
    sim.step(tick(70));
    assert_eq!(sim.state, fresh(&sim), "catch-up");
    let mut sim = grabbed();
    sim.jump(tick(4));
    assert_eq!(sim.state, fresh(&sim), "jump");
}

/// The pointer is still once it has not moved for 50 ms (12 grid points): an entry 11 points
/// after the move still reads its velocity, one 12 or 13 points after it reads 0 (freeze
/// table 1.3, note 4).
#[test]
fn the_pointer_velocity_is_0_from_12_points_after_the_move() {
    let mut sim = start(hand(
        [
            init_at_rest(&[]),
            echo(SimEntry::Step),
            crate::test_programs::nothing(SimEntry::Grab),
            crate::test_programs::nothing(SimEntry::Release),
        ],
        1.0,
    ));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.drag_to(Point::new(112.0, 100.0), tick(1));
    let velocity_x = |sim: &IrSimulation| sim.state[ECHO as usize + 5];
    // A step from point k runs its entry at k: stepping to 1 + n + 1 runs one at n after the move.
    sim.step(tick(1 + 11 + 1));
    assert_eq!(velocity_x(&sim), 12.0 * 240.0, "11 points after the move");
    sim.step(tick(1 + 12 + 1));
    assert_eq!(velocity_x(&sim), 0.0, "12 points (50 ms) after the move");
    sim.step(tick(1 + 13 + 1));
    assert_eq!(velocity_x(&sim), 0.0, "13 points after the move");
}

/// A velocity unit so small (subnormal) that the threshold in its units is not finite: the
/// mesh is judged in px/s instead. 1.5e308 units of 5e-309 px/s are 0.75 px/s, over scale
/// 2's 0.5 px/s (not rest); 1e308 units of 1e-309 px/s are 0.1 px/s (rest).
#[test]
fn rest_with_a_subnormal_velocity_unit_reads_px_per_second() {
    let settled = |unit: f64, velocity: f64| {
        let mut sim = IrSimulation::new(
            golden_rect(),
            Scale120::from_f64_rounded(2.0).expect("a scale"),
            declared(hand(
                [
                    init_at_rest(&[]),
                    mover(SimEntry::Step, 0.0, Some(velocity)),
                    crate::test_programs::nothing(SimEntry::Grab),
                    crate::test_programs::nothing(SimEntry::Release),
                ],
                unit,
            )),
            &golden_config,
            tick(0),
        );
        sim.grab(Point::new(500.0, 120.0), tick(0));
        sim.release(tick(0));
        sim.step(tick(1));
        sim.is_settled()
    };
    assert!(!(1.0 / 5e-309_f64).is_finite());
    assert!(
        !settled(5e-309, 1.5e308),
        "0.75 px/s is not rest at scale 2"
    );
    assert!(settled(1e-309, 1e308), "0.1 px/s is rest");
    // The normal path is as before.
    assert!(
        !settled(1.0 / 0.015, 0.01),
        "0.67 px/s is not rest at scale 2"
    );
}

/// A unit whose reciprocal is finite while the threshold in it, at a scale below 1, is not:
/// the mesh is judged in px/s too. Both axes at 1.7e308 units of 1e-308 px/s are 2.40 px/s,
/// over scale 0.5's 2 px/s.
#[test]
fn rest_with_a_threshold_not_finite_in_the_unit_reads_px_per_second() {
    let fling = |entry| {
        let mut w = crate::test_programs::writer(entry);
        let v = w.f(1.7e308);
        for slot in 32..64 {
            w.store(slot, v);
        }
        w.done()
    };
    let unit = 1e-308_f64;
    let scale = Scale120::from_f64_rounded(0.5).expect("a scale");
    assert!((1.0 / unit).is_finite());
    assert!(!(1.0 / scale.as_f64() * (1.0 / unit)).is_finite());
    let mut sim = IrSimulation::new(
        golden_rect(),
        scale,
        declared(hand(
            [
                init_at_rest(&[]),
                fling(SimEntry::Step),
                crate::test_programs::nothing(SimEntry::Grab),
                crate::test_programs::nothing(SimEntry::Release),
            ],
            unit,
        )),
        &golden_config,
        tick(0),
    );
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.release(tick(0));
    sim.step(tick(1));
    assert!(!sim.is_settled(), "2.40 px/s is not rest at scale 0.5");
}

/// A catch-up over the cap and a jump of the clock report their forced rest once, and only
/// for a mesh off its rest.
#[test]
fn forced_rests_of_the_cap_and_the_clock_are_reported_once() {
    let parts = || {
        hand(
            [
                init_at_rest(&[]),
                mover(SimEntry::Step, 1.0, None),
                mover(SimEntry::Grab, 0.0, None),
                crate::test_programs::nothing(SimEntry::Release),
            ],
            1.0,
        )
    };
    let mut sim = start(parts());
    assert!(!sim.take_forced_rest(), "a new mesh rests of itself");
    sim.jump(tick(1));
    assert!(
        !sim.take_forced_rest(),
        "a mesh at rest is not rested again"
    );
    sim.grab(Point::new(500.0, 120.0), tick(1));
    sim.step(tick(3));
    assert!(!sim.take_forced_rest());
    sim.step(tick(3 + 62));
    assert!(sim.take_forced_rest(), "over the cap");
    assert!(!sim.take_forced_rest(), "reported once");
    sim.release(tick(3 + 62));
    sim.step(tick(3 + 63));
    sim.jump(tick(3 + 64));
    assert!(sim.take_forced_rest(), "a jump of the clock");
}

/// A window held still whose mesh has settled is not moving: a jump of the clock (a quiet
/// desktop draws no frame while the pointer holds it still) or a catch-up over the cap does
/// not count as a forced rest.
#[test]
fn a_held_mesh_that_settled_is_not_reported_as_forced_to_rest() {
    let mut sim = start(hand(crate::test_programs::still(), 1.0));
    sim.grab(Point::new(500.0, 120.0), tick(0));
    sim.step(tick(4));
    assert!(sim.is_grabbed() && sim.is_settled());
    sim.jump(tick(4 + 100));
    assert!(!sim.take_forced_rest(), "a jump of the clock");
    sim.step(tick(4 + 100 + 62));
    assert!(!sim.take_forced_rest(), "over the cap");
    assert!(sim.is_grabbed(), "the grab goes on");
}

/// U1 (J-6550): a forced rest that runs the declaration's `jump` on a mesh the pointer holds
/// (a catch-up over the cap, a jump of the clock) keeps the grab as it was: the anchor, the
/// pointer and when it last moved, with no `grab` run (no new kick), and the held mesh steps
/// on. Without `jump`, `init` rests it and `grab` runs again where the pointer is.
#[test]
fn a_held_mesh_s_jump_keeps_the_grab_and_only_init_grabs_again() {
    let parts = |jump: bool| {
        let mut entries = vec![
            init_at_rest(&[]),
            echo(SimEntry::Step),
            mover(SimEntry::Grab, 0.0, None),
            crate::test_programs::nothing(SimEntry::Release),
        ];
        if jump {
            entries.push(init_at_rest_as(SimEntry::Jump, &[]));
        }
        hand(entries, 1.0)
    };
    let held = |jump: bool| {
        let mut sim = start(parts(jump));
        sim.grab(Point::new(500.0, 120.0), tick(0));
        sim.drag_to(Point::new(130.0, 100.0), tick(1));
        sim
    };
    for clock in [false, true] {
        let mut sim = held(true);
        if clock {
            sim.jump(tick(81));
        } else {
            sim.step(tick(81));
        }
        assert_eq!(count(&sim), 0.0, "clock {clock}: jump ran, grab did not");
        assert!(sim.is_grabbed(), "clock {clock}");
        assert!(sim.rests_at(tick(81)), "clock {clock}");
        assert_eq!(
            (sim.anchor, sim.pointer, sim.moved),
            ([500.0, 120.0], [530.0, 120.0], (1_001, [530.0, 120.0])),
            "clock {clock}: the grab as it was"
        );
        sim.step(tick(82));
        assert_eq!(count(&sim), 1.0, "clock {clock}: the held mesh steps on");
        assert_eq!(
            (sim.state[ECHO as usize + 1], sim.state[ECHO as usize + 3]),
            (500.0, 530.0),
            "clock {clock}: its step reads the anchor and the pointer kept"
        );
        let mut sim = held(false);
        if clock {
            sim.jump(tick(81));
        } else {
            sim.step(tick(81));
        }
        assert_eq!(count(&sim), 1.0, "clock {clock}: init, then grab again");
        assert_eq!(
            (sim.anchor, sim.moved),
            ([530.0, 120.0], (1_081, [530.0, 120.0])),
            "clock {clock}: grabbed again where the pointer is"
        );
    }
}
