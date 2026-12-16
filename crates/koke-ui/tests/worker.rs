// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the layout worker's round trip (the user's answer of 2026-10-23: trees of more than
//! 256 nodes are laid out off the frame, their results revisioned).

mod common;

use std::time::Duration;

use common::{around_client, decoration};
use koke_ui::{
    Combination, FixedAdvance, LayoutDone, LayoutInput, LayoutWorker, Node, Place, PointerState,
    Selection, Tree, WindowFacts, WindowSize, layout,
};

/// A tree of 1000 nodes: a row of 999 boxes around the client area.
fn big(width: u32) -> LayoutInput {
    let children = (2..1000).map(|id| Node::boxed(id, vec![])).collect();
    let tree = Tree::new(decoration(around_client(1, children))).unwrap();
    let s = Selection::new(&tree, Combination(0), &PointerState::default());
    let size = WindowSize { width, height: 10 };
    LayoutInput::new(
        &tree,
        &s,
        &WindowFacts::default(),
        size,
        &FixedAdvance::default(),
    )
}

/// Polls until `until` holds of what came, waiting at most 200 times 50 ms.
fn take_until(
    worker: &LayoutWorker<u32>,
    until: impl Fn(&[LayoutDone<u32>]) -> bool,
) -> Vec<LayoutDone<u32>> {
    let mut got = Vec::new();
    let mut waits = 0;
    while !until(&got) {
        assert!(waits < 200, "the worker answered");
        waits += 1;
        worker.wait(Duration::from_millis(50));
        let polled = worker.poll();
        let mut keys: Vec<u32> = polled.iter().map(|d| d.key).collect();
        keys.dedup();
        assert_eq!(keys.len(), polled.len(), "one result a key a poll");
        got.extend(polled);
    }
    got
}

#[test]
fn a_big_tree_is_laid_out_on_the_worker_as_in_the_frame() {
    let input = big(640);
    assert_eq!(input.place(), Place::Worker);
    let worker = LayoutWorker::spawn().unwrap();
    worker.request(7, 1, input.clone()).unwrap();
    let got = take_until(&worker, |got| !got.is_empty());
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].key, got[0].revision), (7, 1));
    assert_eq!(got[0].result, layout(&input));
    assert!(worker.poll().is_empty());
    assert_eq!(worker.waiting(), 0);
}

#[test]
fn the_newest_revision_comes_last() {
    let worker = LayoutWorker::spawn().unwrap();
    for revision in 1..=20u32 {
        worker
            .request(1, u64::from(revision), big(100 + revision))
            .unwrap();
    }
    let got = take_until(&worker, |got| got.iter().any(|d| d.revision == 20));
    let revisions: Vec<u64> = got.iter().map(|d| d.revision).collect();
    assert!(revisions.windows(2).all(|w| w[0] < w[1]), "{revisions:?}");
    let last = got.last().unwrap();
    assert_eq!(last.result.window().width, 120);
}

#[test]
fn a_cancelled_key_gets_nothing() {
    let worker = LayoutWorker::spawn().unwrap();
    worker.request(1, 1, big(100)).unwrap();
    worker.cancel(&1);
    worker.request(2, 1, big(200)).unwrap();
    let got = take_until(&worker, |got| got.iter().any(|d| d.key == 2));
    assert!(got.iter().all(|d| d.key != 1));
    // Requests of the key after the cancel are laid out again.
    worker.request(1, 2, big(300)).unwrap();
    let got = take_until(&worker, |got| got.iter().any(|d| d.key == 1));
    assert_eq!(got.iter().find(|d| d.key == 1).unwrap().revision, 2);
}

#[test]
fn dropping_the_worker_ends_its_thread() {
    let worker = LayoutWorker::<u32>::spawn().unwrap();
    worker.request(1, 1, big(100)).unwrap();
    drop(worker);
}
