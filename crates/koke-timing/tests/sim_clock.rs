// SPDX-License-Identifier: GPL-3.0-or-later
//! `SimClock`: the one simulation clock of all outputs, which steps short gaps and jumps
//! long ones and those after a wake (ADR-006 decision 5).

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::{MAX_SIM_ADVANCE, SimAdvance, SimClock};
use proptest::prelude::*;

fn ms(n: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(n))
}

fn at(d: Duration) -> MonoTime {
    MonoTime::from_since_origin(d)
}

#[test]
fn the_first_advance_jumps() {
    let mut sim = SimClock::default();
    assert_eq!(sim.now(), None);
    assert_eq!(sim.advance(ms(5)), SimAdvance::Jump { to: ms(5) });
    assert_eq!(sim.now(), Some(ms(5)));
}

#[test]
fn an_advance_within_the_cap_steps_and_one_past_it_jumps() {
    let mut sim = SimClock::default();
    sim.advance(ms(1000));
    assert_eq!(
        sim.advance(ms(1250)),
        SimAdvance::Step {
            from: ms(1000),
            to: ms(1250)
        },
        "exactly the cap steps"
    );
    let past = ms(1500).checked_add(Duration::from_nanos(1)).unwrap();
    assert_eq!(sim.advance(past), SimAdvance::Jump { to: past });
    assert_eq!(sim.now(), Some(past));
}

#[test]
fn an_advance_to_the_past_or_present_stays() {
    let mut sim = SimClock::default();
    sim.advance(ms(100));
    assert_eq!(sim.advance(ms(100)), SimAdvance::Stay);
    assert_eq!(sim.advance(ms(40)), SimAdvance::Stay);
    assert_eq!(sim.now(), Some(ms(100)));
}

#[test]
fn a_wake_makes_the_next_forward_advance_jump() {
    let mut sim = SimClock::default();
    sim.advance(ms(100));
    sim.interrupt();
    assert_eq!(sim.advance(ms(101)), SimAdvance::Jump { to: ms(101) });
    assert_eq!(
        sim.advance(ms(102)),
        SimAdvance::Step {
            from: ms(101),
            to: ms(102)
        },
        "the wake is used up"
    );
}

#[test]
fn a_wake_survives_advances_that_stay() {
    let mut sim = SimClock::default();
    sim.advance(ms(100));
    sim.interrupt();
    assert_eq!(sim.advance(ms(90)), SimAdvance::Stay);
    assert_eq!(sim.advance(ms(100)), SimAdvance::Stay);
    assert_eq!(sim.advance(ms(101)), SimAdvance::Jump { to: ms(101) });
}

#[test]
fn a_wake_before_the_first_advance_is_a_jump_as_the_first_is() {
    let mut sim = SimClock::default();
    sim.interrupt();
    assert_eq!(sim.advance(ms(3)), SimAdvance::Jump { to: ms(3) });
    assert!(matches!(sim.advance(ms(4)), SimAdvance::Step { .. }));
}

#[test]
fn the_cap_is_sixty_grid_steps() {
    assert_eq!(MAX_SIM_ADVANCE, Duration::from_millis(250));
    assert_eq!(MAX_SIM_ADVANCE.as_nanos() * 240, 60 * 1_000_000_000);
}

#[test]
fn an_advance_at_the_end_of_time_neither_panics_nor_wraps() {
    let end = at(Duration::MAX);
    let mut sim = SimClock::default();
    sim.advance(ms(1));
    assert_eq!(sim.advance(end), SimAdvance::Jump { to: end });
    assert_eq!(sim.advance(end), SimAdvance::Stay);
    let near = at(Duration::MAX - Duration::from_millis(1));
    let mut sim = SimClock::default();
    sim.advance(near);
    assert_eq!(
        sim.advance(end),
        SimAdvance::Step {
            from: near,
            to: end
        }
    );
    assert_eq!(sim.now(), Some(end));
}

#[derive(Clone, Debug)]
enum Op {
    Advance(u64),
    Interrupt,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => prop_oneof![0u64..40, 200u64..300, 1_000u64..5_000].prop_map(Op::Advance),
        1 => Just(Op::Interrupt),
    ]
}

proptest! {
    /// Any run of advances (to times around the simulation's, before or after it) and
    /// wakes.
    #[test]
    fn sim_time_only_moves_forward(
        start in 0u64..10_000,
        ops in prop::collection::vec((op(), any::<bool>()), 1..60),
    ) {
        let mut sim = SimClock::default();
        let mut model: Option<MonoTime> = None;
        let mut woken = false;
        let mut wall = ms(start);
        for (op, backwards) in ops {
            match op {
                Op::Interrupt => {
                    sim.interrupt();
                    woken = true;
                }
                Op::Advance(by) => {
                    let by = Duration::from_millis(by);
                    let to = if backwards {
                        MonoTime::from_since_origin(wall.since_origin().saturating_sub(by))
                    } else {
                        wall.checked_add(by).unwrap()
                    };
                    wall = wall.max(to);
                    let got = sim.advance(to);
                    match got {
                        SimAdvance::Stay => {
                            prop_assert!(model.is_some_and(|s| to <= s), "stays at {:?} for {:?}", model, to);
                        }
                        SimAdvance::Step { from, to: stepped } => {
                            let s = model.expect("a step is never the first advance");
                            prop_assert_eq!(from, s);
                            prop_assert_eq!(stepped, to);
                            prop_assert!(!woken, "a step right after a wake");
                            prop_assert!(to > s && to.saturating_duration_since(s) <= MAX_SIM_ADVANCE);
                            model = Some(to);
                        }
                        SimAdvance::Jump { to: jumped } => {
                            prop_assert_eq!(jumped, to);
                            prop_assert!(model.is_none_or(|s| to > s), "jumps back to {:?}", to);
                            let long = model.is_none_or(|s| to.saturating_duration_since(s) > MAX_SIM_ADVANCE);
                            prop_assert!(woken || long, "a jump over a short gap without a wake");
                            woken = false;
                            model = Some(to);
                        }
                    }
                    prop_assert_eq!(sim.now(), model);
                }
            }
        }
    }
}
