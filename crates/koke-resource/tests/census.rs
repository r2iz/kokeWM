// SPDX-License-Identifier: GPL-3.0-or-later
use std::thread;

use koke_resource::census::{Census, CensusKey, CensusSnapshot, Tally, Tracked};
use proptest::prelude::*;

const CLIENTS: CensusKey = CensusKey::new("clients");
const SURFACES: CensusKey = CensusKey::new("surfaces");
const BUFFERS: CensusKey = CensusKey::new("buffers");

#[test]
fn empty_census_counts_zero() {
    let snap = Census::default().snapshot();
    assert_eq!(snap.count(CLIENTS), 0);
    assert_eq!(snap.bytes(CLIENTS), 0);
    assert_eq!(snap, CensusSnapshot::default());
}

#[test]
fn track_counts_while_alive() {
    let census = Census::default();
    let a = census.track(CLIENTS);
    let b = census.track(CLIENTS);
    let s = census.track(SURFACES);
    let snap = census.snapshot();
    assert_eq!(snap.count(CLIENTS), 2);
    assert_eq!(snap.count(SURFACES), 1);
    assert_eq!(snap.bytes(CLIENTS), 0);
    drop((a, b, s));
}

#[test]
fn track_bytes_counts_one_item_and_its_bytes() {
    let census = Census::default();
    let _a = census.track_bytes(BUFFERS, 4096);
    let _b = census.track_bytes(BUFFERS, 100);
    let snap = census.snapshot();
    assert_eq!(snap.count(BUFFERS), 2);
    assert_eq!(snap.bytes(BUFFERS), 4196);
}

#[test]
fn dropping_tracked_returns_to_baseline() {
    let census = Census::default();
    let _warm = census.track(CLIENTS);
    let base = census.snapshot();

    let tracked: Vec<Tracked> = (0..5)
        .map(|i| census.track_bytes(BUFFERS, i * 10))
        .chain([census.track(CLIENTS), census.track(SURFACES)])
        .collect();
    assert_ne!(census.snapshot(), base);

    drop(tracked);
    assert_eq!(census.snapshot(), base);
}

#[test]
fn clones_share_one_ledger() {
    let census = Census::default();
    let other = census.clone();
    let _t = other.track(CLIENTS);
    assert_eq!(census.snapshot().count(CLIENTS), 1);
}

#[test]
fn snapshot_is_a_frozen_copy() {
    let census = Census::default();
    let t = census.track(CLIENTS);
    let snap = census.snapshot();
    drop(t);
    assert_eq!(snap.count(CLIENTS), 1);
    assert_eq!(census.snapshot().count(CLIENTS), 0);
}

#[test]
fn drop_on_other_threads_keeps_counts_right() {
    let census = Census::default();
    let base = census.snapshot();

    let handles: Vec<_> = (0..8)
        .map(|_| {
            let tracked: Vec<Tracked> = (0..100).map(|_| census.track_bytes(BUFFERS, 3)).collect();
            thread::spawn(move || drop(tracked))
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(census.snapshot(), base);
}

#[test]
fn tracking_from_many_threads_counts_every_item() {
    let census = Census::default();
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let census = census.clone();
            thread::spawn(move || (0..50).map(|_| census.track(SURFACES)).collect::<Vec<_>>())
        })
        .collect();
    let all: Vec<Vec<Tracked>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(census.snapshot().count(SURFACES), 400);
    drop(all);
    assert_eq!(census.snapshot().count(SURFACES), 0);
}

#[test]
#[should_panic(expected = "census bytes overflow")]
fn byte_overflow_is_an_invariant_violation() {
    let census = Census::default();
    let _full = census.track_bytes(BUFFERS, u64::MAX);
    let _one_more = census.track_bytes(BUFFERS, 1);
}

/// CP-M3-1a D1-3: a move to the kind the resource already is changes nothing, even at the
/// limit of its counter.
#[test]
fn moving_to_the_same_kind_changes_nothing() {
    let census = Census::default();
    let mut full = census.track_bytes(BUFFERS, u64::MAX);
    let before = census.snapshot();

    full.move_to(BUFFERS);

    assert_eq!(census.snapshot(), before);
    drop(full);
    assert_eq!(census.snapshot(), CensusSnapshot::default());
}

#[test]
fn keys_that_fell_back_to_zero_equal_absent_keys() {
    let census = Census::default();
    let before = census.snapshot();
    drop(census.track_bytes(BUFFERS, 64));
    let after = census.snapshot();

    assert_eq!(before, after);
    assert_eq!(format!("{before:?}"), format!("{after:?}"));
    assert!(before.diff(&after).is_empty());
    assert_eq!(after.iter().count(), 0);
}

#[test]
fn diff_lists_changed_keys_only() {
    let census = Census::default();
    let _stable = census.track(SURFACES);
    let gone = census.track(CLIENTS);
    let base = census.snapshot();

    drop(gone);
    let _new = census.track_bytes(BUFFERS, 10);
    let now = census.snapshot();

    let diff = base.diff(&now);
    assert!(!diff.is_empty());
    let changes: Vec<_> = diff
        .changes()
        .iter()
        .map(|c| (c.key, c.before, c.after))
        .collect();
    assert_eq!(
        changes,
        vec![
            (
                BUFFERS,
                Tally::default(),
                Tally {
                    count: 1,
                    bytes: 10
                }
            ),
            (CLIENTS, Tally { count: 1, bytes: 0 }, Tally::default()),
        ]
    );
}

#[test]
fn diff_displays_one_line_per_changed_key() {
    let census = Census::default();
    let base = census.snapshot();
    let _c = census.track(CLIENTS);
    let _b = census.track_bytes(BUFFERS, 10);
    let text = base.diff(&census.snapshot()).to_string();
    assert_eq!(
        text,
        "buffers: count 0 -> 1, bytes 0 -> 10\nclients: count 0 -> 1, bytes 0 -> 0"
    );
}

#[test]
fn iter_yields_live_keys_in_name_order() {
    let census = Census::default();
    let _s = census.track(SURFACES);
    let _c = census.track(CLIENTS);
    let keys: Vec<_> = census.snapshot().iter().map(|(k, _)| k.name()).collect();
    assert_eq!(keys, ["clients", "surfaces"]);
}

#[test]
fn handles_are_thread_safe() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Census>();
    assert_send_sync::<Tracked>();
    assert_send_sync::<CensusSnapshot>();
}

fn items_with_drop_order() -> impl Strategy<Value = (Vec<(usize, u64)>, Vec<usize>)> {
    prop::collection::vec((0usize..3, 0u64..1 << 20), 0..64).prop_flat_map(|items| {
        let order = Just((0..items.len()).collect::<Vec<_>>()).prop_shuffle();
        (Just(items), order)
    })
}

proptest! {
    #[test]
    fn any_drop_order_returns_to_baseline((items, order) in items_with_drop_order()) {
        let keys = [CLIENTS, SURFACES, BUFFERS];
        let census = Census::default();
        let base = census.snapshot();
        let mut tracked: Vec<Option<Tracked>> = items
            .iter()
            .map(|&(k, bytes)| Some(census.track_bytes(keys[k], bytes)))
            .collect();

        let mut alive = vec![true; items.len()];
        for i in order {
            drop(tracked[i].take());
            alive[i] = false;
            let snap = census.snapshot();
            for (k, key) in keys.into_iter().enumerate() {
                let live = items
                    .iter()
                    .zip(&alive)
                    .filter(|&(&(ik, _), &a)| a && ik == k);
                let (count, bytes) = live.fold((0, 0), |(c, b), (&(_, ib), _)| (c + 1, b + ib));
                prop_assert_eq!(snap.count(key), count);
                prop_assert_eq!(snap.bytes(key), bytes);
            }
        }
        prop_assert_eq!(census.snapshot(), base);
    }
}
