// SPDX-License-Identifier: GPL-3.0-or-later
//! The size class pool's invariants with a fake allocator (ADR-005, M4 addendum 1 and 6;
//! m4-plan 2.1 の 5): always within the budget, counting leased, idle and returning items at
//! their real bytes; nothing released before the GPU's last use; idle items gone 2 s after
//! it at the next maintain; a dropped lease only queues a return; the size classes.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use koke_resource::census::{Census, CensusKey, Tally, Tracked};
use koke_resource::pool::{
    Holding, PoolAllocator, PoolError, PoolKey, SizeClassPool, TrimReason, size_class,
};
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;
use proptest::prelude::*;

const LAYER: CensusKey = CensusKey::new("test.layer");
const SNAPSHOT: CensusKey = CensusKey::new("test.snapshot");
const RETURNING: CensusKey = CensusKey::new("test.pool_returning");
const IDLE: CensusKey = CensusKey::new("test.pool_idle");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Format {
    Rgba16f,
    Rgba8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Layer,
    Snapshot,
}

#[derive(Debug, thiserror::Error)]
#[error("out of device memory")]
struct OutOfMemory;

/// A fake image: its id and its count in the census.
#[derive(Debug)]
struct Image {
    id: u32,
    counted: Tracked,
}

/// Images whose real size is the class's pixels times 8 bytes (RGBA16F) or 4 (RGBA8) plus a
/// 4 KiB alignment slack, counted in a census.
struct Fake {
    census: Census,
    made: Rc<Cell<u32>>,
    fail: bool,
}

impl Fake {
    fn new(census: &Census) -> Self {
        Fake {
            census: census.clone(),
            made: Rc::new(Cell::new(0)),
            fail: false,
        }
    }
}

impl PoolAllocator for Fake {
    type Desc = Format;
    type Item = Image;
    type Purpose = Use;
    type Error = OutOfMemory;

    fn bytes(&self, key: &PoolKey<Format>) -> Result<u64, OutOfMemory> {
        let texel = match key.desc() {
            Format::Rgba16f => 8,
            Format::Rgba8 => 4,
        };
        Ok(u64::from(key.width()) * u64::from(key.height()) * texel + 4096)
    }

    fn allocate(&mut self, key: &PoolKey<Format>) -> Result<Image, OutOfMemory> {
        if self.fail {
            return Err(OutOfMemory);
        }
        self.made.set(self.made.get() + 1);
        Ok(Image {
            id: self.made.get(),
            counted: self.census.track_bytes(IDLE, self.bytes(key)?),
        })
    }

    fn count_as(item: &mut Image, holding: Holding<Use>) {
        item.counted.move_to(match holding {
            Holding::Leased(Use::Layer) => LAYER,
            Holding::Leased(Use::Snapshot) => SNAPSHOT,
            Holding::Returning => RETURNING,
            Holding::Idle => IDLE,
        });
    }
}

fn bytes(w: u64, h: u64) -> u64 {
    w * h * 8 + 4096
}

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn tally(count: u64, bytes: u64) -> Tally {
    Tally { count, bytes }
}

const MIB: u64 = 1 << 20;

#[test]
fn sizes_round_up_to_64_px_and_to_256_px_above_1024() {
    for (px, class) in [
        (1, 64),
        (64, 64),
        (65, 128),
        (1000, 1024),
        (1024, 1024),
        (1025, 1280),
        (1280, 1280),
        (1281, 1536),
        (3840, 3840),
        (3841, 4096),
    ] {
        assert_eq!(size_class(px), Some(class), "{px} px");
    }
    assert_eq!(size_class(0), None);
    assert_eq!(size_class(u32::MAX), None);
    assert_eq!(size_class(u32::MAX - 255), Some(u32::MAX - 255));
}

#[test]
fn a_lease_of_the_same_class_reuses_an_idle_item() {
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let first = pool.lease(100, 100, Format::Rgba16f, Use::Layer).unwrap();
    let id = first.get().id;
    assert_eq!(first.bytes(), bytes(128, 128));
    drop(first);
    pool.maintain(at(0), GpuPoint::ZERO);

    let again = pool.lease(120, 90, Format::Rgba16f, Use::Snapshot).unwrap();
    assert_eq!(again.get().id, id, "same class, same format: reused");
    let other = pool.lease(120, 90, Format::Rgba8, Use::Layer).unwrap();
    assert_ne!(other.get().id, id, "another format is another key");
    let larger = pool.lease(129, 90, Format::Rgba16f, Use::Layer).unwrap();
    assert_ne!(larger.get().id, id);
    assert_eq!(pool.allocator().made.get(), 3);
}

#[test]
fn the_item_returned_last_is_reused_first() {
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let a = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let b = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let idb = b.get().id;
    drop(a);
    pool.maintain(at(0), GpuPoint::ZERO);
    drop(b);
    pool.maintain(at(10), GpuPoint::ZERO);
    assert_eq!(
        pool.lease(64, 64, Format::Rgba16f, Use::Layer)
            .unwrap()
            .get()
            .id,
        idb
    );
}

#[test]
fn a_dropped_lease_waits_for_the_gpus_last_use() {
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let mut lease = pool.lease(256, 256, Format::Rgba16f, Use::Layer).unwrap();
    lease.used_by(GpuPoint::new(5));
    lease.used_by(GpuPoint::new(3));
    drop(lease);
    let held = bytes(256, 256);
    assert_eq!(
        pool.stats().returning,
        tally(1, held),
        "a drop only queues the return"
    );
    assert_eq!(pool.stats().leased, Tally::default());

    // Without the completion, nothing moves, however long it takes.
    for s in 0..10 {
        pool.maintain(at(1000 * s), GpuPoint::new(4));
        assert_eq!(pool.stats().returning, tally(1, held));
        assert_eq!(pool.stats().idle, Tally::default());
    }
    pool.maintain(at(10_000), GpuPoint::new(5));
    assert_eq!(pool.stats().returning, Tally::default());
    assert_eq!(pool.stats().idle, tally(1, held));
}

#[test]
fn idle_items_are_released_two_seconds_after_the_completion_at_the_next_maintain() {
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let mut lease = pool.lease(512, 512, Format::Rgba16f, Use::Layer).unwrap();
    lease.used_by(GpuPoint::new(1));
    drop(lease);
    // The completion is seen at 500 ms; the maintains come every second after it.
    pool.maintain(at(500), GpuPoint::new(1));
    pool.maintain(at(1500), GpuPoint::new(1));
    let just_before = Duration::from_millis(2500) - Duration::from_nanos(1);
    pool.maintain(MonoTime::from_since_origin(just_before), GpuPoint::new(1));
    assert_eq!(pool.stats().idle.count, 1, "not before 2 s");
    pool.maintain(at(2500), GpuPoint::new(1));
    assert_eq!(pool.stats().idle, Tally::default());
    assert_eq!(
        census.snapshot(),
        Census::default().snapshot(),
        "released for good"
    );
}

#[test]
fn the_census_counts_each_item_as_its_holder() {
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let layer = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let mut snapshot = pool.lease(64, 64, Format::Rgba16f, Use::Snapshot).unwrap();
    let idle = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    drop(idle);
    pool.maintain(at(0), GpuPoint::ZERO);
    snapshot.used_by(GpuPoint::new(9));
    drop(snapshot);

    let one = bytes(64, 64);
    let seen = census.snapshot();
    assert_eq!(seen.count(LAYER), 1);
    assert_eq!(seen.count(SNAPSHOT), 0);
    assert_eq!(seen.count(RETURNING), 1);
    assert_eq!(seen.count(IDLE), 1);
    let stats = pool.stats();
    assert_eq!(stats.leased, tally(1, one));
    assert_eq!(stats.returning, tally(1, one));
    assert_eq!(stats.idle, tally(1, one));
    drop(layer);
}

#[test]
fn over_the_budget_idle_items_go_oldest_first_then_the_lease_fails() {
    let census = Census::default();
    let one = bytes(64, 64);
    let mut pool = SizeClassPool::new(Fake::new(&census), 3 * one);
    let a = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let b = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let c = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let (ida, idb) = (a.get().id, b.get().id);
    drop(a);
    pool.maintain(at(0), GpuPoint::ZERO);
    drop(b);
    pool.maintain(at(10), GpuPoint::ZERO);

    // Another key needs room: the oldest idle item (a) goes, b stays.
    let d = pool.lease(64, 64, Format::Rgba8, Use::Layer).unwrap();
    assert_eq!(pool.stats().idle.count, 1);
    let reused = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    assert_eq!(reused.get().id, idb);
    assert_ne!(reused.get().id, ida);

    // Nothing idle is left to release: over the budget, typed, and nothing made.
    let made = pool.allocator().made.get();
    match pool.lease(64, 64, Format::Rgba16f, Use::Layer) {
        Err(PoolError::OverBudget {
            needed,
            budget,
            in_use,
        }) => {
            assert_eq!(needed, one);
            assert_eq!(budget, 3 * one);
            assert_eq!(in_use, 2 * one + 64 * 64 * 4 + 4096, "c, b and d");
        }
        other => panic!("expected OverBudget, got {other:?}"),
    }
    assert_eq!(pool.allocator().made.get(), made);
    drop((c, d, reused));
}

/// Releasing idle items cannot make room when the leased and returning items alone leave
/// none: the lease fails at once and keeps the idle items for reuse.
#[test]
fn a_lease_that_cannot_fit_releases_no_idle_item() {
    let census = Census::default();
    let one = bytes(64, 64);
    let mut pool = SizeClassPool::new(Fake::new(&census), 3 * one);
    let held = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let spare = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    drop(spare);
    pool.maintain(at(0), GpuPoint::ZERO);
    assert_eq!(pool.stats().idle, tally(1, one));

    match pool.lease(192, 64, Format::Rgba16f, Use::Layer) {
        Err(PoolError::OverBudget {
            needed,
            budget,
            in_use,
        }) => {
            assert_eq!(needed, bytes(192, 64));
            assert_eq!(budget, 3 * one);
            assert_eq!(in_use, one);
        }
        other => panic!("expected OverBudget, got {other:?}"),
    }
    assert_eq!(pool.stats().idle, tally(1, one), "the idle item stays");
    drop(held);
}

#[test]
fn a_trim_releases_idle_items_now_and_returning_ones_at_their_completion() {
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let idle = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let mut returning = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    drop(idle);
    pool.maintain(at(0), GpuPoint::ZERO);
    returning.used_by(GpuPoint::new(2));
    drop(returning);

    pool.trim(TrimReason::DpmsOff);
    assert_eq!(pool.stats().idle, Tally::default());
    assert_eq!(pool.stats().returning.count, 1, "the GPU still uses it");
    assert_eq!(pool.stats().last_trim, Some(TrimReason::DpmsOff));

    pool.maintain(at(1), GpuPoint::new(2));
    assert_eq!(
        pool.stats().idle,
        Tally::default(),
        "released, not kept idle"
    );
    assert_eq!(pool.stats().returning, Tally::default());
    assert_eq!(census.snapshot(), Census::default().snapshot());
}

#[test]
fn a_lower_budget_releases_idle_items_oldest_first() {
    let census = Census::default();
    let one = bytes(64, 64);
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let leases: Vec<_> = (0..3)
        .map(|_| pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap())
        .collect();
    let newest = leases[2].get().id;
    for (i, lease) in leases.into_iter().enumerate() {
        drop(lease);
        pool.maintain(at(i as u64), GpuPoint::ZERO);
    }
    pool.set_budget(one);
    assert_eq!(pool.stats().idle, tally(1, one));
    assert_eq!(pool.stats().budget, one);
    assert_eq!(
        pool.lease(64, 64, Format::Rgba16f, Use::Layer)
            .unwrap()
            .get()
            .id,
        newest
    );
}

/// A budget lowered while items are leased or returning holds once they come back: the
/// maintain that takes them in releases idle items down to the budget, and no lease reuses
/// one while over it.
#[test]
fn a_lower_budget_holds_once_the_returns_complete() {
    // (a) Lowered while leased.
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let mut lease = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    pool.set_budget(0);
    assert_eq!(pool.stats().leased.count, 1, "a lease is not taken back");
    lease.used_by(GpuPoint::new(3));
    drop(lease);
    pool.maintain(at(0), GpuPoint::new(2));
    assert_eq!(pool.stats().returning.count, 1, "the GPU still uses it");
    pool.maintain(at(10), GpuPoint::new(3));
    let stats = pool.stats();
    assert!(
        stats.leased.bytes + stats.returning.bytes + stats.idle.bytes <= stats.budget,
        "over the budget after the return: {stats:?}"
    );
    assert_eq!(census.snapshot(), Census::default().snapshot());
    assert!(matches!(
        pool.lease(64, 64, Format::Rgba16f, Use::Layer),
        Err(PoolError::OverBudget { budget: 0, .. })
    ));

    // (b) Lowered while returning.
    let census = Census::default();
    let one = bytes(64, 64);
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let mut kept = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    let mut back = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    kept.used_by(GpuPoint::new(1));
    back.used_by(GpuPoint::new(5));
    drop(back);
    pool.set_budget(one);
    assert_eq!(
        pool.stats().returning,
        tally(1, one),
        "not before its last use"
    );
    pool.maintain(at(0), GpuPoint::new(4));
    assert_eq!(pool.stats().returning, tally(1, one));
    pool.maintain(at(10), GpuPoint::new(5));
    let stats = pool.stats();
    assert_eq!(
        (stats.leased, stats.returning, stats.idle),
        (tally(1, one), Tally::default(), Tally::default())
    );
    assert!(matches!(
        pool.lease(64, 64, Format::Rgba16f, Use::Layer),
        Err(PoolError::OverBudget { .. })
    ));
    drop(kept);
}

#[test]
fn bad_sizes_and_failed_allocations_are_typed_errors() {
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    assert!(matches!(
        pool.lease(0, 10, Format::Rgba8, Use::Layer),
        Err(PoolError::BadSize {
            width: 0,
            height: 10
        })
    ));
    assert!(matches!(
        pool.lease(10, u32::MAX, Format::Rgba8, Use::Layer),
        Err(PoolError::BadSize { .. })
    ));
    let mut failing = Fake::new(&census);
    failing.fail = true;
    let mut pool = SizeClassPool::new(failing, 64 * MIB);
    assert!(matches!(
        pool.lease(10, 10, Format::Rgba8, Use::Layer),
        Err(PoolError::Allocator(OutOfMemory))
    ));
    let stats = pool.stats();
    assert_eq!(
        (stats.leased, stats.returning, stats.idle),
        (Tally::default(), Tally::default(), Tally::default())
    );
}

/// A dropped pool's leases still return safely: the item goes when the lease does.
#[test]
fn a_lease_may_outlive_its_pool() {
    let census = Census::default();
    let mut pool = SizeClassPool::new(Fake::new(&census), 64 * MIB);
    let lease = pool.lease(64, 64, Format::Rgba16f, Use::Layer).unwrap();
    drop(pool);
    assert_eq!(census.snapshot().count(LAYER), 1);
    drop(lease);
    assert_eq!(census.snapshot(), Census::default().snapshot());
}

#[derive(Debug, Clone)]
enum Op {
    Lease { w: u32, h: u32, rgba8: bool },
    Use { index: usize, point: u64 },
    Drop { index: usize },
    Complete { point: u64 },
    Wait { ms: u64 },
    Trim,
    SetBudget { mib: u64 },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (1u32..1500, 1u32..1500, any::<bool>())
            .prop_map(|(w, h, rgba8)| Op::Lease { w, h, rgba8 }),
        2 => (any::<usize>(), 1u64..20).prop_map(|(index, point)| Op::Use { index, point }),
        3 => any::<usize>().prop_map(|index| Op::Drop { index }),
        2 => (0u64..20).prop_map(|point| Op::Complete { point }),
        2 => (0u64..1500).prop_map(|ms| Op::Wait { ms }),
        1 => Just(Op::Trim),
        1 => (0u64..32).prop_map(|mib| Op::SetBudget { mib }),
    ]
}

proptest! {
    /// Any sequence of leases, uses, drops, completions, waits, trims and budget changes keeps
    /// the pool within its budget at real bytes, with the census agreeing with the stats:
    /// over a lowered budget only while leased or returning items alone exceed it, with no
    /// idle item and no lease. Idle items never outlive 2 s after a maintain, returns never
    /// become idle before their last use, and once every lease is dropped and the GPU is
    /// done, 2 s and a maintain empty the pool.
    #[test]
    fn the_pool_keeps_its_invariants(ops in proptest::collection::vec(op(), 1..80)) {
        let census = Census::default();
        let mut budget = 24 * MIB;
        let mut pool = SizeClassPool::new(Fake::new(&census), budget);
        let mut leases = Vec::new();
        let (mut now, mut completed) = (0u64, 0u64);
        for op in ops {
            match op {
                Op::Lease { w, h, rgba8 } => {
                    let format = if rgba8 { Format::Rgba8 } else { Format::Rgba16f };
                    let idle_before = pool.stats().idle;
                    match pool.lease(w, h, format, Use::Layer) {
                        Ok(lease) => {
                            leases.push(lease);
                            let s = pool.stats();
                            let total = s.leased.bytes + s.returning.bytes + s.idle.bytes;
                            prop_assert!(total <= budget, "a lease took the pool to {total}, over {budget}");
                        }
                        Err(PoolError::OverBudget { needed, budget, in_use }) => {
                            prop_assert!(in_use + needed > budget);
                            prop_assert_eq!(pool.stats().idle, idle_before, "a failed lease releases nothing");
                        }
                        Err(e) => prop_assert!(false, "unexpected {e}"),
                    }
                }
                Op::Use { index, point } => {
                    if !leases.is_empty() {
                        let i = index % leases.len();
                        leases[i].used_by(GpuPoint::new(completed + point));
                    }
                }
                Op::Drop { index } => {
                    if !leases.is_empty() {
                        let i = index % leases.len();
                        drop(leases.swap_remove(i));
                    }
                }
                Op::Complete { point } => {
                    completed += point;
                    pool.maintain(at(now), GpuPoint::new(completed));
                }
                Op::Wait { ms } => {
                    now += ms;
                    pool.maintain(at(now), GpuPoint::new(completed));
                }
                Op::Trim => pool.trim(TrimReason::MemoryPressure),
                Op::SetBudget { mib } => {
                    budget = mib * MIB;
                    pool.set_budget(budget);
                }
            }
            let stats = pool.stats();
            let total = stats.leased.bytes + stats.returning.bytes + stats.idle.bytes;
            prop_assert!(
                total <= budget || stats.idle == Tally::default(),
                "{total} over {budget} with idle items: {stats:?}"
            );
            let seen = census.snapshot();
            prop_assert_eq!(seen.count(LAYER), stats.leased.count);
            prop_assert_eq!(seen.bytes(LAYER), stats.leased.bytes);
            prop_assert_eq!(seen.count(RETURNING), stats.returning.count);
            prop_assert_eq!(seen.bytes(RETURNING), stats.returning.bytes);
            prop_assert_eq!(seen.count(IDLE), stats.idle.count);
            prop_assert_eq!(seen.bytes(IDLE), stats.idle.bytes);
            prop_assert_eq!(stats.leased.count, leases.len() as u64);
        }
        drop(leases);
        let last_use = completed + 20;
        pool.maintain(at(now), GpuPoint::new(completed));
        if pool.stats().returning.count > 0 {
            pool.maintain(at(now + 5000), GpuPoint::new(completed));
            prop_assert!(pool.stats().returning.count > 0, "no completion, no return");
        }
        pool.maintain(at(now + 5000), GpuPoint::new(last_use));
        let stats = pool.stats();
        let total = stats.leased.bytes + stats.returning.bytes + stats.idle.bytes;
        prop_assert!(total <= budget, "{total} over {budget} after every return completed");
        pool.maintain(at(now + 7000), GpuPoint::new(last_use));
        prop_assert_eq!(pool.stats().idle, Tally::default());
        prop_assert_eq!(pool.stats().returning, Tally::default());
        prop_assert_eq!(census.snapshot(), Census::default().snapshot());
    }
}
