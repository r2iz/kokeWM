// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{GlobalLogical, Rect, ScaleSelector};
use proptest::prelude::*;

fn output(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, GlobalLogical> {
    Rect::from_edges(l, t, r, b).unwrap()
}

fn window(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, GlobalLogical> {
    Rect::from_edges(l, t, r, b).unwrap()
}

/// Two 1000 × 1000 outputs side by side: 1 on the left, 2 on the right.
fn pair() -> [(u32, Rect<i32, GlobalLogical>); 2] {
    [
        (1, output(0, 0, 1000, 1000)),
        (2, output(1000, 0, 2000, 1000)),
    ]
}

/// A 100 × 100 window whose left edge is at `x`, across the edge of [`pair`] at 1000.
fn at(x: f64) -> Rect<f64, GlobalLogical> {
    window(x, 0.0, x + 100.0, 100.0)
}

#[test]
fn a_new_selector_has_no_output() {
    assert_eq!(ScaleSelector::<u32>::new().current(), None);
}

#[test]
fn the_first_choice_is_the_largest_overlap() {
    let mut selector = ScaleSelector::new();
    assert_eq!(selector.update(at(960.0), pair()), Some(2), "40 / 60");
    assert_eq!(selector.current(), Some(2));

    let mut selector = ScaleSelector::new();
    assert_eq!(selector.update(at(940.0), pair()), Some(1), "60 / 40");
}

#[test]
fn equal_overlaps_choose_the_smaller_key() {
    let mut selector = ScaleSelector::new();
    let outputs = [
        (7, output(1000, 0, 2000, 1000)),
        (3, output(0, 0, 1000, 1000)),
    ];
    assert_eq!(selector.update(at(950.0), outputs), Some(3));
}

#[test]
fn a_window_on_no_output_chooses_none_and_later_keeps_its_choice() {
    let mut selector = ScaleSelector::new();
    assert_eq!(selector.update(at(5000.0), pair()), None);
    assert_eq!(selector.update(at(100.0), pair()), Some(1));
    assert_eq!(selector.update(at(5000.0), pair()), Some(1));
}

/// The other output must hold more than 1.5 times the current one's area: 60 / 40 is not
/// enough, 61 / 39 is.
#[test]
fn the_choice_switches_only_beyond_one_and_a_half_times_the_area() {
    let mut selector = ScaleSelector::new();
    selector.update(at(900.0), pair());
    assert_eq!(selector.update(at(940.0), pair()), Some(1), "40 on 2");
    assert_eq!(selector.update(at(960.0), pair()), Some(1), "60 on 2");
    assert_eq!(selector.update(at(961.0), pair()), Some(2), "61 on 2");
    assert_eq!(selector.update(at(940.0), pair()), Some(2), "60 on 1");
    assert_eq!(selector.update(at(939.0), pair()), Some(1), "61 on 1");
}

/// An output that is no longer listed counts as overlapping nothing.
#[test]
fn a_choice_whose_output_is_gone_moves_to_a_listed_output() {
    let mut selector = ScaleSelector::new();
    selector.update(at(960.0), pair());
    assert_eq!(selector.current(), Some(2));

    let left_only = [(1, output(0, 0, 1000, 1000))];
    assert_eq!(selector.update(at(960.0), left_only), Some(1));

    let mut selector = ScaleSelector::new();
    selector.update(at(960.0), pair());
    let elsewhere = [(1, output(5000, 0, 6000, 1000))];
    assert_eq!(
        selector.update(at(960.0), elsewhere),
        None,
        "on no listed output"
    );
}

#[test]
fn an_empty_window_keeps_the_choice() {
    let mut selector = ScaleSelector::new();
    selector.update(at(100.0), pair());
    let empty = window(1500.0, 0.0, 1500.0, 0.0);
    assert_eq!(selector.update(empty, pair()), Some(1));
}

/// One step of a test: the window's left edge.
fn step() -> impl Strategy<Value = f64> {
    -200.0f64..2200.0
}

proptest! {
    /// A window jittering across the edge by less than a fifth of its width switches at most
    /// once after its first choice: switching to the right needs more than 60 % on the right,
    /// switching back more than 60 % on the left.
    #[test]
    fn no_oscillation(
        start in 850.0f64..1050.0,
        offsets in prop::collection::vec(0.0f64..19.0, 1..60),
    ) {
        let mut selector = ScaleSelector::new();
        let first = selector.update(at(start + offsets[0]), pair());
        let mut switches = 0;
        let mut last = first;
        for offset in &offsets[1..] {
            let now = selector.update(at(start + offset), pair());
            if now != last {
                switches += 1;
            }
            last = now;
        }
        prop_assert!(switches <= 1, "{switches} switches from {first:?}");
    }

    /// Every switch away from an output goes to one with more than 1.5 times its area.
    #[test]
    fn a_switch_needs_one_and_a_half_times_the_area(
        steps in prop::collection::vec(step(), 1..40),
    ) {
        let mut selector = ScaleSelector::new();
        for x in steps {
            let before = selector.current();
            let after = selector.update(at(x), pair());
            if let (Some(from), Some(to)) = (before, after)
                && from != to
            {
                let area = |key: u32| {
                    let left = if key == 1 { 0.0 } else { 1000.0 };
                    ((x + 100.0).min(left + 1000.0) - x.max(left)).max(0.0) * 100.0
                };
                prop_assert!(area(to) > 1.5 * area(from));
            }
        }
    }

    #[test]
    fn the_same_window_twice_changes_nothing(
        history in prop::collection::vec(step(), 0..20),
        x in -200.0f64..2200.0,
    ) {
        let mut selector = ScaleSelector::new();
        for x in history {
            selector.update(at(x), pair());
        }
        let once = selector.update(at(x), pair());
        prop_assert_eq!(selector.update(at(x), pair()), once);
    }
}
