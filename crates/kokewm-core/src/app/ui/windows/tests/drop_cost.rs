// SPDX-License-Identifier: GPL-3.0-or-later
//! The cost of a large tree's last drop (m7-plan C16-6, J-5721): what a tree the worker builds
//! would cost the main loop if its last reference were let go of there. Since J-5973 a
//! declaration, a lane's proposal and a held tree let theirs go off the loop (`HeldTree`, the
//! worker's thread); the drop left on the main thread is koke-policy's `UiDeclarations` (J-5901:
//! a slot's `UiDecoration` and every window diff's copy, dropped in the policy's dispatch), which
//! this record does not measure (L1-6). A record, not a gate: the measurement (release) drops the
//! largest tree a host may declare, in each dress, and the parts of one of its revisions for
//! comparison, in the thread's CPU time.

use std::sync::Arc;
use std::time::Duration;

use koke_ui::{FixedAdvance, PointerState, WindowSize};
use rustix::time::{ClockId, clock_gettime};

use crate::app::ui::entity::OwnedFacts;
use crate::app::ui::layouts::job::RevisionJob;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::test_support::largest::{DRAWN, Dress, largest};
use crate::app::ui::windows::kept::KeptSelections;

const DROPS: usize = 100;

fn thread_cpu() -> Duration {
    let t = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// The median and the longest CPU time of dropping what `make` makes, `drops` times.
fn drop_cost<T>(drops: usize, make: impl Fn() -> T) -> (Duration, Duration) {
    let mut taken: Vec<Duration> = (0..drops)
        .map(|_| {
            let made = make();
            let start = thread_cpu();
            drop(made);
            thread_cpu() - start
        })
        .collect();
    taken.sort_unstable();
    (taken[taken.len() / 2], taken[taken.len() - 1])
}

/// A revision of `tree`, its last reference.
fn revision(tree: &Arc<koke_ui::Tree>) -> UiSceneRevision {
    let facts = OwnedFacts::default();
    let built = RevisionJob::new(
        Arc::clone(tree),
        DRAWN,
        PointerState::default(),
        facts.clone(),
        WindowSize {
            width: 800,
            height: 600,
        },
        None,
    )
    .build(&FixedAdvance::default(), &mut KeptSelections::default());
    UiSceneRevision::built(
        Arc::clone(tree),
        built.built,
        built.motion,
        &facts.facts(),
        &[],
    )
}

#[test]
fn the_drop_measurement_drops_the_largest_tree_and_a_revision() {
    let (tree, _) = drop_cost(2, || largest(Dress::Bare));
    let shared = Arc::new(largest(Dress::Bare));
    let (parts, _) = drop_cost(2, || revision(&shared));
    assert!(tree > Duration::ZERO && parts > Duration::ZERO);
}

#[test]
#[ignore = "a measurement: run in a release build (m7-plan C16-6, J-5721)"]
fn the_largest_tree_s_last_drop_on_the_main_thread_is_measured() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    for dress in Dress::ALL {
        let (median, longest) = drop_cost(DROPS, || Arc::new(largest(dress)));
        let shared = Arc::new(largest(dress));
        let (parts_median, parts_longest) = drop_cost(DROPS, || revision(&shared));
        println!(
            "largest tree ({dress:?}): its last drop median {median:?}, longest {longest:?}; a \
             revision's parts (the tree shared) median {parts_median:?}, longest \
             {parts_longest:?} ({DROPS} drops each)"
        );
    }
}
