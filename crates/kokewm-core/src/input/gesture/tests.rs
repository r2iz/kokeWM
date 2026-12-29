// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn short_flick_carries_but_a_pause_or_cancel_does_not() {
    let mut motion = Travel::new(1_000, 90);
    motion.update(0.28, 41_000);
    assert_eq!(motion.target(45_000, false, false), Some(1));
    assert_eq!(motion.target(45_000, true, false), None);
    assert_eq!(motion.target(141_000, false, false), None);
    assert_eq!(motion.target(20_000, false, false), None);
}

#[test]
fn a_single_step_never_skips_groups_and_cube_can_go_back() {
    let mut motion = Travel::new(0, 90);
    motion.update(2.6, 200_000);
    assert_eq!(motion.target(400_000, false, false), Some(1));
    assert_eq!(motion.target(400_000, false, true), Some(3));
    motion.update(-1.6, 600_000);
    assert_eq!(motion.target(800_000, false, false), None);
    assert_eq!(motion.target(800_000, false, true), Some(-2));
}

#[test]
fn no_momentum_from_jitter_or_identical_timestamps() {
    let mut motion = Travel::new(0, 90);
    motion.update(0.03, 1_000);
    assert_eq!(motion.target(1_000, false, false), None);
    motion.update(0.25, 1_000);
    assert_eq!(motion.target(1_000, false, false), None);
    motion.update(0.8, 300_000);
    motion.update(0.28, 350_000);
    assert_eq!(motion.target(350_000, false, false), None);
}

/// Under a tenth of the way is no swipe, however fast.
#[test]
fn a_tenth_of_the_way_is_the_least_that_counts() {
    for (way, target) in [(0.09, None), (0.11, Some(1))] {
        let mut motion = Travel::new(0, 300);
        motion.update(way, 20_000);
        assert_eq!(motion.target(20_000, false, false), target, "{way}");
    }
}

#[test]
fn returning_from_overshoot_immediately_moves_the_visible_page() {
    let mut travel = Travel::new(0, 0);
    assert_eq!(travel.one_way(3., 300_000), 1.);
    assert!((travel.one_way(2.4, 400_000) - 0.4).abs() < 0.0001);
    assert_eq!(travel.target(401_000, false, false), None);
    assert_eq!(travel.one_way(-1., 500_000), 0.);
    assert_eq!(travel.one_way(-0.25, 600_000), 0.75);
}
