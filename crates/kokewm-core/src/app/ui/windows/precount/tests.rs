// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (CX1-2): a window's pre-counts are kept for the same tree and combination, two of them,
//! and are never another tree's.

use std::sync::Arc;

use koke_ui::{Combination, presence};

use super::KeptPresences;
use crate::app::ui::test_support::{bar, largest};

fn tree() -> Arc<koke_ui::Tree> {
    Arc::new(crate::app::ui::convert::tree(&bar(20)).expect("a tree"))
}

#[test]
fn the_same_tree_in_the_same_combination_is_counted_once() {
    let mut kept = KeptPresences::default();
    let large = Arc::new(largest::largest(largest::Dress::Bare));
    for _ in 0..3 {
        assert_eq!(
            kept.of(&large, Combination(0)),
            presence(&large, Combination(0))
        );
    }
    assert_eq!(kept.counted(), 1);
}

#[test]
fn two_combinations_are_kept_and_a_third_counts_anew() {
    let mut kept = KeptPresences::default();
    let t = tree();
    let (unmaximized, maximized) = (Combination(0), Combination(1));
    assert_eq!(kept.of(&t, unmaximized), presence(&t, unmaximized));
    assert_eq!(kept.of(&t, maximized), presence(&t, maximized));
    kept.of(&t, unmaximized);
    kept.of(&t, maximized);
    assert_eq!(kept.counted(), 2, "both kept");
    let other = tree();
    kept.of(&other, unmaximized);
    assert_eq!(kept.counted(), 3);
    kept.of(&t, maximized);
    assert_eq!(kept.counted(), 3, "the newer of the two kept stays");
    kept.of(&t, unmaximized);
    assert_eq!(kept.counted(), 4, "the older went");
}

#[test]
fn an_equal_tree_made_apart_is_counted_anew() {
    let mut kept = KeptPresences::default();
    let (a, b) = (tree(), tree());
    kept.of(&a, Combination(0));
    drop(a);
    kept.of(&b, Combination(0));
    assert_eq!(kept.counted(), 2, "another tree, though equal");
    kept.of(&b, Combination(0));
    assert_eq!(kept.counted(), 2);
}
