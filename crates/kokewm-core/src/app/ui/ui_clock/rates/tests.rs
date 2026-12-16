// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m7-plan 4.11; J-5816 (a)): a unit's estimate from its size, on its kind's seed until
//! learned, then on a decaying maximum bounded against an outlier.

use std::time::Duration;

use super::{CEILING, DECAY, GROWTH, LEARNED_AFTER, UnitRates};
use crate::app::ui::ui_clock::UnitKind;

fn us(n: u64) -> Duration {
    Duration::from_micros(n)
}

/// `rates` after `n` units of `kind` and `size`, each taking `took`.
fn taught(mut rates: UnitRates, kind: UnitKind, n: u32, size: usize, took: Duration) -> UnitRates {
    for _ in 0..n {
        rates.learn(kind, size, took);
    }
    rates
}

#[test]
fn a_kind_runs_on_its_safe_seed_until_it_learned_from_enough_units() {
    let rates = UnitRates::default();
    // 1 µs a unit of cost: a tree of cost 749 (the loop tree of J-4260's bound) is past the
    // share on its seed.
    assert_eq!(rates.estimate(UnitKind::Layout, 749), us(749));
    assert_eq!(
        rates.estimate(UnitKind::Install, 4096),
        Duration::from_nanos(102_400)
    );
    // 500 ns a unit of a publication's work: the loop tree's publication (about 80 units).
    assert_eq!(rates.estimate(UnitKind::Publication, 200), us(100));

    let fast = taught(rates, UnitKind::Layout, LEARNED_AFTER - 1, 749, us(300));
    assert!(!fast.learned(UnitKind::Layout));
    assert_eq!(
        fast.estimate(UnitKind::Layout, 749),
        us(749),
        "still the seed"
    );
    let fast = taught(fast, UnitKind::Layout, 1, 749, us(300));
    assert!(fast.learned(UnitKind::Layout));
    let learned = fast.estimate(UnitKind::Layout, 749);
    assert!(
        learned >= us(300) && learned < us(310),
        "the units' own rate: {learned:?}"
    );
    assert_eq!(
        fast.estimate(UnitKind::Install, 4096),
        rates.estimate(UnitKind::Install, 4096),
        "each kind learns apart"
    );
}

#[test]
fn a_unit_of_no_size_is_neither_estimated_nor_learned_from() {
    let rates = UnitRates::default();
    assert_eq!(rates.estimate(UnitKind::Layout, 0), Duration::ZERO);
    let after = taught(rates, UnitKind::Layout, LEARNED_AFTER, 0, us(900));
    assert_eq!(after, rates);
}

#[test]
fn the_learned_rate_is_a_decaying_maximum() {
    let rates = taught(
        UnitRates::default(),
        UnitKind::Layout,
        LEARNED_AFTER,
        100,
        us(30),
    );
    // A slower unit raises it at once.
    let slower = taught(rates, UnitKind::Layout, 1, 100, us(50));
    assert_eq!(slower.estimate(UnitKind::Layout, 100), us(50));
    // Faster ones let it fall by DECAY a unit, never below what they took.
    let one = taught(slower, UnitKind::Layout, 1, 100, us(30));
    let fell = one.estimate(UnitKind::Layout, 100).as_secs_f64();
    assert!((fell - 50e-6 * (1.0 - DECAY)).abs() < 1e-9, "{fell}");
    let many = taught(slower, UnitKind::Layout, 400, 100, us(30));
    assert_eq!(
        many.estimate(UnitKind::Layout, 100),
        us(30),
        "back to the units' own"
    );
}

#[test]
fn an_outlier_raises_the_rate_boundedly_and_for_a_few_dozen_units() {
    let rates = taught(
        UnitRates::default(),
        UnitKind::Layout,
        LEARNED_AFTER,
        100,
        us(30),
    );
    let outlier = taught(rates, UnitKind::Layout, 1, 100, us(5_000));
    let raised = outlier.estimate(UnitKind::Layout, 100);
    assert_eq!(raised, us((30.0 * GROWTH) as u64), "at most GROWTH times");
    let units = (GROWTH.ln() / -(1.0 - DECAY).ln()).ceil() as u32;
    assert!(units < 32, "{units}");
    let back = taught(outlier, UnitKind::Layout, units, 100, us(30));
    assert!(
        back.estimate(UnitKind::Layout, 100) <= us(31),
        "back within {units} units"
    );

    // However many slow units, never past CEILING times the seed.
    let stuck = taught(rates, UnitKind::Layout, 200, 100, us(1_000_000));
    assert_eq!(
        stuck.estimate(UnitKind::Layout, 100),
        us((100.0 * CEILING) as u64),
        "the seed's 1 µs a unit, times CEILING"
    );
}
