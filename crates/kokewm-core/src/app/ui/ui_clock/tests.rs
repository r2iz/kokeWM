// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m7-plan 4.11, C16-1): the loop's UI clock as three jobs share it (the installs, the
//! layouts and the publication of a loop, each with its share), "at least one" for the
//! loop's first unit only, the exception of a unit that alone overran the share, a unit that
//! is not the first started only if its estimate fits (J-5816 (a)), and the parts of the time.

use std::rc::Rc;
use std::time::Duration;

use super::fake::{ManualCpu, TickingCpu};
use super::rates::LEARNED_AFTER;
use super::{Parts, Spent, UI_SHARE, UiClock, UnitCounts, UnitKind, UnitRates};

fn us(n: u64) -> Duration {
    Duration::from_micros(n)
}

const INSTALLS: Duration = Duration::from_micros(300);
const LAYOUTS: Duration = Duration::from_micros(500);

/// The units a job of `share` starts on `clock` from `waiting` units, each taking `cost` of
/// `cpu`.
fn job(
    clock: &mut UiClock,
    cpu: &ManualCpu,
    share: Duration,
    waiting: usize,
    cost: Duration,
) -> usize {
    let mut ran = 0;
    while ran < waiting && clock.may_start(share) {
        clock.unit(UnitKind::Layout, 0, || cpu.advance(cost));
        ran += 1;
    }
    ran
}

#[test]
fn three_jobs_share_one_clock() {
    let cpu = Rc::new(ManualCpu::default());
    let mut clock = UiClock::start(cpu.clone());
    assert_eq!(
        job(&mut clock, &cpu, INSTALLS, 8, us(100)),
        3,
        "installs to 300 µs"
    );
    assert_eq!(
        job(&mut clock, &cpu, LAYOUTS, 8, us(100)),
        2,
        "layouts from 300 to 500 µs"
    );
    assert!(!clock.may_start(UI_SHARE), "nothing more this loop");
    assert_eq!(
        clock.finish(),
        Spent {
            used: us(500),
            units: 5,
            counts: UnitCounts {
                layout: 5,
                ..UnitCounts::default()
            },
            overran: None,
            parts: Parts {
                layout: us(500),
                ..Parts::default()
            },
            deferred: 0,
        }
    );

    // The installs took the whole share: the layouts wait for the next loop.
    let mut clock = UiClock::start(cpu.clone());
    assert_eq!(job(&mut clock, &cpu, INSTALLS, 2, us(260)), 2);
    assert_eq!(
        job(&mut clock, &cpu, LAYOUTS, 8, us(10)),
        0,
        "520 µs: no layout"
    );
    // A share past the whole is the whole.
    assert!(!clock.may_start(Duration::from_millis(5)));
}

#[test]
fn at_least_one_is_the_loop_s_first_unit_only() {
    let cpu = Rc::new(ManualCpu::default());
    let mut clock = UiClock::start(cpu.clone());
    assert!(
        clock.may_start(Duration::ZERO),
        "the first unit starts at any share"
    );
    assert_eq!(
        job(&mut clock, &cpu, INSTALLS, 4, us(2_000)),
        1,
        "however long"
    );
    assert_eq!(
        job(&mut clock, &cpu, LAYOUTS, 4, us(1)),
        0,
        "no second first"
    );

    // Work before the first unit (not a unit) does not take its start away.
    let mut clock = UiClock::start(cpu.clone());
    cpu.advance(us(900));
    assert!(clock.may_start(LAYOUTS));
    clock.unit(UnitKind::Layout, 0, || ());
    assert!(!clock.may_start(LAYOUTS), "and counts in the unit's time");
}

#[test]
fn a_unit_that_alone_overran_the_share_makes_the_loop_an_exception() {
    let cpu = Rc::new(ManualCpu::default());
    let mut clock = UiClock::start(cpu.clone());
    job(&mut clock, &cpu, LAYOUTS, 5, us(100));
    assert_eq!(
        clock.finish().overran,
        None,
        "five of 100 µs: the share, no unit over"
    );

    let mut clock = UiClock::start(cpu.clone());
    clock.unit(UnitKind::Install, 0, || cpu.advance(us(120)));
    clock.unit(UnitKind::Layout, 0, || cpu.advance(us(700)));
    let spent = clock.finish();
    assert_eq!(
        spent.overran,
        Some(us(700)),
        "a unit that cannot wait, over alone"
    );
    assert_eq!(spent.used, us(820));

    let mut clock = UiClock::start(cpu.clone());
    clock.unit(UnitKind::Publication, 0, || cpu.advance(UI_SHARE));
    assert_eq!(
        clock.finish().overran,
        None,
        "the share itself is within it"
    );
}

#[test]
fn a_ticking_cpu_charges_each_unit_a_tick() {
    let cpu = Rc::new(TickingCpu::new(us(100)));
    let mut clock = UiClock::start(cpu);
    let mut ran = 0;
    while clock.may_start(INSTALLS) {
        clock.unit(UnitKind::Install, 0, || ());
        ran += 1;
    }
    assert_eq!((ran, clock.used()), (3, us(300)));
    assert_eq!(clock.finish().parts.between, Duration::ZERO);
}

/// Rates on which a main-loop layout takes `ns` a unit of cost and a publication nothing.
fn rates_at(ns: u64) -> UnitRates {
    let mut rates = UnitRates::default();
    for _ in 0..LEARNED_AFTER {
        rates.learn(UnitKind::Layout, 1_000, Duration::from_nanos(ns * 1_000));
        rates.learn(UnitKind::Publication, 1, Duration::ZERO);
    }
    rates
}

#[test]
fn a_unit_that_is_not_the_first_starts_only_if_its_estimate_fits_what_is_left() {
    let cpu = Rc::new(ManualCpu::default());
    // 400 ns a unit of cost: a tree of cost 749 (the loop tree of J-4260's bound) about 300 µs.
    let mut clock = UiClock::with_rates(cpu.clone(), rates_at(400));
    assert!(
        clock.fits(LAYOUTS, UnitKind::Layout, 749, 1),
        "the loop's first unit, whatever its estimate"
    );
    clock.unit(UnitKind::Layout, 749, || cpu.advance(us(310)));
    assert!(
        clock.may_start(LAYOUTS),
        "310 µs is within the layouts' share"
    );
    assert!(
        !clock.fits(LAYOUTS, UnitKind::Layout, 749, 2),
        "but 310 + 300 µs is past the 500 µs share: it waits"
    );
    assert!(
        !clock.fits(LAYOUTS, UnitKind::Layout, 200, 2),
        "a smaller one (about 80 µs) leaves less than the headroom (J-6002)"
    );
    assert!(
        clock.fits(LAYOUTS, UnitKind::Layout, 90, 2),
        "a smaller one still (about 37 µs, the rate the first unit taught) fits with the headroom"
    );
    clock.unit(UnitKind::Layout, 90, || cpu.advance(us(37)));
    let spent = clock.finish();
    assert_eq!((spent.used, spent.units, spent.deferred), (us(347), 2, 2));

    // On the seeds (1 µs a unit of cost, 500 ns a unit of a publication's work), with room for
    // the publication (J-5918 (i): its work, 200 units here) and the headroom (150 µs).
    let mut clock = UiClock::start(cpu.clone());
    clock.unit(UnitKind::Install, 1, || cpu.advance(us(100)));
    assert!(
        clock.fits(LAYOUTS, UnitKind::Layout, 150, 200),
        "100 + 150 + 100 + 150"
    );
    assert!(
        !clock.fits(LAYOUTS, UnitKind::Layout, 151, 200),
        "one µs past"
    );
    assert!(
        !clock.fits(LAYOUTS, UnitKind::Layout, 150, 202),
        "or a publication of one µs more"
    );
    assert!(
        clock.fits(LAYOUTS, UnitKind::Layout, 0, 0),
        "a unit of no size within the share starts (J-5593)"
    );
    assert!(
        !clock.fits(us(100), UnitKind::Layout, 0, 0),
        "but not past its job's share"
    );
}

#[test]
fn the_parts_tell_each_kind_s_own_time_from_the_work_before_the_units() {
    let cpu = Rc::new(ManualCpu::default());
    let mut clock = UiClock::start(cpu.clone());
    cpu.advance(us(7));
    clock.unit(UnitKind::Install, 10, || cpu.advance(us(40)));
    clock.unit(UnitKind::Install, 10, || cpu.advance(us(30)));
    cpu.advance(us(20));
    clock.unit(UnitKind::Layout, 100, || cpu.advance(us(200)));
    cpu.advance(us(3));
    clock.unit(UnitKind::Publication, 1, || cpu.advance(us(50)));
    let spent = clock.finish();
    assert_eq!(
        spent.parts,
        Parts {
            install: us(70),
            layout: us(200),
            publication: us(50),
            between: us(30),
        }
    );
    assert_eq!(spent.used, us(350), "the parts sum to the clock's time");
    // A unit's charge (for the exception) keeps the work before it (the clock's definition).
    let mut clock = UiClock::start(cpu.clone());
    cpu.advance(us(450));
    clock.unit(UnitKind::Layout, 0, || cpu.advance(us(100)));
    assert_eq!(clock.finish().overran, Some(us(550)));
}

#[test]
fn the_units_teach_the_rates_their_own_time() {
    let cpu = Rc::new(ManualCpu::default());
    let mut rates = UnitRates::default();
    for _ in 0..LEARNED_AFTER {
        let mut clock = UiClock::with_rates(cpu.clone(), rates);
        cpu.advance(us(900));
        clock.unit(UnitKind::Layout, 500, || cpu.advance(us(200)));
        rates = clock.rates();
    }
    assert_eq!(
        rates.estimate(UnitKind::Layout, 500),
        us(200),
        "the unit's own 200 µs, not the 900 µs before it"
    );
}
