// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m7-plan C16-1, C16-4): the order a loop installs the worker's results in, and a newer
//! result in an older one's place, the one it replaced handed back (to be dropped off the
//! loop).

use std::sync::LazyLock;

use koke_ui::{
    Built, Combination, Content, Decoration, FixedAdvance, LayoutDone, Node, PointerState, Tree,
    WindowFacts, WindowSize, build,
};

use super::{Done, Installs};
use crate::app::ui::layouts::job::{BuiltDecoration, BuiltRevision};
use crate::app::ui::layouts::{EntityKey, Lane};
use crate::app::ui::test_support::window;
use crate::app::ui::text_cache::measure::MeasureEpoch;

/// A decoration (any: the queue does not read it).
static BUILT: LazyLock<Built> = LazyLock::new(|| {
    let tree = Tree::new(Decoration {
        root: Node::boxed(1, vec![Node::new(2, Content::ClientArea)]),
        ..Decoration::default()
    })
    .expect("a tree");
    build(
        &tree,
        Combination(0),
        &PointerState::default(),
        &WindowFacts::default(),
        WindowSize {
            width: 10,
            height: 10,
        },
        &FixedAdvance::default(),
    )
});

fn done(n: u32, lane: Lane, revision: u64) -> Done {
    LayoutDone {
        key: EntityKey {
            window: window(n),
            generation: 1,
            lane,
        },
        revision,
        result: BuiltRevision {
            decoration: BuiltDecoration {
                built: BUILT.clone(),
                motion: std::sync::Arc::default(),
                prepared: None,
            },
            inexact: Vec::new(),
            estimated: false,
            measured_at: MeasureEpoch::default(),
            missed: None,
            selected_anew: true,
        },
    }
}

fn revisions(done: &[Done]) -> Vec<(u32, u64)> {
    done.iter()
        .map(|d| {
            let n = (1..=9)
                .find(|n| window(*n) == d.key.window)
                .expect("a test window");
            (n, d.revision)
        })
        .collect()
}

fn order(installs: &mut Installs, hovered: Option<u32>) -> Vec<(u32, Lane, u64)> {
    let mut order = Vec::new();
    while let Some(d) = installs.next(|w| Some(w) == hovered.map(window)) {
        let n = (1..=9)
            .find(|n| window(*n) == d.key.window)
            .expect("a test window");
        order.push((n, d.key.lane, d.revision));
    }
    order
}

#[test]
fn the_configured_lane_goes_first_then_the_hovered_window_then_as_they_came() {
    let mut installs = Installs::default();
    let gone = installs.take([
        done(1, Lane::Now, 1),
        done(2, Lane::Now, 1),
        done(3, Lane::Configured, 1),
        done(4, Lane::Now, 1),
    ]);
    assert!(gone.is_empty());
    assert!(installs.waits(window(2)));
    assert_eq!(
        order(&mut installs, Some(4)),
        [
            (3, Lane::Configured, 1),
            (4, Lane::Now, 1),
            (1, Lane::Now, 1),
            (2, Lane::Now, 1),
        ]
    );
    assert!(installs.is_empty());
}

#[test]
fn a_newer_result_of_a_key_takes_the_older_one_s_place() {
    let mut installs = Installs::default();
    assert!(
        installs
            .take([done(1, Lane::Now, 2), done(2, Lane::Now, 1)])
            .is_empty()
    );
    let gone = installs.take([
        done(2, Lane::Now, 4),
        done(1, Lane::Now, 1),
        done(1, Lane::Configured, 3),
    ]);
    assert_eq!(
        revisions(&gone),
        [(2, 1), (1, 1)],
        "the replaced one and the older one, handed back"
    );
    assert_eq!(
        order(&mut installs, None),
        [
            (1, Lane::Configured, 3),
            (1, Lane::Now, 2),
            (2, Lane::Now, 4),
        ],
        "an older one dropped, a newer one in its place"
    );
}

#[test]
fn a_window_s_results_are_forgotten() {
    let mut installs = Installs::default();
    let gone = installs.take([
        done(1, Lane::Now, 1),
        done(1, Lane::Configured, 2),
        done(2, Lane::Now, 1),
    ]);
    assert!(gone.is_empty());
    assert_eq!(installs.forget(window(1)).len(), 2, "handed back");
    assert!(!installs.waits(window(1)));
    assert_eq!(order(&mut installs, None), [(2, Lane::Now, 1)]);
}
